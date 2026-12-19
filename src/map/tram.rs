//! Трамвайный слой в мире. Рисунок — линия с поперечной насечкой, ступени
//! зума и их таблица — в крейте (`qwe_osm::layers::tram`, там и проза о нём).
//! Здесь остаётся то, чему нужен мир: тумблер ([`TramStyle`]), ступень зума
//! как ресурс ([`TramZoomBucket`]), место в z-лестнице и материал
//! ([`mesh_tram`]), замер ([`measure_tram`]) и пересборка ([`rebuild_tram`]).

use bevy::prelude::*;
use bevy::settings::{ReflectSettingsGroup, SettingsGroup};

use crate::map::roads::tram_lay::TramTracks;
use crate::map::surface::{self, LayerCost, LayerMaterials, LayerMesh, MaterialSpec, swap_layers};
use crate::map::z::Z_TRAM;
use crate::map::zoom::{ZoomBucket, ZoomLods};
use crate::prefs::retuned;
use qwe_osm::RailLine;
use qwe_osm::layers::tram::{TRAM_LODS, TramReport};

/// Единственная ручка трамвая — рисовать его или нет; строка `Tram` в секции
/// Roads (`ui/roads.rs`), пишется и по BRP, сохраняется между запусками.
/// Правка пересобирает только трамвайный слой ([`rebuild_tram`]) — держать
/// тумблер в [`RoadStyle`](crate::map::RoadStyle) значило бы гнать полную
/// пересборку дорожных слоёв на каждое переключение трамвая.
///
/// Синяя линия с насечкой лежит на самой проезжей части и на общем плане
/// читается как ещё один слой улиц — трамвай выключен, пока его не включат.
#[derive(Resource, Reflect, SettingsGroup, Clone, Copy, PartialEq, Debug, Default)]
#[reflect(Resource, SettingsGroup, Default)]
#[settings_group(group = "tram")]
pub struct TramStyle {
    pub visible: bool,
}

/// [`TRAM_LODS`] как таблица ступеней зум-LOD (`map/zoom.rs`). Пустой enum —
/// тип-маркер, значений у него не бывает.
pub enum TramLods {}

impl ZoomLods for TramLods {
    fn max_zooms() -> impl Iterator<Item = f32> {
        TRAM_LODS.into_iter().map(|lod| lod.max_zoom)
    }
}

/// Текущая ступень [`TRAM_LODS`]; пересечение порога пересобирает трамвайный
/// меш ([`rebuild_tram`]).
pub type TramZoomBucket = ZoomBucket<TramLods>;

/// Трамвайный меш — чтобы пересборка знала, что деспавнуть.
///
/// `Copy` — метку получает каждый слой модуля, а сама она пуста.
#[derive(Component, Clone, Copy)]
pub(crate) struct TramLayerTag;

/// Трамвайный слой текущей ступени зума — рисунок крейта на своём месте
/// z-лестницы под плоским белым материалом. Выключенный трамвай — слой описан
/// и пуст (пустой меш `swap_layers` пропускает сам), а не ранний выход у
/// вызывающего: деспавн в [`rebuild_tram`] безусловен, и второго пути, который
/// мог бы его забыть, нет вовсе.
pub fn mesh_tram(
    bucket: TramZoomBucket,
    style: &TramStyle,
    rails: &[RailLine],
) -> (Vec<LayerMesh>, TramReport) {
    let (builder, report) = qwe_osm::layers::tram::mesh_tram(bucket.index, style.visible, rails);
    // вершинные цвета — материал белый, как у остальных слоёв карты
    let layer = LayerMesh::new(builder, Z_TRAM, "tram", MaterialSpec::Flat);
    (vec![layer], report)
}

/// Офлайн-замер трамвайного слоя — по строке на ступень зума, как у рельсов:
/// ступени здесь тоже отличаются тем, что нарисовано (на дальней ступени шпал
/// нет вовсе).
///
/// Меряется **включённый** трамвай, хотя по умолчанию он выключен: замер о
/// цене слоя, а не о том, показан ли он в игре. Своей сборки у него нет — тот
/// же [`mesh_tram`], что и у игры.
pub fn measure_tram(rails: &[RailLine]) -> Vec<(usize, Vec<LayerCost>)> {
    let style = TramStyle { visible: true };
    (0..TRAM_LODS.len())
        .map(|index| {
            let (layers, report) = mesh_tram(TramZoomBucket::at(index), &style, rails);
            (index, surface::layer_costs(&layers, report.elapsed))
        })
        .collect()
}

/// Когда пересобирать трамвайный слой: ступень зума и тумблер видимости.
/// Выключенный трамвай идёт через ту же пересборку — она и деспавнит слой, и
/// строит его заново пустым, — поэтому тумблер стоит здесь, а не ранним
/// выходом в системе.
///
/// **Вход в мир — не дело стража**: в цепочке входа (`map/mod.rs`,
/// `OnEnter(Playing)`) ступень сеется `seed_zoom_bucket` следом за дорогой и
/// безусловно идёт `rebuild_tram` — по живому [`TramStyle`] и по путям, что
/// положила входная дорога (`spawn_map` стоит в той же цепочке раньше); снимка
/// у слоя нет, правка тумблера во время загрузки не теряется. Первым кадром
/// `Update` страж всё же срабатывает: вход кладёт `TramTracks` безусловно — это
/// единственный входной сигнал оверлея колеи (`roads/adopt.rs`), — и ресурс
/// слушается сырым `resource_changed`. Замена на `retuned` дубль не снимает:
/// повторная вставка поверх существующего ресурса помечает его изменённым, но
/// не добавленным (тик `added` остаётся от `init_resource` при сборке `App`),
/// а условие к входу уже гонялось — `retuned` читает вход как поворот ручки
/// (пин — `tram::tests::a_reinserted_resource_is_retuned`, №169). Слой
/// мешится на входе дважды (две строки `tram meshing:`; при выключенном
/// тумблере вторая сборка пустая). Известно, снятие дубля ждёт слова
/// владельца («Отложено 14», №146); пин —
/// `roads/tests/adopt.rs::the_entry_meshes_the_tram_layer_twice`.
///
/// **Стража перезагрузки здесь нет — и не нужно.** `not(world_reloading)` у дорог и
/// машин охраняет слой, чей вход — тот же триггер перезагрузки (`roads::rebuilds_on`);
/// ни один вход этого условия мир не перезагружает, а [`TramTracks`] кладёт только
/// дорожная дверь, сама под стражем. Кадр ухода в `Loading` с одной записью города
/// стража не будит; правка тумблера или смена ступени, совпавшая с этим кадром,
/// стоит один меш — он уходит со сценой (`DespawnOnExit`), ничего не переживая
/// (пин — `roads/tests/guard.rs::a_departing_frame_wakes_the_tram_guard_only_on_a_coinciding_retune`:
/// правка тумблера — шаг 3, смена ступени настоящим `update_zoom_bucket` — шаг 4, №172).
/// Сама смена города ступень не пишет: камеру ставит вход нового мира
/// (`camera::place_camera_on_world_ready`), он же и пересеивает ступень (`seed_zoom_bucket`).
///
/// **Условие одно, регистрация одна** (см. `roads::rebuilds_on`).
pub fn rebuilds_on() -> impl SystemCondition<()> {
    retuned::<TramZoomBucket>
        .or_else(retuned::<TramStyle>)
        .or_else(resource_changed::<TramTracks>)
}

/// Пересборка трамвайного меша при смене ступени зума или переключении
/// [`TramStyle`] — дорожные и рельсовые слои не трогаются. Выключенный трамвай
/// проходит через ту же пересборку: деспавн старого слоя и никакого нового.
///
/// Пути берутся не из карты, а уложенными по нарисованной улице
/// ([`TramTracks`], пишет сборка дорог): пересобрали дороги с другой формой —
/// пересобрался и трамвай.
pub fn rebuild_tram(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    materials: LayerMaterials,
    bucket: Res<TramZoomBucket>,
    style: Res<TramStyle>,
    tracks: Res<TramTracks>,
    existing: Query<Entity, With<TramLayerTag>>,
) {
    let (layers, report) = mesh_tram(*bucket, &style, &tracks.0);
    swap_layers(
        &mut commands,
        &mut meshes,
        &materials,
        layers,
        TramLayerTag,
        &existing,
    );
    info!("{report}");
}

#[cfg(test)]
mod tests;
