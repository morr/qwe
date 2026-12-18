//! Диагностика pathfinding (порт `zxc/src/diagnostics.rs`): сколько тасков в
//! полёте и сколько миллисекунд занимает поиск пути.

use bevy::diagnostic::{
    Diagnostic, DiagnosticPath, Diagnostics, EntityCountDiagnosticsPlugin, RegisterDiagnostic,
};
use bevy::prelude::*;

use crate::movement::{PathfindingRequest, PathfindingTask};

/// Сколько pathfinding-тасков сейчас в полёте. Значение производное — считается
/// по живым компонентам, а не счётчиком, который надо синхронно уменьшать
/// внутри самой future.
pub const PATHFINDING_IN_FLIGHT: DiagnosticPath =
    DiagnosticPath::const_new("pathfinding/in_flight");

/// Сколько запросов ждёт в очереди диспетчера (ещё не превратились в таски).
pub const PATHFINDING_QUEUED: DiagnosticPath = DiagnosticPath::const_new("pathfinding/queued");

/// Сколько миллисекунд занял поиск пути (замер внутри async-блока).
pub const PATHFINDING_DURATION_MS: DiagnosticPath =
    DiagnosticPath::const_new("pathfinding/duration_ms");

/// Сколько ответов поиска снято за кадр и сколько из них без пути. Сеточный
/// поиск промахивается редко (цель заранее просеяна `find_passable_tile_near`),
/// а полигональный — всякий раз, когда цель или сама пешка оказались внутри
/// препятствия, раздутого радиусом агента. Отказ означает `PathfindingError`,
/// то есть стоящую пешку, так что цена выбранной семантики должна быть видна
/// числом, а не на глаз.
///
/// Записываются именно два счётчика, а не готовая доля: доля, посчитанная в
/// кадре и усреднённая по кадрам, считает кадры, а не ответы — кадр с одним
/// ответом (и потому ровно 0 % или ровно 100 %) весит в среднем столько же,
/// сколько кадр с сотней. И, хуже того, замер писался только в кадрах с
/// ответами: стоило потоку иссякнуть — пауза, зум за `CITY_ZOOM`,
/// упёршийся в лимит полимеш — как история переставала обновляться и на панели
/// навсегда оставалось последнее значение. Отношение средних по двум историям
/// одинаковой длины (обе пишутся каждый кадр, в том числе нулями) — это отказы
/// на ответы за окно истории, и оно сходит к нулю, когда ответов нет.
pub const PATHFINDING_ANSWERED: DiagnosticPath = DiagnosticPath::const_new("pathfinding/answered");
pub const PATHFINDING_FAILED: DiagnosticPath = DiagnosticPath::const_new("pathfinding/failed");

/// Сколько отказов — того класса, что чинится геометрией, а не поведением:
/// оба конца запроса сели на полигональный меш, а лежат в разных компонентах
/// связности — проход, который сетка держит и меш нет
/// (`PolymeshMiss::ComponentsApart`). Прочие отказы — конец целиком под
/// раздутым контуром — поведение лечит само, новой целью.
///
/// Третья история тех же прогонов, что и две выше: пишется тем же `Drop`,
/// нулями в том числе.
pub const PATHFINDING_FAILED_APART: DiagnosticPath =
    DiagnosticPath::const_new("pathfinding/failed_apart");

/// Длительность систем симуляции, мс на один тик `FixedUpdate`. На высоких
/// скоростях тиков в секунду становится в разы больше (64 × time_scale), и
/// главный поток упирается именно в эту сумму — без разреза по системам
/// «тормозит на 15x» не диагностируется.
pub const SIM_PANIC_MS: DiagnosticPath = DiagnosticPath::const_new("sim/panic_ms");
pub const SIM_FLEE_MS: DiagnosticPath = DiagnosticPath::const_new("sim/flee_ms");
pub const SIM_CHASE_MS: DiagnosticPath = DiagnosticPath::const_new("sim/chase_ms");
pub const SIM_MOVE_MS: DiagnosticPath = DiagnosticPath::const_new("sim/move_ms");
pub const SIM_ACQUIRE_MS: DiagnosticPath = DiagnosticPath::const_new("sim/acquire_ms");
pub const SIM_SPAWNER_MS: DiagnosticPath = DiagnosticPath::const_new("sim/spawner_ms");
/// Расписание и выпуск волн орды (`demon/horde.rs`) — вторая половина стадии
/// `Spawner`; в сегменте пробы она не отделяется от фона, этим замером — да.
pub const SIM_HORDE_MS: DiagnosticPath = DiagnosticPath::const_new("sim/horde_ms");
pub const SIM_SOULS_MS: DiagnosticPath = DiagnosticPath::const_new("sim/souls_ms");
pub const SIM_ESCAPE_MS: DiagnosticPath = DiagnosticPath::const_new("sim/escape_ms");
/// Расталкивание меряется на **прогон**, а не на тик: оно гейтится «не чаще
/// раза в кадр» (`movement/separation/`), так что прогонов ~60 в секунду
/// против ~64 × time_scale тиков у остальных `sim/*_ms`.
pub const SIM_SEPARATION_MS: DiagnosticPath = DiagnosticPath::const_new("sim/separation_ms");
/// Дальние срезы (`human/lod.rs`): одна копия из восьми активна на каждом
/// тике, так что это цена среза — восьмой доли населения, шагнувшей сразу
/// `dt = K тиков`.
pub const SIM_FAR_MS: DiagnosticPath = DiagnosticPath::const_new("sim/far_ms");

/// Сглаженная цена **всего** тика — то, чем регулятор скорости объясняет своё
/// решение (`sim_time::SimLoad`). Сумма `sim/*_ms` выше её не заменяет: она
/// разрезана по системам и покрывает не весь `FixedUpdate`, а посильная
/// скорость считается ровно из этого числа.
pub const SIM_TICK_MS: DiagnosticPath = DiagnosticPath::const_new("sim/tick_ms");

/// Сколько из тика главный поток простоял, ожидая чужую работу (`block_on` над
/// поиском пути). Учитывается **отдельно** от `sim/tick_ms`: работа от скорости
/// не зависит, а ожидание зависит прямо — срок ответа отмерен в тиках, значит
/// на быстрых тиках пулу достаётся меньше реального времени.
pub const SIM_WAIT_MS: DiagnosticPath = DiagnosticPath::const_new("sim/wait_ms");

/// Пиковое ожидание на шаг (`sim_time::SimLoad::wait_peak_ms`) — то, по чему
/// на самом деле держится потолок конвейера: по среднему `sim/wait_ms` всплеск
/// размывается раньше, чем регулятор успевает ответить.
pub const SIM_WAIT_PEAK_MS: DiagnosticPath = DiagnosticPath::const_new("sim/wait_peak_ms");

/// Разрез цены тика по подсистемам: короткое имя для строки лога и путь
/// диагностики каждой системы, замеряемой `SimMeasure`-ом. Реестр один —
/// `GameDiagnosticsPlugin` регистрирует по нему все, репортёр спайков
/// (`sim_time::report_tick_spike`) печатает по нему последнее значение каждой
/// и дописывает «rest» — то, чем системы не покрыто. Части без истории в
/// строке нет: эту систему её гейт пропустил на тике спайка. Порядок —
/// порядок строки в логе.
pub const SPIKE_PARTS: &[(&str, &DiagnosticPath)] = &[
    ("acq", &SIM_ACQUIRE_MS),
    ("spwn", &SIM_SPAWNER_MS),
    ("wave", &SIM_HORDE_MS),
    ("pan", &SIM_PANIC_MS),
    ("flee", &SIM_FLEE_MS),
    ("far", &SIM_FAR_MS),
    ("esc", &SIM_ESCAPE_MS),
    ("chas", &SIM_CHASE_MS),
    ("soul", &SIM_SOULS_MS),
    ("move", &SIM_MOVE_MS),
    ("sep", &SIM_SEPARATION_MS),
];

/// Записать длительность системы, начавшейся в `started`.
pub fn measure_ms(
    diagnostics: &mut Diagnostics,
    path: &DiagnosticPath,
    started: std::time::Instant,
) {
    diagnostics.add_measurement(path, || started.elapsed().as_secs_f64() * 1000.0);
}

/// Страж замера системы: создаётся в начале системы со своим именем
/// диагностики, в `Drop` пишет прошедшее через [`measure_ms`]. Замеряемый
/// интервал — от входа в систему до её конца, включая ранние выходы: новый
/// `return` меряется сам, без ручной пары «`Instant::now()` наверху,
/// `measure_ms` перед каждым выходом», где возврат выше замера молча терял
/// диагностику.
///
/// Путь берётся по значению (`Cow::Borrowed` внутри, клон без аллокации):
/// `&SIM_*_MS` — временная от консты, до `'static` она не промоутится.
///
/// Держать до конца системы: `let _measure = SimMeasure::new(..)` — имя с
/// `_` обязательно (`let _ = ..` уронил бы страж сразу).
pub struct SimMeasure<'a, 'w, 's> {
    diagnostics: &'a mut Diagnostics<'w, 's>,
    path: DiagnosticPath,
    started: std::time::Instant,
}

impl<'a, 'w, 's> SimMeasure<'a, 'w, 's> {
    pub fn new(diagnostics: &'a mut Diagnostics<'w, 's>, path: &DiagnosticPath) -> Self {
        Self {
            diagnostics,
            path: path.clone(),
            started: std::time::Instant::now(),
        }
    }
}

impl Drop for SimMeasure<'_, '_, '_> {
    fn drop(&mut self) {
        measure_ms(self.diagnostics, &self.path, self.started);
    }
}

pub struct GameDiagnosticsPlugin;

impl Plugin for GameDiagnosticsPlugin {
    fn build(&self, app: &mut App) {
        app.register_diagnostic(
            Diagnostic::new(PATHFINDING_IN_FLIGHT)
                .with_suffix(" tasks")
                .with_max_history_length(1),
        )
        .register_diagnostic(
            Diagnostic::new(PATHFINDING_QUEUED)
                .with_suffix(" requests")
                .with_max_history_length(1),
        )
        .register_diagnostic(Diagnostic::new(PATHFINDING_DURATION_MS).with_suffix(" ms"))
        .register_diagnostic(Diagnostic::new(PATHFINDING_ANSWERED).with_suffix(" answers"))
        .register_diagnostic(Diagnostic::new(PATHFINDING_FAILED).with_suffix(" failures"))
        .register_diagnostic(Diagnostic::new(PATHFINDING_FAILED_APART).with_suffix(" apart"))
        .register_diagnostic(Diagnostic::new(SIM_TICK_MS).with_suffix(" ms"))
        .register_diagnostic(Diagnostic::new(SIM_WAIT_MS).with_suffix(" ms"))
        .register_diagnostic(Diagnostic::new(SIM_WAIT_PEAK_MS).with_suffix(" ms"))
        .add_plugins(EntityCountDiagnosticsPlugin::default())
        .add_systems(Update, measure_pathfinding_in_flight);
        // подсистемы тика — циклом по реестру: путь и короткое имя в одном
        // месте, у разреза спайк-тика и регистрации один перечень
        for (_, path) in SPIKE_PARTS {
            app.register_diagnostic(Diagnostic::new((*path).clone()).with_suffix(" ms"));
        }
    }
}

fn measure_pathfinding_in_flight(
    mut diagnostics: Diagnostics,
    tasks: Query<&PathfindingTask>,
    // выданная заявка остаётся на сущности до приёмки (живой диспетчер ставит
    // таск поверх неё), так что «в очереди» — это заявка без таска
    requests: Query<&PathfindingRequest, Without<PathfindingTask>>,
) {
    let in_flight = tasks.iter().count();
    diagnostics.add_measurement(&PATHFINDING_IN_FLIGHT, || in_flight as f64);
    let queued = requests.iter().count();
    diagnostics.add_measurement(&PATHFINDING_QUEUED, || queued as f64);
}
