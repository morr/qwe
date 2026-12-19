//! Слой оград в мире. Рисунок — линия и её тень, ступени зума и их таблица —
//! в крейте (`qwe_osm::layers::fences`, там и проза о нём). Здесь остаётся то,
//! чему нужен мир: ступень зума как ресурс ([`FenceZoomBucket`]), место в
//! z-лестнице и материал ([`mesh_fences`]), сборка в фоне ([`FenceBuild`]),
//! вход в мир ([`rebuild_fences`], [`entry_layers`]) и офлайн-замер
//! ([`measure_fences`]).

use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};

use crate::map::SunOnMap;
use crate::map::WorldMap;
use crate::map::prepare::PreparedMeshes;
use crate::map::surface::{LayerCost, LayerMaterials, LayerMesh, MaterialSpec, swap_layers};
use crate::map::z::Z_FENCE;
use crate::map::zoom::{ZoomBucket, ZoomLods};
use crate::prefs::retuned;
use qwe_osm::layers::fences::{FENCE_LODS, FenceReport};
use qwe_osm::{FenceLine, MapData, RoadLine};

/// [`FENCE_LODS`] как таблица ступеней зум-LOD (`map/zoom.rs`): вблизи
/// настоящая доска, дальше линия шире, за последней чертой ограда снимается.
/// Пустой enum — тип-маркер, значений у него не бывает.
pub enum FenceLods {}

impl ZoomLods for FenceLods {
    fn max_zooms() -> impl Iterator<Item = f32> {
        FENCE_LODS.iter().map(|lod| lod.max_zoom)
    }
}

/// Текущая ступень [`FENCE_LODS`]; пересечение порога пересобирает слой —
/// задачей в фоне, а не в кадре ([`queue_fence_rebuild`]).
pub type FenceZoomBucket = ZoomBucket<FenceLods>;

/// Слой заборов — своя метка: пересобирается он по ступени зума и по солнцу.
///
/// `Copy` — потому что метку получает каждый слой модуля, а метка пуста.
#[derive(Component, Clone, Copy)]
pub(crate) struct FenceLayerTag;

/// Когда пересобирать слой оград: своя ступень зума и осевшее солнце.
///
/// Солнце — потому что видно у ограды в первую очередь **тень**: сверху сам
/// забор это волос в четверть метра. Осевшее (`SunOnMap`), а не ползунок
/// (`SunStyle`): иначе слой пересобирался бы на каждом делении шкалы и с ещё
/// не доехавшим солнцем.
///
/// **Условие одно, регистрация одна** (см. `roads::rebuilds_on`).
pub fn rebuilds_on() -> impl SystemCondition<()> {
    retuned::<FenceZoomBucket>.or_else(retuned::<SunOnMap>)
}

/// Заборы входной ступени для потока загрузки: ступень по зуму, с которым
/// мир откроется (`camera::next_entry_zoom`, приезжает в снимке стилей),
/// слои и номер ступени. Дальняя ступень отдаёт пустой список — отчёт
/// «fences: hidden», спавнить нечего.
pub fn entry_layers(
    zoom: f32,
    fences: &[FenceLine],
    roads: &[RoadLine],
) -> (usize, Vec<LayerMesh>, FenceReport) {
    let bucket = FenceZoomBucket::for_zoom(zoom);
    let (layers, report) = mesh_fences(bucket, fences, roads);
    (bucket.index, layers, report)
}

/// Скрытая ступень лестницы заборов: дальше последней черты забор не
/// рисуется вовсе, и сборка слоя выходит рано, до всякого чтения проёмов.
/// Раньше по ней гейтилась перекрытая загрузка (запись 66 сняла гейт — лейн
/// заборов теперь всегда во второй волне, по клону с открытыми калитками);
/// имя черты осталось лестнице — тесты пинят её границы.
#[cfg(test)]
pub(crate) fn entry_step_hidden(zoom: f32) -> bool {
    FENCE_LODS[FenceZoomBucket::for_zoom(zoom).index].width <= 0.0
}

/// Спавн слоя заборов **на входе в мир**. Слой приходит из потока загрузки
/// (`PreparedMeshes`, собран под прогноз зума входа `camera::next_entry_zoom`);
/// прогноз разъехался с камерой — сборка в кадре, как до переноса, под экраном
/// загрузки. Пересечение порога зума и осевшее солнце ведёт
/// [`queue_fence_rebuild`]: сборка шага на большом городе стоит секунды.
#[allow(clippy::too_many_arguments)]
pub fn rebuild_fences(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    materials: LayerMaterials,
    bucket: Res<FenceZoomBucket>,
    map: Res<WorldMap>,
    mut prepared: ResMut<PreparedMeshes>,
    mut build: ResMut<FenceBuild>,
    existing: Query<Entity, With<FenceLayerTag>>,
) {
    // мир сменился: сборка прошлой истории чужому городу не подменяется
    *build = FenceBuild::default();
    let prepared =
        std::mem::take(&mut prepared.0.fences).filter(|(step, _, _)| *step == bucket.index);
    let (layers, report) = match prepared {
        Some((_, layers, report)) => (layers, report),
        None => mesh_fences(*bucket, &map.fences, &map.roads),
    };
    swap_layers(
        &mut commands,
        &mut meshes,
        &materials,
        layers,
        FenceLayerTag,
        &existing,
    );
    info!("{report}");
}

/// Фоновая сборка слоя заборов — то, что стоит пересечение порога зума.
///
/// Сборка шага на большом городе стоит секунды (Париж: 1.2–2.3 с — свип и
/// объединение теней десяти тысяч кусков), и в кадре ей делать нечего:
/// пересечение ставит задачу ([`queue_fence_rebuild`]), старый слой остаётся
/// на экране, готовый меш подменяется ([`apply_fence_rebuild`]) — спавн
/// нового и деспавн старого в одной командной очереди, ни кадра без слоя,
/// ни кадра с двумя. `generation` отбрасывает устаревший результат: пока
/// сборка идёт, порог могли пересечь ещё раз или осело солнце.
#[derive(Resource, Default)]
pub struct FenceBuild {
    generation: u64,
    task: Option<Task<(u64, Vec<LayerMesh>, FenceReport)>>,
}

/// Пересборка слоя заборов на пересечении порога зума и на осевшем солнце —
/// задачей, не в кадре. Дальняя ступень (нулевая ширина) слоёв не строит и
/// снимается сразу, как и раньше: деспавн и до правки был всей ценой этого
/// пересечения.
///
/// Кадр ухода — не исключение: совпавшее с ним пересечение ставит задачу, но
/// подмены не будет — `apply_fence_rebuild` стоит под `in_state(Playing)`, а вход
/// нового мира (`rebuild_fences`) начинает с `FenceBuild::default()`: задача
/// отбрасывается, её меш не спавнится. Отбрасывается **результат**, а не
/// сборка: drop `Task` лишь закрывает задачу, а сборка без единого `await`
/// уже идёт на потоке `AsyncComputeTaskPool` — на стадиях теней расходясь по
/// всем ядрам (`shadow::push_union` через `in_parallel`) — и дособирает до
/// конца молча: отчёт печатает только подмена. Париж — до 2.4 с поверх окна
/// загрузки, Тула — миллисекунды, ещё в старом мире. Пины — `tests::reload`.
/// Порядок кадров — пин трамвая, `roads/tests/guard.rs`, шаг 4.
pub fn queue_fence_rebuild(
    mut commands: Commands,
    bucket: Res<FenceZoomBucket>,
    map: Res<WorldMap>,
    mut build: ResMut<FenceBuild>,
    existing: Query<Entity, With<FenceLayerTag>>,
) {
    build.generation += 1;
    if FENCE_LODS[bucket.index].width <= 0.0 {
        build.task = None;
        for entity in &existing {
            commands.entity(entity).despawn();
        }
        // отчёт снятой ступени — из той же двери: она выходит рано, до чтения
        // проёмов, и говорит «fences: hidden»
        let (_, report) = mesh_fences(*bucket, &map.fences, &map.roads);
        info!("{report}");
        return;
    }
    // чистая функция читает срезы, задача — владельца: ограды и дороги
    // копируются (Париж — десятки МБ, миллисекунды), ресурс карты не
    // разделяется с потоком
    let (fences, roads) = (map.fences.clone(), map.roads.clone());
    let (generation, index) = (build.generation, bucket.index);
    build.task = Some(AsyncComputeTaskPool::get().spawn(async move {
        let (layers, report) = mesh_fences(FenceZoomBucket::at(index), &fences, &roads);
        (generation, layers, report)
    }));
}

/// Подмена слоя готовой фоновой сборкой. Спавн нового и деспавн старого
/// стоят в одной командной очереди и применяются в одном синх-пойнте — кадр
/// рендера видит либо старый слой, либо новый, никогда оба и никогда ни
/// одного. Устаревшая сборка выбрасывается: её место уже заняла новая задача.
pub fn apply_fence_rebuild(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    materials: LayerMaterials,
    mut build: ResMut<FenceBuild>,
    existing: Query<Entity, With<FenceLayerTag>>,
) {
    let Some(task) = build.task.as_mut() else {
        return;
    };
    let Some((generation, layers, report)) = check_ready(task) else {
        return;
    };
    build.task = None;
    if generation != build.generation {
        return;
    }
    swap_layers(
        &mut commands,
        &mut meshes,
        &materials,
        layers,
        FenceLayerTag,
        &existing,
    );
    info!("{report}");
}

/// Слой оград текущей ступени зума — рисунок крейта
/// (`qwe_osm::layers::fences::mesh_fences`: линия и её тень одним мешем, с
/// проёмами и без того, что накрыто мостом) на своём месте z-лестницы.
///
/// **Единственная дверь в слой**, с прежними именем и сигнатурой: система,
/// поток загрузки, замер и тесты зовут её, а не крейт напрямую. Тень
/// полупрозрачна, сама линия нет — один меш с блендингом. Дальняя ступень
/// (нулевая ширина) — пустой список слоёв и отчёт «fences: hidden», а не
/// особый случай у вызывающего: спавнить нечего.
pub fn mesh_fences(
    bucket: FenceZoomBucket,
    fences: &[FenceLine],
    roads: &[RoadLine],
) -> (Vec<LayerMesh>, FenceReport) {
    let (builder, report) = qwe_osm::layers::fences::mesh_fences(bucket.index, fences, roads);
    if report.width <= 0.0 {
        return (Vec::new(), report);
    }
    let layer = LayerMesh::new(builder, Z_FENCE, "fences", MaterialSpec::Blend);
    (vec![layer], report)
}

/// Замер слоя заборов без мира — для офлайн-бенча, по той же причине, что и
/// `measure_cars`. Строка на ступень — цена пересечения порога зума (до
/// фоновой сборки она целиком падала на кадр), стадии — из самой широкой
/// ступени, своими строками: свип и объединение теней в них и сидят.
pub fn measure_fences(map: &MapData) -> Vec<LayerCost> {
    let mut costs = Vec::new();
    let mut widest: Option<FenceReport> = None;
    for (name, step) in [("fences 0.25", 0), ("fences 0.50", 1), ("fences 1.30", 2)] {
        let (_, report) = mesh_fences(FenceZoomBucket::at(step), &map.fences, &map.roads);
        costs.push(LayerCost {
            name,
            vertices: report.vertices,
            elapsed: report.took,
        });
        // стадии берутся из самой широкой ступени: у неё длиннее свип и лента
        widest = match widest {
            Some(best) if best.took >= report.took => Some(best),
            _ => Some(report),
        };
    }
    let report = widest.expect("у оград есть ступени, не считая дальней");
    for (name, took) in [
        ("fences gaps", report.gaps_took),
        ("fences decks", report.decks_took),
        ("fences pieces", report.pieces_took),
        ("fences shadows", report.shadows_took),
        ("fences ribbons", report.ribbons_took),
    ] {
        costs.push(LayerCost {
            name,
            vertices: 0,
            elapsed: took,
        });
    }
    costs
}

#[cfg(test)]
mod tests;
