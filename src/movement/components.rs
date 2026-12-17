use std::collections::VecDeque;

use bevy::prelude::*;
use bevy::tasks::Task;

use super::position::{PreviousSimPosition, SimPosition};
use crate::navigation::PathfindingResult;

#[derive(Debug, Clone, Eq, PartialEq, Default, Reflect)]
pub enum MovableState {
    #[default]
    Idle,
    /// Ждём ответа асинхронного поиска пути к тайлу.
    Pathfinding(IVec2),
    /// Идём по пути к тайлу.
    Moving(IVec2),
    /// Поиск пути не удался — поведение должно выбрать новую цель.
    PathfindingError(IVec2),
}

impl MovableState {
    /// «Пешке нужен путь» — те же два состояния, что держит маркер
    /// [`NeedsWanderTarget`]: она стоит (`Idle`) либо поиск провалился и цель
    /// надо выбирать заново (`PathfindingError`). Идёт (`Moving`) и ждёт
    /// ответа (`Pathfinding`) пешка решения о цели не принимает.
    pub fn needs_path(&self) -> bool {
        matches!(self, Self::Idle | Self::PathfindingError(_))
    }

    /// «Пешка идёт» — состояние `Moving`. У ближней то же говорит и тег
    /// [`MovableStateMovingTag`] (он шире: «есть путь или докат»), дальняя
    /// идёт без тега.
    pub fn is_walking(&self) -> bool {
        matches!(self, Self::Moving(_))
    }
}

/// Тег для дешёвой выборки движущихся сущностей — у **ближней** пешки;
/// дальняя идёт без него, её читатели смотрят [`MovableState::is_walking`].
#[derive(Component, Default, Reflect)]
#[reflect(Component)]
pub struct MovableStateMovingTag;

/// «Этой пешке пора выбрать новую цель»: висит ровно на состояниях
/// [`MovableState::Idle`] и [`MovableState::PathfindingError`] — у **ближней**
/// пешки. На дальней тег заморожен: приход ставит его, уход
/// ([`Movable::to_moving_far`]) не снимает, срез читает
/// [`MovableState::needs_path`], а ближнюю форму возвращает promote.
///
/// Тег, а не проверка состояния в теле системы, потому что выбор целей
/// (`human::pick_wander_targets`, `demon::pick_wander_targets`) в
/// детерминированном режиме переезжает в `FixedUpdate`: на 30× это ~30
/// прогонов за кадр, и просмотр всех 17 000 гуляющих ради нескольких тысяч
/// стоящих стоил бы миллионы проверок в кадр. С тегом запрос сразу видит
/// только стоящих.
///
/// Ставится и снимается **только** переходами `Movable` — иначе тег разъедется
/// с состоянием, и пешка либо застынет навсегда, либо начнёт выбирать цель на
/// ходу.
#[derive(Component, Default, Reflect)]
#[reflect(Component)]
pub struct NeedsWanderTarget;

// компоненты позиции и `PawnEdit` — в `position.rs`, единственной двери
// записи позиции: запись и сеточный отчёт не разъезжаются

#[derive(Component, Debug, Reflect)]
#[reflect(Component)]
// свежая пешка стоит в `Idle`, то есть цель ей нужна с первого тика
// размер тела — в том же списке, что и положение: движимая пешка обязана иметь
// и то и другое, а умолчание [`BodyScale::HUMAN`] означает «тело обычного
// размера», а не «вид неизвестен, считать демоном»
#[require(SimPosition, PreviousSimPosition, NeedsWanderTarget, BodyScale)]
pub struct Movable {
    pub speed: f32,
    /// Waypoint'ы в мировых метрах, а не в тайлах: по полигональному мешу
    /// путь идёт углами препятствий, и центр тайла в нём смысла не имеет.
    /// Сеточный поиск отдаёт свои тайлы через `tile_center` — для движения
    /// оба источника выглядят одинаково.
    ///
    /// Цель при этом осталась тайлом (`MovableState`, `PathfindingRequest`):
    /// по ней отсеивается устаревший ответ и считается прибытие.
    pub path: VecDeque<Vec2>,
    pub state: MovableState,
    /// Направление последнего шага — вектор доката: когда путь дожёван раньше,
    /// чем пришёл ответ перепрокладки, сущность продолжает по нему двигаться
    /// (см. `move_moving_entities`). Из пути его не достать — путь уже пуст.
    pub last_direction: Vec2,
    /// Место под ногами не проверено с последнего события. Срез дальней пешки
    /// (`human/lod.rs::far_slice`) поднимает стоящую с целью из непроходимого
    /// тайла, только пока метка стоит, и снимает её первой же проверкой.
    /// Она же пускает стоящего беглеца в первый вопрос об угрозе — тем же
    /// срезом после события, вне такта его таймера перепрокладки (№110).
    /// Ставят: свежая пешка, оба перехода, вставляющие `NeedsWanderTarget`
    /// (`to_idle`, `to_pathfinding_error`), и demote (`assign_lod_tiers`).
    /// Сайт, который двигает стоящую дальнюю или меняет сетку под ней, обязан
    /// ставить метку: пропущенный сайт — пешка, застрявшая навсегда (№92).
    pub ground_stale: bool,
}

/// Асинхронный поиск пути этой сущности. Один таск на сущность: новый запрос
/// вытесняет старый, а дроп `Task` его отменяет.
#[derive(Component, Debug)]
pub struct PathfindingTask {
    pub task: Task<PathfindingResult>,
    /// Момент запуска — сторожок зависших поисков
    /// (`listen_for_pathfinding_tasks`): живой поиск отвечает за миллисекунды
    /// и падает по внутреннему бюджету, если расходится, — таск старше
    /// [`PATHFINDING_TASK_HANG_SECS`](crate::settings::PATHFINDING_TASK_HANG_SECS)
    /// означает зависший каким-то новым способом бэкенд, и это паника,
    /// а не тихое вечное ожидание.
    pub spawned_at: std::time::Instant,
}

impl PathfindingTask {
    pub fn new(task: Task<PathfindingResult>) -> Self {
        Self {
            task,
            spawned_at: std::time::Instant::now(),
        }
    }
}

/// Запрос поиска пути, ждущий своей очереди: таски запускает
/// `dispatch_pathfinding_requests` по приоритету близости к камере.
#[derive(Component, Debug, Reflect)]
#[reflect(Component)]
pub struct PathfindingRequest {
    pub start_tile: IVec2,
    pub end_tile: IVec2,
}

/// «Этой пешке нельзя ждать камеру» — заявка обслуживается вне очереди
/// гуляющих и не гейтится видимостью.
///
/// Значение вместо видового тега. Правило «срочны демоны и убегающие люди»
/// прежде существовало тремя копиями, в трёх модулях и в трёх полярностях:
/// `!is_human || is_fleeing` в живом диспетчере, `is_human && !is_fleeing` в
/// детерминированном и третья, своя, в прогреве (`loading::poll_warmup`).
/// Копии разъезжались молча — у прогрева до сих пор свой запас видимости.
///
/// Владеют маркером **виды**: демон получает его при спавне и не теряет,
/// человек — вместе с `HumanFleeTag` и вместе с ним же его отдаёт, отладочный
/// ходок носит постоянно (он и раньше считался срочным, не будучи человеком).
/// Движение только спрашивает `Has<UrgentPath>` и ни одного вида не называет.
#[derive(Component, Debug, Reflect)]
#[reflect(Component)]
pub struct UrgentPath;

/// Во сколько раз тело этой пешки больше человеческого: [`BodyScale::HUMAN`]
/// (1.0) — человек, [`BodyScale::DEMON`] — демон. Отсюда движение берёт
/// дистанцию покоя, с которой засчитывает приход
/// (`systems::move_moving_entities`).
///
/// Отношение, а не радиус в метрах: сам радиус — живой ползунок
/// ([`HumanStyle::body_radius`](crate::human::HumanStyle)), и абсолютное
/// значение на пешке пришлось бы пересинхронизировать на каждое его движение,
/// тогда как «демон вдвое больше человека» не меняется никогда.
///
/// Владеют значением **виды**, как и [`UrgentPath`]: демон пишет
/// [`BodyScale::DEMON`] при спавне, человеку и отладочному ходоку достаётся
/// умолчание через `#[require]` у [`Movable`]. Движение спрашивает компонент и
/// ни одного вида не называет — до этого оно спрашивало `Has<Human>`, то есть
/// «всё, что не человек, — демон», и ходок молча получал демонский допуск
/// прихода.
///
/// Расталкивание берёт радиус по-своему (`separation/mod.rs`, `Has<Demon>`) —
/// это его собственная площадка; обе стороны считают демонское тело из одного
/// [`DEMON_RADIUS_RATIO`](crate::movement::separation::DEMON_RADIUS_RATIO).
#[derive(Component, Debug, Clone, Copy, PartialEq, Reflect)]
#[reflect(Component)]
pub struct BodyScale(pub f32);

impl Default for BodyScale {
    fn default() -> Self {
        Self::HUMAN
    }
}

impl BodyScale {
    pub const HUMAN: Self = Self(1.0);
    /// Демон вдвое больше человека — то же отношение, что у спрайтов и у
    /// расталкивания.
    pub const DEMON: Self = Self(super::separation::DEMON_RADIUS_RATIO);

    /// Радиус тела при человеческом радиусе `human_radius`.
    pub fn radius(self, human_radius: f32) -> f32 {
        human_radius * self.0
    }

    /// Дистанция покоя пары таких тел — ближе неё расталкивание пешек друг к
    /// другу не подпускает, поэтому с этим допуском засчитывается приход.
    pub fn rest(self, human_radius: f32) -> f32 {
        2.0 * self.radius(human_radius)
    }
}

/// Тик, на котором подана заявка — ключ FIFO-очереди детерминированного
/// диспетчера. Живёт и умирает вместе с [`PathfindingRequest`].
#[derive(Component, Debug, Reflect)]
#[reflect(Component)]
pub struct RequestedAt(pub u64);

/// Тик, на котором ответ обязан быть применён, — `тик диспетчеризации +
/// PATHFINDING_RETIRE_TICKS`. Не тик подачи ([`RequestedAt`]): до диспетчера
/// заявка стоит в очереди, и сколько тиков она там простояла, в срок не
/// входит.
///
/// Это и есть развязка симуляции с реальным временем: поиск считается
/// асинхронно, но результат ждёт своего тика, а если не успел — его дожидаются
/// (`block_on`). Пешка трогается с места на одном и том же тике при любой
/// частоте кадров и любой загрузке машины.
#[derive(Component, Debug, Reflect)]
#[reflect(Component)]
pub struct RetireAt(pub u64);

#[derive(EntityEvent, Debug, Clone)]
pub struct MovableReachedDestinationEvent {
    pub entity: Entity,
    pub grid_tile: IVec2,
}

impl Movable {
    pub fn new(speed: f32) -> Self {
        Self {
            speed,
            path: VecDeque::new(),
            state: MovableState::Idle,
            ground_stale: true,
            last_direction: Vec2::ZERO,
        }
    }

    /// Остановить движение и вернуть пешку в `Idle`.
    ///
    /// `destination_reached` публикует `MovableReachedDestinationEvent`, но
    /// только при уже пройденном пути: непройденный остаток означает, что до
    /// цели не дошли. Вызывающий, который знает о приходе больше, чем сам
    /// путь, — придержанный у цели в `step_along_path`, ответ «ты уже на
    /// месте» в `accept_answer` — обязан вычистить путь ДО вызова, иначе
    /// приход молча не публикуется.
    pub fn to_idle(&mut self, entity: Entity, commands: &mut Commands, destination_reached: bool) {
        // дисциплина из дока выше — не на вызывающих, а на ассерте: вызов с
        // `destination_reached` при живом пути молча терял бы приход (его
        // обсерверами считают стенд crowd_demo и пин-тесты; слоты свою заявку
        // снимают при выборе цели, не здесь)
        debug_assert!(
            !destination_reached || self.path.is_empty(),
            "to_idle(destination_reached = true) with a live path — the arrival event is dropped; clear the path first"
        );
        if destination_reached
            && self.path.is_empty()
            && let MovableState::Moving(end_tile) | MovableState::Pathfinding(end_tile) = self.state
        {
            commands.trigger(MovableReachedDestinationEvent {
                entity,
                grid_tile: end_tile,
            });
        }

        self.stop_moving(entity, commands);
        self.state = MovableState::Idle;
        self.ground_stale = true;
        commands.entity(entity).insert(NeedsWanderTarget);
    }

    pub fn to_moving(
        &mut self,
        end_tile: IVec2,
        path: VecDeque<Vec2>,
        entity: Entity,
        commands: &mut Commands,
    ) {
        self.state = MovableState::Moving(end_tile);
        self.path = path;
        commands
            .entity(entity)
            .insert(MovableStateMovingTag)
            .remove::<NeedsWanderTarget>();
    }

    /// Уход дальней пешки: состояние и путь-прямая, **без тегов** — тег цели
    /// на дальней заморожен, тег движения она не ставит, цикл не переставляет
    /// архетип (№101–№109). Ближнюю форму возвращает promote — по состоянию.
    pub fn to_moving_far(&mut self, end_tile: IVec2, path: VecDeque<Vec2>) {
        self.state = MovableState::Moving(end_tile);
        self.path = path;
    }

    /// Запустить асинхронный поиск пути; ответ снимает
    /// `listen_for_pathfinding_tasks`.
    ///
    /// Текущий путь при этом НЕ сбрасывается — перепрокладка идёт на ходу.
    /// Между заявкой и ответом проходит минимум кадр (диспетчер и приёмник
    /// живут в `Update`), а убегающий перекладывается раз в ~1 с; на ускоренном
    /// времени этот кадр стоит заметную долю виртуальной секунды, и остановка
    /// на каждой перепрокладке держала четверть паникующих стоящими в любой
    /// момент времени.
    ///
    /// Ещё не уехавшая заявка **снимается и подаётся заново**, а не
    /// перезаписывается на месте. Оба её потребителя отбирают по
    /// `Added<PathfindingRequest>` — `stamp_pathfinding_requests` и
    /// `assign_destination_slots`, — а `insert` поверх живого компонента
    /// взводит только `Changed`. Перецеленная в очереди пешка поэтому уезжала
    /// с ключом FIFO от ПЕРВОЙ цели (`RequestedAt` тем старше, чем дольше
    /// заявка стояла) и без слота на новую, продолжая держать
    /// `DestinationClaim` на брошенной точке. Ждать этого приходится недолго:
    /// очередь мирных — штатно вся неохваченная популяция, а в живом режиме
    /// мирный вне кадра не диспетчится вовсе, так что паника перецеливает
    /// человека поверх заявки, которая никуда не уходила.
    ///
    /// `RequestedAt` уходит вместе с заявкой (см. её док) и рождается заново
    /// вместе с ней: `stamp_pathfinding_requests` стоит в хвосте того же тика.
    pub fn to_pathfinding(
        &mut self,
        entity: Entity,
        start_tile: IVec2,
        end_tile: IVec2,
        commands: &mut Commands,
    ) {
        self.state = MovableState::Pathfinding(end_tile);

        // в очередь; старый таск отменяется (дроп `Task`), старая заявка
        // снимается вместе со своей меткой тика и подаётся заново — снятие и
        // вставка идут двумя командами по порядку, поэтому `Added` взводится
        commands
            .entity(entity)
            .remove::<(
                PathfindingTask,
                RetireAt,
                NeedsWanderTarget,
                PathfindingRequest,
                RequestedAt,
            )>()
            .insert(PathfindingRequest {
                start_tile,
                end_tile,
            });
    }

    /// Перецеливание: сменить цель одним движением в заявке И в состоянии.
    ///
    /// Цель живёт в двух местах — [`MovableState::Pathfinding`] и
    /// [`PathfindingRequest::end_tile`] — и у обоих есть потребители: по цели
    /// в состоянии фильтр устаревших ответов отбрасывает чужой ответ
    /// (`accept_answer`), по цели в заявке ищет диспетчер. Писать их по
    /// отдельности нельзя: разъехавшись, они выбросили бы каждый найденный
    /// путь. Единственный пишущий цель вне переходов — слот назначения
    /// (`destination.rs`): заявка подана к одной цели, а свободный слот отвёл
    /// пешке соседнюю.
    ///
    /// Состояние правится только пока пешка действительно ждёт путь к прежней
    /// цели. Между постановкой заявки и назначением слота `to_idle` мог уже
    /// снять заявку командой — до точки синхронизации она ещё видна, но её
    /// состояние трогать нельзя: заявка всё равно уйдёт.
    pub fn retarget(&mut self, request: &mut PathfindingRequest, end_tile: IVec2) {
        if matches!(self.state, MovableState::Pathfinding(_)) {
            self.state = MovableState::Pathfinding(end_tile);
        }
        request.end_tile = end_tile;
    }

    /// Поиск пути не удался. Путь, если он ещё не пройден, остаётся: пока
    /// поведение выбирает новую цель, идти по старому лучше, чем стоять.
    pub fn to_pathfinding_error(
        &mut self,
        entity: Entity,
        end_tile: IVec2,
        commands: &mut Commands,
    ) {
        self.state = MovableState::PathfindingError(end_tile);
        self.ground_stale = true;
        commands.entity(entity).insert(NeedsWanderTarget);
    }

    /// Останавливается ВСЁ, чем пешка едет дальше: путь, тег движения и ещё не
    /// уехавшая заявка вместе с меткой её тика. У дальней пешки тега движения
    /// и заявки нет — обе команды пустые, поэтому остановам ярус знать незачем.
    ///
    /// Заявка — потому что после перехода в `Idle` состояние уже не
    /// `Pathfinding(end_tile)`, и ответ на неё `accept_answer`
    /// (`pathfinding.rs`) выбросит первой проверкой, — но выбросит ПОСЛЕ
    /// того, как поиск по ней будет посчитан. Живой диспетчер ставит таск
    /// поверх живой заявки, так что стоящая в сетке заявка либо ещё ждёт
    /// выдачи, либо уже в полёте — обе оплачены или оплачиваются.
    /// На волне успокоения (`human::behavior::flee`, `FleeAction::CalmDown`,
    /// следом пауза 2–10 с, перезаписать её новой целью некому) это сотни
    /// выброшенных поисков за тик.
    ///
    /// Метка тика уходит строго вместе с заявкой ([`RequestedAt`]): заявка без
    /// метки для детерминированного диспетчера невидима, и пешка застыла бы
    /// навсегда. Новую пару заводит `to_pathfinding` — вставленная заново
    /// заявка снова взводит `Added`, и `stamp_pathfinding_requests` ставит
    /// свежую метку.
    ///
    /// Запущенный поиск (`PathfindingTask`, `RetireAt`) здесь не трогается: он
    /// уже оплачен, а его срок — часть тик-точной бухгалтерии приёмника.
    fn stop_moving(&mut self, entity: Entity, commands: &mut Commands) {
        self.path = [].into();
        commands
            .entity(entity)
            .remove::<(MovableStateMovingTag, PathfindingRequest, RequestedAt)>();
    }
}

/// Снять с сущности всё движение: она остаётся в мире, но симуляция её больше
/// не ведёт. Так человек становится трупом.
///
/// Список принадлежит **этому** модулю, и в этом весь смысл функции: раньше он
/// был выписан в `demon/behavior.rs`, где обсервер убийства перечислял
/// внутренности движения — заявку, её метку тика, срок снятия таска, заявку на
/// слот назначения. Новая покомпонентная мелочь движения означала правку в
/// чужом модуле, а отказ был молчалив: «труп, держащий `RetireAt`» уже
/// случался.
///
/// `remove_with_requires` — чтобы `#[require]` у [`Movable`] оставался
/// единственным местом, где записано, что таскает за собой движимая сущность:
/// добавленное туда снимется отсюда само.
pub fn strip_movement(commands: &mut Commands, entity: Entity) {
    commands
        .entity(entity)
        .remove_with_requires::<Movable>()
        .remove::<(
            MovableStateMovingTag,
            PathfindingTask,
            PathfindingRequest,
            // метки тиков живут вместе со своей заявкой/таском — без них они
            // означали бы срок, который никогда не наступит
            RequestedAt,
            RetireAt,
            // срочность — свойство заявки, а заявки у трупа больше нет
            UrgentPath,
            // держать за неподвижным слот назначения значило бы навсегда
            // вычесть место из живой толпы
            crate::movement::DestinationClaim,
        )>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::human::{HUMAN_BODY_RADIUS, HUMAN_BODY_RADIUS_MAX};

    /// Предикат «пешке нужен путь» — ровно состояния тега `NeedsWanderTarget`:
    /// стоит или перебирает цель после провала, но не идёт и не ждёт ответа.
    #[test]
    fn needs_path_is_exactly_the_needs_wander_target_states() {
        assert!(MovableState::Idle.needs_path());
        assert!(MovableState::PathfindingError(IVec2::ZERO).needs_path());
        assert!(!MovableState::Pathfinding(IVec2::ZERO).needs_path());
        assert!(!MovableState::Moving(IVec2::ZERO).needs_path());
    }

    /// Свежая пешка и каждый переход, вставляющий `NeedsWanderTarget`, взводят
    /// проверку места под ногами (`ground_stale`) — срез дальней пешки
    /// поднимает застрявшую только по ней.
    #[test]
    fn a_fresh_pawn_and_every_stop_arm_the_ground_check() {
        let mut world = World::new();
        let pawn = world.spawn(Movable::new(1.0)).id();
        assert!(world.get::<Movable>(pawn).unwrap().ground_stale);

        for to_idle in [true, false] {
            world.get_mut::<Movable>(pawn).unwrap().ground_stale = false;
            let stop = world.register_system(
                move |mut commands: Commands, mut movables: Query<&mut Movable>| {
                    let mut movable = movables.get_mut(pawn).unwrap();
                    if to_idle {
                        movable.to_idle(pawn, &mut commands, false);
                    } else {
                        movable.to_pathfinding_error(pawn, IVec2::ZERO, &mut commands);
                    }
                },
            );
            world.run_system(stop).unwrap();
            assert!(
                world.get::<Movable>(pawn).unwrap().ground_stale,
                "to_idle = {to_idle} взводит проверку"
            );
        }
    }

    /// «Идёт» — ровно состояние `Moving`.
    #[test]
    fn is_walking_is_exactly_the_moving_state() {
        assert!(MovableState::Moving(IVec2::ZERO).is_walking());
        assert!(!MovableState::Idle.is_walking());
        assert!(!MovableState::Pathfinding(IVec2::ZERO).is_walking());
        assert!(!MovableState::PathfindingError(IVec2::ZERO).is_walking());
    }

    /// Ближняя форма тегов следует за каждым переходом: тег цели — за
    /// `needs_path()`, тег движения — за «есть путь или идёт» (тег шире
    /// состояния: ждущий ответ не бросает старый путь). На этой форме держатся
    /// `With<NeedsWanderTarget>` и страж `assert_ready_to_pick`.
    #[test]
    fn near_form_tags_follow_every_transition() {
        #[derive(Debug, Clone, Copy)]
        enum Step {
            Idle,
            Moving,
            Pathfinding,
            Error,
        }
        let scripts: Vec<Vec<Step>> = [
            vec![
                Step::Idle,
                Step::Moving,
                Step::Idle,
                Step::Pathfinding,
                Step::Error,
                Step::Moving,
            ],
            vec![Step::Moving, Step::Pathfinding, Step::Moving, Step::Error],
            vec![Step::Pathfinding, Step::Pathfinding, Step::Idle],
        ]
        .into();
        for steps in &scripts {
            let mut world = World::new();
            let pawn = world.spawn(Movable::new(1.0)).id();
            for step in steps.iter().copied() {
                let system = world.register_system(
                    move |mut commands: Commands, mut movables: Query<&mut Movable>| {
                        let mut movable = movables.get_mut(pawn).unwrap();
                        match step {
                            Step::Idle => movable.to_idle(pawn, &mut commands, false),
                            Step::Moving => {
                                movable.to_moving(IVec2::X, [Vec2::X].into(), pawn, &mut commands)
                            }
                            Step::Pathfinding => {
                                movable.to_pathfinding(pawn, IVec2::ZERO, IVec2::X, &mut commands)
                            }
                            Step::Error => {
                                movable.to_pathfinding_error(pawn, IVec2::X, &mut commands)
                            }
                        }
                    },
                );
                world.run_system(system).unwrap();
                world.flush();

                let entity = world.entity(pawn);
                let needs_target = entity.get::<NeedsWanderTarget>().is_some();
                let moving_tag = entity.get::<MovableStateMovingTag>().is_some();
                let movable = world.get::<Movable>(pawn).unwrap();
                assert_eq!(
                    needs_target,
                    movable.state.needs_path(),
                    "тег цели разъехался с состоянием после {steps:?} — {step:?}"
                );
                assert_eq!(
                    moving_tag,
                    !movable.path.is_empty() || movable.state.is_walking(),
                    "тег движения разъехался с состоянием после {steps:?} — {step:?}"
                );
            }
        }
    }

    /// Та самая побочка находки: пешка без вида (отладочный ходок) — это тело
    /// обычного размера, а не демон.
    #[test]
    fn a_pawn_of_no_species_carries_a_human_body() {
        let mut world = World::new();
        let pawn = world.spawn(Movable::new(1.0)).id();

        assert_eq!(
            world.get::<BodyScale>(pawn).copied(),
            Some(BodyScale::HUMAN)
        );
    }

    /// Явное тело в кортеже спавна не перебивается умолчанием `#[require]` —
    /// иначе фикс молча уполовинил бы демонов.
    #[test]
    fn an_explicit_body_survives_the_require() {
        let mut world = World::new();
        let demon = world.spawn((Movable::new(1.0), BodyScale::DEMON)).id();

        assert_eq!(
            world.get::<BodyScale>(demon).copied(),
            Some(BodyScale::DEMON)
        );
    }

    /// Демонское тело — то же самое число, что у расталкивания, на обоих концах
    /// ползунка радиуса. Разъедься они — толпа считала бы демона одного
    /// размера, а шаг другого.
    #[test]
    fn a_demon_body_is_the_separation_radius() {
        for radius in [HUMAN_BODY_RADIUS, HUMAN_BODY_RADIUS_MAX] {
            let separation = crate::movement::separation::demon_radius(radius);
            assert_eq!(BodyScale::DEMON.radius(radius), separation);
            assert_eq!(BodyScale::DEMON.rest(radius), 2.0 * separation);
        }
    }

    /// Человеческое тело — сам ползунок: побитово прежняя формула
    /// `2.0 * body_radius`.
    #[test]
    fn a_human_body_is_twice_the_slider() {
        for radius in [HUMAN_BODY_RADIUS, HUMAN_BODY_RADIUS_MAX] {
            assert_eq!(BodyScale::HUMAN.rest(radius), 2.0 * radius);
        }
    }
}
