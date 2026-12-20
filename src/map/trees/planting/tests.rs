use super::*;
use qwe_osm::fixture::{CENTER, building, rect, square, street, wood};
use qwe_osm::model::ParseKnobs;
use qwe_osm::model::PolyArea;
use qwe_osm::model::RawOsm;
use qwe_osm::model::{RoadLine, TreeNode, TreeRow, point_at_arc_length};
use qwe_osm_loader::fixture::{Overpass, window};

/// Прямой ряд длиной `length` вдоль оси X, на высоте 1000 — подальше от
/// края карты и от чего бы то ни было ещё.
fn straight_row(length: f32, spacing: Option<f32>) -> TreeRow {
    TreeRow {
        points: vec![
            Vec2::new(1000.0, 1000.0),
            Vec2::new(1000.0 + length, 1000.0),
        ],
        spacing,
        radius: None,
    }
}

fn map_with_row(row: TreeRow) -> MapData {
    MapData {
        tree_rows: vec![row],
        ..MapData::default()
    }
}

/// Окно тестовой карты, м — сцены стоят в квадрате 1000–5000 от угла.
const WINDOW: Vec2 = Vec2::splat(8000.0);

/// Посадка рядов при раскладке «шаг из OSM, если он есть» — то, что и
/// работает по умолчанию.
fn plant(map: &MapData, placement: TreeRowPlacement) -> Vec<PlantedTree> {
    plant_as(
        map,
        TreeRowLayout {
            placement,
            osm_spacing: true,
        },
    )
}

fn plant_as(map: &MapData, layout: TreeRowLayout) -> Vec<PlantedTree> {
    let obstacles = Obstacles::build(map);
    plant_rows(map, &obstacles, Occupied::default(), layout, WINDOW)
}

/// Сколько деревьев видно на такой плотности — то же, что делает
/// `TreeSet::visible_count`, но без ползунка.
fn visible(planted: &[PlantedTree], density: f32) -> Vec<Vec2> {
    planted
        .iter()
        .filter(|&&(.., at)| at <= density)
        .map(|&(pos, ..)| pos)
        .collect()
}

#[test]
fn polyline_length_sums_segments() {
    let points = [Vec2::ZERO, Vec2::new(3.0, 0.0), Vec2::new(3.0, 4.0)];
    assert!((polyline_length(&points) - 7.0).abs() < 1e-3);
}

#[test]
fn point_at_arc_length_walks_the_corner() {
    let points = [Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)];
    assert!(point_at_arc_length(&points, 4.0).distance(Vec2::new(4.0, 0.0)) < 1e-3);
    // за угол: 6 м по первому сегменту и ещё 4 по второму
    assert!(point_at_arc_length(&points, 14.0).distance(Vec2::new(10.0, 4.0)) < 1e-3);
    // за концом ряда — последняя точка, а не экстраполяция
    assert!(point_at_arc_length(&points, 99.0).distance(Vec2::new(10.0, 10.0)) < 1e-3);
}

/// Префиксные длины отвечают то же, что проход [`point_at_arc_length`], на
/// каждом метре ломаной с нулевыми звеньями — посадка рядов переезжает с
/// прохода на бинарный поиск без сдвига хоть на волосок.
#[test]
fn arc_lengths_match_the_walk() {
    // нулевые звенья (совпадающие вершины) выбрасываются проходом — и тут
    let mut points = vec![Vec2::ZERO, Vec2::new(7.0, 0.0), Vec2::new(7.0, 0.0)];
    points.push(Vec2::new(7.0, 3.0));
    points.push(Vec2::new(2.0, 9.0));
    points.push(Vec2::new(2.0, 9.0)); // ещё одно нулевое в середине
    points.push(Vec2::new(-4.0, 1.0));
    let arc = ArcLengths::new(&points);
    for step in 0..=1400 {
        let distance = step as f32 * 0.05;
        assert_eq!(
            arc.at(distance),
            point_at_arc_length(&points, distance),
            "расхождение на {distance} м"
        );
    }
    assert_eq!(arc.at(0.0), point_at_arc_length(&points, 0.0));
}

/// Смысл обратных битов: префикс рангов рассыпан по всему ряду. Натуральный
/// порядок дал бы четыре первых слота подряд — то есть четверть аллеи и три
/// четверти пустоты.
#[test]
fn scattered_ranks_spread_the_prefix() {
    let ranks = scattered_ranks(16);
    let mut prefix: Vec<usize> = (0..16).filter(|&slot| ranks[slot] < 4).collect();
    prefix.sort_unstable();
    assert_eq!(prefix.len(), 4);
    // равномерно — значит крайний слот префикса лежит во второй половине
    assert!(
        *prefix.last().unwrap() >= 8,
        "префикс сгружен в начало ряда: {prefix:?}"
    );
    // ранги — перестановка, иначе пороги начнут совпадать или дублироваться
    let mut all = ranks.clone();
    all.sort_unstable();
    assert_eq!(all, (0..16).collect::<Vec<_>>());
}

/// Аллея на любой плотности стоит так же редко, как лес той же плотности.
/// Ради этого порог и квадратичный: с линейным ряд выходил вдвое гуще
/// соседнего парка, и на карте это било в глаза.
#[test]
fn row_is_as_dense_as_the_forest_beside_it() {
    let length = 300.0;
    let planted = plant(
        &map_with_row(straight_row(length, None)),
        TreeRowPlacement::Keep,
    );
    for density in [0.5, 1.0, 3.0, 6.0] {
        let seen = visible(&planted, density);
        let expected = (length / row_spacing_at(density)) as usize;
        assert!(
            seen.len().abs_diff(expected) <= 1,
            "плотность {density}: видно {}, ожидалось ~{expected}",
            seen.len()
        );
    }
}

/// Тот же пол минимального зазора, что у леса, и он **не** должен упираться
/// на рабочих плотностях: ряд, стоящий ровно по минимуму, и читается как
/// более густой, чем лес.
#[test]
fn visible_row_neighbours_keep_the_forest_gap() {
    let planted = plant(
        &map_with_row(straight_row(300.0, None)),
        TreeRowPlacement::Keep,
    );
    for density in [1.0, 3.0] {
        let mut xs: Vec<f32> = visible(&planted, density).iter().map(|p| p.x).collect();
        xs.sort_by(f32::total_cmp);
        let closest = xs
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .fold(f32::INFINITY, f32::min);
        assert!(
            closest > TREE_MIN_SPACING,
            "плотность {density}: соседи через {closest} м, это пол зазора"
        );
    }
}

/// Прореживание монотонно: шаг ползунка вверх только добавляет деревья, уже
/// стоящие не переезжают.
#[test]
fn thinning_is_monotone() {
    let planted = plant(
        &map_with_row(straight_row(200.0, None)),
        TreeRowPlacement::Keep,
    );
    let sparse = visible(&planted, 0.5);
    let dense = visible(&planted, 2.0);
    assert!(sparse.len() < dense.len());
    for position in &sparse {
        assert!(
            dense.contains(position),
            "дерево {position:?} исчезло с ростом плотности"
        );
    }
}

/// Шаг из данных OSM — ползунок такой ряд не прореживает: пороги нулевые,
/// а расстояние между стволами равно тегу.
#[test]
fn data_spacing_ignores_the_density_slider() {
    let planted = plant(
        &map_with_row(straight_row(100.0, Some(20.0))),
        TreeRowPlacement::Keep,
    );
    assert!(planted.iter().all(|&(.., at)| at == 0.0));
    assert_eq!(planted.len(), 6);
    // на минимуме ползунка ряд стоит целиком
    assert_eq!(visible(&planted, TREE_DENSITY_MIN).len(), planted.len());

    let mut xs: Vec<f32> = planted.iter().map(|&(pos, ..)| pos.x).collect();
    xs.sort_by(f32::total_cmp);
    for pair in xs.windows(2) {
        assert!((pair[1] - pair[0] - 20.0).abs() < 1e-2);
    }
}

fn building_on_the_row() -> PolyArea {
    building(
        rect(Vec2::new(1040.0, 990.0), Vec2::new(1060.0, 1010.0)),
        vec![],
    )
}

/// `Keep` доверяет позиции из OSM, но не настолько, чтобы сажать дерево в
/// доме: крона из крыши читается как баг рендера.
#[test]
fn keep_still_drops_trees_inside_buildings() {
    let mut map = map_with_row(straight_row(100.0, None));
    map.buildings.push(building_on_the_row());
    let planted = plant(&map, TreeRowPlacement::Keep);

    assert!(!planted.is_empty());
    for &(pos, ..) in &planted {
        assert!(
            !point_in_area(pos, &map.buildings[0]),
            "дерево {pos:?} стоит внутри дома"
        );
    }
}

fn road_across_the_row() -> RoadLine {
    street(
        vec![Vec2::new(1050.0, 900.0), Vec2::new(1050.0, 1100.0)],
        12.0,
    )
}

/// Разница двух политик: `Keep` оставляет дерево на асфальте, `Slide`
/// уводит его с дороги. Ради этого тумблер и заведён.
#[test]
fn slide_moves_trees_off_a_road_where_keep_leaves_them() {
    let mut map = map_with_row(straight_row(100.0, None));
    map.roads.push(road_across_the_row());
    let road = &map.roads[0];

    let on_road = |planted: &[PlantedTree]| {
        planted.iter().any(|&(pos, radius, _)| {
            distance_to_segment(pos, road.points[0], road.points[1])
                <= road.width / 2.0 + radius + TREE_KERB_CLEARANCE
        })
    };

    assert!(on_road(&plant(&map, TreeRowPlacement::Keep)));
    let slid = plant(&map, TreeRowPlacement::Slide);
    assert!(!on_road(&slid));
    // ряд не должен при этом развалиться: дорога съедает пару слотов, а не всё
    assert!(
        slid.len() >= 10,
        "после сдвига осталось всего {}",
        slid.len()
    );
}

/// Обе политики видят один и тот же лес и не видят друг друга — иначе
/// переключение тумблера меняло бы ряд целиком, а не пару деревьев.
#[test]
fn both_policies_start_from_the_same_wood() {
    let map = map_with_row(straight_row(100.0, None));
    let obstacles = Obstacles::build(&map);
    let mut occupied = Occupied::default();
    occupied.insert(Vec2::new(1000.0, 1000.0));

    for layout in TreeRowLayout::ALL {
        let planted = plant_rows(&map, &obstacles, occupied.clone(), layout, WINDOW);
        assert!(
            planted
                .iter()
                .all(|&(pos, ..)| pos.distance(Vec2::new(1000.0, 1000.0)) >= TREE_MIN_SPACING),
            "{layout:?} поставил дерево поверх лесного"
        );
    }
}

/// Настройка `osm_spacing = false` выключает шаг из тегов: ряд с
/// `spacing` начинает жить по ползунку плотности наравне с лесом.
#[test]
fn disabling_osm_spacing_hands_the_row_back_to_the_slider() {
    let map = map_with_row(straight_row(100.0, Some(20.0)));
    let from_data = plant_as(
        &map,
        TreeRowLayout {
            placement: TreeRowPlacement::Keep,
            osm_spacing: true,
        },
    );
    let from_slider = plant_as(
        &map,
        TreeRowLayout {
            placement: TreeRowPlacement::Keep,
            osm_spacing: false,
        },
    );

    assert!(from_data.iter().all(|&(.., at)| at == 0.0));
    assert!(from_slider.iter().all(|&(.., at)| at > 0.0));
    // теги игнорируются — ряд засажен по своему полу, а не через 20 м
    assert!(from_slider.len() > from_data.len());
    assert_eq!(
        visible(&from_slider, 1.0).len(),
        (100.0 / row_spacing_at(1.0)) as usize
    );
}

/// Шаг из данных, который не является положительным конечным числом, — как
/// его нет: ряд живёт по ползунку плотности, а не висит в посадке.
#[test]
fn a_non_finite_step_counts_as_no_step() {
    let mut map = map_with_row(straight_row(100.0, Some(f32::NAN)));
    map.buildings.push(building(
        rect(Vec2::new(1090.0, 990.0), Vec2::new(1110.0, 1010.0)),
        vec![],
    ));
    let planted = plant_as(
        &map,
        TreeRowLayout {
            placement: TreeRowPlacement::Slide,
            osm_spacing: true,
        },
    );

    assert!(!planted.is_empty());
    assert!(planted.iter().all(|&(.., at)| at > 0.0));
}

/// Ряд бесконечной длины: `length / step + 1` переполнял `usize`.
#[test]
fn a_row_of_infinite_length_plants_nothing_broken() {
    let map = map_with_row(straight_row(f32::INFINITY, None));
    let planted = plant(&map, TreeRowPlacement::Keep);

    assert!(planted.iter().all(|&(pos, ..)| pos.is_finite()));
}

/// Ряд длиннее карты не должен превращаться в бесконечную посадку.
#[test]
fn a_dense_tag_cannot_blow_the_row_up() {
    let planted = plant(
        &map_with_row(straight_row(4000.0, Some(2.0))),
        TreeRowPlacement::Keep,
    );
    assert!(planted.len() <= TREE_ROW_MAX_TREES);
}

/// Рамка препятствия и звено дороги с концом вне чисел не вставляются в сетки
/// посадки — иначе сетка рвётся в debug при битом снапшоте.
#[test]
fn an_obstacle_frame_outside_the_numbers_is_not_indexed() {
    let mut broken = square(Vec2::new(3000.0, 3000.0), 500.0);
    broken[2] = Vec2::INFINITY;
    let map = MapData {
        buildings: vec![building(broken, vec![])],
        roads: vec![street(vec![Vec2::new(6000.0, 0.0), Vec2::INFINITY], 8.0)],
        tree_nodes: vec![node_at(1000.0, 1000.0)],
        ..MapData::default()
    };

    let planted = plant_trees(&map, WINDOW);
    assert_eq!(planted.standalone.len(), 1);
}

/// Лес с вершиной вне чисел не индексируется, звено аллеи с таким концом — тоже:
/// одиночная нода у целого конца ряда сажается.
#[test]
fn a_wood_or_row_link_outside_the_numbers_is_not_indexed() {
    let map = MapData {
        woods: vec![wood(rect(Vec2::new(4000.0, 4000.0), Vec2::INFINITY))],
        tree_rows: vec![TreeRow {
            points: vec![Vec2::INFINITY, Vec2::new(1000.0, 1000.0)],
            spacing: None,
            radius: None,
        }],
        tree_nodes: vec![node_at(1000.0 + TREE_MIN_SPACING / 2.0, 1000.0)],
        ..MapData::default()
    };

    let obstacles = Obstacles::build(&map);
    let planted = plant_standalone(&map, &obstacles, &mut Occupied::default(), WINDOW);
    assert_eq!(planted.len(), 1);
}

fn node_at(x: f32, y: f32) -> TreeNode {
    TreeNode {
        pos: Vec2::new(x, y),
        radius: None,
    }
}

fn wood_square() -> PolyArea {
    wood(rect(Vec2::new(1000.0, 1000.0), Vec2::new(1100.0, 1100.0)))
}

fn plant_nodes(map: &MapData) -> Vec<PlantedTree> {
    let obstacles = Obstacles::build(map);
    plant_standalone(map, &obstacles, &mut Occupied::default(), WINDOW)
}

/// Нода в лесном полигоне пропускается: там дерево уже сажает
/// [`plant_woods`], и своё сверху дало бы двойную крону.
#[test]
fn standalone_skips_nodes_inside_woods() {
    let mut map = MapData {
        woods: vec![wood_square()],
        ..MapData::default()
    };
    map.tree_nodes.push(node_at(1050.0, 1050.0)); // в лесу
    map.tree_nodes.push(node_at(1200.0, 1050.0)); // в чистом поле
    let planted = plant_nodes(&map);
    assert_eq!(planted.len(), 1);
    assert_eq!(planted[0].0, Vec2::new(1200.0, 1050.0));
}

/// Нода дерева вне чисел не сажается: окно карты — её рамка, а NaN не проходит ни одно сравнение
/// с краем. Страж: отрицание вместо сравнения пустило бы NaN внутрь окна.
#[test]
fn a_tree_node_outside_the_numbers_is_not_planted() {
    let map = MapData {
        tree_nodes: vec![
            node_at(f32::NAN, 10.0),
            node_at(10.0, f32::INFINITY),
            node_at(1.0e30, 1.0e30),
            node_at(1200.0, 1050.0),
        ],
        ..MapData::default()
    };
    let planted = plant_nodes(&map);
    assert_eq!(planted.len(), 1);
    assert_eq!(planted[0].0, Vec2::new(1200.0, 1050.0));
}

/// Нода на аллее пропускается: ряд по этому way уже посажен, а нода ближе
/// минимального зазора к оси — то же дерево, размеченное дважды.
#[test]
fn standalone_skips_nodes_hugging_a_tree_row() {
    let mut map = map_with_row(straight_row(100.0, None));
    map.tree_nodes.push(node_at(1050.0, 1004.0)); // 4 м от оси — это сама аллея
    map.tree_nodes.push(node_at(1050.0, 1020.0)); // 20 м — отдельное дерево
    let planted = plant_nodes(&map);
    assert_eq!(planted.len(), 1);
    assert_eq!(planted[0].0, Vec2::new(1050.0, 1020.0));
}

/// В доме и на полотне (или канте) дороги дерево не сажается даже по
/// данным, а у самой кромки — живёт: зазора кроны у одиночных нет
/// (та же логика, что у [`TreeRowPlacement::Keep`]).
#[test]
fn standalone_avoids_buildings_and_roadbed_but_keeps_kerbside() {
    let mut map = MapData::default();
    map.buildings.push(building_on_the_row());
    map.roads.push(road_across_the_row());
    map.tree_nodes.push(node_at(1050.0, 1000.0)); // внутри дома
    map.tree_nodes.push(node_at(1050.0, 950.0)); // на полотне (ось дороги)
    map.tree_nodes.push(node_at(1058.0, 950.0)); // за кантом, на тротуаре
    let planted = plant_nodes(&map);
    assert_eq!(planted.len(), 1);
    assert_eq!(planted[0].0, Vec2::new(1058.0, 950.0));
}

/// Две ноды ближе минимального зазора — одно дерево: в OSM встречаются
/// продублированные ноды, и обе кроны рисовать незачем.
#[test]
fn duplicate_standalone_nodes_collapse() {
    let mut map = MapData::default();
    map.tree_nodes.push(node_at(1000.0, 1000.0));
    map.tree_nodes.push(node_at(1003.0, 1000.0));
    assert_eq!(plant_nodes(&map).len(), 1);
}

/// За краем окна не сажается: где кончается карта, говорит окно — аргумент
/// посадки, — и нода за ним деревом не становится.
#[test]
fn nothing_is_planted_past_the_window() {
    let mut map = MapData::default();
    map.tree_nodes.push(node_at(900.0, 900.0));
    map.tree_nodes.push(node_at(1100.0, 900.0));
    let obstacles = Obstacles::build(&map);
    let planted = plant_standalone(
        &map,
        &obstacles,
        &mut Occupied::default(),
        Vec2::new(1000.0, 1000.0),
    );
    assert_eq!(planted.len(), 1, "за краем окна посажено дерево");
    assert_eq!(planted[0].0, Vec2::new(900.0, 900.0));
}

/// Порог одиночных — 0 (дерево из данных видно на любой плотности), радиус
/// из `diameter_crown` доезжает как есть, без тега — разыгрывается в
/// лесной вилке.
#[test]
fn standalone_trees_are_always_visible_and_keep_tagged_radius() {
    let mut map = MapData::default();
    map.tree_nodes.push(TreeNode {
        pos: Vec2::new(1000.0, 1000.0),
        radius: Some(5.0),
    });
    map.tree_nodes.push(node_at(1000.0, 1050.0));
    let planted = plant_nodes(&map);
    assert_eq!(planted.len(), 2);
    assert!(planted.iter().all(|&(.., at)| at == 0.0));
    assert_eq!(visible(&planted, TREE_DENSITY_MIN).len(), 2);
    assert_eq!(planted[0].1, 5.0);
    assert!((TREE_MIN_RADIUS..=TREE_MAX_RADIUS).contains(&planted[1].1));
}

/// Лес держит минимальный зазор от уже занятых мест — так одиночные
/// деревья, посаженные первыми, не получают лесного соседа впритык.
#[test]
fn woods_keep_clear_of_preoccupied_spots() {
    let map = MapData {
        woods: vec![wood_square()],
        ..MapData::default()
    };
    let obstacles = Obstacles::build(&map);
    let mut occupied = Occupied::default();
    let spot = Vec2::new(1050.0, 1050.0);
    occupied.insert(spot);
    let (woods, _) = plant_woods(&map, &obstacles, &mut occupied, WINDOW);
    assert!(!woods.is_empty());
    assert!(
        woods
            .iter()
            .all(|&(pos, ..)| pos.distance(spot) >= TREE_MIN_SPACING),
        "лесное дерево встало поверх занятого места"
    );
}

// ---- Сцены из выгрузки, конец в конец -----------------------------------
//
// Разбор оставляет на карте факты тегов — лес, луг, пруд, дом, дорожку, ряд
// и ноду, — а расставляет по ним деревья посадка. Сцены собираются тестовой
// выгрузкой (`qwe_osm_loader::fixture`) и идут через разбор, как у игры;
// правила проверяются как вычитание из леса во всю сцену.

/// Половина стороны лесной сцены — посадке нужно место.
const WOOD_HALF: f32 = 110.0;
/// Половина стороны обычной сцены: ряд деревьев поперёк неё.
const HALF: f32 = 55.0;

/// Углы квадратной сцены вокруг центра окна: юго-западный, юго-восточный,
/// северо-восточный, северо-западный.
fn corners(half: f32) -> (Vec2, Vec2, Vec2, Vec2) {
    let (min, max) = (CENTER - Vec2::splat(half), CENTER + Vec2::splat(half));
    (min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y))
}

/// Лес во всю сцену — фон этих тестов: деревья растут только в лесных
/// полигонах, поэтому каждое правило проверяется как вычитание из него.
fn wood_scene() -> Overpass {
    Overpass::new(window()).area(&[("natural", "wood")], square(CENTER, WOOD_HALF))
}

/// Ряд без шага в тегах поперёк обычной сцены.
fn row_scene() -> Overpass {
    let (sw, se, ..) = corners(HALF);
    Overpass::new(window()).way(&[("natural", "tree_row")], vec![sw, se])
}

/// Посадка над разобранной сценой — тем же входом, что у потока загрузки:
/// окно выгрузки, каким его задала сцена.
fn plant_scene(map: &MapData) -> Planted {
    plant_trees(map, window().size())
}

/// Лес детерминирован и стоит внутри своего полигона: два прогона над одной
/// картой дают одни деревья, радиус — в лесной вилке, соседи — не ближе
/// минимального зазора.
#[test]
fn woods_are_deterministic_and_inside_the_wood() {
    let map = wood_scene().parse();
    let first = plant_scene(&map);
    let second = plant_scene(&map);

    assert!(!first.woods.is_empty());
    assert_eq!(first.woods, second.woods);
    for &(pos, radius, ..) in &first.woods {
        assert!(point_in_area(pos, &map.woods[0]), "{pos:?}");
        assert!((TREE_MIN_RADIUS..=TREE_MAX_RADIUS).contains(&radius));
    }
    for (index, &(pos, ..)) in first.woods.iter().enumerate() {
        for &(other, ..) in &first.woods[index + 1..] {
            assert!(
                pos.distance(other) >= TREE_MIN_SPACING,
                "trees too close: {pos:?} vs {other:?}"
            );
        }
    }
}

/// Пруд внутри массива: дерево не встаёт в воду и не стоит у самой воды —
/// кроне полагается отойти от берега.
#[test]
fn woods_avoid_a_pond_inside_the_wood() {
    let (.., ne, _) = corners(WOOD_HALF);
    // пруд занимает северо-восточную четверть массива
    let map = wood_scene()
        .area(&[("natural", "water")], rect(CENTER, ne))
        .parse();

    assert_eq!(map.water.len(), 1);
    let planted = plant_scene(&map);
    assert!(!planted.woods.is_empty());
    let pond = &map.water[0];
    for &(pos, ..) in &planted.woods {
        assert!(!point_in_area(pos, pond), "tree in the pond at {pos:?}");
        assert!(
            !near_area_edge(pos, pond, TREE_SHORE_CLEARANCE),
            "tree on the shoreline at {pos:?}"
        );
    }
}

/// Луг и песок внутри массива — не лес: дерево их обходит.
#[test]
fn woods_avoid_grass_and_sand_inside_the_wood() {
    let (sw, _, ne, nw) = corners(WOOD_HALF);
    // луг — восточная половина массива, песок — северо-западная четверть
    let map = wood_scene()
        .area(
            &[("landuse", "meadow")],
            rect(Vec2::new(CENTER.x, sw.y), ne),
        )
        .area(
            &[("natural", "beach")],
            rect(Vec2::new(nw.x, CENTER.y), Vec2::new(CENTER.x, ne.y)),
        )
        .parse();

    assert_eq!(
        (map.woods.len(), map.grass.len(), map.sand.len()),
        (1, 1, 1)
    );
    let planted = plant_scene(&map);
    assert!(!planted.woods.is_empty());
    for &(pos, ..) in &planted.woods {
        assert!(
            !point_in_area(pos, &map.grass[0]),
            "tree on grass at {pos:?}"
        );
        assert!(!point_in_area(pos, &map.sand[0]), "tree on sand at {pos:?}");
    }
}

/// Дом посреди массива: крона не должна наползать на стену — раньше
/// проверка была только «центр внутри полигона», и дерево вырастало
/// впритык к фасаду (Тула, павильон в парке). Дорожка через массив — то же
/// для кромки.
#[test]
fn woods_keep_the_crown_off_walls_and_kerbs() {
    let (sw, _, ne, _) = corners(WOOD_HALF);
    // дом — центральная четверть массива, дорожка режет массив по диагонали
    let map = wood_scene()
        .area(&[("building", "yes")], square(CENTER, WOOD_HALF / 4.0))
        .way(&[("highway", "footway")], vec![sw, ne])
        .parse();

    assert_eq!((map.buildings.len(), map.roads.len()), (1, 1));
    let planted = plant_scene(&map);
    assert!(!planted.woods.is_empty());
    let house = &map.buildings[0];
    let path = &map.roads[0];
    for &(pos, radius, ..) in &planted.woods {
        assert!(
            !point_in_area(pos, house),
            "tree inside the house at {pos:?}"
        );
        assert!(
            !near_area_edge(pos, house, radius * TREE_CROWN_REACH + TREE_WALL_CLEARANCE),
            "crown on the wall at {pos:?}"
        );
        let kerb = path
            .points
            .windows(2)
            .map(|segment| distance_to_segment(pos, segment[0], segment[1]))
            .fold(f32::INFINITY, f32::min)
            - path.width / 2.0;
        assert!(kerb > radius, "tree on the kerb at {pos:?}, gap {kerb}");
    }
}

/// Открытая часть парка — поле: деревья растут только в лесных полигонах,
/// парк без `natural=wood` остаётся пустым.
#[test]
fn a_park_without_wood_grows_no_trees() {
    let map = Overpass::new(window())
        .area(&[("leisure", "park")], square(CENTER, WOOD_HALF))
        .parse();

    assert_eq!(map.parks.len(), 1);
    assert!(map.woods.is_empty());
    assert!(plant_scene(&map).woods.is_empty());
}

/// Ряд без шага в тегах живёт по ползунку: деревья стоят на самой оси ряда,
/// а порог появления ненулевой — ползунок их прореживает.
#[test]
fn a_row_without_tagged_spacing_follows_the_slider() {
    let map = row_scene().parse();
    let planted = plant_scene(&map);
    let rows = planted.rows.get(TreeRowLayout::default());

    assert!(!rows.is_empty());
    assert!(rows.iter().all(|&(.., at)| at > 0.0));
    // деревья лежат на самом ряду, а не где придётся
    let row = &map.tree_rows[0];
    for &(pos, ..) in rows {
        assert!(distance_to_segment(pos, row.points[0], row.points[1]) < 1.0);
    }
}

/// `count` в тегах задаёт шаг: пять деревьев на отрезке, и ползунок такой
/// ряд не прореживает — порог нулевой у всех.
#[test]
fn a_row_with_tagged_count_ignores_the_slider() {
    let (sw, se, ..) = corners(HALF);
    let map = Overpass::new(window())
        .way(&[("natural", "tree_row"), ("count", "5")], vec![sw, se])
        .parse();

    let planted = plant_scene(&map);
    let rows = planted.rows.get(TreeRowLayout::default());
    assert_eq!(rows.len(), 5);
    assert!(rows.iter().all(|&(.., at)| at == 0.0));
}

/// Нода дерева — дерево из данных: стоит на своём месте, с радиусом из
/// `diameter_crown`, и видно на любой плотности.
#[test]
fn a_tree_node_becomes_a_standalone_tree() {
    let map = Overpass::new(window())
        .node(&[("natural", "tree"), ("diameter_crown", "10")], CENTER)
        .parse();

    let planted = plant_scene(&map);
    let &[(pos, radius, at)] = planted.standalone.as_slice() else {
        panic!("ровно одно дерево: {:?}", planted.standalone)
    };
    assert!(pos.distance(CENTER) < 1.0, "{pos:?}");
    assert_eq!((radius, at), (5.0, 0.0));
}

/// Второй уровень сырого OSM (`RawOsm::Draw`) снимает сгенерированные
/// деревья — лес и аллеи под всякой раскладкой, — а деревья-ноды OSM, как
/// данные, остаются; первый уровень сажает, как без флага. Раньше это решал
/// разбор; правило ехало вместе с посадкой.
#[test]
fn raw_draw_keeps_only_the_tree_nodes() {
    let scene = || {
        wood_scene()
            .way(
                &[("natural", "tree_row")],
                vec![Vec2::new(500.0, 500.0), Vec2::new(3_500.0, 500.0)],
            )
            // нода вне леса: внутри её ссаживает лес
            .node(&[("natural", "tree")], Vec2::new(3_500.0, 3_500.0))
    };
    let plant_under = |raw| {
        let map = scene().parse_with(ParseKnobs {
            raw,
            ..ParseKnobs::DEFAULT
        });
        plant_trees(&map, window().size())
    };

    let generated = plant_under(RawOsm::Parse);
    assert!(!generated.woods.is_empty(), "первый уровень сажает лес");
    assert!(
        !generated.rows.get(TreeRowLayout::default()).is_empty(),
        "первый уровень сажает аллеи"
    );
    assert_eq!(generated.standalone.len(), 1);

    let drawn = plant_under(RawOsm::Draw);
    assert!(drawn.woods.is_empty());
    assert!(
        TreeRowLayout::ALL
            .iter()
            .all(|&layout| drawn.rows.get(layout).is_empty()),
        "аллеи под вторым уровнем не сажаются ни под одну раскладку"
    );
    assert_eq!(drawn.standalone.len(), 1, "дерево-нода — данные");
}

/// Дерево за пределами `i32` клеток сидит на насыщенной клетке: соседи `±1` не
/// переполняют `i32`, и такая клетка держит своё место; NaN — нулевая клетка.
#[test]
fn a_tree_beyond_the_i32_cells_keeps_its_own_cell() {
    let far = Vec2::new(1e30, 0.0);
    let mut occupied = index::Occupied::default();
    assert!(!occupied.crowded(far));
    occupied.insert(far);
    assert!(occupied.crowded(far));
    assert!(!occupied.crowded(Vec2::NAN));
}

/// Лес размером с континент — битая геометрия: он просит не больше деревьев,
/// чем лес на целое окно карты, и попытки посадки не переполняются.
#[test]
fn an_endless_wood_asks_a_bounded_number_of_trees() {
    let map = MapData {
        woods: vec![wood(rect(Vec2::new(1e11, 1e11), Vec2::new(1.5e11, 1.5e11)))],
        ..MapData::default()
    };
    let window = Vec2::new(800.0, 800.0);
    let (_, asked) = plant_woods(
        &map,
        &Obstacles::build(&map),
        &mut Occupied::default(),
        window,
    );
    assert!(asked <= asked_by_window(window), "{asked}");
}
