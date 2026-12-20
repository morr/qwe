//! Промзона: цилиндры (резервуары, силосы, заводские трубы, водонапорные
//! башни, газгольдеры) и надземные трубопроводы.
//!
//! На снимке промзону выдают не корпуса — корпуса это те же коробки, что и
//! везде, — а **круглые пятна и их тени**. Резервуар нефтебазы читается как
//! круг светлого металла, а заводская труба — вообще только тенью: сам кружок
//! в три метра теряется, а тень от него уходит на полста метров через всю
//! площадку, и именно по ней глаз опознаёт трубу.
//!
//! Поэтому цилиндр рисуется тремя слоями, как дом: тень, видимая стена, верх, —
//! и «как дом» здесь буквально: тень его есть ровно в тех режимах высот
//! игры, где рисуется домовая ([`IndustryDraw::cast_shadows`] — ответ
//! `BuildingHeightMode::casts_shadows`), а стена — там, где дом накренён
//! ([`IndustryDraw::lifts`]). Стена берётся тем же отклонением верха
//! ([`crate::lean::drawn_lift`]), что и у домов (включая обрезку высоты: без
//! неё труба ложится на карту трубой), — иначе цилиндр стоял бы плоским кругом
//! среди накренённых коробок, — и красится посторонне
//! ([`crate::sun::shade_by_light`]): каждая грань многоугольника со своим
//! тоном, отчего цилиндр читается круглым, а не гранёным.
//!
//! Второе, что выдаёт русскую промзону с воздуха, — **надземная теплотрасса**:
//! светлая нитка на опорах, которая идёт через дворы напрямик, ныряет над
//! проездом и не считается ни с домами, ни с заборами. Рисуется она линией и
//! её тенью, и слой её выше всего, что стоит на земле: труба идёт на опорах в
//! три метра и перешагивает препятствие, а не упирается в него.
//!
//! **Навмеша не касается**, как деревья: десяток цилиндров на город
//! стоят внутри промзон, куда толпа не ходит, а перегородить ими проход было
//! бы дороже, чем нарисовать.
//!
//! Здесь — рисунки ([`mesh_industry`] отдаёт пять сборщиков, снизу вверх:
//! тень трубы, труба, тень цилиндра, его стена и верх); имена, места в
//! z-лестнице, материалы и сущности расставляет адаптер игры (`map/industry.rs`).

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy_color::{Color, LinearRgba, Mix, Srgba};
use glam::Vec2;

use crate::lean::drawn_lift;
use crate::meshing::{MeshBuilder, RibbonCap, RibbonJoin};
use crate::shadow::{SHADOW_COLOR, clamped_length};
use crate::sun::{shade_by_light, shadow_dir};
use crate::{PipeLine, Structure, StructureKind};

/// Сторон в круге. Двадцать четыре: у резервуара в двадцать метров это грань
/// в пять метров, и на любом зуме, где резервуар вообще виден, круг остаётся
/// кругом.
const CIRCLE_SIDES: usize = 24;

/// Насколько грань, повёрнутая к свету, светлее базового тона стены, и
/// насколько отвёрнутая — темнее. Сильнее, чем у плоской стены дома
/// (`WALL_LIT_MIX` 0.18/0.22): у цилиндра градиент идёт по всей видимой
/// половине, и без запаса он вырождается в ровную заливку.
const WALL_LIT_MIX: f32 = 0.26;
const WALL_SHADED_MIX: f32 = 0.26;

/// Кромка: тёмное кольцо по краю верха. У резервуара это борт, у трубы —
/// толщина её стенки, и без него круг выглядит наклейкой.
const RIM_MIX: f32 = 0.28;
const RIM_SHARE: f32 = 0.1;
const RIM_RANGE: std::ops::RangeInclusive<f32> = 0.25..=1.0;

/// Высота надземного трубопровода над землёй, м: теплотрассу кладут на опоры
/// в рост человека, а через проезд поднимают вдвое выше. Тень по ней считает
/// тот же котангенс, что у домов.
const PIPE_HEIGHT: f32 = 3.0;

/// Оцинкованный кожух изоляции — светлее всего, что под ним: на снимке
/// теплотрасса тянется через двор светлой ниткой.
const PIPE_COLOR: Color = Color::srgb(0.678, 0.671, 0.643);

/// Как промзона рисуется в эту сборку — три ответа игры её же словами, без её
/// типов: тумблер видимости (`IndustryStyle::visible`) и два ответа режима
/// высот (`BuildingHeightMode::casts_shadows` и `BuildingHeightMode::lifts`).
/// Слой рисует цилиндры «как дом», а какие дома в этом режиме — знает игра.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct IndustryDraw {
    pub visible: bool,
    pub cast_shadows: bool,
    pub lifts: bool,
}

/// Пять слоёв промзоны снизу вверх: тень трубы, труба, тень цилиндра, его
/// стена и верх. Сборщики — адаптер игры даёт им имена, места в z-лестнице и
/// материалы.
#[derive(Default)]
pub struct IndustryLayers {
    pub pipe_shadows: MeshBuilder,
    pub pipes: MeshBuilder,
    pub shadows: MeshBuilder,
    pub walls: MeshBuilder,
    pub tops: MeshBuilder,
}

impl IndustryLayers {
    /// Вершины во всех пяти — то, что печатает отчёт.
    fn vertex_count(&self) -> usize {
        let Self {
            pipe_shadows,
            pipes,
            shadows,
            walls,
            tops,
        } = self;
        pipe_shadows.vertex_count()
            + pipes.vertex_count()
            + shadows.vertex_count()
            + walls.vertex_count()
            + tops.vertex_count()
    }
}

/// Что вышло из сборки промзоны — значением, а не только строкой в логе.
///
/// Снятый слой — это состояние отчёта (`hidden`), а не ноль в счётчике:
/// счётчики остаются про то, что было **на входе**, иначе выключенный тумблер
/// печатал бы то же самое, что пустая карта. Правило машин (`CarReport::detail`
/// у игры), одно на все пять слоёв.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct IndustryReport {
    /// Сколько цилиндров пришло на вход — не сколько нарисовано.
    pub structures: usize,
    /// Сколько трубопроводов пришло на вход — не сколько нарисовано.
    pub pipes: usize,
    /// Тумблер выключен: слои описаны и пусты, вершин ноль.
    pub hidden: bool,
    pub vertices: usize,
}

impl std::fmt::Display for IndustryReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            structures,
            pipes,
            hidden,
            vertices,
        } = self;
        if *hidden {
            return write!(
                f,
                "industry: hidden ({structures} structures, {pipes} pipes)"
            );
        }
        write!(
            f,
            "industry: {structures} structures, {pipes} pipes ({vertices} verts)"
        )
    }
}

/// Пять слоёв промзоны, **чистая функция и единственная дверь в слой**.
/// Выключенный тумблер — это пустые слои, а не ранний выход у вызывающего:
/// деспавн в адаптере безусловен, и второй дороги, на которой можно его
/// забыть, просто нет. Пустой вход проверять тоже незачем — пустой сборщик
/// адаптер не спавнит.
///
/// Рисуется при этом `drawn_*`, а считается вход: «слой снят» говорит
/// [`IndustryReport::hidden`], и ноль в счётчике остаётся означать «на карте
/// этого нет».
pub fn mesh_industry(
    structures: &[Structure],
    pipe_lines: &[PipeLine],
    draw: IndustryDraw,
) -> (IndustryLayers, IndustryReport) {
    let (drawn_structures, drawn_pipes): (&[Structure], &[PipeLine]) = if draw.visible {
        (structures, pipe_lines)
    } else {
        (&[], &[])
    };

    let mut layers = IndustryLayers::default();
    let offset = crate::shadow::offset(PIPE_HEIGHT);
    for pipe in drawn_pipes {
        let shifted: Vec<Vec2> = pipe.points.iter().map(|point| *point + offset).collect();
        push_pipe(&mut layers.pipe_shadows, &shifted, pipe.width, SHADOW_COLOR);
    }
    // все тени, потом все линии: иначе тень одной магистрали легла бы на
    // нарисованную до неё
    for pipe in drawn_pipes {
        push_pipe(&mut layers.pipes, &pipe.points, pipe.width, PIPE_COLOR);
    }

    for structure in drawn_structures {
        // рамка сооружения (центр ± радиус) не из этого мира — оно не рисуется
        // вовсе: тень и верх отбросила бы дверь полигона (`push_polygon`), а
        // стена и кромка кладутся квадами как есть — не-число в слое, чей
        // габарит после него не гарантирован. Вместе с точкой бракует радиус
        // вне чисел: у сооружения из way разбор считает его средним
        // расстоянием до вершин, и сумма переполняется на звене за 10^19 м
        let radius = Vec2::splat(structure.radius);
        if !(structure.at - radius).is_finite() || !(structure.at + radius).is_finite() {
            continue;
        }
        if draw.cast_shadows {
            push_shadow(&mut layers.shadows, structure);
        }
        let lift = if draw.lifts {
            drawn_lift(structure.height)
        } else {
            Vec2::ZERO
        };
        // подъём вне чисел: NaN высоты проходит `clamp` как есть, и кромка
        // верха писалась бы квадами с не-числом
        if !lift.is_finite() {
            continue;
        }
        push_wall(&mut layers.walls, structure, lift);
        push_top(&mut layers.tops, structure, lift);
    }

    let report = IndustryReport {
        structures: structures.len(),
        pipes: pipe_lines.len(),
        hidden: !draw.visible,
        vertices: layers.vertex_count(),
    };
    (layers, report)
}

/// Труба лентой: та же лента, что у дорог и путей, только со скруглённым
/// изломом — теплотрасса поворачивает отводом, а не углом.
fn push_pipe(builder: &mut MeshBuilder, points: &[Vec2], width: f32, color: Color) {
    builder.push_ribbon(
        points,
        false,
        width,
        color.to_linear(),
        RibbonJoin::Round,
        RibbonCap::Butt,
    );
}

/// Тень цилиндра — свип его круга по свету: цилиндр сплошной от земли до
/// верха, поэтому тень его силуэта это не сдвинутый круг, а оболочка круга и
/// сдвинутого круга разом. Тем же свипом рисуются тени домов, только там его
/// считает `i_overlay` по контуру, а у круга он выписывается руками.
///
/// Зажим длины — общий с домами [`clamped_length`]: числа подобраны под
/// `cot 59°`, и неподвижный потолок в сорок пять метров на низком солнце
/// уравнял бы тень трубы с тенью пятиэтажки.
fn push_shadow(builder: &mut MeshBuilder, structure: &Structure) {
    let length = clamped_length(structure.height);
    let offset = shadow_dir() * length;
    builder.push_polygon(
        &sweep(structure.at, structure.radius, offset),
        &[],
        SHADOW_COLOR.to_linear(),
    );
}

/// Стена: по квадý на грань, от основания до поднятого верха.
///
/// **Видна половина, обращённая против крена** — та, что смотрит на камеру:
/// верх уезжает от неё, и на снимке у накренённого цилиндра виден его ближний
/// бок. Дальняя половина спрятана за ним целиком, и рисовать её незачем.
///
/// Дна при этом не видно **никогда**, и это не вопрос вкуса, а геометрия:
/// силуэт накренённого цилиндра — стадион (оболочка круга основания и круга
/// верха), круг верха закрывает его верхушку, и ровно остаток закрывают квады
/// ближней половины. Проверяется в одну строчку: при `p` на ближней дуге
/// точка `p + t·lift` пробегает по вертикали `[p_y, p_y + |lift|]`, а верх —
/// `[|lift| − r, |lift| + r]`, и вместе это весь стадион `[−r, |lift| + r]`.
///
/// Пока рисовалась дальняя половина, ближний торец оставался дырой, в которую
/// смотрела тень (тень цилиндра включает круг его основания: земля под ним
/// закрыта от неба целиком) — и из-под трубы вылезал сначала тёмный полудиск,
/// а после попытки закрыть его подошвой — само дно.
fn push_wall(builder: &mut MeshBuilder, structure: &Structure, lift: Vec2) {
    let Some(toward) = lift.try_normalize() else {
        // без крена (плоские режимы) цилиндр стоит отвесно, стены не видно вовсе
        return;
    };
    let base = look_of(structure.kind).wall.to_srgba();
    let step = TAU / CIRCLE_SIDES as f32;
    for side in 0..CIRCLE_SIDES {
        let (from, to) = (
            Vec2::from_angle(side as f32 * step),
            Vec2::from_angle((side + 1) as f32 * step),
        );
        let outward = (from + to).normalize_or(from);
        if outward.dot(toward) > 0.0 {
            continue;
        }
        let (left, right) = (
            structure.at + from * structure.radius,
            structure.at + to * structure.radius,
        );
        builder.push_quad(
            [left, right, right + lift, left + lift],
            shade_by_light(base, outward, WALL_LIT_MIX, WALL_SHADED_MIX).into(),
        );
    }
}

/// Верх: круг и тёмная кромка по краю.
fn push_top(builder: &mut MeshBuilder, structure: &Structure, lift: Vec2) {
    let look = look_of(structure.kind);
    let at = structure.at + lift;
    builder.push_polygon(&disc(at, structure.radius), &[], look.top.to_linear());

    let width = (structure.radius * RIM_SHARE).clamp(*RIM_RANGE.start(), *RIM_RANGE.end());
    if structure.radius <= width {
        return;
    }
    let rim: LinearRgba = look.top.to_srgba().mix(&Srgba::BLACK, RIM_MIX).into();
    let step = TAU / CIRCLE_SIDES as f32;
    let (inner, outer) = (structure.radius - width, structure.radius);
    for side in 0..CIRCLE_SIDES {
        let (from, to) = (
            Vec2::from_angle(side as f32 * step),
            Vec2::from_angle((side + 1) as f32 * step),
        );
        builder.push_quad(
            [
                at + from * inner,
                at + to * inner,
                at + to * outer,
                at + from * outer,
            ],
            rim,
        );
    }
}

/// Тон верха и стены. Металл резервуара светлый и холодный, бетон трубы
/// тёмный и тёплый — на снимке это два разных материала, и на общем плане
/// только по тону их и различить.
struct StructureLook {
    top: Color,
    wall: Color,
}

fn look_of(kind: StructureKind) -> StructureLook {
    let (top, wall) = match kind {
        StructureKind::Tank => ((0.722, 0.722, 0.702), (0.560, 0.560, 0.549)),
        StructureKind::Silo => ((0.741, 0.729, 0.702), (0.580, 0.569, 0.549)),
        StructureKind::Gasometer => ((0.678, 0.678, 0.667), (0.518, 0.518, 0.510)),
        StructureKind::Chimney => ((0.600, 0.560, 0.518), (0.459, 0.427, 0.396)),
        StructureKind::WaterTower => ((0.702, 0.678, 0.651), (0.541, 0.522, 0.502)),
    };
    StructureLook {
        top: Color::srgb(top.0, top.1, top.2),
        wall: Color::srgb(wall.0, wall.1, wall.2),
    }
}

/// Круг правильным многоугольником.
fn disc(at: Vec2, radius: f32) -> Vec<Vec2> {
    let step = TAU / CIRCLE_SIDES as f32;
    (0..CIRCLE_SIDES)
        .map(|side| at + Vec2::from_angle(side as f32 * step) * radius)
        .collect()
}

/// Выпуклая оболочка круга и его копии, сдвинутой на `offset`, — «стадион».
/// Дальняя половина дуги сдвинута, ближняя нет, и прямые борта между ними
/// получаются сами.
fn sweep(at: Vec2, radius: f32, offset: Vec2) -> Vec<Vec2> {
    let Some(along) = offset.try_normalize() else {
        return disc(at, radius);
    };
    let half = CIRCLE_SIDES / 2;
    let step = PI / half as f32;
    let point = |angle: f32| along.rotate(Vec2::from_angle(angle)) * radius;
    let mut ring = Vec::with_capacity(CIRCLE_SIDES + 2);
    // дальняя дуга, от «правой» нормали через сторону сдвига к «левой»
    for index in 0..=half {
        ring.push(at + offset + point(-FRAC_PI_2 + step * index as f32));
    }
    // и обратно ближней дугой, уже без сдвига
    for index in 0..=half {
        ring.push(at + point(FRAC_PI_2 + step * index as f32));
    }
    ring
}

#[cfg(test)]
mod tests;
