//! Перекрёстки для разметки: где улицы сходятся и где линии обязаны
//! прерваться.
//!
//! Геометрии стыков у нас нет — Overpass отдаёт `out geom`, и ленты дорог
//! рисуются независимыми, внахлёст. Но общая нода двух ways проецируется в
//! одну и ту же точку с точностью до бита, и по совпадению координат
//! перекрёстки восстанавливаются без единого пересечения отрезков: узел, в
//! котором сходятся две и больше улицы, — перекрёсток; узел, где один way
//! кончается и другой начинается, — стык одной дороги. Заодно это отделяет
//! мост от улицы под ним: общей ноды у них нет, и разметка на обоих идёт
//! насквозь — там, где поиск пересечений отрезков порвал бы обе.
//!
//! Слой дорог берёт узлы одним значением — [`Junctions`]: оно владеет тремя
//! расчётами поверх узлов (базовые разрывы, краска узлов, разрывы ряда) и
//! пятью множествами разрывов, которые из них выходят.

use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use super::corners;
use super::drawn::Drawn;
use super::gores;
use super::gores::splitters::Splitter;
use super::is_carriageway;
use super::node_paint::{AsphaltBreaks, NodePaint, NodePaintStyle, PaintBreaks};
use super::pockets::{self, RowBreaks};
use super::{ROAD_COLOR, SIDEWALK_COLOR};
use crate::map::footprint::JOIN_EPSILON;
use qwe_osm::meshing::{Break, MeshBuilder};
use qwe_osm::model::is_row_participant;
use qwe_osm::network::RoadNodes;
use qwe_osm::network::StitchTarget;
use qwe_osm::network::node_key;
use qwe_osm::{MapData, RoadClass, RoadLine, RoadNodeKind};

/// Запас разрыва за краем поперечной улицы, м: линия кончается чуть раньше,
/// чем начинается перекрёсток, как стоп-линия перед ним.
pub const JUNCTION_MARGIN: f32 = 1.0;

/// Чья дорога прошла через узел, какой её вершиной и торец ли это её.
/// `inner` — узел не на вершине, а внутри отрезка `vertex..vertex + 1`: так
/// в чужую ось упирается стежок ([`with_stitches`]).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Visit {
    pub road: usize,
    pub vertex: usize,
    pub end: bool,
    pub inner: bool,
}

/// Общий узел участвующих дорог и все их проходы через него.
#[derive(PartialEq, Debug)]
pub(super) struct SharedNode {
    pub at: Vec2,
    pub visits: Vec<Visit>,
}

impl SharedNode {
    /// Перекрёсток: сошлись две дороги и больше, и это не шов — не два way
    /// торцами друг к другу (way разрезан по смене тега).
    pub fn is_junction(&self) -> bool {
        let mut distinct: Vec<usize> = self.visits.iter().map(|visit| visit.road).collect();
        distinct.sort_unstable();
        distinct.dedup();
        distinct.len() >= 2
            && !(distinct.len() == 2
                && self.visits.len() == 2
                && self.visits.iter().all(|visit| visit.end))
    }

    /// Все проходы — одной дорогой: её торец здесь — тупик, а прочие
    /// вершины — просто изломы. Такое [`Self::is_junction`] зовёт не
    /// перекрёстком — и не швом: правило узла живёт здесь и в `is_junction`,
    /// не у потребителя.
    pub(crate) fn is_one_road(&self) -> bool {
        self.visits
            .iter()
            .all(|visit| visit.road == self.visits[0].road)
    }
}

/// Узлы участвующих дорог по совпадению координат, в порядке ключа — от
/// порядка обхода `HashMap` не зависит ничего, что из них строится.
pub(super) fn shared_nodes(
    roads: &[impl std::borrow::Borrow<RoadLine>],
    participates: impl Fn(&RoadLine) -> bool,
) -> Vec<SharedNode> {
    let mut nodes: HashMap<(i32, i32), SharedNode> = HashMap::new();
    for (index, road) in roads.iter().enumerate() {
        let road = road.borrow();
        if !participates(road) || road.points.len() < 2 {
            continue;
        }
        let last = road.points.len() - 1;
        let closed = road.points[0] == road.points[last];
        for (vertex, &point) in road.points.iter().enumerate() {
            // вершина вне чисел — не узел: у всех таких вершин один ключ
            // (`node_key`), и их проходы из разных дорог складывались в один
            // «перекрёсток» с не-числовой точкой — его разрыв вычёркивал ряд машин
            // каждой дороги (то же правило, что у `RoadNodes::new` в модели)
            if !point.is_finite() {
                continue;
            }
            let end = !closed && (vertex == 0 || vertex == last);
            nodes
                .entry(node_key(point))
                .or_insert_with(|| SharedNode {
                    at: point,
                    visits: Vec::new(),
                })
                .visits
                .push(Visit {
                    road: index,
                    vertex,
                    end,
                    inner: false,
                });
        }
    }
    let mut nodes: Vec<((i32, i32), SharedNode)> = nodes.into_iter().collect();
    nodes.sort_unstable_by_key(|(key, _)| *key);
    nodes.into_iter().map(|(_, node)| node).collect()
}

/// Узлы [`shared_nodes`] более узкого круга участников — без второго обхода
/// точек: `nodes` найдены по участникам, среди которых все `participates`.
/// Совпадает с `shared_nodes(roads, participates)` бит в бит: проходы
/// остаются в порядке обхода, узел без проходов уходит, а его точка — та, что
/// положил первый оставшийся проход (при обходе заново узел завёл бы он).
pub(super) fn restrict(
    nodes: &[SharedNode],
    roads: &[impl std::borrow::Borrow<RoadLine>],
    participates: impl Fn(&RoadLine) -> bool,
) -> Vec<SharedNode> {
    nodes
        .iter()
        .filter_map(|node| {
            let visits: Vec<Visit> = node
                .visits
                .iter()
                .copied()
                .filter(|visit| participates(roads[visit.road].borrow()))
                .collect();
            let first = visits.first()?;
            Some(SharedNode {
                at: roads[first.road].borrow().points[first.vertex],
                visits,
            })
        })
        .collect()
}

/// Узлы участвующих дорог вместе со **стежками** (`network::stitches`):
/// торец, дотянутый до чужой оси, — такое же примыкание, как общая нода, только
/// OSM её не провёл. Узел стежка стоит на оси цели, в точке `targets[i][side]`;
/// цель проходит его внутри отрезка (`Visit::inner`), а своей ноды у торца
/// больше нет — он не тупик. `targets` короче дорог — у остальных стежков нет.
pub(super) fn with_stitches(
    roads: &[impl std::borrow::Borrow<RoadLine>],
    participates: impl Fn(&RoadLine) -> bool,
    targets: &[[Option<StitchTarget>; 2]],
) -> Vec<SharedNode> {
    stitch(
        shared_nodes(roads, &participates),
        roads,
        participates,
        targets,
    )
}

/// Стежки `targets` поверх уже найденных узлов `nodes` тех же участников
/// ([`with_stitches`]).
fn stitch(
    mut nodes: Vec<SharedNode>,
    roads: &[impl std::borrow::Borrow<RoadLine>],
    participates: impl Fn(&RoadLine) -> bool,
    targets: &[[Option<StitchTarget>; 2]],
) -> Vec<SharedNode> {
    let takes = |index: usize| {
        let road = roads[index].borrow();
        participates(road) && road.points.len() >= 2
    };
    let mut keys: HashMap<(i32, i32), usize> = nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node_key(node.at), index))
        .collect();
    // (дорога, вершина торца, точка торца)
    let mut stitched_ends: Vec<(usize, usize, Vec2)> = Vec::new();
    for (index, ends) in targets.iter().enumerate().take(roads.len()) {
        for (side, target) in ends.iter().enumerate() {
            let Some(target) = target else { continue };
            if !takes(index) || target.road >= roads.len() || !takes(target.road) {
                continue;
            }
            let own = &roads[index].borrow().points;
            let last = own.len() - 1;
            let vertex = if side == 0 { 0 } else { last };
            stitched_ends.push((index, vertex, own[vertex]));
            let points = &roads[target.road].borrow().points;
            let (a, b) = (target.segment, target.segment + 1);
            let tail = points.len() - 1;
            let closed = points[0] == points[tail];
            // точка стежка на вершине цели — обычный проход вершиной
            let onto = if node_key(target.at) == node_key(points[a]) {
                (a, false)
            } else if b < points.len() && node_key(target.at) == node_key(points[b]) {
                (b, false)
            } else {
                (a, true)
            };
            let slot = *keys.entry(node_key(target.at)).or_insert_with(|| {
                nodes.push(SharedNode {
                    at: target.at,
                    visits: Vec::new(),
                });
                nodes.len() - 1
            });
            let visits = &mut nodes[slot].visits;
            visits.push(Visit {
                road: index,
                vertex,
                end: true,
                inner: false,
            });
            let visit = Visit {
                road: target.road,
                vertex: onto.0,
                end: !closed && !onto.1 && (onto.0 == 0 || onto.0 == tail),
                inner: onto.1,
            };
            let known = visits.iter().any(|found| {
                found.road == visit.road
                    && found.vertex == visit.vertex
                    && found.inner == visit.inner
            });
            if !known {
                visits.push(visit);
            }
        }
    }
    // торец со стежком — не тупик: его проход своей нодой уходит
    for node in &mut nodes {
        node.visits.retain(|visit| {
            !stitched_ends.iter().any(|&(road, vertex, at)| {
                visit.road == road && visit.vertex == vertex && !visit.inner && node.at == at
            })
        });
    }
    nodes.retain(|node| !node.visits.is_empty());
    nodes.sort_by_key(|node| node_key(node.at));
    nodes
}

/// Разрывы разметки по дорогам: `breaks[i]` — у `roads[i]`, у дорог вне
/// участников пусто. `junctions` — сколько узлов оказались перекрёстками.
pub struct MarkingBreaks {
    pub breaks: Vec<Vec<Break>>,
    pub junctions: usize,
}

/// Разрывы по общим узлам участвующих дорог. Перекрёсток режет разметку
/// каждой из сошедшихся дорог на полуширину самой широкой из остальных плюс
/// [`JUNCTION_MARGIN`]; тупик — разрыв нулевой длины на торце; стык двух
/// торцов (way разрезан по смене тега) — не разрыв вовсе. Замкнутый way
/// (кольцо одним way) торцов не имеет.
///
/// Стежки (`targets`, [`with_stitches`]) — такие же узлы: торец, дотянутый до
/// чужой оси, рвётся у её кромки, а не у своей последней ноды.
///
/// Это разрывы **асфальта** — по ним гаснут колея и разделительные. Краска
/// рвётся по своим (`roads/node_paint.rs`): главная проходит узел, не теряя
/// линий, и она же снимает с главной эти разрывы, чтобы колея шла сквозь.
pub fn marking_breaks(
    roads: &[RoadLine],
    participates: impl Fn(&RoadLine) -> bool,
    targets: &[[Option<StitchTarget>; 2]],
) -> MarkingBreaks {
    breaks_over(&with_stitches(roads, participates, targets), roads)
}

/// Разрывы [`marking_breaks`] по готовым узлам — вылет по ширинам `roads`.
pub(super) fn breaks_over(nodes: &[SharedNode], roads: &[RoadLine]) -> MarkingBreaks {
    let mut breaks = vec![Vec::new(); roads.len()];
    let mut junctions = 0;
    for node in nodes {
        let SharedNode { at, visits } = node;
        let at = *at;
        if !node.is_junction() {
            // одна дорога: её торец — тупик, прочие вершины — просто изломы;
            // у шва двух way торцов нет вовсе
            if node.is_one_road() {
                for visit in visits.iter().filter(|visit| visit.end) {
                    breaks[visit.road].push(Break { at, reach: 0.0 });
                }
            }
            continue;
        }
        junctions += 1;
        for visit in visits {
            let widest_other = visits
                .iter()
                .filter(|other| other.road != visit.road)
                .map(|other| roads[other.road].width / 2.0)
                .fold(0.0_f32, f32::max);
            breaks[visit.road].push(Break {
                at,
                reach: widest_other + JUNCTION_MARGIN,
            });
        }
    }
    MarkingBreaks { breaks, junctions }
}

/// Узлы карты для слоя дорог — одно значение на три расчёта поверх общих
/// узлов: базовые разрывы ([`marking_breaks`]), краска узлов
/// ([`NodePaint`]) и разрывы ряда у бордюра (`pockets::row_breaks`).
///
/// **Пять множеств разрывов на дорогу, и слить их нельзя** — у каждого своя
/// семантика, и каждое потребитель получает **своим типом**, так что взять
/// чужое нельзя и по ошибке: база ([`Self::median_base`], `&[Vec<Break>]`) —
/// по ней открываются разделительные, её никто не переписывает; асфальт
/// ([`Self::asphalt`] → [`AsphaltBreaks`]) — база без разрывов ведущей узла,
/// колея идёт сквозь: заливка; краска ([`Self::paint`] → [`PaintBreaks`]:
/// `cut` — где линии рвутся, `solid` — где осевая сплошная у узла насквозь):
/// линии, стрелки, зебры разделительных; ряд ([`Self::row`] →
/// [`RowBreaks`]) — без стежков, но с проездами, клиньями и зебрами OSM: по
/// нему стоят карманы и машины. Три понятия «узел» —
/// `SharedNode::is_junction`, узел скругления (`corners`) и кластер краски
/// (`node_paint::Junction`) — тоже разные: в один модуль, но не в одно понятие.
pub struct Junctions {
    base: MarkingBreaks,
    paint: NodePaint,
    row: RowBreaks,
}

/// Что узлы насчитали — вложенное поле `RoadReport::junctions`, как
/// `DrawnStats` у подготовки; строку лога печатает `RoadReport`, как и прежде.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct JunctionCounts {
    /// Узлов, оказавшихся перекрёстками.
    pub count: usize,
    /// Кластеров сближенных узлов — из двух узлов и больше.
    pub clusters: usize,
    /// Узлов, где главная прошла насквозь.
    pub through: usize,
    /// Дорог, ведущих хоть один узел (колея сквозь).
    pub leading: usize,
    /// Зебры: все и из них по OSM.
    pub zebras: [usize; 2],
    pub stop_lines: usize,
    /// Карманы краски у торцов дорог.
    pub pockets: usize,
}

impl Junctions {
    /// Узлы по подготовленным дорогам `prepared` (стежки, клинья) и карте
    /// (дороги OSM — по ним ключи узлов и вылет базовых разрывов; точки
    /// дорог — переходы). `paved` — замощённые острова треугольников узлов
    /// (`corners::small_islands`), `style` — что краска кладёт на узлах.
    ///
    /// **Узлы обходятся один раз.** Участники ряда — всё, по чему ездят
    /// ([`is_row_participant`]), проезжие части среди них; узлы
    /// проезжих частей — те же узлы без прочих проходов ([`restrict`]), к ним
    /// стежки, и по ним и база, и краска. Краска прежде обходила дороги как
    /// рисуются, база — дороги карты; узлы у них одни и те же: подмены
    /// `Drawn` точек не трогают, а `is_carriageway` не смотрит ни ширину, ни
    /// класс переезда (он остаётся `Highway::Path`).
    pub fn new(
        prepared: &Drawn,
        map: &MapData,
        paved: &[Vec<Vec2>],
        style: NodePaintStyle,
    ) -> Self {
        let roads = map.roads.as_slice();
        let every = shared_nodes(roads, is_row_participant);
        let row = pockets::row_breaks_over(
            breaks_over(&every, roads),
            roads,
            prepared.nodes(),
            prepared.tapers(),
            &map.road_nodes,
        );
        let nodes = stitch(
            restrict(&every, roads, is_carriageway),
            roads,
            is_carriageway,
            &prepared.stitches().targets,
        );
        let base = breaks_over(&nodes, roads);
        let paint = NodePaint::new(prepared, &nodes, &base.breaks, map, paved, style);
        Self { base, paint, row }
    }

    /// Ведёт ли дорога хоть один узел — проходит его насквозь, и уступать ей
    /// некому (`node_paint::Junction::leading`); по индексу дороги карты.
    /// Ведущая кладётся после всех плеч узла (`roads::fill_order`): её колея
    /// идёт через узел, и примыкание шире неё не должно её закрыть.
    pub fn leading(&self) -> Vec<bool> {
        let mut leading = vec![false; self.base.breaks.len()];
        for junction in self.paint.junctions().iter() {
            for &road in &junction.leading {
                leading[road] = true;
            }
        }
        leading
    }

    /// Что узлы насчитали — вложенное поле `RoadReport::junctions`.
    pub fn counts(&self) -> JunctionCounts {
        let paint = self.paint.counts();
        JunctionCounts {
            count: self.base.junctions,
            clusters: paint.clusters,
            through: paint.through,
            leading: self.leading().into_iter().filter(|&lead| lead).count(),
            zebras: paint.zebras,
            stop_lines: paint.stop_lines,
            pockets: paint.pockets,
        }
    }

    /// Базовые разрывы асфальта, **не переписанные** краской узлов: по ним
    /// открываются разделительные — у перекрёстка, кто бы его ни вёл.
    pub fn median_base(&self) -> &[Vec<Break>] {
        &self.base.breaks
    }

    /// Разрывы асфальта — заливке улиц и её колее: база без разрывов ведущей
    /// узла, с островками по правилу ([`Self::add_splitters`]).
    pub fn asphalt(&self) -> AsphaltBreaks<'_> {
        self.paint.asphalt()
    }

    /// Разрывы краски — линиям, стрелкам и зебрам разделительных: где линии
    /// рвутся и где осевая сплошная насквозь.
    pub fn paint(&self) -> PaintBreaks<'_> {
        self.paint.lines()
    }

    /// Что краска кладёт на узлах — разрывы, карманы, зебры, стоп-линии и
    /// сами узлы-кластеры с их плечами и ведущими — представлениями:
    /// [`Self::asphalt`], [`Self::paint`], [`NodePaint::pockets`],
    /// [`NodePaint::marks`], [`NodePaint::junctions`].
    pub fn node_paint(&self) -> &NodePaint {
        &self.paint
    }

    /// Разрывы ряда у бордюра — карманы ленты и ряд машин.
    pub fn row(&self) -> &RowBreaks {
        &self.row
    }

    /// Островки по правилу на подходах к кольцам (`gores::splitters`): подход
    /// рвётся на их длину и краской, и колеей. Единственная правка снаружи —
    /// островки ставятся по осям ленты и кольцам, которых узлы не знают; база
    /// и ряд их не видят.
    pub(super) fn add_splitters(&mut self, splitters: &[Splitter]) {
        for splitter in splitters {
            self.paint.add_splitter(splitter.road, splitter.gap);
        }
    }
}

/// Шаг проб середины пары, м: проба внутри пустоты — это разделительная пары
/// (газон или асфальт с двойной сплошной), а не устье.
const MOUTH_MEDIAN_PROBE: f32 = 2.0;
/// Зазор между зеброй и остриём устья, м.
pub(super) const MOUTH_CROSSING_GAP: f32 = 0.5;

/// Устья (`gores::mouths`, R20): ленты проезжих частей такими, как они
/// нарисованы, — и всё, что делает пустоту между ними не устьем: замапленные
/// площади (дома, вода, зелень, стоянки, площадки, площади дорог), острова
/// колец, островки трёх узлов (их асфальт — `corners::small_islands`),
/// островки, уже найденные у колец и развилок, вершины дорожек и пробы
/// середин пар.
pub(super) fn mouths(
    map: &MapData,
    prepared: &Drawn,
    ribbon: &[std::borrow::Cow<'_, [Vec2]>],
    islands: &[Vec<Vec2>],
    ring_islands: &[&[Vec2]],
    gores: &gores::Gores,
    kerb_returns: &corners::KerbReturns,
) -> Vec<qwe_osm::shapes::Shape> {
    // Устье — там, где расходятся половины разделённой улицы, поэтому в
    // объединение идут односторонние проезжие части и те, что сходятся с ними
    // в узлах: всё полотно города втрое дороже, а дыры между двусторонними
    // улицами — кварталы или островки трёх узлов (`corners::small_islands`)
    let lanes = |index: usize| {
        let road = prepared.road(index);
        is_carriageway(road) && !road.carves_navmesh()
    };
    let mut chosen = vec![false; prepared.len()];
    for index in (0..prepared.len()).filter(|&index| lanes(index) && prepared.road(index).oneway) {
        chosen[index] = true;
        for point in &prepared.road(index).points {
            for &other in prepared.nodes().roads_at(*point) {
                chosen[other] |= lanes(other);
            }
        }
    }
    let carriageways: Vec<(&[Vec2], f32)> = (0..prepared.len())
        .filter(|&index| chosen[index])
        .map(|index| (ribbon[index].as_ref(), prepared.road(index).width))
        .collect();
    let gore_rings: Vec<Vec<Vec2>> = gores.outlines().map(qwe_osm::shapes::ring_of).collect();
    let taken: Vec<&[Vec2]> = [
        &map.buildings,
        &map.water,
        &map.parks,
        &map.woods,
        &map.grass,
        &map.sand,
        &map.parking,
        &map.pitches,
    ]
    .into_iter()
    .flatten()
    .map(|area| area.outer.as_slice())
    .chain(map.road_areas.iter().map(|area| area.outline.as_slice()))
    .chain(ring_islands.iter().copied())
    .chain(islands.iter().map(Vec::as_slice))
    .chain(gore_rings.iter().map(Vec::as_slice))
    .collect();
    let points: Vec<Vec2> =
        map.roads
            .iter()
            .filter(|road| road.class == RoadClass::Alley)
            .flat_map(|road| road.points.iter().copied())
            .chain(
                prepared.pairs().medians().iter().flat_map(|median| {
                    qwe_osm::along::densify(median.midline(), MOUTH_MEDIAN_PROBE)
                }),
            )
            .collect();
    // асфальт узлов, что ложится до лент: пустота, которую он уже замостил,
    // — просто асфальт перекрёстка, а не пустое устье; представлением
    // `KerbReturns::streets` — только слой улиц
    let paved: Vec<&[Vec2]> = kerb_returns.streets().outlines().collect();
    gores::mouths::mouths(&carriageways, &taken, &points, &paved)
}

/// Граней у круга разворотной площадки.
const TURNING_CIRCLE_SIDES: usize = 32;
/// Радиус разворотной площадки по отношению к полуширине дороги и его
/// пределы, м: легковой машине на развороте нужно метров шесть, мусоровозу —
/// десять, а площадка шире дороги, которая к ней ведёт, раза в два.
const TURNING_CIRCLE_SCALE: f32 = 2.2;
const TURNING_CIRCLE_RADIUS: std::ops::RangeInclusive<f32> = 6.0..=10.0;

/// Радиус разворотной площадки в тупике дороги шириной `width`, м.
pub(super) fn turning_radius(width: f32) -> f32 {
    (width / 2.0 * TURNING_CIRCLE_SCALE)
        .clamp(*TURNING_CIRCLE_RADIUS.start(), *TURNING_CIRCLE_RADIUS.end())
}

/// Разворотные площадки в тупиках (`highway=turning_circle`); тупик без
/// тега кончается круглым торцом ленты и так
pub(super) fn lay_turning_circles(
    map: &MapData,
    nodes: &RoadNodes,
    prepared: &Drawn,
    streets: &mut MeshBuilder,
    sidewalks: &mut MeshBuilder,
) -> usize {
    let mut turning_circles = 0;
    for node in &map.road_nodes {
        if node.kind != RoadNodeKind::TurningCircle || nodes.is_shared(node.pos) {
            continue;
        }
        let Some(index) = map.roads.iter().position(|road| {
            road.class == RoadClass::Street
                && !road.carves_navmesh()
                && [road.points.first(), road.points.last()]
                    .into_iter()
                    .flatten()
                    .any(|end| end.distance(node.pos) < JOIN_EPSILON)
        }) else {
            continue;
        };
        let road = prepared.road(index);
        let radius = turning_radius(road.width);
        let disc = |radius: f32| -> Vec<Vec2> {
            (0..TURNING_CIRCLE_SIDES)
                .map(|step| {
                    let angle = std::f32::consts::TAU * step as f32 / TURNING_CIRCLE_SIDES as f32;
                    node.pos + Vec2::from_angle(angle) * radius
                })
                .collect()
        };
        streets.push_convex(&disc(radius), ROAD_COLOR.to_linear());
        if let Some(sidewalk) = prepared.sidewalk_drawn(index) {
            sidewalks.push_convex(&disc(radius + sidewalk), SIDEWALK_COLOR.to_linear());
        }
        turning_circles += 1;
    }
    turning_circles
}

#[cfg(test)]
mod tests {
    use super::*;
    use qwe_osm::fixture::street;

    const NODE: Vec2 = Vec2::new(50.0, 50.0);

    fn breaks_of(roads: &[RoadLine]) -> MarkingBreaks {
        marking_breaks(roads, |road| road.width >= 8.0, &[])
    }

    fn at_node(breaks: &[Break], node: Vec2) -> Break {
        breaks
            .iter()
            .find(|found| found.at == node)
            .copied()
            .unwrap_or_else(|| panic!("no break at {node:?} in {breaks:?}"))
    }

    /// Вершина вне чисел — не узел: до правки такие вершины двух несмежных дорог
    /// склеивались в один «перекрёсток» с не-числовой точкой.
    #[test]
    fn a_vertex_outside_the_numbers_is_no_node() {
        let roads = [
            street(
                vec![Vec2::new(0.0, 0.0), Vec2::NAN, Vec2::new(100.0, 0.0)],
                8.0,
            ),
            street(
                vec![Vec2::new(0.0, 50.0), Vec2::NAN, Vec2::new(100.0, 50.0)],
                8.0,
            ),
        ];

        let nodes = shared_nodes(&roads, |_| true);
        assert!(nodes.iter().all(|node| node.at.is_finite()), "{nodes:?}");
        assert_eq!(nodes.len(), 4);

        let found = breaks_of(&roads);
        assert_eq!(found.junctions, 0);
        assert!(found.breaks.iter().flatten().all(|brk| brk.at.is_finite()));
    }

    fn across(x: f32, width: f32) -> RoadLine {
        street(
            vec![Vec2::new(0.0, x), Vec2::new(50.0, x), Vec2::new(100.0, x)],
            width,
        )
    }

    #[test]
    fn a_crossing_breaks_both_streets_by_the_other_half_width() {
        let wide = across(50.0, 16.0);
        let narrow = street(
            vec![Vec2::new(50.0, 0.0), NODE, Vec2::new(50.0, 100.0)],
            8.0,
        );
        let found = breaks_of(&[wide, narrow]);
        assert_eq!(found.junctions, 1);
        assert_eq!(
            at_node(&found.breaks[0], NODE).reach,
            4.0 + JUNCTION_MARGIN,
            "магистраль рвётся на полуширину жилой улицы"
        );
        assert_eq!(at_node(&found.breaks[1], NODE).reach, 8.0 + JUNCTION_MARGIN);
        // торцы обеих — тупики нулевой длины
        for breaks in &found.breaks {
            assert_eq!(breaks.len(), 3);
            assert_eq!(breaks.iter().filter(|found| found.reach == 0.0).count(), 2);
        }
    }

    #[test]
    fn a_t_junction_ends_the_side_street_and_cuts_the_through_one() {
        let through = across(50.0, 12.0);
        let side = street(vec![Vec2::new(50.0, 0.0), NODE], 8.0);
        let found = breaks_of(&[through, side]);
        assert_eq!(found.junctions, 1);
        assert_eq!(at_node(&found.breaks[0], NODE).reach, 4.0 + JUNCTION_MARGIN);
        assert_eq!(at_node(&found.breaks[1], NODE).reach, 6.0 + JUNCTION_MARGIN);
    }

    #[test]
    fn two_ways_meeting_end_to_end_are_one_road() {
        let first = street(vec![Vec2::ZERO, Vec2::new(50.0, 0.0)], 8.0);
        let second = street(vec![Vec2::new(50.0, 0.0), Vec2::new(100.0, 0.0)], 8.0);
        let found = breaks_of(&[first, second]);
        assert_eq!(found.junctions, 0);
        // у каждого way разрыв только на дальнем торце — стык не разрыв
        assert_eq!(
            found.breaks[0],
            vec![Break {
                at: Vec2::ZERO,
                reach: 0.0
            }]
        );
        assert_eq!(
            found.breaks[1],
            vec![Break {
                at: Vec2::new(100.0, 0.0),
                reach: 0.0
            }]
        );
    }

    #[test]
    fn a_third_way_at_the_seam_makes_it_a_junction() {
        let first = street(vec![Vec2::ZERO, Vec2::new(50.0, 0.0)], 8.0);
        let second = street(vec![Vec2::new(50.0, 0.0), Vec2::new(100.0, 0.0)], 8.0);
        let third = street(vec![Vec2::new(50.0, 0.0), Vec2::new(50.0, 100.0)], 10.0);
        let found = breaks_of(&[first, second, third]);
        assert_eq!(found.junctions, 1);
        assert_eq!(
            at_node(&found.breaks[0], Vec2::new(50.0, 0.0)).reach,
            5.0 + JUNCTION_MARGIN,
            "рвёт самая широкая из остальных"
        );
    }

    #[test]
    fn a_stitched_end_joins_the_street_it_was_stitched_to() {
        let through = across(50.0, 12.0);
        let side = street(vec![Vec2::new(40.0, 0.0), Vec2::new(40.0, 40.0)], 8.0);
        let at = Vec2::new(40.0, 50.0);
        let targets = [
            [None, None],
            [
                None,
                Some(StitchTarget {
                    road: 0,
                    segment: 0,
                    at,
                }),
            ],
        ];
        let found = marking_breaks(&[through, side], |road| road.width >= 8.0, &targets);
        assert_eq!(found.junctions, 1);
        assert_eq!(at_node(&found.breaks[0], at).reach, 4.0 + JUNCTION_MARGIN);
        assert_eq!(at_node(&found.breaks[1], at).reach, 6.0 + JUNCTION_MARGIN);
        assert_eq!(
            found.breaks[1]
                .iter()
                .filter(|found| found.reach == 0.0)
                .count(),
            1,
            "торец со стежком — не тупик: {:?}",
            found.breaks[1]
        );
    }

    /// Узел, заведённый проездом, после сужения круга стоит в точке первой
    /// оставшейся дороги — как если бы его завела она: две ноды OSM в одной
    /// клетке ключа (5 см) расходятся на сантиметр.
    #[test]
    fn a_restricted_node_takes_the_point_of_its_first_participant() {
        let drive = street(vec![Vec2::new(50.0, -30.0), Vec2::new(50.0, 0.01)], 5.0);
        let main = across(0.0, 12.0);
        let side = street(vec![Vec2::new(50.0, 0.0), Vec2::new(50.0, 40.0)], 8.0);
        let roads = [drive, main, side];
        let every = shared_nodes(&roads, |_| true);
        let wide = |road: &RoadLine| road.width >= 8.0;
        let restricted = restrict(&every, &roads, wide);
        assert_eq!(restricted, shared_nodes(&roads, wide));
        let node = restricted
            .iter()
            .find(|node| node.visits.len() == 2)
            .expect("узел двух улиц");
        assert_eq!(node.at, Vec2::new(50.0, 0.0));
        assert!(
            every
                .iter()
                .any(|node| node.at == Vec2::new(50.0, 0.01) && node.visits.len() == 3),
            "в общем обходе узел завёл проезд"
        );
    }

    #[test]
    fn a_service_road_does_not_break_the_street() {
        let main = across(50.0, 8.0);
        let drive = street(vec![Vec2::new(50.0, 0.0), NODE], 5.0);
        let found = breaks_of(&[main, drive]);
        assert_eq!(found.junctions, 0);
        assert!(found.breaks[0].iter().all(|found| found.reach == 0.0));
        assert!(
            found.breaks[1].is_empty(),
            "проезд не участник — разрывов у него нет"
        );
    }

    #[test]
    fn a_closed_ring_has_no_ends_and_its_entry_is_a_junction() {
        let ring = street(
            vec![
                Vec2::ZERO,
                Vec2::new(20.0, 0.0),
                Vec2::new(20.0, 20.0),
                Vec2::new(0.0, 20.0),
                Vec2::ZERO,
            ],
            12.0,
        );
        let entry = street(vec![Vec2::new(20.0, 50.0), Vec2::new(20.0, 20.0)], 8.0);
        let found = breaks_of(&[ring, entry]);
        assert_eq!(found.junctions, 1);
        assert!(
            found.breaks[0].iter().all(|found| found.reach > 0.0),
            "у замкнутого кольца нет тупиков: {:?}",
            found.breaks[0]
        );
        assert_eq!(
            at_node(&found.breaks[1], Vec2::new(20.0, 20.0)).reach,
            6.0 + JUNCTION_MARGIN
        );
    }

    #[test]
    fn a_bridge_without_a_shared_node_leaves_the_street_below_alone() {
        // мост через улицу: ленты пересекаются, ноды — нет
        let below = across(50.0, 12.0);
        let bridge = street(vec![Vec2::new(50.0, 0.0), Vec2::new(50.0, 100.0)], 12.0);
        let found = breaks_of(&[below, bridge]);
        assert_eq!(found.junctions, 0);
    }
}
