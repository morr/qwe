//! Орда: волны демонов поверх фонового спавна.
//!
//! Фон ([`tick_spawner`](crate::demon::systems::tick_spawner)) разливает
//! демонов из портала по таймеру; волны — его вторая половина: раз в затишье
//! тот же портал за несколько тиков выпускает [`HordeStyle::wave_size`]
//! демонов (решение владельца, 2026-11-29 — пересмотр пункта 1 плана ×10,
//! `docs/decisions.md`: до него очаг волны разыгрывался по всей карте, а фон
//! был быстрым). Общий потолок живых демонов у источников один —
//! [`DemonStyle::cap`](crate::demon::DemonStyle::cap): волна выпускает
//! `min(wave_size, свободное место)`, частичная волна легальна, при полном
//! капе волны вырождаются в пустые затишья (трейд принят владельцем при ревью
//! плана ×10).
//!
//! Детерминизм: расписание — функция `(seed, SimTick)`, и каждый параметр
//! волны — разброс позиций выпуска, затишье — разыгрывается из **чистого
//! потока** её номера [`stream`](crate::rng::stream)`(seed, Demon,
//! HORDE_WAVE_KEY + wave_index)`. Поток заводится и умирает внутри одного
//! вызова — как поток размещения населения; никаких «живых» ГПСЧ-ресурсов
//! план не добавляет. Ключи волн — верхняя половина пространства ключей
//! (от 2⁶³): у ключей-решений верхние 32 бита — номер пешки, и у настоящих
//! прогонов он далеко ниже 2³¹.

use std::time::Duration;

use bevy::prelude::*;
use rand::RngExt;

use crate::demon::components::{DemonSpawner, DemonStyle, HordeStyle};
use crate::demon::systems::{DemonArrival, DemonBirth, spawn_demon};
use crate::determinism::SimTick;
use crate::diagnostics::{SIM_HORDE_MS, SimMeasure};
use crate::loading::WorldStarted;
use crate::navigation::{ArcNavmesh, Navmesh};
use crate::portal::PortalPos;
use crate::rng::{RngDomain, WorldSeed, stream};
use crate::silhouette::Silhouettes;

/// Ключ первой волны в пространстве ключей [`stream`](crate::rng::stream):
/// половина от 2⁶⁴. У решений пешек ключ — `(pawn_id << 32) | решение`, и
/// пока номер пешки меньше 2³¹ (людей 200 000, демонов до 5000 — запас в сто
/// тысяч раз), столкновение невозможно.
pub const HORDE_WAVE_KEY: u64 = 0x8000_0000_0000_0000;

/// Радиус разброса выпуска вокруг портала, м. Волна выходит не по кромке, как
/// одиночки фона: полторы сотни демонов на окружности кромки давятся
/// расталкиванием на первом же тике, поэтому волна встаёт пятном вокруг
/// портала.
const WAVE_SCATTER: f32 = 50.0;
/// Попыток найти проходимую точку внутри разброса, после чего демон ставится
/// в центр портала (землю под ним ручается привязка портала —
/// `navigation-deep`, «prune_unreachable and the portal snap»). Лимит — та же
/// страховка, что у расселения населения (`PLACEMENT_TRIES`).
const WAVE_SCATTER_TRIES: u32 = 16;
/// Разброс затишья: волна выходит через `wave_every × (1 ± jitter)` — ритм
/// не метроном, очередная волна не предсказуема до секунды.
const WAVE_LULL_JITTER: f32 = 0.25;

/// Состояние расписания орды: состояние мира, а не настройка — `WorldStarted`
/// пересобирает его целиком ([`on_world_started`]). В реестре типов — ради
/// живого осмотра по BRP (`res get HordeSchedule`), рядом с `DemonSpawner`.
#[derive(Resource, Reflect, Default)]
#[reflect(Resource)]
pub struct HordeSchedule {
    /// Тик, на котором выходит следующая волна. Ноль — первая волна выходит
    /// вместе со стартовым залпом портала.
    pub next_wave_tick: u64,
    /// Номер следующей волны — ключ её потока и счётчик вышедших волн.
    pub wave_index: u64,
    /// Точки выпуска идущей волны, FIFO: за тик вычитывается
    /// [`HordeStyle::wave_len`] — всплеск команд размазан по тикам.
    pub release: Vec<Vec2>,
}

impl HordeSchedule {
    /// Обязательства перед капом: вышедшая очередь волны место уже заняла —
    /// координаты посчитаны под свободное место до её постановки, и фон, не
    /// считающий её, переполнял бы кап на время выпуска.
    pub fn pending(&self) -> usize {
        self.release.len()
    }
}

/// Разыгранная волна: всё её жребий одним куском, из потока одного номера.
/// Чистая функция мира — свободного места и счётчиков в ней нет, усечение до
/// капа делает система; поэтому «то же зерно — то же расписание» проверяется
/// без приложения ([`tests::the_same_seed_plays_the_same_wave`]).
struct WavePlan {
    /// Точки выпуска вокруг портала; длиной всегда `wave_size` — усечение до
    /// свободного места на стороне системы.
    positions: Vec<Vec2>,
    /// Затишье до следующей волны, сек.
    lull_secs: f32,
}

/// Разыграть волну `wave_index` мира `world_seed` по её чистому потоку.
///
/// Обход — фиксированный счётчик (`for _ in 0..n`), как у размещения
/// населения: потребление потока не зависит ни от мира, ни от порядка запросов.
/// Положение портала — вход наравне с навмешем: в поток оно не входит.
fn plan_wave(
    world_seed: u64,
    wave_index: u64,
    style: &HordeStyle,
    navmesh: &Navmesh,
    portal: Vec2,
) -> WavePlan {
    let mut rng = stream(world_seed, RngDomain::Demon, HORDE_WAVE_KEY + wave_index);

    let mut positions = Vec::with_capacity(style.wave_size());
    for _ in 0..style.wave_size() {
        let mut position = portal;
        for _ in 0..WAVE_SCATTER_TRIES {
            let angle = rng.random_range(0.0..std::f32::consts::TAU);
            let radius = rng.random_range(0.0..WAVE_SCATTER);
            let candidate = portal + Vec2::from_angle(angle) * radius;
            let tile = navmesh.to_tile(candidate);
            if navmesh.is_passable(tile.x, tile.y) {
                position = candidate;
                break;
            }
        }
        positions.push(position);
    }

    let lull_secs = style.wave_every()
        * (1.0 - WAVE_LULL_JITTER + 2.0 * WAVE_LULL_JITTER * rng.random_range(0.0..1.0));

    WavePlan {
        positions,
        lull_secs,
    }
}

/// Затишье в тиках: расписание живёт в `SimTick`, а настройка — в секундах.
/// Шаг фиксированный, пересчёт — одно деление; NaN и бесконечность отсечены
/// [`HordeStyle::wave_every`].
fn secs_to_ticks(secs: f32, timestep: Duration) -> u64 {
    (secs / timestep.as_secs_f32()).round() as u64
}

/// Расписание и выпуск волн; в `TickStage::Spawner` после спавнера, той же
/// цепочкой — залп, фон и волна — один класс порядка: родившийся на тике
/// демон входит в сетку демонов на нём же.
#[allow(clippy::too_many_arguments)]
pub fn play_waves(
    fixed: Res<Time<Fixed>>,
    tick: Res<SimTick>,
    mut commands: Commands,
    mut diagnostics: bevy::diagnostic::Diagnostics,
    mut schedule: ResMut<HordeSchedule>,
    mut spawner: ResMut<DemonSpawner>,
    style: Res<HordeStyle>,
    demon_style: Res<DemonStyle>,
    portal_pos: Res<PortalPos>,
    seed: Res<WorldSeed>,
    silhouettes: Res<Silhouettes>,
    navmesh: Res<ArcNavmesh>,
) {
    let _measure = SimMeasure::new(&mut diagnostics, &SIM_HORDE_MS);

    // волны выключены — фон-only, сегодняшний мир: и расписание стоит, и
    // недовыпущенная очередь снимается следом
    if style.wave_size() == 0 {
        schedule.release.clear();
        return;
    }

    let birth = DemonBirth::new(&seed, &portal_pos, &demon_style, &silhouettes);

    // выпуск идущей волны: порция за тик; ноль (мусор от BRP или старого
    // файла) шкала уже подняла до единицы — иначе очередь никогда не кончилась бы
    if !schedule.release.is_empty() {
        let portion = style.wave_len().min(schedule.release.len());
        for position in schedule.release.drain(..portion) {
            spawn_demon(
                &mut commands,
                &mut spawner,
                &birth,
                DemonArrival::Wave { position },
            );
        }
        return;
    }

    if tick.0 < schedule.next_wave_tick {
        return;
    }

    // жребий волны — целиком из её потока, независимо от состояния мира
    let guard = navmesh.read();
    let plan = plan_wave(seed.0, schedule.wave_index, &style, &guard, portal_pos.0);
    drop(guard);

    // свободное место: общий кап минус вышедшие минус обязательства очереди
    let free = demon_style
        .cap()
        .saturating_sub(spawner.spawned + schedule.pending());
    schedule.release = plan.positions.into_iter().take(free).collect();
    schedule.wave_index += 1;
    schedule.next_wave_tick = tick.0 + secs_to_ticks(plan.lull_secs, fixed.timestep());
}

/// Новый прогон мира — расписание с нуля. Предусловие то же, что у сброса
/// спавнера: живых демонов быть не должно, и жалоба о них уже прозвучала из
/// `demon::on_world_started` — своего голоса здесь не нужно.
pub(super) fn on_world_started(_event: On<WorldStarted>, mut schedule: ResMut<HordeSchedule>) {
    *schedule = HordeSchedule::default();
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;

    use super::*;
    use crate::demon::systems::pick_wander_targets;
    use crate::demon::{
        Demon, DemonWanderTag, WAVE_EVERY_DEFAULT, WAVE_LEN_DEFAULT, WAVE_SIZE_DEFAULT, WarpOrigin,
    };
    use crate::loading::{AppState, PlayPhase};
    use crate::navigation::Backend;
    use crate::portal::PortalPos;
    use crate::rng::{PawnId, WanderIndex};
    use crate::settings::DEMON_INITIAL_BURST;

    /// Пин расписания: то же зерно и номер волны — тот же жребий целиком.
    /// Расписание — чистая функция `(seed, номер)`, поэтому проверяется без
    /// приложения: мир не входит в её входы. Навмеш — пустой, всюду
    /// проходимый: в дворе фикстуры проходимых тайлов мало, и фолбэк свёл бы
    /// точки соседних волн к центру портала, тогда как здесь разница жребия
    /// видна прямо в точках.
    #[test]
    fn the_same_seed_plays_the_same_wave() {
        let navmesh = Navmesh::default();
        let style = HordeStyle::default();
        let portal = Vec2::splat(100.0);

        let a = plan_wave(1, 0, &style, &navmesh, portal);
        let b = plan_wave(1, 0, &style, &navmesh, portal);
        assert_eq!(a.positions, b.positions);
        assert_eq!(a.lull_secs, b.lull_secs);

        // соседняя волна и чужое зерно — разные жребии
        let c = plan_wave(1, 1, &style, &navmesh, portal);
        let d = plan_wave(2, 0, &style, &navmesh, portal);
        assert_ne!(a.positions, c.positions, "волна 1 повторила точки волны 0");
        assert_ne!(a.positions, d.positions, "чужое зерно сыграло те же точки");
        assert_ne!(a.lull_secs, c.lull_secs);
    }

    /// Пин: волна выходит из портала — вся её площадь выпуска лежит пятном
    /// разброса вокруг [`PortalPos`], куда бы ни смотрел жребий.
    #[test]
    fn a_wave_releases_around_the_portal() {
        let yard = crate::map::world_fixtures::crowded_yard();
        let mut navmesh = Navmesh::default();
        navmesh.fill_from_mapdata(&yard.map);
        navmesh.prune_unreachable(yard.portal);
        let style = HordeStyle::default();

        for wave_index in 0..8 {
            let plan = plan_wave(7, wave_index, &style, &navmesh, yard.portal);
            assert_eq!(plan.positions.len(), style.wave_size());
            for position in &plan.positions {
                assert!(
                    position.distance(yard.portal) <= WAVE_SCATTER,
                    "волна {wave_index}: точка {position} вне пятна у портала {:?}",
                    yard.portal
                );
            }
        }
    }

    /// Пин: позиции выпуска не ставят демонов в стены. Навмеш с настоящими
    /// препятствиями — двор фикстуры, тот же рецепт, что у прогона повтора
    /// (`tests/determinism.rs`): заливка по `MapData`, прунинг от портала.
    #[test]
    fn wave_positions_land_on_passable_tiles() {
        let yard = crate::map::world_fixtures::crowded_yard();
        let mut navmesh = Navmesh::default();
        navmesh.fill_from_mapdata(&yard.map);
        navmesh.prune_unreachable(yard.portal);
        let style = HordeStyle::default();

        let plan = plan_wave(7, 3, &style, &navmesh, yard.portal);
        assert!(!plan.positions.is_empty());
        for position in &plan.positions {
            let tile = navmesh.to_tile(*position);
            assert!(
                navmesh.is_passable(tile.x, tile.y),
                "точка выпуска {position} легла в непроходимый тайл {tile}"
            );
        }
    }

    /// Двор демонов: тот же состав, что у пинов спавнера в `demon/mod.rs` —
    /// здесь проверяется орда, которой у того двора нет.
    fn app(horde: HordeStyle) -> App {
        let mut app = App::new();
        app.set_error_handler(bevy::ecs::error::warn);
        let navmesh = std::sync::Arc::new(std::sync::RwLock::new(Navmesh::default()));
        app.add_plugins((
            MinimalPlugins,
            StatesPlugin,
            crate::demon::DemonPlugin,
            crate::spatial::SpatialPlugin,
        ))
        .insert_resource(TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_millis(100),
        ))
        .insert_resource(Backend::from_grid(navmesh.clone()))
        .insert_resource(ArcNavmesh(navmesh))
        .insert_resource(PortalPos(Vec2::splat(100.0)))
        .insert_resource(crate::rng::WorldSeed(1))
        .insert_resource(horde)
        .init_resource::<bevy::diagnostic::DiagnosticsStore>()
        .init_resource::<crate::telemetry::Telemetry>()
        .add_plugins(crate::loading::SimBootPlugin);
        app
    }

    /// Кап на входе в мир: стартовый залп плюс `room` свободного места.
    fn cap_of_room(room: usize) -> DemonStyle {
        let mut style = DemonStyle::default();
        style.set_cap(DEMON_INITIAL_BURST + room);
        style
    }

    fn tick_through_a_moving_warmup(app: &mut App) {
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Playing);
        app.update();
        app.world_mut().resource_mut::<Time<Virtual>>().unpause();
        for _ in 0..4 {
            app.update();
        }
    }

    fn go_live(app: &mut App) {
        app.world_mut()
            .resource_mut::<NextState<PlayPhase>>()
            .set(PlayPhase::Live);
        for _ in 0..4 {
            app.update();
        }
    }

    /// Нулевой размер волны — мир одного фона: расписание молчит и очередь
    /// выпуска снимает, недовыпущенная волна не доигрывается.
    #[test]
    fn zero_wave_size_silences_the_horde_and_drops_the_release() {
        let app = &mut app(HordeStyle::new(0, WAVE_EVERY_DEFAULT, WAVE_LEN_DEFAULT));
        tick_through_a_moving_warmup(app);
        app.world_mut().insert_resource(HordeSchedule {
            next_wave_tick: 0,
            wave_index: 0,
            release: vec![Vec2::new(500.0, 500.0), Vec2::new(600.0, 600.0)],
        });
        go_live(app);

        let schedule = app.world().resource::<HordeSchedule>();
        assert!(
            schedule.release.is_empty(),
            "выключенная орда доиграла очередь: {:?}",
            schedule.release
        );
        // залп у фоновой половины остался
        assert_eq!(
            app.world().resource::<DemonSpawner>().spawned,
            DEMON_INITIAL_BURST,
            "выключенная орда выпустила демона сверх стартового залпа"
        );
    }

    /// Частичная волна легальна: свободного места меньше волны — выходят
    /// ровно свободные, кап не переполняется ни на одного.
    #[test]
    fn a_wave_releases_only_the_free_room() {
        let app = &mut app(HordeStyle::new(500, 600.0, 200));
        tick_through_a_moving_warmup(app);
        // кап у входа в мир: залп 8 + свободного 4 — волна 500 выпускает 4
        app.world_mut().insert_resource(cap_of_room(4));
        go_live(app);

        assert_eq!(
            app.world().resource::<DemonSpawner>().spawned,
            DEMON_INITIAL_BURST + 4,
            "волна переполнила общий кап"
        );
        // очередь исчерпана: всё свободное место вышло
        assert!(
            app.world().resource::<HordeSchedule>().release.is_empty(),
            "частичная волна оставила очередь недовыпущенной"
        );
    }

    /// Мусорный размер волны (BRP, старый файл настроек) не роняет мир: волна
    /// разыгрывается целиком до усечения по капу, и `usize::MAX` без шкалы на
    /// чтении падал бы на `Vec::with_capacity` на первом же тике `Live` (в
    /// этом дворе сохранения настроек нет). Считается шкала, выходит —
    /// сколько влезло.
    #[test]
    fn a_garbage_wave_size_releases_only_the_free_room() {
        let mut horde = HordeStyle::new(WAVE_SIZE_DEFAULT, 600.0, 200);
        // как его кладёт BRP или старый файл: в поле, минуя сеттер
        crate::testing::plant_raw(&mut horde, "wave_size", usize::MAX);
        let app = &mut app(horde);
        tick_through_a_moving_warmup(app);
        app.world_mut().insert_resource(cap_of_room(4));
        go_live(app);

        assert!(
            app.world().resource::<HordeSchedule>().wave_index > 0,
            "волна не вышла: проверка пуста"
        );
        assert_eq!(
            app.world().resource::<DemonSpawner>().spawned,
            DEMON_INITIAL_BURST + 4,
            "волна переполнила общий кап"
        );
    }

    /// Пин: у всякого демона — фонового и волнового — происхождение сам
    /// портал. Волна включена, чтобы волновые в выборке были обязаны. Положение
    /// здесь не проверяется: `SimPosition` новорождённого заполняет observer
    /// плагина движения, которого в этом дворе нет, — точки выпуска держит
    /// `a_wave_releases_around_the_portal`.
    #[test]
    fn every_demon_carries_the_portal_as_its_warp_origin() {
        let app = &mut app(HordeStyle::new(20, 600.0, 5));
        tick_through_a_moving_warmup(app);
        go_live(app);

        let portal = app.world().resource::<PortalPos>().0;
        let mut query = app.world_mut().query_filtered::<&WarpOrigin, With<Demon>>();
        let mut seen = 0;
        for origin in query.iter(app.world()) {
            seen += 1;
            assert_eq!(
                origin.0, portal,
                "демон блуждает не от портала: {:?} против {:?}",
                origin.0, portal
            );
        }
        assert_eq!(
            seen,
            app.world().resource::<DemonSpawner>().spawned,
            "выборка пропала — проверка пуста"
        );
    }

    /// Пин формулы: происхождение уводит блуждание прочь от себя — один и
    /// тот же жребий одного и того же демона в одном и том же месте даёт
    /// разные цели при разных происхождениях. Система зовётся напрямую, без
    /// плагина: проверяется формула выбора цели, а не цепочка спавна.
    #[test]
    fn the_warp_origin_stears_the_first_wander_target() {
        let navmesh = Navmesh::default();
        let first_target = |origin: Vec2| {
            let mut app = App::new();
            app.insert_resource(Backend::from_grid(std::sync::Arc::new(
                std::sync::RwLock::new(navmesh.clone()),
            )))
            .insert_resource(WorldSeed(1))
            .add_systems(Update, pick_wander_targets);

            app.world_mut().spawn((
                Demon,
                WarpOrigin(origin),
                DemonWanderTag,
                crate::movement::Movable::new(10.0),
                PawnId(0),
                WanderIndex::ready(),
                // умолчание `#[require]` у `Movable` — нулевая точка; демону
                // назначено место на карте, откуда оба происхождения смотрят
                // в разные стороны
                crate::movement::SimPosition::new(Vec2::splat(1000.0)),
            ));
            app.update();

            let request = app
                .world_mut()
                .query_filtered::<&crate::movement::PathfindingRequest, With<Demon>>()
                .single(app.world())
                .expect("первая цель не подана");
            request.end_tile
        };

        // демон в (1000, 1000): «прочь» от (100, 100) — на северо-восток,
        // от (100, 1900) — на юго-восток
        let from_portal = first_target(Vec2::splat(100.0));
        let from_elsewhere = first_target(Vec2::new(100.0, 1900.0));
        assert_ne!(
            from_portal, from_elsewhere,
            "происхождение не влияет на первую цель: политика «от происхождения» мертва"
        );
    }
}
