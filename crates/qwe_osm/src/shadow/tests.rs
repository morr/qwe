//! Общие правила тени.
//!
//! Солнце — процессная глобаль, а тесты идут параллельными потоками в одном
//! процессе, поэтому каждый берёт гард `default_sun()` / `sun_at()`
//! (`crate::sun`). Это и есть записанная цена того, что свет глобаль, а не
//! аргумент.

use super::*;
use bevy_platform::collections::HashMap;

use crate::sun::{default_sun, sun_at};

/// Длина тени — котангенс высоты солнца, и она общая для всех слоёв: у дома,
/// забора и вагона один множитель на метр высоты.
#[test]
fn the_length_is_the_cotangent_of_the_sun() {
    let _sun = default_sun();
    // дефолт — 59°, котангенс ≈ 0.6
    assert!((length(10.0) - 6.0).abs() < 0.05, "{}", length(10.0));
    assert!(
        (length(20.0) - 2.0 * length(10.0)).abs() < 1e-3,
        "не линейна"
    );
    assert_eq!(length(0.0), 0.0);
}

/// Низкое солнце удлиняет тень всем сразу — ровно то свойство, из-за которого
/// длина, написанная мимо этого модуля, верна на дефолте и неверна на концах
/// ползунка.
#[test]
fn a_lower_sun_lengthens_every_shadow() {
    let high = {
        let _sun = sun_at(300.0, 59.0);
        length(10.0)
    };
    let low = {
        let _sun = sun_at(300.0, 15.0);
        length(10.0)
    };
    // `cot 15° / cot 59°` ≈ 6.2
    assert!(low > high * 6.0 && low < high * 6.5, "{high} -> {low}");
}

/// Сдвиг — та же длина, но вектором по свету, то есть **от** солнца, и модуль
/// азимута он держит.
#[test]
fn the_offset_points_away_from_the_sun() {
    for azimuth in [0.0, 90.0, 300.0] {
        let _sun = sun_at(azimuth, 59.0);
        let shift = offset(10.0);
        assert!((shift.length() - length(10.0)).abs() < 1e-3, "{azimuth}");
        assert!(
            shift.normalize().dot(crate::sun::shadow_dir()) > 0.999,
            "{azimuth}: сдвиг не по свету"
        );
    }
}

/// Коридор длины, общий домам и цилиндрам: при дефолтном солнце сарай
/// получает свой минимум, башня — свой максимум, а пятиэтажка — ровно свою
/// тень, без зажима.
#[test]
fn the_house_corridor_keeps_a_shed_seen_and_a_tower_bounded() {
    let _sun = default_sun();
    assert!(
        (clamped_length(1.0) - 3.0).abs() < 1e-3,
        "{}",
        clamped_length(1.0)
    );
    assert!((clamped_length(15.0) - length(15.0)).abs() < 1e-4);
    assert!(
        (clamped_length(120.0) - 45.0).abs() < 1e-3,
        "{}",
        clamped_length(120.0)
    );
}

/// Коридор едет за солнцем вместе с длиной: на низком солнце минимум
/// вырастает во столько же раз, а шестидесятиметровая труба уже не упирается
/// в неподвижные сорок пять метров.
#[test]
fn the_house_corridor_rides_the_sun() {
    let _sun = sun_at(crate::sun::SUN_AZIMUTH_DEFAULT, 15.0);
    let stretch = crate::sun::sun_stretch();
    assert!((clamped_length(1.0) - 3.0 * stretch).abs() < 1e-2);
    let wanted = length(60.0);
    assert!(wanted > 45.0, "{wanted}");
    assert!(
        (clamped_length(60.0) - wanted).abs() < 1e-3,
        "{}",
        clamped_length(60.0)
    );
}

/// Полутень: ноль там, где тень встречает предмет, полная ширина на дальнем
/// краю, и рост между ними. Это то правило, что жило тремя копиями.
#[test]
fn the_penumbra_is_zero_at_the_contact_and_full_at_the_far_edge() {
    let _sun = default_sun();
    let light = crate::sun::shadow_dir();

    assert!(
        (penumbra(light) - 1.0).abs() < 1e-3,
        "дальний край не полный"
    );
    assert_eq!(penumbra(-light), 0.0, "у контакта кайма не нулевая");
    // поперёк света кайма уже нулевая: доля — проекция на свет, а не доля угла,
    // и рост от нуля к единице идёт по той половине круга, что смотрит по свету
    let across = light.perp();
    assert!(penumbra(across).abs() < 1e-3);
    // и ничего отрицательного: ширина каймы — доля, а не знак
    for step in 0..16 {
        let angle = step as f32 * std::f32::consts::TAU / 16.0;
        assert!(penumbra(Vec2::from_angle(angle)) >= 0.0);
    }
}

/// Объединение снимает двойную темноту: два наложившихся квадрата дают одну
/// фигуру, а не две залитые поверх друг друга.
#[test]
fn overlapping_sweeps_are_unioned_into_one_body() {
    let _sun = default_sun();
    let square = |at: Vec2, half: f32| -> Vec<[f32; 2]> {
        vec![
            (at + Vec2::new(-half, -half)).to_array(),
            (at + Vec2::new(half, -half)).to_array(),
            (at + Vec2::new(half, half)).to_array(),
            (at + Vec2::new(-half, half)).to_array(),
        ]
    };

    let mut apart = MeshBuilder::default();
    push_union(
        &mut apart,
        &[square(Vec2::ZERO, 5.0), square(Vec2::new(100.0, 0.0), 5.0)],
        1.0,
    );
    let mut overlapping = MeshBuilder::default();
    push_union(
        &mut overlapping,
        &[square(Vec2::ZERO, 5.0), square(Vec2::new(5.0, 0.0), 5.0)],
        1.0,
    );

    assert!(!apart.is_empty());
    assert!(
        overlapping.vertex_count() < apart.vertex_count(),
        "перекрытие не слилось: {} против {}",
        overlapping.vertex_count(),
        apart.vertex_count()
    );
}

/// Настил идёт заданиями по несколько фигур, и порядок вершин от размера
/// задания не зависит: вход шире одного задания даёт тот же меш, что и этот
/// же вход, настелленный кусками не больше задания и дописанный по порядку.
#[test]
fn the_fill_and_band_order_does_not_depend_on_the_job_size() {
    let _sun = default_sun();
    let square = |at: Vec2, half: f32| -> Vec<[f32; 2]> {
        vec![
            (at + Vec2::new(-half, -half)).to_array(),
            (at + Vec2::new(half, -half)).to_array(),
            (at + Vec2::new(half, half)).to_array(),
            (at + Vec2::new(-half, half)).to_array(),
        ]
    };
    // три задания с неполным хвостом
    let contours: Vec<_> = (0..80)
        .map(|index| square(Vec2::new(100.0 * index as f32, 0.0), 5.0))
        .collect();

    let mut whole = MeshBuilder::default();
    push_union(&mut whole, &contours, 1.0);

    let mut piecewise = MeshBuilder::default();
    for piece in contours.chunks(MESH_CHUNK) {
        let mut part = MeshBuilder::default();
        push_union(&mut part, piece, 1.0);
        piecewise.append(&part);
    }

    assert_eq!(whole.vertex_count(), piecewise.vertex_count());
    assert_eq!(whole.positions_for_test(), piecewise.positions_for_test());
    assert_eq!(whole.colors_for_test(), piecewise.colors_for_test());
}

/// Пустой список свипов — пустой меш, а не фигура нулевой площади: слой без
/// теней (выключенный, за порогом зума) проходит через ту же дверь.
#[test]
fn nothing_to_cast_draws_nothing() {
    let _sun = default_sun();
    let mut builder = MeshBuilder::default();
    push_union(&mut builder, &[], 1.0);
    assert!(builder.is_empty());
}

/// Тайловый union (вход выше порога) сшивает цепочку перекрывающихся свипов
/// в одну полосу — и два прогона по одному входу дают один и тот же меш:
/// группировка по клеткам детерминирована, порядок клеток — ключом, а не
/// хешем.
#[test]
fn the_tiled_union_merges_into_one_body_and_is_deterministic() {
    let _sun = default_sun();
    let square = |at: Vec2, half: f32| -> Vec<[f32; 2]> {
        vec![
            (at + Vec2::new(-half, -half)).to_array(),
            (at + Vec2::new(half, -half)).to_array(),
            (at + Vec2::new(half, half)).to_array(),
            (at + Vec2::new(-half, half)).to_array(),
        ]
    };
    // цепочка из 600 перекрывающихся квадратов — вход выше `TILED_MIN`,
    // объединение идёт тайлами; соседние квадраты налегают на 2 м
    let contours: Vec<Vec<[f32; 2]>> = (0..600)
        .map(|step| square(Vec2::new(step as f32 * 8.0, 0.0), 5.0))
        .collect();

    let mut first = MeshBuilder::default();
    push_union(&mut first, &contours, 1.0);
    let mut second = MeshBuilder::default();
    push_union(&mut second, &contours, 1.0);
    assert_eq!(
        first.colored_triangles_for_test().collect::<Vec<_>>(),
        second.colored_triangles_for_test().collect::<Vec<_>>(),
        "тайловый union недетерминирован"
    );
    assert!(!first.is_empty());

    // вся цепочка слилась в одну полосу: концы и стыки покрыты, в стороне —
    // ничего
    assert!(first.covers_for_test(Vec2::ZERO));
    assert!(first.covers_for_test(Vec2::new(599.0 * 8.0, 0.0)));
    assert!(first.covers_for_test(Vec2::new(4.0, 0.0)));
    assert!(!first.covers_for_test(Vec2::new(300.0, 100.0)));
}

/// Плотная группа делится на квадранты: листьев много, каждый — не больше
/// `DENSE_MIN`; вырожденный вход (все первые точки в одном квадранте на
/// каждой глубине) доходит до дна решётки и режется там по счёту — тоже
/// долями не больше порога.
#[test]
fn a_dense_group_splits_into_quadrants() {
    let square_at = |at: Vec2| -> Vec<[f32; 2]> {
        vec![
            (at + Vec2::new(-1.0, -1.0)).to_array(),
            (at + Vec2::new(1.0, -1.0)).to_array(),
            (at + Vec2::new(1.0, 1.0)).to_array(),
            (at + Vec2::new(-1.0, 1.0)).to_array(),
        ]
    };
    // сетка 30×25 с шагом 6 м: 750 контуров в одной клетке, гребёнка
    // квадрантов делит её уже на первом уровне
    let cluster: Vec<Vec<[f32; 2]>> = (0..30)
        .flat_map(|x| (0..25).map(move |y| square_at(Vec2::new(x as f32 * 6.0, y as f32 * 6.0))))
        .collect();
    let leaves = split_dense(cluster, |contour| Vec2::from_array(contour[0]));
    assert!(leaves.len() > 1, "плотная группа не разделилась");
    assert!(leaves.iter().all(|leaf| leaf.len() <= DENSE_MIN));
    assert_eq!(leaves.iter().map(Vec::len).sum::<usize>(), 750);

    // все первые точки в одном квадранте на каждой глубине: деление доходит
    // до дна решётки и режет кучу по счёту, не зацикливаясь: доли ровные,
    // каждая не больше порога, ничего не теряется
    let pile: Vec<Vec<[f32; 2]>> = (0..DENSE_MIN + 10)
        .map(|step| square_at(Vec2::new(step as f32 * 0.001, step as f32 * 0.001)))
        .collect();
    let leaves = split_dense(pile, |contour| Vec2::from_array(contour[0]));
    assert_eq!(
        leaves.iter().map(Vec::len).collect::<Vec<_>>(),
        vec![(DENSE_MIN + 10).div_ceil(2); 2],
        "куча на дне решётки не разрезана по счёту"
    );

    // первые точки этой кучи лежат в двух квадрантах (отрицательные до
    // шага 500): решётка делит её на 500 и 368, дно режет каждую пополам
    let pile: Vec<Vec<[f32; 2]>> = (0..3 * DENSE_MIN + 100)
        .map(|step| square_at(Vec2::new(step as f32 * 0.002, step as f32 * 0.002)))
        .collect();
    let leaves = split_dense(pile, |contour| Vec2::from_array(contour[0]));
    assert_eq!(
        leaves.iter().map(Vec::len).collect::<Vec<_>>(),
        vec![250, 250, 184, 184],
        "две кучи на дне решётки не разрезаны по счёту"
    );
}

/// Дроблёная плотная клетка сливает тот же набор, что и недроблёная:
/// покрытие совпадает, два прогона дроблёного пути дают одно и то же, а
/// вход без плотных клеток дробление не меняет вовсе — группировка и
/// порядок те же, на которых сидит полимеш.
#[test]
fn the_dense_split_unions_the_same_set_and_stays_deterministic() {
    let _sun = default_sun();
    let square = |at: Vec2, half: f32| -> Vec<[f32; 2]> {
        vec![
            (at + Vec2::new(-half, -half)).to_array(),
            (at + Vec2::new(half, -half)).to_array(),
            (at + Vec2::new(half, half)).to_array(),
            (at + Vec2::new(-half, half)).to_array(),
        ]
    };
    // 750 налегающих квадратов (шаг 6 м при размере 10 м) в одной клетке
    let cluster: Vec<Vec<[f32; 2]>> = (0..30)
        .flat_map(|x| (0..25).map(move |y| square(Vec2::new(x as f32 * 6.0, y as f32 * 6.0), 5.0)))
        .collect();

    let mesh_of = |shapes: &[Vec<Vec<[f32; 2]>>]| {
        let mut builder = MeshBuilder::default();
        for shape in shapes {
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
            builder.push_polygon(&outer, &holes, SHADOW_COLOR.to_linear());
        }
        builder
    };
    let whole = mesh_of(&union_of(&cluster));
    let split = mesh_of(&union_of_dense(&cluster));
    // и внутри кластера, и на его пустой окраине покрытие одно
    for point in [
        Vec2::new(3.0, 3.0),
        Vec2::new(87.0, 72.0),
        Vec2::new(174.0, 144.0),
    ] {
        assert_eq!(
            whole.covers_for_test(point),
            split.covers_for_test(point),
            "{point}: покрытие разошлось"
        );
    }
    assert!(!whole.covers_for_test(Vec2::new(300.0, 300.0)));
    assert!(!split.covers_for_test(Vec2::new(300.0, 300.0)));

    assert_eq!(
        union_of_dense(&cluster),
        union_of_dense(&cluster),
        "дроблёный union недетерминирован"
    );

    // без плотных клеток дробление не меняет путь: группировка по клеткам и
    // порядок клеток те же, объединение и его результат байт в байт
    let spread: Vec<Vec<[f32; 2]>> = (0..600)
        .map(|step| square(Vec2::new(step as f32 * 8.0, 0.0), 5.0))
        .collect();
    assert_eq!(union_of(&spread), union_of_dense(&spread));
}

/// Разность выше порога с кучей на дне решётки — то же множество, что у
/// однопроходного оверлея: лист — подмножество свипов, дыра от клипа,
/// задевшего обе доли, гасится суммой витков NonZero. Париж (№176) — такая
/// куча: 81 живая изгородь, ~1.9 тыс. свипов в клетке 32 м.
#[test]
fn a_lattice_floor_pile_subtracts_the_same_set_as_one_pass() {
    let _sun = default_sun();
    let square = |at: Vec2, half: f32| -> Vec<[f32; 2]> {
        vec![
            (at + Vec2::new(-half, -half)).to_array(),
            (at + Vec2::new(half, -half)).to_array(),
            (at + Vec2::new(half, half)).to_array(),
            (at + Vec2::new(-half, half)).to_array(),
        ]
    };
    // 700 налегающих квадратов «ёлочкой» из двух половин (x ≈ 2..16 и 16..30):
    // все первые точки — в одной клетке 32 м, обе половины — в каждой доле
    let subjects: Vec<Vec<[f32; 2]>> = (0..700)
        .map(|index| {
            let along = (index % 2) as f32 * 14.0 + (index / 2) as f32 * 0.04;
            square(Vec2::new(2.0 + along, 2.0), 0.6)
        })
        .collect();
    // настил внутри полосы, там, где обе доли её перекрывают, и настил в стороне
    let clips = vec![
        square(Vec2::new(16.0, 2.0), 0.4),
        square(Vec2::new(200.0, 200.0), 3.0),
    ];
    let tiled = difference_of(&subjects, &clips);
    assert_eq!(
        tiled,
        difference_of(&subjects, &clips),
        "дроблёная разность недетерминирована"
    );
    // однопроходная разность — то, что считает малый вход `difference_of`
    let single: Vec<Vec<[f32; 2]>> = subjects
        .to_vec()
        .overlay(&clips, OverlayRule::Difference, FillRule::NonZero)
        .into_iter()
        .flatten()
        .collect();
    // покрытая площадь после финального union: наружное кольцо минус дыры
    let ring_area = |ring: &Vec<[f32; 2]>| -> f32 {
        let points: Vec<Vec2> = ring.iter().map(|&point| Vec2::from_array(point)).collect();
        let twice: f32 = points
            .windows(2)
            .map(|pair| pair[0].x * pair[1].y - pair[1].x * pair[0].y)
            .sum();
        (twice * 0.5).abs()
    };
    let covered = |rings: &[Vec<[f32; 2]>]| -> f32 {
        union_of_dense(rings)
            .iter()
            .map(|shape| ring_area(&shape[0]) - shape[1..].iter().map(ring_area).sum::<f32>())
            .sum()
    };
    // дыра 0.64 м² против полосы ~35 м²: залитая или потерянная дыра — 1.8 %
    let (whole, split) = (covered(&single), covered(&tiled));
    assert!(
        (whole - split).abs() <= whole * 1e-3,
        "{whole} против {split}"
    );
    let mut pile = MeshBuilder::default();
    push_union(&mut pile, &tiled, 1.0);
    assert!(pile.covers_for_test(Vec2::new(3.0, 2.0)));
    assert!(pile.covers_for_test(Vec2::new(28.5, 2.0)));
    assert!(!pile.covers_for_test(Vec2::new(16.0, 6.0)));
    assert!(!pile.covers_for_test(Vec2::new(200.0, 200.0)));
}

/// Квадрат с центром `at` и полустороной `half`.
fn square_ring(at: Vec2, half: f32) -> Vec<[f32; 2]> {
    vec![
        (at + Vec2::new(-half, -half)).to_array(),
        (at + Vec2::new(half, -half)).to_array(),
        (at + Vec2::new(half, half)).to_array(),
        (at + Vec2::new(-half, half)).to_array(),
    ]
}

/// Вход, идущий тайловым путём по-настоящему — 2050 свипов: цепочка 600
/// налегающих квадратов через 20 клеток, плотная клетка — сетка 30×25 (750),
/// куча на дне решётки (700 первых точек в одной клетке 32 м, в одном
/// квадранте на каждой глубине — дно режет по счёту). Порога жёсткие, их дают
/// генераторы: больше `TILED_MIN` свипов, клетка с больше `DENSE_MIN` первых
/// точек.
fn tiled_fixture() -> (Vec<Vec<[f32; 2]>>, Vec<Vec<[f32; 2]>>) {
    let mut subjects: Vec<Vec<[f32; 2]>> = (0..600)
        .map(|step| square_ring(Vec2::new(step as f32 * 8.0, 0.0), 5.0))
        .collect();
    subjects.extend((0..30).flat_map(|x| {
        (0..25).map(move |y| {
            square_ring(
                Vec2::new(1084.0 + x as f32 * 6.0, 60.0 + y as f32 * 6.0),
                5.0,
            )
        })
    }));
    subjects.extend((0..700).map(|index| {
        let along = (index % 2) as f32 * 14.0 + (index / 2) as f32 * 0.04;
        square_ring(Vec2::new(1794.0 + along, 62.0), 0.6)
    }));
    let clips = vec![
        square_ring(Vec2::new(345.0, 0.0), 1.0),
        square_ring(Vec2::new(1152.0, 92.0), 8.0),
        square_ring(Vec2::new(1808.13, 62.0), 0.4),
        square_ring(Vec2::new(2500.0, 1500.0), 3.0),
    ];
    (subjects, clips)
}

/// Клетки первой точки по возрастанию ключа — как их строит тайловый путь.
fn cells_of<T>(items: &[T], first_point: impl Fn(&T) -> Vec2) -> Vec<(IVec2, Vec<usize>)> {
    let mut by_cell: HashMap<IVec2, Vec<usize>> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        let cell = (first_point(item) / TILE).floor().as_ivec2();
        by_cell.entry(cell).or_default().push(index);
    }
    let mut cells: Vec<(IVec2, Vec<usize>)> = by_cell.into_iter().collect();
    cells.sort_unstable_by_key(|&(cell, _)| (cell.x, cell.y));
    cells
}

/// Шаг группы: рамка по точкам колец, разность с задевающими клипами, без
/// клипов — union.
fn group_shapes(
    rings: Vec<Vec<[f32; 2]>>,
    clips: &[Vec<[f32; 2]>],
    clip_boxes: &[[f32; 4]],
) -> Vec<Vec<Vec<[f32; 2]>>> {
    let mut bounds = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for ring in &rings {
        for &[x, y] in ring {
            bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x),
                bounds[3].max(y),
            ];
        }
    }
    let touching: Vec<Vec<[f32; 2]>> = clips
        .iter()
        .zip(clip_boxes)
        .filter(|&(_, &box_bounds)| boxes_touch(box_bounds, bounds))
        .map(|(ring, _)| ring.clone())
        .collect();
    if touching.is_empty() {
        rings.simplify_shape(FillRule::NonZero)
    } else {
        rings.overlay(&touching, OverlayRule::Difference, FillRule::NonZero)
    }
}

/// Эталон разности свипов: клетки по ключу, плотная — листьями `split_dense`,
/// группы подряд, однопроходный оверлей.
fn reference_difference(subjects: &[Vec<[f32; 2]>], clips: &[Vec<[f32; 2]>]) -> Vec<Vec<[f32; 2]>> {
    let clip_boxes: Vec<[f32; 4]> = clips.iter().map(|ring| ring_box(ring)).collect();
    let mut out = Vec::new();
    for (_, indices) in cells_of(subjects, |contour| Vec2::from_array(contour[0])) {
        for leaf in split_dense(indices, |&i| Vec2::from_array(subjects[i][0])) {
            let rings = leaf.iter().map(|&i| subjects[i].clone()).collect();
            out.extend(
                group_shapes(rings, clips, &clip_boxes)
                    .into_iter()
                    .flatten(),
            );
        }
    }
    out
}

/// То же фигурами: клетка фигуры целиком, со всеми кольцами, без деления.
fn reference_shapes_difference(
    shapes: &[Vec<Vec<[f32; 2]>>],
    clips: &[Vec<[f32; 2]>],
) -> Vec<Vec<Vec<[f32; 2]>>> {
    let clip_boxes: Vec<[f32; 4]> = clips.iter().map(|ring| ring_box(ring)).collect();
    cells_of(shapes, |shape| Vec2::from_array(shape[0][0]))
        .into_iter()
        .flat_map(|(_, indices)| {
            let rings = indices
                .iter()
                .flat_map(|&i| shapes[i].iter().cloned())
                .collect();
            group_shapes(rings, clips, &clip_boxes)
        })
        .collect()
}

const REGION_EPS: f32 = 1e-3;

/// Канонический вид кольца: без дублей и точек на прямой между соседями
/// (T-стыки налегающих полос дают лишние вершины), обход сохранён, старт —
/// наименьшая (x, y).
fn canonical_ring(ring: &[[f32; 2]]) -> Vec<Vec2> {
    let mut points: Vec<Vec2> = ring.iter().map(|&point| Vec2::from_array(point)).collect();
    loop {
        let mut kept = Vec::with_capacity(points.len());
        for index in 0..points.len() {
            let len = points.len();
            let (prev, here, next) = (
                points[(index + len - 1) % len],
                points[index],
                points[(index + 1) % len],
            );
            let (span, off) = (next - prev, here - prev);
            let twin = off.x.abs() <= REGION_EPS && off.y.abs() <= REGION_EPS;
            if !twin && (span.x * off.y - span.y * off.x).abs() > REGION_EPS * span.length() {
                kept.push(here);
            }
        }
        let done = kept.len() == points.len() || kept.len() < 3;
        points = kept;
        if done {
            break;
        }
    }
    let least = (0..points.len())
        .min_by(|&a, &b| {
            points[a]
                .x
                .total_cmp(&points[b].x)
                .then(points[a].y.total_cmp(&points[b].y))
        })
        .unwrap_or(0);
    points.rotate_left(least);
    points
}

/// Кольца области: однопроходный union, канонизация, сорт по стартовой
/// вершине (ячейка 1 мм).
fn region_rings(rings: &[Vec<[f32; 2]>]) -> Vec<Vec<Vec2>> {
    let mut set: Vec<Vec<Vec2>> = rings
        .to_vec()
        .simplify_shape(FillRule::NonZero)
        .iter()
        .flatten()
        .map(|ring| canonical_ring(ring))
        .filter(|ring| ring.len() >= 3)
        .collect();
    let key = |ring: &[Vec2]| {
        (
            (ring[0].x * 1e3).round() as i64,
            (ring[0].y * 1e3).round() as i64,
        )
    };
    set.sort_by_key(|ring| key(ring));
    set
}

/// Две области равны: число колец, число вершин и каждая вершина — в
/// пределах `REGION_EPS`.
fn assert_same_region(actual: &[Vec<[f32; 2]>], expected: &[Vec<[f32; 2]>], what: &str) {
    let (actual, expected) = (region_rings(actual), region_rings(expected));
    assert_eq!(
        actual.len(),
        expected.len(),
        "{what}: число колец\n{actual:?}\nпротив\n{expected:?}"
    );
    for (a, e) in actual.iter().zip(&expected) {
        assert_eq!(
            a.len(),
            e.len(),
            "{what}: вершины кольца {a:?} против {e:?}"
        );
        for (pa, pe) in a.iter().zip(e) {
            assert!(
                (pa.x - pe.x).abs() <= REGION_EPS && (pa.y - pe.y).abs() <= REGION_EPS,
                "{what}: {pa:?} против {pe:?}"
            );
        }
    }
}

/// Разность выше порога на входе со многими клетками, плотной клеткой и кучей
/// на дне: то же множество, что у однопроходного оверлея, и байт в байт своё
/// разложение — клетки по ключу, листья `split_dense`, фильтр клипов.
#[test]
fn the_tiled_difference_matches_one_pass_and_its_own_decomposition() {
    let (subjects, clips) = tiled_fixture();
    // фикстура — то, чем названа: две плотные клетки делятся, куча — вся в
    // одной клетке дна
    let cells = cells_of(&subjects, |contour| Vec2::from_array(contour[0]));
    let dense: Vec<Vec<usize>> = cells
        .iter()
        .filter(|(_, indices)| indices.len() > DENSE_MIN)
        .map(|(_, indices)| indices.clone())
        .collect();
    assert_eq!(dense.len(), 2, "плотные клетки: сетка и куча");
    for indices in &dense {
        let leaves = split_dense(indices.clone(), |&i| Vec2::from_array(subjects[i][0]));
        assert!(leaves.len() > 1 && leaves.iter().all(|leaf| leaf.len() <= DENSE_MIN));
    }
    let firsts: Vec<Vec2> = dense[1]
        .iter()
        .map(|&i| Vec2::from_array(subjects[i][0]))
        .collect();
    let low = firsts
        .iter()
        .copied()
        .fold(Vec2::splat(f32::INFINITY), Vec2::min);
    let high = firsts
        .iter()
        .copied()
        .fold(Vec2::splat(f32::NEG_INFINITY), Vec2::max);
    assert!(
        high.x - low.x < DENSE_MIN_STEP && high.y - low.y < DENSE_MIN_STEP,
        "куча не в одной клетке дна"
    );

    let tiled = difference_of(&subjects, &clips);
    assert_eq!(
        tiled,
        difference_of(&subjects, &clips),
        "дроблёная разность недетерминирована"
    );
    assert_eq!(
        tiled,
        reference_difference(&subjects, &clips),
        "порядок групп или состав листьев другой"
    );
    // однопроходная разность — то, что считает малый вход `difference_of`
    let plain: Vec<Vec<[f32; 2]>> = subjects
        .to_vec()
        .overlay(&clips, OverlayRule::Difference, FillRule::NonZero)
        .into_iter()
        .flatten()
        .collect();
    assert_same_region(&tiled, &plain, "difference_of");
}

/// Разность фигур — клетки по ключу, байт в байт; дыра едет в клетке своего
/// наружного кольца и остаётся дырой; множество — как у однопроходного оверлея.
#[test]
fn the_tiled_shape_difference_keeps_holes_and_matches_one_pass() {
    let (subjects, clips) = tiled_fixture();
    // по фигуре на свип; фигура с дырой в чужой клетке: наружное кольцо в
    // x 768..1024, дыра — в следующей; под дырой ничего нет, иначе настил
    // закрыл бы её суммой витков NonZero
    let corner = |x: f32, y: f32| Vec2::new(x, y).to_array();
    let mut shapes: Vec<Vec<Vec<[f32; 2]>>> =
        subjects.iter().map(|ring| vec![ring.clone()]).collect();
    shapes.push(vec![
        vec![
            corner(1000.0, 300.0),
            corner(1300.0, 300.0),
            corner(1300.0, 320.0),
            corner(1000.0, 320.0),
        ],
        vec![
            corner(1200.0, 305.0),
            corner(1200.0, 315.0),
            corner(1250.0, 315.0),
            corner(1250.0, 305.0),
        ],
    ]);
    let tiled = difference_of_shapes(&shapes, &clips);
    assert_eq!(
        tiled,
        difference_of_shapes(&shapes, &clips),
        "тайловая разность недетерминирована"
    );
    assert_eq!(
        tiled,
        reference_shapes_difference(&shapes, &clips),
        "порядок клеток другой"
    );
    // однопроходная разность — то, что считает малый вход `difference_of_shapes`
    let flat: Vec<Vec<[f32; 2]>> = shapes.iter().flatten().cloned().collect();
    let plain: Vec<Vec<[f32; 2]>> = flat
        .overlay(&clips, OverlayRule::Difference, FillRule::NonZero)
        .into_iter()
        .flatten()
        .collect();
    let tiled_flat: Vec<Vec<[f32; 2]>> = tiled.into_iter().flatten().collect();
    assert_same_region(&tiled_flat, &plain, "difference_of_shapes");
    // дыра в чужой клетке — дыра: её нижний левый угол открывает своё кольцо
    assert!(
        region_rings(&plain)
            .iter()
            .any(|ring| (ring[0] - Vec2::new(1200.0, 305.0)).length() <= REGION_EPS)
    );
}

/// Кластеры не зависят ни от порядка пар, ни от их повторов — свойство, на
/// котором стоит кормление [`Components`] парами сетки «как есть».
#[test]
fn clusters_do_not_depend_on_the_order_or_the_repeats_of_the_pairs() {
    // конгруэнтный генератор: 300 рамок в поле 600 × 600 м, налегания не у всех
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as u32
    };
    let boxes: Vec<[f32; 4]> = (0..300)
        .map(|_| {
            let (x, y) = (next() % 600, next() % 600);
            let half = 2.0 + (next() % 8) as f32;
            [
                x as f32 - half,
                y as f32 - half,
                x as f32 + half,
                y as f32 + half,
            ]
        })
        .collect();
    let straight: Vec<(usize, usize)> = (0..boxes.len())
        .flat_map(|a| (a + 1..boxes.len()).map(move |b| (a, b)))
        .filter(|&(a, b)| boxes_touch(boxes[a], boxes[b]))
        .collect();
    let clusters_of = |pairs: &[(usize, usize)]| {
        let mut components = Components::new(boxes.len());
        for &(a, b) in pairs {
            components.unite(a, b);
        }
        components.clusters()
    };
    let reference = clusters_of(&straight);
    assert!(reference.len() > 1);
    assert!(
        reference.iter().any(|members| members.len() >= 3),
        "фикстура без тройного налегания ничего не держит"
    );
    assert!(
        reference
            .iter()
            .all(|members| members.windows(2).all(|pair| pair[0] < pair[1]))
    );

    let reversed: Vec<(usize, usize)> = straight.iter().rev().copied().collect();
    assert_eq!(clusters_of(&reversed), reference);
    let mut shuffled = straight.clone();
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for index in (1..shuffled.len()).rev() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        shuffled.swap(index, (state >> 33) as usize % (index + 1));
    }
    assert_eq!(clusters_of(&shuffled), reference);
    let tripled: Vec<(usize, usize)> = straight
        .iter()
        .flat_map(|&(a, b)| [(a, b), (b, a), (a, b)])
        .collect();
    assert_eq!(clusters_of(&tripled), reference);
}
