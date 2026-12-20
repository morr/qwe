//! Кольцо на карте: подходы, что входят в него по касательной, перепонки
//! между ним и улицей вдоль него, тротуар, остров и его газон.
//!
//! Кольцо в OSM — замкнутый way или цепочка дуг (`junction=roundabout`),
//! нарисованная десятком вершин: лента по ним шла гранями, а Chaikin по
//! каждой дуге отдельно гнул её к хордам. Гладкая фигура вместо ломаной —
//! эллипс, вписанный в петлю дуг, с общими узлами на месте, — это данные
//! (`qwe_osm::network::rings`, [`reshape`] ставит её осям дуг); здесь — то, что по
//! фигуре рисуется.
//!
//! **Общие узлы кольца остаются на месте** — фигура проходит через них:
//! по узлам находят друг друга подходы, разрывы разметки, скругления
//! бордюров и краска узла.
//!
//! Односторонний подход входит в кольцо и выходит из него **по касательной
//! дугой** ([`bend_approach`]): последние метры подхода заменяет кривая,
//! касательная к нему и приходящая в узел под [`ENTRY_ANGLE`] к ходу
//! кольца, — как на земле, где въезд отклоняют, чтобы на кольцо не влетали
//! по прямой.

use std::borrow::Cow;

use bevy::prelude::*;

use super::SIDEWALK_COLOR;
use super::drawn::Drawn;
use super::medians::MEDIAN_KERB;
use super::shape::RoadStyle;
use super::turns::{LaneEnd, curve};
use crate::map::spawn::GRASS_COLOR;
use qwe_osm::along::nearest_on_path;
use qwe_osm::geometry::miter_offsets;
use qwe_osm::meshing::{MeshBuilder, RibbonCap, RibbonJoin, push_shape};
use qwe_osm::model::{point_in_polygon, ring_bounds};
use qwe_osm::network;
use qwe_osm::network::RoadNodes;
use qwe_osm::network::node_key;
use qwe_osm::network::rings::{Fitted, Ring, Rings, SAMPLE_STEP, fit_rings, is_approach};
use qwe_osm::parallel::in_parallel;
use qwe_osm::shapes::{Shape, area_contours, oriented};
use qwe_osm::{PolyArea, RoadClass, RoadLine};

/// Угол, под которым подход приходит в узел кольца, к ходу кольца, рад.
const ENTRY_ANGLE: f32 = 25.0 * std::f32::consts::PI / 180.0;
/// Длина дуги подхода — доля среднего радиуса кольца, в пределах, м.
const APPROACH_SHARE: f32 = 0.5;
const APPROACH_MIN: f32 = 6.0;
const APPROACH_MAX: f32 = 20.0;
/// Какую долю подхода дуга может занять, если он короткий.
const APPROACH_LENGTH_SHARE: f32 = 0.6;
/// Дуга короче этого, м, не строится.
const BEND_MIN_LENGTH: f32 = 4.0;
/// Подход, приходящий в узел почти под нужным углом, не трогается, рад.
const BEND_MIN_ANGLE: f32 = 5.0 * std::f32::consts::PI / 180.0;
/// Двусторонний подход, приходящий в узел ближе к лучу из центра, не
/// трогается, рад. Круче — ось OSM у кольца идёт вдоль него (картограф завёл
/// её в узел по касательной, Рязань, витрина 05), и плоский торец ленты,
/// поставленный поперёк такой оси, углом вылезал за кромку кольца.
const TWO_WAY_BEND_MIN_ANGLE: f32 = 30.0 * std::f32::consts::PI / 180.0;
/// Сколько подхода, м, остаётся прямым перед его общим узлом с кем-то ещё.
const PIN_MARGIN: f32 = 1.0;
/// Насколько кромки подхода и кольца могут разойтись, м, чтобы щель между
/// ними залилась асфальтом ([`web`]).
const WEB_GAP: f32 = 2.5;
/// База, по которой берётся направление подхода у его торца, м.
const HEADING_BASE: f32 = 3.0;

/// Кольца `roads` поверх фигуры ([`fit_rings`]): подходы входят в кольцо по
/// касательной, между кольцом и улицей вдоль него ложатся перепонки. Кольцо,
/// в которое фигура не вписалась, остаётся как было.
pub fn reshape<'a>(
    roads: &'a [RoadLine],
    nodes: &RoadNodes,
    paths: &mut [Cow<'a, [Vec2]>],
) -> Rings {
    let Fitted {
        mut rings, pins, ..
    } = fit_rings(roads, nodes, paths);
    // подходы
    for (index, road) in roads.iter().enumerate() {
        if rings.index_of(index).is_some() || !is_approach(road) || paths[index].len() < 2 {
            continue;
        }
        let leg = rings.leg_flow(index);
        let mut path = paths[index].to_vec();
        let mut bent = false;
        for entry in [true, false] {
            let end = if entry { path[path.len() - 1] } else { path[0] };
            let Some(&(ring, t)) = pins.get(&node_key(end)) else {
                continue;
            };
            let ring = &rings.list[ring];
            let (travel, outward) = (ring.travel(t), ring.outward(t));
            let (sin, cos) = ENTRY_ANGLE.sin_cos();
            // въезд приходит в узел снаружи, съезд уходит из него наружу;
            // съезд строится как въезд по развёрнутому подходу. Односторонний
            // въезжает концом своих точек; нога Y-подхода — как её поток
            // ([`y_legs`]). Двусторонний подход — и въезд, и съезд: он
            // приходит в кольцо по лучу, а гнётся, только если ось OSM у узла
            // идёт вдоль кольца ([`TWO_WAY_BEND_MIN_ANGLE`])
            let flow = if road.oneway { Some(true) } else { leg };
            let (arrival, min_angle) = match flow.map(|along| along == entry) {
                None => (-outward, TWO_WAY_BEND_MIN_ANGLE),
                Some(true) => (travel * cos - outward * sin, BEND_MIN_ANGLE),
                Some(false) => (-(travel * cos + outward * sin), BEND_MIN_ANGLE),
            };
            if !entry {
                path.reverse();
            }
            let reach = (APPROACH_SHARE * ring.mean_radius()).clamp(APPROACH_MIN, APPROACH_MAX);
            if let Some(new) = bend_approach(&path, arrival, min_angle, reach, nodes) {
                path = new;
                bent = true;
            }
            if !entry {
                path.reverse();
            }
        }
        if bent {
            paths[index] = Cow::Owned(path);
        }
    }
    // перепонки по подходам в потоки (`qwe_osm::parallel`): подход читает свой
    // путь и кольца, пишет только в свой кусок результата — раскладка по
    // порядку подходов даёт тот же `webs`, что серийный проход.
    let approaches: Vec<usize> = roads
        .iter()
        .enumerate()
        .filter(|&(index, road)| rings.index_of(index).is_none() && is_approach(road))
        .map(|(index, _)| index)
        .collect();
    let webs: Vec<Vec<Vec<Vec2>>> = in_parallel(&approaches, |&index| {
        rings
            .list
            .iter()
            .flat_map(|ring| webs_along(&paths[index], roads[index].width / 2.0, ring, ring.width))
            .collect()
    });
    for web in webs {
        rings.webs.extend(web);
    }
    rings
}

/// Насколько улица должна идти вдоль кольца, чтобы щель между ними была
/// перепонкой: косинус угла между ними. Улица, упёршаяся в кольцо поперёк,
/// щели вдоль него не оставляет — там угол бордюра.
const WEB_ALONG: f32 = 0.7;

/// Асфальт между улицей `path` (полуширина `half`) и осью кольца — на каждом
/// отрезке, где улица идёт вдоль кольца снаружи, а кромки их разошлись не
/// больше чем на [`WEB_GAP`]. Дальше между ними настоящий островок. Отрезок,
/// где кромки не расходятся вовсе, перепонки не даёт: щели нет. Так
/// закрывается и щель у подхода, и щель у обходного съезда, который идёт
/// вдоль кольца, не заходя в него (Тула, витрина 04, юго-восток), — без
/// перепонки в щели серпом проступал тротуар.
fn webs_along(path: &[Vec2], half: f32, ring: &Ring, ring_width: f32) -> Vec<Vec<Vec2>> {
    // звено в бесконечность — битое: перепонка кончается на его начале
    let path = qwe_osm::along::up_to_endless(path);
    let touch = half + ring_width / 2.0;
    let reach = touch + WEB_GAP;
    let (min, max) = ring_bounds(&ring.path);
    let (low, high) = (min - reach, max + reach);
    let mut webs = Vec::new();
    let mut near: Vec<Vec2> = Vec::new();
    let mut far: Vec<Vec2> = Vec::new();
    let mut open = false;
    let mut flush = |near: &mut Vec<Vec2>, far: &mut Vec<Vec2>, open: &mut bool| {
        if near.len() >= 3 && *open {
            let mut web = std::mem::take(near);
            web.extend(far.drain(..).rev());
            webs.push(web);
        }
        near.clear();
        far.clear();
        *open = false;
    };
    for link in path.windows(2) {
        let (from, to) = (link[0], link[1]);
        let span = to - from;
        // звено целиком мимо рамки кольца
        if span.length_squared() < 1e-6
            || from.max(to).cmplt(low).any()
            || from.min(to).cmpgt(high).any()
        {
            flush(&mut near, &mut far, &mut open);
            continue;
        }
        let direction = span.normalize_or_zero();
        let steps = qwe_osm::along::steps(span.length(), SAMPLE_STEP);
        for step in 0..=steps {
            let point = from + span * (step as f32 / steps as f32);
            let (onto, distance) = nearest_on_path(&ring.path, point)
                .map_or((point, f32::INFINITY), |(onto, _)| {
                    (onto, onto.distance(point))
                });
            let along = direction.dot(ring.tangent(ring.param(onto).0)).abs() >= WEB_ALONG;
            let outside = point.distance_squared(ring.center) >= onto.distance_squared(ring.center);
            if !along || distance > reach || (distance > touch && !outside) {
                flush(&mut near, &mut far, &mut open);
                continue;
            }
            if near.last() == Some(&point) {
                continue;
            }
            open |= distance > touch;
            near.push(point);
            far.push(onto);
        }
    }
    flush(&mut near, &mut far, &mut open);
    webs
}

/// Дуга подхода `path`, идущего **к** узлу кольца в его последней точке:
/// последние `reach` метров заменяет кривая, касательная к подходу и
/// приходящая в узел по `arrival`. `None` — подход и так приходит под нужным
/// углом, или места под дугу нет: дальше по нему узел с кем-то ещё.
fn bend_approach(
    path: &[Vec2],
    arrival: Vec2,
    min_angle: f32,
    reach: f32,
    nodes: &RoadNodes,
) -> Option<Vec<Vec2>> {
    let end = *path.last()?;
    // пройденное от торца до каждой вершины
    let mut back = vec![0.0; path.len()];
    for index in (0..path.len() - 1).rev() {
        back[index] = back[index + 1] + path[index].distance(path[index + 1]);
    }
    let length = back[0];
    let point_at = |distance: f32| point_back(path, &back, distance);
    let heading = (end - point_at(HEADING_BASE.min(length))).try_normalize()?;
    if heading.angle_to(arrival).abs() < min_angle {
        return None;
    }
    let pinned = (1..path.len() - 1)
        .rev()
        .find(|&index| nodes.is_shared(path[index]))
        .map_or(f32::INFINITY, |index| back[index] - PIN_MARGIN);
    let reach = reach.min(APPROACH_LENGTH_SHARE * length).min(pinned);
    if reach < BEND_MIN_LENGTH {
        return None;
    }
    let from = point_at(reach);
    let travel = (point_at((reach - 0.5).max(0.0)) - from).try_normalize()?;
    let mut bent: Vec<Vec2> = path
        .iter()
        .zip(&back)
        .filter(|(_, distance)| **distance > reach + 0.05)
        .map(|(point, _)| *point)
        .collect();
    bent.extend(curve(
        LaneEnd {
            point: from,
            travel,
            offset: 0.0,
        },
        LaneEnd {
            point: end,
            travel: arrival,
            offset: 0.0,
        },
    ));
    Some(bent)
}

/// Точка ломаной в `distance` метрах от её конца (`back` — пройденное от
/// конца до каждой вершины).
fn point_back(path: &[Vec2], back: &[f32], distance: f32) -> Vec2 {
    for index in (0..path.len() - 1).rev() {
        if back[index] >= distance {
            let span = (back[index] - back[index + 1]).max(1e-6);
            return path[index + 1].lerp(path[index], (distance - back[index + 1]) / span);
        }
    }
    path[0]
}

/// Дуги колец (`rings`) сечением всего кольца: ширина и полосы —
/// наибольшие по его дугам. У дуг одного кольца в OSM бывает разное `lanes`
/// (3 и 2 на кольце primary в Туле), и лента шла бы ступенями.
pub(super) fn ring_arcs(roads: &[RoadLine], rings: &Rings) -> Vec<(usize, RoadLine)> {
    rings
        .list
        .iter()
        .flat_map(|ring| {
            let width = ring.width;
            let lanes = ring
                .roads
                .iter()
                .filter_map(|&road| roads[road].lanes)
                .max();
            ring.roads
                .iter()
                .filter(move |&&road| roads[road].width != width || roads[road].lanes != lanes)
                .map(move |&road| {
                    let arc = RoadLine {
                        width,
                        lanes,
                        ..roads[road].clone()
                    };
                    (road, arc)
                })
        })
        .collect()
}

/// Ноги Y-подходов (`rings::Rings::leg_flow`) сечением в одну полосу: по
/// смыслу нога — въезд или съезд, а двусторонней шириной две ноги по 7.6 м
/// накрывали весь клин между собой, и островку негде было встать (Рязань,
/// витрина 05: узлы кольца в двадцати метрах друг от друга). Сечение — той же
/// ширины полосы, с которой разобрана карта (`street_lane`, `MapData::knobs`):
/// нога — участок сечений разбора, только в одну полосу.
pub(super) fn leg_sections(
    roads: &[RoadLine],
    rings: &Rings,
    street_lane: f32,
) -> Vec<(usize, RoadLine)> {
    roads
        .iter()
        .enumerate()
        .filter(|(index, _)| rings.leg_flow(*index).is_some())
        .filter_map(|(index, road)| {
            let width = network::sections::section_width(road.highway, 1, street_lane)?;
            (width < road.width).then(|| {
                let leg = RoadLine {
                    width,
                    lanes: Some(1),
                    ..road.clone()
                };
                (index, leg)
            })
        })
        .collect()
}

/// Бордюр острова кольца, к которому не ведёт ни одна дорожка, м: тонкая
/// линия у кромки вместо полосы [`super::medians::MEDIAN_KERB`] (R28).
pub(super) const RING_KERB_LINE: f32 = 0.15;

/// На сколько газон острова шире закрываемого им тротуара подхода, м.
const ISLAND_COVER_PAD: f32 = 0.1;

/// Дороги, что сходятся с кольцом в его узлах, — кроме самих дуг кольца.
pub(super) fn ring_approaches(ring: &Ring, prepared: &Drawn) -> Vec<usize> {
    let mut found: Vec<usize> = ring
        .roads
        .iter()
        .flat_map(|&arc| prepared.road(arc).points.iter())
        .flat_map(|point| prepared.nodes().roads_at(*point).iter().copied())
        .filter(|road| !ring.roads.contains(road))
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

/// Полоса тротуара подхода, подошедшая к кольцу: ось тела, ширина (улица с
/// двумя тротуарами) и какие торцы легли прямыми — срезаны клином, закрыты
/// узлом или пришиты к бортику настила. Копится в проходе лент, а
/// [`ring_island_cover`] кроет газоном то из них, что зашло на остров.
pub(super) struct ApproachBand {
    /// Ось тела полосы.
    pub(super) axis: Vec<Vec2>,
    /// Ширина: улица и два тротуара.
    pub(super) width: f32,
    /// Какие торцы прямые — сшитые с соседним куском, а не круглые.
    pub(super) butt: [bool; 2],
}

/// Куски полос `bands` ([`ApproachBand`], как их положил `push_sidewalk`)
/// на острове кольца — за его осью, ужатой на `inset` (полуширина кольца и
/// бордюр острова).
pub(super) fn ring_island_cover(ring: &Ring, inset: f32, bands: &[ApproachBand]) -> Vec<Shape> {
    use i_overlay::core::fill_rule::FillRule;
    use i_overlay::core::overlay_rule::OverlayRule;
    use i_overlay::float::single::SingleFloatOverlay;
    use i_overlay::mesh::float::outline::offset::OutlineOffset;
    use i_overlay::mesh::float::stroke::offset::StrokeOffset;
    use i_overlay::mesh::float::style::{LineCap, LineJoin, OutlineStyle, StrokeStyle};

    let path = &ring.path[..ring.path.len().saturating_sub(1)];
    if path.len() < 3 || bands.is_empty() {
        return Vec::new();
    }
    let island: Vec<Shape> = vec![vec![oriented(path, true)]]
        .outline(&OutlineStyle::new(-inset).line_join(LineJoin::Round(qwe_osm::shapes::ARC)));
    if island.is_empty() {
        return Vec::new();
    }
    let (low, high) = ring_bounds(path);
    let strips: Vec<qwe_osm::shapes::Contour> = bands
        .iter()
        .filter(|band| {
            // звено оси в бесконечность — битая геометрия: полоса кончается на его
            // начале, иначе её обводка паникует в `i_overlay` в любой сборке
            let axis = qwe_osm::along::up_to_endless(&band.axis);
            axis.len() >= 2 && {
                let (from, to) = ring_bounds(axis);
                (from - band.width).cmple(high).all() && (to + band.width).cmpge(low).all()
            }
        })
        .flat_map(|band| {
            let cap = |butt: bool| {
                if butt {
                    LineCap::Butt
                } else {
                    LineCap::Round(qwe_osm::shapes::ARC)
                }
            };
            // на волосок шире полосы: иначе по краю заплатки светится её кромка
            let style = StrokeStyle::new(band.width + 2.0 * ISLAND_COVER_PAD)
                .line_join(LineJoin::Round(qwe_osm::shapes::ARC))
                .start_cap(cap(band.butt[0]))
                .end_cap(cap(band.butt[1]));
            let contour: qwe_osm::shapes::Contour = qwe_osm::along::up_to_endless(&band.axis)
                .iter()
                .map(Vec2::to_array)
                .collect();
            contour.stroke(style, false).into_iter().flatten()
        })
        .collect();
    island.overlay(&strips, OverlayRule::Intersect, FillRule::NonZero)
}

/// Ведёт ли к острову кольца дорожка — конец пешеходного пути внутри его
/// замкнутой оси (`rings::Ring::path`). Раз на кольцо (R28).
pub(super) fn ring_island_reached(path: &[Vec2], roads: &[RoadLine]) -> bool {
    let (low, high) = ring_bounds(path);
    roads
        .iter()
        .filter(|road| road.class == RoadClass::Alley)
        .flat_map(|road| [road.points.first(), road.points.last()])
        .flatten()
        .any(|end| end.cmpge(low).all() && end.cmple(high).all() && point_in_polygon(*end, path))
}

/// Тротуар кольца и бордюр его острова. Тротуар — только снаружи, лентой по
/// всему кольцу сразу, без швов между дугами; внутри вместо тротуарного
/// кольца — бордюр шириной `kerb` по кромке острова: полосой
/// [`super::medians::MEDIAN_KERB`], как у газона разделительной, если к острову
/// ведёт дорожка, иначе тонкой линией ([`ring_island_reached`]).
pub(super) fn push_ring_edges(
    builder: &mut MeshBuilder,
    ring: &Ring,
    [width, sidewalk, kerb]: [f32; 3],
    color: LinearRgba,
) {
    let path = &ring.path[..ring.path.len() - 1];
    if path.len() < 3 {
        return;
    }
    // сдвиг от оси: плюс — наружу
    let shifted = |shift: f32| -> Vec<Vec2> {
        let outward = if ring.ccw { -shift } else { shift };
        path.iter()
            .zip(miter_offsets(path, true, outward))
            .map(|(point, offset)| *point + offset)
            .collect()
    };
    if sidewalk > 0.0 {
        builder.push_ribbon(
            &shifted(sidewalk / 2.0),
            true,
            width + sidewalk,
            color,
            RibbonJoin::Miter,
            RibbonCap::Butt,
        );
    }
    builder.push_ribbon(
        &shifted(-(width + kerb) / 2.0),
        true,
        kerb,
        color,
        RibbonJoin::Miter,
        RibbonCap::Butt,
    );
}

/// Газон островов колец: каждое кольцо заливается травой по своей
/// нарисованной оси (`rings::Ring::path`, замкнутой) — внешнюю половину
/// кроет асфальт кольца, и газон виден ровно до внутренней кромки.
/// Замапленная трава острова обычно меньше нарисованного острова, и по краю
/// оставалось кольцо бледной земли (Орёл, витрины 01 и 02). Слой лежит сразу
/// над землёй ([`Z_RING_ISLAND`](crate::map::z::Z_RING_ISLAND)): что на
/// острове замаплено — трава, парк, квартал, площадь, вода, дом, — остаётся
/// собой, газоном становится только голая земля.
pub(super) fn ring_island_lawns(rings: &[&[Vec2]]) -> MeshBuilder {
    let mut lawns = MeshBuilder::with_surface_coords();
    let color = GRASS_COLOR.to_linear();
    for open in ring_lawn_islands(rings) {
        lawns.push_polygon(open, &[], color);
    }
    lawns
}

/// Острова колец — замкнутые оси `rings` без повторённой последней точки;
/// ось короче треугольника острова не даёт.
fn ring_lawn_islands<'a>(rings: &'a [&'a [Vec2]]) -> impl Iterator<Item = &'a [Vec2]> {
    rings
        .iter()
        .map(|path| &path[..path.len().saturating_sub(1)])
        .filter(|open| open.len() >= 3)
}

/// Замапленная трава на островах колец — ещё раз, без канта, над травой
/// ([`Z_RING_GRASS`](crate::map::z::Z_RING_GRASS)): пересечение каждого
/// острова (замкнутой оси кольца) с каждым полигоном травы рядом. Газон
/// острова ([`ring_island_lawns`]) и трава одного цвета и фактуры, и между
/// ними был виден только кант полигона травы — бледный круг внутри газона
/// (Рязань 04, Орёл 02). Кроется только трава: парк, лес, квартал на острове
/// остаются собой (Калуга 05).
pub(super) fn ring_island_grass(rings: &[&[Vec2]], grass: &[PolyArea]) -> MeshBuilder {
    use i_overlay::core::fill_rule::FillRule;
    use i_overlay::core::overlay_rule::OverlayRule;
    use i_overlay::float::single::SingleFloatOverlay;

    let mut lawns = MeshBuilder::with_surface_coords();
    let color = GRASS_COLOR.to_linear();
    for open in ring_lawn_islands(rings) {
        let island: Shape = vec![oriented(open, true)];
        let (low, high) = ring_bounds(open);
        for area in grass {
            let (from, to) = ring_bounds(&area.outer);
            if from.cmpgt(high).any() || to.cmplt(low).any() {
                continue;
            }
            for shape in island.overlay(
                &area_contours(area),
                OverlayRule::Intersect,
                FillRule::NonZero,
            ) {
                push_shape(&mut lawns, shape, color);
            }
        }
    }
    lawns
}

/// Тротуары колец: на сколько ужат остров каждого кольца под газон
/// поверх тротуаров подходов (ниже, после лент)
pub(super) fn lay_ring_island_bands(
    prepared: &Drawn,
    roads: &[RoadLine],
    style: RoadStyle,
    sidewalks: &mut MeshBuilder,
) -> Vec<f32> {
    let mut island_insets: Vec<f32> = Vec::new();
    if style.sidewalks {
        for ring in &prepared.rings().list {
            let width = ring.width;
            let sidewalk = ring
                .roads
                .iter()
                .filter_map(|&road| prepared.sidewalk_drawn(road))
                .fold(0.0, f32::max);
            // к острову, куда не ведёт ни одна дорожка, пешеходу не попасть:
            // вместо полосы тротуара — тонкая линия бордюра (R28)
            let kerb = if ring_island_reached(&ring.path, roads) {
                MEDIAN_KERB
            } else {
                RING_KERB_LINE
            };
            push_ring_edges(
                sidewalks,
                ring,
                [width, sidewalk, kerb],
                SIDEWALK_COLOR.to_linear(),
            );
            island_insets.push(width / 2.0 + kerb);
        }
    }
    island_insets
}

/// Газон островов колец: полоса тротуара подхода доходит до узла на оси
/// кольца, а подход входит в кольцо по касательной — её торец ложился
/// серпом на остров поверх газона (R28, Белгород: три наплыва на одном
/// кольце). Что из этих полос попало за бордюр острова, закрывается
/// газоном — в слое газона разделительных, над тротуарами; подрезать сами
/// полосы — значит открыть щели между тротуаром подхода и тротуаром
/// кольца снаружи
pub(super) fn cover_ring_islands(
    prepared: &Drawn,
    island_insets: &[f32],
    approach_bands: &[ApproachBand],
    median_grass: &mut MeshBuilder,
) {
    for (ring, inset) in prepared.rings().list.iter().zip(island_insets) {
        for shape in ring_island_cover(ring, *inset, approach_bands) {
            push_shape(median_grass, shape, GRASS_COLOR.to_linear());
        }
    }
}

/// Подходы колец: их полосы тротуара копятся ниже для газона острова
pub(super) fn approach_flags(prepared: &Drawn, roads: usize) -> Vec<bool> {
    let mut at_ring = vec![false; roads];
    for ring in &prepared.rings().list {
        for road in ring_approaches(ring, prepared) {
            at_ring[road] = true;
        }
    }
    at_ring
}

#[cfg(test)]
mod tests;
