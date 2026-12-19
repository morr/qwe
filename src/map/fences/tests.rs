//! Слой оград в мире: что добавляет к рисунку адаптер. Правила рисунка —
//! проёмы, настилы мостов, тень решётки, дальняя ступень — проверяет крейт
//! (`crates/qwe_osm/src/layers/fences/tests.rs`); здесь — имена, место в
//! z-лестнице, материал, вход в мир по прогнозу зума и судьба фоновой сборки
//! на смене мира (модуль `reload`).

use super::*;
use crate::camera::{MAX_ZOOM, MIN_ZOOM};
use qwe_osm::fixture;

fn fence_across(from: Vec2, to: Vec2) -> FenceLine {
    fixture::fence(vec![from, to])
}

/// Ближняя ступень — та, где ограда рисуется настоящей доской.
fn near_bucket() -> FenceZoomBucket {
    FenceZoomBucket::for_zoom(MIN_ZOOM)
}

#[test]
fn a_fence_builds_one_blended_layer() {
    let fences = [fence_across(
        Vec2::new(100.0, 100.0),
        Vec2::new(200.0, 100.0),
    )];
    let (layers, report) = mesh_fences(near_bucket(), &fences, &[]);

    assert_eq!(layers.len(), 1, "ограда — один слитый меш");
    let layer = &layers[0];
    assert_eq!(layer.name, "fences");
    assert_eq!(layer.z, Z_FENCE);
    // тень полупрозрачна, а непрозрачный материал съел бы вершинную альфу
    assert_eq!(layer.material, MaterialSpec::Blend);
    assert!(report.vertices > 0, "ограда не нарисована вовсе");
    assert_eq!(report.lines, 1);
}

#[test]
fn the_far_bucket_draws_nothing() {
    let fences = [fence_across(
        Vec2::new(100.0, 100.0),
        Vec2::new(200.0, 100.0),
    )];
    let (layers, report) = mesh_fences(FenceZoomBucket::for_zoom(MAX_ZOOM), &fences, &[]);

    // не особый случай у вызывающего, а пустой список слоёв
    assert!(layers.is_empty(), "на общем плане ограда не рисуется");
    assert_eq!(report.to_string(), "fences: hidden (1 lines)");
}

#[test]
fn an_empty_map_builds_no_geometry() {
    let (layers, report) = mesh_fences(near_bucket(), &[], &[]);

    assert_eq!(report.lines, 0);
    // слой описан, но пуст: положить его в мир — дело `swap_layers`, и пустой
    // меш он пропустит сам
    assert_eq!(layers.len(), 1);
    assert!(layers[0].builder.is_empty());
}

/// Заборы входной ступени для потока загрузки: ступень — по зуму, с которым
/// мир откроется, дальняя ступень слоёв не строит.
#[test]
fn entry_layers_take_the_bucket_of_the_entry_zoom() {
    let fences = [fence_across(
        Vec2::new(100.0, 100.0),
        Vec2::new(200.0, 100.0),
    )];

    let (step, layers, report) = entry_layers(MIN_ZOOM, &fences, &[]);
    assert_eq!(step, near_bucket().index);
    assert_eq!(layers.len(), 1);
    assert!(report.vertices > 0);

    let (step, layers, report) = entry_layers(MAX_ZOOM, &fences, &[]);
    assert_eq!(step, FenceLods::max_zooms().count() - 1);
    assert!(layers.is_empty());
    assert_eq!(report.to_string(), "fences: hidden (1 lines)");
}

// --- судьба сборки на смене мира ---------------------------------------------
//
// Сборка кадра ухода (переход ступени тем же кадром, что запись города)
// ставится задачей в фон, а вход нового мира сбрасывает `FenceBuild`. Что
// сброс делает с задачей и с миром — стойка с настоящими переходами
// состояний, как `roads/tests/guard.rs` и `wagons/tests.rs::reload`.

mod reload {
    use std::collections::BTreeSet;

    use bevy::camera_controller::pan_camera::PanCamera;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use bevy::state::app::StatesPlugin;

    use super::*;
    use crate::camera::pan_controller;
    use crate::city::{City, world_reloading};
    use crate::grid::NavtileBase;
    use crate::loading::AppState;
    use crate::map::WorldMeshes;
    use crate::map::buildings::material::{RoofMaterial, RoofStyle, init_roof_material};
    use crate::map::roads::paint::PaintMaterial;
    use crate::map::surface::{
        SurfaceMaterial, SurfaceStyle, init_flat_materials, init_surface_materials,
    };
    use crate::map::trees::{CrownMaterial, init_crown_material};
    use crate::map::zoom::ZoomLods;

    /// Сколько кадров мир уезжал в `Loading`.
    #[derive(Resource, Default)]
    struct Departures(u32);

    fn departures(app: &App) -> u32 {
        app.world().resource::<Departures>().0
    }

    /// Слой заборов на конец кадра: пустой сборщик не спавнится вовсе
    /// (`surface::spawn_layer`).
    fn fence_layers(world: &mut World) -> BTreeSet<Entity> {
        world
            .query_filtered::<Entity, With<FenceLayerTag>>()
            .iter(world)
            .collect()
    }

    /// Мир с оградами — то, что положил бы поток загрузки.
    fn fenced_world(fences: Vec<FenceLine>) -> WorldMap {
        WorldMap::new(qwe_osm::MapData {
            fences,
            ..qwe_osm::MapData::default()
        })
    }

    /// Зум за первой чертой лестницы заборов: вторая ступень, ширина 0.5 —
    /// пересечение ставит фоновую задачу.
    fn past_the_first_step() -> f32 {
        FenceLods::max_zooms().next().unwrap() * 2.0
    }

    /// Слой заборов на конец кадра.
    fn scene_left(app: &mut App) -> bool {
        // ничего с `Transform` не пережило `Playing` — запрос
        // `warn_leftover_world_entities`
        let mut leftovers = app
            .world_mut()
            .query_filtered::<Entity, (With<Transform>, Without<Camera>, Without<Node>)>();
        leftovers.iter(app.world()).next().is_none()
    }

    /// Стойка: мир с оградой на ближней ступени, переход в `Loading` под
    /// настоящим стражем `world_reloading` (сам `reload_world` заменён кадром
    /// без строки лога) и слой заборов под своим стражем — обе группы
    /// `Update` из `map/mod.rs`. Вход второго мира — настоящей цепочкой
    /// `OnEnter(Playing)`, как в `map/mod.rs`: сброс в ней идёт до первого
    /// `Update` в `Playing`. Возврат — мир в покое: прогрев и вход в мир
    /// сделаны.
    fn reload_yard(fences: Vec<FenceLine>) -> App {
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
            world.run_system_once(init_roof_material).unwrap();
            world.run_system_once(init_crown_material).unwrap();
            world.init_resource::<SunOnMap>();
            world.init_resource::<City>();
            world.init_resource::<NavtileBase>();
            world.insert_resource(fenced_world(fences));
            world.insert_resource(FenceZoomBucket::at(0));
            world.insert_resource(FenceBuild::default());
            world.insert_resource(PreparedMeshes(WorldMeshes::default()));
            // камера стойки: ближняя ступень заборов
            world.spawn((pan_controller(MIN_ZOOM), Camera2d));
        }
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(AppState::Playing)
            .add_systems(
                OnEnter(AppState::Playing),
                (
                    crate::map::zoom::seed_zoom_bucket::<FenceLods>,
                    rebuild_fences,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (
                    // `reload_world` (city.rs) без строки лога: тот же страж, тот же переход
                    (|mut next: ResMut<NextState<AppState>>,
                      mut departures: ResMut<Departures>| {
                        next.set(AppState::Loading);
                        departures.0 += 1;
                    })
                    .run_if(in_state(AppState::Playing))
                    .run_if(world_reloading),
                    // как в `map/mod.rs`: писатель ступени — голова цепочки слоя
                    (
                        crate::map::zoom::update_zoom_bucket::<FenceLods>,
                        queue_fence_rebuild.run_if(rebuilds_on()),
                        apply_fence_rebuild,
                    )
                        .chain()
                        .run_if(in_state(AppState::Playing)),
                ),
            )
            .init_resource::<Departures>();
        // прогрев: у `retuned` появляется «прошлое»; кадр не в счёт
        app.update();
        // вход в мир: звено цепочки входа — руками
        app.world_mut().run_system_once(rebuild_fences).unwrap();
        app.update();
        app
    }

    /// Ждёт, пока пул дособерёт задачу: готовый результат лежит в `FenceBuild`
    /// неприменённым — подмены в `Loading` нет.
    fn wait_for_build(app: &App) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let running = app
                .world()
                .resource::<FenceBuild>()
                .task
                .as_ref()
                .is_some_and(|task| !task.is_finished());
            if !running {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "пул не дособрал одну ограду — проба слепа"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Статус-кво (№174): переход ступени, совпавший с кадром ухода, ставит
    /// задачу; вход нового мира сбрасывает `FenceBuild` — задача уходит
    /// **результатом**: сборка доспевает в `Loading` и лежит в дескрипторе,
    /// но подмены не бывает ни в `Loading`, ни в новом мире. Отработанные
    /// ядра пину не видны — он про слой.
    ///
    /// Гонка стойки: пул может дособрать одну ограду в самом кадре ухода, и
    /// тогда `apply_fence_rebuild` подменит слой тем же кадром — задачи в
    /// дескрипторе уже нет, и сценарий «результат лежит неприменённым» не
    /// случился (мигал примерно раз в девять прогонов). Такая попытка — не
    /// отказ, а слепая проба: сценарий повторяется.
    #[test]
    fn a_build_queued_in_the_departing_frame_never_swaps_into_the_next_world() {
        for attempt in 1..=8 {
            if build_queued_in_the_departing_frame().is_ok() {
                return;
            }
            eprintln!("пул перегнал кадр ухода, попытка {attempt}");
        }
        panic!("пул перегнал кадр ухода во всех попытках — проба слепа");
    }

    /// Пул перегнал кадр ухода: сборка доспела и подменилась в нём же.
    struct PoolOutranTheFrame;

    fn build_queued_in_the_departing_frame() -> Result<(), PoolOutranTheFrame> {
        let mut app = reload_yard(vec![fence_across(
            Vec2::new(100.0, 100.0),
            Vec2::new(200.0, 100.0),
        )]);
        let rest = fence_layers(app.world_mut());
        assert_eq!(rest.len(), 1, "слой первого мира без ограды; проба слепа");
        let build = app.world().resource::<FenceBuild>();
        assert_eq!(build.generation, 0);
        assert!(build.task.is_none());

        // 1. кадр ухода: записан город, камера перешла первую черту тем же кадром
        *app.world_mut().resource_mut::<City>() = City::Ryazan;
        app.world_mut()
            .query_filtered::<&mut PanCamera, With<Camera2d>>()
            .single_mut(app.world_mut())
            .unwrap()
            .zoom_factor = past_the_first_step();
        app.update();
        assert_eq!(
            departures(&app),
            1,
            "стойка не уехала в Loading — проба слепа"
        );
        assert_eq!(
            app.world().resource::<FenceZoomBucket>().index,
            1,
            "писатель ступени не увидел камеру — проверь стойку"
        );
        // про `task` здесь не утверждается: на одной ограде пул может успеть и
        // подменить тем же кадром; синхронный факт — поколение
        assert_eq!(
            app.world().resource::<FenceBuild>().generation,
            1,
            "переход ступени не поставил задачу — проба слепа"
        );

        // 2. сборка старого мира доспела, лежит неприменённой
        wait_for_build(&app);
        if app.world().resource::<FenceBuild>().task.is_none() {
            return Err(PoolOutranTheFrame);
        }

        // 3. переход вступил, сцена снята
        app.update();
        assert!(scene_left(&mut app), "сцена пережила Playing");
        assert_eq!(departures(&app), 1, "в Loading мир уехал ещё раз");

        // 4. второй мир: вход — настоящей цепочкой, слой по его ограде
        app.world_mut()
            .insert_resource(fenced_world(vec![fence_across(
                Vec2::new(900.0, 900.0),
                Vec2::new(1200.0, 900.0),
            )]));
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Playing);
        app.update();
        let build = app.world().resource::<FenceBuild>();
        assert!(
            build.task.is_none(),
            "вход нового мира не дропнул задачу кадра ухода"
        );
        assert_eq!(build.generation, 0);
        let second = fence_layers(app.world_mut());
        assert_eq!(
            second.len(),
            1,
            "вход второго мира не положил слой; проба слепа"
        );
        assert!(
            rest.is_disjoint(&second),
            "слой первого мира пережил Playing"
        );
        // доспевшая сборка старого мира не подменяет слой нового — ни первым
        // кадром, ни позже
        for _ in 0..8 {
            app.update();
        }
        assert_eq!(
            fence_layers(app.world_mut()),
            second,
            "сборка кадра ухода подменила слой нового мира"
        );
        assert!(app.world().resource::<FenceBuild>().task.is_none());
        Ok(())
    }

    /// Статус-кво (№174), острее: в новом мире оград нет — слою взяться
    /// неоткуда, и любая сущность с `FenceLayerTag` здесь была бы мешем
    /// старого мира.
    #[test]
    fn a_dropped_build_puts_no_layer_into_a_world_without_fences() {
        let mut app = reload_yard(vec![fence_across(
            Vec2::new(100.0, 100.0),
            Vec2::new(200.0, 100.0),
        )]);
        assert_eq!(fence_layers(app.world_mut()).len(), 1, "проба слепа");

        *app.world_mut().resource_mut::<City>() = City::Ryazan;
        app.world_mut()
            .query_filtered::<&mut PanCamera, With<Camera2d>>()
            .single_mut(app.world_mut())
            .unwrap()
            .zoom_factor = past_the_first_step();
        app.update();
        assert_eq!(
            departures(&app),
            1,
            "стойка не уехала в Loading — проба слепа"
        );
        assert_eq!(
            app.world().resource::<FenceBuild>().generation,
            1,
            "переход ступени не поставил задачу — проба слепа"
        );
        wait_for_build(&app);
        app.update();
        assert!(scene_left(&mut app), "сцена пережила Playing");

        app.world_mut().insert_resource(fenced_world(Vec::new()));
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Playing);
        app.update();
        let build = app.world().resource::<FenceBuild>();
        assert!(build.task.is_none(), "задача кадра ушла во второй мир");
        assert_eq!(build.generation, 0);
        assert!(
            fence_layers(app.world_mut()).is_empty(),
            "сброшенная сборка положила слой в мир без оград"
        );
        assert!(scene_left(&mut app), "сцена пережила Playing");
        for _ in 0..8 {
            app.update();
        }
        assert!(
            fence_layers(app.world_mut()).is_empty(),
            "сброшенная сборка положила слой в мир без оград — позже"
        );
        assert!(app.world().resource::<FenceBuild>().task.is_none());
    }
}
