//! Рестарт мира по R [Q17]: despawn пешек (люди, трупы-сущности, демоны,
//! ходок) + сброс ресурсов через `WorldStarted` → мир отстраивается заново
//! (залп демонов — спавнером, люди — здесь). Сущности запечённого поля и
//! дальнего слоя забирают их обсерверы `WorldStarted` (`silhouette/bake.rs`,
//! `silhouette/far.rs`): рестарт идёт мимо `Loading`, и `DespawnOnExit` на
//! них не срабатывает.
//!
//! Карта — не состояние прогона, и рестарт её не трогает. Слои, вошедшие в
//! мир своей пересборкой в `OnEnter(Playing)` (`map/mod.rs`: вагоны, промзона,
//! трамвай — мешей потока у них нет), переживают рестарт как есть: ни деспавна,
//! ни пересборки — `OnEnter` для рестарта не стреляет, ни один обсервер
//! `WorldStarted` карту не читает, и ни один вход их меша рестарт не пишет.
//! Пин — `map/industry/tests.rs::a_restart_keeps_the_layers_that_enter_by_their_own_rebuild`
//! (№168). Пересборка после R возможна одна — камера: обсервер
//! `camera.rs::on_restart_place_camera` возвращает стартовый вид, и переход
//! порога зума пересобирает слой как всякий зум.

use bevy::input::common_conditions::input_just_pressed;
use bevy::prelude::*;

use crate::demon::Demon;
use crate::dev::TestWalker;
use crate::human::{CorpseTag, Human, PopulationSpawn};
use crate::loading::{AppState, WorldStarted};

// `Default` в reflect-регистрации — для BRP: `brp event RestartEvent` без
// аргументов конструирует значение через `ReflectDefault`, и без него запрос
// валит приложение паникой в `process_remote_requests`
#[derive(Event, Reflect, Debug, Default)]
#[reflect(Event, Default)]
pub struct RestartEvent {
    /// Увезти камеру к порталу, как второе `R` подряд.
    ///
    /// Одиночное `R` оставляет камеру там, где велит настройка `position`:
    /// пользователь разглядывал участок карты и хочет разглядывать его
    /// дальше. Рестарт же по смене настройки мира (seed, тумблер
    /// детерминизма) — это **другой мир**, а не тот же сначала: смотреть на
    /// прежний участок незачем, и без переезда камеры перезапуск вообще
    /// незаметен — толпа на экране выглядит так же, и правка настройки
    /// читается как «ничего не произошло».
    pub to_portal: bool,
}

/// «Рестарт заказан, выполнить в ближайшем `PreUpdate`».
///
/// Единственный способ попросить рестарт откуда угодно, кроме клавиши R:
/// смена seed'а, переключение детерминированного режима, запись по BRP. Прямо
/// триггерить [`RestartEvent`] из `Update` нельзя — `on_restart` сносит сцену
/// в обсервере, и команды соседних систем того же расписания применились бы к
/// уже мёртвым сущностям (см. комментарий к расписанию ниже).
#[derive(Resource, Reflect, Default, Debug)]
#[reflect(Resource, Default)]
pub struct RestartPending(pub bool);

pub struct RestartPlugin;

impl Plugin for RestartPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<RestartEvent>()
            .register_type::<RestartPending>()
            .init_resource::<RestartPending>()
            // гейт на самом обсервере, а не только на триггерах: голый
            // `brp event RestartEvent` минует оба и, придя в `Loading`, спавнил
            // бы население поверх навмеша, который ещё заполняет поток
            // загрузки, — а `OnEnter(Playing)` затем расселил бы второе.
            // Событие вне `Playing` просто отбрасывается
            .add_observer(on_restart.run_if(in_state(AppState::Playing)))
            // `PreUpdate`, а не `Update`: рестарт сносит сцену прямо в
            // обсервере, и из середины `Update` он убивал сущности, на которые
            // уже собраны, но ещё не применены команды соседних систем того же
            // расписания (`pick_wander_targets`, диспетчер и приёмник поиска
            // пути) — их буфер применялся к мёртвой сущности и ронял
            // приложение. В `PreUpdate` после `InputSystems` несделанных
            // буферов нет вовсе, а спавн всё ещё успевает к распространению
            // трансформов в `PostUpdate` того же кадра.
            .add_systems(
                PreUpdate,
                (
                    trigger_restart
                        .run_if(
                            input_just_pressed(KeyCode::KeyR).and_then(in_state(AppState::Playing)),
                        )
                        // «r» в поле ввода — это буква, а не рестарт мира
                        .run_if(not(crate::ui::typing_in_text_input)),
                    trigger_pending_restart
                        .run_if(in_state(AppState::Playing))
                        .run_if(|pending: Res<RestartPending>| pending.0),
                )
                    // сосед по слоту — `dev.rs::apply_virtual_key` (тоже
                    // `PreUpdate` после `InputSystems`, ребра между ними нет):
                    // в живом приложении он идёт вторым, и нажим `brp key KeyR`
                    // ложится уже после читателя, снимаясь следующим кадром;
                    // порядок решает сортировка графа, а не код (на маленькой
                    // стойке в `tests` ниже соседи встают наоборот); корень —
                    // отсутствие ребра — держит пин, правка ждёт слова владельца
                    .after(bevy::input::InputSystems),
            )
            .add_systems(OnExit(AppState::Playing), drop_pending_restart);
    }
}

/// Перезагрузка мира поглощает отложенный рестарт: она сильнее — новый мир и
/// так строится с нуля.
///
/// Иначе флаг переживает `Loading` (гейт `in_state(Playing)` не пускает
/// `trigger_pending_restart` в кадре перехода, а снимается флаг только в нём
/// самом) и выстреливает лишним рестартом уже в новом мире. Сойтись в одном
/// кадре смене города и смене seed'а есть чем: `prefs::ResetSettings` правит
/// обе настройки разом, и то же самое делает пакетная запись по BRP.
fn drop_pending_restart(mut pending: ResMut<RestartPending>) {
    pending.0 = false;
}

fn trigger_restart(mut commands: Commands) {
    // одиночное R камеру не двигает; портал — это второе R подряд, и его
    // ловит по времени `camera.rs::on_restart_place_camera`
    commands.trigger(RestartEvent { to_portal: false });
}

/// Отложенный рестарт, заказанный через [`RestartPending`], — в том же слоте
/// расписания, что и клавиша R, и ровно по той же причине.
///
/// Всегда «к порталу»: этот путь — только смена настройки мира, то есть
/// новый мир, а не текущий сначала (см. [`RestartEvent::to_portal`]).
fn trigger_pending_restart(mut commands: Commands, mut pending: ResMut<RestartPending>) {
    pending.0 = false;
    commands.trigger(RestartEvent { to_portal: true });
}

fn on_restart(
    _event: On<RestartEvent>,
    mut commands: Commands,
    population: PopulationSpawn,
    scene_entities: Query<
        Entity,
        Or<(With<Human>, With<CorpseTag>, With<Demon>, With<TestWalker>)>,
    >,
) {
    let count = scene_entities.iter().count();
    info!("restart: despawning {count} scene entities");

    for entity in &scene_entities {
        commands.entity(entity).despawn();
    }

    // всё состояние прогона — спавнер, счётчики, часы, тики, замороженный
    // бэкенд — сбрасывают обсерверы `WorldStarted`, каждый в своём модуле;
    // триггер стоит до расселения, так что сбросы применяются раньше,
    // чем лягут команды спавна
    commands.trigger(WorldStarted);

    // состояние ГПСЧ сбрасывать нечего: все потоки выводятся из `WorldSeed` и
    // `PawnId`, а `spawned = 0` у сброшенного спавнера возвращает демонам те
    // же номера — значит, и те же потоки (см. `src/rng.rs`)
    population.spawn(&mut commands);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dev::{DevPlugin, VirtualKey};
    use bevy::ecs::schedule::{NodeId, Schedules};
    use bevy::input::keyboard::{Key, KeyboardInput};
    use bevy::input::{ButtonState, InputPlugin};
    use bevy::state::app::StatesPlugin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Стойка без мира: `AppState::Playing`, ни сцены, ни ресурсов мира.
    /// Плагины — в порядке `main.rs` (`RestartPlugin` раньше `DevPlugin`): кто
    /// из двух систем одного слота идёт первым, решает сортировка графа
    /// расписания, а не код. Настоящий `on_restart` не проходит валидацию
    /// параметров (нет `PopulationSpawn`) и снимается предупреждением;
    /// читателя считает собственный обсервер теста.
    fn stand() -> (App, Arc<AtomicUsize>) {
        let fired = Arc::new(AtomicUsize::new(0));
        let counter = fired.clone();
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputPlugin, StatesPlugin))
            .insert_state(AppState::Playing)
            .set_error_handler(bevy::ecs::error::warn)
            .add_plugins((RestartPlugin, DevPlugin))
            .add_observer(move |_: On<RestartEvent>| {
                counter.fetch_add(1, Ordering::SeqCst);
            });
        (app, fired)
    }

    /// Нажим R, как его приносит окно: сообщение `KeyboardInput`, его читает
    /// `keyboard_input_system` из `InputSystems`. Только `PreUpdate`: читатель
    /// стоит там, а системы `Update` стойки без окна невалидны.
    fn real_r(app: &mut App) {
        app.world_mut().write_message(KeyboardInput {
            key_code: KeyCode::KeyR,
            logical_key: Key::Character("r".into()),
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
        app.world_mut().run_schedule(PreUpdate);
    }

    /// Нажим R, как его пишет `brp key`: ресурс `VirtualKey`, его обращает в
    /// нажим `dev.rs::apply_virtual_key` — сосед читателя по слоту.
    fn virtual_r(app: &mut App) {
        *app.world_mut().resource_mut::<VirtualKey>() = VirtualKey {
            active: true,
            key: KeyCode::KeyR,
        };
        app.world_mut().run_schedule(PreUpdate);
    }

    /// Настоящая клавиша доходит до читателя: сообщение → `InputSystems` →
    /// `trigger_restart`. Пин статус-кво (звено №160).
    #[test]
    fn a_real_key_r_reaches_the_restart_reader() {
        let (mut app, fired) = stand();
        real_r(&mut app);
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "настоящий R не дошёл до читателя"
        );
    }

    /// На этой стойке сортировка ставит инъектор первым, и виртуальная клавиша
    /// доходит. В живом приложении та же пара встаёт наоборот — читатель
    /// первым, `brp key KeyR` не доходит (обзор №159, дважды измерено звеном
    /// №160): порядок соседей без ребра решает граф расписания, а не код.
    /// Корень держит следующий пин.
    #[test]
    fn a_virtual_key_r_reaches_the_restart_reader_on_a_small_stand() {
        let (mut app, fired) = stand();
        virtual_r(&mut app);
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "на стойке инъектор шёл первым; порядок соседей изменился — сверь с живым приложением"
        );
        assert!(
            !app.world().resource::<VirtualKey>().active,
            "нажим не израсходован"
        );
    }

    /// Читатель R и инъектор виртуальной клавиши стоят в одном слоте без ребра
    /// — от этого `brp key KeyR` в игре до читателя не доходит. Пин статус-кво
    /// известного дефекта (обзор №159, звено №160): при правке ребро
    /// появляется, и ожидание переворачивается.
    #[test]
    fn the_r_reader_and_the_virtual_key_injector_are_not_ordered() {
        let (mut app, _fired) = stand();
        let world = app.world_mut();
        let schedule = world
            .resource_mut::<Schedules>()
            .remove(PreUpdate)
            .expect("расписание заведено плагинами");
        // граф читается до `initialize`: после него контейнер систем пуст — узлы
        // уходят в исполнение; рёбра зависимостей ложатся при конфигурации
        let graph = schedule.graph();
        let key_of = |name: &str| {
            let names: Vec<_> = graph
                .systems
                .iter()
                .map(|(_, system, _)| system.name().to_string())
                .collect();
            graph
                .systems
                .iter()
                .find_map(|(key, system, _)| (system.name().contains(name)).then_some(key))
                .unwrap_or_else(|| panic!("система {name} не заведена в PreUpdate; там: {names:?}"))
        };
        let reader = key_of("qwe::restart::trigger_restart");
        let injector = key_of("qwe::dev::apply_virtual_key");
        let dependency = graph.dependency().graph();
        assert!(
            !dependency.contains_edge(NodeId::System(reader), NodeId::System(injector)),
            "читатель R теперь идёт после инъектора — обнови доки и пин на стойке"
        );
        assert!(
            !dependency.contains_edge(NodeId::System(injector), NodeId::System(reader)),
            "инъектор теперь идёт после читателя — обнови доки и пин на стойке"
        );
    }
}
