//! Карта из OpenStreetMap такой, какой её видит игра. Сам разбор — выгрузка
//! Overpass в `MapData`, модель, уличная сеть, двери и деревья — живёт в
//! крейте `qwe_osm` без Bevy; там же окно выгрузки города, запрос к Overpass
//! и имя файла кеша (`qwe_osm::overpass::Extract`). Здесь остаётся то, что
//! нужно именно игре: загрузка выгрузки и её кеш (`download`), снапшот
//! разобранной карты (`snapshot`), путь к файлам кеша и их чистка (`query`),
//! окно выгрузки для витрины (`crop`), карманы земли поверх разбора
//! (`ground_pockets`) и дверь `assemble`, собирающая всё это в карту мира, —
//! и оверлей контуров поверх неё (`contours_overlay`).

pub mod assemble;
// `pub(super)`: оверлей контуров реэкспортирует `map` — строке Debug игры и
// строке `Contours` витрины `roads`
pub(super) mod contours_overlay;
pub mod crop;
pub mod download;
mod ground_pockets;
pub mod query;
// сырой OSM глазами игры — ручка панели и перечень снятых достроек отрисовки;
// сам уровень — значение разбора (`qwe_osm::parse::RawOsm`)
pub mod raw_osm;
pub mod snapshot;

pub use self::download::{JobState, LoadedWorld, MapLoadJob, OVERPASS_MIRRORS, start_load_thread};
