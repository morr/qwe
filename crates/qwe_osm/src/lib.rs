//! Модель карты OpenStreetMap, факты города и сборка мешей карты без ECS и
//! рендера — то, что игра читает через `qwe_osm::…`.
//!
//! Крейт не знает ни ECS, ни рендера движка; чистые типы движка — точки
//! `glam::Vec2`, цвет `bevy_color::LinearRgba`, хэш-таблицы
//! `bevy_platform::collections`, запись в лог — `tracing` — те же версии, что
//! тянет bevy, и отдельных копий в дереве нет. Поэтому правка модели или
//! мешера пересобирает только этот крейт и стоящий на нём крейт загрузки, а
//! не Bevy, и та же модель годится для офлайн-инструментов без окна.
//!
//! Внутри слои. **Модель** — `model`: `MapData` и всё, что в ней лежит, с
//! входами разбора (`model::knobs`), и сеть улиц `network` с её клиньями
//! `tapers`; её имена корень крейта повторяет, чтобы игра писала `qwe_osm::MapData`, а
//! не `qwe_osm::model::MapData`. Здесь же тестовые конструкторы элементов карты
//! (`fixture` — половина фикстуры после разбора). Сам разбор — выгрузка
//! Overpass в `MapData` — с читателем выгрузки, формой снапшота и сборщиком
//! тестового ответа живёт в крейте загрузки `qwe_osm_loader`, который зависит
//! от этого и читает модель.
//! **Факты города** — то, что разобранная карта знает о себе: чем дом стал
//! (`buildings`), где у него двери (`entrances`), где сквозь ограду ходят
//! (`fences`), какова округа машины (`surroundings`), рельеф (`contours`).
//! Деревья крейт оставляет сырьём — ряды и ноды из тегов (`model::trees`), —
//! а расставляет их игра (`map/trees/planting.rs`): посаженное — состояние
//! мира, а не данные города, и в снапшот оно не едет.
//! **Рисование** — `meshing`: сборщик слитых мешей карты (`MeshBuilder`) с его
//! лентами, краской, рамками стен и нарезкой по клеткам; `layers` — слои,
//! которые на нём стоят, начиная с воды; свет и тень — `sun` (процессная глобаль
//! солнца) и `shadow` (правила тени над его чтениями); косина 2.5D — `lean`.
//! Остальное — свободные помощники над точками, без карты: геометрия,
//! равномерная сетка, семя, кривая перехода, сглаживание осевой, потоки,
//! словарь `i_overlay`.

pub mod along;
pub mod buildings;
pub mod contours;
pub mod ease;
pub mod entrances;
pub mod fences;
pub mod fixture;
pub mod geometry;
pub mod grid;
pub mod layers;
pub mod lean;
pub mod meshing;
pub mod model;
pub mod network;
pub mod parallel;
pub mod seed;
pub mod shadow;
pub mod shapes;
pub mod smooth;
pub mod sun;
pub mod surroundings;
pub mod tapers;

pub use self::model::{
    AreaHit, AreaKind, AreaLayer, AreaLayerDesc, AreaTag, BuildingUse, Colours, Faith, FenceKind,
    FenceLine, Highway, LaneTurn, LotKind, MapData, PipeLine, PitchKind, PolyArea, RailKind,
    RailLine, Rgb, RoadArea, RoadAreaKind, RoadClass, RoadLine, RoadNode, RoadNodeKind, Sacred,
    SacredForm, ServiceTrack, SidewalkSide, Structure, StructureKind, TrafficSide, TreeRow,
    WallLine, WaterKind, WaterLine, water_line_caps,
};
