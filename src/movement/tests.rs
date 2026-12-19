//! Спасение застрявших: инвариант «никто не стоит в непроходимом».

use std::sync::{Arc, RwLock};
use std::time::Duration;

use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, TaskPool};

use super::components::{
    Movable, MovableReachedDestinationEvent, MovableState, NeedsWanderTarget, PathfindingRequest,
    PathfindingTask, RequestedAt,
};
use super::pathfinding::{listen_for_pathfinding_tasks, stamp_pathfinding_requests};
use super::position::{PreviousSimPosition, SimPosition};
use super::systems::{polymesh_rebuilt, rescue_trapped_entities};
use crate::grid::{tile_center, world_to_tile};
use crate::navigation::{
    ArcNavmesh, Backend, Navmesh, PathfindingResult, PolyNavmesh, PolymeshMiss, build_polymesh_for,
};
use crate::settings::RESCUE_SEARCH_TILES;
use qwe_osm::MapData;

/// Квартал непроходимых тайлов `[min, max]` (включительно) на пустой сетке.
fn navmesh_with_block(min: IVec2, max: IVec2) -> ArcNavmesh {
    let mut navmesh = Navmesh::default();
    for x in min.x..=max.x {
        for y in min.y..=max.y {
            navmesh.set_passable(x, y, false);
        }
    }
    ArcNavmesh(Arc::new(RwLock::new(navmesh)))
}

/// Приложение с непроходимым кварталом в центре карты. Бэкенд — сеточный
/// снимок той же сетки: полигонального меша в тестах нет, так что «свободно»
/// здесь меряется одной сеткой.
fn app_with(navmesh: ArcNavmesh) -> App {
    let mut app = App::new();
    app.insert_resource(Backend::from_grid(navmesh.0.clone()))
        .insert_resource(navmesh);
    app
}

/// Квартал в центре карты — общий для всех проверок.
fn app_with_block() -> App {
    app_with(navmesh_with_block(
        IVec2::new(100, 100),
        IVec2::new(110, 110),
    ))
}

fn spawn_pawn(app: &mut App, position: Vec2) -> Entity {
    app.world_mut()
        .spawn((
            Movable::new(1.0),
            SimPosition::new(position),
            PreviousSimPosition::new(position),
        ))
        .id()
}

fn position_of(app: &App, pawn: Entity) -> Vec2 {
    app.world()
        .get::<SimPosition>(pawn)
        .expect("SimPosition")
        .get()
}

fn assert_on_passable_tile(app: &App, pawn: Entity) {
    let tile = world_to_tile(position_of(app, pawn));
    assert!(
        app.world()
            .resource::<ArcNavmesh>()
            .read()
            .is_passable(tile.x, tile.y),
        "пешка осталась в непроходимом: {tile}"
    );
}

// --- полный проход на каждой готовой постройке меша ---

#[test]
fn the_full_scan_moves_a_pawn_out_of_an_impassable_tile() {
    let app = &mut app_with_block();
    app.add_systems(Update, rescue_trapped_entities);
    let pawn = spawn_pawn(app, tile_center(IVec2::new(105, 105)));

    app.update();

    assert_on_passable_tile(app, pawn);
}

/// Спасение — переезд на **ближайший** свободный тайл, а не куда-нибудь:
/// пешку у стены нельзя выкидывать через весь квартал.
#[test]
fn the_rescued_pawn_lands_on_the_nearest_free_tile() {
    let app = &mut app_with_block();
    app.add_systems(Update, rescue_trapped_entities);
    // тайл у самого края квартала: свободный сосед — ровно один шаг на запад
    let pawn = spawn_pawn(app, tile_center(IVec2::new(100, 105)));

    app.update();

    assert_eq!(
        world_to_tile(position_of(app, pawn)),
        IVec2::new(99, 105),
        "переехал не к ближайшему свободному тайлу"
    );
}

/// Стоящего на проходимом скан не трогает.
#[test]
fn a_pawn_on_a_passable_tile_stays_where_it_is() {
    let app = &mut app_with_block();
    app.add_systems(Update, rescue_trapped_entities);
    let position = tile_center(IVec2::new(50, 50));
    let pawn = spawn_pawn(app, position);

    app.update();

    assert_eq!(position_of(app, pawn), position);
}

/// Переезд обязан обновить оба конца интерполяции и сбросить путь: старый
/// путь ведёт из места, где сущности больше нет.
#[test]
fn the_rescue_syncs_the_interpolation_and_drops_the_stale_path() {
    let app = &mut app_with_block();
    app.add_systems(Update, rescue_trapped_entities);
    let pawn = spawn_pawn(app, tile_center(IVec2::new(105, 105)));
    {
        let mut movable = app.world_mut().get_mut::<Movable>(pawn).expect("Movable");
        movable.state = MovableState::Moving(IVec2::new(200, 200));
        movable.path = [tile_center(IVec2::new(200, 200))].into();
    }

    app.update();

    let position = position_of(app, pawn);
    let previous = app
        .world()
        .get::<PreviousSimPosition>(pawn)
        .expect("PreviousSimPosition")
        .get();
    assert_eq!(
        previous, position,
        "интерполяция протянет пешку через город"
    );

    let movable = app.world().get::<Movable>(pawn).expect("Movable");
    assert_eq!(movable.state, MovableState::Idle);
    assert!(movable.path.is_empty(), "остался путь из старого места");
}

/// Кольцевой поиск ограничен `RESCUE_SEARCH_TILES`: из середины квартала
/// заведомо больше радиуса пешка не телепортируется — такой прыжок увёл бы её
/// дальше, чем она вообще могла бы дойти.
#[test]
fn a_pawn_deeper_than_the_search_radius_is_left_alone() {
    let side = RESCUE_SEARCH_TILES * 3;
    let mut app = app_with(navmesh_with_block(
        IVec2::new(100, 100),
        IVec2::new(100 + side, 100 + side),
    ));
    app.add_systems(Update, rescue_trapped_entities);
    let position = tile_center(IVec2::new(100 + side / 2, 100 + side / 2));
    let pawn = spawn_pawn(&mut app, position);

    app.update();

    assert_eq!(position_of(&app, pawn), position);
}

/// Первый кадр мира — уже готовая постройка: поток загрузки сдаёт меш через
/// `PolyNavmesh::set_ready` до `Playing`, `generation` уходит от нуля, и
/// `polymesh_rebuilt` на первом кадре истинен.
#[test]
fn the_first_frame_of_a_world_is_a_completed_build() {
    let app = &mut app_with_block();
    app.init_resource::<PolyNavmesh>();
    let mesh = build_polymesh_for(&MapData::default(), 0.2, false).expect("built");
    app.world_mut()
        .resource_mut::<PolyNavmesh>()
        .set_ready(mesh);
    app.add_systems(Update, rescue_trapped_entities.run_if(polymesh_rebuilt));
    let pawn = spawn_pawn(app, tile_center(IVec2::new(105, 105)));

    app.update();

    assert_on_passable_tile(app, pawn);
}

/// Без готового меша `generation` стоит на нуле — условие ложно, скан в кадр
/// не входит.
#[test]
fn without_a_completed_build_the_full_scan_stays_out_of_the_frame() {
    let app = &mut app_with_block();
    app.init_resource::<PolyNavmesh>();
    app.add_systems(Update, rescue_trapped_entities.run_if(polymesh_rebuilt));
    let position = tile_center(IVec2::new(105, 105));
    let pawn = spawn_pawn(app, position);

    app.update();

    assert_eq!(position_of(app, pawn), position);
}

// --- спасение впереди диспетчера ---

use super::components::UrgentPath;
use super::pathfinding::dispatch_pathfinding_requests;
use crate::camera::Viewport;

/// Ребро `rescue → dispatch` (`movement/mod.rs`) целиком: заявка застрявшей
/// пешки снимается переездом ДО того, как диспетчер успеет оплатить по ней
/// полный поиск от до-телепортного `start_tile`.
///
/// Вторая пешка — контроль: она стоит на проходимом, её заявка обязана уехать
/// в таск. Без неё тест проходил бы и в случае, когда диспетчер вовсе не
/// отработал (например, не нашёлся `Single<&Window>` или камера пользователя —
/// оба параметра при провале валидации молча снимают систему с кадра).
#[test]
fn the_rescue_beats_the_dispatcher_to_a_trapped_pawns_request() {
    AsyncComputeTaskPool::get_or_init(TaskPool::default);
    let app = &mut app_with_block();
    // кадр ресурсом: камеры и окна здесь нет, а `Viewport` без `Default` —
    // без него диспетчер молча не проходит валидацию параметров и контроль
    // ниже срабатывает. Окно 1280 × 720 на зуме 1.0, центр в начале координат
    app.insert_resource(Viewport {
        centre: Vec2::ZERO,
        half_extent: Vec2::new(640.0, 360.0),
        zoom: 1.0,
    });
    // и сетка очереди: диспетчер собирает мирных из неё, и без ресурса он
    // молча не проходит валидацию параметров — контроль ниже срабатывает
    app.init_resource::<SpatialGrid<QueuedWander>>();
    // тот же порядок, что и в `MovementPlugin`
    app.add_systems(
        Update,
        (rescue_trapped_entities, dispatch_pathfinding_requests).chain(),
    );

    // `UrgentPath` — иначе гейт видимости не пропустит ни ту, ни другую:
    // масштаб камеры по умолчанию выше `CITY_ZOOM`
    let trapped = spawn_pawn(app, tile_center(IVec2::new(105, 105)));
    request_for(app, trapped, IVec2::new(105, 105), IVec2::new(200, 200));
    let free = spawn_pawn(app, tile_center(IVec2::new(50, 50)));
    request_for(app, free, IVec2::new(50, 50), IVec2::new(52, 50));

    app.update();

    assert_on_passable_tile(app, trapped);
    assert!(
        app.world().get::<PathfindingTask>(trapped).is_none(),
        "диспетчер оплатил поиск от тайла, с которого пешку уже увезли"
    );
    assert!(
        app.world().get::<PathfindingRequest>(trapped).is_none(),
        "заявка пережила переезд"
    );
    assert!(
        app.world().get::<PathfindingTask>(free).is_some(),
        "диспетчер не отработал вовсе — тест ничего не проверил"
    );
}

/// Пешка в `Pathfinding` со срочной заявкой в очереди.
fn request_for(app: &mut App, pawn: Entity, start_tile: IVec2, end_tile: IVec2) {
    let mut entity = app.world_mut().entity_mut(pawn);
    entity.get_mut::<Movable>().expect("Movable").state = MovableState::Pathfinding(end_tile);
    entity.insert((
        PathfindingRequest {
            start_tile,
            end_tile,
        },
        UrgentPath,
    ));
}

// --- спасение по провалу поиска ---

/// Ответ поиска: путь, цель и причина отказа; длительность приёмке
/// безразлична.
fn result(
    end_tile: IVec2,
    path: Option<Vec<Vec2>>,
    missed: Option<PolymeshMiss>,
) -> PathfindingResult {
    PathfindingResult {
        path,
        end_tile,
        duration: Duration::ZERO,
        missed,
    }
}

/// Готовый ответ поиска для сущности: `None` — поиск не нашёл пути.
fn answer(app: &mut App, pawn: Entity, end_tile: IVec2, path: Option<Vec<Vec2>>) {
    answer_result(app, pawn, result(end_tile, path, None));
}

/// Готовый ответ поиска для сущности — целиком, с названной причиной отказа.
fn answer_result(app: &mut App, pawn: Entity, result: PathfindingResult) {
    let end_tile = result.end_tile;
    AsyncComputeTaskPool::get_or_init(TaskPool::default);
    let task = AsyncComputeTaskPool::get().spawn(async move { result });
    let mut entity = app.world_mut().entity_mut(pawn);
    entity.get_mut::<Movable>().expect("Movable").state = MovableState::Pathfinding(end_tile);
    entity.insert(PathfindingTask::new(task));
}

/// Ответ считается в другом потоке: крутим кадры, пока приёмка его не снимет.
fn run_until_answered(app: &mut App, pawn: Entity) {
    for _ in 0..1000 {
        app.update();
        if app.world().get::<PathfindingTask>(pawn).is_none() {
            return;
        }
    }
    panic!("ответ поиска так и не снят");
}

fn app_with_listener() -> App {
    let mut app = app_with_block();
    app.init_resource::<bevy::diagnostic::DiagnosticsStore>();
    app.add_systems(Update, listen_for_pathfinding_tasks);
    app
}

/// Главный случай: пешка стоит в непроходимом, поиск оттуда пути не находит —
/// и именно провал выводит её наружу.
#[test]
fn a_failed_search_from_an_impassable_tile_rescues_the_pawn() {
    let app = &mut app_with_listener();
    let pawn = spawn_pawn(app, tile_center(IVec2::new(105, 105)));
    answer(app, pawn, IVec2::new(200, 200), None);

    run_until_answered(app, pawn);

    assert_on_passable_tile(app, pawn);
    let movable = app.world().get::<Movable>(pawn).expect("Movable");
    assert_eq!(
        movable.state,
        MovableState::Idle,
        "после спасения цель выбирается заново"
    );
}

/// Провал у пешки на проходимом тайле — это недостижимая цель, а не
/// застревание: позиция не трогается, состояние — `PathfindingError`.
#[test]
fn a_failed_search_from_a_passable_tile_moves_nobody() {
    let app = &mut app_with_listener();
    let position = tile_center(IVec2::new(50, 50));
    let pawn = spawn_pawn(app, position);
    let end_tile = IVec2::new(200, 200);
    answer(app, pawn, end_tile, None);

    run_until_answered(app, pawn);

    assert_eq!(position_of(app, pawn), position);
    let movable = app.world().get::<Movable>(pawn).expect("Movable");
    assert_eq!(movable.state, MovableState::PathfindingError(end_tile));
}

/// Успешный ответ спасение не запускает вовсе — путь принимается как обычно.
#[test]
fn a_successful_answer_is_taken_as_a_path() {
    let app = &mut app_with_listener();
    let position = tile_center(IVec2::new(50, 50));
    let pawn = spawn_pawn(app, position);
    let end_tile = IVec2::new(52, 50);
    let path = vec![
        position,
        tile_center(IVec2::new(51, 50)),
        tile_center(end_tile),
    ];
    answer(app, pawn, end_tile, Some(path));

    run_until_answered(app, pawn);

    assert_eq!(position_of(app, pawn), position);
    let movable = app.world().get::<Movable>(pawn).expect("Movable");
    assert_eq!(movable.state, MovableState::Moving(end_tile));
    assert_eq!(movable.path.len(), 2);
}

/// Ответ «ты уже на месте» (путь из одной точки — стартовой) — это приход, и
/// он обязан быть опубликован. Перепрокладка идёт на ходу, так что в пешке
/// лежит непройденный старый путь, а событие в `to_idle` гейтится ещё и
/// пустым путём: не почистить его в приёмке — значит промолчать о приходе, и
/// молча, потому что единственный потребитель события — счётчик стенда.
#[test]
fn a_single_point_answer_reports_the_arrival_and_goes_idle() {
    let app = &mut app_with_listener();
    let end_tile = IVec2::new(50, 50);
    let position = tile_center(end_tile);
    let pawn = spawn_pawn(app, position);

    #[derive(Resource, Default)]
    struct Arrivals(Vec<IVec2>);
    app.init_resource::<Arrivals>();
    app.add_observer(
        |event: On<MovableReachedDestinationEvent>, mut arrivals: ResMut<Arrivals>| {
            arrivals.0.push(event.grid_tile);
        },
    );

    // пешка ушла в поиск на ходу: старый путь при заявке не сбрасывается
    app.world_mut()
        .get_mut::<Movable>(pawn)
        .expect("Movable")
        .path = [tile_center(IVec2::new(60, 50))].into();
    answer(app, pawn, end_tile, Some(vec![position]));

    run_until_answered(app, pawn);

    assert_eq!(
        app.world().resource::<Arrivals>().0,
        vec![end_tile],
        "приход не опубликован"
    );
    let movable = app.world().get::<Movable>(pawn).expect("Movable");
    assert_eq!(movable.state, MovableState::Idle);
    assert!(movable.path.is_empty(), "старый путь остался в пешке");
}

// --- счётчики приёмки ---

/// Приложение с зарегистрированной диагностикой: без регистрации
/// `add_measurement` — no-op, и проверять было бы нечего.
fn app_with_pathfinding_diagnostics() -> App {
    use bevy::diagnostic::{Diagnostic, RegisterDiagnostic};

    let mut app = app_with(ArcNavmesh(Arc::new(RwLock::new(Navmesh::default()))));
    app.init_resource::<bevy::diagnostic::DiagnosticsStore>()
        .register_diagnostic(Diagnostic::new(crate::diagnostics::PATHFINDING_ANSWERED))
        .register_diagnostic(Diagnostic::new(crate::diagnostics::PATHFINDING_FAILED))
        .register_diagnostic(Diagnostic::new(
            crate::diagnostics::PATHFINDING_FAILED_APART,
        ));
    app
}

fn average(app: &App, path: &bevy::diagnostic::DiagnosticPath) -> Option<f64> {
    app.world()
        .resource::<bevy::diagnostic::DiagnosticsStore>()
        .get(path)
        .expect("диагностика зарегистрирована")
        .average()
}

/// Сумма истории — сколько снято за всё время. Ответы двух задач могут приехать
/// в одном прогоне приёмника или в двух разных, и средняя по прогонам от этого
/// зависит, а сумма — нет.
fn total(app: &App, path: &bevy::diagnostic::DiagnosticPath) -> Option<f64> {
    let diagnostic = app
        .world()
        .resource::<bevy::diagnostic::DiagnosticsStore>()
        .get(path)
        .expect("диагностика зарегистрирована");
    let mut values = diagnostic.values();
    let first = *values.next()?;
    Some(first + values.sum::<f64>())
}

/// Все три истории написаны и равны нулю — то есть прогон, которому нечего было
/// снимать, всё равно отчитался.
fn assert_reported_zeros(app: &App) {
    for (path, what) in [
        (&crate::diagnostics::PATHFINDING_ANSWERED, "ответов"),
        (&crate::diagnostics::PATHFINDING_FAILED, "отказов"),
        (
            &crate::diagnostics::PATHFINDING_FAILED_APART,
            "отказов с концами в разных компонентах",
        ),
    ] {
        assert_eq!(
            average(app, path),
            Some(0.0),
            "{what} не было — но счётчик обязан быть записан нулём"
        );
    }
}

/// Инвариант панели: приёмник пишет ВСЕ счётчики на каждом прогоне, в том
/// числе нулями, когда снимать нечего.
///
/// Доля отказов считается как отношение средних по двум историям, и прогон,
/// смолчавший про свой ноль, оставляет на панели последнее значение навсегда.
/// Класс уже проходил дважды: сперва замер писали только в кадрах с ответами,
/// потом его вернул ранний выход `if due.is_empty()` в детерминированном
/// приёмнике. Проверяются оба приёмника — ради этого у них и общий
/// `AnswerTally`.
#[test]
fn the_live_receiver_reports_zeros_when_there_is_nothing_to_take() {
    let app = &mut app_with_pathfinding_diagnostics();
    app.add_systems(Update, listen_for_pathfinding_tasks);

    app.update();

    assert_reported_zeros(app);
}

#[test]
fn the_deterministic_receiver_reports_zeros_on_a_tick_with_nothing_due() {
    let app = &mut app_with_pathfinding_diagnostics();
    app.init_resource::<crate::determinism::SimTick>()
        .init_resource::<crate::sim_time::SimLoad>()
        .add_systems(Update, super::pathfinding::apply_pathfinding_results);

    app.update();

    assert_reported_zeros(app);
}

/// Отказ «оба конца на меше, но в разных компонентах» считается отдельно от
/// прочих отказов: этот класс чинится геометрией меша, а не выбором цели, и
/// его доля обязана быть видна своим числом.
#[test]
fn only_a_miss_apart_is_counted_as_apart() {
    let app = &mut app_with_pathfinding_diagnostics();
    app.add_systems(Update, listen_for_pathfinding_tasks);
    let far = IVec2::new(200, 200);
    let apart = spawn_pawn(app, tile_center(IVec2::new(50, 50)));
    answer_result(
        app,
        apart,
        result(far, None, Some(PolymeshMiss::ComponentsApart)),
    );
    let walled = spawn_pawn(app, tile_center(IVec2::new(52, 50)));
    answer_result(
        app,
        walled,
        result(far, None, Some(PolymeshMiss::GoalOffMesh)),
    );

    run_until_answered(app, apart);
    run_until_answered(app, walled);

    assert_eq!(
        total(app, &crate::diagnostics::PATHFINDING_ANSWERED),
        Some(2.0)
    );
    assert_eq!(
        total(app, &crate::diagnostics::PATHFINDING_FAILED),
        Some(2.0)
    );
    assert_eq!(
        total(app, &crate::diagnostics::PATHFINDING_FAILED_APART),
        Some(1.0),
        "посчитан ровно отказ с концами в разных компонентах"
    );
}

// --- детерминированный диспетчер ---

use super::components::RetireAt;
use super::pathfinding::dispatch_pathfinding_requests_deterministic;
use crate::determinism::SimTick;
use crate::settings::{
    PATHFINDING_RETIRE_TICKS, PATHFINDING_UNIT_TILES, PATHFINDING_URGENT_UNITS_PER_TICK,
    PATHFINDING_WANDER_UNITS_PER_TICK,
};

/// Приложение с одним детерминированным диспетчером и пустой (проходимой)
/// сеткой: проверяется бухгалтерия выдачи, а не сам поиск.
fn app_with_deterministic_dispatcher() -> App {
    AsyncComputeTaskPool::get_or_init(TaskPool::default);
    let mut app = app_with(ArcNavmesh(Arc::new(RwLock::new(Navmesh::default()))));
    app.init_resource::<SimTick>()
        .add_systems(Update, dispatch_pathfinding_requests_deterministic);
    app
}

/// Заявка от пешки: `wander` — мирный человек, иначе срочный (демон).
/// `end_tile` задаётся расстоянием в тайлах от старта, чтобы тест мог
/// управлять ценой заявки.
fn spawn_request(app: &mut App, pawn_id: u32, requested_at: u64, wander: bool, tiles: i32) {
    let start_tile = IVec2::new(10, 10);
    let mut entity = app.world_mut().spawn((
        Movable::new(1.0),
        SimPosition::new(tile_center(start_tile)),
        PreviousSimPosition::new(tile_center(start_tile)),
        crate::rng::PawnId(pawn_id),
        RequestedAt(requested_at),
        PathfindingRequest {
            start_tile,
            end_tile: start_tile + IVec2::new(tiles, 0),
        },
    ));
    if wander {
        entity.insert(crate::rng::Species::Human);
    } else {
        entity.insert((crate::rng::Species::Demon, crate::movement::UrgentPath));
    }
}

/// Сколько заявок уехало: у выданных `PathfindingRequest` снят.
fn dispatched(app: &mut App) -> usize {
    app.world_mut()
        .query::<&PathfindingTask>()
        .iter(app.world())
        .count()
}

/// Кто остался в очереди — по `PawnId`, отсортировано. В очереди — заявка без
/// таска: живой диспетчер ставит таск поверх живой заявки.
fn still_queued(app: &mut App) -> Vec<u32> {
    let mut left: Vec<u32> = app
        .world_mut()
        .query_filtered::<&crate::rng::PawnId, (
            With<PathfindingRequest>,
            Without<PathfindingTask>,
        )>()
        .iter(app.world())
        .map(|pawn_id| pawn_id.0)
        .collect();
    left.sort_unstable();
    left
}

/// Регрессия на саму яму: до бюджета диспетчер выдавал за тик всё, что в
/// очереди, и 16 000 поручений через город останавливали кадр.
#[test]
fn the_dispatcher_never_exceeds_the_wander_rate_in_one_tick() {
    let app = &mut app_with_deterministic_dispatcher();
    let flood = PATHFINDING_WANDER_UNITS_PER_TICK * 4;
    for pawn_id in 0..flood {
        spawn_request(app, pawn_id, 0, true, 0);
    }

    app.update();

    // заявки по одной единице каждая, значит бюджет измеряется в штуках
    assert_eq!(dispatched(app), PATHFINDING_WANDER_UNITS_PER_TICK as usize);
}

#[test]
fn the_dispatcher_never_exceeds_the_urgent_rate_in_one_tick() {
    let app = &mut app_with_deterministic_dispatcher();
    for pawn_id in 0..PATHFINDING_URGENT_UNITS_PER_TICK * 4 {
        spawn_request(app, pawn_id, 0, false, 0);
    }

    app.update();

    assert_eq!(dispatched(app), PATHFINDING_URGENT_UNITS_PER_TICK as usize);
}

/// Смысл двух счётчиков вместо одного с приоритетом: толпа демонов у портала
/// не имеет права остановить город, а очередь города — задержать панику.
#[test]
fn a_full_urgent_queue_does_not_starve_the_wanderers() {
    let app = &mut app_with_deterministic_dispatcher();
    for pawn_id in 0..PATHFINDING_URGENT_UNITS_PER_TICK * 4 {
        spawn_request(app, pawn_id, 0, false, 0);
    }
    for pawn_id in 0..PATHFINDING_WANDER_UNITS_PER_TICK * 4 {
        spawn_request(app, pawn_id, 0, true, 0);
    }

    app.update();

    assert_eq!(
        dispatched(app),
        (PATHFINDING_URGENT_UNITS_PER_TICK + PATHFINDING_WANDER_UNITS_PER_TICK) as usize
    );
}

/// Цена заявки — расстояние: одно поручение через город стоит столько же,
/// сколько десятки прогулок по соседству. Без этого бюджет, пропускающий залп
/// коротких прогулок, пропустил бы и залп поручений.
#[test]
fn a_long_request_costs_more_of_the_budget_than_a_short_one() {
    let app = &mut app_with_deterministic_dispatcher();
    let far = PATHFINDING_UNIT_TILES * 20;
    for pawn_id in 0..PATHFINDING_WANDER_UNITS_PER_TICK {
        spawn_request(app, pawn_id, 0, true, far);
    }

    app.update();

    // каждая стоит цену заявки — единицу за каждые PATHFINDING_UNIT_TILES
    // пути плюс один (закон в settings.rs), значит в бюджет их влезает во
    // столько же раз меньше — но не ноль
    let units = (1 + far / PATHFINDING_UNIT_TILES) as usize;
    let expected = PATHFINDING_WANDER_UNITS_PER_TICK as usize / units;
    assert_eq!(dispatched(app), expected);
    assert!(expected > 0, "дорогая заявка не должна блокировать очередь");
}

/// FIFO: кто подал раньше, тот и уедет раньше. Это и есть детерминированная
/// замена камерному гейту — ожидание честное, а не по взгляду игрока.
#[test]
fn the_oldest_request_goes_first() {
    let app = &mut app_with_deterministic_dispatcher();
    let quota = PATHFINDING_WANDER_UNITS_PER_TICK;
    for pawn_id in 0..quota {
        spawn_request(app, pawn_id, 1, true, 0);
    }
    // самый молодой, но с наименьшим PawnId: без тика в ключе уехал бы первым
    spawn_request(app, 0, 2, true, 0);

    app.update();

    assert_eq!(still_queued(app), vec![0]);
    assert_eq!(
        app.world_mut()
            .query_filtered::<&RequestedAt, With<PathfindingRequest>>()
            .single(app.world())
            .expect("одна заявка в очереди")
            .0,
        2
    );
}

/// Ничья по тику разрешается номером пешки, а не порядком обхода запроса:
/// он зависит от спавнов и смертей и повтор бы разошёлся.
#[test]
fn a_pawn_id_breaks_a_tie_at_the_same_tick() {
    let app = &mut app_with_deterministic_dispatcher();
    let quota = PATHFINDING_WANDER_UNITS_PER_TICK;
    for pawn_id in (0..=quota).rev() {
        spawn_request(app, pawn_id, 7, true, 0);
    }

    app.update();

    assert_eq!(still_queued(app), vec![quota]);
}

/// Вид перед номером: `PawnId` уникален только внутри вида, поэтому демон №5
/// и убегающий человек №5 живут одновременно и попадают в одну срочную
/// очередь. Без вида ключ бы совпал и порядок задавала бы нестабильная
/// сортировка (в отладочной сборке это ловит `debug_assert` в диспетчере).
#[test]
fn a_demon_and_a_human_may_share_a_pawn_id() {
    let app = &mut app_with_deterministic_dispatcher();
    for pawn_id in 0..PATHFINDING_URGENT_UNITS_PER_TICK * 2 {
        spawn_request(app, pawn_id, 0, false, 0);
        // человек с тем же номером, но убегающий — тоже срочный
        let start_tile = IVec2::new(10, 10);
        app.world_mut().spawn((
            Movable::new(1.0),
            SimPosition::new(tile_center(start_tile)),
            PreviousSimPosition::new(tile_center(start_tile)),
            crate::rng::PawnId(pawn_id),
            RequestedAt(0),
            PathfindingRequest {
                start_tile,
                end_tile: start_tile,
            },
            crate::rng::Species::Human,
            crate::movement::UrgentPath,
        ));
    }

    app.update();

    assert_eq!(dispatched(app), PATHFINDING_URGENT_UNITS_PER_TICK as usize);
}

/// Срок снятия отмеряется от диспетчеризации, а не от подачи: до диспетчера
/// заявка стоит в очереди, а длинная очередь — штатное состояние режима.
/// Регрессия на формулировку: три документа обещали «заявка с тика `T`
/// приземляется на `T + K`», и при отсчёте от `RequestedAt` срок простоявшей
/// заявки оказался бы в прошлом — приёмник снял бы её на следующем же тике,
/// дожидаясь всего поиска в `block_on`.
#[test]
fn the_retire_deadline_is_measured_from_dispatch_not_from_the_request_tick() {
    let app = &mut app_with_deterministic_dispatcher();
    // вдвое больше бюджета: половина уедет на первом тике, половина на втором
    for pawn_id in 0..PATHFINDING_WANDER_UNITS_PER_TICK * 2 {
        spawn_request(app, pawn_id, 0, true, 0);
    }

    *app.world_mut().resource_mut::<SimTick>() = SimTick(3);
    app.update();
    *app.world_mut().resource_mut::<SimTick>() = SimTick(4);
    app.update();

    let mut deadlines: Vec<u64> = app
        .world_mut()
        .query::<&RetireAt>()
        .iter(app.world())
        .map(|retire_at| retire_at.0)
        .collect();
    deadlines.sort_unstable();
    deadlines.dedup();
    assert_eq!(
        deadlines,
        vec![3 + PATHFINDING_RETIRE_TICKS, 4 + PATHFINDING_RETIRE_TICKS],
        "все заявки поданы на тике 0; будь срок отмерен от подачи, он был бы один на всех"
    );
}

// --- перецеливание поверх неуехавшей заявки ---

/// Пешка, перецеленная поверх заявки, которая ещё не уехала, обязана получить
/// СВЕЖУЮ метку тика. `insert` поверх живого компонента `Added` не взводит, и
/// `stamp_pathfinding_requests` проходил мимо: ключ FIFO оставался от первой
/// цели, тем более старый, чем дольше заявка стояла в очереди.
#[test]
fn a_retarget_over_a_queued_request_gets_a_fresh_tick_mark() {
    /// Два кадра: на первом заявка на A, на втором — перецеливание на B.
    fn retarget(
        mut step: Local<u8>,
        mut query: Query<(Entity, &mut Movable)>,
        mut commands: Commands,
    ) {
        *step += 1;
        let end_tile = match *step {
            1 => IVec2::new(50, 50),
            2 => IVec2::new(70, 70),
            _ => return,
        };
        for (entity, mut movable) in &mut query {
            movable.to_pathfinding(entity, IVec2::new(10, 10), end_tile, &mut commands);
        }
    }

    let mut app = App::new();
    app.init_resource::<SimTick>()
        .add_systems(Update, (retarget, stamp_pathfinding_requests).chain());
    let pawn = app
        .world_mut()
        .spawn((
            Movable::new(1.0),
            SimPosition::new(tile_center(IVec2::new(10, 10))),
            PreviousSimPosition::new(tile_center(IVec2::new(10, 10))),
        ))
        .id();

    *app.world_mut().resource_mut::<SimTick>() = SimTick(3);
    app.update();
    assert_eq!(
        app.world().get::<RequestedAt>(pawn).expect("метка тика").0,
        3
    );

    // заявка никуда не уехала — диспетчера в этом приложении нет вовсе
    *app.world_mut().resource_mut::<SimTick>() = SimTick(9);
    app.update();

    let request = app.world().get::<PathfindingRequest>(pawn).expect("заявка");
    assert_eq!(request.end_tile, IVec2::new(70, 70));
    assert_eq!(
        app.world().get::<RequestedAt>(pawn).expect("метка тика").0,
        9,
        "перецеленная заявка обязана встать в очередь тиком перецеливания"
    );
}

/// …и слот назначения на НОВУЮ цель, а не заявку, оставшуюся на брошенной.
/// `assign_destination_slots` отбирает по тому же `Added`, поэтому до фикса
/// перецеленная пешка держала `DestinationClaim` на точке, куда уже не идёт.
#[test]
fn a_retarget_over_a_queued_request_moves_the_destination_claim() {
    use crate::movement::destination::slot_of;
    use crate::movement::{DestinationClaim, SlotLab, SlotSearch, assign_destination_slots};

    fn retarget(
        mut step: Local<u8>,
        mut query: Query<(Entity, &mut Movable)>,
        mut commands: Commands,
    ) {
        *step += 1;
        let end_tile = match *step {
            1 => IVec2::new(50, 50),
            2 => IVec2::new(70, 70),
            _ => return,
        };
        for (entity, mut movable) in &mut query {
            movable.to_pathfinding(entity, IVec2::new(10, 10), end_tile, &mut commands);
        }
    }

    // пустая (всюду проходимая) сетка: проверяется раздача слотов, не поиск
    let mut app = app_with(ArcNavmesh(Arc::new(RwLock::new(Navmesh::default()))));
    app.init_resource::<crate::human::HumanStyle>()
        .init_resource::<SlotSearch>()
        .init_resource::<SlotLab>()
        .init_resource::<crate::movement::DestinationClaims>()
        .add_systems(Update, (retarget, assign_destination_slots).chain());
    let pawn = app
        .world_mut()
        .spawn((
            Movable::new(1.0),
            SimPosition::new(tile_center(IVec2::new(10, 10))),
            PreviousSimPosition::new(tile_center(IVec2::new(10, 10))),
        ))
        .id();

    app.update();
    let side = crate::movement::slot_side(
        2.0 * app
            .world()
            .resource::<crate::human::HumanStyle>()
            .body_radius(),
    );
    assert_eq!(
        app.world().get::<DestinationClaim>(pawn).expect("слот").0,
        slot_of(IVec2::new(50, 50), side)
    );

    app.update();

    let claim = app.world().get::<DestinationClaim>(pawn).expect("слот");
    assert_eq!(
        claim.0,
        slot_of(IVec2::new(70, 70), side),
        "слот обязан переехать на новую цель"
    );
    assert!(
        app.world()
            .resource::<crate::movement::DestinationClaims>()
            .is_free(
                slot_of(IVec2::new(50, 50), side),
                Entity::from_raw_u32(0).unwrap()
            ),
        "слот брошенной цели обязан освободиться"
    );
}

/// Сдвиг цели слотом не выбрасывает свежий ответ. Фильтр устаревших ответов
/// в `accept_answer` сверяет `end_tile` ответа с целью в состоянии, поэтому
/// слот обязан переписать заявку и состояние одним движением
/// ([`Movable::retarget`]) — разъехавшись, они выбросили бы каждый найденный
/// путь, и пешка стояла бы в `Pathfinding` вечно.
#[test]
fn a_slot_shifted_target_is_not_staled_out_of_its_answer() {
    use crate::movement::destination::slot_of;
    use crate::movement::{
        DestinationClaim, DestinationClaims, SlotLab, SlotSearch, assign_destination_slots,
    };

    fn file(mut step: Local<u8>, mut query: Query<(Entity, &mut Movable)>, mut commands: Commands) {
        *step += 1;
        if *step != 1 {
            return;
        }
        for (entity, mut movable) in &mut query {
            movable.to_pathfinding(
                entity,
                IVec2::new(10, 10),
                IVec2::new(50, 50),
                &mut commands,
            );
        }
    }

    let mut app = app_with(ArcNavmesh(Arc::new(RwLock::new(Navmesh::default()))));
    app.init_resource::<bevy::diagnostic::DiagnosticsStore>()
        .init_resource::<crate::human::HumanStyle>()
        .init_resource::<SlotSearch>()
        .init_resource::<SlotLab>()
        .init_resource::<DestinationClaims>()
        // тот же порядок, что и в `MovementPlugin`: слот до приёмки
        .add_systems(
            Update,
            (file, assign_destination_slots, listen_for_pathfinding_tasks).chain(),
        );

    // слот желаемой цели уже занят другой пешкой — заявка уедет на соседний
    let side = crate::movement::slot_side(
        2.0 * app
            .world()
            .resource::<crate::human::HumanStyle>()
            .body_radius(),
    );
    let holder = app.world_mut().spawn_empty().id();
    let slot = {
        let mut claims = app.world_mut().resource_mut::<DestinationClaims>();
        claims.sync(side, crate::movement::CLAIM_SEARCH_METERS);
        claims
            .claim_slot(
                holder,
                None,
                IVec2::new(50, 50),
                tile_center(IVec2::new(50, 50)),
                |_| true,
            )
            .expect("слот свободен")
            .0
    };
    app.world_mut()
        .entity_mut(holder)
        .insert(DestinationClaim(slot));

    let pawn = spawn_pawn(&mut app, tile_center(IVec2::new(10, 10)));

    app.update();

    let request = app.world().get::<PathfindingRequest>(pawn).expect("заявка");
    assert_ne!(
        request.end_tile,
        IVec2::new(50, 50),
        "слот обязан сдвинуть цель — иначе тест ничего не проверяет"
    );
    assert_eq!(
        app.world().get::<Movable>(pawn).expect("Movable").state,
        MovableState::Pathfinding(request.end_tile),
        "заявка и состояние обязаны остаться согласными"
    );
    assert_eq!(
        app.world().get::<DestinationClaim>(pawn).expect("слот").0,
        slot_of(request.end_tile, side)
    );

    // ответ на СДВИНУТУЮ цель: устаревшим он не считается
    let end_tile = request.end_tile;
    answer(
        &mut app,
        pawn,
        end_tile,
        Some(vec![tile_center(IVec2::new(10, 10)), tile_center(end_tile)]),
    );
    run_until_answered(&mut app, pawn);

    assert_eq!(
        app.world().get::<Movable>(pawn).expect("Movable").state,
        MovableState::Moving(end_tile),
        "ответ на сдвинутую слотом цель обязан быть принят"
    );
}

// --- переходы Movable ---

/// Пешка в состоянии `Pathfinding` с живой заявкой в очереди — `to_idle`
/// снимает всё трёхместное: путь, состояние, заявку и её метку тика.
#[test]
fn to_idle_cancels_a_request_that_never_left_the_queue() {
    let mut app = App::new();
    app.init_resource::<SimTick>();

    // `MovableState` — поле `Movable`, а не компонент
    let mut movable = Movable::new(1.0);
    movable.state = MovableState::Pathfinding(IVec2::new(50, 50));

    let entity = app
        .world_mut()
        .spawn((
            movable,
            SimPosition::default(),
            PreviousSimPosition::default(),
            PathfindingRequest {
                start_tile: IVec2::new(100, 100),
                end_tile: IVec2::new(50, 50),
            },
            RequestedAt(0),
        ))
        .id();

    // Система, которая зовёт `to_idle`
    fn stop_moving_system(mut query: Query<(&mut Movable, Entity)>, mut commands: Commands) {
        for (mut movable, entity) in query.iter_mut() {
            movable.to_idle(entity, &mut commands, false);
        }
    }

    app.add_systems(Update, stop_moving_system);
    app.update();

    assert!(app.world().get::<PathfindingRequest>(entity).is_none());
    assert!(app.world().get::<RequestedAt>(entity).is_none());
    assert!(matches!(
        app.world().get::<Movable>(entity).expect("Movable").state,
        MovableState::Idle
    ));
    assert!(app.world().get::<NeedsWanderTarget>(entity).is_some());
}

/// Единственный риск фикса: заявка без метки тика. Детерминированный
/// диспетчер требует `&RequestedAt`, и пешка без неё молча застыла бы.
/// Поэтому метка снимается ТОЛЬКО вместе с заявкой, а новая пара рождается
/// вместе: `to_pathfinding` вставляет заявку заново (взводит `Added`), и
/// `stamp_pathfinding_requests` ставит свежую метку.
#[test]
fn a_target_picked_after_a_stop_gets_a_fresh_tick_mark() {
    let mut app = App::new();
    app.init_resource::<SimTick>();

    // `MovableState` — поле `Movable`, а не компонент
    let mut movable = Movable::new(1.0);
    movable.state = MovableState::Pathfinding(IVec2::new(50, 50));

    let entity = app
        .world_mut()
        .spawn((
            movable,
            SimPosition::default(),
            PreviousSimPosition::default(),
            PathfindingRequest {
                start_tile: IVec2::new(100, 100),
                end_tile: IVec2::new(50, 50),
            },
            RequestedAt(0),
        ))
        .id();

    // Система, которая подряд вызывает `to_idle` и `to_pathfinding`
    fn transition_system(mut query: Query<(&mut Movable, Entity)>, mut commands: Commands) {
        for (mut movable, entity) in query.iter_mut() {
            movable.to_idle(entity, &mut commands, false);
            movable.to_pathfinding(
                entity,
                IVec2::new(100, 100),
                IVec2::new(60, 60),
                &mut commands,
            );
        }
    }

    app.add_systems(
        Update,
        (transition_system, stamp_pathfinding_requests).chain(),
    );

    // При `SimTick(5)` проверяем, что новая заявка получила свежую метку
    *app.world_mut().resource_mut::<SimTick>() = SimTick(5);
    app.update();

    assert!(app.world().get::<PathfindingRequest>(entity).is_some());
    assert_eq!(
        app.world()
            .get::<RequestedAt>(entity)
            .expect("RequestedAt")
            .0,
        5,
        "новая заявка обязана иметь метку текущего тика"
    );
}

// --- сетка очереди мирных заявок ---

use super::pathfinding::{
    QueuedWander, on_pathfinding_request_added, on_pathfinding_request_removed,
    on_urgent_path_added, on_urgent_path_removed,
};
use crate::spatial::SpatialGrid;

/// Стенд сетки очереди: ресурс и четыре observers, как их поднимает
/// `MovementPlugin`, — без остального плагина.
fn app_with_queue_index() -> App {
    let mut app = app_with_block();
    app.init_resource::<SpatialGrid<QueuedWander>>()
        .add_observer(on_pathfinding_request_added)
        .add_observer(on_pathfinding_request_removed)
        .add_observer(on_urgent_path_added)
        .add_observer(on_urgent_path_removed);
    app
}

/// Мирная заявка пешке — без `UrgentPath`: то, что попадает в сетку очереди.
fn wander_request(app: &mut App, pawn: Entity, start_tile: IVec2, end_tile: IVec2) {
    app.world_mut().entity_mut(pawn).insert(PathfindingRequest {
        start_tile,
        end_tile,
    });
}

/// Кто стоит в сетке очереди в ячейке точки.
fn queued_near(app: &App, position: Vec2) -> Vec<Entity> {
    let mut seen = Vec::new();
    app.world()
        .resource::<SpatialGrid<QueuedWander>>()
        .for_each_in_cells_around(position, 0.0, |entity| seen.push(entity));
    seen
}

/// Заявка мирного встаёт в сетку очереди и уходит оттуда каждым путём снятия:
/// паника (срочность), возврат срочности назад и despawn. Порядок снятия пары
/// `UrgentPath`/заявка не гарантирован, и оба порядка обязаны вести к одной
/// записи в сетке.
#[test]
fn a_queued_wanderer_enters_the_index_and_leaves_by_every_path() {
    let app = &mut app_with_queue_index();
    let at = tile_center(IVec2::new(50, 50));
    let pawn = spawn_pawn(app, at);
    wander_request(app, pawn, IVec2::new(50, 50), IVec2::new(60, 50));
    app.world_mut().flush();
    assert_eq!(
        queued_near(app, at),
        vec![pawn],
        "заявка не встала в очередь"
    );

    // паника: срочность переводит мирного в срочные — из очереди прочь
    app.world_mut().entity_mut(pawn).insert(UrgentPath);
    app.world_mut().flush();
    assert!(
        queued_near(app, at).is_empty(),
        "срочный остался в очереди мирных"
    );

    // срочность снята, заявка ещё стоит — запись возвращается
    app.world_mut().entity_mut(pawn).remove::<UrgentPath>();
    app.world_mut().flush();
    assert_eq!(queued_near(app, at), vec![pawn], "запись не вернулась");

    // despawn поднимает Remove на компоненте заявки — запись уходит и там
    app.world_mut().despawn(pawn);
    app.world_mut().flush();
    assert!(
        queued_near(app, at).is_empty(),
        "despawn прошёл мимо очереди"
    );
}

/// Диспетчер берёт мирных из сетки очереди: стоящий в кадре уезжает, за кадром
/// ждёт. Выданная запись доживает в сетке до приёмки (выдача ставит таск
/// поверх живой заявки) — чистится пакетным снятием заявки с таском, как его
/// делает `listen_for_pathfinding_tasks`; ожидающая остаётся.
#[test]
fn the_dispatcher_takes_queued_wanderers_from_the_index() {
    AsyncComputeTaskPool::get_or_init(TaskPool::default);
    let app = &mut app_with_queue_index();
    // кадр на зуме 0.1: мирные берутся
    app.insert_resource(Viewport {
        centre: Vec2::ZERO,
        half_extent: Vec2::new(640.0, 360.0),
        zoom: 0.1,
    });
    app.add_systems(Update, dispatch_pathfinding_requests);

    let visible = spawn_pawn(app, Vec2::ZERO);
    wander_request(app, visible, IVec2::new(0, 0), IVec2::new(10, 5));
    let off_screen = spawn_pawn(app, Vec2::new(100_000.0, 0.0));
    wander_request(
        app,
        off_screen,
        IVec2::new(50_000, 0),
        IVec2::new(50_010, 0),
    );
    app.world_mut().flush();
    app.update();

    assert!(
        app.world().get::<PathfindingTask>(visible).is_some(),
        "стоящая в кадре заявка не уехала из сетки очереди"
    );
    assert!(
        app.world().get::<PathfindingTask>(off_screen).is_none(),
        "заявка за кадром уехала вопреки гейту видимости"
    );
    // выдача держит заявку (и запись сетки) на месте — до приёмки
    assert_eq!(
        queued_near(app, Vec2::ZERO),
        vec![visible],
        "выданная заявка обязана дожить в сетке до приёмки"
    );
    // приёмка: тот же пакет, что снимает `listen_for_pathfinding_tasks`
    app.world_mut()
        .entity_mut(visible)
        .remove::<(PathfindingTask, PathfindingRequest)>();
    app.world_mut().flush();
    assert!(
        queued_near(app, Vec2::ZERO).is_empty(),
        "принятая заявка осталась в сетке очереди"
    );
    assert_eq!(
        queued_near(app, Vec2::new(100_000.0, 0.0)),
        vec![off_screen],
        "ожидающая заявка потерялась из сетки очереди"
    );
}

/// На общем плане мирные не берутся вовсе — даже из сетки очереди, даже стоя в
/// самом центре кадра: сбор по ячейкам не отменяет зум-отсечку.
#[test]
fn no_queued_wanderer_is_dispatched_at_the_wide_zoom() {
    AsyncComputeTaskPool::get_or_init(TaskPool::default);
    let app = &mut app_with_queue_index();
    app.insert_resource(Viewport {
        centre: Vec2::ZERO,
        half_extent: Vec2::new(640.0, 360.0),
        zoom: 0.8,
    });
    app.add_systems(Update, dispatch_pathfinding_requests);

    let pawn = spawn_pawn(app, Vec2::ZERO);
    wander_request(app, pawn, IVec2::new(0, 0), IVec2::new(10, 5));
    app.world_mut().flush();
    app.update();

    assert!(app.world().get::<PathfindingTask>(pawn).is_none());
    assert_eq!(
        queued_near(app, Vec2::ZERO),
        vec![pawn],
        "не уехавшая заявка обязана остаться в очереди"
    );
}
