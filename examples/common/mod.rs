//! Обвязка офлайн-инструментов: то, чем начинается каждый бенч и каждый аудит.
//!
//! Не библиотека и не фикстура — чтение кеша с диска и паника с советом
//! запустить приложение. `qwe_osm::fixture` живёт в крейте, потому что им
//! пользуются и юнит-, и интеграционные тесты; это нужно только примерам,
//! поэтому лежит рядом с ними и подключается строкой
//! `#[path = "../common/mod.rs"] mod common;`.
//!
//! Копий [`load_map`] было семь, байт в байт, и ещё две почти таких же.

// Модуль включается в КАЖДЫЙ пример своей копией, а нужны им разные половины:
// аудиту швов navmesh не нужен вовсе. Без этого каждый пример ругался бы на
// то, чем не пользуется.
#![allow(dead_code)]

use qwe::city::City;
use qwe::map::osm::{assemble, store::Store};
use qwe::navigation::{Navmesh, snap_portal_position};
use qwe_osm::{MapData, parse};

/// Карта — только из кеша: инструменты работают офлайн, выгрузку скачивает
/// приложение. Собранная целиком (`qwe::map::osm::assemble`), с карманами
/// земли: инструменты рисуют карту и читают их.
pub fn load_map(city: City) -> MapData {
    assemble::assemble(
        &load_json(city),
        &city.extract(),
        parse::ParseKnobs::default(),
    )
    .expect("failed to parse cached OSM json")
}

/// Сырой JSON выгрузки из кеша — половина [`load_map`], отдельно для примера,
/// которому `MapData` нужна несколько раз (`MapData` не `Clone`).
pub fn load_json(city: City) -> String {
    let path = Store::local().extract_path(&city.extract());
    std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "no OSM cache at {}: {error}. run the app once to download it",
            path.display()
        )
    })
}

/// Сеточный navmesh — ровно как в игре, вместе с отсечением недостижимого от
/// портала: цели инструмента обязаны выбираться по той же проходимости, иначе
/// он меряет не ту карту.
pub fn build_navmesh(map: &mut MapData, city: City) -> Navmesh {
    let mut navmesh = Navmesh::default();
    navmesh.fill_from_mapdata(map);
    let portal =
        snap_portal_position(&navmesh, city.portal_hint()).expect("no clear spot for portal");
    // калитки оград пишутся в карту — меш, построенный из неё после, их увидит
    navmesh.open_gates_and_prune(map, portal, |_, _| {});
    navmesh
}
