//! Данные выгрузки Overpass: выгрузка одного города (`Extract` — окно, запрос
//! и имя файла), окно в гео-координатах с локальной проекцией (`GeoBounds`) и
//! ответ сервера (формат `[out:json]` + `out geom` — геометрия инлайн в
//! way/relation). Что с выгрузкой делают файлы — читают, пишут, чистят —
//! знает `store` этого крейта; здесь — только ответ и окно.

use std::collections::{BTreeMap, HashMap};

use glam::{DVec2, Vec2};
use serde::{Deserialize, Serialize, Serializer};

/// Метров в градусе широты (и долготы на экваторе) — масштаб локальной
/// равнопромежуточной проекции карты, [`GeoBounds::around`]. Одна на проект:
/// окно выгрузки ([`Extract::bounds`]) строится по нему, а в имя файла выгрузки
/// он не входит — второе число означало бы другие окна под одним именем.
pub const METERS_PER_DEG_LAT: f64 = 111_320.0;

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
    /// долготе, высота по широте. Его спрашивает посадка деревьев — полоса
    /// потока загрузки игры (`map/trees/planting.rs`: за краем окна деревьев
    /// нет), а не карта игры.
    pub fn size(&self) -> Vec2 {
        Vec2::new(
            ((self.east - self.west) * self.lon_scale) as f32,
            ((self.north - self.south) * self.lat_scale) as f32,
        )
    }

    /// Метры точки в окне — сама проекция, без проверки. Проверка — в
    /// [`Self::project`] (ноды) и в `parse::project_points` (ways): дверь
    /// `project` в debug рвётся на месте и закрыть её тестом нельзя.
    pub fn metres(&self, lat: f64, lon: f64) -> Vec2 {
        Vec2::new(
            ((lon - self.west) * self.lon_scale) as f32,
            ((lat - self.south) * self.lat_scale) as f32,
        )
    }

    pub fn project(&self, lat: f64, lon: f64) -> Vec2 {
        let point = self.metres(lat, lon);
        // единственная дверь каждой координаты карты: JSON не несёт ни NaN, ни
        // бесконечность, так что не-конечный метр — широта/долгота за пределами
        // `f32` (|lon| ≥ 3e33) или окно с нулевым масштабом долготы. В debug —
        // ошибка на месте, в release метр едет дальше: у ноды — как есть, а way
        // с такой точкой — не way (`parse::project_points`)
        debug_assert!(
            point.is_finite(),
            "osm: lat {lat}, lon {lon} projects to {point:?} — not of this world"
        );
        point
    }

    /// Метров в градусе долготы — масштаб проекции по x. Нужен тому, кто
    /// строит окно в метрах прямо в гео-координатах ([`crate::crop::GeoRect`]
    /// резака окон), не проходя через `f32` метров карты.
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

/// Версия запроса в имени файла выгрузки: расширили набор тегов — старая
/// выгрузка новых зон не содержит, и без этого её никто бы перекачал.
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
pub const QUERY_VERSION: u32 = 15;

/// Выгрузка одного города — то, чем одна выгрузка отличается от другой:
/// окно карты вокруг гео-центра, запрос к Overpass и имя файла, под которым
/// игра её хранит. Город игры — ресурс движка, сюда он не входит: игра строит
/// выгрузку из своего города, а фикстуре хватает любого центра.
///
/// Запрос и разбор — одна связь: какие теги запрос спрашивает, такие разбор и
/// читает. Расширил запрос — добавь ветку разбора и подними
/// [`QUERY_VERSION`], в одном изменении.
#[derive(Clone, Debug, PartialEq)]
pub struct Extract {
    /// Слог города — префикс имени файла.
    pub slug: String,
    /// Гео-центр выгрузки.
    pub center: LatLon,
    /// Размер карты в метрах: ширина по долготе, высота по широте.
    pub size: Vec2,
}

impl Extract {
    /// Окно выгрузки — [`Self::size`] вокруг [`Self::center`] в проекции
    /// карты. Снапшот и имя файла его не хранят: окно определяется центром и
    /// размером, которые хранят.
    pub fn bounds(&self) -> GeoBounds {
        GeoBounds::around(self.center, self.size, METERS_PER_DEG_LAT)
    }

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
    pub fn query(&self) -> String {
        let GeoBounds {
            south,
            west,
            north,
            east,
            ..
        } = self.bounds();
        let bbox = format!("{south},{west},{north},{east}");
        let (lat, lon) = (self.center.lat, self.center.lon);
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

    /// Имя файла выгрузки: `{слог}_{широта}_{долгота}_{ширина}x{высота}_v{QUERY_VERSION}.json`.
    /// Параметры в имени — смена настроек инвалидирует кеш, а у каждого города
    /// свой файл, так что переключение туда-обратно не качает заново. Формат
    /// читает и `tools/osm_near` — меняется вместе с ним.
    pub fn file_name(&self) -> String {
        format!("{}.json", self.file_stem())
    }

    /// Имя файла выгрузки без расширения: снапшот
    /// (`crate::snapshot::file_name`) строит своё из него, чтобы параметры
    /// выгрузки — центр, размер, версию запроса — наследовать, а не повторять.
    pub fn file_stem(&self) -> String {
        format!(
            "{}_{}_{}_{}x{}_v{QUERY_VERSION}",
            self.slug, self.center.lat, self.center.lon, self.size.x, self.size.y
        )
    }
}

/// Ответ Overpass. `Serialize` — ради одного читателя: срез выгрузки
/// ([`crate::crop`]) выгружается файлом того же формата, который потом
/// читается как ответ.
#[derive(Deserialize, Serialize, Clone, Default)]
pub struct OverpassResponse {
    pub elements: Vec<Element>,
}

impl OverpassResponse {
    /// Ответ из текста выгрузки. Чтение лежит на ответе, а не в разборе
    /// ([`super::parse`]): разбору на вход нужен уже прочитанный ответ, и
    /// карта игры собирается из него той же дорогой, что из текста
    /// (`osm/assemble.rs` игры).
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
            METERS_PER_DEG_LAT,
        );
        for point in [Vec2::ZERO, size / 2.0, size, Vec2::new(137.0, 42.0)] {
            let geo = bounds.unproject(point);
            let back = bounds.project(geo.lat, geo.lon);
            assert!((back - point).length() < 0.01, "{point:?} {back:?}");
        }
    }

    /// Долгота за пределами `f32` проецируется в бесконечность: единственная
    /// дверь координат ловит это на месте, в debug.
    #[test]
    #[should_panic(expected = "not of this world")]
    fn a_longitude_beyond_f32_is_caught_at_the_projection() {
        let bounds = GeoBounds::around(
            LatLon {
                lat: 60.0,
                lon: 30.0,
            },
            Vec2::new(20_000.0, 10_000.0),
            METERS_PER_DEG_LAT,
        );
        let _ = bounds.project(0.0, 1.0e40);
    }

    fn tula() -> Extract {
        Extract {
            slug: "tula".to_string(),
            center: LatLon {
                lat: 54.18969,
                lon: 37.59148,
            },
            size: Vec2::new(7600.0, 5700.0),
        }
    }

    /// Имя файла — договорённость с теми, кто читает каталог мимо игры
    /// (`tools/osm_near` разбирает его регуляркой): слог, центр, размер и
    /// версия запроса, каждая на своём месте.
    #[test]
    fn extract_name_carries_center_size_and_query_version() {
        assert_eq!(
            tula().file_name(),
            "tula_54.18969_37.59148_7600x5700_v15.json"
        );
    }

    /// Другая выгрузка — другое имя: центр, размер или версия запроса.
    #[test]
    fn extracts_of_different_windows_are_named_differently() {
        let base = tula();
        let moved = Extract {
            center: LatLon {
                lat: 54.2,
                lon: 37.59148,
            },
            ..base.clone()
        };
        let resized = Extract {
            size: Vec2::new(8000.0, 5700.0),
            ..base.clone()
        };
        let (name, moved, resized) = (base.file_name(), moved.file_name(), resized.file_name());
        assert_ne!(name, moved);
        assert_ne!(name, resized);
        assert_ne!(moved, resized);
    }

    #[test]
    fn query_asks_the_extract_window_and_its_center() {
        let extract = tula();
        let GeoBounds {
            south,
            west,
            north,
            east,
            ..
        } = extract.bounds();
        let query = extract.query();
        assert!(query.contains(&format!("{south},{west},{north},{east}")));
        assert!(query.contains("is_in(54.18969,37.59148)->.here"));
    }

    /// Окно выгрузки — карта в её метрах: центр города проецируется в центр
    /// карты, углы окна — в углы карты.
    #[test]
    fn extract_window_is_the_map_around_its_center() {
        let extract = tula();
        let bounds = extract.bounds();
        let center = bounds.project(extract.center.lat, extract.center.lon);
        assert!((center - extract.size / 2.0).length() < 1.0, "{center:?}");
        let sw = bounds.project(bounds.south, bounds.west);
        let ne = bounds.project(bounds.north, bounds.east);
        assert!(sw.length() < 1.0, "{sw:?}");
        assert!((ne - extract.size).length() < 1.0, "{ne:?}");
    }
}
