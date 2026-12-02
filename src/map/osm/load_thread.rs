//! Фоновая подготовка мира: кеш-файл → сеть (с прогрессом) → разбор →
//! растеризация navmesh → прунинг. Работает на выделенном потоке; прогресс —
//! через `Arc<Mutex<JobState>>`. Всё, что не требует ECS, живёт здесь, а не в
//! `OnEnter(Playing)`: там кадр не рисуется, и экран загрузки замирает.
//!
//! Сама загрузка выгрузки — дверь крейта (`qwe_osm_loader::download::load`:
//! снапшот → кеш → зеркала, с самоисцелением и проверкой ответа); от игры
//! ей нужно то, что знает только игра, — доводка карты после разбора
//! (`assemble::finish`: карманы земли). Здесь — поток, его состояние для
//! экрана загрузки и мешинг.

use std::sync::{Arc, Mutex, RwLock};

use bevy::prelude::*;

use crate::city::City;
use crate::map::WorldMap;
use crate::map::inspect::InspectIndex;
use crate::map::osm::assemble::finish;
use crate::map::prepare::{self, StyleSnapshot, WorldMeshes};
use crate::navigation::Navmesh;
use qwe_osm::model::ParseKnobs;
use qwe_osm_loader::download::{self, LoadStep};
use qwe_osm_loader::store::Store;

/// Готовый к спавну мир: карта с посаженными деревьями в роли ресурса мира
/// (`WorldMap`; позиция портала нужна уже заполненному navmesh, а прунинг —
/// уже снапнутому порталу), слои карты, собранные тем же потоком
/// (`map/prepare.rs`) — спавн на входе в мир кладёт их в мир без пересборки — и
/// база inspect-индекса, собранная тем же потоком в первой волне лейнов
/// (`build_overlapped_world`); куски мира догоняет `rebuild_index` первым
/// кадром.
pub struct LoadedWorld {
    pub map: WorldMap,
    pub portal: Vec2,
    pub meshes: WorldMeshes,
    pub inspect: InspectIndex,
}

pub enum JobState {
    /// Ждём первый байт ответа: TCP/TLS плюс — почти всё время — счёт запроса
    /// на стороне Overpass. На плотном городе это минуты, поэтому экран
    /// загрузки тикает секундами (`poll_job`): поток здесь заблокирован внутри
    /// `send()` и сам о себе сообщить не может. `attempt` — номер зеркала,
    /// 1-based; по его смене UI перезапускает счётчик.
    Connecting {
        attempt: usize,
    },
    Downloading {
        bytes: u64,
        total: Option<u64>,
        /// Сглаженная скорость, байт/с. 0 — первое окно ещё не набралось.
        bytes_per_sec: f64,
    },
    Parsing,
    /// Растеризация карты в navmesh.
    BuildingNavmesh,
    /// Отсечение карманов, недостижимых от портала.
    Pruning,
    /// Сборка слоёв карты: здания, дороги, поверхности, деревья, рельсы и
    /// полимеш — параллельными группами в самом потоке (`map/prepare.rs`).
    /// Одно состояние, а не по группе: группы идут разом, и «чем занят
    /// поток» отвечает не одна строка.
    BuildingMeshes,
    /// `Option`, чтобы poll-система могла забрать данные через `take()`.
    Done(Option<Box<LoadedWorld>>),
    Failed(String),
}

impl From<LoadStep> for JobState {
    fn from(step: LoadStep) -> Self {
        match step {
            LoadStep::Connecting { attempt } => JobState::Connecting { attempt },
            LoadStep::Downloading {
                bytes,
                total,
                bytes_per_sec,
            } => JobState::Downloading {
                bytes,
                total,
                bytes_per_sec,
            },
            LoadStep::Parsing => JobState::Parsing,
        }
    }
}

#[derive(Resource, Clone)]
pub struct MapLoadJob(pub Arc<Mutex<JobState>>);

impl Default for MapLoadJob {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(JobState::Connecting { attempt: 1 })))
    }
}

impl MapLoadJob {
    /// Толерантно к отравлению: паника треда при зажатом локе не должна
    /// превращать следующий `set` (или чтение `poll_job`) во вторую панику —
    /// статус джобы это перезаписываемое перечисление, чужой мусор в нём
    /// не переживёт и мгновения.
    pub(crate) fn set(&self, state: JobState) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = state;
    }
}

/// Выделенный поток, а не пул задач: многосекундное блокирующее чтение
/// сети не должно занимать воркер `AsyncComputeTaskPool`. Входы разбора
/// (`knobs`) и снимок стилей (`styles`) приходят аргументом: ECS в потоке
/// нет, а глобалей разбор и сборка слоёв не читают — ширину полосы поток
/// ставит сам из снимка карты, солнце сеется на первом кадре задолго до
/// конца парса.
///
/// Сам поток тонкий: очистка старых файлов → [`download::load`] → мешинг
/// (`prepare::build_overlapped_world`).
pub fn start_load_thread(
    job: MapLoadJob,
    navmesh: Arc<RwLock<Navmesh>>,
    city: City,
    knobs: ParseKnobs,
    styles: StyleSnapshot,
) {
    std::thread::spawn(move || {
        // Паника где угодно на треде — Failed, а не замерший экран. Лейны
        // мешинга покрывает `prepare::join`, но всё вокруг них — сеть,
        // снапшот, парс, заливка с калитками и прунингом — летит здесь, и
        // без поимки `JobState` застревает на последней фазе, а экран
        // загрузки молчит навсегда. `AssertUnwindSafe`: захваты треда
        // не обязаны быть unwind-safe, тред всё равно не переживает панику.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let store = Store::local();
            let extract = city.extract();
            // до чтения, а не после записи: устаревшие файлы надо подмести и на
            // попадании в кеш, иначе они переживут все следующие запуски
            let extracts: Vec<_> = City::ALL.iter().map(|city| city.extract()).collect();
            store.prune(&extracts, knobs);
            let mut fetch = download::fetch_from_mirrors(&extract);
            let map = download::load(
                &store,
                &extract,
                knobs,
                &mut finish,
                Some(&mut fetch),
                &mut |step| job.set(step.into()),
            )?;
            prepare::build_overlapped_world(&job, WorldMap::new(map), &navmesh, city, &styles)
        }))
        .unwrap_or_else(|panic| Err(load_panic_message(panic.as_ref())));
        job.set(match result {
            Ok(world) => JobState::Done(Some(Box::new(world))),
            Err(message) => JobState::Failed(message),
        });
    });
}

/// Текст паники для `Failed`. Payload бывает `&str`, `String` и «никто не
/// положил сообщение» — все три сводятся к одной строке на экране загрузки.
fn load_panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    let payload = panic
        .downcast_ref::<&str>()
        .map(|message| (*message).to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "no panic message".to_string());
    format!("load thread panicked: {payload}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_message_names_str_string_and_silent_payloads() {
        let text = std::panic::catch_unwind(|| panic!("boom")).unwrap_err();
        assert_eq!(
            load_panic_message(text.as_ref()),
            "load thread panicked: boom"
        );

        let owned = std::panic::catch_unwind(|| std::panic::panic_any(String::from("owned boom")))
            .unwrap_err();
        assert_eq!(
            load_panic_message(owned.as_ref()),
            "load thread panicked: owned boom"
        );

        let silent = std::panic::catch_unwind(|| std::panic::panic_any(7u32)).unwrap_err();
        assert_eq!(
            load_panic_message(silent.as_ref()),
            "load thread panicked: no panic message"
        );
    }

    /// Паника с зажатым локом травит мьютекс джобы навсегда; `set` после
    /// этого обязан перезаписать статус, а не паниковаться сам — иначе
    /// Retry мёртв, как и до толерантных локов.
    #[test]
    fn job_set_survives_a_poisoned_mutex() {
        let job = MapLoadJob::default();
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = job.0.lock().unwrap();
            panic!("poisoning");
        }))
        .is_err();
        assert!(poisoned);

        job.set(JobState::Parsing);
        let state = job
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(matches!(*state, JobState::Parsing));
    }
}
