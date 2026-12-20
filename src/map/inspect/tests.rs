use super::*;
use crate::map::roads::{DrawnPiece, PieceKind};
use crate::map::trees::PlantedTrees;
use crate::map::z::Z_ROAD_VERGE_YARD;
use qwe_osm::fixture;
use qwe_osm::model::{
    AreaKind, AreaLayer, KerbParking, RoadArea, RoadAreaKind, RoadClass, WaterKind, WaterLine,
};
use qwe_osm_loader::fixture::{Overpass, window};

/// Запрос с дефолтным стилем дорог — все выведенные полосы отвечают.
fn query(index: &InspectIndex, map: &WorldMap, tree_density: f32, at: Vec2) -> Vec<Hit> {
    index.hits(map, tree_density, &RoadStyle::default(), at)
}

#[test]
fn a_point_inside_the_feature_hits_it() {
    let map = WorldMap::new(MapData {
        buildings: vec![fixture::building(
            fixture::square(Vec2::new(100.0, 100.0), 10.0),
            vec![],
        )],
        roads: vec![fixture::street(
            vec![Vec2::new(80.0, 100.0), Vec2::new(120.0, 100.0)],
            8.0,
        )],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);

    // внутри здания и внутри полотна дороги: здание сверху
    let hits = query(&index, &map, 0.0, Vec2::new(100.0, 102.0));
    let labels: Vec<&str> = hits.iter().map(|hit| hit.label.as_str()).collect();
    assert_eq!(
        labels,
        vec!["building", "road residential 8.0 m, sidewalks"]
    );
    assert!(hits[0].z > hits[1].z);

    // внутри здания, но за краем полос тротуара: дороги в ответе нет
    let (_, sidewalk_edge, _) = band_edges(0.0);
    let hits = query(
        &index,
        &map,
        0.0,
        Vec2::new(100.0, 100.0 + sidewalk_edge + 0.1),
    );
    let labels: Vec<&str> = hits.iter().map(|hit| hit.label.as_str()).collect();
    assert_eq!(labels, vec!["building"]);
}

#[test]
fn a_point_outside_every_feature_hits_nothing() {
    let map = WorldMap::new(MapData {
        buildings: vec![fixture::building(
            fixture::square(Vec2::new(100.0, 100.0), 10.0),
            vec![],
        )],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let hits = query(&index, &map, 0.0, Vec2::new(200.0, 200.0));
    assert!(hits.is_empty());
}

/// Кольцо или звено с вершиной вне чисел не индексируется: такая рамка рвёт
/// сетку в debug — Failed на каждом старте с принятым битым снапшотом.
#[test]
fn a_ring_or_link_outside_the_numbers_is_not_indexed() {
    let mut broken = fixture::square(Vec2::new(300.0, 300.0), 10.0);
    broken[2] = Vec2::INFINITY;
    let map = WorldMap::new(MapData {
        buildings: vec![
            fixture::building(fixture::square(Vec2::new(100.0, 100.0), 10.0), vec![]),
            fixture::building(broken, vec![]),
        ],
        rails: vec![fixture::rail(vec![Vec2::NAN, Vec2::new(200.0, 100.0)], 1.5)],
        ..default()
    });
    let piece = DrawnPiece {
        contour: vec![
            Vec2::INFINITY,
            Vec2::new(400.0, 400.0),
            Vec2::new(410.0, 410.0),
        ],
        holes: vec![],
        kind: PieceKind::VergePaving,
        road: None,
        z: Z_ROAD_VERGE_YARD,
    };
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[piece]);

    // целое здание на месте и находится; битое звено — вне сетки
    let hits = query(&index, &map, 0.0, Vec2::new(100.0, 100.0));
    assert_eq!(hits.iter().filter(|hit| hit.label == "building").count(), 1);
    let at = Vec2::new(200.0, 100.0);
    assert_eq!(index.lines.near_each(at, at).count(), 0);
}

#[test]
fn a_hole_punches_the_answer_through() {
    let map = WorldMap::new(MapData {
        buildings: vec![fixture::building(
            fixture::square(Vec2::new(100.0, 100.0), 10.0),
            vec![fixture::square(Vec2::new(100.0, 100.0), 4.0)],
        )],
        water: vec![fixture::water_area(
            fixture::square(Vec2::new(100.0, 100.0), 3.0),
            vec![],
        )],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let hits = query(&index, &map, 0.0, Vec2::new(100.0, 100.0));
    let labels: Vec<&str> = hits.iter().map(|hit| hit.label.as_str()).collect();
    // сквозь дыру здания видна вода под ним
    assert_eq!(labels, vec!["water"]);
}

#[test]
fn a_bridge_road_answers_as_a_bridge_layer() {
    let map = WorldMap::new(MapData {
        roads: vec![fixture::bridge(
            vec![Vec2::new(0.0, 50.0), Vec2::new(60.0, 50.0)],
            8.0,
        )],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let hits = query(&index, &map, 0.0, Vec2::new(30.0, 50.0));
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].label, "road residential 8.0 m, bridge, sidewalks");
    assert_eq!(hits[0].z, Z_BRIDGE);
}

#[test]
fn a_bridge_rail_answers_as_a_bridge_layer() {
    // путь на путепроводе рисуется поверх настила слоя мостов
    // (`rail.rs`: Z_RAIL_BRIDGE против наземного Z_RAIL); трамвай рисуется
    // одним слоем и на мосту тоже (`map/tram.rs` без ветвления)
    let ground = fixture::rail(vec![Vec2::new(0.0, 0.0), Vec2::new(50.0, 0.0)], 3.0);
    let mut deck = fixture::rail(vec![Vec2::new(0.0, 60.0), Vec2::new(50.0, 60.0)], 3.0);
    deck.bridge = true;
    let mut tram = fixture::rail(vec![Vec2::new(0.0, 120.0), Vec2::new(50.0, 120.0)], 3.0);
    tram.kind = RailKind::Tram;
    tram.bridge = true;
    let map = WorldMap::new(MapData {
        rails: vec![ground, deck, tram],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);

    let hits = query(&index, &map, 0.0, Vec2::new(25.0, 0.0));
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].z, Z_RAIL);

    let hits = query(&index, &map, 0.0, Vec2::new(25.0, 60.0));
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].label, "rail");
    assert_eq!(hits[0].z, Z_RAIL_BRIDGE);

    let hits = query(&index, &map, 0.0, Vec2::new(25.0, 120.0));
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].label, "tram");
    assert_eq!(hits[0].z, Z_TRAM);
}

#[test]
fn a_footway_path_is_not_named_twice() {
    // у пеших путей имя класса `highway` совпадает с классом дороги:
    // подпись «path 3.0 m», а не «path path 3.0 m»
    let way = RoadLine {
        class: RoadClass::Alley,
        highway: Highway::Path,
        sidewalks: [SidewalkSide::None; 2],
        ..fixture::street(vec![Vec2::new(0.0, 0.0), Vec2::new(50.0, 0.0)], 3.0)
    };
    let map = WorldMap::new(MapData {
        roads: vec![way],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let hits = query(&index, &map, 0.0, Vec2::new(25.0, 0.0));
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].label, "path 3.0 m");
}

#[test]
fn a_culvert_is_not_drawn_so_it_is_not_a_hit() {
    // труба (`tunnel=culvert`) не рисуется вовсе — в ответе пробы ей не место
    let map = WorldMap::new(MapData {
        water_lines: vec![WaterLine {
            points: vec![Vec2::new(0.0, 0.0), Vec2::new(50.0, 0.0)],
            width: 2.5,
            kind: WaterKind::Stream,
            tunnel: true,
            osm_id: None,
        }],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let hits = query(&index, &map, 0.0, Vec2::new(25.0, 0.0));
    assert!(hits.is_empty());
}

#[test]
fn an_open_waterway_is_a_hit() {
    let map = WorldMap::new(MapData {
        water_lines: vec![WaterLine {
            points: vec![Vec2::new(0.0, 0.0), Vec2::new(50.0, 0.0)],
            width: 2.5,
            kind: WaterKind::Stream,
            tunnel: false,
            osm_id: None,
        }],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let hits = query(&index, &map, 0.0, Vec2::new(25.0, 0.5));
    assert_eq!(hits[0].label, "waterway stream 2.5 m");
}

#[test]
fn trees_answer_by_the_density_prefix() {
    let map = WorldMap {
        map: MapData::default(),
        trees: PlantedTrees::of([
            (Vec2::new(100.0, 100.0), 4.0, 0.0),
            (Vec2::new(120.0, 100.0), 4.0, 0.7),
        ]),
    };
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);

    // порог 0.7 выше плотности 0.5 — дерева в ответе нет
    let hits = query(&index, &map, 0.5, Vec2::new(120.0, 100.0));
    assert!(hits.is_empty());
    // при плотности 0.8 видно уже всё
    let hits = query(&index, &map, 0.8, Vec2::new(120.0, 100.0));
    assert_eq!(hits[0].label, "tree");
}

#[test]
fn duplicates_of_one_kind_collapse() {
    let map = WorldMap::new(MapData {
        grass: vec![
            fixture::area(
                AreaKind::Grass,
                fixture::square(Vec2::new(100.0, 100.0), 20.0),
            ),
            fixture::area(
                AreaKind::Grass,
                fixture::square(Vec2::new(100.0, 100.0), 10.0),
            ),
        ],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let hits = query(&index, &map, 0.0, Vec2::new(100.0, 100.0));
    // две травы одного места — одна находка, земля фоном не считается
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].label, "grass");
}

/// Улица вдоль x на оси `y`: ширина 8, тротуар и обочина по аргументам.
fn banded_street(y: f32, verges: [f32; 2], sidewalks: [SidewalkSide; 2]) -> RoadLine {
    RoadLine {
        verges,
        sidewalks,
        ..fixture::street(vec![Vec2::new(0.0, y), Vec2::new(1000.0, y)], 8.0)
    }
}

/// Улица с карманом у бордюра по тегу `parking:<side>` — обе стороны.
fn pocket_street(y: f32) -> RoadLine {
    RoadLine {
        parking: [KerbParking::Pocket; 2],
        ..fixture::street(vec![Vec2::new(0.0, y), Vec2::new(200.0, y)], 8.0)
    }
}

/// Улица с карманом у бордюра по правилу — магистраль с тротуаром, но
/// без тега `parking:<side>`: карманы кладёт правило (`sparse_pockets`)
/// по ГПСЧ от первой точки, редкие и короткие, не вдоль всей стороны.
fn rule_pocket_street(y: f32) -> RoadLine {
    RoadLine {
        parking: [KerbParking::Untagged; 2],
        highway: Highway::Secondary,
        ..fixture::street(vec![Vec2::new(0.0, y), Vec2::new(200.0, y)], 8.0)
    }
}

/// Кромки полос такой улицы — расстояния от оси, м: полотно, край
/// тротуара, край обочины.
fn band_edges(verge: f32) -> (f32, f32, f32) {
    let half = 4.0;
    let band = qwe_osm::model::sidewalk_band(8.0);
    (half, half + band, half + band + verge)
}

/// Прямоугольный кусок обочины для тестов сетки кусков: полоса от кромки
/// тротуара (`y0`) до внешнего края (`y1`) на стороне `side` (+1.0 — сторона
/// 0, −1.0 — сторона 1) дороги `road` (улица тестов лежит на y = 70).
fn verge_piece(x0: f32, x1: f32, y0: f32, y1: f32, side: f32, road: u32) -> DrawnPiece {
    DrawnPiece {
        contour: vec![
            Vec2::new(x0, 70.0 + side * y0),
            Vec2::new(x1, 70.0 + side * y0),
            Vec2::new(x1, 70.0 + side * y1),
            Vec2::new(x0, 70.0 + side * y1),
        ],
        holes: vec![],
        kind: PieceKind::VergeYard,
        road: Some(road),
        z: Z_ROAD_VERGE_YARD,
    }
}

/// База из лоад-потока (`prebuild`) с догонкой кусков (`apply_pieces`)
/// отвечает как полный `rebuild` — на сетке точек, покрывающей здание,
/// воду, дорогу, дерево и кусок обочины. Шов деления индекса: у полного
/// rebuild флаг ожидания снят, у базы после догонки — тоже.
#[test]
fn prebuild_with_pieces_applied_answers_like_a_full_rebuild() {
    let map = WorldMap {
        map: MapData {
            buildings: vec![fixture::building(
                fixture::square(Vec2::new(100.0, 100.0), 10.0),
                vec![],
            )],
            water: vec![fixture::water_area(
                fixture::square(Vec2::new(140.0, 100.0), 8.0),
                vec![],
            )],
            roads: vec![fixture::street(
                vec![Vec2::new(80.0, 70.0), Vec2::new(120.0, 70.0)],
                8.0,
            )],
            ..default()
        },
        trees: PlantedTrees::of([(Vec2::new(100.0, 140.0), 4.0, 0.0)]),
    };
    let pieces = vec![verge_piece(84.0, 120.0, 2.0, 5.0, 1.0, 0)];
    let full = InspectIndex::rebuild(&map, &RoadShape::default(), &pieces);
    let split = {
        let mut index = InspectIndex::prebuild(&map, &RoadShape::default());
        index.apply_pieces(&pieces);
        index
    };

    assert!(full.pending_shape.is_none());
    assert!(split.pending_shape.is_none());
    for x in [80.0, 100.0, 105.0, 112.0, 140.0] {
        for y in [65.0, 70.0, 74.0, 100.0, 140.0] {
            let at = Vec2::new(x, y);
            assert_eq!(
                query(&full, &map, 0.5, at),
                query(&split, &map, 0.5, at),
                "расхождение в точке {at:?}"
            );
        }
    }
}

/// Куски догоняются без полной пересборки в двух случаях: база из лоад-потока
/// ждёт их (с ней приезжает та карта, под которую она собрана, — пометка карты
/// не повод собирать её заново), или своя база при смене одних кусков (вход в
/// мир кладёт куски кадром позже базы: ≈200 мс полной пересборки впустую).
/// Карта или форма у своей базы, база под иной формой или не собрана — полная.
#[test]
fn catch_up_applies_pieces_alone_on_a_waiting_or_untouched_base() {
    use super::{CatchUp, catch_up};
    for map_changed in [false, true] {
        for shape_changed in [false, true] {
            for pieces_changed in [false, true] {
                for base_waiting in [false, true] {
                    for base_own in [false, true] {
                        let changed = map_changed || shape_changed || pieces_changed;
                        let pieces_alone = base_own && !map_changed && !shape_changed;
                        let expected = match (changed, base_waiting, pieces_alone) {
                            (false, ..) => CatchUp::None,
                            (true, true, ..) | (true, false, true) => CatchUp::Pieces,
                            (true, false, false) => CatchUp::Full,
                        };
                        assert_eq!(
                            catch_up(
                                map_changed,
                                shape_changed,
                                pieces_changed,
                                base_waiting,
                                base_own
                            ),
                            expected,
                            "map {map_changed}, shape {shape_changed}, pieces {pieces_changed}, \
                             base waiting {base_waiting}, base own {base_own}"
                        );
                    }
                }
            }
        }
    }
}

/// Карман у бордюра — находка индекса и подсвечивается: контура в
/// `MapData` нет, его вывел закон стоянки по тегу `parking:<side>`.
#[test]
fn a_kerb_pocket_answers_as_a_hit_and_highlights() {
    let map = WorldMap::new(MapData {
        roads: vec![pocket_street(70.0)],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);

    // середина кармана: за кромкой полотна, внутри его полной ширины
    let point = Vec2::new(100.0, 75.0);
    let hits = query(&index, &map, 0.0, point);
    let pocket = hits
        .iter()
        .find(|hit| hit.label.starts_with("parking pocket"))
        .unwrap_or_else(|| panic!("кармана нет в ответе: {hits:?}"));
    assert!(pocket.label.contains("tagged"), "{}", pocket.label);

    // подсветка рисует тот же полигон, на который находка отвечает
    let shapes = feature_shape(&index, &map, &RoadStyle::default(), pocket.feature)
        .unwrap_or_else(|| panic!("у кармана нет формы"));
    assert!(point_in_polygon(point, &shapes[0].outer));
}

/// Карман по правилу — та же находка с подсветкой, но подпись без
/// «tagged»: тега `parking:<side>` у улицы нет, причину вывело правило.
/// Где именно встал карман, решает ГПСЧ правила, — точка запроса
/// берётся из того же контура, а не с потолка.
#[test]
fn a_rule_pocket_answers_without_the_tagged_mark() {
    let map = WorldMap::new(MapData {
        roads: vec![rule_pocket_street(70.0)],
        ..default()
    });
    let outlines = kerb_pocket_outlines(&map, &RoadShape::default());
    let Some(outline) = outlines.first() else {
        panic!("правило не положило карман на улицу");
    };
    let point = outline.contour.iter().sum::<Vec2>() / outline.contour.len() as f32;

    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let hits = query(&index, &map, 0.0, point);
    let pocket = hits
        .iter()
        .find(|hit| hit.label.starts_with("parking pocket"))
        .unwrap_or_else(|| panic!("кармана нет в ответе: {hits:?}"));
    assert_eq!(pocket.label, "parking pocket (auto, inferred)");

    // подсветка рисует тот же полигон, на который находка отвечает
    let shapes = feature_shape(&index, &map, &RoadStyle::default(), pocket.feature)
        .unwrap_or_else(|| panic!("у кармана нет формы"));
    assert!(point_in_polygon(point, &shapes[0].outer));
}

#[test]
fn a_sidewalk_band_answers_inside_itself_and_not_beyond() {
    let map = WorldMap::new(MapData {
        roads: vec![banded_street(70.0, [0.0; 2], [SidewalkSide::Inferred; 2])],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let (_, sidewalk_edge, _) = band_edges(0.0);

    // внутри полосы — тротуар дорисован дорогой, слой тротуаров
    let hits = query(
        &index,
        &map,
        0.0,
        Vec2::new(500.0, 70.0 + sidewalk_edge - 0.1),
    );
    let sidewalks: Vec<&Hit> = hits
        .iter()
        .filter(|hit| hit.label.starts_with("sidewalk"))
        .collect();
    assert_eq!(sidewalks.len(), 1);
    assert_eq!(sidewalks[0].label, "sidewalk (auto, inferred)");
    assert_eq!(sidewalks[0].z, Z_SIDEWALK);

    // за краем полосы ответа нет — дороги под точкой тоже
    let hits = query(
        &index,
        &map,
        0.0,
        Vec2::new(500.0, 70.0 + sidewalk_edge + 0.1),
    );
    assert!(hits.is_empty());
}

#[test]
fn a_one_sided_sidewalk_answers_only_on_its_side() {
    // тротуар по тегу слева (по ходу точек — +y), справа снят разбором:
    // сторона None находки не даёт вовсе
    let map = WorldMap::new(MapData {
        roads: vec![banded_street(
            70.0,
            [0.0; 2],
            [SidewalkSide::Tagged, SidewalkSide::None],
        )],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let (_, sidewalk_edge, _) = band_edges(0.0);
    let offset = sidewalk_edge - 0.1;

    let hits = query(&index, &map, 0.0, Vec2::new(500.0, 70.0 + offset));
    assert_eq!(hits[0].label, "sidewalk (auto, tagged)");
    let hits = query(&index, &map, 0.0, Vec2::new(500.0, 70.0 - offset));
    assert!(hits.is_empty());
}

#[test]
fn tagged_and_inferred_sides_label_their_reason() {
    let map = WorldMap::new(MapData {
        roads: vec![
            banded_street(70.0, [0.0; 2], [SidewalkSide::Tagged; 2]),
            banded_street(500.0, [0.0; 2], [SidewalkSide::Inferred; 2]),
        ],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let (_, sidewalk_edge, _) = band_edges(0.0);

    let hits = query(
        &index,
        &map,
        0.0,
        Vec2::new(500.0, 70.0 + sidewalk_edge - 0.1),
    );
    assert!(
        hits.iter()
            .any(|hit| hit.label == "sidewalk (auto, tagged)")
    );
    let hits = query(
        &index,
        &map,
        0.0,
        Vec2::new(500.0, 500.0 + sidewalk_edge - 0.1),
    );
    assert!(
        hits.iter()
            .any(|hit| hit.label == "sidewalk (auto, inferred)")
    );
}

#[test]
fn the_sidewalks_knob_hides_the_generated_bands() {
    let map = WorldMap::new(MapData {
        roads: vec![banded_street(70.0, [0.0; 2], [SidewalkSide::Inferred; 2])],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let (_, sidewalk_edge, _) = band_edges(0.0);
    let style = RoadStyle {
        sidewalks: false,
        ..RoadStyle::default()
    };

    let hits = index.hits(
        &map,
        0.0,
        &style,
        Vec2::new(500.0, 70.0 + sidewalk_edge - 0.1),
    );
    assert!(hits.is_empty());
}

#[test]
fn a_verge_piece_answers_up_to_its_outer_edge() {
    let map = WorldMap::new(MapData {
        roads: vec![banded_street(70.0, [2.0; 2], [SidewalkSide::Inferred; 2])],
        ..default()
    });
    let (_, sidewalk_edge, verge_edge) = band_edges(2.0);
    let piece = verge_piece(490.0, 510.0, sidewalk_edge, verge_edge, 1.0, 0);
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[piece]);

    // за краем тротуара — нарисованная полоса обочины, ответ ведёт кусок
    let hits = query(&index, &map, 0.0, Vec2::new(500.0, 70.0 + verge_edge - 0.1));
    assert_eq!(hits[0].label, "verge yard (auto)");
    assert_eq!(hits[0].z, Z_ROAD_VERGE_YARD);
    assert_eq!(hits[0].src, HitSource::Generated(HitReason::Inferred));

    // за внешним краем куска ответа нет
    let hits = query(&index, &map, 0.0, Vec2::new(500.0, 70.0 + verge_edge + 0.1));
    assert!(hits.is_empty());
}

#[test]
fn the_outer_edge_of_a_long_piece_is_found_across_the_cell_line() {
    // полнота сетки кусков: полоса вставляется по своим габаритам и
    // дотягивается до y = 62.3 — за границу ячейки 64, которую прежний
    // pad дорог (width/2 = 4) не задевал вовсе
    let map = WorldMap::new(MapData {
        roads: vec![banded_street(70.0, [2.0; 2], [SidewalkSide::Inferred; 2])],
        ..default()
    });
    let (_, sidewalk_edge, verge_edge) = band_edges(2.0);
    // сторона 1 (−y): полоса дотягивается вниз, за границу ячейки 64
    let piece = verge_piece(490.0, 510.0, sidewalk_edge, verge_edge, -1.0, 0);
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[piece]);

    let hits = query(
        &index,
        &map,
        0.0,
        Vec2::new(500.0, 70.0 - verge_edge + 0.01),
    );
    assert!(hits.iter().any(|hit| hit.label == "verge yard (auto)"));
}

#[test]
fn an_osm_walkway_and_a_generated_sidewalk_are_two_rows() {
    let map = WorldMap::new(MapData {
        roads: vec![banded_street(70.0, [0.0; 2], [SidewalkSide::Inferred; 2])],
        road_areas: vec![RoadArea {
            outline: fixture::rect(Vec2::new(495.0, 72.0), Vec2::new(510.0, 80.0)),
            kind: RoadAreaKind::Walkway,
            osm_id: None,
        }],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let (_, sidewalk_edge, _) = band_edges(0.0);

    // OSM-площадь дорожки и дорисованный тротуар — разные находки,
    // пусть и на одном слое
    let hits = query(
        &index,
        &map,
        0.0,
        Vec2::new(500.0, 70.0 + sidewalk_edge - 0.5),
    );
    let labels: Vec<&str> = hits.iter().map(|hit| hit.label.as_str()).collect();
    assert!(labels.contains(&"walkway"));
    assert!(labels.contains(&"sidewalk (auto, inferred)"));
}

#[test]
fn identical_bands_of_two_roads_collapse() {
    // две улицы в девяти метрах: точка посередине лежит в полосе тротуара
    // обеих — одинаковые находки на одном слое схлопываются в одну
    let map = WorldMap::new(MapData {
        roads: vec![
            banded_street(65.5, [0.0; 2], [SidewalkSide::Inferred; 2]),
            banded_street(74.5, [0.0; 2], [SidewalkSide::Inferred; 2]),
        ],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);

    let hits = query(&index, &map, 0.0, Vec2::new(500.0, 70.0));
    let sidewalks = hits
        .iter()
        .filter(|hit| hit.label.starts_with("sidewalk"))
        .count();
    assert_eq!(sidewalks, 1);
}

#[test]
fn the_osm_id_prints_as_a_tail() {
    let hit = Hit {
        z: 1.0,
        label: "road residential 8.0 m".into(),
        src: HitSource::Osm,
        id: Some(179102449),
        feature: FeatureRef::Road(0),
    };
    assert_eq!(
        hit_line(&hit),
        "z    1.0  road residential 8.0 m #179102449"
    );
    // у находки без элемента хвоста нет
    let bare = Hit { id: None, ..hit };
    assert!(hit_line(&bare).ends_with("road residential 8.0 m"));
}

#[test]
fn a_pin_prints_with_a_p_lead() {
    // строка пина — колонки hit_line, но ведёт `p`: OCR `tools/shot_coords`
    // собирает только `z …` строки, пин с находками под курсором не путается
    let hit = Hit {
        z: 1.0,
        label: "road residential 8.0 m".into(),
        src: HitSource::Osm,
        id: Some(179102449),
        feature: FeatureRef::Road(0),
    };
    let line = pinned_line(&hit);
    assert!(line.starts_with("p "));
    assert!(!line.starts_with('z'));
    assert!(line.ends_with("road residential 8.0 m #179102449"));
    assert_eq!(
        line.strip_prefix("p").map(str::trim_start),
        hit_line(&hit).strip_prefix("z").map(str::trim_start)
    );
}

#[test]
fn the_z_column_keeps_the_ladders_fine_steps_distinct() {
    // слои лестницы различаются и на четвёртом знаке: краска 2.0005 над
    // полотном 2.0, износ 2.0002 против 2.0003 — прежние три знака `{:6.3}`
    // печатали все четыре одной цифрой «2.000»
    let hit = |z| Hit {
        z,
        label: "x".into(),
        src: HitSource::Osm,
        id: None,
        feature: FeatureRef::Road(0),
    };
    let depth = |line: &str| line[2..8].trim_start().to_string();
    let road = depth(&hit_line(&hit(2.0)));
    let paint = depth(&hit_line(&hit(2.0005)));
    let wear_mask = depth(&hit_line(&hit(2.0002)));
    let wear = depth(&hit_line(&hit(2.0003)));
    assert_ne!(road, paint);
    assert_ne!(wear_mask, wear);
    assert_ne!(wear_mask, paint);
    // точка в колонке всегда есть, знаков после неё не больше четырёх —
    // на форму колонки опирается HITS_DEPTH в tools/shot_coords
    for line in [&road, &paint, &wear_mask, &wear] {
        let (_, frac) = line.split_once('.').expect("the z column keeps its dot");
        assert!(frac.len() <= 4, "unexpected depth {line}");
    }
}

#[test]
fn a_parsed_feature_carries_its_osm_id() {
    // улица с тротуаром по тегу: и находка полотна, и дорисованная полоса
    // наследуют way id своей дороги
    let overpass = Overpass::new(window()).way(
        &[("highway", "residential"), ("sidewalk", "both")],
        vec![Vec2::new(1000.0, 1400.0), Vec2::new(1400.0, 1400.0)],
    );
    let map = WorldMap::new(overpass.parse());
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);

    let road = &map.roads[0];
    assert_eq!(road.osm_id, Some(1));

    let hits = query(&index, &map, 0.0, Vec2::new(1200.0, 1400.0));
    let road_hit = hits
        .iter()
        .find(|hit| hit.label.starts_with("road "))
        .expect("the way is a road hit");
    assert_eq!(road_hit.id, Some(1));

    let half = road.width / 2.0;
    let band = road.sidewalk().band().expect("tagged sidewalk");
    let hits = query(
        &index,
        &map,
        0.0,
        Vec2::new(1200.0, 1400.0 + half + band - 0.1),
    );
    let sidewalk = hits
        .iter()
        .find(|hit| hit.label.starts_with("sidewalk"))
        .expect("the band is a hit");
    assert_eq!(sidewalk.id, Some(1));
    assert_eq!(sidewalk.src, HitSource::Generated(HitReason::Tagged));
}

#[test]
fn every_hit_carries_its_feature_reference() {
    let map = WorldMap {
        map: MapData {
            buildings: vec![fixture::building(
                fixture::square(Vec2::new(100.0, 100.0), 10.0),
                vec![],
            )],
            roads: vec![banded_street(70.0, [2.0; 2], [SidewalkSide::Tagged; 2])],
            water: vec![fixture::water_area(
                fixture::square(Vec2::new(200.0, 200.0), 10.0),
                vec![],
            )],
            ..default()
        },
        trees: PlantedTrees::of([(Vec2::new(300.0, 100.0), 4.0, 0.0)]),
    };
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let (half, sidewalk_edge, verge_edge) = band_edges(2.0);
    let feature = |at: Vec2| {
        query(&index, &map, 0.5, at)
            .into_iter()
            .next()
            .map(|hit| hit.feature)
    };

    // полосы-генераты ссылаются на свою дорогу и сторону (0 — слева, +y)
    assert_eq!(
        feature(Vec2::new(500.0, 70.0 + sidewalk_edge - 0.1)),
        Some(FeatureRef::SidewalkBand { road: 0, side: 0 })
    );
    // состав обочины отвечают отрисованные куски; в этом индексе их нет
    assert_eq!(feature(Vec2::new(500.0, 70.0 + verge_edge - 0.1)), None);
    // а с куском — находка ведёт кусок, и подсветка накрывает точку
    let piece_at = Vec2::new(500.0, 70.0 + verge_edge - 0.5);
    let piece = verge_piece(490.0, 510.0, sidewalk_edge, verge_edge, 1.0, 0);
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[piece]);
    let hits = query(&index, &map, 0.5, piece_at);
    let piece_hit = hits
        .iter()
        .find(|hit| hit.label == "verge yard (auto)")
        .expect("the drawn piece is a hit");
    assert_eq!(piece_hit.feature, FeatureRef::Piece(0));
    assert_eq!(piece_hit.id, map.roads[0].osm_id);
    assert_eq!(piece_hit.z, Z_ROAD_VERGE_YARD);
    let shapes = feature_shape(&index, &map, &RoadStyle::default(), piece_hit.feature)
        .expect("the piece has a shape");
    assert!(
        shapes
            .iter()
            .all(|shape| point_in_polygon(piece_at, &shape.outer))
    );
    // полотно, здание, вода, дерево — адреса своих элементов
    assert_eq!(
        feature(Vec2::new(500.0, 70.0 + half - 0.1)),
        Some(FeatureRef::Road(0))
    );
    assert_eq!(
        feature(Vec2::new(100.0, 102.0)),
        Some(FeatureRef::Area(AreaLayer::Building, 0))
    );
    assert_eq!(
        feature(Vec2::new(200.0, 200.0)),
        Some(FeatureRef::Area(AreaLayer::Water, 0))
    );
    assert_eq!(feature(Vec2::new(300.0, 100.0)), Some(FeatureRef::Tree(0)));
    assert_eq!(feature(Vec2::new(1000.0, 1000.0)), None);
}

#[test]
fn a_band_shape_lies_on_its_side_only() {
    // тротуар слева (side 0, +y), справа снят — форма есть только слева
    let map = WorldMap::new(MapData {
        roads: vec![banded_street(
            70.0,
            [0.0; 2],
            [SidewalkSide::Tagged, SidewalkSide::None],
        )],
        ..default()
    });
    let style = RoadStyle::default();
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let (half, sidewalk_edge, _) = band_edges(0.0);

    let shapes = feature_shape(
        &index,
        &map,
        &style,
        FeatureRef::SidewalkBand { road: 0, side: 0 },
    )
    .expect("the left side has a sidewalk");
    let dy: Vec<f32> = shapes[0].outer.iter().map(|point| point.y - 70.0).collect();
    assert!(
        dy.iter()
            .all(|&d| d >= half - 1e-4 && d <= sidewalk_edge + 1e-4)
    );

    assert!(
        feature_shape(
            &index,
            &map,
            &style,
            FeatureRef::SidewalkBand { road: 0, side: 1 }
        )
        .is_none(),
        "the right side has no sidewalk"
    );
}

#[test]
fn a_building_shape_carries_its_hole() {
    let map = WorldMap::new(MapData {
        buildings: vec![fixture::building(
            fixture::square(Vec2::new(100.0, 100.0), 10.0),
            vec![fixture::square(Vec2::new(100.0, 100.0), 4.0)],
        )],
        ..default()
    });

    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let shapes = feature_shape(
        &index,
        &map,
        &RoadStyle::default(),
        FeatureRef::Area(AreaLayer::Building, 0),
    )
    .expect("the building has a shape");
    assert_eq!(shapes.len(), 1);
    assert_eq!(
        shapes[0].outer,
        fixture::square(Vec2::new(100.0, 100.0), 10.0)
    );
    assert_eq!(
        shapes[0].holes,
        vec![fixture::square(Vec2::new(100.0, 100.0), 4.0)]
    );
}

#[test]
fn the_band_shape_covers_what_the_hit_answers() {
    // зона формы совпадает с зоной срабатывания находки: точка внутри
    // полосы и в форме, и в находке; за кромкой — ни там, ни там
    let map = WorldMap::new(MapData {
        roads: vec![banded_street(70.0, [0.0; 2], [SidewalkSide::Tagged; 2])],
        ..default()
    });
    let index = InspectIndex::rebuild(&map, &RoadShape::default(), &[]);
    let style = RoadStyle::default();
    let (half, sidewalk_edge, _) = band_edges(0.0);
    let shapes = feature_shape(
        &index,
        &map,
        &style,
        FeatureRef::SidewalkBand { road: 0, side: 0 },
    )
    .expect("the sidewalk band has a shape");
    assert_eq!(shapes.len(), 1, "one segment, one quad");
    let contains = |at: Vec2| point_in_polygon(at, &shapes[0].outer) && shapes[0].holes.is_empty();

    let probe = |at: Vec2| {
        query(&index, &map, 0.0, at)
            .into_iter()
            .next()
            .map(|hit| hit.label.starts_with("sidewalk"))
            .unwrap_or(false)
    };
    // полотно — находка дороги, в форме полосы точки нет
    let at = Vec2::new(500.0, 70.0 + half - 0.1);
    assert!(!probe(at) && !contains(at));
    // внутри полосы — и находка, и форма
    let at = Vec2::new(500.0, 70.0 + half + 0.05);
    assert!(probe(at) && contains(at));
    let at = Vec2::new(500.0, 70.0 + sidewalk_edge - 0.05);
    assert!(probe(at) && contains(at));
    // за внешней кромкой — ни находки, ни формы
    let at = Vec2::new(500.0, 70.0 + sidewalk_edge + 0.1);
    assert!(!probe(at) && !contains(at));
}

#[test]
fn an_unbuilt_index_answers_nothing() {
    let map = WorldMap::default();
    let hits = query(&InspectIndex::default(), &map, 0.0, Vec2::ZERO);
    assert!(hits.is_empty());
}

/// Дефолт окна просмотра — игра (`Whole`), не витрина: игра ресурс не
/// пишет, и «снаружи» по умолчанию прятал бы ей панель инспектора и гасил
/// попадания с первого кадра.
#[test]
fn the_default_viewport_is_the_whole_map() {
    assert_eq!(InspectViewport::default(), InspectViewport::Whole);
}

/// Точка узла или сооружения вне чисел в индекс не попадает: сетка рвётся на
/// такой рамке в debug, а на тёплом пути это Failed на каждом старте при
/// принятом снапшоте (битый файл лечит только отказ `decode`).
#[test]
fn a_point_that_is_not_a_number_is_not_indexed() {
    let map = WorldMap::new(MapData {
        structures: vec![qwe_osm::model::Structure {
            at: Vec2::NAN,
            radius: 4.0,
            height: 12.0,
            kind: qwe_osm::model::StructureKind::Tank,
            osm_id: None,
        }],
        road_nodes: vec![qwe_osm::model::RoadNode {
            pos: Vec2::INFINITY,
            kind: qwe_osm::model::RoadNodeKind::TrafficSignals,
            osm_id: None,
        }],
        ..Default::default()
    });
    let index = InspectIndex::prebuild(&map, &RoadShape::default());
    assert!(
        index.points.cell(bevy::math::IVec2::ZERO).is_empty(),
        "точка вне чисел не индексируется"
    );
}
