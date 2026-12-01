//! Слой оград: линия и её тень.
//!
//! В частном секторе с воздуха видны не дома, а **участки**: земля разрезана
//! сеткой заборов, и без неё дома стоят в общем поле, чего в жизни не бывает.
//! В Туле таких линий 429: 356 заборов, 72 стены (одна из них подпорная —
//! `retaining_wall` рисуется стеной) и одна живая изгородь.
//!
//! Забор сверху — это волосок в четверть метра, и держится он на снимке
//! **тенью**: собственная линия почти не видна, а тень от неё вытекает
//! из-под неё тёмной полосой. Поэтому рисуются обе, и тень — первой.
//!
//! Ширина линии растёт с отдалением ([`FENCE_LODS`], приём трамвая): четверть
//! метра — это меньше пикселя уже на 0.3 м/px, то есть ровно там, где забор
//! обязан быть виден. Целиться в ~1.5 экранных пикселя честнее, чем рисовать
//! честные 25 см и не показать ничего.
//!
//! **Нарисованная ограда и непроходимая — одна и та же.** В навмеше игры
//! ограда лежит со своей физической толщиной (`FENCE_BAND_WIDTH` в
//! `map/footprint.rs`), а не с шириной ленты на экране, и с проёмами там, где
//! сквозь неё идёт дорога или открыта калитка по умолчанию
//! ([`crate::fences::fence_gaps`], `Navmesh::open_sealed_fences` — игра).
//! Здесь в тех же проёмах нет ни линии, ни тени ([`fence_pieces`]): сплошной
//! забор поперёк тропинки, по которой идут пешки, врал бы о проходимости.
//!
//! Единственное расхождение — **мост**: под пролётом ограда стоит и блокирует,
//! но не рисуется ([`BridgeDecks`]): в z-лестнице игры слой заборов лежит выше
//! слоя мостов, и нарисованная там нитка шла бы поверх настила.
//!
//! Здесь — рисунок ([`mesh_fences`] отдаёт один сборщик и отчёт со стадиями);
//! место в z-лестнице, материал, ступень зума как ресурс и фоновая пересборка
//! — адаптер игры (`map/fences.rs`).

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use bevy_color::Color;
use glam::Vec2;

use crate::fences::{BridgeDecks, fence_gaps, fence_pieces};
use crate::geometry::sweep_convex;
use crate::meshing::{MeshBuilder, RibbonCap, RibbonJoin};
use crate::shadow;
use crate::{FenceKind, FenceLine, RoadLine};

/// Высота забора, м: по ней считается длина тени тем же котангенсом высоты
/// солнца, что у домов и вагонов. Двухметровый глухой забор частного сектора.
const FENCE_HEIGHT: f32 = 2.0;
/// Живая изгородь ниже и мягче.
const HEDGE_HEIGHT: f32 = 1.4;

/// Ступень зум-LOD: ширина линии, м. Считана из ~1.5 экранных пикселей на
/// **худшем** краю ступени — той же меркой, что ширина трамвайной линии.
/// Зум — мировых метров на логический пиксель (`PanCamera`).
pub struct FenceLod {
    /// Верхняя (исключающая) граница ступени.
    pub max_zoom: f32,
    /// Ширина линии на ступени, м; ноль — забор на ней не рисуется вовсе.
    pub width: f32,
}

/// Ступени зум-LOD оград: вблизи настоящая доска, дальше линия шире, а за
/// последней чертой ограда снимается — на общем плане сетка участков
/// превращается в грязь. Таблица — здесь, а ступень как ресурс зума игры
/// читает её через `ZoomLods` (`map/fences.rs`).
pub const FENCE_LODS: [FenceLod; 4] = [
    // вблизи — настоящая доска
    FenceLod {
        max_zoom: 0.12,
        width: 0.25,
    },
    FenceLod {
        max_zoom: 0.35,
        width: 0.5,
    },
    FenceLod {
        max_zoom: 0.9,
        width: 1.3,
    },
    // дальше забор не рисуется вовсе: на общем плане сетка участков
    // превращается в грязь
    FenceLod {
        max_zoom: f32::INFINITY,
        width: 0.0,
    },
];

/// Цвета: доска и профнастил серо-бурые, бетонная стена светлее и холоднее,
/// изгородь зелёная, решётка — серый металл.
const FENCE_COLOR: Color = Color::srgb(0.435, 0.404, 0.353);
const RAILING_COLOR: Color = Color::srgb(0.46, 0.46, 0.45);
const WALL_COLOR: Color = Color::srgb(0.549, 0.541, 0.522);
const HEDGE_COLOR: Color = Color::srgb(0.298, 0.376, 0.243);

/// Что вышло из сборки заборов — значением, а не только строкой в логе.
///
/// Числа, которыми этот слой тюнился (429 линий в Туле, ширина ступени), так
/// становятся тем, что можно утверждать в тесте: `info!` на macOS ещё и меряет
/// не то время, потому что App Nap решает, как быстро идёт сборка.
///
/// Снятый слой — это состояние отчёта, а не ноль в счётчике, и состояние это
/// несёт сама `width`: нулевая ширина и значит «на этой ступени не рисуется»,
/// ровно как `None` в `CarReport::detail` игры. Заводить рядом с ней
/// `hidden: bool` значило бы держать два источника одного факта.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FenceReport {
    /// Сколько оград пришло на вход — считается и на снятой ступени.
    pub lines: usize,
    /// Сколько кусков осталось после вырезания проёмов под дороги и калитки:
    /// больше, чем линий, — значит проёмы разрезали ограды. На снятой ступени
    /// ноль: проёмы там не режутся вовсе (`fence_gaps` — 8.7 мс на Туле).
    pub pieces: usize,
    /// Ширина линии на этой ступени, м. Ноль — дальняя ступень, слой снят, и
    /// `Display` печатает `fences: hidden`.
    pub width: f32,
    pub vertices: usize,
    /// Вся сборка шага и её стадии — тем же счётом, что у машин
    /// (`ParkedCars::took` в игре): офлайн-бенч печатает их строками, отчёт —
    /// итогом. На снятой ступени нули.
    pub took: Duration,
    pub gaps_took: Duration,
    pub decks_took: Duration,
    pub pieces_took: Duration,
    pub shadows_took: Duration,
    pub ribbons_took: Duration,
}

impl FenceReport {
    /// Отчёт снятой ступени: ни линии, ни тени, ни стадий.
    fn hidden(lines: usize, width: f32, took: Duration) -> Self {
        Self {
            lines,
            pieces: 0,
            width,
            vertices: 0,
            took,
            gaps_took: Duration::ZERO,
            decks_took: Duration::ZERO,
            pieces_took: Duration::ZERO,
            shadows_took: Duration::ZERO,
            ribbons_took: Duration::ZERO,
        }
    }
}

impl std::fmt::Display for FenceReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            lines,
            pieces,
            width,
            vertices,
            took,
            ..
        } = self;
        if *width <= 0.0 {
            return write!(f, "fences: hidden ({lines} lines)");
        }
        write!(
            f,
            "fences: {lines} lines in {pieces} pieces at {width:.2} m ({vertices} verts) \
             in {took:?}"
        )
    }
}

/// Сначала все тени, потом все линии: иначе тень одного забора легла бы на
/// соседний — то же правило, что у машин и вагонов.
///
/// Рисуется ограда **с проёмами**: там, где сквозь неё идёт дорога или открыта
/// калитка по умолчанию, нет ни линии, ни тени — это те же проёмы, через
/// которые ходят пешки ([`fence_gaps`] / [`fence_pieces`]), и нарисованный
/// сплошной забор поперёк тропинки врал бы о проходимости. И **без того, что
/// накрыто мостом** ([`BridgeDecks`]): этот вырез только отрисовочный,
/// проходимость под пролётом остаётся как была.
///
/// **Чистая функция.** Ступень зума приходит числом — строкой [`FENCE_LODS`],
/// а не ресурсом игры: таблица разворачивается в ширину здесь, а не у
/// вызывающего, как у путей и трамвая. Дальняя ступень (нулевая ширина)
/// выходит рано, до всякого чтения проёмов, и отдаёт пустой сборщик с отчётом
/// «fences: hidden». Один сборщик на линию и тень: тень полупрозрачна, а
/// непрозрачный материал съел бы вершинную альфу, поэтому адаптер игры кладёт
/// слой под блендинг целиком (`map/fences.rs`).
pub fn mesh_fences(
    step: usize,
    fences: &[FenceLine],
    roads: &[RoadLine],
) -> (MeshBuilder, FenceReport) {
    let started = Instant::now();
    let width = FENCE_LODS[step].width;
    if width <= 0.0 {
        return (
            MeshBuilder::default(),
            FenceReport::hidden(fences.len(), width, started.elapsed()),
        );
    }
    let stage = Instant::now();
    let gaps = fence_gaps(fences, roads);
    let gaps_took = stage.elapsed();
    // вырез под настилом шире самого настила ровно на то, на сколько
    // нарисованное вылезает за вырезанную геометрию: круглый торец ленты — на
    // полуширину, мягкая кайма тени — на [`SHADOW_BLUR`]. Одно число на оба,
    // чтобы линия и её тень обрывались на одной черте
    let stage = Instant::now();
    let decks = BridgeDecks::build(roads, (width / 2.0).max(SHADOW_BLUR));
    let decks_took = stage.elapsed();
    let stage = Instant::now();
    let pieces: Vec<(FenceKind, Vec<Vec2>)> = fences
        .iter()
        .zip(&gaps)
        .flat_map(|(fence, gaps)| {
            fence_pieces(fence, gaps, &decks)
                .into_iter()
                .map(|piece| (fence.kind, piece))
        })
        .collect();
    let pieces_took = stage.elapsed();
    let stage = Instant::now();
    let mut builder = MeshBuilder::default();
    push_shadows(&mut builder, &pieces, width, &decks);
    let shadows_took = stage.elapsed();
    let stage = Instant::now();
    for (kind, points) in &pieces {
        let color = match kind {
            FenceKind::Fence => FENCE_COLOR,
            FenceKind::Railing => RAILING_COLOR,
            FenceKind::Wall => WALL_COLOR,
            FenceKind::Hedge => HEDGE_COLOR,
        };
        builder.push_ribbon(
            points,
            false,
            width,
            color.to_linear(),
            RibbonJoin::Round,
            RibbonCap::Round,
        );
    }
    let ribbons_took = stage.elapsed();
    let report = FenceReport {
        lines: fences.len(),
        pieces: pieces.len(),
        width,
        vertices: builder.vertex_count(),
        took: started.elapsed(),
        gaps_took,
        decks_took,
        pieces_took,
        shadows_took,
        ribbons_took,
    };
    (builder, report)
}

/// Мягкий край тени, м — машинный (`SHADOW_BLUR` слоя машин игры): тень забора
/// того же порядка длины, что у машины, а не у дома с его метровой каймой.
const SHADOW_BLUR: f32 = 0.35;

/// Сторон у многоугольника, которым приближён круглый стык и торец ленты.
const JOINT_SIDES: usize = 8;

/// Тень всех оград — одной объединённой фигурой с мягким краем.
///
/// **Свип, а не сдвиг.** Забор — стенка высотой `h` и толщиной в ленту, и
/// тень от неё — сумма Минковского ленты с отрезком света `[0, offset]`: она
/// начинается **под** забором и вытекает из-под него. Сдвинутая копия ленты,
/// что стояла здесь, при солнце 15° уезжала от двухметрового забора на 7.4 м
/// — при ширине ленты в четверть метра это вторая ограда рядом, а не тень.
/// Лента не выпукла, поэтому свип собирается по кускам, каждый из которых
/// выпуклый: прямоугольник каждого звена и многоугольник каждого узла (круглые
/// стыки и торцы ленты, `RibbonJoin::Round` / `RibbonCap::Round`), и каждый заметается
/// [`sweep_convex`] — тем же обходом, что у машин.
///
/// **Куски объединяются**, в отличие от машин: полупрозрачный слой, в котором
/// тень звена и тень узла накладываются, темнел бы пятном на каждом изломе, а
/// в частном секторе заборы стоят вплотную по границам участков, и при низком
/// солнце тени соседних оград ложатся друг на друга по всей длине. Объединение
/// (`i_overlay`, NonZero) снимает и то и другое разом — приём теней зданий.
///
/// Кайма сужается к забору по правилу зданий и машин: доля ширины на вершине
/// — проекция её направления на свет, у основания ноль.
///
/// **Из свипов вычитаются настилы мостов** (`BridgeDecks::outlines`), и это не
/// то же самое, что вырезанные из ограды куски. Кусок — это точки на осевой, а
/// тень приходит на мост **сбоку**: свип забора, кончившегося у самой кромки,
/// вытекает из-под его торца на полотно на всю длину тени (при солнце 15° —
/// семь метров). Обрезать надо площадь, поэтому разность, а не интервал —
/// тайлами, тем же разложением, что у объединения ниже
/// ([`shadow::difference_of`]).
fn push_shadows(
    builder: &mut MeshBuilder,
    pieces: &[(FenceKind, Vec<Vec2>)],
    width: f32,
    decks: &BridgeDecks,
) {
    let half = width / 2.0;
    let joint: Vec<Vec2> = (0..JOINT_SIDES)
        .map(|side| {
            let angle = side as f32 * TAU / JOINT_SIDES as f32;
            Vec2::from_angle(angle) * half
        })
        .collect();
    let mut contours: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut push = |outline: &[Vec2], offset: Vec2| {
        contours.push(
            sweep_convex(outline, offset)
                .iter()
                .map(Vec2::to_array)
                .collect(),
        );
    };
    for (kind, points) in pieces {
        let height = match kind {
            FenceKind::Fence | FenceKind::Wall => FENCE_HEIGHT,
            FenceKind::Hedge => HEDGE_HEIGHT,
            // сквозь решётку свет проходит: сплошная тень метровой решётки
            // посреди проспекта читалась тёмным бруском на асфальте
            FenceKind::Railing => continue,
        };
        let offset = shadow::offset(height);
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let Some(along) = (b - a).try_normalize() else {
                continue;
            };
            let across = along.perp() * half;
            // против часовой: `perp` поворачивает направление звена влево
            push(&[a - across, b - across, b + across, a + across], offset);
        }
        for &point in points {
            let polygon: Vec<Vec2> = joint.iter().map(|&corner| point + corner).collect();
            push(&polygon, offset);
        }
    }

    let contours = shadow::difference_of(&contours, &decks.outlines());
    shadow::push_union(builder, &contours, SHADOW_BLUR);
}

#[cfg(test)]
mod tests;
