use super::*;
use crate::geometry::distance_to_path;

#[test]
fn polygon_with_hole_triangulates() {
    let mut builder = MeshBuilder::default();
    builder.push_polygon(
        &[
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(0.0, 10.0),
        ],
        &[vec![
            Vec2::new(4.0, 4.0),
            Vec2::new(6.0, 4.0),
            Vec2::new(6.0, 6.0),
            Vec2::new(4.0, 6.0),
        ]],
        LinearRgba::WHITE,
    );
    assert!(!builder.is_empty());
    assert_eq!(builder.skipped_polygons(), 0);
    assert_eq!(builder.positions.len(), 8);
    // квадрат с дыркой — 8 треугольников
    assert_eq!(builder.indices.len(), 24);
}

/// Площадь собранной геометрии — суммой треугольников.
fn meshed_area(builder: &MeshBuilder) -> f32 {
    builder
        .indices
        .chunks_exact(3)
        .map(|triangle| {
            let [a, b, c] = [0, 1, 2].map(|i| {
                let position = builder.positions[triangle[i] as usize];
                Vec2::new(position[0], position[1])
            });
            (b - a).perp_dot(c - a).abs() / 2.0
        })
        .sum()
}

/// Обрезка окном оставляет ровно пересечение: квад 10 × 10, окно захватывает
/// его четверть, — и ни одна вершина не остаётся за окном. Цвет на линии реза
/// — интерполяция: у одноцветного квада он обязан остаться тем же.
#[test]
fn clipping_keeps_exactly_what_lies_inside_the_window() {
    let mut builder = MeshBuilder::with_surface_coords();
    builder.push_rect(Vec2::ZERO, Vec2::splat(10.0), LinearRgba::WHITE);
    // второй квад целиком за окном — от него не остаётся ничего
    builder.push_rect(Vec2::splat(50.0), Vec2::splat(60.0), LinearRgba::WHITE);
    let (min, max) = (Vec2::splat(5.0), Vec2::splat(20.0));
    builder.clip_to_rect(min, max);

    assert!((meshed_area(&builder) - 25.0).abs() < 1e-3);
    for position in &builder.positions {
        let point = Vec2::new(position[0], position[1]);
        assert!(
            point.cmpge(min).all() && point.cmple(max).all(),
            "{point:?}"
        );
    }
    assert!(builder.colors.iter().all(|color| *color == [1.0; 4]));
    // атрибут фактуры идёт вершина в вершину с позициями
    assert_eq!(
        builder.ribbon.as_ref().map(Vec::len),
        Some(builder.positions.len())
    );
}

#[test]
fn degenerate_polygon_is_skipped() {
    let mut builder = MeshBuilder::default();
    builder.push_polygon(&[Vec2::ZERO, Vec2::new(1.0, 1.0)], &[], LinearRgba::WHITE);
    assert!(builder.is_empty());
    assert_eq!(builder.skipped_polygons(), 1);
}

/// Кольцо, схлопнувшееся в точку: на 10^30 м `f32` не отличает радиус, и все
/// вершины круга совпадают. earcut не падает на таком кольце — фигура
/// пропускается со счётчиком, как вырожденная.
#[test]
fn a_ring_collapsed_into_one_point_is_skipped() {
    let mut builder = MeshBuilder::default();
    builder.push_polygon(&[Vec2::splat(1.0e30); 24], &[], LinearRgba::WHITE);
    assert!(builder.is_empty());
    assert_eq!(builder.skipped_polygons(), 1);
}

/// Замкнутый путь со звеном за 10^19 м: длина кольца — бесконечность, и излом
/// «через шов» выходит не-числом (`inf.rem_euclid(inf)`). Такой излом не
/// вставляется — иначе в путь краски дописывалась вершина NaN.
#[test]
fn a_ring_of_infinite_length_gets_no_vertex_that_is_not_a_number() {
    let ring = [Vec2::ZERO, Vec2::new(1.0e20, 0.0), Vec2::new(1.0e20, 10.0)];
    let breaks = [Break {
        at: Vec2::new(1.0e20, 5.0),
        reach: 1.0,
    }];
    let (path, _, _) = break_profile(&ring, true, &breaks, 0.5);
    assert!(path.iter().all(|point| point.is_finite()), "{path:?}");
}

/// Не-конечная вершина — битая геометрия: многоугольник пропускается со
/// счётчиком, а не падает в earcut и не кладёт треугольники с NaN и inf.
#[test]
fn a_polygon_with_a_non_finite_vertex_is_skipped() {
    let mut builder = MeshBuilder::default();
    let off_world = [
        Vec2::new(f32::INFINITY, 0.0),
        Vec2::new(f32::INFINITY, 2.0),
        Vec2::new(f32::INFINITY, -2.0),
    ];
    builder.push_polygon(&off_world, &[], LinearRgba::WHITE);
    assert!(builder.is_empty());
    assert_eq!(builder.skipped_polygons(), 1);

    let mut builder = MeshBuilder::default();
    let quad = [
        Vec2::ZERO,
        Vec2::new(f32::INFINITY, 0.0),
        Vec2::new(f32::INFINITY, 4.0),
        Vec2::new(0.0, 4.0),
    ];
    builder.push_polygon(&quad, &[], LinearRgba::WHITE);
    assert!(builder.is_empty());
    assert_eq!(builder.skipped_polygons(), 1);
}

#[test]
fn convex_contour_is_a_fan_from_its_first_vertex() {
    let mut builder = MeshBuilder::default();
    let hexagon = [
        Vec2::new(2.0, 0.0),
        Vec2::new(1.0, 2.0),
        Vec2::new(-1.0, 2.0),
        Vec2::new(-2.0, 0.0),
        Vec2::new(-1.0, -2.0),
        Vec2::new(1.0, -2.0),
    ];
    builder.push_convex(&hexagon, LinearRgba::WHITE);
    assert_eq!(builder.skipped_polygons(), 0);
    // вершина на точку контура, треугольников на две меньше
    assert_eq!(builder.positions.len(), 6);
    assert_eq!(builder.indices.len(), 12);
    assert_eq!(builder.indices[..3], [0, 1, 2]);
    // второй контур в том же сборщике считает индексы от своей базы
    builder.push_convex(&hexagon, LinearRgba::WHITE);
    assert_eq!(builder.positions.len(), 12);
    assert_eq!(builder.indices[12..15], [6, 7, 8]);
}

#[test]
fn degenerate_convex_contour_is_skipped() {
    let mut builder = MeshBuilder::default();
    builder.push_convex(&[Vec2::ZERO, Vec2::new(1.0, 1.0)], LinearRgba::WHITE);
    assert!(builder.is_empty());
    assert_eq!(builder.skipped_polygons(), 1);
}

/// Веер вне двери earcut не-конечную вершину тоже не кладёт.
#[test]
fn a_convex_contour_with_a_non_finite_vertex_is_skipped() {
    let mut builder = MeshBuilder::default();
    builder.push_convex(
        &[
            Vec2::ZERO,
            Vec2::new(f32::INFINITY, 0.0),
            Vec2::new(0.0, 4.0),
        ],
        LinearRgba::WHITE,
    );
    assert!(builder.is_empty());
    assert_eq!(builder.skipped_polygons(), 1);
}

#[test]
fn closed_stroke_wraps_around_and_keeps_width() {
    let square = [
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(10.0, 10.0),
        Vec2::new(0.0, 10.0),
    ];
    let mut builder = MeshBuilder::default();
    builder.push_stroke(&square, true, 2.0, LinearRgba::WHITE);
    // замкнутая лента: по кваду на ребро, включая ребро назад в начало
    assert_eq!(builder.positions.len(), 16);
    assert_eq!(builder.indices.len(), 24);
    // прямой угол: miter ставит вершины ровно на ±полширины от контура,
    // ничего не торчит дальше (у push_polyline торцы уходили за угол)
    for position in &builder.positions {
        let corner = Vec2::new(position[0], position[1]);
        let offset_by_half = |value: f32| {
            [-1.0, 1.0, 9.0, 11.0]
                .iter()
                .any(|expected: &f32| (value - expected).abs() < 1e-4)
        };
        assert!(
            offset_by_half(corner.x) && offset_by_half(corner.y),
            "stroke vertex off the band: {corner:?}"
        );
    }
}

#[test]
fn open_stroke_does_not_extend_past_its_ends() {
    let mut builder = MeshBuilder::default();
    builder.push_stroke(
        &[Vec2::ZERO, Vec2::new(10.0, 0.0)],
        false,
        2.0,
        LinearRgba::WHITE,
    );
    assert_eq!(builder.indices.len(), 6);
    let max_x = builder
        .positions
        .iter()
        .map(|position| position[0])
        .fold(f32::NEG_INFINITY, f32::max);
    // push_polyline продлил бы торец до 11.0 — здесь ровно конец пути
    assert_eq!(max_x, 10.0);
}

#[test]
fn stroke_merges_points_closer_than_quarter_width() {
    let mut builder = MeshBuilder::default();
    let dense: Vec<Vec2> = (0..5)
        .map(|step| Vec2::new(step as f32 * 0.01, 0.0))
        .collect();
    builder.push_stroke(&dense, false, 2.0, LinearRgba::WHITE);
    // все точки в пределах 0.5 — путь схлопывается и рисовать нечего
    assert!(builder.is_empty());
}

#[test]
fn polyline_makes_quad_per_segment() {
    let mut builder = MeshBuilder::default();
    builder.push_polyline(
        &[Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)],
        2.0,
        LinearRgba::WHITE,
    );
    assert_eq!(builder.positions.len(), 8);
    assert_eq!(builder.indices.len(), 12);
}

/// Прямой штрих — лента из двух точек, четыре вершины на квад.
const VERTS_PER_STRAIGHT_DASH: usize = 4;

#[test]
fn dashes_cover_the_path_at_the_given_period() {
    let mut builder = MeshBuilder::default();
    builder.push_dashes(
        &[Vec2::ZERO, Vec2::new(100.0, 0.0)],
        2.0,
        6.0,
        6.0,
        LinearRgba::WHITE,
        RibbonJoin::Miter,
    );
    // период 12 м на 100 м: штрихи с 0, 12, … 96 — восемь целых и хвост
    assert_eq!(builder.positions.len(), 9 * VERTS_PER_STRAIGHT_DASH);
}

/// Звено оси в бесконечность — битая геометрия: лента кончается на его
/// начале, и ни одна её вершина не уходит в бесконечность.
#[test]
fn an_endless_link_ends_a_miter_ribbon_at_its_start() {
    let path = [
        Vec2::ZERO,
        Vec2::new(10.0, 0.0),
        Vec2::new(f32::INFINITY, 0.0),
        Vec2::new(40.0, 0.0),
    ];
    let mut builder = MeshBuilder::default();
    builder.push_ribbon(
        &path,
        false,
        2.0,
        LinearRgba::WHITE,
        RibbonJoin::Miter,
        RibbonCap::Butt,
    );
    // один квад — звено до бесконечного; звенья за ним не рисуются
    assert_eq!(builder.positions.len(), 4);
    assert!(
        builder
            .positions
            .iter()
            .flatten()
            .all(|value| value.is_finite())
    );
}

/// Ширина ленты — не число: паники нет, двери нет и вершины нет. Слияние точек
/// оси (`width / 4`, `ribbon_vertices`) не видит расстояния больше NaN или
/// бесконечности, остаётся одна точка — и `push_ribbon_shaped` выходит до
/// первого квада. Пропуском это не считается: `skipped_polygons` — счётчик
/// полигона и веера. Ширина конечна у источника (тег, сечение, ручка, а со
/// снапшота — `snapshot::decode` отвергает иную), поэтому лента её не
/// проверяет. Страж границы: покраснеет, если дверь здесь появится.
#[test]
fn a_ribbon_with_a_width_that_is_not_a_number_lays_nothing() {
    let path = [Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)];
    for width in [f32::NAN, f32::INFINITY] {
        let mut builder = MeshBuilder::default();
        builder.push_ribbon(
            &path,
            false,
            width,
            LinearRgba::WHITE,
            RibbonJoin::Miter,
            RibbonCap::Butt,
        );
        assert!(builder.is_empty(), "{width}");
        assert_eq!(builder.skipped_polygons(), 0, "{width}");
    }
}

#[test]
fn a_path_shorter_than_one_dash_still_gets_a_dash() {
    // в ж/д развязке коротких ways большинство, и голая лента без штриховки
    // читалась бы как дорога
    let mut builder = MeshBuilder::default();
    builder.push_dashes(
        &[Vec2::ZERO, Vec2::new(10.0, 0.0)],
        2.0,
        30.0,
        30.0,
        LinearRgba::WHITE,
        RibbonJoin::Miter,
    );
    assert_eq!(builder.positions.len(), VERTS_PER_STRAIGHT_DASH);
}

#[test]
fn dashes_follow_the_bends_of_the_path() {
    let path = [Vec2::ZERO, Vec2::new(30.0, 0.0), Vec2::new(30.0, 30.0)];
    let width = 2.0;
    let mut builder = MeshBuilder::default();
    builder.push_dashes(&path, width, 6.0, 6.0, LinearRgba::WHITE, RibbonJoin::Miter);
    assert!(!builder.is_empty());
    // штрих, накрывший излом, обязан повернуть вместе с путём, а не срезать угол
    for position in &builder.positions {
        let point = Vec2::new(position[0], position[1]);
        let distance = distance_to_path(point, &path);
        assert!(distance <= width / 2.0 + 1e-3, "dash drifted {distance} m");
    }
}

#[test]
fn ticks_sit_across_the_path_at_the_given_step() {
    let mut builder = MeshBuilder::default();
    // шаг 6 м на 60 м, первая шпала на 3 м: 3, 9, … 57 — десять штук
    builder.push_ticks(
        &[Vec2::ZERO, Vec2::new(60.0, 0.0)],
        4.0,
        0.7,
        6.0,
        LinearRgba::WHITE,
    );
    assert_eq!(builder.positions.len(), 10 * 4);

    // путь идёт по x, значит шпала обязана стоять поперёк — по y, на ±половину
    // длины, и нигде не выйти за неё
    let spread = |axis: usize| {
        builder
            .positions
            .iter()
            .map(|position| position[axis].abs())
            .fold(0.0_f32, f32::max)
    };
    assert!((spread(1) - 2.0).abs() < 1e-4, "tick is not 4 m across");
}

#[test]
fn ticks_turn_with_the_path() {
    // после излома на 90° шпалы обязаны развернуться вместе с путём
    let mut builder = MeshBuilder::default();
    builder.push_ticks(
        &[Vec2::ZERO, Vec2::new(30.0, 0.0), Vec2::new(30.0, 30.0)],
        4.0,
        0.7,
        6.0,
        LinearRgba::WHITE,
    );
    // на втором колене шпала лежит поперёк y, то есть тянется по x за x = 30
    let beyond = builder
        .positions
        .iter()
        .any(|position| position[0] > 31.0 && position[1] > 1.0);
    assert!(beyond, "ticks did not rotate on the bend");
}

#[test]
fn a_degenerate_path_makes_no_ticks() {
    let mut builder = MeshBuilder::default();
    builder.push_ticks(&[Vec2::ZERO], 4.0, 0.7, 6.0, LinearRgba::WHITE);
    builder.push_ticks(
        &[Vec2::ZERO, Vec2::new(10.0, 0.0)],
        4.0,
        0.7,
        0.0,
        LinearRgba::WHITE,
    );
    assert!(builder.is_empty());
}

#[test]
fn a_degenerate_path_makes_no_dashes() {
    let mut builder = MeshBuilder::default();
    builder.push_dashes(
        &[Vec2::ZERO],
        2.0,
        6.0,
        6.0,
        LinearRgba::WHITE,
        RibbonJoin::Miter,
    );
    builder.push_dashes(
        &[Vec2::ZERO, Vec2::new(10.0, 0.0)],
        2.0,
        0.0,
        6.0,
        LinearRgba::WHITE,
        RibbonJoin::Miter,
    );
    assert!(builder.is_empty());
}

/// Ни одна вершина скруглённой ленты не имеет права уйти дальше полуширины,
/// торцы включительно.
#[test]
fn round_ribbon_stays_within_half_width() {
    let path = [
        Vec2::ZERO,
        Vec2::new(10.0, 0.0),
        Vec2::new(14.0, 8.0),
        Vec2::new(4.0, 12.0),
    ];
    let mut builder = MeshBuilder::default();
    builder.push_ribbon(
        &path,
        false,
        2.0,
        LinearRgba::WHITE,
        RibbonJoin::Round,
        RibbonCap::Round,
    );
    for position in &builder.positions {
        let vertex = Vec2::new(position[0], position[1]);
        assert!(
            distance_to_path(vertex, &path) <= 1.0 + 1e-4,
            "round ribbon vertex off the band: {vertex:?}"
        );
    }
}

#[test]
fn a_nearly_straight_round_join_shares_its_vertices() {
    // излом в 0.4° веера не получает; торцы квадов обязаны совпасть точь-в-
    // точь, иначе между ними остаётся волосяная щель поперёк ленты (проезд
    // у стоянки на Туле, way 2065)
    let bend = Vec2::new(10.0, 0.0);
    let path = [
        Vec2::ZERO,
        bend,
        bend + Vec2::from_angle(0.4_f32.to_radians()) * 10.0,
    ];
    let mut builder = MeshBuilder::default();
    builder.push_ribbon(
        &path,
        false,
        5.0,
        LinearRgba::WHITE,
        RibbonJoin::Round,
        RibbonCap::Butt,
    );
    assert_eq!(builder.positions.len(), 8, "no fan on a hair of a bend");
    // первый квад кончается там, где начинается второй
    assert_eq!(builder.positions[2], builder.positions[5]);
    assert_eq!(builder.positions[3], builder.positions[4]);
}

#[test]
fn round_join_fills_the_outer_gap() {
    // прямой угол влево: щель butt-квадов справа по ходу, веер обязан лечь
    // на дугу радиуса в полуширину вокруг излома
    let corner = Vec2::new(10.0, 0.0);
    let path = [Vec2::ZERO, corner, Vec2::new(10.0, 10.0)];
    let mut builder = MeshBuilder::default();
    builder.push_ribbon(
        &path,
        false,
        2.0,
        LinearRgba::WHITE,
        RibbonJoin::Round,
        RibbonCap::Butt,
    );
    // два сегмента по кваду + веер, у веера центр в изломе
    assert!(builder.positions.len() > 8, "join fan is missing");
    let fan = &builder.positions[8..];
    assert_eq!(Vec2::new(fan[0][0], fan[0][1]), corner);
    for position in &fan[1..] {
        let vertex = Vec2::new(position[0], position[1]);
        assert!(
            (vertex.distance(corner) - 1.0).abs() < 1e-4,
            "fan vertex off the arc: {vertex:?}"
        );
        // внешняя сторона левого поворота — правая, то есть y < 0 или x > 10
        assert!(vertex.x >= corner.x - 1e-4 && vertex.y <= corner.y + 1e-4);
    }
}

/// Лента из трёх точек с изломом в `turn` градусов на средней.
fn bent_round_ribbon(turn: f32, width: f32) -> MeshBuilder {
    let mut builder = MeshBuilder::default();
    let elbow = Vec2::new(10.0, 0.0);
    builder.push_ribbon(
        &[
            Vec2::ZERO,
            elbow,
            elbow + Vec2::from_angle(turn.to_radians()) * 10.0,
        ],
        false,
        width,
        LinearRgba::WHITE,
        RibbonJoin::Round,
        RibbonCap::Butt,
    );
    builder
}

#[test]
fn invisible_turns_skip_the_join_fan() {
    // щель шириной 1.75 · 0.5° ≈ 1.5 см — мельче ARC_TOLERANCE, веера нет
    let builder = bent_round_ribbon(0.5, 3.5);
    assert_eq!(builder.positions.len(), 8);
    assert_eq!(builder.indices.len(), 12);
}

#[test]
fn visible_turns_get_a_join_fan() {
    // а тот же излом в 5° оставляет 15 см — на приближении это видимая
    // прорезь поперёк дороги, веер обязан быть
    let builder = bent_round_ribbon(5.0, 3.5);
    assert!(builder.positions.len() > 8, "join fan is missing");
}

#[test]
fn round_cap_bulges_past_the_end_by_half_width() {
    let mut builder = MeshBuilder::default();
    builder.push_ribbon(
        &[Vec2::ZERO, Vec2::new(10.0, 0.0)],
        false,
        2.0,
        LinearRgba::WHITE,
        RibbonJoin::Round,
        RibbonCap::Round,
    );
    let max_x = builder
        .positions
        .iter()
        .map(|position| position[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let min_x = builder
        .positions
        .iter()
        .map(|position| position[0])
        .fold(f32::INFINITY, f32::min);
    // полуширины за торец — как у квадратного продления push_polyline, так что
    // габарит дороги не меняется, меняется форма. Дуга ломаная и вершину
    // полудиска сэмплирует не всегда, поэтому недобор в пределах допуска на
    // стрелку хорды; перебора не бывает никогда
    assert!(max_x <= 11.0 + 1e-4, "end cap overshoots: {max_x}");
    assert!(min_x >= -1.0 - 1e-4, "start cap overshoots: {min_x}");
    assert!(max_x >= 11.0 - ARC_TOLERANCE, "end cap short: {max_x}");
    assert!(min_x <= -1.0 + ARC_TOLERANCE, "start cap short: {min_x}");
}

/// Торцы задаются по отдельности: русло, упирающееся одним концом во вход в
/// трубу, обязано быть срезано ровно там и остаться скруглённым с другого.
#[test]
fn capped_ribbon_rounds_only_the_asked_end() {
    let mut builder = MeshBuilder::default();
    builder.push_ribbon_capped(
        &[Vec2::ZERO, Vec2::new(10.0, 0.0)],
        false,
        2.0,
        LinearRgba::WHITE,
        RibbonJoin::Round,
        [RibbonCap::Round, RibbonCap::Butt],
    );
    let max_x = builder
        .positions
        .iter()
        .map(|position| position[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let min_x = builder
        .positions
        .iter()
        .map(|position| position[0])
        .fold(f32::INFINITY, f32::min);
    assert!(
        max_x <= 10.0 + 1e-4,
        "butt end bulges past the node: {max_x}"
    );
    assert!(
        min_x <= -1.0 + ARC_TOLERANCE,
        "round start is missing: {min_x}"
    );
}

/// Разомкнутая лента с разрывами разметки — то, чем рисуется проезжая часть.
fn open_ribbon(
    join: RibbonJoin,
    caps: [RibbonCap; 2],
    breaks: RibbonBreaks<'_>,
) -> RibbonShape<'_> {
    RibbonShape {
        closed: false,
        join,
        caps,
        breaks,
    }
}

/// Квадратное кольцо стороной 20 м — путь с повторённой первой точкой, как его
/// отдаёт OSM.
fn square_ring() -> [Vec2; 5] {
    [
        Vec2::new(-10.0, -10.0),
        Vec2::new(10.0, -10.0),
        Vec2::new(10.0, 10.0),
        Vec2::new(-10.0, 10.0),
        Vec2::new(-10.0, -10.0),
    ]
}

/// У замкнутой ленты торцов нет вовсе, а шов получает веер, как всякий излом.
///
/// Разомкнутой лентой кольцо рисовалось с двумя полудисками на шве — поверх
/// собственного асфальта и со своей, замороженной рамой: круглое пятно со
/// смещёнными штрихами разметки и колеями (отчёт автора по кольцу ТРЦ «Макси»).
#[test]
fn a_closed_ribbon_has_no_caps_and_joins_its_seam() {
    let vertices = |closed, cap| {
        let mut builder = MeshBuilder::default();
        builder.push_ribbon(
            &square_ring(),
            closed,
            4.0,
            LinearRgba::WHITE,
            RibbonJoin::Round,
            cap,
        );
        builder.vertex_count()
    };
    assert_eq!(
        vertices(true, RibbonCap::Round),
        vertices(true, RibbonCap::Butt),
        "торцов у кольца нет, их стиль ничего не меняет"
    );
    assert!(
        vertices(false, RibbonCap::Round) > vertices(false, RibbonCap::Butt),
        "у разомкнутой торцы есть — иначе тест ни о чём"
    );
    assert!(
        vertices(true, RibbonCap::Butt) > vertices(false, RibbonCap::Butt),
        "шов замкнутой получает четвёртый веер"
    );
}

/// «До разрыва» у кольца считается **по кругу**: на шве она такая же, как в
/// любой другой точке на том же удалении от разрыва, а расти перестаёт в
/// противоположной разрыву точке — и туда вставляется вершина, иначе квад,
/// накрывший её, увёл бы разметку за разрыв, которого там нет.
#[test]
fn a_closed_ribbon_measures_the_break_around_the_circle() {
    let mut builder = MeshBuilder::with_surface_coords();
    builder.push_ribbon_shaped(
        &square_ring(),
        4.0,
        LinearRgba::WHITE,
        RibbonShape {
            closed: true,
            join: RibbonJoin::Round,
            caps: [RibbonCap::Butt; 2],
            breaks: RibbonBreaks::At(&[Break {
                at: Vec2::new(0.0, -10.0),
                reach: 2.0,
            }]),
        },
    );
    let coords = builder.ribbon_coords_for_test().unwrap();
    // все вершины поперечника осевой точки — углы квадов и веер — несут одну
    // «до разрыва»; сама осевая точка вершиной не становится
    let across = |point: Vec2| -> Vec<f32> {
        builder
            .positions
            .iter()
            .zip(coords)
            .filter(|(position, _)| Vec2::new(position[0], position[1]).distance(point) <= 3.0)
            .map(|(_, ribbon)| ribbon[1])
            .collect()
    };
    let all_at = |point: Vec2, expected: f32| {
        let values = across(point);
        assert!(!values.is_empty(), "нет вершин у {point:?}");
        for value in values {
            assert!(
                (value - expected).abs() < 1e-3,
                "у {point:?} «до разрыва» {value}, ожидалось {expected}"
            );
        }
    };
    // шов — в 10 м от центра разрыва по кругу, полудлина разрыва 2 м
    all_at(Vec2::new(-10.0, -10.0), 8.0);
    // противоположная разрыву точка кольца периметром 80 м — в 40 м по любой
    // стороне; вершина там есть, иначе квад увёл бы разметку дальше
    all_at(Vec2::new(0.0, 10.0), 38.0);
}

/// Разрыв, спроецировавшийся на **замыкающее** звено кольца, находится там же,
/// где всякий другой, и вершина под него дописывается в хвост: соседей, между
/// которых её вставить, у этого звена нет.
#[test]
fn a_break_on_the_closing_link_is_found() {
    let mut builder = MeshBuilder::with_surface_coords();
    builder.push_ribbon_shaped(
        &square_ring(),
        4.0,
        LinearRgba::WHITE,
        RibbonShape {
            closed: true,
            join: RibbonJoin::Round,
            caps: [RibbonCap::Butt; 2],
            breaks: RibbonBreaks::At(&[Break {
                at: Vec2::new(-10.0, 0.0),
                reach: 2.0,
            }]),
        },
    );
    let coords = builder.ribbon_coords_for_test().unwrap();
    let inside = builder
        .positions
        .iter()
        .zip(coords)
        .filter(|(position, _)| position[0] < -9.0 && position[1].abs() < 1.0)
        .map(|(_, ribbon)| ribbon[1])
        .fold(f32::INFINITY, f32::min);
    assert!(
        inside < 0.0,
        "внутри разрыва «до разрыва» отрицательна, а вышло {inside}"
    );
}

/// Квадрат 20 × 20 с обходом против часовой стрелки.
fn ccw_square() -> [Vec2; 4] {
    [
        Vec2::ZERO,
        Vec2::new(20.0, 0.0),
        Vec2::new(20.0, 20.0),
        Vec2::new(0.0, 20.0),
    ]
}

/// Кайма квадрата лежит внутри него при любом направлении обхода: дальний
/// край — ровно на ширину каймы от контура.
#[test]
fn inset_band_stays_inside_the_ring_whichever_way_it_winds() {
    for ring in [
        ccw_square().to_vec(),
        ccw_square().into_iter().rev().collect(),
    ] {
        let mut builder = MeshBuilder::default();
        let width = builder.push_inset_band(&ring, 2.0, false, LinearRgba::RED, LinearRgba::WHITE);
        assert_eq!(width, Some(2.0));
        // четыре квада по четыре вершины
        assert_eq!(builder.vertex_count(), 16);
        for position in &builder.positions {
            assert!(
                (-1e-4..=20.0 + 1e-4).contains(&position[0])
                    && (-1e-4..=20.0 + 1e-4).contains(&position[1]),
                "band vertex outside the ring: {position:?}"
            );
        }
        let inner: Vec<_> = builder
            .positions
            .iter()
            .filter(|position| {
                position[0] > 1e-4
                    && position[0] < 20.0 - 1e-4
                    && position[1] > 1e-4
                    && position[1] < 20.0 - 1e-4
            })
            .collect();
        assert_eq!(inner.len(), 8, "far edge vertices: {inner:?}");
        for position in inner {
            let near_far_edge =
                |value: f32| (value - 2.0).abs() < 1e-4 || (value - 18.0).abs() < 1e-4;
            assert!(
                near_far_edge(position[0]) && near_far_edge(position[1]),
                "{position:?}"
            );
        }
    }
}

/// Кайма дырки лежит снаружи её контура — в заливке, а не в самой дырке.
#[test]
fn inset_band_of_a_hole_lies_outside_it() {
    let hole = ccw_square();
    let mut builder = MeshBuilder::default();
    builder.push_inset_band(&hole, 2.0, true, LinearRgba::RED, LinearRgba::WHITE);
    let outside = builder.positions.iter().filter(|position| {
        position[0] < -1e-4
            || position[0] > 20.0 + 1e-4
            || position[1] < -1e-4
            || position[1] > 20.0 + 1e-4
    });
    assert_eq!(outside.count(), 8, "far edge should sit outside the hole");
}

/// Узкая полоса каймы не получает: два метра с каждой стороны на трёхметровом
/// газоне-разделителе вылезли бы за его дальний край на дорогу.
#[test]
fn inset_band_is_clamped_by_the_ring_thickness() {
    let strip = [
        Vec2::ZERO,
        Vec2::new(100.0, 0.0),
        Vec2::new(100.0, 3.0),
        Vec2::new(0.0, 3.0),
    ];
    let mut builder = MeshBuilder::default();
    let width = builder
        .push_inset_band(&strip, 2.0, false, LinearRgba::RED, LinearRgba::WHITE)
        .unwrap();
    // толщина полосы (площадь / периметр) — 300 / 206 ≈ 1.46 м, кайма — 0.6 её
    assert!(width < 1.0, "{width}");
    let hair = [
        Vec2::ZERO,
        Vec2::new(100.0, 0.0),
        Vec2::new(100.0, 0.2),
        Vec2::new(0.0, 0.2),
    ];
    let mut builder = MeshBuilder::default();
    assert_eq!(
        builder.push_inset_band(&hair, 2.0, false, LinearRgba::RED, LinearRgba::WHITE),
        None
    );
    assert!(builder.is_empty());
}

#[test]
fn a_plain_builder_carries_no_ribbon_coords() {
    let mut builder = MeshBuilder::default();
    builder.push_ribbon(
        &[Vec2::ZERO, Vec2::new(10.0, 0.0)],
        false,
        2.0,
        LinearRgba::WHITE,
        RibbonJoin::Round,
        RibbonCap::Round,
    );
    assert!(builder.ribbon_coords_for_test().is_none());
}

/// Меш поверхности несёт координаты на каждой вершине — и у ленты, и у
/// полигона, у которого они нулевые; иначе раскладка вершин не сойдётся.
#[test]
fn surface_coords_cover_every_vertex() {
    let mut builder = MeshBuilder::with_surface_coords();
    builder.push_polygon(
        &[Vec2::ZERO, Vec2::new(4.0, 0.0), Vec2::new(4.0, 4.0)],
        &[],
        LinearRgba::WHITE,
    );
    builder.push_ribbon(
        &[Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)],
        false,
        2.0,
        LinearRgba::WHITE,
        RibbonJoin::Round,
        RibbonCap::Round,
    );
    let coords = builder.ribbon_coords_for_test().unwrap();
    assert_eq!(coords.len(), builder.vertex_count());
    assert!(coords[..3].iter().all(|&ribbon| ribbon == [0.0; 4]));
}

/// Поперёк — ±полуширина на краях ленты, «до разрыва» растёт от обоих торцов
/// к середине, полуширина — та, что просили; раскладки полос нет — ноль.
#[test]
fn ribbon_coords_follow_the_ribbon_frame() {
    let mut builder = MeshBuilder::with_surface_coords();
    builder.push_ribbon(
        &[Vec2::ZERO, Vec2::new(30.0, 0.0)],
        false,
        4.0,
        LinearRgba::WHITE,
        RibbonJoin::Round,
        RibbonCap::Butt,
    );
    let coords = builder.ribbon_coords_for_test().unwrap();
    // середина вставлена: два квада по четыре вершины
    assert_eq!(builder.vertex_count(), 8);
    for (position, ribbon) in builder.positions.iter().zip(coords) {
        let [across, to_break, half_width, mode] = *ribbon;
        assert_eq!(
            across, position[1],
            "across follows the offset from the axis"
        );
        let expected = position[0].min(30.0 - position[0]);
        assert!(
            (to_break - expected).abs() < 1e-4,
            "to_break at x={}: {to_break} vs {expected}",
            position[0]
        );
        assert_eq!(half_width, 2.0);
        assert_eq!(mode, 0.0, "no lanes");
    }
    let middle = builder
        .positions
        .iter()
        .filter(|position| (position[0] - 15.0).abs() < 1e-4)
        .count();
    assert_eq!(middle, 4, "the midpoint vertex pair is missing");
}

/// С раскладкой полос координаты ленты — от узла сетки полос: поперёк и обе
/// границы проезжей части сдвинуты на него.
#[test]
fn lane_coords_are_measured_from_the_lane_grid() {
    let mut builder = MeshBuilder::with_surface_coords();
    let frame = LaneFrame {
        origin: 1.65,
        low: -4.95,
        high: 4.95,
    };
    builder.set_lanes(Some(frame));
    builder.push_ribbon(
        &[Vec2::ZERO, Vec2::new(30.0, 0.0)],
        false,
        10.9,
        LinearRgba::WHITE,
        RibbonJoin::Round,
        RibbonCap::Butt,
    );
    let coords = builder.ribbon_coords_for_test().unwrap();
    for (position, ribbon) in builder.positions.iter().zip(coords) {
        assert!(
            (ribbon[0] - (position[1] - 1.65)).abs() < 1e-4,
            "{ribbon:?}"
        );
        assert!((ribbon[2] + 6.6).abs() < 1e-4);
        assert!((ribbon[3] - 3.3).abs() < 1e-4);
    }
}

/// Клин ведёт раскладку от одной к другой по доле пути: на середине — ровно
/// посередине.
#[test]
fn a_taper_carries_the_lane_frame_across() {
    let mut builder = MeshBuilder::with_surface_coords();
    let from = LaneFrame {
        origin: 0.0,
        low: -3.3,
        high: 3.3,
    };
    let to = LaneFrame {
        origin: 1.65,
        low: -4.95,
        high: 4.95,
    };
    builder.set_lane_taper(Some(from), Some(to));
    builder.push_taper(
        &[Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(20.0, 0.0)],
        [7.6, 10.9],
        [100.0, 100.0],
        LinearRgba::WHITE,
    );
    let coords = builder.ribbon_coords_for_test().unwrap();
    let middle = from.lerp(to, 0.5);
    for (position, ribbon) in builder.positions.iter().zip(coords) {
        if (position[0] - 10.0).abs() > 1e-4 {
            continue;
        }
        assert!((ribbon[0] - (position[1] - middle.origin)).abs() < 1e-4);
        assert!((ribbon[2] - (middle.low - middle.origin)).abs() < 1e-4);
        assert!((ribbon[3] - (middle.high - middle.origin)).abs() < 1e-4);
    }
}

/// Профиль раскладки ставит вершину ленты на каждую свою пару и ведёт
/// раскладку между ними по прямой; за крайней парой — крайняя.
#[test]
fn a_lane_profile_puts_a_vertex_on_each_pair() {
    let mut builder = MeshBuilder::with_surface_coords();
    let node = LaneFrame {
        origin: 0.0,
        low: 0.0,
        high: 6.6,
    };
    let body = LaneFrame {
        origin: 1.65,
        low: -4.95,
        high: 4.95,
    };
    builder.set_lane_profile(Some(body), vec![(0.0, node), (4.0, body)]);
    builder.push_ribbon(
        &[Vec2::ZERO, Vec2::new(30.0, 0.0)],
        false,
        10.9,
        LinearRgba::WHITE,
        RibbonJoin::Round,
        RibbonCap::Butt,
    );
    let coords = builder.ribbon_coords_for_test().unwrap();
    let at = |x: f32| {
        builder
            .positions
            .iter()
            .zip(coords)
            .filter(|(position, _)| (position[0] - x).abs() < 1e-4)
            .map(|(_, ribbon)| *ribbon)
            .collect::<Vec<_>>()
    };
    let expect = |x: f32, frame: LaneFrame| {
        let found = at(x);
        assert!(!found.is_empty(), "no vertex at {x}");
        for ribbon in found {
            assert!(
                (ribbon[2] - (frame.low - frame.origin)).abs() < 1e-4,
                "{x}: {ribbon:?}"
            );
            assert!(
                (ribbon[3] - (frame.high - frame.origin)).abs() < 1e-4,
                "{x}: {ribbon:?}"
            );
        }
    };
    expect(0.0, node);
    expect(4.0, body);
    expect(30.0, body);
}

/// За торцом «до торца» отрицательно — по нему шейдер гасит разметку на
/// полудиске, торчащем на перекрёсток.
#[test]
fn cap_coords_go_negative_past_the_end() {
    let mut builder = MeshBuilder::with_surface_coords();
    builder.push_ribbon(
        &[Vec2::ZERO, Vec2::new(10.0, 0.0)],
        false,
        2.0,
        LinearRgba::WHITE,
        RibbonJoin::Round,
        RibbonCap::Round,
    );
    let coords = builder.ribbon_coords_for_test().unwrap();
    let beyond: Vec<f32> = builder
        .positions
        .iter()
        .zip(coords)
        .filter(|(position, _)| position[0] > 10.0 + 1e-4 || position[0] < -1e-4)
        .map(|(_, ribbon)| ribbon[1])
        .collect();
    assert!(!beyond.is_empty(), "no cap vertices past the ends");
    assert!(beyond.iter().all(|&to_break| to_break < 0.0), "{beyond:?}");
    assert!(
        coords.iter().all(|ribbon| ribbon[3] == 0.0),
        "lanes were never asked for"
    );
}

/// Разрыв посреди ленты: «до разрыва» — V с дном `-reach` в его центре, на
/// центре стоит вершина, а торцы, которых в списке нет, продолжают линию —
/// координата на полудисках растёт дальше по той же прямой.
#[test]
fn breaks_carve_a_gap_into_the_ribbon_coords() {
    let mut builder = MeshBuilder::with_surface_coords();
    let breaks = [Break {
        at: Vec2::new(30.0, 0.0),
        reach: 5.0,
    }];
    builder.push_ribbon_shaped(
        &[Vec2::ZERO, Vec2::new(60.0, 0.0)],
        4.0,
        LinearRgba::WHITE,
        open_ribbon(
            RibbonJoin::Round,
            [RibbonCap::Round; 2],
            RibbonBreaks::At(&breaks),
        ),
    );
    let coords = builder.ribbon_coords_for_test().unwrap();
    for (position, ribbon) in builder.positions.iter().zip(coords) {
        let expected = (position[0] - 30.0).abs() - 5.0;
        assert!(
            (ribbon[1] - expected).abs() < 1e-3,
            "to_break at x={}: {} vs {expected}",
            position[0],
            ribbon[1]
        );
    }
    let at_center = builder
        .positions
        .iter()
        .filter(|position| (position[0] - 30.0).abs() < 1e-4)
        .count();
    assert_eq!(
        at_center, 4,
        "the kink at the break centre needs a vertex pair"
    );
}

/// Торец в списке разрывов — тупик или перекрёсток: за ним «до разрыва»
/// уходит в минус, как у ленты без списка. Торца в списке нет — way
/// продолжается следующим: координата за торцом растёт, и разметка идёт
/// сквозь стык.
#[test]
fn a_listed_end_stops_the_marking_and_an_unlisted_one_carries_it_on() {
    let path = [Vec2::ZERO, Vec2::new(10.0, 0.0)];
    let beyond_end = |breaks: &[Break]| -> Vec<f32> {
        let mut builder = MeshBuilder::with_surface_coords();
        builder.push_ribbon_shaped(
            &path,
            2.0,
            LinearRgba::WHITE,
            open_ribbon(
                RibbonJoin::Round,
                [RibbonCap::Butt, RibbonCap::Round],
                RibbonBreaks::At(breaks),
            ),
        );
        let coords = builder.ribbon_coords_for_test().unwrap();
        builder
            .positions
            .iter()
            .zip(coords)
            .filter(|(position, _)| position[0] > 10.0 + 1e-4)
            .map(|(_, ribbon)| ribbon[1])
            .collect()
    };
    let dead_end = beyond_end(&[Break {
        at: Vec2::new(10.0, 0.0),
        reach: 0.0,
    }]);
    assert!(!dead_end.is_empty(), "no cap vertices past the end");
    assert!(
        dead_end.iter().all(|&to_break| to_break < 0.0),
        "{dead_end:?}"
    );

    let junction = beyond_end(&[Break {
        at: Vec2::new(10.0, 0.0),
        reach: 3.0,
    }]);
    assert!(
        junction.iter().all(|&to_break| to_break < -3.0),
        "{junction:?}"
    );

    let continuation = beyond_end(&[Break {
        at: Vec2::ZERO,
        reach: 0.0,
    }]);
    assert!(
        continuation.iter().all(|&to_break| to_break > 10.0),
        "{continuation:?}"
    );
}

/// Два разрыва внахлёст — один: дно V ниже любого из двух.
#[test]
fn overlapping_gaps_merge_into_one() {
    let breaks = [
        Break {
            at: Vec2::new(20.0, 0.0),
            reach: 5.0,
        },
        Break {
            at: Vec2::new(26.0, 0.0),
            reach: 5.0,
        },
    ];
    let mut builder = MeshBuilder::with_surface_coords();
    builder.push_ribbon_shaped(
        &[Vec2::ZERO, Vec2::new(60.0, 0.0)],
        4.0,
        LinearRgba::WHITE,
        open_ribbon(
            RibbonJoin::Miter,
            [RibbonCap::Butt; 2],
            RibbonBreaks::At(&breaks),
        ),
    );
    let deepest = builder
        .ribbon_coords_for_test()
        .unwrap()
        .iter()
        .map(|ribbon| ribbon[1])
        .fold(f32::INFINITY, f32::min);
    assert!(
        (deepest + 8.0).abs() < 1e-3,
        "the union [15, 31] is 16 m long, so the bottom is -8: {deepest}"
    );
}

/// Без единого разрыва координата всё равно растёт вдоль ленты — по ней идут
/// штрихи — и нигде не гаснет.
#[test]
fn a_ribbon_without_breaks_keeps_the_marking_coordinate_growing() {
    let mut builder = MeshBuilder::with_surface_coords();
    builder.push_ribbon_shaped(
        &[Vec2::ZERO, Vec2::new(10.0, 0.0)],
        2.0,
        LinearRgba::WHITE,
        open_ribbon(
            RibbonJoin::Miter,
            [RibbonCap::Butt; 2],
            RibbonBreaks::At(&[]),
        ),
    );
    let coords = builder.ribbon_coords_for_test().unwrap();
    for (position, ribbon) in builder.positions.iter().zip(coords) {
        assert!((ribbon[1] - (position[0] + FAR_FROM_BREAKS)).abs() < 1e-3);
    }
}

#[test]
fn a_template_keeps_its_ribbon_coords_scaled() {
    let mut template = MeshBuilder::with_surface_coords();
    template.push_ribbon(
        &[Vec2::ZERO, Vec2::new(10.0, 0.0)],
        false,
        2.0,
        LinearRgba::WHITE,
        RibbonJoin::Miter,
        RibbonCap::Butt,
    );
    let mut builder = MeshBuilder::with_surface_coords();
    builder.push_template(&template, Vec2::new(100.0, 100.0), 3.0);
    let source = template.ribbon_coords_for_test().unwrap();
    let copied = builder.ribbon_coords_for_test().unwrap();
    assert_eq!(copied.len(), source.len());
    for (from, to) in source.iter().zip(copied) {
        assert_eq!(to[0], from[0] * 3.0);
        assert_eq!(to[1], from[1] * 3.0);
        assert_eq!(to[2], from[2] * 3.0);
    }
    // шаблон без координат под сборщик с ними — нули, а не паника
    let mut plain = MeshBuilder::default();
    plain.push_rect(Vec2::ZERO, Vec2::ONE, LinearRgba::WHITE);
    builder.push_template(&plain, Vec2::ZERO, 1.0);
    assert_eq!(
        builder.ribbon_coords_for_test().unwrap().len(),
        builder.vertex_count()
    );
}

/// Клин и тело улицы, разрезанные в сантиметрах за вершиной, сходятся торцами
/// вершина в вершину. Точки — с Лейпцигер-штрассе в Берлине: хвост клина в
/// 0.34 м от вершины и первое звено тела короче четверти ширины сливались
/// каждый по-своему, клин кончался на вершине, а тело начиналось под другим
/// углом — щель от нуля у одной кромки до полуметра у другой, светлым клином
/// тротуара поперёк четырёх полос.
#[test]
fn a_taper_meets_the_body_cut_just_past_a_vertex() {
    let after = Vec2::new(-3.365, -1.664);
    // разрез — на звене за вершиной, как его кладёт `tapers::split`
    let cut = after.normalize() * 0.34;
    let head = [Vec2::new(23.0, 10.5), Vec2::new(6.7, 3.5), Vec2::ZERO, cut];
    let body = [
        cut,
        after,
        Vec2::new(-6.051, -2.829),
        Vec2::new(-11.7, -4.7),
    ];
    let width = 14.2;
    let mut taper = MeshBuilder::default();
    taper.push_taper(&head, [10.9, width], [50.0, 50.0], LinearRgba::WHITE);
    let mut street = MeshBuilder::default();
    street.push_ribbon_shaped(
        &body,
        width,
        LinearRgba::WHITE,
        open_ribbon(
            RibbonJoin::Round,
            [RibbonCap::Butt, RibbonCap::Round],
            RibbonBreaks::Ends,
        ),
    );
    let taper_end = &taper.positions_for_test()[taper.vertex_count() - 2..];
    let street_start = &street.positions_for_test()[..2];
    for corner in taper_end {
        assert!(
            street_start
                .iter()
                .any(|start| Vec2::from_slice(start).distance(Vec2::from_slice(corner)) < 1e-3),
            "угол клина {corner:?} не лёг на торец тела {street_start:?}"
        );
    }
}

/// Клин расходится от ширины узкого соседа до своей, линейно по длине, и
/// несёт «до разрыва», продолжающее срезанную ленту.
#[test]
fn a_taper_runs_from_one_width_to_the_other() {
    let mut builder = MeshBuilder::with_surface_coords();
    let path = [Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(10.0, 0.0)];
    builder.push_taper(&path, [2.0, 4.0], [50.0, 40.0], LinearRgba::WHITE);
    let half_at = |x: f32| {
        builder
            .positions_for_test()
            .iter()
            .filter(|position| (position[0] - x).abs() < 1e-4)
            .map(|position| position[1].abs())
            .fold(0.0_f32, f32::max)
    };
    assert!((half_at(0.0) - 1.0).abs() < 1e-4);
    assert!((half_at(5.0) - 1.5).abs() < 1e-4);
    assert!((half_at(10.0) - 2.0).abs() < 1e-4);
    let coords = builder.ribbon_coords_for_test().unwrap();
    assert!((coords[0][1] - 50.0).abs() < 1e-4);
    assert!((coords[coords.len() - 1][1] - 40.0).abs() < 1e-4);
}

// ── Куски карты (`into_chunks`) ──

/// Треугольники кусков, собранные в один список парой «центроид — цвет
/// первой вершины» — как сравниваются между разрезами.
fn triangles_of(builder: &MeshBuilder) -> Vec<(Vec2, LinearRgba)> {
    builder
        .colored_triangles_for_test()
        .map(|(points, color)| ((points[0] + points[1] + points[2]) / 3.0, color))
        .collect()
}

/// Куски совпадают с исходной геометрией: ни один треугольник не потерян,
/// не продублирован и не поменялся цветом с другим.
#[test]
fn chunks_conserve_every_triangle() {
    let mut builder = MeshBuilder::default();
    builder.push_polygon(
        &[
            Vec2::new(110.0, 110.0),
            Vec2::new(1190.0, 110.0),
            Vec2::new(110.0, 1190.0),
        ],
        &[],
        LinearRgba::WHITE,
    );
    builder.push_polygon(
        &[
            Vec2::new(2100.0, 100.0),
            Vec2::new(2300.0, 100.0),
            Vec2::new(2300.0, 300.0),
            Vec2::new(2100.0, 300.0),
        ],
        &[],
        LinearRgba::WHITE,
    );
    let mut source = triangles_of(&builder);
    let chunks = builder.into_chunks(1000.0);
    let mut chunked: Vec<_> = chunks.iter().flat_map(triangles_of).collect();
    // куски в порядке клеток (y, x) — обе стороны сортируются по центроиду,
    // сравнение не привязано к порядку
    let by_cell = |(a, _): &(Vec2, LinearRgba), (b, _): &(Vec2, LinearRgba)| {
        a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
    };
    source.sort_by(by_cell);
    chunked.sort_by(by_cell);
    assert_eq!(chunked.len(), source.len());
    for (chunked, source) in chunked.iter().zip(&source) {
        assert!(
            chunked.0.distance(source.0) < 1e-3 && chunked.1 == source.1,
            "{chunked:?} != {source:?}"
        );
    }
}

/// Треугольник через границу клетки целиком уходит в клетку своего
/// центроида — ни один его уголок не разъезжается по соседям (иначе слой
/// в игре терял бы свой порядок отрисовки на границе).
#[test]
fn a_triangle_crossing_the_border_goes_whole_into_one_chunk() {
    let mut builder = MeshBuilder::default();
    // центроид слева от границы x = 1000, вершина за ней
    builder.push_triangle(
        [
            Vec2::new(900.0, 100.0),
            Vec2::new(1150.0, 100.0),
            Vec2::new(900.0, 300.0),
        ],
        LinearRgba::WHITE,
    );
    let chunks = builder.into_chunks(1000.0);
    assert_eq!(chunks.len(), 1, "центроид слева — весь треугольник слева");
    assert!(
        chunks[0].covers_for_test(Vec2::new(1050.0, 120.0)),
        "вершина за границей осталась в меше"
    );
}

/// Куски в порядке клеток (y, x) — как у слитых крон (`trees::sorted_chunks`):
/// z кусков в игре ставит каждый следующий чуть выше, и порядок обязан быть
/// один и тот же при любом хэшере.
#[test]
fn chunks_come_in_cell_order() {
    let mut builder = MeshBuilder::default();
    for at in [
        Vec2::new(2500.0, 2500.0),
        Vec2::new(500.0, 1500.0),
        Vec2::new(1500.0, 500.0),
        Vec2::new(500.0, 500.0),
    ] {
        builder.push_rect(at, at + Vec2::splat(10.0), LinearRgba::WHITE);
    }
    let chunks = builder.into_chunks(1000.0);
    let starts: Vec<Vec2> = chunks
        .iter()
        .map(|chunk| {
            let point = chunk.positions_for_test()[0];
            Vec2::new(point[0], point[1])
        })
        .collect();
    let expected = [
        Vec2::new(500.0, 500.0),
        Vec2::new(1500.0, 500.0),
        Vec2::new(500.0, 1500.0),
        Vec2::new(2500.0, 2500.0),
    ];
    assert_eq!(starts, expected, "квады по клеткам (y, x)");
}

/// Атрибуты едут с вершиной: координаты ленты (со своей раскладкой полос),
/// собранные до разреза, у вершин склеенных кусков те же.
#[test]
fn chunk_vertices_carry_their_attributes() {
    let mut builder = MeshBuilder::with_surface_coords();
    builder.set_lanes(Some(LaneFrame {
        origin: 0.0,
        low: -2.0,
        high: 2.0,
    }));
    builder.push_ribbon(
        &[Vec2::new(100.0, 100.0), Vec2::new(800.0, 100.0)],
        false,
        4.0,
        LinearRgba::WHITE,
        RibbonJoin::Miter,
        RibbonCap::Butt,
    );
    let source = builder.ribbon_coords_for_test().unwrap().to_vec();
    assert!(
        !source.is_empty() && source[0] != [0.0; 4],
        "раскладка легла в атрибут"
    );
    let merged = MeshBuilder::merge(builder.into_chunks(1000.0));
    assert_eq!(merged.ribbon_coords_for_test().unwrap(), source);
}

/// Пустой сборщик не даёт кусков, а сборка в одной клетке — один кусок.
#[test]
fn empty_builder_makes_no_chunks_and_small_one_makes_one() {
    let chunks = MeshBuilder::default().into_chunks(1000.0);
    assert!(chunks.is_empty());

    let mut builder = MeshBuilder::default();
    builder.push_rect(Vec2::ZERO, Vec2::splat(10.0), LinearRgba::WHITE);
    let chunks = builder.into_chunks(1000.0);
    assert_eq!(chunks.len(), 1);
}

/// Дописывание — то же, что сборка подряд: вершины, индексы и рамки
/// кровли при переносе на другой сборщик не меняются. Так части
/// домов из потоков ([`super::append`]) складываются в клетку.
#[test]
fn append_matches_building_in_one_go() {
    let mut single = MeshBuilder::with_roof_coords();
    single.push_rect(Vec2::ZERO, Vec2::splat(10.0), LinearRgba::WHITE);
    single.push_rect(Vec2::splat(20.0), Vec2::splat(30.0), LinearRgba::BLACK);

    let mut part = MeshBuilder::with_roof_coords();
    part.push_rect(Vec2::ZERO, Vec2::splat(10.0), LinearRgba::WHITE);
    let mut rest = MeshBuilder::with_roof_coords();
    rest.push_rect(Vec2::splat(20.0), Vec2::splat(30.0), LinearRgba::BLACK);
    let mut merged = MeshBuilder::with_roof_coords();
    merged.append(&part);
    merged.append(&rest);

    assert_eq!(merged.positions, single.positions);
    assert_eq!(merged.colors, single.colors);
    assert_eq!(merged.indices, single.indices);
    assert_eq!(merged.roof_coords_for_test(), single.roof_coords_for_test());
    assert_eq!(merged.vertex_count(), single.vertex_count());
}

/// У непустого получателя без рамок кровли дописать кусок с рамками нельзя:
/// индексы поехали бы мимо атрибута кровли.
#[test]
#[should_panic(expected = "append")]
fn appending_attributed_part_into_plain_builder_panics() {
    let mut plain = MeshBuilder::default();
    plain.push_rect(Vec2::ZERO, Vec2::splat(10.0), LinearRgba::WHITE);
    let mut roofed = MeshBuilder::with_roof_coords();
    roofed.push_rect(Vec2::ZERO, Vec2::splat(10.0), LinearRgba::WHITE);
    plain.append(&roofed);
}

/// Звено оси в бесконечность — битая геометрия: клин кончается на его начале, а
/// не кладёт вершины с NaN (доля пути на таком звене — `inf / inf`).
#[test]
fn an_endless_link_ends_the_taper_at_its_start() {
    let path = [
        Vec2::ZERO,
        Vec2::new(10.0, 0.0),
        Vec2::new(f32::INFINITY, 0.0),
        Vec2::new(40.0, 0.0),
    ];
    let mut builder = MeshBuilder::default();
    builder.push_taper(&path, [4.0, 2.0], [0.0, 10.0], LinearRgba::WHITE);
    // два сечения — звено до бесконечного
    assert_eq!(builder.positions.len(), 4);
    assert!(
        builder
            .positions
            .iter()
            .flatten()
            .all(|value| value.is_finite())
    );
}

/// Кольцо с не-конечной вершиной — битая геометрия: кайма не кладётся, как не
/// кладётся заливка того же полигона (`push_polygon`).
#[test]
fn an_inset_band_with_a_non_finite_vertex_is_not_laid() {
    let ring = [
        Vec2::ZERO,
        Vec2::new(f32::INFINITY, 0.0),
        Vec2::new(f32::INFINITY, 4.0),
        Vec2::new(0.0, 4.0),
    ];
    let mut builder = MeshBuilder::default();
    let laid = builder.push_inset_band(&ring, 1.0, false, LinearRgba::WHITE, LinearRgba::BLACK);
    assert!(laid.is_none());
    assert!(builder.is_empty());
}

/// Звено в два с половиной потолка шагов — битая геометрия: штрихов на нём не
/// больше потолка, а не сколько влезет (до №195 — миллион триста тысяч).
#[test]
fn an_endless_link_gets_a_bounded_number_of_dashes() {
    let mut builder = MeshBuilder::default();
    builder.push_dashes(
        &[
            Vec2::ZERO,
            Vec2::new(2.5 * crate::along::MAX_SAMPLE_STEPS as f32, 0.0),
        ],
        2.0,
        1.0,
        1.0,
        LinearRgba::WHITE,
        RibbonJoin::Miter,
    );
    // итерации чередуют штрих и пропуск, вершин на штрих — четыре
    assert!(
        builder.positions.len()
            <= VERTS_PER_STRAIGHT_DASH * (crate::along::MAX_SAMPLE_STEPS / 2 + 1),
        "{}",
        builder.positions.len()
    );
}

/// То же для шпал: звено в два с половиной потолка шагов даёт не больше
/// потолка шпал (до №195 — миллион триста тысяч).
#[test]
fn an_endless_link_gets_a_bounded_number_of_ticks() {
    let mut builder = MeshBuilder::default();
    builder.push_ticks(
        &[
            Vec2::ZERO,
            Vec2::new(2.5 * crate::along::MAX_SAMPLE_STEPS as f32, 0.0),
        ],
        4.0,
        0.7,
        2.0,
        LinearRgba::WHITE,
    );
    assert!(
        builder.positions.len() <= 4 * crate::along::MAX_SAMPLE_STEPS,
        "{}",
        builder.positions.len()
    );
}

/// Вершина за 10^30 метров — число, но огромное: ключ её клетки насыщается
/// (`as i32`), не переполняется и не паникует — треугольник уходит целиком в один
/// угловой кусок, обычная геометрия остаётся по своим клеткам.
#[test]
fn a_triangle_with_a_far_out_vertex_lands_in_one_chunk_without_a_panic() {
    let mut builder = MeshBuilder::default();
    builder.push_polygon(
        &[
            Vec2::new(110.0, 110.0),
            Vec2::new(190.0, 110.0),
            Vec2::new(110.0, 190.0),
        ],
        &[],
        LinearRgba::WHITE,
    );
    builder.push_triangle(
        [
            Vec2::new(1.0e30, 1.0e30),
            Vec2::new(100.0, 0.0),
            Vec2::new(0.0, 100.0),
        ],
        LinearRgba::WHITE,
    );
    let triangles = triangles_of(&builder).len();
    let chunks = builder.into_chunks(1000.0);
    assert_eq!(chunks.len(), 2, "обычный кусок и угловой");
    assert_eq!(
        chunks[1].indices.len(),
        3,
        "дальний треугольник — целиком в угловом"
    );
    let kept: usize = chunks.iter().map(|chunk| triangles_of(chunk).len()).sum();
    assert_eq!(kept, triangles);
}
