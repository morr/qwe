//! Тестовая геометрия карты — на двух уровнях конвейера.
//!
//! **После разбора**: билдеры элементов `MapData` — площадь, дом, дорога,
//! вода, ограда, — из которых тест собирает карту руками. Готовые миры из них
//! (`tiny_city`, `crowded_yard`) — в `map::world_fixtures`: им нужен размер
//! карты игры, а фикстуре разбора — нет.
//!
//! **До разбора**: [`Overpass`] — ответ выгрузки, собранный из сцены в метрах
//! карты. Тесты разбора (`parse/tests.rs`) проверяют правила «такой тег с
//! такой геометрией даёт вот это», и формат ответа в них — адаптер, а не
//! предмет: раньше каждый писал свой `format!` с экранированными скобками и
//! своей четвёркой `lat±d`/`lon±d`. Теперь формат живёт здесь в одном
//! экземпляре, а тест говорит тегами и точками.
//!
//! Модуль не спрятан за `#[cfg(test)]` намеренно: интеграционные тесты
//! (`tests/navigation.rs`) собирают библиотеку без `cfg(test)` и иначе его не
//! видят. В рантайме им никто не пользуется.

use glam::Vec2;
use serde_json::{Value, json};

use crate::model::{
    AreaKind, BuildingUse, FenceKind, FenceLine, Highway, MapData, PolyArea, RailKind, RailLine,
    RoadClass, RoadLine, SidewalkSide, WallLine, WaterKind, WaterLine,
};
use crate::network::sections;
use crate::overpass::{GeoBounds, LatLon, METERS_PER_DEG_LAT};
use crate::parse::ParseKnobs;

pub fn rect(min: Vec2, max: Vec2) -> Vec<Vec2> {
    vec![min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)]
}

/// Квадрат со стороной `2 · half` вокруг точки — самая частая фигура фикстур
/// разбора: массив леса, пруд, дом.
pub fn square(center: Vec2, half: f32) -> Vec<Vec2> {
    rect(center - Vec2::splat(half), center + Vec2::splat(half))
}

/// Кольцо в виде way: OSM замыкает площадь повторением первой точки, и
/// разбор отличает площадь от линии именно по этому повтору.
pub fn closed(mut ring: Vec<Vec2>) -> Vec<Vec2> {
    if let Some(&first) = ring.first() {
        ring.push(first);
    }
    ring
}

/// Окно тестовой карты, м: фикстурным сценам хватает любого окна, и все они
/// умещаются в квадрате вокруг его центра ([`CENTER`]).
pub const WINDOW: Vec2 = Vec2::new(4000.0, 4000.0);

/// Центр окна тестовой карты: сцены собираются вокруг него, и в тех же метрах
/// пишутся проверки — фикстуре незачем говорить в градусах.
pub const CENTER: Vec2 = Vec2::new(WINDOW.x / 2.0, WINDOW.y / 2.0);

/// Окно фикстур в гео-координатах: [`WINDOW`] метров вокруг экватора и
/// нулевого меридиана, в проекции карты ([`METERS_PER_DEG_LAT`]). Каким
/// городом задаёт своё окно игра (`Extract::bounds`), фикстуре безразлично —
/// разбору нужно только окно ([`Overpass::new`]).
pub fn window() -> GeoBounds {
    GeoBounds::around(LatLon { lat: 0.0, lon: 0.0 }, WINDOW, METERS_PER_DEG_LAT)
}

/// Ответ Overpass, собранный из сцены в метрах карты.
///
/// Точки задаются в том же пространстве, в котором тест потом проверяет
/// результат, и переводятся в гео-координаты на выходе —
/// [`GeoBounds::unproject`]. Идентификаторы элементов раздаются по порядку:
/// разбору они безразличны, но в настоящей выгрузке они есть.
pub struct Overpass {
    bounds: GeoBounds,
    elements: Vec<Value>,
}

impl Overpass {
    /// Ответ в окне `bounds`: каким городом и какой картой оно задано, здесь
    /// не знают — фикстуре хватает тестового ([`window`]).
    pub fn new(bounds: GeoBounds) -> Self {
        Self {
            bounds,
            elements: vec![],
        }
    }

    /// Окно ответа — то, что элементный цикл берёт вторым аргументом
    /// (`read_elements(response, bounds)`).
    pub fn bounds(&self) -> &GeoBounds {
        &self.bounds
    }

    /// Линия: дорога, путь, водоток, ряд деревьев.
    pub fn way(mut self, tags: &[(&str, &str)], points: Vec<Vec2>) -> Self {
        let element = json!({
            "type": "way",
            "id": self.next_id(),
            "tags": Self::tags(tags),
            "geometry": self.geometry(&points),
        });
        self.elements.push(element);
        self
    }

    /// Площадь: тот же way, но замкнутый.
    pub fn area(self, tags: &[(&str, &str)], ring: Vec<Vec2>) -> Self {
        self.way(tags, closed(ring))
    }

    /// Нода: вход в здание, одиночное дерево. Координаты у неё лежат прямо в
    /// элементе, а не в `geometry`.
    pub fn node(mut self, tags: &[(&str, &str)], point: Vec2) -> Self {
        let geo = self.bounds.unproject(point);
        let element = json!({
            "type": "node",
            "id": self.next_id(),
            "tags": Self::tags(tags),
            "lat": geo.lat,
            "lon": geo.lon,
        });
        self.elements.push(element);
        self
    }

    /// Мультиполигон: члены с ролями `outer` / `inner`. Куски контура тут не
    /// замыкаются — в OSM внешнее кольцо часто разрезано на несколько way, и
    /// сборка колец из обрывков как раз проверяется.
    pub fn relation(mut self, tags: &[(&str, &str)], members: &[(&str, Vec<Vec2>)]) -> Self {
        let members: Vec<Value> = members
            .iter()
            .map(|(role, points)| {
                json!({
                    "type": "way",
                    "role": role,
                    "geometry": self.geometry(points),
                })
            })
            .collect();
        let element = json!({
            "type": "relation",
            "id": self.next_id(),
            "tags": Self::tags(tags),
            "members": members,
        });
        self.elements.push(element);
        self
    }

    pub fn json(&self) -> String {
        json!({ "elements": self.elements }).to_string()
    }

    /// Разобранная карта. Идёт через текст, а не мимо него: десериализация
    /// ответа — часть того, что проверяют тесты разбора.
    pub fn parse(&self) -> MapData {
        self.parse_with(ParseKnobs::default())
    }

    /// Разобранная карта при своих входах разбора — ширине полосы, навтайле.
    pub fn parse_with(&self, knobs: ParseKnobs) -> MapData {
        crate::parse::parse(&self.json(), &self.bounds, knobs).expect("fixture must parse")
    }

    fn next_id(&self) -> u64 {
        self.elements.len() as u64 + 1
    }

    fn tags(pairs: &[(&str, &str)]) -> Value {
        Value::Object(
            pairs
                .iter()
                .map(|(key, value)| ((*key).to_string(), Value::from(*value)))
                .collect(),
        )
    }

    fn geometry(&self, points: &[Vec2]) -> Value {
        Value::Array(
            points
                .iter()
                .map(|&point| {
                    let geo = self.bounds.unproject(point);
                    json!({ "lat": geo.lat, "lon": geo.lon })
                })
                .collect(),
        )
    }
}

/// Площадь заданного вида со всеми прочими полями по умолчанию — один
/// экземпляр записи `PolyArea` на все фикстуры. Новое поле модели правится
/// здесь, а не в рукописном литерале каждого теста; `kind`, `height` и
/// остальное каждый вызов уточняет struct-update'ом.
pub fn area(kind: AreaKind, outer: Vec<Vec2>) -> PolyArea {
    PolyArea {
        outer,
        holes: vec![],
        kind,
        building_use: BuildingUse::Other,
        height: None,
        storeys: None,
        entrances: vec![],
        colours: Default::default(),
        osm_id: None,
    }
}

pub fn building(outer: Vec<Vec2>, holes: Vec<Vec<Vec2>>) -> PolyArea {
    PolyArea {
        holes,
        ..area(AreaKind::Building, outer)
    }
}

pub fn water_area(outer: Vec<Vec2>, holes: Vec<Vec<Vec2>>) -> PolyArea {
    PolyArea {
        holes,
        ..area(AreaKind::Water, outer)
    }
}

pub fn wood(outer: Vec<Vec2>) -> PolyArea {
    area(AreaKind::Wood, outer)
}

pub fn rail(points: Vec<Vec2>, width: f32) -> RailLine {
    RailLine {
        points,
        width,
        kind: RailKind::Active,
        service: None,
        bridge: false,
        osm_id: None,
    }
}

/// Улица заданной ширины. Класс — по ширине: у́же 7 м — дворовый проезд без
/// тротуара и разметки (тесты зовут так проезды в 5–6 м), шире — жилая улица
/// (двухполосная из сечения — 7.6 м).
pub fn street(points: Vec<Vec2>, width: f32) -> RoadLine {
    RoadLine {
        points,
        width,
        class: RoadClass::Street,
        highway: if width < 7.0 {
            Highway::Service
        } else {
            Highway::Residential
        },
        bridge: false,
        passage: false,
        oneway: false,
        roundabout: false,
        lanes: None,
        lanes_backward: None,
        parking_aisle: false,
        turns: Default::default(),
        lane_markings: true,
        sidewalks: [SidewalkSide::Inferred; 2],
        verges: [0.0; 2],
        verge_profile: Default::default(),
        parking: Default::default(),
        pavement: None,
        osm_id: None,
    }
}

/// Полуширина `highway=residential` без `lanes` при входах разбора `knobs`, м:
/// две полосы по классу и две кромки (`roads::network::sections`) — при
/// ширине полосы по умолчанию 2 × 3.3 + 2 × 0.5, полуширина 3.8. Общая для
/// тестов разбора (`parse/tests.rs`) и тестов мощения (`parse/lots.rs`).
pub fn residential_half(knobs: ParseKnobs) -> f32 {
    sections::section_width(Highway::Residential, 2, knobs.shape.lane_width()).expect("a street")
        / 2.0
}

/// Проезд стоянки — служебная дорога 5 м с флагом `parking_aisle`: по нему
/// разметка стоянки в игре (`map/parking.rs`) разворачивает ряды мест.
pub fn parking_aisle(points: Vec<Vec2>) -> RoadLine {
    RoadLine {
        parking_aisle: true,
        ..street(points, 5.0)
    }
}

pub fn bridge(points: Vec<Vec2>, width: f32) -> RoadLine {
    RoadLine {
        bridge: true,
        ..street(points, width)
    }
}

pub fn passage(points: Vec<Vec2>, width: f32) -> RoadLine {
    RoadLine {
        passage: true,
        ..street(points, width)
    }
}

pub fn stream(points: Vec<Vec2>, width: f32) -> WaterLine {
    WaterLine {
        points,
        width,
        kind: WaterKind::Stream,
        tunnel: false,
        osm_id: None,
    }
}

pub fn culvert(points: Vec<Vec2>, width: f32) -> WaterLine {
    WaterLine {
        tunnel: true,
        ..stream(points, width)
    }
}

pub fn wall(points: Vec<Vec2>, width: f32) -> WallLine {
    WallLine {
        points,
        width,
        osm_id: None,
    }
}

pub fn fence(points: Vec<Vec2>) -> FenceLine {
    FenceLine {
        points,
        kind: FenceKind::Fence,
        gates: Vec::new(),
        osm_id: None,
    }
}

/// Тропинка — аллея шириной `footway` (3.5 м).
pub fn footway(points: Vec<Vec2>) -> RoadLine {
    RoadLine {
        class: RoadClass::Alley,
        highway: Highway::Path,
        ..street(points, 3.5)
    }
}

/// Разделённый проспект вдоль x: две встречные половины в три полосы
/// (`primary`, `oneway`, `lanes=3`) на осях y = 100 и y = 100 + apart,
/// от x = 100 до x = 500, `gap` метров между кромками. Возвращает
/// половины и расстояние между осями; в карту их собирает сам тест —
/// с сетью улиц (`roads/medians.rs`) или без неё, «собранной тестом
/// руками» (`roads/fixtures.rs`, [`MapData::network`]). `mid_x` — средняя
/// вершина каждой половины: поперечной улице нужна общая нода, чем
/// примыкать (`roads/drawn/tests.rs::crossed_avenue`); без неё звено прямое.
///
/// Общая для тестов слоёв дороги, разделительных и пар половин; до неё
/// половины собирались вручную в трёх местах, и ширина полотна — три
/// полосы и две кромки, `3 · 3.3 + 1` — совпадала только случайно.
pub fn divided_avenue(gap: f32, mid_x: Option<f32>) -> (Vec<RoadLine>, f32) {
    let width = 3.0 * 3.3 + 1.0;
    let apart = width + gap;
    let half = |y: f32| {
        let mut points = vec![Vec2::new(100.0, y), Vec2::new(500.0, y)];
        if let Some(x) = mid_x {
            points.insert(1, Vec2::new(x, y));
        }
        RoadLine {
            highway: Highway::Primary,
            oneway: true,
            lanes: Some(3),
            ..street(points, width)
        }
    };
    let mut westbound = half(100.0 + apart);
    westbound.points.reverse();
    (vec![half(100.0), westbound], apart)
}
