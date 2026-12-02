//! Карта в мире — ресурс-носитель разобранной карты и посаженных деревьев.
//!
//! [`MapData`] — данные: их собирает разбор OSM, а работают с ними и игра, и
//! тесты, и офлайн-замеры — просто значением, без мира. Роль ресурса Bevy —
//! не про данные, а про то, что карта лежит в мире, пока мир жив: её берёт
//! отдельный тонкий тип, и сама [`MapData`] остаётся обычной структурой,
//! которую можно увезти в крейт без Bevy.
//!
//! Рядом с картой — [`PlantedTrees`]: посаженные деревья и набор, собранный из
//! них под ручки панелей. Это состояние мира, а не данные города: набор
//! пересобирают на лету, а в потоке загрузки его собирают в стороне от карты,
//! потому что все дорожки читают `MapData` одновременно. Набор живёт одним
//! ресурсом с картой, чтобы жить с ней одну жизнь: смена города заменяет оба,
//! и признак «под какой состав собран» уезжает вместе с ними.
//!
//! Разыменовывается в [`MapData`] насквозь ([`Deref`] / [`DerefMut`]):
//! система, принявшая `Res<WorldMap>`, читает `map.roads` как читала, а
//! отслеживание изменения (`Res::is_changed`, `resource_changed`) срабатывает
//! на запись через `ResMut<WorldMap>` так же, как срабатывала на
//! `ResMut<MapData>`.

use std::ops::{Deref, DerefMut};

use bevy::math::Vec2;
use bevy::prelude::Resource;

use qwe_osm::MapData;

use crate::map::trees::{PlantedTrees, TreeCompose};

/// Карта города, лежащая в мире: [`MapData`] в роли ресурса, а рядом —
/// посаженные деревья с собранным из них набором.
#[derive(Resource, Default)]
pub struct WorldMap {
    pub map: MapData,
    pub trees: PlantedTrees,
}

impl Deref for WorldMap {
    type Target = MapData;

    fn deref(&self) -> &MapData {
        &self.map
    }
}

impl DerefMut for WorldMap {
    fn deref_mut(&mut self) -> &mut MapData {
        &mut self.map
    }
}

impl WorldMap {
    /// Мир над разобранной картой — **без деревьев**: посадку платит поток
    /// загрузки (`prepare::build_overlapped_world` сажает своей полосой и
    /// кладёт результат в `trees`); тому, кто собирает карту вне потока, —
    /// [`Self::planted`].
    pub fn new(map: MapData) -> Self {
        Self {
            map,
            trees: PlantedTrees::default(),
        }
    }

    /// Мир над разобранной картой с посаженными деревьями — для того, кто
    /// собирает карту вне потока загрузки (витрина): сажает здесь же, синхронно,
    /// и собирает набор под `compose`.
    pub fn planted(map: MapData, window: Vec2, compose: TreeCompose) -> Self {
        let planted = crate::map::trees::plant_trees(&map, window);
        Self {
            map,
            trees: PlantedTrees::planted(planted, compose),
        }
    }
}
