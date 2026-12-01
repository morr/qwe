//! Бинарный снапшот [`MapData`] на диске: чтение и запись готовой формы
//! (`qwe_osm::snapshot`) рядом с JSON-кешем выгрузки (`query.rs`).
//!
//! Жизненный цикл — как у JSON-кеша: пишется **после** успешного разбора
//! (поток загрузки держит готовый `MapData` до записи), читается до него;
//! битый файл удаляется и карта разбирается заново (самолечение) — считается
//! битым и снапшот карты без улиц: валидная форма, чужое содержимое. Чем
//! снапшот устаревает — именем файла и штампом выгрузки — знает форма
//! (`qwe_osm::snapshot`).

use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use bevy::log::{info, warn};

use super::query::{CACHE_DIR, cache_path};
use crate::city::City;
use qwe_osm::model::MapData;
use qwe_osm::parse::ParseKnobs;
use qwe_osm::snapshot::{self, ExtractStamp};

/// Файл снапшота города в каталоге кеша.
pub fn snapshot_path(city: City, knobs: ParseKnobs) -> PathBuf {
    PathBuf::from(CACHE_DIR).join(snapshot::file_name(&city.extract(), knobs))
}

/// Штамп JSON-кеша города — `None`, если кеша нет: без выгрузки, под которой
/// снапшот писался, он не годится.
fn json_stamp(city: City) -> Option<ExtractStamp> {
    let meta = std::fs::metadata(cache_path(city)).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    Some(ExtractStamp {
        len: meta.len(),
        mtime,
    })
}

/// Готовая карта из снапшота — тёплый путь загрузки. Файла или его выгрузки
/// нет, версия, входы или штамп кеша чужие — `None` (устаревший файл
/// удаляется); битый — тоже удаляется, разбор начнётся с JSON-кеша.
pub fn read(city: City, knobs: ParseKnobs) -> Option<MapData> {
    let path = snapshot_path(city, knobs);
    let stamp = json_stamp(city)?;
    let mut reader = match File::open(&path) {
        Ok(file) => BufReader::new(file),
        Err(_) => return None,
    };
    let started = std::time::Instant::now();
    match snapshot::decode(&mut reader, knobs, stamp) {
        Ok(map) => {
            info!(
                "osm: snapshot hit at {} (read in {:?})",
                path.display(),
                started.elapsed()
            );
            Some(map)
        }
        Err(rejected) => {
            warn!(
                "osm: snapshot rejected ({reason}), falling back to json — removing {}",
                path.display(),
                reason = match &rejected {
                    snapshot::Rejected::Stale => "stale".to_string(),
                    snapshot::Rejected::Corrupt(error) => format!("corrupt: {error}"),
                },
            );
            let _ = std::fs::remove_file(&path);
            None
        }
    }
}

/// Записать снапшот разобранной карты. Молча не пишет без JSON-кеша (штамп
/// взять неоткуда) и не поднимает ошибку наверх: сбой записи не должен
/// ронять загрузку, следующий старт просто разберёт JSON.
pub fn write(city: City, knobs: ParseKnobs, map: &MapData) {
    let path = snapshot_path(city, knobs);
    let Some(stamp) = json_stamp(city) else {
        warn!("osm: json cache gone, snapshot not written");
        return;
    };
    let started = std::time::Instant::now();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let file = match File::create(&path) {
        Ok(file) => file,
        Err(error) => {
            warn!("osm: snapshot write failed: {error}");
            return;
        }
    };
    let mut writer = BufWriter::new(file);
    let written = snapshot::encode(&mut writer, knobs, stamp, map)
        .and_then(|()| writer.flush().map_err(|error| error.into()));
    match written {
        Ok(()) => info!(
            "osm: snapshot written {} ({} MB) in {:?}",
            path.display(),
            std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0) / 1_048_576,
            started.elapsed()
        ),
        Err(error) => {
            warn!("osm: snapshot write failed: {error}");
            let _ = std::fs::remove_file(&path);
        }
    }
}
