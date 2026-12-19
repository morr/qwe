//! Тень на карте: куда она уходит, насколько мягок её край и как свипы
//! ложатся в меш.
//!
//! Тени рисуют семь слоёв — дома, ограды, машины, вагоны, промзона, мосты,
//! оборудование кровель, — и три вещи у них общие. До этого модуля ни одна из
//! трёх не была записана в одном месте:
//!
//! - **длина тени** — `shadow_dir() * высота * shadow_length_scale()`,
//!   выражение из десяти мест;
//! - **правило полутени** — `direction.dot(light).max(0)`, написанное трижды:
//!   именованной функцией у зданий и дважды замыканием, у оград и у машин;
//! - **объединить свипы и обвести каймой** — восемнадцать строк, дословно
//!   повторенные у оград и у зданий, различающиеся одной константой размытия.
//!
//! Скилл `osm-map` формулирует цену прямо: «длина тени, написанная без
//! `sun_stretch()`, — заготовка бага: она будет верна на дефолте и неверна на
//! обоих концах ползунка». Здесь это перестаёт быть правилом, которое надо
//! помнить, и становится вызовом.
//!
//! **Свет остаётся процессной глобалью** ([`crate::sun`]), и это решение, а не
//! упущение. Сделать его аргументом значило бы протащить параметр сквозь
//! каждую `mesh_*` — ровно те функции, которые шов кандидата 01 сделал
//! вызываемыми из игры, из теста и из офлайн-бенча **одним и тем же вызовом**.
//! Глобаль — то, что позволяет сборке идти в потоке загрузки, где ECS нет
//! вовсе. Цена известна и записана: тест с освещённой геометрией берёт гард
//! `default_sun()` / `sun_at()` и сериализуется на мьютексе.

use std::ops::RangeInclusive;

use bevy_color::{Color, LinearRgba};
use glam::{IVec2, Vec2};
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::simplify::SimplifyShape;
use i_overlay::float::single::SingleFloatOverlay;

use crate::meshing::MeshBuilder;
use crate::sun::{shadow_dir, shadow_length_scale, sun_stretch};

/// Цвет тени — альфа-эквивалент watabou-шного multiply `#9699AE`. Общий и для
/// домов, и для крон по той же причине, что и само солнце ([`crate::sun`]).
pub const SHADOW_COLOR: Color = Color::srgba(0.22, 0.24, 0.33, 0.42);

/// Насколько далеко тень объекта высоты `height` уходит от него, м.
///
/// Это и есть то самое место, где живёт `shadow_length_scale()` — котангенс
/// высоты солнца. Зажимают длину те, у кого есть свой предел (дома и цилиндры
/// промзоны — [`clamped_length`], у оборудования кровли — край крыши), и
/// зажимают **после** вызова.
pub fn length(height: f32) -> f32 {
    height * shadow_length_scale()
}

/// Сдвиг тени объекта высоты `height`: куда и насколько.
///
/// Тень **начинается под объектом** и вытекает из-под него, так что это
/// смещение дальнего конца свипа, а не место, куда переносится силуэт.
/// Перенос силуэта — та ошибка, которую по очереди совершили машины, забор и
/// мост: при солнце 15° двухметровый забор «уезжал» на 7.4 м и читался второй
/// оградой рядом.
pub fn offset(height: f32) -> Vec2 {
    shadow_dir() * length(height)
}

/// Границы длины тени, м, **при дефолтном солнце**: у сарая тень обязана
/// остаться заметной, у башни — не накрыть полкарты. Сама длина считается из
/// высоты солнца ([`shadow_length_scale`]): пятиэтажка (15 м) отбрасывает
/// 9 м — тень перечёркивает типичную улицу (8–16 м), но не глотает соседний
/// квартал.
///
/// Границы едут за солнцем ([`sun_stretch`]), и это не украшение: числа
/// подобраны под `cot 59° = 0.6`, а на 15° масштаб 3.73, и неподвижный
/// потолок в 45 м уравнял бы по длине тени всё выше 12 м — верхние 10–15 %
/// домов Тулы, то есть ровно те кварталы, ради которых ползунок и уводят
/// вниз. На 80° неподвижный пол в 3 м так же съел бы разницу у всего ниже
/// 17 м.
pub const SHADOW_LENGTH_RANGE: RangeInclusive<f32> = 3.0..=45.0;

/// Длина тени `height`-метровой стены, зажатая в [`SHADOW_LENGTH_RANGE`] —
/// обе границы едут за [`sun_stretch`], как требует [`length`].
/// Коридор один у домов и у цилиндров промзоны ([`crate::layers::industry`]):
/// зажимать порознь — две копии одного правила.
pub fn clamped_length(height: f32) -> f32 {
    let stretch = sun_stretch();
    length(height).clamp(
        *SHADOW_LENGTH_RANGE.start() * stretch,
        *SHADOW_LENGTH_RANGE.end() * stretch,
    )
}

/// Доля ширины полутени на вершине с этим направлением наружу.
///
/// Тень встречает предмет, который её отбрасывает, **жёстко** — у стены
/// полутени нет, — и размывается по мере удаления. В объединённой фигуре это
/// читается локально: тело всегда лежит со стороны света от контактного ребра,
/// так что проекция направления наружу на свет даёт ноль у контакта, единицу
/// на дальнем краю и рост от нуля к единице вдоль боковой стороны.
///
/// Без этого правила кайма шла и по контактному контуру, и на каждом выпуклом
/// углу ступенчатого фасада оставляла мягкую тёмную кляксу **на освещённой
/// земле** — дом читался обведённым.
pub fn penumbra(direction: Vec2) -> f32 {
    direction.dot(shadow_dir()).max(0.0)
}

/// Сколько фигур разбирает одно задание настила ([`push_union`]) — подряд, так
/// что порядок вершин от размера задания не зависит. Билдер на фигуру — это три
/// вектора (аллокации в потоке, освобождения на вызывающем) и дописывание на
/// каждую, около микросекунды серийного времени на фигуру. 32 держит Туле
/// (695 фигур на 1.30) по два задания на поток, городу — сотни заданий.
const MESH_CHUNK: usize = 32;

/// Свипы теней — в меш: объединить и обвести мягким краем.
///
/// **Объединение** (`i_overlay`, NonZero) нужно потому, что слой
/// полупрозрачный: две наложившиеся тени дали бы пятно двойной темноты. У
/// дома это соседние крылья одного здания и соседние дома, у ограды — тень
/// звена и тень излома, а в частном секторе ещё и заборы соседних участков,
/// лежащие друг на друге по всей длине при низком солнце. На городском входе
/// объединение идёт **тайлами** ([`union_of_dense`] — цена одного прохода
/// растёт быстрее контуров, и сто тысяч контуров одним вызовом — секунды;
/// плотная клетка дробится на квадранты — запись 25).
///
/// **Кайма** идёт наружу от внешнего кольца и внутрь просвета от каждой дырки:
/// сторону она выбирает по площади самого кольца, так что дырке нужно
/// `outside: false`, иначе кайма ляжет на уже залитое тело и обведёт просвет
/// двойной темнотой вместо растушёвки. Каймы соседних фигур могут наложиться,
/// но обе сходят в ноль, и удвоение выходит слабее самой тени.
///
/// `blur` — ширина этого края, и она **не физическая полутень**: угловой
/// размер солнца дал бы сантиметры. Это то, чем край тени размыт на снимке —
/// разрешением кадра и светом неба, — поэтому число выбирается видом. У дома
/// метр, у забора и машины треть, **потому что и тень там втрое-вдесятеро
/// короче**.
pub fn push_union(builder: &mut MeshBuilder, contours: &[Vec<[f32; 2]>], blur: f32) {
    use crate::parallel::in_parallel;

    let shapes = union_of_dense(contours);
    let color = SHADOW_COLOR.to_linear();
    let fade = LinearRgba {
        alpha: 0.0,
        ..color
    };
    // фигура от фигуры не зависит: заливка и каймы собираются в свои билдеры
    // и дописываются в порядке фигур — последовательность вершин та же, что у
    // серийного прохода. Задание — подряд фигур ([`MESH_CHUNK`]), а не одна: на
    // городском входе это вторая половина фазы (earcut и каймы по тысячам
    // фигур стоят столько же, сколько объединение), и билдер на фигуру стоил
    // треть стены union серийным временем (запись 91)
    let chunks: Vec<_> = shapes.chunks(MESH_CHUNK).collect();
    let parts: Vec<MeshBuilder> = in_parallel(&chunks, |chunk| {
        let mut part = MeshBuilder::default();
        for shape in chunk.iter() {
            let mut rings = shape.iter().map(|contour| {
                contour
                    .iter()
                    .map(|point| Vec2::from_array(*point))
                    .collect::<Vec<Vec2>>()
            });
            let Some(outer) = rings.next() else {
                continue;
            };
            let holes: Vec<Vec<Vec2>> = rings.collect();
            part.push_polygon(&outer, &holes, color);
            part.push_inset_band_tapered(&outer, blur, true, penumbra, color, fade);
            for hole in &holes {
                part.push_inset_band_tapered(hole, blur, false, penumbra, color, fade);
            }
        }
        part
    });
    for part in &parts {
        builder.append(part);
    }
}

/// Ниже порога — однопроходный union, как раньше: у тестов и витрин вход мал,
/// тайлам там делиться не о что, а порядок вершин у путей разный.
const TILED_MIN: usize = 512;

/// Ячейка тайлового union и тайловой разности, м. Контуры группируются по
/// клетке **первой точки** (клетка — та, кто тень отбрасывает), каждая клетка
/// объединяется в своём потоке, результаты клеток — в финальном union
/// (у теневого пути — параллельными вёдрами, у полимеша — одним проходом).
/// Тень длиннее клетки не мешает: налегания соседних клеток снимает как раз
/// финальный union, а цена его — фигуры клеток, которых на порядки меньше,
/// чем контуров на входе.
const TILE: f32 = 256.0;

/// Порог плотной группы, контуров, — он же потолок листа [`split_dense`].
/// Группа с бо́льшим числом делится на квадранты по первой точке — тот же
/// приём, каким весь вход делится на клетки ([`TILE`]): цена одного прохода
/// растёт быстрее числа контуров, а параллелизм клеток плотную клетку не
/// лечит — в своём потоке она одна (запись 25: 2053 свипа — 77 мс, 3656 —
/// 1210 мс на ступени 1.30 Парижа). Порог — половина [`TILED_MIN`], и он
/// измерен, а не унаследован (запись 89): лист из 506 сырых свипов сам
/// держал стену разности заборов — 61–76 мс на ступени 1.30 Парижа.
const DENSE_MIN: usize = 256;

/// Гранулярность решётки, на которой дробление по первым точкам
/// останавливается, м: глубже первая точка уже не говорит, что с чем
/// налегает. Группа на дне, всё ещё выше [`DENSE_MIN`], — не вырождение, а
/// геометрия плотнее решётки (Париж: живые изгороди с шагом узлов 0.2 м,
/// ~1.9 тыс. свипов в клетке 32 м), и она режется по счёту — [`split_dense`].
const DENSE_MIN_STEP: f32 = 32.0;

/// Ячейка сетки, по которой фигуры финального слияния находят пересечения,
/// м. Достаточно мелка, чтобы частный сектор не собирал квадратичные пары
/// в одной клетке, и достаточно крупна, чтобы рамка фигуры занимала
/// единицы ячеек.
const COMPONENT_GRID: f32 = 32.0;

/// Делит плотную группу на квадранты по первой точке.
///
/// Возвращает листья: каждый несёт не больше [`DENSE_MIN`] элементов.
/// Очередь — FIFO, квадранты внутри группы — по возрастанию ключа решётки,
/// так что порядок листьев детерминирован. Группа, чьи первые точки легли в
/// один квадрант, не делится вовсе — вместо неё мельче становится шаг
/// решётки, так что деление всегда прогрессирует. На дне ([`DENSE_MIN_STEP`])
/// группа выше порога режется **по счёту**, ровными долями во входном
/// порядке.
///
/// Лист — подмножество фигур, а не окно: ничего не режется геометрически,
/// и union (как и разность) ассоциативен по любому разбиению входа — другой
/// получается только порядок вершин.
fn split_dense<T>(items: Vec<T>, point_of: impl Fn(&T) -> Vec2) -> Vec<Vec<T>> {
    use std::collections::VecDeque;

    use bevy_platform::collections::HashMap;

    let mut leaves = Vec::new();
    if items.len() <= DENSE_MIN {
        leaves.push(items);
        return leaves;
    }
    let mut queue = VecDeque::from([(items, TILE / 2.0)]);
    while let Some((group, step)) = queue.pop_front() {
        if group.len() <= DENSE_MIN {
            leaves.push(group);
            continue;
        }
        if step < DENSE_MIN_STEP {
            // дно решётки: первым точкам дробиться некуда, а группа всё ещё
            // велика — режем по счёту, ровными долями во входном порядке
            let mut rest = group;
            let share = rest.len().div_ceil(rest.len().div_ceil(DENSE_MIN));
            while rest.len() > share {
                let tail = rest.split_off(share);
                leaves.push(rest);
                rest = tail;
            }
            leaves.push(rest);
            continue;
        }
        let mut by_quad: HashMap<IVec2, Vec<T>> = HashMap::new();
        for item in group {
            let quad = (point_of(&item) / step).floor().as_ivec2();
            by_quad.entry(quad).or_default().push(item);
        }
        let mut quads: Vec<(IVec2, Vec<T>)> = by_quad.into_iter().collect();
        quads.sort_unstable_by_key(|&(quad, _)| (quad.x, quad.y));
        for (_, group) in quads {
            if group.len() > DENSE_MIN {
                queue.push_back((group, step / 2.0));
            } else {
                leaves.push(group);
            }
        }
    }
    leaves
}

/// Каркас тайлового пути — общий для union и обеих разностей: группы по клетке
/// первой точки ([`TILE`]), клетки по возрастанию ключа, плотная клетка (выше
/// [`DENSE_MIN`], когда `dense`) — листьями [`split_dense`], все группы — в
/// один параллельный проход. Группа — индексы во входном порядке; результаты
/// в порядке групп, шаг получает срез индексов.
fn tiled_groups<T, R>(
    items: &[T],
    first_point: impl Fn(&T) -> Vec2,
    dense: bool,
    step: impl Fn(&[usize]) -> R + Sync,
) -> Vec<R>
where
    T: Sync,
    R: Send,
{
    use bevy_platform::collections::HashMap;

    use crate::parallel::in_parallel;

    let mut by_cell: HashMap<IVec2, Vec<usize>> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        let cell = (first_point(item) / TILE).floor().as_ivec2();
        by_cell.entry(cell).or_default().push(index);
    }
    let mut cells: Vec<(IVec2, Vec<usize>)> = by_cell.into_iter().collect();
    cells.sort_unstable_by_key(|&(cell, _)| (cell.x, cell.y));

    let groups: Vec<Vec<usize>> = cells
        .into_iter()
        .flat_map(|(_, indices)| {
            if dense {
                split_dense(indices, |&i| first_point(&items[i]))
            } else {
                vec![indices]
            }
        })
        .collect();
    in_parallel(&groups, |group| step(group))
}

/// Объединённые свипы: один проход на малом входе, тайлами на городском.
///
/// Группировка детерминирована дважды: порядок контуров внутри клетки —
/// входной, клетки обходятся по возрастанию ключа, а не по порядку хеша.
/// Геометрия union от группировки не зависит (ассоциативность), порядок
/// вершин результата от однопроходного отличается — контракт картинки, не
/// байтов. Слияние **результатов** клеток в кварталы (4×4) замерялось против
/// этого и выигрыша не показало: у объединённых фигур цена ближе к линейной,
/// и почти всё и так уходит в параллельные клеточные union — сверхлинейна
/// цена **сырых** контуров одной группы, и она лечится дроблением плотной
/// клетки ([`union_of_dense`], запись 25). Объединение по клеткам — общий
/// примитив: полимешу (`navigation/polymesh`) — union надутых препятствий
/// перед CDT, эта функция.
pub fn union_of(contours: &[Vec<[f32; 2]>]) -> Vec<Vec<Vec<[f32; 2]>>> {
    union_tiled(contours, false)
}

/// Тот же тайловый union, но плотные клетки дробятся на квадранты
/// ([`split_dense`]) — теневой вариант.
///
/// Его результат читает картинка, и перестановка вершин там — тот же класс
/// «перестановки тайловых путей», что у самой группировки по клеткам.
/// Полимеш его не зовёт и не должен: на его входе плотных клеток нет —
/// вход составляют только здания, вода и стены, и худшая клетка Парижа
/// несёт 121 контур против порога [`DENSE_MIN`] (запись 64). Его union —
/// вход CDT, перестановка вершин доезжала бы до навмеш-геометрии, а
/// единственная горячая фаза — финальное слияние результатов клеток:
/// здесь оно идёт кластерами пересекающихся фигур (перекрываются только
/// соседи — меньшинство фигур), у полимеша — одним проходом;
/// группировка в кварталы 4×4 и деление на вёдра (замеры записей 25, 64
/// и №35) выигрыша не показали.
pub(crate) fn union_of_dense(contours: &[Vec<[f32; 2]>]) -> Vec<Vec<Vec<[f32; 2]>>> {
    union_tiled(contours, true)
}

/// Объединение-поиск по индексам фигур. Корень компоненты — **меньший её
/// индекс**, и на этом держится контракт [`Self::clusters`]: члены — по
/// возрастанию, кластеры — по первой фигуре, как бы пары ни шли. Поэтому
/// кормить его может [`crate::grid::FrameGrid::for_each_pair`] — пары как есть,
/// с повторами.
struct Components {
    parent: Vec<usize>,
}

impl Components {
    fn new(count: usize) -> Self {
        Self {
            parent: (0..count).collect(),
        }
    }

    /// Корень `start`; пройденный путь прижимается к корню.
    fn root_of(&mut self, start: usize) -> usize {
        let mut root = start;
        while self.parent[root] != root {
            root = self.parent[root];
        }
        let mut node = start;
        while self.parent[node] != root {
            let next = self.parent[node];
            self.parent[node] = root;
            node = next;
        }
        root
    }

    /// Сливает компоненты `a` и `b`; повтор и обратный порядок — то же самое.
    fn unite(&mut self, a: usize, b: usize) {
        let (root_a, root_b) = (self.root_of(a), self.root_of(b));
        if root_a != root_b {
            self.parent[root_a.max(root_b)] = root_a.min(root_b);
        }
    }

    /// Кластеры из двух и более фигур — по возрастанию первой фигуры: корень
    /// и есть первая фигура, а ячейки обходятся по индексу.
    fn clusters(mut self) -> Vec<Vec<usize>> {
        let count = self.parent.len();
        let mut by_root = vec![Vec::new(); count];
        for index in 0..count {
            let root = self.root_of(index);
            by_root[root].push(index);
        }
        by_root
            .into_iter()
            .filter(|members| members.len() > 1)
            .collect()
    }
}

fn union_tiled(contours: &[Vec<[f32; 2]>], dense: bool) -> Vec<Vec<Vec<[f32; 2]>>> {
    if contours.len() <= TILED_MIN {
        return contours.simplify_shape(FillRule::NonZero);
    }

    // клетки — по одной группе на клетку; плотные клетки в теневом варианте
    // едут квадрантами, и все группы — в один общий параллельный проход
    let tiled: Vec<Vec<Vec<[f32; 2]>>> = tiled_groups(
        contours,
        |contour| Vec2::from_array(contour[0]),
        dense,
        |indices| {
            indices
                .iter()
                .map(|&i| contours[i].clone())
                .collect::<Vec<Vec<[f32; 2]>>>()
                .simplify_shape(FillRule::NonZero)
        },
    )
    .into_iter()
    .flatten()
    .collect();
    if !dense {
        // полимеш держит однопроходное слияние: его union — вход CDT, и
        // перестановка вершин от порядка слияния доезжала бы до навмеша
        // (запись 64)
        return tiled.simplify_shape(FillRule::NonZero);
    }
    // Слияние результатов клеток — по кластерам пересекающихся фигур.
    // Однопоточный финальный проход перерабатывает каждую вершину входа,
    // а перекрываются у результатов клеток только соседи: на Париже он
    // стоил 73 мс у оград (6728 групп) и 410 мс у домов (18829), хотя
    // слияния требует меньшинство фигур. Деление входа на вёдра вершин
    // не убирает — финальный проход перерабатывает их всё равно (замер
    // №35: вёдра вышли дороже одиночного прохода). Фигуры без пересечений
    // идут в результат как есть, пересекающиеся объединяются кластерами
    // в своих потоках: каждая вершина перерабатывается один раз и только
    // там, где есть что снимать. Порядок фигур результата — входной,
    // у кластера — место его первой фигуры; для теней это контракт
    // картинки, как и для самой группировки по клеткам.
    use bevy_platform::collections::HashMap;

    use crate::parallel::in_parallel;

    let boxes: Vec<[f32; 4]> = tiled.iter().map(|shape| ring_box(&shape[0])).collect();
    use crate::grid::FrameGrid;
    let grid = FrameGrid::from_boxes(
        COMPONENT_GRID,
        boxes
            .iter()
            .enumerate()
            .map(|(index, &[min_x, min_y, max_x, max_y])| {
                (Vec2::new(min_x, min_y), Vec2::new(max_x, max_y), index)
            }),
    );
    // пары — как есть ([`FrameGrid::for_each_pair`]): по разу на каждую общую
    // ячейку, клетки рамки — по строкам. Корень компоненты — меньший индекс,
    // поэтому порядок и повторы пар на кластеры не влияют
    let mut components = Components::new(tiled.len());
    grid.for_each_pair(|a, b| {
        if boxes_touch(boxes[a], boxes[b]) {
            components.unite(a, b);
        }
    });
    let clusters = components.clusters();
    let merge = |members: &Vec<usize>| {
        let shapes: Vec<Vec<Vec<[f32; 2]>>> = members.iter().map(|&i| tiled[i].clone()).collect();
        (members[0], shapes.simplify_shape(FillRule::NonZero))
    };
    let merged_parts: Vec<(usize, Vec<Vec<Vec<[f32; 2]>>>)> = in_parallel(&clusters, merge);
    let mut results: HashMap<usize, Vec<Vec<Vec<[f32; 2]>>>> = merged_parts.into_iter().collect();
    let mut member = vec![false; tiled.len()];
    for members in &clusters {
        for &i in members {
            member[i] = true;
        }
    }
    let groups = tiled.len();
    let mut merged: Vec<Vec<Vec<[f32; 2]>>> = Vec::with_capacity(groups);
    for (index, shape) in tiled.into_iter().enumerate() {
        if let Some(shapes) = results.remove(&index) {
            merged.extend(shapes);
        } else if member[index] {
            // член кластера, не первый по индексу: его место занял результат
        } else {
            merged.push(shape);
        }
    }
    merged
}

/// Вычитание `clips` из `subjects` — тем же разложением, что union.
///
/// Subjects — плоские контуры без дыр (свипы); фигурам с дырами —
/// [`difference_of_shapes`].
/// Разность, стоящая **до** union, в тайлы `push_union` не попадает: у
/// заборов (Париж) один `Difference` по всем свипам города — 48 тыс.
/// контуров — стоит 2.1 с из 2.2 стадии теней, дороже самого union.
/// Тождество `(A−B)∪(C−B) = (A∪C)−B` режет её теми же клетками: клетка
/// делает `(⋃клетки) − клипы` — разность с теми клипами, чья рамка задевает
/// рамку её свипов (разность с непересекающейся капсулой тождественна), а
/// без задетых клипов это просто union клетки, как у клеток [`union_of`].
/// Пропускать контуры клетки без слияния нельзя: налегания свипов, которые
/// раньше снимал один большой `Difference`, переехали бы в union и съели
/// выигрыш. Рамки заведомо шире геометрии (свип вытекает из своей клетки),
/// ложный «задел» только запускает лишний оверлей, а не портит результат.
/// Слитые результаты клеток едут во вход union как раньше. Плотная клетка
/// делится на квадранты ([`split_dense`]) — та же сверхлинейность сырых
/// контуров, что у union, и клипы фильтруются по рамке листа, уже рамки
/// клетки: разность с непересекающимся клипом тождественна, ложный задел
/// столько же стоит, сколько стоял. Куча на дне решётки режется по счёту,
/// у каждой доли своя рамка; разность по любому разбиению свипов даёт то же
/// множество — дыра от клипа, задевшего обе доли, приходит дважды и гасится
/// суммой витков NonZero на union. Малый вход (тесты, витрины) — прежний
/// однопроходный путь, как у [`union_of`].
pub fn difference_of(subjects: &[Vec<[f32; 2]>], clips: &[Vec<[f32; 2]>]) -> Vec<Vec<[f32; 2]>> {
    if clips.is_empty() {
        return subjects.to_vec();
    }
    if subjects.len() <= TILED_MIN {
        let clips = clips.to_vec();
        return subjects
            .to_vec()
            .overlay(&clips, OverlayRule::Difference, FillRule::NonZero)
            .into_iter()
            .flatten()
            .collect();
    }

    // клетка — одна группа, плотная клетка едет квадрантами, каждый со своей
    // рамкой — фильтр клипов по ней уже, и разностей с непересекающимися
    // клипами меньше
    let clip_boxes: Vec<[f32; 4]> = clips.iter().map(|ring| ring_box(ring)).collect();
    tiled_groups(
        subjects,
        |contour| Vec2::from_array(contour[0]),
        true,
        |indices| {
            let bounds = rings_box(indices.iter().map(|&i| subjects[i].as_slice()));
            let subject = indices.iter().map(|&i| subjects[i].clone()).collect();
            clip_group(subject, clips, &clip_boxes, bounds)
                .into_iter()
                .flatten()
                .collect::<Vec<Vec<[f32; 2]>>>()
        },
    )
    .into_iter()
    .flatten()
    .collect()
}

/// Вычитание `clips` из `subjects`-**фигур** (внешнее кольцо, за ним дыры) —
/// то же разложение по клеткам, что у [`difference_of`], но группировка по
/// клетке — целой фигурой: дыра обязана ехать в клетке своего наружного
/// кольца. Одинокая дыра в чужой клетке под NonZero — заполненная область,
/// то есть препятствие там, где был вырез (остров в реке — дыра внешнего
/// кольца воды, и в клетке самой реки его не было бы). У [`difference_of`]
/// такой проблемы нет: его subjects — плоские свипы без дыр.
///
/// Возвращает фигуры: результаты клеток — своими фигурами (оверлей и
/// `simplify_shape` группируют сами), порядок клеток — по возрастанию ключа.
pub fn difference_of_shapes(
    subjects: &[Vec<Vec<[f32; 2]>>],
    clips: &[Vec<[f32; 2]>],
) -> Vec<Vec<Vec<[f32; 2]>>> {
    if clips.is_empty() {
        return subjects.to_vec();
    }
    if subjects.len() <= TILED_MIN {
        let clips = clips.to_vec();
        let flat: Vec<Vec<[f32; 2]>> = subjects.iter().flatten().cloned().collect();
        return flat.overlay(&clips, OverlayRule::Difference, FillRule::NonZero);
    }

    let clip_boxes: Vec<[f32; 4]> = clips.iter().map(|ring| ring_box(ring)).collect();
    // рамка клетки фигуры — по всем кольцам, наружным и дырам: вырез может
    // задевать только дыру. Плотных клеток не делит: фигура едет целиком
    tiled_groups(
        subjects,
        |shape| Vec2::from_array(shape[0][0]),
        false,
        |indices| {
            let bounds = rings_box(
                indices
                    .iter()
                    .flat_map(|&i| subjects[i].iter().map(|ring| ring.as_slice())),
            );
            let subject = indices
                .iter()
                .flat_map(|&i| subjects[i].iter().cloned())
                .collect();
            clip_group(subject, clips, &clip_boxes, bounds)
        },
    )
    .into_iter()
    .flatten()
    .collect()
}

/// Рамка контура: `[min_x, min_y, max_x, max_y]`.
fn ring_box(ring: &[[f32; 2]]) -> [f32; 4] {
    let mut bounds = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for &[x, y] in ring {
        bounds[0] = bounds[0].min(x);
        bounds[1] = bounds[1].min(y);
        bounds[2] = bounds[2].max(x);
        bounds[3] = bounds[3].max(y);
    }
    bounds
}

/// Рамка набора контуров — рамки каждого ([`ring_box`]), слитые в одну.
fn rings_box<'a>(rings: impl IntoIterator<Item = &'a [[f32; 2]]>) -> [f32; 4] {
    let mut bounds = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for ring in rings {
        let [min_x, min_y, max_x, max_y] = ring_box(ring);
        bounds[0] = bounds[0].min(min_x);
        bounds[1] = bounds[1].min(min_y);
        bounds[2] = bounds[2].max(max_x);
        bounds[3] = bounds[3].max(max_y);
    }
    bounds
}

/// Разность группы с задевающими её рамку клипами; без них — union группы.
fn clip_group(
    subject: Vec<Vec<[f32; 2]>>,
    clips: &[Vec<[f32; 2]>],
    clip_boxes: &[[f32; 4]],
    bounds: [f32; 4],
) -> Vec<Vec<Vec<[f32; 2]>>> {
    let clips: Vec<Vec<[f32; 2]>> = clips
        .iter()
        .zip(clip_boxes)
        .filter(|&(_, &box_bounds)| boxes_touch(box_bounds, bounds))
        .map(|(ring, _)| ring.clone())
        .collect();
    if clips.is_empty() {
        subject.simplify_shape(FillRule::NonZero)
    } else {
        subject.overlay(&clips, OverlayRule::Difference, FillRule::NonZero)
    }
}

/// Пересекаются ли рамки — прикосновение тоже «да»: лишний оверлей дешевле
/// пропущенного выреза.
fn boxes_touch(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

#[cfg(test)]
mod tests;
