use super::*;
use crate::camera::{MAX_ZOOM, MIN_ZOOM};
use qwe_osm::fixture;

/// Ширины балласта из OSM (`qwe_osm_loader::parse::tags`): магистральный путь,
/// light_rail / метро, заброшенный. Экранные пороги обязаны держаться на
/// **каждой** — колея одна, а шпала и штрих считаются от балласта.
const BEDS: [f32; 3] = [5.0, 4.0, 3.5];

/// Ширина балласта магистрального пути — для слоя целиком.
const NOMINAL_BED: f32 = 5.0;

/// Обе границы диапазона зума камеры покрыты ступенями, ступень не убывает с
/// ростом зума, а зум ровно на границе попадает в верхнюю ступень.
#[test]
fn rail_bucket_covers_the_zoom_range() {
    let bucket_for_zoom = |zoom: f32| RailZoomBucket::for_zoom(zoom).index;
    assert_eq!(bucket_for_zoom(MIN_ZOOM), 0);
    assert_eq!(bucket_for_zoom(MAX_ZOOM), RAIL_LODS.len() - 1);

    let mut previous = 0;
    for step in 0..=(MAX_ZOOM * 100.0) as u32 {
        let zoom = step as f32 * 0.01;
        let bucket = bucket_for_zoom(zoom);
        assert!(bucket >= previous, "bucket dropped at zoom {zoom}");
        previous = bucket;
    }

    for (index, lod) in RAIL_LODS.iter().enumerate().take(RAIL_LODS.len() - 1) {
        assert_eq!(bucket_for_zoom(lod.max_zoom), index + 1);
    }
}

/// Экранные размеры на **худшем** краю каждой ступени и на каждой ширине
/// балласта из парсера: путь не должен ни слипаться в сплошную массу, ни
/// истончаться до невидимого волоска.
///
/// Таблица ступеней — крейта (`qwe_osm::layers::rail::RAIL_LODS`), а худший
/// край считается от диапазона зума камеры, поэтому тест живёт здесь.
#[test]
fn rail_marks_stay_legible_on_screen() {
    for (nominal, (index, lod)) in BEDS
        .into_iter()
        .flat_map(|nominal| RAIL_LODS.iter().enumerate().map(move |lod| (nominal, lod)))
    {
        let max_zoom = lod.max_zoom.min(MAX_ZOOM);
        let bed = nominal.max(lod.min_bed);
        assert!(
            bed / max_zoom >= 1.8,
            "bucket {index}, bed {nominal}: ballast {} px",
            bed / max_zoom
        );

        if let Some(tie) = &lod.tie {
            assert!(
                tie.spacing / max_zoom >= 6.0,
                "bucket {index}: ties merge at {} px apart",
                tie.spacing / max_zoom
            );
            assert!(
                tie.thickness / max_zoom >= 1.2,
                "bucket {index}: tie {} px thick",
                tie.thickness / max_zoom
            );
            // шпала лежит поперёк балласта, но не торчит из-под него
            assert!(tie.length_scale > 0.0 && tie.length_scale < 1.0);
            assert!(
                bed * tie.length_scale > tie.thickness,
                "bucket {index}, bed {nominal}: tie shorter than it is thick"
            );
            // доля шпалы в шаге держится около настоящих 40% (0.26 м на 0.65):
            // упадёт — шпалы перестанут быть текстурой, станут редкими метками,
            // и две белые нитки перевесят их в лестницу
            let duty = tie.thickness / tie.spacing;
            assert!(
                (0.35..=0.45).contains(&duty),
                "bucket {index}: ties fill {duty} of the step"
            );
        }

        if let Some(steel) = &lod.steel {
            let width = steel.width / max_zoom;
            assert!(
                (1.0..=3.5).contains(&width),
                "bucket {index}: rail {width} px"
            );
            // две нитки обязаны читаться порознь, иначе это одна полоса —
            // колея абсолютная, поэтому зазор один на любой балласт
            let gauge = steel.gauge;
            assert!(
                (gauge - steel.width) / max_zoom >= 4.0,
                "bucket {index}: rails merge {} px apart",
                (gauge - steel.width) / max_zoom
            );
            assert!(
                gauge < bed,
                "bucket {index}, bed {nominal}: gauge wider than the ballast"
            );
            // нитки лежат на шпалах, а не торчат за их концы — на самом узком
            // балласте это и есть предел абсолютной колеи
            let tie = lod
                .tie
                .as_ref()
                .expect("rails without ties are refused above");
            assert!(
                gauge + steel.width <= bed * tie.length_scale,
                "bucket {index}, bed {nominal}: rails overhang the ties"
            );
        }

        if let Some(dash) = &lod.dash {
            assert!(
                dash.length / max_zoom >= 4.0 && dash.gap / max_zoom >= 4.0,
                "bucket {index}: dashes merge at zoom {max_zoom}"
            );
            // штрих обязан лежать внутри балласта, иначе он читается как
            // вторая линия рядом с путём
            assert!(dash.width_scale > 0.0 && dash.width_scale < 1.0);
            // ...но при этом быть виден: половина балласта, поднятого `min_bed`
            // (4.5 м из девяти на последней ступени), — ровно пиксель на её
            // дальнем краю
            assert!(
                bed * dash.width_scale / max_zoom >= 1.0,
                "bucket {index}, bed {nominal}: dash under a pixel"
            );
        }
    }
}

// --- слой в мире ---------------------------------------------------------
//
// Рисунок пути — крейт (`qwe_osm::layers::rail`), и его геометрия проверена
// там. Здесь — то, что расставляет игра: имена слоёв, их порядок по высоте и
// материал.

/// Путь через полкилометра карты — чтобы на любой ступени было что рисовать.
fn straight_track() -> Vec<Vec2> {
    vec![Vec2::new(100.0, 100.0), Vec2::new(600.0, 100.0)]
}

/// Ближняя ступень: и шпалы, и сталь на месте.
fn near_bucket() -> RailZoomBucket {
    RailZoomBucket::for_zoom(MIN_ZOOM)
}

#[test]
fn a_track_builds_its_layers_bottom_up() {
    let rails = [fixture::rail(straight_track(), NOMINAL_BED)];
    let (layers, report) = mesh_rails(near_bucket(), &rails);

    let names: Vec<&str> = layers.iter().map(|layer| layer.name).collect();
    assert_eq!(
        names,
        [
            "rail_ballast",
            "rail_ties",
            "rail_steel",
            "rail_bridge_ballast",
            "rail_bridge_ties",
            "rail_bridge_steel",
        ]
    );

    // три меша, а не один, ровно потому же, почему их три и в мире: шпала
    // обязана лежать выше **любого** балласта, иначе развязка расслаивается
    for pair in layers.windows(2) {
        assert!(
            pair[0].z < pair[1].z,
            "{} лежит не ниже {}",
            pair[0].name,
            pair[1].name
        );
    }
    assert_eq!(report.tracks, 1);
    assert!(report.vertices > 0);
}

#[test]
fn every_rail_layer_is_flat() {
    let rails = [fixture::rail(straight_track(), NOMINAL_BED)];
    let (layers, _) = mesh_rails(near_bucket(), &rails);

    // путь и так весь из щебня, шпал и стали — фактура поверхности ему ни к чему
    for layer in &layers {
        assert_eq!(layer.material, MaterialSpec::Flat, "{}", layer.name);
    }
}

// --- путепровод и переезд (R35) -------------------------------------------

/// Путь на мосту ложится своими слоями над настилом моста, а не на землю
/// под ним: иначе мост поверх дороги рисовался как путь, проложенный по
/// асфальту (Орёл, 7245, 728). Что рисунок лёг в мостовые меши и без откоса,
/// проверяет крейт (`qwe_osm::layers::rail`); здесь — только высота.
#[test]
fn a_track_on_a_bridge_is_drawn_above_the_deck() {
    let mut overpass = fixture::rail(straight_track(), NOMINAL_BED);
    overpass.bridge = true;
    let (layers, report) = mesh_rails(near_bucket(), &[overpass]);

    let bridge_ballast = layers
        .iter()
        .find(|layer| layer.name == "rail_bridge_ballast")
        .unwrap();
    assert!(
        bridge_ballast.z > crate::map::z::Z_BRIDGE,
        "путь над плитой"
    );
    assert_eq!(report.bridges, 1);
}

// настил переезда лежит между шпалами и нитками: рельсы идут поверх него
const _: () = assert!(
    Z_RAIL_TIE < crate::map::z::Z_RAIL_CROSSING && crate::map::z::Z_RAIL_CROSSING < Z_RAIL_STEEL
);
