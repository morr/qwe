//! **Оверлей контуров OSM** — снимок геометрии карты, какой её прочёл
//! элементный цикл разбора (`contours::OsmContours`), нарисованный поверх
//! обработанной карты.
//!
//! Два читателя одного слоя: строка `OSM contours` вкладки Debug игры
//! (`ui/debug`) и строка `Contours` панели витрины `roads` (`ROADS_CONTOURS=1`
//! для автоснимка) — главный потребитель, где «данные против разбора»
//! сравниваются на одном перекрёстке.
//!
//! Снимок — данные разбора, а этот слой — рисунок игры: он знает меш, цвета
//! и высоту из `map/z.rs`, поэтому лежит рядом со снимком, но не в нём.

use bevy::prelude::*;

use crate::map::surface::{LayerMesh, MaterialSpec};
use crate::map::z::Z_OSM_CONTOURS_OVERLAY;
use qwe_osm::contours::OsmContours;
use qwe_osm::meshing::MeshBuilder;
use qwe_osm::meshing::{RibbonCap, RibbonJoin};

/// Толщина оси улицы, м — тоньше самой узкой ленты разметки не нужно: линия
/// должна лечь по кромке и не закрыть её.
const STREET_LINE: f32 = 0.35;
/// Толщина оси дорожки и прочих линий (рельсы, водотоки, ограды), м.
const PATH_LINE: f32 = 0.25;
/// Толщина контура полигона, м.
const AREA_LINE: f32 = 0.25;
/// Сторона квадратика на вершине пути, м: вершина — это узел OSM, и по ней
/// видно, где маппер поставил точку, а где её дорисовал наш разбор.
const VERTEX_SIDE: f32 = 0.7;

/// Ось улицы — пурпур: на сером асфальте и на зелени его не спутать ни с
/// краской, ни с оверлеем сети.
const STREET_COLOR: Color = Color::srgb(1.0, 0.1, 0.8);
/// Ось дорожки — бирюза.
const PATH_COLOR: Color = Color::srgb(0.0, 0.85, 0.95);
/// Прочие линии (рельсы, водотоки, ограды, стены, аллеи, трубы) — синий.
const LINE_COLOR: Color = Color::srgb(0.25, 0.35, 1.0);
/// Контур полигона — жёлтый.
const AREA_COLOR: Color = Color::srgb(1.0, 0.9, 0.0);

/// Слой оверлея контуров OSM из снимка `contours`: оси путей тонкими линиями
/// с квадратиками на вершинах, контуры полигонов замкнутыми линиями. Плоский
/// материал без фактуры, над зданиями и кронами.
pub fn mesh_osm_contours(contours: &OsmContours) -> LayerMesh {
    let mut builder = MeshBuilder::default();
    let mut line = |points: &[Vec2], closed: bool, width: f32, color: Color| {
        if points.len() < 2 {
            return;
        }
        builder.push_ribbon(
            points,
            closed,
            width,
            color.to_linear(),
            RibbonJoin::Miter,
            RibbonCap::Butt,
        );
    };
    for ring in &contours.rings {
        line(ring, true, AREA_LINE, AREA_COLOR);
    }
    for points in &contours.lines {
        line(points, false, PATH_LINE, LINE_COLOR);
    }
    for points in &contours.paths {
        line(points, false, PATH_LINE, PATH_COLOR);
    }
    for points in &contours.streets {
        line(points, false, STREET_LINE, STREET_COLOR);
    }
    // вершины путей — поверх их линий
    let half = Vec2::splat(VERTEX_SIDE / 2.0);
    for (ways, color) in [
        (&contours.paths, PATH_COLOR),
        (&contours.streets, STREET_COLOR),
    ] {
        let color = color.to_linear();
        for &point in ways.iter().flatten() {
            // вершина вне чисел — квадратик на неё не кладётся: ось срезала
            // лента (`push_ribbon_shaped`), а квад пишется как есть, и одна
            // такая вершина уносила бы габарит всего слоя
            if point.is_finite() {
                builder.push_rect(point - half, point + half, color);
            }
        }
    }
    LayerMesh::new(
        builder,
        Z_OSM_CONTOURS_OVERLAY,
        "osm_contours",
        MaterialSpec::Flat,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_street_and_a_house_draw_their_contours() {
        let contours = OsmContours {
            streets: vec![vec![Vec2::ZERO, Vec2::new(100.0, 0.0)]],
            rings: vec![vec![
                Vec2::new(10.0, 10.0),
                Vec2::new(20.0, 10.0),
                Vec2::new(20.0, 20.0),
            ]],
            ..Default::default()
        };
        let layer = mesh_osm_contours(&contours);
        assert_eq!(layer.name, "osm_contours");
        assert!(layer.builder.vertex_count() > 0);
    }

    /// Вершина оси вне чисел — квадратик на неё не кладётся: ленту срезает
    /// сама лента, а квад писался как есть, и одна такая вершина оставляла в
    /// меше оверлея не-число — на весь слой один меш.
    #[test]
    fn a_vertex_that_is_not_a_number_gets_no_square() {
        let contours = OsmContours {
            streets: vec![vec![
                Vec2::ZERO,
                Vec2::new(50.0, 0.0),
                Vec2::new(f32::NAN, 0.0),
                Vec2::new(100.0, 0.0),
            ]],
            paths: vec![vec![Vec2::ZERO, Vec2::new(f32::NEG_INFINITY, 0.0)]],
            ..Default::default()
        };
        let layer = mesh_osm_contours(&contours);
        let positions = layer.builder.positions_for_test();
        assert!(!positions.is_empty(), "целое звено оси остаётся");
        assert!(
            positions
                .iter()
                .all(|position| position[0].is_finite() && position[1].is_finite()),
            "the overlay carries a vertex that is not a number"
        );
    }

    /// Гигантская, но конечная вершина — не бесконечное звено: ось не
    /// срезана, квады конечны, оверлей возвращается. Страж, не правка.
    #[test]
    fn a_huge_vertex_lays_a_finite_line_and_the_overlay_returns() {
        let contours = OsmContours {
            streets: vec![vec![Vec2::ZERO, Vec2::new(1.0e30, 0.0)]],
            ..Default::default()
        };
        let positions = mesh_osm_contours(&contours)
            .builder
            .into_buffers()
            .positions;
        assert!(!positions.is_empty());
        assert!(
            positions
                .iter()
                .all(|position| position[0].is_finite() && position[1].is_finite())
        );
    }
}
