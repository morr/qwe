//! Витрина пересечений дорог: типовые узлы города — крестовины, Т и Y,
//! кольца, переход широкой в узкую, въезд во двор — колонкой, один под другим.
//!
//! **Пример здесь — данные OSM, а не геометрия.** Каждый узел — срез
//! настоящей выгрузки Overpass, нарезанный при запуске из кеша города
//! (`qwe_osm_loader::crop`), и проходит тот же путь, что карта в игре: игровая
//! сборка (`map::osm::assemble`) со всеми её проходами (дома с тротуаров,
//! кварталы к дорогам, стоянки до проездов, карманы земли) → `MapData` →
//! игровые `mesh_*` → игровые `spawn_*`. Своей геометрии
//! у витрины нет вовсе, так что на одном перекрёстке виден весь процесс «данные
//! OSM → рендер», и любую его стадию можно потрогать: выгрузить срез файлом
//! (`ROADS_DUMP`), положить замороженным, поправить и нажать `F5`. Что такое
//! пример и откуда берётся его адрес — в [`samples`].
//!
//! **Координаты под примером — игровые.** Вырезка проецируется проекцией своего
//! города, поэтому разобранный узел стоит в тех же метрах карты, что и в игре
//! (`brp cam x y` приведёт к нему же), а в колонку его ставит сдвиг уже
//! собранных слоёв. Сдвиг делается **после** спавна и по факту появления меша
//! ([`place_new`]), а не параметром сборки: так слои кладут игровые двери
//! (`spawn_road_meshes`, `spawn_building_meshes`, `spawn_tree_meshes`) как есть,
//! без варианта «со смещением» у каждой. Отсюда же сборка по примеру на кадр —
//! между спавном и сдвигом должно быть ясно, чей это меш.
//!
//! Срез шире видимого окна (`samples::CROP_MARGIN`), а собранные слои режутся по окну
//! (`MeshBuilder::clip_to_rect`): обрезанные концы дорог, тупиковые разрывы
//! разметки на них и половины теней остаются за кадром, а в окне узел выглядит
//! так же, как посреди города. Резать обязательно, маской поверх не обойтись:
//! окна стоят встык, и поле одного примера иначе ложится в окно соседа.
//!
//! Слои — те, что видны на перекрёстке: поверхности (со стоянками и их
//! разметкой), дороги, дома, ограды, рельсы, деревья. Трамвай и промзона в игре
//! по умолчанию выключены, вагоны стоят только на станционных путях — их здесь
//! нет. **Машин по умолчанию нет нарочно**: витрина про полотно и узел, а ряд
//! у бордюра закрывает ровно их — кромку, радиус примыкания, разметку у
//! перекрёстка; `ROADS_CARS=1` кладёт их, когда проверяется сам ряд.
//! Ступени зума взяты ближние: три десятка окон по сотне метров — не город,
//! экономить тут нечего.
//!
//! Пример не трогает конфиг игры: ни `PrefsPlugin`, ни `MapPlugin` — `City`,
//! `RoadStyle` и ручки формы `RoadShapeKnobs` здесь обычные ресурсы с игровыми
//! дефолтами.
//! Ползунки формы доезжают до примеров после паузы (`settle_road_shape`), как
//! в игре; осевшая ширина полосы уходит в разбор аргументом (`ParseKnobs`),
//! так что пример с другой шириной разобран заново, а не растянут.
//!
//! ```text
//! cargo run --example roads
//! ```
//!
//! | клавиша | что делает |
//! |---|---|
//! | колесо | зум к точке под курсором |
//! | ЛКМ-перетаскивание, `WASD` | панорама |
//! | `↑` `↓` | к соседнему примеру |
//! | `F5` | перечитать кеш города и нарезать срезы заново |
//!
//! `ROADS_DUMP=папка` — выгрузить туда каждый срез файлом (замороженный срез
//! для `data/<город>/`);
//! `ROADS_SHOT=путь.png` — снять витрину в текстуру (без панелей) и выйти;
//! `ROADS_SHOT_SCALE=2` — снять её вдвое крупнее окна (тот же кадр, чётче);
//! `ROADS_SHOTS=манифест.json` — список кадров за один запуск:
//! `[{"path":"….png","at":[x,y],"half":30,"scale":2}, …]` (`half` по умолчанию
//! 40, `scale` — 1); окна строятся по одному, каждое снимается крупным планом —
//! «до/после» обхода без перезапуска на каждый кадр (запуск стоит ~100 с,
//! кадр списка — пару секунд);
//! `ROADS_SAMPLE=N` ставит камеру на пример N (с единицы) крупным планом;
//! `ROADS_AT=x,y[,half]` — вместо колонки одно окно вокруг точки в метрах
//! карты (полуразмер по умолчанию 40 м): место из отчёта, не пример манифеста;
//! `ROADS_CITY=<slug>` (`berlin`, `paris`…) открывает витрину на этом городе —
//! для автоснимка не Тулы;
//! `ROADS_NETWORK=1` открывает витрину с оверлеем сети (строка `Network` панели);
//! `ROADS_CONTOURS=1` — с оверлеем контуров OSM (строка `Contours`): оси и
//! контуры до доводочных проходов разбора поверх отрисовки;
//! `ROADS_RUTS=1` — с оверлеем линий колеи (строка `Ruts`): оси полос с
//! линиями колёс и траектории узлов;
//! `ROADS_RAW=parse|draw` — сырой OSM (строка `Raw OSM`, `RawOsmKnobs`): без
//! доводочных проходов разбора, а с `draw` — и без достроек отрисовки;
//! `ROADS_CARS=1` кладёт в примеры и слой припаркованных машин (`full` — на
//! каждое разрешённое место, число — своя занятость ряда);
//! `ROADS_TRAM=1` — и слой трамвая (в игре он выключен по умолчанию).
//!
//! Витрина слушает BRP на порту из `BRP_PORT` (как игра, `dev::brp_port`):
//! `brp probe <x> <y>` отвечает и слоями в точке, и признаками
//! (`features at the point (semantic index)`); инспектор точки — панель в
//! правом верхнем углу — показывает то же под курсором. Каждый пример — свой
//! viewport, и координаты — метры **карты того примера, чей viewport под
//! курсором** (`sync_hover_viewport` ведёт `InspectOrigin` и
//! `InspectViewport`), а когда курсор между окнами — показанного: и панель,
//! и проба вычитают один и тот же сдвиг, и ответ понимает `tools/osm_near`.
//! Панель видна, только пока курсор внутри чьего-то окна; подсветка
//! выделяемого рисуется в границах своего окна, даже если объект больше.

mod overlay;
mod panel;
mod samples;
#[path = "../gallery_shot.rs"]
mod shot;

use bevy::asset::RenderAssetUsages;
use bevy::camera_controller::pan_camera::{PanCamera, PanCameraPlugin};
use bevy::feathers::constants::fonts;
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::input::common_conditions::input_just_pressed;
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;
use bevy::remote::http::RemoteHttpPlugin;
use bevy::sprite::Anchor;
use bevy::sprite_render::Material2dPlugin;
use bevy::text::TextBounds;
use bevy::window::PrimaryWindow;
use qwe::camera::{
    cursor_world, drag_pan, hovering_ui, key_pan, pan_controller, pointer_over_ui, zoom_to_cursor,
};
use qwe::city::City;
use qwe::dev::DevPlugin;
use qwe::map::buildings::material::{RoofMaterial, init_roof_material};
use qwe::map::buildings::{
    BuildingPlan, BuildingZoomBucket, mesh_buildings, spawn_building_meshes,
};
use qwe::map::inspect::{InspectOrigin, InspectPlugin, InspectViewport};
use qwe::map::meshing::build_mesh;
use qwe::map::osm::assemble::assemble_response;
use qwe::map::osm::raw_osm::RawOsmKnobs;
use qwe::map::surface::{
    LayerMesh, SurfaceMaterial, init_flat_materials, init_surface_materials,
    retune_surface_materials, retunes_on, spawn_layers,
};
use qwe::map::trees::{
    ConiferField, ConiferNoiseStyle, CrownMaterial, CrownParams, TreeCompose, TreeMaterials,
    TreeRowStyle, TreeStyle, TreeZoomBucket, init_crown_material, mesh_trees, resample_field,
    spawn_tree_meshes,
};
use qwe::map::{
    BuildingHeightMode, DrawnPieces, FenceZoomBucket, GROUND_COLOR, PaintMaterial, ParkingLayout,
    RailZoomBucket, RoadBuild, RoadPaintStyle, RoadShapeKnobs, RoadShapeOnMap, RoadStyle,
    RoofStyle, SunOnMap, SurfaceStyle, TramStyle, TramZoomBucket, VergeZoomBucket, WorldMap,
    apply_sun, build_roads, mesh_fences, mesh_map_cars, mesh_rails, mesh_surfaces, mesh_tram,
    mesh_tree_row_band, set_lane_width, settle_road_shape, spawn_road_meshes, spawn_road_paint,
};
use qwe::ui::knob::AddKnobsExt;
use qwe::ui::{
    InspectorHighlightMarker, PANEL_WIDTH_PX, UI_SCREEN_EDGE_PX_OFFSET, UiInspectorPlugin,
    sync_city_label,
};
use qwe_osm::meshing::MeshBuilder;
use qwe_osm::model::ParseKnobs;
use serde::Deserialize;

use crate::overlay::Overlays;
use crate::panel::{StatusLine, spawn_panel};
use crate::samples::Sample;
use crate::shot::{ShotFrameDone, ShotHold, ShotRequest, auto_shot, request_shot};

/// Переменная окружения, по которой витрина кладёт и слой машин.
const CARS_ENV: &str = "ROADS_CARS";
/// Переменная окружения, по которой витрина кладёт и слой трамвая.
const TRAM_ENV: &str = "ROADS_TRAM";

const WINDOW_WIDTH: f32 = 1500.0;
const WINDOW_HEIGHT: f32 = 950.0;

/// Мировой размер пикселя шрифта: `Text2d` меряет кегль в пикселях, сцена — в
/// метрах.
const TEXT_SCALE: f32 = 0.25;
const TITLE_FONT: f32 = 34.0;
const BODY_FONT: f32 = 22.0;
/// Зазор между окнами соседних примеров и между окном и его подписью, м.
const GAP: f32 = 30.0;
/// Высота, которую занимает подпись примера (заголовок, адрес, заметка и три
/// строки стадий), м — с запасом на перенос длинной заметки.
const CAPTION_HEIGHT: f32 = 110.0;
/// Ширина колонки подписей слева от окон, м.
const CAPTION_WIDTH: f32 = 220.0;
/// Поля вокруг кадра при стартовом зуме, доля его размера.
const VIEW_MARGIN: f32 = 1.05;

/// Рамки окон и подписи лежат над всем, что рисует карта (кроны — `Z_TREE` 20).
const Z_FRAME: f32 = 30.0;
const Z_CAPTION: f32 = 31.0;
const FRAME_WIDTH: f32 = 0.6;

const INK: Color = Color::srgb(0.14, 0.16, 0.20);
const INK_DIM: Color = Color::srgb(0.34, 0.36, 0.40);

/// Всё, что витрина положила в мир и уберёт при пересборке: сдвинутые слои
/// карты, рамки окон, подписи. У слоёв карты метка заодно значит «уже сдвинут».
#[derive(Component)]
struct Placed;

/// Метка слоёв, которые витрина кладёт общим `spawn_layers` сама (поверхности,
/// ограды, рельсы, полоса аллей): своей игровой метки пересборки им
/// здесь не нужно — пересобирается витрина целиком.
#[derive(Component, Clone, Copy)]
struct SampleLayer;

/// Очередь сборки: примеры города, их места в колонке и сколько уже собрано.
#[derive(Resource, Default)]
struct Gallery {
    samples: Vec<Sample>,
    /// Центр окна каждого примера в мире витрины.
    slots: Vec<Vec2>,
    built: usize,
    /// Сдвиг для мешей, заспавненных в этом кадре: из игровых координат
    /// примера — в его место в колонке.
    pending_shift: Option<Vec2>,
    /// Какой пример показан ([`frame_sample`]): камера стоит на его окне,
    /// проба слоёв при пустом курсоре говорит его метрами.
    framed: Option<usize>,
    /// Какой пример под курсором ([`sync_hover_viewport`]): его viewport —
    /// панель инспектора с её координатами и подсветкой; `None` — курсор
    /// между окнами, панель спрятана, «текущий» пример — показанный.
    hovered: Option<usize>,
}

impl Gallery {
    fn max_half(&self) -> f32 {
        self.samples
            .iter()
            .map(|sample| sample.half)
            .fold(0.0, f32::max)
    }
}

/// Переменная окружения списка кадров ([`ShotList`]).
const SHOTS_ENV: &str = "ROADS_SHOTS";

/// Один кадр манифеста [`ShotList`]: где стоит окно и куда положить снимок.
/// `at` — метры карты (игровые координаты карточки или отчёта), `half` по
/// умолчанию [`samples::AT_HALF`], `scale` — 1.
#[derive(Deserialize)]
struct ShotEntry {
    path: String,
    at: [f32; 2],
    half: Option<f32>,
    scale: Option<f32>,
}

/// Список кадров одного запуска ([`read_shot_list`]): `index` — окно, которое
/// строит `reload` прямо сейчас; правка `index` (`on_shot_frame_done`) и есть
/// сигнал пересборки для следующего кадра.
#[derive(Resource)]
struct ShotList {
    entries: Vec<ShotEntry>,
    index: usize,
}

impl ShotList {
    /// Окно текущего кадра; `None` — список исчерпан.
    fn entry(&self) -> Option<&ShotEntry> {
        self.entries.get(self.index)
    }
}

/// Прочитать манифест списка кадров и поставить маркер «не выходить после
/// первого снимка» ([`ShotHold`]). Ошибки — паникой: запуск, не снявший ни
/// одного кадра из-за опечатки в манифесте, должен падать loudly, а не
/// закрываться «успешно» с пустой папкой.
fn read_shot_list(mut commands: Commands) {
    let Ok(manifest) = std::env::var(SHOTS_ENV) else {
        return;
    };
    assert!(
        std::env::var_os("ROADS_SHOT").is_none(),
        "{SHOTS_ENV} и ROADS_SHOT вместе не задаются — список или один кадр"
    );
    let text = std::fs::read_to_string(&manifest)
        .unwrap_or_else(|error| panic!("{SHOTS_ENV}={manifest}: {error}"));
    let entries: Vec<ShotEntry> = serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("{SHOTS_ENV}={manifest}: {error}"));
    assert!(!entries.is_empty(), "{SHOTS_ENV}={manifest}: список пуст");
    info!("roads: {} кадров из {manifest}", entries.len());
    commands.insert_resource(ShotList { entries, index: 0 });
    commands.insert_resource(ShotHold);
}

/// Кадр записан — окно списка вперёд, заказ снимка долой. Правка `index`
/// зажигает `resource_exists_and_changed::<ShotList>` — следующей пересборкой
/// `reload`
/// возьмёт новое окно; за исчерпанным списком (`entry() == None`) `reload`
/// уходит, ничего не трогая, а выход заказывает [`drive_shot_list`].
fn on_shot_frame_done(
    _event: On<ShotFrameDone>,
    mut commands: Commands,
    mut list: ResMut<ShotList>,
) {
    commands.remove_resource::<ShotRequest>();
    list.index += 1;
    let left = list.entries.len().saturating_sub(list.index);
    info!("roads: кадр записан, осталось {left}");
}

/// Двигатель списка: окно кадра построено и готово — заказать снимок; список
/// исчерпан — выйти. Пересборку окна делает `reload` по правке `index`, сам
/// снимок — общий цикл `auto_shot`.
fn drive_shot_list(
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
    list: Option<Res<ShotList>>,
    request: Option<Res<ShotRequest>>,
    gallery: Res<Gallery>,
) {
    let Some(list) = list else {
        return;
    };
    let Some(entry) = list.entry() else {
        exit.write(AppExit::Success);
        return;
    };
    if request.is_some() || !gallery_is_ready(&gallery) {
        return; // снимок в цикле или окно ещё строится
    }
    info!(
        "roads: кадр {} из {} — {}",
        list.index + 1,
        list.entries.len(),
        entry.path
    );
    commands.insert_resource(ShotRequest::new(
        entry.path.clone(),
        entry.scale.unwrap_or(1.0),
    ));
}

fn main() {
    // тот же контракт, что у игры (`src/main.rs`): свой порт из BRP_PORT,
    // занятый явно заданный валит запуск
    let port = qwe::dev::brp_port();
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "qwe roads — типовые пересечения: данные OSM → рендер".to_string(),
                    resolution: (WINDOW_WIDTH as u32, WINDOW_HEIGHT as u32).into(),
                    ..default()
                }),
                ..default()
            })
            .set(bevy::log::LogPlugin {
                // `roads=info` — свои строки витрины: цена чтения кеша и
                // `geo` примера, добавленного по `at`
                level: bevy::log::Level::INFO,
                filter: "warn,qwe=warn,roads=info".to_string(),
                ..default()
            }),
    )
    .add_plugins(PanCameraPlugin)
    .add_plugins(Material2dPlugin::<SurfaceMaterial>::default())
    .add_plugins(Material2dPlugin::<PaintMaterial>::default())
    .add_plugins(Material2dPlugin::<RoofMaterial>::default())
    .add_plugins(Material2dPlugin::<CrownMaterial>::default())
    .add_plugins(qwe::ui::PanelWidgetsPlugin)
    .add_plugins(qwe::ui::QuitOnEscPlugin)
    .add_plugins(qwe::ui::AgentBadgePlugin)
    // инспектор точки: панель под курсором и семантический индекс
    // (`map/inspect.rs`); `DevPlugin` даёт пробу слоёв по BRP
    .add_plugins((InspectPlugin, DevPlugin, UiInspectorPlugin::standalone()))
    .insert_resource(start_city())
    .init_resource::<RoadStyle>()
    .init_resource::<RoadShapeKnobs>()
    .init_resource::<RoadShapeOnMap>()
    .init_resource::<RoadPaintStyle>()
    .init_resource::<RoofStyle>()
    .init_resource::<SurfaceStyle>()
    .init_resource::<SunOnMap>()
    .init_resource::<Gallery>()
    .init_resource::<Overlays>()
    // входы пробы слоёв (`dev.rs::on_probe_layers`), которых у игры ставит
    // `MapPlugin`: ступени — те, что витрина и рисует (ближние)
    .init_resource::<TreeStyle>()
    .insert_resource(BuildingHeightMode::default())
    .insert_resource(RailZoomBucket::at(0))
    .insert_resource(FenceZoomBucket::at(0))
    .insert_resource(VergeZoomBucket::for_zoom(0.0))
    .insert_resource(start_raw())
    // подписи строк стиля ведёт кит — по разу на ресурс, как в игре
    .add_knobs::<RoadStyle>()
    .add_knobs::<RoadShapeKnobs>()
    .add_knobs::<RoadPaintStyle>()
    .add_knobs::<Overlays>()
    .add_knobs::<RawOsmKnobs>()
    .insert_resource(ClearColor(GROUND_COLOR))
    .add_systems(
        Startup,
        (
            spawn_camera,
            // солнце — до кровельного материала: его юниформ `light`
            // пишется один раз на всё приложение
            (apply_sun, (init_roof_material, init_crown_material)).chain(),
            init_surface_materials,
            init_flat_materials,
            spawn_panel,
            request_shot("ROADS_SHOT"),
            read_shot_list,
        ),
    )
    .add_observer(on_shot_frame_done)
    .add_systems(
        Update,
        (
            // колесо над панелью принадлежит панели: тот же гейт, что у
            // игры, — ввод, адресованный UI, в мир не идёт
            zoom_to_cursor.run_if(not(hovering_ui)),
            // протяжка решает «камера или панель» сама, в кадре нажатия
            (drag_pan, key_pan),
            step_to_neighbour,
            sync_city_label.run_if(resource_changed::<City>),
            // форма — после паузы, как в игре; ширина полосы — в глобаль
            // краски и колеи раньше, чем её прочтут материалы
            settle_road_shape,
            apply_lane_width.run_if(resource_changed::<RoadShapeOnMap>),
            // краска и колея — юниформы, как в игре: слои не пересобираются
            retune_surface_materials
                .run_if(retunes_on().or_else(resource_changed::<RoadShapeOnMap>)),
            // на первом кадре оба ресурса числятся изменёнными — первая
            // сборка идёт той же дорогой, что и всякая следующая. Список
            // кадров приезжает той же правкой: `index` двинулся — окно
            // следующего кадра
            reload.run_if(
                resource_changed::<City>
                    .or_else(resource_changed::<RoadStyle>)
                    .or_else(resource_changed::<RoadShapeOnMap>)
                    .or_else(resource_changed::<Overlays>)
                    .or_else(resource_changed::<RawOsmKnobs>)
                    // список есть только под ROADS_SHOTS, resource_changed
                    // падает на отсутствии ресурса
                    .or_else(resource_exists_and_changed::<ShotList>)
                    .or_else(input_just_pressed(KeyCode::F5)),
            ),
            build_next,
            place_new,
            sync_hover_viewport,
            sync_current_map,
            // счёт кадров снимка идёт с кадра, когда собраны и сдвинуты все
            // примеры: собираются они по одному на кадр, и на общем
            // `SHOT_FRAME` поздние ещё не стояли в колонке
            auto_shot.run_if(resource_exists::<ShotRequest>.and_then(gallery_ready)),
            drive_shot_list,
        )
            .chain(),
    );

    // BRP — по тому же порту, что у игры; занятый явно заданный порт валит
    // запуск (см. `dev::brp_port`). `RemotePlugin` до `RemoteHttpPlugin`:
    // первый держит `BrpSender`, без него HTTP-сервер падает на первом кадре
    if let Some(port) = port {
        app.add_plugins((
            bevy::remote::RemotePlugin::default(),
            RemoteHttpPlugin::default().with_port(port),
        ));
    }
    // Порт в окружении задаёт только агент — такой запуск помечен в углу экрана
    if std::env::var_os("BRP_PORT").is_some() {
        app.insert_resource(qwe::ui::AgentBrpSession);
    }

    app.run();
}

/// Режим сырого OSM, с которым открывается витрина: `ROADS_RAW=parse|draw`,
/// иначе выключен. Строка `Raw OSM` панели листает его дальше.
fn start_raw() -> RawOsmKnobs {
    raw_from_value(std::env::var("ROADS_RAW").ok().as_deref())
}

/// Уровень сырого OSM по значению `ROADS_RAW`: переменной нет — выключен,
/// нераспознанное слово — паникой, по правилу опечатки манифеста
/// ([`read_shot_list`]): запуск должен падать loudly, а не снимать кадры
/// «успешно» без заказанного режима.
fn raw_from_value(value: Option<&str>) -> RawOsmKnobs {
    let Some(word) = value else {
        return RawOsmKnobs::default();
    };
    RawOsmKnobs::from_word(word)
        .unwrap_or_else(|| panic!("ROADS_RAW={word}: ожидалось off|parse|draw"))
}

/// Город, с которого открывается витрина: `ROADS_CITY`, иначе игровой
/// дефолт.
fn start_city() -> City {
    city_from_slug(std::env::var("ROADS_CITY").ok().as_deref())
}

/// Город по значению `ROADS_CITY`: переменной нет — игровой дефолт,
/// неизвестный slug — паникой, по правилу опечатки манифеста
/// ([`read_shot_list`]): автоснимок не Тулы должен падать loudly на
/// опечатке, а не снимать Тулу «успешно».
fn city_from_slug(requested: Option<&str>) -> City {
    let Some(slug) = requested else {
        return City::default();
    };
    City::ALL
        .into_iter()
        .find(|city| slug == city.slug())
        .unwrap_or_else(|| {
            let known = City::ALL.map(City::slug);
            panic!(
                "ROADS_CITY={slug}: такого города нет (доступны: {})",
                known.join(", ")
            )
        })
}

/// Полоса окна, занятая панелью: отступ от края, сама панель и такой же зазор.
fn panel_span() -> f32 {
    PANEL_WIDTH_PX + 2.0 * UI_SCREEN_EDGE_PX_OFFSET
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            near: -1000.0,
            far: 1000.0,
            ..OrthographicProjection::default_2d()
        }),
        // сглаживание кромок, как у камеры игры (`post::Antialias`)
        Msaa::Sample4,
        // контроллер и всё движение — игровые: пределы зума, колесо к курсору,
        // WASD и протяжка в экранной скорости (`camera::key_pan`/`drag_pan`)
        pan_controller(1.0),
    ));
}

/// Камера на пример: окно с подписью по ширине свободной части экрана — или,
/// крупным планом, одно окно по высоте. Сдвиг [`InspectOrigin`] не ставит:
/// его ведёт [`sync_hover_viewport`] — под курсором, иначе этот пример.
fn frame_sample(
    gallery: &mut Gallery,
    index: usize,
    close_up: bool,
    window: &Window,
    camera: &mut (Mut<Transform>, Mut<PanCamera>),
) {
    let Some(slot) = gallery.slots.get(index) else {
        return;
    };
    gallery.framed = Some(index);
    let viewport_width = window.width() - panel_span();
    let (centre, zoom) = if close_up {
        let half = gallery.samples[index].half;
        (
            *slot,
            2.0 * half * VIEW_MARGIN / window.height().min(viewport_width),
        )
    } else {
        // подписи стоят слева от окон
        let left = -GAP - CAPTION_WIDTH;
        // справа от окна — эталонный снимок того же размера
        let right = 4.0 * gallery.max_half() + GAP;
        let zoom = (right - left) * VIEW_MARGIN / viewport_width;
        // верх окна — у верха экрана: колонка читается сверху вниз
        let top = slot.y + gallery.samples[index].half + GAP;
        (
            Vec2::new((left + right) / 2.0, top - window.height() * zoom / 2.0),
            zoom,
        )
    };
    // свободная часть экрана лежит правее его центра на полполосы панели
    let centre = centre - Vec2::new(panel_span() / 2.0 * zoom, 0.0);
    camera.0.translation = centre.extend(0.0);
    camera.0.scale = Vec3::splat(zoom);
    camera.1.zoom_factor = zoom;
}

/// `↑`/`↓` — к соседнему примеру: колонка длинная, а панорамой её листать долго.
fn step_to_neighbour(
    keys: Res<ButtonInput<KeyCode>>,
    mut gallery: ResMut<Gallery>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut camera: Single<(&mut Transform, &mut PanCamera)>,
) {
    let step = match (
        keys.just_pressed(KeyCode::ArrowDown),
        keys.just_pressed(KeyCode::ArrowUp),
    ) {
        (true, false) => 1,
        (false, true) => -1,
        _ => return,
    };
    // текущий — тот, чьё окно ближе всего к верхней трети экрана
    let zoom = camera.0.scale.x;
    let eye = camera.0.translation.y + window.height() * zoom / 6.0;
    let Some(current) = (0..gallery.slots.len()).min_by(|a, b| {
        (gallery.slots[*a].y - eye)
            .abs()
            .total_cmp(&(gallery.slots[*b].y - eye).abs())
    }) else {
        return;
    };
    let next = (current as i32 + step).clamp(0, gallery.slots.len() as i32 - 1) as usize;
    frame_sample(&mut gallery, next, false, &window, &mut camera);
}

/// Пересборка витрины: убрать всё положенное, перечитать примеры города с
/// диска, разложить колонку, положить рамки окон. Сами примеры собирает
/// [`build_next`] — по одному на кадр.
// Параметров двенадцать, и все настоящие: разовая пересборка трогает и мир,
// и камеру, и строку панели — то же исключение, что у `map::spawn::spawn_map`
#[allow(clippy::too_many_arguments)]
fn reload(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut images: ResMut<Assets<Image>>,
    assets: Res<AssetServer>,
    city: Res<City>,
    mut gallery: ResMut<Gallery>,
    mut status: Single<&mut Text, With<StatusLine>>,
    placed: Query<Entity, With<Placed>>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut camera: Single<(&mut Transform, &mut PanCamera)>,
    list: Option<Res<ShotList>>,
) {
    // окно кадра списка — вместо разового окна и колонки манифеста. Список
    // исчерпан — пересобирать нечего: выход уже заказан (`drive_shot_list`)
    let list_window = list.as_ref().is_some_and(|list| list.entry().is_some());
    let forced = match &list {
        Some(list) => match list.entry() {
            Some(entry) => Some(samples::one_off(
                entry.at,
                entry.half.unwrap_or(samples::AT_HALF),
            )),
            None => return,
        },
        None => None,
    };

    for entity in &placed {
        commands.entity(entity).despawn();
    }
    *gallery = Gallery::default();

    match samples::load(*city, forced) {
        Ok(samples) => gallery.samples = samples,
        Err(reason) => {
            status.0 = reason.clone();
            commands.spawn((
                Placed,
                Text2d::new(reason),
                caption_font(&assets, TITLE_FONT),
                TextColor(INK),
                Transform::from_xyz(0.0, 0.0, Z_CAPTION).with_scale(Vec3::splat(TEXT_SCALE)),
            ));
            let camera = &mut *camera;
            camera.0.translation = Vec3::ZERO;
            camera.0.scale = Vec3::splat(0.4);
            camera.1.zoom_factor = 0.4;
            return;
        }
    }

    // колонка: окна одно под другим, по центру x = 0
    let mut top = 0.0;
    gallery.slots = gallery
        .samples
        .iter()
        .map(|sample| {
            // левый край у всех окон общий, x = 0: подпись стоит вплотную к окну
            let slot = Vec2::new(sample.half, top - sample.half);
            // строка не ниже своей подписи: у малого окна текст длиннее окна
            top -= (2.0 * sample.half).max(CAPTION_HEIGHT) + GAP;
            slot
        })
        .collect();

    commands.spawn((
        Placed,
        Mesh2d(meshes.add(build_mesh(frames(&gallery)))),
        MeshMaterial2d(materials.add(Color::WHITE)),
        Transform::from_xyz(0.0, 0.0, Z_FRAME),
        Name::new("roads_frames"),
    ));

    // эталон — снимок того же окна с Яндекс Карт, справа от рендера
    for (sample, slot) in gallery.samples.iter().zip(&gallery.slots) {
        let Some(image) = sample.reference.as_deref().and_then(load_reference) else {
            continue;
        };
        commands.spawn((
            Placed,
            Sprite {
                image: images.add(image),
                custom_size: Some(Vec2::splat(2.0 * sample.half)),
                ..default()
            },
            Transform::from_translation(reference_centre(sample, *slot).extend(Z_FRAME - 1.0)),
            Name::new("roads_reference"),
        ));
    }

    // камеру переставляют смена города и новое окно списка кадров; правка
    // стиля камеру не трогает: сравнивать стыки надо на том же месте. Окно
    // списка всегда крупным планом — оно и построено ради кадра
    let reframing = city.is_changed()
        || list
            .as_ref()
            .is_some_and(|list| list.is_changed() && list.entry().is_some());
    if reframing {
        let requested = std::env::var("ROADS_SAMPLE")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|number| (1..=gallery.samples.len()).contains(number));
        let close_up = requested.is_some() || list_window;
        frame_sample(
            &mut gallery,
            requested.map_or(0, |number| number - 1),
            close_up,
            &window,
            &mut camera,
        );
    }
}

/// Рамки окон. Сами слои за окно не выходят — их режет [`build_next`], — а без
/// рамки фактурная земля окна и плоский фон сходятся едва заметной ступенью,
/// которая читается как дефект.
fn frames(gallery: &Gallery) -> MeshBuilder {
    let mut builder = MeshBuilder::default();
    let ink = INK_DIM.to_linear();
    let mut frame = |centre: Vec2, half: f32| {
        let (min, max) = (centre - half, centre + half);
        let w = FRAME_WIDTH;
        builder.push_rect(min - w, Vec2::new(max.x + w, min.y), ink);
        builder.push_rect(Vec2::new(min.x - w, max.y), max + w, ink);
        builder.push_rect(min - w, Vec2::new(min.x, max.y + w), ink);
        builder.push_rect(Vec2::new(max.x, min.y - w), max + w, ink);
    };
    for (sample, slot) in gallery.samples.iter().zip(&gallery.slots) {
        frame(*slot, sample.half);
        if sample.reference.is_some() {
            frame(reference_centre(sample, *slot), sample.half);
        }
    }
    builder
}

/// Центр эталонного снимка: справа от окна примера, того же размера — охват у
/// них один, так что узел стоит в обоих квадратах на одном месте.
fn reference_centre(sample: &Sample, slot: Vec2) -> Vec2 {
    slot + Vec2::new(2.0 * sample.half + GAP, 0.0)
}

/// Снимок Яндекс Карт с диска — спрайтом в метрах окна. Мимо `AssetServer`:
/// файл лежит в `data/<город>/` витрины, вне `assets/`, куда сервер не ходит.
fn load_reference(path: &std::path::Path) -> Option<Image> {
    let bytes = std::fs::read(path).ok()?;
    Image::from_buffer(
        &bytes,
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::linear(),
        RenderAssetUsages::RENDER_WORLD,
    )
    .inspect_err(|error| warn!("{}: {error}", path.display()))
    .ok()
}

/// Ширина полосы — в глобаль, которую читают краска и колея асфальта; разбор
/// примеров получает её аргументом (`ParseKnobs`) из той же осевшей ручки, и
/// `reload` по этой же правке соберёт их заново.
fn apply_lane_width(shape: Res<RoadShapeOnMap>) {
    set_lane_width(shape.shape().lane_width());
}

/// Следующий пример очереди: срез OSM → игровой `parse` → игровые `mesh_*`
/// → игровые `spawn_*`. Порядок слоёв и их входы — те же, что у
/// `map::spawn::spawn_map` и цепочки `rebuild_*` за ним.
#[allow(clippy::too_many_arguments)]
fn build_next(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: TreeMaterials,
    assets: Res<AssetServer>,
    city: Res<City>,
    road_style: Res<RoadStyle>,
    road_shape: Res<RoadShapeOnMap>,
    overlay: Res<Overlays>,
    raw: Res<RawOsmKnobs>,
    mut gallery: ResMut<Gallery>,
    mut status: Single<&mut Text, With<StatusLine>>,
) {
    let index = gallery.built;
    let Some(sample) = gallery.samples.get(index) else {
        return;
    };
    let slot = gallery.slots[index];
    let started = std::time::Instant::now();

    // форма — осевшей ручки, как у игры (разбор читает из неё ширину полосы);
    // навтайл витрина не переключает, двери она не рисует; сырой OSM — строки
    // `Raw OSM`
    let knobs = ParseKnobs {
        shape: road_shape.shape(),
        raw: (*raw).into(),
        ..ParseKnobs::default()
    };
    // карта мира — как в игре: с посаженными деревьями и собранным набором.
    // Витрина собирает карту синхронно, вне потока загрузки, — потому и сажает
    // здесь же, под стилями по умолчанию
    let map = WorldMap::planted(
        assemble_response(&sample.osm, &city.extract(), knobs),
        city.extract().bounds().size(),
        TreeCompose::default(),
    );
    let parsed = started.elapsed();

    // Всякий слой режется окном примера (в игровых координатах — до сдвига):
    // окна стоят в колонке встык, а слой рисует и за окном — хвост дороги, дом
    // на краю среза целиком, квад земли во всю карту. Необрезанное ложилось
    // в окно соседа: дом чужого перекрёстка посреди проспекта.
    let (window_min, window_max) = (sample.at - sample.half, sample.at + sample.half);
    let clip = |mut layers: Vec<LayerMesh>| {
        for layer in &mut layers {
            layer.builder.clip_to_rect(window_min, window_max);
        }
        layers
    };

    // раскладка стоянок — вход поверхностям: по ней рисуется разметка мест
    let layout = ParkingLayout::new(&map);
    let (surfaces, _) = mesh_surfaces(&map, &layout);
    spawn_layers(
        &mut commands,
        &mut meshes,
        &materials.layers,
        clip(surfaces),
        SampleLayer,
    );

    // ближняя ступень обочин — витрина смотрит на детали улицы, дальняя ей
    // не нужна; её ступень и стоит в тегах слоёв (`zoom::LodStep`)
    let verge = VergeZoomBucket::for_zoom(0.0);
    let RoadBuild {
        layers: road_layers,
        paint: mut road_paint,
        report: road_report,
        ruts,
        tram: tram_tracks,
        pieces: road_pieces,
    } = build_roads(&map, *road_style, road_shape.shape(), verge);
    // отрисованные куски — ресурсом: семантический индекс витрины отвечает
    // ими так же, как в игре
    commands.insert_resource(DrawnPieces(road_pieces));
    let road_layers = clip(road_layers);
    // краска едет отдельно, со своими тегами (`RoadBuild::paint`), — режется
    // тем же окном и спавнится своим спавном (`spawn_road_paint`)
    for layer in &mut road_paint {
        layer.mesh.builder.clip_to_rect(window_min, window_max);
    }
    let road_line = road_report.to_string();
    spawn_road_meshes(
        &mut commands,
        &mut meshes,
        &materials.layers,
        (road_layers, road_report),
        verge.index,
        true,
    );
    spawn_road_paint(&mut commands, &mut meshes, &materials.layers, road_paint);

    // машины — по заказу: витрина про дороги, и ряд у бордюра закрывает то,
    // на что она смотрит, но у дворов и карманов он и есть предмет проверки
    if std::env::var_os(CARS_ENV).is_some() {
        // `ROADS_CARS=0.3` — своя занятость ряда (`1` — умолчание игры,
        // `full` — каждое разрешённое место)
        let occupancy = std::env::var(CARS_ENV)
            .ok()
            .and_then(|value| match value.as_str() {
                "full" => Some(1.0),
                "1" => None,
                other => other.parse::<f32>().ok(),
            });
        let (cars, _) = mesh_map_cars(&map, &road_shape.shape(), &layout, occupancy);
        spawn_layers(
            &mut commands,
            &mut meshes,
            &materials.layers,
            clip(cars),
            SampleLayer,
        );
    }

    if overlay.network {
        spawn_layers(
            &mut commands,
            &mut meshes,
            &materials.layers,
            clip(vec![qwe::map::mesh_network_overlay(&map)]),
            SampleLayer,
        );
    }
    if overlay.ruts {
        spawn_layers(
            &mut commands,
            &mut meshes,
            &materials.layers,
            clip(vec![qwe::map::mesh_rut_overlay(
                &ruts,
                road_shape.shape().lane_width(),
            )]),
            SampleLayer,
        );
    }
    if overlay.contours {
        spawn_layers(
            &mut commands,
            &mut meshes,
            &materials.layers,
            clip(vec![qwe::map::mesh_osm_contours(&map.osm_contours)]),
            SampleLayer,
        );
    }

    let plan = BuildingPlan {
        mode: BuildingHeightMode::default(),
        bucket: BuildingZoomBucket::at(0),
        shadows: true,
    };
    let (mut buildings, building_report) = mesh_buildings(plan, &map.buildings, &map.roads);
    buildings.layers = clip(buildings.layers);
    buildings.shadows = clip(buildings.shadows);
    spawn_building_meshes(
        &mut commands,
        &mut meshes,
        &materials.layers,
        (buildings, building_report),
    );

    // трамвай — по заказу, как в игре (там он выключен по умолчанию): синяя
    // линия поверх полотна нужна, когда проверяется сам путь. Пути — те, что
    // сборка дорог уложила по нарисованной улице, как у `tram::rebuild_tram`
    if std::env::var_os(TRAM_ENV).is_some() {
        let (tram, _) = mesh_tram(
            TramZoomBucket::at(0),
            &TramStyle { visible: true },
            &tram_tracks.0,
        );
        spawn_layers(
            &mut commands,
            &mut meshes,
            &materials.layers,
            clip(tram),
            SampleLayer,
        );
    }

    let (fences, _) = mesh_fences(FenceZoomBucket::at(0), &map.fences, &map.roads);
    let (rails, _) = mesh_rails(RailZoomBucket::at(0), &map.rails);
    let tree_rows = mesh_tree_row_band(&map.tree_rows, &TreeRowStyle::default());
    for layers in [fences, rails, tree_rows] {
        spawn_layers(
            &mut commands,
            &mut meshes,
            &materials.layers,
            clip(layers),
            SampleLayer,
        );
    }

    // порода кроны читается с поля хвои — оно считается по посаженным
    // деревьям, как в `trees::build_conifer_field`
    let tree_style = TreeStyle::default();
    let mut field = ConiferField::default();
    let planted = map.trees.set();
    resample_field(
        &mut field,
        planted,
        &tree_style,
        &ConiferNoiseStyle::default(),
    );
    // ближняя ступень: витрина смотрит на перекрёсток вблизи
    let (mut trees, tree_report) =
        mesh_trees(&tree_style, &CrownParams::default(), planted, &field);
    // на ближней ступени крона — сущность, а не часть слоя: её не режут, а
    // оставляют по центру. Свес за окно — метры, до соседнего окна `GAP`.
    // Слитые куски дальних ступеней (здесь их нет) режутся, как всякий слой
    trees
        .crowns
        .retain(|crown| crown.at.cmpge(window_min).all() && crown.at.cmple(window_max).all());
    for layer in trees.merged.iter_mut().chain(&mut trees.shadows) {
        layer.layer.builder.clip_to_rect(window_min, window_max);
    }
    spawn_tree_meshes(
        &mut commands,
        &mut meshes,
        &mut materials,
        TreeZoomBucket::at(0),
        (trees, tree_report),
    );

    spawn_caption(
        &mut commands,
        &assets,
        index,
        sample,
        slot,
        &format!(
            "OSM: {} way, {} node, {} relation  →  MapData: {} дорог, {} дорожных узлов, {} площадей дорог, {} домов, {} стоянок, {} деревьев\n\
             разбор {:.0?}, сборка слоёв {:.0?}\n{road_line}",
            sample.elements[1],
            sample.elements[0],
            sample.elements[2],
            map.roads.len(),
            map.road_nodes.len(),
            map.road_areas.len(),
            map.buildings.len(),
            map.parking.len(),
            planted.len(),
            parsed,
            started.elapsed() - parsed,
        ),
    );

    let shift = slot - sample.at;
    gallery.pending_shift = Some(shift);
    gallery.built += 1;
    status.0 = format!("собрано {} из {}", gallery.built, gallery.samples.len());
}

/// Viewport под курсором — каждый пример своё окно (`slot ± half`), и панель
/// инспектора с подсветкой живут в координатах того, чьё окно под курсором.
/// Курсор внутри окна: [`InspectOrigin`] получает сдвиг **его** карты,
/// [`InspectViewport`] — само окно; курсор между окнами или над панелью
/// (`camera.rs::pointer_over_ui` — мир под UI не ищется): панель спрятана
/// ([`InspectViewport::Outside`]), а сдвиг остаётся у показанного примера —
/// проба (`brp probe`) и без курсора говорит метрами того, что в кадре.
/// Пишет и `Gallery::hovered` — по нему [`sync_current_map`] держит `MapData`
/// текущего примера. Изменения ресурсами, не каждый кадр: панель пересчитывает
/// находки на каждую смену сдвига.
fn sync_hover_viewport(
    mut gallery: ResMut<Gallery>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Transform, &PanCamera), With<Camera2d>>,
    hover_map: Res<HoverMap>,
    ui_nodes: Query<(), With<Node>>,
    mut origin: ResMut<InspectOrigin>,
    mut viewport: ResMut<InspectViewport>,
) {
    let over_ui = pointer_over_ui(&hover_map, &ui_nodes);
    let hovered = if over_ui {
        None
    } else {
        window.cursor_position().and_then(|cursor| {
            let (transform, controller) = camera.into_inner();
            let world = cursor_world(&window, cursor, transform, controller.zoom_factor);
            gallery
                .samples
                .iter()
                .zip(&gallery.slots)
                .position(|(sample, slot)| {
                    Rect::from_corners(*slot - sample.half, *slot + sample.half).contains(world)
                })
        })
    };
    gallery.hovered = hovered;

    let current = hovered.or(gallery.framed);
    let shift = current.map_or(Vec2::ZERO, |index| {
        gallery.slots[index] - gallery.samples[index].at
    });
    origin.set_if_neq(InspectOrigin(shift));
    let next = hovered.map_or(InspectViewport::Outside, |index| {
        let sample = &gallery.samples[index];
        InspectViewport::Inside(Rect::from_corners(
            sample.at - sample.half,
            sample.at + sample.half,
        ))
    });
    viewport.set_if_neq(next);
}

/// Карта **текущего** примера — ресурсом: по ней живёт семантический индекс
/// инспектора (`InspectPlugin`) и пересборка слоёв пробы
/// (`dev.rs::on_probe_layers`). Текущий — тот, чей viewport под курсором
/// ([`sync_hover_viewport`]), иначе показанный ([`frame_sample`]); примеры
/// строит [`build_next`] по одному на кадр. Перепарс по смене текущего —
/// десятки миллисекунд, сама навигация дороже. Без этой системы в ресурсе
/// оставалась бы карта последнего **построенного** примера, и проба
/// проверяла бы чужое место.
fn sync_current_map(
    mut commands: Commands,
    gallery: Res<Gallery>,
    city: Res<City>,
    road_shape: Res<RoadShapeOnMap>,
    raw: Res<RawOsmKnobs>,
    mut synced: Local<Option<usize>>,
) {
    let current = gallery.hovered.or(gallery.framed);
    if current == *synced {
        return;
    }
    *synced = current;
    let Some(index) = current else {
        return;
    };
    let Some(sample) = gallery.samples.get(index) else {
        return;
    };
    let knobs = ParseKnobs {
        shape: road_shape.shape(),
        raw: (*raw).into(),
        ..ParseKnobs::default()
    };
    commands.insert_resource(WorldMap::planted(
        assemble_response(&sample.osm, &city.extract(), knobs),
        city.extract().bounds().size(),
        TreeCompose::default(),
    ));
}

/// Сдвиг только что заспавненных слоёв примера на его место в колонке. Ловит
/// всякий новый меш без метки [`Placed`] — поэтому своё (рамки) витрина кладёт
/// уже с меткой, а примеры собирает по одному на кадр. Слой подсветки
/// инспектора мимо: пакетный сдвиг одноразовый и позже спавна слоя, слой
/// ставит себя сам через [`InspectOrigin`].
fn place_new(
    mut commands: Commands,
    mut gallery: ResMut<Gallery>,
    mut fresh: Query<
        (Entity, &mut Transform),
        (
            Added<Mesh2d>,
            Without<Placed>,
            Without<InspectorHighlightMarker>,
        ),
    >,
) {
    let Some(shift) = gallery.pending_shift.take() else {
        return;
    };
    for (entity, mut transform) in &mut fresh {
        transform.translation += shift.extend(0.0);
        commands.entity(entity).insert(Placed);
    }
}

/// Витрина готова к снимку: все примеры собраны и сдвинуты на свои места.
/// Пустой список (манифест не прочитан) тоже готов — снимается сообщение.
fn gallery_ready(gallery: Res<Gallery>) -> bool {
    gallery_is_ready(&gallery)
}

/// Чистая половина [`gallery_ready`]: ей пользуется и [`drive_shot_list`], у
/// которого `Gallery` уже в руках.
fn gallery_is_ready(gallery: &Gallery) -> bool {
    gallery.built == gallery.samples.len() && gallery.pending_shift.is_none()
}

/// Подпись слева от окна: вид пересечения, полный адрес, игровые координаты,
/// на что смотреть — и три строки о том, что вышло из каждой стадии.
fn spawn_caption(
    commands: &mut Commands,
    assets: &AssetServer,
    index: usize,
    sample: &Sample,
    slot: Vec2,
    stages: &str,
) {
    let left = -GAP - CAPTION_WIDTH;
    let top = slot.y + sample.half;
    let bounds = TextBounds::new_horizontal(CAPTION_WIDTH / TEXT_SCALE);
    let mut line = |text: String, size: f32, color: Color, drop: f32| {
        commands.spawn((
            Placed,
            Text2d::new(text),
            caption_font(assets, size),
            TextColor(color),
            bounds,
            Anchor::TOP_LEFT,
            Transform::from_translation(Vec2::new(left, top - drop).extend(Z_CAPTION))
                .with_scale(Vec3::splat(TEXT_SCALE)),
        ));
    };
    line(
        format!("{}. {}", index + 1, sample.title),
        TITLE_FONT,
        INK,
        0.0,
    );
    line(
        format!(
            "{}\nигровые координаты: x {:.0}, y {:.0}  ·  окно {:.0} × {:.0} м\n\n{}",
            sample.address,
            sample.at.x,
            sample.at.y,
            2.0 * sample.half,
            2.0 * sample.half,
            sample.note,
        ),
        BODY_FONT,
        INK,
        14.0,
    );
    line(
        format!("{}\n{stages}", sample.source),
        BODY_FONT * 0.8,
        INK_DIM,
        78.0,
    );
}

/// Подпись шрифтом панелей игры: во встроенном шрифте bevy кириллицы нет.
fn caption_font(assets: &AssetServer, size: f32) -> TextFont {
    TextFont {
        font: assets.load::<Font>(fonts::REGULAR).into(),
        font_size: FontSize::Px(size),
        ..default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Опечатка в `ROADS_CITY` — паника, а не тихо открытая Тула: переменная
    /// ведёт автоснимок, а он обязан падать loudly на опечатке.
    #[test]
    fn a_misspelled_city_slug_panics_instead_of_silently_opening_tula() {
        assert_eq!(city_from_slug(Some("berlin")), City::Berlin);
        assert_eq!(city_from_slug(None), City::default());
        assert!(std::panic::catch_unwind(|| city_from_slug(Some("berln"))).is_err());
    }

    /// Опечатка в `ROADS_RAW` — паника, а не тихо выключенный режим.
    #[test]
    fn a_misspelled_raw_word_panics_instead_of_silently_turning_it_off() {
        assert_eq!(raw_from_value(Some("parse")), RawOsmKnobs::Parse);
        assert_eq!(raw_from_value(None), RawOsmKnobs::Off);
        assert!(std::panic::catch_unwind(|| raw_from_value(Some("pars"))).is_err());
    }
}
