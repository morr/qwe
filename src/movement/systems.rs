use bevy::prelude::*;
use bevy::settings::{ReflectSettingsGroup, SettingsGroup};
use derive_more::{Deref, DerefMut};

use crate::camera::Viewport;
use crate::diagnostics::{SIM_MOVE_MS, SimMeasure};
use crate::human::FarTag;
use crate::map::z::unit_z;
use crate::movement::components::{BodyScale, Movable, MovableStateMovingTag};
use crate::movement::position::{PawnEdit, PawnGrids, PreviousSimPosition, SimPosition};
use crate::navigation::{Backend, Walkable};
use crate::rng::Species;

/// Движение в `FixedUpdate`, двигает `SimPosition` по waypoint'ам пути.
///
/// `MovableStateMovingTag` означает «есть путь или докат», а не «состояние
/// `Moving`»: при перепрокладке на ходу состояние уже `Pathfinding`, а идти
/// по старому пути — и докатывать за его концом — надо до прихода нового.
///
/// **Докат**: путь дожёван, а состояние ещё `Pathfinding` — ответ поиска
/// опаздывает (конвейер заявка → диспетчер → таск → приёмка стоит 2–3 кадра,
/// на 30x это 1–1.5 виртуальных секунды). Вместо остановки сущность
/// продолжает двигаться по `last_direction`, пока тайл впереди проходим:
/// бегущий и так бежит «прочь», демону докат к жертве только на пользу, а
/// видимое «бежит — замер — бежит» исчезает. Пришедший ответ (`to_moving`)
/// или `PathfindingError` завершают докат штатно.
///
/// Заодно ведёт обе пешечные сетки — через хвост шага
/// ([`PawnEdit::apply_step`]): где именно проходит граница «сдвинулся» и
/// «переехал», решает `SpatialGrid::moved`, а не эта система. Сетки в
/// [`PawnGrids`] — `Option`: плагин движения используется в тестах без
/// `SpatialPlugin`.
#[allow(clippy::too_many_arguments)]
pub fn move_moving_entities(
    mut commands: Commands,
    mut diagnostics: bevy::diagnostic::Diagnostics,
    backend: Res<Backend>,
    mut grids: PawnGrids,
    separation: Res<super::separation::SeparationStyle>,
    pushes: super::separation::SeparationInput,
    lab: Res<super::separation::SeparationLab>,
    human_style: Res<crate::human::HumanStyle>,
    mut query: Query<
        (
            Entity,
            &mut Movable,
            &mut SimPosition,
            &mut PreviousSimPosition,
            &BodyScale,
            // вид решает, в какую из сеток шаг отчётится; пишет его дверь
            Option<&Species>,
        ),
        // дальняя пешка шагает своим срезом (`human/lod.rs`) с dt = K тиков;
        // шаг тика её не трогает
        (With<MovableStateMovingTag>, Without<FarTag>),
    >,
    time: Res<Time>,
) {
    let _measure = SimMeasure::new(&mut diagnostics, &SIM_MOVE_MS);
    let walkable = backend.walkable();
    // «дошёл» с допуском в дистанцию покоя: точнее неё пешки друг к другу не
    // подпускает само расталкивание, так что требовать точный тайл — значит
    // не засчитывать приход столкнутому с тайла в последний момент
    let tuning_for = |rest| super::step::StepTuning {
        rest,
        arrive_slack: lab.experiments.arrive_slack,
        steer_release: lab.steer_release,
        slide: lab.experiments.slide,
    };
    // дистанция покоя берётся с самой пешки (`BodyScale`): движение не знает
    // видов, поэтому тестовому ходоку не достаётся демонский допуск только
    // потому, что он не человек
    let human_radius = human_style.body_radius();
    let pushes = pushes.reader(separation.hold, lab.experiments.slide);
    let dt = time.delta_secs();

    for (entity, mut movable, mut sim_position, mut previous, body, species) in &mut query {
        let was_at = sim_position.get();
        let mut position = was_at;
        let outcome = super::step::step_along_path(
            &mut movable,
            &mut position,
            dt,
            pushes.modifiers_for(entity),
            tuning_for(body.rest(human_radius)),
            &walkable,
        );
        PawnEdit {
            entity,
            movable: &mut movable,
            sim_position: &mut sim_position,
            previous: &mut previous,
            commands: &mut commands,
            species: species.copied(),
        }
        .apply_step(&mut grids, position, outcome);
    }
}

/// Переезд одной сущности на ближайший свободный тайл, если она стоит в
/// непроходимом. `true` — переехала.
///
/// Попасть внутрь препятствия можно не одним способом: спавн просеивает тайлы
/// по сетке, но пешку ставит в центр тайла, чей край может быть уже внутри дома
/// (заливка метит тайл по центру); постройка меша с новым радиусом агента
/// раздувает контуры под уже стоящими пешками; докат за концом пути и бросок
/// демона двигают `SimPosition` напрямую. Лечить каждый вход отдельно
/// бессмысленно — итог один: поиск из непроходимого старта не находит пути,
/// поведение выбирает новую цель, поиск снова не находит, и так навсегда.
///
/// Переезд ставит и `PreviousSimPosition`: иначе интерполяция протянула бы
/// пешку через полгорода за один кадр. Старый путь сбрасывается — он ведёт из
/// места, где сущности больше нет.
pub(super) fn rescue_from_impassable(
    walkable: &Walkable,
    pawn: &mut PawnEdit<'_, '_, '_>,
    grids: &mut PawnGrids,
) -> bool {
    if walkable.allows(pawn.sim_position.get()) {
        return false;
    }
    // не нашлось — оставляем как есть: телепорт за пределы кольца увёл бы
    // пешку дальше, чем она вообще могла бы дойти
    let Some(free) = walkable.nearest_free_point(pawn.sim_position.get()) else {
        return false;
    };
    relocate(pawn, grids, free);
    true
}

/// Спасение пешки, чей старт не садится на меш
/// (`PolymeshMiss::StartOffMesh`), — на точку, откуда поиск стартовать
/// сможет. Выходит за [`rescue_from_impassable`] ровно одним: место пешки
/// может быть признано свободным (`allows`) и всё равно не садиться на меш
/// ([`Walkable::seats_on_mesh`]) — это два разных теста.
///
/// На таком месте пешка до 2026-12-12 стояла вечно: поиск отказывал на старте,
/// спасение её не видело, поведение выбирало новую цель — и снова, по одной
/// заявке на каждый ответ. Туда её могло поставить и само спасение: кольцо
/// [`Walkable::nearest_free_point`] сажает на ближайший центр тайла,
/// проходящий `allows`, — а с такого центра поиск может не стартовать.
/// Белгород, №92 после правила сдачи: один демон подал ~450 отказов на каждые
/// 100 тыс. ответов, полпрогона с одного тайла.
///
/// `true` — переехала. `false` — в пределах кольца нет ни одной точки, точно
/// лежащей на меше; вызывающий оставляет пешку в покое, как и раньше.
pub(super) fn rescue_unseatable(
    walkable: &Walkable,
    pawn: &mut PawnEdit<'_, '_, '_>,
    grids: &mut PawnGrids,
) -> bool {
    let from = pawn.sim_position.get();
    let Some(free) = walkable.nearest_seatable_point(from) else {
        return false;
    };
    // `allows` здесь считается только ради строки журнала: это BVH-запрос, а
    // решению он не нужен — пешку признал застрявшей сам поиск
    debug!(
        entity = %pawn.entity,
        ?from,
        ?free,
        allowed = walkable.allows(from),
        "pawn could not be seated on the mesh; moved to the nearest seatable tile"
    );
    relocate(pawn, grids, free);
    true
}

/// Спасение — телепорт: оба конца интерполяции на новой точке, сетка вида
/// узнаёт новое место (`insert`) от двери. Старый путь сбрасывается — он ведёт
/// из места, где сущности больше нет.
fn relocate(pawn: &mut PawnEdit<'_, '_, '_>, grids: &mut PawnGrids, free: Vec2) {
    pawn.teleport(grids, free);
    pawn.movable.to_idle(pawn.entity, pawn.commands, false);
}

/// Полный скан населения — на каждой готовой постройке полигонального меша:
/// это единственный момент, когда проходимость меняется под уже стоящими
/// пешками (контуры раздуваются на радиус агента, и свободный тайл у стены
/// уходит внутрь препятствия).
///
/// Отдельного скана на входе в мир нет, но первый кадр мира — тот же
/// момент: при включённой панели полимеша его строит поток загрузки
/// (`map/prepare.rs::polymesh_lane`), `loading::poll_job` сдаёт готовый меш
/// через `PolyNavmesh::set_ready` ещё в `Loading`, а тот поднимает
/// `generation` — на первом кадре `polymesh_rebuilt` истинен. Но на этом
/// кадре проход пуст: население рожает насос расселения партиями
/// (`pump_pending_population`, `SPAWN_BATCH` за кадр), ребра между ним и
/// сканом нет, и на практике скан идёт первым — на Туле при радиусах 0,5 и
/// 0,6 проба видела 0 пешек (№166). Население целиком входит в мир сеточным
/// предикатом, и скан на этой постройке его уже не увидит; первых застрявших
/// ловит провал поиска, полный проход — следующая постройка (смена радиуса:
/// Тула, ~200 тыс., середина прогона — 1487 на 0,6, 1620 на 0,4, 590 на
/// 0,3, 80–116 мс). Проход не повторяет предикат спавна:
/// `spawn_population` выбирает тайлы по `is_passable` и ставит пешку в центр
/// выбранного тайла, а `allows` при меше в бэкенде требует ещё и `contains` —
/// центр тайла вплотную к стене на раздутых контурах уже внутри препятствия.
/// Сетка к этому моменту финальна (заливка и прунинг сделаны тем же потоком).
/// Без готового меша (панель была выключена на старте потока) на входе сеется
/// одна сетка и прохода нет — скан придёт с первой завершённой постройкой.
///
/// В остальное время застрявших ловит провал поиска
/// (`listen_for_pathfinding_tasks`), и вне готовых построек проход по
/// 20 000 сущностей не повторяется: следующая завершённая постройка (смена
/// радиуса агента) — следующий проход.
pub fn rescue_trapped_entities(
    mut commands: Commands,
    backend: Res<Backend>,
    mut grids: PawnGrids,
    mut query: Query<(
        Entity,
        &mut SimPosition,
        &mut PreviousSimPosition,
        &mut Movable,
        Option<&Species>,
    )>,
) {
    let walkable = backend.walkable();
    let started = std::time::Instant::now();
    let mut rescued = 0;
    for (entity, mut sim_position, mut previous, mut movable, species) in &mut query {
        let mut pawn = PawnEdit {
            entity,
            movable: &mut movable,
            sim_position: &mut sim_position,
            previous: &mut previous,
            commands: &mut commands,
            species: species.copied(),
        };
        if rescue_from_impassable(&walkable, &mut pawn, &mut grids) {
            rescued += 1;
        }
    }
    if rescued > 0 {
        info!(
            "rescued {rescued} entities standing in impassable places in {:?}",
            started.elapsed()
        );
    }
}

/// Отдала ли постройка меша **новый** результат с прошлого прохода — таск
/// панели (`poll_polymesh_build`) или поток загрузки
/// (`PolyNavmesh::set_ready`, до входа в мир). `resource_changed` здесь не
/// годится: `sync_polymesh_build` берёт `ResMut<PolyNavmesh>` и на старте
/// постройки, и на отмене, а геометрия меняется ровно тогда, когда растёт
/// `generation`.
pub fn polymesh_rebuilt(poly: Res<crate::navigation::PolyNavmesh>, mut seen: Local<u32>) -> bool {
    let current = poly.generation();
    let rebuilt = current != *seen;
    *seen = current;
    rebuilt
}

/// Визуальная позиция: лерп между прошлым и текущим фиксированным шагом,
/// плюс y-сортировка (z от y). Живёт в `AfterFixedMainLoop`.
///
/// Дальние (`FarTag`) не интерполируются: спрайт скрыт, а на promote
/// `Transform` ставится из `SimPosition` одним движением — устаревший
/// `PreviousSimPosition` не должен тянуть пешку через полкадра.
pub fn interpolate_movable_transforms(
    time: Res<Time<Virtual>>,
    fixed_time: Res<Time<Fixed>>,
    mut query: Query<(&mut Transform, &SimPosition, &PreviousSimPosition), Without<FarTag>>,
) {
    // на паузе позиции не меняются и доля оверстепа стоит — лерп выдаёт те же
    // значения, что уже в трансформах, но платит за это проходом по всем
    // пешкам каждый кадр (замер 11.2026: ~0.15–0.3 мс на 20k+ населения)
    if time.is_paused() {
        return;
    }
    let alpha = fixed_time.overstep_fraction();

    for (mut transform, sim_position, previous) in &mut query {
        let rendered = previous.get().lerp(sim_position.get(), alpha);
        if transform.translation.truncate() == rendered {
            continue;
        }
        transform.translation = rendered.extend(unit_z(rendered.y));
    }
}

/// `SimPosition` инициализируется из `Transform`: позицию при спавне задают
/// трансформом.
///
/// Рождение — телепорт по представлению двери: оба конца сходятся на точке
/// спавна. Отчёт в сетку вида (`insert`) идемпотентен с сеточным обсервером —
/// тот вставляет пешку по тому же `Transform`, и что сработает первым,
/// сетка получит одно и то же.
pub fn on_movable_added_init_sim_position(
    event: On<Add<Movable>>,
    mut commands: Commands,
    mut grids: PawnGrids,
    mut query: Query<(
        &Transform,
        &mut SimPosition,
        &mut PreviousSimPosition,
        &mut Movable,
        Option<&Species>,
    )>,
) {
    let Ok((transform, mut sim_position, mut previous, mut movable, species)) =
        query.get_mut(event.entity)
    else {
        return;
    };
    let mut pawn = PawnEdit {
        entity: event.entity,
        movable: &mut movable,
        sim_position: &mut sim_position,
        previous: &mut previous,
        commands: &mut commands,
        species: species.copied(),
    };
    pawn.teleport(&mut grids, transform.translation.truncate());
}

// Внешность гизмо путей — цвет, геометрия стрелки и запас кадра — живёт рядом
// с рисунком, а не в `settings.rs`: так же лежат `DOOR_COLOR`/
// `DOOR_MARKER_RADIUS`/`DOORS_VIEW_SCREENS` (`ui/debug/overlays.rs`) и
// константы оверлеев навигации. Запас у КАЖДОГО гейта видимости свой по
// построению — док `camera::Viewport::of` и таблица шести гейтов в скилле
// navigation-deep; тот же довод, что у `movement::VIEW_MARGIN`. Симуляции ни
// одно из трёх чисел не меняет.
/// Цвет пути — фиолетовый полупрозрачный: жёлтый на этой карте не читался.
pub const MOVEPATH_COLOR: Color = Color::srgba(0.9, 0.2, 0.9, 0.7);
/// Длина «крыльев» стрелки на конце пути; на коротком последнем сегменте
/// ужимается до половины его длины, иначе наконечник перекрывает сам путь.
pub const MOVEPATH_ARROW_TIP: f32 = 4.0;
/// Пути рисуются на текущем экране и на соседних: 3 × 3 экрана вокруг камеры,
/// то есть полуразмер кадра ×3 по каждой оси.
const MOVEPATH_VIEW_SCREENS: f32 = 3.0;

/// Отрисовка путей движущихся сущностей; в финальной сцене выключена,
/// переключается клавишей M (и вместе с doors — клавишей G). Строка тумблера
/// стоит в Debug-вкладке (`ui/debug/`), чей дженерик строки читает значение
/// через `Deref`/`DerefMut`.
///
/// Это настройка игрока, а не состояние прогона: хранится в `settings.toml`
/// (`debug.movepath`), переживает рестарт, смену города и перезапуск, и ни
/// один сброс `WorldStarted` её не трогает. Гасит её только `reset` вкладки.
#[derive(Resource, Reflect, SettingsGroup, Default, Deref, DerefMut)]
#[reflect(Resource, SettingsGroup, Default)]
#[settings_group(group = "debug", key = "movepath")]
pub struct DrawMovePaths(pub bool);

pub fn toggle_draw_move_paths(mut draw: ResMut<DrawMovePaths>) {
    draw.0 = !draw.0;
    info!("draw move paths: {}", draw.0);
}

/// Тумблер [`DrawMovePaths`] висит условием запуска на регистрации
/// (`movement/mod.rs`), а не проверяется здесь: система просит `Viewport` и
/// `Gizmos`, и на стенде без рендера выключенная косметика иначе не проходила
/// бы валидацию параметров каждый кадр. Гейта состояния у читателя нет: это
/// гизмо, сущностей не спавнит, а вне мира запрос пешек пуст.
pub fn draw_move_paths(
    frame: Res<Viewport>,
    mut gizmos: Gizmos,
    query: Query<(&SimPosition, &Movable), With<MovableStateMovingTag>>,
) {
    let view = frame.with_margin(MOVEPATH_VIEW_SCREENS);

    for (sim_position, movable) in &query {
        // на всю карту это десятки тысяч линий за кадр; за соседним экраном
        // путь всё равно не увидеть
        if !view.contains(sim_position.get()) {
            continue;
        }
        // как в zxc: промежуточные сегменты — линии, последний — стрелка
        // в сторону цели
        let last = movable.path.len().saturating_sub(1);
        let mut prev = sim_position.get();
        for (index, &next) in movable.path.iter().enumerate() {
            if index < last {
                gizmos.line_2d(prev, next, MOVEPATH_COLOR);
            } else {
                gizmos
                    .arrow_2d(prev, next, MOVEPATH_COLOR)
                    .with_tip_length(MOVEPATH_ARROW_TIP.min(prev.distance(next) * 0.5));
            }
            prev = next;
        }
    }
}
