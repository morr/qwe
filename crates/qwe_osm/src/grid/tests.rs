//! Равномерная сетка-индекс.
//!
//! До этого модуля правило вставки и правило детерминизма жили в свободных
//! функциях `model.rs`, а шесть из семи самодельных копий цикла не
//! проверял никто: ошибка на границе ячеек читалась как пропавший объект на
//! скриншоте.

use super::*;

/// Сетка с шагом 10 м и значением, занимающим ровно одну ячейку.
fn one_cell() -> Grid<usize> {
    let mut grid = Grid::new(10.0);
    let at = Vec2::new(5.0, 5.0);
    grid.insert(at, at, 7);
    grid
}

#[test]
fn a_value_is_found_from_anywhere_in_its_cell() {
    let grid = one_cell();
    for point in [
        Vec2::new(0.0, 0.0),
        Vec2::new(9.9, 9.9),
        Vec2::new(5.0, 5.0),
    ] {
        assert_eq!(grid.at(point), [7], "{point}");
    }
    assert!(grid.at(Vec2::new(10.0, 5.0)).is_empty());
    assert!(grid.at(Vec2::new(-0.1, 5.0)).is_empty());
}

/// Отрицательные координаты — не край карты, а обычное место: ячейка берётся
/// через `floor`, а не через усечение к нулю, иначе −0.5 и +0.5 попали бы в
/// одну ячейку и всё левее и ниже нуля слиплось бы.
#[test]
fn cells_do_not_fold_around_zero() {
    let grid = Grid::<usize>::new(10.0);
    assert_eq!(grid.cell_of(Vec2::new(-0.5, -0.5)), IVec2::new(-1, -1));
    assert_eq!(grid.cell_of(Vec2::new(0.5, 0.5)), IVec2::ZERO);
    assert_eq!(grid.cell_of(Vec2::new(-10.0, -10.0)), IVec2::new(-1, -1));
    assert_eq!(grid.cell_of(Vec2::new(-10.1, -10.1)), IVec2::new(-2, -2));
}

/// Рамка на полмиллиарда метров — сломанная геометрия выше по течению (так
/// выглядел шип оси в Москве СВ). Её вставка пропускается сразу, а не
/// раскладывается по миллиардам ячеек, и сетка остаётся рабочей.
#[test]
fn a_box_from_broken_geometry_is_skipped_not_spread() {
    let mut grid = Grid::new(32.0);
    grid.insert_segment(
        Vec2::new(1217.4532, 3606.2524),
        Vec2::new(498_910_430.0, 471_304_700.0),
        0.0,
        1,
    );
    assert!(grid.cells.is_empty());
    grid.insert(Vec2::new(5.0, 5.0), Vec2::new(5.0, 5.0), 2);
    assert_eq!(grid.at(Vec2::new(5.0, 5.0)), [2]);
}

/// Рамка во весь диапазон `i32` по обеим осям. `as_ivec2` насыщает концы до
/// `i32::MIN` / `i32::MAX`, сторона такой рамки — 2^32 ячеек, а произведение
/// двух сторон в `i64` не помещается (2^64): обычное умножение оборачивало его
/// в ноль, рамка проходила мимо лимита как «ноль ячеек», и двойной цикл
/// раскладывал одно значение по 2^64 ячеек — без предела в release и с паникой
/// переполнения в отладочной сборке.
#[test]
fn a_box_across_the_whole_cell_range_is_skipped_not_walked() {
    let mut grid = Grid::new(1.0);
    // обе стороны насыщены: 2^32 × 2^32 = 2^64 — оборачивалось в ноль
    grid.insert(Vec2::splat(-8.0e9), Vec2::splat(8.0e9), 1);
    // x насыщен с двух концов, y — снизу −1, сверху насыщен: 2^32 × 2^31 = 2^63
    // — оборачивалось в отрицательное
    grid.insert(Vec2::new(-8.0e9, -0.5), Vec2::new(8.0e9, 8.0e9), 2);
    assert!(grid.cells.is_empty());
    grid.insert(Vec2::new(5.0, 5.0), Vec2::new(5.0, 5.0), 3);
    assert_eq!(grid.at(Vec2::new(5.0, 5.0)), [3]);
}

/// Главный инвариант: значение лежит во **всех** задетых ячейках, поэтому
/// спрашивающему хватает одной — своей.
#[test]
fn a_value_lands_in_every_cell_its_box_touches() {
    let mut grid = Grid::new(10.0);
    grid.insert(Vec2::new(5.0, 5.0), Vec2::new(25.0, 15.0), 1);

    // рамка задевает 3 × 2 ячейки, и в каждой значение видно
    for x in 0..3 {
        for y in 0..2 {
            let point = Vec2::new(x as f32 * 10.0 + 1.0, y as f32 * 10.0 + 1.0);
            assert_eq!(grid.at(point), [1], "{point}");
        }
    }
    assert!(grid.at(Vec2::new(31.0, 1.0)).is_empty());
    assert!(grid.at(Vec2::new(1.0, 21.0)).is_empty());
}

/// Рамка звена ломаной — то же правило вставки, только рамку считает сетка:
/// направление звена на неё не влияет, и `pad` раздувает её на радиус, в
/// котором значению есть дело до точки.
#[test]
fn a_segment_lands_in_every_cell_its_padded_box_touches() {
    let mut grid = Grid::new(10.0);
    // звено идёт справа налево — рамка обязана выйти той же
    grid.insert_segment(Vec2::new(25.0, 5.0), Vec2::new(5.0, 5.0), 4.0, 1);

    // рамка (1, 1)–(29, 9) задевает три ячейки по x и одну по y
    for x in 0..3 {
        let point = Vec2::new(x as f32 * 10.0 + 5.0, 5.0);
        assert_eq!(grid.at(point), [1], "{point}");
    }
    assert!(grid.at(Vec2::new(35.0, 5.0)).is_empty());
    assert!(grid.at(Vec2::new(5.0, 15.0)).is_empty());
}

/// Нулевой `pad` — не особый случай: рамка тогда ровно та же, что у `insert`
/// по концам звена. Так вставляют те, у кого радиус знает запрос, а не
/// значение (`water.rs`, `RoadIndex`, тротуарная сетка парса).
#[test]
fn a_segment_with_no_pad_is_the_bare_box_of_its_ends() {
    let (from, to) = (Vec2::new(25.0, 15.0), Vec2::new(5.0, 5.0));
    let mut padded = Grid::new(10.0);
    padded.insert_segment(from, to, 0.0, 1);
    let mut bare = Grid::new(10.0);
    bare.insert(from.min(to), from.max(to), 1);

    for x in 0..4 {
        for y in 0..3 {
            let point = Vec2::new(x as f32 * 10.0 + 5.0, y as f32 * 10.0 + 5.0);
            assert_eq!(padded.at(point), bare.at(point), "{point}");
        }
    }
}

/// Ответ по рамке — отсортирован и без повторов: значение лежит в нескольких
/// ячейках сразу, а порядок обхода `HashMap` наружу протечь не должен.
#[test]
fn a_box_query_answers_sorted_and_once() {
    let mut grid = Grid::new(10.0);
    // каждое значение занимает несколько ячеек и кладётся в порядке, обратном
    // тому, в котором ожидается ответ
    for value in [30, 20, 10] {
        grid.insert(Vec2::new(5.0, 5.0), Vec2::new(25.0, 25.0), value);
    }
    assert_eq!(grid.near(Vec2::ZERO, Vec2::splat(30.0)), [10, 20, 30]);
    assert!(grid.near(Vec2::splat(100.0), Vec2::splat(110.0)).is_empty());
}

/// А `near_each` отдаёт то же самое **как есть**: значение из трёх задетых
/// ячеек придёт трижды. Порядок при этом определён — по возрастанию ячеек, —
/// так что и он не зависит от обхода `HashMap`.
#[test]
fn the_raw_query_repeats_a_value_once_per_cell() {
    let mut grid = Grid::new(10.0);
    grid.insert(Vec2::new(5.0, 5.0), Vec2::new(25.0, 5.0), 1);

    let raw: Vec<usize> = grid
        .near_each(Vec2::ZERO, Vec2::new(30.0, 5.0))
        .copied()
        .collect();
    assert_eq!(raw, [1, 1, 1], "три задетые ячейки — три ответа");
    assert_eq!(grid.near(Vec2::ZERO, Vec2::new(30.0, 5.0)), [1]);
}

/// И порядок этого сырого ответа — часть договора, а не то, что получилось:
/// ячейки обходятся по возрастанию x, затем y. Значения кладутся в обратном
/// порядке, каждое в свою ячейку, так что ответ мог бы прийти любым — и если
/// бы он зависел от обхода `HashMap`, меш по нему собирался бы каждый запуск
/// по-своему.
#[test]
fn the_raw_query_walks_cells_in_order() {
    let mut grid = Grid::new(10.0);
    // (1, 1) → 4, (1, 0) → 3, (0, 1) → 2, (0, 0) → 1
    for (value, at) in [
        (4, Vec2::new(15.0, 15.0)),
        (3, Vec2::new(15.0, 5.0)),
        (2, Vec2::new(5.0, 15.0)),
        (1, Vec2::new(5.0, 5.0)),
    ] {
        grid.insert(at, at, value);
    }

    let raw: Vec<usize> = grid
        .near_each(Vec2::ZERO, Vec2::splat(19.0))
        .copied()
        .collect();
    assert_eq!(raw, [1, 2, 3, 4]);
}

/// Пары — перебор кандидатов внутри ячейки, и он тоже отсортирован: по ним
/// сшиваются ленты гаражей и сравниваются дома, и порядок решать не должен.
///
/// Значения кладутся **не** по возрастанию нарочно: пара обязана прийти
/// упорядоченной внутри себя, иначе те же двое из двух разных ячеек дали бы
/// `(a, b)` и `(b, a)`, и `dedup` их не склеил бы.
#[test]
fn pairs_are_taken_inside_a_cell_sorted_and_once() {
    let mut grid = Grid::new(10.0);
    let at = Vec2::new(5.0, 5.0);
    for value in [2, 1, 3] {
        grid.insert(at, at, value);
    }
    // сосед в другой ячейке в пары не попадает
    let apart = Vec2::new(15.0, 5.0);
    grid.insert(apart, apart, 9);

    assert_eq!(grid.pairs(), [(1, 2), (1, 3), (2, 3)]);
}

/// Значение, лежащее в двух общих ячейках, даёт одну пару, а не две.
#[test]
fn a_pair_sharing_two_cells_is_reported_once() {
    let mut grid = Grid::new(10.0);
    for value in [1, 2] {
        grid.insert(Vec2::new(5.0, 5.0), Vec2::new(15.0, 5.0), value);
    }
    assert_eq!(grid.pairs(), [(1, 2)]);
}

/// Пары из плотной рамки — тот же набор, что у [`Grid::pairs`], с теми же
/// повторами: трое в двух общих ячейках дают шесть пар, а не три.
#[test]
fn frame_pairs_give_the_pairs_of_pairs_with_the_same_repeats() {
    let far = Vec2::new(45.0, 5.0);
    let boxes = [
        (Vec2::new(5.0, 5.0), Vec2::new(15.0, 5.0), 2),
        (Vec2::new(5.0, 5.0), Vec2::new(15.0, 5.0), 1),
        (Vec2::new(5.0, 5.0), Vec2::new(15.0, 5.0), 3),
        (far, far, 9),
    ];
    let mut grid = Grid::new(10.0);
    for &(min, max, value) in &boxes {
        grid.insert(min, max, value);
    }
    let frame = FrameGrid::from_boxes(10.0, boxes);

    let mut visited = Vec::new();
    frame.for_each_pair(|a, b| visited.push((a.min(b), a.max(b))));
    assert_eq!(visited.len(), 6);
    visited.sort_unstable();
    visited.dedup();
    assert_eq!(visited, [(1, 2), (1, 3), (2, 3)]);
    assert_eq!(visited, grid.pairs());
}

/// Порядок пар фиксирован и от хеша не зависит: клетки — по строкам (`x`
/// первым), внутри клетки — по порядку вставки, а не по значению.
#[test]
fn frame_pairs_walk_the_frame_in_rows_and_the_cell_in_insertion_order() {
    let (a, b) = (Vec2::new(5.0, 5.0), Vec2::new(15.0, 5.0));
    let (c, d) = (Vec2::new(5.0, 15.0), Vec2::new(15.0, 15.0));
    // 6 и 5 лежат в обеих ячейках нижней строки, 6 вставлен раньше; 4 вставлен
    // раньше 2, хотя значение у него больше
    let frame = FrameGrid::from_boxes(
        10.0,
        [
            (d, d, 4),
            (b, b, 3),
            (c, d, 2),
            (a, a, 1),
            (a, b, 6),
            (a, b, 5),
        ],
    );
    let mut visited = Vec::new();
    frame.for_each_pair(|x, y| visited.push((x, y)));
    assert_eq!(
        visited,
        [(1, 6), (1, 5), (6, 5), (3, 6), (3, 5), (6, 5), (4, 2)]
    );
}

/// Рамка шире [`MAX_FRAME_CELLS`] не раскладывается в массив (миллиарды
/// ячеек), пустой вход — та же ветка: сетка остаётся хеш-сеткой и отвечает те
/// же пары.
#[test]
fn a_frame_over_the_cap_keeps_the_hash_cells() {
    let (a, far) = (Vec2::new(0.5, 0.5), Vec2::new(1.0e9, 1.0e9));
    let frame = FrameGrid::from_boxes(1.0, [(a, a, 1), (a, a, 2), (far, far, 3)]);
    assert!(matches!(frame.cells, FrameCells::Hash(_)));
    let mut visited = Vec::new();
    frame.for_each_pair(|x, y| visited.push((x.min(y), x.max(y))));
    assert_eq!(visited, [(1, 2)]);
    let none: [(Vec2, Vec2, usize); 0] = [];
    assert!(matches!(
        FrameGrid::from_boxes(1.0, none).cells,
        FrameCells::Hash(_)
    ));
}

/// Битая рамка пропускается тем же правилом, что у [`Grid::insert`], и рамку
/// не растягивает: остальные пары на месте, сетка плотная.
#[test]
fn a_broken_box_is_skipped_and_stays_out_of_the_frame() {
    let (a, huge) = (Vec2::new(5.0, 5.0), Vec2::new(1.0e5, 1.0e5));
    let frame = FrameGrid::from_boxes(10.0, [(a, a, 1), (-huge, huge, 2), (a, a, 3)]);
    assert!(matches!(frame.cells, FrameCells::Packed { .. }));
    let mut visited = Vec::new();
    frame.for_each_pair(|x, y| visited.push((x.min(y), x.max(y))));
    assert_eq!(visited, [(1, 3)]);
}

/// Перевёрнутая рамка — угол `min` выше `max` по оси — та же «не из этого
/// мира». В хеш-сетке она и раньше не вставлялась (пустой диапазон), но в
/// плотной рамке без прямых рамок её отрицательная сторона проходила проверку
/// лимита как отрицательное число: `starts` заказывался размером 2^64 — паника
/// вместо хеш-сетки.
#[test]
fn an_inverted_box_is_refused_by_both_layouts() {
    let (a, b) = (Vec2::new(5.0, 5.0), Vec2::new(45.0, 5.0));
    let mut grid = Grid::new(10.0);
    grid.insert(b, a, 1);
    assert!(grid.cells.is_empty());

    // одна перевёрнутая рамка: стороны −3 × 1 — рамка остаётся хеш-сеткой
    let frame = FrameGrid::from_boxes(10.0, [(b, a, 1usize)]);
    assert!(matches!(frame.cells, FrameCells::Hash(_)));

    // среди прямых рамок перевёрнутая рамку не растягивает
    let frame = FrameGrid::from_boxes(10.0, [(b, a, 1), (a, a, 2), (a, a, 3)]);
    assert!(matches!(frame.cells, FrameCells::Packed { .. }));
    let mut visited = Vec::new();
    frame.for_each_pair(|x, y| visited.push((x.min(y), x.max(y))));
    assert_eq!(visited, [(2, 3)]);
}

#[test]
fn an_empty_grid_answers_nothing() {
    let grid = Grid::<usize>::new(10.0);
    assert!(grid.at(Vec2::ZERO).is_empty());
    assert!(grid.near(Vec2::ZERO, Vec2::splat(100.0)).is_empty());
    assert!(
        grid.near_each(Vec2::ZERO, Vec2::splat(100.0))
            .next()
            .is_none()
    );
    assert!(grid.pairs().is_empty());
}

/// Рамка **одной точки** — `point ± reach` с конечным `reach` — не ждёт, какой бы ни
/// была точка: обе её границы происходят из одного не-конечного числа. `+inf` насыщает
/// обе до `i32::MAX`, `-inf` — до `i32::MIN` (одна пустая клетка), `NaN` обеим даёт
/// ноль — клетка (0, 0), где спрашивается начало мира. Ждёт только рамка-габарит, у
/// которой один угол конечен, а другой нет. Первые три проверки — про сам каст: если
/// он изменится, пин упадёт раньше любого обхода и не повиснет.
#[test]
fn a_point_outside_the_numbers_sits_in_one_cell() {
    let grid = Grid::<usize>::new(10.0);
    assert_eq!(grid.cell_of(Vec2::INFINITY), IVec2::MAX);
    assert_eq!(grid.cell_of(Vec2::NEG_INFINITY), IVec2::MIN);
    assert_eq!(grid.cell_of(Vec2::NAN), IVec2::ZERO);
    let grid = one_cell();
    let reach = Vec2::splat(2.0);
    for point in [Vec2::INFINITY, Vec2::NEG_INFINITY] {
        assert!(
            grid.near(point - reach, point + reach).is_empty(),
            "{point}"
        );
    }
    // NaN — обе границы в клетке (0, 0): значение `one_cell` найдено
    assert_eq!(grid.near(Vec2::NAN - reach, Vec2::NAN + reach), [7]);
}
