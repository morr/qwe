use super::build::{inflate_ring, ribbon_outline};
use super::*;
use crate::map::world_fixtures;
use crate::settings::{
    MAP_SIZE, POLYMESH_CHUNK_TARGET_METERS, POLYMESH_FLAT_CHUNK_METERS, POLYMESH_SEARCH_DELTA,
    POLYMESH_SEARCH_STEPS,
};
use bevy::app::TaskPoolPlugin;
use qwe_osm::fixture;
use qwe_osm::model::WaterKind;

/// Сторона чанка для тестов иерархии — продакшн-цель (`CHUNK_TARGET_METERS`):
/// тесты иерархии и швов обязаны мерить тот размер, который собирает мир.
/// (Чанк больше карты — это плоский режим, `POLYMESH_FLAT_CHUNK_METERS`;
/// его тесты зовут по имени, строки 333 и 378.)
const CHUNK_METERS: f32 = POLYMESH_CHUNK_TARGET_METERS;

/// Водоток через всю ширину карты — без моста он обязан рассечь её
/// надвое даже у самой кромки (клип расширен наружу, втянутый оставлял
/// бы обходную щель вдоль границы).
fn input_with(roads: Vec<RoadLine>) -> PolymeshInput {
    PolymeshInput {
        buildings: vec![],
        water: vec![],
        water_lines: vec![WaterLine {
            points: vec![Vec2::new(0.0, 500.0), Vec2::new(MAP_SIZE.x, 500.0)],
            width: 4.0,
            kind: WaterKind::Stream,
            tunnel: false,
            osm_id: None,
        }],
        walls: vec![],
        fences: vec![],
        roads,
    }
}

/// Пиннит порядок boolean: бордюры и русло блокируют, настил вычитается
/// после них — иначе моста либо нет, либо он перегорожен своим бордюром.
#[test]
fn bridge_deck_opens_a_crossing_over_a_waterway() {
    let from = Vec2::new(300.0, 450.0);
    let to = Vec2::new(300.0, 550.0);

    let severed = build_polymesh(&input_with(vec![]), 0.0, None, None).expect("not cancelled");
    assert!(
        find_path_polymesh(&severed, from, to).is_none(),
        "waterway without a bridge must sever the banks"
    );
    assert!(
        !severed.obstacles.is_empty(),
        "the waterway must survive as a filled obstacle for the overlay"
    );

    let bridge = fixture::bridge(vec![Vec2::new(300.0, 460.0), Vec2::new(300.0, 540.0)], 5.0);
    let bridged =
        build_polymesh(&input_with(vec![bridge]), 0.0, None, None).expect("not cancelled");
    let path = find_path_polymesh(&bridged, from, to)
        .expect("bridge deck must carry a path over the waterway");

    // контракт для `listen_for_pathfinding_tasks`: стартовая точка входит
    // в путь (её там срежут), последняя — цель
    assert_eq!(path.first(), Some(&from), "path must start at `from`");
    assert!(
        path.last().expect("path is non-empty").distance(to) < 0.5,
        "path must end at `to`, got {:?}",
        path.last()
    );
}

/// Маршрут длиной в несколько чанков через единственный проход в стене.
/// Пиннит сшивку швов и коридор разом: без сшивки соседние чанки не
/// связаны и пути нет вовсе, а без прохода в стене граф компонент обязан
/// отказать, не запуская polyanya.
#[test]
fn a_route_crosses_chunks_through_the_only_gap_in_a_wall() {
    let wall = |gap: bool| {
        let x = 2000.0;
        let mut walls = vec![WallLine {
            points: vec![Vec2::new(x, 0.0), Vec2::new(x, 1500.0)],
            width: 6.0,
            osm_id: None,
        }];
        // верхний кусок стены начинается выше прохода — или вплотную,
        // если прохода нет
        walls.push(WallLine {
            points: vec![
                Vec2::new(x, if gap { 1560.0 } else { 1500.0 }),
                Vec2::new(x, MAP_SIZE.y),
            ],
            width: 6.0,
            osm_id: None,
        });
        PolymeshInput {
            buildings: vec![],
            water: vec![],
            water_lines: vec![],
            walls,
            fences: vec![],
            roads: vec![],
        }
    };

    let from = Vec2::new(500.0, 1000.0);
    let to = Vec2::new(3500.0, 1000.0);

    let open = build_polymesh(&wall(true), 0.2, None, Some(CHUNK_METERS)).expect("not cancelled");
    let path = find_path_polymesh(&open, from, to).expect("the gap must carry a path");
    assert_eq!(path.first(), Some(&from));
    assert!(path.last().expect("non-empty").distance(to) < 1.0);
    // путь обязан свернуть к проходу, а не идти напрямик сквозь стену
    assert!(
        path.iter().any(|point| point.y > 1400.0),
        "path must detour to the gap at y=1530: {path:?}"
    );

    let closed =
        build_polymesh(&wall(false), 0.2, None, Some(CHUNK_METERS)).expect("not cancelled");
    assert!(
        find_path_polymesh(&closed, from, to).is_none(),
        "a wall without a gap must sever the map"
    );
}

/// Отказ обязан назвать себя: на меш не садится старт или цель — либо оба
/// сели, но в разные компоненты. Счётчик отказов диспетчера и перепись карманов
/// (`examples/audit/polymesh_pocket_audit`) читают ровно это, и перепутанные
/// ветки стоили бы неверного разбора.
#[test]
fn a_miss_names_the_end_that_failed_or_the_components_apart() {
    let walled = PolymeshInput {
        buildings: vec![],
        water: vec![],
        water_lines: vec![],
        walls: vec![WallLine {
            points: vec![Vec2::new(2000.0, 0.0), Vec2::new(2000.0, MAP_SIZE.y)],
            width: 6.0,
            osm_id: None,
        }],
        fences: vec![],
        roads: vec![],
    };
    let mesh = build_polymesh(&walled, 0.2, None, Some(CHUNK_METERS)).expect("not cancelled");
    let west = Vec2::new(500.0, 1000.0);
    let east = Vec2::new(3500.0, 1000.0);
    // середина стены: до свободного места больше трёх метров — дальше допуска
    // посадки (0.75 м) и кругом, и шагом к напарнику
    let inside = Vec2::new(2000.0, 1000.0);

    assert_eq!(
        search_polymesh(&mesh, west, east),
        Err(PolymeshMiss::ComponentsApart),
        "a wall without a gap must sever the map"
    );
    assert_eq!(
        search_polymesh(&mesh, west, inside),
        Err(PolymeshMiss::GoalOffMesh)
    );
    assert_eq!(
        search_polymesh(&mesh, inside, west),
        Err(PolymeshMiss::StartOffMesh)
    );
    // запрос «сюда же» — не отказ: посадка и цель сели в одну точку, и
    // полилиния состоит из неё дважды — как всякий путь, она начинается
    // с посадки, которую приёмник отбрасывает
    assert_eq!(search_polymesh(&mesh, west, west), Ok(vec![west, west]));

    // посадка: точка на меше сидит сама и называет свою компоненту; три метра
    // в стене не садятся вовсе
    let here = mesh.seat(west).expect("open ground is on the mesh");
    let there = mesh.seat(east).expect("open ground is on the mesh");
    assert_eq!(here.position, west);
    assert_ne!(
        here.component, there.component,
        "the two banks are different components of the mesh"
    );
    assert!(mesh.seat(inside).is_none());
}

/// Карман в углу чанка: область, чей единственный выход на шов — отрезок от
/// узла сетки до первой спаренной вершины (дверь в 15 м от узла, ближе шага
/// подразбиения в 20 м). Оба конца отрезка сшиты — узел отдельным проходом по
/// узлам сетки, пару — сам шов, — так что поиск проходит его как любой
/// внутренний. Но до №91 граф чанков ребра на нём не строил: область
/// оставалась своей компонентой, запрос из неё отказывал `ComponentsApart`,
/// а на плоском меше это обычное свободное место. Перепись №90: 471 из 481
/// карманов — такие.
///
/// Геометрия: Г-образная стена прижимает к узлу сетки (углу чанка) дворик
/// 15×15 м; с запада и юга его ограждает сам шов, по ту сторону — открытое
/// место соседних чанков. Сторона чанка — производственная, как у мира:
/// мельче на этой карте не бывает (`MAX_CHUNKS` поднимает её до 18×13), а
/// длина концевого отрезка задана шагом подразбиения, не стороной чанка.
#[test]
fn a_pocket_in_a_chunk_corner_opens_through_the_seam_ends() {
    use super::seams::node_world;

    let grid = chunk_grid(MAP_SIZE, Some(CHUNK_METERS));
    let chunk_size = MAP_SIZE / grid.as_vec2();
    let node = node_world(UVec2::new(5, 5), chunk_size);
    let (x0, y0) = (node.x, node.y);
    let input = PolymeshInput {
        buildings: vec![],
        water: vec![],
        water_lines: vec![],
        walls: vec![
            fixture::wall(
                vec![
                    Vec2::new(x0 - 100.0, y0 + 18.0),
                    Vec2::new(x0 + 18.0, y0 + 18.0),
                ],
                6.0,
            ),
            fixture::wall(
                vec![
                    Vec2::new(x0 + 18.0, y0 + 18.0),
                    Vec2::new(x0 + 18.0, y0 - 100.0),
                ],
                6.0,
            ),
        ],
        fences: vec![],
        roads: vec![],
    };
    let mesh = build_polymesh(&input, 0.2, None, Some(CHUNK_METERS)).expect("not cancelled");
    let inside = Vec2::new(x0 + 5.0, y0 + 5.0);
    let outside = Vec2::new(x0 - 60.0, y0 - 30.0);

    let result = search_polymesh(&mesh, inside, outside);
    assert!(
        result.is_ok(),
        "the corner pocket must be reachable through the seam ends, got {result:?}"
    );
    let path = result.expect("reachable");
    assert_eq!(path.first(), Some(&inside));
    assert!(
        path.last().expect("non-empty").distance(outside) < 0.5,
        "{path:?}"
    );

    let here = mesh.seat(inside).expect("the pocket is on the mesh");
    let there = mesh.seat(outside).expect("open ground is on the mesh");
    assert_eq!(
        here.component, there.component,
        "one component of the mesh must hold both ends"
    );
}

/// Один дом посреди пустой карты — вокруг него только свободная земля.
fn lone_building_input() -> PolymeshInput {
    let building = fixture::building(
        vec![
            Vec2::new(1000.0, 1000.0),
            Vec2::new(1040.0, 1000.0),
            Vec2::new(1040.0, 1030.0),
            Vec2::new(1000.0, 1030.0),
        ],
        vec![],
    );
    PolymeshInput {
        buildings: vec![building],
        water: vec![],
        water_lines: vec![],
        walls: vec![],
        fences: vec![],
        roads: vec![],
    }
}

/// `contains` строже сеточной проходимости — но только пока радиус агента
/// больше допуска локализации (0.25 м): точка вплотную к стене на меше уже
/// внутри препятствия. Поэтому радиус здесь 1.0, а не игровой дефолт: при
/// 0.2 раздувание целиком помещается в кольцо проб, и `contains` пропускает
/// точку у самой стены (следующий тест). На строгости держится спасение
/// застрявших после постройки меша с новым радиусом — сетка о нём ничего
/// не знает.
#[test]
fn a_point_within_the_agent_radius_of_a_wall_is_off_the_mesh() {
    let mesh = build_polymesh(&lone_building_input(), 1.0, None, None).expect("not cancelled");

    assert!(!mesh.contains(Vec2::new(1020.0, 1015.0)), "внутри дома");
    assert!(
        !mesh.contains(Vec2::new(999.5, 1015.0)),
        "в полуметре от стены при радиусе агента 1 м"
    );
    assert!(
        mesh.contains(Vec2::new(995.0, 1015.0)),
        "в пяти метрах от стены"
    );
}

/// Обратная сторона того же: при игровом дефолте 0.2 раздувание целиком
/// помещается в кольцо проб локализации (`POLYMESH_SEARCH_DELTA`, 0.25 м).
/// Точка в дециметре от стены для `contains` «на меше», хотя точно она внутри
/// раздутого контура — `allows` её пропускает. На Туле таких свободных по
/// сетке центров тайлов около 57,5 тысяч. Пин держит известное послабление, чтобы
/// правка `contains` не прошла молча: вместе с ней правятся её док-комментарий
/// и заметка о допуске в `references/polymesh.md`.
#[test]
fn an_inflation_below_the_localisation_ring_is_invisible_to_contains() {
    let mesh = build_polymesh(&lone_building_input(), 0.2, None, None).expect("not cancelled");

    let near_wall = Vec2::new(999.9, 1015.0);
    assert!(
        mesh.contains(near_wall),
        "0.1 м от стены при радиусе 0.2 — в допуске"
    );
    assert_ne!(
        mesh.nearest_free_point(near_wall),
        Some(near_wall),
        "а точно — вне меша"
    );
}

/// Статус-кво (№154): радиус агента в снап портала не входит, а меш под большим
/// радиусом не обязан держать точку, на которой мир уже играет. Двор с щелью
/// в метр: столбец центров тайлов проходит сквозь щель, сетка держит двор
/// открытым и прунинг не закрывает мир; на 0.2 меш держит то же — портал на
/// меше точно, путь наружу есть. На 0.6 инфляция смыкает щель (1.0 < 2·0.6),
/// двор становится дырой объединения, а её выбрасывает `chunk_layers`
/// (`shape.first()`): портал вне меша точно, мир снаружи цел. По городам то же
/// меряет `examples/audit/polymesh_start_area` на каждом шаге ползунка.
#[test]
fn a_yard_gap_the_grid_holds_open_closes_with_the_agent_radius_and_drops_the_portal() {
    use crate::navigation::{Navmesh, snap_portal_position};
    use qwe_osm::MapData;

    let wall = |min: Vec2, max: Vec2| fixture::building(fixture::rect(min, max), vec![]);
    let mut map = MapData::default();
    map.buildings.extend([
        wall(Vec2::new(966.0, 966.0), Vec2::new(1034.0, 970.0)),
        wall(Vec2::new(966.0, 1030.0), Vec2::new(1034.0, 1034.0)),
        wall(Vec2::new(966.0, 966.0), Vec2::new(970.0, 1034.0)),
        // восточная стена со щелью y ∈ (1000.5, 1001.5): центры тайлов y = 1001
        wall(Vec2::new(1030.0, 966.0), Vec2::new(1034.0, 1000.5)),
        wall(Vec2::new(1030.0, 1001.5), Vec2::new(1034.0, 1034.0)),
    ]);
    let portal = Vec2::new(1001.0, 1001.0);
    let outside = Vec2::new(1201.0, 1001.0);
    let at = |navmesh: &Navmesh, point: Vec2| {
        let tile = navmesh.to_tile(point);
        navmesh.is_passable(tile.x, tile.y)
    };

    // сетка: снап остаётся во дворе, щель проходима, прунинг не закрывает мир
    let mut navmesh = Navmesh::default();
    navmesh.fill_from_mapdata(&map);
    assert_eq!(snap_portal_position(&navmesh, portal), Some(portal));
    navmesh.prune_unreachable(portal);
    assert!(
        at(&navmesh, Vec2::new(1031.0, 1001.0)),
        "щель открыта для сетки"
    );
    assert!(at(&navmesh, outside), "мир снаружи не закрыт прунингом");

    let input = PolymeshInput::from_map(&map);
    let open = build_polymesh(&input, 0.2, None, None).expect("not cancelled");
    assert_eq!(
        open.nearest_free_point(portal),
        Some(portal),
        "0.2: портал на меше"
    );
    assert!(
        find_path_polymesh(&open, portal, outside).is_some(),
        "0.2: из двора есть путь наружу"
    );

    let shut = build_polymesh(&input, 0.6, None, None).expect("not cancelled");
    assert_eq!(
        shut.nearest_free_point(portal),
        None,
        "0.6: двор выброшен, портал вне меша"
    );
    assert_eq!(
        shut.nearest_free_point(outside),
        Some(outside),
        "0.6: мир снаружи цел"
    );
}

/// Остров в реке — это дыра водного мультиполигона (Сите и Сен-Луи в Париже
/// суть inner-кольца «La Seine», и точка старта города стоит на первом из
/// них). Дыра обязана вычитаться из препятствия, как её вычитает сеточный
/// `row_spans`; открывает же остров прорез настила моста, разрезающий водное
/// кольцо. Без моста остров остаётся дырой результата и отбрасывается —
/// недостижимый карман, ровно то, что убивает сеточный `prune_unreachable`.
#[test]
fn an_island_is_walkable_once_a_bridge_reaches_it() {
    // квадратное «русло» с островом-дырой и сараем во дворе острова
    let river = fixture::water_area(
        vec![
            Vec2::new(1000.0, 1000.0),
            Vec2::new(1600.0, 1000.0),
            Vec2::new(1600.0, 1600.0),
            Vec2::new(1000.0, 1600.0),
        ],
        vec![vec![
            Vec2::new(1200.0, 1200.0),
            Vec2::new(1400.0, 1200.0),
            Vec2::new(1400.0, 1400.0),
            Vec2::new(1200.0, 1400.0),
        ]],
    );
    let shed = fixture::building(
        vec![
            Vec2::new(1240.0, 1240.0),
            Vec2::new(1270.0, 1240.0),
            Vec2::new(1270.0, 1270.0),
            Vec2::new(1240.0, 1270.0),
        ],
        vec![],
    );
    let input = |roads: Vec<RoadLine>| PolymeshInput {
        buildings: vec![shed.clone()],
        water: vec![river.clone()],
        water_lines: vec![],
        walls: vec![],
        fences: vec![],
        roads,
    };

    let bank = Vec2::new(1300.0, 900.0);
    let island = Vec2::new(1330.0, 1330.0);

    let severed = build_polymesh(&input(vec![]), 0.4, None, None).expect("not cancelled");
    assert!(
        !severed.contains(island),
        "остров без моста недостижим — дыра результата отбрасывается"
    );

    let bridge = fixture::bridge(
        vec![Vec2::new(1300.0, 950.0), Vec2::new(1300.0, 1300.0)],
        20.0,
    );
    let bridged = build_polymesh(&input(vec![bridge]), 0.4, None, None).expect("not cancelled");
    assert!(
        bridged.contains(island),
        "остров под мостом обязан быть на меше"
    );
    assert!(
        !bridged.contains(Vec2::new(1255.0, 1255.0)),
        "сарай внутри дыры остаётся сплошным: NonZero поднимает обмотку обратно"
    );
    let path = find_path_polymesh(&bridged, bank, island).expect("мост обязан довести до острова");
    assert_eq!(path.first(), Some(&bank));
    assert!(path.last().expect("непустой путь").distance(island) < 1.0);
}

/// Арка пробивает не только свой дом, но и то, что вплотную стоит у её устья:
/// у ворот Тульского кремля осевая прохода кончается на контуре башни, а
/// сразу за ним лежит лента `barrier=city_wall`. Лента меша, обрезанная по
/// концам осевой ровно, оставляла у устья перемычку — двор (весь кремль)
/// становился дырой объединения и уходил в препятствие, хотя сетка, у которой
/// арка — капсула, его пропускала.
#[test]
fn an_arch_opens_a_barrier_lying_right_at_its_mouth() {
    let block = fixture::building(
        vec![
            Vec2::new(1000.0, 1000.0),
            Vec2::new(1100.0, 1000.0),
            Vec2::new(1100.0, 1100.0),
            Vec2::new(1000.0, 1100.0),
        ],
        vec![vec![
            Vec2::new(1010.0, 1010.0),
            Vec2::new(1010.0, 1090.0),
            Vec2::new(1090.0, 1090.0),
            Vec2::new(1090.0, 1010.0),
        ]],
    );
    let input = PolymeshInput {
        buildings: vec![block],
        water: vec![],
        water_lines: vec![],
        // стена вдоль внешней грани, вплотную к устью арки
        walls: vec![fixture::wall(
            vec![Vec2::new(990.0, 999.4), Vec2::new(1110.0, 999.4)],
            1.0,
        )],
        fences: vec![],
        roads: vec![fixture::passage(
            vec![Vec2::new(1050.0, 1000.0), Vec2::new(1050.0, 1010.0)],
            3.5,
        )],
    };
    let mesh = build_polymesh(&input, 0.2, None, None).expect("not cancelled");
    assert!(mesh.contains(Vec2::new(1050.0, 980.0)));
    assert!(
        mesh.contains(Vec2::new(1050.0, 1050.0)),
        "the courtyard behind the arch is sealed off"
    );
}

/// Раскладка упакованного индекса полигона (`layer_of`/`polygon_of`): старшие
/// 8 бит — слой, младшие 24 — номер полигона внутри слоя. На ней стоит потолок
/// `MAX_CHUNKS`, и её же читают `locate`, `segment_clear` и `verify_seams`.
#[test]
fn a_packed_polygon_index_splits_into_layer_and_number() {
    let packed = ((MAX_CHUNKS - 1) << 24) | 0x00AB_CDEF;
    assert_eq!(layer_of(packed), (MAX_CHUNKS - 1) as usize);
    assert_eq!(polygon_of(packed), 0x00AB_CDEF);
    // плоский меш — слой 0, номер полигона идёт как есть
    assert_eq!(layer_of(7), 0);
    assert_eq!(polygon_of(7), 7);
}

/// Чанк, целиком накрытый препятствием, даёт слой без единого полигона — на
/// Нью-Йорке (радиус 0.2) таких восемь, все — вода (гавань, Ист-Ривер, колонна
/// Гудзона с пирсами); перепись — `examples/audit/polymesh_empty_layer_repro`.
/// `Layer::bake` на нём
/// уходил в бесконечную рекурсию `BVH2d::build`, и процесс умирал с `stack
/// overflow` в воркере `AsyncComputeTaskPool` (см. `bake_polygon_finder` в
/// `vendor/polyanya`). Провал этого теста выглядит не как assert, а как
/// падение всего тестового бинаря — так и задумано.
#[test]
fn a_chunk_fully_covered_by_an_obstacle_builds_an_empty_layer() {
    // с запасом за края чанка (0,0)-(400,400), чтобы после инфляции радиусом
    // агента не осталось щели вдоль кромки
    let blocked = fixture::building(
        vec![
            Vec2::new(-50.0, -50.0),
            Vec2::new(CHUNK_METERS + 50.0, -50.0),
            Vec2::new(CHUNK_METERS + 50.0, CHUNK_METERS + 50.0),
            Vec2::new(-50.0, CHUNK_METERS + 50.0),
        ],
        vec![],
    );
    let input = PolymeshInput {
        buildings: vec![blocked],
        water: vec![],
        water_lines: vec![],
        walls: vec![],
        fences: vec![],
        roads: vec![],
    };
    let mesh = build_polymesh(&input, 0.2, None, Some(CHUNK_METERS)).expect("not cancelled");

    assert!(
        mesh.mesh.layers[0].polygons.is_empty(),
        "чанк под сплошным зданием не даёт свободных полигонов"
    );
    assert!(!mesh.contains(Vec2::new(200.0, 200.0)), "внутри перекрытия");
    // Безподсказочный запрос (`get_closest_point` без слоя — вторая попытка
    // `seat_here`) перебирает все слои, а пустые пропускает (`QWE:` правка
    // вендора): меш двора несёт 234 слоя вокруг одного рабочего, и каждый
    // пропуск стоил меш-прогону пина в 16 раз дороже. Пустой слой не отвечает
    // и полным перебором — ответ тот же, пин держит, что пропуск не ошибается.
    assert!(
        mesh.mesh
            .get_closest_point(Vec2::new(200.0, 200.0))
            .is_none(),
        "точка в пустом слое не садится без подсказки — садиться не на что"
    );
    assert_eq!(
        mesh.nearest_free_point(Vec2::new(200.0, 200.0)),
        None,
        "спасению из-под сплошного перекрытия нечего предложить"
    );
    // остальная карта не пострадала: соседние чанки строятся и ходятся
    let from = Vec2::new(1000.0, 1000.0);
    let to = Vec2::new(1400.0, 1400.0);
    assert!(
        find_path_polymesh(&mesh, from, to).is_some(),
        "пустой слой не должен ломать поиск в остальной карте"
    );
}

/// Обе стороны чанка означают ровно то, что про них написано в `settings.rs`:
/// «чанк размером с мир» — один слой без швов, штатная сторона — иерархия,
/// влезающая в 8-битный индекс слоя (`MAX_CHUNKS`, он остался здесь).
#[test]
fn chunk_sides_mean_what_the_settings_say() {
    assert_eq!(
        chunk_grid(MAP_SIZE, Some(POLYMESH_FLAT_CHUNK_METERS)),
        UVec2::ONE,
        "плоская сторона обязана давать один слой"
    );
    let grid = chunk_grid(MAP_SIZE, Some(POLYMESH_CHUNK_TARGET_METERS));
    assert!(grid.element_product() > 1, "штатная сторона даёт иерархию");
    assert!(
        grid.element_product() <= MAX_CHUNKS,
        "сетка чанков обязана влезать в потолок слоёв"
    );
}

/// Сторона чанка приходит снаружи — параметром из тестов; из окружения
/// (`QWE_POLYMESH_CHUNK_M`) её подала бы таблица флагов запуска, и не-длина
/// там валит запуск на старте. Вырожденное значение параметра обязано
/// откатываться к дефолту, а не выдавать сетку в `u32::MAX` чанков: `map / 0`
/// даёт `inf`, `as_uvec2` насыщается, а произведение `u32` заворачивается
/// ровно под потолок `MAX_CHUNKS` и объявляет, что «уложились».
#[test]
fn a_degenerate_chunk_side_falls_back_to_the_default_grid() {
    let default = chunk_grid(MAP_SIZE, Some(POLYMESH_CHUNK_TARGET_METERS));
    assert!(
        default.element_product() <= MAX_CHUNKS,
        "дефолтная сторона обязана укладываться в потолок слоёв, вышло {default}"
    );

    for bad in [0.0, -400.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            chunk_grid(MAP_SIZE, Some(bad)),
            default,
            "сторона {bad} — не длина, берётся {POLYMESH_CHUNK_TARGET_METERS} м"
        );
    }

    // положительная, но мельче пола — это всё-таки просьба «мельче»: сторона
    // поднимается до CHUNK_MIN_METERS, и потолок слоёв всё равно держится
    for tiny in [f32::MIN_POSITIVE, 1e-30, 0.001, 0.5] {
        let grid = chunk_grid(MAP_SIZE, Some(tiny));
        assert!(
            (1..=MAX_CHUNKS).contains(&grid.element_product()),
            "сторона {tiny} м дала сетку {grid}"
        );
    }

    // верхний конец не зажат: плоский слой строится тем же путём
    assert_eq!(
        chunk_grid(MAP_SIZE, Some(POLYMESH_FLAT_CHUNK_METERS)),
        UVec2::ONE,
        "сторона больше карты обязана давать один слой без швов"
    );
}

/// Продублированный узел не имеет права двигать кромку ленты. Без схлопывания
/// нулевой сегмент подставляет в `miter_offsets` запасную ось `Vec2::X`: у
/// ленты, идущей на запад, офсет на этой вершине разворачивается на 180°,
/// кромки меняются местами и кольцо складывается бабочкой.
#[test]
fn a_duplicated_node_does_not_flip_the_ribbon_edge() {
    let start = Vec2::new(1000.0, 750.0);
    let node = Vec2::new(500.0, 750.0);
    let end = Vec2::new(0.0, 750.0);
    assert_eq!(
        ribbon_outline(&[start, node, node, end], 6.0),
        ribbon_outline(&[start, node, end], 6.0),
        "дубль узла обязан схлопнуться до исходной ломаной"
    );
}

/// Путь, весь уместившийся в одну точку, ленты не даёт: после схлопывания в
/// нём меньше двух вершин, и офсеты считать не по чему.
#[test]
fn a_path_collapsing_to_one_point_gives_no_ribbon() {
    let point = Vec2::new(10.0, 10.0);
    assert!(ribbon_outline(&[point, point], 6.0).is_none());
}

/// То же для кольца из boolean: i_overlay считает в целочисленной сетке мельче
/// шага f32 на масштабе карты, поэтому микроребро приходит парой одинаковых
/// вершин. На такой паре угол не раздувается биссектрисой, а срезается — ровно
/// на радиус агента внутрь барьера.
#[test]
fn a_repeated_ring_vertex_does_not_dent_the_inflated_contour() {
    let corner = Vec2::new(100.0, 0.0);
    let far = Vec2::new(100.0, 100.0);
    let near = Vec2::new(0.0, 100.0);
    assert_eq!(
        inflate_ring(&[Vec2::ZERO, corner, corner, far, near], 0.2),
        inflate_ring(&[Vec2::ZERO, corner, far, near], 0.2),
        "повторённая вершина обязана схлопнуться до исходного кольца"
    );
}

/// Старт, не севший на меш, остаётся в полилинии **своей точкой**. Иначе второй
/// точкой пути идёт первый waypoint воронки, посчитанный от посадки, и пешка
/// шагает к нему по отрезку, который не проверял никто: воронка гарантирует
/// свои звенья, `smoothed` — только срезы.
#[test]
fn a_snapped_start_stays_in_the_path_as_its_own_waypoint() {
    let building = fixture::building(
        vec![
            Vec2::new(1000.0, 1000.0),
            Vec2::new(1040.0, 1000.0),
            Vec2::new(1040.0, 1030.0),
            Vec2::new(1000.0, 1030.0),
        ],
        vec![],
    );
    let input = PolymeshInput {
        buildings: vec![building],
        water: vec![],
        water_lines: vec![],
        walls: vec![],
        fences: vec![],
        roads: vec![],
    };
    let mesh = build_polymesh(&input, 1.0, None, None).expect("not cancelled");

    // в полуметре от стены при радиусе агента 1 м — внутри инфляции
    let from = Vec2::new(999.5, 1015.0);
    let to = Vec2::new(960.0, 1015.0);
    assert!(!mesh.contains(from), "старт обязан быть вне меша");

    let path = find_path_polymesh(&mesh, from, to).expect("на запад путь свободен");
    assert_eq!(
        path.first(),
        Some(&from),
        "контракт: путь начинается там, где пешка стоит"
    );
    let snapped = path[1];
    assert!(
        mesh.contains(snapped),
        "вторая точка обязана лежать на меше: {snapped:?}"
    );
    let tolerance = POLYMESH_SEARCH_DELTA * (POLYMESH_SEARCH_STEPS - 1) as f32;
    assert!(
        snapped.distance(from) <= tolerance + 1.0e-3,
        "второй точкой идёт посадка старта, а не waypoint воронки: {} м",
        snapped.distance(from)
    );

    // старт на меше лишней точки не порождает: посадка вернула его же
    let free = Vec2::new(990.0, 1015.0);
    assert!(mesh.contains(free));
    let straight = find_path_polymesh(&mesh, free, to).expect("на запад путь свободен");
    assert_eq!(straight.first(), Some(&free));
    assert!(
        straight[1].distance(free) > tolerance,
        "дубля стартовой точки быть не должно: {straight:?}"
    );
}

/// Панель потока загрузки и панель на входе в мир — для тестов радиусы 0.2 и
/// 0.4: ключи обязаны различаться, иначе пины ниже ничего не отличают.
fn thread_panel() -> PolymeshDebug {
    PolymeshDebug {
        agent_radius: 0.2,
        ..Default::default()
    }
}

fn live_panel() -> PolymeshDebug {
    PolymeshDebug {
        agent_radius: 0.4,
        ..Default::default()
    }
}

/// Ключ едет с артефактом: меш, построенный потоком под панелью A, штампуется
/// ключом A — даже когда живая панель к входу в мир уже B (план углубления К7,
/// шаг 1; до фикса штамп читался с живой панели, и мир уезжал на геометрии
/// чужого радиуса).
#[test]
fn the_thread_mesh_stamps_the_panel_it_was_built_under() {
    let map = world_fixtures::tiny_city().map;
    let panel_a = thread_panel();
    let panel_b = live_panel();

    let mut poly = PolyNavmesh::default();
    poly.set_ready(build_polymesh_for(&map, panel_a.radius(), panel_a.chunks).expect("built"));

    assert_eq!(
        poly.built_for,
        BuildKey::new(&panel_a),
        "штамп — панель, под которой строили"
    );
    assert_ne!(
        poly.built_for,
        BuildKey::new(&panel_b),
        "живая панель B штамп не переписывает"
    );
}

/// Построено под ключом A, панель теперь B → не готово: `sync_polymesh_build`
/// не удовлетворяется готовым мешем A и запускает обычную асинхронную
/// пересборку под B, пока старый меш держится.
#[test]
fn a_thread_mesh_built_for_panel_a_does_not_satisfy_panel_b() {
    let mut app = App::new();
    app.add_plugins(TaskPoolPlugin::default());
    let map = world_fixtures::tiny_city().map;
    let panel_a = thread_panel();
    let panel_b = live_panel();

    let mut poly = PolyNavmesh::default();
    poly.set_ready(build_polymesh_for(&map, panel_a.radius(), panel_a.chunks).expect("built"));
    let key_a = BuildKey::new(&panel_a);
    let key_b = BuildKey::new(&panel_b);
    app.insert_resource(poly);
    app.insert_resource(WorldMap::new(map));
    app.insert_resource(panel_b);
    app.add_systems(Update, sync_polymesh_build);

    app.update();

    let poly = app.world().resource::<PolyNavmesh>();
    assert!(
        poly.is_building(),
        "панель B не удовлетворена готовым мешем A — пересборка запущена"
    );
    assert_eq!(
        poly.task.as_ref().map(|(key, _)| *key),
        Some(key_b),
        "пересборка идёт под живую панель B"
    );
    assert_eq!(
        poly.built_for, key_a,
        "штамп не переписался живой панелью: старый меш честно числится под A"
    );
    assert_eq!(
        poly.built_for,
        BuildKey::new(&panel_a),
        "штамп не переписался живой панелью: старый меш честно числится под A"
    );
}

/// Обратная сторона того же контракта: меш, построенный под живую панель,
/// пересборки на входе не запускает — иначе каждый вход в мир платил бы за
/// постройку зря.
#[test]
fn the_thread_mesh_built_under_the_live_panel_does_not_rebuild() {
    let mut app = App::new();
    app.add_plugins(TaskPoolPlugin::default());
    let map = world_fixtures::tiny_city().map;
    let panel_a = thread_panel();

    let mut poly = PolyNavmesh::default();
    poly.set_ready(build_polymesh_for(&map, panel_a.radius(), panel_a.chunks).expect("built"));
    app.insert_resource(poly);
    app.insert_resource(WorldMap::new(map));
    app.insert_resource(panel_a);
    app.add_systems(Update, sync_polymesh_build);

    app.update();

    let poly = app.world().resource::<PolyNavmesh>();
    assert!(
        !poly.is_building(),
        "меш, построенный под живую панель, пересборку не запускает"
    );
    assert!(poly.build.is_some(), "готовый меш на месте");
}
