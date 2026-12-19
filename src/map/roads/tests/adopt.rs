//! Въезд дороги в мир одним хвостом: пин на фикстуре с тремя исходами — вход
//! в мир (все ступени), пересборка (одна ступень вместо всего с
//! `RoadLayerTag`), достройка (недостающая ступень, ресурсы не тронуты) — и
//! выключатель видимости `show_road_steps` на голом `World` по образцу
//! `trees/tests/stream.rs`.

use bevy::app::{App, Update};
use bevy::ecs::query::QueryFilter;
use bevy::ecs::system::{In, RunSystemOnce};

use super::super::*;
use crate::map::WorldMap;
use crate::map::buildings::material::{RoofMaterial, RoofStyle};
use crate::map::roads::paint::{PaintLayer, PaintMaterial, PaintTag};
use crate::map::surface::{
    MaterialSpec, SurfaceMaterial, SurfaceStyle, init_flat_materials, init_surface_materials,
};
use crate::map::tram::{TramLayerTag, TramStyle, TramZoomBucket, rebuild_tram, rebuilds_on};
use crate::map::trees::{CrownMaterial, init_crown_material};
use crate::map::{RutLines, TramTracks};
use qwe_osm::RailKind;
use qwe_osm::fixture;

/// Непустой слой фикстуры: один квадрат, чтобы `spawn_layer` его спавнил.
fn layer(name: &'static str, z: f32) -> LayerMesh {
    let mut builder = MeshBuilder::default();
    builder.push_polygon(
        &fixture::rect(Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0)),
        &[],
        LinearRgba::WHITE,
    );
    LayerMesh::new(builder, z, name, MaterialSpec::Flat)
}

/// Слой краски фикстуры с тегом рождения (`PaintLayer`).
fn paint_layer(tag: PaintTag) -> PaintLayer {
    PaintLayer {
        mesh: layer("road_paint", 3.0),
        tag,
    }
}

/// Ступень фикстуры с различимыми побочными выходами: сколько кривых колеи,
/// сколько путей трамвая и отрисованных кусков — по числу.
fn step(curves: usize, rails: usize, pieces: usize) -> StepRoadBuild {
    StepRoadBuild {
        layers: vec![layer("road_verges", 1.0)],
        report: RoadReport::default(),
        ruts: RutLines {
            lanes: vec![],
            curves: vec![vec![Vec2::ZERO]; curves],
            tails: vec![],
        },
        tram: TramTracks(
            (0..rails)
                .map(|rail| {
                    fixture::rail(
                        vec![Vec2::new(rail as f32, 0.0), Vec2::new(rail as f32, 10.0)],
                        2.0,
                    )
                })
                .collect(),
        ),
        pieces: (0..pieces)
            .map(|piece| DrawnPiece {
                contour: vec![Vec2::new(piece as f32, 0.0), Vec2::new(piece as f32, 1.0)],
                holes: vec![],
                kind: PieceKind::VergePaving,
                road: None,
                z: 1.0,
            })
            .collect(),
    }
}

/// Полная сборка фикстуры: два общих слоя, два слоя краски, ступени с
/// побочными выходами, различимыми по числу.
fn build_of(steps: Vec<StepRoadBuild>) -> RoadStepsBuild {
    RoadStepsBuild {
        common: vec![layer("sidewalks", 0.5), layer("roads", 2.0)],
        paint: vec![paint_layer(PaintTag::Lanes), paint_layer(PaintTag::Zebras)],
        steps,
    }
}

/// Голый мир с материалами шва: ровно то, что [`LayerMaterials`] разворачивает.
fn world_with_materials() -> World {
    let mut world = World::new();
    seed_materials(&mut world);
    world
}

/// Те же материалы в чужой мир — тест-двор на `App`.
fn seed_materials(world: &mut World) {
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
    world.run_system_once(init_crown_material).unwrap();
}

/// Улица с обочинами уже [`VERGE_MID_MAX`] (5 м): на дальней ступени широкие
/// обочины сбрасываются, узкие остаются — у фикстуры `fixture::street` вергы
/// нулевые, им ширина присваивается руками.
fn narrow_street() -> MapData {
    let mut road = fixture::street(vec![Vec2::new(100.0, 100.0), Vec2::new(600.0, 100.0)], 12.0);
    road.verges = [3.0; 2];
    let mut map = MapData::default();
    map.roads.push(road);
    map
}

/// Въезд сборки в мир дверью — обёртка для `run_system_once_with`.
fn adopt(
    world: &mut World,
    build: RoadStepsBuild,
    handed: RoadHanded,
    replace: RoadReplace,
    verge_index: usize,
) {
    world
        .run_system_once_with(
            move |build: In<RoadStepsBuild>,
                  mut commands: Commands,
                  mut meshes: ResMut<Assets<Mesh>>,
                  materials: LayerMaterials,
                  existing: Query<Entity, With<RoadLayerTag>>| {
                adopt_road_build(
                    &mut commands,
                    &mut meshes,
                    &materials,
                    &existing,
                    build.0,
                    handed,
                    replace,
                    verge_index,
                );
            },
            build,
        )
        .unwrap();
}

/// Ступени мира: `(индекс ступени, видимость)` по порядку ступеней.
fn steps_of(world: &mut World) -> Vec<(usize, Visibility)> {
    let mut found: Vec<(usize, Visibility)> = world
        .query_filtered::<(&LodStep, &Visibility), With<LodStep>>()
        .iter(world)
        .map(|(step, visibility)| (step.0, *visibility))
        .collect();
    found.sort_by_key(|&(step, _)| step);
    found
}

/// Число сущностей по фильтру.
fn count_of<F: QueryFilter>(world: &mut World) -> usize {
    world.query_filtered::<Entity, F>().iter(world).count()
}

/// Числа побочных выходов мира: `(кривые колеи, пути трамвая, куски)`.
fn side_counts(world: &World) -> (usize, usize, usize) {
    (
        world.resource::<RutLines>().curves.len(),
        world.resource::<TramTracks>().0.len(),
        world.resource::<DrawnPieces>().0.len(),
    )
}

/// Пин: три исхода въезда одним хвостом.
#[test]
fn the_road_enters_the_world_by_one_tail() {
    let mut world = world_with_materials();

    // ── Вход в мир: обе ступени, видима одна, ресурсы — текущей ступени ──
    adopt(
        &mut world,
        build_of(vec![step(1, 0, 1), step(2, 1, 2)]),
        RoadHanded::AllSteps,
        RoadReplace::Nothing,
        0,
    );
    assert_eq!(
        steps_of(&mut world),
        vec![(0, Visibility::Visible), (1, Visibility::Hidden)],
        "вход: обе ступени в мире, видима та, что под камеру"
    );
    assert_eq!(
        count_of::<(With<RoadLayerTag>, Without<LodStep>, Without<PaintTag>)>(&mut world),
        2,
        "вход: общие слои — один экземпляр"
    );
    assert_eq!(
        count_of::<With<PaintTag>>(&mut world),
        2,
        "вход: краска один раз"
    );
    assert_eq!(
        side_counts(&world),
        (1, 0, 1),
        "вход: ресурсы текущей ступени"
    );

    // ── Пересборка: одна ступень вместо всего с RoadLayerTag, ресурсы свежие ──
    adopt(
        &mut world,
        build_of(vec![step(3, 2, 3)]),
        RoadHanded::CurrentStep,
        RoadReplace::AllRoadLayers,
        0,
    );
    assert_eq!(
        steps_of(&mut world),
        vec![(0, Visibility::Visible)],
        "пересборка: в мире только текущая ступень"
    );
    assert_eq!(
        count_of::<(With<RoadLayerTag>, Without<LodStep>, Without<PaintTag>)>(&mut world),
        2,
        "пересборка: общие слои не удвоились"
    );
    assert_eq!(
        count_of::<With<PaintTag>>(&mut world),
        2,
        "пересборка: краска не удвоилась (класс f4b2d7c9)"
    );
    assert_eq!(
        side_counts(&world),
        (3, 2, 3),
        "пересборка: ресурсы свежей ступени"
    );

    // ── Достройка: появляется только недостающая, ресурсы не тронуты ──
    adopt(
        &mut world,
        build_of(vec![step(4, 3, 4)]),
        RoadHanded::MissingStep(1),
        RoadReplace::Nothing,
        1,
    );
    assert_eq!(
        steps_of(&mut world),
        vec![(0, Visibility::Visible), (1, Visibility::Visible)],
        "достройка: недостающая ступень появилась, видима"
    );
    assert_eq!(
        count_of::<(With<RoadLayerTag>, Without<LodStep>, Without<PaintTag>)>(&mut world),
        2,
        "достройка: общие слои выброшены из сборки, не заспавнены заново"
    );
    assert_eq!(
        count_of::<With<PaintTag>>(&mut world),
        2,
        "достройка: краска выброшена из сборки, не заспавнена заново"
    );
    assert_eq!(
        side_counts(&world),
        (3, 2, 3),
        "достройка: побочные выходы сборки выброшены, ресурсы от пересборки"
    );
}

/// Ступень с трамвайными путями: слой трамвая рисует только `RailKind::Tram`,
/// а фикстура кладёт действующие пути.
fn tram_step(curves: usize, rails: usize, pieces: usize) -> StepRoadBuild {
    let mut build = step(curves, rails, pieces);
    for rail in &mut build.tram.0 {
        rail.kind = RailKind::Tram;
    }
    build
}

/// Вход или пересборка на приложении: тик мира продвигается руками, как кадром.
fn adopt_on(app: &mut App, build: RoadStepsBuild, handed: RoadHanded, replace: RoadReplace) {
    app.world_mut().increment_change_tick();
    adopt(app.world_mut(), build, handed, replace, 0);
}

/// Пин (№146): пересборка дорог кладёт колею и пути трамвая, только если они
/// изменились. Слой трамвая стоит как в `Update` приложения; зонд колеи — вместо
/// оверлея (`ui::debug` отсюда недоступен), его вход и есть `RutLines::is_changed`.
#[test]
fn a_rebuild_with_the_same_side_outputs_reports_no_change() {
    #[derive(Resource, Default)]
    struct RutChanges(u32);

    let mut app = App::new();
    {
        let world = app.world_mut();
        seed_materials(world);
        world.init_resource::<TramTracks>();
        world.init_resource::<RutLines>();
        world.insert_resource(TramStyle { visible: true });
        world.insert_resource(TramZoomBucket::at(0));
    }
    let rut_probe = |ruts: Res<RutLines>, mut seen: ResMut<RutChanges>| {
        seen.0 += ruts.is_changed() as u32;
    };
    app.add_systems(Update, (rebuild_tram.run_if(rebuilds_on()), rut_probe));
    app.init_resource::<RutChanges>();
    // прогрев: до первого прогона у условия нет «прошлого», а `init_resource`
    // помечает ресурс изменённым — этот кадр в счёт не идёт
    app.update();
    app.world_mut().resource_mut::<RutChanges>().0 = 0;

    // вход в мир: ресурсы положены безусловно и видны как изменение
    adopt_on(
        &mut app,
        build_of(vec![tram_step(1, 2, 1), tram_step(2, 2, 2)]),
        RoadHanded::AllSteps,
        RoadReplace::Nothing,
    );
    app.update();
    let first = app
        .world_mut()
        .query_filtered::<Entity, With<TramLayerTag>>()
        .single(app.world())
        .expect("слой трамвая в мире один");
    assert_eq!(
        app.world().resource::<RutChanges>().0,
        1,
        "вход положил колею"
    );

    // пересборка с теми же путями и колеёй: ни слой, ни ресурс не тронуты
    adopt_on(
        &mut app,
        build_of(vec![tram_step(1, 2, 1)]),
        RoadHanded::CurrentStep,
        RoadReplace::AllRoadLayers,
    );
    app.update();
    assert!(
        app.world().get_entity(first).is_ok(),
        "пересборка с теми же путями не пересобрала слой трамвая"
    );
    assert_eq!(
        app.world().resource::<RutChanges>().0,
        1,
        "пересборка с той же колеёй не переложила ресурс"
    );

    // контроль: другие пути (фикстура различает их только числом) — сигнал
    // есть, слой пересобран
    adopt_on(
        &mut app,
        build_of(vec![tram_step(4, 3, 1)]),
        RoadHanded::CurrentStep,
        RoadReplace::AllRoadLayers,
    );
    app.update();
    assert!(
        app.world().get_entity(first).is_err(),
        "изменившиеся пути переложили ресурс — слой пересобран"
    );
    assert_eq!(app.world().resource::<RutChanges>().0, 2);
}

/// Статус-кво (№167, «Отложено 14»): вход в мир мешит трамвай дважды — своей
/// безусловной пересборкой в цепочке `OnEnter(Playing)` (здесь — руками, как
/// звено цепочки) и ещё раз первым кадром `Update`: вход кладёт пути
/// безусловно, это единственный входной сигнал оверлея колеи, а страж трамвая
/// слушает их сырым `resource_changed`. Замена на `retuned` дубль не снимает
/// (№169): повторная вставка помечает ресурс изменённым, но не добавленным, а
/// условие после прогрева уже имеет «прошлое» — зонд `RetuneSeen` записывает
/// вердикт `retuned::<TramTracks>` по кадрам. Слой в мире после этого один.
/// Пин держит счёт «два», пока владелец не снимет дубль — тогда меняется с правкой.
#[test]
fn the_entry_meshes_the_tram_layer_twice() {
    let mut app = App::new();
    {
        let world = app.world_mut();
        seed_materials(world);
        world.init_resource::<TramTracks>();
        world.insert_resource(TramStyle { visible: true });
        world.insert_resource(TramZoomBucket::at(0));
    }
    app.add_systems(Update, rebuild_tram.run_if(rebuilds_on()));
    // зонд стража: что увидел бы `retuned::<TramTracks>`, замени он сырой
    // `resource_changed`. Система в `Update`, до прогрева: у fresh-системы
    // `run_system_once` «прошлого» нет, и она читала бы ресурс добавленным
    #[derive(Resource, Default)]
    struct RetuneSeen(Vec<bool>);
    app.add_systems(
        Update,
        |tracks: Res<TramTracks>, mut seen: ResMut<RetuneSeen>| {
            seen.0.push(crate::prefs::retuned(Some(tracks)));
        },
    );
    app.init_resource::<RetuneSeen>();
    // прогрев: до первого прогона у условия нет «прошлого» — кадр не в счёт
    app.update();

    // вход в мир: дверь положила пути безусловно, цепочка входа мешит слой
    adopt_on(
        &mut app,
        build_of(vec![tram_step(1, 2, 1), tram_step(2, 2, 2)]),
        RoadHanded::AllSteps,
        RoadReplace::Nothing,
    );
    app.world_mut().run_system_once(rebuild_tram).unwrap();
    let entry = app
        .world_mut()
        .query_filtered::<Entity, With<TramLayerTag>>()
        .single(app.world())
        .expect("цепочка входа положила слой трамвая");

    // первый `Update`: пути на входе изменились — слой мешится второй раз
    app.update();
    assert!(
        app.world().get_entity(entry).is_err(),
        "первый Update после входа не пересобрал слой трамвая — дубль снят?"
    );
    let second = app
        .world_mut()
        .query_filtered::<Entity, With<TramLayerTag>>()
        .single(app.world())
        .expect("после входа в мире один слой трамвая");

    // дальше тишина: дубль один на вход, не по кадру
    app.update();
    assert!(
        app.world().get_entity(second).is_ok(),
        "второй кадр Update пересобрал слой трамвая снова"
    );

    // почему дубль не снимается заменой на `retuned` (№169): повторная вставка
    // путей помечает ресурс изменённым, но не добавленным — тик `added`
    // остался от `init_resource` до прогрева. Прогрев, кадр дубля, тишина.
    // Расходится `retuned` с сырым `resource_changed` только в кадре, где
    // условие гоняется впервые (пин механики —
    // `tram::tests::a_reinserted_resource_is_retuned`)
    assert_eq!(
        app.world().resource::<RetuneSeen>().0,
        vec![false, true, false],
        "retuned::<TramTracks> в кадре дубля не истинен — тогда замена условия \
         снимает дубль: переворачивать пин и звать владельца"
    );
}

// TEMP-PROBE снят: проба отделила пустые верги фикстуры от change detection —
// ширины обочин задаются руками, достройка гоняется расписанием (ниже)

/// Выключатель ступеней (`show_road_steps`): пересечение порога перекрашивает
/// видимость ступеней и не строит ничего — обе уже в мире от входа, побочные
/// выходы не трогаются.
#[test]
fn the_step_crossing_toggles_visibility_without_a_rebuild() {
    let mut world = world_with_materials();
    world.insert_resource(WorldMap::default());
    world.insert_resource(RoadStyle::default());
    world.insert_resource(RoadShapeOnMap::default());
    world.insert_resource(VergeZoomBucket::at(0));

    adopt(
        &mut world,
        build_of(vec![step(1, 0, 1), step(2, 1, 2)]),
        RoadHanded::AllSteps,
        RoadReplace::Nothing,
        0,
    );

    world.run_system_once(show_road_steps).unwrap();
    assert_eq!(
        steps_of(&mut world),
        vec![(0, Visibility::Visible), (1, Visibility::Hidden)],
        "вход: видима ступень под камеру"
    );

    world.insert_resource(VergeZoomBucket::at(1));
    world.run_system_once(show_road_steps).unwrap();
    assert_eq!(
        steps_of(&mut world),
        vec![(0, Visibility::Hidden), (1, Visibility::Visible)],
        "пересечение: обе ступени перекрашены"
    );
    assert_eq!(
        count_of::<With<LodStep>>(&mut world),
        2,
        "переключение не достраивает ступень"
    );
    assert_eq!(
        side_counts(&world),
        (1, 0, 1),
        "переключение не трогало ресурсы"
    );
}

/// Достройка на пересечении: мир после пересборки несёт одну ступень, кадр
/// пересечения собирает недостающую здесь же и уже видимую — она и есть
/// ступень под камеру. Побочные выходы сборки выбрасываются: ресурсы
/// остаются от пересборки. Система гоняется настоящим расписанием (`App`):
/// между `run_system_once` в голом мире тик не двигается, и вставка бакета
/// никогда не оказывается новее последнего прогона системы.
#[test]
fn the_crossing_completes_the_missing_step() {
    let mut app = App::new();
    {
        let world = app.world_mut();
        seed_materials(world);
        world.insert_resource(WorldMap::new(narrow_street()));
        world.insert_resource(RoadStyle::default());
        world.insert_resource(RoadShapeOnMap::default());
        world.insert_resource(VergeZoomBucket::at(0));
    }
    app.add_systems(Update, show_road_steps);
    // прогрев: в живом мире система бегает каждый кадр задолго до пересечения
    app.update();

    adopt(
        app.world_mut(),
        build_of(vec![step(1, 0, 1)]),
        RoadHanded::CurrentStep,
        RoadReplace::AllRoadLayers,
        0,
    );
    assert_eq!(
        count_of::<With<LodStep>>(app.world_mut()),
        1,
        "после пересборки в мире одна ступень"
    );

    app.world_mut().insert_resource(VergeZoomBucket::at(1));
    app.update();
    assert_eq!(
        count_of::<With<LodStep>>(app.world_mut()),
        2,
        "пересечение достроило недостающую ступень"
    );
    assert_eq!(
        steps_of(app.world_mut()),
        vec![(0, Visibility::Hidden), (1, Visibility::Visible)],
        "достроенная ступень — ступень под камеру, прежняя погашена"
    );
    assert_eq!(
        side_counts(app.world()),
        (1, 0, 1),
        "побочные выходы достройки выброшены, ресурсы от пересборки"
    );
}
