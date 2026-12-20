use super::*;
use qwe_osm::fixture::street;
use qwe_osm::geometry::distance_to_path;
use qwe_osm::shapes::is_ring;

/// Оси при допуске `tolerance`, м: 3 — дефолт ручки, 0 — ось по OSM.
fn axes(roads: &[RoadLine], tolerance: f32) -> Vec<Vec<Vec2>> {
    let network = RoadNetwork::new(roads);
    let mut nodes = RoadNodes::new(roads);
    let shape = RoadShape {
        curve_tolerance: tolerance,
        ..default()
    };
    street_axes(roads, &[], &network, &mut nodes, &shape)
        .paths
        .into_iter()
        .map(Cow::into_owned)
        .collect()
}

/// Излом между последним звеном `a` и первым звеном `b`, рад.
fn kink(a: &[Vec2], b: &[Vec2]) -> f32 {
    let incoming = (a[a.len() - 1] - a[a.len() - 2]).normalize();
    let outgoing = (b[1] - b[0]).normalize();
    incoming.angle_to(outgoing).abs()
}

/// Излом между соседними хордами выборки дуги: ось без угла — это ось, чьи
/// изломы не круче шага выборки, в том числе на разрезе между ways.
const SAMPLE_TURN: f32 = 7.0 * PI / 180.0;

/// Наибольший излом между соседними звеньями, рад.
fn sharpest(path: &[Vec2]) -> f32 {
    path.windows(3)
        .filter_map(|w| {
            let a = (w[1] - w[0]).try_normalize()?;
            let b = (w[2] - w[1]).try_normalize()?;
            Some(a.angle_to(b).abs())
        })
        .fold(0.0, f32::max)
}

#[test]
fn a_seam_between_ways_is_one_curve() {
    // два way одной улицы сходятся под 30°: раньше узел шва был закреплён и
    // лента ломалась в нём углом
    let seam = Vec2::new(100.0, 0.0);
    let turn = Vec2::from_angle(30f32.to_radians()) * 100.0;
    let roads = vec![
        street(vec![Vec2::ZERO, seam], 8.0),
        street(vec![seam, seam + turn], 8.0),
    ];
    let paths = axes(&roads, 3.0);
    let (a, b) = (&paths[0], &paths[1]);
    assert_eq!(a[a.len() - 1], b[0], "the pieces meet");
    assert!(kink(a, b) < SAMPLE_TURN, "{}", kink(a, b).to_degrees());
    assert!(sharpest(a).max(sharpest(b)) < SAMPLE_TURN);
    // и не уходит от OSM дальше допуска дуги: два метра из трёх
    for &point in a.iter().chain(b) {
        let off = distance_to_path(point, &roads[0].points)
            .min(distance_to_path(point, &roads[1].points));
        assert!(off <= 2.0 + 0.01, "{point} is {off} m off");
    }
}

#[test]
fn a_reversed_way_keeps_its_own_order() {
    let seam = Vec2::new(100.0, 0.0);
    let far = Vec2::new(180.0, 40.0);
    let roads = vec![
        street(vec![Vec2::ZERO, seam], 8.0),
        street(vec![far, seam], 8.0),
    ];
    let paths = axes(&roads, 3.0);
    assert_eq!(paths[1][0], far);
    assert_eq!(paths[0][0], Vec2::ZERO);
    assert_eq!(paths[0][paths[0].len() - 1], paths[1][paths[1].len() - 1]);
}

#[test]
fn a_junction_node_stays_and_the_through_pair_passes_it_smoothly() {
    // на изломе сквозной улицы кончается поперечная: узел остаётся на
    // месте, но улица проходит его без угла
    let node = Vec2::new(100.0, 0.0);
    let turn = Vec2::from_angle(20f32.to_radians()) * 100.0;
    let roads = vec![
        street(vec![Vec2::ZERO, node], 8.0),
        street(vec![node, node + turn], 8.0),
        street(vec![node, Vec2::new(100.0, -80.0)], 8.0),
    ];
    let paths = axes(&roads, 3.0);
    let through = if paths[0][paths[0].len() - 1] == node {
        (&paths[0], &paths[1])
    } else {
        panic!("the node moved: {:?}", paths[0]);
    };
    assert_eq!(through.1[0], node);
    // у самого узла ось прямая: скругление бордюра к боковому плечу
    // строится только по прямому краю
    let before = through.0[through.0.len() - 2];
    assert!(before.distance(node) > 5.0, "{before} is the last vertex");
    let turn = kink(through.0, through.1);
    assert!(turn < SAMPLE_TURN, "{}", turn.to_degrees());
    assert!(sharpest(through.0).max(sharpest(through.1)) < SAMPLE_TURN);
    assert_eq!(paths[2][0], node, "the side arm still starts at the node");
}

#[test]
fn a_footway_crossing_pins_nothing() {
    // тот же излом, но в узле только пешеходная дорожка: она кончается под
    // асфальтом, и улица срезает излом дугой, как любой свободный
    let node = Vec2::new(100.0, 0.0);
    let turn = Vec2::from_angle(20f32.to_radians()) * 100.0;
    let footway = RoadLine {
        class: RoadClass::Alley,
        highway: qwe_osm::Highway::Path,
        ..street(vec![node, Vec2::new(100.0, -80.0)], 3.5)
    };
    let roads = vec![street(vec![Vec2::ZERO, node, node + turn], 8.0), footway];
    let path = &axes(&roads, 3.0)[0];
    assert!(
        !path.contains(&node),
        "the crossing stayed pinned: {path:?}"
    );
    assert!(sharpest(path) < SAMPLE_TURN);
}

#[test]
fn a_corner_is_no_tighter_than_the_half_width() {
    // поворот на 90° внутри way на длинных звеньях: радиус не меньше
    // полуширины, иначе внутренний край ленты складывается
    let width = 14.2;
    let roads = vec![street(
        vec![Vec2::ZERO, Vec2::new(100.0, 0.0), Vec2::new(100.0, 100.0)],
        width,
    )];
    let path = &axes(&roads, 3.0)[0];
    for w in path.windows(3) {
        let (a, b) = (w[1] - w[0], w[2] - w[1]);
        let turn = a.angle_to(b).abs();
        if turn > 1e-4 {
            let radius = (a.length() + b.length()) / 2.0 / turn;
            assert!(radius >= width / 2.0 * 0.95, "radius {radius}");
        }
    }
}

#[test]
fn jitter_is_simplified_away() {
    let points: Vec<Vec2> = (0..=20)
        .map(|i| Vec2::new(i as f32 * 10.0, if i % 2 == 0 { 0.0 } else { 0.4 }))
        .collect();
    let roads = vec![street(points, 8.0)];
    let path = &axes(&roads, 3.0)[0];
    assert_eq!(path.as_slice(), &[Vec2::ZERO, Vec2::new(200.0, 0.0)]);
}

#[test]
fn a_closed_way_stays_a_ring() {
    let points = vec![
        Vec2::ZERO,
        Vec2::new(60.0, 0.0),
        Vec2::new(60.0, 60.0),
        Vec2::new(0.0, 60.0),
        Vec2::ZERO,
    ];
    let roads = vec![street(points, 8.0)];
    let path = &axes(&roads, 3.0)[0];
    assert!(is_ring(path), "{path:?}");
    assert!(path.len() > 8);
}

#[test]
fn bridges_and_arches_keep_the_old_centerline() {
    let seam = Vec2::new(100.0, 0.0);
    let mut roads = vec![
        street(vec![Vec2::ZERO, seam], 8.0),
        street(
            vec![seam, Vec2::new(150.0, 20.0), Vec2::new(200.0, 20.0)],
            8.0,
        ),
    ];
    roads[1].bridge = true;
    let nodes = RoadNodes::new(&roads);
    let paths = axes(&roads, 3.0);
    assert_eq!(
        paths[1],
        centerline(&roads[1], Smoothing::Light, &nodes).into_owned()
    );
    assert_eq!(
        paths[0][paths[0].len() - 1],
        seam,
        "the run ends at the bridge"
    );
}

/// Два закреплённых узла в девяти метрах друг от друга, и в каждом ось OSM
/// ломается на 7–9° в разные стороны (Тула, ул. Дмитрия Ульянова у 3381 3691,
/// подъезды с двух сторон со сдвигом; roads list R22). Прямой отрезок каждого
/// узла шёл по своей биссектрисе и брал по половине звена между ними — концы
/// двух отрезков сходились посреди звена в 0.6 м друг от друга поперёк, и ось
/// делала там ступеньку: разметка ломалась дважды, штрих гнулся крючком.
#[test]
fn two_pinned_nodes_close_together_share_their_link_as_the_straight() {
    let south = Vec2::new(3381.3, 3686.5);
    let north = Vec2::new(3381.0, 3695.3);
    let roads = vec![
        street(vec![Vec2::new(3375.2, 3622.3), south], 22.0),
        street(vec![south, north], 22.0),
        street(
            vec![north, Vec2::new(3382.0, 3704.0), Vec2::new(3385.6, 3747.3)],
            22.0,
        ),
        // подъезды: один слева у южного узла, другой справа у северного
        street(vec![south, Vec2::new(3340.0, 3688.0)], 5.0),
        street(vec![north, Vec2::new(3420.0, 3694.0)], 5.0),
    ];
    let paths = axes(&roads, 3.0);
    assert_eq!(paths[1], vec![south, north], "the link between the nodes");
    for (a, b) in [(&paths[0], &paths[1]), (&paths[1], &paths[2])] {
        assert!(
            kink(a, b) < SAMPLE_TURN,
            "{}° between {a:?} and {b:?}",
            kink(a, b).to_degrees()
        );
    }
    for path in &paths[..3] {
        assert!(
            sharpest(path) < SAMPLE_TURN,
            "{}° on {path:?}",
            sharpest(path).to_degrees()
        );
    }
    // продолжение отрезка за пару берёт лишь столько, сколько нужно узлу
    // прямого края, — раньше оно брало весь deviation/sin(bend) и на почти
    // прямой улице уводило ось от хорды на 2.5 м: дорога виляла у подъездов
    let mut osm = roads[0].points.clone();
    for road in &roads[1..3] {
        osm.extend_from_slice(&road.points[1..]);
    }
    for path in &paths[..3] {
        for &point in path.iter() {
            let off = distance_to_path(point, &osm);
            assert!(
                off < 1.5,
                "the axis ran {off:.2} m off the OSM line at {point}"
            );
        }
    }
}

#[test]
fn smoothing_off_is_the_osm_centerline() {
    let roads = vec![street(
        vec![Vec2::ZERO, Vec2::new(100.0, 0.0), Vec2::new(100.0, 100.0)],
        8.0,
    )];
    assert_eq!(axes(&roads, 0.0)[0], roads[0].points);
}

/// Шип OSM: way уходит от узла на метр с небольшим, соседний way той же улицы
/// возвращается в тот же узел — в вершине шва ось разворачивается ровно на π.
/// Дуги там нет, и ось остаётся в пределах своих точек; раньше `tan(π/2)` в
/// `f32` давал отрицательный вынос, конец оси улетал на полмиллиарда метров, а
/// загрузка Москвы СВ висла в `Pairs::new`, раскладывая это звено по сетке.
#[test]
fn a_spike_that_doubles_back_keeps_the_axis_finite() {
    let node = Vec2::new(1217.4532, 3606.2524);
    let tip = Vec2::new(1218.3842, 3607.1318);
    let roads = vec![
        street(vec![Vec2::new(1237.0828, 3622.7834), node, tip], 11.0),
        street(vec![tip, node, Vec2::new(1198.6359, 3588.4858)], 11.0),
        // поперечная улица закрепляет узел, как в данных
        street(vec![node, Vec2::new(1240.0, 3580.0)], 8.0),
    ];
    for path in axes(&roads, 3.0) {
        for point in path {
            assert!(
                point.is_finite() && point.distance(node) < 100.0,
                "the axis ran off to {point}"
            );
        }
    }
}

/// Излом чуть меньше π — не шип ровно в π (тот остаётся углом, тест выше):
/// дуга есть, и её вынос срезан половиной звена, а не произведением на `tan(bend/2)` — под π
/// это десятки миллионов, и радиус, поставленный в полуширину, умножался бы
/// на них. Пин статус-кво.
#[test]
fn a_corner_just_short_of_a_full_reversal_rounds_into_numbers() {
    let at = Vec2::new(1.3, 0.0);
    let corner = Corner {
        before: Vec2::ZERO,
        at,
        after: Vec2::new(0.0, 0.05),
        pinned: [false; 2],
        half: 5.5,
        curve: Curve::of(3.0).unwrap(),
    };
    let (_, _, bend) = corner.bend().expect("a bend just short of π is rounded");
    let mut out = Vec::new();
    corner.fillet(&mut out);
    assert!(out.iter().all(|point| point.is_finite()), "{out:?}");
    let reach = corner.reach(corner.radius(bend), bend);
    assert!(reach <= at.length() / 2.0 + 1e-6, "reach {reach}");
    for point in &out {
        assert!(point.distance(at) <= reach + 1e-3, "{point:?}");
    }

    // ровно π — касательной у дуги нет: ось остаётся в вершине
    let spike = Corner {
        after: Vec2::ZERO,
        ..corner
    };
    assert!(spike.bend().is_none());
    let mut out = Vec::new();
    assert!(!spike.fillet(&mut out));
    assert_eq!(out, vec![at]);
}

/// Закреплённый узел, который улица проходит насквозь, — отрезок по
/// биссектрисе `(incoming + outgoing).normalize()`: сумма нулевая ровно на
/// развороте, а разворот и всё круче `MAX_BEND` отсеяно диапазоном излома до
/// нормализации.
#[test]
fn a_pinned_node_that_doubles_back_gets_no_through_straight() {
    let at = Vec2::new(1.3, 0.0);
    assert!(through_bend(Vec2::ZERO, at, Vec2::ZERO, 2.0).is_none());
    assert!(through_bend(Vec2::ZERO, at, Vec2::new(0.0, 0.05), 2.0).is_none());
    let turn = Vec2::from_angle(network::MAX_BEND - 0.01);
    let bend = through_bend(Vec2::ZERO, at, at + turn, 2.0).expect("within MAX_BEND");
    assert!((bend.middle.length() - 1.0).abs() < 1e-6);
}
