//! Запекание трупов: осевший труп уходит из спрайтов в меш чанка
//! ([`CorpseField`]), три сущности тройки деспавнятся, рост числа сущностей
//! останавливается.
//!
//! Свежий труп живёт как всегда: тело и два кровяных ребёнка спрайтами. Когда
//! лужа доросла, [`crate::human::spread_blood`] — тем же вызовом, каким
//! снимает `BloodSpread` — ставит тело в [`crate::human::BakeQueue`]: триггер
//! уже существует, сканирующих проходов нет. Пекарь ([`bake_queued_corpses`],
//! `Update`, только с рендером) пачкой за кадр переписывает тройку квадами в
//! хранилище своего чанка клеточного поля ([`CORPSE_CHUNK`], фиксированная
//! сетка, не семантические районы), помечает чанк грязным и ставит тело в
//! очередь [`DespawnQueue`] — сам деспавн идёт в `FixedUpdate`, в хвосте
//! `HumanBehavior` рядом с `rise_souls` (правило CLAUDE.md «массовый деспавн
//! не из середины `Update`»).
//!
//! Механизм чанков — общее клеточное поле ([`super::field`]): квад
//! ([`PointQuad`]), точечный материал (`shaders/point.wesl`), сборка меша,
//! сущность чанка, бюджет перестройки и швы жизни. Своего у трупного слоя —
//! адаптер [`CorpseLayer`] (клетка 500 м, бюджет в клетках, границы нет
//! вовсе — `NoFrustumCulling`, на старте мира поле стирается), пекарь и
//! деспавн-слот.
//!
//! Порядок внутри меша — порядок квадов (лужа и брызги раньше тела), как
//! сегодняшняя z-иерархия тройки; между трупами сортировки и сейчас нет.
//!
//! Детерминизму здесь нечего ломать: рендерная половина без RNG, вид запечённой
//! тройки считают те же чистые функции, что рисуют свежую
//! (`corpse_pose` / `blood_look` / `corpse_tint`), а деспавн не трогает ничего,
//! что тик читает. Приложение без рендера (реплей, тесты) не запекает вовсе —
//! материал не инициализируется, трупы остаются сущностями, пины двора целы.

use bevy::prelude::*;

use crate::human::{Attire, BakeQueue, CorpseTag, corpse_quads};
use crate::loading::WorldStarted;
use crate::map::z::Z_CORPSE;
use crate::telemetry::Telemetry;

use super::field::{PointCell, PointField, PointLayer, PointMaterialHandle, PointQuad, read_none};

/// Сторона клетки трупной сетки, м. Меньше карты ([`MAP_CHUNK`] — километр)
/// нарочно: мельче клетка — дешевле перестройка меша, а на городском зуме
/// отсекать нечего и тридцать кусков на город — не цена. Не семантические
/// районы и не клетка слоёв: у трупов своя решётка и свой компромисс.
const CORPSE_CHUNK: f32 = 500.0;

/// Сколько трупов печёт [`bake_queued_corpses`] за один кадр. Очередь не горит
/// — труп никуда не спешит; всплеск после большой волны растягивается на
/// несколько кадров. Прецедент порций — `CrownStream::spawn_next` у крон.
const BAKE_BATCH: usize = 256;

/// Сколько грязных чанков перестраивает проход за кадр. Грязных за кадр —
/// единицы (пачка трупов ложится в один-два чанка), а перестройка переписывает
/// вершины чанка целиком — на нескольких тысячах квадов это сотни
/// микросекунд, и бюджет держит такие кадры по пальцам.
const REBUILD_CHUNK_BUDGET: usize = 4;

/// Сколько сущностей деспавнит [`despawn_baked_corpses`] за тик: пачка пекаря
/// разворачивается максимум в `BAKE_BATCH` тел по три сущности, потолок держит
/// тик при полной пачке.
const DESPAWN_BATCH: usize = 768;

/// Метка меша одного чанка трупов. Спавнится пекарем лениво — чанк без трупов
/// не существует; выборка `With<CorpseChunk>` — список кусков запечённого поля,
/// её читают живые пробы (`brp count CorpseChunk`).
#[derive(Component, Default, Reflect)]
#[reflect(Component)]
pub struct CorpseChunk;

/// Квады запечённых трупов клетки — источник правды её меша.
#[derive(Default)]
pub(crate) struct CorpseData {
    pub quads: Vec<PointQuad>,
}

/// Адаптер трупного поля: клетка 500 м ([`CORPSE_CHUNK`]), бюджет в клетках
/// ([`REBUILD_CHUNK_BUDGET`]), границы нет вовсе — честного AABB у чанка
/// городской сетки нет, отсечение выключено (правило «границы не из вершин»
/// закрыло ловушку), на старте мира поле стирается вместе с сущностями чанков
/// ([`on_world_started`]).
#[derive(Resource)]
pub(crate) struct CorpseLayer;

impl PointLayer for CorpseLayer {
    type Data = CorpseData;
    type Chunk = CorpseChunk;
    const CELL: f32 = CORPSE_CHUNK;
    const Z: f32 = Z_CORPSE;
    const HONEST_HALF: Option<f32> = None;
    const BUDGET: usize = REBUILD_CHUNK_BUDGET;
    const RING: bool = false;

    /// Бюджет — в клетках: грязных за кадр — единицы.
    fn cost(_quads: usize) -> usize {
        1
    }

    fn name(key: IVec2) -> String {
        format!("corpse_chunk_{}_{}", key.x, key.y)
    }

    fn cell_quads(
        field: &mut PointField<Self>,
        key: IVec2,
        _read: &dyn Fn(Entity) -> Option<(Vec2, [f32; 4])>,
    ) -> Vec<PointQuad> {
        // квадов хранятся в клетке; живой мир трупному слою не нужен
        let Some(cell) = field.chunks.get_mut(&key) else {
            return Vec::new();
        };
        std::mem::take(&mut cell.data.quads)
    }

    fn stash(cell: &mut PointCell<Self>, quads: Vec<PointQuad>) {
        cell.data.quads = quads;
    }
}

/// Хранилище запечённых трупов — клеточное поле [`CorpseLayer`]. Сбрасывается
/// тем же `WorldStarted`, что и счётчики прогона.
pub(crate) type CorpseField = PointField<CorpseLayer>;

/// Тела, запечённые в этом кадре, — очередь к деспавну. Пекарь пишет (он в
/// `Update`, откуда деспавнить нельзя), [`despawn_baked_corpses`] пьёт в
/// `FixedUpdate`, в хвосте `HumanBehavior` рядом с `rise_souls`.
#[derive(Resource, Default)]
pub struct DespawnQueue(pub Vec<Entity>);

/// Пекарь: очередь к запеканию — в квад чанков и в очередь деспавна.
///
/// Вид тройки не читается со спрайтов, а считается теми же чистыми функциями,
/// которые его нарисовали (`corpse_quads`): поза, кровь и тон живут в битах
/// `Entity` и `Attire`, а не в компонентах — потому запекание не зависит ни от
/// конвейера спрайтов, ни от атласа, а тестам не нужен рендер. Рост к этому
/// моменту закончился (`BakeQueue` ставит снятие `BloodSpread`), лужа — своего
/// полного размера.
pub(crate) fn bake_queued_corpses(
    mut queue: ResMut<BakeQueue>,
    mut field: ResMut<CorpseField>,
    mut despawn: ResMut<DespawnQueue>,
    mut telemetry: ResMut<Telemetry>,
    corpses: Query<(&GlobalTransform, Option<&Attire>), With<CorpseTag>>,
) {
    let batch = queue.0.len().min(BAKE_BATCH);
    for entity in queue.0.drain(0..batch) {
        // хвост из прошлого мира мог дожить до сброса — сущность не труп
        let Ok((at, attire)) = corpses.get(entity) else {
            continue;
        };
        let quads = corpse_quads(entity, at, attire);
        let cell = field.cell(CorpseLayer::key(at.translation().xy()));
        cell.data.quads.extend_from_slice(&quads);
        cell.dirty = true;
        despawn.0.push(entity);
        telemetry.baked += 1;
    }
}

/// Перестройка грязных чанков — механизм клеточного поля
/// ([`PointField::rebuild`]) с бюджетом [`REBUILD_CHUNK_BUDGET`] клеток за
/// кадр. Меш чанка всегда собирается из хранилища целиком; хэндл у чанка один
/// на жизнь, замена содержимого (`insert`, а не `add`) не плодит ассетов.
pub(crate) fn rebuild_dirty_chunks(
    mut commands: Commands,
    mut field: ResMut<CorpseField>,
    mut meshes: ResMut<Assets<Mesh>>,
    handle: Res<PointMaterialHandle>,
) {
    // кольца у трупного слоя нет (`RING = false`) — курсор мёртв
    let mut ring = 0;
    field.rebuild(&mut commands, &mut meshes, &handle, &mut ring, &read_none);
}

/// Деспавн запечённых — единственный массовый деспавн corpses-сущностей, и он
/// в `FixedUpdate`, где ему место (CLAUDE.md, «Where a mass despawn may
/// happen»). Тела из очереди, уже не трупы (хвост прошлого мира), молча
/// пропускаются.
pub(crate) fn despawn_baked_corpses(
    mut commands: Commands,
    mut queue: ResMut<DespawnQueue>,
    corpses: Query<(), With<CorpseTag>>,
) {
    let batch = queue.0.len().min(DESPAWN_BATCH);
    for entity in queue.0.drain(0..batch) {
        if corpses.contains(entity) {
            commands.entity(entity).despawn();
        }
    }
}

/// Новый мир — запечённое поле пусто: сущности чанков деспавнятся вместе с
/// хранилищем. На смене города их уже убрал `DespawnOnExit`, но рестарт
/// проходит мимо `Loading` — без этого деспавна чанки прошлого прогона
/// продолжали бы рисоваться поверх нового мира, а вторая волна запекания
/// спавнила бы вторую сущность на клетку (хранилище-то очищено). Очереди
/// сбрасываются вслед за полем.
pub(crate) fn on_world_started(
    _event: On<WorldStarted>,
    mut commands: Commands,
    mut field: ResMut<CorpseField>,
    mut despawn: ResMut<DespawnQueue>,
    drawn: Query<Entity, With<CorpseChunk>>,
) {
    field.wipe(&mut commands, drawn.iter());
    despawn.0.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Viewport;
    use crate::silhouette::Silhouettes;

    use crate::silhouette::field::PointMaterial;

    fn corpse_at(app: &mut App, at: Vec2, heading: f32) -> Entity {
        let transform =
            Transform::from_xyz(at.x, at.y, Z_CORPSE).with_rotation(Quat::from_rotation_z(heading));
        app.world_mut()
            .spawn((
                CorpseTag,
                Attire(Color::hsl(200.0, 0.4, 0.5)),
                transform,
                GlobalTransform::from(transform),
            ))
            .id()
    }

    /// Пекарь в чистом мире: очередь, хранилище, очередь деспавна, телеметрия.
    fn bake_app() -> App {
        let mut app = App::new();
        app.init_resource::<BakeQueue>()
            .init_resource::<CorpseField>()
            .init_resource::<DespawnQueue>()
            .init_resource::<Telemetry>();
        app
    }

    /// Запечь `entity` и вернуть (число квадов, клетку хранилища).
    fn bake(app: &mut App, entity: Entity) -> (usize, IVec2) {
        app.world_mut().resource_mut::<BakeQueue>().0.push(entity);
        let mut baker = IntoSystem::into_system(bake_queued_corpses);
        baker.initialize(app.world_mut());
        baker.run((), app.world_mut()).unwrap();
        let field = app.world().resource::<CorpseField>();
        let (key, _) = field
            .chunks
            .iter()
            .next()
            .expect("запечённый труп завёл клетку");
        let quads = field
            .chunks
            .values()
            .map(|cell| cell.data.quads.len())
            .sum::<usize>();
        (quads, *key)
    }

    /// Тройка квадов в порядке рисования: брызги, лужа, тело — и счётчик
    /// телеметрии видит каждого запечённого.
    #[test]
    fn a_baked_corpse_lands_as_three_quads_in_draw_order() {
        let mut app = bake_app();
        let entity = corpse_at(&mut app, Vec2::new(100.0, 200.0), 0.7);
        let (quads, key) = bake(&mut app, entity);

        assert_eq!(quads, 3, "тройка: брызги, лужа, тело");
        assert_eq!(key, IVec2::new(0, 0), "клетка сетки 500 м");
        let pose = crate::human::corpse_pose(entity);
        let look = crate::human::blood_look(entity);
        let field = app.world().resource::<CorpseField>();
        let stored = &field.chunks[&key].data.quads;
        // порядок: брызги (шире всех), лужа, тело
        assert_eq!(stored[0].cell as usize, look.spatter.cell());
        assert_eq!(stored[1].cell as usize, look.pool.cell());
        assert_eq!(stored[2].cell as usize, pose.glyph.cell());
        assert!(stored[0].half > stored[1].half, "брызги шире лужи");
        assert_eq!(stored[2].flip, pose.flip, "зеркало тела приехало");
        assert_eq!(stored[2].centre, Vec2::new(100.0, 200.0), "центр тела");
        assert_eq!(stored[2].floor_px, crate::settings::HUMAN_MIN_PX);
        assert_eq!(
            app.world().resource::<Telemetry>().baked,
            1,
            "телметрия видит запечённого"
        );
        assert_eq!(
            app.world().resource::<DespawnQueue>().0,
            vec![entity],
            "тело встало в очередь деспавна"
        );
    }

    /// Кровь лежит под грудью в мире, а не в координатах клетки: поворот тела
    /// и зеркало позы доезжают до центров пятен.
    #[test]
    fn blood_quads_follow_the_chest_into_the_world() {
        let mut app = bake_app();
        // поза со смещённой от центра грудью — та же, что в тестах corpse.rs
        let heading = 1.234;
        let entity = corpse_at(&mut app, Vec2::new(-300.0, 40.0), heading);
        let pose = crate::human::corpse_pose(entity);
        bake(&mut app, entity);

        let field = app.world().resource::<CorpseField>();
        let stored = &field.chunks.values().next().unwrap().data.quads;
        // смещение груди в системе тела до поворота — `stain_transform`
        let anchor = pose.glyph.pool_anchor() * crate::human::CORPSE_SPAN / 2.0;
        let anchor = if pose.flip {
            Vec2::new(-anchor.x, anchor.y)
        } else {
            anchor
        };
        let turned = Quat::from_rotation_z(heading) * anchor.extend(0.0);
        let expected = Vec2::new(-300.0, 40.0) + turned.truncate();
        assert!(
            stored[1].centre.distance(expected) < 1e-4,
            "лужа у груди: {:?} вместо {expected:?}",
            stored[1].centre
        );
        assert!(
            stored[0].centre.distance(expected) < 1e-4,
            "брызги под той же грудью"
        );
    }

    /// Хвост очереди из прошлого мира — не труп: пекарь молча пропускает его и
    /// не портит ни хранилище, ни телеметрию.
    #[test]
    fn a_stale_queue_entry_is_skipped_without_a_trace() {
        let mut app = bake_app();
        let stale = Entity::from_raw_u32(42).unwrap();
        app.world_mut().resource_mut::<BakeQueue>().0.push(stale);
        let mut baker = IntoSystem::into_system(bake_queued_corpses);
        baker.initialize(app.world_mut());
        baker.run((), app.world_mut()).unwrap();

        assert!(app.world().resource::<CorpseField>().chunks.is_empty());
        assert_eq!(app.world().resource::<Telemetry>().baked, 0);
        assert!(
            app.world().resource::<DespawnQueue>().0.is_empty(),
            "не-труп и деспавнить нечего"
        );
    }

    /// Труп, убитый на городском зуме, печётся тем же кадром, что и убит:
    /// лужа встаёт полной разом, `spread_blood` ставит тело в очередь, и
    /// пекарь берёт его ещё до `PostUpdate` — раньше, чем глобальный трансформ
    /// пересчитается из только что записанного `Transform`. Пекарь обязан
    /// увидеть место смерти, а не точку, на которой глобальный трансформ
    /// дальней пешки простоял с demote (со спавна — у пошедших сразу в дальние).
    #[test]
    fn a_corpse_baked_on_its_death_frame_lands_where_it_died() {
        let mut app = bake_app();
        app.add_systems(
            Update,
            (crate::human::spread_blood, bake_queued_corpses).chain(),
        )
        .insert_resource(Time::<()>::default())
        .insert_resource(crate::silhouette::FreshSilhouettes::default())
        .insert_resource(Viewport {
            centre: Vec2::ZERO,
            half_extent: Vec2::splat(400.0),
            // городской зум: анимации нет, тело в очереди первым кадром
            zoom: 0.8,
        });
        let demoted_at = Vec2::new(100.0, 100.0);
        let killed_at = Vec2::new(150.0, 90.0);
        // дальняя пешка, какой её оставил последний `PostUpdate`: локальный и
        // глобальный трансформы заморожены на точке demote
        let pawn = app
            .world_mut()
            .spawn((
                Sprite::default(),
                Transform::from_translation(demoted_at.extend(0.0)),
                GlobalTransform::from_translation(demoted_at.extend(0.0)),
                crate::human::Human,
                Attire(Color::hsl(200.0, 0.4, 0.5)),
                crate::movement::SimPosition::new(killed_at),
                crate::human::FarTag,
            ))
            .id();
        app.world_mut().commands().queue(move |world: &mut World| {
            let mut commands = world.commands();
            crate::human::to_corpse(&mut commands, &Silhouettes::default(), pawn, killed_at);
        });
        app.world_mut().flush();

        // кадр убийства: `Update` с растеканием и пекарем; propagation живёт в
        // `PostUpdate`, во дворе без `TransformPlugin` его нет вовсе
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_secs_f32(0.05));
        app.update();

        let field = app.world().resource::<CorpseField>();
        let quads: Vec<_> = field
            .chunks
            .values()
            .flat_map(|cell| cell.data.quads.iter())
            .collect();
        let body = quads
            .iter()
            .find(|quad| quad.cell as usize == crate::human::corpse_pose(pawn).glyph.cell())
            .expect("тело запечено");
        assert_eq!(body.centre, killed_at, "запечённое тело — на месте смерти");
    }

    /// Деспавн-слот: тело уходит, тройка целиком (дети — с родителем), хвост
    /// из прошлого мира молча пропускается.
    #[test]
    fn the_despawn_slot_takes_the_whole_triple_and_skips_stale_ids() {
        let mut app = bake_app();
        let (body, pool, spatter) = {
            let mut commands = app.world_mut().commands();
            let body = commands.spawn((CorpseTag, Name::new("body"))).id();
            let pool = commands.spawn(Name::new("pool")).id();
            let spatter = commands.spawn(Name::new("spatter")).id();
            commands.entity(body).add_child(pool);
            commands.entity(body).add_child(spatter);
            (body, pool, spatter)
        };
        // спавн-команды блока выше доезжают до мира здесь: без этого тело на
        // момент деспавна ещё не существует и скипается как хвост
        app.world_mut().flush();
        let stale = Entity::from_raw_u32(7).unwrap();
        app.world_mut()
            .resource_mut::<DespawnQueue>()
            .0
            .extend([stale, body]);
        let mut slot = IntoSystem::into_system(despawn_baked_corpses);
        slot.initialize(app.world_mut());
        slot.run((), app.world_mut()).unwrap();
        app.world_mut().flush();

        assert!(app.world().get_entity(pool).is_err(), "лужа ушла с телом");
        assert!(
            app.world().get_entity(spatter).is_err(),
            "брызги ушли с телом"
        );
        assert!(
            app.world().resource::<DespawnQueue>().0.is_empty(),
            "хвост дожат"
        );
    }

    /// `WorldStarted` уносит не только поле и сущности чанков (общее — в
    /// матрице [`super::field::tests`]) — очередь деспавна сбрасывается
    /// вслед за ними.
    #[test]
    fn world_started_clears_the_despawn_queue_with_the_field() {
        let mut app = bake_app();
        app.init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<PointMaterial>>()
            .insert_resource(PointMaterialHandle(Handle::default()))
            .add_observer(on_world_started);
        let entity = corpse_at(&mut app, Vec2::ONE, 0.0);
        bake(&mut app, entity);
        app.world_mut()
            .resource_mut::<DespawnQueue>()
            .0
            .push(entity);

        app.world_mut().trigger(WorldStarted);
        app.world_mut().flush();

        assert!(
            app.world().resource::<DespawnQueue>().0.is_empty(),
            "очередь деспавна сброшена со старым миром"
        );
    }
}
