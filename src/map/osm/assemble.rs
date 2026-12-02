//! Карта города, какой её видит игра: разбор выгрузки и то, что осталось
//! вне разбора — карманы земли.
//!
//! Разбор (`parse`) от рисунка улиц не зависит, засев карманов
//! (`ground_pockets`) читает его — мощение углов, как его кладёт
//! отрисовка. Это две двери, а не одна: разбор отдаёт карту без карманов, и
//! тот, кому нужна карта целиком, идёт сюда и не помнит о втором шаге.
//! Фикстуры разбора (`fixture.rs`) — исключение: им нужны сами правила
//! разбора, и карманов они не получают.
//!
//! Обе функции — одна дверь для двух входов: текста выгрузки и уже
//! прочитанного ответа (витрина дорог читает выгрузку один раз и режет из
//! неё окна).

use crate::map::osm::ground_pockets;
use qwe_osm::model::MapData;
use qwe_osm::model::ParseKnobs;
use qwe_osm_loader::overpass::{Extract, OverpassResponse};
use qwe_osm_loader::parse;

/// Карта города из текста выгрузки Overpass. Окно разбора — окно выгрузки.
pub fn assemble(json: &str, extract: &Extract, knobs: ParseKnobs) -> Result<MapData, String> {
    let response = OverpassResponse::from_json(json)?;
    Ok(assemble_response(&response, extract, knobs))
}

/// Карта города из уже прочитанного ответа: разбор, затем карманы земли.
///
/// Карманы — после разбора, а не между его проходами: засев зависит от
/// рисунка улиц и живёт вне доводочных проходов (список над
/// `finish_parse`). Сырой OSM (`RawOsm`) их не сеет, как и прочие проходы.
/// Окно разбора — окно выгрузки города: сборка знает выгрузку, разбор — нет.
pub fn assemble_response(
    response: &OverpassResponse,
    extract: &Extract,
    knobs: ParseKnobs,
) -> MapData {
    let mut map = parse::parse_response(response, &extract.bounds(), knobs);
    if !knobs.raw.skips_passes() {
        let started = std::time::Instant::now();
        let sown = ground_pockets::fill_ground_pockets(&mut map);
        eprintln!(
            "osm parse: {sown} ground pockets by the roads sown with grass in {:?}",
            started.elapsed()
        );
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::city::City;
    use crate::settings::MAP_SIZE;
    use bevy::math::Vec2;
    use qwe_osm::model::RawOsm;
    use qwe_osm_loader::fixture::Overpass;

    /// Сцена кармана — та же, что `ground_pockets/tests.rs::pocket_scene`, но
    /// выговоренная тегами OSM: квартал со срезанным северо-западным углом и
    /// две мощёные дорожки над срезом, сходящиеся в углу.
    fn pocket_scene() -> Overpass {
        let at = |x: f32, y: f32| Vec2::splat(MAP_SIZE.x / 2.0) + Vec2::new(x, y);
        let footway = &[("highway", "footway"), ("surface", "paved")];
        // окно — города: дверь принимает город, и фикстура обязана стоять в его окне
        Overpass::new(City::Tula.extract().bounds())
            .area(
                &[("landuse", "residential")],
                vec![
                    at(-1.0, -17.0),
                    at(-1.0, -80.0),
                    at(80.0, -80.0),
                    at(80.0, 1.0),
                    at(15.0, 1.0),
                ],
            )
            .way(footway, vec![at(-2.0, 2.0), at(100.0, 2.0)])
            .way(footway, vec![at(-2.0, 2.0), at(-2.0, -100.0)])
    }

    /// Дверь — это разбор и карманы, и больше ничего: на сцене кармана разбор
    /// отдаёт карту без карманов (дверь фикстур), сборка — с ними, а всё
    /// остальное в карте совпадает. Сырой OSM карманов не сеет — здесь, как и
    /// в каждом проходе разбора.
    #[test]
    fn the_assembled_map_is_the_parse_and_the_pockets() {
        let scene = pocket_scene();
        let city = City::Tula.extract();
        let parsed = scene.parse();
        assert!(parsed.pockets.is_empty(), "у разбора карманов нет");

        let assembled =
            assemble(&scene.json(), &city, ParseKnobs::DEFAULT).expect("scene assembles");
        assert_eq!(assembled.pockets.len(), 1, "карман сцены засеян");
        let mut bare = assembled;
        bare.pockets.clear();
        assert_eq!(parsed, bare, "кроме карманов — та же карта");

        let raw = ParseKnobs {
            raw: RawOsm::Parse,
            ..ParseKnobs::DEFAULT
        };
        let assembled_raw = assemble(&scene.json(), &city, raw).expect("scene assembles");
        assert!(
            assembled_raw.pockets.is_empty(),
            "сырой OSM карманов не сеет"
        );
    }
}
