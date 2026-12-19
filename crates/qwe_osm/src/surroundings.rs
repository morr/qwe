//! Какая вокруг застройка: средневзвешенная по пятну высота домов в радиусе
//! квартала, в этажах, — мера окрестности точки.
//!
//! Мера родилась из вопроса «сколько во дворе машин»: на снимке города
//! квартал частных домов запаркован **редко** — у каждого дома свой двор и
//! свой гараж, а вдоль улицы стоят единицы; микрорайон девятиэтажек, наоборот,
//! заставлен сплошь, потому что ставить машину больше негде. Но во сколько раз
//! плотнее или реже от этого стоят машины — решает слой машин игры
//! (`map/cars/surroundings.rs` у неё): машина — игровой объект, а не свойство
//! карты, и здесь считается только сама этажность. Её читают двое: разбор —
//! тротуар улицы без тега решает та же мера окрестности, чтобы машина у
//! бордюра и полоса вдоль него видели один и тот же частный сектор, — и слой
//! машин.
//!
//! Мера окрестности здесь одна — **средневзвешенная по пятну высота** застройки
//! в радиусе [`REACH`] от точки, в этажах. Взвешивание по пятну, а не по числу
//! домов, — потому что иначе два десятка гаражей рядом с девятиэтажкой
//! пересилили бы её числом, хотя машины стоят у неё, а не у них; и наоборот,
//! в частном секторе сотня мелких домов даёт ту же высоту, что и десяток, —
//! окрестность не становится выше от того, что она гуще. Медиана читалась бы
//! здесь хуже: граница между частным сектором и микрорайоном обязана быть
//! мягкой, а средневзвешенная даёт
//! плавный переход — одна секция на краю частного сектора уже немного
//! поднимает его этажность, целый ряд секций поднимает до конца.
//!
//! Считается **по всем** контурам `MapData::buildings`, включая храмы и
//! кремль: мера — «какой высоты то, что здесь стоит», ровно то, что читает
//! глаз на снимке, и башня кремля действительно делает место вокруг себя не
//! частным сектором. Отдельных исключений нет нарочно — каждое из них пришлось
//! бы обосновывать, а вклад их по Туле в доли метра.
//!
//! Пустая окрестность (стоянка у шоссе, промзона на краю карты) даёт `None` —
//! что это значит для своего дела, решает читатель. По той же причине пустой
//! индекс нейтрален, и витрина `examples/demos/car_gallery`, у которой домов
//! нет вовсе, строит ряды ровно как раньше.

use glam::Vec2;

use crate::PolyArea;
use crate::buildings::height_or_default;
use crate::grid::Grid;
use crate::model::{STOREY_HEIGHT, ring_vertex_mean, signed_ring_area};

/// Радиус, в котором читается застройка, м: примерно квартал. Меньше — и ряд
/// вдоль улицы менялся бы от дома к дому; больше — и частный сектор рядом с
/// микрорайоном перестал бы от него отличаться.
const REACH: f32 = 120.0;
/// Клетка индекса, м. Равна радиусу, и дом кладётся во **все** клетки, до
/// которых достаёт его радиус, — тогда запрос читает ровно одну клетку, как
/// веер вагонов (`qwe::map::wagons::Fan`).
const CELL: f32 = REACH;

/// Дом в индексе: центр пятна, само пятно как вес и высота отрисовки.
struct Building {
    at: Vec2,
    weight: f32,
    height: f32,
}

/// Застройка вокруг точки, разложенная по клеткам: по точке отдаёт этажность
/// рядом с ней.
///
/// Строится заново на каждую пересборку слоя машин игры (и один раз на
/// разбор), а не кешируется на загрузку мира, — по Туле это единицы
/// миллисекунд на 7.6 тысячи домов.
pub struct Surroundings {
    buildings: Vec<Building>,
    /// Номера домов из [`Self::buildings`] по ячейкам, до которых достаёт их
    /// радиус.
    by_cell: Grid<u32>,
}

impl Surroundings {
    pub fn new(buildings: &[PolyArea]) -> Self {
        let mut indexed = Vec::with_capacity(buildings.len());
        let mut by_cell = Grid::new(CELL);
        for building in buildings {
            let Some(at) = ring_vertex_mean(&building.outer) else {
                continue;
            };
            let weight = signed_ring_area(&building.outer).abs();
            // дом вне мира — битая геометрия (не-конечная вершина пятна): в индекс
            // не попадает, иначе рамка NaN роняла сетку в отладочной сборке
            if !(weight > 0.0 && weight.is_finite()) || !at.is_finite() {
                continue;
            }
            let index = indexed.len() as u32;
            indexed.push(Building {
                at,
                weight,
                height: height_or_default(building),
            });
            by_cell.insert(at - REACH, at + REACH, index);
        }
        Self {
            buildings: indexed,
            by_cell,
        }
    }

    /// Этажность застройки вокруг `point` — средневзвешенная по пятну высота
    /// домов ближе [`REACH`], делённая на высоту этажа. `None`, если рядом не
    /// стоит ничего.
    ///
    /// Её читают двое: разбор — тротуар у жилой улицы без тега решает та же
    /// мера окрестности (`parse::infer_sidewalks`), чтобы машина у бордюра и
    /// полоса вдоль него видели один и тот же частный сектор, — и слой машин
    /// игры, который по ней решает свою плотность.
    pub fn storeys_at(&self, point: Vec2) -> Option<f32> {
        let mut weight = 0.0;
        let mut volume = 0.0;
        for &index in self.by_cell.at(point) {
            let building = &self.buildings[index as usize];
            if building.at.distance_squared(point) > REACH * REACH {
                continue;
            }
            weight += building.weight;
            volume += building.weight * building.height;
        }
        (weight > 0.0).then(|| volume / weight / STOREY_HEIGHT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{building, square};

    /// Дом со **своей** высотой: этажность окрестности меряется тем же
    /// `height_or_default`, так что тег снимает с теста зависимость от вывода.
    fn house(at: Vec2, side: f32, height: f32) -> PolyArea {
        PolyArea {
            height: Some(height),
            ..building(square(at, side / 2.0), Vec::new())
        }
    }

    #[test]
    fn an_empty_neighbourhood_reads_nothing() {
        assert_eq!(Surroundings::new(&[]).storeys_at(Vec2::ZERO), None);
    }

    #[test]
    fn a_lone_slab_outweighs_the_garages_around_it() {
        // два десятка гаражей числом больше секции, но пятном меньше:
        // взвешивание по пятну заведено ровно ради этого случая
        let mut scene: Vec<PolyArea> = (0..20)
            .map(|i| house(Vec2::new(i as f32 * 8.0, 40.0), 6.0, 3.0))
            .collect();
        scene.push(house(Vec2::new(80.0, 0.0), 30.0, 27.0));
        let storeys = Surroundings::new(&scene)
            .storeys_at(Vec2::new(80.0, 20.0))
            .expect("дома рядом есть");
        assert!(storeys > 5.0, "{storeys} этажей — выше панельной секции");
    }

    /// Чтение плавное, не скачок: точка между частным сектором и секцией
    /// читает середину — граница окрестностей обязана быть мягкой.
    #[test]
    fn the_reading_ramps_between_a_sector_and_a_slab() {
        let mid: Vec<PolyArea> = (0..4)
            .map(|i| house(Vec2::new(i as f32 * 30.0, 0.0), 20.0, 10.5))
            .collect();
        let storeys = Surroundings::new(&mid)
            .storeys_at(Vec2::new(45.0, 0.0))
            .expect("дома рядом есть");
        assert!(storeys > 2.0 && storeys < 5.0, "{storeys} — середина шкалы");
    }

    /// Дом за радиусом чтения не считается: башня в двух с половиной радиусах
    /// не поднимает окрестность одноэтажного дома.
    #[test]
    fn a_house_far_outside_the_reach_is_not_counted() {
        let scene = vec![
            house(Vec2::ZERO, 10.0, 3.0),
            house(Vec2::new(REACH * 2.5, 0.0), 40.0, 30.0),
        ];
        let storeys = Surroundings::new(&scene)
            .storeys_at(Vec2::ZERO)
            .expect("дом рядом есть");
        assert!((storeys - 1.0).abs() < 1e-3, "{storeys} этажей");
    }

    /// Дом с не-конечной вершиной пятна — вне мира: в индекс не попадает и
    /// сетку не роняет.
    #[test]
    fn a_house_with_a_non_finite_vertex_is_no_neighbourhood() {
        let off_world = PolyArea {
            height: Some(9.0),
            ..building(
                vec![
                    Vec2::new(f32::INFINITY, 0.0),
                    Vec2::new(20.0, 0.0),
                    Vec2::new(0.0, 20.0),
                ],
                Vec::new(),
            )
        };
        let scene = vec![off_world, house(Vec2::new(40.0, 0.0), 10.0, 3.0)];
        let storeys = Surroundings::new(&scene)
            .storeys_at(Vec2::new(40.0, 0.0))
            .expect("целый дом рядом есть");
        assert!(
            (storeys - 1.0).abs() < 1e-3,
            "{storeys} этажей — только целый дом"
        );
    }
}
