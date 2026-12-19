//! Парсинг ответа Overpass в [`MapData`]: проекция, классификация по тегам,
//! сборка колец мультиполигонов и доводочные проходы. Деревья по разобранной
//! карте сажает не разбор, а игра — своей полосой потока загрузки.

use glam::Vec2;
use tracing::info;

use crate::overpass::{GeoBounds, LatLon, OverpassResponse};
use qwe_osm::model::{MapData, ParseKnobs, RawOsm, TrafficSide};
use qwe_osm::network::rings;
use qwe_osm::network::sections::SectionReport;

/// Разбор — две половины, и между ними шов.
///
/// Первая читает элементы Overpass в сырую [`MapData`] ([`read_elements`]),
/// вторая гоняет по ней доводочные проходы в их единственно верном порядке
/// ([`finish_parse`]). До шва обе лежали одним телом на сто двадцать пять
/// строк, из которых сорок пять были телеметрией, и позвать проход в одиночку
/// было не то чтобы нельзя — просто не за что было взяться: у стадии не было
/// имени. Все шестьдесят тестов разбора поэтому гоняли конвейер целиком и
/// адресовали дома по их месту в фикстуре.
///
/// Разбор отдаёт карту **без карманов земли** — их сеет дверь игры
/// (`osm/assemble.rs`) уже по разобранной карте. Это дверь фикстур и тестов
/// разбора; кому нужна карта города целиком, тот идёт туда.
///
/// Окно — [`GeoBounds`], а не город: каким городом и какой картой оно задано,
/// решает звонящий (в игре — `Extract::bounds`), разбору нужно только
/// само окно.
pub fn parse(json: &str, bounds: &GeoBounds, knobs: ParseKnobs) -> Result<MapData, String> {
    let response = OverpassResponse::from_json(json)?;
    Ok(parse_response(&response, bounds, knobs))
}

/// [`parse`] уже десериализованного ответа. Отдельной дверью — ради витрины
/// дорог: она читает выгрузку города один раз и режет из неё окна
/// ([`crate::crop`]), и гонять каждое окно обратно через JSON было бы
/// круговой поездкой ни за чем. Карманов земли не сеет — их сеет доводка
/// звонящего (`assemble::Finish`; у игры — карманы земли,
/// `map/osm/assemble.rs` игры) уже по разобранной карте.
pub fn parse_response(
    response: &OverpassResponse,
    bounds: &GeoBounds,
    knobs: ParseKnobs,
) -> MapData {
    let (mut map, pending, read) = read_elements(response, bounds);
    info!("{read}");
    let passes = finish_parse(&mut map, &pending, knobs);
    info!("{passes}");
    map
}

/// Что сказал элементный цикл — значением, а не двумя `eprintln!`.
struct ReadReport {
    /// `None` — зеркало не отдало `is_in`; карта рисуется правосторонней.
    traffic_side: Option<TrafficSide>,
    unclosed_rings: usize,
    /// Вершин в снимке контуров OSM
    /// ([`OsmContours`](qwe_osm::contours::OsmContours)) и цена копии.
    contour_points: usize,
    contouring: std::time::Duration,
}

impl std::fmt::Display for ReadReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // разбор по полям, а не `self.…`: подстановка тогда читается по имени,
        // а не счётом позиций — как у всех прочих отчётов `map/*`
        let Self {
            traffic_side,
            unclosed_rings,
            contour_points,
            contouring,
        } = self;
        writeln!(
            f,
            "osm parse: {contour_points} contour points kept for the OSM overlay in {contouring:?}"
        )?;
        if traffic_side.is_none() {
            // не error: зеркало без областей отдаёт пустой `is_in`, а карта без
            // стороны движения всё равно рисуется
            writeln!(
                f,
                "osm parse: no driving_side in the answer, assuming right-hand traffic"
            )?;
        }
        if *unclosed_rings > 0 {
            // не error: кольца, порванные краем bbox, ожидаемы
            writeln!(
                f,
                "osm parse: {unclosed_rings} unclosed relation rings skipped"
            )?;
        }
        Ok(())
    }
}

/// Что сделали доводочные проходы — значением, а не восемью `eprintln!`.
///
/// Те же счётчики, что уходили в лог, но теперь их можно сравнить в тесте: до
/// этого единственным способом узнать, сколько домов отодвинулось от
/// тротуаров, было прочесть строку на stderr.
struct PassReport {
    /// Режим сырого OSM, с которым шёл разбор: не `Off` — счётчики пропущенных
    /// проходов нулевые не потому, что делать было нечего.
    raw: RawOsm,
    /// Y-подходов с хвостом, выпрямленных в обычный «Y»
    /// (`qwe_osm::network::rings::straighten_tails`).
    straightened: rings::Straightened,
    sections: SectionReport,
    drowned: usize,
    /// Пар путей, сшитых через дорогу (`rails::stitch_rail_gaps`).
    stitched_rails: usize,
    sidewalks: InferredSidewalks,
    pavements: pavements::InferredPavements,
    separate: verges::SeparateSidewalks,
    faiths_guessed: usize,
    entrances_found: usize,
    entrances_orphaned: usize,
    squared: usize,
    squaring: std::time::Duration,
    pulled: PulledHouses,
    pulling: std::time::Duration,
    stretched: StretchedAreas,
    stretching: std::time::Duration,
    /// Замощённые стоянки (`lots::pave_lots`) — своё поле, а не часть
    /// [`StretchedAreas`]: у прохода свой вызов в шаге 6 и свой договор с
    /// картой.
    lots: lots::PavedLots,
    paving: std::time::Duration,
    generated: usize,
    generating: std::time::Duration,
}

impl std::fmt::Display for PassReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // разбор по полям, а не `self.…`: подстановок больше десятка, и по
        // именам они читаются, а по позициям — только счётом
        let Self {
            raw,
            straightened,
            sections,
            drowned,
            stitched_rails,
            sidewalks,
            pavements,
            separate,
            faiths_guessed,
            entrances_found,
            entrances_orphaned,
            squared,
            squaring,
            pulled,
            pulling,
            stretched,
            stretching,
            lots,
            paving,
            generated,
            generating,
        } = self;
        if raw.skips_passes() {
            writeln!(
                f,
                "osm parse: RAW OSM ({}) — finishing passes skipped, only tagged sidewalks and mapped doors",
                raw.label()
            )?;
        }
        let rings::Straightened { tails, elapsed } = straightened;
        writeln!(
            f,
            "osm parse: {tails} roundabout Y approaches straightened off their tails in {elapsed:?}"
        )?;
        writeln!(f, "{sections}")?;
        if *drowned > 0 {
            writeln!(
                f,
                "osm parse: {drowned} buildings dropped as standing entirely in water"
            )?;
        }
        if *stitched_rails > 0 {
            writeln!(
                f,
                "osm parse: {stitched_rails} rail tracks broken at a street stitched across it"
            )?;
        }
        writeln!(f, "{sidewalks}")?;
        writeln!(f, "{pavements}")?;
        writeln!(f, "{separate}")?;
        if *faiths_guessed > 0 {
            writeln!(
                f,
                "osm parse: {faiths_guessed} places of worship took their faith from the city"
            )?;
        }
        if *entrances_orphaned > 0 {
            // ожидаемо: вход бывает отдельной нодой у крыльца, а не узлом
            // контура, либо принадлежит зданию, которое не попало в bbox
            writeln!(
                f,
                "osm parse: {entrances_orphaned} of {entrances_found} entrances match no building"
            )?;
        }
        if *squared > 0 {
            writeln!(
                f,
                "osm parse: {squared} skewed small houses squared into rectangles and L shapes in {squaring:?}"
            )?;
        }
        let PulledHouses {
            moved,
            partly,
            left,
        } = pulled;
        writeln!(
            f,
            "osm parse: {moved} buildings pulled off the sidewalks ({partly} of them only part of the way), {left} left standing on them, in {pulling:?}"
        )?;
        let StretchedAreas {
            blocks,
            cut,
            cutting,
        } = stretched;
        writeln!(
            f,
            "osm parse: {blocks} block vertices pulled to the drawn road edge, {cut} blocks cut off the verges, in {stretching:?} (the verge cut alone: {cutting:?})"
        )?;
        let lots::PavedLots { grown, trimmed } = lots;
        writeln!(
            f,
            "osm parse: {grown} parking lots paved up to their roads, {trimmed} only stepped back from the houses on them, in {paving:?}"
        )?;
        let attached = entrances_found - entrances_orphaned;
        writeln!(
            f,
            "osm parse: {attached} entrances attached, {generated} generated in {generating:?}"
        )
    }
}

/// Ячейка сетки отрезков улиц, м.
const SIDEWALK_CELL: f32 = 32.0;

/// Звено линии карты и то расстояние от его оси, дальше которого оно не
/// достаёт. Один тип на все проходы этого дерева, потому что вся геометрия у
/// них одна — «отрезок плюс радиус вокруг него», — а вот **чем** измерена
/// `reach`, решает тот, кто звено сложил: полоса улицы с тротуаром и зазором
/// ([`pull_houses_off_sidewalks`]), внешний край нарисованного полотна
/// ([`pull_areas_to_roads`]), радиус запрета ([`house_pull::Obstacles`]).
#[derive(Clone, Copy)]
struct Link {
    from: Vec2,
    to: Vec2,
    reach: f32,
}

/// На сколько метров дотянутый край площади — квартала или стоянки —
/// заводится **под** полотно, м.
/// Лента рисуется по сглаженной оси (`drawn::centerline` игры), а зазор меряется по
/// сырым точкам OSM — без запаса на повороте осталась бы щель в сантиметр.
pub const LANDUSE_OVERLAP: f32 = 0.5;

/// Точки way в метрах окна. Точка вне мира чисел — у way нет геометрии:
/// дверь [`GeoBounds::project`] в release пропускает такой метр, а не-число в
/// линии — не-число у каждого потребителя (общий узел, сдвиг соседей, сетки).
fn project_points(points: &[LatLon], bounds: &GeoBounds) -> Option<Vec<Vec2>> {
    let projected: Vec<Vec2> = points
        .iter()
        .map(|point| bounds.metres(point.lat, point.lon))
        .collect();
    projected
        .iter()
        .all(|point| point.is_finite())
        .then_some(projected)
}

/// Повторы и возвраты точек кольца ближе этого — игла, м.
const RING_SLIVER: f32 = 0.05;

/// Кольцо без вырожденных игл: подряд идущие повторы точки и возвраты
/// p → q → p (OSM любит самокасания контуров) сворачиваются в одну точку.
/// Игла сама не видна, но кайма площадки рисует обе её стороны — светлый
/// шов «V» поверх газона обочины (Тула, сквер у Сойфера, N8).
pub fn collapse_slivers(ring: &[Vec2]) -> Vec<Vec2> {
    let mut clean: Vec<Vec2> = Vec::with_capacity(ring.len());
    for &point in ring {
        if clean
            .last()
            .is_some_and(|last| last.distance(point) < RING_SLIVER)
        {
            continue;
        }
        // возврат в пред-предыдущую точку: вершина-игла между двумя копиями
        if clean.len() >= 2 && clean[clean.len() - 2].distance(point) < RING_SLIVER {
            clean.pop();
            continue;
        }
        clean.push(point);
    }
    // смыкание: кольцо идёт по кругу, последний и первый — та же точка
    while clean.len() > 1 && clean[0].distance(*clean.last().expect("len > 1")) < RING_SLIVER {
        clean.pop();
    }
    clean
}

mod block_pull;
mod elements;
mod faiths;
mod finish;
#[cfg(test)]
mod fixtures;
mod house_pull;
// порог большой стоянки берёт сцена-фиксстура дорог
// (`roads/fixtures.rs`), чтобы тесты не отстали от парсинга
pub mod lots;
mod pavements;
mod rails;
mod relations;
mod sidewalks;
mod squaring;
mod tags;
#[cfg(test)]
mod tests;
// покрытие карманов земли (`osm/ground_pockets.rs`) берёт полосы обочин —
// вопрос к разобранной карте, не шаг разбора
pub mod verges;
mod ways;

// Приватный реэкспорт: снаружи модуль виден тем же набором имён, что и до
// разрезания, а `use super::*` в `tests.rs` продолжает доставать классификаторы
// — и соседние файлы разбира way/relation зовут их через корень.
use self::tags::{
    NON_WALKABLE_ENTRANCES, area_colours, area_height, area_kind, area_storeys, area_use,
    crown_radius, fence_kind, has_lane_markings, is_building_passage, is_oneway,
    is_oneway_backward, is_parking_aisle, is_road_underground, is_roundabout, is_underground,
    path_width, pipe_width, rail_class, road_area_kind, road_node_kind, row_spacing, service_track,
    structure_height, structure_kind, structure_radius, structure_size, tagged_lanes,
    tagged_lanes_backward, tagged_parking, tagged_pavement, tagged_sidewalks, tagged_turns,
    untagged_sidewalks, water_class, water_width,
};
// Словарь `highway` нужен и резаку окон витрины (`crop`): какие значения —
// дорожки, решает он один.
pub(crate) use self::tags::road_class;
// Элементная и финишная половины разбора, разрезанные в соседние файлы:
// `parse_response` зовёт их по-прежнему из корня, как и `elements` — `ways`
// с `relations`, а `finish` — проходы из своих соседей.
use self::block_pull::{StretchedAreas, pull_areas_to_roads};
use self::elements::{Pending, parse_structure_way, read_elements};
use self::finish::{finish_parse, vertex_key, vertex_uses};
// Тесты зовут их через корень (`squaring/tests.rs` — по имени, `tests.rs` —
// глобом `use super::*`); в обычной сборке корень их не трогает.
#[cfg(test)]
use self::finish::{attach_entrances, drop_buildings_in_water};
use self::house_pull::{PulledHouses, pull_houses_off_sidewalks};
use self::relations::{as_ring, parse_relation, push_area};
use self::sidewalks::{InferredSidewalks, drop_untagged_sidewalks, infer_sidewalks};
use self::squaring::square_skewed_houses;
use self::ways::{driving_side, parse_way};
// Радиусы, по которым `tests` ходит в корень через `use super::*`: у корня
// самого их больше нет, и без этих строчек тестовая сборка их не увидит.
#[cfg(test)]
use self::house_pull::SIDEWALK_CLEARANCE;
#[cfg(test)]
use qwe_osm::model::{SidewalkSide, point_in_area};
