//! Площадка стоянки, дотянутая до дорог, — **полигонами, а не вершинами**.
//!
//! Контур `amenity=parking` в OSM рисуют по кромке мест, а въезжают на стоянку
//! с проезда в нескольких метрах от неё, и пустырь между ними на снимке —
//! тот же асфальт. Раньше край дотягивался повершинно (`Stretch::Lot` в
//! `pull_areas_to_roads`): каждая точка контура сама искала себе дорогу, и
//! соседние уезжали на разное расстояние. Выходили зубцы земли у торцов
//! проездов, иглы асфальта в сторону дальней дороги и незалитые клинья там,
//! где кольцо заходило само за себя, — отчёт автора по стоянке ТРЦ «Макси».
//!
//! Здесь то же самое сказано одной операцией: площадка и полотна дорог рядом с
//! ней **замыкаются** (офсет наружу на радиус и обратно внутрь), и всё, что
//! замыкание добавило **между площадкой и дорогой**, становится асфальтом.
//! Карман между торцами проездов, полоса вдоль объездной, угол у въезда —
//! один и тот же случай, и скругляется он сам. Зубцам взяться неоткуда: у
//! результата нет вершин, которые двигались бы порознь. Тонкая заливка —
//! воротник в углу между лентами, язык вдоль кромки — срезается открытием
//! целиком, до разбиения на куски: по кускам его не взять, он клеится к
//! честному (N9/N3, см. [`Around::grown`]).
//!
//! Само полотно дороги в контур **не входит** — кроме проезда, у которого
//! асфальт стоянки лёг по обе стороны ([`sandwiched`]): с дороги у кромки на
//! стоянку въезжают, и местам на ней не место, а проезд внутри площадки — её
//! же асфальт, и без него она распадалась бы на полосы, куда ряд не встаёт.

use bevy::math::Vec2;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::simplify::SimplifyShape;
use i_overlay::float::single::SingleFloatOverlay;
use i_overlay::mesh::float::outline::offset::OutlineOffset;
use i_overlay::mesh::float::style::{LineCap, LineJoin, OutlineStyle};

use super::{LANDUSE_OVERLAP, SIDEWALK_CELL};
use crate::map::grid::Grid;
use crate::map::osm::model::{
    AreaKind, FenceLine, LotKind, MapData, PolyArea, RoadClass, RoadLine, distance_to_area,
    distance_to_outline, distance_to_segment, point_in_area, point_in_polygon, ring_area,
    ring_bounds, signed_ring_area,
};
use crate::map::parallel::in_parallel;
use crate::map::shapes::{
    ARC, Contour, Shape, area_contours, contour_area, contour_bounds, point_in_shape, ring_of,
    shape_area, stroke,
};

/// Радиус замыкания, м: зазор между площадкой и полотном **уже двух радиусов**
/// заливается. Четырнадцать метров — это ряд мест с проездом (5.2 + 6) и
/// запас: полоса шире — уже своя площадка, а не пустырь у кромки. Карманы между
/// торцами проездов (у «Макси» — 12 м между полотнами) сюда попадают.
const CLOSING_RADIUS: f32 = 7.0;
/// То же для **большой** стоянки ([`is_big`]): объездная вокруг неё стоит в
/// 15–20 м от контура, и вся эта полоса на снимке — асфальт площадки.
const GROUND_CLOSING_RADIUS: f32 = 12.0;
/// С какой площади стоянка — **большая** ([`LotKind::Ground`]), м². Маленькая
/// кроет все ленты, что на неё заходят, и это верно: во дворе асфальт стоянки
/// и есть проезд. У большой сквозь площадку идёт настоящая дорога — с
/// односторонним движением, с кольцами на развязках, — и спрятанная под
/// асфальтом, она оставляет поле штриховки без единого ориентира
/// (`roads/lots.rs`). В Туле таких площадок десять, и дорога идёт сквозь одну —
/// стоянку ТРЦ «Макси», 8.3 га.
pub(crate) const GROUND_MIN_AREA: f32 = 8000.0;
/// Насколько звено улицы может разойтись с длинной стороной кармана
/// (`parking=street_side`), чтобы считаться улицей, вдоль которой он лежит, —
/// рад. С запасом: карман рисуют не строго по оси, а улица у него плавно гнётся.
const STREET_SIDE_ANGLE: f32 = std::f32::consts::FRAC_PI_6;
/// Шаг, которым полотно дороги режется на куски, м: кусок берётся в замыкание,
/// только если он рядом с площадкой, и длинная улица не тянет за собой асфальт
/// на весь свой way.
const ROAD_PIECE: f32 = 3.0;
/// Насколько близко вершина добавленного куска к контуру площадки или к
/// полотну дороги, чтобы считаться **касающейся** его, м.
const TOUCH: f32 = 0.25;
/// Длина ребра, которым добавленный асфальт примыкает к стоянке (или к её
/// проезду), м: касание в одной точке — не примыкание. Замыкание скругляет
/// внутренний угол, где проезд входит в стоянку, серпиком; открытие оставляет
/// от него один вписанный круг, касающийся стоянки и проезда (Тула, стоянка
/// 1507928020 у улицы Демонстрации). Кусок держится ребром — а ребро не
/// короче [`strip_thickness`] самого куска ([`holds_by_an_edge`]).
const CONTACT_MIN: f32 = 1.0;
/// Насколько ребро может отстоять от контура, чтобы считаться лежащим на
/// нём, м: офсет возвращён «туда-обратно», и совпадение — с точностью
/// булевой операции. Круг радиусом 1.125 м отходит от касательной на столько
/// уже через 0.33 м.
const CONTACT_EPS: f32 = 0.05;
/// Насколько стоянка может заходить под проезжую часть, чтобы её отодвинули
/// (в метрах и в долях толщины): контур, лежащий в основном на полотне, —
/// это полоса, размеченная прямо на дороге, её не трогают.
const RETREAT_MAX: f32 = 2.5;
const RETREAT_SHARE: f32 = 0.5;
/// Какая доля периметра должна лежать под полотном, чтобы стоянку увести:
/// один кончик полосы под более широкой секцией улицы — не повод сдвигать
/// весь контур на сто метров в дома (Тула, стоянка 1507928019).
const RETREAT_EDGE: f32 = 0.25;
/// Сколько дорог подряд могут отодвинуть стоянку: у угловой их две.
const RETREAT_ROUNDS: usize = 2;
/// Насколько в сторону от кромки полотна ставится проба «лежит ли тут асфальт
/// стоянки» ([`sandwiched`]), м.
const BESIDE: f32 = 0.4;
/// Кусок мельче этого, м², — шум офсета, а не асфальт.
const MIN_PIECE_AREA: f32 = 1.0;
/// Дом мельче этого пятна, м², стоянку не останавливает: будка кассы посреди
/// площадки (Тула, 1435094568, 6 × 7 м) сама стоит на этом асфальте, а у
/// магазина (764017758, 36 × 51 м) за стеной чужой двор.
const KEEP_BUILDING_AREA: f32 = 100.0;
/// Полуширина полосы, которой забор вырезается из добавленного асфальта, м.
/// Шире [`TOUCH`] с запасом: кусок по ту сторону ограды, лежащей по кромке
/// площадки, обязан перестать её касаться.
const FENCE_HALF: f32 = 0.75;
/// Полуширина полосы, которая должна уместиться в остатке куска, урезанного
/// препятствием, — иначе остаток не асфальт, а щель между препятствиями, м.
/// Столько же, сколько у полосы забора: остаток уже самой ограды — её обрезок
/// (Тула, стоянка 441737398: клин в кармане забора у торца, 1.8 м²).
const REMNANT_HALF_WIDTH: f32 = FENCE_HALF;
/// Полоса, которая должна влезть в добавленный кусок, чтобы тот был асфальтом,
/// а не воротником или языком замыкания вдоль кромки, м: полуширина открытия.
/// Воротник у устья (N9) был 2.3 м у основания и клинил на нет к кончику,
/// язык у торца (N3) — 1.1 м; честная полоса между площадкой и дорогой
/// наливается от 2.5 м. В полтора раза больше [`REMNANT_HALF_WIDTH`]:
/// воротник шире обрезка у препятствий — он тянется вдоль кромки на метры, и
/// оглядеть его надо строже.
const THIN_FILL_HALF_WIDTH: f32 = 1.125;
/// Сколько препятствие должно откусить от куска, чтобы тот считался
/// урезанным, м². Не [`MIN_PIECE_AREA`]: клин у 441737398 был мал с самого
/// начала (2 м²), и забор снял с него всего 0.2 м².
const CUT_AREA: f32 = 0.1;
/// Отмостка: на сколько асфальт стоянки не доходит до стены **любого** дома, м.
/// Контур в OSM сплошь и рядом рисуют внахлёст с домом или впритык к нему, а
/// замыкание затягивает и щель между ними, — и площадка лезла под стену, места
/// вставали в дом (отчёт автора: зелёный корпус и будка кассы у «Макси»).
const BUILDING_APRON: f32 = 1.0;
/// Обрезок площадки мельче этого, м², оставшийся после вычитания домов, —
/// не стоянка.
const MIN_LOT_PART: f32 = 30.0;

type Rings = (Vec<Vec2>, Vec<Vec<Vec2>>);

/// Звено полотна: отрезок оси и расстояние от неё до внешнего края
/// нарисованного — у проезжей части вместе с тротуаром.
#[derive(Clone, Copy)]
struct RoadLink {
    from: Vec2,
    to: Vec2,
    reach: f32,
    /// Край проезжей части без тротуара: до него дотягивается карман
    /// (`parking=street_side`) — он врезан в тротуар, а не стоит за ним.
    kerb: f32,
    /// Проезд без тротуара: его асфальт — тот же, что у площадки, и кусок,
    /// примкнувший к нему, примкнул к стоянке ([`paved`]).
    drive: bool,
}

/// Кусок полотна рядом с площадкой: ломаная, её ширина и проезд ли это.
struct RoadPiece {
    path: Vec<Vec2>,
    width: f32,
    drive: bool,
}

/// Всё вокруг стоянок, что нужно проходу, — собранное один раз на карту.
struct Around<'a> {
    links: Vec<RoadLink>,
    road_grid: Grid<usize>,
    keep: Vec<&'a PolyArea>,
    keep_grid: Grid<usize>,
    /// Все дома, и мелкие тоже: под стену не лезет ничей асфальт
    /// ([`BUILDING_APRON`]).
    buildings: &'a [PolyArea],
    building_grid: Grid<usize>,
    fences: Vec<(Vec2, Vec2)>,
    fence_grid: Grid<usize>,
}

/// Контекст прохода мощения: всё, что проход читает, — ссылками, и
/// единственное, что он пишет, — стоянки. Узкий проход не получает
/// `&mut MapData` целиком: список полей и есть договор с картой — чего здесь
/// нет, того проход не касается, — и тест строит его руками, без карты.
/// `MapData` нужен только мосту [`PaveLotsCtx::of`].
pub(super) struct PaveLotsCtx<'a> {
    roads: &'a [RoadLine],
    buildings: &'a [PolyArea],
    parks: &'a [PolyArea],
    woods: &'a [PolyArea],
    grass: &'a [PolyArea],
    sand: &'a [PolyArea],
    water: &'a [PolyArea],
    fences: &'a [FenceLine],
    parking: &'a mut Vec<PolyArea>,
}

impl<'a> PaveLotsCtx<'a> {
    /// Собрать контекст с карты — мост между швом и его вызывающим.
    pub(super) fn of(map: &'a mut MapData) -> Self {
        let MapData {
            roads,
            buildings,
            parks,
            woods,
            grass,
            sand,
            water,
            fences,
            parking,
            ..
        } = map;
        Self {
            roads,
            buildings,
            parks,
            woods,
            grass,
            sand,
            water,
            fences,
            parking,
        }
    }
}

/// Что проход сделал со стоянками карты — два разных события, и счёт им
/// раздельный: [`PavedLots::grown`] — площадка дотянулась до дороги
/// ([`Around::grown`]), [`PavedLots::trimmed`] — дотягиваться было не до чего, и
/// площадку тронула одна отмостка ([`BUILDING_APRON`]): отступила от стены, а то
/// и распалась надвое об дом поперёк себя.
/// `Debug` и `PartialEq` — ради тестов прохода: они сверяют **оба** числа разом,
/// а не одно из двух, иначе разделение счёта нечем было бы удержать.
#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct PavedLots {
    pub grown: usize,
    pub trimmed: usize,
}

/// Площадка, какой её пересчитал проход, и от чего она изменилась.
struct Paved {
    /// Дотянулась ли она до дороги. `false` — тронула только отмостка.
    grown: bool,
    /// Части: одна, если дом её не разрезал.
    parts: Vec<Rings>,
}

/// Дотянуть все стоянки до дорог — по контексту [`PaveLotsCtx`], а не по карте
/// целиком. Возвращает, скольких площадок это коснулось, по событиям
/// ([`PavedLots`]). Заодно решается, какая стоянка большая
/// ([`LotKind::Ground`]): по замощённому контуру, тому, что рисуется.
///
/// Площадки друг от друга не зависят и считаются **по потокам**: на каждую
/// уходит с полдюжины булевых операций `i_overlay`, у которых цена — не
/// геометрия, а сам вызов (≈ 0.3 мс на площадке в четыре вершины), и на 349
/// площадках Тулы это полсекунды в один поток. Результаты — в порядке
/// площадок ([`in_parallel`]), так что от числа потоков ничего не зависит.
pub(super) fn pave_lots(ctx: PaveLotsCtx<'_>) -> PavedLots {
    let around = Around::of(&ctx);
    // отступ пишется в стоянку до мощения: мощение возвращает `None`, когда
    // менять больше нечего, и сдвиг нельзя доверить его результату
    for lot in ctx.parking.iter_mut() {
        *lot = around.retreated(lot);
    }
    let results: Vec<Option<Paved>> = in_parallel(&*ctx.parking, |lot| around.paved(lot));

    let mut paved = PavedLots::default();
    // дом поперёк площадки режет её надвое: первая часть остаётся на месте
    // площадки, остальные встают в конец списка такими же стоянками
    let mut parts: Vec<PolyArea> = Vec::new();
    for (lot, result) in ctx.parking.iter_mut().zip(results) {
        let Some(Paved {
            grown,
            parts: rings,
        }) = result
        else {
            continue;
        };
        if grown {
            paved.grown += 1;
        } else {
            paved.trimmed += 1;
        }
        let mut rings = rings.into_iter();
        let Some((outer, holes)) = rings.next() else {
            continue;
        };
        lot.outer = outer;
        lot.holes = holes;
        parts.extend(rings.map(|(outer, holes)| PolyArea {
            outer,
            holes,
            ..lot.clone()
        }));
    }
    ctx.parking.extend(parts);
    for lot in ctx.parking.iter_mut() {
        lot.kind = AreaKind::Parking(settled_kind(lot));
    }
    paved
}

/// Вид стоянки после мощения: карман вдоль улицы остаётся карманом, прочие —
/// большая или нет по замощённому контуру. Часть площадки, разрезанной домом,
/// судится по себе.
fn settled_kind(lot: &PolyArea) -> LotKind {
    match lot.kind {
        AreaKind::Parking(LotKind::Kerbside) => LotKind::Kerbside,
        _ if is_big(&lot.outer) => LotKind::Ground,
        _ => LotKind::Yard,
    }
}

/// Площадь кольца от [`GROUND_MIN_AREA`]. До мощения по ней выбирается радиус
/// замыкания, после — вид ([`settled_kind`]).
fn is_big(ring: &[Vec2]) -> bool {
    signed_ring_area(ring).abs() >= GROUND_MIN_AREA
}

impl<'a> Around<'a> {
    fn of(ctx: &PaveLotsCtx<'a>) -> Self {
        // дорожки не в счёт: асфальт стоянки сходится с асфальтом, а тропинка
        // вдоль кромки — не то, с чего на неё въезжают
        let links: Vec<RoadLink> = ctx
            .roads
            .iter()
            .filter(|road| road.class == RoadClass::Street && !road.bridge && !road.passage)
            .flat_map(|road| {
                // край по карте: тротуар — только тот, что рисуется
                // (`sidewalk=separate|no` его не дают), как у дотягивания кварталов
                let reach = road.sidewalk().mapped_edge(road.width / 2.0);
                let drive = !road.is_carriageway();
                road.points.windows(2).map(move |pair| RoadLink {
                    from: pair[0],
                    to: pair[1],
                    reach,
                    kerb: road.width / 2.0,
                    drive,
                })
            })
            .collect();
        let mut road_grid: Grid<usize> = Grid::new(SIDEWALK_CELL);
        for (index, link) in links.iter().enumerate() {
            let pad = link.reach + 2.0 * GROUND_CLOSING_RADIUS;
            road_grid.insert_segment(link.from, link.to, pad, index);
        }

        let keep: Vec<&PolyArea> = ctx
            .buildings
            .iter()
            .filter(|area| ring_area(&area.outer) >= KEEP_BUILDING_AREA)
            .chain(
                [ctx.parks, ctx.woods, ctx.grass, ctx.sand, ctx.water]
                    .into_iter()
                    .flatten(),
            )
            .collect();
        let mut keep_grid: Grid<usize> = Grid::new(SIDEWALK_CELL);
        for (index, area) in keep.iter().enumerate() {
            let (low, high) = ring_bounds(&area.outer);
            keep_grid.insert(low, high, index);
        }
        let mut building_grid: Grid<usize> = Grid::new(SIDEWALK_CELL);
        for (index, area) in ctx.buildings.iter().enumerate() {
            let (low, high) = ring_bounds(&area.outer);
            building_grid.insert(low - BUILDING_APRON, high + BUILDING_APRON, index);
        }
        let fences: Vec<(Vec2, Vec2)> = ctx
            .fences
            .iter()
            .flat_map(|fence| fence.points.windows(2).map(|pair| (pair[0], pair[1])))
            .collect();
        let mut fence_grid: Grid<usize> = Grid::new(SIDEWALK_CELL);
        for (index, (from, to)) in fences.iter().enumerate() {
            fence_grid.insert_segment(*from, *to, FENCE_HALF, index);
        }
        Self {
            links,
            road_grid,
            keep,
            keep_grid,
            buildings: ctx.buildings,
            building_grid,
            fences,
            fence_grid,
        }
    }

    /// Площадка, какой она рисуется: дотянутая до дорог ([`Around::grown`]) и
    /// отступившая от домов на [`BUILDING_APRON`]. Частей бывает несколько —
    /// дом поперёк площадки режет её; `None` — ничего не изменилось.
    ///
    /// Оба события считаются порознь ([`PavedLots`]), и второе бывает без
    /// первого: дотягиваться не до чего, а отмостка всё равно отрезала от
    /// площадки кусок.
    /// Стоянка, отодвинутая с проезжей части: контур, который маппер вёл по
    /// реальному бордюру, а полотно по числу полос вышло шире, лежал на
    /// полосе (Тула, стоянка 1507928020 у улицы Демонстрации — 1.25 м по всей
    /// длине). Уходит **весь** и только от дороги, на глубину самого глубокого
    /// захода: подрезать нельзя — у полосы в один ряд остаётся меньше глубины
    /// места, и ряд пропадает; тянуть вершины по одной нельзя — кольцо
    /// перестаёт быть гладким. Тротуар под стоянкой остаётся: так лежит
    /// четверть контуров всех стоянок. Лежащая на полотне больше
    /// [`RETREAT_SHARE`] своей толщины не трогается: это полоса, размеченная
    /// прямо на дороге.
    fn retreated(&self, lot: &PolyArea) -> PolyArea {
        let mut shifted = lot.clone();
        let ring = &lot.outer;
        let thickness = strip_thickness(&lot.outer);
        let centre = ring.iter().copied().sum::<Vec2>() / ring.len() as f32;
        for _ in 0..RETREAT_ROUNDS {
            let Some((by, normal)) = self.retreat_of(&shifted, centre, thickness * RETREAT_SHARE)
            else {
                break;
            };
            shifted.outer.iter_mut().for_each(|p| *p += by * normal);
        }
        shifted
    }

    /// Глубина захода под проезжую часть и нормаль её оси, направленная от
    /// дороги к стоянке. `None` — захода нет, он больше `limit` или под
    /// полотном лежит только кончик контура (меньше [`RETREAT_EDGE`] периметра).
    fn retreat_of(&self, lot: &PolyArea, centre: Vec2, limit: f32) -> Option<(f32, Vec2)> {
        let (low, high) = ring_bounds(&lot.outer);
        let streets = self
            .road_grid
            .near(low, high)
            .into_iter()
            .map(|index| self.links[index])
            .filter(|link| !link.drive)
            .collect::<Vec<_>>();
        let under = |point: &Vec2| {
            streets
                .iter()
                .filter_map(|link| {
                    let depth = link.kerb - distance_to_segment(*point, link.from, link.to);
                    (depth > TOUCH && depth <= limit && depth <= RETREAT_MAX).then(|| {
                        let mut normal = (link.to - link.from).perp().normalize_or_zero();
                        if (centre - link.from).dot(normal) < 0.0 {
                            normal = -normal;
                        }
                        (depth, normal)
                    })
                })
                .max_by(|left, right| left.0.total_cmp(&right.0))
        };
        let depths: Vec<Option<(f32, Vec2)>> = lot.outer.iter().map(&under).collect();
        // ребро лежит на полотне, когда под кромкой оба его конца — каждый
        // под своим звеном улицы
        let on_road = (0..lot.outer.len())
            .filter_map(|index| {
                let next = (index + 1) % depths.len();
                let (Some(head), Some(tail)) = (depths[index], depths[next]) else {
                    return None;
                };
                let deeper = if head.0 >= tail.0 { head } else { tail };
                Some((lot.outer[index].distance(lot.outer[next]), deeper))
            })
            .collect::<Vec<_>>();
        let perimeter: f32 = lot
            .outer
            .iter()
            .enumerate()
            .map(|(index, point)| point.distance(lot.outer[(index + 1) % depths.len()]))
            .sum();
        let covered: f32 = on_road.iter().map(|(length, _)| *length).sum();
        (covered >= RETREAT_EDGE * perimeter).then(|| {
            on_road
                .into_iter()
                .map(|(_, worst)| worst)
                .max_by(|left, right| left.0.total_cmp(&right.0))
        })?
    }

    fn paved(&self, lot: &PolyArea) -> Option<Paved> {
        let grown = self.grown(lot);
        let shape: Shape = grown.clone().unwrap_or_else(|| area_contours(lot));
        let walls = self.walls(&shape);
        if walls.is_empty() {
            return grown.map(only_grown);
        }
        let before = shape_area(&shape) - holes_area(&shape);
        let mut parts: Vec<Shape> = vec![shape]
            .overlay(&walls, OverlayRule::Difference, FillRule::NonZero)
            .into_iter()
            .filter(|part| shape_area(part) >= MIN_LOT_PART)
            .collect();
        // стена рядом, но асфальта не задела — площадка та же, что была
        let after: f32 = parts
            .iter()
            .map(|part| shape_area(part) - holes_area(part))
            .sum();
        if parts.is_empty() || (grown.is_none() && (before - after).abs() < MIN_PIECE_AREA) {
            return grown.map(only_grown);
        }
        parts.sort_by(|left, right| shape_area(right).total_cmp(&shape_area(left)));
        Some(Paved {
            grown: grown.is_some(),
            parts: parts.into_iter().map(rings_of).collect(),
        })
    }

    /// Дома у площадки, раздутые на отмостку, — одной фигурой на вычитание.
    /// Пусто, если ни один к ней не подходит.
    fn walls(&self, shape: &Shape) -> Vec<Shape> {
        let Some((low, high)) = shape.first().map(contour_bounds) else {
            return Vec::new();
        };
        let rings: Vec<Vec<Vec2>> = shape.iter().map(ring_of).collect();
        let contours: Vec<Contour> = self
            .building_grid
            .near(low, high)
            .into_iter()
            .map(|index| &self.buildings[index])
            .filter(|building| {
                let (area_low, area_high) = ring_bounds(&building.outer);
                area_low.cmple(high + BUILDING_APRON).all()
                    && area_high.cmpge(low - BUILDING_APRON).all()
                    && comes_near(&rings, building)
            })
            .flat_map(area_contours)
            .collect();
        if contours.is_empty() {
            return Vec::new();
        }
        contours
            .simplify_shape(FillRule::NonZero)
            .outline(&OutlineStyle::new(BUILDING_APRON).line_join(LineJoin::Round(ARC)))
    }

    /// Контур площадки вместе с асфальтом, добавленным между ней и дорогами;
    /// `None` — добавлять нечего.
    fn grown(&self, lot: &PolyArea) -> Option<Shape> {
        let street_side = lot.kind == AreaKind::Parking(LotKind::Kerbside);
        let radius = if is_big(&lot.outer) {
            GROUND_CLOSING_RADIUS
        } else {
            CLOSING_RADIUS
        };
        let (low, high) = ring_bounds(&lot.outer);
        // у кармана полотно — без тротуара: замыкание затягивает полосу
        // тротуара между ним и бордюром, и карман врезается в тротуар. Только у
        // улицы, вдоль которой он лежит: поперечная в радиусе замыкания
        // остаётся с тротуаром, и угол у перехода асфальтом не заливается
        let owned: Vec<RoadLink> = self
            .road_grid
            .near(low, high)
            .into_iter()
            .map(|index| {
                let link = self.links[index];
                let kerbside = street_side && runs_along(lot, &link);
                RoadLink {
                    reach: if kerbside { link.kerb } else { link.reach },
                    ..link
                }
            })
            .collect();
        let links: Vec<&RoadLink> = owned.iter().collect();
        let pieces = road_pieces(lot, &links, 2.0 * radius);
        if pieces.is_empty() {
            return None;
        }
        let lot_contours = area_contours(lot);
        let bands: Vec<Contour> = pieces
            .iter()
            .flat_map(|piece| stroke(&piece.path, piece.width, LineCap::Round(ARC), false))
            .collect();
        let mut base: Vec<Contour> = lot_contours.clone();
        base.extend(bands.iter().cloned());
        let base: Vec<Shape> = base.simplify_shape(FillRule::NonZero);

        // замыкание: наружу на радиус и обратно; всё уже двух радиусов затянуто
        let round = LineJoin::Round(ARC);
        let closed: Vec<Shape> = base
            .outline(&OutlineStyle::new(radius).line_join(round.clone()))
            .outline(&OutlineStyle::new(-radius).line_join(round.clone()));

        // асфальтом становится только то, что легло **между площадкой и
        // дорогой**: выемка в самом контуре (газон в углу, Г-образная площадка)
        // дороги не касается, клин между двумя улицами не касается площадки.
        // Проезд без тротуара — сторона площадки: его асфальт тот же, и полоса
        // между ним и улицей за ним — такой же пустырь у стоянки, как полоса
        // перед ним
        let between = |shape: &Shape| {
            let Some(outer) = shape.first() else {
                return false;
            };
            let ring = ring_of(outer);
            let on_road = |point: &Vec2, drive: bool| {
                links.iter().any(|link| {
                    (link.drive || !drive)
                        && distance_to_segment(*point, link.from, link.to) <= link.reach + TOUCH
                })
            };
            ring_area(&ring) >= MIN_PIECE_AREA
                && holds_by_an_edge(shape, lot, &links)
                && ring
                    .iter()
                    .any(|point| touches_lot(*point, lot) || on_road(point, true))
                && ring.iter().any(|point| on_road(point, false))
        };
        // но не тонкую заливку: ворóтник у устья проезда (Тула, ≈3827,4093,
        // N9) — клин замыкания в углу между лентой проезда и лентой улицы,
        // 2.3 м у основания и на нет к кончику, — и язык у торца стоянки вдоль
        // плиточной полосы (Тула, ≈4454,3855, N3) в 1.1 м — оба тоньше
        // остаточной полосы, и оба читались обрубком асфальта поверх чужой
        // плитки. Открытие (внутрь на полурадиус и обратно) срезает всё, во
        // что полоса [`THIN_FILL_HALF_WIDTH`] не влезает, — у уже склеенного
        // куска, где никакой фильтр по кускам тонкий придаток не видит; честная
        // полоса между площадкой и дорогой шире и остаётся. Карману у керки
        // срез нельзя: дотянуться до бордюра сквозь тротуар — его договор, и
        // полоса в 1.9 м у него не язык, а вся его подходная часть
        let fill: Vec<Shape> = if street_side {
            closed.overlay(&base, OverlayRule::Difference, FillRule::NonZero)
        } else {
            closed
                .overlay(&base, OverlayRule::Difference, FillRule::NonZero)
                .outline(&OutlineStyle::new(-THIN_FILL_HALF_WIDTH).line_join(round.clone()))
                .outline(&OutlineStyle::new(THIN_FILL_HALF_WIDTH).line_join(round))
        };
        let mut kept: Vec<Shape> = fill.into_iter().filter(between).collect();
        // препятствия вычитаются из уже отобранного — и отбор повторяется:
        // забор по кромке площадки отрезает кусок от неё, дом — от дороги
        // Кусок, который препятствие урезало, оставляет по себе обрезки — клин
        // между полосой забора и полотном, крошку у угла ограды, — и они
        // касаются и площадки, и дороги не хуже честного асфальта. Поэтому
        // у урезанного куска остаётся только то, во что влезает полоса
        // шириной с сам забор ([`REMNANT_HALF_WIDTH`]): уже неё — это щель
        // между препятствиями, а не пустырь у стоянки. Нетронутый кусок не
        // проверяется — узкая полоса между кромкой и полотном и есть то, что
        // замыкание затягивает
        let obstacles = self.obstacles(shapes_bounds(&kept)?);
        if !obstacles.is_empty() {
            let obstacles = obstacles.simplify_shape(FillRule::NonZero);
            kept = kept
                .into_iter()
                .flat_map(|piece| {
                    let area = shape_area(&piece);
                    let rest =
                        vec![piece].overlay(&obstacles, OverlayRule::Difference, FillRule::NonZero);
                    let cut = rest.iter().map(shape_area).sum::<f32>() < area - CUT_AREA;
                    rest.into_iter()
                        .filter(move |remnant| !cut || fits_band(remnant, REMNANT_HALF_WIDTH))
                })
                .filter(between)
                .collect();
        }
        if kept.is_empty() {
            return None;
        }

        let mut whole: Vec<Contour> = lot_contours.clone();
        for piece in pieces.iter().filter(|piece| piece.drive) {
            // торец срезан: отрезок кончается там, где кончился асфальт по
            // сторонам, и скруглённый торец вылез бы за него — на тротуар улицы
            for run in sandwiched(piece, lot, &kept) {
                // только по асфальту: проба идёт шагом в 3 м, и последний шаг
                // с серединой ещё на стоянке кончается за её кромкой — на
                // тротуар улицы торцом в 0.8 м (Тула, стоянка 1507928020)
                let band = stroke(&run, piece.width, LineCap::Butt, false);
                let mut asphalt = lot_contours.clone();
                asphalt.extend(kept.iter().flatten().cloned());
                whole.extend(
                    vec![band]
                        .overlay(&asphalt, OverlayRule::Intersect, FillRule::NonZero)
                        .into_iter()
                        .flatten(),
                );
            }
        }
        // край заводится под полотно: лента рисуется по сглаженной оси, а зазор
        // мерился по сырым точкам OSM, и без запаса на повороте осталась бы
        // щель (срез, а не дуга: на полуметре дуга — десяток вершин ни за что).
        // Заводится **только под полотно**: раздутый во все стороны, кусок
        // вылезал на полметра и там, где его край — свободный (дуга замыкания,
        // стена дома, газон), и у стыка с кромкой самой площадки выходила
        // ступенька — «рывки» на границе из отчёта автора
        let under: Vec<Shape> = kept
            .outline(&OutlineStyle::new(LANDUSE_OVERLAP).line_join(LineJoin::Bevel))
            .overlay(&bands, OverlayRule::Intersect, FillRule::NonZero);
        whole.extend(kept.into_iter().flatten());
        whole.extend(under.into_iter().flatten());
        // кусок мог остаться отрезанным от площадки — остаётся самая большая
        // фигура, то есть она сама
        whole
            .simplify_shape(FillRule::NonZero)
            .into_iter()
            .max_by(|left, right| shape_area(left).total_cmp(&shape_area(right)))
            .filter(|shape| shape.first().is_some_and(|outer| outer.len() >= 3))
    }

    /// Через что асфальт не переползает, в пределах габарита: дома, зелень с
    /// водой — всё, что стоянка, лежащая выше них, закрасила бы, — и заборы,
    /// полосой в [`FENCE_HALF`] по обе стороны.
    fn obstacles(&self, (low, high): (Vec2, Vec2)) -> Vec<Contour> {
        self.keep_grid
            .near(low, high)
            .into_iter()
            .map(|index| self.keep[index])
            .filter(|area| {
                let (area_low, area_high) = ring_bounds(&area.outer);
                area_low.cmple(high).all() && area_high.cmpge(low).all()
            })
            .flat_map(area_contours)
            .chain(
                self.fence_grid
                    .near(low, high)
                    .into_iter()
                    .flat_map(|index| {
                        let (from, to) = self.fences[index];
                        stroke(&[from, to], 2.0 * FENCE_HALF, LineCap::Round(ARC), false)
                    }),
            )
            .collect()
    }
}

/// Куски полотна рядом с площадкой.
///
/// Звено режется на отрезки по [`ROAD_PIECE`], и отрезок берётся, если от его
/// середины до площадки (считая от края полотна) не больше `gap`. Подряд
/// идущие взятые отрезки склеены в одну ломаную — **и через стык звеньев
/// одной дороги**: звенья приходят по порядку, и полоса на ломаную выходит
/// одна, а не по обрубку со скруглёнными торцами на каждое звено.
fn road_pieces(lot: &PolyArea, links: &[&RoadLink], gap: f32) -> Vec<RoadPiece> {
    let (low, high) = ring_bounds(&lot.outer);
    let mut pieces: Vec<RoadPiece> = Vec::new();
    let mut run: Vec<Vec2> = Vec::new();
    let mut last: Option<&RoadLink> = None;
    let mut flush = |run: &mut Vec<Vec2>, link: Option<&RoadLink>| {
        if let (false, Some(link)) = (run.is_empty(), link) {
            pieces.push(RoadPiece {
                path: std::mem::take(run),
                width: 2.0 * link.reach,
                drive: link.drive,
            });
        }
    };
    for link in links {
        let continues = last.is_some_and(|last| last.to == link.from && last.reach == link.reach);
        if !continues {
            flush(&mut run, last);
        }
        last = Some(*link);
        let reach = Vec2::splat(gap + link.reach);
        let steps = (link.from.distance(link.to) / ROAD_PIECE).ceil().max(1.0) as usize;
        for step in 0..steps {
            let from = link.from.lerp(link.to, step as f32 / steps as f32);
            let to = link.from.lerp(link.to, (step + 1) as f32 / steps as f32);
            let middle = from.midpoint(to);
            let near = middle.cmpge(low - reach).all()
                && middle.cmple(high + reach).all()
                && distance_to_area(middle, lot) - link.reach <= gap;
            if !near {
                flush(&mut run, last);
                continue;
            }
            if run.is_empty() {
                run.push(from);
            } else if step > 0 && run.len() >= 2 {
                // прямое звено остаётся одним отрезком: лишние вершины на
                // прямой офсету ни к чему
                run.pop();
            }
            run.push(to);
        }
    }
    flush(&mut run, last);
    pieces
}

/// Отрезки проезда, у которых асфальт стоянки — сама площадка или добавленный
/// кусок — лежит **по обе стороны** полотна.
fn sandwiched(piece: &RoadPiece, lot: &PolyArea, kept: &[Shape]) -> Vec<Vec<Vec2>> {
    let asphalt = |point: Vec2| {
        point_in_area(point, lot) || kept.iter().any(|shape| point_in_shape(point, shape))
    };
    let beside = piece.width / 2.0 + BESIDE;
    let mut runs: Vec<Vec<Vec2>> = Vec::new();
    let mut run: Vec<Vec2> = Vec::new();
    for pair in piece.path.windows(2) {
        let Some(normal) = (pair[1] - pair[0]).perp().try_normalize() else {
            continue;
        };
        let steps = (pair[0].distance(pair[1]) / ROAD_PIECE).ceil().max(1.0) as usize;
        for step in 0..steps {
            let from = pair[0].lerp(pair[1], step as f32 / steps as f32);
            let to = pair[0].lerp(pair[1], (step + 1) as f32 / steps as f32);
            let middle = from.midpoint(to);
            if asphalt(middle + normal * beside) && asphalt(middle - normal * beside) {
                if run.is_empty() {
                    run.push(from);
                }
                run.push(to);
            } else if !run.is_empty() {
                runs.push(std::mem::take(&mut run));
            }
        }
    }
    if !run.is_empty() {
        runs.push(run);
    }
    runs
}

fn touches_lot(point: Vec2, lot: &PolyArea) -> bool {
    distance_to_outline(point, lot) <= TOUCH
}

/// Самая длинная цепочка подряд идущих рёбер кольца, обоими концами лежащих
/// на контуре стоянки или на кромке её проезда, м, и с какого ребра она
/// начинается. Цепочка, а не сумма: у круга, касающегося стоянки и проезда,
/// два коротких касания по отдельным сторонам.
fn contact_run(ring: &[Vec2], lot: &PolyArea, links: &[&RoadLink]) -> (f32, usize, usize) {
    let attached = |point: &Vec2| {
        distance_to_outline(*point, lot) <= CONTACT_EPS
            || links.iter().any(|link| {
                link.drive
                    && distance_to_segment(*point, link.from, link.to) <= link.reach + CONTACT_EPS
            })
    };
    let mut best: Option<(f32, usize, usize)> = None;
    let (mut run, mut from) = (0.0, 0);
    for (index, pair) in ring.windows(2).enumerate() {
        if attached(&pair[0]) && attached(&pair[1]) {
            if run == 0.0 {
                from = index;
            }
            run += (pair[1] - pair[0]).length();
            if best.is_none_or(|(longest, ..)| run > longest) {
                best = Some((run, from, index + 1));
            }
        } else {
            run = 0.0;
        }
    }
    best.unwrap_or_default()
}

/// Держится ли кусок за стоянку ребром, а не касается в точке: цепочка
/// рёбер на контуре не короче [`CONTACT_MIN`] **и не короче толщины самого
/// куска** ([`strip_thickness`]). Полоса длиннее своей ширины, и сторона
/// вдоль стоянки — её длинная сторона. Круг от скругления угла касается
/// стоянки хордой, а хорда круга короче его толщины (0.95 м против 1.3 м).
/// Мерять глубину на концах цепочки нельзя: замыкание скругляет углы, и у
/// честной полосы толщина у торца сходит на нет по той же дуге.
fn holds_by_an_edge(shape: &Shape, lot: &PolyArea, links: &[&RoadLink]) -> bool {
    let Some(outer) = shape.first() else {
        return false;
    };
    let ring = ring_of(outer);
    let (run, ..) = contact_run(&ring, lot, links);
    run >= CONTACT_MIN && run >= strip_thickness(&ring)
}

/// Толщина контура — `2 · площадь / периметр`: ширина полосы той же площади.
fn strip_thickness(ring: &[Vec2]) -> f32 {
    let perimeter: f32 = ring
        .iter()
        .enumerate()
        .map(|(index, point)| (ring[(index + 1) % ring.len()] - point).length())
        .sum();
    2.0 * signed_ring_area(ring).abs() / perimeter.max(f32::EPSILON)
}

/// Идёт ли звено вдоль кармана: направление в пределах [`STREET_SIDE_ANGLE`]
/// от самой длинной стороны контура. Карман — полоса вдоль улицы, и его длинная
/// сторона и есть её направление; поперечная улица у торца под этот угол не
/// попадает. Вырожденный контур или звено — вдоль (как было до разбора углов).
fn runs_along(lot: &PolyArea, link: &RoadLink) -> bool {
    let (Some(side), Some(way)) = (lot.longest_side(), (link.to - link.from).try_normalize())
    else {
        return true;
    };
    side.dot(way).abs() >= STREET_SIDE_ANGLE.cos()
}

/// Влезает ли в фигуру где-нибудь полоса полушириной `half`: фигура,
/// сжатая на `half`, не исчезает.
fn fits_band(shape: &Shape, half: f32) -> bool {
    !vec![shape.clone()]
        .outline(&OutlineStyle::new(-half).line_join(LineJoin::Round(ARC)))
        .is_empty()
}

/// Габарит фигур по их внешним кольцам; `None` — фигур нет.
fn shapes_bounds(shapes: &[Shape]) -> Option<(Vec2, Vec2)> {
    shapes
        .iter()
        .filter_map(|shape| shape.first())
        .map(contour_bounds)
        .reduce(|(low, high), (next_low, next_high)| (low.min(next_low), high.max(next_high)))
}

/// Площадка, которую дотянуло до дороги и которой дома не коснулись: одна
/// часть, событие — рост.
fn only_grown(shape: Shape) -> Paved {
    Paved {
        grown: true,
        parts: vec![rings_of(shape)],
    }
}

/// Кольца фигуры: внешнее и дырки, без шума офсета.
fn rings_of(shape: Shape) -> Rings {
    let mut rings = shape.iter().map(ring_of);
    let outer = rings.next().unwrap_or_default();
    let holes = rings
        .filter(|ring| ring.len() >= 3 && ring_area(ring) >= MIN_PIECE_AREA)
        .collect();
    (outer, holes)
}

/// Подходит ли дом к площадке ближе отмостки: вершина одного внутри другого
/// или ближе [`BUILDING_APRON`] к его ребру. Кратчайшее расстояние между двумя
/// многоугольниками всегда держится на чьей-то вершине.
fn comes_near(rings: &[Vec<Vec2>], building: &PolyArea) -> bool {
    let Some((outer, holes)) = rings.split_first() else {
        return false;
    };
    fn edges(ring: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
        (0..ring.len()).map(move |index| (ring[index], ring[(index + 1) % ring.len()]))
    }
    // у замощённой площадки за тысячу рёбер — в счёт идут те, что у самого дома
    let (low, high) = ring_bounds(&building.outer);
    let (low, high) = (low - BUILDING_APRON, high + BUILDING_APRON);
    let lot_edges: Vec<(Vec2, Vec2)> = rings
        .iter()
        .flat_map(|ring| edges(ring))
        .filter(|(from, to)| from.min(*to).cmple(high).all() && from.max(*to).cmpge(low).all())
        .collect();
    let wall_edges: Vec<(Vec2, Vec2)> = std::iter::once(&building.outer)
        .chain(&building.holes)
        .flat_map(|ring| edges(ring))
        .collect();
    let close = |point: Vec2, edges: &[(Vec2, Vec2)]| {
        edges
            .iter()
            .any(|(from, to)| distance_to_segment(point, *from, *to) <= BUILDING_APRON)
    };
    let in_lot = |point: Vec2| {
        point_in_polygon(point, outer) && !holes.iter().any(|hole| point_in_polygon(point, hole))
    };
    wall_edges
        .iter()
        .any(|(point, _)| in_lot(*point) || close(*point, &lot_edges))
        || lot_edges
            .iter()
            .any(|(point, _)| point_in_area(*point, building) || close(*point, &wall_edges))
}

/// Площадь дырок фигуры — то, что из её внешнего кольца вырезано.
fn holes_area(shape: &Shape) -> f32 {
    shape.iter().skip(1).map(contour_area).sum()
}

#[cfg(test)]
mod tests;
