//! Ответ Overpass, собранный из сцены в метрах карты, — половина фикстуры
//! **до разбора**. Тесты разбора (`parse/tests.rs`) проверяют правила «такой
//! тег с такой геометрией даёт вот это», и формат ответа в них — адаптер, а
//! не предмет: раньше каждый писал свой `format!` с экранированными скобками
//! и своей четвёркой `lat±d`/`lon±d`. Теперь формат живёт здесь в одном
//! экземпляре, а тест говорит тегами и точками.
//!
//! Этой половине нужны читатель выгрузки (окно сцены — [`window`]) и сам
//! разбор ([`Overpass::parse`]); конструкторы элементов карты — половина
//! после разбора, им нужна только модель ([`qwe_osm::fixture`](qwe_osm::fixture)).

use glam::Vec2;
use serde_json::{Value, json};

use crate::overpass::{GeoBounds, LatLon, METERS_PER_DEG_LAT};
use qwe_osm::fixture::{WINDOW, closed};
use qwe_osm::model::{MapData, ParseKnobs};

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
