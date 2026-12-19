use glam::Vec2;

use super::roads::{BRIDGE_CURB_RANGE, CASING_RANGE};
use super::*;

fn square() -> Vec<Vec2> {
    vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(10.0, 10.0),
        Vec2::new(0.0, 10.0),
    ]
}

/// Крошка в десятую квадратного метра на краю Тулы — там, где стоянка
/// 441737398 оставила её у угла забора: от начала координат шнурование
/// давало ей целый метр, от своей вершины — её собственную площадь.
#[test]
fn a_small_ring_far_from_the_origin_keeps_its_area() {
    let corner = Vec2::new(5775.27, 3192.40);
    let crumb = vec![
        corner,
        corner + Vec2::new(0.5, 0.0),
        corner + Vec2::new(0.5, 0.4),
    ];
    assert!(
        (ring_area(&crumb) - 0.1).abs() < 1e-3,
        "{}",
        ring_area(&crumb)
    );
    // знак — прежний: обход против часовой стрелки положителен
    assert!(signed_ring_area(&crumb) > 0.0);
    assert!(signed_ring_area(&crumb.iter().rev().copied().collect::<Vec<_>>()) < 0.0);
    assert_eq!(signed_ring_area(&[]), 0.0);
}

#[test]
fn point_in_polygon_square() {
    let ring = square();
    assert!(point_in_polygon(Vec2::new(5.0, 5.0), &ring));
    assert!(!point_in_polygon(Vec2::new(15.0, 5.0), &ring));
    assert!(!point_in_polygon(Vec2::new(-1.0, 5.0), &ring));
}

#[test]
fn point_in_area_respects_holes() {
    let area = PolyArea {
        outer: square(),
        holes: vec![vec![
            Vec2::new(4.0, 4.0),
            Vec2::new(6.0, 4.0),
            Vec2::new(6.0, 6.0),
            Vec2::new(4.0, 6.0),
        ]],
        kind: AreaKind::Building,
        building_use: BuildingUse::Other,
        height: None,
        storeys: None,
        entrances: Vec::new(),
        colours: Colours::default(),
        osm_id: None,
    };
    assert!(point_in_area(Vec2::new(2.0, 2.0), &area));
    assert!(!point_in_area(Vec2::new(5.0, 5.0), &area));
}

#[test]
fn ring_area_square() {
    assert!((ring_area(&square()) - 100.0).abs() < 1e-3);
}

/// Коробку решают трое: пятно, этажность и высота, — и отказывает любой.
/// Дом выше оболочки или с четвёртым этажом — жилой корпус с магазином
/// внизу либо многоэтажный ТЦ, а не коробка, сколько бы места он ни
/// занимал. Не сказано ни этажей, ни высоты — дом остаётся коробкой: её
/// выведет `buildings/heights.rs`, и ровно по этому предикату.
#[test]
fn a_retail_box_is_its_footprint_its_storeys_and_its_height() {
    let retail = |storeys, height| PolyArea {
        outer: vec![
            Vec2::ZERO,
            Vec2::new(60.0, 0.0),
            Vec2::new(60.0, 40.0),
            Vec2::new(0.0, 40.0),
        ],
        holes: Vec::new(),
        kind: AreaKind::Building,
        building_use: BuildingUse::Retail,
        height,
        storeys,
        entrances: Vec::new(),
        colours: Colours::default(),
        osm_id: None,
    };

    assert!(is_big_box(&retail(None, None)));
    assert!(is_big_box(&retail(
        Some(BIG_BOX_MAX_LEVELS),
        Some(BIG_BOX_MAX_HEIGHT)
    )));
    // ТРЦ «Макси»: два торговых уровня, 12.5 м
    assert!(is_big_box(&retail(Some(2.0), Some(12.5))));
    // ТЦ «Империя»: четыре жилых этажа — те же двенадцать метров, но не
    // коробка, и различает их только этажность
    assert!(!is_big_box(&retail(Some(4.0), Some(12.0))));
    // «Пятёрочка»: девять жилых этажей с `shop=supermarket` на первом
    assert!(!is_big_box(&retail(Some(9.0), Some(27.0))));
    // этажей не размечено — отвечает потолок высоты, и он один
    assert!(is_big_box(&retail(None, Some(BIG_BOX_MAX_HEIGHT))));
    assert!(!is_big_box(&retail(None, Some(BIG_BOX_MAX_HEIGHT + 0.5))));

    // пятно по-прежнему обязательно: та же высота на встройке в 200 м²
    let mut shop = retail(Some(1.0), Some(8.0));
    shop.outer = square();
    assert!(!is_big_box(&shop));
}

#[test]
fn polyline_length_sums_the_links() {
    let path = [Vec2::ZERO, Vec2::new(3.0, 0.0), Vec2::new(3.0, 4.0)];
    assert!((polyline_length(&path) - 7.0).abs() < 1e-4);
}

#[test]
fn point_at_arc_length_walks_across_a_corner() {
    let path = [Vec2::ZERO, Vec2::new(3.0, 0.0), Vec2::new(3.0, 4.0)];
    assert!(point_at_arc_length(&path, 1.5).distance(Vec2::new(1.5, 0.0)) < 1e-4);
    // ровно на изломе и за ним — второе звено
    assert!(point_at_arc_length(&path, 5.0).distance(Vec2::new(3.0, 2.0)) < 1e-4);
}

/// За концом обрыв, а не экстраполяция: расставлять что-либо дальше
/// ломаной некуда.
#[test]
fn point_at_arc_length_stops_at_the_end() {
    let path = [Vec2::ZERO, Vec2::new(3.0, 0.0)];
    assert_eq!(point_at_arc_length(&path, 99.0), Vec2::new(3.0, 0.0));
}

/// Звено нулевой длины пропускается, а не делит на ноль — в OSM-геометрии
/// после округления координат такие встречаются.
#[test]
fn point_at_arc_length_skips_a_zero_length_link() {
    let path = [Vec2::ZERO, Vec2::ZERO, Vec2::new(4.0, 0.0)];
    assert!(point_at_arc_length(&path, 2.0).distance(Vec2::new(2.0, 0.0)) < 1e-4);
}

/// Навмеш прорезают ровно мост и арка — по любому из двух флагов.
#[test]
fn a_bridge_or_an_arch_carves_the_navmesh() {
    let mut road = crate::fixture::street(vec![Vec2::ZERO, Vec2::X], 7.0);
    assert!(!road.carves_navmesh());
    road.bridge = true;
    assert!(road.carves_navmesh());
    road.bridge = false;
    road.passage = true;
    assert!(road.carves_navmesh());
}

/// Таблица решётки предикатов дороги — [`RoadLine::is_at_grade`],
/// [`RoadLine::is_carriageway`], [`RoadLine::carves_navmesh`] — по носителям
/// признаков. Проезд лежит на земле, но тротуара и разметки не несёт; мост —
/// проезжая часть мимо земли; арка — ни земля, ни проезжая часть; дорожка —
/// и под мостиком тоже — не то и не другое.
#[test]
fn the_road_predicate_lattice_answers_by_kind() {
    use crate::fixture;

    let street = fixture::street(vec![Vec2::ZERO, Vec2::X], 7.6);
    let driveway = fixture::street(vec![Vec2::ZERO, Vec2::X], 5.0);
    let bridge = fixture::bridge(vec![Vec2::ZERO, Vec2::X], 8.0);
    let passage = fixture::passage(vec![Vec2::ZERO, Vec2::X], 8.0);
    let path = fixture::footway(vec![Vec2::ZERO, Vec2::X]);
    let footbridge = RoadLine {
        bridge: true,
        ..fixture::footway(vec![Vec2::ZERO, Vec2::X])
    };

    // (что это, is_at_grade, is_carriageway, carves_navmesh)
    let cases: [(&str, RoadLine, [bool; 3]); 6] = [
        ("улица", street, [true, true, false]),
        ("дворовый проезд", driveway, [true, false, false]),
        ("мост улицы", bridge, [false, true, true]),
        ("арка улицы", passage, [false, false, true]),
        ("дорожка", path, [false, false, false]),
        ("мостик", footbridge, [false, false, true]),
    ];
    for (case, road, [at_grade, carriageway, carves]) in cases {
        assert_eq!(road.is_at_grade(), at_grade, "{case}");
        assert_eq!(road.is_carriageway(), carriageway, "{case}");
        assert_eq!(road.carves_navmesh(), carves, "{case}");
    }
}

/// Закон стоянки у бордюра — [`kerb_parking`] по тегу или по классу улицы: на
/// магистрали машина на полосе мешает движению, и её место в кармане, если
/// есть тротуар, в который его врезать; на жилой улице машина стоит у бордюра
/// на полосе; тег сильнее правила.
#[test]
fn a_primary_parks_in_pockets_and_a_residential_street_on_the_lane() {
    use crate::fixture;

    let primary = || RoadLine {
        highway: Highway::Primary,
        ..fixture::street(vec![Vec2::ZERO, Vec2::new(200.0, 0.0)], 14.0)
    };
    let road = primary();
    assert_eq!(kerb_parking(&road, 1), KerbParking::Pocket);
    let residential = fixture::street(road.points.clone(), 8.0);
    assert_eq!(kerb_parking(&residential, 1), KerbParking::Lane);
    let bare = RoadLine {
        sidewalks: [SidewalkSide::Tagged, SidewalkSide::None],
        ..primary()
    };
    assert_eq!(kerb_parking(&bare, 1), KerbParking::No, "врезать некуда");
    let tagged = RoadLine {
        parking: [KerbParking::Lane, KerbParking::No],
        ..primary()
    };
    assert_eq!(kerb_parking(&tagged, 0), KerbParking::Lane);
    assert_eq!(kerb_parking(&tagged, 1), KerbParking::No);
}

/// Паркуются только вдоль настоящей улицы на земле — [`parkable`]: мост и
/// кольцо разметке нужны, машинам нет, а проезд — не проезжая часть, и его
/// ряд кладёт `cars/yard.rs` отдельно. Ряд рвёт всякая встречная дорога, по
/// которой ездят, — [`is_row_participant`]: и улица, и проезд, но не дорожка.
#[test]
fn only_a_street_on_the_ground_is_parkable_and_every_driven_road_breaks_the_row() {
    use crate::fixture;

    let points = vec![Vec2::ZERO, Vec2::X * 100.0];
    let street = || fixture::street(points.clone(), 7.6);
    let cases: [(&str, RoadLine, [bool; 2]); 6] = [
        ("улица", street(), [true, true]),
        (
            "дворовый проезд",
            fixture::street(points.clone(), 5.0),
            [false, true],
        ),
        (
            "мост улицы",
            fixture::bridge(points.clone(), 8.0),
            [false, true],
        ),
        (
            "кольцо",
            RoadLine {
                roundabout: true,
                ..street()
            },
            [false, true],
        ),
        ("дорожка", fixture::footway(points.clone()), [false, false]),
        (
            "проезд под мостиком",
            RoadLine {
                bridge: true,
                ..fixture::street(points.clone(), 5.0)
            },
            [false, true],
        ),
    ];
    // (что это, parkable, is_row_participant)
    for (case, road, [parks, in_row]) in cases {
        assert_eq!(parkable(&road), parks, "{case}");
        assert_eq!(is_row_participant(&road), in_row, "{case}");
    }
}

/// Форма дороги обрезается по шкале на чтении: ручка (старый `settings.toml`,
/// BRP) может принести всё что угодно, а разбор и рисование получают число из
/// диапазона — геттером, а не полем.
#[test]
fn a_value_off_the_scale_is_clamped_on_the_read() {
    let shape = RoadShape {
        lane_width: 9.0,
        curve_tolerance: -1.0,
        ..Default::default()
    };
    assert_eq!(shape.lane_width(), LANE_WIDTH_MAX);
    assert_eq!(shape.curve_tolerance(), CURVE_TOLERANCE_MIN);
    let at_default = RoadShape::default();
    assert_eq!(at_default.lane_width(), LANE_WIDTH_DEFAULT);
    assert_eq!(at_default.taper(), 10.0);
    assert_eq!(at_default.median_gap(), 3.0);
    assert_eq!(at_default.corner_radius, 1.0);
}

/// Не-число в ручке читается значением по умолчанию: `clamp` пропускает NaN как
/// есть, и `nan` из `settings.toml` ложился шириной NaN во все сечения улиц.
/// Бесконечность, как и прежде, — край шкалы (те же биты).
#[test]
fn a_knob_that_is_not_a_number_reads_as_its_default() {
    let shape = RoadShape {
        lane_width: f32::NAN,
        taper: f32::NAN,
        curve_tolerance: f32::NAN,
        median_gap: f32::NAN,
        corner_radius: f32::NAN,
    };
    assert_eq!(shape.lane_width(), RoadShape::DEFAULT.lane_width);
    assert_eq!(shape.taper(), RoadShape::DEFAULT.taper);
    assert_eq!(shape.curve_tolerance(), RoadShape::DEFAULT.curve_tolerance);
    assert_eq!(shape.median_gap(), RoadShape::DEFAULT.median_gap);
    assert_eq!(shape.corner_radius(), RoadShape::DEFAULT.corner_radius);
    let edges = RoadShape {
        lane_width: f32::INFINITY,
        taper: f32::NEG_INFINITY,
        ..Default::default()
    };
    assert_eq!(
        (edges.lane_width(), edges.taper()),
        (LANE_WIDTH_MAX, TAPER_MIN)
    );
}

/// Снимок и ручки с одной и той же не-числовой шириной не разошлись: `NaN !=
/// NaN` гнал мир по перезагрузкам — каждая читала ту же `nan` из файла.
#[test]
fn a_lane_width_that_is_not_a_number_never_diverges_from_itself() {
    let mut knobs = ParseKnobs::DEFAULT;
    knobs.shape.lane_width = f32::NAN;
    assert!(!knobs.diverged(&knobs));
    let default = ParseKnobs::DEFAULT;
    assert!(!knobs.diverged(&default) && !default.diverged(&knobs));
}

/// Обочина мостится плиткой ступенью: до 4 м — целиком, шире — только полоса
/// у бордюра, без сужающейся кромки. Закон один для разбора (вырезает плитку
/// из кварталов) и рисования.
#[test]
fn a_wide_verge_keeps_only_the_kerb_strip_paved() {
    assert_eq!(paved_verge(3.0), 3.0);
    assert_eq!(paved_verge(VERGE_PAVED_MAX), VERGE_PAVED_MAX);
    assert_eq!(paved_verge(15.0), VERGE_KERB);
    assert!(paved_verge(VERGE_PAVED_MAX + 1.0) < VERGE_PAVED_MAX);
}

/// Таблица решётки предикатов пути — [`RailLine::is_ground_track`] и
/// [`RailLine::is_track_bridge`] — по носителям признаков. Трамвай не то и не
/// другое при любом `bridge`: он живёт на проезжей части улицы, и на мосту
/// едет по мосту улицы.
#[test]
fn the_rail_predicate_lattice_answers_by_kind() {
    use crate::fixture;

    let line = |kind: RailKind, bridge: bool| RailLine {
        bridge,
        kind,
        ..fixture::rail(vec![Vec2::ZERO, Vec2::X], 5.0)
    };

    // (что это, is_ground_track, is_track_bridge)
    let cases: [(&str, RailLine, [bool; 2]); 6] = [
        ("главный ход", line(RailKind::Active, false), [true, false]),
        ("заброшенный", line(RailKind::Disused, false), [true, false]),
        ("путепровод", line(RailKind::Active, true), [false, true]),
        ("трамвай", line(RailKind::Tram, false), [false, false]),
        (
            "трамвай на мосту",
            line(RailKind::Tram, true),
            [false, false],
        ),
        (
            "заброшенный на мосту",
            line(RailKind::Disused, true),
            [false, true],
        ),
    ];
    for (case, rail, [ground, bridge]) in cases {
        assert_eq!(rail.is_ground_track(), ground, "{case}");
        assert_eq!(rail.is_track_bridge(), bridge, "{case}");
    }
}

/// Полосы без тега считает модель, от ширины: `None` у дороги без тега —
/// не вопрос читателя. Тег важнее ширины; полоса у́же 2.5 м не бывает;
/// односторонняя — по полосе на 4.5 м. (`map::roads::lane_count` — та же
/// функция свободной формой.)
#[test]
fn lanes_fall_back_to_the_width_in_the_model() {
    use crate::fixture;

    let mut street = fixture::street(vec![Vec2::ZERO, Vec2::new(100.0, 0.0)], 8.0);
    assert_eq!(
        street.lanes(),
        2,
        "жилая улица без тега — по полосе в каждую сторону"
    );
    street.width = 12.0;
    assert_eq!(street.lanes(), 4);
    street.lanes = Some(3);
    assert_eq!(street.lanes(), 3, "тег важнее ширины");
    street.lanes = Some(8);
    assert_eq!(street.lanes(), 4, "полоса у́же 2.5 м не бывает");
    street.lanes = None;
    street.oneway = true;
    street.width = 8.0;
    assert_eq!(street.lanes(), 1, "односторонняя жилая — одна полоса");
    street.width = 16.0;
    assert_eq!(street.lanes(), 3);
}

/// Самая длинная сторона — сторона контура по ходу его вершин, а не ось
/// описанного прямоугольника; у пустого контура её нет.
#[test]
fn the_longest_side_is_a_side_of_the_outline() {
    let area = |outer: Vec<Vec2>| PolyArea {
        outer,
        holes: Vec::new(),
        kind: AreaKind::Parking(LotKind::Kerbside),
        building_use: BuildingUse::Other,
        height: None,
        storeys: None,
        entrances: Vec::new(),
        colours: Colours::default(),
        osm_id: None,
    };
    // длинная сторона — верхняя, от (30, 4) к (0, 4)
    let lot = area(vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, -1.0),
        Vec2::new(30.0, 4.0),
        Vec2::new(0.0, 4.0),
    ]);
    assert_eq!(lot.longest_side(), Some(Vec2::new(-1.0, 0.0)));
    assert_eq!(area(Vec::new()).longest_side(), None);
}

/// Большая стоянка отличается от двора и от кармана только родом площадки, и
/// предикат читает ровно его — площади он не меряет.
#[test]
fn only_the_ground_lot_is_big() {
    let lot = |kind| PolyArea {
        kind: AreaKind::Parking(kind),
        outer: square(),
        holes: Vec::new(),
        building_use: BuildingUse::Other,
        height: None,
        storeys: None,
        entrances: Vec::new(),
        colours: Colours::default(),
        osm_id: None,
    };
    assert!(lot(LotKind::Ground).is_ground_lot());
    assert!(!lot(LotKind::Yard).is_ground_lot());
    assert!(!lot(LotKind::Kerbside).is_ground_lot());
}

fn street(width: f32) -> RoadLine {
    crate::fixture::street(vec![Vec2::ZERO, Vec2::new(100.0, 0.0)], width)
}

/// Мост — проезжая часть: полоса у него по классу есть (со своих слоёв его
/// убирает рендер, а не профиль); у проезда полосы нет вовсе.
#[test]
fn a_bridge_keeps_its_band_and_a_service_drive_has_none() {
    let mut bridge = street(8.0);
    bridge.bridge = true;
    assert_eq!(bridge.sidewalk().band(), Some(sidewalk_band(8.0)));
    let mut service = street(8.0);
    service.highway = Highway::Service;
    let profile = service.sidewalk();
    assert_eq!(profile.band(), None);
    assert_eq!(profile.on(0), None);
    assert_eq!(
        profile.kerb_edge(4.0, 1.2),
        5.2,
        "без полосы — бордюр стоянки"
    );
    assert_eq!(profile.verge_edge(4.0, 2.0), None);
}

/// `sidewalk=right` — тротуар только справа по ходу: слева `on` пусто,
/// а край по карте один на обе стороны — с тротуаром.
#[test]
fn a_right_sidewalk_is_on_one_side_and_its_edge_on_both() {
    let mut road = street(8.0);
    road.sidewalks = [SidewalkSide::None, SidewalkSide::Tagged];
    let profile = road.sidewalk();
    let band = sidewalk_band(8.0);
    assert_eq!(profile.on(0), None);
    assert_eq!(profile.on(1), Some(band));
    assert_eq!(profile.any(), Some(band));
    assert!(!profile.both());
    assert_eq!(profile.mapped_edge(4.0), 4.0 + band);
}

/// Без тротуара с обеих сторон край по карте — голая кромка, а обочина
/// дома и бордюр стоянки остаются по классу: тег их не трогает.
#[test]
fn without_sidewalks_the_mapped_edge_is_the_kerb_and_the_verge_stays() {
    let mut road = street(8.0);
    road.sidewalks = [SidewalkSide::None; 2];
    let profile = road.sidewalk();
    let band = sidewalk_band(8.0);
    assert_eq!(profile.any(), None);
    assert_eq!(profile.mapped_edge(4.0), 4.0);
    assert_eq!(profile.verge_edge(4.0, 2.0), Some(4.0 + band + 2.0));
    assert_eq!(profile.kerb_edge(4.0, 1.2), 4.0 + band);
}

/// Кант держится в своих пределах на любом классе дороги.
#[test]
fn casing_stays_within_its_range_on_every_road_class() {
    for width in [3.5_f32, 5.0, 8.0, 16.0] {
        assert!(casing_width(width) >= *CASING_RANGE.start());
        assert!(casing_width(width) <= *CASING_RANGE.end());
    }
}

/// Бордюр обязан торчать из-под канта на любом классе — иначе при
/// включённом канте мост неотличим от окантованной дороги.
#[test]
fn bridge_curb_is_thicker_than_a_casing() {
    for width in [3.5_f32, 5.0, 8.0, 16.0] {
        assert!(bridge_curb_width(width) > casing_width(width));
        assert!(bridge_curb_width(width) >= *BRIDGE_CURB_RANGE.start());
        assert!(bridge_curb_width(width) <= *BRIDGE_CURB_RANGE.end());
    }
}

/// Точка вне мира чисел — вне всякой площади: луч из неё не пересекает ни одного
/// ребра (сравнение с NaN ложно с обеих сторон), а расстояние до площади остаётся
/// числом — бесконечностью, не NaN.
#[test]
fn a_point_that_is_not_a_number_is_outside_every_area() {
    let area = crate::fixture::building(square(), Vec::new());
    let nowhere = Vec2::splat(f32::NAN);
    assert!(!point_in_area(nowhere, &area));
    assert!(!point_in_polygon(Vec2::new(5.0, f32::NAN), &area.outer));
    assert_eq!(distance_to_area(nowhere, &area), f32::INFINITY);
}

/// Пустое кольцо — не площадь: точка вне его, расстояние — бесконечность, а не
/// паника переполнения `len() - 1` или деления на нуль по модулю.
#[test]
fn an_empty_ring_is_nowhere() {
    let empty = crate::fixture::building(Vec::new(), Vec::new());
    assert!(!point_in_polygon(Vec2::ZERO, &[]));
    assert!(!point_in_area(Vec2::ZERO, &empty));
    assert_eq!(distance_to_outline(Vec2::ZERO, &empty), f32::INFINITY);
}
