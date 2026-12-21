//! Флаги запуска: переменные окружения, которые приложение читает на старте,
//! — одной таблицей.
//!
//! Часть флагов обязана сработать до сборки `DefaultPlugins` (`main.rs`), так
//! что ресурс не годится: таблица статическая и без Bevy. Строка таблицы —
//! [`Flag`] со своим типом значения либо [`Switch`]; список `ALL` собирает их
//! все, и перечень для человека (`.agents/live-app-project.md`) тест держит
//! равным таблице.
//!
//! Окружение читается один раз — при старте, [`read_all`] первой строкой
//! `main`; стенд без `main` читает строку при первом обращении к ней. Отказ
//! один на всю таблицу: **значение, которое не читается как то, что нужно
//! флагу, валит запуск и называет флаг и само значение** —
//! `QWE_PERF_POP is not a whole number: "2O"`. Переключатель значения не
//! читает и отказать не может; отсутствующий флаг — не отказ, он читается как
//! `None`, и признак работает как без флага.
//!
//! Отказ обязан случаться на старте, а не там, где значение впервые
//! понадобится: `QWE_POLYMESH_CHUNK_M` читает фоновая постройка меша, и
//! паника в её задаче утонула бы без слова.

use std::ffi::OsStr;
use std::fmt;
use std::sync::OnceLock;

/// Размер в логических px: ширина и высота.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

/// Тип значения: как текст окружения читается в значение и как отказ его
/// называет.
#[derive(Clone, Copy)]
struct Kind<T> {
    expected: &'static str,
    /// `None` — текст не читается как значение этого типа.
    parse: fn(&str) -> Option<T>,
}

const COUNT: Kind<usize> = Kind {
    expected: "a whole number",
    parse: |text| text.parse().ok(),
};

const MILLISECONDS: Kind<f32> = Kind {
    expected: "a number",
    // `nan` и `inf` разбираются как f32 без ошибки, а порог из них не
    // срабатывает никогда: замер включён и молчит
    parse: |text| text.parse::<f32>().ok().filter(|ms| ms.is_finite()),
};

const METERS: Kind<f32> = Kind {
    expected: "a length in metres",
    parse: |text| {
        text.parse::<f32>()
            .ok()
            .filter(|meters| meters.is_finite() && *meters > 0.0)
    },
};

const PORT: Kind<u16> = Kind {
    expected: "a port number",
    parse: |text| text.parse().ok(),
};

const SIZE: Kind<Size> = Kind {
    expected: "WxH",
    parse: |text| {
        text.split_once('x').and_then(|(w, h)| {
            Some(Size {
                width: w.parse().ok()?,
                height: h.parse().ok()?,
            })
        })
    },
};

/// `BRP_PORT=<порт>` — порт удалённого протокола; без флага — дефолтный. Порт
/// в окружении задаёт агент, чтобы его экземпляр не дрался за порт с окном
/// пользователя; занятость проверяет `dev::brp_port`.
pub static BRP_PORT: Flag<u16> = Flag::new("BRP_PORT", PORT);

/// `QWE_AGENT=1` — витрину (`examples/demos/*`) запустил агент: по ней
/// `ui::AgentBadgePlugin` ставит метку в углу окна. Переменную ставит строка
/// запуска витрины — порта у той нет, и игре она не нужна: её запуск агент
/// помечает `BRP_PORT`.
pub static AGENT_LAUNCH: Switch = Switch::new("QWE_AGENT");

/// `QWE_PERF_NOVSYNC=1` — окно без vsync (`dev::perf_present_mode`).
pub static NO_VSYNC: Switch = Switch::new("QWE_PERF_NOVSYNC");

/// `QWE_PERF_WINDOW=WxH` — логический размер окна при запуске, чтобы сравнить
/// один и тот же кадр между прогонами (`dev::perf_window_resolution`); без
/// флага — 1920 × 1080.
pub static WINDOW: Flag<Size> = Flag::new("QWE_PERF_WINDOW", SIZE);

/// `QWE_PERF_GPU_CUT=1` — GPU-разрез кадра (`gpu_cut.rs`).
pub static GPU_CUT: Switch = Switch::new("QWE_PERF_GPU_CUT");

/// `QWE_PERF_NOAPPNAP=1` — macOS не укладывает процесс в App Nap
/// (`dev::no_app_nap`).
pub static NO_APP_NAP: Switch = Switch::new("QWE_PERF_NOAPPNAP");

/// `QWE_PERF_POP=<n>` — `n` людей вместо штатной популяции: цена спрайтов.
pub static POP: Flag<usize> = Flag::new("QWE_PERF_POP", COUNT);

/// `QWE_PERF_RENDER_DIAG=1` — CPU-время пассов рендера в логе диагностики.
pub static RENDER_DIAG: Switch = Switch::new("QWE_PERF_RENDER_DIAG");

/// `QWE_PERF_GPU_SPIKES=<ms>` — кадр дороже порога печатает `gpu spike:`.
pub static GPU_SPIKES: Flag<f32> = Flag::new("QWE_PERF_GPU_SPIKES", MILLISECONDS);

/// `QWE_PERF_FRAME_SPIKES=<ms>` — кадр длиннее порога печатает
/// `frame spike:`, и тот же порог заводит репортёр тик-спайков
/// (`sim_time::TickSpikeThreshold`).
pub static FRAME_SPIKES: Flag<f32> = Flag::new("QWE_PERF_FRAME_SPIKES", MILLISECONDS);

/// `QWE_PERF_PHASE_SPIKES=<ms>` — кадр длиннее порога раскладывается на стены
/// фаз (`frame_phases.rs`).
pub static PHASE_SPIKES: Flag<f32> = Flag::new("QWE_PERF_PHASE_SPIKES", MILLISECONDS);

/// `QWE_POLYMESH_CHUNK_M=<м>` — сторона чанка полимеша для офлайн-прогонов
/// (`polymesh::chunk_grid`); без флага — `POLYMESH_CHUNK_TARGET_METERS`.
pub static CHUNK_METERS: Flag<f32> = Flag::new("QWE_POLYMESH_CHUNK_M", METERS);

/// Вся таблица: по ней [`read_all`] читает окружение, а тест отказа идёт по
/// каждой строке — флаг, не внесённый сюда, тестом не покрыт.
static ALL: &[&dyn Row] = &[
    &BRP_PORT,
    &AGENT_LAUNCH,
    &NO_VSYNC,
    &WINDOW,
    &GPU_CUT,
    &NO_APP_NAP,
    &POP,
    &RENDER_DIAG,
    &GPU_SPIKES,
    &FRAME_SPIKES,
    &PHASE_SPIKES,
    &CHUNK_METERS,
];

/// Отказ: какое значение у какого флага не прочиталось.
#[derive(Debug, PartialEq, Eq)]
struct Refusal {
    flag: &'static str,
    expected: &'static str,
    text: String,
}

impl fmt::Display for Refusal {
    /// `QWE_PERF_POP is not a whole number: "2O"`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} is not {}: {:?}", self.flag, self.expected, self.text)
    }
}

/// Строка таблицы со значением: текст окружения читается в `T`.
pub struct Flag<T> {
    name: &'static str,
    kind: Kind<T>,
    /// Прочитанное значение: `None` — флага нет в окружении. Окружение
    /// читается один раз.
    value: OnceLock<Option<T>>,
}

impl<T> Flag<T> {
    const fn new(name: &'static str, kind: Kind<T>) -> Self {
        Self {
            name,
            kind,
            value: OnceLock::new(),
        }
    }

    /// Значение флага; `None` — флага нет в окружении. Неразборчивое значение
    /// — паника с именем флага и самим значением.
    pub fn get(&self) -> Option<&T> {
        self.value
            .get_or_init(|| {
                self.resolve(std::env::var_os(self.name).as_deref())
                    .unwrap_or_else(|refusal| panic!("{refusal}"))
            })
            .as_ref()
    }

    /// Стоит ли флаг в окружении — значение при этом тоже читается.
    pub fn is_set(&self) -> bool {
        self.get().is_some()
    }

    /// Текст окружения → значение строки: `Ok(None)` — флага нет, `Err` —
    /// значение не читается. Значение не в UTF-8 читается с заменами — это
    /// мусор, который отказ назовёт, а не отсутствие флага.
    fn resolve<R: AsRef<OsStr> + ?Sized>(&self, raw: Option<&R>) -> Result<Option<T>, Refusal> {
        let Some(raw) = raw else {
            return Ok(None);
        };
        let text = raw.as_ref().to_string_lossy();
        (self.kind.parse)(&text).map(Some).ok_or_else(|| Refusal {
            flag: self.name,
            expected: self.kind.expected,
            text: text.into_owned(),
        })
    }
}

/// Переключатель: стоит флаг в окружении или нет. Значение не читается —
/// годится любое, и пустое тоже.
pub struct Switch {
    name: &'static str,
    set: OnceLock<bool>,
}

impl Switch {
    const fn new(name: &'static str) -> Self {
        Self {
            name,
            set: OnceLock::new(),
        }
    }

    /// Стоит ли флаг в окружении.
    pub fn is_set(&self) -> bool {
        *self
            .set
            .get_or_init(|| std::env::var_os(self.name).is_some())
    }
}

/// Строка таблицы без типа значения — так все строки умещаются в один список.
trait Row: Sync {
    /// Читает окружение, если строка ещё не читала.
    fn read(&self);

    /// Имя переменной.
    #[cfg(test)]
    fn name(&self) -> &'static str;

    /// Разбирает `text` как значение строки, ничего не запоминая: `Err` —
    /// отказ, каким его дал бы запуск.
    #[cfg(test)]
    fn check(&self, text: &str) -> Result<(), Refusal>;
}

impl<T: Send + Sync> Row for Flag<T> {
    fn read(&self) {
        let _ = self.get();
    }

    #[cfg(test)]
    fn name(&self) -> &'static str {
        self.name
    }

    #[cfg(test)]
    fn check(&self, text: &str) -> Result<(), Refusal> {
        self.resolve(Some(text)).map(|_| ())
    }
}

impl Row for Switch {
    fn read(&self) {
        let _ = self.is_set();
    }

    #[cfg(test)]
    fn name(&self) -> &'static str {
        self.name
    }

    #[cfg(test)]
    fn check(&self, _text: &str) -> Result<(), Refusal> {
        Ok(())
    }
}

/// Читает окружение по всей таблице — один раз, при старте. Отсюда отказ и
/// выходит: с именем флага и самим значением, до того как построен хоть один
/// плагин.
pub fn read_all() {
    for row in ALL {
        row.read();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fmt::Debug;

    use super::*;

    /// Мусор, который не читается ни одним типом значения таблицы.
    const GARBAGE: [&str; 8] = ["", "abc", "4O", "50ms", ",5", "nan", "inf", "-inf"];

    /// Значение каждой строки отказывает на любом мусоре — именем флага и самим
    /// значением, — а переключатель принимает любое: у него значение не
    /// читается, и `=1`, `=true` и `=` означают одно. Строка, которая отказывает
    /// только на части мусора, — тоже ошибка: у отказа нет степеней.
    #[test]
    fn every_value_row_refuses_garbage_and_a_switch_takes_anything() {
        let mut values = 0;
        let mut switches = 0;
        for row in ALL {
            let refusals: Vec<_> = GARBAGE.iter().map(|garbage| row.check(garbage)).collect();
            if refusals.iter().all(Result::is_ok) {
                switches += 1;
                continue;
            }
            values += 1;
            for (garbage, refusal) in GARBAGE.iter().zip(refusals) {
                let refusal = refusal.expect_err("отказ не бывает частичным");
                assert_eq!(refusal.flag, row.name());
                assert_eq!(refusal.text, *garbage);
                assert!(!refusal.expected.is_empty());
            }
        }
        assert!(
            values > 0 && switches > 0,
            "в таблице {values} значений и {switches} переключателей"
        );
    }

    /// Отсутствующий флаг читается как `None` — у каждой строки со значением.
    #[test]
    fn an_absent_flag_reads_as_none() {
        absent(&BRP_PORT);
        absent(&WINDOW);
        absent(&POP);
        absent(&GPU_SPIKES);
        absent(&FRAME_SPIKES);
        absent(&PHASE_SPIKES);
        absent(&CHUNK_METERS);
    }

    /// Честное значение читается своим типом, мусор — отказ с именем флага и
    /// самим значением.
    #[test]
    fn a_value_reads_as_its_kind() {
        assert_eq!(BRP_PORT.resolve(Some("15704")).unwrap(), Some(15704));
        refused(&BRP_PORT, "70000");

        assert_eq!(
            WINDOW.resolve(Some("1920x1080")).unwrap(),
            Some(Size {
                width: 1920,
                height: 1080
            })
        );
        refused(&WINDOW, "1920×1080");

        assert_eq!(POP.resolve(Some("20000")).unwrap(), Some(20000));
        refused(&POP, "-1");

        // порог — конечное число: `nan` и `inf` разбираются как f32, но детектор
        // с таким порогом молчит всегда
        assert_eq!(FRAME_SPIKES.resolve(Some("40")).unwrap(), Some(40.0));
        assert_eq!(FRAME_SPIKES.resolve(Some("-5")).unwrap(), Some(-5.0));
        refused(&FRAME_SPIKES, "nan");
        assert_eq!(GPU_SPIKES.resolve(Some("8.5")).unwrap(), Some(8.5));
        refused(&GPU_SPIKES, "inf");
        assert_eq!(PHASE_SPIKES.resolve(Some("40")).unwrap(), Some(40.0));
        refused(&PHASE_SPIKES, "40ms");

        // длина — конечная и больше нуля: `map / 0` даёт `inf`, а сетка чанков
        // из него — переполнение; дробная положительная — всё ещё просьба
        // «мельче», её поднимает уже `chunk_grid`
        assert_eq!(CHUNK_METERS.resolve(Some("200")).unwrap(), Some(200.0));
        assert_eq!(CHUNK_METERS.resolve(Some("0.5")).unwrap(), Some(0.5));
        for bad in ["0", "-400", "nan", "inf"] {
            refused(&CHUNK_METERS, bad);
        }
    }

    /// Значение не в UTF-8 — мусор, а не отсутствие флага: отказ называет
    /// флаг и печатает значение с заменами.
    #[cfg(unix)]
    #[test]
    fn a_non_utf8_value_is_refused_not_absent() {
        use std::os::unix::ffi::OsStrExt;

        let raw = OsStr::from_bytes(b"2\xff");
        let refusal = POP.resolve(Some(raw)).expect_err("не-UTF-8 — не число");
        assert_eq!(refusal.flag, "QWE_PERF_POP");
        assert_eq!(refusal.text, "2\u{FFFD}");
    }

    /// Отказ печатается именем флага и самим значением.
    #[test]
    fn a_refusal_names_the_flag_and_the_value() {
        let refusal = Refusal {
            flag: "QWE_PERF_POP",
            expected: "a whole number",
            text: "2O".to_owned(),
        };
        assert_eq!(
            refusal.to_string(),
            r#"QWE_PERF_POP is not a whole number: "2O""#
        );
    }

    /// Перечень флагов в инвентаре скилла `live-app` и таблица — одни и те же
    /// имена: флаг, о котором инвентарь умалчивает, и имя из инвентаря, которого
    /// нет в коде, одинаково краснят.
    #[test]
    fn the_live_app_inventory_lists_exactly_the_table() {
        let inventory = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/.agents/live-app-project.md"
        ))
        .expect("the live-app inventory is tracked with the project");
        let mentioned: BTreeSet<&str> = inventory
            .split(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
            .filter(|token| token.starts_with("QWE_") || *token == "BRP_PORT")
            // `QWE_NO_*` в прозе — префикс, а не имя: имя не кончается подчёркиванием
            .filter(|token| !token.ends_with('_'))
            .collect();
        let table: BTreeSet<&str> = ALL.iter().map(|row| row.name()).collect();

        let unmentioned: Vec<_> = table.difference(&mentioned).copied().collect();
        assert!(
            unmentioned.is_empty(),
            "the live-app inventory does not mention {unmentioned:?}"
        );
        let unknown: Vec<_> = mentioned.difference(&table).copied().collect();
        assert!(
            unknown.is_empty(),
            "{unknown:?} in the live-app inventory are not rows of the flag table"
        );
    }

    /// Флаг, которого нет в окружении, читается как `None`.
    fn absent<T: Debug + PartialEq>(flag: &Flag<T>) {
        assert_eq!(flag.resolve(None::<&str>), Ok(None));
    }

    /// Строка `flag` отказывает на значении `text`: отказ называет флаг и само
    /// значение.
    fn refused<T: Debug>(flag: &Flag<T>, text: &str) {
        let refusal = flag
            .resolve(Some(text))
            .expect_err("мусор обязан получить отказ");
        assert_eq!(refusal.flag, flag.name);
        assert_eq!(refusal.text, text);
    }
}
