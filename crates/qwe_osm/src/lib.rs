//! Разбор OpenStreetMap без Bevy — то, что игра читает через `qwe_osm::…`.
//!
//! Крейт не знает ни одного типа движка: точки — `glam::Vec2`, хэш-таблицы —
//! `bevy_platform::collections`, запись в лог — `tracing`. Поэтому правка
//! разбора пересобирает только этот крейт, а не Bevy, и та же модель годится
//! для офлайн-инструментов без окна.

pub mod ease;
pub mod geometry;
pub mod grid;
pub mod overpass;
pub mod parallel;
pub mod seed;
