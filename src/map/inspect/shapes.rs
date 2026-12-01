//! Формы подсветки элемента под курсором: чистая геометрия того, что панель
//! инспектора рисует прозрачно-жёлтым при включённой галочке highlight, и меш
//! этих форм одним цветом.

use bevy::prelude::*;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use i_overlay::mesh::float::style::LineCap;

use crate::map::RoadStyle;
use crate::map::WorldMap;
use crate::map::footprint::FENCE_BAND_WIDTH;
use qwe_osm::meshing::MeshBuilder;
use qwe_osm::meshing::push_shape;
use qwe_osm::model::{MapData, PolyArea};
use qwe_osm::shapes::{
    Contour, Shape, contour_bounds, is_ring, oriented, ring_of, shape_area, stroke,
};

use super::{FeatureRef, InspectIndex, NODE_REACH};

/// Форма одного полигонального куска элемента: внешнее кольцо и дырки.
///
/// Кусков у элемента бывает много — обводка ломаной распадается на кольца,
/// полосы-генераты кладутся квадом на отрезок осевой, — поэтому
/// [`feature_shape`] отвечает списком.
#[derive(Debug, Clone, PartialEq)]
pub struct FeatureShape {
    pub outer: Vec<Vec2>,
    pub holes: Vec<Vec<Vec2>>,
}

/// Форма элемента пробы для подсветки: что рисовать прозрачно-жёлтым, когда
/// в панели инспектора включена галочка highlight (`ui/inspector.rs`). Чистая
/// функция над картой мира ([`WorldMap`]) и индексом: площади — контуром с дырками, линии —
/// обводкой на своей полной ширине (`shapes::stroke`), полосы-генераты —
/// квадом на отрезок осевой между двумя офсетами, узлы и деревья — дисками,
/// карманы у бордюра — полигоном из индекса ([`InspectIndex::kerb_pockets`],
/// их в [`MapData`] нет).
///
/// Ширины те же, что у зоны срабатывания находки ([`InspectIndex::hits`]):
/// форма накрывает ровно то, на что находка отвечает. Дерево видит ту же
/// плотность, что и находка, — [`InspectIndex::hits`] отвечает деревом, только
/// пока его ранг в префиксе плотности. Две приблизительности здесь — свойства
/// самого индекса, не формы: полоса стыкуется пер-сегментно, без скруглений
/// (в изгибе осевой стык квадов чуть уже зоны), а зум-LOD обочин не виден ни
/// тому, ни другому.
pub fn feature_shape(
    index: &InspectIndex,
    world: &WorldMap,
    roads: &RoadStyle,
    feature: FeatureRef,
) -> Option<Vec<FeatureShape>> {
    let map: &MapData = world;
    match feature {
        // площадь ведёт в поле своего вида — форма одна на все виды, свой
        // контур с дырками
        FeatureRef::Area(layer, i) => area_shape(layer.field(map).get(i as usize)?),
        FeatureRef::RoadArea(i) => {
            let area = map.road_areas.get(i as usize)?;
            Some(vec![FeatureShape {
                outer: area.outline.clone(),
                holes: vec![],
            }])
        }
        FeatureRef::Road(i) => {
            let road = map.roads.get(i as usize)?;
            Some(stroke_shapes(&road.points, road.width))
        }
        FeatureRef::Rail(i) => {
            let rail = map.rails.get(i as usize)?;
            Some(stroke_shapes(&rail.points, rail.width))
        }
        FeatureRef::Waterway(i) => {
            let line = map.water_lines.get(i as usize)?;
            Some(stroke_shapes(&line.points, line.width))
        }
        FeatureRef::Pipe(i) => {
            let pipe = map.pipes.get(i as usize)?;
            Some(stroke_shapes(&pipe.points, pipe.width))
        }
        FeatureRef::Wall(i) => {
            let wall = map.walls.get(i as usize)?;
            Some(stroke_shapes(&wall.points, wall.width))
        }
        FeatureRef::Fence(i) => {
            let fence = map.fences.get(i as usize)?;
            Some(stroke_shapes(&fence.points, FENCE_BAND_WIDTH))
        }
        FeatureRef::SidewalkBand { road: i, side } => {
            let road = map.roads.get(i as usize)?;
            let profile = road.sidewalk();
            let band = profile.band()?;
            let side = side as usize;
            (roads.sidewalks && profile.on(side).is_some()).then(|| {
                let half = road.width / 2.0;
                band_shapes(&road.points, half, half + band, side as u8)
            })
        }
        FeatureRef::RoadNode(i) => {
            let node = map.road_nodes.get(i as usize)?;
            Some(vec![disk(node.pos, NODE_REACH)])
        }
        FeatureRef::Structure(i) => {
            let structure = map.structures.get(i as usize)?;
            Some(vec![disk(structure.at, structure.radius)])
        }
        FeatureRef::Tree(rank) => {
            let (pos, radius) = world.trees.set().positions().get(rank as usize)?;
            Some(vec![disk(*pos, *radius)])
        }
        FeatureRef::KerbPocket(i) => {
            let pocket = index.kerb_pockets.get(i as usize)?;
            Some(vec![FeatureShape {
                outer: pocket.outline.clone(),
                holes: vec![],
            }])
        }
        FeatureRef::Piece(i) => {
            let piece = index.pieces.get(i as usize)?;
            (!piece.contour.is_empty()).then(|| {
                vec![FeatureShape {
                    outer: piece.contour.clone(),
                    holes: piece.holes.clone(),
                }]
            })
        }
    }
}

/// Меш подсветки: все куски формы одним цветом. Полигон с дырками идёт в
/// `earcut` целиком — двор внутри дома остаётся неподсвеченным.
pub fn mesh_feature(shapes: &[FeatureShape], color: LinearRgba) -> MeshBuilder {
    let mut builder = MeshBuilder::default();
    for shape in shapes {
        builder.push_polygon(&shape.outer, &shape.holes, color);
    }
    builder
}

/// Запиненный элемент для [`mesh_pins`]: его формы и его цвет.
pub struct PinnedFill {
    pub shapes: Vec<FeatureShape>,
    pub color: LinearRgba,
}

/// Целевая толщина полосы штриховки перекрытий на экране, логических px: от
/// неё считается ширина полосы из зума ([`pin_stripe`]), поэтому полоса
/// одинакова на глаз на любом зуме.
const PIN_STRIPE_PX: f32 = 14.0;
/// Пределы ширины полосы штриховки, м: тесный пин не рассыпается в волоски,
/// широкий не разбухает до «полосатой страны». Пол — ниже целевых 9 px на
/// рабочих зумах (0.05 м/px даёт 0.45 м), так что цель работает, а не кламп.
const PIN_STRIPE_MIN: f32 = 0.2;
const PIN_STRIPE_MAX: f32 = 50.0;
/// Косинус 45° — он же синус: перекрытия штрихуются ровно под этой углом.
const COS_45: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Штриховка не начинается с мельчайших клякс: перекрытие мельче этого, м²,
/// красится сплошным цветом пары — полоса в такой щепке одна, чередоваться
/// нечему, а рваный край из полосок в вершину её только грязнит.
const MIN_HATCH_AREA: f32 = 1.0;

/// Ширина полосы штриховки для зума `zoom` (метры на экранный пиксель).
pub fn pin_stripe(zoom: f32) -> f32 {
    (zoom * PIN_STRIPE_PX).clamp(PIN_STRIPE_MIN, PIN_STRIPE_MAX)
}

/// Альфа рамки пина: цвет рамки — цвет заливки, но рамка плотнее заливки и
/// насыщеннее на глаз, поэтому читается как контур, а не вторая заливка.
const PIN_BORDER_ALPHA: f32 = 0.85;

/// Заливка запиненных элементов одним слоем: каждый — своим цветом. Там,
/// где элементы накрыли друг друга, заливка идёт штриховкой под 45°, полосы
/// которой идут по кругу по цветам **всех** накрывших элементов: в тройном
/// перекрытии три цвета, и перекрытие и читается как «здесь все трое», и
/// говорит, каким строкам панели какие цвета принадлежат.
///
/// Карта делится на регионы по наборам: точка региона накрыта ровно
/// элементами одного набора и никакими другими. Регион одного элемента —
/// сплошной, его цветом; двух и более — штриховка. Регионы не пересекаются,
/// поэтому полупрозрачный слой нигде не складывается вдвое. Наборов до
/// 2ⁿ−1, но пины ставятся руками и перекрываются немногие, а ветку обрывает
/// пустое пересечение и непересекающиеся охваты — так что обход стоит по
/// числу наборов, которые действительно есть.
///
/// `stripe` — ширина полосы, м; её считает [`pin_stripe`] из зума, поэтому
/// пересборка слоёв при смене зума ([`sync_pinned_highlights`]) держит полосу
/// одной толщины на глаз. `border` — ширина рамки **каждого** пина (м; ноль —
/// без рамок): у каждой подсвеченной области своя рамка — цвет заливки, но
/// плотнее и насыщеннее на глаз ([`PIN_BORDER_ALPHA`]), — и пересечение
/// областей видно по пересечению их рамок, а не по рамке вокруг перекрытия.
pub fn mesh_pins(fills: &[PinnedFill], stripe: f32, border: f32) -> MeshBuilder {
    let mut builder = MeshBuilder::default();
    // наборы контуров каждого элемента: внешние против часовой, дырки по ней —
    // та закрутка, которой NonZero отличает тело от дырки
    let contours: Vec<Vec<Contour>> = fills
        .iter()
        .map(|fill| {
            let mut all = Vec::new();
            for shape in &fill.shapes {
                all.push(oriented(&shape.outer, true));
                all.extend(shape.holes.iter().map(|hole| oriented(hole, false)));
            }
            all
        })
        .collect();
    let bounds: Vec<(Vec2, Vec2)> = contours.iter().map(|set| box_of(set)).collect();
    let colors: Vec<LinearRgba> = fills.iter().map(|fill| fill.color).collect();

    // регионы «ровно этот набор»: для каждого элемента — набор из него одного,
    // оттуда ветки с элементами, чьи охваты соприкасаются с уже набранным
    let walk = RegionWalk {
        contours: &contours,
        bounds: &bounds,
        colors: &colors,
        stripe,
    };
    let mut members = Vec::new();
    for (i, set) in contours.iter().enumerate() {
        members.push(i);
        walk.regions(set.clone(), i + 1, &mut members, &mut builder);
        members.pop();
    }

    // рамки: у каждого пина своя, по его полным контурам — и пересечение
    // областей видно по пересечению рамок, а не по рамке вокруг перекрытия
    if border > 0.0 {
        for (i, fill) in fills.iter().enumerate() {
            let border_color = LinearRgba {
                alpha: PIN_BORDER_ALPHA,
                ..fill.color
            };
            push_border(&mut builder, &contours[i], border, border_color);
        }
    }
    builder
}

/// Охват набора контуров: `(мин, макс)`.
fn box_of(contours: &[Contour]) -> (Vec2, Vec2) {
    contours.iter().map(contour_bounds).fold(
        (Vec2::INFINITY, Vec2::NEG_INFINITY),
        |(a0, a1), (b0, b1)| (a0.min(b0), a1.max(b1)),
    )
}

/// Соприкасаются ли два охвата (включая общий край).
fn boxes_touch(a: (Vec2, Vec2), b: (Vec2, Vec2)) -> bool {
    a.1.x >= b.0.x && b.1.x >= a.0.x && a.1.y >= b.0.y && b.1.y >= a.0.y
}

/// Обход регионов [`mesh_pins`] по наборам элементов: для каждого набора —
/// его регион, точки, накрытые ровно элементами этого набора.
struct RegionWalk<'a> {
    contours: &'a [Vec<Contour>],
    bounds: &'a [(Vec2, Vec2)],
    colors: &'a [LinearRgba],
    stripe: f32,
}

impl RegionWalk<'_> {
    /// Один узел обхода. `acc` — пересечение контуров элементов из `members`
    /// (растущий стек обхода); элементы для продолжения ищутся с индекса
    /// `start`, так что каждый набор строится один раз, в порядке индексов.
    /// Регион узла — `acc` минус все элементы вне набора. Пустой регион узла
    /// ветку не обрывает: при двух одинаковых формах оба одиночных региона
    /// пусты, а их общий набор строится именно продолжением этой ветки;
    /// обрывает только пустое пересечение.
    fn regions(
        &self,
        acc: Vec<Contour>,
        start: usize,
        members: &mut Vec<usize>,
        builder: &mut MeshBuilder,
    ) {
        let acc_box = box_of(&acc);
        let outside: Vec<Contour> = (0..self.contours.len())
            .filter(|j| !members.contains(j) && boxes_touch(acc_box, self.bounds[*j]))
            .flat_map(|j| self.contours[j].iter().cloned())
            .collect();
        let region = if outside.is_empty() {
            vec![acc.clone()]
        } else {
            acc.clone()
                .overlay(&outside, OverlayRule::Difference, FillRule::NonZero)
        };
        let set_colors: Vec<LinearRgba> = members.iter().map(|&i| self.colors[i]).collect();
        for shape in region {
            if members.len() == 1 {
                // сплошная часть: свой цвет минус все прочие пины
                push_shape(builder, shape, set_colors[0]);
            } else if shape_area(&shape) < MIN_HATCH_AREA {
                // клякса без своей полосы — сплошным первым цветом набора
                push_shape(builder, shape, set_colors[0]);
            } else {
                hatch_shape(builder, &shape, self.stripe, &set_colors);
            }
        }

        for j in start..self.contours.len() {
            if !boxes_touch(acc_box, self.bounds[j]) {
                continue;
            }
            let intersection: Vec<Shape> =
                acc.overlay(&self.contours[j], OverlayRule::Intersect, FillRule::NonZero);
            if intersection.is_empty() {
                continue;
            }
            members.push(j);
            self.regions(
                intersection.into_iter().flatten().collect(),
                j + 1,
                members,
                builder,
            );
            members.pop();
        }
    }
}

/// обводки вокруг замкнутого кольца — аннулус: `stroke` возвращает внешнее
/// кольцо и дырку, дырка идёт в полигон дыркой, а не второй сплошной
/// заливкой. Кольцо замыкается повтором первой точки: `stroke` с
/// `ring: true` ждёт именно такой путь.
fn push_border(builder: &mut MeshBuilder, contours: &[Contour], border: f32, color: LinearRgba) {
    for contour in contours {
        let mut path = ring_of(contour);
        if !is_ring(&path) {
            path.push(path[0]);
        }
        let mut rings = stroke(&path, border, LineCap::Butt, true).into_iter();
        let Some(first) = rings.next() else {
            continue;
        };
        let holes: Vec<Vec<Vec2>> = rings.map(|ring| ring_of(&ring)).collect();
        builder.push_polygon(&ring_of(&first), &holes, color);
    }
}

/// Один регион перекрытия — штрихами: полосы под 45° **экранно** — из
/// левого нижнего края в правый верхний (карта рисуется y вверх, так что это
/// линии `y − x = const`), ширина полосы одинаковая, каждая — пересечение с
/// регионом и цветом из `colors` по кругу. И полосы, и регион режутся в
/// повёрнутом на +45° пространстве; куски возвращаются в координаты карты до
/// укладки в меш. Фаза привязана к нулю карты, а не к региону: куски одного
/// перекрытия сходятся в одну штриховку.
fn hatch_shape(builder: &mut MeshBuilder, shape: &Shape, stripe: f32, colors: &[LinearRgba]) {
    // поворот на +45°: вдоль штриха идёт диагональ (1,1), поперёк — (1,−1)
    let rotate = |p: [f32; 2]| [(p[1] - p[0]) * COS_45, (p[0] + p[1]) * COS_45];
    let unrotate = |p: [f32; 2]| [(p[1] - p[0]) * COS_45, (p[1] + p[0]) * COS_45];
    let rotated: Vec<Contour> = shape
        .iter()
        .map(|contour| contour.iter().copied().map(rotate).collect())
        .collect();
    let (low, high) = rotated.iter().map(contour_bounds).fold(
        (Vec2::INFINITY, Vec2::NEG_INFINITY),
        |(a0, a1), (b0, b1)| (a0.min(b0), a1.max(b1)),
    );
    // запас по штриху: прямоугольник полосы обязан накрыть регион целиком
    let (v0, v1) = (low.y - stripe, high.y + stripe);
    let first = (low.x / stripe).floor() as i64;
    let last = (high.x / stripe).floor() as i64;
    for k in first..=last {
        let (a, b) = (k as f32 * stripe, (k + 1) as f32 * stripe);
        let color = colors[k.rem_euclid(colors.len() as i64) as usize];
        let band: Contour = [[a, v0], [b, v0], [b, v1], [a, v1]].into_iter().collect();
        for piece in vec![band].overlay(&rotated, OverlayRule::Intersect, FillRule::NonZero) {
            let piece: Shape = piece
                .iter()
                .map(|contour| contour.iter().copied().map(unrotate).collect())
                .collect();
            push_shape(builder, piece, color);
        }
    }
}

/// Площадь — своя геометрия как есть.
fn area_shape(area: &PolyArea) -> Option<Vec<FeatureShape>> {
    (!area.outer.is_empty()).then(|| {
        vec![FeatureShape {
            outer: area.outer.clone(),
            holes: area.holes.clone(),
        }]
    })
}

/// Обводка ломаной на полной ширине: список колец, какие дала обводка
/// (самопересечения и кольца распадаются на куски).
fn stroke_shapes(points: &[Vec2], width: f32) -> Vec<FeatureShape> {
    stroke(points, width, LineCap::Butt, is_ring(points))
        .into_iter()
        .map(|contour| FeatureShape {
            outer: ring_of(&contour),
            holes: vec![],
        })
        .collect()
}

/// Полоса вдоль оси на одной стороне: квад на каждый отрезок, без сглаживания
/// и скруглений — та же зона, по которой находка мерит расстояние до осевой.
fn band_shapes(points: &[Vec2], inner: f32, outer: f32, side: u8) -> Vec<FeatureShape> {
    points
        .windows(2)
        .filter_map(|segment| {
            let direction = (segment[1] - segment[0]).normalize_or_zero();
            if direction == Vec2::ZERO {
                return None;
            }
            let perp = direction.perp();
            let perp = if side == 0 { perp } else { -perp };
            Some(FeatureShape {
                outer: vec![
                    segment[0] + perp * inner,
                    segment[1] + perp * inner,
                    segment[1] + perp * outer,
                    segment[0] + perp * outer,
                ],
                holes: vec![],
            })
        })
        .collect()
}

/// Диск многоугольником из 24 граней — подсветка узла, цилиндра, кроны.
fn disk(center: Vec2, radius: f32) -> FeatureShape {
    let sides = 24;
    FeatureShape {
        outer: (0..sides)
            .map(|i| {
                center + Vec2::from_angle(i as f32 / sides as f32 * std::f32::consts::TAU) * radius
            })
            .collect(),
        holes: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(min: Vec2, max: Vec2) -> FeatureShape {
        FeatureShape {
            outer: vec![min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)],
            holes: vec![],
        }
    }

    /// Цвет треугольника, накрывшего точку; `None` — точка ничем не накрыта.
    /// Меш индексированный: треугольники — тройки индексов, не тройки позиций.
    fn color_at(builder: &MeshBuilder, point: Vec2) -> Option<LinearRgba> {
        builder
            .colored_triangles_for_test()
            .find_map(|(tri, color)| {
                let sides = [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])]
                    .map(|(from, to)| (to - from).perp_dot(point - from));
                (sides.iter().all(|&side| side >= 0.0) || sides.iter().all(|&side| side <= 0.0))
                    .then_some(color)
            })
    }

    #[test]
    fn two_overlapping_pins_hatch_their_overlap() {
        let red = LinearRgba::RED;
        let green = LinearRgba::rgb(0.0, 1.0, 0.0);
        let builder = mesh_pins(
            &[
                PinnedFill {
                    shapes: vec![square(Vec2::new(0.0, 0.0), Vec2::new(20.0, 20.0))],
                    color: red,
                },
                PinnedFill {
                    shapes: vec![square(Vec2::new(10.0, 0.0), Vec2::new(30.0, 20.0))],
                    color: green,
                },
            ],
            4.0,
            0.0,
        );
        // сплошные части: свой цвет минус чужой пин
        assert_eq!(color_at(&builder, Vec2::new(5.0, 10.0)), Some(red));
        assert_eq!(color_at(&builder, Vec2::new(25.0, 10.0)), Some(green));
        // перекрытие 10..20 — штриховка: в обе стороны от точки полосы
        // чередуются, оба цвета в перекрытии присутствуют
        let mut reds = 0;
        let mut greens = 0;
        for x in [10.5, 12.0, 13.5, 15.0, 16.5, 18.0, 19.5] {
            match color_at(&builder, Vec2::new(x, 10.0)) {
                Some(color) if color == red => reds += 1,
                Some(color) if color == green => greens += 1,
                other => panic!("overlap point x={x} uncovered or wrong color: {other:?}"),
            }
        }
        assert!(
            reds > 0 && greens > 0,
            "the overlap must carry both stripe colors"
        );
    }

    #[test]
    fn two_identical_fills_hatch_entirely() {
        // hover над запиненным элементом: две одинаковые заливки (жёлтая и
        // цвет пина) — соло пусты, вся форма ушла в перекрытие и штрихуется
        let red = LinearRgba::RED;
        let green = LinearRgba::rgb(0.0, 1.0, 0.0);
        let shape = square(Vec2::new(0.0, 0.0), Vec2::new(20.0, 20.0));
        let builder = mesh_pins(
            &[
                PinnedFill {
                    shapes: vec![shape.clone()],
                    color: red,
                },
                PinnedFill {
                    shapes: vec![shape],
                    color: green,
                },
            ],
            4.0,
            0.0,
        );
        let mut reds = 0;
        let mut greens = 0;
        for x in [2.0, 6.0, 10.0, 14.0, 18.0] {
            match color_at(&builder, Vec2::new(x, 10.0)) {
                Some(color) if color == red => reds += 1,
                Some(color) if color == green => greens += 1,
                other => panic!("point x={x} uncovered or wrong color: {other:?}"),
            }
        }
        assert!(
            reds > 0 && greens > 0,
            "the whole shape must carry both stripe colors"
        );
    }

    #[test]
    fn a_triple_overlap_cycles_all_three_colors() {
        // три квадрата с общим центром: в тройном перекрытии полосы идут по
        // кругу красный → зелёный → синий, парные перекрытия — своей парой
        let red = LinearRgba::RED;
        let green = LinearRgba::rgb(0.0, 1.0, 0.0);
        let blue = LinearRgba::rgb(0.0, 0.0, 1.0);
        let builder = mesh_pins(
            &[
                PinnedFill {
                    shapes: vec![square(Vec2::new(0.0, 0.0), Vec2::new(30.0, 30.0))],
                    color: red,
                },
                PinnedFill {
                    shapes: vec![square(Vec2::new(10.0, 5.0), Vec2::new(40.0, 25.0))],
                    color: green,
                },
                PinnedFill {
                    shapes: vec![square(Vec2::new(15.0, 0.0), Vec2::new(25.0, 30.0))],
                    color: blue,
                },
            ],
            2.0,
            0.0,
        );
        let seen = |points: &[Vec2]| {
            let mut set = Vec::new();
            for point in points {
                match color_at(&builder, *point) {
                    Some(color) if !set.contains(&color) => set.push(color),
                    Some(_) => {}
                    other => panic!("point {point:?} uncovered: {other:?}"),
                }
            }
            set
        };
        // тройное перекрытие: x 15..25, y 5..25
        let triple = seen(
            &(0..38)
                .map(|k| Vec2::new(15.5 + k as f32 * 0.25, 15.0))
                .collect::<Vec<_>>(),
        );
        assert_eq!(
            triple.len(),
            3,
            "triple overlap must carry all three: {triple:?}"
        );
        // красный + зелёный: x 10..15, y 5..25; синий там не появляется
        let red_green = seen(
            &(0..18)
                .map(|k| Vec2::new(10.25 + k as f32 * 0.25, 15.0))
                .collect::<Vec<_>>(),
        );
        assert_eq!(
            red_green.len(),
            2,
            "pair overlap carries its pair: {red_green:?}"
        );
        assert!(!red_green.contains(&blue));
        // только красный: x 0..10
        assert_eq!(
            seen(&[Vec2::new(2.0, 15.0), Vec2::new(8.0, 15.0)]),
            vec![red]
        );
    }

    #[test]
    fn each_pin_carries_its_own_border() {
        // у каждого пина своя рамка по его полному контуру — рамки идут и
        // внутри перекрытия, и пересекаются там: точка на краю квадрата A
        // (x=20) внутри перекрытия накрыта красной рамкой A, точка на краю
        // квадрата B (x=10) — зелёной рамкой B
        let red = LinearRgba::new(1.0, 0.0, 0.0, 0.3);
        let green = LinearRgba::new(0.0, 1.0, 0.0, 0.3);
        let builder = mesh_pins(
            &[
                PinnedFill {
                    shapes: vec![square(Vec2::new(0.0, 0.0), Vec2::new(20.0, 20.0))],
                    color: red,
                },
                PinnedFill {
                    shapes: vec![square(Vec2::new(10.0, 0.0), Vec2::new(30.0, 20.0))],
                    color: green,
                },
            ],
            4.0,
            1.0,
        );
        let border_colors = |point: Vec2| {
            builder
                .colored_triangles_for_test()
                .filter_map(|(tri, color)| {
                    let sides = [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])]
                        .map(|(from, to)| (to - from).perp_dot(point - from));
                    (sides.iter().all(|&side| side >= 0.0) || sides.iter().all(|&side| side <= 0.0))
                        .then_some(color)
                })
                .filter(|color| color.alpha > 0.5)
                .collect::<Vec<_>>()
        };
        // рамка A на его правом краю: красная плотная внутри перекрытия
        let on_a_edge = border_colors(Vec2::new(20.0, 10.0));
        assert!(
            on_a_edge.iter().any(|c| c.red > 0.9 && c.green < 0.1),
            "pin A border must cross the overlap at x=20: {on_a_edge:?}"
        );
        // рамка B на его левом краю: зелёная плотная внутри перекрытия
        let on_b_edge = border_colors(Vec2::new(10.0, 10.0));
        assert!(
            on_b_edge.iter().any(|c| c.green > 0.9 && c.red < 0.1),
            "pin B border must cross the overlap at x=10: {on_b_edge:?}"
        );
        // глубина штриховки рамок не касается
        assert!(border_colors(Vec2::new(15.0, 10.0)).is_empty());
    }
}
