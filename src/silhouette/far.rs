//! Дальний слой живых людей (Фаза 5 ×10 плана, `docs/population-x10-plan.md`):
//! дальняя пешка ([`FarTag`], спрайт скрыт) рисуется точкой в меше чанка —
//! общим клеточным полем ([`super::field`]) тем же «точечным материалом», что
//! запечённые трупы (`shaders/point.wesl`). Пол размера применяется шейдером
//! по юниформу зума — точка всегда [`HUMAN_MIN_PX`] логических пикселей,
//! поэтому смена зума не перестраивает ничего: у кромки кадра спрайт и точка
//! сходятся без шва (оба не мельче двух пикселей). Демоны остаются спрайтами
//! при всех зумах: их до 3500, ореол с блумом сохраняется.
//!
//! Источник правды точки — сам мир: позиция читается из `SimPosition`, цвет —
//! из `Attire` в момент перестройки чанка, копий в поле нет. Поэтому никаких
//! записей на срезном тике: ходок уходит на 0.35 м за срез — на зумах слоя это
//! доли пикселя, и точка, отставшая от пешки на несколько кадров, глазу не
//! видна. Перестройка — механизм клеточного поля ([`PointField::rebuild`]):
//! бюджет за кадр, сначала грязные чанки (членство менялось — точка обязана
//! появиться или уехать сейчас), остаток — кольцу по остальным чанкам,
//! догоняющему позиции. Членство при жизни мира заводит единственный
//! обсервер — [`on_far_inserted`]; снять его никто не обязан: перестройка сама
//! выкидывает уехавших за клетку и не-дальней (promote, труп, деспун снимают
//! `FarTag` — запрос их не matchит), а опустевший чанк удаляется целиком.
//! Поле описывает живую сцену: на швах жизненного цикла оно перечитывается по
//! миру ([`on_world_started`]) или уезжает вместе со сценой
//! ([`clear_far_field`]).
//!
//! Детерминизму здесь нечего ломать: рендерная половина без RNG, членство
//! заводит только ярус (`assign_lod_tiers`, `SimPipeline::Live`) — под
//! тумблером детерминизма дальних не бывает, поле пусто. Без рендера материал
//! не инициализирован, и перестройка молча стоит — членство при этом копится
//! (таблица на чанк), реплей-двор это не поднимает.

use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use crate::camera::MAX_ZOOM;
use crate::human::{Attire, CorpseTag, FarTag, Human};
use crate::loading::WorldStarted;
use crate::map::z::Z_FAR_CROWD;
use crate::movement::SimPosition;
use crate::settings::{HUMAN_MIN_PX, HUMAN_SIZE};

use super::Glyph;
use super::field::{PointCell, PointField, PointLayer, PointMaterialHandle, PointQuad};

/// Сторона клетки дальнего слоя, м. Вдвое мельче трупной (`CORPSE_CHUNK`
/// в `bake.rs`): дальних на карте до 200 тысяч против тысяч трупов, а
/// перестройка меша — стоимость на чанк, тем дешевле, чем мельче клетка.
/// Не семантические районы и не клетка трупов, хотя материал общий: у своего
/// слоя своя решётка.
const FAR_CHUNK: f32 = 250.0;

/// Сколько точек перестраивает проход за один кадр — бюджет в **квадах, а не
/// в чанках** нарочно: кольцо идёт по отсортированным ключам, то есть по
/// соседним клеткам карты, и в Париже соседние — это горячие (плотный центр),
/// чанк с десятком тысяч членов стоит миллисекунды чтения (`SimPosition`/
/// `Attire` каждого — случайный доступ по таблице сущностей). Шесть соседних
/// горячих чанков одним кадром дали бы пилу спайков каждый круг; квадовый
/// бюджет режет пилу: кадр стоит примерно одно и то же и при лёгких клетках
/// Тулы, и в центре Парижа.
const REBUILD_QUAD_BUDGET: usize = 12_000;

/// Полугабарит точки в метрах для честного AABB чанка: точка на экране всегда
/// [`HUMAN_MIN_PX`] логических пикселей, в метрах это `zoom · HUMAN_MIN_PX`,
/// а зум сверху ограничен [`MAX_ZOOM`]. Запас нужен, потому что у меша чанка
/// позиций-вершин нет (углы квадов — единичные, мир несёт атрибут): считать
/// AABB из `ATTRIBUTE_POSITION` значит отсечь чанк радиусом ~1.4 м у нуля —
/// ловушка, в которую угодили трупные чанки (там её закрыли
/// `NoFrustumCulling`; здесь вместо него честные границы, и камера отсекает
/// чанки за кадром по-настоящему).
pub(crate) const POINT_HALF_BOUND: f32 = MAX_ZOOM * HUMAN_MIN_PX / 2.0;

/// Метка меша одного чанка дальнего слоя. Спавнится перестройкой лениво —
/// чанк без дальних не существует; выборка `With<FarCrowdChunk>` — список
/// кусков слоя, её читают живые пробы (`brp count FarCrowdChunk`).
#[derive(Component, Default, Reflect)]
#[reflect(Component)]
pub struct FarCrowdChunk;

/// Дальние, живущие в клетке — данные клетки дальнего слоя.
#[derive(Default)]
pub(crate) struct FarData {
    /// `HashMap`, а не `Vec`: единственный писатель — обсервер перехода яруса,
    /// и повторный demote после promote обязан перезаписать членство, а не
    /// наращивать его (пешка у кромки кадра ходит ярусами туда-обратно —
    /// дублиры накопились бы за час).
    pub members: HashMap<Entity, ()>,
}

/// Адаптер дальнего слоя: клетка 250 м ([`FAR_CHUNK`]), бюджет в квадах
/// ([`REBUILD_QUAD_BUDGET`]) с кольцом догоняющего прохода, честные границы
/// по членам ([`POINT_HALF_BOUND`], камера отсекает чанки за кадром
/// по-настоящему), на старте мира поле перечитывается по живому миру
/// ([`on_world_started`]).
#[derive(Resource)]
pub(crate) struct FarLayer;

impl PointLayer for FarLayer {
    type Data = FarData;
    type Chunk = FarCrowdChunk;
    const CELL: f32 = FAR_CHUNK;
    const Z: f32 = Z_FAR_CROWD;
    const HONEST_HALF: Option<f32> = Some(POINT_HALF_BOUND);
    const BUDGET: usize = REBUILD_QUAD_BUDGET;
    const RING: bool = true;

    /// Бюджет — в квадах: см. [`REBUILD_QUAD_BUDGET`].
    fn cost(quads: usize) -> usize {
        quads
    }

    fn name(key: IVec2) -> String {
        format!("far_crowd_{}_{}", key.x, key.y)
    }

    fn cell_quads(
        field: &mut PointField<Self>,
        key: IVec2,
        read: &dyn Fn(Entity) -> Option<(Vec2, [f32; 4])>,
    ) -> Vec<PointQuad> {
        // источник правды точки — мир: позиция и тон читаются в момент
        // перестройки, копий в поле нет. Весь блок с заимствованием клетки —
        // в скоупе: после него полю снова можно класть переезжающих членов
        let (quads, movers) = {
            let Some(cell) = field.chunks.get_mut(&key) else {
                return Vec::new();
            };
            let mut quads: Vec<PointQuad> = Vec::with_capacity(cell.data.members.len());
            // уехавшие из клетки и не-дальней: перечисляются во время обхода,
            // потом выкидываются — сам `HashMap` на ходу не мутируется
            let mut evict: Vec<Entity> = Vec::new();
            let mut movers: Vec<(Entity, IVec2)> = Vec::new();
            for &entity in cell.data.members.keys() {
                let Some((at, tint)) = read(entity) else {
                    // promote, труп или деспун сняли `FarTag` — точка больше
                    // не нужна
                    evict.push(entity);
                    continue;
                };
                let to = Self::key(at);
                if to != key {
                    movers.push((entity, to));
                    evict.push(entity);
                    continue;
                }
                quads.push(PointQuad {
                    centre: at,
                    // квад квадратный, полувысота тела — [`HUMAN_SIZE`]/2;
                    // пол размера применяется шейдером, тот же, что у спрайта
                    half: HUMAN_SIZE / 2.0,
                    floor_px: HUMAN_MIN_PX,
                    tint,
                    cell: Glyph::Disc.cell() as u32,
                    flip: false,
                    angle: 0.0,
                });
            }
            for entity in &evict {
                cell.data.members.remove(entity);
            }
            (quads, movers)
        };

        for (entity, to) in movers {
            let target = field.cell(to);
            target.data.members.insert(entity, ());
            target.dirty = true;
        }
        quads
    }

    fn stash(_cell: &mut PointCell<Self>, _quads: Vec<PointQuad>) {
        // квадов читаются из мира, хранить нарисованное некуда
    }
}

/// Хранилище дальнего слоя — клеточное поле [`FarLayer`]. Описывает живую
/// сцену: перечитывается по миру на [`WorldStarted`] ([`on_world_started`]),
/// уезжает вместе со сценой ([`clear_far_field`]).
pub(crate) type FarCrowdField = PointField<FarLayer>;

/// Пешка ушла в дальние: членство в клетке её позиции, клетка — грязная.
///
/// Единственный писатель членства при жизни мира (шов —
/// [`on_world_started`]). Срабатывает на flush команд яруса — точка
/// доезжает до меша перестройкой того же или следующего кадра. Обратного
/// обсервера нет: снятие яруса (promote, труп, деспун) пусть разбирает
/// перестройка — пометка «грязно» у кромки кадра стоила бы второй системы
/// ради точки, которая и так спрятана под спрайтом продвинутой пешки.
pub(crate) fn on_far_inserted(
    event: On<Insert<FarTag>>,
    mut field: ResMut<FarCrowdField>,
    pawns: Query<&SimPosition>,
) {
    let Ok(at) = pawns.get(event.entity) else {
        return;
    };
    let cell = field.cell(FarLayer::key(at.get()));
    cell.data.members.insert(event.entity, ());
    cell.dirty = true;
}

/// Новый прогон — слой перечитывается по живому миру, а не стирается.
///
/// `WorldStarted` приходит из двух мест, и мир в них разный:
/// - **рестарт** (`restart.rs::on_restart`) — люди прошлого прогона уже
///   деспавнуты, новых насос расселения заведёт после: живых дальних нет,
///   слой пуст — чанки прошлого прогона долой, хранилище дочиста;
/// - **вход в `Live`** — та же популяция, что стояла за прогрев: популяция
///   встаёт пачками, ярус демотит, слой заселяется ещё за экраном загрузки.
///   Стирать хранилище здесь нельзя: членство заводит только
///   `On<Insert<FarTag>>`, а вставка дальней пешки сработала до события —
///   стёртое некому вернуть, и пешка стояла со скрытым спрайтом без точки,
///   пока её не поднимут в кадр и не опустят снова (обзор №74: 10 238 пешек
///   на Туле).
///
/// Одно правило на оба пути: **члены — все живые дальние**, каждая живая
/// клетка — грязная. Меш клетки переживает перечитывание, если его сущность
/// жива; осиротевшие клетки (и мёртвые сущности при живой) чанк теряют.
pub(crate) fn on_world_started(
    _event: On<WorldStarted>,
    mut commands: Commands,
    mut field: ResMut<FarCrowdField>,
    drawn: Query<Entity, With<FarCrowdChunk>>,
    far: Query<(Entity, &SimPosition), (With<Human>, With<FarTag>, Without<CorpseTag>)>,
) {
    let mut fresh: HashMap<IVec2, PointCell<FarLayer>> = HashMap::default();
    for (entity, at) in &far {
        let cell = fresh.entry(FarLayer::key(at.get())).or_default();
        cell.data.members.insert(entity, ());
        cell.dirty = true;
    }
    field.adopt(fresh, &mut commands, &drawn);
}

/// Сцена уходит (смена города): сущности чанков снимает `DespawnOnExit`,
/// хранилище — эта система, тем же швом и у владельца (как
/// `navigation::clear_map_backends`). Переживи поле сцену — кольцо
/// перестройки в прогреве нового мира обходит клетки прошлого: все члены
/// мертвы, опустевшая клетка ставит despawn уже снятой сущности — 712
/// предупреждений на Тулу (обзор №74).
pub(crate) fn clear_far_field(mut field: ResMut<FarCrowdField>) {
    field.clear();
}

/// Перестройка чанков дальнего слоя — механизм клеточного поля
/// ([`PointField::rebuild`]) с бюджетом [`REBUILD_QUAD_BUDGET`] квадов за
/// кадр: сначала грязные (членство менялось — точка обязана появиться или
/// уехать сейчас), остаток — кольцу догоняющего прохода. Только с рендером:
/// хэндл точечного материала — гейт, как у пекаря. Под тумблером детерминизма
/// дальних не бывает, поле пусто — и на этом весь тик системы.
pub(crate) fn rebuild_far_chunks(
    mut commands: Commands,
    mut field: ResMut<FarCrowdField>,
    mut meshes: ResMut<Assets<Mesh>>,
    handle: Res<PointMaterialHandle>,
    pawns: Query<(&SimPosition, &Attire), (With<Human>, With<FarTag>, Without<CorpseTag>)>,
    mut ring: Local<usize>,
) {
    field.rebuild(&mut commands, &mut meshes, &handle, &mut ring, &|entity| {
        pawns
            .get(entity)
            .ok()
            .map(|(at, attire)| (at.get(), attire.0.to_linear().to_f32_array()))
    });
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::mesh::VertexAttributeValues;

    use super::*;
    use crate::human::HumanPlugin;
    use crate::human::Pace;
    use crate::loading::AppState;
    use crate::rng::PawnId;
    use crate::silhouette::field::ATTRIBUTE_QUAD;

    /// Дальний пешка в тестовом мире: позиция и одежда по месту, ярус
    /// вставляется как у demote — обсервер заводит членство сам.
    fn far_pawn(app: &mut App, pawn_id: u32, at: Vec2) -> Entity {
        let pawn = app
            .world_mut()
            .spawn((
                Transform::from_translation(at.extend(0.0)),
                Human,
                Pace(0.0),
                PawnId(pawn_id),
                SimPosition::new(at),
                Attire(Color::hsl(200.0, 0.4, 0.5)),
            ))
            .id();
        app.world_mut().entity_mut(pawn).insert(FarTag);
        app.world_mut().flush();
        pawn
    }

    /// Поле дальнего слоя с мешами: хранилище, ассеты, хэндл-гейт, обсервер.
    fn field_app() -> App {
        let mut app = App::new();
        app.init_resource::<FarCrowdField>()
            .init_resource::<Assets<Mesh>>()
            .insert_resource(PointMaterialHandle(Handle::default()))
            .add_observer(on_far_inserted)
            .add_observer(on_world_started);
        app
    }

    fn rebuild(app: &mut App) {
        app.world_mut()
            .run_system_once(rebuild_far_chunks)
            .expect("перестройка");
        app.world_mut().flush();
    }

    fn chunk_count(app: &mut App) -> usize {
        app.world_mut()
            .query_filtered::<Entity, With<FarCrowdChunk>>()
            .iter(app.world())
            .count()
    }

    /// Вершины квадов мешей дальнего слоя: источник правды точки — мир,
    /// хранилище квадов не держит, читается собранный меш с сущности чанка.
    fn quad_attrs(app: &mut App) -> Vec<[f32; 4]> {
        let entities: Vec<Entity> = app
            .world_mut()
            .query_filtered::<Entity, With<FarCrowdChunk>>()
            .iter(app.world())
            .collect();
        let mut quads = Vec::new();
        for entity in entities {
            let Some(handle) = app.world().get::<Mesh2d>(entity).map(|mesh| mesh.0.clone()) else {
                continue;
            };
            let Some(mesh) = app.world().resource::<Assets<Mesh>>().get(&handle) else {
                continue;
            };
            match mesh.attribute(ATTRIBUTE_QUAD) {
                Some(VertexAttributeValues::Float32x4(values)) => {
                    // квад — четыре вершины с одинаковым атрибутом; точка
                    // квада — запись первого угла
                    quads.extend(values.chunks_exact(4).map(|corner| corner[0]));
                }
                other => panic!("квады — Float32x4, а не {other:?}"),
            }
        }
        quads
    }

    #[test]
    fn a_demoted_pawn_gets_a_dot_where_it_stands() {
        let mut app = field_app();
        let at = Vec2::new(100.0, 200.0);
        let _pawn = far_pawn(&mut app, 3, at);
        rebuild(&mut app);

        let field = app.world().resource::<FarCrowdField>();
        let cell = field.chunks.values().next().expect("клетка жива");
        assert_eq!(cell.data.members.len(), 1, "членство заводит обсервер");
        assert_eq!(FarLayer::key(at), IVec2::new(0, 0), "клетка сетки 250 м");
        assert_eq!(chunk_count(&mut app), 1, "меш чанка заспавнен");

        // точка стоит на позиции пешки, пол размера как у спрайта
        let quads = quad_attrs(&mut app);
        assert_eq!(quads.len(), 1, "одна точка");
        assert_eq!([quads[0][0], quads[0][1]], [at.x, at.y], "точка на позиции");
        assert_eq!(quads[0][2], HUMAN_SIZE / 2.0, "полувысота тела");
        assert_eq!(quads[0][3], HUMAN_MIN_PX, "пол размера как у спрайта");
    }

    #[test]
    fn a_promoted_pawn_loses_its_dot_and_the_empty_chunk_goes_away() {
        let mut app = field_app();
        let pawn = far_pawn(&mut app, 3, Vec2::new(100.0, 200.0));
        rebuild(&mut app);
        assert_eq!(chunk_count(&mut app), 1);

        // promote: ярус снят — запрос перестройки пешку не matchит
        app.world_mut().entity_mut(pawn).remove::<FarTag>();
        app.world_mut().flush();
        rebuild(&mut app);

        assert!(
            app.world().resource::<FarCrowdField>().chunks.is_empty(),
            "опустевший чанк удалён из хранилища"
        );
        assert_eq!(chunk_count(&mut app), 0, "сущность меша ушла с чанком");
    }

    #[test]
    fn a_walker_who_crossed_the_border_moves_to_the_right_chunk() {
        let mut app = field_app();
        let at = Vec2::new(10.0, 10.0);
        let pawn = far_pawn(&mut app, 3, at);
        rebuild(&mut app);
        assert_eq!(FarLayer::key(at), IVec2::ZERO, "первая клетка — нулевая");

        // ходок перешёл границу клетки, пока его чанк не перестраивался:
        // компонент заменяется целиком — тест имитирует тик-переезд, у
        // которого нет системы, чтобы пройти через дверь
        let new_at = Vec2::new(300.0, 10.0);
        app.world_mut()
            .entity_mut(pawn)
            .insert(SimPosition::new(new_at));
        rebuild(&mut app);

        let new_key = FarLayer::key(new_at);
        assert_ne!(new_key, IVec2::ZERO, "ходок перешёл в соседнюю клетку");
        let field = app.world().resource::<FarCrowdField>();
        let target = field
            .chunks
            .get(&new_key)
            .expect("членство переехало в новую клетку");
        assert!(
            target.data.members.contains_key(&pawn),
            "член у новой клетки"
        );
        assert!(
            field.chunks.get(&IVec2::ZERO).is_none(),
            "опустевшая старая клетка удалена"
        );
    }

    /// Пешки ушли (promote/despun в игре): членство висит до перестройки, и
    /// та же перестройка опустевшие чанки удаляет — вместе с сущностями.
    #[test]
    fn pawns_gone_leaves_no_chunks_behind() {
        let mut app = field_app();
        let pawns: Vec<Entity> = (0..5)
            .map(|i| {
                let at = Vec2::new(i as f32 * FAR_CHUNK + 10.0, 10.0);
                far_pawn(&mut app, i as u32, at)
            })
            .collect();
        assert_eq!(app.world().resource::<FarCrowdField>().chunks.len(), 5);

        rebuild(&mut app);
        assert_eq!(chunk_count(&mut app), 5, "все чанки перестроены");

        for pawn in &pawns {
            app.world_mut().despawn(*pawn);
        }
        app.world_mut().flush();
        rebuild(&mut app);
        assert!(
            app.world().resource::<FarCrowdField>().chunks.is_empty(),
            "опустевшие чанки убраны"
        );
        assert_eq!(chunk_count(&mut app), 0);
    }

    #[test]
    fn a_second_demote_overwrites_membership_instead_of_doubling_it() {
        let mut app = field_app();
        let pawn = far_pawn(&mut app, 3, Vec2::new(100.0, 200.0));
        // повторный demote (после promote) — тот же член в ту же клетку
        app.world_mut().entity_mut(pawn).remove::<FarTag>();
        app.world_mut().flush();
        app.world_mut().entity_mut(pawn).insert(FarTag);
        app.world_mut().flush();
        rebuild(&mut app);

        let field = app.world().resource::<FarCrowdField>();
        let cell = field.chunks.values().next().expect("клетка жива");
        assert_eq!(
            cell.data.members.len(),
            1,
            "членство перезаписано, не удвоено"
        );
        assert_eq!(quad_attrs(&mut app).len(), 1, "точка одна, не две");
    }

    /// Смена города: сущности чанков снимает `DespawnOnExit`, хранилище —
    /// тем же швом, у владельца. Переживи оно сцену — кольцо перестройки в
    /// прогреве нового мира обходит клетки прошлого, все члены мертвы, и на
    /// каждую ставит despawn уже снятой сущности (обзор №74: 712
    /// предупреждений на Тулу).
    #[test]
    fn leaving_playing_clears_the_field_with_the_scene() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, HumanPlugin))
            .init_resource::<Assets<Mesh>>()
            .insert_resource(PointMaterialHandle(Handle::default()));
        let _pawn = far_pawn(&mut app, 3, Vec2::new(100.0, 200.0));
        rebuild(&mut app);
        assert_eq!(
            app.world().resource::<FarCrowdField>().chunks.len(),
            1,
            "слой заселён"
        );

        // сцена ушла: `DespawnOnExit` снял сущности чанков, затем —
        // расписание выхода из `Playing`
        let chunks: Vec<Entity> = app
            .world_mut()
            .query_filtered::<Entity, With<FarCrowdChunk>>()
            .iter(app.world())
            .collect();
        for entity in chunks {
            app.world_mut().despawn(entity);
        }
        app.world_mut().run_schedule(OnExit(AppState::Playing));
        app.world_mut().flush();

        assert!(
            app.world().resource::<FarCrowdField>().chunks.is_empty(),
            "хранилище уехало вместе со сценой"
        );
    }
}
