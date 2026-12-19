//! Настраиваемые ресурсы: их запоминание между запусками и общее условие
//! «пользователь покрутил ручку».
//!
//! Ресурс считается настраиваемым, если его правит UI-панель, хоткей или
//! запись по BRP: город, дебаг-тумблеры, алгоритм поиска пути, размер
//! навтайла, стили карты, режим стартовой позиции камеры. Про такой ресурс
//! спрашивают три вещи — «сохранить его выбор», «его только что покрутили,
//! пора пересобирать» и «какие значения его ручка вправе принимать», — и все
//! три живут здесь ([`Scale`] — про последнюю).
//!
//! Поверх первопартийного `bevy::settings` (см. upstream-пример
//! `window/persisting_window_settings.rs`): сами ресурсы помечены
//! `#[derive(SettingsGroup)]` в своих модулях, а `SettingsPlugin` при сборке
//! `App` читает `settings.toml` из системной папки настроек и накладывает
//! значения на уже созданные ресурсы — то есть до любого расписания, так что
//! и UI-панели, и первый спавн мира стартуют с сохранённым выбором.
//!
//! Поэтому плагин регистрируется **последним**: `SettingsPlugin` сканирует
//! реестр типов на своей сборке, и `register_type` остальных плагинов должны
//! к этому моменту уже отработать.
//!
//! Главный чекаут читает и пишет системную папку настроек, ворктриа — свой
//! локальный файл (см. [`settings_app_name`]): параллельные инстансы игры не
//! должны перезаписывать настройки друг друга.
//!
//! Запись — на любое изменение отслеживаемого ресурса, откуда бы оно ни
//! пришло: клик по кнопке, хоткей, правка через BRP. Пишем синхронно, а не
//! `SaveSettingsDeferred`: кликов мало, а отложенная запись теряется, если
//! выйти из игры в ту же секунду.
//!
//! Сам файл пишет одна команда — [`SavePrefs`]: перед отдачей библиотеке она
//! подрезает то, что TOML не умеет хранить (целое без знака шире `i64`), а
//! `SaveSettingsSync` вне её не зовётся.
//!
//! Обратный ход — [`ResetSettings`], кнопка `reset` во вкладке Debug:
//! все группы настроек разом возвращаются к своим `Default`.

use bevy::ecs::change_detection::DetectChangesMut;
use bevy::ecs::reflect::ReflectComponent;
use bevy::ecs::system::Command;
use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use bevy::reflect::{
    GetTypeRegistration, PartialReflect, ReflectMut, TypeRegistration, std_traits::ReflectDefault,
};
use bevy::settings::{ReflectSettingsGroup, SaveSettingsSync, SettingsPlugin};
use std::any::TypeId;
use std::path::{Path, PathBuf};

/// Обратное доменное имя из URL репозитория — как просит документация
/// `SettingsPlugin`. Определяет папку: на macOS
/// `~/Library/Preferences/com.github.morr.qwe/settings.toml`.
const APP_NAME: &str = "com.github.morr.qwe";

/// Локальная папка настроек ворктриа, внутри чекаута. Целиком в gitignore.
const WORKTREE_SETTINGS_DIR: &str = ".settings";

pub struct PrefsPlugin;

impl Plugin for PrefsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SettingsPlugin::new(&settings_app_name(
            std::env::current_dir().ok().as_deref(),
        )));
    }
}

/// Имя «приложения» для `SettingsPlugin` с учётом ворктриа.
///
/// Ворктриа — параллельный инстанс игры, и один `settings.toml` на всех
/// означал бы, что выходя, инстансы перезаписывают выбор друг друга. Поэтому
/// у ворктриа файл персональный: [`WORKTREE_SETTINGS_DIR`] в корне чекаута,
/// при первом запуске один раз скопированный из стандартного
/// ([`seed_worktree_settings`]). Главный чекаут живёт по-старому — в
/// системной папке настроек.
///
/// Локальный путь подставляется в `SettingsPlugin::new` как «app name»:
/// `SettingsStore` строит каталог как `preferences_dir().join(app_name)`, а
/// `Path::join` с абсолютным путём подменяет базу целиком, — так чтение и
/// запись уходят в чекаут без всякой другой настройки. Ворктриа узнаётся по
/// `.git`-**файлу** (в главном чекауте `.git` — каталог); точка отсчёта —
/// текущий каталог процесса: `cargo run` стартует из корня чекаута.
fn settings_app_name(cwd: Option<&Path>) -> String {
    let Some(local_dir) = worktree_settings_dir(cwd) else {
        return APP_NAME.to_string();
    };
    seed_worktree_settings(&local_dir, &standard_settings_file());
    match local_dir.to_str() {
        Some(path) => path.to_string(),
        None => APP_NAME.to_string(), // неюникодный путь — назад к стандарту
    }
}

/// Локальная папка настроек, если запуск идёт из ворктриа; `None` для
/// главного чекаута и для запуска вне репозитория.
fn worktree_settings_dir(cwd: Option<&Path>) -> Option<PathBuf> {
    let root = find_checkout_root(cwd)?;
    // ворктриа — только `.git`-файл; каталог `.git` — главный чекаут
    root.join(".git")
        .is_file()
        .then(|| root.join(WORKTREE_SETTINGS_DIR))
}

/// Корень чекаута: ближайший каталог с `.git` среди стартового и его предков.
fn find_checkout_root(cwd: Option<&Path>) -> Option<PathBuf> {
    let mut dir = cwd?.to_path_buf();
    loop {
        if dir.join(".git").exists() {
            return Some(dir);
        }
        dir = dir.parent()?.to_path_buf();
    }
}

/// Стандартный файл настроек — тот, который читает главный чекаут.
fn standard_settings_file() -> PathBuf {
    let prefs = bevy::platform::dirs::preferences_dir().unwrap_or_else(|| {
        // без системной папки (нет HOME?) брать нечего — некорректный путь
        // просто не существует, и сидирование тихо пропустится
        PathBuf::from("/")
    });
    prefs.join(APP_NAME).join("settings.toml")
}

/// Первый запуск ворктриа: локальных настроек ещё нет — один раз взять
/// стандартные. Свои уже есть (или стандартных нет) — ничего не делать.
fn seed_worktree_settings(local_dir: &Path, standard_file: &Path) {
    let local_file = local_dir.join("settings.toml");
    if local_file.exists() || !standard_file.exists() {
        return;
    }
    match std::fs::create_dir_all(local_dir)
        .and_then(|()| std::fs::copy(standard_file, &local_file))
    {
        Ok(_) => info!("worktree settings seeded from {}", standard_file.display()),
        Err(e) => warn!(
            "could not seed worktree settings from {}: {e}",
            standard_file.display()
        ),
    }
}

/// Регистрация настраиваемого ресурса: полный вызов — [`PrefsExt::register_pref`],
/// его половинки — [`PrefsExt::track_pref`] и его же запомненный список
/// [`TrackedPrefs`].
///
/// Оба метода вызываются **у владельца ресурса** — список сохраняемого
/// собирается из тех же плагинов, что заводят сами ресурсы, а не повторяется
/// отдельным перечнем в этом модуле. Ручное зеркало здесь и стояло, и ровно
/// свой класс ошибок и давало: `RoadStyle` в нём не хватало с самого начала,
/// так что его правки сохранялись, только если в тот же кадр менялся
/// какой-нибудь другой отслеживаемый ресурс.
pub trait PrefsExt {
    /// Заводит настраиваемый ресурс и берёт на себя весь его вызов
    /// регистрации: `init_resource` + `register_type` + `track_pref` разом.
    ///
    /// Один вызов вместо трёх — не укорочение, а защита: у квартета по вызову
    /// на каждое из трёх действий, и забытый — не ошибка сборки, а тихий отказ.
    /// Забытый `register_type` — [`ResetSettings`] молча пропускает группу
    /// (ход по реестру типов не находит её) и `bevy_settings` не накладывает
    /// на неё файл; забытый `track_pref` — правки молча не пишутся в
    /// `settings.toml`. Парность вызовов дополнительно держит guard-тест
    /// (`tests/prefs.rs`).
    ///
    /// Вызов остаётся **в файле владельца** — семантика «регистрирует
    /// владелец» не меняется, меняется только форма.
    fn register_pref<T: FromWorld + Resource + GetTypeRegistration>(&mut self) -> &mut Self;

    /// Правки ресурса уезжают в `settings.toml` — запись на каждое его
    /// изменение.
    ///
    /// Сам по себе нужен редко: норма — [`PrefsExt::register_pref`], и отдельных
    /// вызовов у метода сейчас нет. Ресурс, которому полный вызов не подходит,
    /// чаще не отслеживается вовсе: `SavedCameraView` меняется каждый кадр
    /// протяжки камеры, и запись по изменению означала бы перезапись файла на
    /// кадр (у него свой дебаунс, `camera::track_camera_view`); солнце
    /// (`map::SunStyle`) и форма дорог (`map::RoadShape`) пишутся на каждом
    /// пройденном делении ползунка, поэтому в файл уезжают через оседание —
    /// отслеживается их копия на карте (`map::SunOnMap`, `map::RoadShapeOnMap`),
    /// которая меняется один раз, когда ползунок отпустили. Пишется при этом
    /// весь файл, так что группа `sun` уезжает в него со своим текущим
    /// значением.
    ///
    /// Сохранение решает `SaveSettingsSync::IfChanged` — сюда попадает *весь*
    /// файл, если хоть одна его группа поменялась, поэтому лишний вызов ничего
    /// не пишет и команды нескольких ресурсов в одном кадре не складываются в
    /// несколько записей.
    fn track_pref<T: Resource>(&mut self) -> &mut Self;
}

impl PrefsExt for App {
    fn register_pref<T: FromWorld + Resource + GetTypeRegistration>(&mut self) -> &mut Self {
        self.init_resource::<T>()
            .register_type::<T>()
            .track_pref::<T>()
    }

    fn track_pref<T: Resource>(&mut self) -> &mut Self {
        self.init_resource::<TrackedPrefs>();
        self.world_mut()
            .resource_mut::<TrackedPrefs>()
            .insert::<T>();
        self.add_systems(Update, save_prefs.run_if(resource_changed::<T>))
    }
}

/// Типы, у которых `track_pref` уже вызван.
///
/// Рантайму не нужен — записи хватает системы на каждом ресурсе, — заведён для
/// guard-теста (`tests/prefs.rs`): тот обходит реестр типов так же, как ходит
/// [`ResetSettings`], и сверяет с этим списком обе стороны — «группа
/// зарегистрирована, но не отслежена» и «отслежено, но группа не
/// зарегистрирована» — ловя тот же класс тихих отказов, от которого ушёл
/// [`PrefsExt::register_pref`].
#[derive(Resource, Default)]
pub struct TrackedPrefs {
    type_ids: HashSet<TypeId>,
}

impl TrackedPrefs {
    fn insert<T: Resource>(&mut self) {
        self.type_ids.insert(TypeId::of::<T>());
    }

    /// Отслеживается ли тип — для guard-теста.
    pub fn contains(&self, type_id: &TypeId) -> bool {
        self.type_ids.contains(type_id)
    }

    /// Все отслеженные типы — для guard-теста.
    pub fn iter(&self) -> impl Iterator<Item = TypeId> + '_ {
        self.type_ids.iter().copied()
    }
}

fn save_prefs(mut commands: Commands) {
    commands.queue(SavePrefs);
}

/// Потолок целого в `settings.toml`: TOML хранит целые со знаком, `i64`.
/// Тот же потолок на входе поля seed — `rng::MAX_SEED`.
const TOML_INT_MAX: u64 = i64::MAX as u64;

/// Запись настроек в файл — единственная дверь к `SaveSettingsSync`.
///
/// `bevy_settings` сериализует каждую группу через `toml::Value::try_from(..)
/// .unwrap()`, и значение, которое TOML не умеет хранить, роняет приложение
/// прямо при записи. Причём не только при записи своей группы: файл пишется
/// целиком, едва изменилась любая его группа, так что одна такая правка
/// делала смертельным и сохранение вида камеры.
///
/// Непредставимое, что реально доходит до записи, одно — целое без знака
/// (`u64`, `usize`) выше `i64`. С панели оно не приходит: слайдер ограничен
/// шкалой, поле seed — потолком `rng::MAX_SEED`; приходит записью по BRP.
/// Поэтому команда сначала подрезает такие целые до потолка во всех группах
/// ([`clamp_file_values`]) и только потом отдаёт файл библиотеке.
///
/// Это не подрезание по шкале ручки ([`Scale`], как в `DemonStyle::cap()` или
/// `HordeStyle::wave_size()`): то защищает математику потребителя от
/// мусора в диапазоне, который файл несёт спокойно, а здесь защищён сам файл.
///
/// Каждое место, которое пишет файл, зовёт эту команду — система
/// [`save_prefs`], [`ResetSettings`], оба сохранения вида камеры в
/// `camera.rs`. Так обход групп стоит только на записи, которая и так
/// случилась, и ему не нужно ребро порядка к каждой записывающей системе.
pub struct SavePrefs;

impl Command for SavePrefs {
    type Out = ();

    fn apply(self, world: &mut World) {
        clamp_file_values(world);
        SaveSettingsSync::IfChanged.apply(world);
    }
}

/// Подрезает в группах настроек мира целые, которые файл не унесёт.
fn clamp_file_values(world: &mut World) {
    let mut clamped: Vec<&'static str> = Vec::new();
    visit_settings_groups(world, |registration, entity, world| {
        let Some(reflect_component) = registration.data::<ReflectComponent>() else {
            return;
        };
        let Some(mut current) = reflect_component.reflect_mut(world.entity_mut(entity)) else {
            return;
        };
        // обход мимо отметки изменения: первый же `&mut` через `Mut` метит
        // группу изменённой, а по метке переписывается файл и пересобираются
        // кроны, дороги и здания. Отмечаем только то, что вправду подрезали
        if clamp_file_overflow(current.bypass_change_detection().as_partial_reflect_mut()) {
            current.set_changed();
            clamped.push(registration.type_info().type_path_table().short_path());
        }
    });
    if !clamped.is_empty() {
        warn!(
            "settings: integers above the TOML range clamped in {}",
            clamped.join(", ")
        );
    }
}

/// Подрезает в значении — рекурсивно, до листьев — целые без знака выше
/// [`TOML_INT_MAX`]. `true`, если подрезано хоть одно.
fn clamp_file_overflow(value: &mut dyn PartialReflect) -> bool {
    match value.reflect_mut() {
        ReflectMut::Struct(s) => visit_fields(s.field_len(), s, |s, i| s.field_at_mut(i)),
        ReflectMut::TupleStruct(s) => visit_fields(s.field_len(), s, |s, i| s.field_mut(i)),
        ReflectMut::Tuple(t) => visit_fields(t.field_len(), t, |t, i| t.field_mut(i)),
        // `Option` — тоже перечисление: `Some` несёт значение в поле варианта
        ReflectMut::Enum(e) => visit_fields(e.field_len(), e, |e, i| e.field_at_mut(i)),
        ReflectMut::List(l) => visit_fields(l.len(), l, |l, i| l.get_mut(i)),
        ReflectMut::Array(a) => visit_fields(a.len(), a, |a, i| a.get_mut(i)),
        ReflectMut::Opaque(leaf) => clamp_leaf(leaf),
        // словарей и множеств в группах настроек нет
        ReflectMut::Map(_) | ReflectMut::Set(_) => false,
    }
}

/// Обходит `len` дочерних значений контейнера; `true`, если подрезано хоть в
/// одном.
fn visit_fields<P: ?Sized>(
    len: usize,
    parent: &mut P,
    mut at: impl FnMut(&mut P, usize) -> Option<&mut dyn PartialReflect>,
) -> bool {
    let mut clamped = false;
    for i in 0..len {
        if let Some(field) = at(parent, i) {
            clamped |= clamp_file_overflow(field);
        }
    }
    clamped
}

fn clamp_leaf(leaf: &mut dyn PartialReflect) -> bool {
    if let Some(value) = leaf.try_downcast_mut::<u64>()
        && *value > TOML_INT_MAX
    {
        *value = TOML_INT_MAX;
        return true;
    }
    if let Some(value) = leaf.try_downcast_mut::<usize>()
        && *value > TOML_INT_MAX as usize
    {
        *value = TOML_INT_MAX as usize;
        return true;
    }
    false
}

/// Сброс всех настроек на умолчания — кнопка `reset` во вкладке Debug
/// (`ui/debug/mod.rs`). До неё вернуться к базовым значениям можно было только
/// удалив `settings.toml` руками.
///
/// **Списка ресурсов здесь нет и быть не должно.** Настройка узнаётся по той же
/// метке, по которой её знает сам `bevy_settings`, — `ReflectSettingsGroup` в
/// реестре типов, — а её умолчание берётся из `ReflectDefault`, который каждая
/// группа регистрирует своим `#[reflect(Resource, SettingsGroup, Default)]`.
/// Ручное зеркало списка тут повторило бы ошибку, от которой ушёл
/// [`PrefsExt::register_pref`]: новая настройка молча не сбрасывалась бы.
/// Ход по реестру — тот же, которым `bevy_settings` накладывает файл на мир
/// (`apply_settings_to_world`): тип → `ComponentId` → сущность ресурса.
///
/// Сбрасывается **всё**, включая мировые настройки: город, seed, детерминизм и
/// размер навтайла. Если они уведены от умолчания, мир после клика
/// перезагружается (`city::reload_world`) — это и значит «как при первом
/// запуске», а не «как сейчас, но с базовыми стилями».
///
/// Исключений нет ни одного, и `SavedCameraView` тоже сбрасывается. В режиме
/// `save` его в ту же секунду перезапишет `camera::track_camera_view` из
/// текущего положения камеры — и это верно: настройка здесь режим, а вид — то,
/// куда ты сейчас смотришь.
pub struct ResetSettings;

impl Command for ResetSettings {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut reset = 0usize;
        visit_settings_groups(world, |registration, entity, world| {
            let (Some(reflect_component), Some(reflect_default)) = (
                registration.data::<ReflectComponent>(),
                registration.data::<ReflectDefault>(),
            ) else {
                return;
            };

            let default = reflect_default.default();
            // сверка перед записью — не экономия, а корректность: `Mut` метит
            // ресурс изменённым по одному лишь взятию, и запись умолчания
            // поверх умолчания заказала бы пересборку крон, дорог, зданий и
            // полигонального меша на ровном месте
            let already_default = reflect_component
                .reflect(world.entity(entity))
                .and_then(|current| current.reflect_partial_eq(default.as_partial_reflect()))
                .unwrap_or(false);
            if already_default {
                return;
            }

            let Some(mut current) = reflect_component.reflect_mut(world.entity_mut(entity)) else {
                return;
            };
            // `apply` меняет и вариант перечисления — им же `bevy_settings`
            // кладёт варианты из TOML, так что City и прочие enum'ы проходят
            current.apply(default.as_partial_reflect());
            reset += 1;
        });

        info!("settings reset: {reset} group(s) back to defaults");

        if reset > 0 {
            // не полагаемся на то, что среди сброшенного оказался хоть один
            // `track_pref`-ресурс: `SavedCameraView` — группа настроек, но
            // отслеживается вручную. Запись сама сверяет тики файла, так
            // что лишний вызов ничего не пишет
            SavePrefs.apply(world);
        }
    }
}

/// Группы настроек, которые есть в этом мире, — обходом реестра типов.
///
/// Ход — тот же, которым `bevy_settings` накладывает файл на мир
/// (`apply_settings_to_world`): тип → `ComponentId` → сущность ресурса. Каждый
/// потребитель ([`ResetSettings`], запись файла) получает тип и сущность
/// группы и сам решает, что с ними делать.
fn visit_settings_groups(
    world: &mut World,
    mut visit: impl FnMut(&TypeRegistration, Entity, &mut World),
) {
    // клон Arc'а: гард реестра держится, пока мир правится, — так же, как в
    // `bevy_settings::apply_settings_to_world`
    let registry = world.resource::<AppTypeRegistry>().clone();
    let types = registry.read();

    for registration in types.iter() {
        if registration.data::<ReflectSettingsGroup>().is_none() {
            continue;
        }
        let Some(component_id) = world.components().get_id(registration.type_id()) else {
            continue;
        };
        let Some(entity) = world.resource_entities().get(component_id) else {
            continue;
        };
        visit(registration, entity, world);
    }
}

/// Шкала ручки: какие значения поле настройки вправе принимать и что из него
/// читать, когда там лежит что-то другое.
///
/// У поля группы настроек три пишущие руки. Ползунок панели ограничен шкалой
/// по построению, а файл настроек и запись по BRP кладут значение в поле
/// напрямую, через отражение, — и приносят что угодно: старый `settings.toml`,
/// `res set`. Крючка на эти две руки нет, между записью и любой уборкой
/// остаётся кадр, в котором мусор читает тик. Поэтому шкала стоит на самом
/// поле: владелец закрывает его и открывает аксессор и сеттер, оба проводят
/// значение через [`Scale::fit`] — читателю (тику, спавнеру, панели) не
/// приходится решать, защищаться ли ему.
///
/// Подстановка — про нечисловое: `clamp` на NaN даёт NaN, а нечисловое в
/// дробное поле приходит из файла (TOML умеет `nan` и `inf`). Обычно это
/// дефолт поля.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    min: f32,
    max: f32,
    fallback: f32,
}

impl Scale {
    /// Шкала дробного поля: диапазон ползунка и подстановка на нечисловое.
    pub const fn new(min: f32, max: f32, fallback: f32) -> Self {
        Self { min, max, fallback }
    }

    /// Шкала целочисленного поля: диапазон ползунка. Подстановки нет — целое
    /// всегда число.
    pub const fn count(min: f32, max: f32) -> Self {
        Self {
            min,
            max,
            fallback: min,
        }
    }

    /// Значение, подогнанное под шкалу: вышедшее за края подрезано,
    /// нечисловое заменено подстановкой.
    pub fn fit(self, value: f32) -> f32 {
        if value.is_finite() {
            value.clamp(self.min, self.max)
        } else {
            self.fallback
        }
    }

    /// То же для целого поля.
    pub fn fit_count(self, value: usize) -> usize {
        value.clamp(self.min as usize, self.max as usize)
    }
}

/// «Ручку покрутили»: ресурс изменён, и это не тот кадр, в котором он
/// появился.
///
/// Настройки накладываются на ресурсы при сборке `App`, поэтому в первом кадре
/// мира каждый настраиваемый ресурс числится и добавленным, и изменённым.
/// Пересборка по такому «изменению» в лучшем случае лишняя (мир только что
/// собран из этих же значений), в худшем — падает: деспавнить и пересобирать
/// ещё нечего.
pub fn retuned<T: Resource>(res: Option<Res<T>>) -> bool {
    res.is_some_and(|res| res.is_changed() && !res.is_added())
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::Command;
    use bevy::reflect::{TypeInfo, Typed};

    use super::*;
    use crate::city::City;
    use crate::demon::{
        DEMON_CAP_MAX, DEMON_LUNGE_BOOST, DEMON_LUNGE_BOOST_MAX, DEMON_LUNGE_BOOST_MIN,
        DEMON_SPAWN_INTERVAL, DEMON_SPAWN_INTERVAL_MAX, DEMON_SPAWN_INTERVAL_MIN,
        DEMON_SPEED_FACTOR, DEMON_SPEED_FACTOR_MAX, DEMON_SPEED_FACTOR_MIN, DemonStyle, HordeStyle,
        WAVE_EVERY_DEFAULT, WAVE_EVERY_MAX, WAVE_EVERY_MIN, WAVE_LEN_MAX, WAVE_LEN_MIN,
        WAVE_SIZE_MAX,
    };
    use crate::human::{
        HUMAN_BODY_RADIUS, HUMAN_BODY_RADIUS_MAX, HUMAN_BODY_RADIUS_MIN, HUMAN_SPEED_SPREAD,
        HUMAN_SPEED_SPREAD_MAX, HUMAN_SPEED_SPREAD_MIN, HumanStyle,
    };
    use crate::map::trees::{TreeShape, TreeStyle};
    use crate::rng::WorldSeed;
    use crate::testing::TempDir;

    /// Мир с парой настоящих групп настроек: структура с ручным `Default` и
    /// перечисление — у них разные пути в `PartialReflect::apply`.
    ///
    /// `SettingsPlugin` не нужен: сброс ходит по реестру типов, а запись на
    /// диск без реестра файлов сама превращается в предупреждение.
    fn world_with_settings() -> World {
        let mut world = World::new();
        let registry = AppTypeRegistry::default();
        {
            let mut types = registry.write();
            types.register::<TreeStyle>();
            types.register::<City>();
        }
        world.insert_resource(registry);
        world.init_resource::<TreeStyle>();
        world.init_resource::<City>();
        world
    }

    #[test]
    fn reset_returns_settings_to_defaults() {
        let mut world = world_with_settings();
        world.resource_mut::<TreeStyle>().shape = TreeShape::Conifer;
        *world.resource_mut::<City>() = City::ALL
            .iter()
            .copied()
            .find(|city| *city != City::default())
            .expect("нужен город, отличный от умолчания");

        ResetSettings.apply(&mut world);

        assert_eq!(
            world.resource::<TreeStyle>().shape,
            TreeStyle::default().shape
        );
        assert_eq!(*world.resource::<City>(), City::default());
    }

    /// Уже дефолтная группа не должна помечаться изменённой: по этой метке
    /// пересобираются кроны, дороги, здания и полигональный меш.
    #[test]
    fn reset_leaves_already_default_settings_untouched() {
        let mut world = world_with_settings();
        // увести одну группу, чтобы сброс вообще что-то сделал
        world.resource_mut::<TreeStyle>().shape = TreeShape::Conifer;
        world.clear_trackers();

        ResetSettings.apply(&mut world);

        assert!(world.resource_ref::<TreeStyle>().is_changed());
        assert!(!world.resource_ref::<City>().is_changed());
    }

    #[test]
    fn checkout_root_walks_up_to_git() {
        let temp = TempDir::new("walk");
        let nested = temp.path().join("a").join("b");
        std::fs::create_dir_all(&nested).expect("вложенные каталоги");
        std::fs::create_dir(temp.path().join(".git")).expect("каталог .git");

        assert_eq!(
            find_checkout_root(Some(&nested)),
            Some(temp.path().to_path_buf())
        );
    }

    #[test]
    fn checkout_root_none_outside_repo() {
        let temp = TempDir::new("bare");
        assert_eq!(find_checkout_root(Some(temp.path())), None);
    }

    #[test]
    fn worktree_settings_dir_only_for_git_file() {
        let main = TempDir::new("main");
        std::fs::create_dir(main.path().join(".git")).expect("каталог .git");
        assert_eq!(worktree_settings_dir(Some(main.path())), None);

        let worktree = TempDir::new("worktree");
        std::fs::write(worktree.path().join(".git"), "gitdir: elsewhere\n").expect("файл .git");
        assert_eq!(
            worktree_settings_dir(Some(worktree.path())),
            Some(worktree.path().join(WORKTREE_SETTINGS_DIR))
        );
    }

    #[test]
    fn seed_copies_standard_once_and_needs_it() {
        let temp = TempDir::new("seed");
        let local_dir = temp.path().join(WORKTREE_SETTINGS_DIR);
        let standard = temp.path().join("standard.toml");
        std::fs::write(&standard, "[tree]\ndensity = 0.5\n").expect("стандартный файл");

        seed_worktree_settings(&local_dir, &standard);
        assert_eq!(
            std::fs::read_to_string(local_dir.join("settings.toml")).expect("локальный файл"),
            "[tree]\ndensity = 0.5\n"
        );

        // второй запуск: свои настройки есть, стандартные правками не мешаются
        std::fs::write(&standard, "[tree]\ndensity = 0.9\n").expect("правка стандарта");
        seed_worktree_settings(&local_dir, &standard);
        assert_eq!(
            std::fs::read_to_string(local_dir.join("settings.toml")).expect("локальный файл"),
            "[tree]\ndensity = 0.5\n"
        );

        // стандартного нет — сидировать нечего, локальный каталог не заводится
        let empty = TempDir::new("seed-empty");
        let missing = empty.path().join("missing.toml");
        seed_worktree_settings(&empty.path().join(WORKTREE_SETTINGS_DIR), &missing);
        assert!(!empty.path().join(WORKTREE_SETTINGS_DIR).exists());
    }

    /// Двор настоящей записи: `SettingsPlugin` с каталогом во временной
    /// папке — то же перенаправление абсолютным путём, каким ворктри держит
    /// свой `settings.toml`. Группы — обе формы, в которых бывает такое целое:
    /// `u64` в кортежной структуре и `usize` в обычной. `tag` задаёт каталог:
    /// тесты идут параллельно, и один тег на двоих — общий каталог, который
    /// первый же закончившийся тест удалит.
    fn save_yard(tag: &str) -> (App, TempDir) {
        let temp = TempDir::new(tag);
        let mut app = App::new();
        app.init_resource::<WorldSeed>()
            .register_type::<WorldSeed>()
            .init_resource::<HordeStyle>()
            .register_type::<HordeStyle>()
            .add_plugins(SettingsPlugin::new(
                temp.path().to_str().expect("путь в UTF-8"),
            ));
        // граница тика, которую в игре даёт кадр: плагин помнит тик своей
        // сборки как последнюю запись, и правка тем же тиком записи не ведёт
        app.world_mut().increment_change_tick();
        (app, temp)
    }

    fn plant_garbage(app: &mut App) {
        *app.world_mut().resource_mut::<WorldSeed>() = WorldSeed(u64::MAX);
        // как их кладёт BRP: в поле, минуя сеттер
        let mut horde = app.world_mut().resource_mut::<HordeStyle>();
        crate::testing::plant_raw(&mut *horde, "wave_size", usize::MAX);
        crate::testing::plant_raw(&mut *horde, "wave_len", 1usize << 63);
    }

    /// Не-число во float-поле (`nan` в `settings.toml` — TOML умеет литерал)
    /// запись выносит обратно литералом и не падает: правка любой другой
    /// настройки при ручке-`nan` в файле не роняет игру. Файл пишется целиком,
    /// так что группа уходит в него такой, как стоит, — `nan` в том числе.
    #[test]
    fn a_save_carries_a_float_that_is_not_a_number() {
        let temp = TempDir::new("save-nan");
        let mut app = App::new();
        app.init_resource::<crate::map::RoadShapeKnobs>()
            .register_type::<crate::map::RoadShapeKnobs>()
            .add_plugins(SettingsPlugin::new(
                temp.path().to_str().expect("путь в UTF-8"),
            ));
        // граница тика — как в `save_yard`: правка тем же тиком записи не ведёт
        app.world_mut().increment_change_tick();
        app.world_mut()
            .resource_mut::<crate::map::RoadShapeKnobs>()
            .taper = f32::NAN;

        SavePrefs.apply(app.world_mut());

        let file = std::fs::read_to_string(temp.path().join("settings.toml"))
            .expect("файл настроек записан");
        assert!(
            file.contains("taper = nan"),
            "не-числа нет в файле:\n{file}"
        );
    }

    /// Настоящая запись в файл. Без подрезки библиотека паникует на первом
    /// же таком значении (`toml::Value::try_from(..).unwrap()`).
    #[test]
    fn a_save_clamps_what_the_file_cannot_carry() {
        let (mut app, temp) = save_yard("clamp");
        plant_garbage(&mut app);

        SavePrefs.apply(app.world_mut());

        assert_eq!(app.world().resource::<WorldSeed>().0, TOML_INT_MAX);
        let horde = app.world().resource::<HordeStyle>();
        // в полях — то, что файл несёт спокойно: потолок TOML, не шкала ручки
        assert_eq!(
            *crate::testing::raw::<_, usize>(horde, "wave_size"),
            TOML_INT_MAX as usize
        );
        assert_eq!(
            *crate::testing::raw::<_, usize>(horde, "wave_len"),
            TOML_INT_MAX as usize
        );
        // а читатель видит шкалу: два подрезания с разными назначениями
        assert_eq!(horde.wave_size(), WAVE_SIZE_MAX as usize);
        assert_eq!(horde.wave_len(), WAVE_LEN_MAX as usize);
        let file = std::fs::read_to_string(temp.path().join("settings.toml"))
            .expect("файл настроек записан");
        for line in [
            format!("seed = {TOML_INT_MAX}"),
            format!("wave_size = {}", TOML_INT_MAX as usize),
            format!("wave_len = {}", TOML_INT_MAX as usize),
        ] {
            assert!(file.contains(&line), "{line:?} нет в файле:\n{file}");
        }
    }

    /// Обход спускается во все формы: `Option`, список, массив, кортеж —
    /// полей такой формы в группах настроек сегодня нет, и проверить их
    /// больше нечем.
    #[test]
    fn clamp_reaches_every_shape() {
        let mut value = (
            u64::MAX,
            Some(usize::MAX),
            vec![0u64, u64::MAX],
            [usize::MAX; 2],
            i64::MIN,
            7u64,
        );

        assert!(clamp_file_overflow(&mut value));

        assert_eq!(
            value,
            (
                TOML_INT_MAX,
                Some(TOML_INT_MAX as usize),
                vec![0, TOML_INT_MAX],
                [TOML_INT_MAX as usize; 2],
                i64::MIN,
                7,
            )
        );
        // второй записи находить нечего
        assert!(!clamp_file_overflow(&mut value));
    }

    /// Таблица механизма: мусорное значение → что читается из шкалы.
    #[test]
    fn a_scale_reads_garbage_inside_its_range() {
        let scale = Scale::new(1.0, 10.0, 4.0);
        for (garbage, expect) in [
            (0.0, 1.0), // ниже низа
            (1.0, 1.0), // край — честное значение
            (5.0, 5.0),
            (10.0, 10.0),
            (11.0, 10.0), // выше верха
            (f32::MAX, 10.0),
            (f32::NAN, 4.0), // нечисловое — подстановка
            (f32::INFINITY, 4.0),
            (f32::NEG_INFINITY, 4.0),
        ] {
            assert_eq!(scale.fit(garbage), expect, "fit({garbage})");
        }

        let count = Scale::count(1.0, 200.0);
        for (garbage, expect) in [(0usize, 1usize), (30, 30), (usize::MAX, 200)] {
            assert_eq!(count.fit_count(garbage), expect, "fit_count({garbage})");
        }
    }

    /// Одна строка таблицы: поле группы, мусор в нём и то, что после этого
    /// читает аксессор.
    struct GarbageRow<T, V> {
        field: &'static str,
        garbage: V,
        expect: V,
        read: fn(&T) -> V,
        write: fn(&mut T, V),
    }

    fn row<T, V>(
        field: &'static str,
        garbage: V,
        expect: V,
        read: fn(&T) -> V,
        write: fn(&mut T, V),
    ) -> GarbageRow<T, V> {
        GarbageRow {
            field,
            garbage,
            expect,
            read,
            write,
        }
    }

    /// Прогоняет таблицу обеими руками, какими поле получает значение: мусор
    /// кладётся отражением — так его кладут BRP и файл настроек, минуя
    /// сеттер, — и сеттером — так его кладут панель и код. Каждая строка
    /// обязана читаться одинаково. Возвращает покрытые поля: пин полноты
    /// сверяет их со списком полей группы.
    fn check_garbage<T, V>(rows: &[GarbageRow<T, V>]) -> Vec<&'static str>
    where
        T: Reflect + Default,
        V: Reflect + Copy + std::fmt::Debug + PartialEq,
    {
        rows.iter()
            .map(|row| {
                let mut by_reflection = T::default();
                crate::testing::plant_raw(&mut by_reflection, row.field, row.garbage);
                assert_eq!(
                    (row.read)(&by_reflection),
                    row.expect,
                    "{}.{:?}: мусор {:?} через отражение читается не так",
                    std::any::type_name::<T>(),
                    row.field,
                    row.garbage
                );

                let mut by_setter = T::default();
                (row.write)(&mut by_setter, row.garbage);
                // сеттер подрезает сам: в поле уже лежит значение внутри
                // шкалы. Одного чтения мало — аксессор подрезал бы и мусор, и
                // сеттер без шкалы прошёл бы проверку
                assert_eq!(
                    *crate::testing::raw::<T, V>(&by_setter, row.field),
                    row.expect,
                    "{}.{:?}: мусор {:?} через сеттер лёг в поле не так",
                    std::any::type_name::<T>(),
                    row.field,
                    row.garbage
                );
                assert_eq!(
                    (row.read)(&by_setter),
                    row.expect,
                    "{}.{:?}: мусор {:?} через сеттер читается не так",
                    std::any::type_name::<T>(),
                    row.field,
                    row.garbage
                );
                row.field
            })
            .collect()
    }

    /// Имена полей группы — по отражению, тем же описанием типа, каким ходит
    /// `bevy_settings`.
    fn fields_of<T: Reflect + Typed>() -> Vec<&'static str> {
        match T::type_info() {
            TypeInfo::Struct(info) => info.field_names().to_vec(),
            other => panic!(
                "группа настроек — структура, а не {}",
                other.type_path_table().short_path()
            ),
        }
    }

    /// Пин полноты: таблица мусора покрывает каждое поле группы.
    fn assert_covers<T: Reflect + Typed>(mut covered: Vec<&'static str>) {
        let mut declared = fields_of::<T>();
        covered.sort_unstable();
        covered.dedup();
        declared.sort_unstable();
        assert_eq!(
            covered,
            declared,
            "у {} есть поля без строки в таблице мусора",
            std::any::type_name::<T>()
        );
    }

    /// Одна таблица на три группы стилей: мусор в любом поле — по любой руке —
    /// читается аксессором внутри шкалы. Новое поле без строки таблицы
    /// роняет пин полноты.
    #[test]
    fn garbage_in_a_style_field_reads_inside_its_scale() {
        let mut demon = check_garbage::<DemonStyle, usize>(&[
            row(
                "cap",
                usize::MAX,
                DEMON_CAP_MAX as usize,
                |s| s.cap(),
                |s, v| s.set_cap(v),
            ),
            // ноль легитимен — спавн выключен
            row("cap", 0, 0, |s| s.cap(), |s, v| s.set_cap(v)),
        ]);
        demon.extend(check_garbage::<DemonStyle, f32>(&[
            row(
                "interval",
                -1.0,
                DEMON_SPAWN_INTERVAL_MIN,
                |s| s.interval(),
                |s, v| s.set_interval(v),
            ),
            row(
                "interval",
                100.0,
                DEMON_SPAWN_INTERVAL_MAX,
                |s| s.interval(),
                |s, v| s.set_interval(v),
            ),
            row(
                "interval",
                f32::NAN,
                DEMON_SPAWN_INTERVAL,
                |s| s.interval(),
                |s, v| s.set_interval(v),
            ),
            row(
                "speed",
                0.0,
                DEMON_SPEED_FACTOR_MIN,
                |s| s.speed(),
                |s, v| s.set_speed(v),
            ),
            row(
                "speed",
                1.0e30,
                DEMON_SPEED_FACTOR_MAX,
                |s| s.speed(),
                |s, v| s.set_speed(v),
            ),
            row(
                "speed",
                f32::NAN,
                DEMON_SPEED_FACTOR,
                |s| s.speed(),
                |s, v| s.set_speed(v),
            ),
            row(
                "lunge",
                -1.0,
                DEMON_LUNGE_BOOST_MIN,
                |s| s.lunge(),
                |s, v| s.set_lunge(v),
            ),
            row(
                "lunge",
                5.0,
                DEMON_LUNGE_BOOST_MAX,
                |s| s.lunge(),
                |s, v| s.set_lunge(v),
            ),
            row(
                "lunge",
                f32::INFINITY,
                DEMON_LUNGE_BOOST,
                |s| s.lunge(),
                |s, v| s.set_lunge(v),
            ),
        ]));
        assert_covers::<DemonStyle>(demon);

        let mut horde = check_garbage::<HordeStyle, usize>(&[
            row(
                "wave_size",
                usize::MAX,
                WAVE_SIZE_MAX as usize,
                |s| s.wave_size(),
                |s, v| s.set_wave_size(v),
            ),
            // ноль легитимен — волны выключены
            row(
                "wave_size",
                0,
                0,
                |s| s.wave_size(),
                |s, v| s.set_wave_size(v),
            ),
            // ноль порции — иначе очередь выпуска не кончилась бы
            row(
                "wave_len",
                0,
                WAVE_LEN_MIN as usize,
                |s| s.wave_len(),
                |s, v| s.set_wave_len(v),
            ),
            row(
                "wave_len",
                usize::MAX,
                WAVE_LEN_MAX as usize,
                |s| s.wave_len(),
                |s, v| s.set_wave_len(v),
            ),
        ]);
        horde.extend(check_garbage::<HordeStyle, f32>(&[
            // ноль секунд затишья — волна на каждом тике
            row(
                "wave_every",
                0.0,
                WAVE_EVERY_MIN,
                |s| s.wave_every(),
                |s, v| s.set_wave_every(v),
            ),
            row(
                "wave_every",
                10_000.0,
                WAVE_EVERY_MAX,
                |s| s.wave_every(),
                |s, v| s.set_wave_every(v),
            ),
            row(
                "wave_every",
                f32::NAN,
                WAVE_EVERY_DEFAULT,
                |s| s.wave_every(),
                |s, v| s.set_wave_every(v),
            ),
        ]));
        assert_covers::<HordeStyle>(horde);

        let human = check_garbage::<HumanStyle, f32>(&[
            row(
                "spread",
                -0.5,
                HUMAN_SPEED_SPREAD_MIN,
                |s| s.spread(),
                |s, v| s.set_spread(v),
            ),
            row(
                "spread",
                7.0,
                HUMAN_SPEED_SPREAD_MAX,
                |s| s.spread(),
                |s, v| s.set_spread(v),
            ),
            row(
                "spread",
                f32::NAN,
                HUMAN_SPEED_SPREAD,
                |s| s.spread(),
                |s, v| s.set_spread(v),
            ),
            // нулевой радиус схлопнул бы все дистанции покоя
            row(
                "body_radius",
                0.0,
                HUMAN_BODY_RADIUS_MIN,
                |s| s.body_radius(),
                |s, v| s.set_body_radius(v),
            ),
            row(
                "body_radius",
                99.0,
                HUMAN_BODY_RADIUS_MAX,
                |s| s.body_radius(),
                |s, v| s.set_body_radius(v),
            ),
            row(
                "body_radius",
                f32::NAN,
                HUMAN_BODY_RADIUS,
                |s| s.body_radius(),
                |s, v| s.set_body_radius(v),
            ),
        ]);
        assert_covers::<HumanStyle>(human);
    }

    /// Вторая рука — файл: `SettingsPlugin` накладывает `settings.toml` на
    /// группу через отражение, и мусор из файла оказывается в закрытом поле.
    /// Читается оно внутри шкалы. В каждой таблице лежит и честное
    /// недефолтное значение — контроль, что файл вообще лёг: иначе `nan`
    /// читался бы дефолтом и без файла.
    #[test]
    fn a_garbage_settings_file_reads_inside_its_scale() {
        let temp = TempDir::new("scale-file");
        std::fs::write(
            temp.path().join("settings.toml"),
            [
                "[demon]",
                "speed = nan",
                "interval = -5.0",
                "cap = 9000000000000000",
                "lunge = 0.5",
                "[horde]",
                "wave_every = inf",
                "wave_len = 0",
                "wave_size = 7",
                "[human]",
                "body_radius = -1.0",
                "spread = 0.25",
            ]
            .join("\n"),
        )
        .expect("файл настроек с мусором");
        let mut app = App::new();
        app.register_pref::<DemonStyle>()
            .register_pref::<HordeStyle>()
            .register_pref::<HumanStyle>()
            .add_plugins(SettingsPlugin::new(
                temp.path().to_str().expect("путь в UTF-8"),
            ));

        let world = app.world();
        let demon = world.resource::<DemonStyle>();
        assert_eq!(demon.speed(), DEMON_SPEED_FACTOR);
        assert_eq!(demon.interval(), DEMON_SPAWN_INTERVAL_MIN);
        assert_eq!(demon.cap(), DEMON_CAP_MAX as usize);
        assert_eq!(demon.lunge(), 0.5);

        let horde = world.resource::<HordeStyle>();
        // бесконечность — тоже нечисловое: читается подстановка, дефолт
        assert_eq!(horde.wave_every(), WAVE_EVERY_DEFAULT);
        assert_eq!(horde.wave_len(), WAVE_LEN_MIN as usize);
        assert_eq!(horde.wave_size(), 7);

        let human = world.resource::<HumanStyle>();
        assert_eq!(human.body_radius(), HUMAN_BODY_RADIUS_MIN);
        assert_eq!(human.spread(), 0.25);
    }

    /// Восстановление из файла — не поворот ручки. Файл ложится на группы
    /// при сборке `App`, через `Mut`, без сверки с прежним значением: в кадре
    /// 1 каждая группа числится и добавленной, и изменённой, дальше — нет.
    /// `retuned` — гейт пересборок и рестарта по настройке — молчит в каждом
    /// кадре, иначе первый кадр просил бы рестарт сам себе. Пин статус-кво.
    #[test]
    fn a_restored_setting_is_never_retuned() {
        #[derive(Resource, Default)]
        struct Seen(Vec<bool>);

        let temp = TempDir::new("retuned");
        std::fs::write(temp.path().join("settings.toml"), "[demon]\nlunge = 0.5\n")
            .expect("файл настроек");
        let mut app = App::new();
        // ресурс и его тип — раньше плагина: восстановление идёт на его сборке
        app.add_plugins(MinimalPlugins)
            .register_pref::<DemonStyle>()
            .init_resource::<Seen>()
            .add_plugins(SettingsPlugin::new(
                temp.path().to_str().expect("путь в UTF-8"),
            ))
            .add_systems(
                Update,
                |lunge: Option<Res<DemonStyle>>, mut seen: ResMut<Seen>| {
                    seen.0.push(retuned(lunge));
                },
            );

        for _ in 0..3 {
            app.update();
        }

        let world = app.world();
        assert_eq!(
            world.resource::<DemonStyle>().lunge(),
            0.5,
            "файл вообще лёг"
        );
        assert_eq!(
            world.resource::<Seen>().0,
            vec![false; 3],
            "восстановленная группа ни в одном кадре не читается как повёрнутая"
        );
    }
}
