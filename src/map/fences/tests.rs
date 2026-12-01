//! Слой оград в мире: что добавляет к рисунку адаптер. Правила рисунка —
//! проёмы, настилы мостов, тень решётки, дальняя ступень — проверяет крейт
//! (`crates/qwe_osm/src/layers/fences/tests.rs`); здесь — имена, место в
//! z-лестнице, материал и вход в мир по прогнозу зума.

use super::*;
use crate::camera::{MAX_ZOOM, MIN_ZOOM};
use qwe_osm::fixture;

fn fence_across(from: Vec2, to: Vec2) -> FenceLine {
    fixture::fence(vec![from, to])
}

/// Ближняя ступень — та, где ограда рисуется настоящей доской.
fn near_bucket() -> FenceZoomBucket {
    FenceZoomBucket::for_zoom(MIN_ZOOM)
}

#[test]
fn a_fence_builds_one_blended_layer() {
    let fences = [fence_across(
        Vec2::new(100.0, 100.0),
        Vec2::new(200.0, 100.0),
    )];
    let (layers, report) = mesh_fences(near_bucket(), &fences, &[]);

    assert_eq!(layers.len(), 1, "ограда — один слитый меш");
    let layer = &layers[0];
    assert_eq!(layer.name, "fences");
    assert_eq!(layer.z, Z_FENCE);
    // тень полупрозрачна, а непрозрачный материал съел бы вершинную альфу
    assert_eq!(layer.material, MaterialSpec::Blend);
    assert!(report.vertices > 0, "ограда не нарисована вовсе");
    assert_eq!(report.lines, 1);
}

#[test]
fn the_far_bucket_draws_nothing() {
    let fences = [fence_across(
        Vec2::new(100.0, 100.0),
        Vec2::new(200.0, 100.0),
    )];
    let (layers, report) = mesh_fences(FenceZoomBucket::for_zoom(MAX_ZOOM), &fences, &[]);

    // не особый случай у вызывающего, а пустой список слоёв
    assert!(layers.is_empty(), "на общем плане ограда не рисуется");
    assert_eq!(report.to_string(), "fences: hidden (1 lines)");
}

#[test]
fn an_empty_map_builds_no_geometry() {
    let (layers, report) = mesh_fences(near_bucket(), &[], &[]);

    assert_eq!(report.lines, 0);
    // слой описан, но пуст: положить его в мир — дело `swap_layers`, и пустой
    // меш он пропустит сам
    assert_eq!(layers.len(), 1);
    assert!(layers[0].builder.is_empty());
}

/// Заборы входной ступени для потока загрузки: ступень — по зуму, с которым
/// мир откроется, дальняя ступень слоёв не строит.
#[test]
fn entry_layers_take_the_bucket_of_the_entry_zoom() {
    let fences = [fence_across(
        Vec2::new(100.0, 100.0),
        Vec2::new(200.0, 100.0),
    )];

    let (step, layers, report) = entry_layers(MIN_ZOOM, &fences, &[]);
    assert_eq!(step, near_bucket().index);
    assert_eq!(layers.len(), 1);
    assert!(report.vertices > 0);

    let (step, layers, report) = entry_layers(MAX_ZOOM, &fences, &[]);
    assert_eq!(step, FenceLods::max_zooms().count() - 1);
    assert!(layers.is_empty());
    assert_eq!(report.to_string(), "fences: hidden (1 lines)");
}
