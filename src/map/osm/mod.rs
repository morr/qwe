//! Карта из OpenStreetMap: модель, Overpass-выгрузка, парсинг в `MapData`,
//! досочинение входов и посадка деревьев по разобранной карте — и карта,
//! какой её видит игра: разбор плюс карманы земли (`ground_pockets`), через
//! дверь `assemble`, и оверлей контуров поверх неё (`contours_overlay`).

pub mod assemble;
pub mod buildings;
pub mod contours;
// `pub(super)`: оверлей контуров реэкспортирует `map` — строке Debug игры и
// строке `Contours` витрины `roads`
pub(super) mod contours_overlay;
pub mod crop;
pub mod download;
pub mod entrances;
pub mod fixture;
mod ground_pockets;
pub mod model;
pub mod overpass;
pub mod parse;
mod planting;
pub mod query;
// сырой OSM глазами игры — ручка панели и перечень снятых достроек отрисовки;
// сам уровень — значение разбора (`parse::RawOsm`)
pub mod raw_osm;
pub mod snapshot;

pub use self::download::{JobState, LoadedWorld, MapLoadJob, OVERPASS_MIRRORS, start_load_thread};
pub use self::model::{
    AreaHit, AreaKind, AreaLayer, AreaLayerDesc, AreaTag, BuildingUse, Colours, Faith, FenceKind,
    FenceLine, Highway, LaneTurn, LotKind, MapData, PipeLine, PitchKind, PolyArea, RailKind,
    RailLine, Rgb, RoadArea, RoadAreaKind, RoadClass, RoadLine, RoadNode, RoadNodeKind, RowTrees,
    Sacred, SacredForm, ServiceTrack, SidewalkSide, Structure, StructureKind, TrafficSide,
    TreeCompose, TreeRow, TreeRowLayout, TreeRowPlacement, WallLine, WaterKind, WaterLine,
    srgba_of, water_line_caps,
};
// диапазон плотности считается от посадки (потолок — от минимального зазора),
// поэтому живёт рядом с ней, а не в `settings.rs`
pub use self::planting::{
    TREE_DENSITY_DEFAULT, TREE_DENSITY_MAX, TREE_DENSITY_MIN, TREE_DENSITY_STEP,
};
