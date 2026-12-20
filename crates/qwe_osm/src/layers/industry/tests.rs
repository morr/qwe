use super::*;
use crate::sun::{SUN_AZIMUTH_DEFAULT, default_sun, sun_at};

fn structure(kind: StructureKind, radius: f32, height: f32) -> Structure {
    Structure {
        at: Vec2::ZERO,
        radius,
        height,
        kind,
        osm_id: None,
    }
}

fn chimney() -> Structure {
    structure(StructureKind::Chimney, 2.5, 60.0)
}

/// Как рисует режим высот по умолчанию игры — 2.5D с тенями и тонировкой.
fn drawn() -> IndustryDraw {
    IndustryDraw {
        visible: true,
        cast_shadows: true,
        lifts: true,
    }
}

/// Насколько рисунок уходит от начала координат — по самой дальней вершине.
fn reach(builder: &MeshBuilder) -> f32 {
    builder
        .positions_for_test()
        .iter()
        .map(|position| Vec2::new(position[0], position[1]).length())
        .fold(0.0_f32, f32::max)
}

/// Тень цилиндра — оболочка круга и сдвинутого круга: она обязана накрывать
/// оба и не быть шире круга поперёк сдвига. Сдвинутый круг раньше рисовали бы
/// просто кругом, и тогда полоса между основанием и тенью оставалась бы
/// пустой — у шестидесятиметровой трубы это тридцать метров пропущенной тени.
#[test]
fn the_sweep_covers_both_ends_and_stays_a_stadium() {
    let (radius, offset) = (5.0, Vec2::new(30.0, 0.0));
    let ring = sweep(Vec2::ZERO, radius, offset);

    let far = ring.iter().map(|point| point.x).fold(f32::MIN, f32::max);
    let near = ring.iter().map(|point| point.x).fold(f32::MAX, f32::min);
    assert!((far - (offset.x + radius)).abs() < 0.3, "far end at {far}");
    assert!((near + radius).abs() < 0.3, "near end at {near}");

    // поперёк сдвига стадион ровно шириной круга
    let across = ring.iter().map(|point| point.y.abs()).fold(0.0, f32::max);
    assert!((across - radius).abs() < 0.3, "half width {across}");
}

/// Труба в три метра — это кружок, который на общем плане теряется; видно её
/// только по тени, и тень обязана быть много длиннее самого кружка.
#[test]
fn a_chimney_is_mostly_its_own_shadow() {
    let _sun = default_sun();
    let works = chimney();
    let mut builder = MeshBuilder::default();
    push_shadow(&mut builder, &works);

    let reach = reach(&builder);
    assert!(
        reach > 8.0 * works.radius,
        "the shadow reaches only {reach} m"
    );
}

/// Зажим длины едет за солнцем — та же поправка, что у домов
/// (`SHADOW_LENGTH_RANGE` подобран под `cot 59°`). Без неё тень
/// шестидесятиметровой трубы на низком солнце упиралась бы в неподвижные
/// сорок пять метров, пока тень дома той же высоты уходит на двести с
/// лишним.
#[test]
fn the_shadow_clamp_rides_the_sun() {
    // 15° — нижний конец ползунка солнца у игры
    let _sun = sun_at(SUN_AZIMUTH_DEFAULT, 15.0);
    let works = chimney();
    let mut builder = MeshBuilder::default();
    push_shadow(&mut builder, &works);

    let reach = reach(&builder);
    let wanted = crate::shadow::length(works.height);
    assert!(
        (reach - (wanted + works.radius)).abs() < 0.5,
        "the shadow reaches {reach} m, the sun asks for {wanted}"
    );
}

/// Стеной становится половина, обращённая **против** крена: с этой стороны
/// стоит камера, и виден ближний бок цилиндра. Она же одна закрывает весь
/// силуэт ниже верхнего круга — дна не видно никогда.
#[test]
fn the_near_half_becomes_the_wall_and_leaves_no_bottom() {
    let tank = structure(StructureKind::Tank, 8.0, 12.0);
    let lift = Vec2::new(0.0, 20.0);
    let mut leaning = MeshBuilder::default();
    push_wall(&mut leaning, &tank, lift);
    // квад на грань, четыре вершины на квад — на половину граней
    assert_eq!(leaning.vertex_count(), 4 * CIRCLE_SIDES / 2);

    let corners = leaning.positions_for_test();
    // вниз стенка доходит ровно до нижней точки круга основания — это и есть
    // ближний торец силуэта
    let lowest = corners
        .iter()
        .map(|position| position[1])
        .fold(f32::MAX, f32::min);
    assert!(
        (lowest - (tank.at.y - tank.radius)).abs() < 1e-3,
        "the near cap stops at {lowest}"
    );
    // а вверх — до поднятого «экватора» круга, то есть **выше** нижней точки
    // верхнего круга: стенка заходит под верх с запасом, и щели между ними
    // не остаётся ни при какой длине крена
    let highest = corners
        .iter()
        .map(|position| position[1])
        .fold(f32::MIN, f32::max);
    assert!(
        (highest - (tank.at.y + lift.y)).abs() < 1e-3,
        "the wall stops at {highest}"
    );
    assert!(
        highest > tank.at.y + lift.y - tank.radius,
        "a gap at the top"
    );

    // без крена цилиндр стоит отвесно, и стены не видно вовсе
    let mut upright = MeshBuilder::default();
    push_wall(&mut upright, &tank, Vec2::ZERO);
    assert!(upright.is_empty());
}

// --- слой целиком ------------------------------------------------------
//
// Тесты на `mesh_industry`. Правила игры приходят сюда тремя ответами
// `IndustryDraw`, и каждый проверяется на месте: что слой делает с каждым.

/// «Слой снят» — состояние отчёта, а не ноль в счётчике: труба на карте есть,
/// её просто не нарисовали. А слои описаны и пусты: деспавн в адаптере
/// безусловен, забыть его негде.
#[test]
fn the_toggle_off_draws_nothing() {
    let (layers, report) = mesh_industry(
        &[chimney()],
        &[pipe(&[(0.0, 0.0), (40.0, 0.0)])],
        IndustryDraw {
            visible: false,
            ..drawn()
        },
    );

    assert!(report.hidden);
    assert_eq!(report.structures, 1);
    assert_eq!(report.pipes, 1);
    assert_eq!(report.vertices, 0);
    assert_eq!(
        report.to_string(),
        "industry: hidden (1 structures, 1 pipes)"
    );
    let IndustryLayers {
        pipe_shadows,
        pipes,
        shadows,
        walls,
        tops,
    } = layers;
    for (name, builder) in [
        ("pipe_shadows", pipe_shadows),
        ("pipes", pipes),
        ("shadows", shadows),
        ("walls", walls),
        ("tops", tops),
    ] {
        assert!(builder.is_empty(), "{name} is drawn with the toggle off");
    }
}

fn pipe(points: &[(f32, f32)]) -> PipeLine {
    PipeLine {
        points: points.iter().map(|(x, y)| Vec2::new(*x, *y)).collect(),
        width: 1.5,
        osm_id: None,
    }
}

/// Тень цилиндра живёт по домовому правилу: в режимах без длинных теней слой
/// теней пуст, иначе через промзону лежала бы сорокаметровая тень трубы на
/// карте, где ни один дом тени не отбрасывает. Остальные слои режим не
/// спрашивают.
#[test]
fn the_cylinder_shadow_comes_and_goes_with_the_house_mode() {
    let build = |cast_shadows: bool| {
        let (layers, _) = mesh_industry(
            &[chimney()],
            &[],
            IndustryDraw {
                cast_shadows,
                ..drawn()
            },
        );
        layers
    };

    let with = build(true);
    assert!(with.shadows.vertex_count() > 0);
    let without = build(false);
    assert!(without.shadows.is_empty());
    assert_eq!(with.walls.vertex_count(), without.walls.vertex_count());
    assert_eq!(with.tops.vertex_count(), without.tops.vertex_count());
}

/// В плоском режиме цилиндр стоит отвесно: стены нет, а верх лежит на своём
/// основании. В 2.5D он кренится домовым подъёмом — верх уезжает ровно на
/// `drawn_lift` (обрезку самого подъёма держит `lean::tests`).
#[test]
fn the_top_rides_the_house_lift() {
    let build = |lifts: bool| {
        let (layers, _) = mesh_industry(&[chimney()], &[], IndustryDraw { lifts, ..drawn() });
        layers
    };
    let centre = |builder: &MeshBuilder| {
        builder
            .positions_for_test()
            .iter()
            .map(|position| Vec2::new(position[0], position[1]))
            .sum::<Vec2>()
            / builder.vertex_count() as f32
    };

    let flat = build(false);
    assert!(flat.walls.is_empty());
    assert!(
        centre(&flat.tops).length() < 1e-3,
        "{:?}",
        centre(&flat.tops)
    );

    let leaning = build(true);
    assert!(leaning.walls.vertex_count() > 0);
    let lifted = centre(&leaning.tops);
    assert!(
        (lifted - drawn_lift(chimney().height)).length() < 1e-3,
        "{lifted:?}"
    );
}

/// Труба рисуется лентой дважды: тенью, сдвинутой на свою высоту по свету, и
/// самой собой поверх — и обе ленты одной длины.
#[test]
fn a_pipe_is_drawn_over_its_own_shadow() {
    let _sun = default_sun();
    let (layers, _) = mesh_industry(
        &[],
        &[pipe(&[(0.0, 0.0), (40.0, 0.0), (40.0, 30.0)])],
        drawn(),
    );

    let IndustryLayers {
        pipe_shadows,
        pipes,
        shadows,
        walls,
        tops,
    } = layers;
    assert!(pipes.vertex_count() > 0);
    assert_eq!(pipe_shadows.vertex_count(), pipes.vertex_count());
    // тень начинается не под трубой, а ушла от неё на высоту опор
    let shift = crate::shadow::offset(PIPE_HEIGHT);
    let body = Vec2::new(
        pipes.positions_for_test()[0][0],
        pipes.positions_for_test()[0][1],
    );
    let shade = Vec2::new(
        pipe_shadows.positions_for_test()[0][0],
        pipe_shadows.positions_for_test()[0][1],
    );
    assert!(
        ((shade - body) - shift).length() < 1e-3,
        "{shade:?} vs {body:?}"
    );
    assert!(shadows.is_empty() && walls.is_empty() && tops.is_empty());
}

/// Сооружение с рамкой вне чисел — точкой, радиусом или высотой — не
/// рисуется вовсе: тень и верх отбросила бы дверь полигона, а стена и кромка
/// клались квадами как есть — не-число в слое. Считается вход, а не рисунок.
#[test]
fn a_structure_that_is_not_of_this_world_lays_nothing() {
    let _sun = default_sun();
    let mut lost = chimney();
    lost.at = Vec2::NAN;
    let mut beyond = chimney();
    beyond.at = Vec2::INFINITY;
    // центр — число, радиус — нет: у сооружения из way сумма расстояний
    // переполняется
    let mut wide = chimney();
    wide.radius = f32::INFINITY;
    // высота NaN проходит `clamp` подъёма как есть
    let mut odd = chimney();
    odd.height = f32::NAN;
    let (layers, report) = mesh_industry(&[lost, beyond, wide, odd], &[], drawn());
    for (name, builder) in [
        ("shadows", &layers.shadows),
        ("walls", &layers.walls),
        ("tops", &layers.tops),
    ] {
        assert!(
            builder
                .positions_for_test()
                .iter()
                .all(|position| position[0].is_finite() && position[1].is_finite()),
            "{name} carries a vertex that is not a number"
        );
    }
    assert_eq!(report.structures, 4, "считается вход, а не рисунок");
}

/// Гигантский, но конечный центр: круг, тень и стена схлопываются в точку (на
/// 10^30 м `f32` не отличает радиус), ни одной не-конечной вершины. Страж.
#[test]
fn a_structure_far_out_of_this_world_lays_only_finite_vertices() {
    let _sun = default_sun();
    let mut far = chimney();
    far.at = Vec2::splat(1.0e30);
    let (layers, report) = mesh_industry(&[far], &[], drawn());
    for (name, builder) in [
        ("shadows", &layers.shadows),
        ("walls", &layers.walls),
        ("tops", &layers.tops),
    ] {
        assert!(
            builder
                .positions_for_test()
                .iter()
                .all(|position| position[0].is_finite() && position[1].is_finite()),
            "{name} carries a vertex that is not a number"
        );
    }
    assert_eq!(report.structures, 1);
}
