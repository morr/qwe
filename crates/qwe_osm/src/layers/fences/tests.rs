//! Слой оград, собранный без мира: проёмы, настилы мостов и тень.
//!
//! Эти тесты родились вместе со швом `mesh_fences`, ещё когда слой лежал в
//! игре и собирался внутри системы Bevy: в модуле лежали и вырезание проёмов,
//! и правило полутени, а достать их из теста было нечем. Со слоем они приехали
//! в крейт; имена, место в z-лестнице и материал слоя проверяет адаптер
//! (`src/map/fences/tests.rs`).

use super::*;
use crate::fixture;
use crate::model::distance_to_segment;
use crate::sun::default_sun;

fn fence_across(from: Vec2, to: Vec2) -> FenceLine {
    fixture::fence(vec![from, to])
}

/// Ближняя ступень — та, где ограда рисуется настоящей доской.
const NEAR: usize = 0;
/// Дальняя ступень — забор не рисуется вовсе.
const FAR: usize = FENCE_LODS.len() - 1;

/// Лестница расширяет линию с отдалением и обрывается нулевой шириной:
/// каждый следующий порог дальше, каждая следующая линия шире — до последней.
#[test]
fn the_ladder_widens_the_line_and_then_drops_it() {
    for pair in FENCE_LODS.windows(2) {
        let (here, next) = (&pair[0], &pair[1]);
        assert!(
            next.max_zoom > here.max_zoom,
            "пороги ступеней идут вперёд: {} затем {}",
            here.max_zoom,
            next.max_zoom
        );
        if next.width > 0.0 {
            assert!(
                next.width > here.width,
                "линия с отдалением только шире: {} затем {} м",
                here.width,
                next.width
            );
        }
    }
    assert!(FENCE_LODS[0].width > 0.0, "вблизи ограда рисуется");
    assert_eq!(FENCE_LODS[FAR].width, 0.0, "дальняя ступень снимает слой");
    assert!(FENCE_LODS[FAR].max_zoom.is_infinite());
}

#[test]
fn a_road_through_a_fence_breaks_it_into_pieces() {
    let fence = fence_across(Vec2::new(100.0, 100.0), Vec2::new(200.0, 100.0));
    let across = fixture::street(vec![Vec2::new(150.0, 40.0), Vec2::new(150.0, 160.0)], 8.0);

    let (_, whole) = mesh_fences(NEAR, std::slice::from_ref(&fence), &[]);
    let (_, cut) = mesh_fences(NEAR, std::slice::from_ref(&fence), &[across]);

    assert_eq!(whole.pieces, 1, "ограду без дорог резать нечем");
    assert!(
        cut.pieces > whole.pieces,
        "дорога сквозь ограду обязана открыть проём: {} кусков против {}",
        cut.pieces,
        whole.pieces
    );
}

#[test]
fn a_road_along_a_fence_leaves_it_whole() {
    let fence = fence_across(Vec2::new(100.0, 100.0), Vec2::new(200.0, 100.0));
    // улица параллельно ограде и в стороне от неё: сквозь ограду не идёт
    let along = fixture::street(vec![Vec2::new(100.0, 140.0), Vec2::new(200.0, 140.0)], 8.0);

    let (_, report) = mesh_fences(NEAR, std::slice::from_ref(&fence), &[along]);

    assert_eq!(
        report.pieces, 1,
        "дорога вдоль ограды не проходит сквозь неё и резать её не должна"
    );
}

/// Мост над оградой: на настиле не остаётся **ничего** — ни линии, ни тени.
///
/// Тень тут и есть суть. Линию снимает вырезанный кусок, а свип вытекает на
/// полотно **сбоку**, из-под торца соседнего куска, и его снимает только
/// булева разность: вырез считается по кромке нарисованного моста
/// (`curb_reach` — настил с бордюром), и ни одна вершина слоя внутрь неё не
/// попадает.
#[test]
fn nothing_of_a_fence_is_drawn_on_a_bridge_deck() {
    let _sun = default_sun();
    let fence = fence_across(Vec2::new(100.0, 100.0), Vec2::new(200.0, 100.0));
    let bridge = fixture::bridge(vec![Vec2::new(150.0, 40.0), Vec2::new(150.0, 160.0)], 16.0);

    let (builder, report) = mesh_fences(
        NEAR,
        std::slice::from_ref(&fence),
        std::slice::from_ref(&bridge),
    );

    assert_eq!(report.pieces, 2, "настил обязан разрезать ограду: {report}");
    let reach = bridge.curb_reach();
    for point in builder.positions_for_test() {
        let at = Vec2::new(point[0], point[1]);
        let off = distance_to_segment(at, bridge.points[0], bridge.points[1]);
        assert!(off >= reach - 0.01, "на настиле: {at}, {off} м от осевой");
    }
}

/// Сквозная решётка тени не отбрасывает: метровая решётка посреди проспекта
/// (Советская в Туле) сплошной тенью ложилась на асфальт тёмным бруском.
/// Линия остаётся, и ни одна вершина слоя не отходит от оси дальше
/// полуширины ленты.
#[test]
fn a_railing_casts_no_shadow() {
    let _sun = default_sun();
    let (from, to) = (Vec2::new(100.0, 100.0), Vec2::new(200.0, 100.0));
    let railing = FenceLine {
        kind: FenceKind::Railing,
        ..fence_across(from, to)
    };

    let (builder, report) = mesh_fences(NEAR, &[railing], &[]);

    assert!(report.vertices > 0, "решётка не нарисована вовсе");
    let half = report.width / 2.0;
    for point in builder.positions_for_test() {
        let off = distance_to_segment(Vec2::new(point[0], point[1]), from, to);
        assert!(
            off <= half + 0.01,
            "тень решётки: {point:?}, {off} м от оси"
        );
    }
    let (_, fence) = mesh_fences(NEAR, &[fence_across(from, to)], &[]);
    assert!(fence.vertices > report.vertices, "у забора тень есть");
}

/// Дальняя ступень — ни линии, ни тени, ни стадий; ограда на входе всё равно
/// посчитана: ноль кусков — это решение ступени, а не пустая карта, и
/// строка отчёта говорит ровно это.
#[test]
fn the_far_step_draws_nothing_and_says_so() {
    let fences = [fence_across(
        Vec2::new(100.0, 100.0),
        Vec2::new(200.0, 100.0),
    )];

    let (builder, report) = mesh_fences(FAR, &fences, &[]);

    assert_eq!(
        report.width, 0.0,
        "дальняя ступень обязана быть нулевой ширины"
    );
    assert!(builder.is_empty());
    assert_eq!(report.vertices, 0);
    assert_eq!(report.pieces, 0);
    assert_eq!(report.lines, 1);
    assert_eq!(report.to_string(), "fences: hidden (1 lines)");
}

#[test]
fn an_empty_map_builds_no_geometry() {
    let (builder, report) = mesh_fences(NEAR, &[], &[]);

    assert_eq!(report.lines, 0);
    assert!(builder.is_empty());
    assert_eq!(report.vertices, 0);
    assert_eq!(report.pieces, 0);
}
