//! Загрузка выгрузки города: снапшот → кеш → сеть, с самоисцелением и
//! проверкой ответа. Дверь одна — [`load`]: город → карта (`MapData`): разбор
//! — крейта ([`assemble`]), доводка — звонящего ([`Finish`]; у игры это
//! карманы земли). Снапшот, кеш, самоисцеление и проверка ответа — внутри;
//! каталог кеша, загрузчик сети и отчёт о ходе — аргументы, так что тест
//! подставляет временную папку и готовые ответы. Вторая дверь, [`extract`],
//! отдаёт сырой JSON выгрузки — витрине дорог.
//!
//! Чего здесь нет — потока: его заводит игра (`map/osm/load_thread.rs`):
//! экрану загрузки нужны её `JobState`, а мешингу — её слои.

use std::io::Read;
use std::time::{Duration, Instant};

use tracing::{info, warn};

use crate::assemble::{self, Finish};
use crate::overpass::Extract;
use crate::store::Store;
use qwe_osm::model::MapData;
use qwe_osm::model::ParseKnobs;

/// Зеркала Overpass по порядку обхода. Основной инстанс на плотных городах
/// (Нью-Йорк, Лондон) регулярно отвечает 504 «server too busy» — или, того
/// хуже, HTML-страницей с runtime error под кодом 200; тогда идём к
/// следующему. Все четыре отдают один и тот же API и данные.
///
/// Первое — российское зеркало VK/Mail.ru: полная планета, свежий срез, и
/// ближайший канал отсюда, пока европейские инстансы залипают в 504.
pub(crate) const OVERPASS_URLS: [&str; 4] = [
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

/// Чем занята дверь ([`load`], [`extract`]) — то, что она сообщает замыканию
/// `report`. Значение, а не ресурс: тест собирает шаги в вектор, а поток
/// игры (`map/osm/load_thread.rs`) переводит их в свой `JobState`.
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

/// Карта города — одна дверь «город → карта»: снапшот → кеш → сеть, с
/// самоисцелением и проверкой ответа.
///
/// Карта выходит доведённой: `finish` идёт после разбора, уже с картой в
/// руках, и снапшот пишется с его правкой — тёплый старт читает готовое.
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
    finish: &mut Finish<'_>,
    fetch: Option<&mut Fetch>,
    report: &mut dyn FnMut(LoadStep),
) -> Result<MapData, LoadError> {
    let heals = fetch.is_some();
    // тёплый путь: бинарный снапшот разобранной карты (`snapshot`) — разбор
    // json-кеша целиком заменяется чтением его готовой формы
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
            match assemble_logged(&json, extract, knobs, finish)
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
    let map = assemble_logged(&json, extract, knobs, finish).map_err(LoadError::NotACity)?;
    // валидный json без карты не кешируется и не снапшотится: пустой город
    // пережил бы все перезапуски, самоисцеление ловит только провал разбора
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
/// отдало город (карта без улиц — не карта), та же, что в [`load`]: с той же
/// доводкой `finish`; карта выбрасывается, и снапшот дверь не пишет: под
/// входы разбора, с которыми её звали, его пишет игра. Нечитаемый кеш лечится
/// как в [`load`] — удаляется и качается заново; до чтения дверь подметает
/// устаревшие файлы своего слага ([`Store::prune_extract`]) — тот же порядок,
/// что у потока игры.
pub fn extract(
    store: &Store,
    extract: &Extract,
    knobs: ParseKnobs,
    finish: &mut Finish<'_>,
    fetch: &mut Fetch,
    report: &mut dyn FnMut(LoadStep),
) -> Result<String, LoadError> {
    // до чтения, а не после записи: устаревшие файлы надо подмести и на
    // попадании в кеш, иначе они переживут все следующие запуски
    store.prune_extract(extract, knobs);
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
    let map = assemble_logged(&json, extract, knobs, finish).map_err(LoadError::NotACity)?;
    validate_answer(&map).map_err(LoadError::NotACity)?;
    store.write_extract(extract, &json);
    Ok(json)
}

/// Сборка карты — дверь крейта ([`assemble::assemble`]) с доводкой звонящего
/// — с одной цифрой в логе: записи проходов (`osm parse: …`) суммарное время
/// не называют, а оно — то, что снапшот экономит.
fn assemble_logged(
    json: &str,
    extract: &Extract,
    knobs: ParseKnobs,
    finish: &mut Finish<'_>,
) -> Result<MapData, String> {
    let started = Instant::now();
    assemble::assemble(json, extract, knobs, finish).inspect(|_| {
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

/// Загрузчик по сети для дверей [`load`] и [`extract`]: зеркала Overpass по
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

    use crate::testing::{self, TempDir};

    /// Выгрузка окна фикстур (`testing::extract`): сцена теста стоит в метрах
    /// вокруг экватора, и окно выгрузки обязано совпасть с окном фикстуры.
    fn scene_extract() -> Extract {
        testing::extract("tula")
    }

    /// Ответ зеркала с городом: общая сцена крейта в тексте выгрузки.
    fn city_json() -> String {
        testing::city_scene().json()
    }

    /// Ответ без улиц — валидный json, каким зеркало отвечает под лимитом.
    fn roadless_json() -> String {
        testing::roadless_scene().json()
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

    /// Читатель-пример: та же дверь без загрузчика, без доводки и без
    /// интереса к ходу.
    fn read_map(store: &Store, extract: &Extract) -> Result<MapData, LoadError> {
        load(
            store,
            extract,
            ParseKnobs::DEFAULT,
            &mut |_| {},
            None,
            &mut |_| {},
        )
    }

    /// Ответ без улиц — не город: таймаут или лимит зеркала приходит
    /// валидным json, и без гейта пустой ответ закешировался бы навсегда.
    #[test]
    fn an_answer_without_roads_is_not_a_city() {
        let knobs = ParseKnobs::DEFAULT;
        let roadless = testing::roadless_scene().parse_with(knobs);
        assert!(validate_answer(&roadless).is_err());

        let city = testing::city_scene().parse_with(knobs);
        assert_eq!(validate_answer(&city), Ok(()));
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
            &mut |_| {},
            Some(&mut answering(city_json())),
            &mut |_| {},
        )
        .unwrap();
        assert!(
            store.snapshot_path(&extract, knobs).exists(),
            "the first load writes the snapshot"
        );

        let mut steps = Vec::new();
        let warm = load(&store, &extract, knobs, &mut |_| {}, None, &mut |step| {
            steps.push(step)
        })
        .unwrap();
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
            &mut |_| {},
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
            &mut |_| {},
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
            &mut |_| {},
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
            &mut |_| {},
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

    /// Снапшот хранит карту уже доведённой: тёплый старт читает готовое и
    /// доводку не зовёт.
    #[test]
    fn a_warm_snapshot_skips_the_finish() {
        let temp = TempDir::new("load-finish");
        let store = Store::at(temp.path());
        let extract = scene_extract();
        let knobs = ParseKnobs::DEFAULT;

        let mut finished = 0;
        let first = load(
            &store,
            &extract,
            knobs,
            &mut |_| finished += 1,
            Some(&mut answering(city_json())),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(finished, 1, "холодная загрузка доводит карту");

        let warm = load(
            &store,
            &extract,
            knobs,
            &mut |_| finished += 1,
            None,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(warm, first);
        assert_eq!(finished, 1, "снапшот прочитан — доводка не нужна");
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
            &mut |_| {},
            &mut answering(city_json()),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(json, city_json());
        assert!(store.extract_path(&city).exists());
        assert!(!store.snapshot_path(&city, knobs).exists());

        let again = extract(
            &store,
            &city,
            knobs,
            &mut |_| {},
            &mut no_network(),
            &mut |_| {},
        )
        .unwrap();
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
            &mut |_| {},
            &mut answering(city_json()),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(json, city_json());
        assert_eq!(std::fs::read_to_string(&cache).unwrap(), city_json());
    }

    /// `extract` подметает устаревшие файлы своего слага до чтения — то же
    /// правило, что у потока игры; актуальные файлы и чужие имена остаются.
    #[test]
    fn extract_prunes_stale_files_of_its_slug() {
        let temp = TempDir::new("extract-prune");
        let store = Store::at(temp.path());
        let city = scene_extract();
        let knobs = ParseKnobs::DEFAULT;
        let stale = temp.path().join(format!(
            "{}_54.18969_37.59148_7600x5700_v14.json",
            city.slug
        ));
        let foreign = temp.path().join("notes.json");
        std::fs::write(&stale, "stale").unwrap();
        std::fs::write(&foreign, "{}").unwrap();

        let json = extract(
            &store,
            &city,
            knobs,
            &mut |_| {},
            &mut answering(city_json()),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(json, city_json());
        assert!(!stale.exists(), "stale file of the same slug swept");
        assert!(foreign.exists(), "a foreign name is not ours to touch");
        assert!(store.extract_path(&city).exists());
    }
}
