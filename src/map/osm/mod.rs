//! Карта из OpenStreetMap: модель, Overpass-выгрузка, парсинг в `MapData`,
//! досочинение входов и посадка деревьев по разобранной карте — и карта,
//! какой её видит игра: разбор плюс карманы земли (`ground_pockets`), через
//! дверь `assemble`.

pub mod assemble;
pub mod buildings;
pub mod contours;
pub mod crop;
pub mod download;
pub mod entrances;
pub mod fixture;
mod ground_pockets;
pub mod model;
pub mod overpass;
pub mod parse;
mod planting;
pub mod snapshot;

pub use self::download::{JobState, LoadedWorld, MapLoadJob, OVERPASS_MIRRORS, start_load_thread};
pub use self::model::{
    AreaKind, AreaLayer, AreaLayerDesc, BuildingUse, Colours, Faith, FenceKind, FenceLine, Highway,
    LaneTurn, LotKind, MapData, PipeLine, PitchKind, PolyArea, RailKind, RailLine, Rgb, RoadArea,
    RoadAreaKind, RoadClass, RoadLine, RoadNode, RoadNodeKind, RowTrees, Sacred, SacredForm,
    ServiceTrack, SidewalkSide, Structure, StructureKind, TrafficSide, TreeCompose, TreeRow,
    TreeRowLayout, TreeRowPlacement, WallLine, WaterKind, WaterLine, srgba_of, water_line_caps,
};
// потолок плотности считается от минимального зазора посадки, поэтому живёт
// рядом с ним, а не в `settings.rs`
pub use self::planting::TREE_DENSITY_MAX;
