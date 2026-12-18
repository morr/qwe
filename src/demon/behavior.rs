//! Стейт-машина демона: Wander / Chase / Devour.

use bevy::prelude::*;
use rand::RngExt;

use crate::demon::claims::ChaseClaims;
use crate::demon::components::{
    CHASE_BAN_RADIUS, CHASE_BAN_TICKS, ChaseBan, ChaseComponents, ChaseMisses, ChaseRepath,
    ChaseTarget, Demon, DemonChaseTag, DemonDevourTag, DemonLungeTag, DemonSlice, DemonStyle,
    DemonWanderTag, DevourUntil,
};
use crate::demon::decide::{ChaseAction, ChaseSense, Victim, decide};
use crate::determinism::SimTick;
use crate::diagnostics::{SIM_ACQUIRE_MS, SIM_CHASE_MS, SimMeasure};
use crate::grid::world_to_tile;
use crate::human::Human;
use crate::movement::{
    Movable, MovableState, PathfindingRequest, PathfindingTask, PawnEdit, PawnGrids,
    PreviousSimPosition, SimPosition, request_wander_path,
};
use crate::navigation::Backend;
use crate::rng::Species;
use crate::settings::{
    DEMON_AGGRO_RADIUS, DEMON_DEVOUR_PAUSE, DEVOUR_PULSE_MAX_SCALE, DEVOUR_PULSE_PERIOD,
};
use crate::spatial::SpatialGrid;
use crate::telemetry::Telemetry;

/// Мишень строк переходов, которые случаются по многу раз за тик (захват,
/// убийство, конец пожирания). Фильтр журнала в `main.rs` держит её выключенной:
/// синхронная запись в stdout стоит ≈10 мкс на строку, три строки на убийство —
/// ≈0,06–0,09 мс из тика в 1,7 мс. Включаются переопределением фильтра:
/// `RUST_LOG='info,qwe=trace,qwe::transitions=debug' cargo run`.
pub const TRANSITIONS: &str = "qwe::transitions";

/// Wander → Chase: ближайший человек в радиусе агро, у которого ещё нет
/// `MAX_CHASERS_PER_TARGET` преследователей и на котором не стоит метка
/// «добыча недостижима» ([`ChaseBan`]). Демон берёт агро с первого же
/// тика после выхода из портала.
///
/// Целиком — режим детерминизма: реплей не знает про живые срезы. В живом
/// режиме тот же проход идёт четвертями, [`acquire_slice`] — агро может
/// запоздать до K = [`crate::demon::components::ACQUIRE_SLICE_TICKS`] тиков
/// (заговор невидим), цена прохода с 3500 демонов делится на четыре.
#[allow(clippy::too_many_arguments)]
pub fn acquire_targets(
    mut commands: Commands,
    mut diagnostics: bevy::diagnostic::Diagnostics,
    mut claims: Local<ChaseClaims>,
    humans: Res<SpatialGrid<Human>>,
    positions: Query<(&SimPosition, Option<&crate::rng::PawnId>), With<Human>>,
    chasing: Query<&ChaseTarget, With<Demon>>,
    bans: Query<(), With<ChaseBan>>,
    query: Query<(Entity, &SimPosition), (With<Demon>, With<DemonWanderTag>)>,
) {
    let _measure = SimMeasure::new(&mut diagnostics, &SIM_ACQUIRE_MS);
    // счёт на начало тика — в `Local`-ячейке: ёмкость переживает тики,
    // пересборка на месте
    *claims = std::mem::take(&mut *claims).refilled(chasing.iter().map(|target| target.0));
    acquire_pass(
        &mut commands,
        &mut claims,
        &humans,
        &positions,
        &bans,
        query.iter(),
    );
}

/// Одна четверть acquisition: те же правила на демонах своего среза
/// (`DemonSlice<S>`, `PawnId % ACQUIRE_SLICE_TICKS`), гейт `tick % K == S`
/// оставляет активной одну копию на тик — как у дальних людей
/// (`human/lod.rs::far_slice`, паттерн фазы 2 того же плана). Заявки в
/// `ChaseTarget` ставятся командами и применяются на точке синхронизации
/// перед `chase`, так что очередь на жертву (`ChaseClaims`) в каждый момент
/// полна: соседние срезы видят чужие заявки со следующего тика.
#[allow(clippy::too_many_arguments)]
pub fn acquire_slice<const S: u8>(
    mut commands: Commands,
    mut diagnostics: bevy::diagnostic::Diagnostics,
    mut claims: Local<ChaseClaims>,
    humans: Res<SpatialGrid<Human>>,
    positions: Query<(&SimPosition, Option<&crate::rng::PawnId>), With<Human>>,
    chasing: Query<&ChaseTarget, With<Demon>>,
    bans: Query<(), With<ChaseBan>>,
    query: Query<(Entity, &SimPosition), (With<Demon>, With<DemonWanderTag>, With<DemonSlice<S>>)>,
) {
    let _measure = SimMeasure::new(&mut diagnostics, &SIM_ACQUIRE_MS);
    // счёт на начало тика — в `Local`-ячейке: ёмкость переживает тики,
    // пересборка на месте
    *claims = std::mem::take(&mut *claims).refilled(chasing.iter().map(|target| target.0));
    acquire_pass(
        &mut commands,
        &mut claims,
        &humans,
        &positions,
        &bans,
        query.iter(),
    );
}

/// Общий проход поиска жертв: по выборке блуждающих демонов найти каждому
/// ближайшего свободного и перевести в погоню. `claims` — счёт на начало тика;
/// заявки прохода дописываются в него по ходу.
fn acquire_pass<'a>(
    commands: &mut Commands,
    claims: &mut ChaseClaims,
    humans: &SpatialGrid<Human>,
    positions: &Query<(&SimPosition, Option<&crate::rng::PawnId>), With<Human>>,
    bans: &Query<(), With<ChaseBan>>,
    wanderers: impl Iterator<Item = (Entity, &'a SimPosition)>,
) {
    for (entity, sim_position) in wanderers {
        let Some((human, _)) = humans.nearest_in_range_where(
            sim_position.get(),
            DEMON_AGGRO_RADIUS,
            |candidate| crate::spatial::pawn_position(positions, candidate),
            |candidate| crate::spatial::pawn_order(positions, candidate),
            // помеченной жертвы нет для охоты, что и занятой
            |candidate| !claims.is_full(candidate) && !bans.contains(candidate),
        ) else {
            continue;
        };
        claims.claim(human);

        // скорость здесь не трогаем: она одна на все состояния демона и живёт
        // в `Movable::speed` со спавна (`sync_demon_speed` ведёт её дальше)
        // Первый путь к жертве — в тик захвата, дальше — по таймеру: свежий
        // таймер означал идущему (`Moving` не даёт ни `repath_due`, ни
        // `needs_path`) ответ `Hold`, и демон до `DEMON_CHASE_REPATH` дохаживал
        // блуждающий отрезок прочь от только что найденной жертвы. Тот же
        // приём, что у `human::behavior::panic` с его `FleeRepath`
        let mut repath = ChaseRepath::default();
        repath.0.almost_finish();
        commands.entity(entity).remove::<DemonWanderTag>().insert((
            DemonChaseTag,
            ChaseTarget(human),
            repath,
            ChaseMisses::default(),
        ));
        debug!(target: TRANSITIONS, "demon {entity} Wander => Chase {human}");
    }
}

/// Снимает метки «добыча недостижима», которые перестали быть правдой: вышел
/// срок, либо человек ушёл от места, где его признали недостижимым, — там
/// путь к нему мог появиться. Идёт до захвата: пока метка висит, она в силе,
/// и фильтрам захвата довольно одного её наличия.
///
/// О метке — два сравнения и никаких запросов к мешу: метка о месте жертвы, а
/// не о состоянии меша под ней.
pub(crate) fn lift_chase_bans(
    mut commands: Commands,
    tick: Res<SimTick>,
    banned: Query<(Entity, Option<&SimPosition>, &ChaseBan)>,
) {
    let radius_squared = CHASE_BAN_RADIUS * CHASE_BAN_RADIUS;
    for (entity, position, ban) in &banned {
        let moved_on = position
            .is_some_and(|position| position.get().distance_squared(ban.at) > radius_squared);
        if tick.0 >= ban.until || moved_on {
            commands.entity(entity).remove::<ChaseBan>();
        }
    }
}

/// Chase: догоняем цель; цель умерла/сбежала/далеко — обратно в Wander;
/// догнали — `kill_human`, напрямую из тела. В такт перепрокладки пробуем сменить
/// цель: если делим её с другим демоном — на никем не занятого человека не
/// дальше ×1.5 текущей дистанции, иначе — на любого, кто ближе ×0.7 её.
/// В обоих случаях только при прямой видимости. Вблизи — бросок напрямую
/// (см. `DEMON_LUNGE_RANGE`).
///
/// Здесь только применение: какая ступень лестницы сработала, решает чистая
/// [`decide`] — там же лежат все пороги и их обоснования, там же они и
/// проверяются, без `App` и навмеша.
///
/// `Without<Human>` в фильтре обязателен: обе выборки трогают `SimPosition`,
/// и без него планировщик видит конфликт доступа.
#[allow(clippy::too_many_arguments)]
pub fn chase(
    mut commands: Commands,
    mut diagnostics: bevy::diagnostic::Diagnostics,
    time: Res<Time>,
    tick: Res<SimTick>,
    style: Res<DemonStyle>,
    backend: Res<Backend>,
    mut grids: PawnGrids,
    bans: Query<(), With<ChaseBan>>,
    mut claims_cell: Local<ChaseClaims>,
    mut query: Query<
        (
            Entity,
            &mut SimPosition,
            &mut PreviousSimPosition,
            &mut ChaseTarget,
            &mut ChaseRepath,
            &mut ChaseMisses,
            &mut Movable,
            Has<DemonLungeTag>,
            Has<PathfindingTask>,
            Has<PathfindingRequest>,
        ),
        (With<Demon>, With<DemonChaseTag>, Without<Human>),
    >,
    targets: Query<(&SimPosition, Option<&crate::rng::PawnId>), With<Human>>,
    // то, чем пользовалось убийство, пока было событием с обсервером
    mut kill: KillInputs,
) {
    let _measure = SimMeasure::new(&mut diagnostics, &SIM_CHASE_MS);
    let walkable = backend.walkable();
    // один труп — одно убийство: дедупликация внутри тика, пока команды
    // (снятие `Human`) ещё не применились
    let mut killed_this_tick: bevy::platform::collections::HashSet<Entity> =
        bevy::platform::collections::HashSet::default();

    // счёт — в `Local`-ячейке системы: ёмкость переживает тики, пересборка на
    // месте, без цепочки переразмещений у таблицы, начатой с пустой
    let mut claims = std::mem::take(&mut *claims_cell).refilled(
        query
            .iter()
            .map(|(_, _, _, chase_target, ..)| chase_target.0),
    );
    // читается один раз за проход, а не на каждого преследователя
    let lunge_bonus = style.lunge();

    for (
        entity,
        mut sim_position,
        mut previous,
        mut chase_target,
        mut repath,
        mut misses,
        mut movable,
        lunging,
        has_task,
        has_request,
    ) in &mut query
    {
        let target = targets
            .get(chase_target.0)
            .ok()
            .map(|(position, _)| position.get())
            .filter(|_| !killed_this_tick.contains(&chase_target.0));
        let has_path = !movable.path.is_empty();
        // идёт по пути — значит, к цели пробиться можно, и счёт отказов больше
        // не в счёт. Обнуляет именно ходьба, а не подача заявки: иначе счёт
        // пережил бы удавшуюся попытку и сработал на первом же пустом пути —
        // например, после отменённого броска
        if has_path && matches!(movable.state, MovableState::Moving(_)) {
            misses.0 = 0;
        }
        // поиск к этой цели уже отказывал: следующая заявка — повтор
        let failed = matches!(movable.state, MovableState::PathfindingError(_));
        let sense = ChaseSense {
            position: sim_position.get(),
            target,
            speed: movable.speed,
            lunge_bonus,
            delta_secs: time.delta_secs(),
            state: movable.state.clone(),
            has_path,
            walked: movable.last_direction != Vec2::ZERO,
            search_in_flight: has_task || has_request,
            // спрашиваем таймер, а не крутим его: тикать он обязан только на
            // тех ступенях, до которых лестница дошла, — бросок и ожидание
            // первого пути его замораживают
            repath_due: repath.0.remaining() <= time.delta(),
            shared_target: claims.is_full(chase_target.0),
            misses: misses.0,
        };
        let action = decide(
            &sense,
            || target.is_some_and(|position| walkable.line_of_sight(sim_position.get(), position)),
            // Поиск замены — чувство, а не хвост применения: лестница зовёт его
            // сама и ровно на своей ступени. Прямая видимость проверяется
            // только у победителя поиска: близкий по евклиду, но отрезанный
            // домом или рекой человек недостижим, а гонять `line_of_sight` по
            // каждому кандидату в 3×3 клетках (при 20 000 человек это десятки)
            // — совсем другие деньги.
            |rule| {
                let humans = grids.humans.as_deref()?;
                humans
                    .nearest_in_range_where(
                        sim_position.get(),
                        rule.radius,
                        |candidate| crate::spatial::pawn_position(&targets, candidate),
                        |candidate| crate::spatial::pawn_order(&targets, candidate),
                        |candidate| {
                            candidate != chase_target.0
                                && !killed_this_tick.contains(&candidate)
                                && claims.has_room_for(candidate, rule.max_chasers)
                                // недостижимую жертву не предлагают в замену
                                && !bans.contains(candidate)
                        },
                    )
                    .filter(|&(_, position)| walkable.line_of_sight(sim_position.get(), position))
                    .map(|(entity, position)| Victim { entity, position })
            },
        );

        // цель разорвала дистанцию или ушла за угол — бросок отменён
        if lunging && action.cancels_lunge() {
            commands.entity(entity).remove::<DemonLungeTag>();
        }
        // какие выходы из погони освобождают место в очереди на жертву —
        // правило `ChaseAction`, не этой лестницы
        if action.releases_claim() {
            claims.release(chase_target.0);
        }

        let target_pos = match action {
            // выходы из погони отличались только тем, освобождает ли выход
            // место в очереди на жертву, — а это теперь спрошено выше
            ChaseAction::LostTarget | ChaseAction::GaveUp | ChaseAction::Unreachable => {
                back_to_wander(&mut commands, entity);
                // память о недостижимой добыче живёт на ней самой и помнит
                // место: захват — чистая дистанция, и без метки демон взял бы
                // ту же жертву не позже четвёртого тика, а с ней — дрожал на месте
                if matches!(action, ChaseAction::Unreachable)
                    && let Some(at) = target
                {
                    commands.entity(chase_target.0).insert(ChaseBan {
                        until: tick.0.saturating_add(CHASE_BAN_TICKS),
                        at,
                    });
                    debug!("demon {entity} gives up {} as unreachable", chase_target.0);
                }
                continue;
            }
            ChaseAction::Kill => {
                killed_this_tick.insert(chase_target.0);
                // `Kill` лестница отвечает, только видя цель (`decide`), — её
                // позиция уже прочитана в `target`
                if let Some(at) = target {
                    kill_human(
                        &mut kill,
                        &mut commands,
                        &mut movable,
                        entity,
                        chase_target.0,
                        at,
                    );
                }
                continue;
            }
            ChaseAction::Lunge { advance } => {
                // путь больше не нужен: дальше демона ведёт бросок, а не
                // `move_moving_entities`. Надбавка к скорости живёт внутри
                // `advance`, а не в `Movable::speed`, — снимать её с выходом
                // из броска не нужно, её просто некому унести.
                if !matches!(movable.state, MovableState::Idle) {
                    movable.to_idle(entity, &mut commands, false);
                }
                if !lunging {
                    commands.entity(entity).insert(DemonLungeTag);
                }
                let landing = sim_position.get() + advance;
                // прошлую позицию ведёт дверь (`PawnEdit::push`): бросок —
                // единственный писатель этого тика (демон после `to_idle`
                // стоит, separation его исключает), концы интерполяции
                // сводятся на точку приземления — иначе демон дрожал бы у
                // жертвы весь девор-покой. Бросок — писатель мимо шага
                // движения: сетку ведёт дверь
                PawnEdit {
                    entity,
                    movable: &mut movable,
                    sim_position: &mut sim_position,
                    previous: &mut previous,
                    commands: &mut commands,
                    species: Some(Species::Demon),
                }
                .push(&mut grids, landing, false);
                continue;
            }
            ChaseAction::WaitForPath => continue,
            ChaseAction::Hold => {
                repath.0.tick(time.delta());
                continue;
            }
            ChaseAction::Repath { target } => {
                repath.0.tick(time.delta());
                // заявка после отказа поиска — ещё один повтор; счёт удачной
                // попытки обнуляет ходьба по пути (в начале прохода)
                if failed {
                    misses.0 = misses.0.saturating_add(1);
                }
                target
            }
            ChaseAction::Switch { to } => {
                repath.0.tick(time.delta());
                // место переезжает одной операцией: раньше это была пара
                // `release` + `claim`, четвёртый сайт правки счёта и
                // единственный, мимо которого шёл исчерпывающий `match`
                claims.transfer(chase_target.0, to.entity);
                debug!(
                    "demon {entity} switches chase {} => {}",
                    chase_target.0, to.entity
                );
                chase_target.0 = to.entity;
                // отказы относились к прежней цели
                misses.0 = 0;
                to.position
            }
        };

        let target_tile = world_to_tile(target_pos);
        let current_goal = match movable.state {
            MovableState::Moving(goal) | MovableState::Pathfinding(goal) => Some(goal),
            _ => None,
        };
        if current_goal == Some(target_tile) {
            continue;
        }

        // хвост скелета прогулки: просев цели и подача заявки — один и тот же
        // шаг независимо от того, кто выбрал цель. Возврат (фактически
        // выбранный тайл) здесь не нужен: курса у демона нет, его ведёт цель
        // погони, а не память о направлении.
        //
        // Не удалось подать — попытка неудачна наравне с отказом поиска:
        // цель не просеивается даже по сетке, и без счёта такой демон
        // переспрашивал бы каждый тик, не оставив следа в счётчиках поиска.
        //
        // Стоя без пути получить собственный тайл — неудачная попытка по той
        // же причине: тайловый путь ближе уже не подведёт (поиск ответит
        // «уже на месте»), а броска нет — значит жертва вне сетки, стоит в
        // непроходимом тайле у самой стены. Отказом поиска такой случай не
        // считается, и до 2026-12-12 демон перепрокладывал к цели каждые
        // 0,4 с до конца мира, не оставив следа ни в счётчике, ни в отказах.
        // Идущего по пути это не касается: его цель ещё меняется. Повтор после
        // отказа поиска посчитан выше, в самой перепрокладке, — здесь считают
        // только заявку, поданную без отказа
        let stood_still = !has_path && !failed;
        match request_wander_path(
            &mut commands,
            &walkable,
            entity,
            &mut movable,
            sim_position.get(),
            target_pos,
        ) {
            Some(goal) if stood_still && goal == world_to_tile(sim_position.get()) => {
                misses.0 = misses.0.saturating_add(1);
            }
            None => misses.0 = misses.0.saturating_add(1),
            Some(_) => {}
        }
    }
}

/// Выход из погони без убийства: снимается набор погони — и только он.
///
/// `Movable` здесь не трогается вовсе, и поэтому заявка/таск поиска обязаны
/// остаться в полёте: демон дойдёт по ним до последнего известного места
/// жертвы, там `to_idle` вернёт ему `NeedsWanderTarget`, и блуждание выберет
/// новую цель. Снятая здесь заявка оставила бы его в
/// `MovableState::Pathfinding` без заявки и без метки — то есть навсегда
/// (`pick_wander_targets` пускает в выбор цели только тег `NeedsWanderTarget`).
///
/// Сдача по недостижимости (`Unreachable`) приходит только стоя — в
/// `PathfindingError` либо в `Idle`, где эта метка уже стоит: блуждание
/// поднимет демона следующим тиком.
fn back_to_wander(commands: &mut Commands, entity: Entity) {
    commands
        .entity(entity)
        .remove::<ChaseComponents>()
        .insert(DemonWanderTag);
    debug!("demon {entity} Chase => Wander");
}

/// То, что нужно убийству: счётчик, атлас силуэтов, зерно и паспорт демона.
/// Пока убийство было событием, ими располагала система-обсервер.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct KillInputs<'w, 's> {
    telemetry: ResMut<'w, Telemetry>,
    silhouettes: Res<'w, crate::silhouette::Silhouettes>,
    seed: Res<'w, crate::rng::WorldSeed>,
    /// пауза пожирания разыгрывается из личного потока демона
    demon_rng: Query<
        'w,
        's,
        (
            &'static crate::rng::PawnId,
            &'static mut crate::rng::WanderIndex,
        ),
        With<Demon>,
    >,
}

/// Убийство: человек становится трупом, демон — в Devour. Зовётся напрямую из
/// тела `chase`, без события и обсервера: сам запуск обсервера стоил ≈11 мкс
/// из ≈30–40 мкс на убийство (обзор №106).
fn kill_human(
    kill: &mut KillInputs,
    commands: &mut Commands,
    movable: &mut Movable,
    demon: Entity,
    human: Entity,
    at: Vec2,
) {
    // из чего состоит человек и что таскает за собой движение — знают человек
    // и движение; отсюда видно только, что случилось. Место смерти — из
    // сим-позиции: у трупа её больше не будет, а `Transform` дальней пешки
    // заморожен с demote
    crate::human::to_corpse(commands, &kill.silhouettes, human, at);
    // душа — видимая сторона `killed`: искра над тем местом, где стоял человек
    crate::human::release_soul(commands, &kill.silhouettes, at);
    kill.telemetry.killed += 1;

    // демон → Devour; пауза — из личного потока демона, а не общего: порядок
    // убийств в тике задан порядком прохода `chase`.
    // **Убийство стоит демону одного номера решения** — единственный сдвиг
    // `WanderIndex` не из лестницы решений; `chase` зовёт эту функцию в том же
    // тике `FixedUpdate`, и сдвиг входит в контракт повтора
    // (пин — `a_kill_spends_the_demons_next_decision_number`)
    let mut pause = DEMON_DEVOUR_PAUSE.0;
    if let Ok((pawn_id, mut wander_index)) = kill.demon_rng.get_mut(demon) {
        movable.to_idle(demon, commands, false);
        pause = wander_index
            .next(kill.seed.0, crate::rng::RngDomain::Demon, pawn_id.0)
            .random_range(DEMON_DEVOUR_PAUSE.0..DEMON_DEVOUR_PAUSE.1);
    }
    // сверх набора погони — заявка и таск поиска: ответ, прилетевший в
    // Devour, прошёл бы через `accept_answer` → `Movable::to_moving` и
    // увёл бы демона с трупа посреди паузы. Снять их можно ровно потому,
    // что `to_idle` выше уже перевёл `Movable` в `Idle` и вернул
    // `NeedsWanderTarget`; в `back_to_wander`, где `Movable` не трогают,
    // то же снятие заморозило бы демона навсегда
    commands
        .entity(demon)
        .remove::<(ChaseComponents, PathfindingTask, PathfindingRequest)>()
        .insert((
            DemonDevourTag,
            DevourUntil(Timer::from_seconds(pause, TimerMode::Once)),
        ));
    debug!(
        target: TRANSITIONS,
        "demon {demon} Chase => Devour (killed {human}, total {})",
        kill.telemetry.killed
    );
}

/// Devour → Wander по истечении паузы.
pub fn devour(
    mut commands: Commands,
    time: Res<Time>,
    mut query: Query<
        (Entity, &mut DevourUntil, &mut Transform),
        (With<Demon>, With<DemonDevourTag>),
    >,
) {
    for (entity, mut devour_until, mut transform) in &mut query {
        devour_until.0.tick(time.delta());
        if !devour_until.0.is_finished() {
            continue;
        }
        transform.scale = Vec3::ONE;
        commands
            .entity(entity)
            .remove::<(DemonDevourTag, DevourUntil)>()
            .insert(DemonWanderTag);
        debug!(target: TRANSITIONS, "demon {entity} Devour => Wander");
    }
}

/// Пожирающий демон пульсирует: размер ходит по синусоиде ×1 → ×1.5 → ×1.
pub fn pulse_devouring(
    mut query: Query<(&DevourUntil, &mut Transform), (With<Demon>, With<DemonDevourTag>)>,
) {
    use std::f32::consts::TAU;

    for (devour_until, mut transform) in &mut query {
        let phase = devour_until.0.elapsed_secs() / DEVOUR_PULSE_PERIOD * TAU;
        let scale = 1.0 + (DEVOUR_PULSE_MAX_SCALE - 1.0) * 0.5 * (1.0 - phase.cos());
        transform.scale = Vec3::splat(scale);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::demon::decide::GIVE_UP_AFTER_RETRIES;
    use crate::navigation::ArcNavmesh;

    /// Мир погони: общий двор плюс то, что нужно именно демонам — сетка людей,
    /// за которыми гонятся, их стиль и счётчик тиков (метка недостижимости
    /// считает срок тиками).
    fn app() -> App {
        let mut app = crate::sim_yard::behavior_yard();
        // убийство — часть `chase`: счётчик, атлас и зерно нужны ему в любом тесте
        app.init_resource::<SpatialGrid<Human>>()
            .init_resource::<SpatialGrid<Demon>>()
            .init_resource::<DemonStyle>()
            .init_resource::<SimTick>()
            .init_resource::<Telemetry>()
            // душа берёт атлас силуэтов; без рендера ресурс пуст, и искра —
            // обычный квадрат
            .init_resource::<crate::silhouette::Silhouettes>()
            .insert_resource(crate::rng::WorldSeed(42))
            .add_systems(Update, chase);
        app
    }

    /// Демон в погоне с поиском в полёте: заявка подана к `pending_goal`,
    /// пути ещё нет. `last_direction` задаёт, шагал ли он хоть раз.
    fn spawn_chaser(app: &mut App, target: Entity, pending_goal: IVec2, walked: bool) -> Entity {
        spawn_chaser_at(app, Vec2::new(10.0, 10.0), target, pending_goal, walked)
    }

    fn spawn_chaser_at(
        app: &mut App,
        position: Vec2,
        target: Entity,
        pending_goal: IVec2,
        walked: bool,
    ) -> Entity {
        let mut movable = Movable::new(1.0);
        movable.state = MovableState::Pathfinding(pending_goal);
        if walked {
            movable.last_direction = Vec2::X;
        }
        app.world_mut()
            .spawn((
                Demon,
                DemonChaseTag,
                ChaseTarget(target),
                ChaseRepath::default(),
                ChaseMisses::default(),
                movable,
                SimPosition::new(position),
                PreviousSimPosition::new(position),
                PathfindingRequest {
                    start_tile: world_to_tile(position),
                    end_tile: pending_goal,
                },
            ))
            .id()
    }

    /// Ответ поиска пришёл отказом — то же, что делает приёмник ответов
    /// (`Movable::to_pathfinding_error`): заявка израсходована, отказавшая
    /// цель запомнена в состоянии, выбирать новую можно сразу.
    fn fail_search(app: &mut App, demon: Entity, goal: IVec2) {
        app.world_mut()
            .get_mut::<Movable>(demon)
            .expect("Movable")
            .state = MovableState::PathfindingError(goal);
        app.world_mut()
            .entity_mut(demon)
            .remove::<PathfindingRequest>()
            .insert(crate::movement::NeedsWanderTarget);
    }

    /// Заткнуть тайл и всех восьмерых соседей — ровно ту окрестность, в
    /// которой ищет `Walkable::sift_target`.
    fn block_3x3(app: &mut App, tile: IVec2) {
        let mut navmesh = app.world().resource::<ArcNavmesh>().write();
        for dx in -1..=1 {
            for dy in -1..=1 {
                navmesh.set_passable(tile.x + dx, tile.y + dy, false);
            }
        }
    }

    /// Метка на жертве, стоящей в `at`: в силе до тика `until`, пока она не
    /// уйдёт от места.
    fn ban_victim(app: &mut App, victim: Entity, at: Vec2, until: u64) {
        app.world_mut()
            .entity_mut(victim)
            .insert(ChaseBan { until, at });
    }

    /// Такт с дельтой больше периода `ChaseRepath` — перепрокладке пора.
    fn run_repath_tick(app: &mut App) {
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(1.0));
        app.update();
    }

    #[test]
    fn a_chaser_without_a_first_path_keeps_its_search_in_flight() {
        let app = &mut app();
        let human = app
            .world_mut()
            .spawn((Human, SimPosition::new(Vec2::new(30.0, 10.0))))
            .id();
        let pending_goal = IVec2::new(5, 5);
        let demon = spawn_chaser(app, human, pending_goal, false);

        run_repath_tick(app);

        // заявка в полёте не тронута: без неё демону нечем идти — ни пути,
        // ни доката, — и отмена замораживала бы его до конца погони
        let request = app
            .world()
            .get::<PathfindingRequest>(demon)
            .expect("заявка обязана пережить такт перепрокладки");
        assert_eq!(request.end_tile, pending_goal);
        assert_eq!(
            app.world().get::<Movable>(demon).expect("Movable").state,
            MovableState::Pathfinding(pending_goal)
        );
    }

    /// Бросок сводит концы интерполяции на точку приземления: он —
    /// единственный писатель тика, и несведённый конец оставил бы демона
    /// дрожать вокруг жертвы весь девор-покой.
    #[test]
    fn a_lunge_collapses_the_previous_position_onto_the_landing_point() {
        let app = &mut app();
        let human = app
            .world_mut()
            .spawn((Human, SimPosition::new(Vec2::new(14.0, 10.0))))
            .id();
        let demon = spawn_chaser_at(app, Vec2::new(10.0, 10.0), human, IVec2::new(5, 5), true);

        run_repath_tick(app);

        assert!(
            app.world().get::<DemonLungeTag>(demon).is_some(),
            "жертва в радиусе броска и в прямой видимости — демон обязан прыгнуть"
        );
        let landed = app
            .world()
            .get::<SimPosition>(demon)
            .expect("SimPosition")
            .get();
        assert_eq!(
            app.world()
                .get::<PreviousSimPosition>(demon)
                .expect("PreviousSimPosition")
                .get(),
            landed,
            "концы интерполяции обязаны стоять на точке приземления"
        );
    }

    /// Бросок — писатель `SimPosition` мимо шага движения: пока сетку демонов
    /// пересобирало каждый тик, он сходился с миром сам; с фазы 6 плана ×10
    /// сетка инкрементальна, и бросок обязан сам отчитаться о переезде — иначе
    /// демон, перепрыгнувший границу 60-метровой ячейки, в старой ячейке и
    /// ищется. Демон стоит у самой линии ячейки x = 60, жертва в радиусе
    /// броска за ней: любой бросок через границу.
    #[test]
    fn a_lunge_that_crosses_a_cell_boundary_reports_the_move_to_the_demon_grid() {
        let app = &mut app();
        let human = app
            .world_mut()
            .spawn((Human, SimPosition::new(Vec2::new(63.9, 10.0))))
            .id();
        let demon = spawn_chaser_at(app, Vec2::new(59.9, 10.0), human, IVec2::new(5, 5), true);
        app.world_mut()
            .resource_mut::<SpatialGrid<Demon>>()
            .insert(demon, Vec2::new(59.9, 10.0));

        run_repath_tick(app);

        assert!(
            app.world().get::<DemonLungeTag>(demon).is_some(),
            "жертва в радиусе броска и в прямой видимости — демон обязан прыгнуть"
        );
        let landed = app
            .world()
            .get::<SimPosition>(demon)
            .expect("SimPosition")
            .get();
        assert!(
            landed.x > 60.0,
            "бросок обязан увести демона за границу ячейки, приземлился в {landed}"
        );
        let mut seen = Vec::new();
        app.world()
            .resource::<SpatialGrid<Demon>>()
            .for_each_in_cells_around(landed, 0.0, |entity| seen.push(entity));
        assert!(
            seen.contains(&demon),
            "бросок переехал через границу ячейки, а сетка об этом не знает"
        );
        let mut old_cell = Vec::new();
        app.world()
            .resource::<SpatialGrid<Demon>>()
            .for_each_in_cells_around(Vec2::new(59.9, 10.0), 0.0, |entity| old_cell.push(entity));
        assert!(
            !old_cell.contains(&demon),
            "демон остался и в старой ячейке"
        );
    }

    #[test]
    fn a_chaser_that_has_walked_repaths_to_the_target() {
        let app = &mut app();
        let target_position = Vec2::new(30.0, 10.0);
        let human = app
            .world_mut()
            .spawn((Human, SimPosition::new(target_position)))
            .id();
        let demon = spawn_chaser(app, human, IVec2::new(5, 5), true);

        run_repath_tick(app);

        // у шагавшего демона есть докат — устаревшую заявку штатно вытесняет
        // перепрокладка к текущему тайлу цели
        let target_tile = world_to_tile(target_position);
        let request = app
            .world()
            .get::<PathfindingRequest>(demon)
            .expect("перепрокладка обязана подать новую заявку");
        assert_eq!(request.end_tile, target_tile);
        assert_eq!(
            app.world().get::<Movable>(demon).expect("Movable").state,
            MovableState::Pathfinding(target_tile)
        );
    }

    /// Цель непроходима и рядом ничего нет: перепрокладка молча пропускает
    /// демона, а старая заявка доживает такт — отменять её нечем, новой нет.
    ///
    /// Это та самая ветка, которая после перевода хвоста на
    /// `request_wander_path` выражается его `?`, а не собственным `else`.
    #[test]
    fn a_chaser_whose_target_has_no_passable_tile_keeps_its_request() {
        let app = &mut app();
        let target_position = Vec2::new(30.0, 10.0);
        let human = app
            .world_mut()
            .spawn((Human, SimPosition::new(target_position)))
            .id();
        let pending_goal = IVec2::new(5, 5);
        let demon = spawn_chaser(app, human, pending_goal, true);
        block_3x3(app, world_to_tile(target_position));

        run_repath_tick(app);

        let request = app
            .world()
            .get::<PathfindingRequest>(demon)
            .expect("старая заявка обязана пережить неудачный просев");
        assert_eq!(request.end_tile, pending_goal);
        assert_eq!(
            app.world().get::<Movable>(demon).expect("Movable").state,
            MovableState::Pathfinding(pending_goal)
        );
    }

    /// Петля «отказ поиска → заявка в тот же тик» кончается сдачей. Первый
    /// поиск и оба повтора по таймеру отказали — демон возвращается в
    /// блуждание, а жертву помечает: захват — чистая дистанция, и без метки он
    /// взял бы её снова на следующем тике.
    #[test]
    fn a_demon_whose_search_keeps_failing_gives_up_and_bans_the_victim() {
        let app = &mut app();
        app.insert_resource(SimTick(1000));
        let human = app
            .world_mut()
            .spawn((Human, SimPosition::new(Vec2::new(30.0, 10.0))))
            .id();
        let demon = spawn_chaser(app, human, IVec2::new(5, 5), true);
        let goal = world_to_tile(Vec2::new(30.0, 10.0));

        for attempt in 0..=GIVE_UP_AFTER_RETRIES {
            run_repath_tick(app);
            assert!(
                app.world().get::<PathfindingRequest>(demon).is_some(),
                "попытка {attempt}: заявка обязана уйти"
            );
            assert!(
                app.world().get::<DemonChaseTag>(demon).is_some(),
                "попытка {attempt}: сдаваться рано"
            );
            fail_search(app, demon, goal);
        }
        assert!(
            app.world().get::<ChaseBan>(human).is_none(),
            "метка ставится только со сдачей"
        );

        run_repath_tick(app);

        assert!(app.world().get::<DemonWanderTag>(demon).is_some());
        assert!(app.world().get::<DemonChaseTag>(demon).is_none());
        let ban = app.world().get::<ChaseBan>(human).expect("жертва помечена");
        assert_eq!(ban.until, 1000 + CHASE_BAN_TICKS);
        assert_eq!(ban.at, Vec2::new(30.0, 10.0), "метка помнит место жертвы");
    }

    /// Между повторами после отказа — тот же таймер, что у всякой
    /// перепрокладки: в промежуточных тиках демон стоит и не переспрашивает.
    #[test]
    fn a_failed_search_is_retried_only_on_the_repath_tick() {
        let app = &mut app();
        app.insert_resource(SimTick(0));
        let human = app
            .world_mut()
            .spawn((Human, SimPosition::new(Vec2::new(30.0, 10.0))))
            .id();
        let demon = spawn_chaser(app, human, IVec2::new(5, 5), true);
        fail_search(app, demon, world_to_tile(Vec2::new(30.0, 10.0)));

        tick_by(app, Duration::from_micros(100));

        assert!(
            app.world().get::<PathfindingRequest>(demon).is_none(),
            "такт не настал — заявки быть не должно"
        );
        assert_eq!(
            app.world().get::<ChaseMisses>(demon).map(|misses| misses.0),
            Some(0)
        );

        run_repath_tick(app);

        assert!(app.world().get::<PathfindingRequest>(demon).is_some());
        assert_eq!(
            app.world().get::<ChaseMisses>(demon).map(|misses| misses.0),
            Some(1)
        );
    }

    /// Ответ поиска «уже на месте» — путь из одной точки: приёмник ответов
    /// снимает путь и ставит пешку в простой (`accept_answer`), счёт промахов
    /// оставляя при ней.
    fn answer_already_there(app: &mut App, demon: Entity) {
        {
            let mut movable = app.world_mut().get_mut::<Movable>(demon).expect("Movable");
            movable.state = MovableState::Idle;
            movable.path.clear();
        }
        app.world_mut()
            .entity_mut(demon)
            .remove::<PathfindingRequest>()
            .insert(crate::movement::NeedsWanderTarget);
    }

    /// Мир «демон у стены, жертва за ней»: демон в `(5, 5)`, жертва — в
    /// непроходимом `(6, 5)`, и единственный проходимый сосед её тайла — тот,
    /// на котором стоит демон. Возвращает позицию жертвы.
    fn wall_off_the_victim(app: &mut App) -> Vec2 {
        block_3x3(app, IVec2::new(6, 5));
        app.world()
            .resource::<ArcNavmesh>()
            .write()
            .set_passable(5, 5, true);
        crate::grid::tile_center(IVec2::new(6, 5))
    }

    /// Жертва вне сетки — в непроходимом тайле у самой стены: тайловый путь
    /// отвечает «уже на месте», а броска нет (нет прямой видимости). До
    /// 2026-12-12 такой ответ не считался промахом, и демон перепрокладывал
    /// каждые 0,4 с до конца мира. Теперь стоячий повтор — промах наравне с
    /// отказом поиска: два повтора, и демон сдаётся с меткой на жертве.
    #[test]
    fn a_demon_standing_at_an_off_grid_victim_gives_up_and_bans_it() {
        let app = &mut app();
        app.insert_resource(SimTick(1000));
        let victim_at = wall_off_the_victim(app);
        let human = app
            .world_mut()
            .spawn((Human, SimPosition::new(victim_at)))
            .id();
        let demon = spawn_chaser(app, human, IVec2::new(5, 5), true);
        answer_already_there(app, demon);

        for attempt in 1..=GIVE_UP_AFTER_RETRIES {
            run_repath_tick(app);
            assert_eq!(
                app.world().get::<ChaseMisses>(demon).map(|misses| misses.0),
                Some(attempt),
                "стоячий повтор №{attempt} — промах"
            );
            assert!(
                app.world().get::<DemonChaseTag>(demon).is_some(),
                "сдаваться рано"
            );
            answer_already_there(app, demon);
        }

        run_repath_tick(app);

        assert!(app.world().get::<DemonWanderTag>(demon).is_some());
        assert!(app.world().get::<DemonChaseTag>(demon).is_none());
        let ban = app.world().get::<ChaseBan>(human).expect("жертва помечена");
        assert_eq!(ban.until, 1000 + CHASE_BAN_TICKS);
        assert_eq!(ban.at, victim_at, "метка помнит место жертвы");
    }

    /// Тот же счёт сдаёт и идущего по устаревшему пути: до 2026-12-17 его
    /// защищало `!has_path`, и на Париже демон шёл по старому пути секунды,
    /// повторяя отказ каждые 0,4 с (звено №111). Путь при этом
    /// остаётся, а цель выбирает блуждание — по метке нуждающегося.
    #[test]
    fn a_demon_walking_a_stale_path_gives_up_and_bans_its_victim() {
        let app = &mut app();
        app.insert_resource(SimTick(1000));
        let victim_at = Vec2::new(30.0, 10.0);
        let human = app
            .world_mut()
            .spawn((Human, SimPosition::new(victim_at)))
            .id();
        let demon = spawn_chaser(app, human, IVec2::new(15, 5), true);
        {
            let mut entity = app.world_mut().entity_mut(demon);
            entity.remove::<PathfindingRequest>();
            entity.get_mut::<ChaseMisses>().expect("ChaseMisses").0 = GIVE_UP_AFTER_RETRIES;
            // что делает `to_pathfinding_error`: состояние и метка нуждающегося
            entity.insert(crate::movement::NeedsWanderTarget);
            let mut movable = entity.get_mut::<Movable>().expect("Movable");
            movable.state = MovableState::PathfindingError(IVec2::new(15, 5));
            movable.path = [Vec2::new(12.0, 10.0)].into_iter().collect();
        }

        run_repath_tick(app);

        assert!(app.world().get::<DemonWanderTag>(demon).is_some());
        assert!(app.world().get::<DemonChaseTag>(demon).is_none());
        let ban = app.world().get::<ChaseBan>(human).expect("жертва помечена");
        assert_eq!(ban.until, 1000 + CHASE_BAN_TICKS);
        // выход погони `Movable` не трогает: старый путь на месте, а выбор цели
        // пускает демона метка нуждающегося — иначе он навсегда остался бы с
        // путём, который некому сменить
        let movable = app.world().get::<Movable>(demon).expect("Movable");
        assert!(matches!(movable.state, MovableState::PathfindingError(_)));
        assert!(!movable.path.is_empty());
        assert!(
            app.world()
                .get::<crate::movement::NeedsWanderTarget>(demon)
                .is_some()
        );
    }

    /// Идущего по пути цель под ногами промахом не считается: его путь ещё
    /// ведёт, а цель — меняется.
    #[test]
    fn a_walking_chaser_is_not_counted_for_a_goal_underfoot() {
        let app = &mut app();
        app.insert_resource(SimTick(0));
        let victim_at = wall_off_the_victim(app);
        let human = app
            .world_mut()
            .spawn((Human, SimPosition::new(victim_at)))
            .id();
        let demon = spawn_chaser(app, human, IVec2::new(5, 5), true);
        {
            let mut movable = app.world_mut().get_mut::<Movable>(demon).expect("Movable");
            movable.state = MovableState::Moving(IVec2::new(5, 5));
            movable.path = [Vec2::new(10.5, 10.0)].into_iter().collect();
        }

        run_repath_tick(app);

        assert!(
            app.world().get::<PathfindingRequest>(demon).is_some(),
            "перепрокладка ушла"
        );
        assert_eq!(
            app.world().get::<ChaseMisses>(demon).map(|misses| misses.0),
            Some(0)
        );
    }

    /// Удачный путь обнуляет счёт отказов. Иначе счёт пережил бы удавшуюся
    /// попытку и сработал на первом же пустом пути — например, после
    /// отменённого броска, где демон и так стоит вплотную к добыче.
    #[test]
    fn a_walked_path_clears_the_miss_count() {
        let app = &mut app();
        app.insert_resource(SimTick(0));
        let human = app
            .world_mut()
            .spawn((Human, SimPosition::new(Vec2::new(30.0, 10.0))))
            .id();
        let demon = spawn_chaser(app, human, IVec2::new(5, 5), true);
        app.world_mut()
            .get_mut::<ChaseMisses>(demon)
            .expect("ChaseMisses")
            .0 = GIVE_UP_AFTER_RETRIES;
        {
            let mut movable = app.world_mut().get_mut::<Movable>(demon).expect("Movable");
            movable.state = MovableState::Moving(IVec2::new(5, 5));
            movable.path = [Vec2::new(11.0, 10.0)].into_iter().collect();
        }

        // тик ходьбы по пути
        tick_by(app, Duration::from_micros(100));
        assert_eq!(
            app.world().get::<ChaseMisses>(demon).map(|misses| misses.0),
            Some(0)
        );

        // бросок отменён: путь пуст, поиска в полёте нет
        app.world_mut()
            .entity_mut(demon)
            .remove::<PathfindingRequest>();
        {
            let mut movable = app.world_mut().get_mut::<Movable>(demon).expect("Movable");
            movable.state = MovableState::Idle;
            movable.path.clear();
        }

        tick_by(app, Duration::from_micros(100));

        assert!(
            app.world().get::<DemonChaseTag>(demon).is_some(),
            "потерянный путь — не сдача"
        );
        assert!(
            app.world().get::<PathfindingRequest>(demon).is_some(),
            "заявка уходит, не дожидаясь такта"
        );
    }

    fn spawn_human(app: &mut App, position: Vec2) -> Entity {
        let human = app
            .world_mut()
            .spawn((Human, SimPosition::new(position)))
            .id();
        app.world_mut()
            .resource_mut::<SpatialGrid<Human>>()
            .insert(human, position);
        human
    }

    /// Двор захвата: к погоне добавлен сам захват — та же `acquire_pass`,
    /// которой работают и детерминированный проход, и живые четверти, — и
    /// снятие меток перед ним, отдельным ребром, как в расписании плагина:
    /// ребро даёт точку синхронизации, снятая метка видна захвату того же тика.
    fn acquire_app() -> App {
        let mut app = app();
        app.add_systems(Update, (acquire_slice::<0>, chase).chain());
        app.add_systems(Update, lift_chase_bans.before(acquire_slice::<0>));
        app
    }

    /// Блуждающий отрезок на ходу: цель прогулки — тайл далеко на запад,
    /// путь не пройден, демон уже шагал (есть докат).
    fn spawn_walker(app: &mut App, position: Vec2) -> Entity {
        let mut movable = Movable::new(1.0);
        movable.state = MovableState::Moving(world_to_tile(Vec2::new(-200.0, 10.0)));
        movable.path = [position + Vec2::NEG_X].into_iter().collect();
        movable.last_direction = Vec2::NEG_X;
        app.world_mut()
            .spawn((
                Demon,
                DemonWanderTag,
                DemonSlice::<0>,
                movable,
                SimPosition::new(position),
                PreviousSimPosition::new(position),
            ))
            .id()
    }

    /// Короткий тик: микросекунды, чтобы свежий таймер перепрокладки (0.4 с)
    /// на нём не досчитал — различает «сразу» от «в следующий такт».
    fn tick_by(app: &mut App, delta: Duration) {
        app.world_mut().resource_mut::<Time>().advance_by(delta);
        app.update();
    }

    /// Демон берёт агро на ходу — и с того же тика идёт к жертве.
    ///
    /// Захват ставил свежий таймер перепрокладки, а идущему (`Moving` не даёт
    /// ни `repath_due`, ни `needs_path`) лестница до его истечения отвечает
    /// `Hold`: демон до `DEMON_CHASE_REPATH` — пять с лишним метров на
    /// полной скорости — дохаживал блуждающий отрезок прочь от только что
    /// найденной жертвы. У человека тот же дефект закрыт тем же приёмом
    /// (`human::behavior::panic` ставит `FleeRepath` готовым сработать).
    #[test]
    fn a_demon_taking_aggro_on_the_move_turns_toward_its_victim_at_once() {
        let app = &mut acquire_app();
        // 30 м от демона: внутри радиуса агро (45), вне дальности броска (6)
        let victim_at = Vec2::new(40.0, 10.0);
        let human = spawn_human(app, victim_at);
        let demon = spawn_walker(app, Vec2::new(10.0, 10.0));

        tick_by(app, Duration::from_micros(100));

        assert_eq!(
            app.world().get::<ChaseTarget>(demon).map(|target| target.0),
            Some(human),
            "захват не сработал — проверять нечего"
        );
        let request = app
            .world()
            .get::<PathfindingRequest>(demon)
            .expect("первый путь к жертве подаётся в тик захвата");
        assert_eq!(request.end_tile, world_to_tile(victim_at));
    }

    /// Помеченной жертвы не берут в погоню: блуждающий демон проходит мимо
    /// недостижимой — она ближе — к другой.
    #[test]
    fn a_banned_victim_is_left_alone_by_the_acquisition() {
        let app = &mut acquire_app();
        app.insert_resource(SimTick(0));
        let hidden_at = Vec2::new(20.0, 10.0);
        let hidden = spawn_human(app, hidden_at);
        ban_victim(app, hidden, hidden_at, CHASE_BAN_TICKS);
        let free = spawn_human(app, Vec2::new(40.0, 10.0));
        let demon = spawn_walker(app, Vec2::new(10.0, 10.0));

        tick_by(app, Duration::from_micros(100));

        assert_eq!(
            app.world().get::<ChaseTarget>(demon).map(|target| target.0),
            Some(free)
        );
    }

    /// Метка кончается сроком: вышел — жертва снова добыча.
    #[test]
    fn a_ban_expires_and_the_victim_is_hunted_again() {
        let app = &mut acquire_app();
        app.insert_resource(SimTick(CHASE_BAN_TICKS - 1));
        let hidden_at = Vec2::new(20.0, 10.0);
        let hidden = spawn_human(app, hidden_at);
        ban_victim(app, hidden, hidden_at, CHASE_BAN_TICKS);
        let demon = spawn_walker(app, Vec2::new(10.0, 10.0));

        tick_by(app, Duration::from_micros(100));
        assert!(
            app.world().get::<ChaseTarget>(demon).is_none(),
            "срок не вышел"
        );

        *app.world_mut().resource_mut::<SimTick>() = SimTick(CHASE_BAN_TICKS);
        tick_by(app, Duration::from_micros(100));

        assert!(app.world().get::<ChaseBan>(hidden).is_none());
        assert_eq!(
            app.world().get::<ChaseTarget>(demon).map(|target| target.0),
            Some(hidden)
        );
    }

    /// Метка — о месте жертвы. Пока она топчется в пределах радиуса, метка
    /// держится; ушла дальше — путь к ней мог появиться, и демон, прошедший
    /// мимо, не должен игнорировать её ещё пятнадцать секунд.
    #[test]
    fn a_ban_lifts_once_the_victim_moves_off_the_spot() {
        let app = &mut acquire_app();
        app.insert_resource(SimTick(0));
        let hidden_at = Vec2::new(20.0, 10.0);
        let hidden = spawn_human(app, hidden_at);
        ban_victim(app, hidden, hidden_at, CHASE_BAN_TICKS);
        let demon = spawn_walker(app, Vec2::new(10.0, 10.0));
        let shift = |app: &mut App, by: f32| {
            *app.world_mut()
                .get_mut::<SimPosition>(hidden)
                .expect("SimPosition") = SimPosition::new(hidden_at + Vec2::X * by);
        };

        // ёрзает на месте — метка в силе
        shift(app, CHASE_BAN_RADIUS - 1.0);
        tick_by(app, Duration::from_micros(100));
        assert!(app.world().get::<ChaseTarget>(demon).is_none());

        // вышла из двора
        shift(app, CHASE_BAN_RADIUS + 1.0);
        tick_by(app, Duration::from_micros(100));

        assert!(app.world().get::<ChaseBan>(hidden).is_none());
        assert_eq!(
            app.world().get::<ChaseTarget>(demon).map(|target| target.0),
            Some(hidden)
        );
    }

    /// Тот же дефект с другого входа: демон захвачен, пока его первый
    /// блуждающий поиск ещё в полёте. Ждать ответа он обязан — это охрана
    /// вечно отменяемых поисков (`a0ff47af`), — но прилетевший блуждающий
    /// путь не должен нести его прочь ещё целый период: разворот к жертве —
    /// на тике, когда ответ пришёл.
    #[test]
    fn a_demon_that_waited_for_its_search_turns_the_tick_that_search_lands() {
        use bevy::ecs::system::RunSystemOnce;

        let app = &mut acquire_app();
        let victim_at = Vec2::new(40.0, 10.0);
        spawn_human(app, victim_at);
        let position = Vec2::new(10.0, 10.0);
        let wander_goal = world_to_tile(Vec2::new(-200.0, 10.0));
        let mut movable = Movable::new(1.0);
        movable.state = MovableState::Pathfinding(wander_goal);
        let demon = app
            .world_mut()
            .spawn((
                Demon,
                DemonWanderTag,
                DemonSlice::<0>,
                movable,
                SimPosition::new(position),
                PreviousSimPosition::new(position),
                PathfindingRequest {
                    start_tile: world_to_tile(position),
                    end_tile: wander_goal,
                },
            ))
            .id();

        tick_by(app, Duration::from_micros(100));

        let request = app
            .world()
            .get::<PathfindingRequest>(demon)
            .expect("поиск в полёте захват не отменяет");
        assert_eq!(request.end_tile, wander_goal);

        // ответ блуждающего поиска приходит — как его принимает `accept_answer`
        app.world_mut()
            .run_system_once(
                move |mut commands: Commands, mut movables: Query<&mut Movable>| {
                    movables.get_mut(demon).expect("Movable").to_moving(
                        wander_goal,
                        [position + Vec2::NEG_X].into_iter().collect(),
                        demon,
                        &mut commands,
                    );
                },
            )
            .expect("ответ применяется");

        tick_by(app, Duration::from_micros(100));

        let request = app
            .world()
            .get::<PathfindingRequest>(demon)
            .expect("блуждающий путь не должен нести демона прочь целый период");
        assert_eq!(request.end_tile, world_to_tile(victim_at));
    }

    /// Место, освобождённое отставшим демоном, видит тот, кто делил с ним
    /// жертву, — и перестаёт вести себя как половина «клещей».
    ///
    /// Единственное наблюдаемое следствие освобождения заявки внутри тика:
    /// раскрываются «клещи» — демон в них ищет замену вдвое шире (×1.5 против
    /// ×0.7 дистанции) и берёт только никем не занятого. Ушедший напарник
    /// снимает это правило, и свободная жертва посередине между двумя
    /// радиусами перестаёт быть кандидатом.
    #[test]
    fn a_partner_giving_up_takes_the_shared_target_rule_with_him() {
        let app = &mut app();
        // 100 м от отставшего — дальше гистерезиса (45 × 1.5 = 67.5): он сдаётся
        let shared = spawn_human(app, Vec2::new(100.0, 10.0));
        // 45 м от остающегося: дальше ×0.7 его дистанции (28 м), но ближе ×1.5 (60 м)
        let free = spawn_human(app, Vec2::new(60.0, 55.0));
        // порядок спавна — порядок обхода: сдающийся обязан пройти первым
        spawn_chaser_at(app, Vec2::ZERO, shared, IVec2::new(5, 5), true);
        let stays = spawn_chaser_at(app, Vec2::new(60.0, 10.0), shared, IVec2::new(5, 5), true);

        run_repath_tick(app);

        assert_eq!(
            app.world()
                .get::<ChaseTarget>(stays)
                .expect("ChaseTarget")
                .0,
            shared,
            "жертва больше не делится — свободная в {free} слишком далеко для смены цели"
        );
    }

    /// Недостижимую жертву не предлагают и в замену: она ближе ×0.7 текущей
    /// цели, но с меткой — и демон перепрокладывает путь к прежней.
    #[test]
    fn a_banned_victim_is_not_offered_as_a_switch() {
        let app = &mut app();
        app.insert_resource(SimTick(0));
        let current = spawn_human(app, Vec2::new(40.0, 10.0));
        let hidden_at = Vec2::new(20.0, 10.0);
        let hidden = spawn_human(app, hidden_at);
        ban_victim(app, hidden, hidden_at, CHASE_BAN_TICKS);
        let demon = spawn_chaser_at(app, Vec2::ZERO, current, IVec2::new(5, 5), true);

        run_repath_tick(app);

        assert_eq!(
            app.world().get::<ChaseTarget>(demon).map(|target| target.0),
            Some(current)
        );
    }

    /// Выход из погони без убийства снимает набор погони — и **только** его.
    ///
    /// Заявка поиска остаётся в полёте намеренно: `back_to_wander` не трогает
    /// `Movable`, и снятая здесь заявка оставила бы демона в
    /// `MovableState::Pathfinding` без заявки и без `NeedsWanderTarget` —
    /// `pick_wander_targets` такого не поднимет никогда.
    #[test]
    fn a_demon_giving_up_the_chase_keeps_its_search_in_flight() {
        let app = &mut app();
        // 100 м — дальше гистерезиса (45 × 1.5 = 67.5): демон сдаётся
        let human = spawn_human(app, Vec2::new(100.0, 10.0));
        let pending_goal = IVec2::new(5, 5);
        let demon = spawn_chaser_at(app, Vec2::ZERO, human, pending_goal, true);
        // бросок в наборе погони есть, а `GaveUp` его не отменяет
        // (`ChaseAction::cancels_lunge`) — унести его обязан выход из погони
        app.world_mut().entity_mut(demon).insert(DemonLungeTag);

        run_repath_tick(app);

        assert!(app.world().get::<DemonWanderTag>(demon).is_some());
        for absent in [
            app.world().get::<DemonChaseTag>(demon).is_some(),
            app.world().get::<ChaseTarget>(demon).is_some(),
            app.world().get::<ChaseRepath>(demon).is_some(),
            app.world().get::<ChaseMisses>(demon).is_some(),
            app.world().get::<DemonLungeTag>(demon).is_some(),
        ] {
            assert!(!absent, "набор погони обязан сняться целиком");
        }
        let request = app
            .world()
            .get::<PathfindingRequest>(demon)
            .expect("заявка обязана пережить выход из погони");
        assert_eq!(request.end_tile, pending_goal);
        assert_eq!(
            app.world().get::<Movable>(demon).expect("Movable").state,
            MovableState::Pathfinding(pending_goal)
        );
    }

    /// Убийство тратит **один** номер решения демона и берёт паузу из его
    /// личного потока — тот же номер, который иначе достался бы следующему
    /// выбору цели. Поток пешки сдвигается здесь вне лестницы решений, и это
    /// часть контракта повтора: сдвиг обязан случаться на тех же тиках.
    #[test]
    fn a_kill_spends_the_demons_next_decision_number() {
        let app = &mut app();
        // ближе KILL_DISTANCE (1 м) — лестница отвечает Kill до всех прочих ступеней
        let human = spawn_human(app, Vec2::new(10.5, 10.0));
        let demon = spawn_chaser(app, human, IVec2::new(5, 5), true);
        app.world_mut()
            .entity_mut(demon)
            .insert((crate::rng::PawnId(7), crate::rng::WanderIndex::ready()));

        app.update();

        let expected = crate::rng::decision_stream(
            42,
            crate::rng::RngDomain::Demon,
            7,
            crate::rng::WanderIndex::ready().0,
        )
        .random_range(DEMON_DEVOUR_PAUSE.0..DEMON_DEVOUR_PAUSE.1);
        let devour = app.world().get::<DevourUntil>(demon).expect("DevourUntil");
        assert_eq!(
            devour.0.duration(),
            Duration::from_secs_f32(expected),
            "пауза пожирания взята не из личного потока демона"
        );
        assert_eq!(
            app.world()
                .get::<crate::rng::WanderIndex>(demon)
                .expect("WanderIndex")
                .0,
            crate::rng::WanderIndex::ready().0 + 1,
            "убийство обязано стоить ровно один номер решения"
        );
    }

    /// Убийство — `kill_human` из тела `chase` — снимает сверх набора погони
    /// заявку и таск поиска: ответ, прилетевший в Devour, увёл бы демона с
    /// трупа. Законно это лишь вместе с `to_idle` — поэтому тест проверяет обе
    /// половины сразу.
    #[test]
    fn a_demon_starting_to_devour_drops_its_search_and_parks_its_movable() {
        let app = &mut app();
        // ближе KILL_DISTANCE (1 м) — лестница отвечает Kill до всех прочих ступеней
        let human = spawn_human(app, Vec2::new(10.5, 10.0));
        let pending_goal = IVec2::new(5, 5);
        let demon = spawn_chaser(app, human, pending_goal, true);
        app.world_mut()
            .entity_mut(demon)
            .insert((
                DemonLungeTag,
                crate::rng::PawnId(0),
                crate::rng::WanderIndex::ready(),
            ))
            // как у настоящего преследователя: метку снял `to_pathfinding`
            .remove::<crate::movement::NeedsWanderTarget>();

        app.update();

        assert!(app.world().get::<DemonDevourTag>(demon).is_some());
        assert!(app.world().get::<DemonChaseTag>(demon).is_none());
        assert!(
            app.world().get::<PathfindingRequest>(demon).is_none(),
            "ответ поиска увёл бы демона с трупа посреди пожирания"
        );
        assert!(app.world().get::<PathfindingTask>(demon).is_none());
        // то, что делает снятие заявки безопасным
        assert_eq!(
            app.world().get::<Movable>(demon).expect("Movable").state,
            MovableState::Idle
        );
        assert!(
            app.world()
                .get::<crate::movement::NeedsWanderTarget>(demon)
                .is_some(),
            "без метки демон не поднимется в блуждание после паузы"
        );
    }

    /// Два демона дотянулись до одного человека в один тик: труп один, душа
    /// одна, номер решения потратил только убийца. Второго отсекает
    /// `killed_this_tick` в `chase` — второй страховки больше нет.
    #[test]
    fn two_chasers_reaching_one_human_kill_once() {
        let app = &mut app();
        let human = spawn_human(app, Vec2::new(10.5, 10.0));
        let first = spawn_chaser(app, human, IVec2::new(5, 5), true);
        let second = spawn_chaser(app, human, IVec2::new(5, 5), true);
        for (demon, pawn) in [(first, 1), (second, 2)] {
            app.world_mut()
                .entity_mut(demon)
                .insert((crate::rng::PawnId(pawn), crate::rng::WanderIndex::ready()));
        }

        app.update();

        assert_eq!(app.world().resource::<Telemetry>().killed, 1);
        assert!(app.world().get::<Human>(human).is_none());
        let souls = app
            .world_mut()
            .query_filtered::<Entity, With<crate::human::SoulMote>>()
            .iter(app.world())
            .count();
        let devouring = app
            .world_mut()
            .query_filtered::<Entity, With<DemonDevourTag>>()
            .iter(app.world())
            .count();
        let wandering = app
            .world_mut()
            .query_filtered::<Entity, With<DemonWanderTag>>()
            .iter(app.world())
            .count();
        assert_eq!((souls, devouring, wandering), (1, 1, 1));
        let mut spent = [first, second].map(|demon| {
            app.world()
                .get::<crate::rng::WanderIndex>(demon)
                .expect("WanderIndex")
                .0
        });
        spent.sort_unstable();
        let ready = crate::rng::WanderIndex::ready().0;
        assert_eq!(spent, [ready, ready + 1]);
    }
}
