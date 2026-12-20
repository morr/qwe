//! Бинарный снапшот [`MapData`]: сериализованная форма разобранной карты.
//! Разбор Парижа — крупнейшая последовательная часть тёплого старта (5.5 с,
//! запись 14), а сериализованная форма читается за доли секунды.
//!
//! Здесь только форма: версия, имя файла, кодирование в [`Write`] и
//! раскодирование из [`Read`]. Где файл лежит, когда его писать и когда
//! удалять, решают `store` и `download` этого крейта: сама форма не видит ни
//! каталога, ни файлов, и проверяется тестами над байтами.
//!
//! Инвалидация — двумя способами:
//!
//! - **именем файла** ([`file_name`]): снапшот наследует имя выгрузки
//!   ([`Extract::file_stem`] — слог города, гео-центр, размер карты,
//!   `QUERY_VERSION`) и добавляет свои слагаемые: `s{SNAPSHOT_VERSION}` —
//!   форма снапшота, и `k{lane_width}_{navtile}_{raw}` — входы разбора
//!   [`ParseKnobs`], то, чем карта отличается от другой с той же выгрузкой
//!   (из формы дорог в имени одна ширина полосы: остальные её числа разбор
//!   не читает);
//! - **штампом в заголовке** ([`ExtractStamp`]): размер и время изменения
//!   файла выгрузки, под которым снапшот писался. Выгрузка под тем же именем
//!   может смениться (кеш удалён и перекачан — задокументированный способ
//!   обновить карту), и имя такого снапшота не отличит.

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};

use crate::overpass::Extract;
use qwe_osm::model::MapData;
use qwe_osm::model::{AreaLayer, ParseKnobs, RawOsm, RoadLine};

/// Форма снапшота; растёт при любом изменении того, что разбор кладёт в
/// [`MapData`] — бинарь чувствителен к каждому полю, и ошибка раскодирования
/// ловит далеко не всякое изменение (сдвинувшееся поле может дочитаться
/// мусором). Дисциплина та же, что у `QUERY_VERSION`.
///
/// 2 — обрезка покрытий карманов по окну плитки
/// (`map/osm/ground_pockets.rs::clipped_to_rect` игры): набор карманов тот же,
/// целого движка `i_overlay` в плитке зависит от габарита её входа, и на
/// волосных зазорах кольца выходят с другой плотностью вершин (до 0.3 м на
/// одном кармане Парижа) — байты не совпадают со снапшотами до обрезки.
///
/// 3 — стоянки у проезжей части (`parse/lots.rs`): контур, зашедший под
/// полотно улицы, отодвинут к бордюру; круг скругления у въезда проезда и
/// язычок проезда за кромкой больше не наливаются асфальтом.
///
/// 4 — входы разбора (`ParseKnobs`) носят форму дорог целиком, а не одну
/// ширину полосы: заголовок лежит иначе.
///
/// 5 — карманы земли сеются после разбора, а не между его проходами: посадка
/// деревьев больше не видит зелени, выращенной карманами, и часть деревьев
/// леса стоит иначе (110 из 359 тысяч в 13 городах).
///
/// 6 — собранного набора деревьев (`trees`) и признака его состава
/// (`composed_for`) в `MapData` больше нет: остались только источники
/// посадки (`standalone_trees`, `wood_trees`, `row_trees`), а набор под ручки
/// панелей собирает игра, когда карта становится миром.
///
/// 7 — посаженных деревьев в `MapData` нет вовсе: разбор оставляет только
/// сырьё (`tree_rows`, `tree_nodes`), а сажает игра (`map/trees/planting.rs`)
/// своей полосой потока загрузки. Посаженное больше не хранится — его платит
/// каждая загрузка, — зато лес снова видит зелень, выращенную карманами
/// земли (ср. с версией 5): посадка идёт по собранной карте.
pub const SNAPSHOT_VERSION: u32 = 7;

/// Штамп файла выгрузки, под которым писался снапшот: размер и время
/// изменения. Снапшот без выгрузки не годится — штамп взять неоткуда.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtractStamp {
    pub len: u64,
    pub mtime: u64,
}

/// Заголовок файла снапшота; за ним — бинарь `MapData`. Имена полей в байты
/// не попадают, поэтому форма — это порядок и типы полей.
#[derive(Serialize, Deserialize)]
struct Header {
    version: u32,
    knobs: ParseKnobs,
    extract_len: u64,
    extract_mtime: u64,
}

/// Чем снапшот не годится: устарел (чужая версия, входы или выгрузка) или бит.
#[derive(Debug)]
pub enum Rejected {
    Stale,
    Corrupt(String),
}

/// Имя файла снапшота: имя выгрузки без расширения плюс версия формы и
/// входы разбора. Параметры выгрузки (гео-центр, размер, `QUERY_VERSION`)
/// приходят из родительского имени сами.
pub fn file_name(extract: &Extract, knobs: ParseKnobs) -> String {
    format!(
        "{}_s{SNAPSHOT_VERSION}_k{}_{}_{}.bin",
        extract.file_stem(),
        knobs.shape.lane_width(),
        knobs.navtile,
        raw_word(knobs.raw),
    )
}

fn raw_word(raw: RawOsm) -> &'static str {
    match raw {
        RawOsm::Off => "off",
        RawOsm::Parse => "parse",
        RawOsm::Draw => "draw",
    }
}

/// Записать снапшот: заголовок, за ним карта.
pub fn encode(
    writer: &mut impl Write,
    knobs: ParseKnobs,
    stamp: ExtractStamp,
    map: &MapData,
) -> Result<(), Box<dyn std::error::Error>> {
    bincode::serialize_into(
        &mut *writer,
        &Header {
            version: SNAPSHOT_VERSION,
            knobs,
            extract_len: stamp.len,
            extract_mtime: stamp.mtime,
        },
    )?;
    bincode::serialize_into(writer, map)?;
    Ok(())
}

/// Прочитать карту из снапшота под ожидаемые входы разбора и штамп выгрузки.
/// Чужая версия, входы или штамп — [`Rejected::Stale`] (файл устарел, а не
/// бит); невнятные байты — [`Rejected::Corrupt`]. Валидная форма, чужое
/// содержимое — тоже бит: снапшот, под которым нет улиц, — не карта города
/// (отравленный пустым ответом зеркала), карта с линией вне чисел — не запись
/// разбора ([`a_line_outside_the_numbers`]), как и карта с размером вне чисел
/// ([`a_size_outside_the_numbers`]) и с сетью улиц, указывающей мимо списка
/// дорог ([`a_street_points_past_the_roads`]).
pub fn decode(
    reader: &mut impl Read,
    knobs: ParseKnobs,
    stamp: ExtractStamp,
) -> Result<MapData, Rejected> {
    let header: Header = bincode::deserialize_from(&mut *reader)
        .map_err(|error| Rejected::Corrupt(error.to_string()))?;
    // входы — сравнением разбора, а не всем входом: снапшот, писанный с
    // другим клином или радиусом угла, описывает ту же карту
    if header.version != SNAPSHOT_VERSION
        || header.knobs.diverged(&knobs)
        || header.extract_len != stamp.len
        || header.extract_mtime != stamp.mtime
    {
        return Err(Rejected::Stale);
    }
    let map: MapData = bincode::deserialize_from(&mut *reader)
        .map_err(|error| Rejected::Corrupt(error.to_string()))?;
    if map.roads.is_empty() {
        return Err(Rejected::Corrupt("decoded map holds no roads".to_string()));
    }
    if let Some(what) = a_line_outside_the_numbers(&map) {
        return Err(Rejected::Corrupt(format!(
            "decoded map holds {what} that is not a number"
        )));
    }
    if let Some(what) = a_size_outside_the_numbers(&map) {
        return Err(Rejected::Corrupt(format!(
            "decoded map holds {what} that is not a number"
        )));
    }
    if a_street_points_past_the_roads(&map) {
        return Err(Rejected::Corrupt(
            "decoded map holds a street pointing past the roads".to_string(),
        ));
    }
    Ok(map)
}

/// Линия с шириной или обочиной вне чисел — первой встреченной. Разбор
/// пишет только конечные числа (тег — `parse_measure` и диапазон, сечение,
/// обочина — расстояние с зажимом в нуле), а бинарь несёт любые биты `f32`:
/// такая карта читается не с нашей записи, а с битого файла. Входы разбора
/// не проверяются — их читают геттерами, не-число для них равно умолчанию.
fn a_line_outside_the_numbers(map: &MapData) -> Option<&'static str> {
    fn road(road: &RoadLine) -> bool {
        !road.width.is_finite()
            || road.verges.iter().any(|verge| !verge.is_finite())
            || road
                .verge_profile
                .iter()
                .flatten()
                .any(|&(at, verge)| !at.is_finite() || !verge.is_finite())
    }
    [
        ("a road width or verge", map.roads.iter().any(road)),
        (
            "a rail width",
            map.rails.iter().any(|line| !line.width.is_finite()),
        ),
        (
            "a wall width",
            map.walls.iter().any(|line| !line.width.is_finite()),
        ),
        (
            "a pipe width",
            map.pipes.iter().any(|line| !line.width.is_finite()),
        ),
        (
            "a waterway width",
            map.water_lines.iter().any(|line| !line.width.is_finite()),
        ),
    ]
    .into_iter()
    .find_map(|(what, found)| found.then_some(what))
}

/// Размер вне чисел — первый встреченный: высота или этажность дома из тега,
/// радиус или высота цилиндра промзоны, шаг аллеи или радиус кроны. Разбор
/// даёт только конечные (`parse_measure` с фильтром, у большинства ещё и
/// диапазон) — не-число здесь тот же битый файл, что и у линии. Точки (контуры,
/// `Structure::at`) и входы разбора не проверяются: точки — не размеры, а
/// ручки читают геттерами, и разбор под не-числом пишет их в карту легально.
fn a_size_outside_the_numbers(map: &MapData) -> Option<&'static str> {
    let not_a_number = |value: Option<f32>| value.is_some_and(|value| !value.is_finite());
    [
        (
            "a building height or storey count",
            AreaLayer::ALL.iter().any(|desc| {
                (desc.field)(map)
                    .iter()
                    .any(|area| not_a_number(area.height) || not_a_number(area.storeys))
            }),
        ),
        (
            "a structure radius or height",
            map.structures
                .iter()
                .any(|structure| !structure.radius.is_finite() || !structure.height.is_finite()),
        ),
        (
            "a tree row spacing or crown radius",
            map.tree_rows
                .iter()
                .any(|row| not_a_number(row.spacing) || not_a_number(row.radius)),
        ),
        (
            "a tree crown radius",
            map.tree_nodes.iter().any(|node| not_a_number(node.radius)),
        ),
    ]
    .into_iter()
    .find_map(|(what, found)| found.then_some(what))
}

/// Сеть улиц, указывающая мимо списка дорог: way улицы или продолжения с
/// индексом вне `roads` либо сеть, склеенная по другому числу дорог. Разбор
/// строит её последним шагом по окончательному списку (`network::sections::apply`),
/// а читатели улиц индексируют `roads` напрямую и падают — когда снапшот уже
/// принят и самоизлечения нет.
fn a_street_points_past_the_roads(map: &MapData) -> bool {
    let roads = map.roads.len();
    !map.network.covers(roads)
        || map
            .network
            .streets
            .iter()
            .any(|street| street.ways.iter().any(|way| way.road >= roads))
        || map
            .network
            .continuations()
            .any(|(from, to)| from.road >= roads || to.road >= roads)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;

    use crate::fixture::Overpass;
    use crate::testing;
    use qwe_osm::model::RoadShape;

    fn stamp() -> ExtractStamp {
        ExtractStamp {
            len: 1234,
            mtime: 1700000000,
        }
    }

    fn scene() -> Overpass {
        testing::city_scene().node(&[("natural", "tree")], Vec2::new(600.0, 600.0))
    }

    fn tula() -> Extract {
        Extract {
            slug: "tula".to_string(),
            center: crate::overpass::LatLon {
                lat: 54.18969,
                lon: 37.59148,
            },
            size: Vec2::new(7600.0, 5700.0),
        }
    }

    #[test]
    fn snapshot_gives_the_same_map_as_parse() {
        let knobs = ParseKnobs::DEFAULT;
        let parsed = scene().parse_with(knobs);
        let mut bytes = Vec::new();
        encode(&mut bytes, knobs, stamp(), &parsed).unwrap();

        let decoded = decode(&mut bytes.as_slice(), knobs, stamp()).unwrap();
        assert_eq!(parsed, decoded);
    }

    #[test]
    fn a_roadless_snapshot_is_corrupt_not_a_map() {
        let knobs = ParseKnobs::DEFAULT;
        // сцена без улиц — то, что разбор делает из пустого ответа зеркала
        let roadless = testing::roadless_scene().parse_with(knobs);
        let mut bytes = Vec::new();
        encode(&mut bytes, knobs, stamp(), &roadless).unwrap();

        assert!(matches!(
            decode(&mut bytes.as_slice(), knobs, stamp()),
            Err(Rejected::Corrupt(_))
        ));
    }

    /// Карта, какой разбор не пишет, — не карта, а битый файл: ширина или
    /// обочина вне чисел. Разбор даёт только конечные (`parse_measure` и
    /// диапазоны, сечение, обочина с зажимом в нуле), бинарь же несёт любые
    /// биты `f32`. Такая карта отвергается как усечённая и как без улиц:
    /// игра лечит её тем же путём, читатель берёт кеш.
    #[test]
    fn a_snapshot_with_a_line_that_is_not_a_number_is_corrupt() {
        let knobs = ParseKnobs::DEFAULT;
        let fresh = || {
            scene()
                .way(
                    &[("waterway", "stream")],
                    vec![Vec2::new(0.0, 100.0), Vec2::new(200.0, 100.0)],
                )
                .parse_with(knobs)
        };
        let decoded = |map: &MapData| {
            let mut bytes = Vec::new();
            encode(&mut bytes, knobs, stamp(), map).unwrap();
            decode(&mut bytes.as_slice(), knobs, stamp())
        };
        let whole = fresh();
        assert_eq!(whole.water_lines.len(), 1);
        assert_eq!(decoded(&whole).unwrap(), whole, "целая карта проходит");

        let mut spoiled = fresh();
        spoiled.roads[0].width = f32::NAN;
        assert!(
            matches!(decoded(&spoiled), Err(Rejected::Corrupt(_))),
            "ширина улицы"
        );
        spoiled.roads[0].width = f32::INFINITY;
        assert!(
            matches!(decoded(&spoiled), Err(Rejected::Corrupt(_))),
            "бесконечная"
        );
        spoiled = fresh();
        spoiled.roads[0].verges[1] = f32::NAN;
        assert!(
            matches!(decoded(&spoiled), Err(Rejected::Corrupt(_))),
            "обочина"
        );
        spoiled.roads[0].verges[1] = 0.0;
        spoiled.roads[0].verge_profile[0] = vec![(f32::NAN, 2.0)];
        assert!(
            matches!(decoded(&spoiled), Err(Rejected::Corrupt(_))),
            "проба обочины"
        );
        spoiled = fresh();
        spoiled.water_lines[0].width = f32::INFINITY;
        assert!(
            matches!(decoded(&spoiled), Err(Rejected::Corrupt(_))),
            "водоток"
        );
    }

    /// Размер вне чисел — высота или этажность дома из тега, радиус или высота
    /// цилиндра, шаг аллеи или радиус кроны — не запись разбора. Ручки —
    /// исключение (№201): не-число в них снапшот не бита.
    #[test]
    fn a_snapshot_with_a_size_that_is_not_a_number_is_corrupt() {
        let knobs = ParseKnobs::DEFAULT;
        let fresh = || {
            scene()
                .node(&[("man_made", "storage_tank")], Vec2::new(600.0, 620.0))
                .way(
                    &[("natural", "tree_row")],
                    vec![Vec2::new(0.0, 300.0), Vec2::new(200.0, 300.0)],
                )
                .parse_with(knobs)
        };
        let decoded = |map: &MapData| {
            let mut bytes = Vec::new();
            encode(&mut bytes, knobs, stamp(), map).unwrap();
            decode(&mut bytes.as_slice(), knobs, stamp())
        };
        let refused = |map: &MapData, what: &str| {
            assert!(matches!(decoded(map), Err(Rejected::Corrupt(_))), "{what}")
        };
        let whole = fresh();
        assert_eq!(whole.structures.len(), 1);
        assert_eq!((whole.tree_rows.len(), whole.tree_nodes.len()), (1, 1));
        assert_eq!(decoded(&whole).unwrap(), whole, "целая карта проходит");

        let mut spoiled = fresh();
        spoiled.buildings[0].height = Some(f32::NAN);
        refused(&spoiled, "высота дома");
        spoiled.buildings[0].height = Some(f32::INFINITY);
        refused(&spoiled, "бесконечная высота дома");
        spoiled.buildings[0].height = None;
        spoiled.buildings[0].storeys = Some(f32::NAN);
        refused(&spoiled, "этажность дома");
        spoiled = fresh();
        spoiled.structures[0].radius = f32::NAN;
        refused(&spoiled, "радиус цилиндра");
        spoiled.structures[0].radius = whole.structures[0].radius;
        spoiled.structures[0].height = f32::INFINITY;
        refused(&spoiled, "высота цилиндра");
        spoiled = fresh();
        spoiled.tree_rows[0].spacing = Some(f32::NAN);
        refused(&spoiled, "шаг аллеи");
        spoiled.tree_rows[0].spacing = None;
        spoiled.tree_rows[0].radius = Some(f32::NAN);
        refused(&spoiled, "радиус кроны ряда");
        spoiled.tree_rows[0].radius = None;
        spoiled.tree_nodes[0].radius = Some(f32::NAN);
        refused(&spoiled, "радиус кроны ноды");

        // ручки — исключение №201: не-число в них снапшот не бита
        let mut knobbed = fresh();
        knobbed.knobs.shape.lane_width = f32::NAN;
        assert!(decoded(&knobbed).is_ok(), "ширина полосы во входах карты");
    }

    /// Сеть улиц, указывающая мимо списка дорог, — не запись разбора: разбор
    /// клеит её по окончательному списку. Читатель улицы индексирует `roads`
    /// напрямую и падает — когда снапшот уже принят и самоизлечения нет.
    #[test]
    fn a_snapshot_with_a_street_pointing_past_the_roads_is_corrupt() {
        let knobs = ParseKnobs::DEFAULT;
        let decoded = |map: &MapData| {
            let mut bytes = Vec::new();
            encode(&mut bytes, knobs, stamp(), map).unwrap();
            decode(&mut bytes.as_slice(), knobs, stamp())
        };
        let whole = scene().parse_with(knobs);
        assert!(whole.network.covers(whole.roads.len()));
        assert!(!whole.network.streets.is_empty());
        assert_eq!(decoded(&whole).unwrap(), whole, "целая карта проходит");

        let mut spoiled = whole.clone();
        spoiled.network.streets[0].ways[0].road = spoiled.roads.len();
        assert!(
            matches!(decoded(&spoiled), Err(Rejected::Corrupt(_))),
            "way улицы мимо списка дорог"
        );
        let mut spoiled = whole.clone();
        spoiled.roads.push(spoiled.roads[0].clone());
        assert!(
            matches!(decoded(&spoiled), Err(Rejected::Corrupt(_))),
            "сеть склеена по другому числу дорог"
        );
    }

    #[test]
    fn snapshot_of_other_knobs_is_stale() {
        let knobs = ParseKnobs::DEFAULT;
        let parsed = scene().parse_with(knobs);
        let mut bytes = Vec::new();
        encode(&mut bytes, knobs, stamp(), &parsed).unwrap();

        let other = ParseKnobs {
            shape: RoadShape {
                lane_width: 4.2,
                ..RoadShape::default()
            },
            ..ParseKnobs::DEFAULT
        };
        assert!(matches!(
            decode(&mut bytes.as_slice(), other, stamp()),
            Err(Rejected::Stale)
        ));
    }

    /// Снапшот, писанный с другим клином, не устарел: разбор читает из формы
    /// одну ширину полосы, карта под ним та же, и перекачивать её из JSON
    /// из-за ползунка рисования нечего.
    #[test]
    fn snapshot_of_other_drawing_knobs_is_not_stale() {
        let parsed = scene().parse_with(ParseKnobs::DEFAULT);
        let mut bytes = Vec::new();
        encode(&mut bytes, ParseKnobs::DEFAULT, stamp(), &parsed).unwrap();

        let repainted = ParseKnobs {
            shape: RoadShape {
                taper: 15.0,
                ..RoadShape::default()
            },
            ..ParseKnobs::DEFAULT
        };
        let decoded = decode(&mut bytes.as_slice(), repainted, stamp()).unwrap();
        assert_eq!(decoded, parsed);
    }

    #[test]
    fn truncated_snapshot_is_corrupt_not_stale() {
        let knobs = ParseKnobs::DEFAULT;
        let parsed = scene().parse_with(knobs);
        let mut bytes = Vec::new();
        encode(&mut bytes, knobs, stamp(), &parsed).unwrap();
        bytes.truncate(bytes.len() / 2);

        assert!(matches!(
            decode(&mut bytes.as_slice(), knobs, stamp()),
            Err(Rejected::Corrupt(_))
        ));
    }

    /// Снапшот другой выгрузки (кеш перекачан — тот же штамп по имени, другой
    /// по размеру или времени) устаревает штампом, а не именем.
    #[test]
    fn snapshot_of_a_replaced_extract_is_stale() {
        let knobs = ParseKnobs::DEFAULT;
        let parsed = scene().parse_with(knobs);
        let mut bytes = Vec::new();
        encode(&mut bytes, knobs, stamp(), &parsed).unwrap();

        for other in [
            ExtractStamp {
                len: 1235,
                mtime: 1700000000,
            },
            ExtractStamp {
                len: 1234,
                mtime: 1700000001,
            },
        ] {
            assert!(matches!(
                decode(&mut bytes.as_slice(), knobs, other),
                Err(Rejected::Stale)
            ));
        }
    }

    /// Чужая версия формы в заголовке — файл устарел, а не бит. Имя файла
    /// отвергает её раньше, но заголовок имени не читает. Пин статус-кво.
    #[test]
    fn a_snapshot_of_another_form_version_is_stale() {
        let knobs = ParseKnobs::DEFAULT;
        let mut bytes = Vec::new();
        bincode::serialize_into(
            &mut bytes,
            &Header {
                version: SNAPSHOT_VERSION - 1,
                knobs,
                extract_len: 1234,
                extract_mtime: 1700000000,
            },
        )
        .unwrap();
        bincode::serialize_into(&mut bytes, &scene().parse_with(knobs)).unwrap();
        assert!(matches!(
            decode(&mut bytes.as_slice(), knobs, stamp()),
            Err(Rejected::Stale)
        ));
    }

    #[test]
    fn snapshot_name_inherits_the_extract_name_and_knobs() {
        let path = file_name(&tula(), ParseKnobs::DEFAULT);
        // имя выгрузки наследуется целиком — с версией запроса
        assert!(
            path.starts_with("tula_54.18969_37.59148_7600x5700_v15_"),
            "{path}"
        );
        // и входы разбора — свои
        assert!(path.ends_with("_s7_k3.3_2_off.bin"), "{path}");
    }

    /// Ширина-не-число читается значением по умолчанию — им же снимок назван, и им же
    /// признан годным: под `nan` и под умолчанием разбор даёт одну карту, и файл у них один.
    /// Пин статус-кво.
    #[test]
    fn a_lane_width_that_is_not_a_number_names_the_snapshot_like_the_default() {
        let not_a_number = ParseKnobs {
            shape: RoadShape {
                lane_width: f32::NAN,
                ..RoadShape::default()
            },
            ..ParseKnobs::DEFAULT
        };
        assert_eq!(
            file_name(&tula(), not_a_number),
            file_name(&tula(), ParseKnobs::DEFAULT)
        );
        // заголовок с `nan` во входах не устаревает под умолчанием: bincode несёт биты
        // не-числа как есть, а разбор сравнивает геттером
        let parsed = scene().parse_with(ParseKnobs::DEFAULT);
        let mut bytes = Vec::new();
        encode(&mut bytes, not_a_number, stamp(), &parsed).unwrap();
        let decoded = decode(&mut bytes.as_slice(), ParseKnobs::DEFAULT, stamp()).unwrap();
        assert_eq!(decoded, parsed);
    }
}
