//! Карта города из ответа Overpass: разбор выгрузки и то, что звонящий
//! доводит поверх него. Дверь одна для двух входов — текста выгрузки и уже
//! прочитанного ответа (витрина дорог читает выгрузку один раз и режет из
//! неё окна).
//!
//! Разбор ([`parse`]) от рисунка улиц не зависит; доводка ([`Finish`]) читает
//! его. У игры это карманы земли — мощение углов, как его кладёт отрисовка
//! (`ground_pockets` игры), и знает о них её дверь (`map/osm/assemble.rs`
//! игры), а не эта: крейту нужно только то, что доводку можно позвать. Это
//! две двери, а не одна: разбор отдаёт карту без доводки, и тот, кому нужна
//! карта целиком, идёт сюда и не помнит о втором шаге. Фикстуры разбора
//! ([`crate::fixture`]) — исключение: им нужны сами правила разбора, и
//! доводки они не получают.
//!
//! Доводка — после разбора, а не между его проходами: она зависит от
//! рисунка улиц и живёт вне доводочных проходов разбора (список над
//! `parse::finish_parse`). Сырой OSM (`RawOsm`) её пропускает, как и прочие
//! проходы. Окно разбора — окно выгрузки города: сборка знает выгрузку,
//! разбор — нет.

use crate::overpass::{Extract, OverpassResponse};
use crate::parse;
use qwe_osm::model::{MapData, ParseKnobs};

/// Чем звонящий доводит карту после разбора — то, что знает только он:
/// крейт умеет разобрать выгрузку, а что поверх разбора должно стоять в
/// карте, решает тот, кто её читает.
pub type Finish<'a> = dyn FnMut(&mut MapData) + 'a;

/// Карта города из текста выгрузки Overpass. Окно разбора — окно выгрузки.
pub fn assemble(
    json: &str,
    extract: &Extract,
    knobs: ParseKnobs,
    finish: &mut Finish<'_>,
) -> Result<MapData, String> {
    let response = OverpassResponse::from_json(json)?;
    Ok(assemble_response(&response, extract, knobs, finish))
}

/// Карта города из уже прочитанного ответа: разбор, затем доводка.
pub fn assemble_response(
    response: &OverpassResponse,
    extract: &Extract,
    knobs: ParseKnobs,
    finish: &mut Finish<'_>,
) -> MapData {
    let mut map = parse::parse_response(response, &extract.bounds(), knobs);
    if !knobs.raw.skips_passes() {
        finish(&mut map);
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec2;

    use crate::fixture::{Overpass, window};
    use crate::overpass::{Extract, LatLon, OverpassResponse};
    use qwe_osm::fixture::WINDOW;
    use qwe_osm::model::{MapData, ParseKnobs, RawOsm};

    /// Окно выгрузки — окно фикстур: сцена теста стоит в метрах вокруг
    /// экватора, и окно разбора обязано совпасть с ним, иначе разбор отсечёт
    /// всю сцену.
    fn scene_extract() -> Extract {
        Extract {
            slug: "scene".to_string(),
            center: LatLon { lat: 0.0, lon: 0.0 },
            size: WINDOW,
        }
    }

    /// Сцена с улицей: разбору есть что собрать, доводке — что увидеть.
    fn scene() -> Overpass {
        Overpass::new(window()).way(
            &[("highway", "secondary")],
            vec![Vec2::ZERO, Vec2::new(200.0, 0.0)],
        )
    }

    /// Доводка, которая помнит, что ей показали, и вычёркивает из карты
    /// улицы: так видно и что она шла после разбора, и что её слово
    /// последнее.
    #[derive(Default)]
    struct Blinding {
        roads_seen: Option<usize>,
    }

    impl Blinding {
        fn finish(&mut self, map: &mut MapData) {
            self.roads_seen = Some(map.roads.len());
            map.roads.clear();
        }
    }

    /// Дверь — это разбор и доводка, и больше ничего: доводка идёт после
    /// разбора — видит собранные им улицы — и её правка остаётся в карте;
    /// без правки оба входа отдают ровно то, что разбор.
    #[test]
    fn the_door_is_the_parse_and_the_finish() {
        let extract = scene_extract();
        let scene = scene();
        let parsed = scene.parse();
        assert!(!parsed.roads.is_empty(), "у сцены есть улица");
        let response = OverpassResponse::from_json(&scene.json()).expect("scene reads");

        let mut blinding = Blinding::default();
        let assembled = assemble_response(&response, &extract, ParseKnobs::DEFAULT, &mut |map| {
            blinding.finish(map);
        });
        assert_eq!(blinding.roads_seen, Some(parsed.roads.len()));
        assert!(assembled.roads.is_empty(), "доводка вычеркнула улицы");

        let from_text = assemble(&scene.json(), &extract, ParseKnobs::DEFAULT, &mut |_| {})
            .expect("scene assembles");
        assert_eq!(from_text, parsed, "текст выгрузки");
        let from_response =
            assemble_response(&response, &extract, ParseKnobs::DEFAULT, &mut |_| {});
        assert_eq!(from_response, parsed, "прочитанный ответ");
    }

    /// Сырой OSM доводку пропускает — здесь, как и в каждом проходе разбора.
    #[test]
    fn raw_osm_skips_the_finish() {
        let extract = scene_extract();
        let scene = scene();
        let raw = ParseKnobs {
            raw: RawOsm::Parse,
            ..ParseKnobs::DEFAULT
        };

        let mut blinding = Blinding::default();
        let assembled = assemble(&scene.json(), &extract, raw, &mut |map| {
            blinding.finish(map)
        })
        .expect("scene assembles");

        assert_eq!(blinding.roads_seen, None, "доводку не звали");
        assert_eq!(
            assembled,
            scene.parse_with(raw),
            "сырая карта — как у разбора"
        );
    }
}
