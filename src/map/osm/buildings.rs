//! Факты о здании, которые выводятся из данных OSM без отрисовки: как дом
//! лежит на земле (`footprint`), чем он оказался (`classify`) и сколько в нём
//! этажей, когда тега высоты нет (`heights`).
//!
//! Их читают и рисующие слои — слой зданий (ось фактуры кровли, конёк и торец
//! фасада, план храма читают пятно; палитры и оборудование кровли — класс;
//! тени и стены — высоту), и слой машин (этажность квартала вокруг точки), —
//! и все обязаны видеть один и тот же ответ.

mod classify;
mod footprint;
mod heights;

pub use self::classify::{
    BALCONY_STOREYS_MIN, BuildingClass, BuildingKind, SHED_FOOTPRINT_MAX, SMALL_FOOTPRINT_MAX,
    Shape, building_seed, classify,
};
pub use self::footprint::HouseFootprint;
pub use self::heights::{height_mix, height_of, height_or_default};
