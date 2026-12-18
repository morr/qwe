use std::time::Duration;

use bevy::ecs::system::RunSystemOnce;

use super::*;
use crate::grid::world_to_tile;
use crate::human::behavior::{FLEE_REPATH_PERIOD, flee as near_flee, panic};
use crate::human::components::{HumanFirstWanderTag, HumanWanderTag};
use crate::human::decide::{FLEE_STEP, flee_target};
use crate::movement::PathfindingRequest;
use crate::rng::decision_stream;
use crate::settings::{HUMAN_FLEE_SPEED, HUMAN_WALK_SPEED, HUMAN_WANDER_PAUSE};
use crate::spatial::SpatialGrid;

/// Кадр двора: центр карты, зум внутрь города, полкадра 300 м. Пешки
/// дальше ~360 м (300 · VIEW_MARGIN) — вне кадра с запасом.
fn view(zoom: f32) -> Viewport {
    Viewport {
        centre: crate::settings::MAP_SIZE / 2.0,
        half_extent: Vec2::splat(300.0),
        zoom,
    }
}

/// Двор LOD: поведенческий двор плюс сетки, стиль, сид, телеметрия и кадр.
fn lod_yard(zoom: f32) -> App {
    let mut app = crate::sim_yard::behavior_yard();
    app.init_resource::<SpatialGrid<Human>>()
        .init_resource::<SpatialGrid<Demon>>()
        .init_resource::<HumanStyle>()
        .init_resource::<WorldSeed>()
        .init_resource::<Telemetry>()
        .init_resource::<FarWalking>()
        .insert_resource(view(zoom));
    app
}

/// Мирная пешка: `pause_zero` — пауза закончена, цель выбирается первым
/// же срезом; `far` — уже в дальних (маркер и срез по номеру).
fn spawn_pawn(app: &mut App, pawn_id: u32, position: Vec2, pause_zero: bool, far: bool) -> Entity {
    let bundle = (
        Transform::from_translation(position.extend(0.0)),
        Human,
        HumanWanderTag,
        SimPosition::new(position),
        Movable::new(1.0),
        Pace(0.0),
        WanderHeading(Vec2::X),
        PawnId(pawn_id),
        WanderIndex::ready(),
        WanderPause(if pause_zero {
            Timer::from_seconds(0.0, TimerMode::Once)
        } else {
            WanderPause::default().0
        }),
    );
    if !far {
        return app.world_mut().spawn(bundle).id();
    }
    // дальняя: срез — тем же единственным писателем, что и на demote
    // (механизм срезов), ярус рукой
    let id = app.world_mut().spawn(bundle).id();
    {
        let mut commands = app.world_mut().commands();
        insert_slice(&mut commands, id, pawn_id);
        commands.entity(id).insert(FarTag);
    }
    app.world_mut().flush();
    id
}

/// Демон, видимый и сетке, и запросу позиций.
fn spawn_demon(app: &mut App, position: Vec2) {
    let demon = app
        .world_mut()
        .spawn((Demon, SimPosition::new(position)))
        .id();
    app.world_mut()
        .resource_mut::<SpatialGrid<Demon>>()
        .insert(demon, position);
}

/// Есть ли у пешки маркер среза `S`.
macro_rules! has_slice {
    ($app:expr, $entity:expr, $s:literal) => {
        $app.world().get::<FarSlice<$s>>($entity).is_some()
    };
}

/// Непроходимое — 3×3 тайла вокруг точки; свободные соседи только за кольцом.
fn block_ground(app: &App, point: Vec2) {
    let navmesh = app.world().resource::<crate::navigation::ArcNavmesh>();
    let tile = navmesh.0.read().unwrap().to_tile(point);
    for x in tile.x - 1..=tile.x + 1 {
        for y in tile.y - 1..=tile.y + 1 {
            navmesh.0.write().unwrap().set_passable(x, y, false);
        }
    }
}

fn ground_stale(app: &App, pawn: Entity) -> bool {
    app.world().get::<Movable>(pawn).unwrap().ground_stale
}

/// Снять метку рукой — как это сделал бы срез, проверивший проходимое место.
fn disarm_ground_check(app: &mut App, pawn: Entity) {
    app.world_mut()
        .get_mut::<Movable>(pawn)
        .unwrap()
        .ground_stale = false;
}

/// Пешка поднята из `blocked`: стоит не там и на проходимом тайле.
fn assert_lifted(app: &App, pawn: Entity, blocked: Vec2) {
    let position = app.world().get::<SimPosition>(pawn).unwrap().get();
    let navmesh = app.world().resource::<crate::navigation::ArcNavmesh>();
    assert_ne!(position, blocked, "пешка не поднята из непроходимого");
    assert!(
        navmesh.0.read().unwrap().is_passable(
            navmesh.0.read().unwrap().to_tile(position).x,
            navmesh.0.read().unwrap().to_tile(position).y
        ),
        "новое место проходимо: {position:?}"
    );
}

/// Свежая пешка вне кадра уходит в дальние первым же проходом — без
/// выдержки: расселение 200k не должно копить очередь заявок, пока
/// выдержка тикает.
#[test]
fn a_fresh_pawn_outside_the_frame_goes_far_without_dwell() {
    let mut app = lod_yard(0.2);
    let far_away = crate::settings::MAP_SIZE / 2.0 + Vec2::X * 3000.0;
    let pawn = spawn_pawn(&mut app, 3, far_away, false, false);

    app.world_mut()
        .run_system_once(assign_lod_tiers)
        .expect("проход");

    assert!(
        app.world().get::<FarTag>(pawn).is_some(),
        "пешка обязана уйти в дальние"
    );
    assert_eq!(
        app.world().get::<Visibility>(pawn),
        Some(&Visibility::Hidden),
        "спрайт дальней пешки скрыт"
    );
    assert!(has_slice!(app, pawn, 3), "срез — по номеру пешки");
}

/// Пешка в кадре остаётся ближней, выдержка заново полная.
#[test]
fn a_pawn_inside_the_frame_stays_near() {
    let mut app = lod_yard(0.2);
    let inside = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 4, inside, false, false);

    app.world_mut()
        .run_system_once(assign_lod_tiers)
        .expect("проход");

    assert!(app.world().get::<FarTag>(pawn).is_none());
    assert_eq!(
        app.world().get::<LodDwell>(pawn),
        Some(&LodDwell(LodDwell::FULL))
    );
}

/// Городской зум опустошает Near целиком: пешка В КАДРЕ тоже уходит в
/// дальние, без выдержки — на этом зуме мирных не диспетчит никто.
#[test]
fn the_city_zoom_empties_near_entirely() {
    let mut app = lod_yard(0.8); // ≥ CITY_ZOOM
    let inside = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 5, inside, false, false);
    app.world_mut()
        .entity_mut(pawn)
        .insert(LodDwell(LodDwell::FULL));

    app.world_mut()
        .run_system_once(assign_lod_tiers)
        .expect("проход");

    assert!(
        app.world().get::<FarTag>(pawn).is_some(),
        "на городском зуме Near пуст — даже пешка в кадре"
    );
}

/// Promote возвращает спрайт, снимает срез и ставит оба конца
/// интерполяции из сим-позиции.
#[test]
fn promote_returns_the_sprite_and_the_slice() {
    let mut app = lod_yard(0.2);
    let inside = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 2, inside, false, true);
    app.world_mut()
        .resource_mut::<SpatialGrid<Human>>()
        .insert(pawn, inside);

    app.world_mut()
        .run_system_once(assign_lod_tiers)
        .expect("проход");

    assert!(
        app.world().get::<FarTag>(pawn).is_none(),
        "пешка в кадре — обратно в Near"
    );
    assert_eq!(
        app.world().get::<Visibility>(pawn),
        Some(&Visibility::Visible)
    );
    assert!(!has_slice!(app, pawn, 2));
    assert_eq!(
        app.world().get::<LodDwell>(pawn),
        Some(&LodDwell(LodDwell::FULL))
    );
    // оба конца интерполяции — на сим-позиции: лерп не дёрнет пешку
    // из устаревшего прошлого
    let position = app.world().get::<SimPosition>(pawn).unwrap().get();
    assert_eq!(
        app.world().get::<PreviousSimPosition>(pawn).unwrap().get(),
        position
    );
    assert_eq!(
        app.world()
            .get::<Transform>(pawn)
            .unwrap()
            .translation
            .truncate(),
        position
    );
}

/// Demote снимает ждущую заявку: дальние заявок не подают, а оставленная
/// — это очередь диспетчера, которую Фаза 2 обязана опустошить.
#[test]
fn demote_cancels_a_pending_request() {
    use crate::movement::{MovableState, PathfindingRequest, RequestedAt};

    let mut app = lod_yard(0.2);
    let far_away = crate::settings::MAP_SIZE / 2.0 + Vec2::X * 3000.0;
    let pawn = spawn_pawn(&mut app, 6, far_away, false, false);
    let mut entity = app.world_mut().entity_mut(pawn);
    entity.insert((
        PathfindingRequest {
            start_tile: IVec2::new(1, 1),
            end_tile: IVec2::new(2, 2),
        },
        RequestedAt(0),
    ));
    entity.get_mut::<Movable>().unwrap().state = MovableState::Pathfinding(IVec2::new(2, 2));

    app.world_mut()
        .run_system_once(assign_lod_tiers)
        .expect("проход");

    assert!(app.world().get::<FarTag>(pawn).is_some());
    assert!(
        app.world().get::<PathfindingRequest>(pawn).is_none(),
        "заявка снята"
    );
    assert!(
        app.world().get::<RequestedAt>(pawn).is_none(),
        "метка тика снята"
    );
    assert!(matches!(
        app.world().get::<Movable>(pawn).unwrap().state,
        MovableState::Idle
    ));
}

/// Гонка demote → выбор цели (находка №105, разбор №112): демод в этом кадре
/// закрывается точкой синхронизации цепочки — сборщик видит пешку уже с
/// `FarTag` и заявки не подаёт. Падает и на `chain_ignore_deferred`, и на
/// потерю `Without<FarTag>` у сборщика — на оба замка инварианта «дальняя
/// пешка не держит заявки».
#[test]
fn a_pawn_demoted_this_frame_is_not_picked_this_frame() {
    use crate::movement::MovableState;

    let mut app = lod_yard(0.2);
    app.init_resource::<crate::map::WorldMap>();
    let far_away = crate::settings::MAP_SIZE / 2.0 + Vec2::X * 3000.0;
    let pawn = spawn_pawn(&mut app, 7, far_away, true, false);

    app.add_systems(
        Update,
        (assign_lod_tiers, crate::human::pick_wander_targets).chain(),
    );
    app.world_mut().run_schedule(Update);

    assert!(app.world().get::<FarTag>(pawn).is_some(), "демод прошёл");
    assert!(
        app.world().get::<PathfindingRequest>(pawn).is_none(),
        "демотированная в этом кадре пешка подала заявку — сборщик увидел её ближней"
    );
    assert!(matches!(
        app.world().get::<Movable>(pawn).unwrap().state,
        MovableState::Idle
    ));
}

/// Promote посреди бегства возвращает срочность: заявка бегства теперь
/// обслуживается вне очереди, как у всякого ближнего беглеца.
#[test]
fn promote_mid_flee_restores_urgency() {
    let mut app = lod_yard(0.2);
    let inside = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 7, inside, false, true);
    app.world_mut()
        .entity_mut(pawn)
        .insert(FleeRepath::default());
    app.world_mut()
        .resource_mut::<SpatialGrid<Human>>()
        .insert(pawn, inside);

    app.world_mut()
        .run_system_once(assign_lod_tiers)
        .expect("проход");

    assert!(
        app.world().get::<UrgentPath>(pawn).is_some(),
        "срочность возвращена"
    );
    // ближняя форма бегства (№129): тег бегства вернулся, мирного — нет
    assert!(app.world().get::<HumanFleeTag>(pawn).is_some());
    assert!(app.world().get::<HumanWanderTag>(pawn).is_none());
    assert!(app.world().get::<FarTag>(pawn).is_none());
}

/// Спасение при promote — писатель `SimPosition` мимо шага и среза, и
/// людская сетка обязана о нём узнать: беглец, которого прямая бегства
/// оставила в непроходимом у самой границы ячеек, после спасения числится
/// там, где стоит, а не в покинутой ячейке — иначе для захвата демонов,
/// сбора паники и следующего promote он невидим, пока не пересечёт границу
/// снова. Спрайт и оба конца интерполяции — тоже из точки спасения: на паузе
/// интерполяция не работает, и пешка осталась бы нарисованной в стене.
#[test]
fn a_fleeing_pawn_rescued_on_promote_moves_in_the_grid_and_on_screen() {
    let mut app = lod_yard(0.2);
    let centre = crate::settings::MAP_SIZE / 2.0;
    // граница ячеек сетки внутри кадра двора: последняя перед центром
    let edge = (centre.x / crate::spatial::CELL_SIZE).floor() * crate::spatial::CELL_SIZE;
    // непроходимое — стеной вплотную к границе слева, три тайла шириной и пять
    // рядов: свободные соседи у пешки только справа от границы, то есть в
    // следующей ячейке сетки, куда бы ни кинул кольцевой поиск
    let (stuck, tile) = {
        let navmesh = app.world().resource::<crate::navigation::ArcNavmesh>();
        let navmesh = navmesh.0.read().unwrap();
        let tile = navmesh.to_tile(Vec2::new(edge - 0.5, centre.y));
        (navmesh.tile_center(tile), tile)
    };
    for x in tile.x - 3..=tile.x {
        for y in tile.y - 2..=tile.y + 2 {
            app.world()
                .resource::<crate::navigation::ArcNavmesh>()
                .0
                .write()
                .unwrap()
                .set_passable(x, y, false);
        }
    }
    let pawn = spawn_pawn(&mut app, 9, stuck, false, true);
    app.world_mut()
        .entity_mut(pawn)
        .insert(FleeRepath::default());
    app.world_mut()
        .resource_mut::<SpatialGrid<Human>>()
        .insert(pawn, stuck);

    app.world_mut()
        .run_system_once(assign_lod_tiers)
        .expect("проход");

    let position = app.world().get::<SimPosition>(pawn).unwrap().get();
    assert!(
        position.x >= edge,
        "пешка не спасена: {stuck:?} -> {position:?}"
    );
    assert_eq!(
        app.world()
            .get::<Transform>(pawn)
            .unwrap()
            .translation
            .truncate(),
        position,
        "спрайт остался в непроходимом"
    );
    assert_eq!(
        app.world().get::<PreviousSimPosition>(pawn).unwrap().get(),
        position
    );
    let grid = app.world().resource::<SpatialGrid<Human>>();
    // ровно одна ячейка — без кольца соседних: запись в соседней ячейке
    // не должна сходить за запись в той, где пешка стоит
    let mut around = Vec::new();
    grid.for_each_in_rect(position, position, |entity| around.push(entity));
    assert_eq!(
        around,
        vec![pawn],
        "спасённая не найдлась в ячейке, где стоит"
    );
    let mut behind = Vec::new();
    grid.for_each_in_rect(stuck, stuck, |entity| behind.push(entity));
    assert!(
        behind.is_empty(),
        "запись осталась в покинутой ячейке: {behind:?}"
    );
}

/// Дальняя пешка, стоящая в непроходимом тайле, поднимается своим же срезом —
/// не дожидаясь promote: с её тайла не бывает прямой видимости, и без подъёма
/// она стоит насмерть, а демон у стены рядом не может ни добить, ни
/// броситься. Стоящая на проходимом не трогается — проверка не должна
/// перетаскивать всех стоящих дальних.
#[test]
fn a_far_pawn_standing_in_impassable_ground_is_lifted_by_its_slice() {
    let mut app = lod_yard(0.2);
    let centre = crate::settings::MAP_SIZE / 2.0;
    // непроходимое — 3×3 тайла вокруг точки; пешка в центре, свободные
    // соседи только за кольцом
    let stuck = {
        let navmesh = app.world().resource::<crate::navigation::ArcNavmesh>();
        let tile = navmesh.0.read().unwrap().to_tile(centre);
        for x in tile.x - 1..=tile.x + 1 {
            for y in tile.y - 1..=tile.y + 1 {
                navmesh.0.write().unwrap().set_passable(x, y, false);
            }
        }
        crate::grid::tile_center(tile)
    };
    let pawn = spawn_pawn(&mut app, 2, stuck, false, true);
    // бегущая: демон рядом, первая перепрокладка уже должна была случиться
    spawn_demon(&mut app, stuck + Vec2::X * 20.0);
    let mut repath = FleeRepath::default();
    repath.0.almost_finish();
    app.world_mut().entity_mut(pawn).insert(repath);
    app.world_mut()
        .resource_mut::<SpatialGrid<Human>>()
        .insert(pawn, stuck);
    // соседка на проходимом, того же среза: её срез трогать не должен
    let spared_at = stuck + Vec2::X * 10.0;
    let spared = spawn_pawn(&mut app, 10, spared_at, false, true);

    app.world_mut()
        .run_system_once(far_slice::<2>)
        .expect("срез");

    let position = app.world().get::<SimPosition>(pawn).unwrap().get();
    let navmesh = app.world().resource::<crate::navigation::ArcNavmesh>();
    let lifted_to = navmesh.0.read().unwrap().to_tile(position);
    assert_ne!(position, stuck, "пешка не поднята из непроходимого");
    assert!(
        navmesh
            .0
            .read()
            .unwrap()
            .is_passable(lifted_to.x, lifted_to.y),
        "новое место проходимо: {position:?}"
    );
    assert_eq!(
        app.world().get::<PreviousSimPosition>(pawn).unwrap().get(),
        position,
        "оба конца интерполяции — в точке подъёма"
    );
    let grid = app.world().resource::<SpatialGrid<Human>>();
    let mut found = Vec::new();
    grid.for_each_in_rect(position, position, |entity| found.push(entity));
    assert_eq!(found, vec![pawn], "сетка знает новое место");
    assert_eq!(
        app.world().get::<SimPosition>(spared).unwrap().get(),
        spared_at,
        "стоящая на проходимом не тронута"
    );
    // подъём — это `to_idle`: он ставит метку заново, следующий срез
    // проверит новое место; проверенного на проходимом срез больше не спрашивает
    assert!(ground_stale(&app, pawn), "подъём перевзводит проверку");
    assert!(!ground_stale(&app, spared), "проходимое место проверено");
}

/// Проверка — не каждым срезом: проверенного на проходимом срез не
/// спрашивает, пока не случится событие. (Старый код поднял бы пешку на
/// втором срезе — сетку под ней перекрасили.)
#[test]
fn a_standing_far_pawn_is_not_rechecked_until_an_event_arms_it() {
    let mut app = lod_yard(0.2);
    let centre = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 5, centre, false, true);

    app.world_mut()
        .run_system_once(far_slice::<5>)
        .expect("срез");

    assert_eq!(
        app.world().get::<SimPosition>(pawn).unwrap().get(),
        centre,
        "на проходимом месте пешка стоит"
    );
    assert!(!ground_stale(&app, pawn), "проверка сдана");

    block_ground(&app, centre);
    app.world_mut()
        .run_system_once(far_slice::<5>)
        .expect("срез");

    assert_eq!(
        app.world().get::<SimPosition>(pawn).unwrap().get(),
        centre,
        "без события сетку не перечитывают"
    );
}

/// Сайт «приход после шага»: прямая дальней проверяется точками через
/// полтайла, а остановиться может и в непроходимом — приход обязан взвести
/// проверку, и следующий срез поднимет.
#[test]
fn a_far_pawn_arriving_on_blocked_ground_is_lifted_on_its_next_slice() {
    let mut app = lod_yard(0.2);
    let center = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 0, center, true, true); // срез 0

    app.world_mut()
        .run_system_once(far_slice::<0>)
        .expect("срез");

    // шаг среза (dt = 8 тиков) обязан довести до цели за один раз
    let target = {
        let mut movable = app.world_mut().get_mut::<Movable>(pawn).unwrap();
        movable.speed = 2000.0;
        *movable.path.front().unwrap()
    };
    disarm_ground_check(&mut app, pawn);
    block_ground(&app, target);
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(Duration::from_secs_f32(8.0 / 64.0));

    app.world_mut()
        .run_system_once(far_slice::<0>)
        .expect("срез");

    assert!(
        matches!(
            app.world().get::<Movable>(pawn).unwrap().state,
            MovableState::Idle
        ),
        "пришла"
    );
    assert!(
        app.world()
            .get::<crate::movement::NeedsWanderTarget>(pawn)
            .is_some()
    );
    assert!(ground_stale(&app, pawn), "приход взвёл проверку");
    assert_eq!(
        app.world().get::<SimPosition>(pawn).unwrap().get(),
        target,
        "пришла точно на перекрашенную цель"
    );

    app.world_mut()
        .run_system_once(far_slice::<0>)
        .expect("срез");

    assert_lifted(&app, pawn, target);
}

/// Сайт «успокоение посреди прямой»: где остановилась, там и стоит —
/// успокоение взводит проверку, следующий срез поднимает.
#[test]
fn a_far_runner_calming_down_on_blocked_ground_is_lifted_on_its_next_slice() {
    let mut app = lod_yard(0.2);
    let center = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 4, center, false, true);
    let mut repath = FleeRepath::default();
    repath.0.almost_finish();
    app.world_mut().entity_mut(pawn).insert(repath);
    disarm_ground_check(&mut app, pawn);
    block_ground(&app, center);

    // срез со временем: стоящий беглец спрашивает только на такте таймера (№110),
    // а при `dt = 0` взведённый таймер не звонит
    slice(&mut app, 4);

    assert!(
        app.world().get::<HumanWanderTag>(pawn).is_some(),
        "успокоилась"
    );
    assert_eq!(
        app.world().get::<SimPosition>(pawn).unwrap().get(),
        center,
        "в срезе успокоения её не подняло"
    );
    assert!(ground_stale(&app, pawn), "успокоение взвело проверку");

    app.world_mut()
        .run_system_once(far_slice::<4>)
        .expect("срез");

    assert_lifted(&app, pawn, center);
}

/// Сайт «demote»: ближнего на паузе из непроходимого не спасал никто, и в
/// дальние он входит мимо `to_idle` — demote сам взводит проверку.
#[test]
fn a_near_pawn_demoted_on_blocked_ground_is_lifted_on_its_first_slice() {
    let mut app = lod_yard(0.2);
    let far_away = crate::settings::MAP_SIZE / 2.0 + Vec2::X * 3000.0;
    let at = {
        let navmesh = app.world().resource::<crate::navigation::ArcNavmesh>();
        crate::grid::tile_center(navmesh.0.read().unwrap().to_tile(far_away))
    };
    block_ground(&app, at);
    let pawn = spawn_pawn(&mut app, 3, at, false, false);
    disarm_ground_check(&mut app, pawn);

    app.world_mut()
        .run_system_once(assign_lod_tiers)
        .expect("проход");

    assert!(
        app.world().get::<FarTag>(pawn).is_some(),
        "пешка обязана уйти в дальние"
    );
    assert!(ground_stale(&app, pawn), "demote взвёл проверку");
    assert_eq!(app.world().get::<SimPosition>(pawn).unwrap().get(), at);

    app.world_mut()
        .run_system_once(far_slice::<3>)
        .expect("срез");

    assert_lifted(&app, pawn, at);
}

/// Demote посреди бегства снимает срочность — заявки у дальних нет, и
/// маркер «обслуживать вне очереди» обязан уйти вместе с ней.
#[test]
fn demote_mid_flee_drops_urgency() {
    let mut app = lod_yard(0.2);
    let far_away = crate::settings::MAP_SIZE / 2.0 + Vec2::X * 3000.0;
    let pawn = spawn_pawn(&mut app, 8, far_away, false, false);
    app.world_mut()
        .entity_mut(pawn)
        .remove::<HumanWanderTag>()
        .insert((HumanFleeTag, FleeRepath::default(), UrgentPath));

    app.world_mut()
        .run_system_once(assign_lod_tiers)
        .expect("проход");

    assert!(app.world().get::<FarTag>(pawn).is_some());
    assert!(
        app.world().get::<UrgentPath>(pawn).is_none(),
        "срочность снята"
    );
    // дальняя форма бегства (№129): остался один таймер
    assert!(app.world().get::<HumanFleeTag>(pawn).is_none());
    assert!(app.world().get::<FleeRepath>(pawn).is_some());
}

/// Ходок, вошедший в кадр ПЕШКОМ при стоячей камере, возвращается
/// сердцебиением прохода: promote не имеет права жить только на движении
/// камеры — у срезной пешки нет другого способа стать ближней.
#[test]
fn a_walker_entering_the_frame_is_promoted_on_a_standing_camera() {
    let mut app = lod_yard(0.2);
    let far_away = crate::settings::MAP_SIZE / 2.0 + Vec2::X * 3000.0;
    let inside = crate::settings::MAP_SIZE / 2.0;
    // ближняя вне кадра: первый проход (кадр «двинулся») demote'ит её
    let pawn = spawn_pawn(&mut app, 3, far_away, false, false);
    app.world_mut()
        .run_system_cached(assign_lod_tiers)
        .expect("проход");
    assert!(app.world().get::<FarTag>(pawn).is_some(), "ушла в дальние");

    // пешка дошла до кадра сама, камера не двигалась: позиция и сетка —
    // от promote; из трёх проходов два — ранние выходы, третий — сердцебиение.
    // Компонент заменяется целиком — тест имитирует тик-переезд, у которого
    // нет системы, чтобы пройти через дверь
    app.world_mut()
        .entity_mut(pawn)
        .insert(SimPosition::new(inside));
    app.world_mut()
        .resource_mut::<SpatialGrid<Human>>()
        .insert(pawn, inside);
    for _ in 0..3 {
        app.world_mut()
            .run_system_cached(assign_lod_tiers)
            .expect("проход");
    }

    assert!(
        app.world().get::<FarTag>(pawn).is_none(),
        "стоячая камера обязана вернуть пешку в кадре в ближние"
    );
    assert_eq!(
        app.world().get::<Visibility>(pawn),
        Some(&Visibility::Visible)
    );
}

/// Дальнее блуждание: цель — прогулка в конусе, путь — прямая из одной
/// точки, БЕЗ заявки на поиск.
#[test]
fn a_far_wanderer_walks_a_direct_path_without_a_request() {
    let mut app = lod_yard(0.2);
    let center = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 0, center, true, true); // срез 0

    app.world_mut()
        .run_system_once(far_slice::<0>)
        .expect("срез");

    let movable = app.world().get::<Movable>(pawn).unwrap();
    assert!(
        matches!(movable.state, MovableState::Moving(_)),
        "пешка идёт, а не ждёт"
    );
    assert_eq!(movable.path.len(), 1, "путь-прямая — одна точка");
    assert!(
        app.world()
            .get::<crate::movement::PathfindingRequest>(pawn)
            .is_none(),
        "дальние заявок не подают"
    );
    assert!(
        app.world().get::<HumanFirstWanderTag>(pawn).is_none(),
        "первая цель выбрана — тег снят"
    );
}

/// Срез считает идущих своей восьмой — перепись дальней: архетипный счётчик
/// их не видит (стоящая и идущая делят архетип).
#[test]
fn the_slice_tallies_its_walkers() {
    let mut app = lod_yard(0.2);
    let center = crate::settings::MAP_SIZE / 2.0;
    spawn_pawn(&mut app, 0, center, true, true); // срез 0
    spawn_pawn(&mut app, 8, center, true, true); // срез 0
    spawn_pawn(&mut app, 16, center, false, true); // срез 0, стоит на паузе
    spawn_pawn(&mut app, 1, center, true, true); // срез 1 — не в этом обходе

    // уход встаёт командой — первым срезом тег ещё не виден; второй считает
    for _ in 0..2 {
        app.world_mut()
            .run_system_once(far_slice::<0>)
            .expect("срез");
    }
    let tally = &app.world().resource::<FarWalking>().0;
    assert_eq!(tally[0], 2, "две идущие среза 0");
    assert!(tally.iter().enumerate().all(|(s, n)| s == 0 || *n == 0));
}

/// Promote возвращает ближнюю форму тегов по состоянию, а не по тому, с чем
/// пешка пришла: дальняя идёт без тега движения и с замороженным тегом цели.
#[test]
fn promote_returns_the_near_form() {
    use crate::movement::{MovableState, MovableStateMovingTag, PathfindingRequest, RequestedAt};

    let mut app = lod_yard(0.2);
    let inside = crate::settings::MAP_SIZE / 2.0;
    let walker = spawn_pawn(&mut app, 2, inside, true, true);
    let stander = spawn_pawn(&mut app, 3, inside + Vec2::X, true, true);
    let waiter = spawn_pawn(&mut app, 4, inside + Vec2::Y, true, true);
    {
        let world = app.world_mut();
        let mut entity = world.entity_mut(walker);
        entity.get_mut::<Movable>().unwrap().state = MovableState::Moving(IVec2::X);
        entity.get_mut::<Movable>().unwrap().path = [inside + Vec2::X * 20.0].into();
        entity.insert(NeedsWanderTarget);
        world
            .entity_mut(stander)
            .insert((MovableStateMovingTag, NeedsWanderTarget));
        // как у настоящей: ждущая ответа стоит без тега цели (`to_pathfinding`
        // его снимает), с заявкой
        world
            .entity_mut(waiter)
            .remove::<NeedsWanderTarget>()
            .insert((
                PathfindingRequest {
                    start_tile: IVec2::new(1, 1),
                    end_tile: IVec2::new(2, 2),
                },
                RequestedAt(0),
            ));
        world.entity_mut(waiter).get_mut::<Movable>().unwrap().state =
            MovableState::Pathfinding(IVec2::new(2, 2));
        let mut grid = world.resource_mut::<SpatialGrid<Human>>();
        for pawn in [walker, stander, waiter] {
            grid.insert(pawn, inside);
        }
    }

    app.world_mut()
        .run_system_once(assign_lod_tiers)
        .expect("проход");

    let form = |pawn: Entity| {
        let world = app.world();
        let entity = world.entity(pawn);
        (
            entity.get::<NeedsWanderTarget>().is_some(),
            entity.get::<MovableStateMovingTag>().is_some(),
        )
    };
    assert_eq!(form(walker), (false, true), "идущей — тег движения");
    assert_eq!(form(stander), (true, false), "стоящей — тег цели");
    assert_eq!(form(waiter), (false, false), "ждущей ответа — ничего");
    assert!(
        app.world().get::<PathfindingRequest>(waiter).is_some(),
        "заявка ждущей на месте"
    );
}

/// Срезная система трогает только свой срез: пешка среза 0 не
/// обрабатывается системой среза 1 — «нулевой пропуск» обязателен, иначе
/// перебор всех дальних на каждом тике.
#[test]
fn a_slice_system_touches_only_its_own_slice() {
    let mut app = lod_yard(0.2);
    let center = crate::settings::MAP_SIZE / 2.0;
    let of_zero = spawn_pawn(&mut app, 0, center, true, true); // 0 % 8 = 0
    let of_one = spawn_pawn(&mut app, 1, center, true, true); // 1 % 8 = 1

    app.world_mut()
        .run_system_once(far_slice::<1>)
        .expect("срез");

    assert!(
        matches!(
            app.world().get::<Movable>(of_one).unwrap().state,
            MovableState::Moving(_)
        ),
        "пешка среза 1 обработана"
    );
    assert!(
        matches!(
            app.world().get::<Movable>(of_zero).unwrap().state,
            MovableState::Idle
        ),
        "пешка среза 0 не тронута чужой системой"
    );
}

/// Тест различий яруса (план К3, «повторные пины»): бегство ступенью общее
/// ([`flee_pass`]), маршрутом ярусы расходятся — путь-прямая без заявки — и
/// БЕЗ `UrgentPath`: срочность имеет смысл только у заявки, которой нет.
#[test]
fn a_far_runner_flees_along_a_direct_path() {
    let mut app = lod_yard(0.2);
    let center = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 2, center, false, true);
    // демон к западу → бежать на восток
    spawn_demon(&mut app, center - Vec2::X * 20.0);
    let mut repath = FleeRepath::default();
    repath.0.almost_finish();
    app.world_mut().entity_mut(pawn).insert(repath);

    app.world_mut()
        .run_system_once(far_slice::<2>)
        .expect("срез");

    let movable = app.world().get::<Movable>(pawn).unwrap();
    assert!(
        matches!(movable.state, MovableState::Moving(_)),
        "беглец получил путь-прямую"
    );
    let heading = app.world().get::<WanderHeading>(pawn).unwrap().0;
    assert!(heading.x > 0.9, "курс — прочь от демона, а не {heading:?}");
    assert!(
        app.world().get::<UrgentPath>(pawn).is_none(),
        "дальнему не положено"
    );
}

/// Тест различий яруса (план К3, «повторные пины»): сбор паники ступенью
/// общий ([`panic_pass`]), записью перехода ярусы расходятся только
/// срочностью — у дальнего заявки нет, и `UrgentPath` не вставляется.
#[test]
fn a_far_wanderer_panics_from_a_demon_in_the_cells() {
    let mut app = lod_yard(0.2);
    let center = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 3, center, false, true);
    // демон в сетке людей не нужен: сбор идёт по ней, пешку в неё ставим
    app.world_mut()
        .resource_mut::<SpatialGrid<Human>>()
        .insert_in_lane(pawn, center);
    spawn_demon(&mut app, center - Vec2::X * 20.0);

    app.world_mut().run_system_once(panic).expect("сбор");

    assert!(app.world().get::<FleeRepath>(pawn).is_some(), "пешка бежит");
    // дальняя форма бегства (№129): таймер под стоящим тегом мирного
    assert!(app.world().get::<HumanWanderTag>(pawn).is_some());
    assert!(app.world().get::<HumanFleeTag>(pawn).is_none());
    assert!(
        app.world().get::<UrgentPath>(pawn).is_none(),
        "заявки нет — срочности нет"
    );
    assert_eq!(
        app.world().get::<Movable>(pawn).unwrap().speed,
        Pace(0.0).speed(HUMAN_FLEE_SPEED, HumanStyle::default().spread())
    );
}

/// Дальнее бегство успокаивается той же лестницей: демонов в ячейках нет —
/// мирный шаг, пауза из потока, теги поменяны.
#[test]
fn a_far_runner_calms_down_without_demons() {
    let mut app = lod_yard(0.2);
    let center = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 4, center, false, true);
    let mut repath = FleeRepath::default();
    repath.0.almost_finish();
    app.world_mut().entity_mut(pawn).insert(repath);

    app.world_mut()
        .run_system_once(far_slice::<4>)
        .expect("срез");

    assert!(
        app.world().get::<HumanWanderTag>(pawn).is_some(),
        "успокоилась"
    );
    assert!(app.world().get::<HumanFleeTag>(pawn).is_none());
    assert!(app.world().get::<FleeRepath>(pawn).is_none());
    assert_eq!(
        app.world().get::<Movable>(pawn).unwrap().speed,
        Pace(0.0).speed(HUMAN_WALK_SPEED, HumanStyle::default().spread())
    );
}

/// Спасение за краем — на срезе, в общую телеметрию: инвариант
/// `alive + killed + escaped` не различает ярусов.
#[test]
fn a_far_runner_escapes_at_the_edge() {
    let mut app = lod_yard(0.2);
    // беглец у кромки (но вне полосы спасения); дальняя форма бегства —
    // таймер под тегом мирного (№129), и идущая спрашивает лестницу каждым
    // срезом: без демона двора она успокоится до шага — демон восточнее,
    // путь бегства — прочь от него, за край; шаг среза (dt = K тиков) выносит
    let middle = crate::settings::MAP_SIZE.y / 2.0;
    let edge = Vec2::new(4.0, middle);
    let pawn = spawn_pawn(&mut app, 5, edge, false, true);
    let mut movable = Movable::new(50.0);
    movable.state = MovableState::Moving(IVec2::new(0, 50));
    movable.path = [Vec2::new(-5.0, middle)].into();
    app.world_mut().entity_mut(pawn).insert((
        FleeRepath::default(),
        movable,
        MovableStateMovingTag,
    ));
    spawn_demon(&mut app, edge + Vec2::X * 20.0);
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(Duration::from_secs_f32(1.0 / 64.0));

    app.world_mut()
        .run_system_once(far_slice::<5>)
        .expect("срез");

    assert!(
        app.world().get_entity(pawn).is_err(),
        "пешка спаслась и деспауннулась"
    );
    assert_eq!(app.world().resource::<Telemetry>().escaped, 1);
}

/// Пин Фазы 2: под тумблером детерминизма дальних не существует вовсе —
/// `FarTag` не появляется за целый прогон реплей-двора. Сломается, если
/// LOD-системы переведут из `SimPipeline::Live` в общую ветку.
#[test]
fn no_far_tag_appears_in_a_deterministic_run() {
    let yard = crate::map::world_fixtures::crowded_yard();
    let mut navmesh = crate::navigation::Navmesh::default();
    navmesh.fill_from_mapdata(&yard.map);
    let mut app = crate::determinism::replay::replay_app(yard.map, navmesh, yard.portal, 7, 64);
    crate::determinism::replay::run_to_tick(
        &mut app,
        96,
        &[1],
        crate::determinism::replay::Progress::Silent,
    );

    let far = app.world_mut().query::<&FarTag>().iter(app.world()).count();
    assert_eq!(
        far, 0,
        "детерминированный прогон завёл {far} дальних: LOD обязан жить только в Live"
    );
}

// ── характеристический пин К3 (docs/deepening-plan.md, «К3», шаг 1) ─────────

/// Характеристический пин К3: та же пешка — тот же `PawnId`, тот же сид, тот
/// же номер решения — делает в обоих ярусах одинаковые броски. Накрыты три
/// общие ступени: сбор паники (период перепрокладки), бегство (шаг до цели),
/// успокоение (пауза). Оракул каждого броска — тот же вывод потока из номера
/// решения, каким его берут обе копии: `decision_stream(seed, Human,
/// pawn_id, номер)` с тем же диапазоном; он ловит и лишний, и пропущенный
/// бросок на любой из копий.
///
/// Красный на нынешнем коде — находка для владельца (какая из копий права);
/// объединение двух копий в один механизм без его слова не начинается.
/// Зелёный обязан пережить объединение бит-в-бит: там те же числа снимаются
/// с одного механизма, и пин его держит.
///
/// Мирная ветка (выбор цели прогулки) пином не накрыта: дальний гуляет без
/// поручений и перебрасывает остылкой — различие по задумке, на объединении
/// она станет тестом различий яруса.
#[test]
fn the_same_pawn_rolls_the_same_dice_in_both_tiers() {
    let center = crate::settings::MAP_SIZE / 2.0;
    let demon_at = center - Vec2::X * 20.0;
    const PAWN: u32 = 3;
    let seed = WorldSeed::default().0;

    // ── сбор паники: период перепрокладки из потока паникующего ────────
    let mut near = lod_yard(0.2);
    let pawn_near = spawn_pawn(&mut near, PAWN, center, false, false);
    near.world_mut()
        .resource_mut::<SpatialGrid<Human>>()
        .insert_in_lane(pawn_near, center);
    spawn_demon(&mut near, demon_at);

    let mut far = lod_yard(0.2);
    let pawn_far = spawn_pawn(&mut far, PAWN, center, false, true);
    far.world_mut()
        .resource_mut::<SpatialGrid<Human>>()
        .insert_in_lane(pawn_far, center);
    spawn_demon(&mut far, demon_at);

    near.world_mut()
        .run_system_once(panic)
        .expect("ближний сбор");
    far.world_mut()
        .run_system_once(panic)
        .expect("дальний сбор");

    let period_oracle =
        decision_stream(seed, RngDomain::Human, PAWN, 1).random_range(FLEE_REPATH_PERIOD);
    let near_period = near
        .world()
        .get::<FleeRepath>(pawn_near)
        .expect("ближний паникует")
        .0
        .duration()
        .as_secs_f32();
    let far_period = far
        .world()
        .get::<FleeRepath>(pawn_far)
        .expect("дальний паникует")
        .0
        .duration()
        .as_secs_f32();
    assert_eq!(
        near_period, period_oracle,
        "ближний сбор взял не решение №1"
    );
    assert_eq!(far_period, period_oracle, "дальний сбор взял не решение №1");
    assert_eq!(
        near.world().get::<WanderIndex>(pawn_near),
        Some(&WanderIndex(2)),
        "ближний сбор сдвинул счётчик не на одно решение"
    );
    assert_eq!(
        far.world().get::<WanderIndex>(pawn_far),
        Some(&WanderIndex(2)),
        "дальний сбор сдвинул счётчик не на одно решение"
    );
    assert_eq!(
        near.world().get::<Movable>(pawn_near).unwrap().speed,
        far.world().get::<Movable>(pawn_far).unwrap().speed,
        "скорость бегства на сборе у ярусов разная"
    );

    // ── ступень бегства: бросок один, маршрут разный (заявка / путь-прямая)
    let tick = Duration::from_secs_f32(1.0 / 64.0);
    near.world_mut().resource_mut::<Time>().advance_by(tick);
    far.world_mut().resource_mut::<Time>().advance_by(tick);
    near.world_mut()
        .run_system_once(near_flee)
        .expect("ближнее бегство");
    far.world_mut()
        .run_system_once(far_slice::<3>)
        .expect("дальний срез");

    assert_eq!(
        near.world().get::<WanderIndex>(pawn_near),
        Some(&WanderIndex(3)),
        "ближнее бегство израсходовало не одно решение"
    );
    assert_eq!(
        far.world().get::<WanderIndex>(pawn_far),
        Some(&WanderIndex(3)),
        "дальнее бегство израсходовало не одно решение"
    );
    let away = far.world().get::<WanderHeading>(pawn_far).unwrap().0;
    assert_eq!(
        near.world().get::<WanderHeading>(pawn_near).unwrap().0,
        away,
        "курс прочь от демона у ярусов разный"
    );
    let step_oracle =
        decision_stream(seed, RngDomain::Human, PAWN, 2).random_range(FLEE_STEP.0..FLEE_STEP.1);
    let expected_target = flee_target(center, away, step_oracle);
    let far_path = far.world().get::<Movable>(pawn_far).unwrap().path.clone();
    assert_eq!(far_path.len(), 1, "путь-прямая — одна точка");
    assert_eq!(
        far_path[0], expected_target,
        "дальний взял шаг не из решения №2"
    );
    let near_request = near
        .world()
        .get::<PathfindingRequest>(pawn_near)
        .expect("ближний беглец подал заявку");
    assert_eq!(
        near_request.end_tile,
        world_to_tile(expected_target),
        "просев ближнего ушёл с жребия дальней копии"
    );

    // ── успокоение: пауза из того же потока, решение №3 (двор заново, как
    // в живом мире — через тики и ответы, а не подряд в одном кадре) ──────
    let mut near_calm = lod_yard(0.2);
    let calm_near = spawn_pawn(&mut near_calm, PAWN, center, false, false);
    let mut repath = FleeRepath::default();
    repath.0.set_duration(Duration::from_secs_f32(near_period));
    repath.0.almost_finish();
    near_calm
        .world_mut()
        .entity_mut(calm_near)
        .remove::<HumanWanderTag>()
        .insert((HumanFleeTag, repath, WanderIndex(3)));
    near_calm
        .world_mut()
        .resource_mut::<Time>()
        .advance_by(tick);
    near_calm
        .world_mut()
        .run_system_once(near_flee)
        .expect("ближнее успокоение");

    let mut far_calm = lod_yard(0.2);
    let calm_far = spawn_pawn(&mut far_calm, PAWN, center, false, true);
    let mut repath = FleeRepath::default();
    repath.0.set_duration(Duration::from_secs_f32(far_period));
    repath.0.almost_finish();
    far_calm
        .world_mut()
        .entity_mut(calm_far)
        .remove::<HumanWanderTag>()
        .insert((HumanFleeTag, repath, WanderIndex(3)));
    far_calm.world_mut().resource_mut::<Time>().advance_by(tick);
    far_calm
        .world_mut()
        .run_system_once(far_slice::<3>)
        .expect("дальнее успокоение");

    let pause_oracle = decision_stream(seed, RngDomain::Human, PAWN, 3)
        .random_range(HUMAN_WANDER_PAUSE.0..HUMAN_WANDER_PAUSE.1);
    let near_pause = near_calm
        .world()
        .get::<WanderPause>(calm_near)
        .expect("пауза успокоения")
        .0
        .duration()
        .as_secs_f32();
    let far_pause = far_calm
        .world()
        .get::<WanderPause>(calm_far)
        .expect("пауза успокоения")
        .0
        .duration()
        .as_secs_f32();
    assert_eq!(
        near_pause, pause_oracle,
        "ближнее успокоение взяло не решение №3"
    );
    assert_eq!(
        far_pause, pause_oracle,
        "дальнее успокоение взяло не решение №3"
    );
    assert_eq!(
        near_calm.world().get::<WanderIndex>(calm_near),
        Some(&WanderIndex(4)),
        "ближнее успокоение израсходовало не одно решение"
    );
    assert_eq!(
        far_calm.world().get::<WanderIndex>(calm_far),
        Some(&WanderIndex(4)),
        "дальнее успокоение израсходовало не одно решение"
    );
    assert!(
        near_calm.world().get::<HumanWanderTag>(calm_near).is_some()
            && far_calm.world().get::<HumanWanderTag>(calm_far).is_some(),
        "успокоение обязано вернуть тег прогулки обоим ярусам"
    );
    assert!(
        near_calm.world().get::<FleeRepath>(calm_near).is_none()
            && far_calm.world().get::<FleeRepath>(calm_far).is_none(),
        "успокоение обязано снять таймер перепрокладки обоим ярусам"
    );
    assert_eq!(
        near_calm.world().get::<Movable>(calm_near).unwrap().speed,
        far_calm.world().get::<Movable>(calm_far).unwrap().speed,
        "скорость прогулки на успокоении у ярусов разная"
    );
}

/// Та же пешка, сменившая ярус посреди бегства, продолжает свой поток: сбор
/// паники снял ближний, ступень бегства — дальний срез, и цель та же, что у
/// пешки, прожившей обе ступени целиком в дальних. Личность пешки не зависит
/// от яруса — бросок определяется номером решения, а не тем, чья система его
/// сняла; объединение обязано это сохранить.
#[test]
fn a_pawn_switching_tiers_mid_flee_keeps_its_dice() {
    let center = crate::settings::MAP_SIZE / 2.0;
    let demon_at = center - Vec2::X * 20.0;

    // пешка паникует ближним сбором и уходит в дальние: маркер яруса и срез
    // ставит demote, срочность уходит вместе с ярусом
    let mut switched = lod_yard(0.2);
    let switch_pawn = spawn_pawn(&mut switched, 3, center, false, false);
    switched
        .world_mut()
        .resource_mut::<SpatialGrid<Human>>()
        .insert_in_lane(switch_pawn, center);
    spawn_demon(&mut switched, demon_at);
    switched
        .world_mut()
        .run_system_once(panic)
        .expect("ближний сбор");
    switched
        .world_mut()
        .entity_mut(switch_pawn)
        .remove::<UrgentPath>()
        .insert((FarTag, FarSlice::<3>));

    // контроль: та же пешка с тем же сидом делает обе ступени в дальних
    let mut plain = lod_yard(0.2);
    let plain_pawn = spawn_pawn(&mut plain, 3, center, false, true);
    plain
        .world_mut()
        .resource_mut::<SpatialGrid<Human>>()
        .insert_in_lane(plain_pawn, center);
    spawn_demon(&mut plain, demon_at);
    plain
        .world_mut()
        .run_system_once(panic)
        .expect("дальний сбор");

    let tick = Duration::from_secs_f32(1.0 / 64.0);
    switched.world_mut().resource_mut::<Time>().advance_by(tick);
    plain.world_mut().resource_mut::<Time>().advance_by(tick);
    switched
        .world_mut()
        .run_system_once(far_slice::<3>)
        .expect("дальний срез переключённой пешки");
    plain
        .world_mut()
        .run_system_once(far_slice::<3>)
        .expect("дальний срез контрольной пешки");

    assert_eq!(
        switched
            .world()
            .get::<WanderHeading>(switch_pawn)
            .unwrap()
            .0,
        plain.world().get::<WanderHeading>(plain_pawn).unwrap().0,
        "курс бегства после смены яруса разъехался с контрольной пешкой"
    );
    assert_eq!(
        switched
            .world()
            .get::<Movable>(switch_pawn)
            .unwrap()
            .path
            .clone()
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        plain
            .world()
            .get::<Movable>(plain_pawn)
            .unwrap()
            .path
            .clone()
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        "цель бегства после смены яруса разъехалась с контрольной пешкой"
    );
    assert_eq!(
        switched.world().get::<WanderIndex>(switch_pawn),
        plain.world().get::<WanderIndex>(plain_pawn),
        "счётчик решений после смены яруса разъехался с контрольной пешкой"
    );
}

fn slice(app: &mut App, index: u8) {
    // один тик времени — срез шагает с `dt = 8 · тик`
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(Duration::from_secs_f64(1.0 / 64.0));
    // срезы объявлены по значению `S` — обход восемью копиями
    match index {
        0 => app.world_mut().run_system_once(far_slice::<0>),
        1 => app.world_mut().run_system_once(far_slice::<1>),
        2 => app.world_mut().run_system_once(far_slice::<2>),
        3 => app.world_mut().run_system_once(far_slice::<3>),
        4 => app.world_mut().run_system_once(far_slice::<4>),
        5 => app.world_mut().run_system_once(far_slice::<5>),
        6 => app.world_mut().run_system_once(far_slice::<6>),
        _ => app.world_mut().run_system_once(far_slice::<7>),
    }
    .expect("срез");
}

/// Окончить паузу пешки рукой — следующий её срез выбирает цель.
fn end_pause(app: &mut App, pawn: Entity) {
    app.world_mut()
        .entity_mut(pawn)
        .get_mut::<WanderPause>()
        .unwrap()
        .0 = Timer::from_seconds(0.0, TimerMode::Once);
}

/// Форма дальней пешки: (тег цели, тег движения, состояние).
fn far_form(app: &App, pawn: Entity) -> (bool, bool, MovableState) {
    let entity = app.world().entity(pawn);
    (
        entity.get::<NeedsWanderTarget>().is_some(),
        entity.get::<MovableStateMovingTag>().is_some(),
        entity.get::<Movable>().unwrap().state.clone(),
    )
}

fn archetype_of(app: &App, pawn: Entity) -> bevy::ecs::archetype::ArchetypeId {
    app.world().entity(pawn).archetype().id()
}

/// Цикл блуждания дальней пешки не переставляет архетип — цена цикла из №104
/// была двумя перестановками `NeedsWanderTarget`. Стоя — ушла — пришла — ушла:
/// архетип один, тег цели стоит всегда, тега движения нет никогда.
#[test]
fn a_far_pawn_cycle_moves_no_archetype() {
    use crate::settings::HUMAN_WALK_SPEED;

    let mut app = lod_yard(0.2);
    let center = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 0, center, true, true); // срез 0
    // шаг среза = 8/64 с: цель в 20–40 м проходится за один шаг
    app.world_mut()
        .entity_mut(pawn)
        .get_mut::<Movable>()
        .unwrap()
        .speed = HUMAN_WALK_SPEED * 200.0;

    slice(&mut app, 0); // выбрала цель и ушла
    let departed = far_form(&app, pawn);
    let archetype = archetype_of(&app, pawn);
    assert!(matches!(departed.2, MovableState::Moving(_)));
    assert!(!departed.1, "тега движения у дальней нет");

    slice(&mut app, 0); // пришла
    let arrived = far_form(&app, pawn);
    assert!(matches!(arrived.2, MovableState::Idle));
    assert!(arrived.0, "тег цели на месте — приход вставил его же");
    assert!(!arrived.1);

    end_pause(&mut app, pawn);
    slice(&mut app, 0); // опять ушла
    let departed_again = far_form(&app, pawn);
    assert!(matches!(departed_again.2, MovableState::Moving(_)));

    slice(&mut app, 0); // и пришла
    let arrived_again = far_form(&app, pawn);
    assert!(matches!(arrived_again.2, MovableState::Idle));

    assert_eq!(archetype_of(&app, pawn), archetype, "архетип цикла один");
    for form in [departed, arrived, departed_again, arrived_again] {
        assert!(form.0 && !form.1, "тег цели заморожен, тега движения нет");
    }
}

/// Характеристический пин: путь тем же срезом под тегами (форма master) и под
/// значениями — один; архетип идущей без тегов не меняется. Заодно держит
/// непрочитанную сторону движка: снятие отсутствующего компонента архетип не
/// двигает.
#[test]
fn the_same_path_by_the_same_slice_under_tags_and_under_values() {
    use crate::movement::MovableStateMovingTag;

    let mut app = lod_yard(0.2);
    let center = crate::settings::MAP_SIZE / 2.0;
    let tagged = spawn_pawn(&mut app, 1, center, false, true); // срез 1
    let valued = spawn_pawn(&mut app, 0, center, false, true); // срез 0
    let target = center + Vec2::X * 30.0;
    let tile = world_to_tile(target);
    {
        let mut entity = app.world_mut().entity_mut(tagged);
        entity
            .insert(MovableStateMovingTag)
            .remove::<NeedsWanderTarget>();
        entity
            .get_mut::<Movable>()
            .unwrap()
            .to_moving_far(tile, [target].into());
        app.world_mut()
            .entity_mut(valued)
            .get_mut::<Movable>()
            .unwrap()
            .to_moving_far(tile, [target].into());
    }
    app.world_mut().flush();
    let archetype_before = archetype_of(&app, valued);

    slice(&mut app, 0);
    slice(&mut app, 1);

    let tagged_form = far_form(&app, tagged);
    let valued_form = far_form(&app, valued);
    assert_eq!(tagged_form.2, valued_form.2, "состояние то же");
    assert_eq!(
        archetype_of(&app, valued),
        archetype_before,
        "архетип не переставлен"
    );
    assert_eq!(
        app.world().get::<Movable>(tagged).unwrap().path,
        app.world().get::<Movable>(valued).unwrap().path,
        "путь тот же"
    );
    assert_eq!(
        app.world().get::<SimPosition>(tagged).unwrap().get(),
        app.world().get::<SimPosition>(valued).unwrap().get(),
        "позиция та же"
    );
}

/// Пришедшая с demote идущая уходит со своим тегом движения: первый же её
/// останов его снимает, тег цели возвращается, а следующий уход тегов не
/// трогает.
#[test]
fn a_pawn_demoted_mid_walk_stops_cleanly() {
    use crate::movement::MovableStateMovingTag;
    use crate::settings::HUMAN_WALK_SPEED;

    let mut app = lod_yard(0.2);
    let far_away = crate::settings::MAP_SIZE / 2.0 + Vec2::X * 3000.0;
    let pawn = spawn_pawn(&mut app, 5, far_away, false, false);
    let target = far_away + Vec2::X * 30.0;
    {
        let mut entity = app.world_mut().entity_mut(pawn);
        entity
            .insert(MovableStateMovingTag)
            .remove::<NeedsWanderTarget>();
        let movable = entity.get_mut::<Movable>().unwrap().into_inner();
        movable.speed = HUMAN_WALK_SPEED * 200.0;
        movable.to_moving_far(world_to_tile(target), [target].into());
    }
    app.world_mut().flush();

    app.world_mut()
        .run_system_once(assign_lod_tiers)
        .expect("проход");
    assert!(app.world().get::<FarTag>(pawn).is_some());
    let demoted = far_form(&app, pawn);
    assert!(demoted.1 && !demoted.0, "ушла со своим тегом движения");

    slice(&mut app, 5); // первый останов — приход
    let stopped = far_form(&app, pawn);
    assert!(matches!(stopped.2, MovableState::Idle));
    assert!(
        stopped.0 && !stopped.1,
        "тег движения снят, тег цели на месте"
    );
    let stopped_archetype = archetype_of(&app, pawn);

    end_pause(&mut app, pawn);
    slice(&mut app, 5); // уход дальней — без тегов
    let departed = far_form(&app, pawn);
    assert!(matches!(departed.2, MovableState::Moving(_)));
    assert_eq!(
        archetype_of(&app, pawn),
        stopped_archetype,
        "уход не переставил архетип"
    );
}

/// Стена к востоку от точки: полоса тайлов в три шириной, от −half до +half
/// метров, — прямой прочь от запада и на восточную прогулку нет.
fn wall_east(app: &App, from: Vec2, half_height: f32) {
    let navmesh = app.world().resource::<crate::navigation::ArcNavmesh>();
    let x = navmesh.0.read().unwrap().to_tile(from + Vec2::X * 12.0).x;
    let y0 = navmesh
        .0
        .read()
        .unwrap()
        .to_tile(from - Vec2::Y * half_height)
        .y;
    let y1 = navmesh
        .0
        .read()
        .unwrap()
        .to_tile(from + Vec2::Y * half_height)
        .y;
    for column in x - 1..=x + 1 {
        for row in y0..=y1 {
            navmesh.0.write().unwrap().set_passable(column, row, false);
        }
    }
}

/// Стоящий беглец без прямой спрашивает демона в такт своему таймеру
/// перепрокладки, а не каждым срезом (№110): между тактами — ни поиска
/// ближайшего, ни броска; счётчик решений стоит.
#[test]
fn a_standing_far_runner_without_a_line_asks_on_its_repath_beat() {
    let mut app = lod_yard(0.2);
    let center = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 5, center, false, true); // срез 5
    spawn_demon(&mut app, center - Vec2::X * 20.0);
    wall_east(&app, center, 14.0); // веер ±34° на 9–15 м: ±10 м
    let mut repath = FleeRepath::default();
    repath.0.set_duration(Duration::from_secs_f32(0.5)); // 4 среза
    repath.0.almost_finish();
    app.world_mut().entity_mut(pawn).insert(repath);

    slice(&mut app, 5); // первый вопрос: луч разбит, одно решение
    assert_eq!(app.world().get::<WanderIndex>(pawn), Some(&WanderIndex(2)));
    assert!(matches!(far_form(&app, pawn).2, MovableState::Idle));

    for _ in 0..3 {
        slice(&mut app, 5); // между тактами
    }
    assert_eq!(
        app.world().get::<WanderIndex>(pawn),
        Some(&WanderIndex(2)),
        "между тактами броска нет"
    );

    slice(&mut app, 5); // такт: 0,5 с
    assert_eq!(
        app.world().get::<WanderIndex>(pawn),
        Some(&WanderIndex(3)),
        "на такте — вопрос"
    );
}

/// Беглец, остановившийся в конце прямой, спрашивает первым же срезом после
/// остановки — событие (`Movable::ground_stale` от `to_idle`) пускает его в
/// вопрос вне такта (№110).
#[test]
fn a_far_runner_asking_after_a_stop_does_not_wait_for_the_beat() {
    let mut app = lod_yard(0.2);
    let center = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 6, center, false, true); // срез 6
    spawn_demon(&mut app, center - Vec2::X * 20.0);
    wall_east(&app, center, 14.0);
    let repath = FleeRepath::default(); // период 1 с — такт далеко
    app.world_mut().entity_mut(pawn).insert(repath);
    {
        let mut movable = app.world_mut().get_mut::<Movable>(pawn).unwrap();
        movable.speed = HUMAN_FLEE_SPEED; // 1 м за срез
        let close = center + Vec2::X * 0.5;
        movable.to_moving_far(world_to_tile(close), [close].into());
    }
    disarm_ground_check(&mut app, pawn); // как после давно прожитого среза

    slice(&mut app, 6); // идёт вне вопроса (Hold) и приходит — `to_idle` взвёл метку
    assert!(matches!(far_form(&app, pawn).2, MovableState::Idle));
    assert_eq!(
        app.world().get::<WanderIndex>(pawn),
        Some(&WanderIndex(1)),
        "идущая не спрашивала точно"
    );

    slice(&mut app, 6); // первый срез после остановки — вопрос без такта
    assert_eq!(
        app.world().get::<WanderIndex>(pawn),
        Some(&WanderIndex(2)),
        "остановка пускает в вопрос первым срезом"
    );
}

/// Отвергнутая цель прогулки — остылка `FAR_STROLL_RETRY`: попытка — одно
/// решение потока, до истечения нижней границы нового броска нет (№110).
#[test]
fn a_rejected_stroll_waits_the_retry_before_asking_again() {
    let mut app = lod_yard(0.2);
    let center = crate::settings::MAP_SIZE / 2.0;
    let pawn = spawn_pawn(&mut app, 7, center, true, true); // срез 7, пауза кончилась
    wall_east(&app, center, 30.0); // конус ±60° на 9–15 м: ±26 м

    slice(&mut app, 7); // бросок разбит — остылка
    let wait = app
        .world()
        .get::<WanderPause>(pawn)
        .unwrap()
        .0
        .duration()
        .as_secs_f32();
    assert!(
        FAR_STROLL_RETRY.0 <= wait && wait < FAR_STROLL_RETRY.1,
        "остылка {wait}"
    );
    assert_eq!(app.world().get::<WanderIndex>(pawn), Some(&WanderIndex(2)));

    for _ in 0..7 {
        slice(&mut app, 7); // 0,875 с — меньше нижней границы
    }
    assert_eq!(
        app.world().get::<WanderIndex>(pawn),
        Some(&WanderIndex(2)),
        "раньше остылки нового броска нет"
    );
}
