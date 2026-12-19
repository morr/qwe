mod astar;
mod backend;
mod mode;
mod navmesh;
mod northstar;
#[cfg(test)]
mod parity_tests;
mod polymesh;

use bevy::prelude::*;

pub use self::astar::{PathfindingAlgorithm, find_path};
pub use self::backend::{Backend, Walkable, snapshot_stale};
pub use self::mode::{GridMode, MeshMode, NavMode};
pub use self::navmesh::{ArcNavmesh, COST_MULTIPLIER, GatesAndPrune, Navmesh};
pub use self::northstar::{
    NorthstarGrid, build_from_navmesh, find_path_northstar, poll_northstar_build,
    start_northstar_build,
};
pub use self::polymesh::{
    POLYMESH_AGENT_RADIUS_MAX, POLYMESH_AGENT_RADIUS_MIN, POLYMESH_AGENT_RADIUS_STEP, PolyNavmesh,
    PolymeshBuild, PolymeshDebug, PolymeshMiss, SEAM_EPSILON, SEAM_QUANTUM, Seat,
    build_polymesh_for, build_polymesh_from_map, find_path_polymesh, poll_polymesh_build,
    search_polymesh, sync_polymesh_build, warn_portal_off_mesh,
};
use crate::grid::NavtileBase;
use crate::loading::{AppState, PlayPhase, WorldInitSet};
use crate::map::WorldMap;
use crate::prefs::PrefsExt;

/// Ответ асинхронного поиска пути (снимается в
/// `movement::listen_for_pathfinding_tasks`).
#[derive(Debug)]
pub struct PathfindingResult {
    /// Waypoint'ы в мировых метрах, включая стартовую точку. Сеточные
    /// алгоритмы отдают тайлы, и бэкенд переводит их `tile_center`;
    /// полигональный меш отдаёт мировые точки сразу.
    pub path: Option<Vec<Vec2>>,
    pub end_tile: IVec2,
    /// Длительность самого поиска (без ожидания RwLock) — для диагностики.
    pub duration: std::time::Duration,
    /// Почему пути нет, когда его нет. Называет только полигональный меш:
    /// сеточные бэкенды после прунинга не отказываются — всё проходимое
    /// достижимо.
    pub missed: Option<PolymeshMiss>,
}

/// Проходимый тайл в точке или среди 8 соседей — иначе `None`. Просеивание
/// цели: точка, выбранная поведением (вершина контура дома, вход, случайная
/// точка блуждания), лежит на препятствии чаще, чем нет, а нужен от неё лишь
/// соседний свободный тайл.
pub fn find_passable_tile_near(navmesh: &Navmesh, tile: IVec2) -> Option<IVec2> {
    nearest_passable_tile(navmesh, tile, 1)
}

/// Ближайший (по евклидову расстоянию) проходимый тайл в пределах
/// `max_radius` тайлов — одним кольцевым поиском [`nearest_tile_where`],
/// без второго ключа: `()` делает все равные дистанции ничьими, и побеждает
/// просмотренный первым.
pub(crate) fn nearest_passable_tile(
    navmesh: &Navmesh,
    tile: IVec2,
    max_radius: i32,
) -> Option<IVec2> {
    nearest_tile_where(tile, max_radius, |candidate| {
        navmesh.is_passable(candidate.x, candidate.y).then_some(())
    })
}

/// Ближайший к `tile` кандидат в пределах `max_radius` тайлов — кольцевым
/// поиском от `tile` наружу. Кого засчитать, решает `free`: `None` — тайл
/// не кандидат, `Some(key)` — кандидат со ВТОРЫМ ключом `key`.
///
/// Первый ключ — дистанция до `tile` (`dx² + dy²`) — это геометрия самого
/// поиска, замыкание её не считает; его ключ разыгрывает НИЧЬИ: при равной
/// дистанции побеждает меньший `key`, а при равенстве обоих — просмотренный
/// первым (кольцо обходится снизу вверх по `dy`, слева направо по `dx`).
/// Второго мнения нет — передавай `()`, тогда все ничьи решает порядок
/// обхода (`nearest_passable_tile`, снап портала, спасение застрявших);
/// слоты назначения меряют им дистанцию от кандидата до самой пешки —
/// среди одинаково близких к цели слот достаётся тому, кто с её стороны.
///
/// Кольца чебышёвские, а ответ евклидов, поэтому кольцо, в котором нашёлся
/// лучший кандидат, не последнее: у угла кольца `r` расстояние `r·√2`, а в
/// кольце `r + 1` может стоять сосед по прямой на `r + 1`, что ближе уже при
/// `r ≥ 3`. И равные дистанции живут не только внутри кольца: угол (3,4)
/// стоит 25, и прямой сосед (5,0) следующего кольца — столько же. Поэтому
/// ранний выход — когда `ring²` ПЕРЕРОСЛО лучшее найденное, а не дотянулось
/// до него: ближе в следующих кольцах не будет (минимум кольца — его прямой
/// сосед), а равное обязано получить шанс на втором ключе. Без второго
/// ключа лишнее кольцо выбора не меняет — сравнение строгое.
pub fn nearest_tile_where<K: PartialOrd>(
    tile: IVec2,
    max_radius: i32,
    free: impl Fn(IVec2) -> Option<K>,
) -> Option<IVec2> {
    let mut best: Option<(i32, K, IVec2)> = None;
    for ring in 0..=max_radius {
        // ближе, чем `ring`, дальше не будет; равное — успей разыграть
        if let Some((distance, ..)) = &best
            && ring * ring > *distance
        {
            break;
        }
        for dy in -ring..=ring {
            for dx in -ring..=ring {
                // только само кольцо: его внутренность просмотрена раньше
                if dx.abs() != ring && dy.abs() != ring {
                    continue;
                }
                // насыщаем: тайл за пределами `i32` клеток сидит на `i32::MAX`, и
                // `tile + ring` на этом краю переполнял `i32` (правило №184)
                let candidate = tile.saturating_add(IVec2::new(dx, dy));
                let Some(key) = free(candidate) else {
                    continue;
                };
                let distance = dx * dx + dy * dy;
                if best.as_ref().is_none_or(|(best_distance, best_key, _)| {
                    (distance, &key) < (*best_distance, best_key)
                }) {
                    best = Some((distance, key, candidate));
                }
            }
        }
    }
    best.map(|(.., found)| found)
}

/// Есть ли прямая проходимая линия между двумя мировыми точками. Нужна там,
/// где сущность идёт напрямую, минуя тайловый путь (бросок демона), — иначе
/// «напрямик» означало бы сквозь здание.
///
/// Шаг сэмплирования — четверть тайла. Полностью «супернакрытие» не считаем:
/// пропустить можно только срез угла короче четверти тайла, а стоит это
/// вчетверо дешевле.
pub fn line_of_sight(navmesh: &Navmesh, from: Vec2, to: Vec2) -> bool {
    let delta = to - from;
    let steps = (delta.length() / (navmesh.tile_size / 4.0)).ceil() as i32;
    (0..=steps).all(|step| {
        let point = from + delta * (step as f32 / steps.max(1) as f32);
        let tile = navmesh.to_tile(point);
        navmesh.is_passable(tile.x, tile.y)
    })
}

/// Всё нужное для запуска поиска пути одним system-параметром: сеточный
/// navmesh, иерархическая сетка, выбранный алгоритм — и полигональный меш с
/// его тумблером, который перекрывает всё перечисленное, когда готов.
#[derive(bevy::ecs::system::SystemParam)]
pub struct Pathfinder<'w> {
    pub navmesh: Res<'w, ArcNavmesh>,
    pub northstar: Res<'w, NorthstarGrid>,
    pub algorithm: Res<'w, PathfindingAlgorithm>,
    pub poly: Res<'w, PolyNavmesh>,
    pub polymesh: Res<'w, PolymeshDebug>,
}

impl Pathfinder<'_> {
    /// По чему пешки ходят прямо сейчас — [`NavMode`], одно значение вместо
    /// четырёх ресурсов и четырёх разных способов их скомбинировать.
    ///
    /// Единственное место, где эта комбинация вычисляется. Всё, что раньше
    /// ветвилось на `PolymeshDebug::enabled`, спрашивает варианты отсюда.
    pub fn mode(&self) -> NavMode {
        if self.polymesh.enabled {
            return match self.poly.build() {
                Some(mesh) => NavMode::Mesh(MeshMode::Ready(mesh)),
                None => NavMode::Mesh(MeshMode::Pending),
            };
        }
        if !self.algorithm.needs_northstar() {
            return NavMode::Grid(GridMode::Flat);
        }
        match self.northstar.get() {
            Some(grid) => NavMode::Grid(GridMode::Hierarchy(grid)),
            None => NavMode::Grid(GridMode::HierarchyPending {
                wanted: self.northstar.is_missing(),
            }),
        }
    }

    /// Живой снимок активного бэкенда — то, чем симуляция ищет пути и меряет
    /// проходимость, не зная имён ресурсов за ним.
    ///
    /// Симуляции он больше не нужен: она читает готовый снимок ресурсом
    /// [`Backend`], а этот параметр — то, чем снимок собирается (см.
    /// [`refresh_backend`]). Снаружи остаётся только у демо-сцен, которые
    /// строят свой мир сами и лезут к ресурсам навигации напрямую.
    pub fn backend(&self) -> Backend {
        let mode = self.mode();
        Backend::new(
            self.navmesh.0.clone(),
            *self.algorithm,
            mode.hierarchy(),
            mode.mesh(),
        )
    }
}

/// Запускать ли постройку иерархии northstar сейчас. Условие расписания;
/// решение целиком принадлежит [`NavMode`].
pub fn northstar_wanted(pathfinder: Pathfinder) -> bool {
    pathfinder.mode().northstar_wanted()
}

/// Прогонять этот `App` по плоской сетке: ни меша, ни иерархии.
///
/// Одно имя вместо двух внутренних ресурсов навигации. Так это и должно
/// выглядеть снаружи: «по чему ходим» — понятие навигации, а
/// [`PolymeshDebug`] и [`PathfindingAlgorithm`] — её внутренности, которые по
/// инварианту `CONTEXT.md` не должны встречаться вне `navigation/`, `ui/` и
/// загрузочного шва (`loading.rs`, `map/prepare.rs`).
/// Инвариант этот был нарушен, причём в неигровом, но вполне рабочем коде:
/// `determinism::replay::replay_app` называл оба ресурса поимённо, потому что
/// сказать то же самое было больше нечем.
///
/// Сеет и те два ресурса, которые сами по себе ничего не выбирают, но нужны
/// [`Pathfinder`] для валидации параметров: без них обсервер, берущий снимок,
/// падает на ровном месте. Именно из-за них стенды `determinism` перечисляли
/// по четыре имени навигации на тест.
///
/// Берёт `World`, а не `App`: половина вызывающих — тесты на голом мире.
/// Для контекстов вообще без ECS тот же смысл несёт [`Backend::from_grid`].
pub fn use_flat_grid(world: &mut World) {
    world.insert_resource(PathfindingAlgorithm::Astar);
    world.insert_resource(PolymeshDebug {
        enabled: false,
        ..default()
    });
    world.init_resource::<NorthstarGrid>();
    world.init_resource::<PolyNavmesh>();
}

/// «Пути активной навигации — метрические полилинии, а не центры тайлов» —
/// свойство, которым гейтится расталкивание (`movement::separation_runs`):
/// боковой толчок имеет смысл, только когда его не откатит следующий тайловый
/// waypoint.
///
/// Вопрос живёт здесь, а не в таблице [`NavMode`], по одной причине: его
/// потребители — в `MovementPlugin`, который поднимают **без** плагина
/// навигации — в тестах и на стендах, — поэтому собрать полный [`NavMode`] тут
/// не из чего. Отсюда `Option`: нет ресурса — пространство тайловое.
///
/// Отвечает **тумблер** полигонального меша, а не готовность постройки: пока
/// меш строится (0.3–20 с), запросы обслуживает сетка, но мигать
/// расталкиванием на этом переходе хуже, чем доработать полсекунды по-старому.
#[derive(bevy::ecs::system::SystemParam)]
pub struct ContinuousSpace<'w> {
    polymesh: Option<Res<'w, PolymeshDebug>>,
}

impl ContinuousSpace<'_> {
    pub fn is_continuous(&self) -> bool {
        self.polymesh
            .as_ref()
            .is_some_and(|polymesh| polymesh.enabled)
    }
}

/// Посеять ресурс [`Backend`] на входе в мир — до первого кадра, в котором
/// его кто-нибудь спросит.
///
/// Отдельно от [`refresh_backend`], потому что нужен обоим режимам и раньше
/// их: живой диспетчер работает уже в прогреве, а `WorldStarted`, которым
/// пишет детерминированная ветка, случается только на входе в `Live`. Без
/// посева первый кадр мира прошёл бы без ресурса — то есть с молча
/// пропущенными системами.
///
/// Меш здесь чаще всего уже есть: при включённой панели его строит поток
/// загрузки (`map/prepare.rs::polymesh_lane`), и `loading::poll_job` отдаёт
/// его `PolyNavmesh::set_ready` ещё в `Loading`. Сеточный посев — когда панель
/// была выключена на старте потока: тогда постройка идёт асинхронно с этого же
/// `OnEnter`, и её переснимет живая ветка. Панель, изменённая во время
/// загрузки (радиус, `Chunks`), готового меша не убирает: сеется меш под старым
/// ключом, а пересборка под новый стартует тут же; под детерминизмом снимок
/// остаётся при старом радиусе до рестарта (`determinism::on_world_started`).
fn insert_backend(mut commands: Commands, pathfinder: Pathfinder) {
    commands.insert_resource(pathfinder.backend());
}

/// Живая политика ресурса [`Backend`]: переснимать каждый кадр — достроилась
/// иерархия northstar, доехал или отменился полигональный меш, сменился
/// алгоритм.
///
/// `PreUpdate`, а не `Update`: `FixedUpdate` крутится в `RunFixedMainLoop`
/// раньше `Update`, и снимок, обновлённый в `Update`, доставался бы
/// поведению и ходоку кадром позже.
fn refresh_backend(mut backend: ResMut<Backend>, pathfinder: Pathfinder) {
    *backend = pathfinder.backend();
}

/// Смена города: снимок держит `Arc`'и навмеша, иерархии и меша — оставить
/// его значит продержать геометрию старого мира всю загрузку нового.
fn drop_backend(mut commands: Commands) {
    commands.remove_resource::<Backend>();
}

pub struct NavigationPlugin;

impl Plugin for NavigationPlugin {
    fn build(&self, app: &mut App) {
        // без гейта веток обе точки старта иерархии сработали бы разом, см.
        // `MovementPlugin`
        if !app.is_plugin_added::<crate::determinism::DeterminismPlugin>() {
            app.add_plugins(crate::determinism::DeterminismPlugin);
        }

        app
            // снимок активного бэкенда одним ресурсом: посев на входе в мир,
            // живое переснятие каждый кадр, снос на выходе. В
            // детерминированном режиме `refresh_backend` не запускается —
            // там ресурс пишет `WorldStarted` и держит весь прогон
            // (`determinism::on_world_started`)
            .add_systems(
                OnEnter(AppState::Playing),
                insert_backend.in_set(WorldInitSet::Navmesh),
            )
            .add_systems(
                PreUpdate,
                // гейт на мир приезжает с множеством (`gate_pipelines`)
                refresh_backend.in_set(crate::determinism::SimPipeline::Live),
            )
            .add_systems(OnExit(AppState::Playing), drop_backend);

        app.init_resource::<ArcNavmesh>()
            .register_pref::<PathfindingAlgorithm>()
            .register_pref::<NavtileBase>()
            .init_resource::<NorthstarGrid>()
            // navmesh заполняется и прореживается фоновым потоком загрузки
            // (`map/osm/load_thread.rs`) — здесь остаётся только иерархия,
            // которая строится по уже финальной проходимости
            // не раньше конца прогрева: постройка занимает rayon'ом все ядра,
            // и A*, который в это время развозит пешек в кадре, замедляется
            // вдвое (85 мс на поиск против 36 мс в бенче).
            //
            // И только если иерархия выбрана: строится ровно тот бэкенд, по
            // которому ходят (`northstar_wanted`). Переключение алгоритма или
            // возврат с polymesh на сетку запускает постройку тогда же — тем
            // же условием в `Update`, как ленивая постройка меша
            .add_systems(
                OnEnter(PlayPhase::Live),
                start_northstar_build
                    .run_if(northstar_wanted)
                    .in_set(crate::determinism::SimPipeline::Live),
            )
            // в детерминированном режиме — наоборот, на входе в ПРОГРЕВ:
            // прогон обязан целиком пройти на одном бэкенде, а достроившаяся
            // посреди него иерархия поменяла бы пути на полпути. Довод про
            // отбираемые ядра здесь не работает: в этом режиме прогрев ничего
            // не считает (`FixedUpdate` стоит на паузе), и ждать сборку —
            // ровно его работа (см. `loading.rs::poll_warmup`)
            .add_systems(
                OnEnter(PlayPhase::Warmup),
                start_northstar_build
                    .run_if(northstar_wanted)
                    .in_set(crate::determinism::SimPipeline::Deterministic),
            )
            .add_systems(
                Update,
                (
                    // старт раньше опроса: в кадре смены алгоритма опрос
                    // видит уже запущенную сборку, а не статус прошлого кадра
                    start_northstar_build
                        .run_if(in_state(PlayPhase::Live))
                        .run_if(northstar_wanted)
                        .run_if(
                            resource_changed::<PathfindingAlgorithm>
                                .or_else(resource_changed::<PolymeshDebug>),
                        ),
                    poll_northstar_build
                        .after(start_northstar_build)
                        .run_if(|grid: Res<NorthstarGrid>| grid.is_building()),
                ),
            )
            // полигональный меш — основной бэкенд (`PolymeshDebug::enabled`
            // включён по умолчанию), но постройка всё равно асинхронна и
            // условна: выключенная панель не строит ничего, и до готовности
            // меша запросы обслуживает сетка
            .register_pref::<PolymeshDebug>()
            .init_resource::<PolyNavmesh>()
            // восстановленный из настроек enabled: на входе в мир, когда MapData
            // нового города уже вставлена, включённой панели есть что показать.
            // Файл ложится на ресурс при сборке `App` (`prefs::PrefsPlugin`, до
            // всякого расписания), так что поток загрузки читает уже
            // восстановленный ключ (`loading::MeshInputs`) и меш приходит под
            // тем же ключом — тогда здесь всё сходится и ничего не строится.
            // Перестройка с этого `OnEnter` — только если панель была выключена
            // на старте потока или её сменили во время загрузки (BRP: панель
            // до `Live` скрыта)
            .add_systems(
                OnEnter(AppState::Playing),
                sync_polymesh_build
                    .run_if(|debug: Res<PolymeshDebug>| debug.enabled)
                    .in_set(WorldInitSet::Spawn),
            )
            // смена города: оба бэкенда описывают геометрию старого мира
            // (иерархия повела бы прогрев новой карты путями сквозь дома,
            // летящая постройка меша — тем более), чистка здесь, у владельца,
            // а не в `city.rs`; `ArcNavmesh` не в счёт — его перезаливает сам
            // поток загрузки
            .add_systems(OnExit(AppState::Playing), clear_map_backends)
            .add_systems(
                Update,
                (
                    // resource_changed без resource_exists паникует до
                    // загрузки карты (BRP может дёрнуть тумблер в Loading)
                    sync_polymesh_build.run_if(
                        resource_exists::<WorldMap>
                            .and_then(resource_changed::<PolymeshDebug>)
                            .and_then(in_state(AppState::Playing)),
                    ),
                    // опрос после старта: в кадре смены тумблера сборка
                    // уже запущена, а не статус прошлого кадра
                    poll_polymesh_build
                        .after(sync_polymesh_build)
                        .run_if(|poly: Res<PolyNavmesh>| poly.is_building()),
                ),
            );
    }
}

fn clear_map_backends(mut northstar: ResMut<NorthstarGrid>, mut polymesh: ResMut<PolyNavmesh>) {
    northstar.clear();
    polymesh.clear();
}

/// Полуширина квадрата клиренса портала в тайлах: столько тайлов в каждую
/// сторону от центра портала обязаны быть проходимы, чтобы снап выбрал это
/// место. Квадрат шире самого портала настолько, чтобы накрыть окружность, по
/// которой рождаются демоны (`PORTAL_DIAMETER / 2 + PORTAL_RIM_MARGIN`,
/// `demon::systems`), и оставить до её края не меньше полтайла на любом
/// размере навтайла — пин `the_snap_clearance_covers_the_demon_rim`.
///
/// По размеру тайла, а не по живому атомику: снап считает клиренс по снимку
/// той сетки, с которой работает (`Navmesh::tile_size`), офлайн-аудит — по
/// тому же.
pub fn portal_clearance_tiles(tile_size: f32) -> i32 {
    (crate::settings::PORTAL_DIAMETER / 2.0 / tile_size) as i32 + 1
}

/// Ближайший к `position` центр тайла, вокруг которого хватает свободного
/// места для портала. Хинт города (`City::portal_hint`, константы `*_PORTAL_POS`
/// в `city.rs`) мог попасть в здание OSM-карты;
/// снап делает поток загрузки (`map/prepare.rs::fill_navmesh_and_snap_portal`)
/// сразу после заливки navmesh, той же функцией пользуются офлайн-инструменты
/// (`examples/common/mod.rs::build_navmesh`, `examples/bench/pathfinding_bench.rs`,
/// аудит `polymesh_start_area`), чтобы navmesh совпал с игровым.
///
/// Квадрат клиренса считается по сетке до калиток и прунинга. Калитки тайлы
/// только открывают, прунинг — только закрывает: недостижимый карман внутри
/// квадрата сузил бы его задним числом. Тот же аудит проверяет квадрат и
/// после обоих.
///
/// Кольца обходит [`nearest_tile_where`], а не свой цикл: «ближайший» здесь
/// евклидов, а первое кольцо с попаданием — чебышёвское, и его угол на `r·√2`
/// проигрывает прямому тайлу следующего кольца. Промах сдвигал бы и старт
/// BFS `prune_unreachable`, и точку спавна демонов.
///
/// Сетка и только сетка: меш к этому моменту не построен и строится без портала
/// (`map/prepare.rs::polymesh_lane`). Замкнутый двор, вмещающий квадрат клиренса, снап
/// не отличает от площади — портал остаётся в нём, а `prune_unreachable` от него
/// закрывает всё снаружи, если двор закрыт и для сетки; меш такой двор выбрасывает
/// (`polymesh/build.rs`, дыры объединения). Сверка по городам — только аудит
/// `examples/audit/polymesh_start_area` (`on mesh exactly`).
///
/// Радиус агента снап не касается: сетка от него не зависит, а ползунок радиуса
/// перестраивает меш в ходе игры без переснапа портала (`poll_polymesh_build`).
/// Портал, стоявший на меше при 0.2, остаётся на нём и на каждом шаге ползунка
/// (аудит №154: 13 из 13 городов с кешем на 0.3 / 0.4 / 0.5 / 0.6); механизм
/// расхождения — `polymesh::tests`, двор со щелью. Готовая постройка, на которой
/// портал не сидит, пишет строку в лог (`warn_portal_off_mesh`) и ничего не
/// переносит.
pub fn snap_portal_position(navmesh: &Navmesh, position: Vec2) -> Option<Vec2> {
    let start = navmesh.to_tile(position);

    // радиус, в котором вокруг кандидата всё должно быть проходимо:
    // портал и кромка, по которой рождаются демоны
    let clearance = portal_clearance_tiles(navmesh.tile_size);
    let is_clear = |tile: IVec2| {
        (-clearance..=clearance).all(|dx| {
            (-clearance..=clearance).all(|dy| navmesh.is_passable(tile.x + dx, tile.y + dy))
        })
    };

    let search_tiles = (crate::settings::PORTAL_SEARCH_METERS / navmesh.tile_size) as i32;
    nearest_tile_where(start, search_tiles, |tile| is_clear(tile).then_some(()))
        .map(|tile| navmesh.tile_center(tile))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::tile_center;

    /// Тайл за пределами `i32` клеток сидит на насыщенном ключе: кольцо не
    /// переполняет `i32`, свободного рядом нет; сам тайл ищется как обычно.
    #[test]
    fn a_saturated_tile_is_sifted_without_overflow() {
        let edge = IVec2::new(i32::MAX, 0);
        assert_eq!(nearest_tile_where(edge, 1, |_| Option::<()>::None), None);
        assert_eq!(
            nearest_tile_where(edge, 1, |candidate| (candidate == edge).then_some(())),
            Some(edge)
        );
    }

    /// Пустая сетка с одним свободным тайлом — так проверяется, какой именно
    /// тайл выберет кольцевой поиск.
    fn navmesh_with_only(free: &[IVec2]) -> Navmesh {
        let mut navmesh = Navmesh::default();
        for x in 0..navmesh.grid_size.x {
            for y in 0..navmesh.grid_size.y {
                navmesh.set_passable(x, y, false);
            }
        }
        for tile in free {
            navmesh.set_passable(tile.x, tile.y, true);
        }
        navmesh
    }

    /// Полностью закрытая сетка с «полянами» `2*clearance + 1` вокруг каждого
    /// центра: `is_clear` из `snap_portal_position` проходит ровно в центрах, а
    /// поляны разнесены так, что их объединение не даёт лишнего центра.
    fn navmesh_with_portal_spots(centers: &[IVec2]) -> Navmesh {
        let clearance = portal_clearance_tiles(crate::grid::navtile_size());
        let free: Vec<IVec2> = centers
            .iter()
            .flat_map(|centre| {
                (-clearance..=clearance).flat_map(move |dx| {
                    (-clearance..=clearance).map(move |dy| *centre + IVec2::new(dx, dy))
                })
            })
            .collect();
        navmesh_with_only(&free)
    }

    #[test]
    fn the_tile_itself_wins_when_it_is_passable() {
        let navmesh = navmesh_with_only(&[IVec2::new(10, 10), IVec2::new(11, 10)]);
        assert_eq!(
            nearest_passable_tile(&navmesh, IVec2::new(10, 10), 4),
            Some(IVec2::new(10, 10))
        );
    }

    /// Кольца чебышёвские, ответ евклидов: угол кольца 3 (расстояние 4.24)
    /// обязан проиграть прямому соседу из кольца 4 (расстояние 4.0).
    #[test]
    fn a_straight_neighbour_of_the_next_ring_beats_a_corner_of_this_one() {
        let corner = IVec2::new(13, 13);
        let straight = IVec2::new(14, 10);
        let navmesh = navmesh_with_only(&[corner, straight]);
        assert_eq!(
            nearest_passable_tile(&navmesh, IVec2::new(10, 10), 8),
            Some(straight)
        );
    }

    /// Равные дистанции живут и МЕЖДУ кольцами: (3,4) — угол кольца 4 — и
    /// (5,0) — прямой сосед кольца 5 — обе стоят 25. Ранний выход обязан
    /// дойти до кольца 5 («ring² переросло лучшее», а не «дотянулось до
    /// него»), чтобы второй ключ разыграл ничью: пешка стоит у (5,0).
    #[test]
    fn the_second_key_settles_equal_distances_across_rings() {
        let start = IVec2::new(10, 10);
        let diagonal = start + IVec2::new(3, 4);
        let straight = start + IVec2::new(5, 0);
        let navmesh = navmesh_with_only(&[diagonal, straight]);
        let from = tile_center(straight);
        assert_eq!(
            nearest_tile_where(start, 6, |tile| navmesh
                .is_passable(tile.x, tile.y)
                .then(|| (tile_center(tile) - from).length_squared())),
            Some(straight)
        );
    }

    /// Без второго ключа ничья решается порядком обхода: (3,4) просмотрен
    /// раньше (5,0) и остаётся ответом, лишнее кольцо выбор не меняет.
    #[test]
    fn an_equal_distance_without_a_second_key_keeps_the_first_found() {
        let start = IVec2::new(10, 10);
        let diagonal = start + IVec2::new(3, 4);
        let straight = start + IVec2::new(5, 0);
        let navmesh = navmesh_with_only(&[diagonal, straight]);
        assert_eq!(
            nearest_tile_where(start, 6, |tile| navmesh
                .is_passable(tile.x, tile.y)
                .then_some(())),
            Some(diagonal)
        );
    }

    /// Полная ничья — побеждает просмотренный первым: кольцо обходится
    /// снизу вверх по `dy`, слева направо по `dx`, поэтому из одинаково
    /// близких восточного (1,0) и северного (0,1) достаётся восточный.
    #[test]
    fn a_full_tie_goes_to_the_first_scanned_tile() {
        let start = IVec2::new(10, 10);
        let east = start + IVec2::new(1, 0);
        let north = start + IVec2::new(0, 1);
        let navmesh = navmesh_with_only(&[east, north]);
        assert_eq!(
            nearest_tile_where(start, 2, |tile| navmesh
                .is_passable(tile.x, tile.y)
                .then_some(())),
            Some(east)
        );
    }

    /// Первый ключ главнее второго: угол кольца 1 стоит 2 и бьёт прямого
    /// соседа кольца 2 на 4, хотя пешка стоит ровно у второго.
    #[test]
    fn the_first_key_beats_the_second() {
        let start = IVec2::new(10, 10);
        let corner = start + IVec2::new(1, 1);
        let straight = start + IVec2::new(2, 0);
        let navmesh = navmesh_with_only(&[corner, straight]);
        let from = tile_center(straight);
        assert_eq!(
            nearest_tile_where(start, 3, |tile| navmesh
                .is_passable(tile.x, tile.y)
                .then(|| (tile_center(tile) - from).length_squared())),
            Some(corner)
        );
    }

    #[test]
    fn nothing_within_the_radius_means_none() {
        let navmesh = navmesh_with_only(&[IVec2::new(30, 10)]);
        assert_eq!(nearest_passable_tile(&navmesh, IVec2::new(10, 10), 8), None);
    }

    /// Снап портала — тот же евклидов ответ на чебышёвских кольцах: угол
    /// кольца 22 (расстояние 31.11) обязан проиграть прямому тайлу кольца 30
    /// (расстояние 30.0), хотя кольцо 22 просматривается раньше.
    #[test]
    fn the_portal_snaps_past_a_corner_to_a_nearer_straight_spot() {
        let start = IVec2::new(500, 500);
        let corner = start + IVec2::new(22, 22);
        let straight = start + IVec2::new(30, 0);
        let navmesh = navmesh_with_portal_spots(&[corner, straight]);
        assert_eq!(
            snap_portal_position(&navmesh, tile_center(start)),
            Some(tile_center(straight))
        );
    }

    /// Кольцо 0 никуда не делось: подсказка, вокруг которой уже есть клиренс,
    /// не сдвигается.
    #[test]
    fn the_portal_hint_stays_when_it_already_has_clearance() {
        let start = IVec2::new(500, 500);
        let navmesh = navmesh_with_portal_spots(&[start, start + IVec2::new(40, 0)]);
        assert_eq!(
            snap_portal_position(&navmesh, tile_center(start)),
            Some(tile_center(start))
        );
    }

    /// Статус-кво: снап смотрит только на квадрат клиренса по сетке и не отличает
    /// замкнутый двор от площади. Двор здесь — «поляна» `navmesh_with_portal_spots`
    /// (сетка вокруг закрыта), снаружи — один свободный тайл: подсказка остаётся во
    /// дворе, а прунинг от неё закрывает всё снаружи. Так стоит портал двора повтора
    /// (`world_fixtures::crowded_yard`), а меш такой двор выбрасывает целиком —
    /// `tests/determinism.rs`. По живым городам сверяет
    /// `examples/audit/polymesh_start_area` (`on mesh exactly`).
    #[test]
    fn a_hint_inside_a_sealed_yard_stays_and_the_prune_closes_the_world_outside() {
        let centre = IVec2::new(500, 500);
        let outside = centre + IVec2::new(60, 0);
        let mut navmesh = navmesh_with_portal_spots(&[centre]);
        navmesh.set_passable(outside.x, outside.y, true);
        let hint = tile_center(centre);

        assert_eq!(snap_portal_position(&navmesh, hint), Some(hint));
        assert_eq!(
            navmesh.prune_unreachable(hint),
            1,
            "снаружи двора закрылось всё"
        );
        assert!(navmesh.is_passable(centre.x, centre.y), "двор цел");
        assert!(!navmesh.is_passable(outside.x, outside.y), "мир закрыт");
    }

    /// Квадрат клиренса накрывает окружность, по которой рождаются демоны, на
    /// обоих размерах навтайла: от неё до внешнего края квадрата остаётся не
    /// меньше полтайла. Уже — и демон залпа рождался бы у самой кромки
    /// проверенного снапом пятна, а то и за ним.
    #[test]
    fn the_snap_clearance_covers_the_demon_rim() {
        let rim = crate::settings::PORTAL_DIAMETER / 2.0 + crate::settings::PORTAL_RIM_MARGIN;
        for base in [NavtileBase::M2, NavtileBase::M1] {
            let tile = base.size();
            let half = (portal_clearance_tiles(tile) as f32 + 0.5) * tile;
            let spare = half - rim;
            assert!(
                spare >= tile / 2.0,
                "navtile {tile} m: the demon rim at {rim} m leaves only {spare} m \
                 to the edge of the clearance square"
            );
        }
    }
}
