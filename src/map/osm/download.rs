//! Фоновая подготовка мира: кеш-файл → сеть (с прогрессом) → парсинг →
//! растеризация navmesh → прунинг. Работает на выделенном потоке; прогресс —
//! через `Arc<Mutex<JobState>>`. Всё, что не требует ECS, живёт здесь, а не в
//! `OnEnter(Playing)`: там кадр не рисуется, и экран загрузки замирает.
//!
//! Дверь одна — [`load`]: город → карта (`MapData` такой, какой её видит
//! игра: разбор и карманы земли). Снапшот, кеш, самоисцеление и проверка
//! ответа — внутри; каталог кеша, загрузчик сети и отчёт о ходе — аргументы,
//! так что тест подставляет временную папку и готовые ответы. Вторая дверь,
//! [`extract`], отдаёт сырой JSON выгрузки — витрине дорог.

use std::io::Read;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use bevy::prelude::*;

use crate::city::City;
use crate::map::WorldMap;
use crate::map::inspect::InspectIndex;
use crate::map::osm::assemble::assemble;
use crate::map::osm::store::Store;
use crate::map::prepare::{self, StyleSnapshot, WorldMeshes};
use crate::navigation::Navmesh;
use qwe_osm::model::MapData;
use qwe_osm::model::ParseKnobs;
use qwe_osm_loader::overpass::Extract;

/// Зеркала Overpass по порядку обхода. Основной инстанс на плотных городах
/// (Нью-Йорк, Лондон) регулярно отвечает 504 «server too busy» — или, того
/// хуже, HTML-страницей с runtime error под кодом 200; тогда идём к
/// следующему. Все четыре отдают один и тот же API и данные.
///
/// Первое — российское зеркало VK/Mail.ru: полная планета, свежий срез, и
/// ближайший канал отсюда, пока европейские инстансы залипают в 504.
pub const OVERPASS_URLS: [&str; 4] = [
    "https://maps.mail.ru/osm/tools/overpass/api/interpreter",
    "https://overpass-api.de/api/interpreter",
    "https://overpass.kumi.systems/api/interpreter",
    "https://overpass.private.coffee/api/interpreter",
];
/// Сколько зеркал в обходе — для подписи «mirror 2/3» на экране загрузки.
pub const OVERPASS_MIRRORS: usize = OVERPASS_URLS.len();
const CHUNK_SIZE: usize = 64 * 1024;
/// Окно замера скорости: и шаг сглаживания, и частота обновления цифры на
/// экране загрузки. По чанку в 64 КБ мерить бессмысленно — цифра прыгает.
const SPEED_WINDOW: Duration = Duration::from_millis(250);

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

/// Чем занята дверь ([`load`], [`extract`]) — то, что она сообщает замыканию
/// `report`. Значение, а не ресурс: тест собирает шаги в вектор, а поток
/// игры переводит их в [`JobState`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoadStep {
    /// Ждём первый байт ответа зеркала №`attempt` (1-based).
    Connecting { attempt: usize },
    /// Читаем тело ответа: прочитано `bytes`, всего — `total`, если зеркало
    /// назвало длину; `bytes_per_sec` — сглаженная скорость.
    Downloading {
        bytes: u64,
        total: Option<u64>,
        bytes_per_sec: f64,
    },
    /// Разбираем выгрузку или читаем снапшот.
    Parsing,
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

/// Откуда дверь берёт выгрузку, когда файлов нет: игра — зеркала Overpass
/// ([`fetch_from_mirrors`]), тест — готовый ответ. О ходе сеть докладывает
/// через тот же `report`, что и дверь.
pub type Fetch<'a> = dyn FnMut(&mut dyn FnMut(LoadStep)) -> Result<String, String> + 'a;

/// Почему дверь не отдала карту. Значение: читатель-пример различает
/// «выгрузки нет — запусти игру» и «файл бит, а починить его может только
/// игра»; поток игры печатает текст на экран загрузки.
#[derive(Debug)]
pub enum LoadError {
    /// Ни снапшота, ни кеша, а скачать нечем — у двери нет загрузчика.
    NoExtract,
    /// Файл кеша не читается, а перекачать на месте некому.
    Unusable(String),
    /// Загрузчик не принёс выгрузку.
    Download(String),
    /// Разбор провалился или ответ без улиц — не карта города.
    NotACity(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoExtract => write!(f, "no extract on disk"),
            Self::Unusable(error) => write!(f, "cache unusable: {error}"),
            Self::Download(error) | Self::NotACity(error) => write!(f, "{error}"),
        }
    }
}

impl From<LoadError> for String {
    fn from(error: LoadError) -> Self {
        error.to_string()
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
/// Сам поток тонкий: очистка старых файлов → [`load`] → мешинг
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
            let mut fetch = fetch_from_mirrors(&extract);
            let map = load(&store, &extract, knobs, Some(&mut fetch), &mut |step| {
                job.set(step.into())
            })?;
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

/// Карта города — одна дверь «город → карта»: снапшот → кеш → сеть, с
/// самоисцелением и проверкой ответа.
///
/// Кто может удалять и писать файлы, решает наличие загрузчика `fetch`. У
/// игры он есть — она лечит битые файлы (удаляет и перекачивает) и пишет
/// снапшот после разбора. У примера его нет (`None`) — он только читает:
/// снапшот игры, а нет его — кеш, а нет и кеша — [`LoadError::NoExtract`].
/// Читатель ничего не удаляет: перекачать на его месте некому.
pub fn load(
    store: &Store,
    extract: &Extract,
    knobs: ParseKnobs,
    fetch: Option<&mut Fetch>,
    report: &mut dyn FnMut(LoadStep),
) -> Result<MapData, LoadError> {
    let heals = fetch.is_some();
    // тёплый путь: бинарный снапшот разобранной карты (`qwe_osm_loader::snapshot`) —
    // разбор json-кеша целиком заменяется чтением его готовой формы
    report(LoadStep::Parsing);
    match store.read_snapshot(extract, knobs) {
        Ok(Some(map)) => return Ok(map),
        Err(_) if heals => store.remove_snapshot(extract, knobs),
        Err(_) | Ok(None) => {}
    }

    // Тёплый путь json-кеша с самоизлечением: нечитаемый файл (усечённая
    // запись рвёт utf-8 посреди названия улицы, сбой прав) и ответ без
    // карты (валидный json таймаута или лимита зеркала) лечатся так же,
    // как битый json — файл удаляется, ответ качается заново. Без этого
    // Retry вечно жевал бы тот же мусор: провал чтения уезжал в `Failed`
    // мимо самоизлечения, а ответ без карты вообще не ловился.
    match store.read_extract(extract) {
        Ok(Some(json)) => {
            match assemble_logged(&json, extract, knobs)
                .and_then(|map| validate_answer(&map).map(|()| map))
            {
                Ok(map) => {
                    if heals {
                        store.write_snapshot(extract, knobs, &map);
                    }
                    return Ok(map);
                }
                Err(error) => {
                    warn!("osm: unusable cache ({error})");
                    if heals {
                        store.remove_extract(extract);
                    } else {
                        return Err(LoadError::NotACity(error));
                    }
                }
            }
        }
        Ok(None) => {}
        Err(error) => {
            warn!("osm: unusable cache ({error})");
            if heals {
                store.remove_extract(extract);
            } else {
                return Err(LoadError::Unusable(error));
            }
        }
    }

    // Холодный путь: выгрузку приносит загрузчик, и только ответ,
    // разобравшийся в город, ложится на диск.
    let Some(fetch) = fetch else {
        return Err(LoadError::NoExtract);
    };
    let json = fetch(report).map_err(LoadError::Download)?;
    report(LoadStep::Parsing);
    let map = assemble_logged(&json, extract, knobs).map_err(LoadError::NotACity)?;
    // валидный json без карты не кешируется и не снапшотится: пустой город
    // пережил бы все перезапуски, самоизцеление ловит только провал разбора
    validate_answer(&map).map_err(LoadError::NotACity)?;

    store.write_extract(extract, &json);
    // снапшот — после записи кеша: штамп снимается с готового файла
    store.write_snapshot(extract, knobs, &map);
    Ok(map)
}

/// Выгрузка города как её видит игра — JSON ответа Overpass: из кеша, а нет
/// кеша — из сети, и тогда кеш пишется тем же путём, что при загрузке мира.
///
/// Дверь витрины дорог (`examples/demos/roads`): она режет свои окна из того
/// же файла, что читает игра, поэтому срез не может разойтись с игрой после
/// подъёма `QUERY_VERSION`. Разбор здесь — только проверка, что зеркало
/// отдало город (карта без улиц — не карта); карта выбрасывается, и снапшот
/// дверь не пишет: под входы разбора, с которыми её звали, его пишет игра.
/// Нечитаемый кеш лечится как в [`load`] — удаляется и качается заново.
pub fn extract(
    store: &Store,
    extract: &Extract,
    knobs: ParseKnobs,
    fetch: &mut Fetch,
    report: &mut dyn FnMut(LoadStep),
) -> Result<String, LoadError> {
    match store.read_extract(extract) {
        Ok(Some(json)) => return Ok(json),
        Err(error) => {
            warn!("osm: unusable cache ({error}), re-downloading");
            store.remove_extract(extract);
        }
        Ok(None) => {}
    }
    let json = fetch(report).map_err(LoadError::Download)?;
    report(LoadStep::Parsing);
    let map = assemble_logged(&json, extract, knobs).map_err(LoadError::NotACity)?;
    validate_answer(&map).map_err(LoadError::NotACity)?;
    store.write_extract(extract, &json);
    Ok(json)
}

/// Сборка карты — разбор выгрузки и карманы земли (`osm/assemble.rs`) — с
/// одной цифрой в логе: записи проходов (`osm parse: …`) суммарное время не
/// называют, а оно — то, что снапшот экономит.
fn assemble_logged(json: &str, extract: &Extract, knobs: ParseKnobs) -> Result<MapData, String> {
    let started = Instant::now();
    assemble(json, extract, knobs).inspect(|_| {
        info!(
            "osm: parsed {} MB of json in {:?}",
            json.len() / 1_048_576,
            started.elapsed()
        );
    })
}

/// Ответ обязан быть картой: настоящая выгрузка несёт улицы. Зеркало под
/// лимитом или таймаутом отвечает валидным json без карты (пустой
/// `elements`, служебный remark) — гейт «начинается с `{`» такой ответ
/// пропускает, разбор проходит, и без проверки пустой город закешировался
/// бы и заснапшотился навсегда: самоисцеление срабатывает только на
/// провале разбора.
fn validate_answer(map: &MapData) -> Result<(), String> {
    if map.roads.is_empty() {
        Err("answer holds no roads (mirror busy or rate-limited?)".to_string())
    } else {
        Ok(())
    }
}

/// Загрузчик игры для дверей [`load`] и [`extract`]: зеркала Overpass по
/// порядку ([`OVERPASS_URLS`]), запрос — города. Замыкание владеет текстом
/// запроса и ничего не держит за выгрузку (`use<>`).
pub fn fetch_from_mirrors(
    extract: &Extract,
) -> impl FnMut(&mut dyn FnMut(LoadStep)) -> Result<String, String> + use<> {
    let query = extract.query();
    move |report| first_answer(|attempt, url| download_from(&mut *report, url, &query, attempt))
}

/// Обход зеркал: первое, ответившее JSON'ом, выигрывает; иначе — ошибка
/// последнего.
fn first_answer(
    mut mirror: impl FnMut(usize, &str) -> Result<String, String>,
) -> Result<String, String> {
    let mut last_error = String::from("no overpass endpoints configured");
    for (index, url) in OVERPASS_URLS.iter().enumerate() {
        match mirror(index + 1, url) {
            Ok(json) => return Ok(json),
            Err(error) => {
                warn!("osm: {url} failed ({error})");
                last_error = error;
            }
        }
    }
    Err(last_error)
}

fn download_from(
    report: &mut dyn FnMut(LoadStep),
    url: &str,
    query: &str,
    attempt: usize,
) -> Result<String, String> {
    report(LoadStep::Connecting { attempt });
    info!("osm: downloading {url}");

    let mut response = ureq::post(url)
        .send(query)
        .map_err(|error| format!("overpass request: {error}"))?;

    // с gzip длина обычно неизвестна (chunked) — тогда прогресс в байтах
    let total = response.body().content_length();
    let mut reader = response.body_mut().as_reader();
    let mut data = Vec::new();
    let mut chunk = vec![0u8; CHUNK_SIZE];
    // локальны для попытки: смена зеркала начинает замер с нуля, а не тащит
    // за собой скорость отвалившегося
    let mut window_started = Instant::now();
    let mut window_bytes = 0u64;
    let mut speed = 0.0f64;
    loop {
        let read = reader
            .read(&mut chunk)
            .map_err(|error| format!("overpass read: {error}"))?;
        if read == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..read]);

        window_bytes += read as u64;
        let elapsed = window_started.elapsed();
        if elapsed >= SPEED_WINDOW {
            let instant = window_bytes as f64 / elapsed.as_secs_f64();
            speed = if speed == 0.0 {
                instant
            } else {
                speed * 0.7 + instant * 0.3
            };
            window_started = Instant::now();
            window_bytes = 0;
        }

        report(LoadStep::Downloading {
            bytes: data.len() as u64,
            total,
            bytes_per_sec: speed,
        });
    }

    let json = String::from_utf8(data).map_err(|error| format!("overpass utf8: {error}"))?;
    // перегруженный инстанс отдаёт HTML-страницу с runtime error и статусом
    // 200 — для нас это отказ, а не карта
    if !json.trim_start().starts_with('{') {
        return Err("overpass returned a non-json body (server busy?)".to_string());
    }
    Ok(json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use qwe_osm::fixture::{WINDOW, square};
    use qwe_osm_loader::fixture::{Overpass, window};
    use qwe_osm_loader::overpass::LatLon;

    use crate::testing::TempDir;

    /// Выгрузка окна фикстур: сцена теста стоит в метрах вокруг экватора, и
    /// окно выгрузки обязано совпасть с окном фикстуры — иначе разбор
    /// отсечёт всю сцену.
    fn scene_extract() -> Extract {
        Extract {
            slug: "tula".to_string(),
            center: LatLon { lat: 0.0, lon: 0.0 },
            size: WINDOW,
        }
    }

    /// Ответ зеркала с городом: дом и улица в окне фикстур.
    fn city_json() -> String {
        Overpass::new(window())
            .area(
                &[("building", "yes")],
                square(Vec2::new(500.0, 500.0), 30.0),
            )
            .way(
                &[("highway", "secondary")],
                vec![Vec2::ZERO, Vec2::new(200.0, 0.0)],
            )
            .json()
    }

    /// Ответ без улиц — валидный json, каким зеркало отвечает под лимитом.
    fn roadless_json() -> String {
        Overpass::new(window())
            .area(
                &[("building", "yes")],
                square(Vec2::new(500.0, 500.0), 30.0),
            )
            .json()
    }

    /// Загрузчик, который всегда отвечает текстом `answer`.
    fn answering(answer: String) -> impl FnMut(&mut dyn FnMut(LoadStep)) -> Result<String, String> {
        move |_| Ok(answer.clone())
    }

    /// Загрузчик, которому запрещено отвечать: в тесте он стоит там, где
    /// сеть обязана молчать.
    fn no_network() -> impl FnMut(&mut dyn FnMut(LoadStep)) -> Result<String, String> {
        |_| panic!("the network must not be asked")
    }

    /// Читатель-пример: та же дверь без загрузчика и без интереса к ходу.
    fn read_map(store: &Store, extract: &Extract) -> Result<MapData, LoadError> {
        load(store, extract, ParseKnobs::DEFAULT, None, &mut |_| {})
    }

    /// Ответ без улиц — не город: таймаут или лимит зеркала приходит
    /// валидным json, и без гейта пустой ответ закешировался бы навсегда.
    #[test]
    fn an_answer_without_roads_is_not_a_city() {
        let knobs = ParseKnobs::DEFAULT;
        let roadless = Overpass::new(window())
            .area(
                &[("building", "yes")],
                square(Vec2::new(500.0, 500.0), 30.0),
            )
            .parse_with(knobs);
        assert!(validate_answer(&roadless).is_err());

        let city = Overpass::new(window())
            .way(
                &[("highway", "secondary")],
                vec![Vec2::ZERO, Vec2::new(200.0, 0.0)],
            )
            .parse_with(knobs);
        assert_eq!(validate_answer(&city), Ok(()));
    }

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

    /// Тёплый старт: со снапшотом на диске карта читается без загрузчика —
    /// читателю сети не нужно.
    #[test]
    fn a_warm_snapshot_answers_without_the_network() {
        let temp = TempDir::new("load-warm");
        let store = Store::at(temp.path());
        let extract = scene_extract();
        let knobs = ParseKnobs::DEFAULT;
        let first = load(
            &store,
            &extract,
            knobs,
            Some(&mut answering(city_json())),
            &mut |_| {},
        )
        .unwrap();
        assert!(
            store.snapshot_path(&extract, knobs).exists(),
            "the first load writes the snapshot"
        );

        let mut steps = Vec::new();
        let warm = load(&store, &extract, knobs, None, &mut |step| steps.push(step)).unwrap();
        assert_eq!(warm, first);
        assert!(matches!(steps.first(), Some(LoadStep::Parsing)));
    }

    /// Битый снапшот: игра лечит — удаляет и пишет заново; пример файл не
    /// трогает, карту берёт из кеша.
    #[test]
    fn the_game_heals_a_broken_snapshot_and_a_reader_leaves_it() {
        let temp = TempDir::new("load-snapshot");
        let store = Store::at(temp.path());
        let extract = scene_extract();
        let knobs = ParseKnobs::DEFAULT;
        store.write_extract(&extract, &city_json());
        let path = store.snapshot_path(&extract, knobs);
        std::fs::write(&path, "garbage").unwrap();

        let read = read_map(&store, &extract).unwrap();
        assert!(path.exists(), "a reader removes nothing");

        let healed = load(
            &store,
            &extract,
            knobs,
            Some(&mut no_network()),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(healed, read);
        // снапшот переписан — и читается
        assert!(matches!(store.read_snapshot(&extract, knobs), Ok(Some(_))));
    }

    /// Битый кеш — не json: пример возвращает ошибку и файл оставляет, игра
    /// удаляет и качает заново.
    #[test]
    fn the_game_heals_a_broken_cache_and_a_reader_reports_it() {
        let temp = TempDir::new("load-cache");
        let store = Store::at(temp.path());
        let extract = scene_extract();
        let knobs = ParseKnobs::DEFAULT;
        let cache = store.extract_path(&extract);
        std::fs::write(&cache, "not json").unwrap();

        let read = read_map(&store, &extract);
        assert!(matches!(read, Err(LoadError::NotACity(_))), "{read:?}");
        assert!(cache.exists(), "a reader removes nothing");

        let healed = load(
            &store,
            &extract,
            knobs,
            Some(&mut answering(city_json())),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&cache).unwrap(),
            city_json(),
            "the cache holds the re-downloaded extract"
        );
        assert!(store.snapshot_path(&extract, knobs).exists());
        // и снапшот отвечает той же картой
        assert_eq!(read_map(&store, &extract).unwrap(), healed);
    }

    /// Нечитаемый кеш (усечённая запись) читателем — ошибка с файлом на
    /// месте; игрой — удаление и перекачка.
    #[test]
    fn an_unreadable_cache_is_reported_by_a_reader_and_healed_by_the_game() {
        let temp = TempDir::new("load-unreadable");
        let store = Store::at(temp.path());
        let extract = scene_extract();
        let knobs = ParseKnobs::DEFAULT;
        let cache = store.extract_path(&extract);
        std::fs::write(&cache, [0xff, 0xfe, 0xfd]).unwrap();

        assert!(matches!(
            read_map(&store, &extract),
            Err(LoadError::Unusable(_))
        ));
        assert!(cache.exists(), "a reader removes nothing");

        load(
            &store,
            &extract,
            knobs,
            Some(&mut answering(city_json())),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&cache).unwrap(), city_json());
    }

    /// Ответ без улиц не ложится на диск — ни кешем, ни снапшотом.
    #[test]
    fn an_answer_without_roads_is_not_cached() {
        let temp = TempDir::new("load-roadless");
        let store = Store::at(temp.path());
        let extract = scene_extract();
        let knobs = ParseKnobs::DEFAULT;
        let result = load(
            &store,
            &extract,
            knobs,
            Some(&mut answering(roadless_json())),
            &mut |_| {},
        );
        assert!(matches!(result, Err(LoadError::NotACity(_))), "{result:?}");
        assert!(!store.extract_path(&extract).exists());
        assert!(!store.snapshot_path(&extract, knobs).exists());
    }

    #[test]
    fn a_reader_without_files_has_no_extract() {
        let temp = TempDir::new("load-empty");
        let store = Store::at(temp.path());
        assert!(matches!(
            read_map(&store, &scene_extract()),
            Err(LoadError::NoExtract)
        ));
    }

    /// Обход зеркал: отказавшие пропускаются, первое, ответившее городом,
    /// выигрывает; когда отказали все — ошибка последнего.
    #[test]
    fn the_mirrors_are_walked_until_one_answers() {
        let walked = |answering: &[usize]| {
            let mut asked = Vec::new();
            let try_mirror = |attempt: usize, _url: &str| {
                asked.push(attempt);
                if answering.contains(&attempt) {
                    Ok("city".to_string())
                } else {
                    Err(format!("mirror {attempt} busy"))
                }
            };
            let result = first_answer(try_mirror);
            (asked, result)
        };
        // второе зеркало ответило — третьего не спрашивали
        assert_eq!(walked(&[2]), (vec![1, 2], Ok("city".to_string())));
        // отказали все — ошибка последнего
        assert_eq!(
            walked(&[]),
            (
                (1..=OVERPASS_MIRRORS).collect::<Vec<_>>(),
                Err(format!("mirror {OVERPASS_MIRRORS} busy"))
            )
        );
    }

    /// `extract` пишет кеш и не пишет снапшот; при втором зове кеш отвечает
    /// сам — сеть молчит.
    #[test]
    fn extract_writes_the_cache_and_no_snapshot() {
        let temp = TempDir::new("extract");
        let store = Store::at(temp.path());
        let city = scene_extract();
        let knobs = ParseKnobs::DEFAULT;
        let json = extract(
            &store,
            &city,
            knobs,
            &mut answering(city_json()),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(json, city_json());
        assert!(store.extract_path(&city).exists());
        assert!(!store.snapshot_path(&city, knobs).exists());

        let again = extract(&store, &city, knobs, &mut no_network(), &mut |_| {}).unwrap();
        assert_eq!(again, city_json());
    }

    /// `extract` лечит нечитаемый кеш тем же правилом, что и `load`.
    #[test]
    fn extract_heals_an_unreadable_cache() {
        let temp = TempDir::new("extract-heal");
        let store = Store::at(temp.path());
        let city = scene_extract();
        let cache = store.extract_path(&city);
        std::fs::write(&cache, [0xff, 0xfe, 0xfd]).unwrap();

        let json = extract(
            &store,
            &city,
            ParseKnobs::DEFAULT,
            &mut answering(city_json()),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(json, city_json());
        assert_eq!(std::fs::read_to_string(&cache).unwrap(), city_json());
    }
}
