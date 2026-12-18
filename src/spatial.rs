//! Пространственные сетки для поиска ближайших демонов/людей без O(люди ×
//! демоны). Ячейка 60 м: поиск с радиусом паники (60 м) обходят 3 × 3
//! соседних ячеек, а более широкий радиус сам расширяет кольцо — радиус
//! успокоения (90 м) обходят 5 × 5. «Ячейка не меньше радиуса» условием
//! поиска поэтому не является.
//!
//! Ячейка хранит только `Entity` — позицию кандидата потребитель читает
//! живьём из `SimPosition` через замыкание `pos_of`. Хранить `Vec2` в ячейке
//! нельзя, не пересобирая сетку каждый тик: позиция протухала бы на величину
//! до размера ячейки, и погоня/паника промахивались бы молча.
//!
//! Обе пешечные сетки ведутся инкрементально: спавн и смерть — observers на
//! `Human`/`Demon`, сдвиг — из шага движения (ближнего и среза дальних), из
//! расталкивания и из броска демона, все через [`SpatialGrid::moved`], который
//! и решает, что считать переездом (редкое событие: гуляющий пересекает
//! 60-метровую ячейку раз в ~21 виртуальную секунду). Спасение из непроходимого
//! — телепорт: оно ставит сущность в сетку заново через [`SpatialGrid::insert`].
//! Сетка демонов до фазы 6 плана ×10
//! (`docs/population-x10-plan.md`) пересобиралась целиком — при ~100 демонах
//! пересборка была дешевле бухгалтерии; на 3500 демонах она сама стала
//! строкой dissect-а, и оба вида живут по одним правилам.
//!
//! У сетки людей есть дорожка мирных — флаг слот в слот с сущностями клетки
//! ([`SpatialGrid::lane`]), только у не бегущих: флаг идёт за `FleeRepath` —
//! встал, пешка вне дорожки, снят — в дорожке (№129). Начало паники спрашивает
//! одну дорожку: бегущий стоит один тест флага, а не `Query::get`, и порядок
//! спрашиваемых — порядок самой клетки.

use std::marker::PhantomData;

use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use crate::demon::Demon;
use crate::human::{FleeRepath, Human, HumanWanderTag};
use crate::movement::SimPosition;
use crate::settings::MAP_SIZE;

pub const CELL_SIZE: f32 = 60.0;

const GRID_WIDTH: i32 = (MAP_SIZE.x / CELL_SIZE) as i32 + 1;
const GRID_HEIGHT: i32 = (MAP_SIZE.y / CELL_SIZE) as i32 + 1;

/// Ячейка сетки по мировой позиции; выходы за карту прижимаются к краю.
/// Наружу не выставлена: со стороны её спрашивают только плоским индексом
/// ([`cell_index`]); «пересечена ли граница» — [`SpatialGrid::moved`].
fn cell_of(pos: Vec2) -> IVec2 {
    IVec2::new(
        ((pos.x / CELL_SIZE) as i32).clamp(0, GRID_WIDTH - 1),
        ((pos.y / CELL_SIZE) as i32).clamp(0, GRID_HEIGHT - 1),
    )
}

/// Ячейка: сущности и — слот в слот с ними — дорожка (`true` — сущность в ней).
/// Оба вектора меняются только методами ячейки, иначе флаги разъедутся.
#[derive(Default)]
struct Cell {
    entities: Vec<Entity>,
    lane: Vec<bool>,
}

impl Cell {
    fn push(&mut self, entity: Entity, in_lane: bool) {
        self.entities.push(entity);
        self.lane.push(in_lane);
    }

    fn clear(&mut self) {
        self.entities.clear();
        self.lane.clear();
    }

    /// Убрать сущность, поставив последнюю на её место; вернуть, стояла ли она
    /// в дорожке, — переезд несёт флаг с собой.
    fn swap_remove(&mut self, entity: Entity) -> Option<bool> {
        let slot = self.entities.iter().position(|&entry| entry == entity)?;
        self.entities.swap_remove(slot);
        Some(self.lane.swap_remove(slot))
    }

    /// Скан ячейки допустим: перестановки дорожки редки, как и смерти.
    fn set_lane(&mut self, entity: Entity, in_lane: bool) {
        if let Some(slot) = self.entities.iter().position(|&entry| entry == entity) {
            self.lane[slot] = in_lane;
        }
    }
}

/// Равномерная Vec-сетка сущностей типа-маркера `T`; ячейка — по позиции,
/// но сама позиция в ячейке не хранится (см. заголовок модуля).
#[derive(Resource)]
pub struct SpatialGrid<T: Send + Sync + 'static> {
    cells: Vec<Cell>,
    /// Обратный индекс «сущность → её ячейка»: O(1) переезд и удаление.
    index: HashMap<Entity, usize>,
    _marker: PhantomData<T>,
}

impl<T: Send + Sync + 'static> Default for SpatialGrid<T> {
    fn default() -> Self {
        Self {
            cells: (0..GRID_WIDTH * GRID_HEIGHT)
                .map(|_| Cell::default())
                .collect(),
            index: HashMap::default(),
            _marker: PhantomData,
        }
    }
}

fn flat_index(cell: IVec2) -> usize {
    (cell.x * GRID_HEIGHT + cell.y) as usize
}

impl<T: Send + Sync + 'static> SpatialGrid<T> {
    /// Поставить сущность в ячейку по позиции (upsert): та же ячейка — no-op,
    /// другая — переезд. Дорожка при переезде едет с сущностью, новая сущность
    /// приходит вне её.
    pub fn insert(&mut self, entity: Entity, pos: Vec2) {
        self.put(entity, pos, false);
    }

    /// То же, но новая сущность сразу встаёт в дорожку (спавн с тегом).
    pub fn insert_in_lane(&mut self, entity: Entity, pos: Vec2) {
        self.put(entity, pos, true);
    }

    fn put(&mut self, entity: Entity, pos: Vec2, mut in_lane: bool) {
        let cell = flat_index(cell_of(pos));
        if let Some(&current) = self.index.get(&entity) {
            if current == cell {
                if in_lane {
                    self.cells[current].set_lane(entity, true);
                }
                return;
            }
            in_lane = self.cells[current].swap_remove(entity).unwrap_or(in_lane);
        }
        self.cells[cell].push(entity, in_lane);
        self.index.insert(entity, cell);
    }

    /// Поставить сущность в дорожку её ячейки или снять с неё; кого в сетке
    /// нет, не касается.
    pub fn set_lane(&mut self, entity: Entity, in_lane: bool) {
        if let Some(&cell) = self.index.get(&entity) {
            self.cells[cell].set_lane(entity, in_lane);
        }
    }

    /// Сущность сдвинулась из `from` в `to`: переезд, только если пересечена
    /// граница ячейки.
    ///
    /// Отдельный вход, а не голый [`Self::insert`], потому что сравнение ячеек
    /// — арифметика без hash, а `insert` начинается с поиска в `index`. Пешка
    /// двигается каждый тик, а границу 60-метровой ячейки пересекает раз в ~21
    /// виртуальную секунду, так что дешёвая проверка снимает почти все
    /// обращения к таблице; стоимость не растёт ни от зум-аута, ни от
    /// населения.
    ///
    /// Правило живёт здесь, а не у вызывающих: копий было две — шаг движения и
    /// расталкивание, — и разъехаться им было нечем помешать.
    pub fn moved(&mut self, entity: Entity, from: Vec2, to: Vec2) {
        if cell_of(to) != cell_of(from) {
            self.insert(entity, to);
        }
    }

    /// Убрать сущность из сетки; отсутствующая — no-op.
    pub fn remove(&mut self, entity: Entity) {
        let Some(cell) = self.index.remove(&entity) else {
            return;
        };
        self.cells[cell].swap_remove(entity);
    }

    /// Пересборка ставит всех вне дорожки; в игре сетка людей не пересобирается.
    pub fn rebuild(&mut self, entries: impl Iterator<Item = (Entity, Vec2)>) {
        for cell in &mut self.cells {
            cell.clear();
        }
        self.index.clear();
        for (entity, pos) in entries {
            let cell = flat_index(cell_of(pos));
            self.cells[cell].push(entity, false);
            self.index.insert(entity, cell);
        }
    }

    /// Обойти всех кандидатов в ячейках, накрывающих круг `radius` вокруг
    /// `pos`. Грубый охват: вызывающий сам меряет точную дистанцию.
    pub fn for_each_in_cells_around(&self, pos: Vec2, radius: f32, mut f: impl FnMut(Entity)) {
        let center = cell_of(pos);
        let cell_span = (radius / CELL_SIZE).ceil() as i32;
        for x in (center.x - cell_span).max(0)..=(center.x + cell_span).min(GRID_WIDTH - 1) {
            for y in (center.y - cell_span).max(0)..=(center.y + cell_span).min(GRID_HEIGHT - 1) {
                for &entity in &self.cells[flat_index(IVec2::new(x, y))].entities {
                    f(entity);
                }
            }
        }
    }

    /// Есть ли хоть один кандидат в ячейках, накрывающих круг `radius` вокруг
    /// `pos`. Грубый охват, как у [`Self::for_each_in_cells_around`]: `true`
    /// может означать кандидата и дальше `radius` (в пределах диагонали
    /// ячейки), но `false` гарантирует, что в радиусе никого нет.
    pub fn any_in_cells_around(&self, pos: Vec2, radius: f32) -> bool {
        let center = cell_of(pos);
        let cell_span = (radius / CELL_SIZE).ceil() as i32;
        for x in (center.x - cell_span).max(0)..=(center.x + cell_span).min(GRID_WIDTH - 1) {
            for y in (center.y - cell_span).max(0)..=(center.y + cell_span).min(GRID_HEIGHT - 1) {
                if !self.cells[flat_index(IVec2::new(x, y))].entities.is_empty() {
                    return true;
                }
            }
        }
        false
    }

    /// Обойти всех кандидатов в ячейках, пересекающих прямоугольник
    /// `[min, max]` (мировые метры). Грубый охват, как у
    /// `for_each_in_cells_around`: точное попадание в прямоугольник меряет
    /// вызывающий. Выходы за карту прижимаются к краю самим `cell_of`.
    pub fn for_each_in_rect(&self, min: Vec2, max: Vec2, mut f: impl FnMut(Entity)) {
        let lo = cell_of(min);
        let hi = cell_of(max);
        for x in lo.x..=hi.x {
            for y in lo.y..=hi.y {
                for &entity in &self.cells[flat_index(IVec2::new(x, y))].entities {
                    f(entity);
                }
            }
        }
    }

    /// Ближайшая сущность не дальше `radius` от `pos`; позиция кандидата — из
    /// `pos_of` (живой `SimPosition`), `None` пропускает кандидата, ничья
    /// разрешается `order_of` (см. [`Self::nearest_in_range_where`]).
    pub fn nearest_in_range(
        &self,
        pos: Vec2,
        radius: f32,
        pos_of: impl Fn(Entity) -> Option<Vec2>,
        order_of: impl Fn(Entity) -> u32,
    ) -> Option<(Entity, Vec2)> {
        self.nearest_in_range_where(pos, radius, pos_of, order_of, |_| true)
    }

    /// Ближайшая сущность не дальше `radius`, проходящая фильтр
    /// (например, «её ещё никто не преследует»).
    ///
    /// `order_of` — **порядковый номер** пешки
    /// (`movement::order::pawn_number`), которым разрывается ничья по
    /// расстоянию: из равноудалённых побеждает меньший номер. Вид в ключ не
    /// входит, в отличие от `pawn_key`: сетка типизирована маркером `T`, так
    /// что все кандидаты одного вида по построению.
    ///
    /// Ничья редка — на Туле **5 случаев на 3.84 млн поисков** за пять
    /// симулированных минут, — и ровно поэтому номер спрашивается **только**
    /// при точном равенстве расстояний, отдельным замыканием, а не приезжает
    /// вместе с позицией: поиск обходит десятки кандидатов и зовётся миллионы
    /// раз за прогон, и лишнее чтение колонки `PawnId` на каждого кандидата
    /// стоило бы куда дороже того, что оно решает.
    ///
    /// Редкость — не повод оставить ничью обходу. Иначе победителя выбирает
    /// порядок внутри ячейки, то есть история спавнов и смертей (`swap_remove`
    /// перекладывает хвост на место удалённого), — ровно то, от чего симуляция
    /// обязана не зависеть; правило записано в `movement/order.rs`, а это было
    /// последнее место, где его не применили.
    pub fn nearest_in_range_where(
        &self,
        pos: Vec2,
        radius: f32,
        pos_of: impl Fn(Entity) -> Option<Vec2>,
        order_of: impl Fn(Entity) -> u32,
        mut filter: impl FnMut(Entity) -> bool,
    ) -> Option<(Entity, Vec2)> {
        // граница радиуса включительна («не дальше `radius`») и это НЕ то же
        // сравнение, что «ближе найденного»: их совмещение и отдавало ничью
        // порядку обхода
        let mut best_distance_squared = radius * radius;
        let mut best: Option<(Entity, Vec2)> = None;
        // номер лидера считается лениво и сбрасывается со сменой лидера: без
        // ничьей его не спрашивают ни разу
        let mut best_order: Option<u32> = None;

        self.for_each_in_cells_around(pos, radius, |entity| {
            let Some(entry_pos) = pos_of(entity) else {
                return;
            };
            let distance_squared = pos.distance_squared(entry_pos);
            if distance_squared > best_distance_squared {
                return;
            }
            if distance_squared == best_distance_squared
                && let Some((leader, _)) = best
                && order_of(entity) > *best_order.get_or_insert_with(|| order_of(leader))
            {
                return;
            }
            if !filter(entity) {
                return;
            }
            best_distance_squared = distance_squared;
            best = Some((entity, entry_pos));
            best_order = None;
        });
        best
    }

    /// Сущности одной ячейки по её плоскому индексу ([`cell_index`]).
    pub fn cell(&self, index: usize) -> &[Entity] {
        &self.cells[index].entities
    }

    /// Дорожка ячейки — флаги слот в слот с [`Self::cell`], в её порядке.
    pub fn lane(&self, index: usize) -> &[bool] {
        &self.cells[index].lane
    }
}

/// Плоский индекс ячейки, в которую сетка кладёт `pos`, — тот же, по
/// которому она сама раскладывает сущности.
pub fn cell_index(pos: Vec2) -> usize {
    flat_index(cell_of(pos))
}

/// Число ячеек сетки — размер буферов тех, кто раскладывает что-то по
/// её ячейкам со стороны.
pub fn cell_count() -> usize {
    (GRID_WIDTH * GRID_HEIGHT) as usize
}

/// Плоские индексы ячеек в `span` кольцах вокруг ячейки `center`: тот же
/// охват, что у [`SpatialGrid::for_each_in_cells_around`] с радиусом
/// `span × CELL_SIZE` из любой точки ячейки `center`.
pub fn cells_around(center: usize, span: i32, mut visit: impl FnMut(usize)) {
    let (width, height) = (GRID_WIDTH as usize, GRID_HEIGHT as usize);
    let (cx, cy) = (center / height, center % height);
    let span = span as usize;
    for x in cx.saturating_sub(span)..=(cx + span).min(width - 1) {
        for y in cy.saturating_sub(span)..=(cy + span).min(height - 1) {
            visit(x * height + y);
        }
    }
}

/// Позиция кандидата поиска — живой `SimPosition`. Читается для каждого
/// кандидата, поэтому берёт из выборки только её.
pub fn pawn_position<F: bevy::ecs::query::QueryFilter>(
    query: &Query<(&SimPosition, Option<&crate::rng::PawnId>), F>,
    candidate: Entity,
) -> Option<Vec2> {
    query
        .get(candidate)
        .ok()
        .map(|(position, _)| position.get())
}

/// Номер кандидата — ключ, которым [`SpatialGrid::nearest_in_range_where`]
/// разрывает ничью; зовётся только на ничьей.
///
/// Заведён рядом с [`pawn_position`], чтобы обе половины контракта поиска
/// брались из одной выборки и не собирались руками в каждом вызове: ровно так
/// ключ порядка и разъезжался по копиям раньше (`movement/order.rs`).
/// `Option<&PawnId>` — пешка без номера (отладочный ходок) уезжает в хвост
/// порядка, а не выпадает из поиска молча.
pub fn pawn_order<F: bevy::ecs::query::QueryFilter>(
    query: &Query<(&SimPosition, Option<&crate::rng::PawnId>), F>,
    candidate: Entity,
) -> u32 {
    crate::movement::order::pawn_number(query.get(candidate).ok().and_then(|(_, pawn_id)| pawn_id))
}

pub struct SpatialPlugin;

impl Plugin for SpatialPlugin {
    fn build(&self, app: &mut App) {
        // Порядок тика держит перечень стадий (`tick_stage.rs`); поднимаем его
        // плагин здесь — сборки, которым нужен порядок тика, поднимают и этот
        // плагин (игра, стенды движения, сцена повтора)
        app.add_plugins(crate::tick_stage::TickStagePlugin)
            .init_resource::<SpatialGrid<Demon>>()
            .init_resource::<SpatialGrid<Human>>()
            .add_observer(on_human_added)
            .add_observer(on_human_removed)
            .add_observer(on_flee_removed)
            .add_observer(on_flee_added)
            .add_observer(on_demon_added)
            .add_observer(on_demon_removed);
    }
}

/// Человек появился в мире — в сетку. Позиция — из `Transform` бандла спавна:
/// `SimPosition` в момент срабатывания observer'а ещё дефолтный, его заполняет
/// observer добавления `Movable` из того же `Transform`.
fn on_human_added(
    event: On<Add<Human>>,
    mut grid: ResMut<SpatialGrid<Human>>,
    query: Query<(&Transform, Has<HumanWanderTag>)>,
) {
    if let Ok((transform, wandering)) = query.get(event.entity) {
        let at = transform.translation.truncate();
        if wandering {
            grid.insert_in_lane(event.entity, at);
        } else {
            grid.insert(event.entity, at);
        }
    }
}

/// Человек успокоился (на спавне флаг уже поставил `on_human_added`) — в дорожку.
/// Пара идёт за `FleeRepath`, а не за `HumanWanderTag`: таймер — общий след
/// бегства обоих ярусов (дальняя форма бегства — `FleeRepath` под стоящим
/// `HumanWanderTag`, №129), у ближних оба события падают в один flush.
fn on_flee_removed(event: On<Remove<FleeRepath>>, mut grid: ResMut<SpatialGrid<Human>>) {
    grid.set_lane(event.entity, true);
}

/// Начал бегство (начало паники, смерть, despawn) — из дорожки.
fn on_flee_added(event: On<Add<FleeRepath>>, mut grid: ResMut<SpatialGrid<Human>>) {
    grid.set_lane(event.entity, false);
}

/// `On<Remove>` срабатывает и при despawn, так что одна пара observers
/// покрывает весь жизненный цикл: смерть (снятие `Human` при убийстве),
/// escape, рестарт по R, смену города.
fn on_human_removed(event: On<Remove<Human>>, mut grid: ResMut<SpatialGrid<Human>>) {
    grid.remove(event.entity);
}

/// Демон появился в мире — в сетку. Позиция — из `Transform` бандла спавна,
/// по той же причине, что у человека: `SimPosition` в момент срабатывания
/// observer'а ещё дефолтный, его заполняет observer добавления `Movable`.
fn on_demon_added(
    event: On<Add<Demon>>,
    mut grid: ResMut<SpatialGrid<Demon>>,
    query: Query<&Transform>,
) {
    if let Ok(transform) = query.get(event.entity) {
        grid.insert(event.entity, transform.translation.truncate());
    }
}

/// Демон покинул мир. Своей смерти у демона нет — это рестарт и смена
/// города (`DespawnOnExit`); `On<Remove>` покрывает оба.
fn on_demon_removed(event: On<Remove<Demon>>, mut grid: ResMut<SpatialGrid<Demon>>) {
    grid.remove(event.entity);
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::rng::PawnId;

    /// Мир проводки: сами observers, без состояний и расписания игры.
    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<bevy::diagnostic::DiagnosticsStore>()
            .init_resource::<SpatialGrid<Human>>()
            .init_resource::<SpatialGrid<Demon>>()
            .add_observer(on_human_added)
            .add_observer(on_human_removed)
            .add_observer(on_flee_removed)
            .add_observer(on_flee_added)
            .add_observer(on_demon_added)
            .add_observer(on_demon_removed);
        app
    }

    fn in_lane<T: Send + Sync + 'static>(grid: &SpatialGrid<T>, entity: Entity) -> bool {
        grid.cells
            .iter()
            .flat_map(|cell| cell.entities.iter().zip(&cell.lane))
            .any(|(&entry, &flag)| entry == entity && flag)
    }

    fn found_near<T: Send + Sync + 'static>(app: &App, pos: Vec2) -> Vec<Entity> {
        let mut seen = Vec::new();
        app.world()
            .resource::<SpatialGrid<T>>()
            .for_each_in_cells_around(pos, 0.0, |entity| seen.push(entity));
        seen
    }

    /// Позиция берётся из `Transform`, а не из `SimPosition`: в момент
    /// срабатывания observer'а тот ещё дефолтный (нулевой), и человек ушёл бы
    /// в угол карты — там его бы и искали демоны.
    #[test]
    fn a_spawned_human_enters_the_grid_where_his_transform_stands() {
        let app = &mut app();
        let at = Vec2::new(400.0, 400.0);
        let human = app
            .world_mut()
            .spawn((Human, Transform::from_translation(at.extend(0.0))))
            .id();

        assert_eq!(found_near::<Human>(app, at), vec![human]);
        assert!(found_near::<Human>(app, Vec2::ZERO).is_empty());
    }

    /// Одна пара observers покрывает весь жизненный цикл: смерть — это снятие
    /// `Human` с живой сущности, escape и смена города — despawn. `On<Remove>`
    /// обязан отработать в обоих случаях, иначе труп остаётся кандидатом в
    /// жертвы.
    #[test]
    fn a_human_leaves_the_grid_both_by_losing_the_tag_and_by_despawn() {
        let app = &mut app();
        let at = Vec2::new(400.0, 400.0);
        let spawn = |app: &mut App| {
            app.world_mut()
                .spawn((Human, Transform::from_translation(at.extend(0.0))))
                .id()
        };

        let corpse = spawn(app);
        app.world_mut().entity_mut(corpse).remove::<Human>();
        assert!(
            found_near::<Human>(app, at).is_empty(),
            "труп остался в сетке"
        );

        let escaped = spawn(app);
        app.world_mut().entity_mut(escaped).despawn();
        assert!(
            found_near::<Human>(app, at).is_empty(),
            "despawn прошёл мимо сетки"
        );
    }

    /// Дорожка идёт за `FleeRepath`: спавн с тегом мирного, начало бегства,
    /// успокоение, переезд через границу (флаг едет с сущностью), уход из сетки.
    #[test]
    fn the_lane_leaves_a_runner_and_takes_a_calmed_pawn_back() {
        let app = &mut app();
        let from = Vec2::new(100.0, 100.0);
        let to = Vec2::new(400.0, 400.0);
        let walker = app
            .world_mut()
            .spawn((
                Human,
                Transform::from_translation(from.extend(0.0)),
                HumanWanderTag,
            ))
            .id();
        assert!(in_lane(
            app.world().resource::<SpatialGrid<Human>>(),
            walker
        ));

        app.world_mut()
            .entity_mut(walker)
            .insert(FleeRepath::default());
        assert!(!in_lane(
            app.world().resource::<SpatialGrid<Human>>(),
            walker
        ));

        app.world_mut().entity_mut(walker).remove::<FleeRepath>();
        assert!(in_lane(
            app.world().resource::<SpatialGrid<Human>>(),
            walker
        ));

        let grid = &mut app.world_mut().resource_mut::<SpatialGrid<Human>>();
        grid.moved(walker, from, to);
        assert!(in_lane(grid, walker));

        app.world_mut().entity_mut(walker).remove::<Human>();
        assert!(!in_lane(
            app.world().resource::<SpatialGrid<Human>>(),
            walker
        ));
    }

    /// Бандл ставит тег и `Human` в одном сбросе: observer'ы одного бандла
    /// срабатывают в любом порядке, и дорожка обязана встать в обоих.
    #[test]
    fn a_bundle_spawned_by_commands_enters_the_lane_in_either_component_order() {
        for wander_first in [false, true] {
            let app = &mut app();
            let at = Transform::from_translation(Vec2::new(400.0, 400.0).extend(0.0));
            let walker = {
                let mut commands = app.world_mut().commands();
                if wander_first {
                    commands.spawn((HumanWanderTag, Human, at)).id()
                } else {
                    commands.spawn((Human, at, HumanWanderTag)).id()
                }
            };
            app.world_mut().flush();
            assert!(in_lane(
                app.world().resource::<SpatialGrid<Human>>(),
                walker
            ));
        }
    }

    /// Флаги стоят слот в слот: `swap_remove` уносит свой и приносит чужой.
    #[test]
    fn the_lane_keeps_each_flag_with_its_entity() {
        let at = Vec2::new(400.0, 400.0);
        let mut grid = SpatialGrid::<Human>::default();
        let (a, b, r) = (
            Entity::from_raw_u32(1).unwrap(),
            Entity::from_raw_u32(2).unwrap(),
            Entity::from_raw_u32(3).unwrap(),
        );
        grid.insert_in_lane(a, at);
        grid.insert(r, at);
        grid.insert_in_lane(b, at);

        grid.remove(a);
        let index = cell_index(at);
        // последняя (`b`) встала на слот `a` — со своим флагом
        assert_eq!(grid.cell(index), &[b, r]);
        assert_eq!(grid.lane(index), &[true, false]);
    }

    /// Сетка демонов живёт теми же правилами, что людская: observers на
    /// спавн/despawn и [`SpatialGrid::moved`] на переезд. Прежде (до фазы 6
    /// плана ×10) её каждый тик пересобирало целиком, и любой писатель
    /// `SimPosition` был согласован с ней автоматически; теперь согласие
    /// держат сами писатели, и пин стоит на всём их наборе — спавн, шаг
    /// (вызовом `moved`, как его делает шаг движения), снятие.
    #[test]
    fn the_demon_grid_is_maintained_incrementally_like_the_human_one() {
        let app = &mut app();
        let from = Vec2::new(100.0, 100.0);
        let to = Vec2::new(400.0, 400.0);
        // спавн — Transform, как его кладёт бандл `spawn_demon`; сам observer
        // сетку снабжает именно из него
        let demon = app
            .world_mut()
            .spawn((Demon, Transform::from_translation(from.extend(0.0))))
            .id();
        assert_eq!(found_near::<Demon>(app, from), vec![demon]);

        // переезд через границу ячейки — тем же входом, что зовут шаг
        // движения и расталкивание
        app.world_mut()
            .resource_mut::<SpatialGrid<Demon>>()
            .moved(demon, from, to);
        assert!(found_near::<Demon>(app, from).is_empty());
        assert_eq!(found_near::<Demon>(app, to), vec![demon]);

        // сдвиг внутри ячейки — не переезд
        app.world_mut()
            .resource_mut::<SpatialGrid<Demon>>()
            .moved(demon, to, to + Vec2::X * 5.0);
        assert_eq!(found_near::<Demon>(app, to), vec![demon]);

        // despawn — рестарт и смена города
        app.world_mut().despawn(demon);
        assert!(
            found_near::<Demon>(app, to).is_empty(),
            "despawn прошёл мимо сетки"
        );
    }

    /// Эквивалентность содержания (пин фазы 6 плана ×10): сетка, которую
    /// ведут observers и `moved` на сценарии спавнов, переездов и despawn,
    /// побайтно совпадает с сеткой, собранной вставкой по текущим позициям.
    /// Прежде эквивалентность была тавтологией — сетку каждый тик собирал
    /// `rebuild` прямо из выборки; теперь это свойство, которое держат
    /// писатели, и тест его ловит.
    #[test]
    fn the_incrementally_kept_demon_grid_matches_a_rebuilt_reference() {
        let app = &mut app();
        let spots = [
            Vec2::new(90.0, 90.0),
            Vec2::new(110.0, 90.0),
            Vec2::new(400.0, 400.0),
            Vec2::new(430.0, 430.0),
        ];
        let demons: Vec<Entity> = spots
            .iter()
            .map(|spot| {
                app.world_mut()
                    .spawn((Demon, Transform::from_translation(spot.extend(0.0))))
                    .id()
            })
            .collect();

        // сценарий: двое переезжают через границы ячеек, один уходит из мира
        app.world_mut().resource_mut::<SpatialGrid<Demon>>().moved(
            demons[0],
            spots[0],
            Vec2::new(500.0, 500.0),
        );
        app.world_mut().resource_mut::<SpatialGrid<Demon>>().moved(
            demons[1],
            spots[1],
            Vec2::new(105.0, 95.0),
        );
        app.world_mut().despawn(demons[2]);

        // эталон: с нуля вставками по текущим позициям — то, что собрал бы
        // `rebuild` по выборке мира
        let positions: Vec<(Entity, Vec2)> = [
            (demons[0], Vec2::new(500.0, 500.0)),
            (demons[1], Vec2::new(105.0, 95.0)),
            (demons[3], spots[3]),
        ]
        .into_iter()
        .collect();
        let mut reference = SpatialGrid::<Demon>::default();
        for (entity, pos) in &positions {
            reference.insert(*entity, *pos);
        }

        let kept = app.world().resource::<SpatialGrid<Demon>>();
        let (kept_cells, reference_cells) = (reference_cells(kept), reference_cells(&reference));
        assert_eq!(kept_cells, reference_cells, "сетка разошлась с эталоном");
    }

    /// Содержимое сетки для сравнения: пары (ячейка, отсортированные сущности)
    /// только по непустым ячейкам, в стабильном порядке.
    fn reference_cells<T: Send + Sync + 'static>(
        grid: &SpatialGrid<T>,
    ) -> Vec<(usize, Vec<Entity>)> {
        let mut cells: Vec<(usize, Vec<Entity>)> = grid
            .cells
            .iter()
            .enumerate()
            .filter(|(_, entries)| !entries.entities.is_empty())
            .map(|(index, entries)| {
                let mut sorted = entries.entities.clone();
                sorted.sort();
                (index, sorted)
            })
            .collect();
        cells.sort();
        cells
    }

    /// Проводка ключа порядка от компонента до разрешения ничьи: два
    /// равноудалённых демона, и побеждает меньший `PawnId`, а не тот, кого
    /// вставка в ячейку застала последним.
    #[test]
    fn the_search_breaks_a_tie_by_the_pawn_id_the_entity_carries() {
        let app = &mut app();
        let middle = Vec2::new(100.0, 100.0);
        // меньший номер спавнится ПЕРВЫМ, и это не безразлично: вставка
        // укладывает демонов в ячейку в порядке спавнов, так что при разрешении
        // ничьи обходом победил бы как раз старший. `SimPosition` здесь нужен
        // поиску (позиции читаются живьём), `Transform` — observer'у сетки
        let junior = app
            .world_mut()
            .spawn((
                Demon,
                Transform::from_translation((middle - Vec2::X * 10.0).extend(0.0)),
                SimPosition::new(middle - Vec2::X * 10.0),
                PawnId(2),
            ))
            .id();
        let senior = app
            .world_mut()
            .spawn((
                Demon,
                Transform::from_translation((middle + Vec2::X * 10.0).extend(0.0)),
                SimPosition::new(middle + Vec2::X * 10.0),
                PawnId(9),
            ))
            .id();
        app.update();

        // поиск прогоняется настоящей системой: проверяется в том числе то,
        // что `probe_pawn` доходит до `PawnId` через обычную выборку
        fn nearest(
            grid: Res<SpatialGrid<Demon>>,
            demons: Query<(&SimPosition, Option<&PawnId>), With<Demon>>,
        ) -> Option<Entity> {
            grid.nearest_in_range(
                Vec2::new(100.0, 100.0),
                60.0,
                |candidate| pawn_position(&demons, candidate),
                |candidate| pawn_order(&demons, candidate),
            )
            .map(|(entity, _)| entity)
        }
        let found = app
            .world_mut()
            .run_system_once(nearest)
            .expect("система поиска прогоняется");

        assert_eq!(found, Some(junior), "ничью разрешил не `PawnId`");
        assert_ne!(found, Some(senior));
    }
}
