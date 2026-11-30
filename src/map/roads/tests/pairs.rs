//! Разделённая улица на карте: оси после разводки, разделительная, тротуар
//! по кускам пары. Саму пару находит `network::pairs`, там же её тесты;
//! здесь — только то, что рисует по ней отрисовка (`axis::street_axes`,
//! `Drawn`, `mesh_roads`).

use super::super::fixtures::{divided_avenue, ground_with_roads, layer, with_network};
use super::super::network::pairs::{PAVED_MIN_GAP, PairRun, Pairs};
use super::super::network::{RoadNetwork, RoadNodes};
use super::super::*;
use crate::map::geometry::distance_to_path;
use crate::map::osm::Highway;
use crate::map::osm::fixture;
use crate::map::osm::fixture::street;
use crate::map::osm::model::SidewalkSide;
use crate::map::roads::ribbons::push_sidewalk;

/// Половина проспекта: одностороннее полотно в `lanes` полос по `points`.
fn half(points: Vec<Vec2>, lanes: u8) -> RoadLine {
    RoadLine {
        highway: Highway::Primary,
        oneway: true,
        lanes: Some(lanes),
        ..street(points, lanes as f32 * 3.3 + 1.0)
    }
}

/// Две встречные половины в `lanes` полос вдоль x длиной `length` с зазором
/// `gap` между кромками.
fn avenue(lanes: u8, gap: f32, length: f32) -> Vec<RoadLine> {
    let apart = lanes as f32 * 3.3 + 1.0 + gap;
    vec![
        half(vec![Vec2::ZERO, Vec2::new(length, 0.0)], lanes),
        half(vec![Vec2::new(length, apart), Vec2::new(0.0, apart)], lanes),
    ]
}

/// Точка ломаной, идущей вдоль x, на абсциссе `x`: вершин после прореживания
/// мало, и искать ближайшую вершину нельзя.
fn at_x(path: &[Vec2], x: f32) -> Vec2 {
    path.windows(2)
        .find_map(|pair| {
            let (low, high) = (pair[0].x.min(pair[1].x), pair[0].x.max(pair[1].x));
            (low <= x && x <= high && high > low)
                .then(|| pair[0].lerp(pair[1], (x - pair[0].x) / (pair[1].x - pair[0].x)))
        })
        .expect("ломаная проходит эту абсциссу")
}

/// Расстояние между осями `paths[0]` и `paths[1..]` через каждые 2 м по x
/// от `from` до `to`.
fn apart_along(
    paths: &[Vec<Vec2>],
    first: usize,
    others: &[usize],
    from: f32,
    to: f32,
) -> Vec<f32> {
    (0..=((to - from) / 2.0) as usize)
        .map(|step| {
            let at = at_x(&paths[first], from + step as f32 * 2.0);
            others
                .iter()
                .map(|&other| distance_to_path(at, &paths[other]))
                .fold(f32::INFINITY, f32::min)
        })
        .collect()
}

#[test]
fn a_node_shared_with_a_side_street_moves_with_the_half_and_the_street_follows() {
    // выезд из двора посреди куска. Прежде узел был закреплён, и у каждого
    // выезда ось возвращалась к OSM: кромка Красноармейского гуляла на
    // метр–полтора через каждые 50–100 м
    let mut roads = avenue(2, -0.6, 200.0);
    roads[0].points.insert(1, Vec2::new(100.0, 0.0));
    roads.push(street(
        vec![Vec2::new(100.0, -40.0), Vec2::new(100.0, 0.0)],
        7.6,
    ));
    let mut nodes = RoadNodes::new(&roads);
    let axes = crate::map::roads::axis::street_axes(
        &roads,
        &[],
        &RoadNetwork::new(&roads),
        &mut nodes,
        &RoadShape::default(),
    );
    let paths: Vec<Vec<Vec2>> = axes.paths.iter().map(|path| path.to_vec()).collect();
    let wanted = 2.0 * 3.3 + 1.0 + PAVED_MIN_GAP;
    for (step, apart) in apart_along(&paths, 0, &[1], 40.0, 160.0)
        .into_iter()
        .enumerate()
    {
        assert!(
            (apart - wanted).abs() < 0.05,
            "у x = {}: между осями {apart}, а не {wanted} — у выезда разводка сошла на нет",
            40.0 + step as f32 * 2.0
        );
    }
    let node = paths[2][paths[2].len() - 1];
    assert!(node.y < -0.2, "узел уехал с половиной: {node}");
    assert!(
        paths[0].contains(&node),
        "улица пришла в вершину половины: {node}"
    );
    assert_eq!(
        nodes.roads_at(node),
        &[0, 2],
        "узел находится и по новому месту"
    );
}

#[test]
fn a_seam_of_the_own_half_on_a_smoothed_axis_does_not_let_the_axes_go() {
    // своя половина — два way с изломом в 4° у x = 150, встречная — один
    // way; оси сглажены, как в игре, и сглаженная ось режется на ways не в
    // самом узле шва, а в ближайшей к нему точке дуги (`roads/axis.rs`)
    let width = 3.0 * 3.3 + 1.0;
    let apart = width - 2.0;
    let rise = 150.0 * 4f32.to_radians().tan();
    let roads = vec![
        half(vec![Vec2::ZERO, Vec2::new(150.0, 0.0)], 3),
        half(vec![Vec2::new(150.0, 0.0), Vec2::new(300.0, rise)], 3),
        half(
            vec![
                Vec2::new(300.0, rise + apart),
                Vec2::new(150.0, apart),
                Vec2::new(0.0, apart),
            ],
            3,
        ),
    ];
    let mut nodes = RoadNodes::new(&roads);
    let axes = crate::map::roads::axis::street_axes(
        &roads,
        &[],
        &RoadNetwork::new(&roads),
        &mut nodes,
        &RoadShape::default(),
    );
    assert_ne!(
        axes.paths[0].last(),
        Some(&Vec2::new(150.0, 0.0)),
        "нарисованная ось режется не в узле шва — иначе тест ничего не ловит"
    );
    let paths: Vec<Vec<Vec2>> = axes.paths.iter().map(|path| path.to_vec()).collect();
    let wanted = width + PAVED_MIN_GAP;
    for (step, apart) in apart_along(&paths, 0, &[2], 60.0, 148.0)
        .into_iter()
        .chain(apart_along(&paths, 1, &[2], 152.0, 240.0))
        .enumerate()
    {
        assert!(
            (apart - wanted).abs() < 0.1,
            "шаг {step}: между осями {apart}, а не {wanted}: у шва своей половины разводка \
             сошла на нет"
        );
    }
}

/// Два встречных полотна бок о бок — бульвар: между ними не бордюр, а двойная
/// сплошная. Пару находит сеть (`roads/network/pairs.rs`); бульвар у ТРЦ
/// «Макси» — два встречных проезда, как и здесь.
#[test]
fn two_carriageways_side_by_side_get_a_double_line_and_no_kerb_between() {
    let mut map = ground_with_roads(100.0);
    let middle = 150.0;
    map.roads.push(RoadLine {
        oneway: true,
        ..fixture::street(
            vec![Vec2::new(300.0, middle + 5.5), Vec2::new(0.0, middle + 5.5)],
            5.0,
        )
    });
    let (layers, report) = mesh_roads(
        &map,
        RoadStyle::default(),
        RoadShape::default(),
        VergeZoomBucket::for_zoom(0.0),
    );
    assert_eq!(report.drawn.medians, [1, 0, 0]);

    let lines = &layer(&layers, "lot_lines").builder;
    assert!(!lines.is_empty());
    for at in lines.positions_for_test() {
        assert!(
            (at[1] - (middle + 2.75)).abs() < 0.5,
            "линия не по оси: {at:?}"
        );
        assert!(
            (100.0..=200.0).contains(&at[0]),
            "линия за площадкой: {at:?}"
        );
    }
    // между осями полотен бордюра нет, снаружи от них он есть
    let kerb = layer(&layers, "lot_sidewalks").builder.positions_for_test();
    assert!(kerb.iter().any(|at| at[1] < middle - 2.5));
    assert!(kerb.iter().any(|at| at[1] > middle + 8.0));
    for at in kerb {
        assert!(
            at[1] < middle + 0.1 || at[1] > middle + 5.4,
            "бордюр на разделительной: {at:?}"
        );
    }
}

#[test]
fn a_crossing_piece_between_two_halves_carries_no_sidewalk() {
    // Поперечная улица из трёх way: подход с юга, кусок между половинами
    // разделённого проспекта и продолжение на север. Кусок в проёме пары
    // (`across_median`) тротуара не несёт — ни лентой, ни скруглением, ни
    // зеброй по правилу: слои те же, что у куска с `sidewalk=no`.
    // узлы поперечной — вершины на половинах, как в OSM
    let crossed = |gap: f32| {
        let (map, apart) = divided_avenue(gap);
        let (south, north) = (Vec2::new(300.0, 100.0), Vec2::new(300.0, 100.0 + apart));
        let mut roads = map.roads;
        roads[0].points.insert(1, south);
        roads[1].points.insert(1, north);
        roads.push(fixture::street(vec![Vec2::new(300.0, 30.0), south], 8.0));
        roads.push(fixture::street(vec![south, north], 8.0));
        roads.push(fixture::street(vec![north, Vec2::new(300.0, 190.0)], 8.0));
        (with_network(roads), apart)
    };
    let (map, _) = crossed(0.6);
    let (layers, report) = mesh_roads(
        &map,
        RoadStyle::default(),
        RoadShape::default(),
        VergeZoomBucket::for_zoom(0.0),
    );
    assert_eq!(report.drawn.medians, [1, 0, 0]);
    assert_eq!(report.drawn.crossings, 0);
    assert_eq!(report.junctions.count, 2);
    let mut untagged = map.roads.clone();
    untagged[3].sidewalks = [SidewalkSide::None; 2];
    let untagged = with_network(untagged);
    let (bare, _) = mesh_roads(
        &untagged,
        RoadStyle::default(),
        RoadShape::default(),
        VergeZoomBucket::for_zoom(0.0),
    );
    for (tagged, untagged) in layers.iter().zip(&bare) {
        assert_eq!(tagged.name, untagged.name);
        let (with, without) = (
            tagged.builder.positions_for_test(),
            untagged.builder.positions_for_test(),
        );
        let differs = with
            .iter()
            .zip(without)
            .position(|(a, b)| a != b)
            .or_else(|| (with.len() != without.len()).then_some(with.len().min(without.len())));
        let from = differs.unwrap_or(0);
        assert!(
            differs.is_none(),
            "{}: кусок в проёме пары рисуется как без тротуара; расходится с вершины {from} из {} / {}: {:?} / {:?}",
            tagged.name,
            with.len(),
            without.len(),
            &with[from..(from + 12).min(with.len())],
            &without[from..(from + 12).min(without.len())],
        );
    }
    // а у подхода с юга тротуар есть
    let half = (3.0 * 3.3 + 1.0) / 2.0;
    let sidewalks = layer(&layers, "sidewalks").builder.positions_for_test();
    assert!(
        sidewalks
            .iter()
            .any(|at| (at[0] - 300.0).abs() > 4.5 && at[1] > 60.0 && at[1] < 100.0 - half)
    );
    // и без пары тот же кусок его несёт: половины дальше 40 м друг от друга —
    // не пара, и куску между ними тротуар положен
    let (far, _) = crossed(60.0);
    let (layers, report) = mesh_roads(
        &far,
        RoadStyle::default(),
        RoadShape::default(),
        VergeZoomBucket::for_zoom(0.0),
    );
    assert_eq!(report.drawn.medians, [0, 0, 0]);
    let sidewalks = layer(&layers, "sidewalks").builder.positions_for_test();
    assert!(
        sidewalks
            .iter()
            .any(|at| (at[0] - 300.0).abs() > 4.5 && at[1] > 120.0 && at[1] < 140.0),
        "без пары кусок несёт тротуар"
    );
}

/// Кусок пары `from..to` у половины, идущей на восток: пара слева.
fn run_left(from: f32, to: f32) -> PairRun {
    PairRun::for_test(from, to, 1, true, 0.6, true)
}

/// Вершины тротуара улицы в 10 м с полосой в 2 м вдоль x от 0 до 100 — с
/// кусками пары `runs` и тротуаром по сторонам `sides`.
fn sidewalk_of(runs: &[PairRun], sides: [bool; 2]) -> Vec<[f32; 3]> {
    let mut builder = MeshBuilder::default();
    let body = [Vec2::ZERO, Vec2::new(100.0, 0.0)];
    let pairs = Pairs::of_runs(vec![runs.to_vec()]);
    let pieces = pairs.band_pieces(0, sides, 0.0, 100.0);
    push_sidewalk(
        &mut builder,
        &body,
        [10.0, 2.0],
        pieces.as_deref(),
        SIDEWALK_COLOR.to_linear(),
        [false; 2],
    );
    builder.positions_for_test().to_vec()
}

#[test]
fn a_sidewalk_without_pairs_is_one_band_on_its_sides() {
    let both = sidewalk_of(&[], [true; 2]);
    assert!(both.iter().any(|at| at[1] > 6.99) && both.iter().any(|at| at[1] < -6.99));
    // слева только: полоса в 12 м, сдвинутая на метр влево
    let left = sidewalk_of(&[], [true, false]);
    assert!(left.iter().all(|at| at[1] > -5.01 && at[1] < 7.01));
    assert!(left.iter().any(|at| at[1] > 6.99) && left.iter().any(|at| at[1] < -4.99));
    assert!(sidewalk_of(&[], [false; 2]).is_empty());
}

#[test]
fn a_short_gap_between_two_runs_gets_no_sidewalk_on_the_pair_side() {
    // дыра в 3 м между кусками с одной стороны — без тротуара с неё
    let bridged = sidewalk_of(&[run_left(10.0, 40.0), run_left(43.0, 80.0)], [true; 2]);
    assert!(
        bridged
            .iter()
            .filter(|at| at[1] > 5.01)
            .all(|at| at[0] < 10.01 || at[0] > 79.99),
        "слева тротуар только до пары и после неё"
    );
    assert!(
        bridged.iter().any(|at| at[1] < -6.99),
        "справа тротуар есть"
    );
    // дыра в 15 м — не шов, с обеих сторон тротуар
    let open = sidewalk_of(&[run_left(10.0, 40.0), run_left(55.0, 80.0)], [true; 2]);
    assert!(
        open.iter()
            .any(|at| at[1] > 6.99 && at[0] > 39.99 && at[0] < 55.01)
    );
    // обрезок короче полуметра не кладётся: у торцов пары тротуар не
    // появляется
    let trimmed = sidewalk_of(&[run_left(0.3, 99.8)], [true; 2]);
    assert!(trimmed.iter().all(|at| at[1] < 5.01));
}

/// У перекрёстка двух разделённых улиц пара половины наезжает на половину
/// чужой улицы, идущую рядом: на стыке кусков зазор переезжает с одного на
/// другой, переход тянет ось через перекрёсток, и прямая улица ныряет вбок и
/// возвращается, а узел перекрёстка уезжает с места (Тула, Октябрьская у
/// Максима Горького). Узел с чужой проезжей держит ось: оба куска сходят на
/// нет каждый на своей стороне, не доехав до перекрёстка.
#[test]
fn the_pair_gap_change_waits_out_the_crossing_street() {
    let mut map = MapData::default();
    // сквозная половина проспекта, ось x = 12; вершина (12, 150) — узел
    // перекрёстка
    let mut avenue = fixture::street(
        vec![
            Vec2::new(12.0, 0.0),
            Vec2::new(12.0, 150.0),
            Vec2::new(12.0, 300.0),
        ],
        10.9,
    );
    avenue.oneway = true;
    map.roads.push(avenue);
    // её встречная половина — севернее перекрёстка, кромки почти встык
    let mut north = fixture::street(vec![Vec2::new(1.0, 300.0), Vec2::new(1.0, 150.0)], 10.9);
    north.oneway = true;
    map.roads.push(north);
    // поперечная улица: от встречной половины через узел перекрёстка
    map.roads.push(fixture::street(
        vec![
            Vec2::new(1.0, 150.0),
            Vec2::new(12.0, 150.0),
            Vec2::new(26.0, 150.0),
        ],
        10.9,
    ));
    // половина чужой улицы, идущая рядом южнее перекрёстка (зазор 3.1),
    // продолжение той же цепочки
    let mut across = fixture::street(vec![Vec2::new(26.0, 150.0), Vec2::new(26.0, 0.0)], 10.9);
    across.oneway = true;
    map.roads.push(across);
    let prepared = Drawn::new(&map, &RoadStyle::default(), &RoadShape::default());
    // зазор пары переезжает с куска на кусок за перекрёстком: у самого
    // перекрёстка ось стоит на точках OSM
    let drawn = prepared.axis(0, Axis::Ribbon);
    let dip = drawn
        .iter()
        .filter(|p| (130.0..170.0).contains(&p.y))
        .map(|p| (p.x - 12.0).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        dip < 0.4,
        "ось у перекрёстка ушла с OSM на {dip:.2} м: переход зазора пары \
         протащило через перекрёсток"
    );
}
