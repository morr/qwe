//! Факты тегов деревьев — то, что разбор оставляет на [`MapData`]: ряды
//! (`natural=tree_row`) со своим шагом и ноды (`natural=tree`) с радиусом
//! кроны. Посадки здесь нет — сажает игра (`map/trees/planting.rs`).

use super::fixtures::{CENTER, corners, tree_row, window};
use crate::fixture::Overpass;

/// `natural=tree_row` доезжает до `MapData::tree_rows` как открытая
/// полилиния: тег в OSM всегда на way, кольцом почти не бывает — ряд не
/// разбирается как площадь. Шага в тегах нет — его задаёт ползунок плотности.
#[test]
fn parses_tree_rows_as_open_polylines() {
    let map = tree_row(&[("natural", "tree_row")]);
    let (sw, se, ..) = corners(super::fixtures::HALF);

    let [row] = map.tree_rows.as_slice() else {
        panic!("ровно один ряд: {:?}", map.tree_rows)
    };
    assert_eq!(row.points.len(), 2, "ряд — отрезок сцены, не кольцо");
    assert!(
        row.points[0].distance(sw) < 1.0 && row.points[1].distance(se) < 1.0,
        "вершины ряда уехали: {:?}",
        row.points
    );
    assert!(row.spacing.is_none());
    assert!(row.radius.is_none());
}

/// Шаг из данных: `count` растягивается на длину ряда — между деревьями, а
/// не от начала до конца.
#[test]
fn tree_row_count_tag_fixes_the_spacing() {
    let map = tree_row(&[("natural", "tree_row"), ("count", "5")]);

    let row = &map.tree_rows[0];
    let length = row.points[0].distance(row.points[1]);
    let spacing = row.spacing.expect("count даёт шаг");
    assert!((spacing - length / 4.0).abs() < 1e-2);
}

/// Мусорные значения тегов не должны становиться шагом посадки:
/// `spacing=0.1` смыкает кроны в сплошную кляксу, `count=1` не задаёт шага
/// вовсе, `diameter_crown=50` — это не крона. Ряд остаётся без шага и без
/// радиуса — живёт по ползунку.
#[test]
fn implausible_tree_row_tags_are_ignored() {
    for tags in [
        &[("natural", "tree_row"), ("spacing", "0.1")],
        &[("natural", "tree_row"), ("count", "1")],
        &[("natural", "tree_row"), ("diameter_crown", "50")],
    ] {
        let map = tree_row(tags);
        assert!(map.tree_rows[0].spacing.is_none(), "{tags:?}");
        assert!(map.tree_rows[0].radius.is_none(), "{tags:?}");
    }
}

/// Нода `natural=tree` доезжает до `MapData::tree_nodes` на своём месте;
/// `diameter_crown` задаёт радиус кроны — половину диаметра.
#[test]
fn parses_standalone_tree_nodes() {
    let map = Overpass::new(window())
        .node(&[("natural", "tree"), ("diameter_crown", "10")], CENTER)
        .parse();

    let [node] = map.tree_nodes.as_slice() else {
        panic!("ровно одна нода: {:?}", map.tree_nodes)
    };
    assert!(node.pos.distance(CENTER) < 1.0, "{:?}", node.pos);
    assert_eq!(node.radius, Some(5.0));
}
