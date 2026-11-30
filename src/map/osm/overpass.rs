//! Overpass API: границы выгрузки, проекция, QL-запрос и DTO ответа
//! (формат `[out:json]` + `out geom` — геометрия инлайн в way/relation).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use bevy::log::{info, warn};
use bevy::math::{DVec2, Vec2};
use serde::{Deserialize, Serialize, Serializer};

use crate::city::City;
use crate::settings::{MAP_SIZE, METERS_PER_DEG_LAT};

/// Гео-границы карты и локальная равнопромежуточная проекция:
/// метры от юго-западного угла bbox, y — на север.
pub struct GeoBounds {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
    /// Метров в градусе долготы на широте центра.
    lon_scale: f64,
}

impl GeoBounds {
    pub fn for_city(city: City) -> Self {
        let center = city.geo_center();
        let lon_scale = METERS_PER_DEG_LAT * center.x.to_radians().cos();
        let half = DVec2::new(
            MAP_SIZE.x as f64 / 2.0 / lon_scale,
            MAP_SIZE.y as f64 / 2.0 / METERS_PER_DEG_LAT,
        );
        Self {
            south: center.x - half.y,
            west: center.y - half.x,
            north: center.x + half.y,
            east: center.y + half.x,
            lon_scale,
        }
    }

    pub fn project(&self, lat: f64, lon: f64) -> Vec2 {
        Vec2::new(
            ((lon - self.west) * self.lon_scale) as f32,
            ((lat - self.south) * METERS_PER_DEG_LAT) as f32,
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
            lat: self.south + point.y as f64 / METERS_PER_DEG_LAT,
            lon: self.west + point.x as f64 / self.lon_scale,
        }
    }
}

/// Версия запроса в имени кеша: расширили набор тегов — старая выгрузка
/// новых зон не содержит, и без этого её никто бы не перекачал.
/// v3 — ноды `entrance`. v4 — ways `railway`. v5 — ways `natural=tree_row`.
/// v6 — ноды `natural=tree`. v7 — линейные `waterway`. v8 — кварталы
/// `landuse=residential|industrial|garages`. v9 — стоянки `amenity=parking`,
/// v10 — спортивные и детские площадки `leisure=*`, v11 — промзона: цилиндры
/// `man_made=storage_tank|silo|chimney|water_tower|gasometer` и надземные
/// трубопроводы `man_made=pipeline`. v13 — `driving_side` границы страны.
/// v14 — ограды участков `barrier=fence|wall|retaining_wall|hedge`. v15 —
/// дорожные узлы `highway=crossing|traffic_signals|stop|give_way|
/// mini_roundabout|turning_circle|turning_loop`, островки
/// `traffic_calming=island` (node и way) и покрытия `area:highway`.
///
/// v12 не использована: номер был занят этой же веткой оград, пока она ждала
/// очереди, а в master первым уехал `driving_side`. Номер обязан **расти**, а
/// не занимать оставленную дыру: выгрузка v13 уже лежит на дисках без
/// `barrier`, и ограды на ней молча вышли бы пустыми.
const QUERY_VERSION: u32 = 15;

/// QL-запрос: здания, дороги, ж/д пути, вода площадная и линейная, парки/зелень,
/// луга, песок, кварталы (`landuse=residential|industrial|garages`), стоянки
/// (`amenity=parking`), спортивные и детские площадки (`leisure=*`),
/// промышленные цилиндры и надземные трубопроводы
/// (`man_made=storage_tank|silo|chimney|water_tower|gasometer|pipeline`),
/// ограды участков (`barrier=*`), аллеи, одиночные деревья, стены Кремля,
/// входы в здания, дорожные узлы (переходы, светофоры, знаки приоритета,
/// разворотные площадки), островки и покрытия `area:highway` — и отдельным
/// `out tags` границы с `driving_side`, внутри которых лежит центр карты.
///
/// Границы идут вторым выводом, а не в общий `out geom`: геометрия границы
/// страны весит мегабайты, а нужен от неё один тег. `is_in` работает по
/// областям, которые строит не всякое зеркало; без них вывод пуст, и разбор
/// берёт правостороннее движение.
pub fn overpass_query(city: City) -> String {
    let GeoBounds {
        south,
        west,
        north,
        east,
        ..
    } = GeoBounds::for_city(city);
    let bbox = format!("{south},{west},{north},{east}");
    let center = city.geo_center();
    let (lat, lon) = (center.x, center.y);
    format!(
        r#"[out:json][timeout:120];
(
  way["building"]({bbox});
  relation["building"]({bbox});
  way["highway"]({bbox});
  way["railway"]({bbox});
  way["natural"="water"]({bbox});
  relation["natural"="water"]({bbox});
  way["waterway"="riverbank"]({bbox});
  way["waterway"~"^(river|stream|brook|canal|ditch|drain|weir)$"]({bbox});
  way["leisure"~"^(park|garden)$"]({bbox});
  relation["leisure"~"^(park|garden)$"]({bbox});
  way["landuse"~"^(recreation_ground|forest)$"]({bbox});
  relation["landuse"~"^(recreation_ground|forest)$"]({bbox});
  way["natural"="wood"]({bbox});
  way["natural"="tree_row"]({bbox});
  node["natural"="tree"]({bbox});
  way["landuse"~"^(grass|meadow)$"]({bbox});
  relation["landuse"~"^(grass|meadow)$"]({bbox});
  way["natural"~"^(grassland|meadow)$"]({bbox});
  way["natural"~"^(sand|beach)$"]({bbox});
  relation["natural"~"^(sand|beach)$"]({bbox});
  way["landuse"~"^(residential|industrial|garages)$"]({bbox});
  relation["landuse"~"^(residential|industrial|garages)$"]({bbox});
  way["amenity"="parking"]({bbox});
  relation["amenity"="parking"]({bbox});
  way["leisure"~"^(pitch|track|playground|sports_centre|stadium)$"]({bbox});
  relation["leisure"~"^(pitch|track|playground|sports_centre|stadium)$"]({bbox});
  way["barrier"="city_wall"]({bbox});
  way["barrier"~"^(fence|wall|retaining_wall|hedge)$"]({bbox});
  way["man_made"~"^(storage_tank|silo|chimney|water_tower|gasometer|pipeline)$"]({bbox});
  node["man_made"~"^(storage_tank|silo|chimney|water_tower|gasometer)$"]({bbox});
  node["entrance"]({bbox});
  node["highway"~"^(crossing|traffic_signals|stop|give_way|mini_roundabout|turning_circle|turning_loop)$"]({bbox});
  node["traffic_calming"="island"]({bbox});
  way["traffic_calming"="island"]({bbox});
  way["area:highway"]({bbox});
);
out geom;
is_in({lat},{lon})->.here;
rel(pivot.here)["driving_side"];
out tags;
"#
    )
}

/// Файл кеша выгрузки: параметры в имени — смена настроек инвалидирует кеш,
/// а у каждого города свой файл, так что переключение туда-обратно не качает
/// заново.
pub fn cache_path(city: City) -> PathBuf {
    let center = city.geo_center();
    PathBuf::from(format!(
        "assets/osm/{}_{}_{}_{}x{}_v{QUERY_VERSION}.json",
        city.slug(),
        center.x,
        center.y,
        MAP_SIZE.x,
        MAP_SIZE.y
    ))
}

/// Один файл на город. Файл под тем же слагом, но с другими параметрами в
/// имени, — выгрузка под прежний гео-центр, размер карты или версию запроса;
/// прочитать её уже некому, а весит она десятки мегабайт. То же правило —
/// для бинарных снапшотов (`snapshot.rs`): актуальный — текущих входов
/// разбора, остальные под слагом города уже никому не нужны.
///
/// Чистим сразу по всем городам, а не только по загружаемому: иначе мусор
/// под неактивным городом ждёт визита в этот город, то есть возможно, что
/// никогда. Актуальный файл каждого города при этом сохраняется — тур по
/// шести городам не должен превращаться в шесть выгрузок на круг.
///
/// Трогаем только имена с известным слагом: что ещё лежит в `assets/osm/` —
/// не наше дело.
pub fn prune_stale_caches(knobs: crate::map::osm::parse::ParseKnobs) {
    let mut keep: Vec<PathBuf> = City::ALL.iter().map(|city| cache_path(*city)).collect();
    keep.extend(
        City::ALL
            .iter()
            .map(|city| super::snapshot::snapshot_path(*city, knobs)),
    );
    let Some(dir) = keep.first().and_then(|path| path.parent()) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if keep.contains(&path) {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let ours = City::ALL
            .iter()
            .any(|city| name.starts_with(&format!("{}_", city.slug())));
        if !ours || !(name.ends_with(".json") || name.ends_with(".bin")) {
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => info!("osm: dropped stale cache {name}"),
            Err(error) => warn!("osm: cannot drop stale cache {name}: {error}"),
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

    #[test]
    fn center_projects_to_map_center() {
        for city in City::ALL {
            let bounds = GeoBounds::for_city(city);
            let geo = city.geo_center();
            let center = bounds.project(geo.x, geo.y);
            assert!(
                (center - MAP_SIZE / 2.0).length() < 1.0,
                "{city:?} {center:?}"
            );
        }
    }

    /// Фикстуры разбора задают сцену в метрах и полагаются на то, что после
    /// круга через гео-координаты точка вернётся туда же: они сравнивают
    /// разобранную геометрию с исходной с допуском в сантиметры.
    #[test]
    fn unproject_returns_the_point_project_started_from() {
        for city in City::ALL {
            let bounds = GeoBounds::for_city(city);
            for point in [Vec2::ZERO, MAP_SIZE / 2.0, MAP_SIZE, Vec2::new(137.0, 42.0)] {
                let geo = bounds.unproject(point);
                let back = bounds.project(geo.lat, geo.lon);
                assert!(
                    (back - point).length() < 0.01,
                    "{city:?} {point:?} {back:?}"
                );
            }
        }
    }

    #[test]
    fn corners_project_to_map_corners() {
        for city in City::ALL {
            let bounds = GeoBounds::for_city(city);
            let sw = bounds.project(bounds.south, bounds.west);
            let ne = bounds.project(bounds.north, bounds.east);
            assert!(sw.length() < 1.0, "{city:?} {sw:?}");
            assert!((ne - MAP_SIZE).length() < 1.0, "{city:?} {ne:?}");
        }
    }
}
