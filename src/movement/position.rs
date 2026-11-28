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
/// `pathfinding::accept_answer` принимали ровно эту пятёрку в одном и том же
/// порядке, а третий вызывающий — `systems::rescue_trapped_entities` — собирал
/// её из своего запроса. Врозь она смысла не имеет: переезд обязан поправить
/// оба конца интерполяции (`SimPosition` и `PreviousSimPosition`) и сбросить
/// путь (`Movable`) одним движением — иначе интерполяция протянет пешку через
/// полгорода за кадр. Тот же приём, что у
/// [`SeparationInput`](super::separation::SeparationInput) /
/// `SeparationOutput`, только над заимствованиями компонентов, а не над
/// ресурсами.
///
/// `Drop` не реализуется намеренно: `rescue_trapped_entities` читает
/// `sim_position` уже ПОСЛЕ вызова спасения, и освободить заимствование там
/// может только NLL.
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
