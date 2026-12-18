//! Тесты движения: шаг симуляции в `FixedUpdate` по `SimPosition` и
//! интерполяция `Transform` между шагами. Регрессия на «плавность при
//! ускоренном времени»: пока движение жило в `Update` по `Transform`, кадр при
//! высоком `time_scale` покрывал сразу несколько тайлов, промежуточные
//! проскакивались, а на экране сущность рвано прыгала.

use std::collections::VecDeque;
use std::time::Duration;

use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;

use qwe::camera::Viewport;
use qwe::grid::{DEFAULT_NAVTILE_SIZE, tile_center, world_to_tile};
use qwe::loading::{AppState, WorldStarted};
use qwe::movement::{
    DrawMovePaths, Movable, MovableReachedDestinationEvent, MovableState, MovableStateMovingTag,
    MovementPlugin, PreviousSimPosition, SeparationBlock, SeparationExperiments, SeparationHolds,
    SeparationLab, SeparationStats, SeparationSteer, SimPosition,
};
use qwe::navigation::{ArcNavmesh, Backend, PolymeshDebug};
use qwe::spatial::SpatialPlugin;

/// Шаг симуляции в тестах; при навтайле 2 м (дефолт) скорость 20 м/с даёт
/// ровно один тайл за шаг — удобно считать пересечения.
const FIXED_STEP: f32 = 0.1;
const ONE_TILE_PER_STEP: f32 = DEFAULT_NAVTILE_SIZE / FIXED_STEP;

/// Кадр стенда вокруг `centre`: окна и камеры здесь нет, а `Viewport` — ресурс
/// без `Default`, так что стенд обязан вставить его сам, иначе диспетчер и
/// расталкивание молча не проходят валидацию параметров и тест проходит
/// впустую. Зум мельче `CITY_ZOOM` (0.75), иначе расталкивание
/// выключается само; полукадр — окно 1280 × 720 на этом зуме.
fn viewport_at(centre: Vec2) -> Viewport {
    Viewport {
        centre,
        half_extent: Vec2::new(64.0, 36.0),
        zoom: 0.1,
    }
}

/// Приложение с реальным `MovementPlugin`: тесты проверяют в том числе
/// расстановку систем по расписаниям (шаг — в `FixedUpdate`, интерполяция —
/// в `AfterFixedMainLoop`), поэтому плагин берётся целиком, а не по системам.
///
/// `frame_delta` подаётся вручную; `max_delta` поднят, иначе `Time<Virtual>`
/// обрежет дельту на 250 мс по умолчанию и ускорение времени в тесте
/// не проявится.
fn test_app(frame_delta: f32, time_scale: f32) -> App {
    let mut app = App::new();
    let navmesh = ArcNavmesh::default();
    // `SpatialPlugin` нужен не ради сеток, а ради цепочки стадий тика
    // (`TickStage`): движение привязано к стадиям, и без настройки цепочки
    // порядок шага относительно пересборки сетки демонов не задан вовсе
    app.add_plugins((
        MinimalPlugins,
        bevy::state::app::StatesPlugin,
        bevy::input::InputPlugin,
        bevy::diagnostic::DiagnosticsPlugin,
        SpatialPlugin,
        MovementPlugin,
    ))
    .insert_state(AppState::Playing)
    // без рендера у `draw_move_paths` не резолвится `Gizmos`, а падать из-за
    // отладочной отрисовки тест не должен — проверяется симуляция
    .set_error_handler(bevy::ecs::error::warn)
    // бэкенд навигации одним снимком — пустая проходимая сетка, ни меша, ни
    // иерархии. Без ресурса шаг по пути молча не проходит валидацию
    // параметров, и пешки просто стоят
    .insert_resource(Backend::from_grid(navmesh.0.clone()))
    // ту же сетку читают напрямую расталкивание и слоты назначения
    .insert_resource(navmesh)
    // тумблер полимеша: им гейтится расталкивание
    // (`movement::separation_runs`)
    .init_resource::<PolymeshDebug>()
    // кадр — всегда, а не только в тестах про толпу: его берут и диспетчер
    // заявок, и расталкивание, и без ресурса они не проходят валидацию
    .insert_resource(viewport_at(Vec2::ZERO))
    .insert_resource(Time::<Fixed>::from_seconds(FIXED_STEP as f64))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        frame_delta,
    )));

    let mut virtual_time = Time::<Virtual>::default();
    virtual_time.set_max_delta(Duration::from_secs(10));
    virtual_time.set_relative_speed(time_scale);
    app.insert_resource(virtual_time);

    // первый апдейт только инициализирует время (дельта нулевая) — прогоняем
    // его на пустом мире, чтобы каждый последующий был полноценным кадром
    app.update();

    app
}

/// Сущность на центре `start_tile`, идущая по прямой на восток через
/// `tiles` тайлов. Состояние `Moving` задаётся полем, поэтому тег
/// (обычно его ставит `Movable::to_moving`) вставляется руками.
fn spawn_walker(app: &mut App, start_tile: IVec2, tiles: i32, speed: f32) -> (Entity, IVec2) {
    let end_tile = start_tile + IVec2::new(tiles, 0);
    // путь — мировые точки; сеточный поиск отдаёт их центрами тайлов
    let path: VecDeque<Vec2> = (1..=tiles)
        .map(|step| tile_center(start_tile + IVec2::new(step, 0)))
        .collect();
    let start_world = tile_center(start_tile);

    let entity = app
        .world_mut()
        .spawn((
            Movable {
                speed,
                path,
                state: MovableState::Moving(end_tile),
                ground_stale: false,
                last_direction: Vec2::ZERO,
            },
            MovableStateMovingTag,
            Transform::from_translation(start_world.extend(0.0)),
        ))
        .id();

    (entity, end_tile)
}

fn sim_position(app: &App, entity: Entity) -> Vec2 {
    app.world()
        .get::<SimPosition>(entity)
        .expect("sim position")
        .get()
}

/// Один фиксированный шаг проходит столько waypoint'ов, на сколько хватает
/// времени, а не ровно один: остаток времени после waypoint'а тратится дальше.
/// Иначе быстрая сущность упиралась бы в первый тайл пути каждый шаг.
#[test]
fn one_fixed_step_walks_through_several_waypoints() {
    let mut app = test_app(FIXED_STEP, 1.0);
    // на порядок больше, чем нужно на все четыре тайла за шаг
    let (entity, end_tile) =
        spawn_walker(&mut app, IVec2::new(10, 10), 4, ONE_TILE_PER_STEP * 10.0);

    app.update();

    assert_eq!(sim_position(&app, entity), tile_center(end_tile));
    assert!(
        app.world()
            .get::<Movable>(entity)
            .expect("movable")
            .path
            .is_empty()
    );
}

/// Придя в конечный тайл, сущность переходит в `Idle`, теряет тег движения и
/// сообщает о прибытии ровно один раз.
#[test]
fn reaching_the_destination_reports_it_once_and_goes_idle() {
    let mut app = test_app(FIXED_STEP, 1.0);
    let (entity, end_tile) =
        spawn_walker(&mut app, IVec2::new(10, 10), 4, ONE_TILE_PER_STEP * 10.0);

    #[derive(Resource, Default)]
    struct Arrivals(Vec<IVec2>);
    app.init_resource::<Arrivals>();
    app.add_observer(
        |event: On<MovableReachedDestinationEvent>, mut arrivals: ResMut<Arrivals>| {
            arrivals.0.push(event.grid_tile);
        },
    );

    // прибытие фиксируется шагом, следующим за опустошением пути
    for _ in 0..5 {
        app.update();
    }

    assert_eq!(app.world().resource::<Arrivals>().0, vec![end_tile]);
    let movable = app.world().get::<Movable>(entity).expect("movable");
    assert_eq!(movable.state, MovableState::Idle);
    assert!(app.world().get::<MovableStateMovingTag>(entity).is_none());
}

/// Ускорение времени добавляет фиксированных шагов, а не удлиняет каждый:
/// за шаг сущность проходит одно и то же расстояние при `time_scale` 1 и 8,
/// и ни один тайл не проскакивается. Это и есть регрессия на «дырки» в
/// пройденном пути при ускоренной симуляции.
#[test]
fn time_scale_adds_steps_instead_of_stretching_them() {
    /// Позиции на конец каждого фиксированного шага.
    #[derive(Resource, Default)]
    struct StepPositions(Vec<Vec2>);

    fn run(time_scale: f32) -> Vec<Vec2> {
        let mut app = test_app(FIXED_STEP, time_scale);
        app.init_resource::<StepPositions>();
        app.add_systems(
            FixedPostUpdate,
            |query: Query<&SimPosition, With<Movable>>, mut positions: ResMut<StepPositions>| {
                positions
                    .0
                    .extend(query.iter().map(|position| position.get()));
            },
        );
        // 16 тайлов пути хватает и на восемь шагов ускоренного прогона
        spawn_walker(&mut app, IVec2::new(10, 10), 16, ONE_TILE_PER_STEP);

        app.update();
        app.world().resource::<StepPositions>().0.clone()
    }

    let normal = run(1.0);
    let fast = run(8.0);

    assert_eq!(normal.len(), 1, "один кадр при scale 1 — один шаг");
    assert_eq!(fast.len(), 8, "тот же кадр при scale 8 — восемь шагов");

    // шаг всегда один тайл: длина шага не зависит от масштаба времени
    let start = tile_center(IVec2::new(10, 10));
    for (index, position) in fast.iter().enumerate() {
        let previous = if index == 0 { start } else { fast[index - 1] };
        assert!(
            (position.distance(previous) - DEFAULT_NAVTILE_SIZE).abs() < 1e-3,
            "шаг {index} прошёл {} м вместо {DEFAULT_NAVTILE_SIZE}",
            position.distance(previous)
        );
    }
    assert_eq!(
        normal[0], fast[0],
        "первый шаг совпадает при обоих масштабах"
    );

    // ни один тайл не пропущен: тайлы идут подряд от стартового
    let tiles: Vec<IVec2> = fast
        .iter()
        .map(|&position| world_to_tile(position))
        .collect();
    let expected: Vec<IVec2> = (1..=8).map(|step| IVec2::new(10 + step, 10)).collect();
    assert_eq!(tiles, expected);
}

/// `Transform` — визуальная позиция: между фиксированными шагами он лерпится
/// от прошлой сим-позиции к текущей по `overstep_fraction`. Без этого при
/// нескольких шагах на кадр сущность двигалась бы рывками.
#[test]
fn transform_interpolates_between_fixed_steps() {
    // кадр вдвое короче шага: первый кадр делает шаг, второй — половину пути
    let mut app = test_app(FIXED_STEP / 2.0, 1.0);
    let (entity, _) = spawn_walker(&mut app, IVec2::new(10, 10), 16, ONE_TILE_PER_STEP);
    let start = tile_center(IVec2::new(10, 10));

    // два кадра = один фиксированный шаг, остаток нулевой
    app.update();
    app.update();
    let transform = app.world().get::<Transform>(entity).expect("transform");
    assert_eq!(transform.translation.truncate(), start);
    assert_eq!(
        sim_position(&app, entity),
        start + Vec2::new(DEFAULT_NAVTILE_SIZE, 0.0)
    );

    // кадр без шага: остаток 0.5 — визуально сущность на середине шага
    app.update();
    let transform = app.world().get::<Transform>(entity).expect("transform");
    let expected = start + Vec2::new(DEFAULT_NAVTILE_SIZE / 2.0, 0.0);
    assert!(
        transform.translation.truncate().distance(expected) < 1e-3,
        "ожидалась середина шага {expected}, а не {}",
        transform.translation.truncate()
    );
}

/// Перепрокладка на ходу: заявка на новый путь не останавливает сущность — она
/// продолжает идти по старому, пока ответ не пришёл. Регрессия на «убегающие
/// стоят, пока считается pathfind»: между заявкой и ответом проходит минимум
/// кадр, и на ускоренном времени эта пауза съедала четверть времени бегства.
#[test]
fn repathing_keeps_walking_the_old_path() {
    let mut app = test_app(FIXED_STEP, 1.0);
    let (entity, _) = spawn_walker(&mut app, IVec2::new(10, 10), 16, ONE_TILE_PER_STEP);

    app.update();
    let before_repath = sim_position(&app, entity);

    // поведение просит путь к новой цели, как это делает `flee`
    let new_target = IVec2::new(10, 30);
    app.world_mut()
        .run_system_once(
            move |mut commands: Commands, query: Single<(Entity, &SimPosition, &mut Movable)>| {
                let (entity, position, mut movable) = query.into_inner();
                movable.to_pathfinding(
                    entity,
                    world_to_tile(position.get()),
                    new_target,
                    &mut commands,
                );
            },
        )
        .expect("run to_pathfinding once");

    app.update();

    let movable = app.world().get::<Movable>(entity).expect("movable");
    assert_eq!(movable.state, MovableState::Pathfinding(new_target));
    assert!(
        app.world().get::<MovableStateMovingTag>(entity).is_some(),
        "тег движения снят — сущность встала на время расчёта"
    );
    assert!(
        sim_position(&app, entity).x > before_repath.x,
        "сущность не сдвинулась, пока считается новый путь"
    );
}

/// Остановившаяся сущность не дрожит: снимок прошлой позиции снимается со
/// всех сущностей, а не только движущихся, поэтому оба конца интерполяции
/// совпадают и `Transform` стоит ровно на сим-позиции.
#[test]
fn stopped_entity_transform_settles_on_the_sim_position() {
    let mut app = test_app(FIXED_STEP, 1.0);
    let (entity, end_tile) =
        spawn_walker(&mut app, IVec2::new(10, 10), 2, ONE_TILE_PER_STEP * 10.0);

    for _ in 0..5 {
        app.update();
    }

    let destination = tile_center(end_tile);
    assert_eq!(sim_position(&app, entity), destination);
    assert_eq!(
        app.world()
            .get::<PreviousSimPosition>(entity)
            .expect("previous sim position")
            .get(),
        destination
    );
    assert_eq!(
        app.world()
            .get::<Transform>(entity)
            .expect("transform")
            .translation
            .truncate(),
        destination
    );
}

/// Путь дожёван, а ответ перепрокладки ещё не пришёл (`Pathfinding`) —
/// сущность докатывает по последнему вектору вместо остановки.
#[test]
fn coasts_along_last_direction_while_repath_is_pending() {
    let mut app = test_app(FIXED_STEP, 1.0);
    let start = tile_center(IVec2::new(10, 10));
    let entity = app
        .world_mut()
        .spawn((
            Movable {
                speed: ONE_TILE_PER_STEP,
                path: VecDeque::new(),
                state: MovableState::Pathfinding(IVec2::new(50, 10)),
                ground_stale: false,
                last_direction: Vec2::X,
            },
            MovableStateMovingTag,
            Transform::from_translation(start.extend(0.0)),
        ))
        .id();

    for _ in 0..3 {
        app.update();
    }

    let position = sim_position(&app, entity);
    assert!(
        position.x > start.x + DEFAULT_NAVTILE_SIZE,
        "должна была докатить на восток: {position}"
    );
    assert!(
        app.world().get::<MovableStateMovingTag>(entity).is_some(),
        "докат не снимает тег движения"
    );
}

/// Докат упирается в непроходимый тайл — сущность останавливается и теряет
/// тег движения, сквозь стену не проходит.
#[test]
fn coasting_stops_at_an_impassable_tile() {
    let mut app = test_app(FIXED_STEP, 1.0);
    // стена ровно на пути доката: тайл (12, 10)
    app.world()
        .resource::<ArcNavmesh>()
        .write()
        .set_passable(12, 10, false);

    let start = tile_center(IVec2::new(10, 10));
    let entity = app
        .world_mut()
        .spawn((
            Movable {
                speed: ONE_TILE_PER_STEP,
                path: VecDeque::new(),
                state: MovableState::Pathfinding(IVec2::new(50, 10)),
                ground_stale: false,
                last_direction: Vec2::X,
            },
            MovableStateMovingTag,
            Transform::from_translation(start.extend(0.0)),
        ))
        .id();

    for _ in 0..5 {
        app.update();
    }

    let position = sim_position(&app, entity);
    assert!(
        position.x < tile_center(IVec2::new(12, 10)).x - DEFAULT_NAVTILE_SIZE / 2.0,
        "в стену докат не заходит: {position}"
    );
    assert!(
        app.world().get::<MovableStateMovingTag>(entity).is_none(),
        "у стены докат заканчивается и тег снимается"
    );
}

/// Пара перекрывшихся людей в кадре: кадр ставится ресурсом на их середину —
/// расталкивание гейтится вьюпортом, и за его пределами пара просто не
/// разойдётся, а тест прошёл бы впустую.
fn spawn_overlapping_pair(app: &mut App) -> (Entity, Entity) {
    let centre = tile_center(IVec2::new(20, 20));
    app.insert_resource(viewport_at(centre));

    let pawn = |app: &mut App, id: u32, offset: Vec2| {
        app.world_mut()
            .spawn((
                qwe::human::Human,
                qwe::rng::PawnId(id),
                qwe::rng::Species::Human,
                Movable::new(1.0),
                Transform::from_translation((centre + offset).extend(0.0)),
            ))
            .id()
    };
    // 0.2 м между центрами — глубоко внутри дистанции покоя при любом радиусе
    (
        pawn(app, 1, Vec2::new(-0.1, 0.0)),
        pawn(app, 2, Vec2::new(0.1, 0.0)),
    )
}

/// Положительный контроль к тесту ниже: в обычном режиме расталкивание
/// перекрывшуюся пару разводит. Без него тест на детерминизм проходил бы и в
/// том случае, когда система просто не выполняется ни при каких условиях.
#[test]
fn separation_pushes_an_overlapping_pair_apart() {
    let mut app = test_app(FIXED_STEP, 1.0);
    let (left, right) = spawn_overlapping_pair(&mut app);

    for _ in 0..5 {
        app.update();
    }

    let distance = (sim_position(&app, right) - sim_position(&app, left)).length();
    assert!(
        distance > 0.2,
        "пара должна разойтись, а стоит в {distance}"
    );

    // толчок — писатель `SimPosition`: стоячую пешку он сводит концами
    // интерполяции на новое место, иначе она дрожала бы вокруг него до
    // следующего события
    for pawn in [left, right] {
        let pushed = sim_position(&app, pawn);
        assert_eq!(
            app.world()
                .get::<PreviousSimPosition>(pawn)
                .expect("previous sim position")
                .get(),
            pushed,
            "концы интерполяции разведённой пешки обязаны стоять на её месте"
        );
    }
}

/// На сеточной навигации расталкивание не двигает НИКОГО.
///
/// Тот же сторож, что и для детерминизма ниже, и по той же причине: гейт
/// стоит в расписании (`movement::separation_runs`), а система, потерявшая
/// его, собирается и проходит все остальные тесты. Смысл гейта — waypoint'ы
/// сетки стоят в центрах навтайлов, и ходьба возвращает разведённую пару на
/// них же.
#[test]
fn separation_never_runs_on_the_grid_backend() {
    let mut app = test_app(FIXED_STEP, 1.0);
    app.insert_resource(PolymeshDebug {
        enabled: false,
        ..default()
    });
    let (left, right) = spawn_overlapping_pair(&mut app);
    let before = (sim_position(&app, left), sim_position(&app, right));

    for _ in 0..5 {
        app.update();
    }

    assert_eq!(sim_position(&app, left), before.0, "левого не трогают");
    assert_eq!(sim_position(&app, right), before.1, "правого не трогают");
}

/// В детерминированном режиме расталкивание не двигает НИКОГО.
///
/// Оно косметическое, но пишет `SimPosition` и завязано на камеру, зум и
/// `FrameCount` — то есть ровно на то, от чего повтор прогона обязан не
/// зависеть. Гейт стоит в расписании (`movement/mod.rs`), и этот тест
/// стережёт именно его: система, случайно потерявшая `run_if`, собирается и
/// проходит все остальные тесты.
#[test]
fn separation_never_runs_under_determinism() {
    let mut app = test_app(FIXED_STEP, 1.0);
    app.insert_resource(qwe::determinism::Determinism(true));
    let (left, right) = spawn_overlapping_pair(&mut app);
    let before = (sim_position(&app, left), sim_position(&app, right));

    for _ in 0..5 {
        app.update();
    }

    assert_eq!(sim_position(&app, left), before.0, "левого не трогают");
    assert_eq!(sim_position(&app, right), before.1, "правого не трогают");
}

/// Придержанная пешка в дистанции покоя от цели — дошла.
///
/// Стоящий занял подход к цели; идущий упирается в него курсом, придерживается
/// расталкиванием и, раз ближе его всё равно не пустят, засчитывает приход
/// вместо вечного упора. Без придержки и допуска этот walker стоял бы в
/// состоянии `Moving` до скончания века: точка пути снимается только когда шаг
/// покрывает остаток дистанции, а расталкивание отбрасывает его назад ровно
/// настолько, насколько он шагнул.
#[test]
fn a_held_pawn_within_rest_distance_arrives() {
    let mut app = test_app(FIXED_STEP, 1.0);
    let target_tile = IVec2::new(20, 20);
    let target = tile_center(target_tile);
    app.insert_resource(viewport_at(target));

    // стоящий — ровно на цели: идущему остаётся упор, а не обход
    app.world_mut().spawn((
        qwe::human::Human,
        qwe::rng::PawnId(1),
        qwe::rng::Species::Human,
        Movable::new(1.0),
        Transform::from_translation(target.extend(0.0)),
    ));
    let walker = app
        .world_mut()
        .spawn((
            qwe::human::Human,
            qwe::rng::PawnId(2),
            qwe::rng::Species::Human,
            Movable {
                speed: 1.0,
                path: VecDeque::from([target]),
                state: MovableState::Moving(target_tile),
                ground_stale: false,
                last_direction: Vec2::X,
            },
            MovableStateMovingTag,
            // в полутора метрах от цели — внутри дистанции покоя (1.8 м)
            // и внутри перекрытия со стоящим
            Transform::from_translation((target - Vec2::new(1.5, 0.0)).extend(0.0)),
        ))
        .id();

    for _ in 0..30 {
        app.update();
    }

    let movable = app.world().get::<Movable>(walker).expect("walker жив");
    assert_eq!(
        movable.state,
        MovableState::Idle,
        "придержанный у цели должен закончить путь, а не толкаться вечно"
    );
}

/// Новый прогон мира начинается с нулевых счётчиков расталкивания.
///
/// `worst_push` задуман детектором телепорта, а `runs`/`push_metres` стенд
/// (`examples/demos/crowd_demo`) печатает как числа ОДНОГО прогона. Без сброса
/// они мерили бы весь сеанс: рестарт по R остаётся в `Playing`, так что
/// `OnEnter`, которым чистятся карты выдачи, для него не срабатывает вовсе.
/// Отпечаток `a_restart_replays_the_run` сюда не достаёт — под детерминизмом
/// расталкивания нет.
#[test]
fn a_new_run_inherits_no_separation_counters() {
    let mut app = test_app(FIXED_STEP, 1.0);
    spawn_overlapping_pair(&mut app);

    for _ in 0..5 {
        app.update();
    }
    let stats = *app.world().resource::<SeparationStats>();
    assert!(stats.runs > 0, "прогонов не было — тест ничего не мерит");
    assert!(
        stats.worst_push > 0.0,
        "толчков не было — тест ничего не мерит"
    );

    app.world_mut().trigger(WorldStarted);

    let stats = *app.world().resource::<SeparationStats>();
    assert_eq!(stats.runs, 0, "прогоны прошлого мира");
    assert_eq!(stats.worst_push, 0.0, "телепорт прошлого мира");
    assert_eq!(stats.push_metres, 0.0, "метры прошлого мира");
    assert_eq!(stats.overlapping_pairs, 0);
    assert_eq!(stats.anticipated_pairs, 0);
}

/// Приложение с идущим, который курсом упирается в стоящего у него на пути, —
/// после первого полного кадра. Такой упор наполняет все три карты
/// расталкивания: придержку и руление — самим правилом упора, запрет — при
/// включённом скольжении (в игре эта ручка стенда выключена, и карта
/// запретов там не наполняется).
fn app_with_a_blocked_walker() -> (App, Entity) {
    let mut app = test_app(FIXED_STEP, 1.0);
    app.insert_resource(SeparationLab {
        experiments: SeparationExperiments {
            slide: 0.5,
            ..Default::default()
        },
        ..Default::default()
    });
    let centre = tile_center(IVec2::new(20, 20));
    app.insert_resource(viewport_at(centre));

    // стоящий — на линии пути идущего
    app.world_mut().spawn((
        qwe::human::Human,
        qwe::rng::PawnId(1),
        qwe::rng::Species::Human,
        Movable::new(1.0),
        Transform::from_translation(centre.extend(0.0)),
    ));
    // цель — далеко за стоящим: упор не кончится приходом в первом же кадре
    let target_tile = IVec2::new(28, 20);
    let walker = app
        .world_mut()
        .spawn((
            qwe::human::Human,
            qwe::rng::PawnId(2),
            qwe::rng::Species::Human,
            Movable {
                speed: 1.0,
                path: (1..=8)
                    .map(|step| tile_center(IVec2::new(20 + step, 20)))
                    .collect(),
                state: MovableState::Moving(target_tile),
                ground_stale: false,
                last_direction: Vec2::X,
            },
            MovableStateMovingTag,
            Transform::from_translation((centre - Vec2::new(1.5, 0.0)).extend(0.0)),
        ))
        .id();

    // первый полный кадр: шаг ведёт ходока в тело, прогон расталкивания видит упор
    app.update();
    (app, walker)
}

fn separation_maps_are_full(app: &App, walker: Entity) -> bool {
    app.world()
        .resource::<SeparationHolds>()
        .0
        .contains(&walker)
        && app
            .world()
            .resource::<SeparationSteer>()
            .0
            .contains_key(&walker)
        && app
            .world()
            .resource::<SeparationBlock>()
            .0
            .contains_key(&walker)
}

fn separation_maps_are_empty(app: &App) -> bool {
    app.world().resource::<SeparationHolds>().0.is_empty()
        && app.world().resource::<SeparationSteer>().0.is_empty()
        && app.world().resource::<SeparationBlock>().0.is_empty()
}

/// Общий ход трёх тестов ниже: прогон расталкивания наложил на ходока все три
/// карты, затем `switch_off` выключает механизм — и тем же кадром выданное снято.
fn assert_released_by(switch_off: impl FnOnce(&mut App)) {
    let (mut app, walker) = app_with_a_blocked_walker();
    assert!(
        separation_maps_are_full(&app, walker),
        "карты не наполнились — тест ничего не мерит"
    );

    switch_off(&mut app);
    app.update();

    assert!(
        separation_maps_are_empty(&app),
        "выданное расталкиванием не отпущено тем же кадром"
    );
}

/// Расталкивание, выключенное сменой режима посреди игры, отпускает пешки тем
/// же кадром. Сетка навигации — первый из двух режимов.
///
/// Прогон чистит свои три карты — придержку, руление, запрет — сам, но только
/// пока идёт. Правило режима (`movement::separation_runs`) снимает систему
/// целиком, и чистить некому: переключение навигации на сетку или включение
/// детерминизма посреди игры оставило бы пешку под придержкой прошлого режима,
/// то есть замедленной без причины, пока игрок не поменяет зум. Чистят три
/// системы в `Update` под отрицанием того же правила; тесты стерегут именно
/// их — остальные тесты расталкивания идут при включённом режиме и систему,
/// потерявшую `run_if` или регистрацию, не замечают.
#[test]
fn switching_to_the_grid_releases_what_separation_imposed() {
    assert_released_by(|app| {
        app.insert_resource(PolymeshDebug {
            enabled: false,
            ..Default::default()
        });
    });
}

/// Второй режим: детерминизм — расталкивания в нём нет вовсе.
#[test]
fn switching_on_determinism_releases_what_separation_imposed() {
    assert_released_by(|app| {
        app.insert_resource(qwe::determinism::Determinism(true));
    });
}

/// Отзум за `CITY_ZOOM` (0.75) — тот же исход другим путём: режим
/// не менялся, прогон идёт и сам чистит карты у своего зума-гейта. Без этого
/// придержанный последним прогоном перед отзумом остался бы придержанным
/// навсегда — на таком отдалении перекрытие не читается и механизм выключен.
#[test]
fn zooming_out_releases_what_separation_imposed() {
    assert_released_by(|app| {
        app.insert_resource(Viewport {
            zoom: 0.8,
            ..viewport_at(Vec2::ZERO)
        });
    });
}

// --- читатель клавиши M: тумблер путей без гейта состояния (пин, звено №151) ---

/// Стойка читателя клавиши M: плагины те же, что у [`test_app`], но мир не
/// входил — `AppState` остаётся в умолчании (`Loading`). Рендера нет, и с
/// зажжённым тумблером `draw_move_paths` не резолвит `Gizmos`: обработчик
/// ошибок — `warn`, иначе стойка падала бы на отладочной отрисовке.
fn loading_app() -> App {
    let mut app = App::new();
    app.set_error_handler(bevy::ecs::error::warn);
    app.add_plugins((
        MinimalPlugins,
        bevy::state::app::StatesPlugin,
        bevy::input::InputPlugin,
        bevy::diagnostic::DiagnosticsPlugin,
        SpatialPlugin,
        MovementPlugin,
    ))
    .init_state::<AppState>();
    app
}

/// Нажим M на один прогон `Update`. `InputSystems` чистят `just_pressed` в
/// `PreUpdate`, которого под `run_schedule` нет, — нажим доживает до системы;
/// `release` перед `press` годится и для второго нажатия.
fn press_m(app: &mut App) {
    let world = app.world_mut();
    let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
    keys.release(KeyCode::KeyM);
    keys.press(KeyCode::KeyM);
    world.run_schedule(Update);
}

/// M не гейтен на состояние — как N и G в `ui/debug`: клавиша только
/// переворачивает ресурс, заведённый при сборке плагина. Мир не поднимался —
/// нажим проходит без паники, переворачивает тумблер, и тот держится через
/// кадр без нажима. Пин статус-кво (звено №151).
#[test]
fn the_movepath_hotkey_flips_the_toggle_before_the_world_is_up() {
    let mut app = loading_app();
    assert_eq!(
        app.world().resource::<State<AppState>>().get(),
        &AppState::Loading
    );
    assert!(!app.world().resource::<DrawMovePaths>().0);

    press_m(&mut app);

    assert!(
        app.world().resource::<DrawMovePaths>().0,
        "M в `Loading` переворачивает тумблер"
    );

    // `just_pressed` под `run_schedule` не чистится (`release` его не трогает —
    // это делает `InputSystems` в `PreUpdate`), и кадр без нажима иначе
    // читал бы всё ещё зажатую клавишу
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .clear_just_pressed(KeyCode::KeyM);
    app.world_mut().run_schedule(Update);

    assert!(
        app.world().resource::<DrawMovePaths>().0,
        "кадр без нажима тумблер не трогает"
    );

    press_m(&mut app);

    assert!(
        !app.world().resource::<DrawMovePaths>().0,
        "второе нажатие гасит тумблер"
    );
}
