//! Геометрические примитивы модели: точки в кольцах, расстояния до контуров,
//! длины ломаных и площади колец — плюс предикаты «гипермаркет» и «крепостная
//! башня», которые читают пятна через эти примитивы.

use glam::Vec2;

use super::{AreaKind, BuildingUse, PolyArea};

/// Точка внутри кольца (even-odd raycast). Кольцо открытое.
pub fn point_in_polygon(point: Vec2, ring: &[Vec2]) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = ring.len() - 1;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[j]);
        if (a.y > point.y) != (b.y > point.y)
            && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Внутри внешнего кольца и вне всех дырок.
pub fn point_in_area(point: Vec2, area: &PolyArea) -> bool {
    point_in_polygon(point, &area.outer)
        && !area.holes.iter().any(|hole| point_in_polygon(point, hole))
}

/// Расстояние от точки до ближайшего ребра полигона — внешнего кольца или
/// кольца дырки (кольца замкнуты неявно), изнутри тоже.
pub fn distance_to_outline(point: Vec2, area: &PolyArea) -> f32 {
    std::iter::once(&area.outer)
        .chain(&area.holes)
        .filter(|ring| ring.len() >= 2)
        .flat_map(|ring| {
            (0..ring.len()).map(move |index| (ring[index], ring[(index + 1) % ring.len()]))
        })
        .map(|(from, to)| distance_to_segment(point, from, to))
        .fold(f32::INFINITY, f32::min)
}

/// Расстояние от точки до площади: ноль внутри, иначе до ближайшего ребра.
/// «Стоянка в стольких-то метрах» — это оно (`crates/qwe_osm_loader/src/parse/lots.rs`,
/// `roads/pockets.rs` игры).
pub fn distance_to_area(point: Vec2, area: &PolyArea) -> f32 {
    if point_in_area(point, area) {
        return 0.0;
    }
    distance_to_outline(point, area)
}

/// Ближайшая точка отрезка. Проекция, зажатая концами: за пределами отрезка
/// ближайшая точка — его конец, а не точка на прямой.
pub fn closest_on_segment(point: Vec2, from: Vec2, to: Vec2) -> Vec2 {
    let segment = to - from;
    let length_squared = segment.length_squared();
    if length_squared == 0.0 {
        return from;
    }
    let t = ((point - from).dot(segment) / length_squared).clamp(0.0, 1.0);
    from + segment * t
}

/// Расстояние от точки до отрезка.
pub fn distance_to_segment(point: Vec2, from: Vec2, to: Vec2) -> f32 {
    point.distance(closest_on_segment(point, from, to))
}

/// Длина ломаной — сумма её звеньев.
pub fn polyline_length(points: &[Vec2]) -> f32 {
    points
        .windows(2)
        .map(|segment| segment[0].distance(segment[1]))
        .sum()
}

/// Точка на ломаной в `distance` метрах от начала. За концом — последняя точка:
/// ставить что-либо дальше ломаной некуда, и обрыв на её конце — единственный
/// разумный ответ (так расставляются деревья ряда и так ищется середина арки).
///
/// Звенья нулевой длины пропускаются: делить на них нечего, а в OSM-геометрии
/// после округления координат они встречаются.
pub fn point_at_arc_length(points: &[Vec2], distance: f32) -> Vec2 {
    let mut walked = 0.0;
    for segment in points.windows(2) {
        let (from, to) = (segment[0], segment[1]);
        let length = from.distance(to);
        if length <= 0.0 {
            continue;
        }
        if walked + length >= distance {
            return from.lerp(to, (distance - walked) / length);
        }
        walked += length;
    }
    *points
        .last()
        .expect("вызывается только для points.len() >= 2")
}

/// Среднее вершин кольца — «где стоит» объект, в отличие от центроида его
/// площади (`ring_area_centroid` разбора — `qwe_osm_loader::parse`). Контур OSM обходится
/// по кругу, так что среднее вершин стоит там, где стоит дом, и на вытянутом
/// или невыпуклом контуре это **не** то же самое, что центр масс: у силосного
/// корпуса, размеченного прямоугольником, среднее вершин ближе к тому, что
/// глаз считает серединой, а два имени для двух разных формул нужны именно
/// потому, что расходятся они на метры.
///
/// `None` — пустое кольцо.
pub fn ring_vertex_mean(ring: &[Vec2]) -> Option<Vec2> {
    (!ring.is_empty()).then(|| ring.iter().sum::<Vec2>() / ring.len() as f32)
}

/// Знаковая площадь кольца по формуле шнурования: положительная — обход
/// против часовой стрелки. Знак нужен тени (свипы силуэта обязаны быть
/// одинаково закручены) и генератору входов (от обхода зависит, куда смотрит
/// внешняя нормаль грани), поэтому базовая формула — знаковая, а абсолютная
/// [`ring_area`] получается из неё.
///
/// Считается **от первой вершины**, а не от начала координат: в метрах карты
/// `x · y` доходит до 2·10⁷, где шаг `f32` — целых 2, и площадь кольца в
/// пару метров выходила с ошибкой в метр (крошка асфальта в 0.07 м² читалась
/// как 1.0 и проходила порог `MIN_PIECE_AREA`). От своей вершины произведения
/// малы, и точность зависит от размера кольца, а не от того, где оно лежит.
pub fn signed_ring_area(ring: &[Vec2]) -> f32 {
    let Some(&origin) = ring.first() else {
        return 0.0;
    };
    let mut doubled = 0.0;
    let mut previous = ring[ring.len() - 1] - origin;
    for &point in ring {
        let point = point - origin;
        doubled += previous.perp_dot(point);
        previous = point;
    }
    doubled / 2.0
}

/// Площадь кольца, абсолютная.
pub fn ring_area(ring: &[Vec2]) -> f32 {
    signed_ring_area(ring).abs()
}

/// Компактность пятна (`площадь / периметр²`), с которой крепостное
/// сооружение — башня, а не прясло стены. У квадрата 1/16 ≈ 0.063, у
/// восьмигранника 0.075, у прямоугольника 5 : 1 — 0.035, у ленты стены
/// 3 × 40 м — 0.017.
const FORTRESS_TOWER_COMPACTNESS_MIN: f32 = 0.03;

/// Башня ли это крепостное сооружение, а не прясло стены. Про теги не
/// спрашивает: у Тульского кремля башня — `man_made=tower`, стена —
/// `building=wall`, а в других городах на обоих один `historic=citywalls`, и
/// различает их только форма.
pub fn is_fortress_tower(area: &PolyArea) -> bool {
    if area.kind != AreaKind::Kremlin || !area.holes.is_empty() || area.outer.len() < 3 {
        return false;
    }
    let perimeter = crate::geometry::ring_perimeter(&area.outer);
    perimeter > 0.0
        && ring_area(&area.outer) / (perimeter * perimeter) >= FORTRESS_TOWER_COMPACTNESS_MIN
}

/// Пятно, с которого торговое здание — гипермаркет или ТЦ, а не магазин у
/// дома, м².
///
/// **Это выбранная линия, а не найденный в данных провал**, и знать это надо
/// раньше, чем двигать число. По тульскому кэшу v14 у класса
/// [`BuildingUse::Retail`] 90 контуров, 24 из них от 1200 м² и выше, 66 ниже,
/// а распределение вокруг порога сплошное: сверху 1265 м² («Торговые ряды»),
/// снизу 1198 м² безымянного `building=retail`, и в 1187 м² — ТЦ «Триумф» с
/// `shop=mall`.
/// Порог говорит, что крупноформат начинается с гипермаркета в 1300–1400 м²
/// («ДА!» 1363, «Верный» 1628), а корпус ТЦ в тысячу с небольшим сверху ещё
/// читается встройкой; цена — два дома почти одного пятна по разные стороны
/// линии, и её платит любое одно число. Замер целиком — в
/// `.agents/skills/osm-map/references/osm-coverage.md`.
///
/// Пятно — только первая из трёх проверок: из этих 24 коробками остаются **15**,
/// остальным отказывает этажность ([`BIG_BOX_MAX_LEVELS`]) или, когда её тега
/// нет, потолок высоты ([`BIG_BOX_MAX_HEIGHT`]).
pub const BIG_BOX_AREA_MIN: f32 = 1200.0;

/// Этажей, больше которых торговое здание коробкой уже не бывает.
///
/// Три торговых уровня — столько коробке и отмерено: `building_height` меряет
/// её ими же (`crates/qwe_osm_loader/src/parse/tags.rs::BIG_BOX_LEVEL_HEIGHT` 4.5 м плюс
/// `BIG_BOX_SHELL_EXTRA` 3.5 м техэтажа с парапетом), и читают эту константу
/// оба — и разбор, выбирая, чем мерить дом, и [`is_big_box`], решая, чем его
/// рисовать. Так «коробка по высоте» и «коробка по отрисовке» остаются одним
/// утверждением.
///
/// **Этажность — единственное, чем ТЦ отделяется от коробки**, и потому она
/// лежит в модели ([`PolyArea::storeys`]). Высотой их не разделить: четырёх- и
/// пятиэтажный ТЦ меряется жилым этажом и выходит в 12–15 м, а двухуровневая
/// коробка стоит в 12.5 м ровно между ними. По тульскому кэшу v14 из 24
/// контуров крупнее [`BIG_BOX_AREA_MIN`] порог убирает девять — ТРЦ «Гостиный
/// двор» (6), «Парадиз» (5), «Троицкий» (5), «Заречье» (5), «УтюгЪ» (4),
/// «Империя» (4), «Талисман» (4), безымянный `building=retail` в 1408 м² (4) и
/// «Пятёрочку» (9), магазин на первом этаже панельной девятиэтажки,
/// размеченный на весь дом. Остаются коробками **15**: они и получают глухую
/// кассету с фризом, ярус в 5.5 м, решётку зенитных фонарей и входные группы
/// через 55 м, а ТЦ — витрину и обычный шаг входов.
pub const BIG_BOX_MAX_LEVELS: f32 = 3.0;

/// Высота, выше которой торговое здание коробкой уже не бывает, м.
///
/// Это [`BIG_BOX_MAX_LEVELS`], записанный в метрах: три торговых уровня по
/// 4.5 м плюс 3.5 м оболочки. Спрашивается он у дома, которому **этажей никто
/// не разметил**, — там `height` единственное, что вообще сказано, и без
/// потолка «Дом Лента» и размеченная одним тегом `height=27` девятиэтажка
/// с магазином были бы неразличимы. Где этажей три и меньше, а высота их
/// собственная, потолок молчит по построению (`levels <= 3` — это и есть
/// `shell <= 17`); спорят они только на разметке, которая сама себе
/// противоречит — `levels=2` при `height=25`, — и там побеждает отказ.
///
/// Отдельной константой, а не выражением от [`BIG_BOX_MAX_LEVELS`], потому что
/// метраж торгового уровня и надбавка оболочки живут в разборе
/// (`crates/qwe_osm_loader/src/parse/tags.rs`), а тут нужна одна высота,
/// которую читают и предикат, и `building_height`, — и читают они её на одно
/// и то же.
pub const BIG_BOX_MAX_HEIGHT: f32 = 17.0;

/// Гипермаркет или торговый центр — то, ради чего у [`BuildingUse::Retail`]
/// вообще заведён размер. Вся разница в отрисовке висит на этом предикате:
/// высота оболочки, материал и оборудование кровли, облицовка стены и полоса
/// вывески. Магазин у дома не получает ничего из этого — он и на фотографии
/// выглядит встройкой, а не коробкой в поле.
///
/// Крупноформатность в OSM не размечают — её видно только по пятну, и про
/// теги здесь не спрашивают по той же причине, что и в [`is_fortress_tower`].
/// Зато спрашивают про **этажность** ([`BIG_BOX_MAX_LEVELS`]) и про **высоту**
/// ([`BIG_BOX_MAX_HEIGHT`]): пятно говорит, что дом большой, а этажи — что он
/// коробка, а не жилой корпус или многоэтажный ТЦ с торговлей внутри. Отказать
/// может любой из троих.
///
/// **Спрашивают их о разном, и подменять одно другим нельзя.** Этажность
/// отвечает точно: ТЦ «Империя» в четыре этажа и ТРЦ «Макси» в два торговых
/// уровня стоят в одних и тех же двенадцати метрах, и никакой потолок по
/// высоте их не разделит. Высота отвечает там, где этажей не разметили, —
/// тогда она единственное сказанное про дом число.
///
/// Не сказано ни того, ни другого — дом всё равно коробка: у трети
/// крупноформата нет ни одного тега высоты («Верный», ТЦ «Перспектива», «Дом
/// Лента»), и выводит её `buildings/heights.rs` по этому самому предикату, в
/// тех же 8–11 м.
pub fn is_big_box(area: &PolyArea) -> bool {
    is_big_box_shape(area.building_use, &area.outer)
        && area
            .storeys
            .is_none_or(|storeys| storeys <= BIG_BOX_MAX_LEVELS)
        && area
            .height
            .is_none_or(|height| height <= BIG_BOX_MAX_HEIGHT)
}

/// Половина правила — класс и пятно, — которую знает и разбор, где `PolyArea`
/// ещё не собран (`crates/qwe_osm_loader/src/parse/tags.rs::building_height` меряет
/// коробку торговым уровнем и получает кольцо отдельным аргументом, а высоты
/// у него в этот момент ещё нет — он её и считает). Пятенный порог записан
/// здесь один раз, и второй его копии, которую забудут обновить, быть не
/// должно; остальное правило — этажность и потолок высоты — добавляет
/// [`is_big_box`], и спрашивать надо его везде, где `PolyArea` уже есть.
///
/// Кольцо короче трёх точек — не пятно: у него нет площади ([`ring_area`]
/// вернёт 0), а в разбор такой срез приходит (`tagged_height` спрашивает
/// высоту по одним тегам, контура у неё нет). Настоящее кольцо модели всегда
/// ≥ 3 точек — и `parse::relations::as_ring`, и `parse::relations::assemble_rings`
/// отбрасывают
/// короткие, — так что проверка снимает мину, не трогая ни одного живого
/// дома.
pub fn is_big_box_shape(building_use: BuildingUse, outer: &[Vec2]) -> bool {
    building_use == BuildingUse::Retail && outer.len() >= 3 && ring_area(outer) >= BIG_BOX_AREA_MIN
}

/// AABB кольца: (min, max).
pub fn ring_bounds(ring: &[Vec2]) -> (Vec2, Vec2) {
    let mut min = Vec2::INFINITY;
    let mut max = Vec2::NEG_INFINITY;
    for &point in ring {
        min = min.min(point);
        max = max.max(point);
    }
    (min, max)
}

/// Габарит кольца — или ничего, если вершина унесла его вне мира чисел. Рамка
/// не из этого мира не кладётся в сетку и у неё не спрашивается — запрос по
/// ней не кончается ([`crate::grid::Grid::near_each`] двери не имеет).
///
/// Вершины проверяются каждая: свёртка [`ring_bounds`] держит `NaN` только
/// пока накопитель ещё бесконечен — `Vec2::min` / `max` не-число пропускают,
/// и `NaN` в середине кольца даёт конечный габарит.
pub fn finite_bounds(ring: &[Vec2]) -> Option<(Vec2, Vec2)> {
    ring.iter()
        .all(|point| point.is_finite())
        .then(|| ring_bounds(ring))
}

#[cfg(test)]
mod finite_bounds_tests {
    use super::{finite_bounds, ring_bounds};
    use glam::Vec2;

    #[test]
    fn finite_bounds_refuses_a_vertex_outside_the_numbers() {
        let sound = [Vec2::new(0.0, 0.0), Vec2::new(10.0, 5.0)];
        assert_eq!(finite_bounds(&sound), Some(ring_bounds(&sound)));
        assert_eq!(finite_bounds(&[Vec2::ZERO, Vec2::INFINITY]), None);
        assert_eq!(finite_bounds(&[Vec2::ZERO, Vec2::NAN]), None);
        // не-число в середине: свёртка его пропускает, габарит конечен
        let middle = [Vec2::new(8.0, -2.0), Vec2::NAN, Vec2::new(14.0, 2.0)];
        assert!(ring_bounds(&middle).0.is_finite() && ring_bounds(&middle).1.is_finite());
        assert_eq!(finite_bounds(&middle), None);
    }
}
