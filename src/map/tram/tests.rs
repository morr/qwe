use super::*;
use crate::camera::{MAX_ZOOM, MIN_ZOOM};
use qwe_osm::{RailKind, fixture};

/// Обе границы диапазона зума камеры покрыты ступенями, ступень не убывает с
/// ростом зума, а зум ровно на границе попадает в верхнюю ступень.
#[test]
fn tram_bucket_covers_the_zoom_range() {
    let bucket_for_zoom = |zoom: f32| TramZoomBucket::for_zoom(zoom).index;
    assert_eq!(bucket_for_zoom(MIN_ZOOM), 0);
    assert_eq!(bucket_for_zoom(MAX_ZOOM), TRAM_LODS.len() - 1);

    let mut previous = 0;
    for step in 0..=(MAX_ZOOM * 100.0) as u32 {
        let zoom = step as f32 * 0.01;
        let bucket = bucket_for_zoom(zoom);
        assert!(bucket >= previous, "bucket dropped at zoom {zoom}");
        previous = bucket;
    }

    for (index, lod) in TRAM_LODS.iter().enumerate().take(TRAM_LODS.len() - 1) {
        assert_eq!(bucket_for_zoom(lod.max_zoom), index + 1);
    }
}

/// «Почти gizmo»: на обоих концах каждой ступени линия остаётся в пределах
/// 1–3.2 экранных пикселей. Таблица — крейта (`qwe_osm::layers::tram::TRAM_LODS`),
/// а экранная толщина считается от диапазона зума камеры, поэтому тест здесь.
#[test]
fn tram_line_stays_near_screen_width() {
    let mut min_zoom = MIN_ZOOM;
    for lod in &TRAM_LODS {
        let max_zoom = lod.max_zoom.min(MAX_ZOOM);
        for zoom in [min_zoom, max_zoom] {
            let px = lod.line_width / zoom;
            assert!((1.0..=3.2).contains(&px), "line {px} px at zoom {zoom}");
        }
        min_zoom = max_zoom;
    }
}

/// Шпалы не сливаются в массу: шаг на экране не меньше ~10 px даже у дальнего
/// края ступени, а сама шпала длиннее и линии, и собственной толщины.
#[test]
fn tram_ties_stay_sparse_on_screen() {
    for lod in &TRAM_LODS {
        let Some(tie) = &lod.tie else { continue };
        let worst_zoom = lod.max_zoom.min(MAX_ZOOM);
        assert!(
            tie.spacing / worst_zoom >= 10.0,
            "ties merge at zoom {worst_zoom}"
        );
        assert!(tie.length > lod.line_width);
        assert!(tie.length > tie.thickness);
    }
}

// --- слой в мире ---------------------------------------------------------
//
// Рисунок — крейт (`qwe_osm::layers::tram`), и его геометрия и тумблер
// проверены там. Здесь — то, что расставляет игра: имя, высота и материал.

fn tram_line() -> RailLine {
    RailLine {
        kind: RailKind::Tram,
        ..fixture::rail(vec![Vec2::new(100.0, 100.0), Vec2::new(600.0, 100.0)], 1.2)
    }
}

/// Ближняя ступень: и линия, и шпалы.
fn near_bucket() -> TramZoomBucket {
    TramZoomBucket::for_zoom(MIN_ZOOM)
}

#[test]
fn a_tram_line_builds_one_flat_layer() {
    let (layers, report) = mesh_tram(near_bucket(), &TramStyle { visible: true }, &[tram_line()]);

    assert_eq!(layers.len(), 1, "линия и шпалы одного цвета — один меш");
    assert_eq!(layers[0].name, "tram");
    assert_eq!(layers[0].z, Z_TRAM);
    assert_eq!(layers[0].material, MaterialSpec::Flat);
    assert_eq!(report.tracks, 1);
    assert!(!report.hidden);
    assert!(report.vertices > 0);
}

// --- дубль входа ----------------------------------------------------------
//
// Вход в мир мешит слой дважды (пин — `roads/tests/adopt.rs::
// the_entry_meshes_the_tram_layer_twice`): цепочка входа безусловно, а первым
// кадром `Update` — страж по безусловно положенному `TramTracks`. Здесь —
// почему дубль не снимается заменой сырого `resource_changed` на `retuned`.

/// Повторная вставка существующего ресурса (`insert_resource` поверх) помечает
/// его изменённым, но не добавленным: тик `added` пишется только при первом
/// появлении ресурса в мире (bevy_ecs 0.20.1, `storage/table/column.rs` —
/// `Column::replace` трогает один `changed`, `Column::initialize` — оба).
/// Условие, которое уже гонялось хотя бы раз, читает повторную вставку как
/// поворот ручки: `retuned` истинен ровно как сырой `resource_changed`. Пин
/// статус-кво движка (№169).
#[test]
fn a_reinserted_resource_is_retuned() {
    #[derive(Resource, Default, PartialEq, Debug)]
    struct Probe(u32);
    #[derive(Resource, Default)]
    struct Seen(Vec<bool>);

    let mut app = App::new();
    app.init_resource::<Probe>()
        .init_resource::<Seen>()
        .add_systems(
            Update,
            |probe: Option<Res<Probe>>, mut seen: ResMut<Seen>| {
                seen.0.push(retuned(probe));
            },
        );
    // кадр 1: ресурс только появился — добавлен, не покручен
    app.update();
    // повторная вставка поверх существующего — новое значение
    app.world_mut().insert_resource(Probe(7));
    app.update();
    // и равное: `insert_resource` значения не сверяет
    app.world_mut().insert_resource(Probe(7));
    app.update();

    assert_eq!(
        app.world().resource::<Seen>().0,
        vec![false, true, true],
        "повторная вставка читается `retuned` как поворот ручки: добавленным \
         ресурс больше не числится"
    );
}
