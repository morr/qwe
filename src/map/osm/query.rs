//! Файлы выгрузки и её кеша: путь к кешу города и чистка устаревших. Сама
//! выгрузка — окно, запрос к Overpass и имя файла — в крейте
//! (`qwe_osm::overpass::Extract`); здесь то, что знает игра: каталог и какие
//! файлы ещё нужны.

use std::path::PathBuf;

use bevy::log::{info, warn};

use crate::city::City;
use qwe_osm::parse::ParseKnobs;

/// Каталог кеша — относительно рабочего каталога запуска.
pub(super) const CACHE_DIR: &str = "assets/osm";

/// Файл кеша выгрузки города.
pub fn cache_path(city: City) -> PathBuf {
    PathBuf::from(CACHE_DIR).join(city.extract().file_name())
}

/// Один файл на город. Файл под тем же слагом, но с другими параметрами в
/// имени, — выгрузка под прежний гео-центр, размер карты или версию запроса;
/// прочитать её уже некому, а весит она десятки мегабайт. То же правило —
/// для бинарных снапшотов (`snapshot.rs`): актуальный — текущих входов
/// разбора, остальные под слагом города уже никому не нужны.
///
/// Чистим сразу по всем городам, а не только по загружаемому: иначе мусор
/// под неактивным городом ждёт визита в этот город, то есть возможно, что
/// никогда. Актуальный файл каждого города при этом сохраняется — тур по
/// шести городам не должен превращаться в шесть выгрузок на круг.
///
/// Трогаем только имена с известным слагом: что ещё лежит в `assets/osm/` —
/// не наше дело.
pub fn prune_stale_caches(knobs: ParseKnobs) {
    let mut keep: Vec<PathBuf> = City::ALL.iter().map(|city| cache_path(*city)).collect();
    keep.extend(
        City::ALL
            .iter()
            .map(|city| super::snapshot::snapshot_path(*city, knobs)),
    );
    let Some(dir) = keep.first().and_then(|path| path.parent()) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if keep.contains(&path) {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let ours = City::ALL
            .iter()
            .any(|city| name.starts_with(&format!("{}_", city.slug())));
        if !ours || !(name.ends_with(".json") || name.ends_with(".bin")) {
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => info!("osm: dropped stale cache {name}"),
            Err(error) => warn!("osm: cannot drop stale cache {name}: {error}"),
        }
    }
}
