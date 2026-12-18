//! Камерный LOD людей — ярусы, срезы и дальнее поведение (Фаза 2 плана ×10,
//! `docs/population-x10-plan.md`).
//!
//! Вне экрана пешка живёт дёшево: блуждает и бежит по прямой без заявки на
//! поиск, решает раз в [`FAR_SLICE_TICKS`] тиков. У камеры — полный AI.
//! Дальние — [`FarTag`], срез фиксирован [`PawnId`](crate::rng::PawnId)
//! (маркер [`FarSlice<S>`]: срезная система обходит только свою восьмую
//! дальних, «нулевой пропуск» — никакого перебора всего населения).
//!
//! Правило границы — одно на весь проект, [`waits_for_camera`]: пешка Near,
//! пока диспетчер считает её видимой (зум внутрь города и кадр с запасом
//! `VIEW_MARGIN`). На городском зуме (≥ [`CITY_ZOOM`](crate::settings::CITY_ZOOM))
//! Near пуст весь мир — дальние обязаны стать дешёвыми в тот же кадр, без
//! выдержки.
//!
//! **Только живой режим** (`SimPipeline::Live`): под тумблером детерминизма
//! `FarTag` не существует вовсе — реплей идёт полным AI без камеры, и пин на
//! это стоит в `tests` этого модуля.

use bevy::prelude::*;
use rand::RngExt;

use crate::camera::Viewport;
use crate::demon::Demon;
use crate::diagnostics::{SIM_FAR_MS, SimMeasure};
use crate::human::behavior::{FleeingPawn, accept_wander_target, escape_at_border, flee_pass};
use crate::human::components::{
    FleeRepath, Human, HumanFirstWanderTag, HumanFleeTag, HumanStyle, HumanWanderTag, Pace,
    PanicRecoil, WanderHeading, WanderPause,
};
use crate::human::systems::in_recoil_cone;
use crate::map::z::unit_z;
use crate::movement::{
    DeferredRelocations, Movable, MovableState, MovableStateMovingTag, NeedsWanderTarget, PawnEdit,
    PawnGrids, PreviousSimPosition, SimPosition, StepTuning, UrgentPath, VIEW_MARGIN,
    point_in_cone, shows_whole_city, step_along_path, waits_for_camera,
};
use crate::navigation::Backend;
use crate::rng::{PawnId, RngDomain, Species, WanderIndex, WorldSeed};
use crate::settings::{HUMAN_WANDER_RANGE, WANDER_CONE};
use crate::telemetry::Telemetry;

#[cfg(test)]
mod tests;

/// Дальняя пешка: дешёвое поведение срезами, спрайт скрыт, из поштучных
/// проходов (интерполяция, выбор целей, бегство, шаг) выпадает — всё это делает
/// [`far_slice`] на её срезе; начало паники ей приносит общий клеточный проход
/// `behavior::panic` вместе с ближними.
///
/// Архетипный маркер, а не значение: каждый поштучный проход отсекает его
/// фильтром `Without<FarTag>`, и под тумблером детерминизма (где дальних не
/// бывает) фильтр никого не режет. Зарегистрирован для BRP — `count FarTag`
/// и есть доля дальних в живом замере.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
pub struct FarTag;

/// Срез дальней пешки: `PawnId % FAR_SLICE_TICKS`, ставится на demote, снимается
/// на promote. Маркеров восемь, взаимоисключающих по построению (срез пишет
/// один сайт — вставка маркера из [`crate::slices`]), и срезная система
/// фильтруется своим: на тике `t` работает система `t % K` и обходит только
/// свою восьмую дальних.
///
/// const-generic, а не значение в одном компоненте, потому что фильтр «равен
/// текущему тику» не архетипен — значение пришлось бы перебирать всем дальним
/// на каждом тике.
#[derive(Component, Default)]
pub struct FarSlice<const S: u8>;

/// Выдержка demote: сколько ещё запусков [`assign_lod_tiers`] пешка обязана
/// простоять за кадром, прежде чем уйти в дальние. Гасит шторм переносов
/// архетипов у кромки кадра при пане: пешка, входящая и выходящая из-за
/// кромки, сбрасывает счётчик, не перенесясь ни разу.
///
/// Состояние — значение, не наличие (урок `PanicRecoil`): ноль у свежей пешки
/// — расселение уводит толпу за кадр первым же проходом, не копя выдержку,
/// полный [`LodDwell::FULL`] — у побывавшей в кадре (после promote).
#[derive(Component, Reflect, Default, Clone, Copy, PartialEq, Debug)]
#[reflect(Component)]
pub struct LodDwell(pub u8);

impl LodDwell {
    /// Выдержка после пребывания в кадре. Запусков прохода назначения, а не
    /// тиков: проход идёт на движение камеры (и в режиме догона разгона), и
    /// выдержка «в тиках» при стоячей камере не тикала бы вовсе.
    pub const FULL: u8 = 64;
}

/// Период срезов дальних: шаг (и решение) раз в K тиков, `dt = K · тик`.
/// Скачок позиции за срез (0.35 м на 125 мс) глазу не виден — на зумах
/// дальнего слоя это доли пикселя (Фаза 5 плана).
pub const FAR_SLICE_TICKS: u64 = 8;

/// Подсчёт идущих дальних по срезам: `[S]` — сколько пешек среза `S` шли, когда
/// срез обходил свою восьмую в последний раз (отставание ≤ [`FAR_SLICE_TICKS`]
/// тиков). Второй архетипный счётчик переписи невозможен: без перестановок
/// стоящая и идущая делят архетип. Зарегистрирован для BRP — `res get
/// FarWalking` рядом с `count MovableStateMovingTag` (тег — только ближние).
#[derive(Resource, Debug, Default, Reflect)]
#[reflect(Resource)]
pub struct FarWalking(pub [usize; FAR_SLICE_TICKS as usize]);

/// Сколько переносов между ярусами один проход [`assign_lod_tiers`] делает
/// каждой стороной. Разгон расселения уводит за кадр ~190k пешек — одним
/// проходом это сотни миллисекунд переноса архетипов; проход держит кадр,
/// а хвост разбирает в режиме догона (см. [`assign_lod_tiers`]). Прецедент
/// порций — `RESIZE_BATCH` у силуэтов.
pub const LOD_TRANSITION_BATCH: usize = 2048;

/// «Сердцебиение» прохода назначения: раз в столько кадров проход идёт и без
/// движения камеры. Без него стоячая камера спит с первой минуты мира: первый
/// проход случился ещё до того, как насос расселил первые партии, свежие
/// пешки остаются Near и копят очередь заявок, которую Фаза 2 обязана
/// опустошить. На сердцебиении работают обе стороны прохода: дальний ходок
/// заходит в кадр сам, срезами, — стоячей камере вернуть его некому, кроме
/// этого прохода. Стационарная цена копеечна — обход ближнего набора
/// (тысячи) и прямоугольник кадра по людской сетке (те же тысячи).
pub const LOD_HEARTBEAT: u32 = 4;

crate::slices::slice_markers! {
    FarSlice,
    FarSliceSet,
    insert_slice,
    FAR_SLICE_TICKS,
    [0, 1, 2, 3, 4, 5, 6, 7],
}

/// Снять дальний набор: ярус и срез. Зовут promote и `to_corpse` — труп
/// дальнего обязан вернуть видимый спрайт и не таскать маркеры, которые
/// никто, кроме promote, не снимет. `LodDwell` не трогает: выдержка нужна и
/// ближнему (её снимает только `to_corpse`, вместе с остальным людским).
pub fn remove_far(commands: &mut Commands, entity: Entity) {
    commands.entity(entity).remove::<(FarTag, FarSliceSet)>();
}

/// Назначение ярусов: promote в кадр, demote за кадр, живой режим, `Update`.
///
/// Запускается на движение камеры (сравнение `Viewport` в `Local`, как у
/// `resize_silhouettes_on_zoom`), на сердцебиение раз в
/// [`LOD_HEARTBEAT`] кадров (стоячая камера тоже ведёт обе стороны прохода:
/// дальний ходок заходит в кадр сам, срезами) и пока переносов больше
/// бюджета — каждый кадр, разбирая хвост разгона расселения: 190k ожидающих
/// demote пешек держали бы очередь заявок диспетчера — ту самую, которую
/// Фаза 2 обязана опустошить.
///
/// Стороны прохода:
/// - **demote** — обход ближнего набора (`Without<FarTag>`, тысячи): вышедшая
///   за кадр с запасом пешка вычитает выдержку, нулевая уходит в дальние.
///   Заявку (мирную или бегства) снимает `to_idle` — дальние заявок не подают;
///   бегству вдобавок снимается `UrgentPath`; и ставится `Movable::ground_stale` —
///   место под ногами дальней её срез ещё не проверял;
/// - **promote** — обход людской сетки прямоугольником кадра с запасом:
///   O(живые в кадре), не O(население). Дальний в кадре возвращается: спрайт
///   видим, `Transform` ставится из `SimPosition` (интерполяция не должна
///   тянуть из устаревшего `PreviousSimPosition`), беглец получает `UrgentPath`
///   назад и — если прямая оставила его на непроходимом — спасение: переезд
///   доходит и до людской сетки, а спрайт ставится уже из точки спасения;
///   настоящую заявку ближайший `flee` подаст сам, на следующем тике, из тех
///   же бросков потока решений, что и любой ближний (переход яруса не сдвигает
///   «личность» пешки — см. [`far_slice`]).
#[allow(clippy::too_many_arguments)]
pub fn assign_lod_tiers(
    mut commands: Commands,
    frame: Res<Viewport>,
    backend: Res<Backend>,
    // сетки мутабельные: promote способен спасать беглеца из непроходимого,
    // а переезд обязан дойти до сетки (см. ветку promote ниже)
    mut grids: PawnGrids,
    mut query: Query<
        (
            Entity,
            &mut SimPosition,
            &mut PreviousSimPosition,
            &mut Movable,
            &mut Transform,
            Has<FarTag>,
            // бегство обоих ярусов — по таймеру перепрокладки (№129)
            Has<FleeRepath>,
            &PawnId,
            &mut LodDwell,
        ),
        (With<Human>, Without<crate::human::CorpseTag>),
    >,
    mut last_view: Local<Option<Viewport>>,
    mut backlog: Local<bool>,
    mut beats: Local<u32>,
) {
    // сердцебиение: без движения камеры проход всё равно идёт
    // раз в LOD_HEARTBEAT кадров (см. константу)
    *beats += 1;
    let heartbeat = (*beats).is_multiple_of(LOD_HEARTBEAT);
    if *last_view == Some(*frame) && !*backlog && !heartbeat {
        return;
    }
    *last_view = Some(*frame);
    // экран показывает весь город: мирных не диспетчит никто, полный AI у
    // камеры никому не нужен — Near обязан опустеть целиком, в тот же
    // проход, без выдержки (выдержка гасит шторм кромки кадра, а не смену
    // масштаба)
    let city_zoom = shows_whole_city(frame.zoom);
    let mut budget = LOD_TRANSITION_BATCH;

    // ── demote: ближний набор ─────────────────────────────────────────────
    for (
        entity,
        sim_position,
        _previous,
        mut movable,
        _transform,
        far,
        fleeing,
        pawn_id,
        mut dwell,
    ) in &mut query
    {
        if far || budget == 0 {
            if far {
                continue;
            }
            break;
        }
        if !waits_for_camera(&frame, sim_position.get(), false, VIEW_MARGIN) {
            // в кадре — выдержка заново: входящая и выходящая кромка не
            // переносится ни разу
            dwell.0 = LodDwell::FULL;
            continue;
        }
        // городской зум демote'ит сразу (выдержка гасит шторм кромки кадра,
        // а не смену масштаба); зум внутрь — после выдержки
        if !city_zoom && dwell.0 > 0 {
            dwell.0 -= 1;
        } else {
            budget -= 1;
            if let MovableState::Pathfinding(_) = movable.state {
                // заявка, поданная ближним, дальше не нужна: дальние заявок
                // не подают, а ждущая заявка — это очередь диспетчера
                movable.to_idle(entity, &mut commands, false);
            }
            if fleeing {
                // дальняя форма бегства (№129): срочность и тег бегства уходят
                // одной перестановкой, `FleeRepath` остаётся — его читает срез, а
                // дорожка сетки держит пешку вне себя, пока таймер стоит
                commands
                    .entity(entity)
                    .remove::<(UrgentPath, HumanFleeTag)>();
            }
            // место под ногами дальней её срез ещё не проверял: ближнего на
            // паузе из непроходимого не спасал никто — только ответ поиска
            movable.ground_stale = true;
            commands.entity(entity).insert((FarTag, Visibility::Hidden));
            insert_slice(&mut commands, entity, pawn_id.0);
        }
    }

    // ── promote: кадр по людской сетке ────────────────────────────────────
    // на каждом проходе системы, не только на движении камеры: дальний
    // ходок заходит в кадр сам, срезами, и стоячая камера возвращает его
    // сердцебиением. На городском зуме Near не существует — возвращать
    // некого и незачем
    if !city_zoom
        && budget > 0
        && let Some(human_grid) = grids.humans.as_deref()
    {
        let view = frame.with_margin(VIEW_MARGIN);
        let walkable = backend.walkable();
        let mut promoted = 0;
        // спасённые при promote: сетка занята общим обходом кадра, отчёт о
        // телепортах копится в дверь-накопителе и уходит после обхода
        let mut deferred = DeferredRelocations::default();
        human_grid.for_each_in_rect(view.min(), view.max(), |entity| {
            if promoted >= budget {
                return;
            }
            let Ok((
                _entity,
                mut sim_position,
                mut previous,
                mut movable,
                mut transform,
                far,
                fleeing,
                _pawn_id,
                mut dwell,
            )) = query.get_mut(entity)
            else {
                return;
            };
            if !far {
                return;
            }
            promoted += 1;
            remove_far(&mut commands, entity);
            commands.entity(entity).insert(Visibility::Visible);
            dwell.0 = LodDwell::FULL;
            let mut pawn = PawnEdit {
                entity,
                movable: &mut movable,
                sim_position: &mut sim_position,
                previous: &mut previous,
                commands: &mut commands,
                species: Some(Species::Human),
            };
            if fleeing {
                // ближняя форма бегства (№129): дальняя несёт `FleeRepath` под
                // стоящим `HumanWanderTag`. Снять тег мирного тем же flush, что
                // поставить тег бегства — иначе `pick_wander_targets` возьмёт
                // беглеца. Срочность — как у всякого ближнего; заявку подаст
                // `flee` ближайшим тиком (`needs_path`), из тех же бросков потока
                pawn.commands
                    .entity(entity)
                    .remove::<HumanWanderTag>()
                    .insert((HumanFleeTag, UrgentPath));
                // прямая бегства не обязана знать проходимость ПОД НОГАМИ
                // (полимеш строже сетки в углах) — та же страховка, что у
                // `rescue_from_impassable`
                if !walkable.allows(pawn.sim_position.get())
                    && let Some(free) = walkable.nearest_free_point(pawn.sim_position.get())
                {
                    pawn.teleport_deferred(&mut deferred, free);
                    pawn.movable.to_idle(pawn.entity, pawn.commands, false);
                }
            }
            // оба конца интерполяции — из сим-позиции (у спасённой — уже из
            // точки спасения): за время в дальних `PreviousSimPosition`
            // устарел на срез, и лерп дёрнул бы пешку. Точка не сменилась —
            // отчёта в сетку не будет, конец сводит и `teleport_deferred`
            transform.translation = pawn
                .sim_position
                .get()
                .extend(unit_z(pawn.sim_position.get().y));
            pawn.teleport_deferred(&mut deferred, pawn.sim_position.get());
            // ближняя форма тегов — по состоянию, а не по тому, с чем пешка
            // пришла (дальняя идёт без тега движения, тег цели на ней заморожен
            // — №109); ждущей ответа теги не нужны: заявка ушла ещё на demote,
            // а тег цели до ответа не встанет — страж `assert_ready_to_pick`
            match movable.state {
                MovableState::Moving(_) => {
                    commands
                        .entity(entity)
                        .insert(MovableStateMovingTag)
                        .remove::<NeedsWanderTarget>();
                }
                MovableState::Idle | MovableState::PathfindingError(_) => {
                    commands
                        .entity(entity)
                        .insert(NeedsWanderTarget)
                        .remove::<MovableStateMovingTag>();
                }
                MovableState::Pathfinding(_) => {}
            }
        });
        budget -= promoted;
        // спасение — писатель `SimPosition` мимо шага и среза, и сетка людей
        // обязана об нём узнать, как от остальных сайтов спасения: пропущенный
        // переезд оставил бы пешку кандидатом в покинутой ячейке — для захвата
        // демонов, сбора паники и следующего promote — пока она не пересечёт
        // границу снова
        deferred.flush(&mut grids);
    }

    // хвост разгонной волны: работаем и без движения камеры, пока есть
    // незабранные переходы
    *backlog = budget == 0;
}

/// Остылка дальней пешки после отвергнутой цели прогулки (запретной или без
/// прямой), с. Одна попытка — одно решение потока: бросок цели и бросок
/// остылки из одного `next`. Верхняя граница — не выше короткой принятой
/// паузы: отвергнутая попытка не ждёт дольше, чем пешка стоит после удачной
/// прогулки (№110; до него — 0,5–1 с, а прямая разбивала 90–95 % попыток).
pub const FAR_STROLL_RETRY: (f32, f32) = (1.0, 2.0);

const _: () = assert!(FAR_STROLL_RETRY.1 <= crate::settings::HUMAN_WANDER_PAUSE.0);

/// Один срез дальних: поведение и шаг всех дальних пешек среза `S`.
///
/// Зарегистрирована восемь раз (по маркеру среза), гейт `tick % K == S`
/// оставляет активной одну копию на тик — пешка получает своё решение и свой
/// шаг раз в [`FAR_SLICE_TICKS`] тиков, с `dt = K · тик` (движение за срез
/// оплачивается одним вызовом `step_along_path`, а не восемью).
///
/// Дальнее поведение — те же правила, что у ближних, тем же механизмом
/// ([`flee_pass`], [`accept_wander_target`], [`escape_at_border`] — см.
/// `human/behavior.rs`), с отличиями, и все про цену:
/// - **блуждание** — только прогулка в конусе курса ([`point_in_cone`]), без
///   «дел» у зданий; цель годится, если до неё прямая
///   ([`line_of_sight`](Backend::walkable)) — путь `[target]`, без заявки на
///   поиск; нет прямой — переброс на следующем срезе;
/// - **бегство** — общий [`flee_pass`] с срезным `dt` и маршрутом-прямой
///   вместо заявки: броски потока решений те же по построению, «личность»
///   пешки не зависит от того, в каком ярусе её застала паника. Стоящая без
///   прямой спрашивает в такт своему таймеру перепрокладки и первым срезом
///   после события (`Movable::ground_stale`), не каждым срезом (№110);
/// - **форма значением** (№109) — «нужна цель» и «идёт» срез читает из
///   `Movable.state`, не из тегов: уход — [`Movable::to_moving_far`] без тегов,
///   тег цели на дальней заморожен, тег движения она не ставит, и цикл
///   блуждания не переставляет архетип. Ближнюю форму возвращает promote.
///
/// `WanderIndex` дальнего сдвигается только на решениях — срез, в котором
/// решения нет (идёт по прямой, пауза не кончилась), потока не касается, как и
/// у ближних.
#[allow(clippy::too_many_arguments)]
pub fn far_slice<const S: u8>(
    mut commands: Commands,
    mut diagnostics: bevy::diagnostic::Diagnostics,
    time: Res<Time>,
    backend: Res<Backend>,
    mut grids: PawnGrids,
    // `Without<Human>` разводит этот запрос с мутабельным `SimPosition`
    // дальних доказуемо (B0001: `With<Demon>` alone не исключает `Human`);
    // демоны — не люди, проектный факт
    demon_positions: Query<(&SimPosition, Option<&PawnId>), (With<Demon>, Without<Human>)>,
    style: Res<HumanStyle>,
    seed: Res<WorldSeed>,
    mut telemetry: ResMut<Telemetry>,
    mut far_walking: ResMut<FarWalking>,
    mut query: Query<
        (
            Entity,
            &mut SimPosition,
            &mut PreviousSimPosition,
            &mut Movable,
            &mut WanderPause,
            &mut WanderHeading,
            &Pace,
            &PawnId,
            &mut WanderIndex,
            &mut PanicRecoil,
            Option<&mut FleeRepath>,
            // бегство дальней — `Option<&mut FleeRepath>` выше (№129, тега
            // бегства у неё нет), мирная ветка ниже — просто «таймера нет»;
            // «нужна цель» и «идёт» срез читает из `Movable.state` (№109): на
            // дальней тег цели заморожен, тега движения она не ставит
            Has<HumanFirstWanderTag>,
        ),
        (With<Human>, With<FarTag>, With<FarSlice<S>>),
    >,
) {
    let _measure = SimMeasure::new(&mut diagnostics, &SIM_FAR_MS);
    let walkable = backend.walkable();
    // время среза: один шаг поглощает K тиков сразу — и таймеры тикают тем же
    // срезным временем (репат, пауза)
    let dt = time.delta_secs() * FAR_SLICE_TICKS as f32;
    let dt_duration = time.delta().mul_f32(FAR_SLICE_TICKS as f32);
    let rest = crate::movement::BodyScale::HUMAN.rest(style.body_radius());
    // идущие этой восьмой — перепись дальней (архетипный счётчик их не видит)
    let mut walking_now = 0usize;

    for (
        entity,
        mut sim_position,
        mut previous,
        mut movable,
        mut pause,
        mut heading,
        pace,
        pawn_id,
        mut wander_index,
        mut recoil,
        mut repath,
        first_wander,
    ) in &mut query
    {
        // значения, а не теги: на дальней тег цели заморожен, тега движения
        // она не ставит — обе перестановки за цикл уходят (№104–№109). Точка
        // чтения — голова цикла, как раньше читался тег: ушедшая на этом срезе
        // шагает со следующего
        let needs_target = movable.state.needs_path();
        let walking = movable.state.is_walking();
        // первым срезом после события стоящий беглец спрашивает вне такта
        // (№110): метка та же, что у подъёма ниже, и список сайтов — тот же
        // (`Movable::ground_stale`); читать до проверки подъёма — та её снимает
        let after_event = needs_target && movable.ground_stale;
        // ── спасение застрявшего ───────────────────────────────────────────
        // Стоит в непроходимом тайле — прямого пути отсюда не будет никогда:
        // видимость считается по сетке и ломается уже на самой пешке. Такая
        // стоит насмерть, а демон у стены рядом не может ни добить, ни
        // броситься (№92: в Белгороде 38 из 70 преследователей стояли так).
        // Прямая дальней проверяется точками через полтайла, срез угла между
        // точками остаётся непроверенным, а остановиться посреди прямой её
        // может успокоение — где остановилась, там и стоит. До 2026-12-12
        // такую поднимал только promote; теперь — её же срез, не дожидаясь
        // камеры. Проверка по одной сетке (индекс, без меша): дальняя ходит
        // по прямой и от меша не зависит.
        //
        // Не каждым срезом, а первым срезом после события
        // (`Movable::ground_stale`): холодный lookup по случайной позиции
        // стоящего стоил 24 нс на пешка-срез, 19 % тела в шторме (№97). Между
        // событиями ни позиция стоящего, ни сетка не меняются: толчок
        // расталкивания гейтится тем же `is_passable`, писатели сетки живут в
        // `Loading`. Список сайтов — скилл species-behavior, «Camera LOD».
        if needs_target && movable.ground_stale {
            // снять первым делом: `to_idle` ниже (подъём, успокоение, приход)
            // ставит метку заново — следующий срез проверит новое место
            movable.ground_stale = false;
            if !walkable.coast_allows(sim_position.get())
                && let Some(free) = walkable.nearest_free_point(sim_position.get())
            {
                PawnEdit {
                    entity,
                    movable: &mut movable,
                    sim_position: &mut sim_position,
                    previous: &mut previous,
                    commands: &mut commands,
                    species: Some(Species::Human),
                }
                .teleport(&mut grids, free);
                movable.to_idle(entity, &mut commands, false);
            }
        }

        // ── поведение: бегство или мирное ─────────────────────────────────
        // бегство дальней — один `FleeRepath` (№129): тега бегства у неё нет
        let fleeing = repath.is_some();
        if let Some(repath) = repath.as_deref_mut() {
            // та же лестница, что у ближних, тем же [`flee_pass`]: таймер
            // перепрокладки тикает срезным временем (периоды те же, тик раз
            // в K тиков), броски потока решений те же — «личность» пешки не
            // зависит от того, в каком ярусе её застала паника. Паузу бегущий
            // не тикает — её тикает выбор цели, как у ближних
            //
            // Ритм стоящего без прямой (№110). Идущая спрашивает каждым срезом
            // (её тик без решения — дешёвая проверка ячеек), стоящая — в такт
            // своему таймеру (период 0,7–1,2 с, тот же, что у её перепрокладок)
            // и первым срезом после события. Каждым срезом стоящая без прямой
            // платила поиск ближайшего, бросок и луч — ≈40 % тела среза в
            // шторме (№97), а таких 90–95 % решений бегства. Между тактами
            // таймер ведёт сам срез тем же временем — иначе такт не наступит
            let ask = !needs_target || after_event || repath.0.remaining() <= dt_duration;
            if ask {
                if let Some(target) = flee_pass(
                    &mut commands,
                    dt_duration,
                    grids.demons.as_deref(),
                    &demon_positions,
                    // за дальней пешкой не гоняется никто: демоны, чья жертва
                    // ушла за кадр, рано или поздно `LostTarget`/`GaveUp`
                    false,
                    &style,
                    &seed,
                    FleeingPawn {
                        entity,
                        position: sim_position.get(),
                        repath,
                        pause: &mut pause,
                        movable: &mut movable,
                        heading: &mut heading,
                        pace,
                        pawn_id,
                        wander_index: &mut wander_index,
                        recoil: &mut recoil,
                    },
                ) {
                    direct_path(&walkable, &mut movable, sim_position.get(), target);
                    // нет прямой — идущая спросит на такте, стоящая — на
                    // следующем такте или первом срезе после события
                }
            } else {
                repath.0.tick(dt_duration);
            }
        } else {
            // onset паники дальних — НЕ здесь: прямой опрос сетки демонов
            // каждой мирной пешкой среза стоил бы 25k × O(1) на тик — 4.5 мс
            // на 200k по живому замеру звена №47. Панику дальним приносит
            // общий клеточный проход `behavior::panic` — тем же тиком, что
            // и ближним
            if needs_target {
                pause.0.tick(dt_duration);
                if pause.0.is_finished() {
                    let rng = &mut wander_index.next(seed.0, RngDomain::Human, pawn_id.0);
                    let target = point_in_cone(
                        rng,
                        sim_position.get(),
                        heading.0,
                        WANDER_CONE,
                        HUMAN_WANDER_RANGE,
                    );
                    // первая цель после паники не смотрит на демона — та же
                    // проверка, что у ближнего города без зданий
                    let banned = recoil.0.is_some_and(|ban| {
                        (target - sim_position.get())
                            .try_normalize()
                            .is_none_or(|direction| in_recoil_cone(direction, ban))
                    });
                    if !banned
                        && let Some(target_tile) =
                            direct_path(&walkable, &mut movable, sim_position.get(), target)
                    {
                        // хвост принятой цели — общий [`accept_wander_target`]:
                        // курс, тег первой прогулки, запрет, пауза
                        accept_wander_target(
                            &mut commands,
                            entity,
                            target_tile,
                            sim_position.get(),
                            &mut heading,
                            first_wander,
                            &mut recoil,
                            &mut pause,
                            rng,
                        );
                    } else {
                        // запретная или непрямая цель — остылка, а не холостой
                        // переброс: пешка в кармане двора билась бы в стену
                        // каждым срезом (бросок + луч по сетке), и в плотной
                        // застройке таких стоящих — большинство; 1–2 с
                        // простоя (№110) — и цена, и вид «переминается на месте»
                        pause.0.set_duration(std::time::Duration::from_secs_f32(
                            rng.random_range(FAR_STROLL_RETRY.0..FAR_STROLL_RETRY.1),
                        ));
                        pause.0.reset();
                    }
                }
            } else {
                // идёт по своей прямой — паузу тикать незачем: она перезаряжается
                // на выборе цели и досчитает первым же срезом после прибытия
            }
        }

        // ── шаг среза ─────────────────────────────────────────────────────
        if walking {
            walking_now += 1;
        } else {
            continue;
        }
        let was_at = sim_position.get();
        let mut position = was_at;
        let outcome = step_along_path(
            &mut movable,
            &mut position,
            dt,
            Default::default(),
            StepTuning {
                rest,
                // модификаторов расталкивания у дальних нет (оно не выходит
                // за кадр demote'а), так что все три ручки не читаются
                arrive_slack: 0.0,
                steer_release: 0.0,
                slide: 0.0,
            },
            &walkable,
        );
        // сетка людей ведётся и для дальних (паника у демонов, жертвы
        // приобретения и сам promote спрашивают её по позиции) — тем же
        // хвостом шага, что у ближних
        PawnEdit {
            entity,
            movable: &mut movable,
            sim_position: &mut sim_position,
            previous: &mut previous,
            commands: &mut commands,
            species: Some(Species::Human),
        }
        .apply_step(&mut grids, position, outcome);

        // спасение за краем — та же операция, на срезе после шага
        if fleeing {
            escape_at_border(&mut commands, &mut telemetry, entity, sim_position.get());
        }
    }
    far_walking.0[S as usize] = walking_now;
}

/// Путь-прямая: цель видима с текущей точки — путь из неё одной, состояние
/// `Moving`, без заявки на поиск и без тегов ([`Movable::to_moving_far`]).
/// Возвращает тайл цели, `None` — прямой нет (вызывающий оставляет пешку на
/// переброс следующего среза).
fn direct_path(
    walkable: &crate::navigation::Walkable,
    movable: &mut Movable,
    from: Vec2,
    target: Vec2,
) -> Option<IVec2> {
    if !walkable.line_of_sight(from, target) {
        return None;
    }
    let tile = crate::grid::world_to_tile(target);
    movable.to_moving_far(tile, [target].into());
    Some(tile)
}
