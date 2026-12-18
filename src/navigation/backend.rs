//! Активный бэкенд навигации одним значением — снимок, который можно унести
//! в async-таск поиска или заморозить на весь прогон.

use std::sync::{Arc, RwLock, RwLockReadGuard};

use bevy::prelude::*;

use super::{
    Navmesh, PathfindingAlgorithm, PathfindingResult, PolymeshBuild, find_passable_tile_near,
    find_path, find_path_northstar, line_of_sight, nearest_passable_tile, nearest_tile_where,
    search_polymesh,
};
use crate::settings::RESCUE_SEARCH_TILES;

/// Снимок активного бэкенда навигации: сеточный navmesh с выбранным
/// алгоритмом (и иерархией northstar, когда она построена) — либо
/// полигональный меш, который перекрывает всё сеточное, когда включён и готов.
///
/// Одно значение вместо россыпи ресурсов: потребители симуляции не ветвятся
/// «какой бэкенд включён» — они спрашивают путь, а выбор сделан здесь один
/// раз, при снятии снимка ([`Pathfinder::backend`](super::Pathfinder::backend)).
/// Клон дешёвый (одни `Arc`), значение `Send`: его уносят async-таски поиска.
///
/// Он же — **ресурс**, который читает вся симуляция. Живой режим и
/// детерминированный различаются не типом, а тем, КТО его пишет: в живом
/// [`refresh_backend`](super::refresh_backend) переснимает его каждый кадр в
/// `PreUpdate`, в детерминированном он пишется один раз на `WorldStarted` и
/// держится до конца прогона. Потребителю выбирать не из чего — он берёт
/// `Res<Backend>`.
///
/// **`Default` намеренно нет.** Заглушкой была пустая всюду-проходимая сетка,
/// и однажды она уже стоила прогона, который целиком прошёл сквозь дома
/// (`determinism/replay.rs`, не объявленный `WorldStarted`). Ресурс либо
/// собран из настоящего мира, либо его нет вовсе — и это заметят: система с
/// `Res<Backend>` не пройдёт валидацию параметров, а штатный обработчик
/// ошибок Bevy на этом паникует (тесты и сцена повтора ставят себе
/// `set_error_handler(warn)` и получают предупреждение). Громко и сразу —
/// в отличие от молча неверной геометрии.
///
/// Обратная сторона: **система, берущая этот ресурс, обязана состоять в
/// множестве [`SimPipeline`](crate::determinism::SimPipeline)** — вне мира
/// ресурса нет, а множества везут гейт на мир
/// ([`in_world`](crate::loading::in_world)) вместе с веткой режима, так что
/// своего `in_state` система больше не пишет; на этом уже один раз упал
/// запуск (живая цепочка поиска пути работала в `Loading`). Второй законный
/// читатель — `Option<Res<Backend>>` для того, кто живёт вне мира: так панель
/// Nav читает замороженный снимок ([`snapshot_stale`]).
#[derive(Clone, Resource)]
pub struct Backend {
    /// Тот же `Arc`, что в `ArcNavmesh`: заливка нового города сбрасывает
    /// сетку на месте, поэтому снимок не отстаёт от мира.
    navmesh: Arc<RwLock<Navmesh>>,
    algorithm: PathfindingAlgorithm,
    northstar: Option<Arc<bevy_northstar::prelude::OrdinalGrid>>,
    mesh: Option<Arc<PolymeshBuild>>,
}

impl Backend {
    /// Снимок одной сетки: плоский алгоритм, ни иерархии, ни меша. Ровно то,
    /// что нужно тестам и демо-сценам, — одно значение вместо пяти ресурсов,
    /// из которых собирался `Pathfinder`.
    pub fn from_grid(navmesh: Arc<RwLock<Navmesh>>) -> Self {
        Self {
            navmesh,
            algorithm: PathfindingAlgorithm::Astar,
            northstar: None,
            mesh: None,
        }
    }

    pub(super) fn new(
        navmesh: Arc<RwLock<Navmesh>>,
        algorithm: PathfindingAlgorithm,
        northstar: Option<Arc<bevy_northstar::prelude::OrdinalGrid>>,
        mesh: Option<Arc<PolymeshBuild>>,
    ) -> Self {
        Self {
            navmesh,
            algorithm,
            northstar,
            mesh,
        }
    }

    /// Меш-снимок для тестов: одна сетка и один меш над одной геометрией,
    /// плоский алгоритм. Публичный конструктор с мешем снаружи `navigation`
    /// не нужен: потребители симуляции снимают готовый снимок ресурсом.
    #[cfg(test)]
    pub(crate) fn with_mesh(navmesh: Arc<RwLock<Navmesh>>, mesh: PolymeshBuild) -> Self {
        Self {
            navmesh,
            algorithm: PathfindingAlgorithm::Astar,
            northstar: None,
            mesh: Some(Arc::new(mesh)),
        }
    }

    /// Взгляд на проходимость снимка. Read-лок сетки берётся здесь один раз
    /// — вызывающая система держит значение весь свой прогон (или создаёт
    /// лениво, если нужен не всегда), а не платит за лок на каждый вызов.
    pub fn walkable(&self) -> Walkable<'_> {
        Walkable {
            navmesh: self.grid(),
            mesh: self.mesh.as_deref(),
        }
    }

    /// Read-лок сетки снимка — толерантно к отравлению, как у
    /// [`ArcNavmesh::read`](crate::navigation::navmesh::ArcNavmesh::read):
    /// писатель один (поток загрузки), его паника травит лок навсегда, а
    /// читатели живут только в мире, пущенном после успешной перезаливки.
    fn grid(&self) -> RwLockReadGuard<'_, Navmesh> {
        self.navmesh
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Один поиск пути активным бэкендом — общее тело обоих диспетчеров,
    /// чтобы режимы не разъехались в том, ЧТО именно считается.
    pub fn search(
        &self,
        start_world: Vec2,
        start_tile: IVec2,
        end_tile: IVec2,
    ) -> PathfindingResult {
        let (path, missed, duration) = match &self.mesh {
            Some(mesh) => {
                // цель осталась тайловой (её выбрало поведение по
                // проходимости сетки) — на меше это её центр. Перевод берётся
                // у самой сетки, а не у глобального атомика размера навтайла:
                // задача унесла снимок и переживает смену размера. Лок держится
                // ровно на перевод и снимается до замера.
                let end_world = self.grid().tile_center(end_tile);
                let started_at = std::time::Instant::now();
                let answer = search_polymesh(mesh, start_world, end_world);
                let duration = started_at.elapsed();
                // причина отказа едет с ответом: приёмка считает её в диагностике
                let missed = answer.as_ref().err().copied();
                (answer.ok(), missed, duration)
            }
            None => {
                let (tiles, started_at) = self.grid_path(start_tile, end_tile);
                // метрика снимается сразу после поиска: перевод тайлов в мир
                // берёт лок сетки второй раз, и ожидание писателя (заливка
                // нового города) не должно попасть в замер — тот же уговор,
                // что у [`Self::grid_path`]
                let duration = started_at.elapsed();
                let path = tiles.map(|tiles| {
                    let navmesh = self.grid();
                    tiles
                        .into_iter()
                        .map(|tile| navmesh.tile_center(tile))
                        .collect::<Vec<Vec2>>()
                });
                (path, None, duration)
            }
        };
        PathfindingResult {
            end_tile,
            path,
            duration,
            missed,
        }
    }

    /// Сеточный поиск: иерархия northstar, если она построена, иначе плоский
    /// алгоритм. Возвращает путь в тайлах и момент старта самого поиска —
    /// метрика не должна включать ожидание `RwLock`.
    fn grid_path(
        &self,
        start_tile: IVec2,
        end_tile: IVec2,
    ) -> (Option<Vec<IVec2>>, std::time::Instant) {
        let hierarchical = self.algorithm.needs_northstar();
        if let Some(grid) = self.northstar.as_deref().filter(|_| hierarchical) {
            let started_at = std::time::Instant::now();
            let path = find_path_northstar(
                grid,
                start_tile,
                end_tile,
                self.algorithm == PathfindingAlgorithm::ThetaStar,
            );
            return (path, started_at);
        }
        // сетка northstar ещё строится — до её готовности иерархические
        // алгоритмы обслуживает A*
        let algorithm = if hierarchical {
            PathfindingAlgorithm::Astar
        } else {
            self.algorithm
        };
        let navmesh = self.grid();
        // после захвата лока: метрика — сам поиск, без RwLock
        let started_at = std::time::Instant::now();
        (
            find_path(&navmesh, start_tile, end_tile, algorithm),
            started_at,
        )
    }
}

/// Отстаёт ли замороженный снимок от того, что выбрано, — прогон отвечает не
/// тем бэкендом, который называет панель. Под детерминизмом снимок пишется
/// один раз на объявление мира (`determinism::on_world_started`): рестарт во
/// время постройки или смена `Algo`/`Pathfind` без рестарта после неё
/// оставляют прогон на прежнем снимке до следующего рестарта.
///
/// Снимок честен выбору, когда отвечает тому же разделу — меш включён ровно
/// тогда, когда он в снимке есть, — а на сетке ещё и тому же алгоритму, иерархию
/// под который снимок несёт. Состояние постройки не спрашивается: отметка
/// переживает конец постройки, снимок от этого не меняется.
pub fn snapshot_stale(
    deterministic: bool,
    snapshot: Option<&Backend>,
    polymesh_selected: bool,
    algorithm: PathfindingAlgorithm,
) -> bool {
    snapshot.filter(|_| deterministic).is_some_and(|snapshot| {
        snapshot.mesh.is_some() != polymesh_selected
            || (!polymesh_selected
                && (snapshot.algorithm != algorithm
                    || (algorithm.needs_northstar() && snapshot.northstar.is_none())))
    })
}

/// Чем меряется «свободно» — тем же бэкендом, по которому пешки ходят.
/// Полигональный меш строже сетки: его контуры раздуты на радиус агента, и
/// свободный тайл вплотную к стене на меше уже внутри препятствия. Пока меш
/// строится или выключен, остаётся одна сетка.
pub struct Walkable<'a> {
    navmesh: RwLockReadGuard<'a, Navmesh>,
    mesh: Option<&'a PolymeshBuild>,
}

impl Walkable<'_> {
    pub fn allows(&self, point: Vec2) -> bool {
        let tile = self.navmesh.to_tile(point);
        // сетка первой: индекс в `Vec` против запроса в BVH
        self.navmesh.is_passable(tile.x, tile.y)
            && self.mesh.is_none_or(|mesh| mesh.contains(point))
    }

    /// Есть ли прямая проходимая линия между двумя мировыми точками — для
    /// сущности, идущей напрямую, минуя путь (бросок демона, фильтр смены
    /// цели в погоне).
    ///
    /// Осознанно по сетке даже при меш-бэкенде: проверка стоит в горячих
    /// циклах (решающие тики демонов перебирают кандидатов), и индекс в `Vec`
    /// там уместнее запроса в BVH. Перевод на меш-строгий тест — одна правка
    /// здесь, а не четырёх систем поведения.
    pub fn line_of_sight(&self, from: Vec2, to: Vec2) -> bool {
        line_of_sight(&self.navmesh, from, to)
    }

    /// Просеивание цели: проходимый тайл в точке или среди её 8 соседей —
    /// иначе `None`. Точка, выбранная поведением (вершина контура дома, вход,
    /// случайная точка блуждания), лежит на препятствии чаще, чем нет, а
    /// нужен от неё лишь соседний свободный тайл.
    ///
    /// Тоже осознанно по сетке: цель в обоих бэкендах остаётся тайлом
    /// (identity фильтра устаревших ответов и прихода), посадку старта в меш
    /// даёт метровый допуск полимеш-поиска, а редкий промах цели мимо меша
    /// выражается провалом поиска и ловится штатно.
    pub fn sift_target(&self, tile: IVec2) -> Option<IVec2> {
        find_passable_tile_near(&self.navmesh, tile)
    }

    /// То же просеивание, но радиус кольца задаёт вызов.
    ///
    /// Читатель один — первый выход гуляющего на шторме входа (живой режим,
    /// `human/systems.rs`): бросок прогулки ложится на квартал в ~30% случаев,
    /// кольцо радиуса 1 целиком стоит на доме, и заявка вместо этого кадра
    /// уезжает на следующий. Прогрев (`loading.rs::poll_warmup`) тянет этот
    /// переспрос в кадре, пока trickle первых заявок не иссякнет, — десяток
    /// кадров на шторме. Широкое кольцо ставит заявку тем же кадром; бросков
    /// потока решений оно не делает, так что детерминированному прогону ничего
    /// не меняет — но заявки реплея ведутся по тикам, и читатель там один.
    pub fn sift_target_far(&self, tile: IVec2, max_radius: i32) -> Option<IVec2> {
        nearest_passable_tile(&self.navmesh, tile, max_radius)
    }

    /// Точка доката: продолжать ли катиться за концом пути.
    ///
    /// Осознанно по сетке даже при меш-бэкенде: проверка стоит в цикле ходока
    /// по всем движущимся каждый тик, а докат в раздутое радиусом агента
    /// пространство — штатный вход спасения (`rescue_from_impassable`), как и
    /// прочие прямые сдвиги `SimPosition`.
    pub fn coast_allows(&self, point: Vec2) -> bool {
        let tile = self.navmesh.to_tile(point);
        self.navmesh.is_passable(tile.x, tile.y)
    }

    /// Куда переставить застрявшего. Сперва — снап меша (допуск 0.75 м): в
    /// инфляцию контура пешка попадает сантиметрами, и перебирать за неё тайлы
    /// с запросом в BVH на каждый незачем. Не помог — значит она не у стены, а
    /// внутри дома, и тогда работает кольцевой поиск по тайлам, тот же, что и
    /// на голой сетке.
    pub fn nearest_free_point(&self, point: Vec2) -> Option<Vec2> {
        self.mesh
            .and_then(|mesh| mesh.nearest_free_point(point))
            .filter(|&snapped| self.allows(snapped))
            .or_else(|| {
                nearest_tile_where(
                    self.navmesh.to_tile(point),
                    RESCUE_SEARCH_TILES,
                    |candidate| {
                        self.allows(self.navmesh.tile_center(candidate))
                            .then_some(())
                    },
                )
                .map(|tile| self.navmesh.tile_center(tile))
            })
    }

    /// Садится ли точка на меш тем же круговым допуском, каким поиск сажает
    /// старт запроса (первый шаг `PolymeshBuild::locate`). Без меша — всегда
    /// `true`: сеточный поиск старт не проверяет вовсе.
    ///
    /// С [`Self::allows`](Self::allows) это два разных теста, и они
    /// расходятся: `allows` терпит квадрат из восьми проб вокруг точки,
    /// посадка ищет саму точку, затем кольца вокруг неё — и требует, чтобы
    /// компонента посадки была известна графу. Центр проходимого тайла может
    /// проходить `allows` и не садиться: пешка на нём считается стоящей на
    /// свободном, а поиск с него отказывает на старте.
    pub fn seats_on_mesh(&self, point: Vec2) -> bool {
        self.mesh.is_none_or(|mesh| mesh.seat(point).is_some())
    }

    /// Ближайшая точка, из которой поиск **сможет** стартовать: центр
    /// проходимого тайла, лежащий на меше точно, без кольца проб. Кольцо то же
    /// и с тем же пределом, что у [`Self::nearest_free_point`], — но
    /// признаком годности служит не `allows`, а посадка, потому что искать
    /// приходится как раз там, где `allows` ошибается.
    pub fn nearest_seatable_point(&self, point: Vec2) -> Option<Vec2> {
        let mesh = self.mesh?;
        nearest_tile_where(
            self.navmesh.to_tile(point),
            RESCUE_SEARCH_TILES,
            |candidate| {
                let centre = self.navmesh.tile_center(candidate);
                self.sits_on_mesh(mesh, centre).then_some(())
            },
        )
        .map(|tile| self.navmesh.tile_center(tile))
    }

    /// Центр проходимого тайла, лежащий на меше ровно: посадка возвращает ту
    /// же точку. Допуск — машинный: слой хранит координаты со своим сдвигом, и
    /// обратное сложение не обязано попасть в те же биты.
    fn sits_on_mesh(&self, mesh: &PolymeshBuild, point: Vec2) -> bool {
        let tile = self.navmesh.to_tile(point);
        self.navmesh.is_passable(tile.x, tile.y)
            && matches!(mesh.seat(point), Some(seat) if seat.position.distance_squared(point) < f32::EPSILON)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // сетка по умолчанию — навтайл по умолчанию, так что глобальный перевод
    // здесь совпадает со снимочным и читается короче
    use crate::grid::tile_center;
    use crate::navigation::northstar::tiny_grid;

    /// Сетка с перечисленными заблокированными тайлами под тем же `Arc`, что
    /// держит `ArcNavmesh`.
    fn grid_arc(blocked: &[IVec2]) -> Arc<RwLock<Navmesh>> {
        let mut navmesh = Navmesh::default();
        for tile in blocked {
            navmesh.set_passable(tile.x, tile.y, false);
        }
        Arc::new(RwLock::new(navmesh))
    }

    /// Сеточный снимок с перечисленными заблокированными тайлами — интерфейс
    /// тестируется тем же путём, каким его берут потребители: значение, а не
    /// ресурсы.
    fn grid_backend(blocked: &[IVec2]) -> Backend {
        Backend::from_grid(grid_arc(blocked))
    }

    /// Контракт «путь начинается со старта» держит вся таблица ветвления
    /// `grid_path`: плоские алгоритмы, иерархические до готовности иерархии
    /// (их обслуживает A*) и после неё. На роли иерархии — пустая сетка 8×8:
    /// снимок её размеры с navmesh не сверяет, проверяется только ветвление.
    #[test]
    fn every_algorithm_answers_with_the_point_the_search_starts_from() {
        let (start, goal) = (IVec2::new(1, 1), IVec2::new(6, 1));
        for algorithm in [
            PathfindingAlgorithm::Astar,
            PathfindingAlgorithm::Dijkstra,
            PathfindingAlgorithm::Fringe,
            PathfindingAlgorithm::Bfs,
            PathfindingAlgorithm::Hpa,
            PathfindingAlgorithm::ThetaStar,
        ] {
            for hierarchy in [None, Some(Arc::new(tiny_grid()))] {
                let backend = Backend::new(grid_arc(&[]), algorithm, hierarchy, None);
                let path = backend
                    .search(tile_center(start), start, goal)
                    .path
                    .unwrap_or_else(|| panic!("{algorithm:?}: путь по пустой сетке"));
                assert_eq!(path.first(), Some(&tile_center(start)), "{algorithm:?}");
                assert_eq!(path.last(), Some(&tile_center(goal)), "{algorithm:?}");
            }
        }
    }

    /// Иерархия в снимке — не переключатель «только через неё»: плоский
    /// алгоритм ходит плоско и при готовой иерархии (семь соседних точек на
    /// прямой в шесть тайлов), а Theta* с той же иерархией отвечает двумя
    /// точками — any-angle не обязан стелиться по соседям.
    #[test]
    fn a_flat_algorithm_ignores_a_built_hierarchy() {
        let (start, goal) = (IVec2::new(1, 1), IVec2::new(6, 1));
        let hierarchy = Some(Arc::new(tiny_grid()));

        let backend = Backend::new(
            grid_arc(&[]),
            PathfindingAlgorithm::Astar,
            hierarchy.clone(),
            None,
        );
        let path = backend
            .search(tile_center(start), start, goal)
            .path
            .expect("прямой путь");
        assert_eq!(
            path,
            (1..=6)
                .map(|x| tile_center(IVec2::new(x, 1)))
                .collect::<Vec<_>>()
        );

        let backend = Backend::new(
            grid_arc(&[]),
            PathfindingAlgorithm::ThetaStar,
            hierarchy,
            None,
        );
        let path = backend
            .search(tile_center(start), start, goal)
            .path
            .expect("прямой путь");
        assert_eq!(path, [tile_center(start), tile_center(goal)]);
    }

    /// Пока иерархии нет, иерархические алгоритмы отвечают в точности как A*:
    /// не «похожим путём», а тем же списком — запасная ветка `grid_path`
    /// подменяет алгоритм, а не бэкенд.
    #[test]
    fn until_the_hierarchy_lands_a_hierarchical_algorithm_answers_as_flat_astar() {
        let (start, goal) = (IVec2::new(1, 1), IVec2::new(6, 6));
        let astar = Backend::from_grid(grid_arc(&[]))
            .search(tile_center(start), start, goal)
            .path
            .expect("путь по пустой сетке");
        assert!(astar.len() > 2, "у пути должны быть промежуточные точки");

        for algorithm in [PathfindingAlgorithm::Hpa, PathfindingAlgorithm::ThetaStar] {
            let backend = Backend::new(grid_arc(&[]), algorithm, None, None);
            let path = backend
                .search(tile_center(start), start, goal)
                .path
                .expect("путь по пустой сетке");
            assert_eq!(path, astar, "{algorithm:?}");
        }
    }

    /// Отметка панели — таблица, родственная `freezes_a_fallback`, но снятая
    /// с замороженного снимка, а не с объявления: снимок на строящемся
    /// бэкенде не отвечает выбору и после того, как постройка доедет.
    #[test]
    fn a_frozen_snapshot_is_stale_exactly_when_it_is_not_the_selected_backend() {
        let flat = Backend::from_grid(grid_arc(&[]));
        let on_hierarchy =
            |algorithm| Backend::new(grid_arc(&[]), algorithm, Some(Arc::new(tiny_grid())), None);

        // вне мира снимка нет; живой режим переснимает его каждый кадр
        assert!(!snapshot_stale(
            true,
            None,
            false,
            PathfindingAlgorithm::Astar
        ));
        assert!(!snapshot_stale(
            false,
            Some(&flat),
            true,
            PathfindingAlgorithm::Astar
        ));

        // холодный вход: снимок и есть выбор
        assert!(!snapshot_stale(
            true,
            Some(&flat),
            false,
            PathfindingAlgorithm::Astar
        ));
        assert!(!snapshot_stale(
            true,
            Some(&on_hierarchy(PathfindingAlgorithm::Hpa)),
            false,
            PathfindingAlgorithm::Hpa
        ));

        // рестарт во время постройки иерархии: HPA*/Theta* отвечает плоским A*
        for algorithm in [PathfindingAlgorithm::Hpa, PathfindingAlgorithm::ThetaStar] {
            assert!(snapshot_stale(true, Some(&flat), false, algorithm));
        }
        // выбран меш, снимок сеточный
        assert!(snapshot_stale(
            true,
            Some(&flat),
            true,
            PathfindingAlgorithm::Astar
        ));
        // смена алгоритма без рестарта: снимок ходит по иерархии, выбран плоский
        assert!(snapshot_stale(
            true,
            Some(&on_hierarchy(PathfindingAlgorithm::Hpa)),
            false,
            PathfindingAlgorithm::Astar
        ));
        // плоскому алгоритму иерархия в снимке не мешает
        assert!(!snapshot_stale(
            true,
            Some(&on_hierarchy(PathfindingAlgorithm::Astar)),
            false,
            PathfindingAlgorithm::Astar
        ));
    }

    /// Контракт пути един для обоих бэкендов: мировые точки, стартовая
    /// включена (приёмка срезает её сама).
    #[test]
    fn a_grid_search_returns_world_waypoints_including_the_start() {
        let backend = grid_backend(&[]);
        let start = IVec2::new(10, 10);
        let goal = IVec2::new(13, 10);
        let result = backend.search(tile_center(start), start, goal);
        let path = result.path.expect("прямой путь по пустой сетке");
        assert_eq!(path.first().copied(), Some(tile_center(start)));
        assert_eq!(path.last().copied(), Some(tile_center(goal)));
        assert_eq!(result.end_tile, goal);
    }

    #[test]
    fn a_search_to_an_impassable_goal_fails() {
        let goal = IVec2::new(13, 10);
        let backend = grid_backend(&[goal]);
        let start = IVec2::new(10, 10);
        let result = backend.search(tile_center(start), start, goal);
        assert!(result.path.is_none());
    }

    /// Без меша строгая проверка совпадает с сеточной — и обе видят
    /// заблокированный тайл.
    #[test]
    fn the_walkable_view_answers_by_the_grid_when_there_is_no_mesh() {
        let blocked = IVec2::new(11, 10);
        let backend = grid_backend(&[blocked]);
        let walkable = backend.walkable();
        assert!(!walkable.allows(tile_center(blocked)));
        assert!(!walkable.coast_allows(tile_center(blocked)));
        assert!(walkable.allows(tile_center(IVec2::new(10, 10))));
    }

    /// Просеивание отдаёт сам тайл, когда он проходим, и соседа — когда нет.
    #[test]
    fn sift_target_shifts_a_blocked_tile_to_a_free_neighbour() {
        let blocked = IVec2::new(11, 10);
        let backend = grid_backend(&[blocked]);
        let walkable = backend.walkable();
        assert_eq!(
            walkable.sift_target(IVec2::new(10, 10)),
            Some(IVec2::new(10, 10))
        );
        let shifted = walkable.sift_target(blocked).expect("сосед свободен");
        assert_ne!(shifted, blocked);
        assert!((shifted - blocked).abs().max_element() <= 1);
    }

    #[test]
    fn line_of_sight_is_blocked_by_a_tile_between_the_points() {
        let backend = grid_backend(&[IVec2::new(11, 10)]);
        let walkable = backend.walkable();
        let from = tile_center(IVec2::new(10, 10));
        let to = tile_center(IVec2::new(12, 10));
        assert!(!walkable.line_of_sight(from, to));
        assert!(walkable.line_of_sight(from, from));
    }
}
