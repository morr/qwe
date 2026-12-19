//! Стоящие вагоны: расстановка сцепов по вееру и слой целиком.
//!
//! Лежат здесь, а не в `wagons.rs`, как у остальных модулей шва
//! (`fences/tests.rs`, `rail/tests.rs`, `cars/tests.rs`): модуль слоя читается
//! сверху вниз как слой, а не как слой с двумя сотнями строк проверок в хвосте.

use super::*;

use crate::camera::{MAX_ZOOM, MIN_ZOOM};

/// Междупутье парка, м.
const SPACING: f32 = 5.3;

fn track(service: Option<ServiceTrack>, origin: Vec2, length: f32) -> RailLine {
    RailLine {
        points: vec![origin, origin + Vec2::new(length, 0.0)],
        width: 5.0,
        kind: RailKind::Active,
        service,
        bridge: false,
        osm_id: None,
    }
}

/// Парк: `count` параллельных путей через междупутье, начиная с `origin`.
fn yard(service: Option<ServiceTrack>, origin: Vec2, length: f32, count: usize) -> Vec<RailLine> {
    (0..count)
        .map(|index| {
            track(
                service,
                origin + Vec2::new(0.0, SPACING * index as f32),
                length,
            )
        })
        .collect()
}

/// Восемь парков по пять путей, в километре друг от друга.
fn yards(service: Option<ServiceTrack>, length: f32) -> Vec<RailLine> {
    (0..8)
        .flat_map(|index| {
            yard(
                service,
                Vec2::new(100.0, 100.0 + 1000.0 * index as f32),
                length,
                5,
            )
        })
        .collect()
}

/// Сорок одиночных путей той же длины, в километре друг от друга.
fn lone(service: Option<ServiceTrack>, length: f32) -> Vec<RailLine> {
    (0..40)
        .map(|index| {
            track(
                service,
                Vec2::new(100.0, 100.0 + 1000.0 * index as f32),
                length,
            )
        })
        .collect()
}

/// В парке из служебных путей стоят составы, в пучке главных ходов — нет.
#[test]
fn wagons_stand_on_service_track_only() {
    assert!(!stable_wagons(&yards(Some(ServiceTrack::Siding), 600.0)).is_empty());
    assert!(stable_wagons(&yards(None, 600.0)).is_empty());
}

/// Звено пути в бесконечность — битая геометрия: состава на нём и за его
/// началом нет; веер не падает на рамке сетки.
#[test]
fn an_endless_track_link_ends_the_rakes_at_its_start() {
    let mut rails = yard(
        Some(ServiceTrack::Siding),
        Vec2::new(100.0, 100.0),
        300.0,
        3,
    );
    rails[1].points.extend([
        Vec2::new(f32::INFINITY, 100.0 + SPACING),
        Vec2::new(900.0, 100.0 + SPACING),
    ]);
    let wagons = stable_wagons(&rails);
    assert!(!wagons.is_empty());
    assert!(
        wagons
            .iter()
            .all(|wagon| wagon.at.is_finite() && wagon.at.x <= 400.0)
    );
}

/// Тот же обход без веера: до правки цикл `while at + WAGON_LENGTH <= total`
/// не кончался (`total = inf`).
#[test]
fn an_endless_track_link_ends_the_walk_along_it() {
    let mut rail = track(Some(ServiceTrack::Siding), Vec2::new(100.0, 100.0), 300.0);
    rail.points.push(Vec2::new(f32::INFINITY, 100.0));
    let fan = Fan::new(&[]);
    let track = Track {
        rail: &rail,
        index: 0,
        fill: 1.0,
    };
    let mut wagons = Vec::new();
    stand_along(
        &mut wagons,
        &track,
        &fan,
        &mut Lcg::new(seed_from_point(Vec2::ZERO)),
    );
    assert!(wagons.iter().all(|wagon| wagon.at.x <= 400.0));
}

/// Станцию выдаёт веер: одиночный путь той же длины и того же класса
/// держит в разы меньше вагонов, чем путь в парке.
#[test]
fn a_lone_track_stands_almost_empty() {
    let fanned = stable_wagons(&yards(Some(ServiceTrack::Siding), 600.0)).len();
    let single = stable_wagons(&lone(Some(ServiceTrack::Siding), 600.0)).len();
    assert!(
        single * 5 < fanned,
        "{single} на одиночных против {fanned} в парках"
    );
}

/// Подъездной путь в том же парке держит меньше, чем станционный.
#[test]
fn a_spur_stands_thinner_than_a_siding() {
    let siding = stable_wagons(&yards(Some(ServiceTrack::Siding), 600.0)).len();
    let spur = stable_wagons(&yards(Some(ServiceTrack::Spur), 600.0)).len();
    assert!(
        spur < siding,
        "{spur} на подъездных против {siding} на станционных"
    );
}

/// Ширина веера — это другие пути в пределах досягаемости: свой путь не в
/// счёт, дальний сосед тоже, заброшенный путь станции не образует.
#[test]
fn the_fan_counts_other_stock_tracks_within_reach() {
    let mut rails = yard(None, Vec2::ZERO, 200.0, 3);
    rails.push(track(None, Vec2::new(0.0, 40.0), 200.0));
    let mut disused = track(None, Vec2::new(0.0, -SPACING), 200.0);
    disused.kind = RailKind::Disused;
    rails.push(disused);
    let fan = Fan::new(&rails);
    let middle = Vec2::new(100.0, SPACING);
    assert_eq!(fan.width_at(middle, 1), 2);
    assert_eq!(fan.width_at(Vec2::new(100.0, 0.0), 0), 2);
    assert_eq!(fan.width_at(Vec2::new(100.0, 40.0), 3), 0);
}

/// Заброшенный путь состава не держит.
#[test]
fn a_disused_track_stands_empty() {
    let mut rails = yards(Some(ServiceTrack::Siding), 600.0);
    for rail in &mut rails {
        rail.kind = RailKind::Disused;
    }
    assert!(stable_wagons(&rails).is_empty());
}

/// Короткий тупик — тоже: там негде.
#[test]
fn a_short_stub_stands_empty() {
    assert!(stable_wagons(&yards(Some(ServiceTrack::Siding), 30.0)).is_empty());
}

/// Тот же путь, разбитый на короткие звенья: геометрия та же, вершин больше.
fn chopped(mut rail: RailLine, links: usize) -> RailLine {
    let (start, end) = (rail.points[0], rail.points[1]);
    rail.points = (0..=links)
        .map(|index| start.lerp(end, index as f32 / links as f32))
        .collect();
    rail
}

/// Короткие звенья ломаной ничего не отнимают: сцепы идут по дуговой
/// координате **всего** пути, а не по каждому звену порознь. Посегментный
/// обход оставлял такой путь пустым целиком — каждое звено короче
/// `TRACK_MIN`.
#[test]
fn short_links_carry_the_same_rakes() {
    let straight = yards(Some(ServiceTrack::Siding), 400.0);
    let broken: Vec<RailLine> = straight
        .iter()
        .cloned()
        .map(|rail| chopped(rail, 20))
        .collect();
    let straight = stable_wagons(&straight);
    assert!(!straight.is_empty());
    assert_eq!(straight.len(), stable_wagons(&broken).len());
}

/// Вагоны идут сцепами: между соседними в сцепе — автосцепка, а не
/// произвольный зазор.
#[test]
fn wagons_come_in_rakes() {
    let wagons = stable_wagons(&yards(Some(ServiceTrack::Siding), 600.0));
    let mut coupled = 0;
    for pair in wagons.windows(2) {
        let gap = pair[1].at.distance(pair[0].at);
        if (gap - (WAGON_LENGTH + COUPLED_GAP)).abs() < 1e-3 {
            coupled += 1;
        }
    }
    assert!(
        coupled > wagons.len() / 2,
        "{coupled} сцепленных из {}",
        wagons.len()
    );
}

// --- слой целиком ------------------------------------------------------
//
// Тесты на `mesh_wagons`. До шва слой собирался внутри системы Bevy: число
// вставших вагонов жило только в лог-строке, а порог зума — ранним
// возвратом у вызывающего, и ни до того, ни до другого тест не доставал.

/// Порог зума переехал в сборку: ближняя ступень рисует вагоны, дальняя
/// начинается ровно с [`WAGON_MAX_ZOOM`], и верхний край зума камеры уже за
/// ней — иначе тест на пустой слой ниже проверял бы не ту ступень.
#[test]
fn the_wagon_bucket_ends_at_its_cutoff() {
    assert_eq!(WagonZoomBucket::for_zoom(MIN_ZOOM).index, 0);
    assert_eq!(WagonZoomBucket::for_zoom(WAGON_MAX_ZOOM).index, 1);
    assert_eq!(WagonZoomBucket::for_zoom(MAX_ZOOM).index, 1);
}

/// Парк на ближней ступени даёт один слой, и он блендится: тень вагона
/// полупрозрачна, а плоский материал съел бы вершинную альфу.
#[test]
fn a_yard_builds_one_blended_layer() {
    let rails = yards(Some(ServiceTrack::Siding), 600.0);
    let (layers, report) = mesh_wagons(WagonZoomBucket::for_zoom(MIN_ZOOM), RawOsm::Off, &rails);

    assert_eq!(layers.len(), 1, "тени и кузова идут одним мешем");
    assert_eq!(layers[0].name, "wagons");
    assert_eq!(layers[0].z, Z_WAGON);
    assert_eq!(layers[0].material, MaterialSpec::Blend);
    assert!(report.standing > 0);
    assert!(report.vertices > 0);
}

/// Отчёт не расходится с расстановкой: `standing` — ровно те вагоны, что
/// поставил [`stable_wagons`] на той же сцене. Это и есть число, которым
/// слой тюнился, значением вместо строки в логе.
#[test]
fn the_report_counts_the_wagons_that_stood() {
    let rails = yards(Some(ServiceTrack::Siding), 600.0);
    let (_, report) = mesh_wagons(WagonZoomBucket::for_zoom(MIN_ZOOM), RawOsm::Off, &rails);

    assert_eq!(report.standing, stable_wagons(&rails).len());
}

/// Дальняя ступень: слой описан и пуст — не ранний выход у вызывающего, так
/// что деспавн в адаптере безусловен и забыть его негде.
#[test]
fn the_far_bucket_builds_an_empty_layer() {
    let rails = yards(Some(ServiceTrack::Siding), 600.0);
    let (layers, _) = mesh_wagons(WagonZoomBucket::for_zoom(MAX_ZOOM), RawOsm::Off, &rails);

    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].name, "wagons");
    assert!(layers[0].builder.is_empty());
}

/// Сырой OSM второго уровня (`RawOsm::Draw`) снимает вагоны и на ближней
/// ступени: расстановка — наша достройка, а не данные, ровно как машины.
/// Первый уровень (`Parse`) отрисовку не трогает — вагоны стоят.
#[test]
fn raw_osm_draw_stands_no_wagons() {
    let rails = yards(Some(ServiceTrack::Siding), 600.0);
    let near = WagonZoomBucket::for_zoom(MIN_ZOOM);

    let (layers, report) = mesh_wagons(near, RawOsm::Draw, &rails);
    assert!(layers[0].builder.is_empty());
    assert!(report.hidden);
    assert_eq!(report.standing, 0);
    assert_eq!(report.to_string(), "wagons: hidden");

    let (_, parse) = mesh_wagons(near, RawOsm::Parse, &rails);
    assert!(!parse.hidden);
    assert_eq!(parse.standing, stable_wagons(&rails).len());
}

/// `SunOnMap` в [`rebuilds_on`] — вход, а не остаток (№170): тень вагона — функция
/// солнца, и слой читает его через процессную глобаль (`qwe_osm::sun`, её пишет
/// `apply_sun` по осевшему `SunOnMap`): `mesh_bodies` сдвигает тень на
/// `shadow::offset(WAGON_HEIGHT)`. Два солнца, один парк: кузова те же, тени уехали.
#[test]
fn the_wagon_shadow_follows_the_sun() {
    let rails = yard(
        Some(ServiceTrack::Siding),
        Vec2::new(100.0, 100.0),
        600.0,
        5,
    );
    let near = WagonZoomBucket::for_zoom(MIN_ZOOM);
    fn build(near: WagonZoomBucket, rails: &[RailLine]) -> (usize, Vec<[Vec2; 3]>) {
        let (layers, report) = mesh_wagons(near, RawOsm::Off, rails);
        (report.standing, layers[0].builder.triangles().collect())
    }
    // два гарда сразу не берутся: `SunGuard` держит замок солнца
    let (noon, at_noon) = {
        let _sun = crate::map::default_sun();
        build(near, &rails)
    };
    let (evening, at_evening) = {
        let _sun = crate::map::sun_at(135.0, 15.0);
        build(near, &rails)
    };
    assert!(
        noon > 0 && noon == evening,
        "пустой парк или расстановка — функция солнца"
    );
    assert_eq!(at_noon.len(), at_evening.len());
    // все тени, потом все кузова (`mesh_bodies`): первый треугольник — тень, последний — кузов
    assert_ne!(
        at_noon[0], at_evening[0],
        "тень вагона не поехала за солнцем"
    );
    let last = at_noon.len() - 1;
    assert_eq!(at_noon[last], at_evening[last], "кузова уехали за солнцем");
}

/// Осевшее солнце будит страж вагонов — стоит из `rebuilds_on` снять `SunOnMap`,
/// тени вагонов встанут на солнце входа.
#[test]
fn a_settled_sun_retunes_the_wagon_guard() {
    #[derive(Resource, Default)]
    struct Ran(u32);

    let mut app = App::new();
    app.init_resource::<SunOnMap>()
        .init_resource::<Ran>()
        .add_systems(
            Update,
            (|mut ran: ResMut<Ran>| ran.0 += 1).run_if(rebuilds_on()),
        );
    // прогрев: у `retuned` появляется «прошлое»; кадр не в счёт
    app.update();
    app.world_mut().resource_mut::<Ran>().0 = 0;
    app.update();
    assert_eq!(app.world().resource::<Ran>().0, 0, "тишина после прогрева");
    // солнце осело: `settle_sun` пишет `SunOnMap.0` целиком
    app.world_mut().resource_mut::<SunOnMap>().0.elevation = 20.0;
    app.update();
    assert_eq!(
        app.world().resource::<Ran>().0,
        1,
        "осевшее солнце не разбудило страж вагонов — `SunOnMap` снят из `rebuilds_on`?"
    );
}

// --- перезагрузка мира ------------------------------------------------------
//
// Уровень сырого OSM — единственный вход вагонов со снимка разбора
// (`map.knobs.raw`) и он же триггер перезагрузки мира. Стойка — как
// `roads/tests/guard.rs`: настоящий страж `world_reloading`, настоящий
// `rebuild_wagons`, переходы состояний; поток загрузки подменён руками.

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
    use crate::map::buildings::material::{RoofMaterial, RoofStyle, init_roof_material};
    use crate::map::osm::raw_osm::RawOsmKnobs;
    use crate::map::roads::paint::PaintMaterial;
    use crate::map::surface::{
        SurfaceMaterial, SurfaceStyle, init_flat_materials, init_surface_materials,
    };
    use crate::map::trees::{CrownMaterial, init_crown_material};
    use crate::settings::WAGON_MAX_ZOOM;

    /// Сколько кадров мир уезжал в `Loading`.
    #[derive(Resource, Default)]
    struct Departures(u32);

    fn departures(app: &App) -> u32 {
        app.world().resource::<Departures>().0
    }

    /// Слой вагонов на конец кадра: пустой сборщик не спавнится вовсе
    /// (`surface::spawn_layer`), так что «вагонов нет» — пустое множество.
    fn wagon_layers(world: &mut World) -> BTreeSet<Entity> {
        world
            .query_filtered::<Entity, With<WagonLayerTag>>()
            .iter(world)
            .collect()
    }

    /// Мир, разобранный с уровнем `raw`, — то, что положил бы поток загрузки;
    /// остальные входы согласованы с ручками стойки.
    fn parsed_world(app: &mut App, raw: RawOsm) {
        let navtile = app.world().resource::<NavtileBase>().size();
        let mut map = WorldMap::default();
        map.knobs.navtile = navtile;
        map.knobs.raw = raw;
        map.rails = yard(
            Some(ServiceTrack::Siding),
            Vec2::new(100.0, 100.0),
            600.0,
            5,
        );
        app.world_mut().insert_resource(map);
    }

    /// Стойка: мир с парком на ближней ступени, переход в `Loading` под
    /// настоящим стражем `world_reloading` (сам `reload_world` заменён кадром
    /// без строки лога, как в `roads/tests/guard.rs`) и слой вагонов под своим
    /// стражем — обе группы `Update` из `map/mod.rs`. Возврат — мир в покое:
    /// прогрев и вход в мир сделаны.
    fn reload_yard() -> App {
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
            world.insert_resource(RawOsmKnobs::Off);
            world.insert_resource(WagonZoomBucket::at(0));
            // камера стойки: ближняя ступень вагонов (зум < WAGON_MAX_ZOOM)
            world.spawn((pan_controller(1.0), Camera2d));
        }
        parsed_world(&mut app, RawOsm::Off);
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(AppState::Playing)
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
                        crate::map::zoom::update_zoom_bucket::<WagonLods>,
                        rebuild_wagons.run_if(rebuilds_on()),
                    )
                        .chain()
                        .run_if(in_state(AppState::Playing)),
                ),
            )
            .init_resource::<Departures>();
        // прогрев: у `retuned` появляется «прошлое»; кадр не в счёт
        app.update();
        // вход в мир: звено цепочки входа (`map/mod.rs`, `OnEnter(Playing)`) — руками
        app.world_mut().run_system_once(rebuild_wagons).unwrap();
        app.update();
        app
    }

    /// Статус-кво (№171): правка сырого OSM кадром ухода сама его и заказывает
    /// (расхождение со снимком разбора). Ручка — ресурс, она живёт через
    /// `Loading`, а вход потока (`loading::ParseInputs`) читает её уже после
    /// правки: новый мир разобран с новым уровнем, его вход мешит вагоны по
    /// нему и первый кадр нового мира не уезжает снова. Вагоны читают снимок,
    /// не ручку: страж вагонов правку кадра ухода не будит.
    #[test]
    fn a_raw_osm_flip_in_the_departing_frame_reaches_the_next_world() {
        let mut app = reload_yard();
        let rest = wagon_layers(app.world_mut());
        assert_eq!(rest.len(), 1, "парк первого мира без вагонов; проба слепа");
        assert_eq!(departures(&app), 0, "мир в покое уехал в Loading");

        // 1. кадр ухода: одна правка сырого OSM — расхождение и есть уход
        *app.world_mut().resource_mut::<RawOsmKnobs>() = RawOsmKnobs::Draw;
        app.update();
        assert_eq!(departures(&app), 1, "правка сырого OSM не уводит в Loading");
        assert_eq!(
            wagon_layers(app.world_mut()),
            rest,
            "правка сырого OSM разбудила страж вагонов — он читает ручку, а не снимок?"
        );

        // 2. переход вступает следующим кадром и снимает сцену; ручка — не сущность
        app.update();
        assert!(
            wagon_layers(app.world_mut()).is_empty(),
            "слой пережил Playing"
        );
        assert_eq!(
            *app.world().resource::<RawOsmKnobs>(),
            RawOsmKnobs::Draw,
            "ручка сырого OSM не пережила выход из Playing"
        );

        // 3. новый мир: поток разобрал его с тем, что ручка держала на входе в `Loading`
        let parsed = RawOsm::from(*app.world().resource::<RawOsmKnobs>());
        parsed_world(&mut app, parsed);
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Playing);
        app.update();
        assert_eq!(departures(&app), 1, "снимок не поймал правку кадра ухода");
        // вход в мир — звено цепочки входа, руками
        app.world_mut().run_system_once(rebuild_wagons).unwrap();
        app.update();
        assert!(
            wagon_layers(app.world_mut()).is_empty(),
            "вход нового мира поставил вагоны по уровню прошлого мира"
        );
        assert_eq!(
            departures(&app),
            1,
            "первый кадр нового мира уехал в Loading"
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

    /// Контроль: вход мешит по снимку, а не по живой ручке, и правка,
    /// перещёлкнутая уже во время загрузки, не теряется — расхождение держится
    /// до перезагрузки, и первый кадр нового мира уводит его ещё раз.
    #[test]
    fn a_raw_osm_flip_mid_load_enters_by_the_snapshot_and_reloads() {
        let mut app = reload_yard();
        // кадр ухода и переход — как в первом пине
        *app.world_mut().resource_mut::<RawOsmKnobs>() = RawOsmKnobs::Draw;
        app.update();
        app.update();
        assert_eq!(departures(&app), 1, "кадр ухода не состоялся — проба слепа");
        // поток взял уровень на входе в `Loading`; ручка перещёлкнута уже при загрузке
        parsed_world(&mut app, RawOsm::Draw);
        *app.world_mut().resource_mut::<RawOsmKnobs>() = RawOsmKnobs::Off;
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Playing);
        app.update();
        assert_eq!(
            departures(&app),
            2,
            "перещёлкнутая во время загрузки правка потерялась"
        );
        // вход мешит по снимку (`Draw` — вагонов нет), хотя живая ручка уже `Off`
        app.world_mut().run_system_once(rebuild_wagons).unwrap();
        assert!(
            wagon_layers(app.world_mut()).is_empty(),
            "вход мешит вагоны по живой ручке, а по снимку разбора"
        );
    }

    /// Статус-кво (№172): переход ступени зума, совпавший с кадром ухода, будит
    /// страж вагонов (`retuned::<WagonZoomBucket>`, стража перезагрузки у него
    /// нет). Дальняя ступень вагонов пустая — пересборка только снимает слой за
    /// кадр до ухода сцены. Ступень — ресурс, она переживает `Loading`; в игре
    /// вход нового мира пересеет её по своей камере (`seed_zoom_bucket`).
    #[test]
    fn a_zoom_step_in_the_departing_frame_remeshes_once_and_leaves_with_the_scene() {
        let mut app = reload_yard();
        assert_eq!(
            wagon_layers(app.world_mut()).len(),
            1,
            "парк первого мира без вагонов; проба слепа"
        );
        assert_eq!(
            app.world().resource::<WagonZoomBucket>().index,
            0,
            "стойка вошла не на ближней ступени"
        );

        // кадр ухода: камера перешла порог вагонов тем же кадром, что записан город
        *app.world_mut().resource_mut::<City>() = City::Ryazan;
        let mut cameras = app
            .world_mut()
            .query_filtered::<&mut PanCamera, With<Camera2d>>();
        cameras.single_mut(app.world_mut()).unwrap().zoom_factor = WAGON_MAX_ZOOM * 2.0;
        app.update();
        assert_eq!(departures(&app), 1, "кадр не уехал в Loading — проба слепа");
        assert_eq!(
            app.world().resource::<WagonZoomBucket>().index,
            1,
            "писатель ступени не увидел камеру — проверь стойку"
        );
        assert!(
            wagon_layers(app.world_mut()).is_empty(),
            "совпавший с уходом переход ступени не разбудил страж вагонов — у него появился \
             `not(world_reloading)`: переворачивать пин и звать владельца"
        );
        assert_eq!(
            app.world().resource::<WagonZoomBucket>().index,
            1,
            "ступень — ресурс; она переживает Loading"
        );
        app.update();
        // ничего с `Transform` не пережило `Playing` — запрос `warn_leftover_world_entities`
        let mut leftovers = app
            .world_mut()
            .query_filtered::<Entity, (With<Transform>, Without<Camera>, Without<Node>)>();
        assert!(
            leftovers.iter(app.world()).next().is_none(),
            "сцена пережила Playing"
        );
    }
}
