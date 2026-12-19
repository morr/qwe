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

/// Рестарт по R оставляет в мире слои, вошедшие своей пересборкой (№168):
/// `restart::on_restart` деспавнит одних пешек и состояний не проходит —
/// `OnEnter(Playing)` для него не стреляет, — а ни один обсервер `WorldStarted`
/// карту не читает. Стойка — как у пина входа выше, плюс вагоны, трамвай и
/// настоящий `RestartPlugin`: пешка в стойке доказывает, что рестарт случился.
/// Владельцев обсерверов `WorldStarted` в стойке нет — событие уходит в пустоту;
/// «обсерверы слоёв не читают» со всеми владельцами держит `resets` ниже.
/// Отсчёт ведётся после первого кадра `Update` — дубль трамвая на входе
/// (`roads/tests/adopt.rs::the_entry_meshes_the_tram_layer_twice`) не рестарт.
/// Камеры в стойке нет: ступени зума стоят, как при рестарте со стартовым
/// видом. Живая камера возвращается к стартовому виду
/// (`camera.rs::on_restart_place_camera`), и переход порога пересобирает слой
/// как всякий зум — это не дело рестарта.
#[test]
fn a_restart_keeps_the_layers_that_enter_by_their_own_rebuild() {
    use std::collections::BTreeSet;
    use std::sync::{Arc, RwLock};

    use bevy::ecs::query::QueryFilter;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::input::InputPlugin;
    use bevy::state::app::StatesPlugin;

    use crate::human::{Human, HumanStyle, PopulationSize};
    use crate::loading::AppState;
    use crate::map::TramTracks;
    use crate::map::buildings::material::{RoofMaterial, RoofStyle};
    use crate::map::roads::paint::PaintMaterial;
    use crate::map::surface::{
        SurfaceMaterial, SurfaceStyle, init_flat_materials, init_surface_materials,
    };
    use crate::map::tram::{TramLayerTag, TramStyle, TramZoomBucket, rebuild_tram};
    use crate::map::trees::CrownMaterial;
    use crate::map::wagons::{WagonLayerTag, WagonZoomBucket, rebuild_wagons};
    use crate::navigation::{ArcNavmesh, Navmesh};
    use crate::restart::{RestartEvent, RestartPlugin};
    use crate::rng::WorldSeed;
    use crate::silhouette::Silhouettes;
    use qwe_osm::{RailKind, RailLine, ServiceTrack, fixture};

    /// Сущности слоя по фильтру: пересборка меняет их все (`swap_layers`).
    fn ids<F: QueryFilter>(world: &mut World) -> BTreeSet<Entity> {
        world.query_filtered::<Entity, F>().iter(world).collect()
    }
    let layers = |world: &mut World| {
        (
            ids::<With<IndustryLayerTag>>(world),
            ids::<With<WagonLayerTag>>(world),
            ids::<With<TramLayerTag>>(world),
        )
    };

    let mut app = App::new();
    {
        let world = app.world_mut();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<ColorMaterial>>();
        world.init_resource::<Assets<SurfaceMaterial>>();
        world.init_resource::<Assets<PaintMaterial>>();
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
        // парк из пяти станционных путей — как `yard(.., 5)` в `wagons/tests.rs`
        let mut map = WorldMap::default();
        map.structures.push(chimney());
        map.rails = (0..5)
            .map(|index| RailLine {
                points: vec![
                    Vec2::new(100.0, 100.0 + 5.3 * index as f32),
                    Vec2::new(700.0, 100.0 + 5.3 * index as f32),
                ],
                width: 5.0,
                kind: RailKind::Active,
                service: Some(ServiceTrack::Siding),
                bridge: false,
                osm_id: None,
            })
            .collect();
        world.insert_resource(map);
        world.insert_resource(BuildingHeightMode::ExtrusionShadowsTint);
        world.insert_resource(visible());
        world.insert_resource(WagonZoomBucket::at(0));
        world.insert_resource(TramStyle { visible: true });
        world.insert_resource(TramZoomBucket::at(0));
        world.init_resource::<TramTracks>();
        // пятёрка `PopulationSpawn`: без неё `on_restart` не пройдёт валидацию
        world.insert_resource(ArcNavmesh(Arc::new(RwLock::new(Navmesh::default()))));
        world.insert_resource(HumanStyle::default());
        world.insert_resource(WorldSeed::default());
        world.insert_resource(PopulationSize(1));
        world.init_resource::<Silhouettes>();
    }
    app.add_plugins((MinimalPlugins, InputPlugin, StatesPlugin))
        .insert_state(AppState::Playing)
        .set_error_handler(bevy::ecs::error::warn)
        .add_plugins(RestartPlugin)
        .add_systems(
            Update,
            (
                rebuild_industry.run_if(rebuilds_on()),
                rebuild_wagons.run_if(crate::map::wagons::rebuilds_on()),
                rebuild_tram.run_if(crate::map::tram::rebuilds_on()),
            ),
        );
    // прогрев: у `retuned` появляется «прошлое»; кадр не в счёт
    app.update();

    // вход в мир: звенья цепочки `OnEnter(Playing)` — руками, как у пина входа
    app.world_mut().increment_change_tick();
    app.world_mut().insert_resource(TramTracks(vec![RailLine {
        kind: RailKind::Tram,
        ..fixture::rail(vec![Vec2::new(100.0, 100.0), Vec2::new(600.0, 100.0)], 1.2)
    }]));
    app.world_mut().run_system_once(rebuild_industry).unwrap();
    app.world_mut().run_system_once(rebuild_wagons).unwrap();
    app.world_mut().run_system_once(rebuild_tram).unwrap();

    // первый `Update` после входа — известный дубль трамвая (№167): слой переложен
    app.update();
    let at_rest = layers(app.world_mut());
    assert_eq!(at_rest.0.len(), 3, "тень, стена и верх; проба слепа");
    assert_eq!(at_rest.1.len(), 1, "вагоны одним мешем; проба слепа");
    assert_eq!(at_rest.2.len(), 1, "трамвай одним мешем; проба слепа");
    app.update();
    assert_eq!(layers(app.world_mut()), at_rest, "вход не устоялся");

    // рестарт: пешка уходит — в стойке сработал настоящий `on_restart`
    let pawn = app.world_mut().spawn(Human).id();
    app.world_mut().trigger(RestartEvent { to_portal: false });
    app.update();
    assert!(
        app.world().get_entity(pawn).is_err(),
        "рестарт в стойке не случился — проба слепа"
    );
    assert_eq!(
        layers(app.world_mut()),
        at_rest,
        "рестарт пересобрал или снял слой, вошедший своей пересборкой"
    );
    app.update();
    assert_eq!(
        layers(app.world_mut()),
        at_rest,
        "второй кадр после рестарта пересобрал слой"
    );
}

// ── угол №120: все сбросы прогона и слои карты ──────────────────────────────

/// Пин выше не несёт ни одного владельца обсервера `WorldStarted` — событие уходит
/// в пустоту. Здесь оно доходит до всех девяти: двор повтора несёт плагины всех
/// владельцев, кроме `SimTimePlugin` (исключение из `determinism/replay.rs`), его
/// стойка добавляет сама; в мире — три слоя своей пересборкой; переходы состояний
/// и объявление старта настоящие (`SimBootPlugin`). Двор повтора к возврату уже
/// в `Live`, так что мир со слоями входит полным кругом `Loading → Playing → Live`.
mod resets {
    use std::collections::BTreeSet;

    use bevy::ecs::query::QueryFilter;
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::determinism::SimTick;
    use crate::loading::{AppState, PlayPhase, WorldStarted};
    use crate::map::TramTracks;
    use crate::map::buildings::material::{RoofMaterial, RoofStyle};
    use crate::map::roads::paint::PaintMaterial;
    use crate::map::surface::{
        SurfaceMaterial, SurfaceStyle, init_flat_materials, init_surface_materials,
    };
    use crate::map::tram::{TramLayerTag, TramStyle, TramZoomBucket, rebuild_tram};
    use crate::map::trees::CrownMaterial;
    use crate::map::wagons::{WagonLayerTag, WagonZoomBucket, rebuild_wagons};
    use crate::navigation::Navmesh;
    use crate::restart::RestartEvent;
    use crate::sim_time::SimClock;
    use crate::telemetry::Telemetry;
    use qwe_osm::{RailKind, RailLine, ServiceTrack, fixture};

    /// Сколько раз мир объявлял старт — проба слепоты: событие обязано дойти.
    #[derive(Resource, Default)]
    struct Announcements(u32);

    /// Сущности слоя по фильтру: пересборка меняет их все (`swap_layers`).
    fn ids<F: QueryFilter>(world: &mut World) -> BTreeSet<Entity> {
        world.query_filtered::<Entity, F>().iter(world).collect()
    }

    type Layers = (BTreeSet<Entity>, BTreeSet<Entity>, BTreeSet<Entity>);

    fn layers(world: &mut World) -> Layers {
        (
            ids::<With<IndustryLayerTag>>(world),
            ids::<With<WagonLayerTag>>(world),
            ids::<With<TramLayerTag>>(world),
        )
    }

    fn layers_are_there(app: &mut App) -> Layers {
        let at_rest = layers(app.world_mut());
        assert_eq!(at_rest.0.len(), 3, "тень, стена и верх; проба слепа");
        assert!(!at_rest.1.is_empty(), "вагонов нет; проба слепа");
        assert!(!at_rest.2.is_empty(), "трамвая нет; проба слепа");
        at_rest
    }

    /// Прогон «пожил»: тики, счётчики и часы несут прошлое.
    fn lived_in(app: &mut App) {
        let world = app.world_mut();
        world.resource_mut::<SimTick>().0 = 100_000;
        world.resource_mut::<Telemetry>().killed = 1_000_000;
        world.resource_mut::<SimClock>().elapsed = 1.0e6;
    }

    /// Прошлого нет: сбросы сработали — в том числе обсервер `SimTimePlugin`.
    fn past_is_gone(app: &App) {
        let tick = app.world().resource::<SimTick>().0;
        let killed = app.world().resource::<Telemetry>().killed;
        let elapsed = app.world().resource::<SimClock>().elapsed;
        assert!(
            tick < 1_000 && killed < 1_000 && elapsed < 60.0,
            "прошлое пережило сброс: {tick} {killed} {elapsed}"
        );
    }

    fn announced(app: &App) -> u32 {
        app.world().resource::<Announcements>().0
    }

    fn go(app: &mut App, state: AppState) {
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(state);
        app.update();
    }

    /// Прогрев → `Live`: объявление старта — `SimBootPlugin`.
    fn to_live(app: &mut App) {
        app.world_mut()
            .resource_mut::<NextState<PlayPhase>>()
            .set(PlayPhase::Warmup);
        app.update();
        app.world_mut()
            .resource_mut::<NextState<PlayPhase>>()
            .set(PlayPhase::Live);
        app.update();
    }

    /// Стойка: двор повтора (детерминированный прогон, плоский A*), `SimTimePlugin`,
    /// материалы слоёв и вход цепочкой `OnEnter(Playing)`. Возврат — мир со слоями
    /// в `Live`, старт объявлен один раз.
    fn reset_yard() -> App {
        let yard = crate::map::world_fixtures::crowded_yard();
        let mut navmesh = Navmesh::default();
        navmesh.fill_from_mapdata(&yard.map);
        let mut app = crate::determinism::replay::replay_app(yard.map, navmesh, yard.portal, 7, 16);
        {
            let world = app.world_mut();
            world.init_resource::<Assets<Mesh>>();
            world.init_resource::<Assets<ColorMaterial>>();
            world.init_resource::<Assets<SurfaceMaterial>>();
            world.init_resource::<Assets<PaintMaterial>>();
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
            {
                // парк из пяти станционных путей — как в пине рестарта выше
                let map = &mut *world.resource_mut::<WorldMap>();
                map.structures.push(chimney());
                map.rails = (0..5)
                    .map(|index| RailLine {
                        points: vec![
                            Vec2::new(100.0, 100.0 + 5.3 * index as f32),
                            Vec2::new(700.0, 100.0 + 5.3 * index as f32),
                        ],
                        width: 5.0,
                        kind: RailKind::Active,
                        service: Some(ServiceTrack::Siding),
                        bridge: false,
                        osm_id: None,
                    })
                    .collect();
            }
            world.insert_resource(BuildingHeightMode::ExtrusionShadowsTint);
            world.insert_resource(visible());
            world.insert_resource(WagonZoomBucket::at(0));
            world.insert_resource(TramStyle { visible: true });
            world.insert_resource(TramZoomBucket::at(0));
            // трамвайный путь — иначе трамвайного слоя нет
            world.insert_resource(TramTracks(vec![RailLine {
                kind: RailKind::Tram,
                ..fixture::rail(vec![Vec2::new(100.0, 100.0), Vec2::new(600.0, 100.0)], 1.2)
            }]));
            world.init_resource::<Announcements>();
            world.add_observer(|_: On<WorldStarted>, mut told: ResMut<Announcements>| told.0 += 1);
        }
        app.add_plugins(crate::sim_time::SimTimePlugin).add_systems(
            OnEnter(AppState::Playing),
            (rebuild_industry, rebuild_wagons, rebuild_tram).chain(),
        );
        go(&mut app, AppState::Loading);
        go(&mut app, AppState::Playing);
        to_live(&mut app);
        app
    }

    /// Рестарт по R при всех сбросах прогона: событие доходит до девяти
    /// обсерверов, и ни один не трогает слой, вошедший своей пересборкой.
    #[test]
    fn a_restart_with_every_run_reset_present_keeps_the_layers() {
        let mut app = reset_yard();
        assert_eq!(
            announced(&app),
            1,
            "мир со слоями не объявил старт — стойка слепа"
        );
        let at_rest = layers_are_there(&mut app);
        lived_in(&mut app);

        app.world_mut().trigger(RestartEvent::default());
        app.update();
        app.update();

        assert_eq!(announced(&app), 2, "рестарт не объявил старт — проба слепа");
        assert_eq!(
            layers(app.world_mut()),
            at_rest,
            "рестарт при всех сбросах снял слой"
        );
        past_is_gone(&app);
    }

    /// Смена города: слои нового мира входят цепочкой `OnEnter(Playing)`, а старт
    /// объявляется позже, на входе в `Live`, — обсерверы видят готовый новый мир,
    /// и ни один его слой не трогает.
    #[test]
    fn a_live_entry_with_every_run_reset_present_keeps_the_layers_of_the_new_world() {
        let mut app = reset_yard();
        let first = layers_are_there(&mut app);
        lived_in(&mut app);

        // уход: сцену снимает `DespawnOnExit`
        go(&mut app, AppState::Loading);
        let gone = layers(app.world_mut());
        assert!(
            gone.0.is_empty() && gone.1.is_empty() && gone.2.is_empty(),
            "сцена не ушла — проба слепа"
        );

        // вход нового мира: слои легли, старт ещё не объявлен
        go(&mut app, AppState::Playing);
        let fresh = layers_are_there(&mut app);
        assert_ne!(
            fresh, first,
            "слой нового мира — прежние сущности: сцена не уходила"
        );
        assert_eq!(
            announced(&app),
            1,
            "вход в `Playing` объявил старт — стойка слепа"
        );

        to_live(&mut app);

        assert_eq!(
            announced(&app),
            2,
            "вход нового мира не объявил старт — проба слепа"
        );
        assert_eq!(
            layers(app.world_mut()),
            fresh,
            "объявление старта сняло слои нового мира"
        );
        app.update();
        assert_eq!(
            layers(app.world_mut()),
            fresh,
            "кадр после объявления пересобрал слой"
        );
        past_is_gone(&app);
    }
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
