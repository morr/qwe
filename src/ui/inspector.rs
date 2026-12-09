//! Панель инспектора точки под телеметрией (правый верхний угол): строка
//! камеры `zoom/x/y cx/cy` — переехала сюда из телеметрии, под ней — список
//! того, что нарисовано под курсором, по семантическому индексу карты
//! (`map/inspect.rs`). В игре панель — второй ребёнок колонки правого края
//! (`ui/speed.rs`); витрина roads состояний не имеет и колонки не ставит —
//! панель стоит сама у края экрана.
//!
//! Панель — инструмент агента, правящего баги OSM: скриншот с ней несёт
//! собственные координаты (строка камеры читается `tools/shot_coords`), а
//! список находок отвечает «что здесь» без BRP-запроса. Точный ответ «какой
//! слой рисует этот пиксель» даёт `brp probe` — он же печатает список находок
//! индекса разделом отчёта.
//!
//! Моноширинный шрифт — как у телеметрии: колонки не пляшут, и OCR скрипта
//! читает строку камеры.
//!
//! Состояние панели — находки, выбор, окно списка, пины и галочка подсветки —
//! живёт отдельно от систем, в [`state`]: система лишь переводит событие в
//! операцию состояния и рисует то, что оно отвечает.

mod state;

use bevy::camera_controller::pan_camera::PanCamera;
use bevy::ecs::system::SystemParam;
use bevy::feathers::constants::{fonts, size};
use bevy::feathers::controls::FeathersCheckbox;
use bevy::feathers::font_styles::InheritableFont;
use bevy::feathers::theme::{ThemeTextColor, ThemedText};
use bevy::feathers::tokens;
use bevy::picking::hover::HoverMap;
use bevy::prelude::*;
use bevy::settings::{ReflectSettingsGroup, SettingsGroup};
use bevy::text::FontWeight;
use bevy::ui::Checked;
use bevy::ui_widgets::ValueChange;
use bevy::window::PrimaryWindow;

use super::speed::{HUD_COLUMN_WIDTH_PX, RightHudColumn};
use crate::camera::{cursor_world, drag_pan, key_pan, pointer_over_ui, zoom_to_cursor};
use crate::dev::{VirtualCursor, cursor_position};
use crate::map::WorldMap;
use crate::map::inspect::{
    InspectIndex, InspectOrigin, InspectViewport, PinnedFill, feature_shape, hit_line,
    mesh_feature, mesh_pins, pin_stripe, pinned_line,
};
use crate::map::surface::{LayerMaterials, LayerMesh, MaterialSpec, swap_layers};
use crate::map::z::{Z_INSPECTOR_HIGHLIGHT, Z_INSPECTOR_PINS};
use crate::map::{RoadStyle, TreeStyle};
use crate::prefs::PrefsExt;
use crate::ui::{GameUiRoot, UI_SCREEN_EDGE_PX_OFFSET, UiBuildSet, panel_background, ui_column};

use state::{Highlight, Inputs, InspectorState, Part, pinned_color};

/// Пересчитывать находки при сдвиге точки больше этого, м: сам запрос — одна
/// ячейка сетки, но форматирование строк на каждый кадр незачем.
const INSPECTOR_QUERY_STEP: f32 = 0.5;

#[derive(Component, Default)]
struct InspectorCameraText;

/// Контейнер списка находок — строки спавнит и убирает [`sync_hits_rows`].
#[derive(Component, Default)]
struct InspectorHitsList;

/// Одна строка находки; все такие убираются при пересчёте списка.
#[derive(Component)]
struct InspectorHitRow;

/// Контейнер блока пинов — черту и строки пинов спавнит и убирает
/// [`sync_pinned_rows`]; видимость всего блока ведёт
/// [`sync_pinned_visibility`].
#[derive(Component, Default)]
struct InspectorPinnedList;

/// Черта-разделитель и строка пина; всё это убирается при пересборке
/// блока.
#[derive(Component)]
struct InspectorPinnedRow;

/// Слой запиненного элемента на карте — помеченные сущности убирает
/// [`sync_pinned_highlights`]. Живёт всегда рядом с
/// [`InspectorHighlightMarker`] (тот держит контракт витрины `roads`:
/// `place_new` слой не сдвигает), различает их для своих систем.
#[derive(Component, Clone, Copy)]
struct InspectorPinnedMarker;

/// Галочка highlight — по ней [`sync_highlight_checked`] ставит и снимает
/// `Checked`.
#[derive(Component, Default)]
struct InspectorHighlightCheckbox;

/// Слой подсветки элемента под курсором — помеченные сущности убирает
/// [`sync_inspector_highlight`]. Публичен ради витрины `roads`: её пакетный
/// сдвиг свежих мешей (`place_new`) пропускает слой по этому маркеру — слой
/// стоит в мире сам, через `InspectOrigin` (`LayerMesh::offset`).
#[derive(Component, Clone, Copy)]
pub struct InspectorHighlightMarker;

/// Галочка «highlight» панели инспектора: подсвечивать элемент под курсором
/// на карте прозрачно-жёлтым. По умолчанию включена — и в игре, и в витрине:
/// галочка стоит у края экрана, вне всяких viewport примеров витрины, где
/// панель спрятана, — кликнуть её в витрине неоткуда, а в игре панель без
/// подсветки теряет половину смысла. Выбор запоминается между запусками
/// (группа настроек `inspector_highlight`); витрины `SettingsPlugin`'a не
/// поднимают, так что там галочка каждый раз стартует с умолчания.
///
/// `Reflect` нужен, чтобы верификация ставила её по BRP до появления UI.
#[derive(Resource, Debug, Reflect, SettingsGroup)]
#[reflect(Resource, SettingsGroup, Default)]
pub(crate) struct InspectorHighlight(pub bool);

impl Default for InspectorHighlight {
    fn default() -> Self {
        Self(true)
    }
}

/// Прозрачно-жёлтый подсветки — элемент читается сквозь слой.
const HIGHLIGHT_COLOR: Color = Color::srgba(1.0, 1.0, 0.0, 0.3);
/// Фон выделенной строки списка — тот же жёлтый, чуть гуще слоя.
const HIGHLIGHT_ROW_BG: Color = Color::srgba(1.0, 1.0, 0.0, 0.18);

/// Фон строки пина в панели — цвет её слоя, гуще, как
/// [`HIGHLIGHT_ROW_BG`] против [`HIGHLIGHT_COLOR`].
fn pinned_row_bg(color: Color) -> Color {
    let color = color.to_srgba();
    Color::srgba(color.red, color.green, color.blue, 0.18)
}

/// Отступ между списком находок и блоком пинов, px.
const PIN_GAP_PX: f32 = 8.0;
/// Черта между списком находок и пинами — нейтральная, чтобы не спорить ни
/// с жёлтым выбором, ни с цветами пинов.
const PIN_RULE_COLOR: Color = Color::srgba(1.0, 1.0, 1.0, 0.22);

/// Корень панели — по нему [`sync_inspector_visibility`] ведёт видимость в
/// витрине: панель видна, пока курсор в окне примера.
#[derive(Component, Default)]
struct InspectorRoot;

/// Панель инспектора точки. В игре ([`UiInspectorPlugin::game`]) панель —
/// `GameUiRoot`: появляется с прочим HUD на `PlayPhase::Live` и прячется при
/// смене города. Витрина `roads` ([`UiInspectorPlugin::standalone`]) состояний
/// не имеет — панель видна сразу.
#[derive(Default)]
pub struct UiInspectorPlugin {
    standalone: bool,
}

impl UiInspectorPlugin {
    /// Игровой режим: панель прячется до `PlayPhase::Live`.
    pub fn game() -> Self {
        Self { standalone: false }
    }

    /// Режим витрины: панель видна с первого кадра.
    pub fn standalone() -> Self {
        Self { standalone: true }
    }
}

impl Plugin for UiInspectorPlugin {
    fn build(&self, app: &mut App) {
        let standalone = self.standalone;
        app.init_resource::<InspectorState>()
            .init_resource::<VirtualCursor>();
        // сохранение галочки — только в игре: в витрине `SettingsPlugin`'a нет
        // (примеры конфиг игры не трогают), `track_pref` там предупреждал бы
        // об отсутствующем реестре файлов на каждый клик
        if standalone {
            app.init_resource::<InspectorHighlight>()
                .register_type::<InspectorHighlight>();
        } else {
            app.register_pref::<InspectorHighlight>();
        }
        app.add_systems(
            Startup,
            (
                move |commands: Commands,
                      assets: Res<AssetServer>,
                      column: Option<Res<RightHudColumn>>| {
                    render_inspector_ui(commands, assets, standalone, column);
                },
            )
                .in_set(UiBuildSet::Sections),
        )
        .add_systems(
            Update,
            // панель — один проход: хиты под курсором → что состояние обязано
            // услышать от мира (галочка, смена карты) → клавиши выделения →
            // синхронизация строк и подсветок. Клавиши читают то, что
            // посчитали хиты, синхронизации — то, что сделали клавиши; без
            // цепочки цикл по ]/[ и пины отрисовывались бы от хитов прошлого
            // кадра. Камерные две строки и сами хиты читают камеру, которую
            // в этом же кадре пишут zoom_to_cursor/drag_pan/key_pan, —
            // поэтому их рёбра после пан-систем
            (
                // голова прохода: набор входов, с которым сравнивают и находки,
                // и слои
                note_inputs,
                update_camera_text
                    .after(zoom_to_cursor)
                    .after(drag_pan)
                    .after(key_pan),
                update_inspector_hits
                    .after(zoom_to_cursor)
                    .after(drag_pan)
                    .after(key_pan),
                // до клавиш и рисунка: `\` и Backspace слушают галочку, а
                // пины, оставшиеся от прежней карты, не должны дожить до
                // клавиши, работающей по новой
                (apply_checkbox, apply_map_change),
                (
                    // клавиши — как все хоткеи: пока курсор в текстовом поле
                    // (сид), Backspace правит поле, а не стирает пины
                    cycle_inspector_selection_next
                        .run_if(bracket_forward_pressed)
                        .run_if(not(super::typing_in_text_input)),
                    cycle_inspector_selection_prev
                        .run_if(bracket_backward_pressed)
                        .run_if(not(super::typing_in_text_input)),
                    pin_inspector_selection
                        .run_if(backslash_pressed)
                        .run_if(not(super::typing_in_text_input)),
                    clear_inspector_pins
                        .run_if(backspace_pressed)
                        .run_if(not(super::typing_in_text_input)),
                ),
                (
                    sync_inspector_visibility,
                    sync_hits_rows,
                    sync_highlight_checked,
                    sync_pinned_rows,
                    sync_pinned_visibility,
                    sync_pinned_highlights,
                    sync_inspector_highlight,
                ),
            )
                .chain(),
        );
    }
}

/// Место панели решается здесь же. Витрина `roads` телеметрии не ставит и
/// состояний не имеет — панель сама стоит у края экрана и видна с первого
/// кадра. В игре панель — второй ребёнок колонки правого края
/// (`ui/speed.rs`): телеметрия, зазор, панель — раскладку ведёт флекс колонки,
/// а видимость её `GameUiRoot` (скрыта до `PlayPhase::Live`, прячется на
/// смене города).
fn render_inspector_ui(
    mut commands: Commands,
    assets: Res<AssetServer>,
    standalone: bool,
    column: Option<Res<RightHudColumn>>,
) {
    let mono: Handle<Font> = assets.load(fonts::MONO);
    let root = commands
        .spawn((
            Node {
                position_type: if standalone {
                    PositionType::Absolute
                } else {
                    PositionType::Relative
                },
                top: if standalone {
                    px(UI_SCREEN_EDGE_PX_OFFSET)
                } else {
                    Val::Auto
                },
                right: if standalone {
                    px(UI_SCREEN_EDGE_PX_OFFSET)
                } else {
                    Val::Auto
                },
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                row_gap: px(3.),
                // ширина телеметрии: две панели одной ширины читаются как одна связка
                width: px(HUD_COLUMN_WIDTH_PX),
                padding: UiRect {
                    top: px(10.),
                    right: px(16.),
                    bottom: px(10.),
                    left: px(16.),
                },
                ..default()
            },
            panel_background(),
            InspectorRoot,
            Name::new("inspector_ui"),
            // моноширинный: колонки строки камеры и находок не пляшут
            InheritableFont {
                font: mono.clone(),
                font_size: size::SMALL_FONT,
                weight: FontWeight::NORMAL,
            },
            children![
                (
                    Text::default(),
                    ThemeTextColor(tokens::TEXT_MAIN),
                    InspectorCameraText,
                ),
                // строки находок спавнит sync_hits_rows; контейнер несёт
                // ThemedText — без него цепочка моно-шрифта до строк не доходит
                (
                    ui_column(1.0),
                    ThemeTextColor(tokens::TEXT_DIM),
                    InspectorHitsList,
                ),
                // блок пинов (`\`): отступ, черта, строки пинов — их
                // спавнит sync_pinned_rows, видимость ведёт
                // sync_pinned_visibility; пока пинов нет, блок скрыт
                (
                    Node {
                        display: Display::None,
                        flex_direction: FlexDirection::Column,
                        row_gap: px(2.),
                        margin: UiRect {
                            top: px(PIN_GAP_PX),
                            ..default()
                        },
                        ..default()
                    },
                    ThemedText,
                    ThemeTextColor(tokens::TEXT_DIM),
                    InspectorPinnedList,
                ),
            ],
        ))
        .id();
    // чекбокс подсветки: клик пишет ресурс, Checked ведёт
    // sync_highlight_checked — и клик, и BRP-запись идут через одно место.
    // Шрифт патчится на сцену виджета, как в китах (rows.rs): перо панели —
    // тот же моно, размер — размер панели.
    let checkbox = commands
        .spawn_scene(bsn! {
            @FeathersCheckbox {
                @caption: bsn! { Text("highlight") ThemedText }
            }
            InheritableFont {
                font: {mono},
                font_size: {size::SMALL_FONT},
                weight: FontWeight::NORMAL,
            }
        })
        .observe(
            |change: On<ValueChange<bool>>, mut highlight: ResMut<InspectorHighlight>| {
                highlight.0 = change.value;
            },
        )
        .insert(InspectorHighlightCheckbox)
        .id();
    commands.entity(root).add_child(checkbox);

    // витрина стоит сама; в игре панель прячется и показывается вместе с
    // колонкой — `GameUiRoot` на корне панели теперь не нужен, видимость
    // наследуется от колонки
    if standalone {
        commands.entity(root).insert(GameUiRoot);
    } else {
        let column = column.expect("right hud column spawns in UiBuildSet::Shell, before this");
        commands.entity(column.0).add_child(root);
    }
}

/// Где стоит камера и насколько приближена. Строка нужна не игроку, а чтению
/// скриншота со стороны: по ней видно, какой кусок карты в кадре, без запроса
/// к живому миру по BRP (переехала из телеметрии `ui/speed.rs`).
///
/// Формат `0.410/2374/2703 2510/2880` — сначала камера как `zoom/x/y` (порядок
/// пермалинка slippy-карт), через пробел — точка под курсором как `x/y`.
///
/// Координаты — метры карты от юго-западного угла: мир минус [`InspectOrigin`].
/// У игры сдвига нет; витрина `roads` ставит сдвиг текущего примера (чей
/// viewport под курсором, иначе показанного), и панель говорит тем же языком,
/// что `tools/osm_near`. Зум — метры на экранный
/// пиксель, как их держит `PanCamera::zoom_factor`: меньше — ближе. Три знака,
/// а не два: по зуму `tools/shot_coords` переводит пиксели скриншота в метры,
/// и на близком зуме (0.05) второй знак давал ошибку в 10 %.
///
/// Курсор вне окна координат не даёт — вместо чисел прочерк, чтобы строка не
/// теряла хвост и не выглядела обрезанной. Над UI-панелью — тоже прочерк:
/// точка под панелью миру не адресуется, и читать её координаты — то же, что
/// панорамировать карту сквозь панель.
/// Тело строки камеры `zoom/x/y cx/cy` — вторая половина линейки
/// [`tools/shot_coords`]: его регексы CAMERA/CURSOR читают зум с тремя знаками
/// и пару координат, чтобы перевести пиксели скриншота в метры (зачем три
/// знака — в доке системы ниже). Пин — в `tests` ниже.
fn camera_line(zoom: f32, center: Vec2, cursor: Option<Vec2>) -> String {
    let cursor = match cursor {
        Some(c) => format!("{:.0}/{:.0}", c.x, c.y),
        None => "-/-".to_string(),
    };
    format!("{zoom:.3}/{:.0}/{:.0} {cursor}", center.x, center.y)
}

fn update_camera_text(
    text: Single<&mut Text, With<InspectorCameraText>>,
    camera: Single<(&Transform, &PanCamera), With<Camera2d>>,
    window: Single<&Window, With<PrimaryWindow>>,
    virtual_cursor: Res<VirtualCursor>,
    hover_map: Res<HoverMap>,
    ui_nodes: Query<(), With<Node>>,
    origin: Res<InspectOrigin>,
) {
    let (transform, controller) = camera.into_inner();
    let zoom = controller.zoom_factor;

    let cursor = match cursor_position(&window, &virtual_cursor) {
        Some(cursor) if !pointer_over_ui(&hover_map, &ui_nodes) => {
            Some(cursor_world(&window, cursor, transform, zoom) - origin.0)
        }
        _ => None,
    };

    text.into_inner().set_if_neq(Text(camera_line(
        zoom,
        transform.translation.truncate() - origin.0,
        cursor,
    )));
}

/// Входы списка находок одним параметром — идиома `LayerMaterials`: у системы
/// их восемь, и clippy считает их за лишние. Карта — `Option`: `MapData`
/// появляется только с разобранным миром, и голый `Res` внутри составного
/// параметра до неё паникует (см. комментарий у `sync_panel_counts` в
/// `ui/mod.rs`).
#[derive(SystemParam)]
struct InspectorInputs<'w> {
    map: Option<Res<'w, WorldMap>>,
    index: Res<'w, InspectIndex>,
    origin: Res<'w, InspectOrigin>,
    viewport: Res<'w, InspectViewport>,
    trees: Res<'w, TreeStyle>,
    roads: Res<'w, RoadStyle>,
}

/// Находки под курсором — из семантического индекса
/// (`map/inspect.rs::InspectIndex`), в состояние панели: сверху самый верхний
/// слой. Пересчёт — при сдвиге точки больше [`INSPECTOR_QUERY_STEP`] и при
/// любом изменении набора входов ([`Inputs`]: пересборка индекса, сдвиг витрины,
/// окно просмотра, ручки Sidewalks и Density). Курсор вне окна просмотра (витрина,
/// [`InspectViewport::Outside`]) или над UI-панелью находок не даёт — мир под
/// панелью не ищется, как и не панорамируется сквозь неё
/// (`camera.rs::pointer_over_ui`); в витрине панель в это время спрятана
/// ([`sync_inspector_visibility`]). Когда пересчитывать — решает состояние
/// ([`InspectorState::hits_stale`]): набор входов ([`note_inputs`]) уехал
/// или курсор ушёл от точки. Читают состояние строки списка
/// ([`sync_hits_rows`]) и слой подсветки ([`sync_inspector_highlight`]):
/// расчёт один, читателей двое.
fn update_inspector_hits(
    mut state: ResMut<InspectorState>,
    camera: Single<(&Transform, &PanCamera), With<Camera2d>>,
    window: Single<&Window, With<PrimaryWindow>>,
    virtual_cursor: Res<VirtualCursor>,
    hover_map: Res<HoverMap>,
    ui_nodes: Query<(), With<Node>>,
    inputs: InspectorInputs,
) {
    let InspectorInputs {
        map,
        index,
        origin,
        viewport,
        ..
    } = inputs;
    let Some(map) = map.as_deref() else {
        return;
    };
    let over_ui = pointer_over_ui(&hover_map, &ui_nodes);
    let Some(cursor) = cursor_position(&window, &virtual_cursor).filter(|_| !over_ui) else {
        // прочерк вместо чисел: курсора нет (или он над панелью — это не
        // точка карты), следующая точка — всегда дальше шага (INFINITY), так
        // что список пересчитается на её возврат
        state.cursor_gone();
        return;
    };
    let (transform, controller) = camera.into_inner();
    let point = cursor_world(&window, cursor, transform, controller.zoom_factor) - origin.0;
    if !viewport.contains(point) {
        state.cursor_gone();
        return;
    }
    // пересчёт — по набору входов целиком (пересобрался индекс, сдвинулось
    // окно витрины, перевернулись ручки Sidewalks и Density) либо по уходу
    // курсора от точки дальше шага; решает состояние
    if !state.hits_stale(point) {
        return;
    }
    let hits = if index.is_built() {
        index.hits(map, inputs.trees.density, &inputs.roads, point)
    } else {
        Vec::new()
    };
    state.hits_at(point, hits);
}

/// Набор входов панели — в состояние, в голове прохода: находки и слои этого
/// кадра сравнивают с ним то, на чём работали. Единственное место панели,
/// где читается change detection ресурсов. Индекс значением не сравнить —
/// адаптер считает его пересборки (`Local` живёт, пока жив мир; при смене
/// города состояние и так свежее).
fn note_inputs(
    inputs: InspectorInputs,
    mut index_generation: Local<u64>,
    mut state: ResMut<InspectorState>,
) {
    *index_generation += u64::from(inputs.index.is_changed());
    let InspectorInputs {
        index: _,
        map: _,
        origin,
        viewport,
        trees,
        roads,
    } = inputs;
    state.note_inputs(Inputs {
        index: *index_generation,
        origin: origin.0,
        viewport: *viewport,
        roads: *roads,
        tree_density: trees.density,
    });
}

/// Галочка подсветки — ресурс настроек (клик по чекбоксу, BRP, сохранённое
/// значение); рабочее значение несёт состояние. Перенос стоит в начале
/// прохода панели, так что клавиши и рисунок того же кадра видят новое
/// значение.
fn apply_checkbox(highlight: Res<InspectorHighlight>, mut state: ResMut<InspectorState>) {
    state.set_enabled(highlight.0);
}

/// Новая карта (`WorldMap` сменилась: другой город, витрина показала другой
/// пример, пересобрался набор деревьев) — состояние стирает пины: их находки
/// указывали в старую карту.
fn apply_map_change(map: Option<Res<WorldMap>>, mut state: ResMut<InspectorState>) {
    if map.as_ref().is_some_and(|map| map.is_changed()) {
        state.map_changed();
    }
}

/// Скобки листают выбор находок: `]` — вперёд, `[` — назад.
fn bracket_forward_pressed(keys: Res<ButtonInput<KeyCode>>) -> bool {
    keys.just_pressed(KeyCode::BracketRight)
}

/// См. [`bracket_forward_pressed`].
fn bracket_backward_pressed(keys: Res<ButtonInput<KeyCode>>) -> bool {
    keys.just_pressed(KeyCode::BracketLeft)
}

/// `]` — шаг выбора вперёд ([`InspectorState::select_next`]): верхняя →
/// следующая → … → снова верхняя.
fn cycle_inspector_selection_next(mut state: ResMut<InspectorState>) {
    state.select_next();
}

/// `[` — шаг выбора назад ([`InspectorState::select_prev`]): верхняя →
/// последняя.
fn cycle_inspector_selection_prev(mut state: ResMut<InspectorState>) {
    state.select_prev();
}

/// `\` — клавиша пина ([`pin_inspector_selection`]).
fn backslash_pressed(keys: Res<ButtonInput<KeyCode>>) -> bool {
    keys.just_pressed(KeyCode::Backslash)
}

/// Backspace — клавиша сброса пинов ([`clear_inspector_pins`]).
fn backspace_pressed(keys: Res<ButtonInput<KeyCode>>) -> bool {
    keys.just_pressed(KeyCode::Backspace)
}

/// `\` ставит пин на выбранную находку или снимает с неё же
/// ([`InspectorState::toggle_pin`]).
fn pin_inspector_selection(mut state: ResMut<InspectorState>) {
    state.toggle_pin();
}

/// Backspace стирает все пины ([`InspectorState::clear_pins`]).
fn clear_inspector_pins(mut state: ResMut<InspectorState>) {
    state.clear_pins();
}

/// Панель видна, только пока курсор внутри окна просмотра — гейт уже посчитан
/// в состоянии (`InspectorState::cursor_on_map`). Игра окон не знает
/// ([`InspectViewport::Whole`]) — система молчит, панелью ведёт видимость
/// колонки правого края (её `GameUiRoot` и `show_game_ui` в `ui/mod.rs`).
fn sync_inspector_visibility(
    viewport: Res<InspectViewport>,
    state: Res<InspectorState>,
    mut root: Single<&mut Visibility, With<InspectorRoot>>,
) {
    if matches!(*viewport, InspectViewport::Whole) {
        return;
    }
    let shown = state.cursor_on_map();
    root.set_if_neq(if shown {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
}

/// Строки находок — то, что отвечает состояние ([`InspectorState::rows`]):
/// окно видимых строк (оно едет за выбором, чтобы выбранная всегда была
/// видна) и хвост `+N more` от конца окна; выбранная строка (листают скобки
/// `]`/`[`) несёт жёлтый фон — тот элемент, чью форму рисует слой подсветки.
/// Пусто (курсора нет, карта не разобрана) — прочерк. Перерисовка — когда
/// ушёл счётчик списка: строки пересоздаются на каждую его смену, их ≤13,
/// спавн узлов дешевле сравнения содержимого.
fn sync_hits_rows(
    mut commands: Commands,
    state: Res<InspectorState>,
    mut drawn: Local<Option<u64>>,
    list: Single<Entity, With<InspectorHitsList>>,
    rows: Query<Entity, With<InspectorHitRow>>,
) {
    let revision = state.revision(Part::List);
    if *drawn == Some(revision) {
        return;
    }
    *drawn = Some(revision);
    for row in rows.iter() {
        commands.entity(row).despawn();
    }
    let list = list.into_inner();
    let shown = state.rows();
    if shown.hits.is_empty() {
        spawn_hit_row(&mut commands, list, "-".to_string(), false);
        return;
    }
    for (ordinal, hit) in shown.hits.iter().enumerate() {
        spawn_hit_row(
            &mut commands,
            list,
            hit_line(hit),
            ordinal == shown.selected,
        );
    }
    if shown.more > 0 {
        spawn_hit_row(&mut commands, list, format!("+{} more", shown.more), false);
    }
}

/// Строка списка: свои `Node` + `Text` на одном узле — контейнер списка уже
/// несёт `ThemedText`, так что цепочка моно-шрифта не рвётся.
fn spawn_hit_row(commands: &mut Commands, parent: Entity, text: String, highlighted: bool) {
    let mut row = commands.spawn((
        Node {
            padding: UiRect {
                left: px(4.),
                right: px(4.),
                ..default()
            },
            ..default()
        },
        Text::new(text),
        ThemedText,
        ThemeTextColor(tokens::TEXT_DIM),
        InspectorHitRow,
    ));
    if highlighted {
        row.insert(BackgroundColor(HIGHLIGHT_ROW_BG));
    }
    let row = row.id();
    commands.entity(parent).add_child(row);
}

/// Блок пинов: черта-разделитель, затем по строке на пин — той же
/// геометрии, что строки находок, с фоном своего цвета ([`PIN_COLORS`]).
/// Строки ведут `p` вместо `z` ([`pinned_line`]): `tools/shot_coords`
/// собирает только `z …` строки, так что пин не смешается с находками под
/// курсором и не станет «выбранной строкой» его отчёта.
fn sync_pinned_rows(
    mut commands: Commands,
    state: Res<InspectorState>,
    mut drawn: Local<Option<u64>>,
    list: Single<Entity, With<InspectorPinnedList>>,
    rows: Query<Entity, With<InspectorPinnedRow>>,
) {
    let revision = state.revision(Part::Pins);
    if *drawn == Some(revision) {
        return;
    }
    *drawn = Some(revision);
    for row in rows.iter() {
        commands.entity(row).despawn();
    }
    let list = list.into_inner();
    if state.pins().is_empty() {
        return;
    }
    let rule = commands
        .spawn((
            Node {
                width: percent(100.),
                height: px(1.),
                ..default()
            },
            BackgroundColor(PIN_RULE_COLOR),
            InspectorPinnedRow,
        ))
        .id();
    commands.entity(list).add_child(rule);
    for entry in state.pins() {
        let row = commands
            .spawn((
                Node {
                    padding: UiRect {
                        left: px(4.),
                        right: px(4.),
                        ..default()
                    },
                    ..default()
                },
                Text::new(pinned_line(&entry.hit)),
                ThemedText,
                ThemeTextColor(tokens::TEXT_DIM),
                BackgroundColor(pinned_row_bg(pinned_color(entry.color))),
                InspectorPinnedRow,
            ))
            .id();
        commands.entity(list).add_child(row);
    }
}

/// Блок пинов виден, только когда состояние отвечает, что пины показывают
/// (`InspectorState::shown_pins`): галочка стоит и есть что показывать — пин
/// — часть подсветки, без неё панель и клавиша молчат.
fn sync_pinned_visibility(
    state: Res<InspectorState>,
    mut drawn: Local<Option<u64>>,
    mut node: Single<&mut Node, With<InspectorPinnedList>>,
) {
    let revision = state.revision(Part::ShownPins);
    if *drawn == Some(revision) {
        return;
    }
    *drawn = Some(revision);
    let shown = state.shown_pins().is_some_and(|pins| !pins.is_empty());
    let display = if shown { Display::Flex } else { Display::None };
    if node.display != display {
        node.display = display;
    }
}

/// `Checked` галочки ведёт ресурс: клик пишет его обсёрвером, BRP — напрямую,
/// система приводит виджет к ресурсу в обе стороны.
fn sync_highlight_checked(
    enabled: Res<InspectorHighlight>,
    checkbox: Query<Entity, With<InspectorHighlightCheckbox>>,
    mut commands: Commands,
) {
    if !enabled.is_changed() {
        return;
    }
    for entity in checkbox.iter() {
        if enabled.0 {
            commands.entity(entity).insert_if_new(Checked);
        } else {
            commands.entity(entity).remove::<Checked>();
        }
    }
}

/// Входы слоя подсветки одним параметром — идиома `LayerMaterials`: у системы
/// их девять, и clippy считает их за лишние. Слоя двое — под курсором и
/// запиненный, — запросы разводят их маркерами: у подсветки запрос без
/// маркера пина, у пинов только с ним.
#[derive(SystemParam)]
struct HighlightLayer<'w, 's> {
    commands: Commands<'w, 's>,
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: LayerMaterials<'w>,
    index: Res<'w, InspectIndex>,
    origin: Res<'w, InspectOrigin>,
    viewport: Res<'w, InspectViewport>,
    camera: Single<'w, 's, &'static PanCamera, With<Camera2d>>,
    overlay: Query<
        'w,
        's,
        Entity,
        (
            With<InspectorHighlightMarker>,
            Without<InspectorPinnedMarker>,
        ),
    >,
    pinned_overlay: Query<'w, 's, Entity, With<InspectorPinnedMarker>>,
}

/// Слой подсветки элемента под курсором (галочка `InspectorHighlight`): форма
/// выбранной находки (листают скобки `]`/`[`), а если она запинена —
/// штриховкой «жёлтый + цвет пина»: своей подсветкой запиненный элемент уже
/// обладает, и жёлтая заливка поверх неё не читалась бы. Штриховка — тот же
/// [`mesh_pins`] с двумя одинаковыми заливками: обе целиком уходят в
/// «перекрытие» и режутся попарно. Положенная формой оверлеев
/// (`map::surface::swap_layers`): прежние сущности маркера убрать, новый
/// слой — если есть что показывать.
/// `spawn_layers` ставит слою `DespawnOnExit`. Despawn из `Update` через
/// команды здесь законен, как и у оверлеев: убираются только свои меченые
/// сущности.
///
/// Находки приходят готовые из состояния панели — расчёт один на панель, и
/// оно же говорит, что подсвечивать ([`InspectorState::highlight`]):
/// **выбранную** находку (листают скобки `]`/`[`), не обязательно верхнюю, а
/// если она запинена — с цветом её пина. Пересборка — при смене того, что
/// состояние отвечает (выбор, пин выбранной, галочка), при любом изменении
/// набора входов ([`Inputs`] — пересборка индекса меняет формы кусков, сдвиг и
/// окно витрины двигают и режут слой: он стоит в мире на «карта + сдвиг», и
/// на новом сдвиге старый стоит не там, в окно другого примера вылезать нельзя
/// ([`InspectViewport::clip`]), даже если сам объект больше окна) и когда зум
/// сдвинул ширину полос штриховки (`drawn` хранит её вместе с подсветкой и
/// набором входов): пока курсор ходит по одному зданию, слой не трогается.
fn sync_inspector_highlight(
    state: Res<InspectorState>,
    map: Option<Res<WorldMap>>,
    roads: Res<RoadStyle>,
    layer: HighlightLayer,
    mut drawn: Local<(Option<Highlight>, f32, Inputs)>,
) {
    let HighlightLayer {
        mut commands,
        mut meshes,
        materials,
        index,
        origin,
        viewport,
        camera,
        overlay,
        pinned_overlay: _,
    } = layer;
    let highlight = state.highlight();
    // типовой кадр: галочка снята (или ничего не выбрано) и слоя нет — работы ноль
    if highlight.is_none() && drawn.0.is_none() {
        return;
    }
    let stripe = pin_stripe(camera.zoom_factor);
    if *drawn == (highlight, stripe, state.inputs()) {
        return;
    }
    *drawn = (highlight, stripe, state.inputs());
    let layer = highlight.and_then(|highlight| {
        let map = map.as_ref()?;
        let shapes = feature_shape(&index, map, &roads, highlight.feature)?;
        let mut builder = match highlight.pin {
            // запинен: штриховка «жёлтый + цвет пина» на всей форме
            Some(color_index) => mesh_pins(
                &[
                    PinnedFill {
                        shapes: shapes.clone(),
                        color: HIGHLIGHT_COLOR.to_linear(),
                    },
                    PinnedFill {
                        shapes,
                        color: pinned_color(color_index).to_linear(),
                    },
                ],
                stripe,
                0.0,
            ),
            None => mesh_feature(&shapes, HIGHLIGHT_COLOR.to_linear()),
        };
        if let Some(window) = viewport.clip() {
            builder.clip_to_rect(window.min, window.max);
        }
        Some(
            LayerMesh::new(
                builder,
                Z_INSPECTOR_HIGHLIGHT,
                "inspector_highlight",
                MaterialSpec::Blend,
            )
            .offset(origin.0),
        )
    });
    swap_layers(
        &mut commands,
        &mut meshes,
        &materials,
        layer,
        InspectorHighlightMarker,
        &overlay,
    );
}

/// Слои запиненных элементов (клавиша `\` при включённой галочке highlight):
/// все пины одним мешем ([`mesh_pins`]) — каждый своим цветом
/// ([`pinned_color`]), в перекрытиях штриховка 45° с чередованием цветов
/// пары, полосы одной толщины на глаз ([`pin_stripe`] от зума). Слой, в
/// отличие от подсветки под курсором, курсора не слушает: пересчёт находок и
/// уход мыши его не трогают — он перерисовывается только при смене самого
/// набора пинов и галочки (их несёт состояние), при любом изменении набора
/// входов ([`Inputs`] — перекройка дорог меняет формы) и когда зум сдвинул
/// ширину полосы (см. `last_stripe`). Пины смена карты стирает —
/// [`apply_map_change`].
fn sync_pinned_highlights(
    state: Res<InspectorState>,
    map: Option<Res<WorldMap>>,
    roads: Res<RoadStyle>,
    layer: HighlightLayer,
    mut drawn: Local<(usize, Option<u64>, Inputs)>,
    mut last_stripe: Local<f32>,
) {
    let HighlightLayer {
        mut commands,
        mut meshes,
        materials,
        index,
        origin,
        viewport,
        camera,
        overlay: _,
        pinned_overlay,
    } = layer;
    let revision = state.revision(Part::ShownPins);
    let stripe = pin_stripe(camera.zoom_factor);
    // зум уехал на заметную долю — полосы другой толщины, меш перестроить
    let stripe_shifted = (*last_stripe - stripe).abs() > stripe * 0.02;
    // типовой кадр: галочка выключена и слоёв нет — работы ноль
    if state.shown_pins().is_none() && drawn.0 == 0 {
        return;
    }
    // слой стоит, пока те же пины при том же наборе входов и полосы той же
    // толщины
    if drawn.1 == Some(revision) && drawn.2 == state.inputs() && !stripe_shifted {
        return;
    }
    drawn.1 = Some(revision);
    drawn.2 = state.inputs();
    *last_stripe = stripe;
    // галочку сняли — слои спрятать; сами пины остаются
    let layer = state.shown_pins().and_then(|pins| {
        let map = map.as_ref()?;
        let fills: Vec<PinnedFill> = pins
            .iter()
            .filter_map(|entry| {
                feature_shape(&index, map, &roads, entry.hit.feature).map(|shapes| PinnedFill {
                    shapes,
                    color: pinned_color(entry.color).to_linear(),
                })
            })
            .collect();
        let mut builder = mesh_pins(&fills, stripe, stripe * 0.25);
        if let Some(window) = viewport.clip() {
            builder.clip_to_rect(window.min, window.max);
        }
        Some(
            LayerMesh::new(
                builder,
                Z_INSPECTOR_PINS,
                "inspector_pins",
                MaterialSpec::Blend,
            )
            .offset(origin.0),
        )
    });
    let pinned_layer = layer.is_some();
    swap_layers(
        &mut commands,
        &mut meshes,
        &materials,
        layer,
        (InspectorHighlightMarker, InspectorPinnedMarker),
        &pinned_overlay,
    );
    drawn.0 = usize::from(pinned_layer);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Точный пин строки камеры: её читает `tools/shot_coords` (регексы
    /// CAMERA/CURSOR), зум с тремя знаками — его линейка перевода пикселей в
    /// метры. Поменял формат — перемерь регексы скрипта и подправь пин одним
    /// изменением.
    #[test]
    fn the_camera_line_holds_the_shot_coords_ruler() {
        assert_eq!(
            camera_line(
                0.110,
                Vec2::new(2374.0, 2703.0),
                Some(Vec2::new(2510.0, 2880.0)),
            ),
            "0.110/2374/2703 2510/2880"
        );
        // курсор вне окна или над панелью — прочерк, хвост строки не пропадает
        assert_eq!(
            camera_line(0.110, Vec2::new(2374.0, 2703.0), None),
            "0.110/2374/2703 -/-"
        );
    }
}
