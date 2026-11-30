use bevy::prelude::*;

use super::super::*;
use crate::city::City;
use crate::grid::NavtileBase;
use crate::map::osm::MapData;

#[derive(Resource, Default)]
struct RebuildRan(u32);

fn guard_yard() -> App {
    let mut app = App::new();
    app.init_resource::<City>()
        .init_resource::<NavtileBase>()
        .insert_resource(MapData::default())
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
        .resource_mut::<MapData>()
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
