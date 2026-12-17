//! Срезы поведения — один механизм «разложить по N срезам и гонять систему
//! по срезу».
//!
//! Живой режим режет дорогое поведение вида на K срезов: каждая пешка несёт
//! const-generic маркер своего среза (`PawnId % K` — фильтр «равен текущему
//! тику» не архетипен, значением в одном компоненте пришлось бы перебирать
//! всё население на каждом тике), K копий системы зарегистрированы с гейтом
//! `SimTick % K == S`, и на каждом тике работает ровно одна — «нулевой
//! пропуск»: система обходит только свою часть пешек, а не всех. Два
//! адаптера: дальние люди (`FarSlice` в `human/lod.rs`, 8 срезов,
//! регистрация в `human/mod.rs`) и acquisition демонов
//! (`DemonSlice` в `demon/components.rs`, 4, в `demon/mod.rs`).
//!
//! Механизм держит то, что при двух адаптерах писалось бы ручными
//! перечнями: арифметику гейта ([`slice_due`]), условие запуска копии
//! ([`slice_gate`]), остаток ([`slice_of`]) и два макроса объявления
//! семейства — [`slice_markers!`] (единственный писатель маркеров + набор
//! всех маркеров + список срезов для пина) и [`slice_gated!`] (регистрация
//! K копий с гейтами, сериализованных `chain_ignore_deferred` — на бумаге
//! копии конфликтуют доступами, и расписанию нужен порядок, чтобы не
//! держать «кто первый» скрытым состоянием). Список срезов — литерал в
//! вызове [`slice_markers!`] у маркера и в [`slice_gated!`] у регистрации;
//! несоответствие между ними краснеет пином разбиения тиков (tests ниже).
//! Маркеры остаются своими у адаптеров: время жизни среза у видов разное по
//! задумке — человек снимает набор на promote и на `to_corpse`, демон несёт
//! свой до деспауна.
//!
//! Только живой режим (`SimPipeline::Live`): под тумблером детерминизма
//! срезных систем не существует вовсе — реплей идёт полным AI и никогда не
//! видит ни четвертование acquisition, ни восьмушкование дальних.

use bevy::prelude::*;

use crate::determinism::SimTick;

/// Срез пешки — по её номеру, не по месту в обходе: какие пешки обрабатывает
/// тик, не зависит от порядка спавна и смертей.
pub(crate) fn slice_of<const K: u64>(pawn_id: u32) -> u8 {
    (pawn_id % K as u32) as u8
}

/// Активен ли срез `s` на тике `tick` при периоде `period`. Арифметика гейта
/// вынесена из-под const-generic ([`slice_gate`]) ради пина: список срезов
/// семейства он сверяет с этой арифметикой в рантайме, а const-generic
/// функцию по значению не вызвать.
pub(crate) fn slice_due(tick: u64, s: u8, period: u64) -> bool {
    tick % period == u64::from(s)
}

/// Условие запуска срезной системы: ровно на тиках своего среза.
/// Инстанцируется константой на копию (`slice_gate::<S, K>`), рантаймная
/// цена — один остаток.
pub(crate) fn slice_gate<const S: u8, const K: u64>(tick: Res<SimTick>) -> bool {
    slice_due(tick.0, S, K)
}

/// Объявить семейство срезов: список срезов, набор всех маркеров и
/// единственный писатель маркеров. Зовётся у маркера, один раз на семейство
/// (человек — `human/lod.rs`, демон — `demon/components.rs`).
///
/// Три артефакта:
/// - `SLICES` — список срезов семейства: то, чем пин регистрации сверяет
///   разбиение тиков, и то, что документирует «N срезов»;
/// - `<Маркер>Set` — кортеж всех маркеров разом: снятие набора одним
///   `remove` (у демонов набор не снимается никогда — срез живёт до
///   деспауна демона, кортеж остаётся частью полного объявления);
/// - `<вставка>` — единственный писатель маркеров семейства,
///   взаимоисключаемость держится здесь: пешка получает маркер того среза,
///   чей гейт активен на тиках её номера.
///
/// Последний маркер списка ловит нижнюю часть остатка — как у обоих
/// адаптеров до механизма.
#[macro_export]
macro_rules! slice_markers {
    ($marker:ident, $set:ident, $insert:ident, $period:expr, [$($s:literal),+ $(,)?] $(,)?) => {
        /// Список срезов семейства (см. документ макроса `slice_markers`).
        /// Существует для пина регистрации, в бою не читается.
        #[cfg(test)]
        pub const SLICES: &[u8] = &[$($s),+];

        /// Все маркеры срезов семейства разом (см. документ макроса
        /// `slice_markers`). У вида, где срез живёт до деспауна (демоны),
        /// набор не снимается никогда — кортеж остаётся частью полного
        /// объявления семейства.
        #[allow(dead_code)]
        pub type $set = ($($marker::<$s>,)+);

        /// Поставить маркер среза — единственный писатель маркеров
        /// семейства (см. документ макроса `slice_markers`).
        pub(crate) fn $insert(
            commands: &mut ::bevy::prelude::Commands,
            entity: ::bevy::prelude::Entity,
            pawn_id: u32,
        ) {
            let mut entity = commands.entity(entity);
            $crate::slices::slice_markers!(@match [], entity, $marker, $period, pawn_id, $($s),+);
        }
    };
    // muncher списку срезов: головные номера накапливаются руками match-а,
    // последний становится нижней частью остатка — макрос в позиции рук
    // `match` не разворачивается в несколько рук, поэтому рекурсия покрывает
    // весь match целиком
    (@match [$($arms:tt)*] , $entity:ident, $marker:ident, $period:expr, $pawn:ident, $head:literal $(, $rest:literal)+) => {
        $crate::slices::slice_markers!(@match
            [$($arms)* $head => $entity.insert($marker::<$head>),],
            $entity, $marker, $period, $pawn, $($rest),+
        )
    };
    (@match [$($arms:tt)*] , $entity:ident, $marker:ident, $period:expr, $pawn:ident, $last:literal) => {
        match $crate::slices::slice_of::<$period>($pawn) {
            $($arms)*
            _ => $entity.insert($marker::<$last>),
        }
    };
}

pub(crate) use slice_markers;

/// Зарегистрировать срезные системы семейства: K копий, у каждой гейт
/// [`slice_gate`] со своим номером, копии сериализованы
/// `chain_ignore_deferred` — на бумаге они конфликтуют доступами, и
/// расписанию нужен порядок (сам гейт оставляет активной ровно одну копию
/// на тик — см. пин регистрации). Зовётся на месте регистрации, в
/// `add_systems` (человек — `human/mod.rs`, демон — `demon/mod.rs`).
#[macro_export]
macro_rules! slice_gated {
    ($system:ident, $period:expr, [$($s:literal),+ $(,)?] $(,)?) => {
        (
            $(
                $system::<$s>
                    .run_if($crate::slices::slice_gate::<$s, $period>)
            ),+
        )
            .chain_ignore_deferred()
    };
}

pub(crate) use slice_gated;

#[cfg(test)]
mod tests {
    //! Пин регистрации срезов — один на механизм, на обоих адаптерах:
    //! список срезов семейства режет тики ровно, и вставленный маркер — тот
    //! срез, чья система обходит пешку.

    use bevy::ecs::schedule::Schedules;
    use bevy::prelude::*;

    use super::{slice_due, slice_of};
    use crate::demon::{
        ACQUIRE_SLICE_TICKS, Demon, DemonWanderTag, SLICES as DEMON_SLICES, acquire_slice,
        insert_slice as insert_demon_slice,
    };
    use crate::determinism::SimTick;
    use crate::human::{
        FAR_SLICE_TICKS, Human, HumanStyle, HumanWanderTag, Pace, SLICES as FAR_SLICES,
        WanderHeading, WanderPause, far_slice, insert_slice as insert_far_slice,
    };
    use crate::movement::SimPosition;
    use crate::rng::{PawnId, Species, WanderIndex, WorldSeed};
    use crate::spatial::SpatialGrid;
    use crate::telemetry::Telemetry;

    /// Пин разбиения тиков: на каждом тике периода ровно один объявленный
    /// срез активен, и это срез с тем же номером. Несоответствие списка
    /// периоду — дыра, дубль, смена периода без перегенерации списка —
    /// краснеет здесь для обоих семейств сразу.
    #[test]
    fn the_declared_slice_list_splits_the_ticks_exactly() {
        for (family, slices, period) in [
            ("дальние люди", FAR_SLICES, FAR_SLICE_TICKS),
            ("acquisition демонов", DEMON_SLICES, ACQUIRE_SLICE_TICKS),
        ] {
            assert_eq!(
                slices.len() as u64,
                period,
                "{family}: список срезов не по периоду"
            );
            for tick in 0..period {
                let active: Vec<u8> = slices
                    .iter()
                    .copied()
                    .filter(|&s| slice_due(tick, s, period))
                    .collect();
                assert_eq!(
                    active,
                    [tick as u8],
                    "{family}: тик {tick} — активен не один срез {active:?}"
                );
            }
        }
    }

    /// Мирная дальняя пешка: маркер среза — механизмом вставки, ярус рукой
    /// (проба стоит регистрацию среза, не назначение ярусов).
    fn spawn_far_pawn(app: &mut App, pawn_id: u32) -> Entity {
        let id = app
            .world_mut()
            .spawn((
                Transform::from_translation(Vec3::ZERO),
                Human,
                HumanWanderTag,
                SimPosition::new(crate::settings::MAP_SIZE / 2.0),
                crate::movement::Movable::new(1.0),
                Pace(0.0),
                WanderHeading(Vec2::X),
                PawnId(pawn_id),
                WanderIndex::ready(),
                WanderPause(Timer::from_seconds(0.0, TimerMode::Once)),
            ))
            .id();
        {
            let mut commands = app.world_mut().commands();
            insert_far_slice(&mut commands, id, pawn_id);
            commands.entity(id).insert(crate::human::FarTag);
        }
        app.world_mut().flush();
        id
    }

    /// Пин вставки и гейта дальних: пешка, чей маркер поставил механизм,
    /// обрабатывается ровно на тиках своего среза — решение тратится
    /// (`WanderIndex` сдвигается) в свой тик и не тратится на чужих.
    /// Регистрация — тем же [`slice_gated!`], что в `human/mod.rs`, список
    /// сверён со списком маркера: расхождение двух списков семейства
    /// краснеет здесь же.
    #[test]
    fn the_inserted_far_marker_is_the_slice_that_runs() {
        assert_eq!(FAR_SLICES, &[0, 1, 2, 3, 4, 5, 6, 7], "список маркера");
        let mut app = crate::sim_yard::behavior_yard();
        app.init_resource::<HumanStyle>()
            .init_resource::<WorldSeed>()
            .init_resource::<Telemetry>()
            .init_resource::<crate::human::FarWalking>()
            .add_systems(
                Update,
                crate::slices::slice_gated!(far_slice, FAR_SLICE_TICKS, [0, 1, 2, 3, 4, 5, 6, 7]),
            );
        app.init_resource::<SimTick>();

        let period = FAR_SLICE_TICKS;
        let pawns: Vec<_> = (0..2 * period as u32)
            .map(|pawn_id| (pawn_id, spawn_far_pawn(&mut app, pawn_id)))
            .collect();

        // два периода: у каждой пешки решение тратится в первый активный
        // тик её среза, после — счётчик стоит (пешка идёт по своей прямой)
        for tick in 0..2 * period {
            app.world_mut().resource_mut::<SimTick>().0 = tick;
            app.update();
            for (pawn_id, pawn) in &pawns {
                let slice = slice_of::<FAR_SLICE_TICKS>(*pawn_id) as u64;
                let index = app.world().get::<WanderIndex>(*pawn).unwrap().0;
                let expected = if slice <= tick.min(period - 1) { 2 } else { 1 };
                assert_eq!(
                    index, expected,
                    "тик {tick}: пешка {pawn_id} (срез {slice}) — счётчик {index}"
                );
            }
        }
    }

    /// Пин вставки и гейта демонов: тот же контракт на acquisition — демон,
    /// чей маркер поставил механизм, берёт агро ровно на тиках своего среза.
    /// Жертв четверо, по 60 м друг от друга: демон видит только свою (радиус
    /// агро меньше разброса), и кап преследователей ни разу не связывает.
    #[test]
    fn the_inserted_demon_marker_is_the_slice_that_runs() {
        assert_eq!(DEMON_SLICES, &[0, 1, 2, 3], "список маркера");
        let mut app = crate::sim_yard::behavior_yard();
        app.init_resource::<SpatialGrid<Human>>().add_systems(
            Update,
            crate::slices::slice_gated!(acquire_slice, ACQUIRE_SLICE_TICKS, [0, 1, 2, 3]),
        );
        app.init_resource::<SimTick>();

        // жертвы в сетке людей — acquisition ходит по ней
        for i in 0..4 {
            let at = Vec2::new(-90.0 + 60.0 * i as f32, 10.0);
            let victim = app.world_mut().spawn((Human, SimPosition::new(at))).id();
            app.world_mut()
                .resource_mut::<SpatialGrid<Human>>()
                .insert(victim, at);
        }

        let period = ACQUIRE_SLICE_TICKS;
        let demons: Vec<_> = (0..2 * period as u32)
            .map(|pawn_id| {
                // по два демона на жертву, свои жертвы у срезов разные:
                // демон i стоит у жертвы i/2, вплотную — соседняя жертва за
                // радиусом агро (жертвы в 60 м друг от друга)
                let at = Vec2::new(-90.0 + 60.0 * (pawn_id / 2) as f32, 10.0);
                let id = app
                    .world_mut()
                    .spawn((
                        Demon,
                        DemonWanderTag,
                        SimPosition::new(at),
                        PawnId(pawn_id),
                        Species::Demon,
                    ))
                    .id();
                {
                    let mut commands = app.world_mut().commands();
                    insert_demon_slice(&mut commands, id, pawn_id);
                }
                app.world_mut().flush();
                (pawn_id, id)
            })
            .collect();

        for tick in 0..2 * period {
            app.world_mut().resource_mut::<SimTick>().0 = tick;
            app.update();
            for (pawn_id, demon) in &demons {
                let slice = slice_of::<ACQUIRE_SLICE_TICKS>(*pawn_id) as u64;
                let claimed = app
                    .world()
                    .get::<crate::demon::ChaseTarget>(*demon)
                    .is_some();
                let expected = slice <= tick.min(period - 1);
                assert_eq!(
                    claimed, expected,
                    "тик {tick}: демон {pawn_id} (срез {slice}) — заявка {claimed}"
                );
            }
        }
    }

    /// Хвост пина полноты: собрать плагин вида, снять имена систем его
    /// `FixedUpdate`-а и счесть срезные копии против списка маркера.
    fn slice_copies(plugin: impl bevy::app::Plugin, marker: &str, slices: &[u8]) {
        let mut app = App::new();
        app.add_plugins(plugin);
        let world = app.world_mut();
        let mut schedule = world
            .resource_mut::<Schedules>()
            .remove(FixedUpdate)
            .expect("расписание заведено плагином");
        schedule.initialize(world).expect("расписание строится");
        let names: Vec<_> = schedule
            .systems()
            .expect("после initialize системы доступны")
            .map(|(_, system)| system.name().to_string())
            .collect();
        for s in slices {
            let expected = format!("{marker}{s}>");
            assert!(
                names.iter().any(|name| name.contains(&expected)),
                "копии {expected} нет в расписании"
            );
        }
        let copies = names.iter().filter(|name| name.contains(marker)).count();
        assert_eq!(copies, slices.len(), "у {marker} лишние копии: {names:?}");
    }

    /// Пин полноты регистрации: список регистрации — литерал в `mod.rs`,
    /// пину не виден; он виден расписанию. `HumanPlugin` обязан заводить
    /// ровно по одной копии `far_slice` на каждый номер списка маркера.
    #[test]
    fn human_plugin_registers_every_declared_slice() {
        slice_copies(
            crate::human::HumanPlugin,
            "far_slice<",
            crate::human::SLICES,
        );
    }

    /// Тот же пин на acquisition: `DemonPlugin` — по копии `acquire_slice`
    /// на каждый номер списка маркера.
    #[test]
    fn demon_plugin_registers_every_declared_slice() {
        slice_copies(
            crate::demon::DemonPlugin,
            "acquire_slice<",
            crate::demon::SLICES,
        );
    }
}
