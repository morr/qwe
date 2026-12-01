//! Деревья модели: сырьё посадки (ряды и ноды) и то, что посадка в него
//! кладёт, — раскладка аллей и списки посаженных деревьев.

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Аллея из OSM (`natural=tree_row`): осевая полилиния и то, что данные знают о
/// самой посадке. Деревья по ней расставляет `planting::plant_rows`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeRow {
    pub points: Vec<Vec2>,
    /// Шаг посадки из тегов, м (`spacing`, либо длина / (`count` − 1)).
    /// `None` — в данных шага нет, и он берётся из ползунка плотности.
    ///
    /// Теги эти в OSM редки и полустандартны, так что почти каждый ряд —
    /// `None`; ветка «шаг из данных» проверяется тестом, а не городом.
    pub spacing: Option<f32>,
    /// Радиус кроны из `diameter_crown`, м. `None` — разыгрывается, как в лесу.
    pub radius: Option<f32>,
}

/// Одиночное дерево из OSM (`node natural=tree`): позиция и радиус кроны из
/// `diameter_crown`. `None` — радиус разыгрывается, как в лесу. Сажает
/// `planting::plant_standalone`; ноды в лесу и у аллей там же и отсеиваются.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TreeNode {
    pub pos: Vec2,
    pub radius: Option<f32>,
}

/// Посаженное дерево: центр, радиус кроны и плотность, на которой оно
/// появляется — дерево видно, пока ползунок плотности не ниже его порога.
pub type PlantedTree = (Vec2, f32, f32);

/// Что делать с деревом аллеи, попавшим на занятое место.
///
/// Живёт здесь, а не в `planting`, потому что по нему раскладываются аллеи
/// ([`RowTrees`]): политика — часть состояния модели, а не только аргумент
/// посадки. Игра переключает её на лету из панели Tree rows, поэтому обе
/// раскладки считаются на загрузке разом (см. `planting::plant_rows`). Сама
/// модель — только значение: порядок листания и подписи строк панели — у
/// ручки в игре, а не здесь.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum TreeRowPlacement {
    /// Позиция из OSM как есть: выбрасываются только деревья в домах и в воде.
    ///
    /// Именно так, потому что ширина дороги у нас **синтезирована**
    /// по классу highway (8–16 м) и о настоящих кромках ничего не знает.
    /// Аллея вдоль бульвара сплошь и рядом лежит внутри этой ширины, и полная
    /// проверка `blocked` стёрла бы ровно те ряды, ради которых всё и делалось.
    #[default]
    Keep,
    /// Занятое место — сдвиг вперёд по ряду до свободного; не нашлось на длине
    /// одного шага — дерева нет. Дороги и газоны при этом уважаются полностью.
    Slide,
}

/// Что решает, **где именно** встанут деревья аллеи: политика размещения и то,
/// слушаем ли мы шаг из тегов OSM. Обе оси меняют позиции, а не вид, поэтому
/// каждое сочетание раскладывается на загрузке и переключение в UI остаётся
/// пересборкой массива, а не пересадкой (см. [`RowTrees`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeRowLayout {
    pub placement: TreeRowPlacement,
    /// `true` — шаг берётся из `spacing` / `count`, и ползунок плотности такой
    /// ряд не прореживает. `false` — теги игнорируются, ряд живёт по ползунку
    /// наравне с лесом.
    pub osm_spacing: bool,
}

impl Default for TreeRowLayout {
    fn default() -> Self {
        // по умолчанию данные важнее ползунка: если картограф проставил шаг,
        // он знает про эту аллею больше, чем наша формула
        Self {
            placement: TreeRowPlacement::default(),
            osm_spacing: true,
        }
    }
}

impl TreeRowLayout {
    pub const ALL: [Self; 4] = [
        Self {
            placement: TreeRowPlacement::Keep,
            osm_spacing: true,
        },
        Self {
            placement: TreeRowPlacement::Keep,
            osm_spacing: false,
        },
        Self {
            placement: TreeRowPlacement::Slide,
            osm_spacing: true,
        },
        Self {
            placement: TreeRowPlacement::Slide,
            osm_spacing: false,
        },
    ];
}

/// Аллеи, разложенные под каждое сочетание [`TreeRowLayout`]. Четыре варианта
/// вместо одного стоят копейки — рядов на карте сотни против десятков тысяч
/// лесных деревьев, — а взамен переключение любой из двух ручек не трогает
/// индексы близости, которые строятся по всем домам и дорогам карты.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RowTrees([Vec<PlantedTree>; 4]);

impl RowTrees {
    fn slot(layout: TreeRowLayout) -> usize {
        TreeRowLayout::ALL
            .iter()
            .position(|&known| known == layout)
            .expect("TreeRowLayout::ALL перечисляет все сочетания")
    }

    pub fn get(&self, layout: TreeRowLayout) -> &[PlantedTree] {
        &self.0[Self::slot(layout)]
    }

    pub fn set(&mut self, layout: TreeRowLayout, trees: Vec<PlantedTree>) {
        self.0[Self::slot(layout)] = trees;
    }
}
