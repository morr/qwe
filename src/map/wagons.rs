//! Вагоны, стоящие на станционных путях.
//!
//! Станционный парк на снимке — это не пустые нитки рельсов, а **составы**:
//! половина площади любого узла занята стоящими вагонами, и без них горловина
//! читается как схема, а не как фотография. Приём тот же, что с машинами
//! ([`super::cars`]), но слой проще: ручек стиля у него нет, и снимается он
//! только ступенью зума — и сырым OSM второго уровня (`RawOsm::Draw`): вагоны
//! наша достройка, а не данные.
//!
//! Вагоны ставятся **только на служебные пути** (`service=siding|yard|spur`):
//! на главном ходу состав либо идёт, либо его там нет.
//!
//! Но служебный путь — ещё не станция: подъездная ветка к заводу, одиночный
//! тупик и путь парка отстоя размечены одним тегом, а вагоны на снимке стоят
//! только в последнем. Станцию выдаёт **веер**: парк — это пучок параллельных
//! путей в считаных метрах друг от друга, подъездной идёт в одиночку. Поэтому
//! каждый сцеп сперва спрашивает, сколько **других** путей проходит рядом с
//! ним ([`Fan`]), и встаёт с долей, растущей с шириной веера
//! ([`FAN_FILL`]): в парке — почти каждый, на одиночном пути — считаные.
//!
//! Ставятся **сцепами**: несколько вагонов подряд без зазора, потом пустой
//! кусок пути. Ровный ряд через равные промежутки выглядел бы как забор.
//!
//! Как и машины, вагоны — **декорация**: ни навмеша, ни симуляции.

use bevy::prelude::*;

use crate::map::WorldMap;
use crate::map::osm::raw_osm::{DrawBuildout, disables};
use crate::map::surface::{LayerMaterials, LayerMesh, MaterialSpec, swap_layers};
use crate::map::z::Z_WAGON;
use crate::map::zoom::{ZoomBucket, ZoomLods};
use crate::map::{SHADOW_COLOR, SunOnMap};
use crate::prefs::retuned;
use crate::settings::WAGON_MAX_ZOOM;
use qwe_osm::along::{arclengths, place_on_path, up_to_endless};
use qwe_osm::grid::Grid;
use qwe_osm::meshing::MeshBuilder;
use qwe_osm::model::RawOsm;
use qwe_osm::model::distance_to_segment;
use qwe_osm::seed::{Lcg, seed_from_point};
use qwe_osm::shadow;
use qwe_osm::{RailKind, RailLine, ServiceTrack};

/// Габарит четырёхосного вагона, м: полувагон 13.9 × 3.1, высота по борту
/// 3.8 — она и даёт длину тени, тем же котангенсом высоты солнца, что у домов.
const WAGON_LENGTH: f32 = 13.9;
const WAGON_WIDTH: f32 = 3.1;
const WAGON_HEIGHT: f32 = 3.8;
/// Зазор между вагонами в сцепе, м: автосцепка.
const COUPLED_GAP: f32 = 0.9;
/// Сцеп — столько вагонов подряд, обе границы включительно. Счёт, а не метры,
/// поэтому целые: в `f32` верхняя граница не достигалась вовсе — `range` даёт
/// полуинтервал, и `as` усекал сцеп в 16 вагонов до 15.
const RAKE_MIN: u32 = 3;
const RAKE_MAX: u32 = 16;
/// И столько метров пустого пути после него.
const GAP_MIN: f32 = 12.0;
const GAP_MAX: f32 = 90.0;
/// Ближе этого к торцу пути не ставят: там стрелка. Отсчитывается от торцов
/// **всего** пути, а не от каждой его вершины — на изгибе стрелки нет.
const END_MARGIN: f32 = 12.0;
/// Путь короче этого сцепа не держит: за вычетом двух отступов от торцов на
/// нём остаётся меньше двух кузовов.
const TRACK_MIN: f32 = 40.0;

/// Соседний путь — тот, что проходит ближе этого к середине сцепа, м.
/// Междупутье в парке 5.3–6.5 м, так что крайний путь веера видит двух
/// соседей (5.3 и 10.6), а не одного: на 9 м он выпадал бы из собственного
/// парка.
const FAN_REACH: f32 = 12.0;
/// Доля сцепов, которые встают, по числу соседних путей: ни одного, один,
/// два, три и больше. Один сосед — это чаще всего главный ход рядом с
/// разъездом или две параллельные ветки к заводу, и станцией он ещё не
/// делает; веер начинается с двух. В полном парке встаёт чуть больше
/// половины сцепов — занятость пути выходит около 38 %, а не сплошной ряд.
///
/// Замер по кешу Тулы (служебные пути внутри карты, длина по числу соседей
/// 0/1/2/3+): разъезды 0.0/1.1/3.1/15.9 км, пути парков 1.1/2.6/5.3/8.8,
/// подъездные 5.3/3.7/2.9/3.8 — подъездной и есть «обычный» путь.
///
/// Вся строка — прежние 2/10/40/75 %, умноженные на 0.7 по отзыву автора
/// («уменьшить ещё на 30 %»): соотношение станции и одиночного пути то же,
/// меньше стало всего.
const FAN_FILL: [f32; 4] = [0.014, 0.07, 0.28, 0.525];
/// Ячейка индекса отрезков, м: отрезок записан в каждую ячейку, которой
/// касается его рамка, раздутая на [`FAN_REACH`], поэтому запросу хватает
/// одной ячейки своей точки.
const FAN_CELL: f32 = 32.0;

/// Палитра кузовов: полувагон в ржавчине, крытый в сурике, цистерна светлая,
/// хоппер серый. Доли — как на снимке любого узла: половина ряда бурая.
const WAGON_COLORS: [Color; 8] = [
    Color::srgb(0.38, 0.25, 0.20),
    Color::srgb(0.42, 0.28, 0.22),
    Color::srgb(0.33, 0.22, 0.19),
    Color::srgb(0.45, 0.31, 0.25),
    Color::srgb(0.30, 0.33, 0.36),
    Color::srgb(0.55, 0.56, 0.57),
    Color::srgb(0.26, 0.34, 0.31),
    Color::srgb(0.40, 0.41, 0.43),
];

/// Слой вагонов — своя метка, чтобы ступень зума пересобирала только его.
///
/// `Copy` — метку получает каждый слой модуля, а сама она пуста.
#[derive(Component, Clone, Copy)]
pub(crate) struct WagonLayerTag;

/// Ступени зума: вагон втрое длиннее машины, поэтому его порог в 2.5 раза
/// дальше — свой, а не общий с [`super::cars`].
pub enum WagonLods {}

impl ZoomLods for WagonLods {
    fn max_zooms() -> impl Iterator<Item = f32> {
        [WAGON_MAX_ZOOM, f32::INFINITY].into_iter()
    }
}

pub type WagonZoomBucket = ZoomBucket<WagonLods>;

/// Вагон: середина кузова и направление пути под ним.
struct Wagon {
    at: Vec2,
    along: Vec2,
    color: Color,
}

/// Когда пересобирать слой стоящих вагонов: своя ступень зума и осевшее
/// солнце — у вагона своя тень. Ручек стиля у вагонов нет вовсе, а путь
/// сглаживается своей константой (`rail.rs::RAIL_SMOOTHING`), а не ручкой
/// `RoadStyle`, — отсюда условие короче машинного.
///
/// Солнце слой читает не аргументом, а процессной глобалью: `mesh_bodies` сдвигает
/// тень на `shadow::offset(WAGON_HEIGHT)`, а направление и длину тени держит
/// `qwe_osm::sun`, куда `apply_sun` кладёт осевший `SunOnMap`. Поэтому `SunOnMap`
/// здесь — вход, а не остаток: без него тени вагонов стояли бы на солнце, с которым
/// мир вошёл (пины — `tests::the_wagon_shadow_follows_the_sun`,
/// `tests::a_settled_sun_retunes_the_wagon_guard`).
///
/// **Условие одно, регистрация одна** (см. `roads::rebuilds_on`).
///
/// **Вход в мир — не дело стража**: в цепочке входа (`map/mod.rs`,
/// `OnEnter(Playing)`) ступень сеется `seed_zoom_bucket` по поставленной камере
/// и следом безусловно идёт `rebuild_wagons`; посев минует детекцию изменений,
/// так что первый `Update` второй пересборки не заказывает. Мешей потока у
/// слоя нет — правка во время загрузки теряться нечему. Единственный вход со
/// снимка — уровень сырого OSM (`map.knobs.raw`, значение разбора): правка
/// во время загрузки ловит не страж, а перезагрузка мира (`city::parse_knobs_diverged`),
/// а правка кадром ухода доезжает сама: вход в `Loading` читает живую ручку
/// (`loading::ParseInputs`), и новый мир разобран уже с ней (пины —
/// `tests::reload::a_raw_osm_flip_in_the_departing_frame_reaches_the_next_world`,
/// `tests::reload::a_raw_osm_flip_mid_load_enters_by_the_snapshot_and_reloads`).
///
/// **Стража перезагрузки здесь нет**: ступень и солнце мир не перезагружают.
/// Переход ступени, совпавший с кадром ухода, будит страж один раз — дальняя
/// ступень пустая, так что это только снятие слоя за кадр до ухода сцены;
/// ступень — ресурс, она переживает `Loading`, вход нового мира пересеет её по
/// своей камере (`seed_zoom_bucket`). Сама смена города ступень не пишет: камеру
/// ставит вход нового мира, не кадр ухода (пин —
/// `tests::reload::a_zoom_step_in_the_departing_frame_remeshes_once_and_leaves_with_the_scene`).
pub fn rebuilds_on() -> impl SystemCondition<()> {
    retuned::<WagonZoomBucket>.or_else(retuned::<SunOnMap>)
}

/// Пересборка слоя: деспавн старого слоя и повторный спавн из той же
/// `MapData` (когда — [`rebuilds_on`]).
pub fn rebuild_wagons(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    materials: LayerMaterials,
    bucket: Res<WagonZoomBucket>,
    map: Res<WorldMap>,
    existing: Query<Entity, With<WagonLayerTag>>,
) {
    let (layers, report) = mesh_wagons(*bucket, map.knobs.raw, &map.rails);
    swap_layers(
        &mut commands,
        &mut meshes,
        &materials,
        layers,
        WagonLayerTag,
        &existing,
    );
    info!("{report}");
}

/// Что вышло из расстановки вагонов — значением, а не только строкой в логе.
///
/// `standing` — сколько вагонов встало: число, которым этот слой тюнился
/// (1195 на Туле, потом ×0.7 до 866), и до шва его нельзя было ни на чём
/// закрепить, кроме глаза на лог-строке.
///
/// `hidden` — дальняя ступень зума: слой снят, и это состояние отчёта, а не
/// ноль в `standing`. Счётчики тогда нули, и это не заглушка — расстановка в
/// таком случае действительно не идёт, ровно как у машин
/// (`CarReport::detail = None`): снятый слой не должен стоить дороже, чем
/// стоил ранний возврат. Считать вход было бы можно только расставив вагоны,
/// то есть заплатив за то, чего никто не увидит.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct WagonReport {
    pub standing: usize,
    /// Дальняя ступень зума или сырой OSM второго уровня: слой описан и пуст,
    /// расстановка не шла.
    pub hidden: bool,
    pub vertices: usize,
    pub elapsed: std::time::Duration,
}

impl std::fmt::Display for WagonReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            standing,
            hidden,
            vertices,
            elapsed,
        } = self;
        if *hidden {
            return write!(f, "wagons: hidden");
        }
        write!(
            f,
            "wagons: {standing} standing ({vertices} verts) in {elapsed:?}"
        )
    }
}

/// Слой стоящих вагонов на текущей ступени зума.
///
/// **Чистая функция и единственная дверь в слой.** Дальняя ступень отдаёт
/// пустой слой, а не ранний выход у вызывающего: у вагона нет таблицы LOD, он
/// просто пропадает — 13.9-метровый кузов на 2 м/px это те же ~7 экранных
/// пикселей, на которых уже сняты машины. Говорит она об этом
/// [`WagonReport::hidden`], а не нулём в `standing`.
///
/// Так же снимает слой **сырой OSM** второго уровня
/// ([`disables`] с [`DrawBuildout::StandingWagons`]): веер и сцепы —
/// наша расстановка, в данных вагонов нет, ровно как машин (`cars::park_on`).
pub(crate) fn mesh_wagons(
    bucket: WagonZoomBucket,
    raw: RawOsm,
    rails: &[RailLine],
) -> (Vec<LayerMesh>, WagonReport) {
    let started = std::time::Instant::now();
    let hidden = bucket.index > 0 || disables(raw, DrawBuildout::StandingWagons);
    let wagons = if hidden {
        Vec::new()
    } else {
        stable_wagons(rails)
    };
    let builder = mesh_bodies(&wagons);
    let report = WagonReport {
        standing: wagons.len(),
        hidden,
        vertices: builder.vertex_count(),
        elapsed: started.elapsed(),
    };
    // как и у машин: тень полупрозрачна, кузов нет
    let layer = LayerMesh::new(builder, Z_WAGON, "wagons", MaterialSpec::Blend);
    (vec![layer], report)
}

/// Во сколько раз класс пути разрежает сцепы против станционного. Подъездной
/// — вдвое: даже там, где две ветки к заводу идут рядом, состав на них стоит
/// реже, чем в парке.
fn class_fill(service: ServiceTrack) -> f32 {
    match service {
        ServiceTrack::Siding | ServiceTrack::Yard => 1.0,
        ServiceTrack::Spur => 0.5,
    }
}

/// Действующие пути, но не трамвай и не заброшенные: состава они не держат,
/// а значит, и станцию собой не образуют. И не путь на мосту: вагон лежит
/// под путепроводом (`Z_WAGON` ниже настила), и его там не видно.
fn holds_stock(rail: &RailLine) -> bool {
    rail.is_ground_track() && rail.kind == RailKind::Active
}

/// Составы на всех служебных путях.
fn stable_wagons(rails: &[RailLine]) -> Vec<Wagon> {
    let fan = Fan::new(rails);
    let mut wagons = Vec::new();
    for (index, rail) in rails.iter().enumerate() {
        // трамвай и заброшенный путь состава не держат: по первому ходят
        // вагоны другого рода, второй разобран
        let Some(service) = rail.service.filter(|_| holds_stock(rail)) else {
            continue;
        };
        // посев пути — тот же `seed_from_point`, что у улиц и домов: три
        // перемешивающих раунда затем и нужны, что веер станционных путей идёт
        // с шагом в метры, а два раунда сводили бы соседей в один слот
        let mut rng = Lcg::new(seed_from_point(
            rail.points.first().copied().unwrap_or(Vec2::ZERO),
        ));
        let track = Track {
            rail,
            index,
            fill: class_fill(service),
        };
        stand_along(&mut wagons, &track, &fan, &mut rng);
    }
    wagons
}

/// Путь, на который ставят: сам путь, его место в `MapData::rails` (чтобы
/// веер не посчитал его собственным соседом) и множитель его класса.
struct Track<'a> {
    rail: &'a RailLine,
    index: usize,
    fill: f32,
}

/// Индекс отрезков всех путей, держащих состав, — ответ на «сколько других
/// путей проходит рядом с этой точкой».
///
/// Сетка, а не попарный проход: запросов — по одному на сцеп, отрезков — тысячи,
/// и перебор всех отрезков на каждый сцеп был бы квадратичным по городу.
struct Fan<'a> {
    rails: &'a [RailLine],
    segments: Grid<(usize, usize)>,
}

impl<'a> Fan<'a> {
    fn new(rails: &'a [RailLine]) -> Self {
        let mut segments = Grid::new(FAN_CELL);
        for (index, rail) in rails.iter().enumerate() {
            if !holds_stock(rail) {
                continue;
            }
            // звено в бесконечность — битая геометрия: сетке оно не нужно
            for (segment, pair) in up_to_endless(&rail.points).windows(2).enumerate() {
                segments.insert_segment(pair[0], pair[1], FAN_REACH, (index, segment));
            }
        }
        Self { rails, segments }
    }

    /// Сколько путей, кроме `own`, проходит ближе [`FAN_REACH`] к `point`.
    fn width_at(&self, point: Vec2, own: usize) -> usize {
        let mut near: Vec<usize> = Vec::new();
        for &(index, segment) in self.segments.at(point) {
            if index == own || near.contains(&index) {
                continue;
            }
            let points = &self.rails[index].points;
            if distance_to_segment(point, points[segment], points[segment + 1]) < FAN_REACH {
                near.push(index);
            }
        }
        near.len()
    }
}

/// Сцепы вдоль одного пути: сцеп, пустой кусок, сцеп.
///
/// Шаг идёт по дуговой координате **всего** пути ([`qwe_osm::along`]), а не по
/// каждому его звену порознь: станционный путь размечен в OSM короткими
/// звеньями на кривых, и обход `points.windows(2)` выбрасывал такие звенья
/// целиком (в кеше Тулы — половину звеньев и пятую часть длины служебных
/// путей, а 11 путей из 159 оставались пусты только из-за него), отступал от
/// каждой внутренней вершины, где никакой стрелки нет, и сбрасывал на ней фазу
/// сцепа. Тот же обход и по той же причине оставил слой машин
/// ([`super::cars::park_along`]).
///
/// Каждый сцеп сперва бросает кость против доли своего места: класс пути ×
/// [`FAN_FILL`] по ширине веера у середины сцепа. Невставший сцеп оставляет
/// пустым тот кусок пути, который занял бы, — пустоты на одиночном пути от
/// этого длинные, а фаза сцепов вдоль пути не зависит от того, какие встали.
fn stand_along(wagons: &mut Vec<Wagon>, track: &Track, fan: &Fan, rng: &mut Lcg) {
    let rail = track.rail;
    // звено в бесконечность — битая геометрия: путь кончается на его начале,
    // иначе `total = inf` и обход по дуговой координате не кончается
    let points = up_to_endless(&rail.points);
    let (along, total) = arclengths(points);
    if total < TRACK_MIN {
        return;
    }
    let pitch = WAGON_LENGTH + COUPLED_GAP;
    let mut at = END_MARGIN + rng.range(0.0, GAP_MAX);
    // последний **поставленный** вагон: у кузова жёсткая база 13.9 м, и на
    // изломе пути соседи по сцепу наезжают друг на друга. Проверка по мировому
    // расстоянию, а не по дуговой координате, — она ловит любую кривизну
    let mut last: Option<Vec2> = None;
    while at + WAGON_LENGTH <= total - END_MARGIN {
        // кламп сверх того, что делает сам `next_f32`: на длинном диапазоне
        // сумма `from + t·(to − from)` округляется до самого `to` ещё на 127
        // состояниях, и усечение давало сцеп из `RAKE_MAX + 1` вагонов
        let rake = (rng.range(RAKE_MIN as f32, RAKE_MAX as f32 + 1.0) as u32).min(RAKE_MAX);
        let span = rake as f32 * pitch;
        let middle = (at + span / 2.0).min(total - END_MARGIN);
        let width = place_on_path(points, &along, middle)
            .map_or(0, |(point, _)| fan.width_at(point, track.index));
        let fill = track.fill * FAN_FILL[width.min(FAN_FILL.len() - 1)];
        if rng.next_f32() >= fill {
            at += span + rng.range(GAP_MIN, GAP_MAX);
            continue;
        }
        for _ in 0..rake {
            if at + WAGON_LENGTH > total - END_MARGIN {
                break;
            }
            let centre = at + WAGON_LENGTH / 2.0;
            at += pitch;
            let Some((point, direction)) = place_on_path(points, &along, centre) else {
                continue;
            };
            if last.is_some_and(|previous| previous.distance(point) < WAGON_LENGTH) {
                continue;
            }
            last = Some(point);
            wagons.push(Wagon {
                at: point,
                along: direction,
                color: WAGON_COLORS
                    [(rng.next_f32() * WAGON_COLORS.len() as f32) as usize % WAGON_COLORS.len()],
            });
        }
        at += rng.range(GAP_MIN, GAP_MAX);
    }
}

/// Все тени, потом все кузова: иначе тень вагона легла бы на соседний.
///
/// Только меш, без слоя — имя `mesh_wagons` ушло функции слоя, как у машин
/// (`cars::mesh_bodies` под `cars::mesh_cars`).
fn mesh_bodies(wagons: &[Wagon]) -> MeshBuilder {
    let mut builder = MeshBuilder::default();
    let color = SHADOW_COLOR.to_linear();
    let offset = shadow::offset(WAGON_HEIGHT);
    for wagon in wagons {
        builder.push_quad(body(wagon, offset), color);
    }
    for wagon in wagons {
        builder.push_quad(body(wagon, Vec2::ZERO), wagon.color.to_linear());
    }
    builder
}

fn body(wagon: &Wagon, offset: Vec2) -> [Vec2; 4] {
    let half_length = wagon.along * (WAGON_LENGTH / 2.0);
    let half_width = Vec2::new(-wagon.along.y, wagon.along.x) * (WAGON_WIDTH / 2.0);
    let at = wagon.at + offset;
    [
        at - half_length - half_width,
        at + half_length - half_width,
        at + half_length + half_width,
        at - half_length + half_width,
    ]
}

#[cfg(test)]
mod tests;
