use super::*;
use qwe_osm::StructureKind;

fn structure(kind: StructureKind, radius: f32, height: f32) -> Structure {
    Structure {
        at: Vec2::ZERO,
        radius,
        height,
        kind,
        osm_id: None,
    }
}

// --- слой в мире --------------------------------------------------------
//
// Тесты на адаптер: то, что крейт не знает — имена, места в z-лестнице и
// материалы пяти слоёв, и перевод режима высот игры в три ответа крейта.
// Сам рисунок (свип тени, стена половиной, кромка, тумблер) проверяет
// `crates/qwe_osm/src/layers/industry/tests.rs`.

/// Пять слоёв снизу вверх, ровно в том порядке, в каком они уходят в мир.
const LAYERS: [&str; 5] = [
    "pipe_shadows",
    "pipes",
    "industry_shadows",
    "industry_walls",
    "industry_tops",
];

fn chimney() -> Structure {
    structure(StructureKind::Chimney, 2.5, 60.0)
}

fn visible() -> IndustryStyle {
    IndustryStyle { visible: true }
}

#[test]
fn a_cylinder_builds_five_layers_bottom_up() {
    let (layers, report) = mesh_industry(
        &[chimney()],
        &[],
        BuildingHeightMode::ExtrusionShadowsTint,
        &visible(),
    );

    let names: Vec<&str> = layers.iter().map(|layer| layer.name).collect();
    assert_eq!(names, LAYERS);
    for pair in layers.windows(2) {
        assert!(
            pair[0].z < pair[1].z,
            "{} лежит не ниже {}",
            pair[0].name,
            pair[1].name
        );
    }
    assert_eq!(report.structures, 1);
    assert!(!report.hidden);
    assert!(report.vertices > 0);
}

#[test]
fn only_the_shadows_are_blended() {
    let (layers, _) = mesh_industry(
        &[chimney()],
        &[],
        BuildingHeightMode::ExtrusionShadowsTint,
        &visible(),
    );

    // блендинг нужен ровно тому, что полупрозрачно: верх и стена непрозрачны
    for layer in &layers {
        let expected = if layer.name.contains("shadow") {
            MaterialSpec::Blend
        } else {
            MaterialSpec::Flat
        };
        assert_eq!(layer.material, expected, "{}", layer.name);
    }
}

/// Выключенный тумблер — описанные пустые слои, а не «нет слоёв»: деспавн в
/// адаптере безусловен, и второй дороги, на которой можно его забыть, нет.
#[test]
fn the_toggle_off_keeps_the_five_layers_described() {
    let (layers, report) = mesh_industry(
        &[chimney()],
        &[],
        BuildingHeightMode::ExtrusionShadowsTint,
        &IndustryStyle { visible: false },
    );

    assert!(report.hidden);
    assert_eq!(
        report.to_string(),
        "industry: hidden (1 structures, 0 pipes)"
    );
    let names: Vec<&str> = layers.iter().map(|layer| layer.name).collect();
    assert_eq!(names, LAYERS);
    assert!(layers.iter().all(|layer| layer.builder.is_empty()));
}

/// Цилиндр рисуется «как дом» во всех пяти режимах: тень у него ровно там, где
/// у домов длинные тени, стена — там, где дома кренятся, а верх — всегда.
/// Список режимов — у игры, и оба слоя обязаны спрашивать его одинаково.
#[test]
fn every_height_mode_draws_a_cylinder_as_it_draws_the_houses() {
    for mode in BuildingHeightMode::ALL {
        let (layers, _) = mesh_industry(&[chimney()], &[], mode, &visible());
        let count = |name: &str| {
            layers
                .iter()
                .find(|layer| layer.name == name)
                .unwrap_or_else(|| panic!("{name} описан в любом режиме"))
                .builder
                .vertex_count()
        };
        assert_eq!(
            count("industry_shadows") > 0,
            mode.casts_shadows(),
            "тень: {mode:?}"
        );
        assert_eq!(count("industry_walls") > 0, mode.lifts(), "стена: {mode:?}");
        assert!(count("industry_tops") > 0, "верх: {mode:?}");
    }
}
