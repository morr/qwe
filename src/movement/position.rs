//! Дверь записи позиции пешки.
//!
//! `SimPosition` и `PreviousSimPosition` — интерполяционные концы пешки —
//! пишут много систем шага симуляции, и каждый писатель обязан ещё и вести
//! пешечную сетку своего вида (`SpatialGrid`); расхождение сетки с живой
//! позицией ломает расталкивание, поиск жертвы и LOD молча. Пока запись была
//! прямой (`sim_position.0 = …`), эта дисциплина держалась только
//! вниманием: поле открыто каждому, а сеточный хвост в каждой системе —
//! свой, и забыть его компилятор не мешал.
//!
//! Здесь дверь закрыта на типе: переезд пешки — один из трёх методов
//! [`PawnEdit`], и каждый ведёт оба конца интерполяции и сетку вида сам.
//! Никакой другой способ записи `SimPosition` не существует; чтение при
//! этом свободно (через `Deref` или [`SimPosition::get`]).
//!
//! Три вида переезда:
//! - **шаг** ([`PawnEdit::apply_step`]) — пешка идёт по пути: прошлой
//!   позицией становится точка на начало шага, интерполяция доедет до
//!   экрана; стоящая пешка сводит оба конца на текущей точке (не дрожит
//!   вокруг последнего шага);
//! - **телепорт** ([`PawnEdit::teleport`]) — спасение и смена яруса LOD:
//!   оба конца сходятся на новой точке, иначе интерполяция протянула бы
//!   пешку через полгорода за кадр;
//! - **толчок** ([`PawnEdit::push`]) — чужая пешка или демон сдвинули
//!   (расталкивание, бросок): позиция пишется целиком, а конец прошлой
//!   позиции трогает только тот, кто не ходил этим тиком.
//!
//! В сетку пешка попадает по своему [`Species`]: сеток две — человеческая и
//! демонская, и обе [`PawnGrids`] несёт как один параметр. Кто вид не называет
//! (отладочный ходок, тестовые пешки), тот в сетку и не попадает — ровно
//! сегодняшнее `if is_human && let Some(grid)` по семантике, но ошибка
//! «записал позицию, забыл вид» теперь либо не компилируется, либо видна
//! в одном месте ([`PawnGrids`]), а не в каждом писателе.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::demon::Demon;
use crate::human::Human;
use crate::movement::components::{Movable, MovableStateMovingTag};
use crate::movement::step::StepOutcome;
use crate::rng::Species;
use crate::spatial::SpatialGrid;

/// Позиция сущности в симуляции — источник истины для движения. Двигается в
/// `FixedUpdate`; `Transform` — визуальное представление, интерполируемое
/// между фиксированными шагами.
///
/// Запись — только через [`PawnEdit`] (док модуля): писатель переезда ведёт
/// и второй конец интерполяции, и сетку вида. Чтение свободно — `get`,
/// `Deref` (`pos.x`, `*pos`), но не поле: оно закрыто, чтобы запись не
/// обходила дверь.
#[derive(Component, Debug, Default, Deref, Reflect)]
#[reflect(Component)]
pub struct SimPosition(Vec2);

impl SimPosition {
    /// Пешка в точке `at`. Конструктор для стендов и тестов: игровые бандлы
    /// спавна позицию не пишут — её ставит рождение из `Transform`.
    pub fn new(at: Vec2) -> Self {
        Self(at)
    }

    /// Прочитать позицию целиком. `Deref` остаётся для полей и методов
    /// `Vec2` (`pos.x`, `*pos`); этот метод — для чтения «всей позиции»,
    /// где `Deref`-форма читается как запись.
    pub fn get(&self) -> Vec2 {
        self.0
    }
}

/// `SimPosition` на прошлом фиксированном шаге — второй конец интерполяции.
/// Пишется вместе с [`SimPosition`] и только через [`PawnEdit`].
#[derive(Component, Debug, Default, Deref, Reflect)]
#[reflect(Component)]
pub struct PreviousSimPosition(Vec2);

impl PreviousSimPosition {
    /// Пешка в точке `at`. См. [`SimPosition::new`].
    pub fn new(at: Vec2) -> Self {
        Self(at)
    }

    /// См. [`SimPosition::get`].
    pub fn get(&self) -> Vec2 {
        self.0
    }
}

/// Обе пешечные сетки как один системный параметр.
///
/// `Option` — плагин движения используется в тестах и стендах без
/// `SpatialPlugin`. Сами сетки видов при этом ведут каждый свой писатель
/// раньше по отдельности; здесь они один параметр, потому что пишутся
/// вместе: любой переезд пешки обязан попасть в свою сетку, и выбор
/// «какая именно» сделан в [`PawnGrids::moved`]/[`PawnGrids::relocated`]
/// один раз, а не в каждом писателе.
#[derive(SystemParam)]
pub struct PawnGrids<'w> {
    pub humans: Option<ResMut<'w, SpatialGrid<Human>>>,
    pub demons: Option<ResMut<'w, SpatialGrid<Demon>>>,
}

impl PawnGrids<'_> {
    /// Переезд пешки внутри её вида — [`SpatialGrid::moved`]: переезд
    /// засчитывается только при пересечении границы ячейки, стоимость
    /// масштабируется переходами, а не населением. Пешка без вида в сетку
    /// не попадает.
    fn moved(&mut self, entity: Entity, species: Option<Species>, from: Vec2, to: Vec2) {
        match species {
            Some(Species::Human) => {
                if let Some(grid) = self.humans.as_mut() {
                    grid.moved(entity, from, to);
                }
            }
            Some(Species::Demon) => {
                if let Some(grid) = self.demons.as_mut() {
                    grid.moved(entity, from, to);
                }
            }
            None => {}
        }
    }

    /// Телепорт пешки в её сетку — [`SpatialGrid::insert`]: место сменилось
    /// скачком, старую ячейку надо найти и вычистить, чего переезд внутри
    /// ячейки не делает.
    fn relocated(&mut self, entity: Entity, species: Option<Species>, at: Vec2) {
        match species {
            Some(Species::Human) => {
                if let Some(grid) = self.humans.as_mut() {
                    grid.insert(entity, at);
                }
            }
            Some(Species::Demon) => {
                if let Some(grid) = self.demons.as_mut() {
                    grid.insert(entity, at);
                }
            }
            None => {}
        }
    }
}

/// Отложенные телепорты: пара «пешка → её сетка», которую нельзя применить
/// сразу.
///
/// Единственный владелец — `assign_lod_tiers` (`human/lod.rs`): promote идёт
/// обходом прямоугольника человеческой сетки, сетка занята обходом, и
/// телепорт спасённого обязан подождать конца прохода. Дверь копит пары
/// ([`PawnEdit::teleport_deferred`]), система в конце прохода выливает их
/// одной [`DeferredRelocations::flush`].
#[derive(Debug, Default)]
pub(crate) struct DeferredRelocations(Vec<(Entity, Option<Species>, Vec2)>);

impl DeferredRelocations {
    /// Вылить накопленное в сетки видов.
    pub fn flush(&mut self, grids: &mut PawnGrids) {
        for (entity, species, at) in self.0.drain(..) {
            grids.relocated(entity, species, at);
        }
    }
}

/// Одна пешка под правкой: тождество, три компонента, которые переезд и смена
/// состояния меняют ВМЕСТЕ, буфер команд, которым эта смена объявляется, и
/// вид пешки — по нему дверь ведёт сетку.
///
/// Группа, а не шесть параметров: `systems::rescue_from_impassable` и
/// `pathfinding::accept::accept_answer` принимали ровно эту пятёрку в одном
/// и том же порядке, а вызывающие, которым группа нужна целиком, собирают её
/// из своего запроса — шаг пути, инициализация позиции, полный скан,
/// разделение, смена яруса и бросок демона. Врозь она смысла не имеет: переезд
/// обязан поправить
/// оба конца интерполяции (`SimPosition` и `PreviousSimPosition`) и сбросить
/// путь (`Movable`) одним движением — иначе интерполяция протянет пешку через
/// полгорода за кадр. Тот же приём, что у
/// [`SeparationInput`](super::separation::SeparationInput) /
/// `SeparationOutput`, только над заимствованиями компонентов, а не над
/// ресурсами.
///
/// `Drop` не реализуется намеренно: после последнего обращения к группе
/// вызывающий ещё читает `movable` и пишет в `commands` напрямую — так
/// делает promote в `human/lod.rs`, — и освободить заимствования там может
/// только NLL.
pub(crate) struct PawnEdit<'a, 'w, 's> {
    pub entity: Entity,
    pub movable: &'a mut Movable,
    pub sim_position: &'a mut SimPosition,
    pub previous: &'a mut PreviousSimPosition,
    pub commands: &'a mut Commands<'w, 's>,
    /// Вид пешки — дверь ведёт сетку именно его. `None` — пешка без вида
    /// (отладочный ходок, тестовые пешки): сетки о ней не знают.
    pub species: Option<Species>,
}

impl PawnEdit<'_, '_, '_> {
    /// Шаг пешки по пути — и его завершение.
    ///
    /// `stepped_to` — точка, куда шаг намеревался поставить пешку (позиция,
    /// которую `step_along_path` правил на руках у вызывающего); сама запись
    /// условная: шаг, не сдвинувший пешку, не притворяется шагом. Оба исхода
    /// остановки (`Arrived`, `Halted`) сводят оба конца интерполяции на
    /// итоговой точке и снимают движение — та же ответственность, что у
    /// переходов `Movable`, только здесь.
    ///
    /// В конце — отчёт в сетку вида: прошлой позицией для него остаётся точка
    /// на начало шага, какой бы ни был исход (`SpatialGrid::moved` сам решает,
    /// что считать переездом).
    pub fn apply_step(&mut self, grids: &mut PawnGrids, stepped_to: Vec2, outcome: StepOutcome) {
        let was_at = self.sim_position.get();
        // шаг — первый писатель тика: прошлой позицией становится точка на
        // начало шага, и интерполяция доводит шаг до экрана. Стоящая пешка
        // сводит оба конца на текущей точке — а это та же точка, что и точка
        // на начало шага, так что одна запись покрывает оба случая
        self.previous.0 = was_at;
        if stepped_to != was_at {
            self.sim_position.0 = stepped_to;
        }
        match outcome {
            StepOutcome::Moved => {}
            StepOutcome::Arrived {
                destination_reached,
            } => {
                self.previous.0 = self.sim_position.get();
                self.movable
                    .to_idle(self.entity, self.commands, destination_reached);
            }
            StepOutcome::Halted => {
                self.previous.0 = self.sim_position.get();
                self.commands
                    .entity(self.entity)
                    .remove::<MovableStateMovingTag>();
            }
        }
        grids.moved(self.entity, self.species, was_at, self.sim_position.get());
    }

    /// Телепорт пешки в точку `at` — спасение застрявшего и смена яруса LOD.
    /// Оба конца интерполяции сходятся на новой точке.
    ///
    /// Отчёт в сетку — [`SpatialGrid::insert`], и только когда точка сменилась:
    /// телепорт на месте (смена яруса не двигает пешку) переездом не является,
    /// и сетка его не видит — её и так ведёт её собственный писатель.
    pub fn teleport(&mut self, grids: &mut PawnGrids, at: Vec2) {
        let was_at = self.sim_position.get();
        self.sim_position.0 = at;
        self.previous.0 = at;
        if at != was_at {
            grids.relocated(self.entity, self.species, at);
        }
    }

    /// Тот же телепорт, но отчёт в сетку откладывается до конца прохода
    /// ([`DeferredRelocations`]) — там, где сетка занята самим обходом
    /// (`assign_lod_tiers`).
    ///
    /// Концы интерполяции пишутся сразу же: сетка — не единственный читатель
    /// позиции, и экран не обязан ждать конца прохода.
    pub fn teleport_deferred(&mut self, deferred: &mut DeferredRelocations, at: Vec2) {
        let was_at = self.sim_position.get();
        self.sim_position.0 = at;
        self.previous.0 = at;
        if at != was_at {
            deferred.0.push((self.entity, self.species, at));
        }
    }

    /// Толчок: чужая пешка или демон поставили эту пешку в точку `to`
    /// (расталкивание, бросок демона).
    ///
    /// Позиция пишется целиком — толчок не спрашивает пешку, хочет ли она.
    /// Прошлая позиция — по вине толкнувшего: пешка, ходившая этим тиком,
    /// держит точку на начало шага, и интерполяция доедет оттуда; стоящая
    /// сводит оба конца на новом месте, чтобы не тянуться к точке тика назад.
    pub fn push(&mut self, grids: &mut PawnGrids, to: Vec2, stepped_this_tick: bool) {
        let was_at = self.sim_position.get();
        self.sim_position.0 = to;
        if !stepped_this_tick {
            self.previous.0 = to;
        }
        grids.moved(self.entity, self.species, was_at, to);
    }
}

#[cfg(test)]
mod tests {
    //! Дверь проверяется значениями, без `App`: мир с сетками обоих видов,
    //! компоненты пешки — запросом, метод двери применяется, команды
    //! применяются обратно. Содержание сетки проверяется публичным поиском по
    //! одной ячейке (`holds`) — поля сетки закрыты её модулю, и побайтовое
    //! сравнение с эталонной вставкой по живым позициям остаётся пином самой
    //! сетки (`spatial.rs`); здесь проверяется дверь — каждый вид переезда
    //! ведёт и концы интерполяции, и сетку вида.

    use bevy::ecs::system::SystemState;

    use super::*;
    use crate::movement::components::{MovableState, NeedsWanderTarget};
    use crate::spatial::CELL_SIZE;

    /// Пустой мир с обеими сетками.
    fn yard() -> World {
        let mut world = World::new();
        world.insert_resource(SpatialGrid::<Human>::default());
        world.insert_resource(SpatialGrid::<Demon>::default());
        world
    }

    /// Пешка вида `species` в точке `at`, уже вставленная в свою сетку —
    /// сетка в игре встречает пешку на спавне (observer `On<Add>`).
    fn spawn_pawn(world: &mut World, at: Vec2, species: Species) -> Entity {
        let entity = world
            .spawn((
                Movable::new(1.0),
                SimPosition::new(at),
                PreviousSimPosition::new(at),
                species,
            ))
            .id();
        match species {
            Species::Human => {
                world
                    .resource_mut::<SpatialGrid<Human>>()
                    .insert(entity, at);
            }
            Species::Demon => {
                world
                    .resource_mut::<SpatialGrid<Demon>>()
                    .insert(entity, at);
            }
        }
        entity
    }

    /// Прогон одного метода двери: компоненты пешки — запросом, метод
    /// применяется к [`PawnEdit`] и обеим сеткам, команды применяются обратно
    /// в мир.
    fn edit(
        world: &mut World,
        entity: Entity,
        species: Option<Species>,
        apply: impl FnOnce(&mut PawnEdit, &mut PawnGrids),
    ) {
        let mut params = SystemState::<(
            Commands,
            Option<ResMut<SpatialGrid<Human>>>,
            Option<ResMut<SpatialGrid<Demon>>>,
            Query<(&mut Movable, &mut SimPosition, &mut PreviousSimPosition)>,
        )>::new(world);
        let (mut commands, humans, demons, mut pawns) = params.get_mut(world).unwrap();
        let Ok((mut movable, mut sim_position, mut previous)) = pawns.get_mut(entity) else {
            panic!("пешка {entity} потеряла компоненты движения");
        };
        let mut grids = PawnGrids { humans, demons };
        apply(
            &mut PawnEdit {
                entity,
                movable: &mut movable,
                sim_position: &mut sim_position,
                previous: &mut previous,
                commands: &mut commands,
                species,
            },
            &mut grids,
        );
        params.apply(world);
    }

    /// Вылить накопленное в сетки — отдельным прогоном, как `assign_lod_tiers`
    /// делает после своего обхода.
    fn flush(world: &mut World, deferred: &mut DeferredRelocations) {
        let mut params = SystemState::<(
            Option<ResMut<SpatialGrid<Human>>>,
            Option<ResMut<SpatialGrid<Demon>>>,
        )>::new(world);
        let (humans, demons) = params.get_mut(world).unwrap();
        let mut grids = PawnGrids { humans, demons };
        deferred.flush(&mut grids);
        params.apply(world);
    }

    /// Ведёт ли сетка вида `T` кого-нибудь в ячейке точки `pos` (радиус 0 —
    /// ровно одна ячейка).
    fn holds<T: Send + Sync + 'static>(world: &World, pos: Vec2) -> bool {
        world
            .resource::<SpatialGrid<T>>()
            .any_in_cells_around(pos, 0.0)
    }

    fn position_of(world: &World, entity: Entity) -> Vec2 {
        world.get::<SimPosition>(entity).unwrap().get()
    }

    fn previous_of(world: &World, entity: Entity) -> Vec2 {
        world.get::<PreviousSimPosition>(entity).unwrap().get()
    }

    // --- шаг ---

    /// Шаг ставит прошлой позицией точку на начало шага (интерполяция довозит
    /// шаг до экрана) и отчётит сетке вида переезд.
    #[test]
    fn a_step_moves_both_ends_and_reports_the_grid() {
        let mut world = yard();
        let at = Vec2::new(90.0, 90.0);
        let stepped_to = at + Vec2::X * (CELL_SIZE * 3.0);
        let pawn = spawn_pawn(&mut world, at, Species::Human);

        edit(&mut world, pawn, Some(Species::Human), |pawn, grids| {
            pawn.apply_step(grids, stepped_to, StepOutcome::Moved);
        });

        assert_eq!(position_of(&world, pawn), stepped_to);
        assert_eq!(
            previous_of(&world, pawn),
            at,
            "прошлой позицией стала точка на начало шага"
        );
        assert!(
            holds::<Human>(&world, stepped_to),
            "сетка ведёт новое место"
        );
        assert!(!holds::<Human>(&world, at), "старая ячейка опустела");
    }

    /// Шаг, не сдвинувший пешку, не притворяется шагом: оба конца стоят на
    /// месте и сеточная запись не роняется.
    #[test]
    fn a_step_that_moved_nowhere_leaves_the_world_as_it_stood() {
        let mut world = yard();
        let at = Vec2::new(90.0, 90.0);
        let pawn = spawn_pawn(&mut world, at, Species::Human);

        edit(&mut world, pawn, Some(Species::Human), |pawn, grids| {
            pawn.apply_step(grids, at, StepOutcome::Moved);
        });

        assert_eq!(position_of(&world, pawn), at);
        assert_eq!(
            previous_of(&world, pawn),
            at,
            "оба конца — одна точка: пешка стоит"
        );
        assert!(
            holds::<Human>(&world, at),
            "сетка не потеряла стоящую пешку"
        );
    }

    /// Приход сводит оба конца на итоговой точке и снимает движение:
    /// состояние — простой, следующую цель выбирает поведение.
    #[test]
    fn an_arrived_step_collapses_both_ends_and_drops_to_idle() {
        let mut world = yard();
        let at = Vec2::new(90.0, 90.0);
        let stepped_to = at + Vec2::X * (CELL_SIZE * 3.0);
        let pawn = spawn_pawn(&mut world, at, Species::Human);

        edit(&mut world, pawn, Some(Species::Human), |pawn, grids| {
            pawn.apply_step(
                grids,
                stepped_to,
                StepOutcome::Arrived {
                    destination_reached: true,
                },
            );
        });

        assert_eq!(position_of(&world, pawn), stepped_to);
        assert_eq!(
            previous_of(&world, pawn),
            position_of(&world, pawn),
            "оба конца сходятся: пешка больше не движется"
        );
        assert_eq!(
            world.get::<Movable>(pawn).unwrap().state,
            MovableState::Idle
        );
        assert!(world.get::<NeedsWanderTarget>(pawn).is_some());
    }

    /// Докат, упёршийся в непроходимое (`Halted`), сводит оба конца и снимает
    /// маркер движения — у этого останова состояние меняет не `Movable`, а
    /// тег.
    #[test]
    fn a_halted_step_collapses_both_ends_and_drops_the_moving_tag() {
        let mut world = yard();
        let at = Vec2::new(90.0, 90.0);
        let stepped_to = at + Vec2::X * (CELL_SIZE * 3.0);
        let pawn = world
            .spawn((
                Movable::new(1.0),
                SimPosition::new(at),
                PreviousSimPosition::new(at),
                MovableStateMovingTag,
                Species::Human,
            ))
            .id();
        world.resource_mut::<SpatialGrid<Human>>().insert(pawn, at);

        edit(&mut world, pawn, Some(Species::Human), |pawn, grids| {
            pawn.apply_step(grids, stepped_to, StepOutcome::Halted);
        });

        assert_eq!(position_of(&world, pawn), stepped_to);
        assert_eq!(previous_of(&world, pawn), position_of(&world, pawn));
        assert!(
            world.get::<MovableStateMovingTag>(pawn).is_none(),
            "маркер движения снят"
        );
    }

    // --- телепорт ---

    /// Телепорт (спасение) сводит оба конца на новой точке и переставляет
    /// пешку в сетке вида: место сменилось скачком, старую ячейку надо найти
    /// и вычистить — `insert`, не `moved`.
    #[test]
    fn a_teleport_moves_both_ends_into_the_grid() {
        let mut world = yard();
        let at = Vec2::new(90.0, 90.0);
        let free = at + Vec2::new(CELL_SIZE * 3.0, CELL_SIZE * 2.0);
        let pawn = spawn_pawn(&mut world, at, Species::Human);

        edit(&mut world, pawn, Some(Species::Human), |pawn, grids| {
            pawn.teleport(grids, free);
        });

        assert_eq!(position_of(&world, pawn), free);
        assert_eq!(
            previous_of(&world, pawn),
            free,
            "оба конца сходятся на новом месте"
        );
        assert!(holds::<Human>(&world, free));
        assert!(!holds::<Human>(&world, at), "старая ячейка вычищена");
    }

    /// Телепорт на месте (смена яруса LOD не двигает пешку) не переезжает:
    /// сетка остаётся при своём — даже когда ей приписали пешку заново.
    #[test]
    fn a_teleport_in_place_is_not_a_move_for_the_grid() {
        let mut world = yard();
        let at = Vec2::new(90.0, 90.0);
        let pawn = spawn_pawn(&mut world, at, Species::Human);
        // без вычистки проверка была бы бессильной: и insert, и пропуск
        // оставили бы сетку с пешкой
        world.resource_mut::<SpatialGrid<Human>>().remove(pawn);

        edit(&mut world, pawn, Some(Species::Human), |pawn, grids| {
            pawn.teleport(grids, at);
        });

        assert_eq!(position_of(&world, pawn), at);
        assert_eq!(previous_of(&world, pawn), at);
        assert!(
            !holds::<Human>(&world, at),
            "телепорт на месте не вставляет пешку заново"
        );
    }

    /// Отложенный телепорт пишет концы сразу (экран не ждёт конца прохода),
    /// но в сетку попадает только после [`DeferredRelocations::flush`] —
    /// promote держит сетку занятой своим обходом.
    #[test]
    fn a_deferred_teleport_reaches_the_grid_only_on_flush() {
        let mut world = yard();
        let at = Vec2::new(90.0, 90.0);
        let free = at + Vec2::new(CELL_SIZE * 3.0, CELL_SIZE * 2.0);
        let pawn = spawn_pawn(&mut world, at, Species::Human);
        let mut deferred = DeferredRelocations::default();

        edit(&mut world, pawn, Some(Species::Human), |pawn, _| {
            pawn.teleport_deferred(&mut deferred, free);
        });

        assert_eq!(position_of(&world, pawn), free, "концы написаны сразу");
        assert_eq!(previous_of(&world, pawn), free);
        assert!(
            holds::<Human>(&world, at),
            "до flush сетка держит старое место"
        );
        assert!(
            !holds::<Human>(&world, free),
            "до flush сетка не знает нового"
        );

        flush(&mut world, &mut deferred);

        assert!(
            holds::<Human>(&world, free),
            "после flush сетка знает новое место"
        );
        assert!(!holds::<Human>(&world, at));
    }

    // --- толчок ---

    /// Толчок стоящей пешки сводит оба конца на новом месте — интерполяция не
    /// тянет её к точке прошлого тика.
    #[test]
    fn a_push_of_a_pawn_that_did_not_step_collapses_both_ends() {
        let mut world = yard();
        let at = Vec2::new(90.0, 90.0);
        let pushed_to = at + Vec2::X * (CELL_SIZE * 2.0);
        let pawn = spawn_pawn(&mut world, at, Species::Human);

        edit(&mut world, pawn, Some(Species::Human), |pawn, grids| {
            pawn.push(grids, pushed_to, false);
        });

        assert_eq!(position_of(&world, pawn), pushed_to);
        assert_eq!(
            previous_of(&world, pawn),
            pushed_to,
            "стоящая пешка не тянется к точке тика назад"
        );
        assert!(holds::<Human>(&world, pushed_to));
        assert!(!holds::<Human>(&world, at));
    }

    /// Толчок пешки, ходившей этим тиком, не трогает её прошлую позицию:
    /// шаг — первый писатель тика, интерполяция доедет от точки на начало
    /// шага (Move идёт раньше Separation).
    #[test]
    fn a_push_keeps_the_past_of_a_pawn_that_stepped_this_tick() {
        let mut world = yard();
        let at = Vec2::new(90.0, 90.0);
        let stepped_to = at + Vec2::Y * (CELL_SIZE * 2.0);
        let pushed_to = stepped_to + Vec2::X * (CELL_SIZE * 2.0);
        let pawn = spawn_pawn(&mut world, at, Species::Human);

        edit(&mut world, pawn, Some(Species::Human), |pawn, grids| {
            pawn.apply_step(grids, stepped_to, StepOutcome::Moved);
        });
        edit(&mut world, pawn, Some(Species::Human), |pawn, grids| {
            pawn.push(grids, pushed_to, true);
        });

        assert_eq!(position_of(&world, pawn), pushed_to);
        assert_eq!(
            previous_of(&world, pawn),
            at,
            "прошлая позиция осталась точкой на начало шага"
        );
        assert!(holds::<Human>(&world, pushed_to));
        assert!(
            !holds::<Human>(&world, stepped_to),
            "толчок переотчитал сетку"
        );
    }

    // --- вид ---

    /// Пешка без вида (`None`) в сетки не попадает — семантика отладочного
    /// ходока, только теперь в одном месте двери.
    #[test]
    fn a_pawn_without_a_species_reports_no_grid() {
        let mut world = yard();
        let at = Vec2::new(90.0, 90.0);
        let stepped_to = at + Vec2::X * (CELL_SIZE * 3.0);
        let walker = world
            .spawn((
                Movable::new(1.0),
                SimPosition::new(at),
                PreviousSimPosition::new(at),
            ))
            .id();

        edit(&mut world, walker, None, |pawn, grids| {
            pawn.apply_step(grids, stepped_to, StepOutcome::Moved);
        });

        assert_eq!(position_of(&world, walker), stepped_to);
        assert!(!holds::<Human>(&world, stepped_to));
        assert!(!holds::<Demon>(&world, stepped_to));
    }

    /// Демон отчётит свою сетку — сеток две, и вид решает, в какую.
    #[test]
    fn a_demon_step_reports_the_demon_grid() {
        let mut world = yard();
        let at = Vec2::new(90.0, 90.0);
        let stepped_to = at + Vec2::X * (CELL_SIZE * 3.0);
        let pawn = spawn_pawn(&mut world, at, Species::Demon);

        edit(&mut world, pawn, Some(Species::Demon), |pawn, grids| {
            pawn.apply_step(grids, stepped_to, StepOutcome::Moved);
        });

        assert!(
            holds::<Demon>(&world, stepped_to),
            "демон в демонской сетке"
        );
        assert!(!holds::<Demon>(&world, at));
        assert!(
            !holds::<Human>(&world, stepped_to),
            "демон не попадает в людскую сетку"
        );
    }

    /// Тест-двор «сетка ≡ мир»: пешки ведутся дверью через один тик — шаг,
    /// приход, толчок и спасение-телепорт — и обе сетки совпадают с миром:
    /// каждая живая пешка вида найдена у живой точки, ни одна покинутая
    /// ячейка не держит призрака, пешка без вида в сетках не числится.
    /// Эталон — сетка, собранная вставками по живым позициям, — сверяется
    /// публичным поиском по ячейкам; пин побайтового эквивалентности — в
    /// `spatial.rs`, где поле сетки доступно.
    #[test]
    fn the_grids_keep_up_with_the_world_through_a_step_a_push_and_a_rescue() {
        let mut world = yard();
        // старты — по разным ячейкам, чтобы поиск по одной ячейке был точным
        let start = Vec2::new(90.0, 90.0);
        let spots = [
            start,
            start + Vec2::new(CELL_SIZE * 2.0, CELL_SIZE * 4.0),
            start + Vec2::new(CELL_SIZE * 6.0, CELL_SIZE * 1.0),
            start + Vec2::new(CELL_SIZE * 3.0, CELL_SIZE * 7.0),
            start + Vec2::new(CELL_SIZE * 1.0, CELL_SIZE * 7.0),
        ];
        let stepper = spawn_pawn(&mut world, spots[0], Species::Human);
        let fleer = spawn_pawn(&mut world, spots[1], Species::Human);
        let demon = spawn_pawn(&mut world, spots[2], Species::Demon);
        let walker = world
            .spawn((
                Movable::new(1.0),
                SimPosition::new(spots[3]),
                PreviousSimPosition::new(spots[3]),
            ))
            .id();
        let promoted = spawn_pawn(&mut world, spots[4], Species::Human);

        // один тик двери: шаг, приход, толчок, отложенное спасение
        let steppers_end = spots[0] + Vec2::X * (CELL_SIZE * 2.0);
        edit(&mut world, stepper, Some(Species::Human), |pawn, grids| {
            pawn.apply_step(grids, steppers_end, StepOutcome::Moved);
        });
        let fleers_end = spots[1] + Vec2::Y * (CELL_SIZE * 2.0);
        edit(&mut world, fleer, Some(Species::Human), |pawn, grids| {
            pawn.apply_step(
                grids,
                fleers_end,
                StepOutcome::Arrived {
                    destination_reached: true,
                },
            );
        });
        let demons_end = spots[2] - Vec2::X * (CELL_SIZE * 2.0);
        edit(&mut world, demon, Some(Species::Demon), |pawn, grids| {
            pawn.push(grids, demons_end, false);
        });
        let rescue_spot = spots[3] + Vec2::new(CELL_SIZE * 2.0, -CELL_SIZE * 2.0);
        let mut deferred = DeferredRelocations::default();
        edit(&mut world, promoted, Some(Species::Human), |pawn, _| {
            pawn.teleport_deferred(&mut deferred, rescue_spot);
        });
        flush(&mut world, &mut deferred);

        // мир: каждая живая пешка вида — у живой точки
        assert!(holds::<Human>(&world, steppers_end));
        assert!(holds::<Human>(&world, fleers_end));
        assert!(holds::<Demon>(&world, demons_end));
        assert!(holds::<Human>(&world, rescue_spot));
        // …и только у живой: покинутые ячейки пусты
        assert!(!holds::<Human>(&world, spots[0]));
        assert!(!holds::<Human>(&world, spots[1]));
        assert!(!holds::<Demon>(&world, spots[2]));
        assert!(!holds::<Human>(&world, spots[4]));
        // пешка без вида нигде не числится — ни на месте, ни в приписке
        assert!(!holds::<Human>(&world, spots[3]));
        assert!(!holds::<Demon>(&world, spots[3]));
        assert_eq!(
            position_of(&world, walker),
            spots[3],
            "пешка без вида не тронута"
        );

        // концы интерполяции согласованы с каждым видом переезда
        assert_eq!(
            previous_of(&world, stepper),
            spots[0],
            "шаг тянет интерполяцию от точки на начало шага"
        );
        assert_eq!(position_of(&world, fleer), fleers_end);
        assert_eq!(
            previous_of(&world, fleer),
            fleers_end,
            "приход сводит концы"
        );
        assert_eq!(position_of(&world, demon), demons_end);
        assert_eq!(
            previous_of(&world, demon),
            demons_end,
            "толчок стоящего сводит концы"
        );
        assert_eq!(position_of(&world, promoted), rescue_spot);
        assert_eq!(
            previous_of(&world, promoted),
            rescue_spot,
            "спасение сводит концы"
        );
    }
}
