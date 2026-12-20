use glam::Vec2;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use i_overlay::i_float::adapter::FloatPointAdapter;
use i_overlay::mesh::float::outline::offset::OutlineOffset;
use i_overlay::mesh::float::style::{LineCap, LineJoin, OutlineStyle};

use super::{Contour, Shape, area_contours, contour_area, stroke};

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

/// `.overlay` строит адаптер этим конструктором (`with_iter_conservative` →
/// `with_iter_and_coordinate_bits`, 29 бит): не-числовая вершина — паника в любой
/// сборке (i_float 5.0: `is_in_safe_range` — это `|x| <= 2^60`, NaN ему не равен).
#[test]
#[should_panic(expected = "Invalid adapter bounds")]
fn an_adapter_over_a_non_finite_vertex_panics_in_any_build() {
    let points = [[0.0, 0.0], [10.0, 0.0], [f32::NAN, 4.0]];
    let _ = FloatPointAdapter::<[f32; 2], i32>::with_iter_and_coordinate_bits(
        points.iter(),
        FloatPointAdapter::<[f32; 2], i32>::CONSERVATIVE_COORDINATE_BITS,
    );
}

/// Конечная вершина за миром адаптера (2^60 м) паникует как не-число — сырого
/// `.overlay` без двери на ней не вызывать.
#[test]
#[should_panic(expected = "Invalid adapter bounds")]
fn an_overlay_over_a_vertex_past_the_adapter_world_panics() {
    let broken: Shape = vec![vec![[0.0, 0.0], [1.0e19, 0.0], [1.0e19, 10.0], [0.0, 10.0]]];
    let other: Shape = vec![vec![[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]]];
    let _ = broken.overlay(&other, OverlayRule::Intersect, FillRule::NonZero);
}

/// Конечная фигура в миллиарде метров от начала координат — внутри мира адаптера:
/// не паника, фигура лишь квантуется крупнее (`R/2^28` м на единицу).
#[test]
fn an_overlay_far_from_the_origin_does_not_panic() {
    let far = 1.0e9;
    let square = |half: f32| -> Shape {
        vec![vec![
            [far - half, far - half],
            [far + half, far - half],
            [far + half, far + half],
            [far - half, far + half],
        ]]
    };
    let subject = square(1.0e6);
    let clip = square(5.0e5);
    let shapes = subject.overlay(&clip, OverlayRule::Intersect, FillRule::NonZero);
    assert!(shapes.iter().flatten().any(|contour| contour.len() >= 3));
}

/// Фигура меньше своего офсета — не ошибка: `prepare` расширяет её рамку на офсет и
/// под расширенную подбирает адаптер, так что обводка двадцатисантиметрового
/// треугольника на пять метров наружу — числа, а не паника `Invalid offset bounds`.
#[test]
fn a_figure_smaller_than_its_outline_offset_is_outlined() {
    let tiny: Shape = vec![vec![[0.0, 0.0], [0.2, 0.0], [0.0, 0.2]]];
    let grown: Vec<Shape> = tiny.outline(&OutlineStyle::new(5.0).line_join(LineJoin::Bevel));
    let outer = grown
        .first()
        .and_then(|shape| shape.first())
        .expect("обводка есть");
    assert!(outer.len() >= 3, "{outer:?}");
    assert!(contour_area(outer) > contour_area(&tiny[0]));
}

/// Ширина обводки — не число. Словарь режет ось и не смотрит на ширину, и
/// `i_overlay` на ней не одна дверь, а две разные: `NaN` — пустой контур
/// (сравнения на не-числе ложны, ни одна точка смещения не выживает — слой
/// тихо пропадает), бесконечная — паника в любой сборке: `prepare`
/// раздвигает рамку адаптера на полуширину, и `add_offset` отказывает
/// (`offset.rs` `expect`). Двери на ширину здесь нет и по коду не нужно: она
/// конечна у каждого источника (тег — `parse_measure` и диапазон, сечение —
/// не больше восьми полос, ручка — `RoadShape`, `inf` насыщается краем
/// шкалы). Стражи границы: покраснеют, если смена `i_overlay` их сменит.
#[test]
fn a_stroke_with_a_width_that_is_not_a_number_draws_nothing() {
    let path = [Vec2::ZERO, Vec2::new(10.0, 0.0)];
    assert!(stroke(&path, f32::NAN, LineCap::Butt, false).is_empty());
}

#[test]
#[should_panic(expected = "Invalid offset bounds")]
fn a_stroke_with_an_infinite_width_panics_in_any_build() {
    let path = [Vec2::ZERO, Vec2::new(10.0, 0.0)];
    let _ = stroke(&path, f32::INFINITY, LineCap::Butt, false);
}
