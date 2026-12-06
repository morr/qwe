//! Стейт-машина человека: Wander / Flee, спасение за краем карты.
//!
//! Применение лестницы написано один раз — [`panic_pass`], [`flee_pass`],
//! [`accept_wander_target`] и [`escape_at_border`] — и зовётся двумя ярусами:
//! ближние системы здесь, дальние в `human/lod.rs`. Ярусы различаются только
//! темпом (каждый тик против среза с `dt × K`), маршрутом (заявка на поиск
//! против пути-прямой) и срочностью (`UrgentPath` у ближнего); броски потока
//! решений у обоих одинаковые по построению — пин
//! `the_same_pawn_rolls_the_same_dice_in_both_tiers` (`human/lod/tests.rs`).

use std::time::Duration;

use bevy::ecs::query::QueryFilter;
use bevy::prelude::*;
use rand::RngExt;

use crate::demon::{ChaseTarget, Demon};
use crate::diagnostics::{SIM_ESCAPE_MS, SIM_FLEE_MS, SIM_PANIC_MS, SimMeasure};
use crate::human::components::{
    FleeRepath, Human, HumanFirstWanderTag, HumanFleeTag, HumanStyle, HumanWanderTag, Pace,
    PanicRecoil, WanderHeading, WanderPause,
};
use crate::human::decide::{
    FLEE_STEP, FleeAction, FleeSense, Threat, ThreatProbe, decide, escaped, flee_target,
};
use crate::human::systems::roll_wander_pause;
use crate::movement::{Movable, SimPosition, UrgentPath, heading_towards, request_wander_path};
use crate::navigation::Backend;
use crate::rng::{PawnId, RngDomain, SimRng, WanderIndex, WorldSeed};
use crate::settings::{
    HUMAN_FLEE_SPEED, HUMAN_PANIC_RADIUS, HUMAN_WALK_SPEED, HUMAN_WANDER_PAUSE, RADIUS_HYSTERESIS,
};
use crate::spatial::SpatialGrid;
use crate::telemetry::Telemetry;

/// Период перепрокладки пути у бегущего — единственный его источник: бросок
/// в [`panic_pass`] идёт из этой константы, а док-приписки «раз в 0.7–1.2 с»
/// (`behavior.rs`, `movement/destination.rs`) и «раз в 45–77 тиков»
/// (`human/decide.rs`, при 64 Гц) — её производные. Меняешь константу —
/// проверь все три. Оба яруса берут период из одного механизма, поэтому
/// «личность» паникующего одинакова в них по построению.
pub(crate) const FLEE_REPATH_PERIOD: std::ops::Range<f32> = 0.7..1.2;

/// Сбор паники и запись перехода Wander → Flee — один механизм на оба яруса
/// (ближний [`panic`] и дальний `far_onset` в `human/lod.rs`).
///
/// Цикл инвертирован: не «каждый из ~20 000 гуляющих опрашивает сетку
/// демонов», а «каждый из ~100 демонов собирает соседей по сетке людей».
/// Стоимость пропорциональна толпе возле демонов, а не населению карты —
/// и не меняется, сколько бы людей мирно ни гуляло на другом краю города.
/// Дедуп между демонами: человека в двух радиусах паникуем один раз.
///
/// Запись перехода: скорость бегства, период перепрокладки из личного потока
/// паникующего, таймер «первый путь — сразу», перестановка тегов. `urgent`
/// — единственное различие ярусов: ближний вставляет срочность вместе с
/// паникой (убегающего диспетчер обязан взять и за кадром, иначе паника вне
/// экрана встанет), дальнему она не положена — заявки у него нет и не будет,
/// а срочность без заявки — маркер, который никто не прочтёт.
#[allow(clippy::too_many_arguments)]
pub(crate) fn panic_pass<F: QueryFilter>(
    commands: &mut Commands,
    humans: &SpatialGrid<Human>,
    demons: &Query<'_, '_, &SimPosition, With<Demon>>,
    wanderers: &Query<'_, '_, &SimPosition, F>,
    movables: &mut Query<'_, '_, (&mut Movable, &Pace, &PawnId, &mut WanderIndex)>,
    style: &HumanStyle,
    seed: &WorldSeed,
    urgent: bool,
) {
    let mut panicked: bevy::platform::collections::HashSet<Entity> =
        bevy::platform::collections::HashSet::default();
    for demon_position in demons {
        humans.for_each_in_cells_around(demon_position.get(), HUMAN_PANIC_RADIUS, |human| {
            if panicked.contains(&human) {
                return;
            }
            // уже бегущие и только что убитые отсеиваются самим запросом
            let Ok(human_position) = wanderers.get(human) else {
                return;
            };
            if human_position.get().distance_squared(demon_position.get())
                <= HUMAN_PANIC_RADIUS * HUMAN_PANIC_RADIUS
            {
                panicked.insert(human);
            }
        });
    }

    for &entity in &panicked {
        // промах запроса здесь невозможен: сущность пришла из `wanderers`, а
        // `HumanWanderTag` ставится ровно в двух местах — при спавне
        // (`systems.rs::spawn_population`) и при успокоении (`flee_pass`), и
        // оба дают эти четыре компонента. Молчаливый дефолт вместо падения
        // означал бы человека с `HumanFleeTag`, но на прогулочной скорости и с
        // периодом, взятым не из его потока решений
        let (mut movable, pace, pawn_id, mut wander_index) = movables
            .get_mut(entity)
            .expect("у гуляющего нет Movable/Pace/PawnId/WanderIndex");
        movable.speed = pace.speed(HUMAN_FLEE_SPEED, style.spread());
        // период — из личного потока паникующего, и это не косметика:
        // `panicked` — хэш-множество, его порядок обхода зависит от битов
        // `Entity`, а те после рестарта другие. Общий генератор раздал бы
        // тем же людям другие периоды при том же seed.
        let period = wander_index
            .next(seed.0, RngDomain::Human, pawn_id.0)
            .random_range(FLEE_REPATH_PERIOD);
        let mut repath = FleeRepath::default();
        // первый путь — сразу, дальше по таймеру со случайным периодом.
        // Порядок обязателен: `almost_finish` отмеряет остаток от УЖЕ
        // выставленной длительности и оставляет 1 нс, поэтому ближайший
        // `tick` в [`flee_pass`] (тот же тик — системы в одном `chain`)
        // досчитывает таймер, а остаток дельты переносится в следующий
        // период: «сразу» у периода ничего не отнимает. Без этого `elapsed`
        // стартовал с нуля, и гуляющий в `Moving` (а это почти любой) не давал
        // ни `repath_due`, ни `needs_path` — лестница возвращала `Hold`, и
        // человек до 1.2 с бежал по старому прогулочному пути, в том числе
        // на демона
        repath.0.set_duration(Duration::from_secs_f32(period));
        repath.0.almost_finish();
        let mut record = commands.entity(entity);
        record.remove::<HumanWanderTag>();
        if urgent {
            record.insert(UrgentPath);
        }
        record.insert((HumanFleeTag, repath));
    }
}

/// Wander → Flee у ближних: демон в радиусе паники. Сбор и запись перехода —
/// общий [`panic_pass`]; здесь остаётся своё: состав сборщиков (дальние,
/// `Without<FarTag>`, в сбор не попадают — в волне у портала сбор паники ограничен
/// ближним набором, дальние замечают демонов на своём срезе в `human/lod.rs`)
/// и срочность заявки.
#[allow(clippy::too_many_arguments)]
pub fn panic(
    mut commands: Commands,
    mut diagnostics: bevy::diagnostic::Diagnostics,
    humans: Res<SpatialGrid<Human>>,
    style: Res<HumanStyle>,
    demons: Query<&SimPosition, With<Demon>>,
    wanderers: Query<
        &SimPosition,
        (
            With<Human>,
            With<HumanWanderTag>,
            Without<crate::human::lod::FarTag>,
        ),
    >,
    seed: Res<WorldSeed>,
    mut movables: Query<(&mut Movable, &Pace, &PawnId, &mut WanderIndex)>,
) {
    let _measure = SimMeasure::new(&mut diagnostics, &SIM_PANIC_MS);
    panic_pass(
        &mut commands,
        &humans,
        &demons,
        &wanderers,
        &mut movables,
        &style,
        &seed,
        true,
    );
}

/// Всё, что применение лестницы бегства берёт у одной пешки. Собирается из
/// кортежа запроса вызывающей системы; ссылки живут ровно на вызов.
pub(crate) struct FleeingPawn<'a> {
    pub entity: Entity,
    pub position: Vec2,
    pub repath: &'a mut FleeRepath,
    pub pause: &'a mut WanderPause,
    pub movable: &'a mut Movable,
    pub heading: &'a mut WanderHeading,
    pub pace: &'a Pace,
    pub pawn_id: &'a PawnId,
    pub wander_index: &'a mut WanderIndex,
    pub recoil: &'a mut PanicRecoil,
}

/// Ступени бегства лестницы для одной пешки — тик таймера перепрокладки,
/// вопрос чистой [`decide`](crate::human::decide::decide), применение ответа:
/// успокоение (перестановка тегов, пауза из потока) или бегство (курс, запрет,
/// шаг до цели — [`flee_target`]). Один механизм на оба яруса: ближний [`flee`]
/// и дальний срез `far_slice` (`human/lod.rs`) различаются только темпом
/// (`dt` — дельта тика против срезной), составом демонов за спиной (`Option` —
/// ресурс сетки у дальнего может не существовать на голом стенде) и фактом
/// погони (`chased`); маршрут — заявка или прямая — остаётся вызывающему,
/// его возвращает `Some`.
///
/// Какой ступенью обернулся тик, решает чистая
/// [`decide`](crate::human::decide::decide) — она же выбирает, каким вопросом
/// спросить про угрозу. Точный поиск ближайшего демона идёт только на тиках
/// решения (раз в 45–77 тиков на бегущего), на остальных его заменяет
/// проверка занятости ячеек ([`SpatialGrid::any_in_cells_around`]): до этого
/// точный поиск бежал каждый тик у каждого бегущего и стоил 40% тика
/// симуляции (0.42 мс при ~1900 бегущих: они толпятся именно там, где демоны,
/// и каждый заново обходил одни и те же плотные ячейки, дёргая `Query::get`
/// на каждого кандидата).
///
/// На каждой перепрокладке запоминаются **две** величины, и обе — потому, что
/// в ветке успокоения демона в радиусе уже нет: курс прогулки
/// (`WanderHeading`, вектор бегства с личным веером) и запрет
/// (`PanicRecoil`, чистый вектор на демона — [`FleeAction::Flee::ban`]).
/// Устаревание запрета ограничено: период перепрокладки 0.7–1.2 с при
/// скорости бегства 8 м/с — не больше 9.6 м пройденного пути против разрыва в
/// 90 м, и ещё столько же на ход самого демона, то есть ≲13° ошибки при
/// запретном конусе ±45°. Это единственная погрешность, которая в него
/// заложена: веер разбегания в запрет не попадает вовсе, см. `ban`.
///
/// `None` — успокоился или держится: маршрут не нужен.
#[allow(clippy::too_many_arguments)]
pub(crate) fn flee_pass<F: QueryFilter>(
    commands: &mut Commands,
    dt: Duration,
    demons: Option<&SpatialGrid<Demon>>,
    demon_positions: &Query<'_, '_, (&SimPosition, Option<&PawnId>), F>,
    chased: bool,
    style: &HumanStyle,
    seed: &WorldSeed,
    pawn: FleeingPawn<'_>,
) -> Option<Vec2> {
    let FleeingPawn {
        entity,
        position,
        repath,
        pause,
        movable,
        heading,
        pace,
        pawn_id,
        wander_index,
        recoil,
    } = pawn;
    repath.0.tick(dt);
    let radius = HUMAN_PANIC_RADIUS * RADIUS_HYSTERESIS;
    let sense = FleeSense {
        position,
        pawn_id: pawn_id.0,
        chased,
        repath_due: repath.0.just_finished(),
        needs_path: movable.state.needs_path(),
    };
    let action = decide(&sense, |probe| match probe {
        ThreatProbe::Cells => {
            if demons.is_some_and(|demons| demons.any_in_cells_around(position, radius)) {
                Threat::Near
            } else {
                Threat::None
            }
        }
        ThreatProbe::Nearest => demons
            .and_then(|demons| {
                demons.nearest_in_range(
                    position,
                    radius,
                    |demon| crate::spatial::pawn_position(demon_positions, demon),
                    |demon| crate::spatial::pawn_order(demon_positions, demon),
                )
            })
            .map_or(Threat::None, |(_, position)| Threat::At(position)),
    });

    let away = match action {
        FleeAction::CalmDown => {
            movable.speed = pace.speed(HUMAN_WALK_SPEED, style.spread());
            // `to_idle` уносит и заявку бегства, если та ещё не уехала в
            // таск: пауза ниже 2–10 с, и перезаписать заявку новой целью
            // некому — а посчитанный по ней путь выбросит приёмка
            movable.to_idle(entity, commands, false);
            pause.0.set_duration(Duration::from_secs_f32(
                wander_index
                    .next(seed.0, RngDomain::Human, pawn_id.0)
                    .random_range(HUMAN_WANDER_PAUSE.0..HUMAN_WANDER_PAUSE.1),
            ));
            pause.0.reset();
            // `PanicRecoil` здесь НЕ ставится: он уже лежит на человеке с
            // последней перепрокладки, где демона было ещё видно. Здесь
            // его взять неоткуда — ветка и срабатывает потому, что поиск
            // никого не нашёл. Срочность снимается вместе с бегством; у
            // дальнего её нет, и снятие — пустая команда
            commands
                .entity(entity)
                .remove::<(HumanFleeTag, FleeRepath, UrgentPath)>()
                .insert(HumanWanderTag);
            return None;
        }
        FleeAction::Hold => return None,
        FleeAction::Flee { away, ban } => {
            // память о направлении угрозы — до отсева непроходимой цели,
            // иначе неудачный кадр оставил бы запрет от прошлой
            // перепрокладки, а то и вовсе без запрета. Компонент
            // постоянный (`#[require]` у `Human`), запись значения на месте —
            // без переноса между архетипами
            recoil.0 = Some(ban);
            away
        }
    };

    // память о направлении угрозы — пишется до отсева непроходимой цели,
    // иначе неудачный кадр оставил бы курс от прошлой перепрокладки
    heading.0 = away;
    // поток заводится здесь, а не заранее на итерацию: `next` сдвигает
    // номер решения, и заведённый заранее поток крутил бы счётчик каждый
    // тик у каждого бегущего — в том числе на тиках, где решения нет
    // вовсе. По той же причине своё `next` у ветки успокоения
    let step = wander_index
        .next(seed.0, RngDomain::Human, pawn_id.0)
        .random_range(FLEE_STEP.0..FLEE_STEP.1);
    Some(flee_target(position, away, step))
}

/// Flee у ближних: бег от ближайшего демона с троттлингом перепрокладки;
/// демоны отстали (×1.5 радиуса) — успокоение. Применение лестницы — общий
/// [`flee_pass`]; здесь остаётся своё: кто из демонов гонится (чужая цель —
/// бегство по чистому вектору от демона, без веера) и маршрут — заявка на
/// поиск ([`request_wander_path`]), которую дальний не подаёт.
#[allow(clippy::too_many_arguments)]
pub fn flee(
    mut commands: Commands,
    mut diagnostics: bevy::diagnostic::Diagnostics,
    time: Res<Time>,
    backend: Res<Backend>,
    demons: Res<SpatialGrid<Demon>>,
    demon_positions: Query<(&SimPosition, Option<&PawnId>), With<Demon>>,
    chasing: Query<&ChaseTarget, With<Demon>>,
    style: Res<HumanStyle>,
    seed: Res<WorldSeed>,
    mut query: Query<
        (
            Entity,
            &SimPosition,
            &mut FleeRepath,
            &mut WanderPause,
            &mut Movable,
            &mut WanderHeading,
            &Pace,
            &PawnId,
            &mut WanderIndex,
            &mut PanicRecoil,
        ),
        // дальний беглец бежит своим срезом (`human/lod.rs`): без заявки,
        // путь-прямой; под тумблером детерминизма фильтр никого не режет
        (
            With<Human>,
            With<HumanFleeTag>,
            Without<crate::human::lod::FarTag>,
        ),
    >,
) {
    let _measure = SimMeasure::new(&mut diagnostics, &SIM_FLEE_MS);
    let walkable = backend.walkable();
    // за кем прямо сейчас гонятся — те бегут по чистому вектору от демона
    let chased: bevy::platform::collections::HashSet<Entity> =
        chasing.iter().map(|chase_target| chase_target.0).collect();

    for (
        entity,
        sim_position,
        mut repath,
        mut pause,
        mut movable,
        mut heading,
        pace,
        pawn_id,
        mut wander_index,
        mut recoil,
    ) in &mut query
    {
        if let Some(target) = flee_pass(
            &mut commands,
            time.delta(),
            Some(&*demons),
            &demon_positions,
            chased.contains(&entity),
            &style,
            &seed,
            FleeingPawn {
                entity,
                position: sim_position.get(),
                repath: &mut repath,
                pause: &mut pause,
                movable: &mut movable,
                heading: &mut heading,
                pace,
                pawn_id,
                wander_index: &mut wander_index,
                recoil: &mut recoil,
            },
        ) {
            // хвост скелета прогулки — просев цели и подача заявки — один и
            // тот же шаг для всех (см. `request_wander_path`); фактически
            // выбранный тайл беглецу не нужен, его ведёт направление от демона
            request_wander_path(
                &mut commands,
                &walkable,
                entity,
                &mut movable,
                sim_position.get(),
                target,
            );
        }
    }
}

/// Мирная цель принята — один хвост на оба яруса (ближний
/// [`pick_wander_targets`](crate::human::systems::pick_wander_targets) и
/// дальний срез `far_slice`): курс по фактически выбранной цели, тег первой
/// прогулки снят, запрет погашен, следующая пауза брошена из потока пешки.
/// Зовут после удачного маршрута — заявки у ближнего, прямой у дальнего;
/// сам выбор цели остаётся за ярусом (у ближнего есть «дела» к зданиям,
/// дальний гуляет без поручений) — различие по задумке.
#[allow(clippy::too_many_arguments)]
pub(crate) fn accept_wander_target(
    commands: &mut Commands,
    entity: Entity,
    target_tile: IVec2,
    position: Vec2,
    heading: &mut WanderHeading,
    first_wander: bool,
    recoil: &mut PanicRecoil,
    pause: &mut WanderPause,
    rng: &mut SimRng,
) {
    // курс — по фактически выбранной цели, следующая пойдёт от него
    if let Some(direction) = heading_towards(position, target_tile) {
        heading.0 = direction;
    }

    if first_wander {
        commands.entity(entity).remove::<HumanFirstWanderTag>();
    }
    // запрет живёт ровно до первой удачной цели — гасится записью на месте:
    // компонент постоянный (`#[require]` у `Human`), и снятие командой
    // перегоняло бы человека между архетипами на каждом выборе
    recoil.0 = None;

    // следующая пауза — уже после прибытия
    pause.0.set_duration(roll_wander_pause(rng));
    pause.0.reset();
}

/// Спасение за краем карты — одна операция на оба яруса: проверка — чистая
/// [`escaped`], деспавн и счёт в общей телеметрии; инвариант
/// `alive + killed + escaped` не различает ярусов. Ближний [`escape`] зовёт её
/// каждый тик, дальний срез — после шага.
pub(crate) fn escape_at_border(
    commands: &mut Commands,
    telemetry: &mut Telemetry,
    entity: Entity,
    position: Vec2,
) -> bool {
    if !escaped(position) {
        return false;
    }
    commands.entity(entity).despawn();
    telemetry.escaped += 1;
    debug!("human {entity} escaped (total {})", telemetry.escaped);
    true
}

/// Паникующий пересёк границу карты — «спасся», despawn [Q12]. Само спасение
/// — общий [`escape_at_border`]; здесь остаётся свой состав: ближние беглецы
/// (`Without<FarTag>`), дальние проверяются на своём срезе.
pub fn escape(
    mut commands: Commands,
    mut diagnostics: bevy::diagnostic::Diagnostics,
    mut telemetry: ResMut<Telemetry>,
    query: Query<
        (Entity, &SimPosition),
        (
            With<Human>,
            With<HumanFleeTag>,
            Without<crate::human::lod::FarTag>,
        ),
    >,
) {
    let _measure = SimMeasure::new(&mut diagnostics, &SIM_ESCAPE_MS);
    for (entity, sim_position) in &query {
        escape_at_border(&mut commands, &mut telemetry, entity, sim_position.get());
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::movement::{MovableState, PathfindingRequest, RequestedAt};
    use crate::rng::WorldSeed;

    /// Мир бегства: общий двор плюс то, что нужно именно людям — сетка
    /// демонов, от которых бегут, их стиль и жребий.
    fn app() -> App {
        let mut app = crate::sim_yard::behavior_yard();
        app.init_resource::<SpatialGrid<Demon>>()
            .init_resource::<HumanStyle>()
            .init_resource::<WorldSeed>()
            .add_systems(Update, flee);
        app
    }

    /// Двор перехода: обе системы в одном `chain`, как в игре, плюс сетка
    /// людей, из которой `panic` собирает соседей демона.
    fn panic_app() -> App {
        let mut app = crate::sim_yard::behavior_yard();
        app.init_resource::<SpatialGrid<Demon>>()
            .init_resource::<SpatialGrid<Human>>()
            .init_resource::<HumanStyle>()
            .init_resource::<WorldSeed>()
            .add_systems(Update, (panic, flee).chain());
        app
    }

    /// Демон, попадающий и в запрос позиций, и в сетку, — иначе точный поиск
    /// его не найдёт и лестница уйдёт в успокоение.
    fn spawn_demon(app: &mut App, position: Vec2) -> Entity {
        let demon = app
            .world_mut()
            .spawn((Demon, SimPosition::new(position)))
            .id();
        app.world_mut()
            .resource_mut::<SpatialGrid<Demon>>()
            .insert(demon, position);
        demon
    }

    /// Бегущий с досчитавшим таймером перепрокладки: тик решения, точный
    /// поиск. `heading` — курс с прошлой перепрокладки.
    fn spawn_runner(app: &mut App, position: Vec2, heading: Vec2) -> Entity {
        let mut repath = FleeRepath::default();
        // таймер здесь тик решения НЕ даёт: `Time` во дворе не идёт, дельта
        // нулевая, и `just_finished` после `tick(0)` уже ложно. Решение
        // поднимает `needs_path` — `Movable::new` встаёт в `Idle`
        repath.0.almost_finish();
        app.world_mut()
            .spawn((
                Human,
                HumanFleeTag,
                SimPosition::new(position),
                repath,
                WanderPause(Timer::from_seconds(1.0, TimerMode::Once)),
                Movable::new(1.0),
                WanderHeading(heading),
                Pace(1.0),
                PawnId(3),
                crate::rng::WanderIndex::default(),
            ))
            .id()
    }

    /// Гуляющий на ходу: `Moving` — то состояние, в котором `needs_path`
    /// ложно, и решение бегства может поднять только таймер.
    fn spawn_walker(app: &mut App, position: Vec2) -> Entity {
        let mut movable = Movable::new(1.0);
        movable.state = MovableState::Moving(IVec2::new(5, 5));
        let walker = app
            .world_mut()
            .spawn((
                Human,
                HumanWanderTag,
                SimPosition::new(position),
                movable,
                WanderHeading(Vec2::Y),
                WanderPause(Timer::from_seconds(1.0, TimerMode::Once)),
                Pace(0.0),
                PawnId(3),
                crate::rng::WanderIndex::ready(),
            ))
            .id();
        app.world_mut()
            .resource_mut::<SpatialGrid<Human>>()
            .insert(walker, position);
        walker
    }

    /// Ставит человека в состояние ожидания ответа: `Movable::state =
    /// MovableState::Pathfinding(goal)`, вставляет `PathfindingRequest` и её
    /// метку `RequestedAt(0)`.
    fn file_flee_request(app: &mut App, runner: Entity, goal: IVec2) {
        let start_tile = IVec2::new(100, 100);
        let mut runner = app.world_mut().entity_mut(runner);
        runner.insert((
            PathfindingRequest {
                start_tile,
                end_tile: goal,
            },
            RequestedAt(0),
        ));
        // `MovableState` — поле `Movable`, а не компонент
        runner.get_mut::<Movable>().expect("Movable").state = MovableState::Pathfinding(goal);
    }

    fn recoil(app: &App, entity: Entity) -> Option<Vec2> {
        app.world()
            .get::<PanicRecoil>(entity)
            .and_then(|recoil| recoil.0)
    }

    /// Двор паники без системы в расписании — тестовая система запускается
    /// через [`bevy::ecs::system::RunSystemOnce::run_system_once`].
    fn panic_yard() -> App {
        let mut app = crate::sim_yard::behavior_yard();
        // сетка людей — та, по которой `panic` собирает соседей демона
        app.init_resource::<SpatialGrid<Human>>()
            .init_resource::<SpatialGrid<Demon>>()
            .init_resource::<HumanStyle>()
            .init_resource::<WorldSeed>();
        app
    }

    /// Гуляющий с полным набором компонентов: [`Human`], [`HumanWanderTag`],
    /// [`SimPosition`], [`Movable`], [`Pace`], [`PawnId`], [`crate::rng::WanderIndex`].
    /// Вставляется в [`SpatialGrid<Human>`], иначе система его не найдёт.
    fn spawn_wanderer(app: &mut App, position: Vec2, pawn_id: u32) -> Entity {
        let wanderer = app
            .world_mut()
            .spawn((
                Human,
                HumanWanderTag,
                SimPosition::new(position),
                Movable::new(HUMAN_WALK_SPEED),
                Pace(1.0),
                PawnId(pawn_id),
                crate::rng::WanderIndex::ready(),
            ))
            .id();
        app.world_mut()
            .resource_mut::<SpatialGrid<Human>>()
            .insert(wanderer, position);
        wanderer
    }

    /// Демон для теста паники — не вставляется в сетку, так как система
    /// читает демонов запросом `Query<&SimPosition, With<Demon>>`.
    fn spawn_demon_entity(app: &mut App, position: Vec2) -> Entity {
        app.world_mut()
            .spawn((Demon, SimPosition::new(position)))
            .id()
    }

    /// Проводка того, что решает [`decide`]: запрет, снятый с чистого вектора
    /// на демона, обязан доехать до компонента.
    ///
    /// Курс здесь заведомо «неправильный» — смотрит вбок, а не от демона.
    /// Синтез запрета из курса (`-WanderHeading`), как было раньше, дал бы
    /// ровно его, и тест это отличает.
    #[test]
    fn a_repath_remembers_where_the_demon_was_not_where_the_runner_looks() {
        let app = &mut app();
        let position = Vec2::new(100.0, 100.0);
        spawn_demon(app, position - Vec2::X * 20.0);
        let runner = spawn_runner(app, position, Vec2::Y);

        app.update();

        let ban = recoil(app, runner).expect("перепрокладка обязана запомнить угрозу");
        assert!(
            (ban - Vec2::NEG_X).length() < 1e-3,
            "запрет {ban:?} смотрит не на демона"
        );
    }

    /// Успокоение НЕ трогает запрет: демона в радиусе нет, взять новый
    /// неоткуда, а прежний — единственное, что о нём известно.
    #[test]
    fn calming_down_keeps_the_ban_the_last_repath_left() {
        let app = &mut app();
        // демонов в мире нет вовсе — первый же тик успокаивает
        let runner = spawn_runner(app, Vec2::new(100.0, 100.0), Vec2::Y);
        app.world_mut()
            .entity_mut(runner)
            .insert(PanicRecoil(Some(Vec2::NEG_X)));

        app.update();

        assert!(
            app.world().get::<HumanWanderTag>(runner).is_some(),
            "демонов нет — человек обязан успокоиться"
        );
        assert_eq!(
            recoil(app, runner),
            Some(Vec2::NEG_X),
            "успокоение переписало запрет курсом прогулки"
        );
    }

    /// Заявку бегства, если та не уехала в таск, снимает только `to_idle`.
    /// Оставленная — это полный A*, чей ответ выбросит приёмка. На волне
    /// успокоения (пауза 2–10 с, перезаписать заявку новой целью некому) это
    /// сотни выброшенных поисков за тик.
    #[test]
    fn calming_down_cancels_the_flee_search_that_never_left_the_queue() {
        let app = &mut app();
        let runner = spawn_runner(app, Vec2::new(100.0, 100.0), Vec2::Y);
        file_flee_request(app, runner, IVec2::new(50, 50));

        app.update();

        assert!(
            app.world().get::<HumanWanderTag>(runner).is_some(),
            "человек обязан успокоиться"
        );
        assert!(
            app.world().get::<PathfindingRequest>(runner).is_none(),
            "успокоение обязано снять заявку"
        );
        assert!(
            app.world().get::<RequestedAt>(runner).is_none(),
            "успокоение обязано снять метку тика"
        );
        assert!(matches!(
            app.world().get::<Movable>(runner).expect("Movable").state,
            MovableState::Idle
        ));
    }

    /// Паника обязана дать курс бегства НА ТОМ ЖЕ ТИКЕ. Пока таймер
    /// перепрокладки вставлялся с нуля, идущий гуляющий не давал ни
    /// `repath_due`, ни `needs_path`, лестница возвращала `Hold`, и человек
    /// до 1.2 с бежал по старому прогулочному пути — в том числе на демона.
    #[test]
    fn a_fresh_panic_repaths_on_the_very_tick_it_starts() {
        let app = &mut panic_app();
        let position = Vec2::new(100.0, 100.0);
        spawn_demon(app, position - Vec2::X * 20.0);
        let walker = spawn_walker(app, position);

        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(1.0 / 64.0));
        app.update();

        assert!(app.world().get::<HumanFleeTag>(walker).is_some());
        // запрос ставится только на ступени `Flee` — его наличие и есть
        // доказательство, что решение случилось, а не `Hold`
        let ban = recoil(app, walker).expect("первая же перепрокладка обязана быть на этом тике");
        assert!(
            (ban - Vec2::NEG_X).length() < 1e-3,
            "запрет {ban:?} смотрит не на демона"
        );
        assert!(matches!(
            app.world().get::<Movable>(walker).expect("Movable").state,
            MovableState::Pathfinding(_)
        ));
        // «сразу» не съело период: следующая перепрокладка снова по жребию
        let period = app
            .world()
            .get::<FleeRepath>(walker)
            .expect("FleeRepath")
            .0
            .duration()
            .as_secs_f32();
        assert!(
            (0.7..1.2).contains(&period),
            "период перепрокладки {period}"
        );
    }

    /// Паника обязана дать каждому гуляющему период из его собственного потока
    /// жребия. Молчаливый дефолт 1.0 вместо `expect` означал бы два человека с
    /// одинаковыми периодами — тот факт, что обе пешки вызывают `WanderIndex::next`,
    /// но период не зависит от результата, иначе бы и не был одинаковым.
    #[test]
    fn panic_gives_each_runner_a_period_from_its_own_stream() {
        use bevy::ecs::system::RunSystemOnce;

        let app = &mut panic_yard();
        let position = Vec2::new(100.0, 100.0);
        spawn_demon_entity(app, position);
        let runner_a = spawn_wanderer(app, Vec2::new(110.0, 100.0), 3);
        let runner_b = spawn_wanderer(app, Vec2::new(112.0, 100.0), 4);

        app.world_mut().run_system_once(panic).expect("паника");

        // оба переведены в бегство
        assert!(app.world().get::<HumanFleeTag>(runner_a).is_some());
        assert!(app.world().get::<HumanFleeTag>(runner_b).is_some());
        assert!(app.world().get::<HumanWanderTag>(runner_a).is_none());
        assert!(app.world().get::<HumanWanderTag>(runner_b).is_none());

        // скорость каждого равна скорости бегства, а не молчаливому дефолту
        let speed_a = app.world().get::<Movable>(runner_a).expect("Movable").speed;
        let speed_b = app.world().get::<Movable>(runner_b).expect("Movable").speed;
        let pace = Pace(1.0);
        let style = HumanStyle::default();
        let expected_speed = pace.speed(HUMAN_FLEE_SPEED, style.spread());
        assert!((speed_a - expected_speed).abs() < 1e-5);
        assert!((speed_b - expected_speed).abs() < 1e-5);

        // периоды лежат в допустимом диапазоне и различаются
        let period_a = app
            .world()
            .get::<FleeRepath>(runner_a)
            .expect("FleeRepath")
            .0
            .duration()
            .as_secs_f32();
        let period_b = app
            .world()
            .get::<FleeRepath>(runner_b)
            .expect("FleeRepath")
            .0
            .duration()
            .as_secs_f32();
        assert!((0.7..1.2).contains(&period_a));
        assert!((0.7..1.2).contains(&period_b));
        assert!(
            (period_a - period_b).abs() > 1e-3,
            "период не из потока решений пешки"
        );
    }

    /// Спека нового контракта: неполный гуляющий — это баг, а не повод
    /// для молчаливого дефолта.
    #[test]
    #[should_panic(expected = "Movable/Pace/PawnId/WanderIndex")]
    fn a_wanderer_without_a_decision_stream_is_a_bug_not_a_default() {
        use bevy::ecs::system::RunSystemOnce;

        let app = &mut panic_yard();
        spawn_demon_entity(app, Vec2::new(100.0, 100.0));
        // неполный гуляющий: нет Movable, Pace, PawnId, WanderIndex
        let position = Vec2::new(110.0, 100.0);
        let incomplete = app
            .world_mut()
            .spawn((Human, HumanWanderTag, SimPosition::new(position)))
            .id();
        // вставим в сетку, иначе система его не найдёт
        app.world_mut()
            .resource_mut::<SpatialGrid<Human>>()
            .insert(incomplete, position);

        app.world_mut().run_system_once(panic).expect("паника");
    }
}
