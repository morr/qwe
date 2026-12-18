//! Реплей детерминированного режима: один seed — один прогон, тик в тик.
//!
//! Быстрая половина приёмки (`examples/acceptance/determinism_replay.rs`
//! гоняет то же самое на настоящем городе и 20 000 пешках, но минутами):
//! синтетический двор, несколько десятков пешек, полторы виртуальные секунды.
//! Ловит она то, ради чего всё и заведено, — систему, которая осталась в
//! `Update` и трогает состояние симуляции: такая ломает
//! [`frame_rate_does_not_change_the_run`], где число тиков на кадр гуляет от 1
//! до 30 (проверено переносом `move_moving_entities` в `Update` — тест падает).
//!
//! Двор, а не настоящая карта, — потому что проверка сильна ровно настолько,
//! насколько сцена **нелинейна**: разбредясь по километрам, пешки только идут
//! по путям, а ход по пути линеен по времени, и подать его одним кадром или
//! тридцатью безразлично. Расхождение родится на порогах — радиусе паники,
//! броске демона, — а для них толпа и портал должны стоять друг на друге
//! (`world_fixtures::crowded_yard`).
//!
//! Второй по важности — [`a_restart_replays_the_run`]: он гоняет второй прогон
//! в ТОМ ЖЕ `App` и потому ловит состояние, пережившее сброс. Оба дефекта, на
//! которых он впервые сработал, были в самой сборке приложения повтора: мир не
//! объявляли начавшимся (и бэкенд оставался пустой всюду проходимой сеткой), а
//! алгоритм не задавали явно (и достроившаяся иерархия попадала в рестартовую
//! заморозку). Первый класс закрыт с корнем: последовательность запуска мира
//! теперь одна на игру и на повтор (`loading::SimBootPlugin`), и объявить старт
//! забыть нельзя. Второй остаётся намеренным расхождением — повтор пинит
//! плоский A*, см. `determinism::replay`.
//!
//! Сравнение только по `SimTick`, не по кадрам и не по настенным часам.

use bevy::ecs::reflect::ReflectComponent;
use bevy::prelude::*;
use qwe::determinism::replay::{Fingerprint, Progress, replay_app, run_to_tick};
use qwe::grid::tile_center;
use qwe::map::world_fixtures::{Yard, crowded_yard};
use qwe::navigation::{
    Backend, Navmesh, PathfindingAlgorithm, PolyNavmesh, PolymeshDebug, build_polymesh_for,
    snapshot_stale,
};
use qwe::restart::{RestartEvent, RestartPending};

/// Полторы виртуальные секунды: демон из портала (интервал спавна — секунда)
/// успевает появиться и погнаться, а блуждающие — выбрать цель и пойти.
const TICKS: u64 = 96;

/// Пешек — столько, чтобы прогон был живым, но каждая заявка считалась плоским
/// A* на полноразмерной сетке.
const POPULATION: usize = 64;

/// Сколько тиков подаётся за один кадр в «рваном» прогоне. Числа произвольные,
/// важно только их непостоянство: 1 тик — это ~64 fps, 30 — кадр почти в
/// полсекунды.
const RAGGED: [u32; 12] = [1, 7, 3, 12, 1, 30, 2, 5, 19, 1, 9, 4];

/// Навмеш двора — тот же рецепт, что у потока загрузки в игре: заливка по
/// `MapData`, затем прунинг недостижимого от портала.
fn yard_navmesh(yard: &Yard) -> Navmesh {
    let mut navmesh = Navmesh::default();
    navmesh.fill_from_mapdata(&yard.map);
    navmesh.prune_unreachable(yard.portal);
    navmesh
}

fn app(seed: u64) -> App {
    let yard = crowded_yard();
    let navmesh = yard_navmesh(&yard);
    replay_app(yard.map, navmesh, yard.portal, seed, POPULATION)
}

fn run(seed: u64, pattern: &[u32]) -> Fingerprint {
    let mut app = app(seed);
    let print = run_to_tick(&mut app, TICKS, pattern, Progress::Silent);
    assert!(
        print.moving > 0,
        "мир стоит на месте — сравнивать нечего: {print:?}"
    );
    print
}

/// Прогон идёт по НАСТОЯЩЕЙ геометрии, а не по пустой всюду проходимой сетке.
///
/// Тот самый класс дефекта, на котором `a_restart_replays_the_run` сработал
/// впервые: мир не объявляли начавшимся, бэкенд оставался заглушкой, и весь
/// прогон честно и воспроизводимо шёл сквозь дома. Отпечатки при этом
/// совпадали — сравнивать два одинаково неверных мира тесту нечем.
///
/// `Default` у `Backend` больше нет, так что заглушку не собрать; осталось
/// проверить, что ресурс вообще доехал до прогона (без него системы поиска
/// пути молча не запускаются) и что он видит непроходимое непроходимым.
#[test]
fn the_run_gets_a_real_backend_not_an_empty_grid() {
    let navmesh = yard_navmesh(&crowded_yard());

    // во дворе есть здания и стены, так что непроходимое обязано найтись —
    // иначе сама фикстура перестала быть сценой с препятствиями
    let blocked = (0..navmesh.grid_size.x)
        .flat_map(|x| (0..navmesh.grid_size.y).map(move |y| IVec2::new(x, y)))
        .find(|tile| !navmesh.is_passable(tile.x, tile.y))
        .expect("во дворе нет ни одного непроходимого тайла");

    let app = app(1);
    let backend = app
        .world()
        .get_resource::<Backend>()
        .expect("прогон остался без ресурса Backend — системы поиска пути молча не работали бы");
    assert!(
        !backend.walkable().allows(tile_center(blocked)),
        "бэкенд считает проходимым тайл {blocked}, непроходимый в навмеше двора — \
         прогон идёт не по той геометрии"
    );
}

#[test]
fn the_same_seed_replays_tick_for_tick() {
    assert_eq!(run(1, &[1]), run(1, &[1]));
}

/// Главный из трёх: подаёт РАЗНОЕ число тиков за кадр и требует того же
/// отпечатка на том же тике. Первый тест проходил бы и на симуляции, которая
/// целиком висит в `Update`.
#[test]
fn frame_rate_does_not_change_the_run() {
    assert_eq!(run(1, &[1]), run(1, &RAGGED));
}

/// Иначе первые два проходили бы и на симуляции, которая просто стоит.
#[test]
fn a_different_seed_gives_a_different_run() {
    assert_ne!(run(1, &[1]), run(2, &[1]));
}

/// `(seed, ticks, fingerprint)` — записанный прогон двора, каким он был на
/// master в момент записи (решение 49 `docs/decisions.md`). Три зерна, три
/// срока: 640 тиков — 10 сим-секунд, все 64 пешки съедены и толпа ещё движется;
/// 2 560 — 40 сим-секунд, мир почти успокоился; 10 000 — 156 сим-секунд, двор
/// дожил до волн орды (пешек больше исходных 64), в нём снова движение.
///
/// Записано 2026-12-17 звеном №114 на master `b9615fc0` (код поведения —
/// `04fac963`, дальше были только правки документации); строки на 10 000 —
/// звеном №115 тем же днём на master `d3737bd2` (кода поведения с `04fac963`
/// не касались). Срок 20 000 снят и не взят: к нему двор стоит (движется 1–3
/// пешки из трёх проб), а прогон стоит 8,7 с против 2,9 с.
const RECORDED_RUNS: [(u64, u64, Fingerprint); 9] = [
    (
        1,
        640,
        Fingerprint {
            hash: 9_976_722_114_351_410_191,
            killed: 64,
            escaped: 0,
            moving: 60,
        },
    ),
    (
        1,
        2560,
        Fingerprint {
            hash: 7_854_845_865_991_635_100,
            killed: 64,
            escaped: 0,
            moving: 45,
        },
    ),
    (
        1,
        10_000,
        Fingerprint {
            hash: 2_136_539_722_285_212_743,
            killed: 64,
            escaped: 0,
            moving: 64,
        },
    ),
    (
        7,
        640,
        Fingerprint {
            hash: 15_938_113_713_474_693_769,
            killed: 64,
            escaped: 0,
            moving: 54,
        },
    ),
    (
        7,
        2560,
        Fingerprint {
            hash: 5_906_728_248_303_437_325,
            killed: 64,
            escaped: 0,
            moving: 54,
        },
    ),
    (
        7,
        10_000,
        Fingerprint {
            hash: 1_219_735_357_567_416_951,
            killed: 64,
            escaped: 0,
            moving: 66,
        },
    ),
    (
        123_456_789,
        640,
        Fingerprint {
            hash: 1_850_495_736_686_359_058,
            killed: 64,
            escaped: 0,
            moving: 52,
        },
    ),
    (
        123_456_789,
        2560,
        Fingerprint {
            hash: 10_302_281_581_294_686_470,
            killed: 64,
            escaped: 0,
            moving: 45,
        },
    ),
    (
        123_456_789,
        10_000,
        Fingerprint {
            hash: 13_847_336_870_946_112_426,
            killed: 64,
            escaped: 0,
            moving: 62,
        },
    ),
];

/// Золотой отпечаток двора: прогон на записанном зерне стоит ровно там, где
/// стоял, когда его записали.
///
/// Остальные проверки этого файла сравнивают прогоны друг с другом — «тот же
/// seed равен себе» верно и для мира, который тихо стал другим. Здесь сравнение
/// с прошлым: **всякая правка, меняющая поведение, меняет и эти девять строк**,
/// и это единственное место, где она обязана это признать. Порядок такой
/// правки: снять значения на старом коде, обновить `RECORDED_RUNS` на новом,
/// в том же коммите, что и код. Правка, поведения не меняющая (структурная,
/// производительная), строк не трогает — сдвинувшийся отпечаток при ней
/// значит, что посылка «поведение то же» неверна (так №113 нашло, что перенос
/// спавна души и крови из тика меняет победителя двойного убийства).
///
/// Числа верны для машины и сборки, на которых записаны: отпечаток — биты
/// float (контракт не обещает повтора между машинами и компиляторами). Если
/// строки поехали после смены машины, ОС или nightly при нетронутом коде
/// поведения — перезаписать их и назвать причину в комментарии у константы.
#[test]
fn a_recorded_run_keeps_its_fingerprint() {
    for (seed, ticks, recorded) in RECORDED_RUNS {
        let mut app = app(seed);
        let actual = run_to_tick(&mut app, ticks, &[1], Progress::Silent);
        assert_eq!(
            actual, recorded,
            "прогон двора на seed {seed} к тику {ticks} ушёл от записанного: \
             правка поменяла поведение — перезаписать RECORDED_RUNS тем же коммитом"
        );
    }
}

/// «Нажал R — и всё повторилось»: прогон до тика N, `RestartEvent`, снова до
/// N. Отличается от [`the_same_seed_replays_tick_for_tick`] тем, что второй
/// прогон идёт в ТОМ ЖЕ `App`, и потому ловит состояние, пережившее сброс.
#[test]
fn a_restart_replays_the_run() {
    let mut app = app(1);
    let first = run_to_tick(&mut app, TICKS, &[1], Progress::Silent);

    app.world_mut().trigger(RestartEvent::default());
    // рестарт живёт в обсервере — даём кадр на применение команд
    app.update();
    let second = run_to_tick(&mut app, TICKS, &[1], Progress::Silent);

    assert_eq!(first, second);
}

/// Тот же повтор на меше — ветка «меш в замороженном снимке», которой двор не
/// знал: `replay_app` пинит плоский A*. Меш под живую панель кладётся в
/// `PolyNavmesh` до рестарта, рестарт (дверь, которой снимок и замораживается)
/// берёт его в снимок — и прогоны в одном `App` обязаны сойтись: ровный кадр
/// против рваного (приёмник ждёт ответ в `block_on`, и число тиков за кадр не
/// должно доходить ни до поиска, ни до сглаживания пути). Двух прогонов
/// довольно: один прогон на меше стоит ≈1,5 с (до звена №152 — ≈25 с: цена была
/// не в поиске, а в спасении `StartOffMesh`-ответов, где безподсказочный запрос
/// к мещу перебирал все 234 слоя двора — пустые), и каждый лишний — это
/// `check.sh`.
///
/// **Меш этого двора пуст** (звено №152: 234 слоя, 0 полигонов,
/// `contains(portal) == false`). Сборка выбрасывает дыру *объединения*
/// (`shape.first()` — «двор без арки — карман», `references/polymesh.md`), а
/// портал двора стоит внутри такого кармана: сетка достижима от портала и
/// двор держит, меш — нет. Пин всё равно держит своё — замороженный снимок
/// несёт меш, ветка «старт вне меша» и её спасение повторяются, рестарт их
/// сбрасывает, — но сам поиск, коридор и сглаживание пути в нём не работают:
/// каждый ответ — промах. Двор с аркой менял бы записанный мир
/// (`RECORDED_RUNS`) — слово владельца (`docs/deepening-plan.md`).
/// `RECORDED_RUNS` не трогает: записанные строки — плоский A*.
#[test]
fn a_run_on_a_frozen_mesh_backend_replays_after_a_restart() {
    let yard = crowded_yard();
    let mut app = app(1);
    {
        let world = app.world_mut();
        let (radius, chunks) = {
            let debug = world.resource::<PolymeshDebug>();
            (debug.radius(), debug.chunks)
        };
        let build = build_polymesh_for(&yard.map, radius, chunks).expect("без отмены меш строится");
        // статус-кво (№152, №153): меш двора пуст — двор это дыра объединения, портал
        // внутри неё; пины ниже держат снимок, промах и его спасение, но не поиск
        assert!(
            !build.contains(yard.portal),
            "меш двора больше не пуст — портал на меше; перечитать док-комментарий пина"
        );
        world.resource_mut::<PolyNavmesh>().set_ready(build);
        world.resource_mut::<PolymeshDebug>().enabled = true;
    }
    let restart = |app: &mut App| {
        app.world_mut().trigger(RestartEvent::default());
        app.update();
    };

    restart(&mut app);
    assert!(
        !snapshot_stale(
            true,
            Some(app.world().resource::<Backend>()),
            true,
            PathfindingAlgorithm::Hpa
        ),
        "снимок после рестарта обязан нести меш"
    );
    let first = run_to_tick(&mut app, TICKS, &[1], Progress::Silent);
    assert!(
        first.moving > 0,
        "мир на меше стоит — сравнивать нечего: {first:?}"
    );

    restart(&mut app);
    let ragged = run_to_tick(&mut app, TICKS, &RAGGED, Progress::Silent);

    assert_eq!(first, ragged, "меш-прогон зависит от числа тиков за кадр");
}

/// Смена радиуса агента под детерминизмом — **не** рестарт, и отметка панели
/// этого не видит. Так код ведёт себя сегодня; пин закрепляет статус-кво, а не
/// решение: `request_restart_on_config_change` читает только seed и тумблер,
/// перестройка меша идёт в обоих режимах, а замороженный снимок она не трогает
/// — прогон до следующего рестарта ходит по мешу старого радиуса, пока панель
/// читает новый. Отметке «снимок — не выбор» меша под чужим радиусом не видно.
/// Кто решит иначе (рестарт как у seed'а или пометка как у `Algo`) — переворачивает
/// этот пин вместе с правкой.
#[test]
fn a_radius_change_under_determinism_asks_no_restart_and_lights_no_fallback_mark() {
    let yard = crowded_yard();
    let mut app = app(1);
    let old_radius = {
        let world = app.world_mut();
        let (radius, chunks) = {
            let debug = world.resource::<PolymeshDebug>();
            (debug.radius(), debug.chunks)
        };
        let build = build_polymesh_for(&yard.map, radius, chunks).expect("без отмены меш строится");
        // статус-кво (№152, №153): меш двора пуст — двор это дыра объединения, портал
        // внутри неё; пины ниже держат снимок, промах и его спасение, но не поиск
        assert!(
            !build.contains(yard.portal),
            "меш двора больше не пуст — портал на меше; перечитать док-комментарий пина"
        );
        world.resource_mut::<PolyNavmesh>().set_ready(build);
        world.resource_mut::<PolymeshDebug>().enabled = true;
        radius
    };
    // рестарт — дверь, которой снимок и замораживается
    app.world_mut().trigger(RestartEvent::default());
    app.update();
    run_to_tick(&mut app, TICKS, &[1], Progress::Silent);
    let tick_before = app.world().resource::<qwe::determinism::SimTick>().0;

    // слайдер: один шаг вверх (0.2 → 0.3)
    app.world_mut().resource_mut::<PolymeshDebug>().agent_radius = old_radius + 0.1;
    // заказ пишется в `Update`, снимается в `PreUpdate` — после одного кадра флаг ещё виден
    app.update();
    assert!(
        !app.world().resource::<RestartPending>().0,
        "смена радиуса рестарта не заказывает"
    );

    // перестройка асинхронная: крутим кадры, пока не встанет меш нового радиуса.
    // Потолок — страховка от зависания, не ожидаемое время: двор крошечный
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let world = app.world();
        let built = world.resource::<PolyNavmesh>().built_radius();
        let wanted = world.resource::<PolymeshDebug>().radius();
        if built == wanted {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "меш под новый радиус не построился за 60 с: {built} против {wanted}"
        );
        app.update();
    }
    assert!(!app.world().resource::<PolyNavmesh>().is_building());

    let world = app.world();
    assert!(
        world.resource::<qwe::determinism::SimTick>().0 > tick_before,
        "прогон не начинался заново: тики копились"
    );
    assert!(
        !snapshot_stale(
            true,
            Some(world.resource::<Backend>()),
            true,
            PathfindingAlgorithm::Hpa
        ),
        "отметка не горит: для неё «меш есть», а радиус не смотрится"
    );
}

/// Тот же отпечаток через штатный слот рестарта — `PreUpdate` после
/// `InputSystems`, а не прямое событие из мира: так рестарт приходит в игре.
/// Клавишу R этот прогон не нажимает: здесь нет ни `InputPlugin`, ни `DevPlugin`
/// (`replay.rs`), путь клавиши — настоящий и виртуальный — пинается в
/// `restart.rs::tests`; флаг — та же дверь.
#[test]
fn a_restart_through_the_preupdate_slot_replays_the_run() {
    let mut app = app(1);
    let first = run_to_tick(&mut app, TICKS, &[1], Progress::Silent);

    app.world_mut().resource_mut::<RestartPending>().0 = true;
    app.update();
    let second = run_to_tick(&mut app, TICKS, &[1], Progress::Silent);

    assert_eq!(first, second);
    assert!(
        !app.world().resource::<RestartPending>().0,
        "флаг снят слотом"
    );
}

/// Сводка мира для [`a_restart_rebuilds_the_same_world`]: сколько сущностей
/// носит каждый набор компонентов проекта, и значение каждого ресурса.
///
/// Отпечаток прогона видит ровно то, что в него входит (`PawnId`, позиции,
/// состояние движения, счётчики исходов). Трупы, кровь, чанки и всё состояние,
/// живущее в ресурсах (расписания, очереди), ему невидимы — здесь они строкой.
/// Не отражённые ресурсы (`Backend`, `FarCrowdField`, `DestinationClaims`…)
/// входят именем с пометкой: пин видит, что ресурс пережил рестарт, но не его
/// содержание.
///
/// Два исключения — то, что пережить рестарт вправе: заводные часы (накопленное
/// время прогона, не состояние мира) и души — `SoulMote` гаснет по своему
/// таймеру, `restart.rs` их не трогает.
fn world_rows(world: &World) -> Vec<String> {
    let components = world.components();
    let mut archetypes: std::collections::BTreeMap<String, usize> = Default::default();
    for archetype in world.archetypes().iter() {
        let count = archetype.entities().len();
        if count == 0 {
            continue;
        }
        let mut names: Vec<String> = archetype
            .components()
            .iter()
            .filter_map(|id| components.get_info(*id))
            .map(|info| info.name().to_string())
            .filter(|name| name.starts_with("qwe::"))
            .collect();
        if names.is_empty() || names.contains(&"qwe::human::soul::SoulMote".to_string()) {
            continue;
        }
        names.sort();
        *archetypes.entry(names.join(", ")).or_default() += count;
    }

    let registry = world.resource::<AppTypeRegistry>().clone();
    let registry = registry.read();
    let mut resources: Vec<(String, String)> = Vec::new();
    for (id, entity) in world.resource_entities().iter() {
        let Some(info) = world.components().get_info(id) else {
            continue;
        };
        let name = info.name().to_string();
        if name.starts_with("bevy_time::time::Time") {
            continue;
        }
        let value = info
            .type_id()
            .and_then(|type_id| registry.get(type_id))
            .and_then(|registration| registration.data::<ReflectComponent>())
            .and_then(|reflect| reflect.reflect(world.get_entity(entity).expect("resource entity")))
            .map(|value| format!("{value:?}"))
            .unwrap_or_else(|| "<not reflected>".to_string());
        resources.push((name, value));
    }
    resources.sort();

    let mut rows: Vec<String> = archetypes
        .iter()
        .map(|(names, count)| format!("{count:6}  {names}"))
        .collect();
    rows.extend(
        resources
            .iter()
            .map(|(name, value)| format!("{name} = {value}")),
    );
    rows
}

/// «Нажал R — и мир собрался заново»: прогон до тика N, `RestartEvent`, снова
/// до N — и весь мир, каким его видит ECS, а не только отпечаток прогона.
///
/// [`a_restart_replays_the_run`] держит членство сбросов `WorldStarted` снаружи
/// ровно настолько, насколько расходится то, что входит в отпечаток: сброс,
/// затрагивающий только трупы, кровь или ресурс вне счётчиков исходов, ему
/// не виден (проверено мутацией: убрать `CorpseTag` из деспавна `on_restart` —
/// трупы прошлого прогона переживают рестарт, отпечаток в отпечаток, а здесь
/// лишняя строка с `qwe::human::CorpseTag`).
///
/// Второй прогон идёт в ТОМ ЖЕ `App` — как и у отпечатка, поэтому ловит
/// состояние, пережившее сброс, а не отличия двух сборок.
#[test]
fn a_restart_rebuilds_the_same_world() {
    let mut app = app(1);
    let first = run_to_tick(&mut app, TICKS, &[1], Progress::Silent);
    assert!(
        first.killed > 0,
        "в прогоне не было смертей — после рестарта не с чем сравнивать трупы и кровь: {first:?}"
    );
    let fresh = world_rows(app.world());

    app.world_mut().trigger(RestartEvent::default());
    // рестарт живёт в обсервере — даём кадр на применение команд
    app.update();
    run_to_tick(&mut app, TICKS, &[1], Progress::Silent);
    let restarted = world_rows(app.world());

    let mut drift: Vec<String> = Vec::new();
    for row in &fresh {
        if !restarted.contains(row) {
            drift.push(format!("- {row}"));
        }
    }
    for row in &restarted {
        if !fresh.contains(row) {
            drift.push(format!("+ {row}"));
        }
    }
    assert!(
        drift.is_empty(),
        "после рестарта мир не такой, как свежий прогон на том же тике:\n{}",
        drift.join("\n")
    );
}
