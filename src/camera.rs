use bevy::app::AppExit;
use bevy::camera_controller::pan_camera::{MousePanSettings, PanCamera, PanCameraPlugin};
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollPixelsPerLine};
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::settings::{ReflectSettingsGroup, SettingsGroup};
use bevy::window::PrimaryWindow;

use crate::city::City;
use crate::dev::{VirtualCursor, cursor_position};
use crate::loading::{AppState, WorldInitSet};
use crate::portal::PortalPos;
use crate::prefs::{PrefsExt, SavePrefs};
use crate::restart::RestartEvent;

/// Зум = масштаб трансформа камеры: мировых метров на экранный пиксель.
/// 0.0625 (= 1/16) — «крупный план», нативный пиксель ассетов (16 px = 1 м);
/// 4.5 — «общий план»: при окне 1920 × 1080 это 8640 × 4860 м, то есть карта
/// ([`MAP_SIZE`](crate::settings::MAP_SIZE) 7600 × 5700) влезает по ширине, но
/// уже не по высоте. «Вся карта в кадре» требованием никогда не было:
/// старое значение считалось по одной ширине окна 1280, а окно тянется
/// мышью. Упор держит другое — дальние ступени зум-LOD: на 4.5 балласт
/// последней ступени `RAIL_LODS` — 2.0 px при полу 1.8, его пунктир —
/// ровно 1 px при полу 1.0, лента трамвая — 1.16 px при полу 1.0. Поднять
/// упор (по высоте это 5700/1080 = 5.28) нельзя, не перетянув эти ступени
/// и не оплатив кадром обзор в 1.39 раза шире.
///
/// `pub(crate)`: таблицы зум-LOD (`map/rail.rs`, `map/tram.rs`) обязаны покрывать
/// именно этот диапазон, и их тесты берут границы отсюда, а не копией — иначе
/// расширение зума не роняет ни один тест.
pub(crate) const MIN_ZOOM: f32 = 0.05;
pub(crate) const MAX_ZOOM: f32 = 4.5;
const START_ZOOM: f32 = 0.4;
/// Множитель зума на один щелчок колеса. **Мультипликативный, а не линейный**:
/// у `PanCamera` зум прибавляется (`zoom_factor -= lines·zoom_speed`), и на
/// крупном плане, где сам `zoom_factor` мельче шага, один щелчок швыряет
/// камеру от упора до упора.
const ZOOM_STEP: f32 = 1.12;
/// Скорость WASD-пана в *экранных* логических пикселях в секунду — как у
/// `drag_pan`, поэтому на любом масштабе карта уезжает одинаково быстро.
/// (`pan_speed` у PanCamera задаётся в мировых метрах и на крупном плане
/// швыряет камеру, а на общем — еле тащит.)
const PAN_SPEED: f32 = 1125.0;

/// Дебаунс записи вида камеры, секунды реального времени: пан и зум идут
/// пачками по многу кадров подряд, и писать файл на каждый кадр движения
/// нельзя — ждём, пока камера постоит.
const VIEW_SAVE_DEBOUNCE: f32 = 1.0;
/// Троттл к тому же дебаунсу: пока камеру тащат без остановки, «постоит» не
/// наступает никогда, — пишем не реже раза в эти секунды.
const VIEW_SAVE_THROTTLE: f32 = 10.0;

/// Окно двойного нажатия R, секунды реального времени: второй рестарт внутри
/// него ставит камеру на портал независимо от [`CameraPositionMode`].
/// Полсекунды — обычное окно двойного клика; на паузе и на 30x оно должно быть
/// одинаковым, отсюда `Time<Real>`.
const RESTART_DOUBLE_PRESS: f32 = 0.5;

/// Откуда камера начинает — листалка `Camera start` в секции World build
/// вкладки Debug (`ui/debug/mod.rs`), выбор запоминается между запусками
/// (`prefs.rs`).
#[derive(Resource, Reflect, SettingsGroup, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[reflect(Resource, SettingsGroup, Default)]
#[settings_group(group = "camera", key = "position_mode")]
pub enum CameraPositionMode {
    /// Старт приложения и R — портал в `START_ZOOM`.
    Reset,
    /// Старт приложения и R — точка и зум, на которых вышли из игры: чаще
    /// работают с одним и тем же участком карты, и искать его заново после
    /// каждого запуска дороже, чем нажать R.
    #[default]
    Save,
}

impl CameraPositionMode {
    /// Подпись на кнопке.
    pub fn label(self) -> &'static str {
        match self {
            Self::Reset => "reset",
            Self::Save => "save",
        }
    }

    /// Следующий режим по кругу — кнопка листает одним кликом.
    pub fn next(self) -> Self {
        match self {
            Self::Reset => Self::Save,
            Self::Save => Self::Reset,
        }
    }
}

/// Вид камеры, записанный при выходе из игры в режиме [`CameraPositionMode::Save`].
/// `None` — сохранять ещё не приходилось, тогда старт идёт от портала.
///
/// Та же группа настроек `camera`, что и у режима: `bevy_settings` сливает
/// одноимённые группы при записи и игнорирует чужие ключи при чтении, а
/// `position_mode` с полями `position` / `zoom` не пересекается.
#[derive(Resource, Reflect, SettingsGroup, Clone, Copy, PartialEq, Debug, Default)]
#[reflect(Resource, SettingsGroup, Default)]
#[settings_group(group = "camera")]
pub struct SavedCameraView {
    position: Option<Vec2>,
    zoom: Option<f32>,
}

/// Город последнего мира, вошедшего в `Playing`: `None` до первого входа.
/// Прежде это был `Local` постановки камеры — поднялся в ресурс, потому что
/// то же решение «первый вход / смена города / тот же город» до входа читает
/// поток загрузки ([`next_entry_zoom`]: заборы мешатся под ступень камеры,
/// `map/prepare.rs`).
#[derive(Resource, Default, Clone, Copy, PartialEq, Debug)]
pub(crate) struct LastWorldCity(pub(crate) Option<City>);

/// Куда и с каким зумом ставится камера при входе в мир.
struct CameraView {
    position: Vec2,
    zoom: f32,
}

/// Состояние дебаунса записи вида (см. [`track_camera_view`]). Время реальное:
/// пауза и скорость симуляции к записи настроек отношения не имеют.
#[derive(Default)]
struct ViewSaveDebounce {
    /// Когда вид разошёлся с записанным на диске — `None`, если не расходился.
    dirty_since: Option<f32>,
    /// Когда камера двигалась в последний раз.
    moved_at: f32,
}

/// Один счёт кадра на кадр — и ресурс [`Viewport`], который его несёт.
///
/// Отдельный плагин, а не две строки в [`CameraPlugin`]: ресурс нужен стендам,
/// которые поднимают движение без камерной обвязки игры (`crowd_demo`), и там
/// `CameraPlugin` не поднять.
pub struct ViewportPlugin;

impl Plugin for ViewportPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            RunFixedMainLoop,
            // до `begin_sim_load`: скобка замера симуляции не должна включать
            // в себя счёт кадра. `BeforeFixedMainLoop` идёт раньше `Update`, а
            // камера и окно существуют с `Startup`, так что первый же кадр
            // видит ресурс на месте — и в `FixedUpdate`, и в `Update`.
            sync_viewport
                .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop)
                .before(crate::sim_time::begin_sim_load),
        );
    }
}

/// Пересчитать кадр. Ресурса может ещё не быть — на первом кадре его вставляет
/// эта же система, `Default` у [`Viewport`] нет намеренно.
///
/// Камеры может не быть (её сносит выход из мира): тогда система пропускается,
/// и читатели получают **прошлокадровый** кадр без единого сигнала. Известная
/// цена: раньше каждый из них так же молча снимался сам.
fn sync_viewport(
    mut commands: Commands,
    camera: Single<&Transform, (With<Camera2d>, With<PanCamera>)>,
    window: Single<&Window, With<PrimaryWindow>>,
    current: Option<ResMut<Viewport>>,
) {
    let view = Viewport::of(&window, &camera, 1.0);
    match current {
        // `set_if_neq`: стоящая камера не должна метить ресурс изменённым
        Some(mut resource) => {
            resource.set_if_neq(view);
        }
        None => commands.insert_resource(view),
    }
}

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PanCameraPlugin)
            .register_pref::<CameraPositionMode>()
            .init_resource::<SavedCameraView>()
            .init_resource::<LastWorldCity>()
            .init_resource::<VirtualCursor>()
            // `SavedCameraView` не отслеживается: он меняется каждый кадр
            // протяжки, и запись по изменению перезаписывала бы файл на кадр —
            // у него свой дебаунс (`track_camera_view`)
            .register_type::<SavedCameraView>()
            .add_systems(Startup, spawn_camera)
            // карта нового города лежит в тех же координатах, но портал
            // переезжает — камеру возвращаем к нему на каждой загрузке
            .add_systems(
                OnEnter(AppState::Playing),
                place_camera_on_world_ready.in_set(WorldInitSet::Spawn),
            )
            // R сносит сцену (`restart.rs`) — камеру по тому же событию ставит
            // сюда же, в свой модуль, а не в чужой обсервер. Гейт тот же, что у
            // `on_restart`: событие вне `Playing` отбрасывается целиком
            .add_observer(on_restart_place_camera.run_if(in_state(AppState::Playing)))
            // Мышь и WASD ведём сами (см. ниже); у PanCamera остаётся только
            // применение zoom_factor к масштабу трансформа.
            .add_systems(
                Update,
                (
                    // колесо над панелью прокручивает панель, а не зумит карту
                    // (`ui/shell.rs`): тот же закон, что и для протяжки ниже —
                    // ввод, адресованный UI, миру не принадлежит
                    zoom_to_cursor.run_if(not(hovering_ui)),
                    drag_pan,
                    // WASD в поле ввода — буквы: набирать seed, уезжая
                    // камерой через полгорода, невозможно
                    key_pan.run_if(not(crate::ui::typing_in_text_input)),
                ),
            )
            .add_systems(
                Update,
                track_camera_view
                    .after(zoom_to_cursor)
                    .after(drag_pan)
                    .after(key_pan)
                    .run_if(|mode: Res<CameraPositionMode>| *mode == CameraPositionMode::Save),
            )
            // `after`: закрытие окна пишет `AppExit` тоже в `Last`
            // (`exit_on_all_closed` в наборе `ExitSystems`), и без порядка наша
            // система успевала пройти раньше — вид не сохранялся
            .add_systems(
                Last,
                save_camera_view_on_exit.after(bevy::window::ExitSystems),
            );
    }
}

fn spawn_camera(
    mut commands: Commands,
    city: Res<City>,
    mode: Res<CameraPositionMode>,
    saved: Res<SavedCameraView>,
    antialias: Res<crate::post::Antialias>,
) {
    // портал ещё не снапнут по navmesh — до входа в `Playing` известен только
    // хинт города; `place_camera_on_world_ready` поправит на точный
    let view = start_view(*mode, &saved, city.portal_hint());
    commands.spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            near: -1000.0,
            far: 1000.0,
            ..OrthographicProjection::default_2d()
        }),
        Transform::from_translation(view.position.extend(0.0)).with_scale(Vec3::splat(view.zoom)),
        // сглаживание кромок — тумблер `post::Antialias`
        antialias.msaa(),
        // камера панелей названа, а не вычислена. Это НЕ защита от закадрового
        // снимка (`dev::OffscreenShotEvent`): его камера целится в текстуру, а
        // фолбэк `DefaultUiCamera::get` перебирает только камеры, целящиеся в
        // окно, — кандидатом она не была никогда, и порядок у неё к тому же
        // меньше. Маркер убирает сам перебор: если в мир когда-нибудь встанет
        // вторая ОКОННАЯ камера, панели останутся здесь, а не уедут к той, у
        // которой выше `order`
        bevy::ui::IsDefaultUiCamera,
        crate::post::camera_post_process(),
        // `PanCamera` здесь ещё и маркер «камера ПОЛЬЗОВАТЕЛЯ»: закадровый
        // снимок (`dev.rs`) на семь `Update` поднимает вторую `Camera2d`
        // (`WARMUP_FRAMES` и кадр уборки), и всякий `Single<…, With<Camera2d>>`
        // без этого фильтра на эти кадры молча пропускается — вместе с
        // диспетчером путей и расталкиванием. Всё, что спрашивает камеру,
        // фильтрует по нему
        pan_controller(view.zoom),
        Name::new("main_camera"),
    ));
}

/// Контроллер камеры игры: от `PanCamera` оставлены пределы зума и сам
/// `zoom_factor`, а всё движение у него выключено — его ведут [`zoom_to_cursor`],
/// [`key_pan`] и [`drag_pan`].
///
/// `pub` вместе с этими тремя системами — ради витрины пересечений
/// (`examples/demos/roads`): своя настройка пана у неё вышла вязкой (шаг
/// `PanCamera` задан в мировых метрах), а одна функция на обе камеры не даёт
/// им разойтись на следующей же правке.
pub fn pan_controller(zoom_factor: f32) -> PanCamera {
    PanCamera {
        zoom_factor,
        min_zoom: MIN_ZOOM,
        max_zoom: MAX_ZOOM,
        // колесо обрабатывает `zoom_to_cursor`, а не PanCamera
        zoom_speed: 0.0,
        // `=`/`-` отданы скорости симуляции (sim_time)
        key_zoom_in: None,
        key_zoom_out: None,
        // WASD ведёт `key_pan`: шаг PanCamera задан в мировых метрах и
        // потому зависит от масштаба
        pan_speed: 0.0,
        key_up: None,
        key_down: None,
        key_left: None,
        key_right: None,
        // без поворота камеры
        rotation_speed: 0.0,
        key_rotate_ccw: None,
        key_rotate_cw: None,
        // drag ведёт `drag_pan`: якорит мир к курсору (1:1, как
        // bevy_pancam в zxc) и не зависит от масштаба ретины
        mouse_pan_settings: MousePanSettings {
            enabled: false,
            button: PointerButton::Primary,
        },
        ..default()
    }
}

/// Вид, с которого начинается мир: в режиме `Save` — сохранённый при выходе,
/// иначе портал в стартовом зуме.
///
/// Зум идёт вместе с позицией: разглядывать новый город с того приближения, на
/// котором бросили предыдущий, незачем — да и на общем плане (4.5) отъезд после
/// смены города читается как «карта не загрузилась». Сохранённый зум клампится:
/// в файле настроек лежит что угодно, а вне `MIN_ZOOM..MAX_ZOOM` камера
/// показывает пустоту.
fn start_view(mode: CameraPositionMode, saved: &SavedCameraView, portal: Vec2) -> CameraView {
    // условие первой ветки — то же, под которым [`entry_zoom`] возвращает
    // сохранённый зум: рука одна, зум не считается дважды
    match (mode, saved.position, saved.zoom) {
        (CameraPositionMode::Save, Some(position), Some(_)) => CameraView {
            position,
            zoom: entry_zoom(mode, saved),
        },
        _ => CameraView {
            position: portal,
            zoom: entry_zoom(mode, saved),
        },
    }
}

/// Зум стартового вида — в режиме `Save` с сохранённым видом сохранённый
/// (кламп), иначе [`START_ZOOM`]. Отдельно от [`start_view`], потому что зум
/// нужен и **до** входа в мир: поток загрузки мешит слои, зависящие от ступени
/// зума (заборы, `map/prepare.rs`), и обязан знать стартовую ступень заранее.
fn entry_zoom(mode: CameraPositionMode, saved: &SavedCameraView) -> f32 {
    match (mode, saved.position, saved.zoom) {
        (CameraPositionMode::Save, Some(_), Some(zoom)) => zoom.clamp(MIN_ZOOM, MAX_ZOOM),
        _ => START_ZOOM,
    }
}

/// Решение «первый вход / тот же город / смена города» — одно на обе точки
/// применения: постановку камеры по загруженному миру
/// ([`place_camera_on_world_ready`]) и прогноз зума до входа
/// ([`next_entry_zoom`]).
///
/// Сохранённый вид уважается лишь на первом входе, то есть на старте
/// приложения: следующий вход с **другим** городом — это его смена, а
/// сохранённая точка принадлежит прошлой карте, и в новом городе камеру ждут
/// у его портала. Перезагрузка **того же** города (смена размера навтайла)
/// камеру не трогает вовсе: пользователь смотрит на тот же участок карты, и
/// увозить его к порталу — значит терять место, которое он разглядывал.
#[derive(Clone, Copy, Debug)]
enum EntryDecision {
    /// Мир открывается впервые: режим как настроен, сохранённый вид уважается.
    FirstEntry,
    /// Перезагрузка того же города: камеру не трогают вовсе.
    SameCity,
    /// Вход с другим городом: сброс к порталу нового города.
    NewCity,
}

fn entry_decision(last: Option<City>, city: City) -> EntryDecision {
    match last {
        None => EntryDecision::FirstEntry,
        Some(last) if last == city => EntryDecision::SameCity,
        Some(_) => EntryDecision::NewCity,
    }
}

impl EntryDecision {
    /// Режим, под которым мир открывается: как настроен на первом входе, сброс
    /// к порталу при смене города. `SameCity` камеры не касается и режима не
    /// задаёт.
    fn mode(self, configured: CameraPositionMode) -> Option<CameraPositionMode> {
        match self {
            Self::FirstEntry => Some(configured),
            Self::NewCity => Some(CameraPositionMode::Reset),
            Self::SameCity => None,
        }
    }
}

/// Зум, с которым мир откроется при **следующем** входе в `Playing` — то же
/// решение ([`entry_decision`]), что и у постановки камеры, доступное до входа.
///
/// Слой, собранный не под ту ступень, просто пересоберётся на входе в кадре
/// (`fences::rebuild_fences`) — деградация до прежнего поведения, а не ошибка.
pub(crate) fn next_entry_zoom(
    mode: CameraPositionMode,
    saved: &SavedCameraView,
    last: Option<City>,
    city: City,
    live_zoom: Option<f32>,
) -> f32 {
    match entry_decision(last, city).mode(mode) {
        Some(mode) => entry_zoom(mode, saved),
        None => {
            // тот же город: зумом служит текущая камера, но её нет в сценах
            // без мира — точного зума там не бывает, берём хоть что-то
            // детерминированное
            live_zoom.unwrap_or_else(|| entry_zoom(mode, saved))
        }
    }
}

/// Масштаб трансформа PanCamera держит сам и каждый кадр переписывает из
/// `zoom_factor` (`run_pancamera_controller`, с зажимом в `min_zoom..max_zoom`):
/// запись одного `transform.scale` извне дожила бы лишь до ближайшего
/// `BeforeFixedMainLoop` — при постановке вида пишем оба.
fn apply_view(transform: &mut Transform, controller: &mut PanCamera, view: CameraView) {
    transform.translation = view.position.extend(transform.translation.z);
    transform.scale = Vec3::splat(view.zoom);
    controller.zoom_factor = view.zoom;
}

/// Постановка камеры по загруженному миру: позиция портала снапится по navmesh
/// уже загруженного города, так что известна только к входу в `Playing`.
///
/// Решение — [`entry_decision`], тот же, что читает до входа поток загрузки
/// ради прогноза зума ([`next_entry_zoom`]; [`LastWorldCity`] — тот же факт,
/// поднятый из `Local` в ресурс).
///
/// `pub(crate)`: слои с зум-LOD (`map/zoom.rs`) ставят свою ступень по камере
/// и обязаны идти после этой системы — в том же `WorldInitSet::Spawn`.
pub(crate) fn place_camera_on_world_ready(
    mut last_city: ResMut<LastWorldCity>,
    city: Res<City>,
    mode: Res<CameraPositionMode>,
    saved: Res<SavedCameraView>,
    portal: Res<PortalPos>,
    mut camera: Single<(&mut Transform, &mut PanCamera), With<Camera2d>>,
) {
    let decision = entry_decision(last_city.0, *city);
    last_city.0 = Some(*city);
    // тот же город: камера остаётся, где стояла, — и позиция, и зум её
    let Some(mode) = decision.mode(*mode) else {
        return;
    };
    let (transform, controller) = &mut *camera;
    apply_view(transform, controller, start_view(mode, &saved, portal.0));
}

/// R — рестарт сцены (`restart.rs`) вместе с камерой: она возвращается туда же,
/// куда встаёт на старте приложения, то есть по настройке `position`.
fn on_restart_place_camera(
    event: On<RestartEvent>,
    time: Res<Time<Real>>,
    mut previous_restart: Local<Option<f32>>,
    mode: Res<CameraPositionMode>,
    saved: Res<SavedCameraView>,
    portal: Res<PortalPos>,
    mut camera: Single<(&mut Transform, &mut PanCamera), With<Camera2d>>,
) {
    let now = time.elapsed_secs();
    let double_press =
        previous_restart.is_some_and(|previous| now - previous < RESTART_DOUBLE_PRESS);
    *previous_restart = Some(now);

    // второе R подряд — всегда портал, каким бы ни был режим: это жест
    // «потерялся на карте, верни меня к началу», а не смена настройки.
    // Того же просит рестарт по смене настройки мира (`RestartEvent::to_portal`)
    let mode = if double_press || event.to_portal {
        CameraPositionMode::Reset
    } else {
        *mode
    };
    let (transform, controller) = &mut *camera;
    apply_view(transform, controller, start_view(mode, &saved, portal.0));
}

/// Запись вида камеры прямо по ходу игры, чтобы он переживал и те выходы, до
/// которых [`save_camera_view_on_exit`] не дотягивается (Cmd-Q, `brp quit`,
/// падение).
///
/// Дебаунс + троттл, оба на реальном времени: движение камеры — это десятки
/// кадров подряд, и запись на каждый кадр означала бы сотню перезаписей
/// `settings.toml` на одну протяжку. Файл уходит на диск через
/// [`VIEW_SAVE_DEBOUNCE`] после того, как камера встала, а если её тащат без
/// остановки — не реже раза в [`VIEW_SAVE_THROTTLE`], иначе «встала» не
/// наступит вовсе.
///
/// Пишем сами, а не первопартийным `SaveSettingsDeferred`: его таймер тикает
/// от `Res<Time>`, то есть от виртуальных часов, — на паузе отложенная запись
/// не случилась бы никогда, а на 30x пришла бы в тридцать раз раньше срока.
fn track_camera_view(
    time: Res<Time<Real>>,
    mut debounce: Local<ViewSaveDebounce>,
    mut saved: ResMut<SavedCameraView>,
    camera: Single<(&Transform, &PanCamera), With<Camera2d>>,
    mut commands: Commands,
) {
    let now = time.elapsed_secs();
    let (transform, controller) = *camera;
    let view = SavedCameraView {
        position: Some(transform.translation.truncate()),
        zoom: Some(controller.zoom_factor),
    };

    // `set_if_neq` не только пишет, но и метит ресурс изменённым — по этой
    // метке `prefs::SavePrefs` и решает, что файл пора трогать
    if saved.set_if_neq(view) {
        debounce.moved_at = now;
        debounce.dirty_since.get_or_insert(now);
    }

    let Some(dirty_since) = debounce.dirty_since else {
        return;
    };
    if now - debounce.moved_at < VIEW_SAVE_DEBOUNCE && now - dirty_since < VIEW_SAVE_THROTTLE {
        return;
    }
    debounce.dirty_since = None;
    commands.queue(SavePrefs);
}

/// Запись вида камеры при выходе из игры — в `Last`, **после**
/// `bevy::window::ExitSystems`: `AppExit` пишут и Esc
/// (`ui/quit.rs::close_on_esc`, `Update`), и закрытие окна крестиком
/// (`exit_on_all_closed` — тоже `Last`, и без `after` наша система успевала
/// пройти раньше, чем сообщение появлялось). После `Last` расписаний уже нет,
/// но команда записи применяется в его же конце, до того как раннер увидит
/// выход.
///
/// Пишем синхронно, как `prefs::save_prefs`: отложенная запись до выхода уже не
/// успевает. Мимо этой системы уходят два выхода — Cmd-Q на macOS (минует цикл
/// кадров вовсе, та же оговорка стоит в доках `bevy_settings`) и `brp quit`
/// (пишет `AppExit` из `RemoteLast`, то есть уже после `Last`); там вид
/// сохраняет [`track_camera_view`], с точностью до своего дебаунса.
fn save_camera_view_on_exit(
    mut exit: MessageReader<AppExit>,
    mode: Res<CameraPositionMode>,
    mut saved: ResMut<SavedCameraView>,
    camera: Option<Single<(&Transform, &PanCamera), With<Camera2d>>>,
    mut commands: Commands,
) {
    if exit.read().next().is_none() || *mode != CameraPositionMode::Save {
        return;
    }
    let Some(camera) = camera else {
        return;
    };
    let (transform, controller) = *camera;

    saved.set_if_neq(SavedCameraView {
        position: Some(transform.translation.truncate()),
        zoom: Some(controller.zoom_factor),
    });
    commands.queue(SavePrefs);
}

/// Смещение курсора от центра окна в мировых осях (экранный y — вниз).
pub(crate) fn cursor_offset(window: &Window, cursor: Vec2) -> Vec2 {
    (cursor - window.size() / 2.0) * Vec2::new(1.0, -1.0)
}

/// Мировая точка под курсором в данном зуме: центр кадра плюс офсет курсора.
/// Читают строка камеры и находки инспектора точки, поиск окна витрины дорог
/// — четвёртой копией формулы та же правка разошлась бы по всем, как чуть не
/// разошлась «окно пополам на зум» до [`Viewport`]. Зум к курсору не читатель:
/// ему нужна та же точка в старом зуме, пока он меняет его, и он держит свою
/// пару зумов при себе.
pub fn cursor_world(window: &Window, cursor: Vec2, camera: &Transform, zoom: f32) -> Vec2 {
    camera.translation.truncate() + cursor_offset(window, cursor) * zoom
}

/// Кусок мира в кадре — то, чем всякий гейт видимости отвечает на «стоит ли
/// этим заниматься»: диспетчер заявок, расталкивание, прогрев и обе отсечки
/// гизмо. Значение, а не пара `Single<&Transform, With<Camera2d>>` +
/// `Single<&Window>` на каждом из этих мест: кадр как тип наконец проверяется
/// тестом — прежней арифметике на месте гейта требовалась живая камера с окном.
///
/// Не `Camera::viewport` из bevy — тот в пикселях.
///
/// **И ресурс.** Правило «окно пополам, умножить на зум» считалось пятью
/// системами заново, каждая своей парой `Single<&Transform>` +
/// `Single<&Window>`; теперь его считает один [`sync_viewport`], а гейт берёт
/// `Res<Viewport>` и добавляет **свой** запас через [`Self::with_margin`].
/// В ресурсе лежит ровно кадр (`screens = 1.0`), без чьего-либо запаса.
///
/// **`Default` намеренно нет** — прецедент `Backend`
/// ([`crate::navigation::Backend`]): заглушка молчаливо соврала бы о том, что
/// в кадре, и гейты пропустили бы полкарты. Стенд, который поднимает системы с
/// этим ресурсом, обязан вставить его сам.
#[derive(Clone, Copy, PartialEq, Debug, Resource)]
pub struct Viewport {
    /// Центр кадра, мировые метры.
    pub centre: Vec2,
    /// Полуразмер кадра с уже учтённым запасом.
    pub half_extent: Vec2,
    /// Мировых метров на логический пиксель — масштаб трансформа камеры.
    pub zoom: f32,
}

impl Viewport {
    /// `screens` — сколько экранов в стороны считать «в кадре»: `1.0` — ровно
    /// то, что видно, больше — запас за кромкой. Запас у каждого гейта свой и
    /// живёт рядом с ним, потому что вопрос у каждого свой: у прогрева
    /// запаса нет («видит ли пешку игрок»), у диспетчера и расталкивания —
    /// [`VIEW_MARGIN`](crate::movement::VIEW_MARGIN), у гизмо — свои экраны.
    pub fn of(window: &Window, camera: &Transform, screens: f32) -> Self {
        let zoom = camera.scale.x;
        Self {
            centre: camera.translation.truncate(),
            half_extent: window.size() / 2.0 * zoom * screens,
            zoom,
        }
    }

    /// Тот же кадр с запасом в `screens` экранов в стороны — тот же `screens`,
    /// что у [`Self::of`], только поверх кадра, посчитанного один раз за кадр.
    ///
    /// Запас у каждого гейта **свой и остаётся своим**, и живёт рядом с ним
    /// своей константой: [`VIEW_MARGIN`](crate::movement::VIEW_MARGIN) у
    /// диспетчера и расталкивания, `MOVEPATH_VIEW_SCREENS` у гизмо путей,
    /// `DOORS_VIEW_SCREENS` у гизмо дверей, ничего у прогрева.
    pub fn with_margin(&self, screens: f32) -> Self {
        Self {
            half_extent: self.half_extent * screens,
            ..*self
        }
    }

    /// Юго-западный угол кадра.
    pub fn min(&self) -> Vec2 {
        self.centre - self.half_extent
    }

    /// Северо-восточный угол кадра.
    pub fn max(&self) -> Vec2 {
        self.centre + self.half_extent
    }

    /// Точка в кадре. Кромка считается своей.
    ///
    /// `#[inline]`: спрашивают из циклов по всем дверям карты (под десять
    /// тысяч за кадр) и по всем идущим пешкам, а профиль `dev` собирает нас на
    /// `opt-level = 1` с раздельными codegen-unit'ами — без атрибута на месте
    /// прежней арифметики оказался бы вызов через границу модуля.
    #[inline]
    pub fn contains(&self, point: Vec2) -> bool {
        let offset = (point - self.centre).abs();
        offset.x <= self.half_extent.x && offset.y <= self.half_extent.y
    }

    /// Квадрат расстояния до центра кадра — ключ «ближе к центру раньше».
    #[inline]
    pub fn distance_from_centre_squared(&self, point: Vec2) -> f32 {
        (point - self.centre).length_squared()
    }
}

/// Зум колесом к точке под курсором: мировая точка под курсором остаётся
/// на месте, а не уезжает к центру экрана.
///
/// Публичная: тем же колесом крутится витрина крон
/// (`examples/demos/tree_gallery`) — не копией, а этой самой системой и её
/// гейтом [`hovering_ui`]. Границы зума берутся из `PanCamera` сущности, а не
/// из констант модуля, поэтому у витрины свой диапазон.
pub fn zoom_to_cursor(
    window: Single<&Window, With<PrimaryWindow>>,
    virtual_cursor: Res<VirtualCursor>,
    scroll: Res<AccumulatedMouseScroll>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    mut query: Query<(&mut Transform, &mut PanCamera), With<Camera>>,
) {
    let lines = scroll.to_lines(&pixels_per_line).delta.y;
    if lines == 0.0 {
        return;
    }
    let Ok((mut transform, mut controller)) = query.single_mut() else {
        return;
    };

    let old_zoom = controller.zoom_factor;
    let new_zoom =
        (old_zoom * ZOOM_STEP.powf(-lines)).clamp(controller.min_zoom, controller.max_zoom);
    if new_zoom == old_zoom {
        return;
    }

    if let Some(cursor) = cursor_position(&window, &virtual_cursor) {
        let offset = cursor_offset(&window, cursor);
        let world_under_cursor = transform.translation.truncate() + offset * old_zoom;
        let translation = world_under_cursor - offset * new_zoom;
        transform.translation = translation.extend(transform.translation.z);
    }
    controller.zoom_factor = new_zoom;
    transform.scale = Vec3::splat(new_zoom);
}

/// Пан на WASD в экранной скорости: шаг умножается на `zoom_factor`, поэтому
/// на крупном плане камера проходит меньше метров, а на общем — больше, и на
/// экране карта в обоих случаях едет с одной скоростью.
///
/// Время реальное: пан не должен замирать вместе с паузой симуляции.
pub fn key_pan(
    time: Res<Time<Real>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut query: Query<(&mut Transform, &PanCamera), With<Camera>>,
) {
    let mut dir = Vec2::ZERO;
    if keys.pressed(KeyCode::KeyA) {
        dir.x -= 1.0;
    }
    if keys.pressed(KeyCode::KeyD) {
        dir.x += 1.0;
    }
    if keys.pressed(KeyCode::KeyS) {
        dir.y -= 1.0;
    }
    if keys.pressed(KeyCode::KeyW) {
        dir.y += 1.0;
    }
    let Some(dir) = dir.try_normalize() else {
        return;
    };
    let Ok((mut transform, controller)) = query.single_mut() else {
        return;
    };

    let delta = dir * PAN_SPEED * controller.zoom_factor * time.delta_secs();
    transform.translation += delta.extend(0.0);
}

/// Состояние протяжки левой кнопкой. Решение «камера или UI» принимается один
/// раз, в кадре нажатия, и держится до отпускания: протяжка ползунка плотности
/// уводит курсор с панели, и покадровая проверка «курсор над UI» отдала бы
/// остаток протяжки камере.
///
/// `pub` вслед за [`drag_pan`]: тип стоит в её подписи (`Local`).
#[derive(Default, Clone, Copy)]
pub enum DragPan {
    #[default]
    Idle,
    /// Зажатие началось над панелью — камера в нём не участвует.
    OverUi,
    /// Зажатие началось над картой; хранится позиция курсора в прошлом кадре.
    Dragging(Vec2),
}

/// То же условием расписания — для систем, которым решение нужно на каждом
/// кадре целиком (зум колесом). Протяжка так не может: она решает один раз, в
/// кадре нажатия, и держит решение до отпускания.
///
/// `pub` ради витрины крон (`examples/demos/tree_gallery`): у неё своя панель
/// поверх сцены, и гейт у них с игрой обязан быть один — форк идиомы разошёлся
/// бы с игрой на первой же правке.
pub fn hovering_ui(hover_map: Res<HoverMap>, ui_nodes: Query<(), With<Node>>) -> bool {
    pointer_over_ui(&hover_map, &ui_nodes)
}

/// Курсор над каким-нибудь узлом `bevy_ui` (идиома из `zxc/src/input.rs`):
/// `HoverMap` собирает UI-пикинг, мировой ввод под панелью обрабатывать
/// нельзя. Читают `drag_pan`, `hovering_ui`, инспектор точки и витрина дорог.
pub fn pointer_over_ui(hover_map: &HoverMap, ui_nodes: &Query<(), With<Node>>) -> bool {
    hover_map
        .values()
        .flat_map(|pointer| pointer.keys())
        .any(|entity| ui_nodes.contains(*entity))
}

/// Пан зажатой левой кнопкой: точка мира «схвачена» курсором и движется с
/// ним один в один (по логическим px, поэтому ретина-масштаб не удваивает
/// скорость, как это делал экранный `delta` у PanCamera).
pub fn drag_pan(
    window: Single<&Window, With<PrimaryWindow>>,
    virtual_cursor: Res<VirtualCursor>,
    buttons: Res<ButtonInput<MouseButton>>,
    hover_map: Res<HoverMap>,
    ui_nodes: Query<(), With<Node>>,
    mut drag: Local<DragPan>,
    mut query: Query<(&mut Transform, &PanCamera), With<Camera>>,
) {
    if !buttons.pressed(MouseButton::Left) {
        *drag = DragPan::Idle;
        return;
    }
    let Some(cursor) = cursor_position(&window, &virtual_cursor) else {
        return;
    };
    if matches!(*drag, DragPan::Idle) {
        *drag = if pointer_over_ui(&hover_map, &ui_nodes) {
            DragPan::OverUi
        } else {
            DragPan::Dragging(cursor)
        };
        return;
    }
    let DragPan::Dragging(last) = *drag else {
        return;
    };
    let Ok((mut transform, controller)) = query.single_mut() else {
        return;
    };

    let delta = (cursor - last) * Vec2::new(1.0, -1.0) * controller.zoom_factor;
    transform.translation -= delta.extend(0.0);
    *drag = DragPan::Dragging(cursor);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Окно 1000×600 с камерой в (100, 100): полуразмер — 500×300 мировых
    /// метров на зуме 1.0.
    fn viewport(zoom: f32, screens: f32) -> Viewport {
        let mut window = Window::default();
        window.resolution.set(1000.0, 600.0);
        let camera = Transform::from_xyz(100.0, 100.0, 0.0).with_scale(Vec3::splat(zoom));
        Viewport::of(&window, &camera, screens)
    }

    #[test]
    fn the_frame_is_half_the_window_in_world_metres() {
        let view = viewport(1.0, 1.0);
        assert_eq!(view.centre, Vec2::new(100.0, 100.0));
        assert_eq!(view.half_extent, Vec2::new(500.0, 300.0));
        assert_eq!(view.zoom, 1.0);
    }

    /// Зум — метров на пиксель, поэтому на общем плане в кадр влезает больше
    /// мира, а не меньше.
    #[test]
    fn zooming_out_widens_the_frame() {
        assert_eq!(viewport(2.0, 1.0).half_extent, Vec2::new(1000.0, 600.0));
        assert_eq!(viewport(0.5, 1.0).half_extent, Vec2::new(250.0, 150.0));
    }

    #[test]
    fn the_margin_multiplies_the_frame() {
        assert_eq!(viewport(1.0, 1.2).half_extent, Vec2::new(600.0, 360.0));
    }

    /// Углы кадра — то, чем расталкивание спрашивает сетку соседей, и они
    /// обязаны согласоваться с [`Viewport::contains`], иначе выборка по
    /// прямоугольнику и отсев по точке разошлись бы на кромке.
    #[test]
    fn the_corners_agree_with_the_frame() {
        let view = viewport(1.0, 1.0);
        assert_eq!(view.min(), Vec2::new(-400.0, -200.0));
        assert_eq!(view.max(), Vec2::new(600.0, 400.0));
        assert!(view.contains(view.min()));
        assert!(view.contains(view.max()));
    }

    /// Кромка — своя: гейты писались через `<=`, и точка ровно на границе
    /// кадра обязана остаться внутри.
    #[test]
    fn the_edge_of_the_frame_counts_as_inside() {
        let view = viewport(1.0, 1.0);
        assert!(view.contains(Vec2::new(600.0, 400.0)));
        assert!(view.contains(Vec2::new(-400.0, -200.0)));
        assert!(!view.contains(Vec2::new(600.1, 100.0)));
        assert!(!view.contains(Vec2::new(100.0, 400.1)));
    }

    /// Кадр прямоугольный, а не круглый: угловой отступ по обеим осям меньше
    /// полуразмера — точка внутри, хотя до центра дальше, чем до кромки по x.
    #[test]
    fn the_frame_is_a_rectangle_not_a_circle() {
        let view = viewport(1.0, 1.0);
        assert!(view.contains(Vec2::new(590.0, 390.0)));
    }

    #[test]
    fn distance_is_measured_from_the_centre_of_the_frame() {
        let view = viewport(1.0, 1.0);
        assert_eq!(
            view.distance_from_centre_squared(Vec2::new(103.0, 104.0)),
            25.0
        );
    }

    /// Гейт колеса: курсор над узлом `bevy_ui` — зум мира не идёт, курсор над
    /// сценой — идёт. Условие общее у игры и у витрины крон, поэтому оно
    /// `pub` и проверяется здесь.
    #[test]
    fn the_wheel_is_blocked_while_the_pointer_is_over_a_ui_node() {
        use bevy::ecs::system::RunSystemOnce;
        use bevy::picking::backend::HitData;
        use bevy::picking::pointer::PointerId;

        fn hovering(over_ui: bool) -> bool {
            let mut world = World::new();
            let camera = world.spawn_empty().id();
            let hovered = if over_ui {
                world.spawn(Node::default()).id()
            } else {
                world.spawn(Transform::default()).id()
            };
            let mut hover_map = HoverMap::default();
            hover_map
                .entry(PointerId::Mouse)
                .or_default()
                .insert(hovered, HitData::new(camera, 0.0, None, None));
            world.insert_resource(hover_map);
            world
                .run_system_once(hovering_ui)
                .expect("гейт прогоняется")
        }

        assert!(hovering(true));
        assert!(!hovering(false));
    }

    /// Прогноз зума входа читает решение [`entry_decision`] — то же, что у
    /// постановки камеры. Первый вход — режим и сохранённый вид, смена города
    /// — сброс к порталу, перезагрузка того же города — текущая камера.
    #[test]
    fn the_entry_zoom_follows_the_camera_decision() {
        let saved = |zoom: f32| SavedCameraView {
            position: Some(Vec2::ZERO),
            zoom: Some(zoom),
        };
        let (tula, paris) = (City::Tula, City::Paris);

        // первый вход: сохранённый вид в режиме Save, портал — в Reset и без вида
        assert_eq!(
            next_entry_zoom(CameraPositionMode::Save, &saved(2.0), None, tula, None),
            2.0
        );
        assert_eq!(
            next_entry_zoom(CameraPositionMode::Reset, &saved(2.0), None, tula, None),
            START_ZOOM
        );
        // сохранённый зум за пределами диапазона клампится, как в start_view
        assert_eq!(
            next_entry_zoom(CameraPositionMode::Save, &saved(100.0), None, tula, None),
            MAX_ZOOM
        );
        // смена города — сброс к порталу, как бы ни стоял режим
        assert_eq!(
            next_entry_zoom(
                CameraPositionMode::Save,
                &saved(2.0),
                Some(tula),
                paris,
                Some(0.1)
            ),
            START_ZOOM
        );
        // перезагрузка того же города — камера не трогается, зум текущий
        assert_eq!(
            next_entry_zoom(
                CameraPositionMode::Save,
                &saved(2.0),
                Some(tula),
                tula,
                Some(0.1)
            ),
            0.1
        );
    }

    /// Постановка камеры по загруженному миру — решение [`entry_decision`] на
    /// настоящей системе, и позиция, и зум: первый вход в режиме Save держит
    /// сохранённый вид (в Reset — портал), смена города всегда ведёт к порталу
    /// нового города, перезагрузка того же города камеру не трогает вовсе.
    #[test]
    fn placing_the_camera_follows_the_entry_decision() {
        use bevy::ecs::system::RunSystemOnce;

        let (tula, paris) = (City::Tula, City::Paris);
        let saved_view = |position: Vec2, zoom: f32| SavedCameraView {
            position: Some(position),
            zoom: Some(zoom),
        };
        let portal = Vec2::new(-500.0, 90.0);

        let mut world = World::new();
        world.insert_resource(LastWorldCity(None));
        world.insert_resource(City::Tula);
        world.insert_resource(CameraPositionMode::Save);
        world.insert_resource(saved_view(Vec2::new(120.0, 340.0), 2.0));
        world.insert_resource(PortalPos(portal));
        world
            .spawn((pan_controller(START_ZOOM), Camera2d))
            .insert(Transform::from_xyz(11.0, 22.0, 0.0));

        // куда камеру возвращает система: позиция и зум
        fn placed(world: &mut World) -> (Vec2, f32) {
            world
                .query_filtered::<(&Transform, &PanCamera), With<Camera2d>>()
                .single(world)
                .map(|(transform, controller)| {
                    (transform.translation.truncate(), controller.zoom_factor)
                })
                .expect("камера одна")
        }

        // первый вход, Save — сохранённый вид
        world.run_system_once(place_camera_on_world_ready).unwrap();
        assert_eq!(placed(&mut world), (Vec2::new(120.0, 340.0), 2.0));
        assert_eq!(world.resource::<LastWorldCity>().0, Some(tula));

        // перезагрузка того же города — камера осталась, где стояла
        world.run_system_once(place_camera_on_world_ready).unwrap();
        assert_eq!(placed(&mut world), (Vec2::new(120.0, 340.0), 2.0));

        // смена города — портал нового города: ни сохранённый вид, ни текущая
        // камера роли не играют
        *world.resource_mut::<City>() = paris;
        world.insert_resource(saved_view(Vec2::new(9.0, 9.0), 3.0));
        world.run_system_once(place_camera_on_world_ready).unwrap();
        assert_eq!(placed(&mut world), (portal, START_ZOOM));
        assert_eq!(world.resource::<LastWorldCity>().0, Some(paris));

        // первый вход в режиме Reset — портал и стартовый зум, даже с видом
        world.resource_mut::<LastWorldCity>().0 = None;
        world.insert_resource(CameraPositionMode::Reset);
        world
            .query_filtered::<(&mut Transform, &mut PanCamera), With<Camera2d>>()
            .single_mut(&mut world)
            .map(|(mut transform, mut controller)| {
                transform.translation = Vec3::new(11.0, 22.0, 0.0);
                controller.zoom_factor = 3.0;
            })
            .expect("камера одна");
        world.run_system_once(place_camera_on_world_ready).unwrap();
        assert_eq!(placed(&mut world), (portal, START_ZOOM));
    }
}
