//! Ходьба по дуговой координате ломаной — один обход на весь `map/*` игры.
//!
//! Всё, что карта расставляет **вдоль** линейной геометрии — ряды машин,
//! составы на станционных путях, — обязано идти по длине всей ломаной, а не по
//! каждому её звену порознь: звено в городе сплошь и рядом короче двух
//! отступов, и обход `points.windows(2)` выбрасывал такие звенья целиком, на
//! каждой вершине сбрасывал шаг и отступал от изгиба так, будто там торец.
//! Слой машин через это прошёл (`map/cars` игры), слой вагонов (`map/wagons`) —
//! следом, отсюда общая пара примитивов, а не копия.
//!
//! Кривизну обход не лечит: у кузова жёсткая база, и на изломе соседние места
//! наезжают друг на друга. Проверять это положено вызывающему — по **мировому**
//! расстоянию до предыдущего поставленного объекта, а не по дуговой координате.
//!
//! Сюда же — то, что смотрит на ломаную целиком, а не на звено: ближайшая
//! точка с её дуговой координатой ([`nearest_on_path`]), кусок между длинами
//! дуги ([`cut`]), упрощение Дугласа — Пекера ([`simplify`]), догущение до
//! шага ([`densify`]) и торец с направлением наружу ([`tip_of`]). У каждого
//! было по две-три копии в `roads/*` игры.

use glam::Vec2;

use crate::model::{closest_on_segment, distance_to_segment};

/// Накопленные длины по точкам ломаной и её полная длина.
pub fn arclengths(points: &[Vec2]) -> (Vec<f32>, f32) {
    let mut along = Vec::with_capacity(points.len());
    let mut total = 0.0;
    for (index, &point) in points.iter().enumerate() {
        if index > 0 {
            total += point.distance(points[index - 1]);
        }
        along.push(total);
    }
    (along, total)
}

/// Потолок числа шагов вдоль одного звена ([`steps`]).
///
/// Звено в миллиард метров, взятое как `length / step`, даёт миллиард итераций
/// или такую же аллокацию; звенья настоящего города — десятки тысяч шагов при
/// самом мелком шаге. Миллион — тот же, что `MAX_INSERT_CELLS` у сетки и
/// `MAX_WALK_TILES` у навмеша.
pub const MAX_SAMPLE_STEPS: usize = 1 << 20;

/// Сколько шагов по `step` укладывается в `length`: не меньше одного и не
/// больше [`MAX_SAMPLE_STEPS`]. Не-числовая длина считается нулём, бесконечная
/// упирается в потолок.
pub fn steps(length: f32, step: f32) -> usize {
    ((length / step).ceil().max(1.0) as usize).min(MAX_SAMPLE_STEPS)
}

/// То же вверх, но ноль — штатный счёт: вызывающий делает одну пробу на торец
/// (`for step in 0..=count`), и лишняя единица давала бы вторую вершину на
/// нулевом звене. `steps` — это `ceil_count(..).max(1)`.
pub fn ceil_count(length: f32, step: f32) -> usize {
    ((length / step).ceil() as usize).min(MAX_SAMPLE_STEPS)
}

/// Целые шаги вниз: остаток короче `step` места не получает (зубцы, места
/// вдоль бордюра, полосы индекса). Ноль разрешён, потолок тот же.
pub fn floor_count(length: f32, step: f32) -> usize {
    ((length / step).floor() as usize).min(MAX_SAMPLE_STEPS)
}

/// Ломаная до первого звена, уходящего в бесконечность (включая его начало):
/// не-конечная длина звена — битая геометрия, и линия, идущая по ней, кончается
/// там. Так обрывают обочину, кольца обочины разбора, ось устья и путь трамвая,
/// а рамку запроса к сетке (полоса трамвая) считают по разрезанной оси.
pub fn up_to_endless(points: &[Vec2]) -> &[Vec2] {
    let end = points
        .windows(2)
        .position(|pair| !pair[0].distance(pair[1]).is_finite())
        .map_or(points.len(), |index| index + 1);
    &points[..end]
}

/// Ломаная, догущённая до шага не крупнее `step`: исходные вершины остаются на
/// месте (как есть, без `lerp` — по их точному месту узел находят соседи),
/// между ними встают промежуточные. Нужна там, где вдоль линии меняется не
/// только направление, но и величина: высота настила моста
/// (`roads/bridges.rs` игры), пробы этажности вдоль улицы
/// (`parse::infer_sidewalks`). У выравнивания половин пары
/// (`network::pairs`) своя копия — с длиной дуги, считанной по
/// звеньям OSM; почему она не эта, сказано там. Звено в бесконечность
/// ([`up_to_endless`]) — битое: линия кончается на его начале.
pub fn densify(points: &[Vec2], step: f32) -> Vec<Vec2> {
    let points = up_to_endless(points);
    let Some((last, rest)) = points.split_last() else {
        return Vec::new();
    };
    let mut dense = Vec::with_capacity(rest.len() + 1);
    for pair in points.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        dense.push(from);
        let parts = steps(from.distance(to), step);
        for part in 1..parts {
            dense.push(from.lerp(to, part as f32 / parts as f32));
        }
    }
    dense.push(*last);
    dense
}

/// Точка ломаной на дуговой координате `at` и направление звена, на которое
/// она попала: звено ищется бинарным поиском по `along`, позиция внутри него —
/// интерполяцией.
///
/// Края отрезка `[0, total]` — **внутри**, а не снаружи: `at = 0` даёт первую
/// точку ломаной, `at = total` — последнюю, каждую с направлением своего
/// крайнего звена. Полуоткрытость тут была бы вредна — шаг вдоль пути
/// упирается в конец ровно, и отказ на границе выбрасывал бы последний
/// объект ряда.
///
/// **Дублирующаяся вершина не съедает место.** Нулевое звено не имеет
/// направления, а `binary_search` при равных ключах вправе вернуть любой из
/// них — то есть ответ зависел бы от неоговорённой детали `std`. Позиция от
/// выбора не зависит (совпавшие вершины — одна и та же точка), а направление
/// берётся у ближайшего звена, у которого длина есть: сперва вперёд, потом
/// назад. `None` остаётся только там, где направления нет вовсе — у ломаной
/// короче двух точек или нулевой длины целиком.
pub fn place_on_path(points: &[Vec2], along: &[f32], at: f32) -> Option<(Vec2, Vec2)> {
    let last = points.len().checked_sub(2)?;
    let index = match along.binary_search_by(|value| value.total_cmp(&at)) {
        Ok(index) => index.min(last),
        Err(index) => index.saturating_sub(1).min(last),
    };
    let direction = direction_at(points, index)?;
    Some((points[index] + direction * (at - along[index]), direction))
}

/// Направление ближайшего к `index` звена, у которого есть длина.
fn direction_at(points: &[Vec2], index: usize) -> Option<Vec2> {
    (index..points.len() - 1)
        .chain((0..index).rev())
        .find_map(|link| (points[link + 1] - points[link]).try_normalize())
}

/// Торец ломаной (`end` — конец, иначе начало) и направление её крайнего
/// звена наружу. `None` — у ломаной меньше двух точек или звено нулевой длины.
pub fn tip_of(line: &[Vec2], end: bool) -> Option<(Vec2, Vec2)> {
    let count = line.len();
    if count < 2 {
        return None;
    }
    let (tip, before) = if end {
        (line[count - 1], line[count - 2])
    } else {
        (line[0], line[1])
    };
    Some((tip, (tip - before).try_normalize()?))
}

/// Ближайшая к `point` точка ломаной и её дуговая координата; при равных
/// расстояниях — на первом из звеньев. `None` — у ломаной нет ни одного звена
/// с конечной длиной: на звене в бесконечность ближайшей точки нет.
pub fn nearest_on_path(points: &[Vec2], point: Vec2) -> Option<(Vec2, f32)> {
    let mut best: Option<(f32, Vec2, f32)> = None;
    let mut run = 0.0;
    for link in points.windows(2) {
        let length = link[0].distance(link[1]);
        // звено в бесконечность — битое: проба на нём даёт NaN, а NaN не
        // перебивает ничьё расстояние и сам остаётся лучшим
        if length.is_finite() {
            let onto = closest_on_segment(point, link[0], link[1]);
            let distance = onto.distance(point);
            if best.is_none_or(|(closest, ..)| distance < closest) {
                best = Some((distance, onto, run + link[0].distance(onto)));
            }
        }
        run += length;
    }
    best.map(|(_, onto, along)| (onto, along))
}

/// Кусок ломаной между длинами дуги `from..to`. Им режется путь под клинья
/// (`tapers::split`) и тротуар у разделённой улицы
/// (`roads::push_sidewalk` игры).
pub fn cut(path: &[Vec2], from: f32, to: f32) -> Vec<Vec2> {
    let mut piece = Vec::new();
    let mut run = 0.0;
    for segment in path.windows(2) {
        let length = segment[0].distance(segment[1]);
        let (start, end) = (run, run + length);
        run = end;
        if end < from || start > to || length <= 0.0 {
            continue;
        }
        // звено в бесконечность — битое: кусок кончается на его начале, и
        // `lerp` с нулевой долей (`inf · 0 = NaN`) не зовётся
        if !length.is_finite() {
            if piece.is_empty() && from <= start {
                piece.push(segment[0]);
            }
            break;
        }
        let at =
            |along: f32| segment[0].lerp(segment[1], ((along - start) / length).clamp(0.0, 1.0));
        if piece.is_empty() {
            piece.push(at(from.max(start)));
        }
        piece.push(at(to.min(end)));
    }
    piece
}

/// Упрощение Дугласа — Пекера с допуском `tolerance`: индексы оставшихся
/// вершин по возрастанию. Концы разомкнутой ломаной и вершины `keep`
/// остаются всегда; у кольца (`closed`) всегда остаётся первая, и последний
/// пролёт идёт от последней оставленной вершины к ней.
pub fn simplify(
    points: &[Vec2],
    closed: bool,
    tolerance: f32,
    keep: impl Fn(usize) -> bool,
) -> Vec<usize> {
    let count = points.len();
    if count <= 2 {
        return (0..count).collect();
    }
    let mut kept: Vec<bool> = (0..count).map(keep).collect();
    kept[0] = true;
    if !closed {
        kept[count - 1] = true;
    }
    let anchors: Vec<usize> = (0..count).filter(|&index| kept[index]).collect();
    let mut spans: Vec<(usize, usize)> =
        anchors.windows(2).map(|pair| (pair[0], pair[1])).collect();
    if closed {
        spans.push((anchors[anchors.len() - 1], count));
    }
    while let Some((from, to)) = spans.pop() {
        let (a, b) = (points[from % count], points[to % count]);
        let farthest = (from + 1..to)
            .map(|index| (index, distance_to_segment(points[index % count], a, b)))
            .max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((far, distance)) = farthest
            && distance > tolerance
        {
            kept[far % count] = true;
            spans.push((from, far));
            spans.push((far, to));
        }
    }
    (0..count).filter(|&index| kept[index]).collect()
}

#[cfg(test)]
mod tests;
