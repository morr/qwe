//! Рисунок клина: асфальт и тротуар идут от сечения шва к своим полуширинам.
//! Сам клин и его поиск — данные (`roads/tapers.rs`); здесь — только меш,
//! и в крейт разбора OSM этот файл не едет.

use bevy::prelude::*;

use super::drawn::Drawn;
use super::lane_count;
use super::paint::{WedgeEnd, wedge_frames};
use super::ribbons::{wedge_halves, wedge_middle};
use super::tapers::Taper;
use crate::map::meshing::{Break, LaneFrame, MeshBuilder, to_break_beyond};
use crate::map::osm::model::polyline_length;
use crate::map::osm::{RoadLine, TrafficSide};

/// Асфальт клиньев: от сечения шва к своему (у сужающего сечение шва —
/// узкого соседа, у встречного — широкого), с раскладкой полос,
/// плывущей так же, как линии краски на клине
#[allow(clippy::too_many_arguments)]
pub(super) fn push_asphalt(
    fill: &mut MeshBuilder,
    wedges: &[(&[Vec2], Taper, bool)],
    drawn: &[&RoadLine],
    road: &RoadLine,
    body: &[Vec2],
    breaks: &[Break],
    lanes: Option<LaneFrame>,
    color: LinearRgba,
    traffic_side: TrafficSide,
) {
    for &(path, taper, end) in wedges {
        let seam = drawn[taper.seam];
        // «до разрыва» клина — продолжение срезанной ленты за её торцом: от
        // узла шва до стыка с лентой, чтобы штрихи шли через стык без сдвига
        let length = polyline_length(path);
        let to_break = [
            to_break_beyond(body, road.width, breaks, end, length),
            to_break_beyond(body, road.width, breaks, end, 0.0),
        ];
        match lanes {
            Some(_) => {
                let wedge = WedgeEnd::new(road, seam, taper, end, length, traffic_side);
                let [from, to] = wedge_frames(lane_count(road), wedge, end);
                fill.set_lane_taper(Some(from), Some(to));
            }
            None => fill.set_lanes(None),
        }
        fill.push_taper_sided(
            path,
            wedge_halves(taper.sides, end, |_| [seam.width / 2.0, road.width / 2.0]),
            to_break,
            color,
        );
    }
}

/// Клин тротуара — по сторонам, как у асфальта: с сужаемой стороны
/// от полосы узкого соседа (или его голой кромки, если тротуара у
/// него нет) к своей, с сохранённой — своя на всём клине; сторона
/// без тротуара по тегу — голая кромка (`Drawn::band_half`); и
/// сторона пары у клина половины: там асфальт до разделительной, а
/// тротуар светился за сужаемой кромкой узким языком (пример 16)
#[allow(clippy::too_many_arguments)]
pub(super) fn push_sidewalks(
    fill: &mut MeshBuilder,
    wedges: &[(&[Vec2], Taper, bool)],
    drawn: &[&RoadLine],
    prepared: &Drawn,
    index: usize,
    points: &[Vec2],
    road: &RoadLine,
    body: &[Vec2],
    sidewalk: f32,
    color: LinearRgba,
) {
    let total_length = polyline_length(points);
    for &(path, taper, end) in wedges {
        let middle = wedge_middle(total_length, polyline_length(path), end);
        let paired = prepared
            .pairs()
            .beside(index, middle, 0.0)
            .map(|left| usize::from(!left));
        let halves = wedge_halves(taper.sides, end, |side| {
            if paired == Some(side) {
                [drawn[taper.seam].width / 2.0, road.width / 2.0]
            } else {
                [
                    prepared.band_half(taper.seam, side),
                    prepared.band_half(index, side),
                ]
            }
        });
        // «до разрыва» клина — продолжение срезанной полосы за её торцом
        let width = road.width + 2.0 * sidewalk;
        let length = polyline_length(path);
        let to_break = [
            to_break_beyond(body, width, &[], end, length),
            to_break_beyond(body, width, &[], end, 0.0),
        ];
        fill.push_taper_sided(path, halves, to_break, color);
    }
}
