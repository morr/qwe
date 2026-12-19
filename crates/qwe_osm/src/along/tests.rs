//! Контракт обхода по дуговой координате.
//!
//! Тут прибиты ровно те его свойства, на которые вызывающие опираются молча:
//! ряд машин и состав на пути идут по возрастающему `at` и ждут, что точка
//! идёт вперёд вместе с ним, а на краях и на дублирующейся вершине место не
//! пропадает.

use super::*;

const EPSILON: f32 = 1e-4;

fn straight() -> Vec<Vec2> {
    vec![Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(10.0, 10.0)]
}

fn assert_close(left: Vec2, right: Vec2, what: &str) {
    assert!(left.distance(right) < EPSILON, "{what}: {left} != {right}");
}

/// Накопленные длины не убывают, начинаются с нуля и кончаются полной длиной.
#[test]
fn the_arclengths_grow_with_the_points() {
    let points = straight();
    let (along, total) = arclengths(&points);
    assert_eq!(along.len(), points.len());
    assert_eq!(along[0], 0.0);
    assert!(along.windows(2).all(|pair| pair[1] >= pair[0]), "{along:?}");
    assert_eq!(*along.last().unwrap(), total);
    assert!((total - 20.0).abs() < EPSILON, "{total}");
}

/// Дублирующаяся вершина добавляет к длине ноль, а не разрывает счёт.
#[test]
fn a_repeated_vertex_adds_no_length() {
    let point = Vec2::new(3.0, 4.0);
    let (along, total) = arclengths(&[Vec2::ZERO, point, point]);
    assert_eq!(along, [0.0, 5.0, 5.0]);
    assert_eq!(total, 5.0);
}

/// На прямой место — это ровно `lerp` между концами.
#[test]
fn a_place_on_a_straight_line_is_a_lerp() {
    let points = [Vec2::ZERO, Vec2::new(10.0, 20.0)];
    let (along, total) = arclengths(&points);
    for step in 0..=10 {
        let share = step as f32 / 10.0;
        let (point, direction) = place_on_path(&points, &along, total * share).unwrap();
        assert_close(point, points[0].lerp(points[1], share), "place");
        assert_close(direction, (points[1] - points[0]).normalize(), "direction");
    }
}

/// Точка идёт вперёд вместе с `at` — на изломе тоже. Сумма пройденного равна
/// полной длине ровно тогда, когда обход нигде не пятится назад: любой откат
/// и возврат дали бы сумму больше.
#[test]
fn a_place_moves_forward_with_the_coordinate() {
    let points = straight();
    let (along, total) = arclengths(&points);
    let mut travelled = 0.0;
    let mut last = points[0];
    for step in 0..=40 {
        let at = total * step as f32 / 40.0;
        let (point, _) = place_on_path(&points, &along, at).unwrap();
        travelled += last.distance(point);
        last = point;
    }
    assert!(
        (travelled - total).abs() < EPSILON,
        "{travelled} != {total}"
    );
    assert_close(last, *points.last().unwrap(), "tail");
}

/// `at = 0` — первая точка ломаной и направление первого звена.
#[test]
fn the_start_of_the_path_is_a_place() {
    let points = straight();
    let (along, _) = arclengths(&points);
    let (point, direction) = place_on_path(&points, &along, 0.0).unwrap();
    assert_close(point, points[0], "place");
    assert_close(direction, Vec2::X, "direction");
}

/// `at = total` — последняя точка и направление последнего звена: шаг вдоль
/// пути упирается в конец ровно, и отказ тут выбрасывал бы крайний объект.
#[test]
fn the_end_of_the_path_is_a_place() {
    let points = straight();
    let (along, total) = arclengths(&points);
    let (point, direction) = place_on_path(&points, &along, total).unwrap();
    assert_close(point, *points.last().unwrap(), "place");
    assert_close(direction, Vec2::Y, "direction");
}

/// Дублирующаяся вершина не съедает место: направление берётся у ближайшего
/// звена с длиной — в середине ломаной у следующего, в хвосте у предыдущего.
#[test]
fn a_repeated_vertex_still_gives_a_place() {
    let middle = Vec2::new(10.0, 0.0);
    let points = [Vec2::ZERO, middle, middle, Vec2::new(10.0, 10.0)];
    let (along, total) = arclengths(&points);
    let (point, direction) = place_on_path(&points, &along, 10.0).unwrap();
    assert_close(point, middle, "place");
    assert_close(direction, Vec2::Y, "direction");

    let tail = Vec2::new(10.0, 10.0);
    let points = [Vec2::ZERO, middle, tail, tail];
    let (along, total_with_tail) = arclengths(&points);
    let (point, direction) = place_on_path(&points, &along, total_with_tail).unwrap();
    assert_close(point, tail, "tail place");
    assert_close(direction, Vec2::Y, "tail direction");
    assert_eq!(total, total_with_tail);
}

/// Направления вовсе нет только у вырожденной ломаной.
#[test]
fn a_path_without_length_has_no_place() {
    let point = Vec2::new(1.0, 2.0);
    let (along, _) = arclengths(&[point, point, point]);
    assert!(place_on_path(&[point, point, point], &along, 0.0).is_none());
    assert!(place_on_path(&[point], &[0.0], 0.0).is_none());
}

/// Ближайшая точка приходит со своей дуговой координатой — по звеньям до неё
/// плюс кусок своего звена; без звеньев искать негде.
#[test]
fn the_nearest_point_carries_its_arclength() {
    let (onto, along) = nearest_on_path(&straight(), Vec2::new(12.0, 3.0)).unwrap();
    assert_close(onto, Vec2::new(10.0, 3.0), "nearest");
    assert!((along - 13.0).abs() < EPSILON, "{along}");
    assert!(nearest_on_path(&[Vec2::ZERO], Vec2::X).is_none());
    assert!(nearest_on_path(&[], Vec2::X).is_none());
}

/// Кусок между длинами дуги держит исходные вершины внутри и интерполирует
/// на границах; отрезок мимо пути даёт пустой кусок.
#[test]
fn a_cut_keeps_the_vertices_inside_and_lerps_its_ends() {
    let piece = cut(&straight(), 5.0, 15.0);
    assert_eq!(piece.len(), 3);
    assert_close(piece[0], Vec2::new(5.0, 0.0), "from");
    assert_close(piece[1], Vec2::new(10.0, 0.0), "corner");
    assert_close(piece[2], Vec2::new(10.0, 5.0), "to");
    assert!(cut(&straight(), 30.0, 40.0).is_empty());
}

/// Дрожание тоньше допуска уходит, концы и вершины `keep` остаются.
#[test]
fn simplify_keeps_the_ends_and_the_anchors() {
    let points: Vec<Vec2> = (0..=10)
        .map(|x| Vec2::new(x as f32, if x % 2 == 0 { 0.0 } else { 0.01 }))
        .collect();
    assert_eq!(simplify(&points, false, 0.1, |_| false), vec![0, 10]);
    assert_eq!(
        simplify(&points, false, 0.1, |index| index == 4),
        vec![0, 4, 10]
    );
    assert_eq!(simplify(&points, false, 0.001, |_| false).len(), 11);
}

/// У кольца последний пролёт замыкается на первую вершину, так что вершина
/// на нём — не конец и уходит, как любая другая.
#[test]
fn simplify_closes_the_ring_through_the_first_vertex() {
    let square = [
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(10.0, 10.0),
        Vec2::new(0.0, 10.0),
        Vec2::new(0.01, 5.0),
    ];
    assert_eq!(simplify(&square, true, 0.1, |_| false), vec![0, 1, 2, 3]);
    assert_eq!(
        simplify(&square, false, 0.1, |_| false),
        vec![0, 1, 2, 3, 4]
    );
}

/// Звено длиной в три потолка не догущается тремя миллионами точек.
#[test]
fn an_endless_link_is_sampled_a_bounded_number_of_times() {
    assert_eq!(steps(f32::INFINITY, 1.0), MAX_SAMPLE_STEPS);
    assert_eq!(steps(f32::NAN, 1.0), 1);
    assert_eq!(steps(0.0, 1.0), 1);
    assert_eq!(steps(1.0, 1.0), 1);
    assert_eq!(steps(1.5, 1.0), 2);
    let endless = vec![Vec2::ZERO, Vec2::new(3.0 * MAX_SAMPLE_STEPS as f32, 0.0)];
    assert_eq!(densify(&endless, 1.0).len(), MAX_SAMPLE_STEPS + 1);
}

/// Счёты, где ноль штатный, держат ноль и тот же потолок.
#[test]
fn ceil_and_floor_counts_keep_zero_and_hit_the_ceiling() {
    assert_eq!(ceil_count(f32::INFINITY, 1.0), MAX_SAMPLE_STEPS);
    assert_eq!(ceil_count(f32::NAN, 1.0), 0);
    assert_eq!(ceil_count(0.0, 1.0), 0);
    assert_eq!(ceil_count(1.5, 1.0), 2);
    assert_eq!(floor_count(f32::INFINITY, 1.0), MAX_SAMPLE_STEPS);
    assert_eq!(floor_count(f32::NAN, 1.0), 0);
    assert_eq!(floor_count(-3.0, 1.0), 0);
    assert_eq!(floor_count(5.9, 6.0), 0);
    assert_eq!(floor_count(6.0, 6.0), 1);
}

/// Ломаная со звеном в бесконечность — битая геометрия: линия кончается на
/// начале звена; догущение ставило на нём до потолка точек `inf`, а `cut`
/// оставлял на нём вершину NaN.
#[test]
fn an_endless_link_ends_the_line_at_its_start() {
    let broken = [
        Vec2::new(0.0, 0.0),
        Vec2::new(60.0, 0.0),
        Vec2::new(f32::INFINITY, 0.0),
    ];
    let whole = [Vec2::ZERO, Vec2::new(60.0, 0.0)];
    assert_eq!(up_to_endless(&broken), &whole[..]);
    assert_eq!(up_to_endless(&broken[..2]), &broken[..2]);
    assert_eq!(up_to_endless(&whole), &whole[..]);
    assert_eq!(densify(&broken, 10.0), densify(&whole, 10.0));
    let single = [Vec2::ZERO, Vec2::new(f32::INFINITY, 0.0)];
    assert_eq!(up_to_endless(&single), &single[..1]);
    assert_eq!(densify(&single, 10.0), vec![Vec2::ZERO]);
    let piece = cut(&broken, 50.0, 70.0);
    assert_eq!(piece.len(), 2);
    assert_close(piece[0], Vec2::new(50.0, 0.0), "начало куска");
    assert_close(piece[1], Vec2::new(60.0, 0.0), "конец куска");
    assert_eq!(cut(&single, 0.0, 70.0), vec![Vec2::ZERO]);
}

/// Ближайшая точка на звене в бесконечность — NaN, и его не перебивает ничьё
/// расстояние: такое звено в поиске не участвует.
#[test]
fn an_endless_link_is_never_the_nearest() {
    let broken = [
        Vec2::new(0.0, 0.0),
        Vec2::new(f32::INFINITY, 0.0),
        Vec2::new(0.0, 10.0),
        Vec2::new(20.0, 10.0),
    ];
    let (onto, _) = nearest_on_path(&broken, Vec2::new(5.0, 3.0)).unwrap();
    assert_eq!(onto, Vec2::new(5.0, 10.0));
    assert!(nearest_on_path(&broken[..2], Vec2::new(5.0, 3.0)).is_none());
}
