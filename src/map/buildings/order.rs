//! Порядок записи в меш экструзии: домов в слое ([`draw_order`]) и стен
//! внутри дома ([`wall_order`]). Вопрос у них один — кто кого кроет на
//! экране, — и разложены оба одной топологической сортировкой.
//!
//! Слой рисуется painter's algorithm'ом: глубины в меше нет, и ближний дом
//! обязан лечь в буфер позже дальнего. Долго «дальше» считалось одним числом
//! на дом — глубиной центра пятна вдоль подъёма. На таком ключе ломается
//! любая пара, где одна часть дома стоит перед соседом, а другая за ним: у
//! Г-образной пятиэтажки центр утянут длинным крылом на юго-запад, а в стык с
//! девятиэтажкой смотрит северо-восточное — и стена пятиэтажки ложилась
//! поверх соседской кровли. Никакой другой центр (верхняя точка, угол пятна,
//! глубина минус подъём) этого не чинит: одно число на дом такую пару не
//! выражает в принципе.
//!
//! Поэтому порядок строится **по парам**. Подъём — постоянный сдвиг вдоль
//! `Lean::dir()`, так что в системе «`u` поперёк подъёма, `v` вдоль» пятно
//! дома при каждом `u` — это набор отрезков по `v`, и нарисован дом от начала
//! отрезка до его конца плюс подъём. Камера смотрит с юго-запада сверху: в
//! общей точке экрана ближе тот фрагмент, который поднят выше, а поднят он
//! ровно на `v` минус ближайшая кромка пятна снизу — внутри пятна ноль, за
//! его верхней кромкой растёт до подъёма. Отрезков на линии бывает несколько
//! (крыло и корпус вокруг двора), их полосы перекрываются, и ближе первый
//! отрезок, чья полоса достаёт до точки. Значит достаточно взять несколько
//! `u` внутри пересечения, на каждом сравнить эти две высоты и разложить
//! полученный граф топологической сортировкой.
//!
//! Дворы (дыры контура) в пятне не учитываются: двор для дома — та же земля,
//! высота над ней ноль, и меняет он только дальнюю внутреннюю стену, которая
//! ничего, кроме собственного двора, не кроет.
//!
//! Это по-прежнему порядок домов, а не глубина пикселя: в паре, где каждый
//! кроет другого на своём куске (сцепленные Г-образные дома), кто-то всё
//! равно ляжет не так — выбирается тот порядок, при котором таких пикселей
//! меньше по площади. Настоящее лечение — `z` по высоте
//! вершины и depth-тест; до него пары чинят типовой город.

use std::time::Instant;

use bevy::prelude::*;

use super::{HouseFootprint, Lean, building_center, lift_of_footprint};
use qwe_osm::PolyArea;
use qwe_osm::grid::Grid;
use qwe_osm::model::ring_bounds;

/// Шаг выборки поперёк подъёма, м. Меньше метра смысла не имеет: столько же
/// стоит и вся неточность контура, а флигель уже метра шириной виден.
const SAMPLE_STEP: f32 = 1.0;
/// Потолок числа выборок на пару — чтобы длинный общий фронт (промышленный
/// корпус вдоль такого же) не стоил сотни проб.
const MAX_SAMPLES: usize = 16;
/// Запас над карнизом, м: конёк и оборудование кровли уезжают выше стены
/// (`ROOF_RISE_MAX` — 5 настоящих метров, то есть 1.75 нарисованных). Запас
/// делает отношение чуть жаднее, и это верная сторона ошибки: лишнее ребро в
/// графе упорядочивает пару, которая иначе досталась бы ключу по центру.
const RIDGE_MARGIN: f32 = 2.0;
/// Сторона ячейки индекса, м. Порядок городского дома с его подъёмом; мельче
/// — дом попадает в десяток ячеек, крупнее — в ячейке набирается лишняя сотня
/// пар на проверку.
const CELL: f32 = 48.0;

/// Порядок записи домов в меш: дальний первым, ближний последним.
/// `footprints` — пятна домов ([`super::HouseFootprint`]), посчитанные
/// сборщиком слоя один раз на дом.
pub(super) fn draw_order(
    buildings: &[PolyArea],
    lean: Lean,
    footprints: &[Option<HouseFootprint>],
) -> Vec<usize> {
    use qwe_osm::parallel::in_parallel;

    let started = Instant::now();
    let drawn: Vec<Drawn> = buildings
        .iter()
        .enumerate()
        .map(|(index, building)| Drawn::of(building, lean, footprints[index]))
        .collect();

    let mut covered: Vec<Vec<usize>> = vec![Vec::new(); buildings.len()];
    let pairs = candidate_pairs(&drawn);
    // пары независимы: проверка пары — по ядрам, исход пары пишется один раз
    // своим индексом, слияние в `covered` — серийное в порядке пар. Меш от
    // разбиения пар по потокам не зависит: ответы те же, порядок пар тот же
    let outcomes: Vec<Option<Upper>> = in_parallel(&pairs, |&(a, b)| {
        let mut scratch = Scratch::default();
        upper(&drawn[a], &drawn[b], &mut scratch)
    });
    let mut edges = 0usize;
    for (&(a, b), outcome) in pairs.iter().zip(&outcomes) {
        match outcome {
            Some(Upper::A) => covered[a].push(b),
            Some(Upper::B) => covered[b].push(a),
            None => continue,
        }
        edges += 1;
    }

    // база — прежний ключ по центру пятна: он решает всё, что пары не
    // связали, а это большинство домов — они друг друга не касаются
    let mut base: Vec<usize> = (0..buildings.len()).collect();
    let depths: Vec<f32> = buildings
        .iter()
        .map(|building| lean.depth(building_center(building)))
        .collect();
    base.sort_by(|&a, &b| depths[b].total_cmp(&depths[a]));

    let order = topological(&base, &covered);
    // цена порядка — рядом с ценой самой сборки меша: слой пересобирается ещё
    // и на смене ступени зума, то есть посреди кадра
    debug!(
        "building order: {} buildings, {} pairs, {edges} covers in {:?}",
        buildings.len(),
        pairs.len(),
        started.elapsed()
    );
    order
}

/// Порядок кладки видимых стен одного дома: дальняя раньше ближней.
///
/// Тот же вопрос, что и у домов, но на порядок проще: подъём у всех стен дома
/// **один**, поэтому в системе `(u, v)` стена — полоса постоянной толщины
/// `|lift|` над своим основанием, и в общем `u` ближе та, чьё основание ниже
/// по `v`. Никаких проб по площади: сравнение точное.
///
/// Отношение «ниже на общем участке» не зацикливается, и это свойство контура,
/// а не удача: рёбра простого кольца не пересекаются, а три отрезка, попарно
/// пересекающиеся по `u`, имеют общий `u` (отрезки на прямой), где упорядочены
/// строго. Обратных рёбер тут поэтому не бывает — [`topological`] всё равно
/// готов их проглотить.
///
/// До этого стены клались в порядке обхода контура. У дома со **ступенчатым
/// фасадом** — секции сдвинуты поперёк улицы — это ровно обратный порядок:
/// соседние стены перекрываются на экране на ширину ступени, и дальняя секция
/// ложилась поверх ближней. В тульском экстракте такая пара есть у 203 домов
/// из 7524.
pub(super) fn wall_order(walls: &[(Vec2, Vec2)], lean: Lean, lift: Vec2) -> Vec<usize> {
    let along = lean.dir();
    let across = along.perp();
    // подъём параллелен `dir()`: поперёк него стена не растёт, вдоль — ровно
    // на свою длину
    let band = lift.length();
    let bases: Vec<(Vec2, Vec2)> = walls
        .iter()
        .map(|&(a, b)| {
            let to_uv = |p: Vec2| Vec2::new(across.dot(p), along.dot(p));
            let (a, b) = (to_uv(a), to_uv(b));
            if a.x <= b.x { (a, b) } else { (b, a) }
        })
        .collect();

    let mut covered: Vec<Vec<usize>> = vec![Vec::new(); walls.len()];
    for a in 0..bases.len() {
        for b in a + 1..bases.len() {
            match nearer(bases[a], bases[b], band) {
                Some(Upper::A) => covered[a].push(b),
                Some(Upper::B) => covered[b].push(a),
                None => continue,
            }
        }
    }

    // база — глубина середины основания: она решает стены, которые на экране
    // не встречаются, а таких у обычной коробки все
    let mut base: Vec<usize> = (0..walls.len()).collect();
    let depth = |index: usize| {
        let (a, b) = bases[index];
        (a.y + b.y) * 0.5
    };
    base.sort_by(|&a, &b| depth(b).total_cmp(&depth(a)));
    topological(&base, &covered)
}

/// Какая из двух стен ложится поверх — та, чьё основание ближе (ниже по `v`)
/// там, где полосы встречаются. `None` — на экране они не пересекаются.
fn nearer(a: (Vec2, Vec2), b: (Vec2, Vec2), band: f32) -> Option<Upper> {
    let from = a.0.x.max(b.0.x);
    let to = a.1.x.min(b.1.x);
    if to <= from {
        return None;
    }
    // проба посередине общего участка: на его краю сидит общая вершина
    // соседних рёбер, где основания равны и сравнивать нечего
    let u = (from + to) * 0.5;
    let (va, vb) = (base_at(a, u), base_at(b, u));
    // разошлись по `v` дальше подъёма: верх ближней стены не достаёт до
    // основания дальней, и полосы на экране не встречаются
    if (va - vb).abs() >= band {
        return None;
    }
    if va < vb {
        Some(Upper::A)
    } else if vb < va {
        Some(Upper::B)
    } else {
        None
    }
}

/// `v` основания стены на линии `u`.
fn base_at(wall: (Vec2, Vec2), u: f32) -> f32 {
    let (a, b) = wall;
    let run = b.x - a.x;
    if run <= f32::EPSILON {
        return a.y.min(b.y);
    }
    a.y + (b.y - a.y) * (u - a.x) / run
}

/// Обход в глубину: дом выписывается после всех, кого он кроет. Итеративный,
/// потому что цепочка домов вдоль улицы длиной в город — обычное дело, а
/// рекурсия на ней кладёт стек. Обратное ребро (цикл) просто игнорируется:
/// порядок остаётся полным, а в цикле кто-то и так ляжет не так.
fn topological(base: &[usize], covered: &[Vec<usize>]) -> Vec<usize> {
    const NEW: u8 = 0;
    const OPEN: u8 = 1;
    const DONE: u8 = 2;

    let mut state = vec![NEW; covered.len()];
    let mut order = Vec::with_capacity(covered.len());
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for &root in base {
        if state[root] != NEW {
            continue;
        }
        state[root] = OPEN;
        stack.push((root, 0));
        while let Some(&mut (node, ref mut next)) = stack.last_mut() {
            let step = *next;
            *next += 1;
            match covered[node].get(step) {
                Some(&child) => {
                    if state[child] == NEW {
                        state[child] = OPEN;
                        stack.push((child, 0));
                    }
                }
                None => {
                    state[node] = DONE;
                    order.push(node);
                    stack.pop();
                }
            }
        }
    }
    order
}

/// Дом в системе координат подъёма: `x` — поперёк подъёма, `y` — вдоль него.
/// Подъём в ней — прибавка к `y`, поэтому пятно и всё нарисованное над ним
/// живут в одной полосе.
struct Drawn {
    /// Контур в координатах подъёма.
    ring: Vec<Vec2>,
    /// Длина подъёма вдоль `y` — с запасом на конёк.
    lift: f32,
    min: Vec2,
    max: Vec2,
}

impl Drawn {
    fn of(building: &PolyArea, lean: Lean, fp: Option<HouseFootprint>) -> Self {
        let along = lean.dir();
        let across = along.perp();
        let ring: Vec<Vec2> = building
            .outer
            .iter()
            .map(|point| Vec2::new(across.dot(*point), along.dot(*point)))
            .collect();
        let (min, max) = ring_bounds(&ring);
        // подъём параллелен `dir()`, так что его длина — это и есть прибавка
        // к `y`; режим здесь всегда экструзия, других этот слой не строит
        let lift = lift_of_footprint(building, fp).length() + RIDGE_MARGIN;
        Self {
            ring,
            lift,
            min,
            max,
        }
    }
}

/// Буферы на всю сборку: пар — десятки тысяч, и своя пара `Vec` на каждую
/// стоила бы больше, чем сама проверка.
#[derive(Default)]
struct Scratch {
    crossings: Vec<f32>,
    spans_a: Vec<(f32, f32)>,
    spans_b: Vec<(f32, f32)>,
    events: Vec<f32>,
}

enum Upper {
    A,
    B,
}

/// Кто в паре ложится поверх. `None` — на экране они не встречаются или
/// встречаются вничью (общая кромка сросшихся домов, общая земля дворов).
fn upper(a: &Drawn, b: &Drawn, scratch: &mut Scratch) -> Option<Upper> {
    let from = a.min.x.max(b.min.x);
    let to = a.max.x.min(b.max.x);
    if to <= from {
        return None;
    }
    // полосы отрисовки вдоль подъёма тоже обязаны пересечься
    if a.max.y + a.lift <= b.min.y || b.max.y + b.lift <= a.min.y {
        return None;
    }

    let steps = (((to - from) / SAMPLE_STEP).ceil().max(1.0) as usize).min(MAX_SAMPLES);
    let mut a_over = 0.0f32;
    let mut b_over = 0.0f32;
    for step in 0..steps {
        // по серединам долей, а не по краям: край пересечения — это край
        // контура, и проба там садится ровно на его вершину
        let u = from + (to - from) * (step as f32 + 0.5) / steps as f32;
        spans_at(&a.ring, u, &mut scratch.crossings, &mut scratch.spans_a);
        spans_at(&b.ring, u, &mut scratch.crossings, &mut scratch.spans_b);
        if scratch.spans_a.is_empty() || scratch.spans_b.is_empty() {
            continue;
        }

        // между соседними кромками обе высоты растут с одним наклоном, так
        // что их разность там постоянна: хватит одной пробы на промежуток
        scratch.events.clear();
        for spans in [&scratch.spans_a, &scratch.spans_b] {
            for &(low, high) in spans.iter() {
                scratch.events.push(low);
                scratch.events.push(high);
            }
        }
        for (spans, lift) in [(&scratch.spans_a, a.lift), (&scratch.spans_b, b.lift)] {
            for &(_, high) in spans.iter() {
                scratch.events.push(high + lift);
            }
        }
        scratch.events.sort_by(f32::total_cmp);
        for pair in scratch.events.windows(2) {
            let v = (pair[0] + pair[1]) * 0.5;
            if v <= pair[0] {
                continue;
            }
            let (Some(a_height), Some(b_height)) = (
                height_at(&scratch.spans_a, v, a.lift),
                height_at(&scratch.spans_b, v, b.lift),
            ) else {
                continue;
            };
            // вес пробы — длина промежутка: пробы равномерны по `u`, значит
            // сумма весов и есть площадь, на которой один кроет другого
            let weight = pair[1] - pair[0];
            if a_height > b_height {
                a_over += weight;
            } else if b_height > a_height {
                b_over += weight;
            }
        }
    }

    // пробы спорят там, где дома сцеплены: у каждого свой кусок, который он
    // кроет. Выигрывает большая площадь — тот порядок, при котором неверно
    // нарисованных пикселей меньше
    if a_over > b_over {
        Some(Upper::A)
    } else if b_over > a_over {
        Some(Upper::B)
    } else {
        None
    }
}

/// Отрезки пятна на линии `u`, по возрастанию: пересечения контура с линией,
/// сложенные попарно (правило чётности).
fn spans_at(ring: &[Vec2], u: f32, crossings: &mut Vec<f32>, spans: &mut Vec<(f32, f32)>) {
    crossings.clear();
    spans.clear();
    for index in 0..ring.len() {
        let a = ring[index];
        let b = ring[(index + 1) % ring.len()];
        // полуоткрытое сравнение: вертикальное ребро отсекается им же, так
        // что делить на ноль не на чем, а вершина считается один раз
        if (a.x <= u) == (b.x <= u) {
            continue;
        }
        crossings.push(a.y + (b.y - a.y) * (u - a.x) / (b.x - a.x));
    }
    crossings.sort_by(|a, b| a.total_cmp(b));
    for pair in crossings.chunks_exact(2) {
        spans.push((pair[0], pair[1]));
    }
}

/// На сколько поднят фрагмент дома в точке `v`: внутри пятна ноль, выше его
/// кромки — расстояние до неё. `None` — дом сюда не достаёт (ниже пятна или
/// выше подъёма).
///
/// Отрезков пятна на одной линии бывает несколько — крыло и корпус вокруг
/// двора, Г-образный дом, — и нарисованные полосы соседних отрезков
/// перекрываются: крыша ближнего отрезка за своей кромкой лежит поверх
/// собственного дальнего. Ближе тот фрагмент, чья земля ниже, а это отрезок
/// с меньшей кромкой — первый по порядку из тех, что дотягиваются до `v`
/// (отрезки отсортированы, и каждый следующий даёт меньшую высоту). Прежде
/// брался последний отрезок, под которым стоит `v`, и его ноль закрывал
/// крыло: парижский блок с выемкой двора терял свою крышу против дома в
/// выемке, и нижняя стена дома ложилась поверх неё.
fn height_at(spans: &[(f32, f32)], v: f32, lift: f32) -> Option<f32> {
    for &(low, high) in spans {
        if low > v {
            break;
        }
        // полоса отрезка — от его начала до кромки плюс подъём; выше неё
        // фрагмент этого отрезка не нарисован, и слово за следующим
        let height = v - high;
        if height <= lift {
            return Some(height.max(0.0));
        }
    }
    // без пятна снизу разность бесконечна и проверку подъёма не проходит
    None
}

/// Пары домов, чьи нарисованные пятна могут пересечься, — по равномерной
/// сетке. Порядок пар фиксирован сортировкой внутри [`Grid::pairs`]: обход
/// `HashMap` в него попасть не должен, иначе меш поедет от запуска к запуску.
fn candidate_pairs(drawn: &[Drawn]) -> Vec<(usize, usize)> {
    let mut cells: Grid<usize> = Grid::new(CELL);
    for (index, item) in drawn.iter().enumerate() {
        // вырожденный контур (меньше трёх точек) даёт бесконечные границы —
        // такому в сетке делать нечего
        if !item.min.is_finite() || !item.max.is_finite() {
            continue;
        }
        cells.insert(
            item.min,
            Vec2::new(item.max.x, item.max.y + item.lift),
            index,
        );
    }
    cells.pairs()
}
