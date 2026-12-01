//! Ручка «сглаживание осевой»: сколько раз лента гонит свою осевую через
//! Chaikin. Само правило — в крейте (`qwe_osm::smooth`); здесь остаётся
//! значение ручки, потому что оно лежит в стилях, которые уезжают в
//! `settings.toml` через `Reflect`, — а его в крейте нет.

use bevy::prelude::*;

/// Имена вариантов — значения в `settings.toml` (`TreeRowStyle::smoothing`),
/// переименовывать их нельзя.
#[derive(Reflect, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Smoothing {
    /// Осевая ровно по данным OSM — как в самом OSM, где углы остаются острыми.
    Off,
    /// Один проход: улица на повороте перестаёт ломаться под углом, а рисунок
    /// сети ещё держится там, где OSM ставил узлы.
    #[default]
    Light,
    Strong,
}

impl Smoothing {
    pub const ALL: [Self; 3] = [Self::Off, Self::Light, Self::Strong];

    /// Число проходов, которое принимает `qwe_osm::smooth::smooth_path`.
    pub fn passes(self) -> usize {
        match self {
            Self::Off => 0,
            Self::Light => 1,
            Self::Strong => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Light => "Light",
            Self::Strong => "Strong",
        }
    }
}
