//! Порядок painter-а: глубина по подъёму, порядок домов-соседей и порядок
//! стен дома со ступенчатым фасадом.

use super::super::fixtures::{building, detail, extruded_mesh, mesh_points, rect};
use super::super::layers::silhouette_edges;
use super::super::*;
use super::support::{leaning_pair, stepped_facade};
use crate::map::meshing::build_mesh;
use qwe_osm::{AreaKind, BuildingUse};

#[test]
fn the_painter_order_puts_the_far_side_first() {
    let _sun = crate::map::default_sun();
    // «дальше» — вдоль отклонения верха: верх дальнего дома уезжает на
    // ближний, и ближний обязан лечь поверх, то есть попасть в буфер позже
    let lean = Lean::of();
    let dir = lean.dir();
    let near = lean.depth(Vec2::ZERO);
    let far = lean.depth(dir * 900.0);
    assert!(far > near);
    // поперёк отклонения глубина не меняется: сортировать там нечего
    assert_eq!(lean.depth(dir.perp() * 700.0), near);
}

#[test]
fn the_order_puts_the_leaning_neighbour_over_the_wing_it_covers() {
    let _sun = crate::map::default_sun();
    let (low, tall) = leaning_pair();
    let lean = Lean::of();
    // случай ловится только тогда, когда прежний ключ на нём и ошибается:
    // центр пятна девятиэтажки дальше по подъёму, значит она писалась первой
    assert!(lean.depth(building_center(&tall)) > lean.depth(building_center(&low)));
    // а кроет она: её кровля поднята на 27 м и ложится на крыло соседа
    let pair = [low.clone(), tall.clone()];
    assert_eq!(
        order::draw_order(&pair, lean, &HouseFootprint::all(&pair)),
        vec![0, 1]
    );
    // порядок входа на это не влияет — решает геометрия, а не индекс
    let swapped = [tall, low];
    assert_eq!(
        order::draw_order(&swapped, lean, &HouseFootprint::all(&swapped)),
        vec![1, 0]
    );
}

#[test]
fn the_notched_block_covers_the_house_in_its_notch() {
    let _sun = crate::map::default_sun();
    // контуры — настоящие, парижские: дом №54938639 (7 этажей, Г-образный) и
    // блок №550199 (8 этажей) с выемкой, в которой дом стоит
    let v = |l: &[[f32; 2]]| l.iter().map(|p| Vec2::new(p[0], p[1])).collect();
    let mut a = building(
        v(&[
            [3730.6, 3880.5],
            [3729.0, 3886.2],
            [3727.4, 3891.6],
            [3735.4, 3892.0],
            [3735.5, 3893.0],
            [3736.9, 3893.2],
            [3737.2, 3889.0],
            [3737.3, 3885.7],
            [3744.7, 3886.5],
            [3744.9, 3886.5],
            [3745.5, 3882.2],
        ]),
        Some(21.0),
        AreaKind::Building,
    );
    let mut c = building(
        v(&[
            [3775.0, 3871.9],
            [3756.6, 3872.4],
            [3748.8, 3872.6],
            [3746.6, 3872.6],
            [3746.1, 3872.7],
            [3744.6, 3873.0],
            [3741.9, 3873.9],
            [3738.5, 3875.2],
            [3733.5, 3877.0],
            [3733.0, 3877.1],
            [3732.2, 3877.6],
            [3731.7, 3878.0],
            [3731.3, 3878.5],
            [3731.0, 3879.3],
            [3730.8, 3879.9],
            [3730.6, 3880.5],
            [3745.5, 3882.2],
            [3744.9, 3886.5],
            [3744.7, 3886.5],
            [3744.7, 3887.7],
            [3737.2, 3889.0],
            [3736.9, 3893.2],
            [3735.5, 3893.0],
            [3735.4, 3895.7],
            [3735.3, 3898.4],
            [3735.1, 3901.7],
            [3724.7, 3901.3],
            [3723.6, 3905.0],
            [3723.2, 3906.2],
            [3721.6, 3912.0],
            [3721.1, 3913.9],
            [3729.8, 3914.9],
            [3730.2, 3911.3],
            [3733.2, 3911.6],
            [3732.7, 3915.3],
            [3744.3, 3916.9],
            [3745.8, 3911.7],
            [3750.1, 3912.9],
            [3751.0, 3917.9],
            [3752.8, 3930.6],
            [3753.5, 3935.5],
            [3754.9, 3946.5],
            [3755.3, 3950.3],
            [3763.0, 3948.6],
            [3762.3, 3942.3],
            [3766.6, 3941.8],
            [3767.4, 3947.6],
            [3767.7, 3947.6],
            [3767.8, 3948.5],
            [3769.0, 3948.4],
            [3769.2, 3949.3],
            [3768.0, 3949.6],
            [3768.2, 3950.6],
            [3779.4, 3948.5],
            [3778.9, 3945.4],
            [3775.5, 3945.7],
            [3774.8, 3945.3],
            [3773.8, 3939.3],
            [3774.6, 3938.3],
            [3777.7, 3937.8],
            [3777.0, 3932.5],
            [3774.1, 3932.8],
            [3773.6, 3929.5],
            [3776.5, 3929.1],
            [3773.9, 3911.4],
            [3771.5, 3911.7],
            [3770.9, 3907.8],
            [3773.2, 3907.4],
            [3773.9, 3896.9],
            [3776.4, 3878.4],
        ]),
        Some(24.0),
        AreaKind::Building,
    );
    a.osm_id = Some(54938639);
    c.osm_id = Some(550199);
    // крыша южного крыла блока закрывает нижнюю стену дома, и блок обязан
    // лечь в буфер позже — каким бы ни был порядок входа
    for list in [vec![a.clone(), c.clone()], vec![c.clone(), a.clone()]] {
        let order = order::draw_order(&list, Lean::of(), &HouseFootprint::all(&list));
        let at = |id: u64| {
            order
                .iter()
                .position(|&i| list[i].osm_id == Some(id))
                .unwrap()
        };
        assert!(
            at(54938639) < at(550199),
            "the block covers the house: {order:?}"
        );
    }
}

#[test]
fn the_order_writes_every_building_once() {
    let _sun = crate::map::default_sun();
    let (low, tall) = leaning_pair();
    let mut list = vec![low, tall];
    // ряд сцепленных домов: пары спорят друг с другом, и порядок обязан
    // остаться полным даже там, где отношение зациклилось
    for step in 1..6 {
        let shift = Vec2::new(step as f32 * 9.0, step as f32 * 7.0);
        let mut next = building(
            rect(shift, shift + Vec2::new(24.0, 18.0)),
            Some(9.0 * step as f32),
            AreaKind::Building,
        );
        next.building_use = BuildingUse::Apartments;
        list.push(next);
    }
    let order = order::draw_order(&list, Lean::of(), &HouseFootprint::all(&list));
    let mut seen = order.clone();
    seen.sort_unstable();
    assert_eq!(seen, (0..list.len()).collect::<Vec<_>>());
}

#[test]
fn the_wall_order_puts_the_stepped_back_section_first() {
    let _sun = crate::map::default_sun();
    let stepped = stepped_facade();
    let lean = Lean::of();
    let walls = silhouette_edges(&stepped.outer, -lean.dir());
    // видимы три стены: два южных фасада секций и западный торец
    let near = walls
        .iter()
        .position(|(a, b)| a.y == 0.0 && b.y == 0.0)
        .expect("near section wall");
    let far = walls
        .iter()
        .position(|(a, b)| a.y == 3.0 && b.y == 3.0)
        .expect("far section wall");
    // обход контура кладёт ближнюю раньше дальней — это и есть та ошибка
    assert!(near < far, "ring order walks the near wall first");

    let lift = lift_of(&stepped);
    let order = order::wall_order(&walls, lean, lift);
    let at = |wall: usize| order.iter().position(|&index| index == wall).unwrap();
    assert!(
        at(far) < at(near),
        "the near wall must cover the far one: {order:?}"
    );
    let mut seen = order.clone();
    seen.sort_unstable();
    assert_eq!(seen, (0..walls.len()).collect::<Vec<_>>());
}

#[test]
fn the_stepped_facade_reaches_the_mesh_near_wall_last() {
    let _sun = crate::map::default_sun();
    let stepped = stepped_facade();
    let mesh = build_mesh(extruded_mesh(&[stepped], &[], detail(false)));
    let points = mesh_points(&mesh);
    // угол, который есть только у своей стены: (20, 0) — у ближней,
    // (40, 3) — у дальней
    let first = |corner: Vec2| {
        points
            .iter()
            .position(|p| p.distance(corner) < 0.01)
            .unwrap_or_else(|| panic!("no vertex at {corner:?}"))
    };
    assert!(
        first(Vec2::new(40.0, 3.0)) < first(Vec2::new(20.0, 0.0)),
        "the far section's wall goes into the buffer first"
    );
}
