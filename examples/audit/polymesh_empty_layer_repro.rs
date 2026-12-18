//! Репро падения polymesh: чанк, целиком накрытый препятствием (река,
//! сплошная застройка), даёт слой без полигонов, и `Layer::bake` на нём уходит
//! в бесконечную рекурсию `BVH2d::build` — процесс умирает с `stack overflow`
//! ещё до лога `polymesh baked`.
//!
//! Проходит все города панели и печатает, сколько чанков у каждого пустые.
//! Про каждую пустую клетку печатает перепись: что под ней по полигонам карты и
//! по сетке игры, сколько свободных сеткой центров внутри, кому из них меш не
//! предлагает места и кому не дотянуться кольцу спасения.
//! Недостающую карту OSM приносит та же дверь, что и игра
//! (`qwe_osm_loader::download::load` с загрузчиком зеркал): сеть, проверка
//! ответа, кеш и снапшот — общие.
//!
//! ```text
//! cargo run --example polymesh_empty_layer_repro -- [radius] [city ...]
//! ```

#[path = "../common/mod.rs"]
mod common;

use bevy::math::{IVec2, UVec2, Vec2};
use qwe::city::City;
use qwe::map::osm::assemble::finish;
use qwe::navigation::{Navmesh, PolymeshBuild, build_polymesh_from_map, nearest_tile_where};
use qwe::settings::RESCUE_SEARCH_TILES;
use qwe_osm::MapData;
use qwe_osm::model::{ParseKnobs, PolyArea, point_in_area};
use qwe_osm_loader::download::{fetch_from_mirrors, load};
use qwe_osm_loader::store::Store;

/// Шаг проб «что под клеткой» по исходным полигонам карты.
const COVER_STEP: f32 = 10.0;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let radius: f32 = args
        .first()
        .map(|a| a.parse().expect("radius"))
        .unwrap_or(0.2);
    let cities: Vec<City> = if args.len() > 1 {
        args[1..]
            .iter()
            .map(|name| {
                City::ALL
                    .into_iter()
                    .find(|city| city.slug() == name.to_lowercase())
                    .unwrap_or_else(|| panic!("unknown city {name}"))
            })
            .collect()
    } else {
        City::ALL.to_vec()
    };

    for city in cities {
        let mut map = load_map(city);
        // сетка — как в игре: заливка, снап портала, калитки и прунинг. Калитки
        // пишутся в карту, поэтому меш строится после них
        let navmesh = common::build_navmesh(&mut map, city);
        let build = build_polymesh_from_map(&map, radius).expect("not cancelled");
        let empty = common::empty_cells(&build);
        println!(
            "== {:?} radius {radius}: {} layers, {} of them with zero polygons: [{}]",
            city,
            build.mesh.layers.len(),
            empty.len(),
            common::listed_cells(&empty),
        );
        for &(index, cell) in &empty {
            census(&navmesh, &build, &map, index, cell);
        }
    }
}

/// Полигоны, чей охват задевает прямоугольник.
fn nearby(areas: &[PolyArea], origin: Vec2, far: Vec2) -> Vec<&PolyArea> {
    areas
        .iter()
        .filter(|area| {
            let min = area.outer.iter().copied().reduce(Vec2::min);
            let max = area.outer.iter().copied().reduce(Vec2::max);
            match (min, max) {
                (Some(min), Some(max)) => {
                    min.x <= far.x && max.x >= origin.x && min.y <= far.y && max.y >= origin.y
                }
                _ => false,
            }
        })
        .collect()
}

/// Перепись пустой клетки: что под ней по сетке игры. Вода — слой пуст законно;
/// свободный сеткой центр внутри неё — расхождение заливок; важна глубина: кольцо
/// спасения (`RESCUE_SEARCH_TILES`) должно дотянуться до места на меше.
fn census(navmesh: &Navmesh, build: &PolymeshBuild, map: &MapData, index: usize, cell: UVec2) {
    let (_, chunk) = build.chunks();
    let origin = chunk * cell.as_vec2();
    let far = chunk * (cell + UVec2::ONE).as_vec2();
    let (water, buildings) = (
        nearby(&map.water, origin, far),
        nearby(&map.buildings, origin, far),
    );
    let (steps, mut samples, mut wet, mut built) = ((chunk / COVER_STEP).as_uvec2(), 0, 0, 0);
    for sx in 0..steps.x {
        for sy in 0..steps.y {
            let probe = origin + COVER_STEP * (Vec2::new(sx as f32, sy as f32) + 0.5);
            samples += 1;
            wet += water.iter().any(|area| point_in_area(probe, area)) as i32;
            built += buildings.iter().any(|area| point_in_area(probe, area)) as i32;
        }
    }

    let (first, last) = (navmesh.to_tile(origin), navmesh.to_tile(far));
    let (mut tiles, mut free, mut seated, mut off_mesh, mut stranded) = (0, 0, 0, 0, 0);
    let mut deepest = 0.0f32;
    for x in first.x..=last.x {
        for y in first.y..=last.y {
            let tile = IVec2::new(x, y);
            let centre = navmesh.tile_center(tile);
            if centre.x < origin.x || centre.x >= far.x || centre.y < origin.y || centre.y >= far.y
            {
                continue;
            }
            tiles += 1;
            free += navmesh.is_passable(x, y) as i32;
            if !navmesh.is_passable(x, y) {
                continue;
            }
            if build.nearest_free_point(centre).is_some() {
                seated += 1; // за швом, в соседнем слое: в своём садиться не на что
                continue;
            }
            off_mesh += 1;
            let depth = (centre - origin).min(far - centre).min_element();
            deepest = deepest.max(depth);
            // тот же перебор, что у спасения в игре; глубже кольца в пустой
            // клетке меша нет нигде, кроме полосы у шва
            let rescued = nearest_tile_where(tile, RESCUE_SEARCH_TILES, |candidate| {
                let spot = navmesh.tile_center(candidate);
                (navmesh.is_passable(candidate.x, candidate.y) && build.contains(spot))
                    .then_some(())
            })
            .is_some();
            stranded += i32::from(!rescued);
        }
    }
    println!(
        "   cell ({}, {}) = layer {index}: x {:.0}-{:.0}, y {:.0}-{:.0}; cover: {} % water, {} % buildings ({samples} samples)",
        cell.x,
        cell.y,
        origin.x,
        far.x,
        origin.y,
        far.y,
        100 * wet / samples.max(1),
        100 * built / samples.max(1),
    );
    println!(
        "      {tiles} tile centres, {free} free by the grid: {seated} seat across the seam, {off_mesh} off the mesh, {stranded} beyond the rescue ring ({RESCUE_SEARCH_TILES} tiles); deepest off-mesh centre {deepest:.0} m from the cell edge"
    );
}

fn load_map(city: City) -> MapData {
    if !Store::local().extract_path(&city.extract()).exists() {
        println!("== {city:?}: no OSM cache, downloading ...");
    }
    let mut fetch = fetch_from_mirrors(&city.extract());
    load(
        &Store::local(),
        &city.extract(),
        ParseKnobs::default(),
        &mut finish,
        Some(&mut fetch),
        &mut |_| {},
    )
    .unwrap_or_else(|error| panic!("no map for {city:?}: {error}"))
}
