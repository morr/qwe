use super::*;
use qwe_osm::PolyArea;
use qwe_osm::fixture::{building, square};

/// Дом со **своей** высотой: этажность окрестности меряется тем же
/// `height_or_default`, так что тег снимает с теста зависимость от вывода.
fn house(at: Vec2, side: f32, height: f32) -> PolyArea {
    PolyArea {
        height: Some(height),
        ..building(square(at, side / 2.0), Vec::new())
    }
}

/// Пустая окрестность (стоянка у шоссе, промзона на краю карты) не меняет
/// правила по размеру — и витрина `car_gallery`, у которой домов нет вовсе,
/// строит ряды ровно как раньше.
#[test]
fn an_empty_neighbourhood_changes_nothing() {
    assert_eq!(fill_at(&Surroundings::new(&[]), Vec2::ZERO), 1.0);
}

#[test]
fn a_private_sector_parks_far_thinner_than_a_microdistrict() {
    let houses: Vec<PolyArea> = (0..20)
        .map(|i| house(Vec2::new(i as f32 * 20.0, 0.0), 10.0, 3.2))
        .collect();
    let slabs: Vec<PolyArea> = (0..6)
        .map(|i| house(Vec2::new(i as f32 * 40.0, 0.0), 28.0, 27.0))
        .collect();
    assert_eq!(
        fill_at(&Surroundings::new(&houses), Vec2::new(200.0, 0.0)),
        LOW_FILL
    );
    assert_eq!(
        fill_at(&Surroundings::new(&slabs), Vec2::new(100.0, 0.0)),
        HIGH_FILL
    );
}

/// Между двумя окрестностями чтение — плавная рампа, не скачок: граница
/// частного сектора и микрорайона обязана быть мягкой.
#[test]
fn the_reading_is_a_smooth_ramp_between_the_two() {
    let mid: Vec<PolyArea> = (0..4)
        .map(|i| house(Vec2::new(i as f32 * 30.0, 0.0), 20.0, 10.5))
        .collect();
    let fill = fill_at(&Surroundings::new(&mid), Vec2::new(45.0, 0.0));
    assert!(
        fill > LOW_FILL && fill < HIGH_FILL,
        "{fill} — середина шкалы"
    );
}

/// Дом за радиусом чтения не считается: башня в двух с половиной радиусах
/// не делает место микрорайоном.
#[test]
fn a_house_far_outside_the_reach_is_not_counted() {
    let scene = vec![
        house(Vec2::ZERO, 10.0, 3.0),
        house(Vec2::new(300.0, 0.0), 40.0, 30.0),
    ];
    assert_eq!(fill_at(&Surroundings::new(&scene), Vec2::ZERO), LOW_FILL);
}

/// Дворовой проезд смотрит в ту же рампу, что ряд и стоянка: ноль в частном
/// секторе, полная доля с пяти этажей.
#[test]
fn the_yard_reads_the_same_ramp() {
    assert_eq!(storey_share(LOW_STOREYS), 0.0);
    assert_eq!(storey_share(1.0), 0.0);
    assert_eq!(storey_share(HIGH_STOREYS), 1.0);
    assert!((storey_share(3.5) - 0.5).abs() < 1e-6);
}
