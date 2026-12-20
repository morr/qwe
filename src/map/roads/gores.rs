//! Направляющие островки у колец — асфальт со штриховкой.
//!
//! Подход к кольцу в OSM — два односторонних way, въезд и съезд, расходящиеся
//! от общей дороги к двум узлам кольца. Клин между ними и кольцом на земле —
//! ровный асфальт с косой разметкой, по нему не ездят и не ходят; так его
//! рисует и Яндекс. У нас там выходил треугольник **тротуара**: полосы тротуара
//! обоих полотен накрывали клин с двух сторон. На большой стоянке тем же
//! треугольником ложился бордюр (`roads/lots.rs`) — сперва обводкой, потом
//! заливкой с серпом асфальта внутри и рваным стыком у кольца (отчёты автора).
//!
//! Островок — свойство **сети у кольца**, а не стоянки, поэтому считается здесь
//! для любого кольца города, а стоянка только вычитает его из своего бордюра.

use bevy::prelude::*;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::simplify::SimplifyShape;
use i_overlay::float::single::SingleFloatOverlay;
use i_overlay::i_float::adapter::FloatPointAdapter;
use i_overlay::i_float::float::rect::FloatRect;
use i_overlay::i_float::int::angle::Angle;
use i_overlay::i_shape::float::adapter::{ShapesToFloat, ShapesToInt};
use i_overlay::i_shape::float::simple::SimplifyContour;
use i_overlay::mesh::float::outline::offset::OutlineOffset;
use i_overlay::mesh::float::style::{LineCap, LineJoin, OutlineStyle};
use i_overlay::mesh::int::outline::offset::IntOutlineOffset;
use i_overlay::mesh::int::style::{IntLineJoin, IntOutlineStyle};
use i_overlay::mesh::math::MathMode;

use qwe_osm::along::{arclengths, densify, place_on_path, tip_of};
use qwe_osm::geometry::min_area_rect;
use qwe_osm::meshing::{MeshBuilder, push_shape};
use qwe_osm::model::{RoadLine, distance_to_segment, polyline_length, ring_bounds};
use qwe_osm::parallel::in_parallel;
use qwe_osm::shapes::{
    ARC, Contour, RING_EPSILON, Shape, contour_area, contour_bounds, is_ring, oriented,
    point_in_shape, ring_of, stroke,
};

pub(super) mod mouths;
pub(super) mod splitters;

use self::splitters::Splitter;

/// Радиус замыкания, м: клин между двумя полотнами ближе двух радиусов друг к
/// другу — островок.
const GORE_CLOSING: f32 = 6.0;
/// Островок мельче этого, м², не рисуется.
const GORE_MIN_AREA: f32 = 12.0;
/// Размыкание клина, м: щель у́же двух таких между почти сомкнутыми полотнами —
/// не островок.
const GORE_OPENING: f32 = 0.3;
/// На сколько асфальт островка заходит под кромки полотен, м, — чтобы между
/// ним и лентой дороги не оставалось волоска земли.
const ASPHALT_PAD: f32 = 0.5;
/// Насколько близко конец полотна к вершине кольца, чтобы считаться его
/// подходом, м.
const ARM_SNAP: f32 = 1.0;
/// Сколько подхода от кольца идёт в замыкание, м. Полотно проспекта тянется
/// на сотни метров, и вместе со встречным затянуло бы штриховкой всю
/// разделительную; островок же кончается в десятках метров от кольца.
const ARM_REACH: f32 = 40.0;
/// Насколько вершина клина близко к кромке полотна, чтобы клин его касался, м.
const ARM_TOUCH: f32 = 0.5;
/// На сколько осевая разделительной дотягивается до острия островка, м, и
/// шаг, которым оно ищется ([`Gores::reach`]).
const MEDIAN_REACH: f32 = 8.0;
const MEDIAN_REACH_STEP: f32 = 0.25;
/// Зазор между торцом двойной линии и остриём штриховки, м.
const MEDIAN_GORE_GAP: f32 = 0.6;
/// Шаг проб, которыми осевая режется штриховкой ([`Gores::reach`]), м.
const MEDIAN_PROBE_STEP: f32 = 0.5;
/// Кусок осевой между двумя штриховками короче этого, м, не рисуется.
const MEDIAN_RUN_MIN: f32 = 2.0;
/// Островок, нигде не достигающий этой ширины, м, не штрихуется: в щепке
/// шириной в метр обводка и штрихи сливаются в «лесенку», а зазор между
/// половинами там — место двойной сплошной, и её [`Gores::reach`] больше
/// не режет. Тула: щепка 25 × 1 м на подходе бульвара «Макси» к
/// мини-кольцу (6641, 3156), где полотна сходятся почти параллельно.
const GORE_MIN_WIDTH: f32 = 1.5;

/// Улица так, как она нарисована, — что нужно островкам.
pub(super) struct GoreRoad {
    pub path: Vec<Vec2>,
    pub width: f32,
    pub oneway: bool,
    /// [`RoadLine::is_roundabout`] — тег **или форма**: большое кольцо у ТРЦ
    /// «Макси» (way 397005605) в OSM просто `oneway=yes`, замкнутый сам на
    /// себя, без `junction=roundabout`, и по одному тегу ни один его островок
    /// не находился.
    pub roundabout: bool,
}

impl GoreRoad {
    /// Собрать из дороги и её нарисованной оси. Замкнутость — по **сырым**
    /// точкам OSM: это свойство way, а не стиля рисования. Сглаживание кольцо
    /// замыкает (`smooth_pinned` идёт по циклу), так что дозамыкание —
    /// страховка на случай оси, пришедшей другим путём.
    ///
    /// `leg` — нога Y-подхода (`Rings::leg_flow`): она односторонняя, путь —
    /// по её потоку, и клин между двумя ногами находит веер ([`fans`]).
    pub fn new(road: &RoadLine, drawn: &[Vec2], leg: Option<bool>) -> Self {
        let mut path = drawn.to_vec();
        if leg == Some(false) {
            path.reverse();
        }
        if let (true, Some(first)) = (is_ring(&road.points), path.first().copied())
            && path
                .last()
                .is_some_and(|last| last.distance(first) > RING_EPSILON)
        {
            path.push(first);
        }
        Self {
            path,
            width: road.width,
            oneway: road.oneway || leg.is_some(),
            roundabout: road.is_roundabout(),
        }
    }
}

/// Островки города: асфальт клина целиком и та его часть, что штрихуется.
pub(super) struct Gores {
    asphalt: Vec<Shape>,
    hatched: Vec<Shape>,
}

impl Gores {
    /// Клин — то, что затянуло **замыкание асфальта кольца и его подходов**
    /// ([`GORE_CLOSING`]), минус асфальт всех улиц рядом и остров самого кольца.
    ///
    /// Тем же замыканием затягивается и скругление с **внешней** стороны
    /// подхода, а подходы к кольцу пологие, и оно выходит немаленьким. Отличает
    /// его не площадь, а соседи: островок лежит **между двумя подходами**,
    /// скругление касается одного.
    ///
    /// Остров кольца — это `islands`, замкнутые оси колец из дуг
    /// (`rings::Ring::path`), и ось кольца одним way. Кольцо из дуг ни одной
    /// замкнутой дорогой не приходит, и остров его из клина не вычитался: хорда
    /// веера между двумя узлами кольца уходит за его внутреннюю кромку, если
    /// дуга между ними крутая, и штрихованная линза ложилась на полосу у
    /// острова (Орёл, витрина 01: хорда в 6 м от дуги при полуширине 3.8).
    pub fn of(roads: &[GoreRoad], islands: &[&[Vec2]]) -> Self {
        let knots: Vec<Vec2> = roads
            .iter()
            .filter(|road| road.roundabout)
            .flat_map(|road| road.path.iter().copied())
            .collect();
        // узлы кольца в сетку: «кольцо ли эта вершина» спрашивается на каждую
        // вершину каждого полотна, и линейный скан всех узлов на такой вопрос
        // — десятки миллисекунд на Париже. Ответ — «да/нет», порядок и дубли
        // ответа не важны, сетка возвращает ровно то же множество
        let mut knot_grid = qwe_osm::grid::Grid::new(ARM_SNAP * 4.0);
        for knot in &knots {
            knot_grid.insert(*knot, *knot, *knot);
        }
        let at_ring = |point: Vec2| {
            // точка вне мира чисел — не узел кольца: рамка от неё тянется до
            // края ячеек, и запрос по ней не кончается
            point.is_finite()
                && knot_grid
                    .near_each(point - Vec2::splat(ARM_SNAP), point + Vec2::splat(ARM_SNAP))
                    .any(|&knot| knot.distance(point) <= ARM_SNAP)
        };
        // подход — кусок одностороннего полотна от кольца на [`ARM_REACH`]
        let mut owners: Vec<usize> = Vec::new();
        let arms: Vec<(Vec<Vec2>, f32)> = roads
            .iter()
            .enumerate()
            .filter(|(_, road)| road.oneway && !road.roundabout)
            .flat_map(|(index, road)| {
                let mut arms = Vec::new();
                if road.path.first().is_some_and(|point| at_ring(*point)) {
                    arms.push((head(road.path.iter().copied()), road.width));
                }
                if road.path.last().is_some_and(|point| at_ring(*point)) {
                    arms.push((head(road.path.iter().rev().copied()), road.width));
                }
                owners.extend(arms.iter().map(|_| index));
                arms
            })
            .collect();
        if arms.len() < 2 {
            return Self {
                asphalt: Vec::new(),
                hatched: Vec::new(),
            };
        }
        // Штрихи вееров подходов — по подходам в потоках: веер читает чужие
        // полотна (они только читаются) и пишет свои контуры сети с габаритом
        // замыкания; раскладка по кускам в порядке подходов даёт те же
        // `network`/`reach`, что серийный проход
        let arm_chunks = chunk_ranges(arms.len(), 8);
        let arm_parts: Vec<(Vec<Contour>, Vec<(Vec2, Vec2)>)> = in_parallel(&arm_chunks, |range| {
            let mut network: Vec<Contour> = Vec::new();
            let mut reach: Vec<(Vec2, Vec2)> = Vec::new();
            for index in range.clone() {
                let (path, width) = &arms[index];
                let owner = owners[index];
                // в замыкание идёт только веер подхода — там, где зазор до
                // соседнего подхода ещё сходится (R23)
                let others: Vec<&[Vec2]> = owners
                    .iter()
                    .filter(|other| **other != owner)
                    .map(|&other| roads[other].path.as_slice())
                    .collect();
                let path = fan_head(path, &others);
                if path.len() < 2 {
                    continue;
                }
                network.extend(stroke(&path, *width, LineCap::Round(ARC), is_ring(&path)));
                reach.push(closing_span(&path, *width));
            }
            (network, reach)
        });
        let mut network: Vec<Contour> = Vec::new();
        // Куда дотягивается замыкание: габарит ленты, выпущенный на её
        // полуширину и на само замыкание. Дальше этого прямоугольника клина
        // нет — ни искать его там, ни вычитать из него нечего.
        let mut reach: Vec<(Vec2, Vec2)> = Vec::new();
        for (part_network, part_reach) in arm_parts {
            network.extend(part_network);
            reach.extend(part_reach);
        }
        let mut solid: Vec<Contour> = Vec::new();
        for road in roads.iter().filter(|road| road.roundabout) {
            let ring = is_ring(&road.path);
            network.extend(stroke(&road.path, road.width, LineCap::Round(ARC), ring));
            reach.push(closing_span(&road.path, road.width));
            // остров маленького кольца замыкание затянуло бы тоже
            if ring {
                solid.push(oriented(&road.path[1..], true));
            }
        }
        for island in islands.iter().filter(|island| is_ring(island)) {
            solid.push(oriented(&island[1..], true));
        }
        // Доходит до клина улица **кромкой**, а не осью: у проспекта это
        // восемь метров, и по оси он в замыкание не попадал. По дорогам в
        // потоках: дорога читает общие габариты замыкания и пишет свои штрихи;
        // раскладка по кускам в порядке дорог даёт тот же `solid`
        let road_chunks = chunk_ranges(roads.len(), 512);
        let solid_parts: Vec<Vec<Contour>> = in_parallel(&road_chunks, |range| {
            let mut solid: Vec<Contour> = Vec::new();
            for index in range.clone() {
                let road = &roads[index];
                let pad = road.width / 2.0;
                let (low, high) = ring_bounds(&road.path);
                let near = reach.iter().any(|(from, to)| {
                    (low - pad).cmple(*to).all() && (high + pad).cmpge(*from).all()
                });
                if near {
                    solid.extend(stroke(
                        &road.path,
                        road.width,
                        LineCap::Round(ARC),
                        is_ring(&road.path),
                    ));
                }
            }
            solid
        });
        for part in solid_parts {
            solid.extend(part);
        }

        // клин целиком — всё, что замыкание затянуло между двумя подходами:
        // замыкание по кускам фигур union в потоках (хвост модуля)
        let closed = closing_by_clusters(&network.simplify_shape(FillRule::NonZero));
        // Разность — дело **одного** клина: замыкание уже разложило город на
        // отдельные фигуры, и асфальт из дальнего конца города ни одной из них
        // не касается. Одной булевой на все стоило вдвое-втрое дороже
        // (замеры — в `osm-map`): половина работы уходила на пересечения лент
        // между собой там, где клина и нет.
        let clip_near = |low: Vec2, high: Vec2| -> Vec<Contour> {
            solid
                .iter()
                .filter(|contour| {
                    let (from, to) = contour_bounds(contour);
                    from.cmple(high).all() && to.cmpge(low).all()
                })
                .cloned()
                .collect()
        };
        // Разность — по фигурам замыкания в потоках: фигура читает общие
        // (подходы, solid) и пишет свои клинья; раскладка по кускам в порядке
        // фигур даёт те же `wedges`, что серийный проход
        let shape_chunks = chunk_ranges(closed.len(), 8);
        let wedge_parts: Vec<Vec<Shape>> = in_parallel(&shape_chunks, |range| {
            let mut wedges: Vec<Shape> = Vec::new();
            for index in range.clone() {
                let shape = &closed[index];
                let Some((low, high)) = shape.first().map(contour_bounds) else {
                    continue;
                };
                // Островок лежит между двумя подходами, скругление с внешней
                // стороны подхода — у одного; то же спрашивается ниже у самой
                // фигуры, но там ответ точный, а платить за него разностью
                // незачем
                let between = arms
                    .iter()
                    .filter(|(path, width)| {
                        let (from, to) = ring_bounds(path);
                        let touch = width / 2.0 + ARM_TOUCH;
                        low.cmple(to + touch).all() && high.cmpge(from - touch).all()
                    })
                    .count();
                if between < 2 {
                    continue;
                }
                let clip = clip_near(low, high);
                wedges.extend(vec![shape.clone()].overlay(
                    &clip,
                    OverlayRule::Difference,
                    FillRule::NonZero,
                ));
            }
            wedges
        });
        let mut wedges: Vec<Shape> = Vec::new();
        for part in wedge_parts {
            wedges.extend(part);
        }
        // Веер подхода — клин между въездом и съездом **целиком**, от кольца
        // до узла, где они сходятся. Замыкание его не находит: подходы
        // расходятся быстрее двух его радиусов, и клин выходил обрывком у
        // кольца, а то и двумя (пример 04, север) — у Яндекса же островок
        // занимает весь веер
        // Веера подходов — попарный проход по внешнему индексу в потоках:
        // пара читает общий список подходов и общий solid, пишет свои клинья;
        // раскладка по кускам в порядке внешнего индекса даёт тот же порядок
        // вееров, что серийный проход
        let outward = outward_approaches(roads, &at_ring);
        let fan_chunks = chunk_ranges(outward.len(), 16);
        let fan_parts: Vec<Vec<Shape>> = in_parallel(&fan_chunks, |range| {
            let mut wedges: Vec<Shape> = Vec::new();
            for index in range.clone() {
                let (a, a_entry) = &outward[index];
                for (b, b_entry) in &outward[index + 1..] {
                    // веер — между въездом и съездом: два въезда подряд
                    // островка не делят
                    if a_entry == b_entry || a[0].distance(b[0]) <= ARM_SNAP {
                        continue;
                    }
                    let mouth = a[a.len() - 1].distance(b[b.len() - 1]);
                    if mouth > FAN_MOUTH {
                        continue;
                    }
                    let mut outline = a.clone();
                    outline.extend(b.iter().rev().skip(usize::from(mouth <= RING_EPSILON)));
                    let fan = oriented(&outline, true);
                    let (low, high) = contour_bounds(&fan);
                    let clip = clip_near(low, high);
                    wedges.extend(vec![vec![fan]].overlay(
                        &clip,
                        OverlayRule::Difference,
                        FillRule::NonZero,
                    ));
                }
            }
            wedges
        });
        for part in fan_parts {
            wedges.extend(part);
        }
        // клин, найденный и замыканием, и веером, — одна фигура
        let wedges: Vec<Shape> = wedges.simplify_shape(FillRule::NonZero);
        let bodies: Vec<Shape> = wedges
            .into_iter()
            .filter(|shape| {
                let Some(outer) = shape.first() else {
                    return false;
                };
                contour_area(outer) >= GORE_MIN_AREA
                    && arms
                        .iter()
                        .filter(|(path, width)| {
                            let touch = width / 2.0 + ARM_TOUCH;
                            outer.iter().any(|point| {
                                let point = Vec2::from_array(*point);
                                path.windows(2).any(|link| {
                                    distance_to_segment(point, link[0], link[1]) <= touch
                                })
                            })
                        })
                        .count()
                        >= 2
            })
            .collect();
        let (asphalt, hatched) = settle(&bodies);
        Self { asphalt, hatched }
    }

    /// Добавить устья ([`mouths`]): асфальт — по устьям целиком, штриховка —
    /// как у клина кольца, но по `hatchable`, тем же устьям без полос зебр
    /// ([`clear_crossings`]): переход срезает остриё штриховки, а не асфальт
    /// под собой (R20).
    pub fn add_mouths(&mut self, mouths: &[Shape], hatchable: &[Shape]) {
        self.asphalt.extend(settle_asphalt(mouths));
        self.hatched.extend(settle_hatched(hatchable));
    }

    pub fn count(&self) -> usize {
        self.hatched.len()
    }

    /// Добавить островки, поставленные по правилу ([`splitters`]): контур
    /// штрихуется, расширение подхода — асфальт.
    pub fn add_splitters(&mut self, splitters: &[Splitter]) {
        for splitter in splitters {
            self.hatched.push(splitter.island.clone());
            self.asphalt.extend(splitter.flare.iter().cloned());
        }
    }

    /// Добавить штрихуемые клинья острых развилок (`corners::fork_gore`):
    /// асфальт под ними уже лежит — это лента и нос развилки, — так что
    /// штрихуется только контур. Клин, попавший на островок кольца, не
    /// кладётся: там свой.
    pub fn add_forks(&mut self, forks: &[Vec<Vec2>]) {
        for fork in forks {
            if fork.iter().any(|point| self.contains(*point)) {
                continue;
            }
            self.hatched.push(vec![oriented(fork, true)]);
        }
    }

    /// Контуры островков — тому, кто вычитает их из своего (бордюр стоянки).
    pub fn contours(&self) -> impl Iterator<Item = &Contour> {
        self.asphalt.iter().flatten()
    }

    /// Контуры островков вместе со штриховкой — у клина развилки асфальта
    /// своего нет, одна штриховка ([`Self::add_forks`]).
    pub fn outlines(&self) -> impl Iterator<Item = &Contour> {
        self.asphalt.iter().chain(&self.hatched).flatten()
    }

    /// Лежит ли точка на штриховке островка.
    pub fn contains(&self, point: Vec2) -> bool {
        self.hatched
            .iter()
            .any(|shape| point_in_shape(point, shape))
    }

    /// Осевая разделительной вне штриховки — куски, каждый дотянут до
    /// островка, если он в пределах [`MEDIAN_REACH`] по её ходу.
    ///
    /// Осевая есть, пока между половинами до трёх метров асфальта, клин —
    /// пока их от 0.6 м: в промежутке обе есть разом, и двойная линия уезжала
    /// внутрь штриховки (отчёт автора). Поэтому осевая режется штриховкой по
    /// пробам [`MEDIAN_PROBE_STEP`] — **вся**, а не только с концов: у
    /// длинного клина, где подход сходится с кольцом почти параллельно,
    /// осевая проходила его насквозь и продолжалась за ним, ни один её конец
    /// в клин не попадал, и сквозь штриховку шла двойная сплошная — белая
    /// «лесенка» на бульваре «Макси» (разведка C2). Кусок короче
    /// [`MEDIAN_RUN_MIN`] выбрасывается.
    ///
    /// Кончается осевая там, где половины перестают идти бок о бок, а клин —
    /// там, где зазор между ними сходит на нет, и между остриём клина и
    /// двойной линией оставалось метра три голого асфальта (отчёт автора). На
    /// земле края островка **сходятся в** двойную сплошную — поэтому каждый
    /// кусок дотягивается до клина с зазором [`MEDIAN_GORE_GAP`].
    pub fn reach(&self, midline: &[Vec2]) -> Vec<Vec<Vec2>> {
        if self.hatched.is_empty() {
            return vec![midline.to_vec()];
        }
        let probes = densify(midline, MEDIAN_PROBE_STEP);
        let inside: Vec<bool> = probes.iter().map(|point| self.contains(*point)).collect();
        let mut runs: Vec<Vec<Vec2>> = if inside.contains(&true) {
            let flagged: Vec<(Vec2, bool)> = probes.into_iter().zip(inside).collect();
            flagged
                .chunk_by(|a, b| a.1 == b.1)
                .filter(|run| !run[0].1)
                .map(|run| run.iter().map(|(point, _)| *point).collect::<Vec<Vec2>>())
                .filter(|run| polyline_length(run) >= MEDIAN_RUN_MIN)
                .collect()
        } else {
            // мимо штриховки — осевая как была, без догущённых вершин
            vec![midline.to_vec()]
        };
        for run in &mut runs {
            self.extend_to_gore(run);
        }
        runs
    }

    /// Дотянуть оба конца куска осевой до штриховки по его ходу (см.
    /// [`Gores::reach`]).
    fn extend_to_gore(&self, midline: &mut Vec<Vec2>) {
        for end in [false, true] {
            let count = midline.len();
            if count < 2 {
                return;
            }
            let Some((tip, heading)) = tip_of(midline, end) else {
                continue;
            };
            let steps = (MEDIAN_REACH / MEDIAN_REACH_STEP) as usize;
            // сколько по ходу до штриховки; вплотную линия не подводится —
            // между её торцом и остриём клина остаётся [`MEDIAN_GORE_GAP`]
            // (просьба автора: встык торец двойной линии сливался с обводкой
            // островка)
            let Some(to_gore) = (1..=steps)
                .map(|step| step as f32 * MEDIAN_REACH_STEP)
                .find(|reach| self.contains(tip + heading * *reach))
            else {
                continue;
            };
            let point = tip + heading * (to_gore - MEDIAN_GORE_GAP);
            match (to_gore > MEDIAN_GORE_GAP, end) {
                // до клина дальше зазора — линия дотягивается, не доходя на зазор
                (true, true) => midline.push(point),
                (true, false) => midline.insert(0, point),
                // клин ближе зазора — торец отодвигается назад
                (false, true) => midline[count - 1] = point,
                (false, false) => midline[0] = point,
            }
        }
    }

    /// Асфальт островков — в слой улиц: он выше тротуаров и кроет их треугольник.
    pub fn push_asphalt(&self, builder: &mut MeshBuilder, color: LinearRgba) {
        for shape in &self.asphalt {
            push_shape(builder, shape.clone(), color);
        }
    }

    /// Штрихуемые островки и направление поперёк их косых полос — слою
    /// краски (`roads/paint.rs`): обводку и полосы рисует его шейдер, и с
    /// зумом они гаснут вместе с зебрами. Штрихуется только разомкнутая
    /// часть клина, не асфальт: тот шире на заход под полотна, и полосы
    /// вылезли бы на дорогу.
    ///
    /// Полосы идут под 45° к длинной оси островка.
    pub fn islands(&self) -> impl Iterator<Item = (&Shape, Vec2)> {
        self.hatched.iter().filter_map(|gore| {
            let ring = ring_of(gore.first()?);
            let corners = min_area_rect(&ring)?;
            let (side, next) = (corners[1] - corners[0], corners[2] - corners[1]);
            let long = if side.length() >= next.length() {
                side
            } else {
                next
            };
            let along = Vec2::from_angle(std::f32::consts::FRAC_PI_4).rotate(long.try_normalize()?);
            Some((gore, along.perp()))
        })
    }
}

/// Стороны круга, которым [`sweep`] скругляет излом пути.
const SWEEP_JOIN_SIDES: usize = 16;

/// Полоса вдоль `path` на дуговом отрезке `span` с полушириной `reach(at)`:
/// объединение трапеций между станциями (их `steps` поровну плюс каждая
/// вершина пути внутри отрезка) и кругов в вершинах.
///
/// Не два бока, сдвинутых по нормали звена, как было: на изломе пути
/// соседние станции лежали на разных звеньях, и бок прыгал на
/// `reach · sin(излом)` — у подходов к кольцам Рязани (витрина 05), чья ось
/// у кольца круто заворачивает, кромка асфальта шла пилой с зубом в метр, а
/// внутренний бок перехлёстывал сам себя. Трапеция лежит на одном звене и
/// выпукла всегда, круг заполняет клин снаружи излома, а объединение
/// (`NonZero`) снимает перехлёст внутри — это обводка переменной ширины с
/// круглыми стыками.
fn sweep(
    path: &[Vec2],
    along: &[f32],
    span: std::ops::Range<f32>,
    steps: usize,
    reach: impl Fn(f32) -> f32,
) -> Vec<Shape> {
    let mut stations: Vec<f32> = (0..=steps)
        .map(|step| span.start + (span.end - span.start) * step as f32 / steps as f32)
        .collect();
    let corners: Vec<f32> = along
        .iter()
        .copied()
        .filter(|at| span.contains(at) && *at > span.start)
        .collect();
    stations.extend(&corners);
    stations.sort_by(f32::total_cmp);
    stations.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    let mut pieces: Vec<Shape> = Vec::new();
    for pair in stations.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let (Some((start, _)), Some((end, _)), Some((_, direction))) = (
            place_on_path(path, along, from),
            place_on_path(path, along, to),
            place_on_path(path, along, (from + to) / 2.0),
        ) else {
            continue;
        };
        let normal = direction.perp();
        let (near, far) = (reach(from), reach(to));
        if near.max(far) <= 1e-3 {
            continue;
        }
        let quad = [
            start + normal * near,
            end + normal * far,
            end - normal * far,
            start - normal * near,
        ];
        pieces.push(vec![oriented(&quad, true)]);
    }
    for at in corners {
        let (Some((center, _)), radius) = (place_on_path(path, along, at), reach(at)) else {
            continue;
        };
        if radius <= 1e-3 {
            continue;
        }
        let circle: Vec<Vec2> = (0..SWEEP_JOIN_SIDES)
            .map(|side| {
                center
                    + Vec2::from_angle(
                        side as f32 * std::f32::consts::TAU / SWEEP_JOIN_SIDES as f32,
                    ) * radius
            })
            .collect();
        pieces.push(vec![oriented(&circle, true)]);
    }
    pieces.simplify_shape(FillRule::NonZero)
}

/// Самый длинный подход, чей веер ещё островок, м: дальше между въездом и
/// съездом уже квартал, а не клин разметки (пример 04, запад — 85 м).
const FAN_REACH: f32 = 55.0;
/// Насколько далеко могут кончаться въезд и съезд, чтобы их веер ещё
/// замыкался, м: на юге примера 04 съезд кончается в узле развилки, а въезд —
/// в десяти метрах от него, за короткой связкой.
const FAN_MOUTH: f32 = 12.0;

/// Подходы к кольцам — половины вееров: односторонние полотна, начинающиеся
/// в узле кольца и кончающиеся вне его (или наоборот), короче [`FAN_REACH`];
/// путь разворачивается от кольца наружу, попутно помечается, въезд ли это
/// (одностороннюю улицу парс развернул по потоку, так что въезд — тот, что
/// кончается на кольце). Пары подходов — веера — собирает вызователь:
/// контур между въездом и съездом, что начинаются в разных узлах кольца, а
/// кончаются в одном узле (или в [`FAN_MOUTH`] друг от друга), — от кольца
/// по одному, назад по другому. Хорда между узлами кольца проходит по его
/// асфальту и острову, и их вычитают вместе с полотнами.
fn outward_approaches(
    roads: &[GoreRoad],
    at_ring: &impl Fn(Vec2) -> bool,
) -> Vec<(Vec<Vec2>, bool)> {
    roads
        .iter()
        .filter(|road| road.oneway && !road.roundabout)
        .filter_map(|road| {
            let (first, last) = (*road.path.first()?, *road.path.last()?);
            let (path, entry): (Vec<Vec2>, bool) = match (at_ring(first), at_ring(last)) {
                (true, false) => (road.path.clone(), false),
                (false, true) => (road.path.iter().rev().copied().collect(), true),
                // перемычка между двумя узлами кольца или улица мимо
                _ => return None,
            };
            (polyline_length(&path) <= FAN_REACH).then_some((path, entry))
        })
        .collect()
}

/// Непрерывные диапазоны по `step` элементов — куски для [`in_parallel`].
fn chunk_ranges(len: usize, step: usize) -> Vec<std::ops::Range<usize>> {
    (0..len.div_ceil(step))
        .map(|chunk| chunk * step..((chunk + 1) * step).min(len))
        .collect()
}

/// Замыкание сети по кускам фигур union **в потоках** — бит-в-бит тот же
/// результат, что серийный `outline(+GORE_CLOSING).outline(-GORE_CLOSING)`
/// по всему набору (контракт — тест
/// `closing_by_figure_clusters_matches_the_serial_pass`).
///
/// Законность кусков: close фигуры ⊆ её раздувание ([`GORE_CLOSING`] за
/// край), а раздувание раскладывается по объединению — фигуры кусков дальше
/// 2×[`GORE_CLOSING`] не пересекаются раздуваниями и не бриджуются эрозией,
/// так что закрытие куска равно серийному закрытию его фигур, а
/// конкатенация кусков — серийному результату. Фигуры в пределах 24 м
/// обязаны попасть в один кусок (их раздувания перекрываются, и эрозия
/// держит между ними мост, которого у раздельных закрытий нет): группировка
/// консервативная, по габаритам фигур, раздутым на 2×[`GORE_CLOSING`], —
/// пересечение раздутых габаритов объединяет куски, транзитивно.
///
/// Адаптер квантования **общий у всех кусков прохода** — тот же расчёт, что
/// `OutlineSolver::prepare` i_overlay: габариты источников, раздутые на
/// (|внешний|+|внутренний|)·фактор скругления. У отдельного куска габариты
/// свои, и масштаб его целочисленной сетки свой — без общего адаптера
/// координаты кусков гуляют на ~4e-5 м (поймал контракт-тест). Фактор
/// скругления Round — 1.1 (`padding_factor` у i_overlay `pub(super)`;
/// Round — единственный join сборки), поэтому `additional` — 12 м · 1.1.
/// Второй проход считает по второму адаптеру — по габаритам **раздутого**
/// набора целиком: серийный второй проход строит адаптер по своему входу,
/// и он известен только после первого. Порядок входа на результат не
/// влияет (тот же контракт).
fn closing_by_clusters(figures: &[Shape]) -> Vec<Shape> {
    if figures.is_empty() {
        return Vec::new();
    }
    let round = LineJoin::Round(ARC);
    // запас габаритов под раздувание: (|внешний|+|внутренний|)·1.1 — как
    // `prepare` i_overlay для обоих проходов (±[`GORE_CLOSING`] оба offset-а)
    let additional = ((GORE_CLOSING as f64).abs() + (GORE_CLOSING as f64).abs()) * 1.1;
    let dilated = {
        let adapter = closing_adapter(figures, additional as f32);
        let style = closing_int_style(&adapter, GORE_CLOSING, &round);
        let cluster_shapes: Vec<Vec<Shape>> = closing_clusters(figures)
            .into_iter()
            .map(|group| group.iter().map(|&index| figures[index].clone()).collect())
            .collect();
        in_parallel(&cluster_shapes, |shapes| {
            let mut float = shapes
                .to_int(&adapter)
                .outline(&style)
                .expect("координаты замыкания в безопасном диапазоне")
                .to_float(&adapter);
            float.simplify_contour(&adapter);
            float
        })
    };
    let closed = {
        let whole: Vec<Shape> = dilated.iter().flatten().cloned().collect();
        let adapter = closing_adapter(&whole, additional as f32);
        let style = closing_int_style(&adapter, -GORE_CLOSING, &round);
        in_parallel(&dilated, |shapes| {
            let mut float = shapes
                .to_int(&adapter)
                .outline(&style)
                .expect("координаты замыкания в безопасном диапазоне")
                .to_float(&adapter);
            float.simplify_contour(&adapter);
            float
        })
    };
    closed.into_iter().flatten().collect()
}

/// Адаптер квантования набора — расчёт `prepare` i_overlay: габариты всех
/// точек источников, раздутые на `additional`.
fn closing_adapter(shapes: &[Shape], additional: f32) -> FloatPointAdapter<[f32; 2], i32> {
    let points = shapes.iter().flat_map(|shape| shape.iter().flatten());
    let mut rect = FloatRect::with_iter(points)
        .expect("габариты фигур валидны")
        .expect("набор фигур не пуст");
    rect.add_offset(additional)
        .expect("габариты с запасом замыкания валидны");
    FloatPointAdapter::new_conservative(rect)
}

/// Целочисленный стиль замыкания: оба offset-а — `offset`, округлённые
/// адаптером (как `int_style` i_overlay). `miter_min_turn` для Round
/// игнорируется.
fn closing_int_style(
    adapter: &FloatPointAdapter<[f32; 2], i32>,
    offset: f32,
    round: &LineJoin<f32>,
) -> IntOutlineStyle<i32> {
    IntOutlineStyle::<i32> {
        outer_offset: adapter.round_len_to_int(offset),
        inner_offset: adapter.round_len_to_int(offset),
        join: IntLineJoin::from(round),
        miter_min_turn: Angle::ZERO,
        math: MathMode::Integer,
    }
}

/// Куски фигур замыкания: габариты фигур, раздутые на 2×[`GORE_CLOSING`];
/// пересечение раздутых габаритов объединяет куски (достаточное условие
/// «в пределах 24 м», консервативное), транзитивно через union-find.
/// Куски и фигуры внутри них — в исходном порядке.
fn closing_clusters(figures: &[Shape]) -> Vec<Vec<usize>> {
    let bounds: Vec<(Vec2, Vec2)> = figures
        .iter()
        .map(|shape| {
            let (low, high) = contour_bounds(shape.first().expect("фигура без внешнего контура"));
            (
                low - Vec2::splat(2.0 * GORE_CLOSING),
                high + Vec2::splat(2.0 * GORE_CLOSING),
            )
        })
        .collect();
    let mut cluster_of: Vec<usize> = (0..figures.len()).collect();
    for a in 0..figures.len() {
        for b in (a + 1)..figures.len() {
            let (low_a, high_a) = bounds[a];
            let (low_b, high_b) = bounds[b];
            if low_a.cmple(high_b).all() && low_b.cmple(high_a).all() {
                let (mut root_a, mut root_b) = (a, b);
                while cluster_of[root_a] != root_a {
                    root_a = cluster_of[root_a];
                }
                while cluster_of[root_b] != root_b {
                    root_b = cluster_of[root_b];
                }
                cluster_of[root_b] = root_a;
            }
        }
    }
    let mut clusters: Vec<(usize, Vec<usize>)> = Vec::new();
    for index in 0..figures.len() {
        let mut root = index;
        while cluster_of[root] != root {
            root = cluster_of[root];
        }
        match clusters
            .iter_mut()
            .find(|(group_root, _)| *group_root == root)
        {
            Some((_, group)) => group.push(index),
            None => clusters.push((root, vec![index])),
        }
    }
    clusters.into_iter().map(|(_, group)| group).collect()
}

/// Клин — в асфальт и штриховку. Штрихуется клин **разомкнутый** — без
/// остриёв и перемычек тоньше двух [`GORE_OPENING`], где полосе встать
/// негде; асфальтом же заливается весь, с заходом под кромки полотен. Одной
/// фигурой на оба дела он был сперва, и в срезанных размыканием местах между
/// штриховкой и дорогой проглядывала земля (отчёт автора).
fn settle(bodies: &[Shape]) -> (Vec<Shape>, Vec<Shape>) {
    (settle_asphalt(bodies), settle_hatched(bodies))
}

/// Штрихуемая половина [`settle`]: клин, разомкнутый на [`GORE_OPENING`].
fn settle_hatched(bodies: &[Shape]) -> Vec<Shape> {
    let round = LineJoin::Round(ARC);
    bodies
        .to_vec()
        .outline(&OutlineStyle::new(-GORE_OPENING).line_join(round.clone()))
        .outline(&OutlineStyle::new(GORE_OPENING).line_join(round))
        .into_iter()
        .filter(|shape| {
            shape
                .first()
                .is_some_and(|outer| contour_area(outer) >= GORE_MIN_AREA)
        })
        .filter(is_wide)
        .collect()
}

/// Асфальтовая половина [`settle`]: весь клин с заходом под кромки.
fn settle_asphalt(bodies: &[Shape]) -> Vec<Shape> {
    bodies
        .to_vec()
        .outline(&OutlineStyle::new(ASPHALT_PAD).line_join(LineJoin::Round(ARC)))
}

/// Достигает ли островок где-нибудь ширины [`GORE_MIN_WIDTH`]: после сжатия
/// на её половину от него что-то остаётся.
fn is_wide(shape: &Shape) -> bool {
    vec![shape.clone()]
        .outline(&OutlineStyle::new(-GORE_MIN_WIDTH / 2.0).line_join(LineJoin::Round(ARC)))
        .iter()
        .filter_map(|shape| shape.first())
        .any(|outer| contour_area(outer) > 0.0)
}

/// Куда дотягивается замыкание ленты: её габарит, выпущенный на полуширину
/// полотна и на [`GORE_CLOSING`].
fn closing_span(path: &[Vec2], width: f32) -> (Vec2, Vec2) {
    let (low, high) = ring_bounds(path);
    let pad = width / 2.0 + GORE_CLOSING;
    (low - pad, high + pad)
}

/// Как быстро должен сходиться зазор подхода, чтобы это был веер
/// ([`fan_head`]): 0.5 м на 10 м, — и окно, на котором он меряется, м.
const FAN_SLOPE: f32 = 0.05;
const FAN_WINDOW: f32 = 2.0;
/// Шаг проб зазора вдоль подхода, м.
const FAN_PROBE: f32 = 1.0;
/// Дальше этого, м, соседний подход зазора не даёт: проба его не видит.
const FAN_GAP_MAX: f32 = 2.0 * ARM_REACH;

/// Веер подхода `arm` (путь от кольца): его голова до места, где зазор до
/// ближайшего из `others` перестаёт сходиться — конец последнего окна
/// [`FAN_WINDOW`], на котором он сходится быстрее [`FAN_SLOPE`].
///
/// Прежде в замыкание шли все [`ARM_REACH`] 40 м подхода, и вид зависел от
/// порогов, а не от дороги (R23): бульвар через стоянку «Макси» — пара
/// половин в 5.2 м по осям между двумя мини-кольцами в 88 м друг от друга, —
/// и 40 м от каждого кольца почти смыкались: узкая штриховка шла от кольца до
/// кольца, а с другой стороны зазор был у́же `GORE_MIN_WIDTH`, и там от кольца
/// шла двойная сплошная. Настоящий веер — где половины расходятся к разным
/// узлам кольца, и зазор растёт; на параллельном участке он постоянен, и там
/// место двойной сплошной пары.
fn fan_head(arm: &[Vec2], others: &[&[Vec2]]) -> Vec<Vec2> {
    let (along, _) = arclengths(arm);
    let length = along.last().copied().unwrap_or(0.0);
    let (low, high) = ring_bounds(arm);
    let near: Vec<&[Vec2]> = others
        .iter()
        .filter(|other| {
            let (from, to) = ring_bounds(other);
            (low - FAN_GAP_MAX).cmple(to).all() && (high + FAN_GAP_MAX).cmpge(from).all()
        })
        .copied()
        .collect();
    let steps = qwe_osm::along::floor_count(length, FAN_PROBE);
    // бесконечная дуга — битое звено: на нём `place_on_path` отвечает `None`
    // либо точкой вне пути, и веер искали бы по фиктивным пробам; NaN в голову
    // веера нёс `cut_head` (нулевая доля через `lerp`) — он закрыт отдельно.
    // Веера на таком подъезде нет
    let end = if steps == 0 || !length.is_finite() {
        0.0
    } else {
        let gaps: Vec<f32> = (0..=steps)
            .map(|step| {
                let at = place_on_path(arm, &along, step as f32 * FAN_PROBE)
                    .map_or(arm[0], |(at, _)| at);
                near.iter()
                    .flat_map(|other| other.windows(2))
                    .map(|link| distance_to_segment(at, link[0], link[1]))
                    .fold(FAN_GAP_MAX, f32::min)
            })
            .collect();
        let window = (FAN_WINDOW / FAN_PROBE).round() as usize;
        (0..gaps.len().saturating_sub(window))
            .filter(|&step| gaps[step] - gaps[step + window] >= FAN_SLOPE * FAN_WINDOW)
            .map(|step| (step + window) as f32 * FAN_PROBE)
            .fold(0.0, f32::max)
    };
    cut_head(arm, end.min(length))
}

/// Голова ломаной длиной `reach`.
fn cut_head(points: &[Vec2], reach: f32) -> Vec<Vec2> {
    let mut path: Vec<Vec2> = Vec::new();
    let mut left = reach;
    for &point in points {
        let Some(last) = path.last().copied() else {
            path.push(point);
            continue;
        };
        let step = last.distance(point);
        if step >= left {
            // нулевая доля звена — его начало: на бесконечном звене `lerp`
            // даёт `inf · 0 = NaN`
            let share = left / step.max(f32::EPSILON);
            path.push(if share == 0.0 {
                last
            } else {
                last.lerp(point, share)
            });
            break;
        }
        left -= step;
        path.push(point);
    }
    path
}

/// Начало ломаной — первые [`ARM_REACH`] метров.
fn head(points: impl Iterator<Item = Vec2>) -> Vec<Vec2> {
    cut_head(&points.collect::<Vec<Vec2>>(), ARM_REACH)
}

#[cfg(test)]
mod tests {
    use super::mouths::{MOUTH_MAX_AREA, clear_crossings, mouths};
    use super::*;
    use qwe_osm::shapes::oriented;
    use qwe_osm::shapes::shape_area;

    /// Подъезд с бесконечной длиной дуги — битая геометрия: голова веера
    /// строится из конечного числа конечных точек, а не падает на сборе.
    #[test]
    fn an_endless_approach_is_probed_a_bounded_number_of_times() {
        let arm = [Vec2::new(0.0, 6.0), Vec2::new(f32::INFINITY, 2.6)];
        let head = fan_head(&arm, &[]);
        assert!(head.iter().all(|point| point.is_finite()), "{head:?}");
    }

    /// Полоса вокруг пути с прямым изломом — одна фигура без пилы: всё, что
    /// ближе полуширины к пути (снаружи излома тоже), внутри, и ни одна
    /// вершина контура не дальше полуширины. Бока, сдвинутые по нормали звена,
    /// срезали наружный угол хордой и перехлёстывали внутренний.
    #[test]
    fn a_sweep_round_a_sharp_bend_covers_the_band_without_teeth() {
        let path = [Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(10.0, 20.0)];
        let (along, _) = arclengths(&path);
        let reach = 5.0;
        let shapes = sweep(&path, &along, 2.0..25.0, 8, |_| reach);
        assert_eq!(shapes.len(), 1, "{shapes:?}");
        let shape = &shapes[0];
        let distance = |point: Vec2| {
            path.windows(2)
                .map(|link| distance_to_segment(point, link[0], link[1]))
                .fold(f32::INFINITY, f32::min)
        };
        for contour in shape {
            for &[x, y] in contour {
                let point = Vec2::new(x, y);
                assert!(distance(point) <= reach + 0.01, "{point} за полосой");
            }
        }
        let mut at = 2.5;
        while at < 24.5 {
            let (center, direction) = place_on_path(&path, &along, at).unwrap();
            for step in -5..=5 {
                let point = center + direction.perp() * (reach - 0.2) * step as f32 / 5.0;
                assert!(point_in_shape(point, shape), "{point} не покрыт");
            }
            at += 0.5;
        }
        // наружный угол излома — скруглён, а не срезан хордой
        let outer = Vec2::new(10.0, 0.0) + Vec2::new(1.0, -1.0).normalize() * (reach - 0.3);
        assert!(point_in_shape(outer, shape), "угол срезан");
    }

    /// Кольцо из двух дуг и веер въезда и съезда к узлам на ±60°: хорда между
    /// ними проходит глубоко по острову. Без острова кольца (`islands`)
    /// штриховка ложилась за внутреннюю кромку кольца (Орёл, витрина 01), с
    /// ним — только снаружи.
    #[test]
    fn a_fan_of_a_ring_of_arcs_stays_off_its_island() {
        let circle: Vec<Vec2> = (0..=24)
            .map(|step| Vec2::from_angle(step as f32 * std::f32::consts::TAU / 24.0) * 20.0)
            .collect();
        let arc = |points: &[Vec2]| GoreRoad {
            path: points.to_vec(),
            width: 8.0,
            oneway: true,
            roundabout: true,
        };
        let apex = Vec2::new(52.0, 0.0);
        // подходы широкие: линза у острова касается обоих, как в Орле, где
        // подход у кольца заведён по касательной
        let approach = |path: Vec<Vec2>| GoreRoad {
            path,
            width: 10.0,
            oneway: true,
            roundabout: false,
        };
        let roads = [
            arc(&circle[..=12]),
            arc(&circle[12..]),
            approach(vec![apex, circle[4]]),
            approach(vec![circle[20], apex]),
        ];
        let island = Vec2::new(13.0, 0.0);
        let outside = Vec2::new(30.0, 0.0);
        let bare = Gores::of(&roads, &[]);
        assert!(bare.contains(island), "без острова хорда кроет его");
        let gores = Gores::of(&roads, &[&circle]);
        assert!(!gores.contains(island), "штриховка на острове");
        assert!(
            gores.contains(outside),
            "веер снаружи кольца не заштрихован"
        );
    }

    /// Торец подхода вне мира чисел — не узел кольца: рамка от такой точки
    /// тянулась бы до края ячеек сетки узлов, и запрос по ней не кончался бы.
    #[test]
    fn an_approach_ending_outside_the_numbers_is_no_arm_of_a_ring() {
        let approach = |path: Vec<Vec2>| GoreRoad {
            path,
            width: 10.0,
            oneway: true,
            roundabout: false,
        };
        let roads = [
            approach(vec![Vec2::new(52.0, 0.0), Vec2::new(f32::INFINITY, 0.0)]),
            approach(vec![Vec2::new(0.0, f32::NAN), Vec2::new(0.0, 52.0)]),
        ];
        let gores = Gores::of(&roads, &[]);
        assert!(gores.hatched.is_empty(), "из битых торцов вырос веер");
    }

    /// Штриховка прямоугольником `min`–`max`.
    fn hatched(min: Vec2, max: Vec2) -> Shape {
        vec![oriented(
            &[min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)],
            true,
        )]
    }

    /// Осевая, проходящая клин насквозь, — два куска по обе стороны, каждый
    /// дотянут до клина с зазором; внутрь штриховки не заходит ни один.
    #[test]
    fn a_midline_through_a_gore_is_cut_around_it() {
        let gores = Gores {
            asphalt: Vec::new(),
            hatched: vec![hatched(Vec2::new(20.0, -2.0), Vec2::new(40.0, 2.0))],
        };
        let runs = gores.reach(&[Vec2::ZERO, Vec2::new(60.0, 0.0)]);
        assert_eq!(runs.len(), 2, "{runs:?}");
        for run in &runs {
            assert!(run.iter().all(|point| !gores.contains(*point)), "{run:?}");
        }
        // с точностью до шага поиска клина
        let near = |x: f32| (x - 20.0 + MEDIAN_GORE_GAP).abs() <= MEDIAN_REACH_STEP + 0.01;
        let far = |x: f32| (x - 40.0 - MEDIAN_GORE_GAP).abs() <= MEDIAN_REACH_STEP + 0.01;
        assert!(near(runs[0].last().unwrap().x), "{:?}", runs[0].last());
        assert!(far(runs[1].first().unwrap().x), "{:?}", runs[1].first());
    }

    /// Мимо штриховки осевая остаётся как была — без догущённых вершин.
    #[test]
    fn a_midline_past_the_gores_is_left_alone() {
        let gores = Gores {
            asphalt: Vec::new(),
            hatched: vec![hatched(Vec2::new(20.0, 10.0), Vec2::new(40.0, 14.0))],
        };
        let midline = [Vec2::ZERO, Vec2::new(60.0, 0.0)];
        assert_eq!(gores.reach(&midline), vec![midline.to_vec()]);
    }

    /// Щепка шириной в метр не штрихуется, клин в три — штрихуется.
    #[test]
    fn a_sliver_is_too_narrow_to_hatch() {
        let sliver = hatched(Vec2::ZERO, Vec2::new(25.0, 1.0));
        let wedge = hatched(Vec2::ZERO, Vec2::new(25.0, 3.0));
        assert!(!is_wide(&sliver));
        assert!(is_wide(&wedge));
    }

    /// Устье (R20, Тула, Красноармейский): две половины расходятся из
    /// общего полотна, и зазор между ними замыкает связка — пустота в
    /// треугольнике, зажатая проезжими частями, — устье. С вершиной дорожки
    /// в глубине — островок с тротуаром, а не устье; с дорожкой, срезающей
    /// кончик у кромки, — всё ещё устье.
    #[test]
    fn a_void_hemmed_in_by_carriageways_is_a_mouth() {
        // половины идут вплотную (оси в 6 м при ширине 6) от x = 40 и дальше,
        // к x = 0 расходятся до 18 м по осям; связка — поперёк у x = 0
        let upper = [
            Vec2::new(100.0, 3.0),
            Vec2::new(40.0, 3.0),
            Vec2::new(0.0, 9.0),
        ];
        let lower = [
            Vec2::new(100.0, -3.0),
            Vec2::new(40.0, -3.0),
            Vec2::new(0.0, -9.0),
        ];
        let link = [Vec2::new(0.0, 12.0), Vec2::new(0.0, -12.0)];
        let roads: Vec<(&[Vec2], f32)> = vec![(&upper, 6.0), (&lower, 6.0), (&link, 6.0)];
        let found = mouths(&roads, &[], &[], &[]);
        assert_eq!(found.len(), 1, "{found:?}");
        let area = shape_area(&found[0]);
        assert!((GORE_MIN_AREA..=MOUTH_MAX_AREA).contains(&area), "{area}");
        // глубоко внутри — дорожка: островок
        assert!(mouths(&roads, &[], &[Vec2::new(12.0, 0.0)], &[]).is_empty());
        // у самой кромки острия — переход по кончику: устье остаётся
        let (low, high) = contour_bounds(&found[0][0]);
        let tip = Vec2::new(high.x - 0.2, (low.y + high.y) / 2.0);
        assert_eq!(mouths(&roads, &[], &[tip], &[]).len(), 1);
        // замапленный газон в пустоте — не устье
        let lawn = [
            Vec2::new(8.0, -2.0),
            Vec2::new(14.0, -2.0),
            Vec2::new(14.0, 2.0),
            Vec2::new(8.0, 2.0),
        ];
        assert!(mouths(&roads, &[&lawn], &[], &[]).is_empty());
        // пустота, которую асфальт узла уже замостил, — асфальт, не устье
        let paved = [
            Vec2::new(0.0, -12.0),
            Vec2::new(45.0, -12.0),
            Vec2::new(45.0, 12.0),
            Vec2::new(0.0, 12.0),
        ];
        assert!(mouths(&roads, &[], &[], &[&paved]).is_empty());
        // зебра поперёк острия: устье отступает от неё
        let tip_x = high.x;
        let crossing = (Vec2::new(tip_x, -12.0), Vec2::new(tip_x, 12.0));
        let cleared = clear_crossings(found.clone(), &[crossing], 2.5);
        assert!(!cleared.is_empty());
        for shape in &cleared {
            let (_, right) = contour_bounds(&shape[0]);
            assert!(right.x <= tip_x - 2.5 + 0.01, "{right:?}");
        }
        // срезана только штриховка: асфальт устья лежит и под зеброй
        let mut gores = Gores::of(&[], &[]);
        gores.add_mouths(&found, &cleared);
        // у асфальта устья дыр нет: каждый контур — внешний
        let paved = |point: Vec2| {
            gores
                .contours()
                .any(|contour| point_in_shape(point, &vec![contour.clone()]))
        };
        let on_zebra = Vec2::new(tip_x - 1.0, 0.0);
        assert!(paved(on_zebra), "под зеброй нет асфальта");
        assert!(!gores.contains(on_zebra), "штриховка по зебре");
        let deep = Vec2::new(20.0, 0.0);
        assert!(paved(deep) && gores.contains(deep));
    }

    /// Веер подхода (R23): половины бульвара расходятся у кольца к разным
    /// его узлам, а дальше идут бок о бок — в замыкание идёт только веер, до
    /// места, где зазор перестаёт сходиться. Настоящий веер, где зазор
    /// сходится на всей длине, остаётся целым.
    #[test]
    fn only_the_fan_of_an_approach_goes_into_the_closing() {
        // от кольца (x = 0) зазор по осям сходится с 12 м до 5.2 за 10 м,
        // дальше постоянный
        let arm = [
            Vec2::new(0.0, 6.0),
            Vec2::new(10.0, 2.6),
            Vec2::new(40.0, 2.6),
        ];
        let other = [
            Vec2::new(0.0, -6.0),
            Vec2::new(10.0, -2.6),
            Vec2::new(40.0, -2.6),
        ];
        let head = fan_head(&arm, &[&other]);
        let reach = polyline_length(&head);
        assert!((9.0..=13.0).contains(&reach), "{reach}");
        // веер на всю длину: зазор сходится с 30 м до нуля за 40
        let arm = [Vec2::new(0.0, 15.0), Vec2::new(40.0, 0.0)];
        let other = [Vec2::new(0.0, -15.0), Vec2::new(40.0, 0.0)];
        let reach = polyline_length(&fan_head(&arm, &[&other]));
        assert!(reach > 38.0, "{reach}");
    }

    /// Контракт замыкания по кускам (`closing_by_clusters`): результат
    /// равен серийному `outline(+GORE_CLOSING).outline(-GORE_CLOSING)` по
    /// всему набору — фигуры, их порядок и координаты бит-в-бит, и
    /// инвариантен к порядку входа. Пара с зазором 10 м (< 2 радиусов)
    /// обязана сидеть в одном куске — её раздувания перекрываются, и эрозия
    /// держит между ними мост, которого у раздельных закрытий нет.
    #[test]
    fn closing_by_figure_clusters_matches_the_serial_pass() {
        let round = || LineJoin::Round(ARC);
        let bar = |x: f32, y: f32| {
            let ring = vec![
                Vec2::new(x, y),
                Vec2::new(x + 30.0, y),
                Vec2::new(x + 30.0, y + 8.0),
                Vec2::new(x, y + 8.0),
            ];
            vec![oriented(&ring, true)]
        };
        // пара с зазором 10 м (мост эрозии), фигура в другом конце города,
        // ещё одна дальше всех
        let network = vec![
            bar(1000.0, 0.0),
            bar(1040.0, 0.0),
            bar(0.0, 0.0),
            bar(2000.0, 500.0),
        ];
        let figures = network.simplify_shape(FillRule::NonZero);
        assert_eq!(figures.len(), 4, "все четыре — отдельные фигуры union");
        let serial = figures
            .outline(&OutlineStyle::new(GORE_CLOSING).line_join(round()))
            .outline(&OutlineStyle::new(-GORE_CLOSING).line_join(round()));
        let chunked = closing_by_clusters(&figures);
        assert_eq!(serial, chunked, "закрытие по кускам != серийное");
        // порядок `closed` до конца конвейера не доезжает: клинья фигур
        // считаются независимо, а итоговый union (`wedges.simplify_shape`)
        // нормализует порядок входа — потому порядок кусков не обязан
        // совпадать с серийным
        let wedges = vec![
            vec![oriented(
                &[
                    Vec2::ZERO,
                    Vec2::new(30.0, 0.0),
                    Vec2::new(30.0, 8.0),
                    Vec2::ZERO,
                ],
                true,
            )],
            vec![oriented(
                &[
                    Vec2::new(20.0, 0.0),
                    Vec2::new(50.0, 0.0),
                    Vec2::new(50.0, 8.0),
                    Vec2::new(20.0, 8.0),
                ],
                true,
            )],
            vec![oriented(
                &[
                    Vec2::new(2000.0, 0.0),
                    Vec2::new(2030.0, 0.0),
                    Vec2::new(2030.0, 8.0),
                    Vec2::new(2000.0, 8.0),
                ],
                true,
            )],
        ];
        let mut reversed = wedges.clone();
        reversed.reverse();
        assert_eq!(
            wedges.simplify_shape(FillRule::NonZero),
            reversed.simplify_shape(FillRule::NonZero),
            "итоговый union клиньев зависит от порядка входа"
        );
    }

    /// Звено оси полотна в бесконечность — битая геометрия: лента кончается на
    /// его начале; до правки её обводка паниковала в `i_overlay` в любой сборке.
    #[test]
    fn an_endless_carriageway_link_ends_its_ribbon_at_its_start() {
        let upper = [
            Vec2::new(100.0, 3.0),
            Vec2::new(40.0, 3.0),
            Vec2::new(f32::INFINITY, 9.0),
        ];
        let lower = [
            Vec2::new(100.0, -3.0),
            Vec2::new(40.0, -3.0),
            Vec2::new(0.0, -9.0),
        ];
        let link = [Vec2::new(0.0, 12.0), Vec2::new(0.0, -12.0)];
        let roads: Vec<(&[Vec2], f32)> = vec![(&upper, 6.0), (&lower, 6.0), (&link, 6.0)];
        let found = mouths(&roads, &[], &[], &[]);
        assert!(
            found
                .iter()
                .flatten()
                .flatten()
                .flatten()
                .all(|value| value.is_finite()),
            "{found:?}"
        );
    }

    /// Три оси устья из `a_void_hemmed_in_by_carriageways_is_a_mouth`.
    fn hemmed_in() -> ([Vec2; 3], [Vec2; 3], [Vec2; 2]) {
        (
            [
                Vec2::new(100.0, 3.0),
                Vec2::new(40.0, 3.0),
                Vec2::new(0.0, 9.0),
            ],
            [
                Vec2::new(100.0, -3.0),
                Vec2::new(40.0, -3.0),
                Vec2::new(0.0, -9.0),
            ],
            [Vec2::new(0.0, 12.0), Vec2::new(0.0, -12.0)],
        )
    }

    /// Кольцо `taken` — газон в пустоте устья (как в том же тесте) с вершиной `broken`.
    fn taken_ring(broken: Vec2) -> [Vec2; 4] {
        [
            Vec2::new(8.0, -2.0),
            broken,
            Vec2::new(14.0, 2.0),
            Vec2::new(8.0, 2.0),
        ]
    }

    /// Кольцо `taken` с вершиной вне мира чисел (`NaN`): рамка запроса от него
    /// садилась в клетку (0, 0) и молча закрывала устье у начала мира. Такое
    /// кольцо ничего не закрывает.
    #[test]
    fn a_taken_ring_with_a_vertex_outside_the_numbers_closes_no_mouth() {
        let (upper, lower, link) = hemmed_in();
        let roads: Vec<(&[Vec2], f32)> = vec![(&upper, 6.0), (&lower, 6.0), (&link, 6.0)];
        let broken = taken_ring(Vec2::NAN);
        assert_eq!(mouths(&roads, &[&broken], &[], &[]).len(), 1);
    }

    /// То же кольцо, ушедшее вершиной в `-inf`: рамка от него тянулась до края
    /// ячеек, и вопрос по ней не кончался. До правки пин висел бы — краснота
    /// арифметикой, до правки его не гоняют.
    #[test]
    fn a_taken_ring_stretched_outside_the_numbers_closes_no_mouth() {
        let (upper, lower, link) = hemmed_in();
        let roads: Vec<(&[Vec2], f32)> = vec![(&upper, 6.0), (&lower, 6.0), (&link, 6.0)];
        let broken = taken_ring(Vec2::NEG_INFINITY);
        assert_eq!(mouths(&roads, &[&broken], &[], &[]).len(), 1);
    }
}
