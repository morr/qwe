use bevy::prelude::*;
use bevy::settings::{ReflectSettingsGroup, SettingsGroup};

use crate::prefs::Scale;
use crate::settings::{DEMON_CHASE_REPATH, DEMON_DEVOUR_PAUSE};

/// Кап и интервал спавна — дефолты [`DemonStyle`], системы читают ресурс, а не
/// эти константы. Интервал — директива владельца (2026-11-29, пересмотр
/// пункта 1 плана ×10): основной источник демонов — волна из портала
/// (`demon::horde`), фон сильно замедлен и только подтекает между волнами —
/// один демон в секунду вместо прежних 0.03 с (те заполняли кап за ~110
/// сим-секунд и топили волны). Стартовый залп ручкой не стал и остался в
/// `settings.rs` рядом с прочим тюнингом демона ([`DEMON_INITIAL_BURST`]).
///
/// [`DEMON_INITIAL_BURST`]: crate::settings::DEMON_INITIAL_BURST
pub const DEMON_SPAWN_INTERVAL: f32 = 1.0;
pub const DEMON_CAP: usize = 3500;
/// Множитель к `DEMON_SPEED` и надбавка к ней на время броска — тоже дефолты
/// [`DemonStyle`]. Оба ползунка стоят на 30% своего хода: скорость 130% от
/// базы, бросок +30% к получившейся скорости.
pub const DEMON_SPEED_FACTOR: f32 = 1.3;
pub const DEMON_LUNGE_BOOST: f32 = 0.3;

/// Границы ползунков панели Demon.
pub const DEMON_CAP_MIN: f32 = 0.0;
pub const DEMON_CAP_MAX: f32 = 5000.0;
pub const DEMON_CAP_STEP: f32 = 25.0;
pub const DEMON_SPAWN_INTERVAL_MIN: f32 = 0.01;
pub const DEMON_SPAWN_INTERVAL_MAX: f32 = 10.0;
pub const DEMON_SPAWN_INTERVAL_STEP: f32 = 0.01;
pub const DEMON_SPEED_FACTOR_MIN: f32 = 1.0;
pub const DEMON_SPEED_FACTOR_MAX: f32 = 2.0;
pub const DEMON_SPEED_FACTOR_STEP: f32 = 0.05;
pub const DEMON_LUNGE_BOOST_MIN: f32 = 0.0;
pub const DEMON_LUNGE_BOOST_MAX: f32 = 1.0;
pub const DEMON_LUNGE_BOOST_STEP: f32 = 0.05;

// Умолчание каждого ползунка — внутри его же диапазона.
const _: () = {
    assert!(DEMON_CAP as f32 >= DEMON_CAP_MIN && DEMON_CAP as f32 <= DEMON_CAP_MAX);
    assert!(
        DEMON_SPAWN_INTERVAL >= DEMON_SPAWN_INTERVAL_MIN
            && DEMON_SPAWN_INTERVAL <= DEMON_SPAWN_INTERVAL_MAX
    );
    assert!(
        DEMON_SPEED_FACTOR >= DEMON_SPEED_FACTOR_MIN
            && DEMON_SPEED_FACTOR <= DEMON_SPEED_FACTOR_MAX
    );
    assert!(
        DEMON_LUNGE_BOOST >= DEMON_LUNGE_BOOST_MIN && DEMON_LUNGE_BOOST <= DEMON_LUNGE_BOOST_MAX
    );
    assert!(WAVE_SIZE_DEFAULT as f32 >= WAVE_SIZE_MIN && WAVE_SIZE_DEFAULT as f32 <= WAVE_SIZE_MAX);
    assert!(WAVE_EVERY_DEFAULT >= WAVE_EVERY_MIN && WAVE_EVERY_DEFAULT <= WAVE_EVERY_MAX);
    assert!(WAVE_LEN_DEFAULT as f32 >= WAVE_LEN_MIN && WAVE_LEN_DEFAULT as f32 <= WAVE_LEN_MAX);
};

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
#[require(WarpOrigin)]
pub struct Demon;

/// Сколько тиков между проходами acquisition одного демона: срезов столько же,
/// на тике работает один (`tick % ACQUIRE_SLICE_TICKS == S`). Агро может
/// запоздать на K−1 тик — на 30x это сотые доли сим-секунды, невидимо
/// (фаза 6 плана ×10).
pub const ACQUIRE_SLICE_TICKS: u64 = 4;

/// Срез acquisition демона: `PawnId % ACQUIRE_SLICE_TICKS`, ставится в
/// `spawn_demon` и живёт на демоне до конца. Маркеров K, взаимоисключающих
/// по построению (срез пишет один сайт — вставка маркера из
/// [`crate::slices`]), и срезная система фильтруется своим: на тике `t`
/// работает система `t % K` и обходит только свою четверть блуждающих.
/// Const-generic, а не значение в одном компоненте, по той же причине, что у
/// [`crate::human::lod::FarSlice`] — фильтр «равен текущему тику» не
/// архетипен.
///
/// Под тумблером детерминизма срезов не существует — там acquisition идёт
/// целиком каждый тик ([`crate::demon::behavior::acquire_targets`]); маркер в
/// детерминированном прогоне остаётся, но никакая система его не читает.
#[derive(Component, Default)]
pub struct DemonSlice<const S: u8>;

crate::slices::slice_markers! {
    DemonSlice,
    DemonSliceSet,
    insert_slice,
    ACQUIRE_SLICE_TICKS,
    [0, 1, 2, 3],
}

/// Точка, от которой демон блуждает «наоборот» — `demon::systems::pick_wander_targets`
/// строит вектор `away` от неё. С 2026-11-29 любой демон — и из фона, и из
/// волны (`demon::horde`) — несёт [`PortalPos`](crate::portal::PortalPos):
/// оба источника стоят на портале, и вся стая расходится от него. Позиция
/// происхождения на жизнь демона: после блуждания она не переставляется.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
pub struct WarpOrigin(pub Vec2);

/// Стейт-машина демона: Wander / Chase / Devour — эксклюзивные теги.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
pub struct DemonWanderTag;
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
pub struct DemonChaseTag;

#[derive(Component, Reflect, Default)]
#[reflect(Component)]
pub struct DemonDevourTag;

/// Цель погони. Компонент есть ⇔ демон кого-то гонит: ставится в `acquire_targets`
/// вместе с `DemonChaseTag`, снимается вместе с ним в `back_to_wander` и в
/// `on_demon_caught_human`. `Default` намеренно нет — «цели по умолчанию» не бывает,
/// её отсутствие выражается отсутствием компонента, а не битым `Entity`.
#[derive(Component, Reflect)]
#[reflect(Component)]
pub struct ChaseTarget(pub Entity);

/// Финальный бросок: демон идёт напрямую на текущую позицию жертвы, минуя
/// тайловый путь, и с надбавкой к скорости (`DemonStyle::lunge`). Ставится и
/// снимается в `chase`; movepath-гизмо по нему рисует стрелку прямо в цель,
/// а не по остаткам старого пути.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
pub struct DemonLungeTag;

/// Троттлинг перепрокладки пути во время погони.
#[derive(Component, Reflect)]
#[reflect(Component)]
pub struct ChaseRepath(pub Timer);

impl Default for ChaseRepath {
    fn default() -> Self {
        Self(Timer::from_seconds(
            DEMON_CHASE_REPATH,
            TimerMode::Repeating,
        ))
    }
}

/// Сколько перепрокладок подряд не дали пути к текущей жертве. Растёт на
/// каждой заявке, поданной после отказа поиска (`PathfindingError`), на
/// каждой, которую не удалось подать вовсе, и на каждой, поданной стоя без
/// пути к собственному тайлу: тайловый путь ближе не подведёт, а броска нет —
/// жертва вне сетки. Удачный путь счёт обнуляет. Пока путь есть, демон идёт
/// по нему и счёт ничего не решает — цель признаётся недостижимой
/// (`ChaseAction::Unreachable`), только когда идти не по чему.
#[derive(Component, Reflect, Default)]
#[reflect(Component)]
pub struct ChaseMisses(pub u8);

/// Из чего состоит погоня: набор снимается **целиком** на любом выходе из
/// Chase — и в блуждание (`back_to_wander`), и в Devour (обсервер убийства).
/// Одно имя вместо двух списков: новая компонента погони дописывается сюда, и
/// оба выхода узнают о ней сами.
///
/// Заявки и таска поиска здесь нет намеренно — они принадлежат движению, и
/// снимать их вправе только тот выход, который заодно паркует `Movable`
/// (см. `demon::behavior::on_demon_caught_human`).
pub type ChaseComponents = (
    DemonChaseTag,
    ChaseTarget,
    ChaseRepath,
    ChaseMisses,
    DemonLungeTag,
);

/// Метка «добыча недостижима» на человеке: до тика `until` его не берут в
/// погоню — ни захват, ни поиск замены (`demon::behavior`). Ставит её демон,
/// чьи перепрокладки к этой жертве кончились отказом поиска: без памяти он
/// брал ту же жертву не позже чем через K тиков (захват — чистая дистанция), и
/// погоня превращалась в дрожание на месте.
///
/// Метка — о МЕСТЕ жертвы: `at` — точка, где её признали недостижимой. Пока
/// человек стоит там, метка верна; ушёл дальше [`CHASE_BAN_RADIUS`] — мог
/// выйти туда, куда путь есть, и `lift_chase_bans` снимает метку раньше срока.
/// Двух сравнений на метку за тик вместо запроса к мешу: в шторме меток
/// тысячи, а на 30× проход идёт почти две тысячи раз в секунду.
#[derive(Component, Reflect)]
#[reflect(Component)]
pub struct ChaseBan {
    pub until: u64,
    pub at: Vec2,
}

/// Срок метки «добыча недостижима», тиков: 15 с при 64 Гц фикс-шага.
pub const CHASE_BAN_TICKS: u64 = 960;
/// Насколько жертве разрешено сместиться от места метки, м: один тайл сетки.
pub const CHASE_BAN_RADIUS: f32 = 2.0;

/// Пауза «пожирания» над трупом.
///
/// Дефолт — только нижняя граница `DEMON_DEVOUR_PAUSE`: живой таймер собирает
/// `on_demon_caught_human`, разыгрывая длительность по всему диапазону из
/// личного потока демона.
#[derive(Component, Reflect)]
#[reflect(Component)]
pub struct DevourUntil(pub Timer);

impl Default for DevourUntil {
    fn default() -> Self {
        Self(Timer::from_seconds(DEMON_DEVOUR_PAUSE.0, TimerMode::Once))
    }
}

/// Демон догнал человека: жертва умирает, демон переходит в Devour.
#[derive(Event, Debug)]
pub struct DemonCaughtHumanEvent {
    pub demon: Entity,
    pub human: Entity,
}

/// Настройки демонов, крутятся ползунками панели Demon и сохраняются между
/// запусками. Отдельно от `DemonSpawner`: тот — состояние мира и сбрасывается
/// на рестарте и смене города, а это — выбор пользователя, который рестарт
/// переживает.
///
/// Поля закрыты: читаются аксессорами, пишутся сеттерами, и оба проводят
/// значение через шкалу ручки ([`Scale`](crate::prefs::Scale)). Файл
/// настроек и запись по BRP пишут поле напрямую и могут принести что угодно —
/// читатель (спавнер, волна, панель) получает значение внутри шкалы.
#[derive(Resource, Reflect, SettingsGroup, Clone, Copy, PartialEq, Debug)]
#[reflect(Resource, SettingsGroup, Default)]
#[settings_group(group = "demon")]
pub struct DemonStyle {
    /// Потолок числа демонов; дойдя до него, спавнер молчит. Понижение уже
    /// вышедших демонов не убирает — оно видно только после рестарта.
    cap: usize,
    /// Секунды между демонами после стартового залпа.
    interval: f32,
    /// Множитель к `DEMON_SPEED`, 1.0…2.0. Пишется в `Movable::speed` при
    /// спавне, а уже вышедшим демонам его раздаёт `sync_demon_speed`.
    speed: f32,
    /// Надбавка к скорости на время броска (`DemonLungeTag`), 0.0…1.0.
    /// В `Movable::speed` не попадает: бросок двигает `SimPosition` сам,
    /// мимо `move_moving_entities`, и множитель нужен только там.
    lunge: f32,
}

impl Default for DemonStyle {
    fn default() -> Self {
        Self {
            cap: DEMON_CAP,
            interval: DEMON_SPAWN_INTERVAL,
            speed: DEMON_SPEED_FACTOR,
            lunge: DEMON_LUNGE_BOOST,
        }
    }
}

impl DemonStyle {
    /// Ноль легитимен — спавн выключен.
    const CAP_SCALE: Scale = Scale::count(DEMON_CAP_MIN, DEMON_CAP_MAX);
    const INTERVAL_SCALE: Scale = Scale::new(
        DEMON_SPAWN_INTERVAL_MIN,
        DEMON_SPAWN_INTERVAL_MAX,
        DEMON_SPAWN_INTERVAL,
    );
    const SPEED_SCALE: Scale = Scale::new(
        DEMON_SPEED_FACTOR_MIN,
        DEMON_SPEED_FACTOR_MAX,
        DEMON_SPEED_FACTOR,
    );
    const LUNGE_SCALE: Scale = Scale::new(
        DEMON_LUNGE_BOOST_MIN,
        DEMON_LUNGE_BOOST_MAX,
        DEMON_LUNGE_BOOST,
    );

    /// Потолок числа демонов. Сверху подрезан: неограниченный кап (запись по
    /// BRP) заселяет мир до исчерпания ресурсов.
    pub fn cap(&self) -> usize {
        Self::CAP_SCALE.fit_count(self.cap)
    }

    pub fn set_cap(&mut self, cap: usize) {
        self.cap = Self::CAP_SCALE.fit_count(cap);
    }

    /// Период таймера спавнера, секунды. Отрицательный или нечисловой
    /// паникует в `Duration::from_secs_f32` на первом тике спавнера.
    pub fn interval(&self) -> f32 {
        Self::INTERVAL_SCALE.fit(self.interval)
    }

    pub fn set_interval(&mut self, interval: f32) {
        self.interval = Self::INTERVAL_SCALE.fit(interval);
    }

    /// Множитель к `DEMON_SPEED`.
    pub fn speed(&self) -> f32 {
        Self::SPEED_SCALE.fit(self.speed)
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.speed = Self::SPEED_SCALE.fit(speed);
    }

    /// Надбавка к скорости на время броска.
    pub fn lunge(&self) -> f32 {
        Self::LUNGE_SCALE.fit(self.lunge)
    }

    pub fn set_lunge(&mut self, lunge: f32) {
        self.lunge = Self::LUNGE_SCALE.fit(lunge);
    }
}

/// Границы ползунков панели Demon секции орды (`demon::horde`).
pub const WAVE_SIZE_MIN: f32 = 0.0;
pub const WAVE_SIZE_MAX: f32 = 2000.0;
pub const WAVE_SIZE_STEP: f32 = 10.0;
pub const WAVE_EVERY_MIN: f32 = 1.0;
pub const WAVE_EVERY_MAX: f32 = 600.0;
pub const WAVE_EVERY_STEP: f32 = 5.0;
pub const WAVE_LEN_MIN: f32 = 1.0;
pub const WAVE_LEN_MAX: f32 = 200.0;
pub const WAVE_LEN_STEP: f32 = 1.0;

/// Размер и ритм волн орды; расписание и выпуск — `demon::horde`.
/// Отдельно от [`DemonStyle`] по той же причине, что и все стили: это выбор
/// пользователя, пережающий рестарт, тогда как `HordeSchedule` — состояние
/// мира. `wave_size == 0` выключает волны вовсе — фон-only, сегодняшний мир.
///
/// Поля закрыты и читаются через шкалу ручки — как у [`DemonStyle`].
#[derive(Resource, Reflect, SettingsGroup, Clone, Copy, PartialEq, Debug)]
#[reflect(Resource, SettingsGroup, Default)]
#[settings_group(group = "horde")]
pub struct HordeStyle {
    /// Демонов в одной волне. Ноль — волн нет.
    wave_size: usize,
    /// Секунды затишья между волнами (с разбросом — см. `WAVE_LULL_JITTER`).
    wave_every: f32,
    /// Порция выпуска за тик: волна выходит не одним залпом команд, а
    /// разливается по `wave_len` демонов за тик.
    wave_len: usize,
}

/// Дефолтные числа — выбор фазы 4 плана ×10
/// (`docs/population-x10-plan.md`): волна 150 каждые ~полторы минуты
/// заметна на фоне быстрого фонового заполнения, но сама по себе не
/// опустошает кап.
pub const WAVE_SIZE_DEFAULT: usize = 150;
pub const WAVE_EVERY_DEFAULT: f32 = 90.0;
pub const WAVE_LEN_DEFAULT: usize = 30;

impl Default for HordeStyle {
    fn default() -> Self {
        Self {
            wave_size: WAVE_SIZE_DEFAULT,
            wave_every: WAVE_EVERY_DEFAULT,
            wave_len: WAVE_LEN_DEFAULT,
        }
    }
}

impl HordeStyle {
    /// Ноль легитимен — волны выключены.
    const WAVE_SIZE_SCALE: Scale = Scale::count(WAVE_SIZE_MIN, WAVE_SIZE_MAX);
    const WAVE_EVERY_SCALE: Scale = Scale::new(WAVE_EVERY_MIN, WAVE_EVERY_MAX, WAVE_EVERY_DEFAULT);
    const WAVE_LEN_SCALE: Scale = Scale::count(WAVE_LEN_MIN, WAVE_LEN_MAX);

    /// Группа из трёх значений — теми же сеттерами, что пишут ручки панели.
    pub fn new(wave_size: usize, wave_every: f32, wave_len: usize) -> Self {
        let mut style = Self::default();
        style.set_wave_size(wave_size);
        style.set_wave_every(wave_every);
        style.set_wave_len(wave_len);
        style
    }

    /// Демонов в волне. Ноль — волн нет. Сверху подрезан: волна
    /// разыгрывается целиком и усекается до свободного места лишь после, а
    /// значение за пределами `isize` падает на `Vec::with_capacity`, меньшее
    /// держит навмеш под чтением триллионами попыток разброса.
    pub fn wave_size(&self) -> usize {
        Self::WAVE_SIZE_SCALE.fit_count(self.wave_size)
    }

    pub fn set_wave_size(&mut self, wave_size: usize) {
        self.wave_size = Self::WAVE_SIZE_SCALE.fit_count(wave_size);
    }

    /// Секунды затишья между волнами. Отрицательное или нечисловое через
    /// `as u64` даёт ноль тиков — волну на каждом тике.
    pub fn wave_every(&self) -> f32 {
        Self::WAVE_EVERY_SCALE.fit(self.wave_every)
    }

    pub fn set_wave_every(&mut self, wave_every: f32) {
        self.wave_every = Self::WAVE_EVERY_SCALE.fit(wave_every);
    }

    /// Порция выпуска за тик.
    pub fn wave_len(&self) -> usize {
        Self::WAVE_LEN_SCALE.fit_count(self.wave_len)
    }

    pub fn set_wave_len(&mut self, wave_len: usize) {
        self.wave_len = Self::WAVE_LEN_SCALE.fit_count(wave_len);
    }
}

/// Спавнер демонов: стартовый залп, затем по таймеру до капа.
///
/// Состояние мира, а не настройка: `WorldStarted` пересобирает его целиком
/// (`demon::on_world_started`). В реестре типов — ради живого осмотра по BRP,
/// рядом с остальным состоянием прогона (`Telemetry`, `SimTick`, `TickDebt`).
/// Регистрация даёт и запись: правка `spawned` руками по BRP раздаст уже
/// выданные `PawnId` второй раз, а на их уникальности стоят и поток ГПСЧ
/// пешки, и ключ очереди диспетчера.
#[derive(Resource, Reflect)]
#[reflect(Resource)]
pub struct DemonSpawner {
    pub timer: Timer,
    pub spawned: usize,
    pub initial_burst_done: bool,
}

impl Default for DemonSpawner {
    fn default() -> Self {
        Self {
            timer: Timer::from_seconds(DEMON_SPAWN_INTERVAL, TimerMode::Repeating),
            spawned: 0,
            initial_burst_done: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Контроль к таблице мусора в `prefs`: честное значение — дефолт —
    /// проходит через аксессоры без изменений.
    #[test]
    fn defaults_read_as_themselves() {
        let demon = DemonStyle::default();
        assert_eq!(demon.cap(), DEMON_CAP);
        assert_eq!(demon.interval(), DEMON_SPAWN_INTERVAL);
        assert_eq!(demon.speed(), DEMON_SPEED_FACTOR);
        assert_eq!(demon.lunge(), DEMON_LUNGE_BOOST);

        let horde = HordeStyle::default();
        assert_eq!(horde.wave_size(), WAVE_SIZE_DEFAULT);
        assert_eq!(horde.wave_every(), WAVE_EVERY_DEFAULT);
        assert_eq!(horde.wave_len(), WAVE_LEN_DEFAULT);
    }
}
