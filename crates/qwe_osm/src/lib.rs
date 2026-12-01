//! Разбор OpenStreetMap и сборка мешей карты без ECS и рендера — то, что игра
//! читает через `qwe_osm::…`.
//!
//! Крейт не знает ни ECS, ни рендера движка; чистые типы движка — точки
//! `glam::Vec2`, цвет `bevy_color::LinearRgba`, хэш-таблицы
//! `bevy_platform::collections`, запись в лог — `tracing` — те же версии, что
//! тянет bevy, и отдельных копий в дереве нет. Поэтому правка разбора или
//! мешера пересобирает только этот крейт, а не Bevy, и та же модель годится
//! для офлайн-инструментов без окна.
//!
//! Внутри три слоя. **Модель** — `model`: `MapData` и всё, что в ней лежит;
//! её имена корень крейта повторяет, чтобы игра писала `crate::MapData`, а не
//! `crate::model::MapData`. **Разбор** — `parse` (выгрузка Overpass в
//! `MapData`: теги, площадки, тротуары, карманы, проходы стяжки) над читателем
//! выгрузки `overpass`, сетью улиц `network` и её клиньями `tapers`; тестовая
//! выгрузка `fixture` — здесь же, потому что собирается тем же разбором.
//! Сериализованная форма карты — снапшот `snapshot`: та же `MapData`
//! байтами, её читают на тёплом старте вместо разбора.
//! **Факты города** — то, что разобранная карта знает о себе: чем дом стал
//! (`buildings`), где у него двери (`entrances`), где стоят деревья
//! (`planting`), где сквозь ограду ходят (`fences`), какова округа машины
//! (`surroundings`), рельеф (`contours`).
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
pub mod overpass;
pub mod parallel;
pub mod parse;
pub mod planting;
pub mod seed;
pub mod shadow;
pub mod shapes;
pub mod smooth;
pub mod snapshot;
pub mod sun;
pub mod surroundings;
pub mod tapers;

pub use self::model::{
    AreaHit, AreaKind, AreaLayer, AreaLayerDesc, AreaTag, BuildingUse, Colours, Faith, FenceKind,
    FenceLine, Highway, LaneTurn, LotKind, MapData, PipeLine, PitchKind, PolyArea, RailKind,
    RailLine, Rgb, RoadArea, RoadAreaKind, RoadClass, RoadLine, RoadNode, RoadNodeKind, RowTrees,
    Sacred, SacredForm, ServiceTrack, SidewalkSide, Structure, StructureKind, TrafficSide,
    TreeCompose, TreeRow, TreeRowLayout, TreeRowPlacement, WallLine, WaterKind, WaterLine,
    water_line_caps,
};
// диапазон плотности считается от посадки (потолок — от минимального зазора),
// поэтому живёт рядом с ней, а не в `settings.rs` игры
pub use self::planting::{
    TREE_DENSITY_DEFAULT, TREE_DENSITY_MAX, TREE_DENSITY_MIN, TREE_DENSITY_STEP,
};
