//! Рельсовый слой в мире. Рисунок пути — балласт с плечом, шпалы, нитки по
//! колее, настил переездов, ступени зума и палитры — собран в крейте
//! (`qwe_osm::layers::rail`, там и проза о нём). Здесь остаётся то, чему
//! нужен мир: ступень зума как ресурс ([`RailZoomBucket`]), места рисунков в
//! z-лестнице и их материал ([`mesh_rails`]), офлайн-замер ([`measure_rails`])
//! и вход в мир ([`spawn_rails`]).

use bevy::prelude::*;

use crate::map::prepare::PreparedMeshes;
use crate::map::surface::{self, LayerCost, LayerMaterials, LayerMesh, MaterialSpec, spawn_layers};
use crate::map::z::{
    Z_RAIL, Z_RAIL_BRIDGE, Z_RAIL_BRIDGE_STEEL, Z_RAIL_BRIDGE_TIE, Z_RAIL_STEEL, Z_RAIL_TIE,
};
use crate::map::zoom::{LodStep, ZoomBucket, ZoomLods};
use qwe_osm::RailLine;
use qwe_osm::layers::rail::{RAIL_LODS, RailLayers, RailReport};

/// [`RAIL_LODS`] как таблица ступеней зум-LOD (`map/zoom.rs`). Своя, а не
/// трамвайная: у пути и порогов больше, и смысл у них другой. Пустой enum —
/// тип-маркер, значений у него не бывает.
pub enum RailLods {}

impl ZoomLods for RailLods {
    fn max_zooms() -> impl Iterator<Item = f32> {
        RAIL_LODS.into_iter().map(|lod| lod.max_zoom)
    }
}

/// Текущая ступень [`RAIL_LODS`]; у пути она только выбирает, какой из
/// заранее собранных наборов слоёв виден ([`spawn_rails`] кладёт все сразу,
/// [`zoom::show_lod_layers`] переключает видимость).
pub type RailZoomBucket = ZoomBucket<RailLods>;

/// Рельсовый слой карты — чтобы пересборка знала, что деспавнить.
///
/// `Copy` — метку получает каждый из трёх слоёв, а сама она пуста.
#[derive(Component, Clone, Copy)]
pub struct RailLayerTag;

/// Рельсовые слои одной ступени зума, снизу вверх: шесть рисунков крейта
/// (`qwe_osm::layers::rail::mesh_rails`), каждый — на своём месте z-лестницы и
/// под плоским белым материалом.
///
/// **Единственная дверь в слой.** Ни `Commands`, ни `Assets`: её зовёт и игра
/// (через поток загрузки, `map/prepare.rs`), и тест.
pub fn mesh_rails(bucket: RailZoomBucket, rails: &[RailLine]) -> (Vec<LayerMesh>, RailReport) {
    let (drawn, report) = qwe_osm::layers::rail::mesh_rails(bucket.index, rails);
    let RailLayers {
        ballast,
        ties,
        steel,
        bridge_ballast,
        bridge_ties,
        bridge_steel,
    } = drawn;
    let layers: Vec<LayerMesh> = [
        (ballast, Z_RAIL, "rail_ballast"),
        (ties, Z_RAIL_TIE, "rail_ties"),
        (steel, Z_RAIL_STEEL, "rail_steel"),
        (bridge_ballast, Z_RAIL_BRIDGE, "rail_bridge_ballast"),
        (bridge_ties, Z_RAIL_BRIDGE_TIE, "rail_bridge_ties"),
        (bridge_steel, Z_RAIL_BRIDGE_STEEL, "rail_bridge_steel"),
    ]
    .into_iter()
    // вершинные цвета — материал белый и плоский: фактура поверхностей пути
    // ни к чему, он и так весь из щебня, шпал и стали
    .map(|(builder, z, name)| LayerMesh::new(builder, z, name, MaterialSpec::Flat))
    .collect();
    (layers, report)
}

/// Офлайн-замер путевых слоёв — **по строке на ступень зума**, а не одной
/// строкой: у рельсов ступени отличаются не размером, а тем, что нарисовано,
/// и дальняя стоит 45 к вершин против 673 к у ближней. Одно число здесь было
/// бы числом ни о чём.
///
/// Своей сборки у замера нет: он зовёт тот же [`mesh_rails`], что и игра.
pub fn measure_rails(rails: &[RailLine]) -> Vec<(usize, Vec<LayerCost>)> {
    (0..RAIL_LODS.len())
        .map(|index| {
            let (layers, report) = mesh_rails(RailZoomBucket::at(index), rails);
            (index, surface::layer_costs(&layers, report.elapsed))
        })
        .collect()
}

/// Сборка всех ступеней [`RAIL_LODS`] одним поднятием: меши каждой ступени
/// лежат в мире рядом (скрытые, кроме ступени камеры), и пересечение порога
/// зума стоит переключение видимости ([`zoom::show_lod_layers`]), а не
/// пересборку — ближняя ступень стоила кадру до 70 мс, средняя 30.
///
/// Вход в мир — единственная причина собирать слой: у пути нет ни ручек
/// стиля (`RoadStyle` его не касается), ни теней, так что солнце ему
/// безразлично, а мир поднимается свежим (`DespawnOnExit`) — деспавнить
/// здесь нечего. Цена прекомпиляции — сумма всех ступеней (~90 мс на Туле),
/// и платится она в загрузке, где кадр никто не считает.
/// Рельсы всех ступеней зума из потока загрузки — в мир: каждая под своим
/// `LodStep`, видна та, что под камеру; пересечение порога переключает
/// видимость (`show_lod_layers`), а не пересобирает слой.
pub fn spawn_rails(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    materials: LayerMaterials,
    bucket: Res<RailZoomBucket>,
    mut prepared: ResMut<PreparedMeshes>,
) {
    for (index, (layers, report)) in std::mem::take(&mut prepared.0.rails)
        .into_iter()
        .enumerate()
    {
        let visible = if index == bucket.index {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        spawn_layers(
            &mut commands,
            &mut meshes,
            &materials,
            layers,
            (RailLayerTag, LodStep(index), visible),
        );
        info!("{report}");
    }
}

#[cfg(test)]
mod tests;
