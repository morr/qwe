//! Словарь `i_overlay` на всю карту: контур, фигура, обводка, закрутка кольца.
//!
//! Булевы операции над полигонами считают три модуля — разбор стоянок
//! (`crates/qwe_osm_loader/src/parse/lots.rs`), бордюр большой стоянки (`roads/lots.rs` игры) и
//! направляющие островки (`roads/gores.rs`), — и каждый принёс свой набор
//! обёрток: свои `Contour` и `Shape`, своё `ARC`, своё `oriented` слово в
//! слово, свой габарит контура. Копия примитива — тот самый дефект, против
//! которого заведены `seed.rs` (один LCG и один посев на все слои),
//! `grid.rs` (одна сетка на все индексы) и `shadow.rs::push_union`
//! (восемнадцать строк объединения свипов), и здесь то же правило для фигур.
//!
//! Заодно это разводит `roads/lots.rs` и `roads/gores.rs`: восемь из этих имён
//! жили в `lots.rs` как `pub(super)` ради одного `gores.rs`, и два модуля
//! ссылались друг на друга по кругу — хотя ни одно из имён не про стоянку.
//!
//! Словарь знает только точки: положить фигуру в меш — дело мешинга
//! (`meshing::push_shape`).

use glam::Vec2;
use i_overlay::mesh::float::stroke::offset::StrokeOffset;
use i_overlay::mesh::float::style::{LineCap, LineJoin, StrokeStyle};

use crate::along::up_to_endless;
use crate::model::{PolyArea, point_in_polygon, ring_area, signed_ring_area};

/// Скругление офсетов: длина хорды в долях радиуса (`LineJoin::Round`).
pub const ARC: f32 = 0.3;
/// Насколько концы ломаной должны сойтись, чтобы считаться одной точкой, м:
/// так узнаётся замкнутый way ([`is_ring`]) и так же решается, нужно ли
/// дотягивать нарисованную ось до её начала.
pub const RING_EPSILON: f32 = 0.01;

/// Кольцо так, как его берёт `i_overlay`.
pub type Contour = Vec<[f32; 2]>;
/// Фигура: внешнее кольцо, за ним дырки.
pub type Shape = Vec<Contour>;

/// Контур обратно в точки карты.
pub fn ring_of(contour: &Contour) -> Vec<Vec2> {
    contour.iter().copied().map(Vec2::from_array).collect()
}

/// Кольцо в закрутке, которой ждёт `i_overlay`: внешнее против часовой, дырка
/// по ней.
pub fn oriented(ring: &[Vec2], counterclockwise: bool) -> Contour {
    let mut points: Contour = ring.iter().map(Vec2::to_array).collect();
    if (signed_ring_area(ring) > 0.0) != counterclockwise {
        points.reverse();
    }
    points
}

/// Кольца площади в той же закрутке — в OSM порядок точек какой придётся.
/// Площадь с не-конечной вершиной во внешнем кольце контуров не даёт, дырка
/// с такой вершиной не входит: булева операция `i_overlay` над такой вершиной
/// паникует в любой сборке, а заливку этой площади уже пропустил earcut.
pub fn area_contours(area: &PolyArea) -> Vec<Contour> {
    if area.outer.iter().any(|point| !point.is_finite()) {
        return Vec::new();
    }
    std::iter::once(oriented(&area.outer, true))
        .chain(
            area.holes
                .iter()
                .filter(|hole| hole.iter().all(|point| point.is_finite()))
                .map(|hole| oriented(hole, false)),
        )
        .collect()
}

/// Площадь кольца контура, абсолютная.
pub fn contour_area(contour: &Contour) -> f32 {
    ring_area(&ring_of(contour))
}

/// Площадь фигуры по её внешнему кольцу; у пустой — ноль.
pub fn shape_area(shape: &Shape) -> f32 {
    shape.first().map_or(0.0, contour_area)
}

/// Габарит контура — то же, что `ring_bounds`, но по точкам `i_overlay`.
pub fn contour_bounds(contour: &Contour) -> (Vec2, Vec2) {
    contour.iter().fold(
        (Vec2::INFINITY, Vec2::NEG_INFINITY),
        |(low, high), point| {
            let point = Vec2::from_array(*point);
            (low.min(point), high.max(point))
        },
    )
}

/// Замкнута ли ломаная — кольцо развязки.
pub fn is_ring(path: &[Vec2]) -> bool {
    path.len() >= 4
        && path
            .first()
            .zip(path.last())
            .is_some_and(|(first, last)| first.distance(*last) < RING_EPSILON)
}

/// Полоса вокруг ломаной.
///
/// `ring` — обводить замкнутой, без торцов: у кольца развязки торцов нет, и
/// первая точка в нём повторяет последнюю, поэтому она и снимается. Признак
/// **аргумент, а не [`is_ring`] внутри**: у дорог кольцо обводится замкнутым, а
/// разбор стоянок гонит сюда куски полотна, склеенные через стык звеньев, — и
/// кусок, случайно сомкнувшийся в кольцо, там обводится открытым, как и всегда
/// обводился.
pub fn stroke(path: &[Vec2], width: f32, cap: LineCap<[f32; 2]>, ring: bool) -> Vec<Contour> {
    // звено в бесконечность — битая геометрия: обводка кончается на его начале,
    // иначе `i_overlay` паникует в любой сборке; срезанное кольцо — уже не кольцо
    let whole = path.len();
    let path = up_to_endless(path);
    let ring = ring && path.len() == whole;
    let points = if ring { &path[1..] } else { path };
    if path.len() != whole && points.len() < 2 {
        return Vec::new();
    }
    let contour: Contour = points.iter().map(Vec2::to_array).collect();
    let style = StrokeStyle::new(width)
        .line_join(LineJoin::Round(ARC))
        .start_cap(cap.clone())
        .end_cap(cap);
    contour.stroke(style, ring).into_iter().flatten().collect()
}

/// Лежит ли точка на фигуре: внутри внешнего кольца и ни в одной дырке.
pub fn point_in_shape(point: Vec2, shape: &Shape) -> bool {
    let mut rings = shape.iter().map(ring_of);
    rings
        .next()
        .is_some_and(|outer| point_in_polygon(point, &outer))
        && !rings.any(|hole| point_in_polygon(point, &hole))
}

#[cfg(test)]
mod tests;
