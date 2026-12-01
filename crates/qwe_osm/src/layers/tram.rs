//! Трамвайные пути, вынесенные из дорожных слоёв: трамвай пересобирается по
//! ступеням зума ([`TRAM_LODS`]) — линия держит почти постоянную экранную
//! толщину («почти gizmo»), а шпалы редеют с отъездом камеры и на общем плане
//! исчезают, иначе они сливаются в сплошную массу. Обычные ж/д пути — в
//! [`crate::layers::rail`], со своей таблицей ступеней и своими слоями; стиль
//! дорог (`RoadStyle` у игры) не касается ни тех, ни других. Ручка у трамвая
//! одна — тумблер видимости в игре ([`mesh_tram`] принимает его флагом
//! `visible`), рисовать его или нет.
//!
//! Навмеша путь не касается — люди ходят через рельсы как по земле.

use bevy_color::Color;
use glam::Vec2;

use crate::meshing::{MeshBuilder, RibbonCap, RibbonJoin};
use crate::smooth::smooth_path;
use crate::{RailKind, RailLine};

/// Трамвай — не лента, а линия с поперечной насечкой, как в Яндекс.Картах и
/// 2ГИС. Причина не в стиле: трамвайный путь лежит **на проезжей части**, и
/// лента в ширину колеи закрыла бы улицу, по которой он идёт.
///
/// Цвет — единственное, чем два этих источника различаются: у Яндекса линия
/// тёмно-красная, у 2ГИС синяя. Геометрия одна и та же; взят вариант 2ГИС —
/// синее на сером асфальте видно лучше, а красным на карте уже размечены
/// стены Кремля.
const TRAM_COLOR: Color = Color::srgb(0.290, 0.451, 0.780);

/// Ширина, зажимающая срез Chaikin у трамвая. Ширина линии меняется от ступени
/// к ступени, но осевая обязана оставаться одной и той же — иначе путь ёрзает
/// при переходе через порог зума.
const TRAM_SMOOTH_WIDTH: f32 = 1.2;

/// Стиль зафиксирован — игра переключает только видимость: на
/// линии в полтора-два экранных пикселя стык излома не читается вовсе, а
/// Strong-сглаживание неотличимо от Light. Осевая всегда слегка сглажена —
/// ломаная OSM на повороте даёт тонкой линии заметный угол.
const TRAM_JOIN: RibbonJoin = RibbonJoin::Round;
const TRAM_CAP: RibbonCap = RibbonCap::Round;
const TRAM_PASSES: usize = 1;

/// Шпала одной ступени: длина поперёк пути, толщина и шаг, м. Насечка обязана
/// быть заметно длиннее толщины самой линии — иначе она сливается с ней в
/// утолщение.
pub struct TramTieLod {
    pub length: f32,
    pub thickness: f32,
    pub spacing: f32,
}

/// Ступень зум-LOD трамвая: до какого зума действует и какой геометрией
/// рисуется. Зум — мировых метров на логический пиксель (`PanCamera`).
pub struct TramLod {
    /// Верхняя (исключающая) граница ступени.
    pub max_zoom: f32,
    pub line_width: f32,
    /// `None` — на этой ступени шпалы не рисуются вовсе.
    pub tie: Option<TramTieLod>,
}

/// Ступени зум-LOD: линия целится в ~1.8 px на середине каждой ступени
/// (экранная толщина гуляет в пределах ~1.1–2.9 px — «почти gizmo»), шаг шпал
/// на экране нигде не падает ниже ~10 px — редкая насечка, а не гребёнка. На
/// последней ступени шпалы исчезают, как в 2ГИС на общем плане города.
pub const TRAM_LODS: [TramLod; 5] = [
    TramLod {
        max_zoom: 0.12,
        line_width: 0.14,
        tie: Some(TramTieLod {
            length: 0.45,
            thickness: 0.09,
            spacing: 1.45,
        }),
    },
    TramLod {
        max_zoom: 0.30,
        line_width: 0.34,
        tie: Some(TramTieLod {
            length: 1.1,
            thickness: 0.20,
            spacing: 3.5,
        }),
    },
    TramLod {
        max_zoom: 0.75,
        line_width: 0.85,
        tie: Some(TramTieLod {
            length: 2.8,
            thickness: 0.50,
            spacing: 8.8,
        }),
    },
    TramLod {
        max_zoom: 1.9,
        line_width: 2.1,
        tie: Some(TramTieLod {
            length: 7.0,
            thickness: 1.2,
            spacing: 27.0,
        }),
    },
    TramLod {
        max_zoom: f32::INFINITY,
        line_width: 5.2,
        tie: None,
    },
];

/// Что вышло из сборки трамвая — значением, а не только строкой в логе.
///
/// `tracks` — сколько трамвайных путей пришло **на вход**: обычный рельсовый
/// путь сюда не попадает, у него свой слой ([`crate::layers::rail`]). Не
/// «сколько нарисовано»: выключенный тумблер — это состояние отчёта
/// (`hidden`), а не ноль в счётчике, иначе лог-строка снятого слоя неотличима
/// от города без трамвая. Правило машин (`CarReport::detail` у игры), одно на
/// все пять слоёв.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TramReport {
    pub tracks: usize,
    /// Тумблер выключен: слоя нет, вершин ноль.
    pub hidden: bool,
    pub bucket: usize,
    pub vertices: usize,
    pub elapsed: std::time::Duration,
}

impl std::fmt::Display for TramReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            tracks,
            hidden,
            bucket,
            vertices,
            elapsed,
        } = self;
        if *hidden {
            return write!(f, "tram meshing: hidden ({tracks} tracks)");
        }
        write!(
            f,
            "tram meshing: {tracks} tracks, {vertices} verts in {elapsed:?} (bucket {bucket})"
        )
    }
}

/// Трамвайный слой одной ступени [`TRAM_LODS`]; `step` — её индекс, `visible`
/// — тумблер игры.
///
/// **Чистая функция и единственная дверь в слой.** Линия и шпалы — один цвет,
/// поэтому лежат в одном меше: накладываться сами на себя они могут без всякого
/// z-файтинга.
///
/// **Выключенный трамвай — это описанный, но пустой слой, а не ранний выход у
/// вызывающего.** Ровно тот же приём, что нулевая ширина у заборов: адаптер
/// игры кладёт список безусловно (пустой меш он пропускает сам), и второго
/// пути, который мог бы забыть деспавн, нет вовсе. Пути при этом считаются всё
/// равно — снятый слой говорит о себе [`TramReport::hidden`], а не нулём в
/// счётчике.
pub fn mesh_tram(step: usize, visible: bool, rails: &[RailLine]) -> (MeshBuilder, TramReport) {
    let started = std::time::Instant::now();
    let lod = &TRAM_LODS[step];

    let mut builder = MeshBuilder::default();
    let mut tracks = 0;
    for rail in rails {
        if rail.kind != RailKind::Tram {
            continue;
        }
        // счёт идёт по входу, рисование — по тумблеру: «слой снят» говорит
        // `TramReport::hidden`, а ноль в счётчике остаётся означать «трамвая на
        // карте нет»
        tracks += 1;
        if !visible {
            continue;
        }
        let points = smooth_path(&rail.points, TRAM_SMOOTH_WIDTH, TRAM_PASSES);
        push_tram(&mut builder, &points, lod);
    }

    let report = TramReport {
        tracks,
        hidden: !visible,
        bucket: step,
        vertices: builder.vertex_count(),
        elapsed: started.elapsed(),
    };
    (builder, report)
}

/// Линия и шпалы одного пути на одной ступени LOD — отдельно от сборки слоя
/// ради тестов на геометрию.
fn push_tram(builder: &mut MeshBuilder, points: &[Vec2], lod: &TramLod) {
    let color = TRAM_COLOR.to_linear();
    builder.push_ribbon(points, false, lod.line_width, color, TRAM_JOIN, TRAM_CAP);
    if let Some(tie) = &lod.tie {
        builder.push_ticks(points, tie.length, tie.thickness, tie.spacing, color);
    }
}

#[cfg(test)]
mod tests;
