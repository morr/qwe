//! Кольцо заново: гладкая фигура вместо гранёной ломаной OSM.
//!
//! Кольцо в OSM — замкнутый way или цепочка дуг (`junction=roundabout`),
//! нарисованная десятком вершин: лента по ним шла гранями, а Chaikin по
//! каждой дуге отдельно гнул её к хордам. Здесь дуги собираются в одну петлю
//! ([`Ring`]), в её вершины вписывается **эллипс** — или окружность, если оси
//! почти равны, — и каждая дуга рисуется по нему.
//!
//! **Общие узлы кольца остаются на месте**: по ним находят друг друга
//! подходы, разрывы разметки, скругления бордюров и краска узла. Эллипс
//! через них не проходит, поэтому он масштабируется по лучу из центра на
//! гладко меняющийся множитель ([`Ring::scale`]) — ровно единица в каждом
//! узле. Отступ узла от эллипса — метр-два на дугу в десятки метров, и на
//! глаз фигура остаётся эллипсом.
//!
//! Односторонний подход входит в кольцо и выходит из него **по касательной
//! дугой** ([`bend_approach`]): последние метры подхода заменяет кривая,
//! касательная к нему и приходящая в узел под [`ENTRY_ANGLE`] к ходу
//! кольца, — как на земле, где въезд отклоняют, чтобы на кольцо не влетали
//! по прямой.

use std::borrow::Cow;
use std::f32::consts::TAU;

use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use super::SIDEWALK_COLOR;
use super::drawn::Drawn;
use super::junctions::node_key;
use super::medians::MEDIAN_KERB;
use super::network;
use super::network::RoadNodes;
use super::shape::RoadStyle;
use super::turns::{LaneEnd, curve};
use crate::map::along::nearest_on_path;
use crate::map::geometry::miter_offsets;
use crate::map::meshing::{MeshBuilder, RibbonCap, RibbonJoin, push_shape};
use crate::map::osm::model::{point_in_polygon, polyline_length, ring_bounds};
use crate::map::osm::{PolyArea, RoadClass, RoadLine};
use crate::map::parallel::in_parallel;
use crate::map::shapes::{Shape, area_contours, is_ring, oriented};
use crate::map::spawn::GRASS_COLOR;

/// Шаг, с которым петля кольца выбирается для подгонки, м: вершины OSM
/// стоят неравномерно, и густо нарисованная дуга перетянула бы эллипс.
const SAMPLE_STEP: f32 = 1.0;
/// Разница осей, до которой кольцо — окружность, доля большей оси.
const CIRCLE_SHARE: f32 = 0.08;
/// Насколько вершина OSM может отстоять от вписанной фигуры, м, — и доля
/// меньшей полуоси, если она больше. Дальше — петля не кольцо (вытянутая
/// дорога вокруг сквера), и она рисуется по-старому. Кольцо secondary в
/// Туле — «яйцо» 150 × 115 м — отходит от эллипса на 14 м, и оно кольцо:
/// узлы держат форму сами, через них проходит множитель луча.
const FIT_SLACK: f32 = 4.0;
const FIT_SHARE: f32 = 0.35;
/// Кольцо меньше этого радиуса, м, не перерисовывается.
const MIN_RADIUS: f32 = 4.0;
/// Стрелка прогиба звена дуги, м, — допуск [`meshing`](crate::map::meshing).
const CHORD_TOLERANCE: f32 = 0.05;
/// Звено ближе к узлу, м, не ставится: узел — сам вершина.
const PIN_CLEARANCE: f32 = 0.3;
/// Дуг в кольце не больше — страховка от петли по сети.
const MAX_ARCS: usize = 32;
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

/// Кольцо: дуги по ходу движения и вписанная в них фигура.
pub struct Ring {
    /// Дороги кольца по ходу движения; у замкнутого way — одна.
    pub roads: Vec<usize>,
    pub center: Vec2,
    /// Направление большой полуоси.
    axis: Vec2,
    /// Полуоси: `x` — вдоль [`Ring::axis`], `y` — поперёк.
    pub radii: Vec2,
    /// Идёт ли движение против часовой стрелки.
    pub ccw: bool,
    /// Узлы кольца: параметр эллипса и множитель луча, отсортированы.
    pins: Vec<(f32, f32)>,
    /// Нарисованная ось кольца целиком, замкнутая: последняя точка равна
    /// первой.
    pub path: Vec<Vec2>,
    /// Ширина кольца — наибольшая из ширин его дуг (R15): одна на всё
    /// кольцо — сечение дуг (`roads.rs::ring_arcs`), замкнутую заливку,
    /// кромку с тротуаром, клинья подходов (`gores.rs`) и перемычки. Перехода
    /// ширины на стыке дуг нет: кольцо — одна лента шириной самой широкой дуги.
    pub width: f32,
}

impl Ring {
    pub fn mean_radius(&self) -> f32 {
        (self.radii.x + self.radii.y) / 2.0
    }

    fn local(&self, point: Vec2) -> Vec2 {
        let offset = point - self.center;
        Vec2::new(offset.dot(self.axis), offset.dot(self.axis.perp()))
    }

    /// Параметр эллипса точки и её множитель по лучу из центра.
    fn param(&self, point: Vec2) -> (f32, f32) {
        let unit = self.local(point) / self.radii;
        (unit.y.atan2(unit.x).rem_euclid(TAU), unit.length())
    }

    /// Множитель луча в параметре `t`: эрмитов сплайн по узлам, замкнутый по
    /// кругу, — единица в каждом узле ровно, между ними гладко.
    fn scale(&self, t: f32) -> f32 {
        let count = self.pins.len() as isize;
        if count == 0 {
            return 1.0;
        }
        let at = |k: isize| {
            let (pin, scale) = self.pins[k.rem_euclid(count) as usize];
            (pin + TAU * k.div_euclid(count) as f32, scale)
        };
        let slope = |k: isize| {
            let ((before, low), (after, high)) = (at(k - 1), at(k + 1));
            (high - low) / (after - before).max(1e-4)
        };
        let t = t.rem_euclid(TAU);
        let index = self
            .pins
            .iter()
            .rposition(|&(pin, _)| pin <= t)
            .map_or(-1, |index| index as isize);
        let ((from, low), (to, high)) = (at(index), at(index + 1));
        let span = (to - from).max(1e-5);
        let x = (t - from) / span;
        let (x2, x3) = (x * x, x * x * x);
        low * (2.0 * x3 - 3.0 * x2 + 1.0)
            + slope(index) * span * (x3 - 2.0 * x2 + x)
            + high * (-2.0 * x3 + 3.0 * x2)
            + slope(index + 1) * span * (x3 - x2)
    }

    /// Точка нарисованной оси в параметре `t`.
    pub fn point(&self, t: f32) -> Vec2 {
        let (sin, cos) = t.sin_cos();
        let local = self.axis * (self.radii.x * cos) + self.axis.perp() * (self.radii.y * sin);
        self.center + local * self.scale(t)
    }

    /// Касательная по возрастанию `t` — против часовой стрелки.
    fn tangent(&self, t: f32) -> Vec2 {
        let step = 1e-3;
        (self.point(t + step) - self.point(t - step)).normalize_or_zero()
    }

    /// Ход движения по кольцу в параметре `t`.
    pub fn travel(&self, t: f32) -> Vec2 {
        let tangent = self.tangent(t);
        if self.ccw { tangent } else { -tangent }
    }

    /// Нормаль наружу, от центра.
    pub fn outward(&self, t: f32) -> Vec2 {
        -self.tangent(t).perp()
    }

    /// Сколько звеньев нужно дуге в `sweep` радиан, чтобы хорда отходила от
    /// неё не больше чем на [`CHORD_TOLERANCE`].
    fn steps(&self, sweep: f32) -> usize {
        let radius = self.radii.max_element();
        let step = 2.0 * (1.0 - CHORD_TOLERANCE / radius).clamp(-1.0, 1.0).acos();
        ((sweep / step.max(1e-3)).ceil() as usize).max(1)
    }

    /// Ось дуги `points` по фигуре — от её первой точки до последней по ходу,
    /// через её общие узлы.
    fn arc(&self, points: &[Vec2], nodes: &RoadNodes) -> Vec<Vec2> {
        let (mut first, mut last) = (points[0], points[points.len() - 1]);
        let direction = if self.ccw { 1.0 } else { -1.0 };
        let start = self.param(first).0;
        let closed = is_ring(points);
        // шов замкнутого way, где никто не примыкает, — просто вершина:
        // ось идёт по фигуре и там
        if closed && !nodes.is_shared(first) {
            first = self.point(start);
            last = first;
        }
        let sweep = if closed {
            TAU
        } else {
            ((self.param(last).0 - start) * direction).rem_euclid(TAU)
        };
        // узлы внутри дуги — её вершины как есть
        let mut marks: Vec<(f32, Option<Vec2>)> = points[1..points.len() - 1]
            .iter()
            .filter(|point| nodes.is_shared(**point))
            .map(|&point| {
                let offset = ((self.param(point).0 - start) * direction).rem_euclid(TAU);
                (offset, Some(point))
            })
            .filter(|(offset, _)| *offset > 0.0 && *offset < sweep)
            .collect();
        let clearance = PIN_CLEARANCE / self.mean_radius();
        let steps = self.steps(sweep);
        let samples: Vec<f32> = (1..steps)
            .map(|step| sweep * step as f32 / steps as f32)
            .filter(|offset| {
                marks
                    .iter()
                    .all(|(pin, _)| (pin - offset).abs() > clearance)
                    && *offset > clearance
                    && sweep - offset > clearance
            })
            .collect();
        marks.extend(samples.into_iter().map(|offset| (offset, None)));
        marks.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut path = vec![first];
        path.extend(marks.into_iter().map(|(offset, exact)| {
            exact.unwrap_or_else(|| self.point(start + direction * offset))
        }));
        path.push(last);
        path
    }
}

/// Кольца города и какое из них у каждой дороги.
#[derive(Default)]
pub struct Rings {
    pub list: Vec<Ring>,
    of_road: Vec<Option<usize>>,
    /// Ноги Y-подходов ([`y_legs`]): идёт ли поток ноги по порядку её точек.
    legs: Vec<Option<bool>>,
    /// Асфальт между кольцом и улицей вдоль него, где их кромки только
    /// разошлись ([`webs_along`]): без него в щели серпом проступал тротуар.
    pub webs: Vec<Vec<Vec2>>,
}

impl Rings {
    /// Кольцо, которому принадлежит дорога.
    pub fn of(&self, road: usize) -> Option<&Ring> {
        self.of_road
            .get(road)
            .copied()
            .flatten()
            .map(|ring| &self.list[ring])
    }

    /// Номер кольца дороги в [`Rings::list`].
    pub fn index_of(&self, road: usize) -> Option<usize> {
        self.of_road.get(road).copied().flatten()
    }

    /// Нога ли дорога Y-подхода ([`y_legs`]) и куда по ней поток: `true` — по
    /// порядку её точек. Двусторонний way рисуется такой ногой как
    /// односторонний: въезд или съезд.
    pub fn leg_flow(&self, road: usize) -> Option<bool> {
        self.legs.get(road).copied().flatten()
    }
}

/// Может ли дорога быть дугой перерисовываемого кольца.
fn is_arc(road: &RoadLine) -> bool {
    road.is_roundabout()
        && road.class == RoadClass::Street
        && !road.carves_navmesh()
        && road.points.len() >= 2
}

/// Кольца `roads`: дуги собираются в петли, в петлю вписывается фигура, и
/// оси дуг в `paths` заменяются её дугами; подходы входят в кольцо по
/// касательной. Кольцо, в которое фигура не вписалась, остаётся как было.
pub fn reshape<'a>(
    roads: &'a [RoadLine],
    nodes: &RoadNodes,
    paths: &mut [Cow<'a, [Vec2]>],
) -> Rings {
    let (mut rings, pins) = fit_rings(roads, nodes, paths);
    rings.legs = y_legs(roads, &rings, &pins, nodes, paths).0;
    // подходы
    for (index, road) in roads.iter().enumerate() {
        if rings.of_road[index].is_some() || !is_approach(road) || paths[index].len() < 2 {
            continue;
        }
        let leg = rings.legs[index];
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
    // перепонки по подходам в потоки (`map/parallel.rs`): подход читает свой
    // путь и кольца, пишет только в свой кусок результата — раскладка по
    // порядку подходов даёт тот же `webs`, что серийный проход.
    let approaches: Vec<usize> = roads
        .iter()
        .enumerate()
        .filter(|&(index, road)| rings.of_road[index].is_none() && is_approach(road))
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

/// Узлы колец: параметр на кольце каждой точки его дуг, по ключу узла, — к
/// ним приходят подходы.
type Pins = HashMap<(i32, i32), (usize, f32)>;

/// Кольца `roads` без подходов: дуги собраны в петли, в петли вписаны
/// фигуры, оси дуг в `paths` заменены их дугами. Общая часть
/// [`reshape`] и выпрямления хвостов разбора ([`straighten_tails`]).
fn fit_rings<'a>(
    roads: &'a [RoadLine],
    nodes: &RoadNodes,
    paths: &mut [Cow<'a, [Vec2]>],
) -> (Rings, Pins) {
    let mut rings = Rings {
        list: Vec::new(),
        of_road: vec![None; roads.len()],
        legs: vec![None; roads.len()],
        webs: Vec::new(),
    };
    for chain in chains(roads) {
        let Some(ring) = fit(roads, &chain, nodes) else {
            continue;
        };
        let index = rings.list.len();
        let mut path: Vec<Vec2> = Vec::new();
        for &road in &chain {
            let arc = ring.arc(&roads[road].points, nodes);
            let skip = usize::from(!path.is_empty());
            path.extend(arc.iter().skip(skip));
            paths[road] = Cow::Owned(arc);
            rings.of_road[road] = Some(index);
        }
        rings.list.push(Ring { path, ..ring });
    }
    let mut pins = Pins::new();
    for (index, ring) in rings.list.iter().enumerate() {
        for &road in &ring.roads {
            for &point in &roads[road].points {
                pins.insert(node_key(point), (index, ring.param(point).0));
            }
        }
    }
    (rings, pins)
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
        let direction = span.normalize();
        let steps = (span.length() / SAMPLE_STEP).ceil().max(1.0) as usize;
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

/// Петли из дуг колец: замкнутый way — петля сам по себе, открытые дуги
/// сцепляются конец к началу, пока не вернутся к первой.
fn chains(roads: &[RoadLine]) -> Vec<Vec<usize>> {
    let arcs: Vec<usize> = (0..roads.len())
        .filter(|&road| is_arc(&roads[road]))
        .collect();
    let mut by_start: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for &road in &arcs {
        by_start
            .entry(node_key(roads[road].points[0]))
            .or_default()
            .push(road);
    }
    let mut used = vec![false; roads.len()];
    let mut chains = Vec::new();
    for &first in &arcs {
        if used[first] {
            continue;
        }
        if is_ring(&roads[first].points) {
            used[first] = true;
            chains.push(vec![first]);
            continue;
        }
        let start = node_key(roads[first].points[0]);
        let mut chain = vec![first];
        let mut closed = false;
        for _ in 0..MAX_ARCS {
            let last = chain[chain.len() - 1];
            let end = node_key(roads[last].points[roads[last].points.len() - 1]);
            if end == start {
                closed = true;
                break;
            }
            let next = by_start.get(&end).and_then(|next| {
                next.iter()
                    .copied()
                    .find(|road| !used[*road] && !chain.contains(road))
            });
            match next {
                Some(next) => chain.push(next),
                None => break,
            }
        }
        if closed {
            for &road in &chain {
                used[road] = true;
            }
            chains.push(chain);
        }
    }
    chains
}

/// Острова колец по сырым осям OSM — замкнутые петли тех же дуг, в которые
/// [`reshape`] впишет фигуру, а `roads.rs::ring_island_lawns` зальёт газоном.
/// Их спрашивает засев карманов (`osm/ground_pockets.rs`): остров кроется газоном
/// целиком, и карман земли в нём засевать нечем — он лёг бы на газон тёмным
/// рваным пятном травы двора (Белгород, кольцо Чапаева × Кошарский, R28).
/// Кольцо открытое — без повторённой первой точки, как у `PolyArea`.
pub fn islands(roads: &[RoadLine]) -> Vec<Vec<Vec2>> {
    chains(roads)
        .into_iter()
        .filter_map(|chain| figure(roads, &chain))
        .map(|(_, mut outline)| {
            if is_ring(&outline) {
                outline.pop();
            }
            outline
        })
        .collect()
}

/// Вписать фигуру в петлю `chain` и найти её узлы.
fn fit(roads: &[RoadLine], chain: &[usize], nodes: &RoadNodes) -> Option<Ring> {
    let (mut ring, _) = figure(roads, chain)?;
    // узлы: общие вершины и концы открытых дуг (они общие с соседней дугой)
    let mut pins: Vec<(f32, f32)> = Vec::new();
    for &road in chain {
        let points = &roads[road].points;
        let open = !is_ring(points);
        for (index, &point) in points.iter().enumerate() {
            let end = index == 0 || index == points.len() - 1;
            if (open && end) || nodes.is_shared(point) {
                pins.push(ring.param(point));
            }
        }
    }
    pins.sort_by(|a, b| a.0.total_cmp(&b.0));
    pins.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-4);
    ring.pins = pins;
    Some(ring)
}

/// Вписать фигуру в петлю `chain`: центр и оси — по моментам петли,
/// выбранной равномерно по длине, полуоси — наименьшими квадратами в осях.
/// Кольцо — ещё без узлов — и петля по сырым точкам; `None` — петля не
/// кольцо.
fn figure(roads: &[RoadLine], chain: &[usize]) -> Option<(Ring, Vec<Vec2>)> {
    let mut outline: Vec<Vec2> = Vec::new();
    for &road in chain {
        let skip = usize::from(!outline.is_empty());
        outline.extend(roads[road].points.iter().skip(skip));
    }
    if outline.len() < 4 {
        return None;
    }
    let mut samples: Vec<Vec2> = Vec::new();
    for link in outline.windows(2) {
        let steps = (link[0].distance(link[1]) / SAMPLE_STEP).ceil().max(1.0) as usize;
        samples.extend((0..steps).map(|step| link[0].lerp(link[1], step as f32 / steps as f32)));
    }
    let count = samples.len() as f32;
    let center = samples.iter().sum::<Vec2>() / count;
    let (mut xx, mut yy, mut xy) = (0.0, 0.0, 0.0);
    for point in &samples {
        let offset = *point - center;
        xx += offset.x * offset.x;
        yy += offset.y * offset.y;
        xy += offset.x * offset.y;
    }
    let axis = Vec2::from_angle(0.5 * (2.0 * xy).atan2(xx - yy));
    // A·u² + B·v² = 1 наименьшими квадратами
    let (mut uuuu, mut uuvv, mut vvvv, mut uu, mut vv) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for point in &samples {
        let offset = *point - center;
        let (u, v) = (offset.dot(axis), offset.dot(axis.perp()));
        let (u2, v2) = (u * u, v * v);
        uuuu += u2 * u2;
        uuvv += u2 * v2;
        vvvv += v2 * v2;
        uu += u2;
        vv += v2;
    }
    let det = uuuu * vvvv - uuvv * uuvv;
    if det.abs() < 1e-6 {
        return None;
    }
    let a = (uu * vvvv - vv * uuvv) / det;
    let b = (vv * uuuu - uu * uuvv) / det;
    if a <= 0.0 || b <= 0.0 {
        return None;
    }
    let mut radii = Vec2::new(1.0 / a.sqrt(), 1.0 / b.sqrt());
    if (radii.x - radii.y).abs() < CIRCLE_SHARE * radii.max_element() {
        let radius = samples
            .iter()
            .map(|point| point.distance(center))
            .sum::<f32>()
            / count;
        radii = Vec2::splat(radius);
    }
    if radii.min_element() < MIN_RADIUS {
        return None;
    }
    // ход: знак площади петли
    let area: f32 = outline
        .windows(2)
        .map(|link| link[0].perp_dot(link[1]))
        .sum();
    let ring = Ring {
        roads: chain.to_vec(),
        center,
        axis,
        radii,
        ccw: area > 0.0,
        pins: Vec::new(),
        path: Vec::new(),
        width: chain
            .iter()
            .map(|&road| roads[road].width)
            .fold(0.0, f32::max),
    };
    let slack = FIT_SLACK.max(FIT_SHARE * radii.min_element());
    let off = outline.iter().any(|point| {
        let (_, scale) = ring.param(*point);
        let reach = point.distance(center);
        (reach - reach / scale.max(1e-4)).abs() > slack
    });
    if off {
        return None;
    }
    Some((ring, outline))
}

/// Может ли дорога быть подходом к кольцу — гнуться в его узел.
fn is_approach(road: &RoadLine) -> bool {
    road.class == RoadClass::Street && !road.carves_navmesh()
}

/// Самая длинная нога Y-подхода, м: дальше между двумя дорогами уже квартал,
/// а не островок (как `FAN_REACH` у веера, `roads/gores.rs`).
const LEG_MAX: f32 = 55.0;
/// Узлы двух ног на кольце ближе этого друг к другу, м, — один узел на
/// двоих, а не вилка ([`y_legs`]).
const LEG_APART_MIN: f32 = 1.0;

/// Ноги Y-подходов: две двусторонние дороги, что выходят из одного узла и
/// кончаются в двух **разных** узлах одного кольца. Так замаплены подходы к
/// кольцам Рязани (витрина 05): каждый — «Y» из двух way по 15–25 м в узлы в
/// двадцати метрах друг от друга. По смыслу это въезд и съезд, только без
/// `oneway`: гнутые к лучу, как двусторонний подход, обе ноги заметали асфальтом
/// весь треугольник между ними, а островок по правилу вставал на каждую и
/// ложился на кольцо крюком. Нога рисуется односторонней: въезд — та, чей
/// узел ниже по ходу кольца (въехавший поворачивает по ходу, и ноги не
/// пересекаются), — гнётся в узел по касательной, а клин между ногами
/// находит веер (`gores::fans`).
///
/// По дороге — идёт ли поток ноги по порядку её точек.
///
/// **Вторая нога бывает не своим way, а хвостом чужих** ([`tail_walk`]): у
/// северного подхода Рязани 05 «Старая дорога» идёт через развилку дальше, а
/// в другой узел кольца её доводит конец улицы, что приходит с севера. Ногой
/// своим way там одна короткая дорога, и она рисовалась двусторонним
/// подходом по лучу — полосой в 7.6 м, слитой с хвостом в одно широкое устье.
/// Нога с хвостом — такая же: въезд или съезд в одну полосу по касательной;
/// хвост рисуется как есть — он часть чужих улиц. Такие подходы
/// возвращаются вторым списком: разбор выпрямляет их в обычный «Y»
/// ([`straighten_tails`]), и до рисования доходят только те, что он оставил.
fn y_legs(
    roads: &[RoadLine],
    rings: &Rings,
    pins: &Pins,
    nodes: &RoadNodes,
    paths: &[Cow<[Vec2]>],
) -> (Vec<Option<bool>>, Vec<Tail>) {
    let mut legs = vec![None; roads.len()];
    let mut tails = Vec::new();
    // (ring, far node) → [(road, param at the ring, ring at the last point)]
    let mut feet: HashMap<(usize, (i32, i32)), Vec<(usize, f32, bool)>> = HashMap::new();
    for (index, road) in roads.iter().enumerate() {
        let path: &[Vec2] = &paths[index];
        if rings.of_road[index].is_some()
            || road.oneway
            || !is_approach(road)
            || path.len() < 2
            || polyline_length(path) > LEG_MAX
        {
            continue;
        }
        let (first, last) = (path[0], path[path.len() - 1]);
        let at_ring = |point: Vec2| pins.get(&node_key(point)).copied();
        let (ring, t, far, at_last) = match (at_ring(first), at_ring(last)) {
            (Some((ring, t)), None) => (ring, t, last, false),
            (None, Some((ring, t))) => (ring, t, first, true),
            _ => continue,
        };
        feet.entry((ring, node_key(far)))
            .or_default()
            .push((index, t, at_last));
    }
    for ((ring_index, far), group) in feet {
        let ring = &rings.list[ring_index];
        let direction = if ring.ccw { 1.0 } else { -1.0 };
        // узел `a` ниже по ходу `b` — `a` въезд: поток к кольцу
        let forks = |t_a: f32, t_b: f32| -> Option<bool> {
            let ahead = ((t_a - t_b) * direction).rem_euclid(TAU);
            // один узел кольца на двоих — не вилка
            let apart = ahead.min(TAU - ahead) * ring.mean_radius();
            (apart >= LEG_APART_MIN).then_some(ahead < std::f32::consts::PI)
        };
        match group[..] {
            [(a, t_a, a_last), (b, t_b, b_last)] => {
                let Some(a_entry) = forks(t_a, t_b) else {
                    continue;
                };
                legs[a] = Some(a_entry == a_last);
                legs[b] = Some(!a_entry == b_last);
            }
            [(a, t_a, a_last)] => {
                let foot = roads[a].points[if a_last { roads[a].points.len() - 1 } else { 0 }];
                let Some(walk) = tail_walk(roads, rings, pins, nodes, a, far, foot) else {
                    continue;
                };
                let t_b = walk.t;
                // хвост — в тот же угол кольца, а не через полкольца
                let ahead = ((t_a - t_b) * direction).rem_euclid(TAU);
                let Some(a_entry) = forks(t_a, t_b).filter(|_| ahead.min(TAU - ahead) <= TAIL_ARC)
                else {
                    continue;
                };
                legs[a] = Some(a_entry == a_last);
                tails.push(Tail {
                    ring: ring_index,
                    leg: a,
                    leg_foot: foot,
                    walk,
                });
            }
            _ => {}
        }
    }
    // порядок карты — не порядок её хеша
    tails.sort_by_key(|tail| tail.leg);
    (legs, tails)
}

/// Y-подход, вторая нога которого — хвост чужих улиц ([`y_legs`]).
struct Tail {
    ring: usize,
    /// Нога своим way и её узел на кольце.
    leg: usize,
    leg_foot: Vec2,
    walk: TailWalk,
}

/// Путь хвоста ([`tail_walk`]): развилка на первой улице, стык, где его
/// подхватила вторая, и узел кольца, где вторая кончилась.
struct TailWalk {
    /// Параметр узла хвоста на кольце.
    t: f32,
    fork: Vec2,
    /// Улица, что идёт через развилку дальше.
    first: usize,
    /// Узел первой улицы, с которого хвост идёт по второй.
    joint: Vec2,
    second: usize,
    /// Узел кольца, где кончается вторая.
    foot: Vec2,
}

/// Наибольший угол между узлами кольца двух ног, когда вторая — хвост чужих
/// дорог ([`tail_walk`]), рад: четверть кольца. Дальше путь от развилки к
/// кольцу — уже объезд, а не нога.
const TAIL_ARC: f32 = std::f32::consts::FRAC_PI_2;

/// Хвост Y-подхода ([`y_legs`]): путь от развилки `fork` по дорогам-подходам
/// (кроме ноги `leg` и дуг колец) в **другой** узел того же кольца, что и
/// `foot` — узел ноги, — не длиннее [`LEG_MAX`], по сырым точкам: первая
/// улица идёт через развилку дальше, вторая, начатая на ней, кончается в
/// кольце. Самый короткий такой путь; `None` — хвоста нет.
fn tail_walk(
    roads: &[RoadLine],
    rings: &Rings,
    pins: &Pins,
    nodes: &RoadNodes,
    leg: usize,
    fork: (i32, i32),
    foot: Vec2,
) -> Option<TailWalk> {
    let (ring, _) = *pins.get(&node_key(foot))?;
    let usable =
        |road: usize| road != leg && rings.of_road[road].is_none() && is_approach(&roads[road]);
    let fork_point = roads[leg]
        .points
        .iter()
        .copied()
        .find(|point| node_key(*point) == fork)?;
    // (длина, путь) самого короткого хвоста
    let mut best: Option<(f32, TailWalk)> = None;
    // (дорога, узел, первая дорога пути — у второй, пройдено). Первая — улица, что
    // идёт **через** развилку дальше, а в кольцо хвост доводит вторая: улица,
    // что сама уходит в кольцо, — соседний подход (площадь Мичурина, Рязань
    // 04: такой «хвост» в узел за 23 и 38 м сужал широкий двусторонний
    // подход в полосу и открывал клин голой земли)
    let through = |road: usize| {
        let points = &roads[road].points;
        points.len() > 2
            && points[1..points.len() - 1]
                .iter()
                .any(|point| node_key(*point) == fork)
    };
    let mut stack: Vec<(usize, Vec2, Option<usize>, f32)> = nodes
        .roads_at(fork_point)
        .iter()
        .filter(|&&road| usable(road) && through(road))
        .map(|&road| (road, fork_point, None, 0.0))
        .collect();
    while let Some((road, from, via, walked)) = stack.pop() {
        let first = via.is_none();
        let points = &roads[road].points;
        let Some(at) = points
            .iter()
            .position(|point| node_key(*point) == node_key(from))
        else {
            continue;
        };
        for step in [1_isize, -1] {
            let (mut length, mut previous) = (walked, from);
            let mut index = at as isize + step;
            while let Some(&point) = usize::try_from(index).ok().and_then(|i| points.get(i)) {
                length += previous.distance(point);
                if length > LEG_MAX {
                    break;
                }
                if let Some(&(other, t)) = pins.get(&node_key(point)) {
                    // узел кольца: свой другой, куда довела вторая улица, —
                    // хвост; свой же, чужой или доведённый первой — тупик
                    if let Some(first) = via
                        && other == ring
                        && node_key(point) != node_key(foot)
                        && best.as_ref().is_none_or(|(shortest, _)| length < *shortest)
                    {
                        let walk = TailWalk {
                            t,
                            fork: fork_point,
                            first,
                            joint: from,
                            second: road,
                            foot: point,
                        };
                        best = Some((length, walk));
                    }
                    break;
                }
                // смена дороги — одна
                if first {
                    for &next in nodes.roads_at(point) {
                        if next != road && usable(next) {
                            stack.push((next, point, Some(road), length));
                        }
                    }
                }
                previous = point;
                index += step;
            }
        }
    }
    best.map(|(_, walk)| walk)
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
        .outline(&OutlineStyle::new(-inset).line_join(LineJoin::Round(crate::map::shapes::ARC)));
    if island.is_empty() {
        return Vec::new();
    }
    let (low, high) = ring_bounds(path);
    let strips: Vec<crate::map::shapes::Contour> = bands
        .iter()
        .filter(|band| {
            let (from, to) = ring_bounds(&band.axis);
            (from - band.width).cmple(high).all() && (to + band.width).cmpge(low).all()
        })
        .flat_map(|band| {
            let cap = |butt: bool| {
                if butt {
                    LineCap::Butt
                } else {
                    LineCap::Round(crate::map::shapes::ARC)
                }
            };
            // на волосок шире полосы: иначе по краю заплатки светится её кромка
            let style = StrokeStyle::new(band.width + 2.0 * ISLAND_COVER_PAD)
                .line_join(LineJoin::Round(crate::map::shapes::ARC))
                .start_cap(cap(band.butt[0]))
                .end_cap(cap(band.butt[1]));
            let contour: crate::map::shapes::Contour =
                band.axis.iter().map(Vec2::to_array).collect();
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

mod straighten;
pub use straighten::{Straightened, straighten_tails};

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
