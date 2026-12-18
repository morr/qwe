//! Заявки на жертв: сколько демонов уже гонятся за каждым человеком.
//!
//! Инвариант «максимум [`MAX_CHASERS_PER_TARGET`] преследователей на одного
//! человека» держался шестью рукописными правками `HashMap` в двух системах, а
//! освобождение места было `*entry(x).or_insert(1) -= 1` по `usize`: одна
//! новая ветка выхода из погони, не знающая, что вычитать надо не всегда, — и
//! счётчик уходит под ноль. Здесь занятость мест знает одно значение, а какие
//! выходы её освобождают — [`ChaseAction::releases_claim`].
//!
//! Счёт живёт ровно один тик: обе системы собирают его заново из своей
//! выборки — в `Local`-ячейку системы, чья ёмкость переживает тики. Не ресурс
//! и не компонент намеренно — единственный источник правды о том, кто кого
//! гонит, это `ChaseTarget` на демоне, и отдельный счётчик между тиками
//! пришлось бы вести в такт спавнам и смертям. Ресурсом счёт быть не может и
//! по другой причине: лишний ресурс меняет записанный прогон реплея
//! (`tests/determinism.rs`), хоть логика демонов остаётся той же.

use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use super::decide::MAX_CHASERS_PER_TARGET;

#[derive(Default, Debug)]
pub struct ChaseClaims(HashMap<Entity, usize>);

impl ChaseClaims {
    /// Счёт по целям уже идущих погонь — `ChaseTarget` каждого демона выборки.
    #[cfg(test)]
    pub fn of(targets: impl Iterator<Item = Entity>) -> Self {
        Self::default().refilled(targets)
    }

    /// Пересобрать счёт на месте: таблица очищается, ёмкость остаётся с прошлых
    /// тиков, место под новую выборку резервируется сразу — в стационаре
    /// шторма пересборка не аллоцирует вовсе, вместо девяти переразмещений с
    /// перехешированием у таблицы, начатой с пустой.
    pub fn refilled(mut self, targets: impl Iterator<Item = Entity>) -> Self {
        self.0.clear();
        let (expected, _) = targets.size_hint();
        self.0.reserve(expected);
        for target in targets {
            self.claim(target);
        }
        self
    }

    /// Демон встал в очередь на эту жертву.
    pub fn claim(&mut self, target: Entity) {
        *self.0.entry(target).or_insert(0) += 1;
    }

    /// Демон вышел из погони за ЖИВОЙ жертвой и освободил своё место.
    ///
    /// Освобождение места, которого никто не занимал, — не арифметическая
    /// мелочь, а признак того, что вызывающий отпустил цель дважды; счёт при
    /// этом остаётся на нуле, но в отладочной сборке это падает здесь, а не
    /// расходится тихо.
    pub fn release(&mut self, target: Entity) {
        let taken = self.0.entry(target).or_insert(0);
        debug_assert!(*taken > 0, "освобождено место, которое никто не занимал");
        *taken = taken.saturating_sub(1);
    }

    /// Демон сменил жертву: место у прежней освободилось, у новой — занято.
    ///
    /// Одна операция, а не пара `release` + `claim`, по той же причине, по
    /// которой у выходов из погони есть
    /// [`releases_claim`](super::decide::ChaseAction::releases_claim): смена
    /// была **четвёртым** местом, где счёт правится, и единственным, мимо
    /// которого проходил исчерпывающий `match` по выходам. Заметить, что новая
    /// ветка применения забыла половину пары, было негде.
    pub fn transfer(&mut self, from: Entity, to: Entity) {
        self.release(from);
        self.claim(to);
    }

    /// Мест больше нет: цель делят [`MAX_CHASERS_PER_TARGET`] демонов.
    pub fn is_full(&self, target: Entity) -> bool {
        !self.has_room_for(target, MAX_CHASERS_PER_TARGET)
    }

    /// Влезет ли ещё один преследователь при таком лимите. Лимит — параметр, а
    /// не константа: распадаясь из «клещей», демон ищет строго никем не занятую
    /// жертву, а не просто неполную (`SwitchRule::max_chasers`).
    pub fn has_room_for(&self, target: Entity, max: usize) -> bool {
        self.chasers(target) < max
    }

    fn chasers(&self, target: Entity) -> usize {
        self.0.get(&target).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(index: u32) -> Entity {
        Entity::from_raw_u32(index).expect("entity")
    }

    #[test]
    fn a_target_nobody_chases_has_room() {
        let claims = ChaseClaims::default();
        assert!(!claims.is_full(target(1)));
    }

    /// «Клещи» из двух допустимы, третий демон — уже толпа.
    #[test]
    fn two_chasers_fill_a_target() {
        let mut claims = ChaseClaims::default();
        claims.claim(target(1));
        assert!(!claims.is_full(target(1)), "одного мало для полной цели");
        claims.claim(target(1));
        assert!(claims.is_full(target(1)));
    }

    /// Заявки считаются по каждой цели отдельно.
    #[test]
    fn filling_one_target_leaves_the_others_free() {
        let mut claims = ChaseClaims::of([target(1), target(1)].into_iter());
        assert!(claims.is_full(target(1)));
        assert!(!claims.is_full(target(2)));
        claims.claim(target(2));
        assert!(!claims.is_full(target(2)));
    }

    /// Отказ от погони возвращает место следующему демону — то, ради чего
    /// `GaveUp` вообще освобождает заявку.
    #[test]
    fn releasing_frees_the_slot_for_the_next_demon() {
        let mut claims = ChaseClaims::of([target(1), target(1)].into_iter());
        claims.release(target(1));
        assert!(!claims.is_full(target(1)));
    }

    /// Лимит смены цели на «клещах»: годится только жертва, которую не
    /// преследует вообще никто.
    #[test]
    fn a_limit_of_one_wants_a_target_nobody_took() {
        let mut claims = ChaseClaims::default();
        assert!(claims.has_room_for(target(1), 1));
        claims.claim(target(1));
        assert!(!claims.has_room_for(target(1), 1));
        // при общем лимите место ещё есть — правила разные, счёт один
        assert!(!claims.is_full(target(1)));
    }

    /// Двойное освобождение — ошибка вызывающего, а не «ну и ладно»: раньше
    /// оно вычитало из `usize` и уводило счётчик под ноль.
    #[test]
    #[should_panic(expected = "никто не занимал")]
    fn releasing_a_slot_nobody_took_is_caught() {
        let mut claims = ChaseClaims::default();
        claims.release(target(1));
    }

    /// Пересборка не оставляет от прошлого тика ничего, а ёмкость держит и
    /// растёт под размер выборки заранее (в шторме сборка без аллокаций).
    #[test]
    fn a_refill_starts_clean_and_keeps_the_capacity() {
        let claims = ChaseClaims::default().refilled((0..450).map(target));
        assert!(!claims.is_full(target(1)));
        let capacity = claims.0.capacity();
        assert!(
            capacity >= 450,
            "под 450 преследователей места не зарезервировано"
        );

        let claims = claims.refilled([target(500)].into_iter());
        assert!(
            !claims.is_full(target(500)) && claims.has_room_for(target(1), 1),
            "заявка прошлого тика выжила"
        );
        assert_eq!(
            claims.0.capacity(),
            capacity,
            "ёмкость потеряна при пересборке"
        );
    }

    /// Смена жертвы двигает ровно одно место и не теряет его по дороге.
    #[test]
    fn a_transfer_moves_one_slot_and_keeps_the_count() {
        let mut claims = ChaseClaims::of([target(1), target(1)].into_iter());
        assert!(claims.is_full(target(1)));

        claims.transfer(target(1), target(2));

        assert!(
            !claims.is_full(target(1)),
            "место у прежней не освободилось"
        );
        assert!(
            !claims.has_room_for(target(2), 1),
            "место у новой не занято"
        );
    }
}
