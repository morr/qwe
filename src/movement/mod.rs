mod components;
mod destination;
/// Порядковый ключ пешки нужен уже и за пределами движения: им разрывает
/// ничью поиск ближайшего в `SpatialGrid`.
pub(crate) mod order;
mod pathfinding;
/// Дверь записи позиции пешки: переезды (шаг, телепорт, толчок) и сетки видов.
mod position;
mod separation;
mod step;
mod systems;
#[cfg(test)]
mod tests;
mod wander;

use bevy::app::RunFixedMainLoop;
use bevy::input::common_conditions::input_just_pressed;
use bevy::prelude::*;

pub use self::components::{
    BodyScale, Movable, MovableReachedDestinationEvent, MovableState, MovableStateMovingTag,
    NeedsWanderTarget, PathfindingRequest, PathfindingTask, RequestedAt, RetireAt, UrgentPath,
    strip_movement,
};
pub use self::position::{PawnGrids, PreviousSimPosition, SimPosition};
// дверь записи позиции — собственность движения: соседние модули пишут ею
// (`human/lod.rs`, `demon/behavior.rs`), но в публичный API крейта она не
// выходит — интеграционный тест строит пешку бандлом, а не переездом
pub use self::destination::{
    CLAIM_SEARCH_MAX, CLAIM_SEARCH_METERS, CLAIM_SEARCH_MIN, CLAIM_SEARCH_STEP, DestinationClaim,
    DestinationClaims, SlotLab, SlotMatching, SlotSearch, assign_destination_slots, claim_batch,
    slot_side, slot_side_with_slack, slot_target,
};
pub use self::pathfinding::{
    QueuedWander, dispatch_pathfinding_requests, on_pathfinding_request_added,
    on_pathfinding_request_removed, on_urgent_path_added, on_urgent_path_removed, waits_for_camera,
};
pub(crate) use self::position::{DeferredRelocations, PawnEdit};
// зум-половина правила видимости — только для внутренних читателей (LOD
// людей), заявлять её публичным API движение не готово
pub(crate) use self::pathfinding::shows_whole_city;
pub use self::separation::{
    SEPARATION_LEFT_SHARE, SEPARATION_LEFT_SHARE_MAX, SEPARATION_LEFT_SHARE_MIN,
    SEPARATION_LEFT_SHARE_STEP, SEPARATION_PASS_SQUEEZE, SEPARATION_PASS_SQUEEZE_MAX,
    SEPARATION_PASS_SQUEEZE_MIN, SEPARATION_PASS_SQUEEZE_STEP, SeparationBlock,
    SeparationExperiments, SeparationHolds, SeparationLab, SeparationStats, SeparationSteer,
    SeparationStyle, demon_radius, separation_allowed_by_mode, separation_cell, separation_runs,
};
pub use self::step::{StepModifiers, StepOutcome, StepTuning, step_along_path};
pub use self::systems::{DrawMovePaths, MOVEPATH_ARROW_TIP, MOVEPATH_COLOR};
pub use self::wander::{
    assert_ready_to_pick, clamp_to_map, heading_towards, point_in_cone, request_wander_path,
};
use crate::determinism::{DeterminismPlugin, SimPipeline};
use crate::loading::AppState;
use crate::prefs::PrefsExt;
use crate::tick_stage::TickStage;

pub use self::pathfinding::dispatch_pathfinding_requests_deterministic;
use self::pathfinding::{
    apply_pathfinding_results, listen_for_pathfinding_tasks, live_dispatch_runs,
    stamp_pathfinding_requests,
};
pub use self::systems::move_moving_entities;
use self::systems::{
    draw_move_paths, interpolate_movable_transforms, on_movable_added_init_sim_position,
    polymesh_rebuilt, rescue_trapped_entities, toggle_draw_move_paths,
};

/// Запас видимости к полуразмеру экрана — чтобы пешки у кромки кадра не
/// «замирали» при лёгком движении камеры. Один и тот же запас у диспетчера
/// заявок (`pathfinding.rs`) и у расталкивания (`separation/`), поэтому живёт
/// у их общего родителя.
pub(crate) const VIEW_MARGIN: f32 = 1.2;

pub struct MovementPlugin;

impl Plugin for MovementPlugin {
    fn build(&self, app: &mut App) {
        // Ветки конвейера (`SimPipeline`) гейтит `DeterminismPlugin`, и без
        // него **обе** работали бы разом: незасетапленное множество ничего не
        // выключает. Плагин движения поднимают отдельно — тесты, демо-сцены,
        // стенды, — так что зависимость объявляется здесь, а не в `main.rs`
        if !app.is_plugin_added::<DeterminismPlugin>() {
            app.add_plugins(DeterminismPlugin);
        }

        app.register_type::<Movable>()
            .register_type::<MovableStateMovingTag>()
            .register_type::<SimPosition>()
            .register_type::<PreviousSimPosition>()
            .register_pref::<DrawMovePaths>()
            .register_pref::<SeparationStyle>()
            .init_resource::<SeparationHolds>()
            .init_resource::<SeparationSteer>()
            .init_resource::<self::separation::SeparationBlock>()
            // числовые ручки расталкивания: сам `SeparationLab` действует в
            // игре (константы + два ползунка Nav), а его `experiments` —
            // выключенная поверхность стенда (`examples/demos/crowd_demo.rs`)
            .init_resource::<SeparationLab>()
            .register_type::<SeparationLab>()
            .register_type::<SeparationExperiments>()
            .init_resource::<SeparationStats>()
            .register_type::<SeparationStats>()
            .init_resource::<DestinationClaims>()
            // сетка очереди мирных заявок живого диспетчера — см. `pathfinding.rs`
            .init_resource::<crate::spatial::SpatialGrid<self::pathfinding::QueuedWander>>()
            .register_type::<DestinationClaim>()
            .init_resource::<SlotSearch>()
            .register_type::<SlotSearch>()
            .init_resource::<SlotLab>()
            .register_type::<SlotLab>()
            // просит `separate_pawns` (учёт покадровой цены), а живёт в
            // `sim_time`, которого в демо и на стендах может не быть: без
            // ресурса система не прошла бы валидацию параметров.
            // `init_resource` идемпотентен — настоящий ресурс это не подменяет
            .init_resource::<crate::sim_time::SimLoad>()
            // индекс заявок переживает сущности только через это снятие:
            // деспавн поднимает `Remove` на каждый компонент
            .add_observer(self::destination::on_destination_claim_removed)
            .add_observer(self::pathfinding::on_pathfinding_request_added)
            .add_observer(self::pathfinding::on_pathfinding_request_removed)
            .add_observer(self::pathfinding::on_urgent_path_added)
            .add_observer(self::pathfinding::on_urgent_path_removed)
            // счётчики стенда — состояние прогона, а не выдача шагу: их сбрасывает
            // тот же `WorldStarted`, что `Telemetry` и `SimTick`. Через кортеж
            // `OnEnter(Playing)` ниже рестарт по R не проходит вовсе
            .add_observer(self::separation::on_world_started)
            .add_systems(
                OnEnter(AppState::Playing),
                (
                    self::destination::reset_destination_claims,
                    self::pathfinding::reset_queued_wanderers,
                    self::separation::reset_separation_holds,
                    self::separation::reset_separation_steer,
                    self::separation::reset_separation_block,
                ),
            )
            // придержки чистит сам прогон расталкивания (тумблер, отзум), но
            // режим выключает его целиком — и переключение навигации на сетку
            // посреди игры оставило бы придержанных придержанными навсегда,
            // то есть замедленными без причины
            .add_systems(
                Update,
                (
                    self::separation::reset_separation_holds
                        .run_if(|holds: Res<SeparationHolds>| !holds.0.is_empty()),
                    self::separation::reset_separation_steer
                        .run_if(|steer: Res<SeparationSteer>| !steer.0.is_empty()),
                    self::separation::reset_separation_block.run_if(
                        |block: Res<self::separation::SeparationBlock>| !block.0.is_empty(),
                    ),
                )
                    .run_if(not(self::separation::separation_runs)),
            )
            // системы плагина пишут диагностику; без стора их параметры
            // не валидируются и шаг движения молча не выполняется
            .init_resource::<bevy::diagnostic::DiagnosticsStore>()
            // по той же причине: счётчик тиков стоит в цепочке этого плагина,
            // а плагин используется в тестах без `DeterminismPlugin`
            .init_resource::<crate::determinism::SimTick>()
            // и по ней же — радиус тела: расталкивание и слоты берут его из
            // настроек людей, а `HumanPlugin` в тестах и в демо-сценах может
            // отсутствовать. `init_resource` идемпотентен, так что настоящий
            // `HumanStyle` из `HumanPlugin` это не подменяет
            .init_resource::<crate::human::HumanStyle>();

        app.register_type::<PathfindingRequest>()
            .register_type::<UrgentPath>()
            .register_type::<BodyScale>()
            .register_type::<NeedsWanderTarget>()
            .register_type::<self::components::RequestedAt>()
            .register_type::<self::components::RetireAt>();
        app.add_observer(on_movable_added_init_sim_position)
            .add_systems(
                Update,
                // приёмка ДО диспетчера: снятые готовые таски освобождают
                // бюджет in-flight в этом же кадре. В обратном порядке бюджет
                // каждый кадр видел ~250 уже готовых, но не снятых тасков и
                // выдавал вдвое меньше новых — на 30x диспетчер хронически
                // голодал (156 из 258 стоящих бегущих ждали в очереди)
                (
                    // спасение — голова цепочки, и обе его связи обязаны быть
                    // явными ровно по той же причине, что у слота ниже:
                    // переезд переписывает `SimPosition` и роняет пешку в
                    // `Idle`, то есть пишет ровно то, что в этом же кадре
                    // читают выбор цели и диспетчер. Попав раньше переезда,
                    // диспетчер платит полный A* от до-телепортного
                    // `start_tile`, а ответ на него приёмка выбрасывает первой
                    // же проверкой состояния — слот бюджета уходит впустую, и
                    // именно на том единственном кадре, где спасённых сотни.
                    //
                    // Единственный полный скан — на готовую постройку
                    // полигонального меша: только там проходимость меняется
                    // под уже стоящими пешками (раздутые на радиус агента
                    // контуры). Первый кадр мира — такая же постройка: меш
                    // строит поток загрузки и сдаёт его до `Playing`
                    // (`PolyNavmesh::set_ready`), так что `polymesh_rebuilt`
                    // истинен сразу, но пуст: на этом кадре скан видит
                    // 0 пешек — население рожает насос партиями, ребра
                    // между ним и сканом нет (№166). Отдельного скана на
                    // входе нет, см.
                    // `rescue_trapped_entities`. В детерминированном режиме
                    // бэкенд сеется на входе, а с `WorldStarted` заморожен
                    // до конца прогона, проходимость под стоящими пешками
                    // посреди прогона не меняется — спасать не от чего, и
                    // ветку задаёт множество всей цепочки
                    rescue_trapped_entities
                        .run_if(polymesh_rebuilt)
                        .before(crate::human::pick_wander_targets),
                    listen_for_pathfinding_tasks,
                    // слот — ДО диспетчера и ПОСЛЕ выбора цели. Обе связи
                    // обязаны быть явными: `pick_wander_targets` людей живёт в
                    // `Update` вне этой цепочки, и без них заявка успевала
                    // уехать в поиск раньше, чем ей назначен слот, — через раз
                    // и невоспроизводимо
                    assign_destination_slots.after(crate::human::pick_wander_targets),
                    dispatch_pathfinding_requests.run_if(live_dispatch_runs),
                )
                    .chain()
                    // в детерминированном режиме этот конвейер заменён
                    // тик-локованным ниже: здесь ответ применяется в тот кадр,
                    // когда посчитался, а приоритет считается от камеры.
                    // Гейт на мир приезжает вместе с множеством: вне `Playing`
                    // нет `Backend`, и эта цепочка однажды на этом и упала
                    .in_set(SimPipeline::Live),
            )
            .add_systems(
                Update,
                (
                    // гейта состояния у клавиши нет нарочно — как у N и G
                    // (`ui/debug`, №147): она переворачивает только ресурс,
                    // заведённый при сборке плагина. Читатель ниже гейтится
                    // одним тумблером: гизмо без сущностей, вне мира запрос
                    // пешек пуст, `Viewport` и `Gizmos` есть в любом состоянии
                    // (`camera::ViewportPlugin` вставляет кадр до `Update`).
                    // Пин — `tests/movement.rs::the_movepath_hotkey_*` (№151)
                    toggle_draw_move_paths
                        .run_if(input_just_pressed(KeyCode::KeyM))
                        .run_if(not(crate::ui::typing_in_text_input)),
                    // тумблер — условием запуска, а не ранним выходом из тела:
                    // система просит `Viewport` и `Gizmos`, и на стендах без
                    // рендера выключенная косметика всё равно не проходила бы
                    // валидацию параметров каждый кадр
                    draw_move_paths.run_if(|draw: Res<DrawMovePaths>| draw.0),
                ),
            )
            // Симуляция движения — фиксированным шагом, визуальный `Transform` —
            // интерполяцией после цикла фиксированных шагов (идиома из
            // `examples/movement/physics_in_fixed_timestep.rs`).
            // Прошлую позицию для интерполяции ведут сами писатели
            // `SimPosition`: шаг — первый писатель тика (ставит точку на
            // начало шага), толчок расталкивания — для не ходившей этим тиком
            // (сводит концы на новом месте), бросок демона — у себя в
            // behavior.rs; чтение до первого шага всё равно никому не нужно —
            // спавн ставит оба конца в одну точку.
            .add_systems(
                FixedUpdate,
                // `.chain()` обязателен и сам по себе: привязки к сетам стадий
                // ничего не упорядочивают, когда цепочка стадий не настроена
                // (плагин движения используется отдельно в тестах)
                (
                    // счётчик тиков — стадия `Tick`, голова перечня: всё, что
                    // решает этот шаг, ссылается на один и тот же номер
                    crate::determinism::advance_sim_tick
                        .in_set(TickStage::Tick)
                        .in_set(SimPipeline::BothModes),
                    // ответы — до поведения: путь, приземлившийся на этом
                    // тике, на нём же и идётся
                    apply_pathfinding_results
                        .in_set(TickStage::Answers)
                        .in_set(SimPipeline::Deterministic),
                    // шаг идёт в обоих режимах — значит объявляет это явно, а
                    // гейт на мир (`Res<Backend>` вне `Playing` не существует)
                    // приезжает вместе с множеством
                    move_moving_entities
                        .in_set(TickStage::Move)
                        .in_set(SimPipeline::BothModes),
                    // расталкивание — строго после шага движения: только там
                    // позиции тика финальны, а снимок уже сделан, и толчок
                    // доедет до экрана интерполяцией.
                    // Режимы, в которых его нет вовсе (детерминизм, сеточная
                    // навигация), — в `separation_runs`
                    separation::separate_pawns
                        .in_set(TickStage::Separation)
                        .in_set(SimPipeline::BothModes)
                        .run_if(separation::separation_runs),
                    // слоты — только под детерминизмом: в обычном режиме любую
                    // заявку этого тика (и демонскую из `FixedUpdate`) до
                    // диспетчера успевает развести Update-копия выше —
                    // `FixedUpdate` идёт раньше `Update` в том же кадре, а
                    // `Added` взводится до первого наблюдения системой. Копия
                    // здесь платила бы `Added`-скан по архетипу из ~20k заявок
                    // на каждый тик (Added — проверка тиков по всем строкам, не
                    // индекс), на 30x — до ~30 сканов за кадр впустую
                    assign_destination_slots
                        .in_set(SimPipeline::Deterministic)
                        .in_set(TickStage::Dispatch),
                    // диспетчер — в самом конце тика: заявки, поданные
                    // поведением этого шага, командами применяются на точках
                    // синхронизации цепочки и уезжают в тот же тик
                    (
                        stamp_pathfinding_requests,
                        dispatch_pathfinding_requests_deterministic,
                    )
                        .chain()
                        .in_set(SimPipeline::Deterministic)
                        .in_set(TickStage::Dispatch),
                )
                    .chain(),
            )
            .add_systems(
                RunFixedMainLoop,
                interpolate_movable_transforms.in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
            );
    }
}
