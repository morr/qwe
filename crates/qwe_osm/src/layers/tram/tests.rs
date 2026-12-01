use super::*;
use crate::fixture;

#[test]
fn tram_lods_step_up_with_zoom() {
    for pair in TRAM_LODS.windows(2) {
        assert!(pair[0].max_zoom < pair[1].max_zoom);
        assert!(pair[0].line_width < pair[1].line_width);
    }
    assert_eq!(TRAM_LODS[TRAM_LODS.len() - 1].max_zoom, f32::INFINITY);
}

/// На общем плане города шпалы исчезают, как в 2ГИС.
#[test]
fn far_step_drops_ties() {
    assert!(TRAM_LODS[TRAM_LODS.len() - 1].tie.is_none());
}

/// Смена ступени и правда меняет геометрию: вблизи линия тоньше (шпалы торчат,
/// но общий размах всё равно меньше дальней ленты), а дальняя ступень — голая
/// лента без единой вершины шпал.
#[test]
fn tram_mesh_narrows_and_sheds_ties_per_step() {
    let points = [Vec2::ZERO, Vec2::new(100.0, 0.0)];

    let extent = |builder: &MeshBuilder| {
        builder
            .positions_for_test()
            .iter()
            .map(|position| position[1])
            .fold(f32::NEG_INFINITY, f32::max)
    };

    let far_lod = &TRAM_LODS[TRAM_LODS.len() - 1];
    let mut near = MeshBuilder::default();
    push_tram(&mut near, &points, &TRAM_LODS[0]);
    let mut far = MeshBuilder::default();
    push_tram(&mut far, &points, far_lod);

    assert!(extent(&near) < extent(&far));

    let mut bare_far = MeshBuilder::default();
    bare_far.push_ribbon(
        &points,
        false,
        far_lod.line_width,
        TRAM_COLOR.to_linear(),
        TRAM_JOIN,
        TRAM_CAP,
    );
    assert_eq!(far.vertex_count(), bare_far.vertex_count());

    let mut bare_near = MeshBuilder::default();
    bare_near.push_ribbon(
        &points,
        false,
        TRAM_LODS[0].line_width,
        TRAM_COLOR.to_linear(),
        TRAM_JOIN,
        TRAM_CAP,
    );
    assert!(near.vertex_count() > bare_near.vertex_count());
}

// --- слой целиком ------------------------------------------------------
//
// Тесты на `mesh_tram`. До шва слой собирался внутри системы Bevy, и тумблер
// видимости проверить было нечем вовсе: он жил в самой системе, за ранним
// возвратом.

/// Ближняя ступень: и линия, и шпалы.
const NEAR: usize = 0;

fn tram_line() -> RailLine {
    RailLine {
        kind: RailKind::Tram,
        ..fixture::rail(vec![Vec2::new(100.0, 100.0), Vec2::new(600.0, 100.0)], 1.2)
    }
}

#[test]
fn the_toggle_off_draws_nothing() {
    let (drawn, report) = mesh_tram(NEAR, false, &[tram_line()]);

    // не ранний выход у вызывающего: слой описан и пуст, а деспавн в адаптере
    // игры безусловен — забыть его негде
    assert!(drawn.is_empty());
    assert_eq!(report.vertices, 0);
    // «слой снят» — это состояние отчёта, а не ноль в счётчике: путь на карте
    // есть, его просто не нарисовали
    assert!(report.hidden);
    assert_eq!(report.tracks, 1);
    assert_eq!(report.to_string(), "tram meshing: hidden (1 tracks)");
}

#[test]
fn an_ordinary_track_is_left_to_the_rail_layer() {
    let heavy = fixture::rail(vec![Vec2::new(100.0, 100.0), Vec2::new(600.0, 100.0)], 5.0);
    let (drawn, report) = mesh_tram(NEAR, true, &[heavy]);

    assert_eq!(
        report.tracks, 0,
        "обычный путь рисует свой слой, `layers::rail`"
    );
    assert_eq!(report.vertices, 0);
    assert!(drawn.is_empty());
}
