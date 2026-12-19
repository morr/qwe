use glam::Vec2;
use i_overlay::mesh::float::style::LineCap;

use super::{Contour, area_contours, stroke};

/// Звено оси в бесконечность — битая геометрия: обводка кончается на его
/// начале; до правки `i_overlay` паниковал (`Invalid offset bounds`).
#[test]
fn an_endless_link_ends_the_stroke_at_its_start() {
    let path = [
        Vec2::ZERO,
        Vec2::new(10.0, 0.0),
        Vec2::new(f32::INFINITY, 0.0),
        Vec2::new(40.0, 0.0),
    ];
    let contours: Vec<Contour> = stroke(&path, 2.0, LineCap::Butt, false);
    assert!(!contours.is_empty());
    assert!(
        contours
            .iter()
            .flatten()
            .flatten()
            .all(|value| value.is_finite())
    );
    let reach = contours
        .iter()
        .flatten()
        .map(|point| point[0])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        reach <= 10.0 + 1e-3,
        "the stroke ran past the endless link: {reach}"
    );

    // кольцо с таким звеном обводится разомкнутым — тоже конечным
    let ring = [
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(10.0, 10.0),
        Vec2::new(f32::INFINITY, 0.0),
        Vec2::new(0.0, 0.0),
    ];
    let contours = stroke(&ring, 2.0, LineCap::Round(super::ARC), true);
    assert!(
        contours
            .iter()
            .flatten()
            .flatten()
            .all(|value| value.is_finite())
    );
}

/// Площадь с не-конечной вершиной — битая геометрия: внешнее кольцо с ней
/// контуров не даёт, дырка с ней не входит.
#[test]
fn an_area_with_a_non_finite_vertex_has_no_contours() {
    let broken = crate::fixture::water_area(
        vec![
            Vec2::ZERO,
            Vec2::new(f32::INFINITY, 0.0),
            Vec2::new(0.0, 4.0),
        ],
        Vec::new(),
    );
    assert!(area_contours(&broken).is_empty());

    let hole = vec![
        Vec2::new(1.0, 1.0),
        Vec2::new(f32::NAN, 1.0),
        Vec2::new(1.0, 3.0),
    ];
    let holed = crate::fixture::water_area(
        vec![
            Vec2::ZERO,
            Vec2::new(4.0, 0.0),
            Vec2::new(4.0, 4.0),
            Vec2::new(0.0, 4.0),
        ],
        vec![hole],
    );
    assert_eq!(area_contours(&holed).len(), 1, "a broken hole is left out");
}
