//! Обвязка офлайн-инструментов: то, чем начинается каждый бенч и каждый аудит.
//!
//! Не библиотека и не фикстура — чтение готовой карты с диска и паника с
//! советом запустить приложение. `qwe_osm::fixture` живёт в крейте, потому что им
//! пользуются и юнит-, и интеграционные тесты; это нужно только примерам,
//! поэтому лежит рядом с ними и подключается строкой
//! `#[path = "../common/mod.rs"] mod common;`.
//!
//! Копий загрузки карты было семь, байт в байт, и ещё две почти таких же.

// Модуль включается в КАЖДЫЙ пример своей копией, а нужны им разные половины:
// аудиту швов navmesh не нужен вовсе. Без этого каждый пример ругался бы на
// то, чем не пользуется.
#![allow(dead_code)]

use bevy::math::UVec2;
use qwe::city::City;
use qwe::map::osm::assemble::finish;
use qwe::navigation::{Navmesh, PolymeshBuild, snap_portal_position};
use qwe_osm::MapData;
use qwe_osm::model::ParseKnobs;
use qwe_osm_loader::download::{LoadError, load};
use qwe_osm_loader::store::Store;

/// Карта города — той же дверью, что и игра, но читателем, без загрузчика
/// сети: снапшот игры (доли секунды), а нет его под ручки по умолчанию —
/// разбор кеша; нет и кеша — паника с советом запустить приложение, которое
/// скачивает выгрузку. Инструменты работают офлайн и ничего на диске не
/// меняют. Собранная целиком, с карманами земли: инструменты рисуют карту и
/// читают их.
pub fn load_map(city: City) -> MapData {
    try_load_map(city).unwrap_or_else(|error| {
        panic!("no map for {city:?}: {error}. run the app once to download it")
    })
}

/// [`load_map`] без паники — ошибкой значением: инструменту, который обязан
/// доехать до конца списка городов, нужен пропуск, а не падение.
pub fn try_load_map(city: City) -> Result<MapData, LoadError> {
    load(
        &Store::local(),
        &city.extract(),
        ParseKnobs::default(),
        &mut finish,
        None,
        &mut |_| {},
    )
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

/// Пустые слои меша — слой без единого полигона (чанк, целиком накрытый
/// препятствием): номер слоя и его клетка (столбец, строка), по порядку
/// индексов. Печать — [`listed_cells`].
pub fn empty_cells(build: &PolymeshBuild) -> Vec<(usize, UVec2)> {
    let (grid, _) = build.chunks();
    build
        .mesh
        .layers
        .iter()
        .enumerate()
        .filter(|(_, layer)| layer.polygons.is_empty())
        .map(|(index, _)| {
            let (column, row) = (index % grid.x as usize, index / grid.x as usize);
            (index, UVec2::new(column as u32, row as u32))
        })
        .collect()
}

/// Клетки одной строкой — `(1, 3), (2, 3)` — для строк аудита.
pub fn listed_cells(cells: &[(usize, UVec2)]) -> String {
    cells
        .iter()
        .map(|(_, cell)| format!("({}, {})", cell.x, cell.y))
        .collect::<Vec<_>>()
        .join(", ")
}
