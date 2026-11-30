//! **Контуры OSM** — геометрия карты такой, какой её прочёл элементный цикл
//! разбора, до единого доводочного прохода: снимок в точках, часть данных
//! разбора. Оверлей, который рисует снимок поверх обработанной карты, — игра
//! (`osm/contours_overlay.rs`).
//!
//! Зачем: на всякий кривой кусок карты первый вопрос разбора — «это данные
//! OSM или наш разбор?». Доводочные проходы (`parse::finish::finish_parse`)
//! двигают
//! геометрия: выпрямляют подходы к кольцам, отодвигают дома от тротуаров,
//! подтягивают кварталы и стоянки к дорогам, выпрямляют косые домики, сеют
//! карманы, а рендер достраивает поверх ещё больше. Снимок, сделанный до них,
//! отвечает на вопрос одним кадром: контур совпал с кривым местом — виноваты
//! данные, не совпал — наша обработка.
//!
//! Читают снимок через оверлей двое: строка `OSM contours` вкладки Debug игры
//! (`ui/debug`) и строка `Contours` панели витрины `roads` (`ROADS_CONTOURS=1`
//! для автоснимка) — главный потребитель, где «данные против разбора»
//! сравниваются на одном перекрёстке.

use bevy::math::Vec2;

use crate::map::osm::model::{AreaLayer, MapData, RoadClass};

/// Геометрия карты до доводочных проходов — снимок в конце элементного цикла
/// (`parse::elements::read_elements`). Только точки: теги, классы и ширины уже лежат в
/// самой `MapData`, а оверлею нужна форма.
///
/// Цена — копия точек: на Туле это строка `osm parse: … contour points` в логе
/// разбора (вершин порядка сотен тысяч, мегабайты памяти и миллисекунды на
/// копию).
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OsmContours {
    /// Оси улиц и проездов (`RoadClass::Street`), как их прочёл цикл: `oneway=-1`
    /// уже развёрнут, подземное уже выброшено — это решения чтения, не правки.
    pub streets: Vec<Vec<Vec2>>,
    /// Оси дорожек (`RoadClass::Alley`).
    pub paths: Vec<Vec<Vec2>>,
    /// Прочие линии: рельсы, водотоки, ограды, стены, аллеи, трубы.
    pub lines: Vec<Vec<Vec2>>,
    /// Кольца полигонов — наружные и дырки, открытые (без повтора первой
    /// точки): площадные слои, чьи дескрипторы участвуют в снимке
    /// ([`AreaLayer::ALL`]), и площади дорог.
    pub rings: Vec<Vec<Vec2>>,
}

impl OsmContours {
    /// Снимок сырой карты. Зовётся **до** `finish_parse`, иначе снимать
    /// незачем.
    pub fn of(map: &MapData) -> Self {
        let mut contours = Self::default();
        for road in &map.roads {
            let target = match road.class {
                RoadClass::Street => &mut contours.streets,
                RoadClass::Alley => &mut contours.paths,
            };
            target.push(road.points.clone());
        }
        contours.lines.extend(
            map.rails
                .iter()
                .map(|line| line.points.clone())
                .chain(map.water_lines.iter().map(|line| line.points.clone()))
                .chain(map.fences.iter().map(|line| line.points.clone()))
                .chain(map.walls.iter().map(|line| line.points.clone()))
                .chain(map.tree_rows.iter().map(|line| line.points.clone()))
                .chain(map.pipes.iter().map(|line| line.points.clone())),
        );
        // кольца площадных слоёв — по перечню видов: слой в снимке, только
        // если так сказано в его дескрипторе (карманы снимка не догоняют —
        // они сеются доводочным проходом позже снимка)
        for desc in AreaLayer::ALL {
            if !desc.contours {
                continue;
            }
            for area in (desc.field)(map) {
                contours.rings.push(area.outer.clone());
                contours.rings.extend(area.holes.iter().cloned());
            }
        }
        contours
            .rings
            .extend(map.road_areas.iter().map(|area| area.outline.clone()));
        contours
    }

    /// Сколько вершин в снимке — для строки лога и оценки памяти.
    pub fn points(&self) -> usize {
        [&self.streets, &self.paths, &self.lines, &self.rings]
            .into_iter()
            .flatten()
            .map(Vec::len)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::osm::fixture::{building, street};

    #[test]
    fn a_street_and_a_house_are_snapshotted() {
        let map = MapData {
            roads: vec![street(vec![Vec2::ZERO, Vec2::new(100.0, 0.0)], 8.0)],
            buildings: vec![building(
                vec![
                    Vec2::new(10.0, 10.0),
                    Vec2::new(20.0, 10.0),
                    Vec2::new(20.0, 20.0),
                ],
                Vec::new(),
            )],
            ..Default::default()
        };
        let contours = OsmContours::of(&map);
        assert_eq!(contours.streets.len(), 1);
        assert_eq!(contours.rings.len(), 1);
        assert_eq!(contours.points(), 5);
    }

    /// Карман в поле есть, а кольца в снимке нет — и это решение дескриптора,
    /// не дрейф: снимок берётся в конце элементного цикла, а карманы сеются
    /// после разбора (`osm/ground_pockets.rs`), когда снимка уже нет.
    #[test]
    fn pockets_do_not_reach_the_contour_snapshot() {
        let map = MapData {
            pockets: vec![crate::map::osm::fixture::area(
                crate::map::osm::model::AreaKind::Grass,
                crate::map::osm::fixture::square(Vec2::ZERO, 10.0),
            )],
            ..Default::default()
        };
        let contours = OsmContours::of(&map);
        assert!(contours.rings.is_empty(), "{:?}", contours.rings);
    }
}
