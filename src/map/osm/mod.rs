//! Карта из OpenStreetMap такой, какой её видит игра. Загрузка выгрузки —
//! от запроса к Overpass до готовой модели: разбор, зеркала с
//! самоисцелением, файлы кеша, форма снапшота и дверь над разбором — живёт в
//! крейте `qwe_osm_loader` (на модели `qwe_osm`), без Bevy; там же окно
//! выгрузки города и запрос к Overpass (`qwe_osm_loader::overpass::Extract`).
//! Здесь остаётся то, что нужно именно игре: поток загрузки и состояние
//! работы для экрана загрузки (`load_thread`), карманы земли поверх разбора
//! (`ground_pockets`) и дверь `assemble` — то, чем игра доводит карту после
//! разбора, — окно выгрузки для витрины (`crop`) и оверлей контуров поверх
//! карты (`contours_overlay`).

pub mod assemble;
// `pub(super)`: оверлей контуров реэкспортирует `map` — строке Debug игры и
// строке `Contours` витрины `roads`
pub(super) mod contours_overlay;
pub mod crop;
mod ground_pockets;
pub mod load_thread;
// сырой OSM глазами игры — ручка панели и перечень снятых достроек отрисовки;
// сам уровень — значение разбора (`qwe_osm::model::RawOsm`)
pub mod raw_osm;

pub use self::load_thread::{JobState, LoadedWorld, MapLoadJob, start_load_thread};
