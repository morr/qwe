//! Дорожная сеть глазами отрисовки: общие узлы ways и **стежки** — отрезки,
//! которыми висячий торец дороги дотягивается до дороги, до которой OSM его
//! не довёл.
//!
//! Узел — квантованная точка ([`node_key`]): общая нода двух ways проецируется
//! в одну и ту же точку, и совпадения координат хватает. Тем же ключом узнают
//! узлы те, кто рисует по ним (`roads/junctions.rs`, `roads/corners.rs` игры).
//! Общий узел нужен сглаживанию — Chaikin его не срезает (`smooth::chaikin` крейта): на нём
//! кончается поперечная улица, и сдвинутая хордой сквозная дорога оставляла
//! бы торец поперечной висеть в метре от асфальта или торчать за него.
//!
//! **Стежок** — ответ на кривую разметку OSM. Проезд, нарисованный «до
//! тротуара», кончается в паре метров от улицы, в которую он на месте въезжает;
//! два куска одного проезда, разрезанные картографом, расходятся на метр вместо
//! общей ноды. На снимке там сплошной асфальт, у нас — полоса земли поперёк
//! дороги. Стежок — прямой отрезок от висячего торца до осевой ближайшей дороги
//! **впереди** этого торца, не дальше [`STITCH_MAX_GAP`] от её края.
//!
//! Только картинка: навмеш, двери, деревья и машины по-прежнему видят данные
//! OSM как есть (`RoadLine::points` не трогается, как и при сглаживании).
//!
//! Остальная сеть — в подмодулях: `streets` склеивает ways в улицы
//! ([`RoadNetwork`]), [`sections`] выводит по улице число полос и ширину —
//! единственный проход, который двигает модель, — [`pairs`] находит и
//! разводит половины разделённых улиц, [`rings`] вписывает в петли дуг
//! колец гладкую фигуру. Рисования здесь нет: оверлей сети поверх карты
//! лежит снаружи, в игре (`roads/network_overlay.rs`).
//!
//! Здесь же — правила луча узла, общие поиску клиньев и отрисовке: полоса
//! углов поворота ([`MIN_ANGLE`]..[`MAX_ANGLE`]), соосность двух плеч
//! ([`PASS_ALIGN`]) и радиус бордюра по классу дороги ([`road_radius`]).
//! Одно определение на двоих: поиск предсказывает, что закроет рисунок, и
//! потому читает те же числа, что и рисунок.

pub mod pairs;
pub mod rings;
pub mod sections;
mod streets;

use bevy_platform::collections::HashMap;
use glam::Vec2;

pub use self::streets::{MAX_BEND, arm_direction};
pub use self::streets::{RoadNetwork, Street, StreetWay};
use crate::along::up_to_endless;
use crate::grid::Grid;
use crate::model::{closest_on_segment, point_in_area, polyline_length, ring_bounds};
use crate::parallel::in_parallel;
use crate::{Highway, MapData, PolyArea, RoadClass, RoadLine};

/// Зазор между висячим торцом и **краем** дороги впереди, м, который стежок
/// ещё закрывает. Шесть метров — это тротуар с газоном между проездом и
/// улицей; дальше разрыв уже похож на задуманный тупик, а не на небрежность.
pub const STITCH_MAX_GAP: f32 = 6.0;
/// Косинус наибольшего угла между направлением торца и стежком: дорога сбоку
/// (параллельный проезд в трёх метрах) не цель — стежок вбок читается как
/// перемычка, которой на месте нет.
const STITCH_MIN_COS: f32 = 0.5;
/// Шаг проверки стежка на здания и воду, м.
const STITCH_PROBE_STEP: f32 = 1.0;
/// Сетка отрезков и препятствий, м.
const CELL: f32 = 32.0;
/// Торец меряет направление по звену не короче этого, м: слипшиеся точки OSM
/// дают случайное направление.
const MIN_TAIL: f32 = 0.5;

/// Угол между лучами узла, ниже которого скруглению не хватает места: дуга
/// вытягивается в длинный клин, и угол закрывается носом (`corners` игры). С
/// [`MAX_ANGLE`] — полоса поворота: только в ней узел краски считает угол
/// углом (`node_paint::is_corner` игры).
pub const MIN_ANGLE: f32 = 25.0 * std::f32::consts::PI / 180.0;
/// Угол между лучами узла, начиная с которого это продолжение дороги, а не
/// поворот. Скругление до `OBTUSE_MAX` (`corners` игры) кладёт там широкую кромку,
/// почти соосные плечи — дело клина сечений (`tapers.rs`), а тупой
/// продолжатель широкой растит устью встречные клинья.
pub const MAX_ANGLE: f32 = 155.0 * std::f32::consts::PI / 180.0;
/// Косинус, круче которого два плеча узла не лежат на одной прямой: 15°.
/// Мельче — дрожание оси OSM (эхо `SHARED_MAX_BEND` оси, `axis.rs` игры), круче —
/// поворот: двусторонняя улица узел насквозь не проходит, её линии рвутся
/// (`node_paint` игры; R22, Путейская), а стык с разницей ширин — не «одна дорога
/// продолжается», и сужающий клин на нём не кладётся (`tapers.rs`).
pub const PASS_ALIGN: f32 = 0.966;

/// Радиус бордюра угла по классу дороги, м; у пары берётся меньший. Между
/// проспектами (`trunk`…`secondary` и их съезды) — 10 м, с улицей
/// (`tertiary`, жилая, `unclassified`) — 6, с проездом, жилой зоной или
/// переездом через тротуар — 2.5, между пешеходными дорожками — 2.
pub const MAJOR_RADIUS: f32 = 10.0;
pub const STREET_RADIUS: f32 = 6.0;
pub const DRIVE_RADIUS: f32 = 2.5;
pub const PATH_RADIUS: f32 = 2.0;

/// Радиус бордюра дороги по её классу, м, — без ручки `Corner radius`. Им
/// клин у шва решает, прикрывает ли примыкание уступ (`tapers.rs`), а
/// скругления углов (`corners` игры) — какого радиуса дуга между двумя лучами.
pub fn road_radius(class: RoadClass, highway: Highway) -> f32 {
    if class == RoadClass::Alley {
        return PATH_RADIUS;
    }
    match highway {
        Highway::Motorway
        | Highway::Trunk
        | Highway::Primary
        | Highway::Secondary
        | Highway::MotorwayLink
        | Highway::TrunkLink
        | Highway::PrimaryLink
        | Highway::SecondaryLink => MAJOR_RADIUS,
        Highway::Tertiary
        | Highway::TertiaryLink
        | Highway::Residential
        | Highway::Unclassified => STREET_RADIUS,
        // жилая зона, проезд и переезд через тротуар (дорожка, нарисованная
        // асфальтом, — `network::driveway_crossings`)
        Highway::LivingStreet | Highway::Service | Highway::Path => DRIVE_RADIUS,
    }
}

/// Шаг квантования координат узла, м. Одна нода OSM даёт одну и ту же точку
/// на всех своих ways, квантование лишь страхует от округления.
const NODE_GRID: f32 = 0.05;

/// Ключ узла — квантованная точка. Один на всех, кто восстанавливает узлы
/// по совпадению координат: сеть ([`RoadNodes`]) и отрисовка по её узлам
/// (`roads/junctions.rs`, `roads/corners.rs` игры).
///
/// Точка вне мира чисел получает ключ `(i32::MIN, i32::MIN)` — свой: `as i32` от NaN
/// даёт нуль, и такой конец дороги сидел бы на клетке начала координат (центра окна)
/// общим узлом с настоящим узлом там. Конечная точка достигает этого ключа лишь за сто
/// тысяч километров от начала координат.
pub fn node_key(point: Vec2) -> (i32, i32) {
    if !point.is_finite() {
        return (i32::MIN, i32::MIN);
    }
    (
        (point.x / NODE_GRID).round() as i32,
        (point.y / NODE_GRID).round() as i32,
    )
}

/// Общие узлы дорог: через какие узлы прошли две дороги и больше и какие
/// именно. Ключ — квантованная точка ([`node_key`]).
///
/// Хранятся только общие узлы — их на город единицы тысяч против сотни тысяч
/// вершин, и собираются они сортировкой, а не картой по каждой вершине: карта
/// с вектором на вершину стоила десяток миллисекунд на каждую пересборку
/// дорог.
///
/// Там же — **соседство way'ев по узлу** ([`Self::next_way`]): какой way
/// продолжает каждый торец. Одно правило на всех, кто спрашивает «что за
/// торцом» (карманы, переливы зебр), — то же, что склеивает улицы.
///
/// **Не-число — не узел вовсе**: не попадает в `new`, `is_shared` / `roads_at`
/// отвечают «нет», `alias` / `insert` отказывают — иначе все битые торцы
/// сидят в одном ведре [`node_key`], и `Pairs::follow_moved_nodes` ведёт
/// дороги «общего узла» на NaN.
pub struct RoadNodes {
    shared: HashMap<(i32, i32), Vec<usize>>,
    /// `[начало, конец]` каждой дороги — [`Self::next_way`].
    next: Vec<[Option<(usize, bool)>; 2]>,
}

impl RoadNodes {
    pub fn new(roads: &[RoadLine]) -> Self {
        let mut visits: Vec<((i32, i32), usize)> = roads
            .iter()
            .enumerate()
            .filter(|(_, road)| road.points.len() >= 2)
            .flat_map(|(index, road)| {
                road.points
                    .iter()
                    .filter(|point| point.is_finite())
                    .map(move |&point| (node_key(point), index))
            })
            .collect();
        visits.sort_unstable();
        visits.dedup();
        let mut shared = HashMap::new();
        for run in visits.chunk_by(|a, b| a.0 == b.0) {
            if run.len() >= 2 {
                shared.insert(run[0].0, run.iter().map(|visit| visit.1).collect());
            }
        }
        Self {
            shared,
            next: streets::next_ways(roads),
        }
    }

    /// Way, продолжающий `road` за торцом `end` (`0` — первая точка, `1` —
    /// последняя), и идёт ли он навстречу (сходятся торцы одного имени):
    /// соосный — излом не круче [`MAX_BEND`], самая соосная пара узла, — того
    /// же класса и направления, как склеивает улицы [`RoadNetwork`], а без
    /// такого — продолжение через границу улиц
    /// ([`RoadNetwork::continuations`]). На Т-узле примыкающий way ничьё не
    /// продолжение; у кольца и замкнутого way торцов нет.
    pub fn next_way(&self, road: usize, end: usize) -> Option<(usize, bool)> {
        self.next.get(road).and_then(|ends| ends[end])
    }

    /// Через узел проходят две дороги и больше.
    pub fn is_shared(&self, point: Vec2) -> bool {
        point.is_finite() && self.shared.contains_key(&node_key(point))
    }

    /// Дороги общего узла по возрастанию индекса; у необщего — пусто.
    pub fn roads_at(&self, point: Vec2) -> &[usize] {
        if !point.is_finite() {
            return &[];
        }
        self.shared.get(&node_key(point)).map_or(&[], Vec::as_slice)
    }

    /// Узел `from` нарисован в `to` (разводка пар, `roads/axis.rs` игры): по
    /// вершине нарисованной оси он находится там же, где по точке OSM.
    pub fn alias(&mut self, from: Vec2, to: Vec2) {
        if !from.is_finite() || !to.is_finite() {
            return;
        }
        if let Some(roads) = self.shared.get(&node_key(from)).cloned() {
            self.shared.entry(node_key(to)).or_insert(roads);
        }
    }

    /// Нарисованный узел `at`, которого в OSM нет, — общий для `roads`:
    /// устье половины, разведённое с узла нечистого слияния на поперечную
    /// улицу (`merges::split_mouths`).
    pub fn insert(&mut self, at: Vec2, mut roads: Vec<usize>) {
        if !at.is_finite() {
            return;
        }
        roads.sort_unstable();
        roads.dedup();
        self.shared.insert(node_key(at), roads);
    }
}

/// Стежки по дорогам: `ends[i]` — точка, которую надо добавить перед началом и
/// после конца нарисованной осевой `roads[i]`, `targets[i]` — на чью ось он
/// пришит: дорога, отрезок её точек и ближайшая к стежку точка оси. По ним
/// стежок становится узлом краски (`roads/junctions.rs` игры).
pub struct Stitches {
    pub ends: Vec<[Option<Vec2>; 2]>,
    pub targets: Vec<[Option<StitchTarget>; 2]>,
    pub count: usize,
}

/// Куда пришит торец: дорога `road`, её отрезок `segment` (от точки
/// `segment` к следующей) и точка `at` на нём.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct StitchTarget {
    pub road: usize,
    pub segment: usize,
    pub at: Vec2,
}

impl Stitches {
    /// Осевая с пришитыми стежками.
    pub fn apply(&self, road: usize, path: &mut Vec<Vec2>) {
        let [start, end] = self.ends[road];
        if let Some(start) = start {
            path.insert(0, start);
        }
        if let Some(end) = end {
            path.push(end);
        }
    }

    pub fn touches(&self, road: usize) -> bool {
        self.ends[road].iter().any(Option::is_some)
    }
}

/// Может ли дорога участвовать в стежке — с любой стороны. Мост кончается
/// ровным срезом бордюра, арка приколота к стенам дома: их торцы на месте.
pub fn stitchable(road: &RoadLine) -> bool {
    !road.carves_navmesh() && road.points.len() >= 2
}

/// Продолжает ли `target` полотно дороги `own`. Улица — только улица: торец
/// проезда на пешеходной дорожке всё равно висит, песочная лента лежит под
/// асфальтом и асфальта не несёт (так и размечают: проезд «до тротуара», общая
/// нода с дорожкой вдоль проспекта). Дорожке годится любая дорога.
pub fn carries(own: &RoadLine, target: &RoadLine) -> bool {
    own.class == RoadClass::Alley || target.class == RoadClass::Street
}

/// Длина, до которой дорожка между торцами двух проездов — переезд через
/// тротуар, а не дорожка, м ([`driveway_crossings`]).
const CROSSING_MAX_LENGTH: f32 = 20.0;

/// Переезды через тротуар: короткие дорожки (`Alley`), оба торца которых —
/// **торцы** проездов или улиц. Так OSM размечает проезд, пересекающий
/// тротуар: кусок проезда, кусок `footway` поперёк тротуара, снова проезд, и
/// песочная лента под асфальтом рисовала полосу земли поперёк въезда (Тула,
/// ways 4175 → 4176 → 80 у проспекта Ленина). На месте там асфальт проезда.
///
/// Пешеходный переход через улицу сюда не попадает: его торцы — на
/// тротуарах-дорожках, а проезжую часть он пересекает серединой.
///
/// Возвращает индекс дорожки и ширину, с которой её рисовать, — у́жего из
/// двух проездов.
pub fn driveway_crossings(roads: &[RoadLine], nodes: &RoadNodes) -> Vec<(usize, f32)> {
    let street_end_at = |node: Vec2, own: usize| {
        nodes
            .roads_at(node)
            .iter()
            .filter(|&&other| other != own)
            .filter_map(|&other| {
                let road = &roads[other];
                let (first, last) = (road.points[0], road.points[road.points.len() - 1]);
                (road.class == RoadClass::Street
                    && !road.bridge
                    && first != last
                    && (node_key(first) == node_key(node) || node_key(last) == node_key(node)))
                .then_some(road.width)
            })
            .reduce(f32::min)
    };
    roads
        .iter()
        .enumerate()
        .filter(|(_, road)| road.class == RoadClass::Alley && stitchable(road))
        .filter_map(|(index, road)| {
            let (first, last) = (road.points[0], road.points[road.points.len() - 1]);
            if first == last || polyline_length(&road.points) > CROSSING_MAX_LENGTH {
                return None;
            }
            let width = street_end_at(first, index)?.min(street_end_at(last, index)?);
            Some((index, width))
        })
        .collect()
}

/// Стежки всех висячих торцов карты. `roads` — дороги **как рисуются**
/// (переезды уже асфальтом), `map` — ради зданий и воды, `sidewalk` — ширина
/// тротуара, который у дороги нарисован.
///
/// Зазор меряется до **внешнего края тротуара**, а не асфальта: нарисованный
/// тротуар — часть улицы, и проезд, размеченный «до тротуара-дорожки» в
/// десятке метров от оси проспекта, иначе упирался в песочную ленту за
/// тротуаром, а за ней снова шла улица (Тула, way 1309163271 у Первомайской).
pub fn stitches(
    roads: &[&RoadLine],
    map: &MapData,
    nodes: &RoadNodes,
    sidewalk: impl Fn(&RoadLine) -> Option<f32>,
) -> Stitches {
    let mut ends = vec![[None; 2]; roads.len()];
    let mut targets = vec![[None; 2]; roads.len()];
    let mut segments: Grid<(usize, usize)> = Grid::new(CELL);
    let mut widest = 0.0_f32;
    let drawn = DrawnEdges::new(roads, sidewalk);
    for (index, road) in roads.iter().enumerate() {
        if !stitchable(road) {
            continue;
        }
        let half = road.width / 2.0;
        widest = widest.max(drawn.edges[index]);
        // звено в бесконечность — битое: в сетку стыков не попадает
        for (segment, pair) in up_to_endless(&road.points).windows(2).enumerate() {
            segments.insert_segment(pair[0], pair[1], half, (index, segment));
        }
    }
    let obstacles = Obstacles::new(map);

    // поиск по дорогам в потоки (`parallel.rs`): дорога читает общие —
    // сетку звеньев, препятствия, узлы, кромки — и пишет только в свои
    // `ends`/`targets`; `widest` посчитан выше, порядок обхода сетки внутри
    // торца не зависит от чужих результатов. Раскладка по индексам даёт те
    // же векторы, серийный проход давал бы те же стежки.
    let indices: Vec<usize> = (0..roads.len()).collect();
    let found: Vec<[Option<(Vec2, StitchTarget)>; 2]> = in_parallel(&indices, |&index| {
        let road = roads[index];
        let mut found = [None; 2];
        if !stitchable(road) {
            return found;
        }
        let points = &road.points;
        if points[0] == points[points.len() - 1] {
            return found;
        }
        let last = points.len() - 1;
        for (side, end) in [points[0], points[last]].into_iter().enumerate() {
            // торец держится, если в узле есть другая дорога, годная в цель
            let held = nodes
                .roads_at(end)
                .iter()
                .any(|&other| other != index && carries(road, roads[other]));
            if held {
                continue;
            }
            // ближайшая к торцу точка не ближе `MIN_TAIL`, идя вглубь дороги
            let far_enough = |point: &&Vec2| point.distance(end) >= MIN_TAIL;
            let from = if side == 0 {
                points[1..].iter().find(far_enough)
            } else {
                points[..last].iter().rev().find(far_enough)
            };
            let Some(from) = from else {
                continue;
            };
            let heading = (end - *from).normalize();
            let reach = road.width / 2.0 + STITCH_MAX_GAP + widest;
            let stitch = stitch_end(&drawn, index, end, heading, reach, &segments, &obstacles);
            if let Some((point, target)) = stitch {
                found[side] = Some((point, target));
            }
        }
        found
    });
    let mut count = 0;
    for (index, [start, end]) in found.into_iter().enumerate() {
        ends[index] = [start.map(|(point, _)| point), end.map(|(point, _)| point)];
        targets[index] = [
            start.map(|(_, target)| target),
            end.map(|(_, target)| target),
        ];
        count += usize::from(start.is_some()) + usize::from(end.is_some());
    }
    Stitches {
        ends,
        targets,
        count,
    }
}

/// Дороги как они рисуются и внешний край нарисованной полосы у каждой —
/// полуширина асфальта плюс тротуар, если он у неё нарисован. Одним типом, а не
/// двумя срезами с общим индексом: зазор до цели меряется именно до этого края
/// (см. [`stitches`]), и лента с её тротуаром обязаны ходить по коду парой.
/// Не путать с `roads::drawn::Drawn` — подготовленными дорогами целиком:
/// здесь только кромки, которые меряют стежки.
struct DrawnEdges<'a, 'b> {
    roads: &'a [&'b RoadLine],
    /// По индексу дороги, м.
    edges: Vec<f32>,
}

impl<'a, 'b> DrawnEdges<'a, 'b> {
    fn new(roads: &'a [&'b RoadLine], sidewalk: impl Fn(&RoadLine) -> Option<f32>) -> Self {
        let edges = roads
            .iter()
            .map(|road| road.width / 2.0 + sidewalk(road).unwrap_or(0.0))
            .collect();
        Self { roads, edges }
    }
}

/// Куда дотянуть торец `end` дороги `own`, смотрящий по `heading`. `None` —
/// впереди ничего нет, торец уже лежит на чужой ленте или стежок прошёл бы
/// сквозь дом или воду.
fn stitch_end(
    drawn: &DrawnEdges,
    own: usize,
    end: Vec2,
    heading: Vec2,
    reach: f32,
    segments: &Grid<(usize, usize)>,
    obstacles: &Obstacles,
) -> Option<(Vec2, StitchTarget)> {
    let mut best: Option<(f32, Vec2, f32, StitchTarget)> = None;
    // `near_each`, а не `near`: отрезок, попавший в две ячейки, и раньше
    // проверялся дважды, а победителя выбирает строгое сравнение — порядок
    // обхода тот же самый (ячейки по возрастанию, внутри ячейки — порядок
    // вставки), так что выбор стыка не сдвинулся ни на один метр
    for &(road, segment) in segments.near_each(end - reach, end + reach) {
        let target = drawn.roads[road];
        if road == own || !carries(drawn.roads[own], target) {
            continue;
        }
        let half = target.width / 2.0;
        let (a, b) = (target.points[segment], target.points[segment + 1]);
        let nearest = closest_on_segment(end, a, b);
        let distance = nearest.distance(end);
        // торец уже на чужой ленте — зазора нет
        if distance <= half {
            return None;
        }
        // зазор — до внешнего края нарисованного тротуара цели
        let edge = drawn.edges[road];
        let mut consider = |gap: f32, point: Vec2| {
            if gap <= STITCH_MAX_GAP && best.is_none_or(|(known, ..)| gap < known) {
                let target = StitchTarget {
                    road,
                    segment,
                    at: closest_on_segment(point, a, b),
                };
                best = Some((gap, point, half, target));
            }
        };
        if (nearest - end).dot(heading) >= STITCH_MIN_COS * distance {
            consider(distance - edge, nearest);
        }
        // луч вперёд из торца: прямое продолжение дороги до осевой
        let along = b - a;
        let denominator = heading.perp_dot(along);
        if denominator.abs() > 1e-6 {
            let offset = a - end;
            let ahead = offset.perp_dot(along) / denominator;
            let at = offset.perp_dot(heading) / denominator;
            if ahead > 0.0 && (0.0..=1.0).contains(&at) {
                consider(ahead - edge, end + heading * ahead);
            }
        }
    }
    let (_, point, target_half, target) = best?;
    let direction = (point - end).normalize_or_zero();
    // Своя лента шире цели — торец отступает, чтобы полудиск не вылез за
    // дальний край цели.
    let pull = (drawn.roads[own].width / 2.0 - target_half).max(0.0);
    let stitched = point - direction * pull;
    let length = (stitched - end).dot(direction);
    if length <= 0.1 {
        return None;
    }
    let steps = (length / STITCH_PROBE_STEP).ceil() as usize;
    let blocked = (1..=steps)
        .any(|step| obstacles.covers(end + direction * (length * step as f32 / steps as f32)));
    (!blocked).then_some((stitched, target))
}

/// Здания и вода — через них стежок не идёт: проезд, упёртый в стену гаража,
/// кончается там по-настоящему.
struct Obstacles<'a> {
    areas: Vec<&'a PolyArea>,
    /// Номера из [`Self::areas`] по ячейкам их рамок — имя `areas` занято самим
    /// вектором, в который они индексируют.
    areas_by_cell: Grid<usize>,
}

impl<'a> Obstacles<'a> {
    fn new(map: &'a MapData) -> Self {
        let areas: Vec<&PolyArea> = map.buildings.iter().chain(&map.water).collect();
        let mut areas_by_cell = Grid::new(CELL);
        for (index, area) in areas.iter().enumerate() {
            let (min, max) = ring_bounds(&area.outer);
            areas_by_cell.insert(min, max, index);
        }
        Self {
            areas,
            areas_by_cell,
        }
    }

    fn covers(&self, point: Vec2) -> bool {
        self.areas_by_cell
            .at(point)
            .iter()
            .any(|&index| point_in_area(point, self.areas[index]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{building, street};

    fn stitched(roads: Vec<RoadLine>) -> Stitches {
        stitched_map(MapData {
            roads,
            ..Default::default()
        })
    }

    fn stitched_map(map: MapData) -> Stitches {
        let drawn: Vec<&RoadLine> = map.roads.iter().collect();
        stitches(&drawn, &map, &RoadNodes::new(&map.roads), |_| None)
    }

    fn footway(points: Vec<Vec2>) -> RoadLine {
        RoadLine {
            class: RoadClass::Alley,
            ..street(points, 3.5)
        }
    }

    #[test]
    fn a_footway_between_two_drive_ends_is_a_driveway_crossing() {
        // проезд, кусок `footway` поперёк тротуара, снова проезд
        let (near, far) = (Vec2::new(0.0, 10.0), Vec2::new(0.0, 20.0));
        let roads = vec![
            street(vec![Vec2::ZERO, near], 5.0),
            footway(vec![near, far]),
            street(vec![far, Vec2::new(0.0, 60.0)], 6.0),
            // тротуар вдоль улицы, через который идёт переезд
            footway(vec![
                Vec2::new(-30.0, 15.0),
                Vec2::new(0.0, 15.0),
                Vec2::new(30.0, 15.0),
            ]),
        ];
        let nodes = RoadNodes::new(&roads);
        assert_eq!(driveway_crossings(&roads, &nodes), vec![(1, 5.0)]);
    }

    #[test]
    fn a_crosswalk_between_two_pavements_stays_a_footway() {
        // переход: торцы на тротуарах-дорожках, улицу пересекает серединой
        let (south, middle, north) = (Vec2::new(0.0, -6.0), Vec2::ZERO, Vec2::new(0.0, 6.0));
        let roads = vec![
            street(
                vec![Vec2::new(-50.0, 0.0), middle, Vec2::new(50.0, 0.0)],
                8.0,
            ),
            footway(vec![south, middle, north]),
            footway(vec![Vec2::new(-50.0, -6.0), south, Vec2::new(50.0, -6.0)]),
            footway(vec![Vec2::new(-50.0, 6.0), north, Vec2::new(50.0, 6.0)]),
        ];
        let nodes = RoadNodes::new(&roads);
        assert!(driveway_crossings(&roads, &nodes).is_empty());
    }

    #[test]
    fn a_drive_stopping_short_of_the_street_reaches_its_centreline() {
        // улица по y = 0 шириной 8 м; проезд идёт к ней сверху и кончается в
        // трёх метрах от её края
        let avenue = street(vec![Vec2::new(-50.0, 0.0), Vec2::new(50.0, 0.0)], 8.0);
        let drive = street(vec![Vec2::new(0.0, 40.0), Vec2::new(0.0, 7.0)], 5.0);
        let found = stitched(vec![avenue, drive]);
        assert_eq!(found.count, 1);
        assert_eq!(found.ends[1][0], None);
        let end = found.ends[1][1].expect("drive stitched");
        assert!(end.distance(Vec2::ZERO) < 1e-3, "{end:?}");
    }

    #[test]
    fn a_drive_already_on_the_street_is_left_alone() {
        let avenue = street(vec![Vec2::new(-50.0, 0.0), Vec2::new(50.0, 0.0)], 8.0);
        let drive = street(vec![Vec2::new(0.0, 40.0), Vec2::new(0.0, 3.0)], 5.0);
        assert_eq!(stitched(vec![avenue, drive]).count, 0);
    }

    #[test]
    fn a_shared_node_is_not_a_loose_end() {
        let avenue = street(
            vec![
                Vec2::new(-50.0, 0.0),
                Vec2::new(0.0, 0.0),
                Vec2::new(50.0, 0.0),
            ],
            8.0,
        );
        let drive = street(vec![Vec2::new(0.0, 40.0), Vec2::ZERO], 5.0);
        let found = stitched(vec![avenue, drive]);
        // торцы проспекта висят, но впереди у них пусто
        assert_eq!(found.count, 0);
    }

    #[test]
    fn a_drive_ending_on_a_footway_still_reaches_the_street() {
        // вдоль проспекта тротуар-дорожка; проезд кончается на ней, в её ноде
        let avenue = street(vec![Vec2::new(-50.0, 0.0), Vec2::new(50.0, 0.0)], 8.0);
        let on_footway = Vec2::new(0.0, 8.0);
        let pavement = footway(vec![
            Vec2::new(-50.0, 8.0),
            on_footway,
            Vec2::new(50.0, 8.0),
        ]);
        let drive = street(vec![Vec2::new(0.0, 40.0), on_footway], 5.0);
        let found = stitched(vec![avenue, pavement, drive]);
        let end = found.ends[2][1].expect("drive stitched past the footway");
        assert!(end.distance(Vec2::ZERO) < 1e-3, "{end:?}");
    }

    #[test]
    fn a_drive_ending_past_the_sidewalk_reaches_the_street() {
        // Первомайская у way 1309163271: улица 12 м, тротуар 2.64 м, проезд
        // кончается в 13.4 м от оси — от асфальта 7.4 м, от тротуара 4.8 м
        let avenue = street(vec![Vec2::new(-50.0, 0.0), Vec2::new(50.0, 0.0)], 12.0);
        let drive = street(vec![Vec2::new(0.0, 40.0), Vec2::new(0.0, 13.4)], 5.0);
        let map = MapData {
            roads: vec![avenue, drive],
            ..Default::default()
        };
        let drawn: Vec<&RoadLine> = map.roads.iter().collect();
        let nodes = RoadNodes::new(&map.roads);
        assert_eq!(stitches(&drawn, &map, &nodes, |_| None).count, 0);
        let found = stitches(&drawn, &map, &nodes, |road| {
            (road.width >= 8.0).then_some(2.64)
        });
        let end = found.ends[1][1].expect("drive stitched across the sidewalk");
        assert!(end.distance(Vec2::ZERO) < 1e-3, "{end:?}");
    }

    #[test]
    fn a_far_dead_end_stays_a_dead_end() {
        let avenue = street(vec![Vec2::new(-50.0, 0.0), Vec2::new(50.0, 0.0)], 8.0);
        let drive = street(
            vec![
                Vec2::new(0.0, 40.0),
                Vec2::new(0.0, 4.0 + STITCH_MAX_GAP + 2.0),
            ],
            5.0,
        );
        assert_eq!(stitched(vec![avenue, drive]).count, 0);
    }

    #[test]
    fn a_parallel_road_beside_the_end_is_not_a_target() {
        // проезд кончается рядом с параллельной улицей — перемычки вбок нет
        let beside = street(vec![Vec2::new(6.0, -50.0), Vec2::new(6.0, 50.0)], 5.0);
        let drive = street(vec![Vec2::new(0.0, -40.0), Vec2::new(0.0, 0.0)], 5.0);
        assert_eq!(stitched(vec![beside, drive]).count, 0);
    }

    #[test]
    fn two_pieces_of_one_drive_close_the_gap_between_them() {
        let first = street(vec![Vec2::new(-40.0, 0.0), Vec2::new(-1.5, 0.0)], 5.0);
        let second = street(vec![Vec2::new(1.5, 0.0), Vec2::new(40.0, 0.0)], 5.0);
        let found = stitched(vec![first, second]);
        assert!(found.ends[0][1].is_some() && found.ends[1][0].is_some());
    }

    #[test]
    fn a_stitch_does_not_cut_through_a_building() {
        let avenue = street(vec![Vec2::new(-50.0, 0.0), Vec2::new(50.0, 0.0)], 8.0);
        let drive = street(vec![Vec2::new(0.0, 40.0), Vec2::new(0.0, 8.0)], 5.0);
        let shed = building(
            vec![
                Vec2::new(-3.0, 5.0),
                Vec2::new(3.0, 5.0),
                Vec2::new(3.0, 7.0),
                Vec2::new(-3.0, 7.0),
            ],
            Vec::new(),
        );
        let map = MapData {
            roads: vec![avenue, drive],
            buildings: vec![shed],
            ..Default::default()
        };
        assert_eq!(stitched_map(map).count, 0);
    }

    /// Т-узел: прямая улица продолжается прямо, примыкающий way — ничьё
    /// продолжение, хоть он и раньше по индексу; второй way прямой нарисован
    /// навстречу.
    #[test]
    fn the_next_way_at_a_tee_is_the_straight_one() {
        let roads = [
            street(vec![Vec2::ZERO, Vec2::new(100.0, 0.0)], 8.0),
            street(vec![Vec2::new(100.0, 0.0), Vec2::new(100.0, 100.0)], 8.0),
            street(vec![Vec2::new(200.0, 0.0), Vec2::new(100.0, 0.0)], 8.0),
        ];
        let nodes = RoadNodes::new(&roads);
        assert_eq!(nodes.next_way(0, 1), Some((2, true)));
        assert_eq!(nodes.next_way(2, 1), Some((0, true)));
        assert_eq!(nodes.next_way(1, 0), None);
        assert_eq!(nodes.next_way(0, 0), None, "висячий торец");
        assert_eq!(nodes.next_way(7, 0), None, "чужой индекс");
    }

    /// За границей улиц — тоже продолжение (`RoadNetwork::continuations`):
    /// жилая, переходящая в проезд, идёт дальше по ходу; прямой угол не
    /// продолжение ни в улице, ни через её границу.
    #[test]
    fn the_next_way_crosses_a_street_boundary_but_not_a_right_angle() {
        let mut service = street(vec![Vec2::new(100.0, 0.0), Vec2::new(200.0, 0.0)], 5.0);
        service.highway = crate::Highway::Service;
        let roads = [
            street(vec![Vec2::ZERO, Vec2::new(100.0, 0.0)], 8.0),
            service,
        ];
        let nodes = RoadNodes::new(&roads);
        assert_eq!(nodes.next_way(0, 1), Some((1, false)));
        assert_eq!(nodes.next_way(1, 0), Some((0, false)));
        let corner = [
            street(vec![Vec2::ZERO, Vec2::new(100.0, 0.0)], 8.0),
            street(vec![Vec2::new(100.0, 0.0), Vec2::new(100.0, 100.0)], 8.0),
        ];
        assert_eq!(RoadNodes::new(&corner).next_way(0, 1), None);
    }

    /// Торец, ушедший из мира чисел, никого не склеивает: луча у него нет
    /// (`arm_direction` отвечает `None`), и чужая дорога не становится его улицей.
    /// Ключ такой точки — свой, не клетка начала координат: настоящий узел в центре
    /// окна не оказывается общим с битым торцем.
    #[test]
    fn a_road_end_that_is_not_a_number_glues_no_street() {
        let nan = Vec2::splat(f32::NAN);
        let roads = [
            street(vec![Vec2::new(-50.0, 0.0), nan], 8.0),
            street(vec![nan, Vec2::new(50.0, 0.0)], 8.0),
            // настоящий узел в клетке начала координат
            street(vec![Vec2::ZERO, Vec2::new(50.0, 0.0)], 8.0),
            street(vec![Vec2::ZERO, Vec2::new(0.0, 50.0)], 8.0),
        ];
        assert_eq!(node_key(nan), (i32::MIN, i32::MIN));
        let nodes = RoadNodes::new(&roads);
        assert_eq!(nodes.roads_at(Vec2::ZERO), &[2, 3]);
        assert_eq!(nodes.next_way(0, 1), None);
        assert_eq!(nodes.next_way(1, 0), None);
    }

    /// Не-число — не узел вовсе: дороги с не-числовыми торцами оно не склеивает,
    /// переезд на битых торцах не начинается, `alias` / `insert` его не берут.
    #[test]
    fn a_point_that_is_not_a_number_is_no_node_at_all() {
        let (nan, far) = (Vec2::splat(f32::NAN), Vec2::new(30.0, 30.0));
        let roads = [
            street(vec![Vec2::new(-50.0, 0.0), nan], 8.0),
            street(vec![nan, Vec2::new(50.0, 0.0)], 8.0),
            street(vec![Vec2::ZERO, Vec2::new(50.0, 0.0)], 8.0),
            street(vec![Vec2::ZERO, Vec2::new(0.0, 50.0)], 8.0),
        ];
        let mut nodes = RoadNodes::new(&roads);
        assert!(nodes.roads_at(nan).is_empty());
        assert!(!nodes.is_shared(nan));
        let broken = [
            street(vec![Vec2::new(-50.0, 0.0), nan], 5.0),
            street(vec![nan, Vec2::new(0.0, 50.0)], 5.0),
            footway(vec![nan, nan]),
        ];
        assert!(driveway_crossings(&broken, &RoadNodes::new(&broken)).is_empty());
        nodes.alias(Vec2::ZERO, nan);
        nodes.alias(nan, far);
        nodes.insert(nan, vec![0, 1]);
        assert!(nodes.roads_at(nan).is_empty());
        assert!(nodes.roads_at(far).is_empty());
    }
}
