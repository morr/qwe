//! Промзона в мире: адаптер слоя крейта. Что и как рисуется из фактов города
//! — [`qwe_osm::layers::industry`] (цилиндры и надземные трубопроводы,
//! «как дома»); здесь — то, что нужно миру: тумблер `IndustryStyle`, ответы
//! режима высот, места пяти слоёв в z-лестнице, материалы и пересборка по
//! солнцу, наклону и тумблеру.

use bevy::prelude::*;
use bevy::settings::{ReflectSettingsGroup, SettingsGroup};

use crate::map::surface::{LayerMaterials, LayerMesh, MaterialSpec, swap_layers};
use crate::map::z::{Z_INDUSTRY, Z_INDUSTRY_SHADOW, Z_INDUSTRY_WALL, Z_PIPE, Z_PIPE_SHADOW};
use crate::map::{BuildingHeightMode, SunOnMap, WorldMap};
use crate::prefs::retuned;
use qwe_osm::layers::industry::{IndustryDraw, IndustryLayers, IndustryReport};
use qwe_osm::{PipeLine, Structure};

/// Слой промзоны — своя метка: пересобирается он по солнцу и по наклону.
///
/// `Copy` — метку получает каждый из пяти слоёв, а сама она пуста.
#[derive(Component, Clone, Copy)]
pub(crate) struct IndustryLayerTag;

/// Единственная ручка промзоны — рисовать её или нет; строка `Industry` в
/// секции Buildings (`ui/buildings.rs`), пишется и по BRP, сохраняется между
/// запусками. Правка пересобирает только слой промзоны
/// ([`rebuild_industry`]) — держать тумблер в
/// [`BuildingHeightMode`](crate::map::BuildingHeightMode) значило бы гнать
/// полную пересборку зданиевых слоёв на каждое переключение цилиндров.
///
/// **Выключена по умолчанию**, по той же причине, что и трамвай: цилиндров на
/// город десяток, стоят они по окраинным площадкам, а тень трубы уходит на
/// полста метров и на общем плане читается пятном неизвестно от чего —
/// промзона включается, когда на неё смотрят.
#[derive(Resource, Reflect, SettingsGroup, Clone, Copy, PartialEq, Debug, Default)]
#[reflect(Resource, SettingsGroup, Default)]
#[settings_group(group = "industry")]
pub struct IndustryStyle {
    pub visible: bool,
}

/// Когда пересобирать слои промзоны: осевшее солнце, режим высот и тумблер
/// видимости.
///
/// Ступени зума у цилиндра нет — его видно ровно настолько, насколько видна
/// его тень, — зато кренится он вместе с домами, отсюда `BuildingHeightMode`.
/// Солнце берётся осевшее (`SunOnMap`), а не ползунок: пересборка читает
/// глобали, которые пишет `apply_sun` уже по нему.
///
/// **Вход в мир — не дело стража**: `rebuild_industry` стоит в цепочке входа
/// (`map/mod.rs`, `OnEnter(Playing)`) безусловно и мешит в кадре входа из
/// живых `BuildingHeightMode` и `IndustryStyle` — снимка у слоя нет, мешей
/// потока тоже, правка во время загрузки не теряется. А вот дома входят из
/// потока под снимок (`loading::MeshInputs`), поэтому режим высот,
/// переключённый во время загрузки, меняет цилиндры, а дома — до следующего
/// поворота ручки.
///
/// **Условие одно, регистрация одна** — и здесь это не теория: слой приехал с
/// `rebuild_industry`, записанной в `Update` дважды, и спавнился по два раза
/// (см. `roads::rebuilds_on`).
pub fn rebuilds_on() -> impl SystemCondition<()> {
    retuned::<SunOnMap>
        .or_else(retuned::<BuildingHeightMode>)
        .or_else(retuned::<IndustryStyle>)
}

/// Пересборка слоя: деспавн старого и спавн нового по живым режиму и тумблеру.
/// Отчёт печатается на каждой сборке — вход в мир и оседшее солнце в том
/// числе: `industry: hidden (…)` при выключенном тумблере — строка входа, а
/// не след пустой работы, под ней ни меша, ни сущности (`spawn_layer`
/// пропускает пустый сборщик). Одна на вход и одна на оседание — пин
/// `tests::the_entry_meshes_the_industry_layer_once`.
pub fn rebuild_industry(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    materials: LayerMaterials,
    map: Res<WorldMap>,
    mode: Res<BuildingHeightMode>,
    style: Res<IndustryStyle>,
    existing: Query<Entity, With<IndustryLayerTag>>,
) {
    let (layers, report) = mesh_industry(&map.structures, &map.pipes, *mode, &style);
    swap_layers(
        &mut commands,
        &mut meshes,
        &materials,
        layers,
        IndustryLayerTag,
        &existing,
    );
    info!("{report}");
}

/// Пять слоёв промзоны снизу вверх: тень трубы, труба, тень цилиндра, его
/// стена и верх — рисунки крейта
/// ([`qwe_osm::layers::industry::mesh_industry`]), расставленные в
/// z-лестницу с материалами. **Единственная дверь в слой**, с прежними именем
/// и сигнатурой: система выше и тесты зовут её, а не крейт напрямую.
///
/// Режим высот игра переводит в три ответа ([`IndustryDraw`]): тумблер и два
/// вопроса режима — рисует ли он длинные тени, кренит ли крыши. Отчёт едет с
/// рисунком и считается в крейте.
pub(crate) fn mesh_industry(
    structures: &[Structure],
    pipe_lines: &[PipeLine],
    mode: BuildingHeightMode,
    style: &IndustryStyle,
) -> (Vec<LayerMesh>, IndustryReport) {
    let draw = IndustryDraw {
        visible: style.visible,
        cast_shadows: mode.casts_shadows(),
        lifts: mode.lifts(),
    };
    let (drawn, report) = qwe_osm::layers::industry::mesh_industry(structures, pipe_lines, draw);
    let IndustryLayers {
        pipe_shadows,
        pipes,
        shadows,
        walls,
        tops,
    } = drawn;
    // тень полупрозрачна, верх и стена нет — блендинг нужен только теням
    let layers = vec![
        LayerMesh::new(
            pipe_shadows,
            Z_PIPE_SHADOW,
            "pipe_shadows",
            MaterialSpec::Blend,
        ),
        LayerMesh::new(pipes, Z_PIPE, "pipes", MaterialSpec::Flat),
        LayerMesh::new(
            shadows,
            Z_INDUSTRY_SHADOW,
            "industry_shadows",
            MaterialSpec::Blend,
        ),
        LayerMesh::new(walls, Z_INDUSTRY_WALL, "industry_walls", MaterialSpec::Flat),
        LayerMesh::new(tops, Z_INDUSTRY, "industry_tops", MaterialSpec::Flat),
    ];
    (layers, report)
}

#[cfg(test)]
mod tests;
