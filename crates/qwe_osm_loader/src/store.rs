//! Файлы выгрузки и её кеша: каталог, пути, чтение, запись, удаление и чистка
//! устаревших. Всё, что трогает файлы выгрузки, идёт сюда — дверь загрузки
//! (`download`) и её тесты.
//!
//! Каталог — поле, а не константа: игра открывает `assets/osm` от рабочего
//! каталога запуска, тест — временную папку. Что лежит в именах файлов и в
//! байтах снапшота, знают `overpass::Extract` и `snapshot` этого крейта.

use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::time::Instant;

use tracing::{info, warn};

use crate::overpass::Extract;
use crate::snapshot::{self, ExtractStamp, Rejected};
use qwe_osm::model::MapData;
use qwe_osm::model::ParseKnobs;

/// Кеш выгрузок на диске: каталог с JSON-выгрузками и бинарными снапшотами
/// разобранных карт.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// Кеш игры — `assets/osm` от рабочего каталога запуска.
    pub fn local() -> Self {
        Self::at("assets/osm")
    }

    /// Кеш в заданном каталоге: тест открывает так временную папку.
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Файл выгрузки города.
    pub fn extract_path(&self, extract: &Extract) -> PathBuf {
        self.dir.join(extract.file_name())
    }

    /// Файл снапшота города под данные входы разбора.
    pub fn snapshot_path(&self, extract: &Extract, knobs: ParseKnobs) -> PathBuf {
        self.dir.join(snapshot::file_name(extract, knobs))
    }

    /// Штамп файла выгрузки — размер и время изменения; `None`, если выгрузки
    /// нет: без выгрузки, под которой снапшот писался, он не годится.
    fn extract_stamp(&self, extract: &Extract) -> Option<ExtractStamp> {
        let meta = fs::metadata(self.extract_path(extract)).ok()?;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|time| {
                time.duration_since(std::time::UNIX_EPOCH)
                    .ok()
                    .map(|duration| duration.as_secs())
            })
            .unwrap_or_default();
        Some(ExtractStamp {
            len: meta.len(),
            mtime,
        })
    }

    fn create_parent(&self, path: &std::path::Path) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
    }

    /// Текст выгрузки: `Ok(None)` — файла нет. Нечитаемый файл — ошибка
    /// (`cache read: …`): усечённая запись рвёт UTF-8 посреди названия улицы.
    pub fn read_extract(&self, extract: &Extract) -> Result<Option<String>, String> {
        let path = self.extract_path(extract);
        if !path.exists() {
            return Ok(None);
        }
        info!("osm: cache hit at {}", path.display());
        fs::read_to_string(&path)
            .map(Some)
            .map_err(|error| format!("cache read: {error}"))
    }

    /// Записать выгрузку. Сбой записи не поднимается наверх: следующий старт
    /// скачает заново, а загрузка из-за кеша падать не должна.
    pub fn write_extract(&self, extract: &Extract, json: &str) {
        let path = self.extract_path(extract);
        self.create_parent(&path);
        match fs::write(&path, json) {
            Ok(()) => info!("osm: cached {} bytes at {}", json.len(), path.display()),
            Err(error) => warn!("osm: cache write failed: {error}"),
        }
    }

    /// Удалить выгрузку — самоисцеление: файл не читается или не разбирается.
    pub fn remove_extract(&self, extract: &Extract) {
        let _ = fs::remove_file(self.extract_path(extract));
    }

    /// Готовая карта из снапшота — тёплый путь загрузки. `Ok(None)` — файла
    /// или его выгрузки нет; `Err` — файл устарел или бит, и он остаётся на
    /// месте: удалить его или оставить — решает звонящий.
    pub fn read_snapshot(
        &self,
        extract: &Extract,
        knobs: ParseKnobs,
    ) -> Result<Option<MapData>, Rejected> {
        let path = self.snapshot_path(extract, knobs);
        let Some(stamp) = self.extract_stamp(extract) else {
            return Ok(None);
        };
        let mut reader = match File::open(&path) {
            Ok(file) => BufReader::new(file),
            Err(_) => return Ok(None),
        };
        let started = Instant::now();
        match snapshot::decode(&mut reader, knobs, stamp) {
            Ok(map) => {
                info!(
                    "osm: snapshot hit at {} (read in {:?})",
                    path.display(),
                    started.elapsed()
                );
                Ok(Some(map))
            }
            Err(rejected) => {
                warn!(
                    "osm: snapshot rejected ({reason}) at {}",
                    path.display(),
                    reason = match &rejected {
                        Rejected::Stale => "stale".to_string(),
                        Rejected::Corrupt(error) => format!("corrupt: {error}"),
                    },
                );
                Err(rejected)
            }
        }
    }

    /// Удалить снапшот — самоисцеление: устарел или бит.
    pub fn remove_snapshot(&self, extract: &Extract, knobs: ParseKnobs) {
        let _ = fs::remove_file(self.snapshot_path(extract, knobs));
    }

    /// Записать снапшот разобранной карты. Молча не пишет без выгрузки (штамп
    /// взять неоткуда) и не поднимает ошибку наверх: сбой записи не должен
    /// ронять загрузку, следующий старт просто разберёт JSON. Снапшот —
    /// после записи выгрузки: штамп снимается с готового файла.
    pub fn write_snapshot(&self, extract: &Extract, knobs: ParseKnobs, map: &MapData) {
        let path = self.snapshot_path(extract, knobs);
        let Some(stamp) = self.extract_stamp(extract) else {
            warn!("osm: extract gone, snapshot not written");
            return;
        };
        let started = Instant::now();
        self.create_parent(&path);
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
                fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0) / 1_048_576,
                started.elapsed()
            ),
            Err(error) => {
                warn!("osm: snapshot write failed: {error}");
                let _ = fs::remove_file(&path);
            }
        }
    }

    /// Один файл на город: выгрузка и один снапшот под текущие входы разбора.
    /// Файл под тем же слагом, но с другими параметрами в имени, — выгрузка
    /// под прежний гео-центр, размер карты или версию запроса; прочитать её
    /// уже некому, а весит она десятки мегабайт. То же — для снапшотов:
    /// актуальный тот, что под текущие входы, остальные под слагом города
    /// уже никому не нужны.
    ///
    /// Чистим сразу по всем городам (`extracts` — все города игры), а не
    /// только по загружаемому: иначе мусор под неактивным городом ждёт визита
    /// в этот город, то есть возможно, что никогда. Актуальные файлы каждого
    /// города при этом сохраняются — тур по шести городам не должен
    /// превращаться в шесть выгрузок на круг.
    ///
    /// Трогаем только имена с известным слагом: что ещё лежит в каталоге —
    /// не наше дело.
    pub fn prune<'a>(&self, extracts: impl IntoIterator<Item = &'a Extract>, knobs: ParseKnobs) {
        let extracts: Vec<&Extract> = extracts.into_iter().collect();
        let mut keep: Vec<PathBuf> = extracts
            .iter()
            .map(|extract| self.extract_path(extract))
            .collect();
        keep.extend(
            extracts
                .iter()
                .map(|extract| self.snapshot_path(extract, knobs)),
        );
        let slugs: Vec<String> = extracts
            .iter()
            .map(|extract| extract.slug.clone())
            .collect();
        self.sweep(&keep, &slugs);
    }

    /// Узкая форма [`Self::prune`] под одну выгрузку — для двери
    /// [`crate::download::extract`]: список городов знает игра, крейту — только
    /// своя выгрузка, а мусор под её слагом подметать надо так же, до чтения.
    pub fn prune_extract(&self, extract: &Extract, knobs: ParseKnobs) {
        let keep = [
            self.extract_path(extract),
            self.snapshot_path(extract, knobs),
        ];
        self.sweep(&keep, std::slice::from_ref(&extract.slug));
    }

    /// Само подметание: под слагами `slugs` удаляется всё, кроме `keep`.
    fn sweep(&self, keep: &[PathBuf], slugs: &[String]) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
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
            let ours = slugs
                .iter()
                .any(|slug| name.starts_with(&format!("{slug}_")));
            if !ours || !(name.ends_with(".json") || name.ends_with(".bin")) {
                continue;
            }
            match fs::remove_file(&path) {
                Ok(()) => info!("osm: dropped stale cache {name}"),
                Err(error) => warn!("osm: cannot drop stale cache {name}: {error}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use crate::testing::{self, TempDir};

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    }

    fn exists(path: &Path) -> bool {
        path.exists()
    }

    /// Выгрузка и снапшот ходят через файлы и возвращаются той же картой;
    /// смена выгрузки под тем же именем делает снапшот устаревшим — по штампу.
    #[test]
    fn snapshot_round_trips_and_follows_its_extract() {
        let temp = TempDir::new("store");
        let store = Store::at(temp.path());
        let extract = testing::extract("tula");
        let knobs = ParseKnobs::DEFAULT;
        let scene = testing::city_scene();
        let map = scene.parse_with(knobs);

        // ни файлов, ни выгрузки — снапшота нет
        assert_eq!(store.read_extract(&extract).unwrap(), None);
        assert!(matches!(store.read_snapshot(&extract, knobs), Ok(None)));

        store.write_extract(&extract, &scene.json());
        assert_eq!(
            store.read_extract(&extract).unwrap().as_deref(),
            Some(scene.json().as_str())
        );
        // снапшота ещё нет
        assert!(matches!(store.read_snapshot(&extract, knobs), Ok(None)));

        store.write_snapshot(&extract, knobs, &map);
        let decoded = store.read_snapshot(&extract, knobs).unwrap().unwrap();
        assert_eq!(decoded, map);

        // выгрузку перекачали: тот же файл, другой размер — снапшот устарел и
        // остаётся на месте, пока звонящий не решит его удалить
        store.write_extract(&extract, "{\"elements\": []}");
        let snapshot_path = store.snapshot_path(&extract, knobs);
        assert!(matches!(
            store.read_snapshot(&extract, knobs),
            Err(Rejected::Stale)
        ));
        assert!(exists(&snapshot_path));
        store.remove_snapshot(&extract, knobs);
        assert!(!exists(&snapshot_path));
    }

    #[test]
    fn a_broken_snapshot_file_is_corrupt_and_stays_until_removed() {
        let temp = TempDir::new("store-corrupt");
        let store = Store::at(temp.path());
        let extract = testing::extract("tula");
        let knobs = ParseKnobs::DEFAULT;
        store.write_extract(&extract, "{\"elements\": []}");
        touch(&store.snapshot_path(&extract, knobs));

        assert!(matches!(
            store.read_snapshot(&extract, knobs),
            Err(Rejected::Corrupt(_))
        ));
        assert!(exists(&store.snapshot_path(&extract, knobs)));
    }

    /// Чистка снимает устаревшие имена под слогами известных городов и не
    /// трогает ни актуальные файлы — всех городов, не только загружаемого, —
    /// ни чужие имена.
    #[test]
    fn prune_drops_stale_files_and_keeps_the_rest() {
        let temp = TempDir::new("store-prune");
        let store = Store::at(temp.path());
        let tula = testing::extract("tula");
        let ryazan = testing::extract("ryazan");
        let knobs = ParseKnobs::DEFAULT;
        let at = |name: &str| temp.path().join(name);

        let current = [
            store.extract_path(&tula),
            store.snapshot_path(&tula, knobs),
            store.extract_path(&ryazan),
        ];
        // прежняя версия запроса, прежний размер карты, прежняя форма снапшота
        let stale = [
            at("tula_54.18969_37.59148_7600x5700_v14.json"),
            at("ryazan_54.628_39.735_5600x3700_v15.json"),
            at("tula_54.18969_37.59148_7600x5700_v15_s4_k3.3_2_off.bin"),
        ];
        let foreign = [
            at("notes.json"),
            at("tulsa_1_2_3x4_v15.json"),
            at("tula_notes.txt"),
        ];
        for path in current.iter().chain(&stale).chain(&foreign) {
            touch(path);
        }

        store.prune([&tula, &ryazan], knobs);

        for path in &current {
            assert!(exists(path), "{} dropped", path.display());
        }
        for path in &stale {
            assert!(!exists(path), "{} survived", path.display());
        }
        for path in &foreign {
            assert!(exists(path), "{} dropped", path.display());
        }
    }
}
