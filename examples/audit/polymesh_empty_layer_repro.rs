//! Репро падения polymesh: чанк, целиком накрытый препятствием (река,
//! сплошная застройка), даёт слой без полигонов, и `Layer::bake` на нём уходит
//! в бесконечную рекурсию `BVH2d::build` — процесс умирает с `stack overflow`
//! ещё до лога `polymesh baked`.
//!
//! Проходит все города панели и печатает, сколько чанков у каждого пустые.
//! Недостающую карту OSM приносит та же дверь, что и игра
//! (`qwe_osm_loader::download::load` с загрузчиком зеркал): сеть, проверка
//! ответа, кеш и снапшот — общие.
//!
//! ```text
//! cargo run --example polymesh_empty_layer_repro -- [radius] [city ...]
//! ```

use qwe::city::City;
use qwe::map::osm::assemble::finish;
use qwe::navigation::build_polymesh_from_map;
use qwe_osm::MapData;
use qwe_osm::model::ParseKnobs;
use qwe_osm_loader::download::{fetch_from_mirrors, load};
use qwe_osm_loader::store::Store;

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
        let map = load_map(city);
        let build = build_polymesh_from_map(&map, radius).expect("not cancelled");
        let empty: Vec<(u32, u32)> = build
            .mesh
            .layers
            .iter()
            .enumerate()
            .filter(|(_, layer)| layer.polygons.is_empty())
            .map(|(index, _)| {
                let (grid, _) = build.chunks();
                (index as u32 % grid.x, index as u32 / grid.x)
            })
            .collect();
        println!(
            "== {:?} radius {radius}: {} layers, {} of them with zero polygons: {empty:?}",
            city,
            build.mesh.layers.len(),
            empty.len(),
        );
    }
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
