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

/// Вход в мир — одна сборка: строка `industry:` на входе одна. Цепочка входа
/// мешит безусловно, а страж первым кадром `Update` молчит — все три условия
/// на `retuned`, и на входе ни один из них не пишет (№167; трамвай —
/// противоположный случай, пин в `roads/tests/adopt.rs`). Счёт — по смене
/// сущностей: пересборка деспавнит слои и спавнит заново, с другим поколением.
#[test]
fn the_entry_meshes_the_industry_layer_once() {
    use std::collections::BTreeSet;

    use bevy::ecs::system::RunSystemOnce;

    use crate::map::buildings::material::{RoofMaterial, RoofStyle};
    use crate::map::roads::paint::PaintMaterial;
    use crate::map::surface::{
        SurfaceMaterial, SurfaceStyle, init_flat_materials, init_surface_materials,
    };
    use crate::map::trees::CrownMaterial;

    let mut app = App::new();
    {
        let world = app.world_mut();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<ColorMaterial>>();
        world.init_resource::<Assets<SurfaceMaterial>>();
        world.init_resource::<Assets<PaintMaterial>>();
        // полный набор `LayerMaterials`: теневые и кроны — тоже его поля
        world.init_resource::<Assets<RoofMaterial>>();
        world.init_resource::<Assets<CrownMaterial>>();
        world.insert_resource(SurfaceStyle::default());
        world.insert_resource(RoofStyle::default());
        world.run_system_once(init_flat_materials).unwrap();
        world.run_system_once(init_surface_materials).unwrap();
        world
            .run_system_once(crate::map::buildings::material::init_roof_material)
            .unwrap();
        world
            .run_system_once(crate::map::trees::init_crown_material)
            .unwrap();
        let mut map = WorldMap::default();
        map.structures.push(chimney());
        world.insert_resource(map);
        world.insert_resource(BuildingHeightMode::ExtrusionShadowsTint);
        world.insert_resource(visible());
    }
    app.add_systems(Update, rebuild_industry.run_if(rebuilds_on()));
    let ids = |world: &mut World| -> BTreeSet<Entity> {
        world
            .query_filtered::<Entity, With<IndustryLayerTag>>()
            .iter(world)
            .collect()
    };

    // холодный вход: цепочка входа положила непустые слои (трубы без трубопроводов
    // пусты и не спавнятся), первый `Update` молчит
    app.world_mut().run_system_once(rebuild_industry).unwrap();
    let cold = ids(app.world_mut());
    assert_eq!(cold.len(), 3, "тень цилиндра, стена и верх; проба слепа");
    app.update();
    assert_eq!(
        ids(app.world_mut()),
        cold,
        "первый Update после входа пересобрал слой"
    );

    // смена города: сцена ушла, вход положил слои заново — и снова молча первым кадром
    for entity in &cold {
        app.world_mut().despawn(*entity);
    }
    app.world_mut().run_system_once(rebuild_industry).unwrap();
    let switched = ids(app.world_mut());
    assert_ne!(switched, cold, "вход не переложил слои — проба слепа");
    app.update();
    assert_eq!(
        ids(app.world_mut()),
        switched,
        "первый Update после смены города пересобрал слой"
    );

    // контроль: правку тумблера страж ловит — слой пересобран и снят
    app.world_mut().resource_mut::<IndustryStyle>().visible = false;
    app.update();
    assert!(
        ids(app.world_mut()).is_empty(),
        "выключенный тумблер не снял слой"
    );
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
