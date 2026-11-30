//! Данные выгрузки Overpass: окно в гео-координатах с локальной проекцией
//! (`GeoBounds`) и ответ сервера (формат `[out:json]` + `out geom` —
//! геометрия инлайн в way/relation). Сам запрос, имя кеша и его чистка —
//! загрузка игры (`osm/query.rs`): разбору нужны только ответ и окно.

use std::collections::{BTreeMap, HashMap};

use bevy::math::{DVec2, Vec2};
use serde::{Deserialize, Serialize, Serializer};

/// Гео-границы карты и локальная равнопромежуточная проекция:
/// метры от юго-западного угла bbox, y — на север.
pub struct GeoBounds {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
    /// Метров в градусе долготы на широте центра.
    lon_scale: f64,
    /// Метров в градусе широты.
    lat_scale: f64,
}

impl GeoBounds {
    /// Окно шириной `size.x` и высотой `size.y` метров вокруг точки `center`
    /// в проекции с `meters_per_deg_lat` метрами на градус широты. Окно знает
    /// только свои два масштаба: каким городом и какой картой его задали —
    /// дело звонящего, разбору это неважно.
    pub fn around(center: LatLon, size: Vec2, meters_per_deg_lat: f64) -> Self {
        let lon_scale = meters_per_deg_lat * center.lat.to_radians().cos();
        let half = DVec2::new(
            size.x as f64 / 2.0 / lon_scale,
            size.y as f64 / 2.0 / meters_per_deg_lat,
        );
        Self {
            south: center.lat - half.y,
            west: center.lon - half.x,
            north: center.lat + half.y,
            east: center.lon + half.x,
            lon_scale,
            lat_scale: meters_per_deg_lat,
        }
    }

    /// Размер окна в метрах — каким его задали [`Self::around`]: ширина по
    /// долготе, высота по широте. Разбор спрашивает размер у окна, а не у карты
    /// игры ([`super::planting`]: за краем окна деревьев нет).
    pub fn size(&self) -> Vec2 {
        Vec2::new(
            ((self.east - self.west) * self.lon_scale) as f32,
            ((self.north - self.south) * self.lat_scale) as f32,
        )
    }

    pub fn project(&self, lat: f64, lon: f64) -> Vec2 {
        Vec2::new(
            ((lon - self.west) * self.lon_scale) as f32,
            ((lat - self.south) * self.lat_scale) as f32,
        )
    }

    /// Метров в градусе долготы — масштаб проекции по x. Нужен тому, кто
    /// строит окно в метрах прямо в гео-координатах (`super::crop::GeoRect`),
    /// не проходя через `f32` метров карты.
    pub fn meters_per_deg_lon(&self) -> f64 {
        self.lon_scale
    }

    /// Обратная к [`project`](Self::project): метры карты — в гео-координаты.
    /// Настоящей выгрузке она не нужна (Overpass отдаёт гео, мы их только
    /// проецируем), а фикстурам разбора — да: сцену задают в тех же метрах, в
    /// которых потом проверяют результат, а ответ Overpass строят уже из них
    /// (`fixture::Overpass`).
    pub fn unproject(&self, point: Vec2) -> LatLon {
        LatLon {
            lat: self.south + point.y as f64 / self.lat_scale,
            lon: self.west + point.x as f64 / self.lon_scale,
        }
    }
}

/// Ответ Overpass. `Serialize` — ради одного читателя: срез выгрузки
/// ([`super::crop`]) выгружается файлом того же формата, который потом
/// читается как ответ.
#[derive(Deserialize, Serialize, Clone, Default)]
pub struct OverpassResponse {
    pub elements: Vec<Element>,
}

impl OverpassResponse {
    /// Ответ из текста выгрузки. Чтение лежит на ответе, а не в разборе
    /// ([`super::parse`]): разбору на вход нужен уже прочитанный ответ, и
    /// карта игры собирается из него той же дорогой, что из текста
    /// ([`super::assemble`]).
    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|error| format!("overpass json: {error}"))
    }
}

#[derive(Deserialize, Serialize, Clone)]
pub struct Element {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub id: u64,
    #[serde(
        default,
        skip_serializing_if = "HashMap::is_empty",
        serialize_with = "sorted_tags"
    )]
    pub tags: HashMap<String, String>,
    /// Координаты ноды: у node они лежат прямо в элементе, а не в `geometry`,
    /// как у way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lat: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lon: Option<f64>,
    /// Геометрия way (с `out geom`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<Vec<LatLon>>,
    /// Члены relation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<Vec<Member>>,
}

/// Теги по алфавиту: порядок `HashMap` у std свой на каждый запуск, и файл
/// среза без сортировки менялся бы от прогона к прогону целиком.
fn sorted_tags<S: Serializer>(
    tags: &HashMap<String, String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    tags.iter()
        .collect::<BTreeMap<_, _>>()
        .serialize(serializer)
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Debug)]
pub struct LatLon {
    pub lat: f64,
    pub lon: f64,
}

#[derive(Deserialize, Serialize, Clone)]
pub struct Member {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<Vec<LatLon>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Фикстуры разбора задают сцену в метрах и полагаются на то, что после
    /// круга через гео-координаты точка вернётся туда же: они сравнивают
    /// разобранную геометрию с исходной с допуском в сантиметры.
    #[test]
    fn unproject_returns_the_point_project_started_from() {
        // широкое окно на севере: долгота сжата вдвое, и перепутанные масштабы
        // осей уводили бы точку на километры
        let size = Vec2::new(20_000.0, 10_000.0);
        let bounds = GeoBounds::around(
            LatLon {
                lat: 60.0,
                lon: 30.0,
            },
            size,
            111_320.0,
        );
        for point in [Vec2::ZERO, size / 2.0, size, Vec2::new(137.0, 42.0)] {
            let geo = bounds.unproject(point);
            let back = bounds.project(geo.lat, geo.lon);
            assert!((back - point).length() < 0.01, "{point:?} {back:?}");
        }
    }
}
