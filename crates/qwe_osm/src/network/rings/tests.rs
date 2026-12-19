use std::borrow::Cow;
use std::f32::consts::TAU;

use glam::Vec2;

use super::super::RoadNodes;
use super::{Rings, figure, fit_rings};
use crate::RoadLine;
use crate::fixture::street;

const CENTER: Vec2 = Vec2::new(200.0, 100.0);
const RADIUS: f32 = 30.0;

/// Точка на окружности кольца под углом `turn` оборотов.
fn on_circle(turn: f32, radius: f32) -> Vec2 {
    CENTER + Vec2::from_angle(turn * TAU) * radius
}

/// Кольцо против часовой стрелки — гранями по `sides` вершинам, одним
/// замкнутым way.
fn faceted_ring(sides: usize) -> RoadLine {
    let mut points: Vec<Vec2> = (0..sides)
        .map(|side| on_circle(side as f32 / sides as f32, RADIUS))
        .collect();
    points.push(points[0]);
    RoadLine {
        oneway: true,
        ..street(points, 8.0)
    }
}

/// Фигура колец `roads` и оси после неё: дуги колец заменены их дугами,
/// прочие дороги — как были. Гнутия подходов здесь нет: это отрисовка.
fn fitted(roads: &[RoadLine]) -> (Vec<Vec<Vec2>>, Rings) {
    let nodes = RoadNodes::new(roads);
    let mut paths: Vec<Cow<[Vec2]>> = roads
        .iter()
        .map(|road| Cow::Borrowed(road.points.as_slice()))
        .collect();
    let rings = fit_rings(roads, &nodes, &mut paths).rings;
    (
        paths.into_iter().map(|path| path.into_owned()).collect(),
        rings,
    )
}

#[test]
fn a_faceted_ring_is_drawn_round() {
    let (paths, rings) = fitted(&[faceted_ring(8)]);
    assert_eq!(rings.list.len(), 1);
    let ring = &rings.list[0];
    assert!(ring.ccw);
    // восьмиугольник вписан в окружность: радиус фигуры — между радиусом
    // вписанной и описанной
    let inscribed = RADIUS * (TAU / 16.0).cos();
    assert!(
        (inscribed..=RADIUS).contains(&ring.mean_radius()),
        "{}",
        ring.mean_radius()
    );
    let path = &paths[0];
    assert!(
        path.len() > 40,
        "гладко, а не восемь граней: {}",
        path.len()
    );
    assert_eq!(path[0], path[path.len() - 1], "замкнутым");
    for point in path {
        let off = (point.distance(ring.center) - ring.mean_radius()).abs();
        assert!(off < 0.6, "точка ушла с окружности на {off}: {point:?}");
    }
}

#[test]
fn shared_nodes_stay_on_the_ring() {
    let mut ring = faceted_ring(8);
    // подход в вершину кольца, отставленную на полтора метра наружу
    let node = on_circle(0.25, RADIUS + 1.5);
    ring.points[2] = node;
    let approach = RoadLine {
        oneway: true,
        ..street(vec![CENTER + Vec2::new(0.0, 90.0), node], 7.0)
    };
    let (paths, _) = fitted(&[ring, approach]);
    assert!(paths[0].contains(&node), "общий узел — вершина оси кольца");
}

#[test]
fn arcs_are_chained_into_one_ring() {
    let arc = |from: f32, to: f32| {
        let points = (0..=4)
            .map(|step| on_circle(from + (to - from) * step as f32 / 4.0, RADIUS))
            .collect();
        RoadLine {
            oneway: true,
            roundabout: true,
            ..street(points, 8.0)
        }
    };
    let roads = [arc(0.0, 0.4), arc(0.7, 1.0), arc(0.4, 0.7)];
    let (paths, rings) = fitted(&roads);
    assert_eq!(rings.list.len(), 1);
    assert_eq!(rings.list[0].roads, vec![0, 2, 1], "по ходу движения");
    for (path, road) in paths.iter().zip(&roads) {
        assert_eq!(path[0], road.points[0]);
        assert_eq!(path.last(), road.points.last());
    }
}

/// Вторая нога Y-подхода — хвост чужих улиц (Рязань, витрина 05, север):
/// улица идёт через развилку дальше, а в другой узел кольца её доводит конец
/// поперечной. Короткая дорога из развилки — всё равно нога, въезд по
/// касательной; без хвоста — двусторонний подход, как был.
#[test]
fn a_y_approach_whose_other_leg_is_a_tail_of_two_streets() {
    let ring = faceted_ring(12);
    let (upstream, downstream) = (ring.points[2], ring.points[4]);
    let fork = CENTER + Vec2::new(0.0, 70.0);
    let joint = CENTER + Vec2::new(12.0, 45.0);
    let two_way = |points: Vec<Vec2>| RoadLine {
        oneway: false,
        ..street(points, 7.6)
    };
    let leg = two_way(vec![downstream, fork]);
    let through = two_way(vec![CENTER + Vec2::new(-80.0, 90.0), fork, joint]);
    let across = two_way(vec![CENTER + Vec2::new(12.0, 120.0), joint, upstream]);
    let (_, rings) = fitted(&[ring.clone(), leg.clone(), through.clone(), across]);
    assert_eq!(
        rings.leg_flow(1),
        Some(false),
        "въезд — к кольцу, против точек"
    );
    assert_eq!(rings.leg_flow(2), None, "хвост рисуется как есть");
    assert_eq!(rings.leg_flow(3), None);
    let (_, lone) = fitted(&[ring.clone(), leg.clone(), through]);
    assert_eq!(lone.leg_flow(1), None, "без хвоста — не нога");
    // односторонний соседний подход из той же развилки — не хвост: улица
    // хвоста идёт через развилку дальше (Рязань 04)
    let beside = RoadLine {
        oneway: true,
        ..street(vec![fork, upstream], 7.6)
    };
    let (_, apart) = fitted(&[ring, leg, beside]);
    assert_eq!(apart.leg_flow(1), None, "соседний подход — не хвост");
}

/// Одна двусторонняя дорога в узел кольца — не нога, даже если рядом
/// другая кончается в том же узле кольца.
#[test]
fn two_ways_into_one_ring_node_are_no_y_approach() {
    let ring = faceted_ring(12);
    let node = ring.points[3];
    let apex = CENTER + Vec2::new(0.0, 70.0);
    let leg = |points: Vec<Vec2>| RoadLine {
        oneway: false,
        ..street(points, 7.6)
    };
    let (_, rings) = fitted(&[ring, leg(vec![apex, node]), leg(vec![apex, node])]);
    assert_eq!(rings.leg_flow(1), None);
    assert_eq!(rings.leg_flow(2), None);
}

#[test]
fn a_long_loop_is_not_a_ring() {
    let mut points = vec![
        CENTER,
        CENTER + Vec2::new(120.0, 0.0),
        CENTER + Vec2::new(120.0, 20.0),
        CENTER + Vec2::new(0.0, 20.0),
    ];
    points.push(points[0]);
    let loop_road = RoadLine {
        oneway: true,
        ..street(points.clone(), 6.0)
    };
    let (paths, rings) = fitted(&[loop_road]);
    assert!(rings.list.is_empty(), "прямоугольник — не кольцо");
    assert_eq!(paths[0], points);
}

/// Звено петли с бесконечной координатой не заказывает выборку на usize::MAX
/// точек (до №188 `extend` падал `capacity overflow`) и не даёт кольца: центр и
/// полуоси такой петли — NaN, сравнение с NaN ложно, и проверки фигуры их
/// пропускали; остров над таким `ring.path` обводился в `i_overlay` с
/// не-конечной вершиной — паника в любой сборке.
#[test]
fn an_endless_link_makes_the_loop_no_ring() {
    let mut points = faceted_ring(8).points;
    points[2].x = f32::INFINITY;
    let line = RoadLine {
        oneway: true,
        ..street(points, 8.0)
    };
    assert!(figure(&[line], &[0]).is_none());
}

/// Петля в десять миллиардов метров — битая геометрия: моменты фигуры
/// переполняются (четвёртая степень координаты), оси выходят NaN, а
/// сравнения с NaN ложны. Кольцом такая петля не становится — сегодня её
/// отбрасывает проверка разброса (`NaN.max(1e-4)`), и пин это держит.
#[test]
fn a_loop_whose_moments_overflow_is_no_ring() {
    let far = 1.0e10;
    let mut points: Vec<Vec2> = (0..4)
        .map(|side| CENTER + Vec2::from_angle(side as f32 / 4.0 * TAU) * far)
        .collect();
    points.push(points[0]);
    let line = RoadLine {
        oneway: true,
        ..street(points, 8.0)
    };
    assert!(figure(&[line], &[0]).is_none());
}
