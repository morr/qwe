use bevy::prelude::*;

use super::super::*;
use crate::city::City;
use crate::grid::NavtileBase;
use crate::map::WorldMap;

#[derive(Resource, Default)]
struct RebuildRan(u32);

fn guard_yard() -> App {
    let mut app = App::new();
    app.init_resource::<City>()
        .init_resource::<NavtileBase>()
        .insert_resource(WorldMap::default())
        .insert_resource(RoadShapeOnMap::default())
        .init_resource::<RebuildRan>();
    app.add_systems(
        Update,
        (|mut ran: ResMut<RebuildRan>| ran.0 += 1).run_if(rebuilds_on()),
    );
    app.update();
    app
}

/// Кадр, уезжающий в перезагрузку мира (осевшая ширина полосы уехала от
/// разобранной), не отвечает пересборкой: переход в `Loading` вступает со
/// следующего кадра, и слой, собранный этим кадром, выбрасывается вместе со
/// сценой — дорожная сборка стоит сотни миллисекунд (замер звена №78:
/// road meshing 228.9 мс + inspect 44.9 мс + машины, Тула, зум 4.5). Страж —
/// [`world_reloading`](crate::city::world_reloading) в `rebuilds_on()`.
#[test]
fn a_rebuild_is_skipped_in_the_frame_the_world_reloads() {
    let mut app = guard_yard();
    // осевшая ширина уехала от разобранной: этот кадр отвечает и
    // перезагрузкой, и (без стража) пересборкой
    app.world_mut()
        .resource_mut::<RoadShapeOnMap>()
        .0
        .lane_width += 0.2;
    app.update();
    assert_eq!(
        app.world().resource::<RebuildRan>().0,
        0,
        "пересборка бежит в кадр, который уезжает в перезагрузку"
    );
}

/// Обратный контроль стража: ширина уехала, но вместе с ней и снимок разбора
/// (`MapData::knobs`) — расхождения нет, перезагрузки нет, и условие
/// пересборки обязано пустить систему.
#[test]
fn a_rebuild_runs_when_the_width_moves_without_a_reload() {
    let mut app = guard_yard();
    app.world_mut()
        .resource_mut::<RoadShapeOnMap>()
        .0
        .lane_width += 0.2;
    app.world_mut()
        .resource_mut::<WorldMap>()
        .knobs
        .shape
        .lane_width += 0.2;
    app.update();
    assert_eq!(
        app.world().resource::<RebuildRan>().0,
        1,
        "условие пересборки не пускает систему вне перезагрузки"
    );
}

/// Статус-кво (№170, №172): у стража трамвая нет `not(world_reloading)` — и не нужно:
/// ни один его вход не триггер перезагрузки, а пути (`TramTracks`) кладёт только
/// дорожная дверь, сама под стражем. Кадр ухода с одной записью города стража не
/// будит. Совпавшая с уходом правка тумблера или переход ступени (шаг 4: камера
/// перешла порог тем же кадром) стоит один меш — он уходит со сценой тем же
/// `DespawnOnExit(Playing)` и ничего не переживает (№172).
#[test]
fn a_departing_frame_wakes_the_tram_guard_only_on_a_coinciding_retune() {
    use std::collections::BTreeSet;

    use bevy::camera_controller::pan_camera::PanCamera;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::state::app::StatesPlugin;

    use crate::camera::pan_controller;
    use crate::city::world_reloading;
    use crate::loading::AppState;
    use crate::map::TramTracks;
    use crate::map::buildings::material::{RoofMaterial, RoofStyle, init_roof_material};
    use crate::map::roads::paint::PaintMaterial;
    use crate::map::surface::{
        SurfaceMaterial, SurfaceStyle, init_flat_materials, init_surface_materials,
    };
    use crate::map::tram;
    use crate::map::trees::{CrownMaterial, init_crown_material};
    use crate::map::zoom::ZoomLods;
    use qwe_osm::{RailKind, RailLine, fixture};

    /// Поколение слоя на конец каждого кадра `Playing`.
    #[derive(Resource, Default)]
    struct LayersSeen(Vec<BTreeSet<Entity>>);
    /// Сколько кадров мир уезжал в `Loading`.
    #[derive(Resource, Default)]
    struct Departures(u32);

    let ids = |world: &mut World| -> BTreeSet<Entity> {
        world
            .query_filtered::<Entity, With<tram::TramLayerTag>>()
            .iter(world)
            .collect()
    };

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
        world.init_resource::<City>();
        world.init_resource::<NavtileBase>();
        world.insert_resource(TramTracks(vec![RailLine {
            kind: RailKind::Tram,
            ..fixture::rail(vec![Vec2::new(100.0, 100.0), Vec2::new(600.0, 100.0)], 1.2)
        }]));
        world.insert_resource(tram::TramStyle { visible: true });
        world.insert_resource(tram::TramZoomBucket::at(0));
        // камера стойки: зум внутри ближней ступени (половина её верхней
        // границы) — писатель ступени в прогреве и на входе молчит
        let near = tram::TramLods::max_zooms().next().unwrap() / 2.0;
        world.spawn((pan_controller(near), Camera2d));
    }
    app.add_plugins((MinimalPlugins, StatesPlugin))
        .insert_state(AppState::Playing)
        .add_systems(
            Update,
            (
                // `reload_world` (city.rs) без строки лога: тот же страж, тот же переход
                (|mut next: ResMut<NextState<AppState>>, mut departures: ResMut<Departures>| {
                    next.set(AppState::Loading);
                    departures.0 += 1;
                })
                .run_if(in_state(AppState::Playing))
                .run_if(world_reloading),
                (
                    // как в `map/mod.rs`: писатель ступени — голова цепочки, страж
                    // пересборки читает ступень того же кадра
                    crate::map::zoom::update_zoom_bucket::<tram::TramLods>,
                    tram::rebuild_tram.run_if(tram::rebuilds_on()),
                    |query: Query<Entity, With<tram::TramLayerTag>>,
                     mut seen: ResMut<LayersSeen>| {
                        seen.0.push(query.iter().collect());
                    },
                )
                    .chain()
                    .run_if(in_state(AppState::Playing)),
            ),
        )
        .init_resource::<LayersSeen>()
        .init_resource::<Departures>();

    // прогрев: у `retuned` появляется «прошлое», а страж трамвая мешит слой по
    // «изменившемуся» свежему `TramTracks` — кадр не в счёт
    app.update();
    // вход в мир: цепочка входа мешит слой безусловно (здесь — руками)
    app.world_mut().run_system_once(tram::rebuild_tram).unwrap();
    app.update();
    let rest = ids(app.world_mut());
    assert_eq!(rest.len(), 1, "слой трамвая в мире один; проба слепа");

    // 1. кадр ухода один — записан город: страж трамвая молчит, сцена уходит
    *app.world_mut().resource_mut::<City>() = City::Ryazan;
    app.update();
    assert_eq!(
        app.world().resource::<LayersSeen>().0.last(),
        Some(&rest),
        "запись города одна разбудила страж трамвая — проверь стойку"
    );
    assert_eq!(
        app.world().resource::<Departures>().0,
        1,
        "стойка не уехала в Loading — проба слепа"
    );
    // `StateTransition` стоит в расписании до `Update`: заказанный этим кадром
    // переход вступает в начале следующего, там же снимается сцена
    app.update();
    assert!(
        ids(app.world_mut()).is_empty(),
        "слой первого мира пережил Playing"
    );

    // 2. снова в мир; тумблер выключен в обычном кадре — контроль, что страж жив
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Playing);
    app.update();
    assert_eq!(
        app.world().resource::<Departures>().0,
        1,
        "возврат в Playing снова уехал в Loading"
    );
    app.world_mut().run_system_once(tram::rebuild_tram).unwrap();
    app.update();
    assert_eq!(
        ids(app.world_mut()).len(),
        1,
        "вход второго мира не положил слой; проба слепа"
    );
    app.world_mut().resource_mut::<tram::TramStyle>().visible = false;
    app.update();
    assert!(
        ids(app.world_mut()).is_empty(),
        "выключенный тумблер не снял слой"
    );

    // 3. кадр ухода, совпавший с правкой тумблера: страж мешит один раз (стража
    //    перезагрузки у него нет) — и меш уходит со сценой
    app.world_mut().resource_mut::<tram::TramStyle>().visible = true;
    *app.world_mut().resource_mut::<City>() = City::Kaluga;
    app.update();
    let last = app.world().resource::<LayersSeen>().0.last().cloned();
    assert_eq!(
        last.map(|layer| layer.len()),
        Some(1),
        "совпавшая с уходом правка не мешит слой — у стража трамвая появился \
         `not(world_reloading)`: переворачивать пин и звать владельца"
    );
    assert_eq!(
        app.world().resource::<Departures>().0,
        2,
        "кадр не уехал в Loading — проба слепа"
    );
    // переход вступает и снимает сцену следующим кадром
    app.update();
    assert!(
        ids(app.world_mut()).is_empty(),
        "меш кадра ухода пережил Playing"
    );

    // 4. кадр ухода, совпавший с переходом ступени: камера перешла порог тем же
    //    кадром, что записан город. Настоящий `update_zoom_bucket` пишет ступень,
    //    страж трамвая мешит один раз (стража перезагрузки у него нет), меш
    //    уходит со сценой; ступень — ресурс, она переживает `Loading`
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Playing);
    app.update();
    assert_eq!(
        app.world().resource::<Departures>().0,
        2,
        "возврат в Playing снова уехал в Loading"
    );
    app.world_mut().run_system_once(tram::rebuild_tram).unwrap();
    app.update();
    let rest = ids(app.world_mut());
    assert_eq!(
        rest.len(),
        1,
        "вход третьего мира не положил слой; проба слепа"
    );
    *app.world_mut().resource_mut::<City>() = City::Tula;
    // вторая ступень трамвая: линия и шпалы, один плоский слой
    let far = tram::TramLods::max_zooms().next().unwrap() * 2.0;
    let mut cameras = app
        .world_mut()
        .query_filtered::<&mut PanCamera, With<Camera2d>>();
    cameras.single_mut(app.world_mut()).unwrap().zoom_factor = far;
    app.update();
    assert_eq!(
        app.world().resource::<tram::TramZoomBucket>().index,
        1,
        "писатель ступени не увидел камеру — проверь стойку"
    );
    let last = app.world().resource::<LayersSeen>().0.last().cloned();
    assert_eq!(
        last.as_ref().map(|layer| layer.len()),
        Some(1),
        "совпавший с уходом переход ступени не мешит слой — у стража трамвая появился \
         `not(world_reloading)`: переворачивать пин и звать владельца"
    );
    assert_ne!(
        last,
        Some(rest),
        "меш кадра ухода — прежний: пересборки не было"
    );
    assert_eq!(
        app.world().resource::<Departures>().0,
        3,
        "кадр не уехал в Loading — проба слепа"
    );
    app.update();
    assert!(
        ids(app.world_mut()).is_empty(),
        "меш кадра ухода пережил Playing"
    );
    assert_eq!(
        app.world().resource::<tram::TramZoomBucket>().index,
        1,
        "ступень — ресурс; она переживает Loading, её пересеет вход нового мира"
    );
    // ничего с `Transform` не пережило `Playing` — запрос `warn_leftover_world_entities`
    let mut leftovers = app
        .world_mut()
        .query_filtered::<Entity, (With<Transform>, Without<Camera>, Without<Node>)>();
    assert!(
        leftovers.iter(app.world()).next().is_none(),
        "сцена пережила Playing"
    );
}
