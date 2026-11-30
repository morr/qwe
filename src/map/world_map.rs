//! Карта в мире — ресурс-носитель разобранной карты.
//!
//! [`MapData`] — данные: их собирает разбор OSM, а работают с ними и игра, и
//! тесты, и офлайн-замеры — просто значением, без мира. Роль ресурса Bevy —
//! не про данные, а про то, что карта лежит в мире, пока мир жив: её берёт
//! отдельный тонкий тип, и сама [`MapData`] остаётся обычной структурой,
//! которую можно увезти в крейт без Bevy.
//!
//! Разыменовывается в [`MapData`] насквозь ([`Deref`] / [`DerefMut`]):
//! система, принявшая `Res<WorldMap>`, читает `map.roads` как читала, а
//! отслеживание изменения (`Res::is_changed`, `resource_changed`) срабатывает
//! на запись через `ResMut<WorldMap>` так же, как срабатывала на
//! `ResMut<MapData>`.

use bevy::prelude::Resource;
use derive_more::{Deref, DerefMut};

use super::osm::MapData;

/// Карта города, лежащая в мире: [`MapData`] в роли ресурса.
#[derive(Resource, Default, Deref, DerefMut)]
pub struct WorldMap(pub MapData);
