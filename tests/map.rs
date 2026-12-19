//! Тесты проводки слоёв карты — не того, что слой рисует, а того, как
//! `MapPlugin` ставит его системы в расписание.
//!
//! Пиннится здесь правило **«одно условие — одна регистрация»**, записанное в
//! доксах рядом со слоями (`roads::rebuilds_on`, на который ссылаются
//! остальные): две копии одной `rebuild_*` в одном расписании могут сработать
//! в одном кадре обе, и слой заспавнится дважды — деспавн второй копии идёт по
//! данным, снятым до применения команд первой. Это не теория: промзона приехала
//! с `rebuild_industry`, записанной в `Update` дважды.
//!
//! `rebuilds_on()` возвращает новый экземпляр условия на каждый вызов, так что
//! сложить условия через `or_else` вместо второй регистрации — договорённость,
//! а не свойство типа. До этого теста её стерегли только доксы.
//!
//! Второе правило — про вход в мир: слой без мешей в потоке загрузки входит
//! своей безусловной `rebuild_*` в `OnEnter(Playing)` и правку ручки во время
//! загрузки не теряет (звено №149; здания, деревья и заборы теряют — №145).
//! Так входят промзона, вагоны и трамвай (№167).

use std::collections::BTreeMap;

use bevy::asset::AssetPlugin;
use bevy::ecs::schedule::NodeId;
use bevy::ecs::schedule::graph::Direction;
use bevy::prelude::*;

use qwe::loading::AppState;
use qwe::map::MapPlugin;

/// Сколько `rebuild_*` слоёв стоит в `Update` сегодня: дороги, дома, машины,
/// вагоны, заборы, промзона, трамвай, кроны и полоса аллейных деревьев.
/// Рельсы выпали: их ступени собираются все сразу потоком загрузки и ложатся
/// в мир на входе (`rail::spawn_rails`), и пересечение порога переключает
/// видимость, так что в `Update` им пересобираться нечем.
///
/// Нижняя граница, а не точное число: новый слой её поднимает, но ломать тест
/// незачем. Она здесь ради противоположного — чтобы фильтр, переставший что-либо
/// находить (переименовали модуль, `DebugName` остался без имён), не оставил
/// проверку зелёной на пустом множестве.
const LAYER_REBUILDS_IN_UPDATE: usize = 9;

/// Приложение с настоящим `MapPlugin`: проверяется именно его проводка, поэтому
/// плагин берётся целиком, а не по системам.
///
/// Мир не крутится и не будет — расписание читается сразу после `build`, до
/// того как `Schedule` разберёт граф в исполняемый вид. `AssetPlugin` нужен
/// ради `Material2dPlugin`: его `init_asset` требует `AssetServer`.
fn map_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        bevy::state::app::StatesPlugin,
        MapPlugin,
    ));
    app
}

/// Имя функции-системы без пути и без параметров типа:
/// `qwe::map::zoom::update_zoom_bucket<qwe::map::rail::RailLods>` → `update_zoom_bucket`.
fn short_name(name: &str) -> &str {
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit("::").next().unwrap_or(name)
}

#[test]
fn no_layer_rebuild_is_registered_twice_in_update() {
    let app = map_app();
    let update = app
        .get_schedule(Update)
        .expect("MapPlugin ставит системы в Update");

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for (_, system, _) in update.graph().systems.iter() {
        let name = system.name().to_string();
        if name.starts_with("qwe::map::") && short_name(&name).starts_with("rebuild_") {
            *counts.entry(name).or_default() += 1;
        }
    }

    assert!(
        counts.len() >= LAYER_REBUILDS_IN_UPDATE,
        "фильтр нашёл {} слоёв вместо хотя бы {LAYER_REBUILDS_IN_UPDATE} — \
         проверка не на пустом ли она множестве? нашлось: {:?}",
        counts.len(),
        counts.keys().collect::<Vec<_>>(),
    );

    let twice: Vec<_> = counts.iter().filter(|&(_, &n)| n > 1).collect();
    assert!(
        twice.is_empty(),
        "в `Update` по две регистрации одной системы: {twice:?}. \
         Условия складываются через `or_else` в `rebuilds_on()` слоя, \
         а не разносятся по регистрациям — см. `roads::rebuilds_on`",
    );
}

/// Индекс пробы стоит в `Update` после дорожной пересборки: та кладёт куски
/// командами, и ребро между системами — точка их применения. Без него индекс
/// по правке формы дорог строился в том же кадре на старых кусках и ещё раз
/// следующим кадром — две полной пересборки вместо одной (№141: ≈208 мс
/// впустую на осевший поворот ручки).
#[test]
fn the_inspect_index_rebuilds_after_the_road_rebuild() {
    let app = map_app();
    let update = app
        .get_schedule(Update)
        .expect("MapPlugin ставит системы в Update");
    let graph = update.graph();

    let find = |short: &str| {
        graph
            .systems
            .iter()
            .find_map(|(key, system, _)| {
                let name = system.name().to_string();
                (name.starts_with("qwe::map::") && short_name(&name) == short)
                    .then_some(NodeId::System(key))
            })
            .unwrap_or_else(|| {
                panic!(
                    "в `Update` нет системы {short}: фильтр нашёл {:?}",
                    graph
                        .systems
                        .iter()
                        .map(|(_, s, _)| s.name().to_string())
                        .collect::<Vec<_>>()
                )
            })
    };
    let (roads, index) = (find("rebuild_roads"), find("rebuild_index"));

    // ребро идёт от того, кто раньше; до сборки расписания оно может
    // указывать на набор, в котором стоит дорожная система (тройка в
    // `map/mod.rs`), — набор раскрывается в члена через граф иерархии
    let (edges, hierarchy) = (graph.dependency().graph(), graph.hierarchy().graph());
    let ordered = edges
        .neighbors_directed(index, Direction::Incoming)
        .any(|before| before == roads || hierarchy.contains_edge(before, roads));
    assert!(
        ordered,
        "rebuild_index не стоит после rebuild_roads: индекс будет строиться на старых кусках",
    );
}

/// Слои без мешей в потоке загрузки входят в мир своей безусловной
/// пересборкой — из живых ручек, не из снимка: правка во время загрузки им
/// не теряется (№149), в отличие от зданий, деревьев и заборов (№145).
/// Это промзона, вагоны и трамвай (№167): все три `rebuild_*` стоят в
/// `OnEnter(Playing)` по одному разу, а ступени вагонов и трамвая сеются в
/// той же цепочке прямо перед своей пересборкой.
#[test]
fn industry_and_wagons_enter_the_world_by_their_own_rebuild() {
    let app = map_app();
    let entry = app
        .get_schedule(OnEnter(AppState::Playing))
        .expect("MapPlugin ставит системы в OnEnter(Playing)");
    let graph = entry.graph();
    // полное имя: посевов ступеней в цепочке входа восемь, вагонный от прочих отличает
    // только параметр типа — `short_name` здесь не годится
    let only = |needle: &str| -> NodeId {
        let found: Vec<NodeId> = graph
            .systems
            .iter()
            .filter(|(_, system, _)| system.name().contains(needle))
            .map(|(key, _, _)| NodeId::System(key))
            .collect();
        assert_eq!(
            found.len(),
            1,
            "в OnEnter(Playing) {needle} стоит не по одному разу"
        );
        found[0]
    };

    only("qwe::map::industry::rebuild_industry");
    only("qwe::map::tram::rebuild_tram");

    // посев раньше пересборки: ребро идёт от посева либо от набора, в котором
    // он стоит (цепочки входа вложены) — та же проверка, что у индекса проба
    let (edges, hierarchy) = (graph.dependency().graph(), graph.hierarchy().graph());
    let seeded_first = |rebuild: &str, seed: &str| {
        let (rebuild, seed) = (only(rebuild), only(seed));
        edges
            .neighbors_directed(rebuild, Direction::Incoming)
            .any(|before| before == seed || hierarchy.contains_edge(before, seed))
    };
    assert!(
        seeded_first(
            "qwe::map::wagons::rebuild_wagons",
            "qwe::map::zoom::seed_zoom_bucket<qwe::map::wagons::WagonLods>"
        ),
        "seed_zoom_bucket<WagonLods> не стоит перед rebuild_wagons: \
         вагоны войдут в мир по ступени прошлого мира"
    );
    assert!(
        seeded_first(
            "qwe::map::tram::rebuild_tram",
            "qwe::map::zoom::seed_zoom_bucket<qwe::map::tram::TramLods>"
        ),
        "seed_zoom_bucket<TramLods> не стоит перед rebuild_tram: \
         трамвай войдёт в мир по ступени прошлого мира"
    );
}
