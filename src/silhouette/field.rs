//! Клеточное поле точечного слоя — общий механизм чанков «точечного
//! материала». Один на два адаптера: трупное поле ([`super::bake`], клетка
//! 500 м) и дальний слой живых ([`super::far`], клетка 250 м). Внутри модуля
//! лежит всё общее: [`PointQuad`] — то, что раньше было сущностью со спрайтом;
//! [`PointMaterial`] с юниформом зума и сборка меша ([`chunk_mesh`]); клетка
//! хранилища ([`PointCell`]) с сущностью её меша; проход перестройки с
//! бюджетом ([`PointField::rebuild`]); правило «границы меша нельзя считать
//! из вершин»; швы жизни — старт мира ([`PointField::wipe`] /
//! [`PointField::adopt`]) и выход из `Playing` ([`PointField::clear`]).
//!
//! Адаптер отвечает только за параметры шва — [`PointLayer`]: откуда квадов
//! клетки (хранятся в поле или читаются из мира), единица бюджета
//! ([`PointLayer::cost`] при [`PointLayer::BUDGET`]), что делать на старте
//! мира (очистить или перечитать) и отсечение ([`PointLayer::HONEST_HALF`]).
//! Бюджеты и отсечение у адаптеров нарочно разные: унификация «на глаз» либо
//! мигнёт городом, либо вернёт ловушку ложных границ.
//!
//! Детерминизму здесь нечего ломать: рендерная половина без RNG, поля живут в
//! `SimPipeline::Live`, новых проходов в кадр нет.

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{NoAutoAabb, NoFrustumCulling};
use bevy::mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, VertexFormat};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::render_resource::{
    AsBindGroup, PrimitiveTopology, RenderPipelineDescriptor, ShaderType,
    SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d, Material2dKey, Material2dPipeline};

use crate::camera::Viewport;
use crate::loading::AppState;

use super::{Glyph, Silhouettes};

const SHADER_PATH: &str = "shaders/point.wesl";

/// Один квад точечного слоя: то, что раньше было сущностью со спрайтом
/// (запечённый труп — [`super::bake`], дальняя живая точка — [`super::far`]).
/// Половина полей — вершины будущего меша, `angle`/`flip` — поворот и зеркало,
/// всё это разворачивает [`chunk_mesh`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PointQuad {
    /// Центр в метрах мира.
    pub centre: Vec2,
    /// Полуразмер; квад квадратный, и пол масштаба в шейдере считает от него.
    pub half: f32,
    /// Пол размера в логических пикселях — тот, что у спрайта нёс `Silhouette`.
    pub floor_px: f32,
    /// Тон, линейный RGBA — то, что у спрайта было `Sprite::color`.
    pub tint: [f32; 4],
    /// Ячейка атласа — [`Glyph::cell`]; UV-левая кромка в меш не пишется, её
    /// считает шейдер из номера ячейки.
    pub cell: u32,
    /// Зеркало глифа по горизонтали (у трупа — `corpse_pose`), как
    /// `Sprite::flip_x`.
    pub flip: bool,
    /// Поворот квада, радианы против часовой: у тела трупа — `heading` позы, у
    /// пятен — `heading + spin` (спрайт пятна — ребёнок тела и вращается вместе
    /// с ним); у дальней точки поворота нет. Вершины уходят в меш уже
    /// повёрнутыми.
    pub angle: f32,
}

/// Юниформ точечного материала — зеркало `PointUniform` в `point.wesl`:
/// порядок полей обязан совпадать.
#[derive(ShaderType, Clone, Copy, Debug, PartialEq)]
pub struct PointUniform {
    /// Метров на логический пиксель — зум камеры; пол размера применяется
    /// по нему той же формулой, что `Silhouette::drawn_size`.
    pub mpp: f32,
    /// Резерв раскладки: uv вершины считаются при сборке меша (`chunk_mesh`),
    /// паддинги держат юниформ кратным 16 байтам; шейдер их не читает.
    pad0: f32,
    pad1: f32,
    pad2: f32,
}

/// Точечный материал — общий у трупных чанков и дальнего слоя живых. Атлас
/// тот же, что у спрайтов; блендинг, как у них, — кромки фигур сглажены,
/// непрозрачный режим оставил бы ступеньки.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct PointMaterial {
    #[uniform(0)]
    pub params: PointUniform,
    #[texture(1)]
    #[sampler(2)]
    pub atlas: Handle<Image>,
}

impl Material2d for PointMaterial {
    fn vertex_shader() -> ShaderRef {
        SHADER_PATH.into()
    }

    fn fragment_shader() -> ShaderRef {
        SHADER_PATH.into()
    }

    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }

    /// Своя раскладка вершин: угол, цвет, квад и номер ячейки атласа — меш без
    /// них этим материалом не нарисовать, и это намеренно: собирать его надо
    /// через [`chunk_mesh`].
    fn specialize(
        _pipeline: &Material2dPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: Material2dKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let vertex_layout = layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_COLOR.at_shader_location(1),
            ATTRIBUTE_QUAD.at_shader_location(2),
            ATTRIBUTE_CELL.at_shader_location(3),
        ])?;
        descriptor.vertex.buffers = vec![vertex_layout];
        Ok(())
    }
}

/// Угол квада — атрибут ±1 по обеим осям; позицию несёт он, а не `Mesh`-евые
/// мировые координаты: разворачивает шейдер. Идентификатор — «высокий
/// случайный», как у атрибутов `map/meshing.rs`. Наружу модуля — ради тестов
/// адаптеров: их точки едут тем же атрибутом.
pub(crate) const ATTRIBUTE_QUAD: MeshVertexAttribute =
    MeshVertexAttribute::new("PointQuad", 1_884_661_903, VertexFormat::Float32x4);

/// UV вершины в атласе целиком: кромка ячейки, зеркало и вертикаль посчитаны
/// при сборке меша — угол квадада запечён в `position`, и выводить uv из
/// повёрнутого угла было бы ошибкой.
const ATTRIBUTE_CELL: MeshVertexAttribute =
    MeshVertexAttribute::new("PointCell", 1_504_397_251, VertexFormat::Float32x2);

/// Хэндл точечного материала. Настроечно его нет: без рендера (`Silhouettes`
/// не собран) материал не инициализируется, и его существование — гейт
/// перестройки чанков обоих слоёв.
#[derive(Resource)]
pub struct PointMaterialHandle(pub(crate) Handle<PointMaterial>);

/// Материал — на старте приложения, сразу после атласа: запечённым нужен тот
/// же `Handle<Image>`. Без рендера (`Silhouettes` пуст) ресурс не вставляется
/// вовсе — пекарь и перестройка чанков молча стоят.
pub fn init_point_material(
    silhouettes: Res<Silhouettes>,
    mut materials: ResMut<Assets<PointMaterial>>,
    mut commands: Commands,
) {
    let Some(atlas) = silhouettes.image() else {
        return;
    };
    let handle = materials.add(PointMaterial {
        params: PointUniform {
            // зум камеры приедет первым кадром `sync_point_uniform`; до тех
            // пор значение не на чем испортить кадр — запечённых ещё нет
            mpp: 1.0,
            pad0: 0.0,
            pad1: 0.0,
            pad2: 0.0,
        },
        atlas,
    });
    commands.insert_resource(PointMaterialHandle(handle));
}

/// Зум в юниформе материала — вслед за [`Viewport`], как
/// `resize_silhouettes_on_zoom` следит за камерой. Квады зума не хранят,
/// поэтому одна правка юниформа перекрашивает все чанки разом.
pub(crate) fn sync_point_uniform(
    viewport: Option<Res<Viewport>>,
    handle: Res<PointMaterialHandle>,
    mut materials: ResMut<Assets<PointMaterial>>,
    mut last_view: Local<Option<Viewport>>,
) {
    let Some(view) = viewport else {
        return;
    };
    if *last_view == Some(*view) {
        return;
    }
    *last_view = Some(*view);
    if let Some(mut material) = materials.get_mut(&handle.0) {
        material.params.mpp = view.zoom;
    }
}

/// Чтение мира, которого нет: слою, чьи квадов хранятся в клетке
/// ([`PointLayer::cell_quads`]), живой мир не нужен.
pub(crate) fn read_none(entity: Entity) -> Option<(Vec2, [f32; 4])> {
    let _ = entity;
    None
}

/// Адаптер клеточного поля — один слой точечного материала. Отвечает за
/// четыре параметра шва: откуда квадов клетки ([`PointLayer::cell_quads`] с
/// [`PointLayer::stash`]), единица бюджета ([`PointLayer::cost`] при
/// [`PointLayer::BUDGET`]), что делать на старте мира (собственный обсервер
/// `WorldStarted` зовёт [`PointField::wipe`] или [`PointField::adopt`]) и
/// отсечение ([`PointLayer::HONEST_HALF`]).
pub(crate) trait PointLayer: Resource + Sized {
    /// Данные клетки — источник правды адаптера.
    type Data: Default;

    /// Метка сущности меша клетки.
    type Chunk: Component + Default;

    /// Сторона клетки, м.
    const CELL: f32;

    /// z-слой сущности меша.
    const Z: f32;

    /// Бюджет перестройки за кадр, в единицах [`PointLayer::cost`].
    const BUDGET: usize;

    /// Догоняющий проход кольцом по чистым клеткам после грязных. Трупным
    /// клеткам нечего догонять (квады не меняются, пока клетка жива), дальним
    /// нужен: позиции ходоков догоняют живьём, между перестройками точка
    /// отстаёт от пешки на метры — на зумах слоя это доли пикселя.
    const RING: bool;

    /// Полугабарит честных границ, м. `None` — границы нет вовсе
    /// (`NoFrustumCulling`). Правило одно на оба слоя: границы меша нельзя
    /// считать из вершин — углы квадов единичные, из `ATTRIBUTE_POSITION`
    /// вышел бы чанк радиусом ~1.4 м у нуля, и камера отсекала бы всё, кроме
    /// угла карты у нуля (ловушка трупных чанков, поймана живьём).
    const HONEST_HALF: Option<f32>;

    /// Ключ клетки точки. Деление с полом — и для отрицательных координат
    /// клетка считается честно, а не «в минус первую».
    fn key(at: Vec2) -> IVec2 {
        (at / Self::CELL).floor().as_ivec2()
    }

    /// Цена клетки в единицах бюджета: трупное поле платит клеткой, дальний
    /// слой — квадами (кольцо идёт по отсортированным ключам, то есть по
    /// соседним клеткам карты, и в Париже соседние — горячие; квадовый бюджет
    /// режет пилу спайков, клеточный лег бы на несколько горячих чанков разом).
    fn cost(quads: usize) -> usize;

    /// Имя сущности меша — её читают живые пробы (`brp count ...`).
    fn name(key: IVec2) -> String;

    /// Квады клетки: пересобрать содержимое и вернуть квадов. «Грязно» снимает
    /// механизм перед вызовом. Откуда квадов — параметр шва: хранящиеся в
    /// клетке или живой мир (через `read`: сущность → позиция и тон, `None` —
    /// сущность больше не член слоя). Переезды членов между клетками ставят
    /// «грязно» чужим клеткам — потому поле целиком и отдано.
    fn cell_quads(
        field: &mut PointField<Self>,
        key: IVec2,
        read: &dyn Fn(Entity) -> Option<(Vec2, [f32; 4])>,
    ) -> Vec<PointQuad>;

    /// Нарисованные квадов — обратно адаптеру: хранящийся слой возвращает их
    /// в клетку, слой, читающий мир, выбрасывает.
    fn stash(cell: &mut PointCell<Self>, quads: Vec<PointQuad>);
}

/// Клетка поля: данные адаптера и всё, что нужно, чтобы перерисовать её меш.
pub(crate) struct PointCell<L: PointLayer> {
    /// Источник правды адаптера — его [`PointLayer::Data`].
    pub data: L::Data,
    /// Сущность и меш клетки, пока они существуют; первое рисование их
    /// заводит. Жизненный цикл — только у механизма ([`PointField::rebuild`],
    /// [`PointField::wipe`], [`PointField::adopt`]): адаптеры пишут данные и
    /// ставят «грязно», сущность трогать не могут.
    drawn: Option<(Entity, Handle<Mesh>)>,
    /// Данные приехали — меш надо пересобрать (бюджет перестроек — у слоя).
    pub dirty: bool,
}

impl<L: PointLayer> Default for PointCell<L> {
    fn default() -> Self {
        Self {
            data: L::Data::default(),
            drawn: None,
            dirty: false,
        }
    }
}

/// Клеточное поле одного слоя: клетки по ключу [`PointLayer::key`]. Адаптеры
/// пишут данные ([`PointField::cell`]) и ставят «грязно»; механизм ведёт
/// сущности меша и швы жизни.
#[derive(Resource)]
pub(crate) struct PointField<L: PointLayer> {
    pub(crate) chunks: HashMap<IVec2, PointCell<L>>,
}

impl<L: PointLayer> Default for PointField<L> {
    fn default() -> Self {
        Self {
            chunks: HashMap::default(),
        }
    }
}

impl<L: PointLayer> PointField<L> {
    /// Клетка по ключу — запись адаптера: её данные и «грязно».
    pub(crate) fn cell(&mut self, key: IVec2) -> &mut PointCell<L> {
        self.chunks.entry(key).or_default()
    }

    /// Проход перестройки с бюджетом: сначала грязные клетки (членство или
    /// квад менялся — точка обязана появиться или уехать сейчас), остаток
    /// бюджета — кольцу догоняющего прохода по чистым клеткам, если у слоя
    /// [`PointLayer::RING`] включён. `ring` — курсор кольца (у системы в
    /// `Local`); `read` — чтение мира для слоя, чьи квадов в клетке не
    /// хранятся (см. [`PointLayer::cell_quads`]).
    pub(crate) fn rebuild(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        handle: &PointMaterialHandle,
        ring: &mut usize,
        read: &dyn Fn(Entity) -> Option<(Vec2, [f32; 4])>,
    ) {
        let mut budget = L::BUDGET;
        // грязные — вне очереди, в порядке обхода хранилища (порядок
        // перестройки на экран не влияет: точки внутри меша не сортированы и
        // раньше)
        let dirty: Vec<IVec2> = self
            .chunks
            .iter()
            .filter(|(_, cell)| cell.dirty)
            .map(|(key, _)| *key)
            .collect();
        // свежеперестроенные кольцо пропускает: их содержимое прочитано
        // живьём только что, догонять нечего, а горячая клетка Парижа при
        // каждом взмахе членства перестраивалась бы дважды за кадр
        let fresh: HashSet<IVec2> = dirty.iter().copied().collect();
        for key in dirty {
            if budget == 0 {
                break;
            }
            budget = budget.saturating_sub(self.rebuild_one(key, commands, meshes, handle, read));
        }

        if !L::RING || budget == 0 {
            return;
        }
        // кольцо: не-грязные чанки по отсортированным ключам (см.
        // [`Self::ring_keys`]), курсор — за «клетки всего слоя / остаток
        // бюджета» кадров все чистые клетки успевают
        let keys = self.ring_keys(&fresh);
        let total = keys.len();
        if total == 0 {
            return;
        }
        let from = *ring % total;
        let mut spent = 0;
        for step in 0..total {
            if budget == 0 {
                break;
            }
            let key = keys[(from + step) % total];
            budget = budget.saturating_sub(self.rebuild_one(key, commands, meshes, handle, read));
            spent = step + 1;
        }
        *ring = (from + spent) % total;
    }

    /// Пересобрать одну клетку: квадов слоя, потом сущность меша — создать,
    /// заменить или удалить (опустевшая клетка). Возвращает цену клетки в
    /// единицах бюджета.
    fn rebuild_one(
        &mut self,
        key: IVec2,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        handle: &PointMaterialHandle,
        read: &dyn Fn(Entity) -> Option<(Vec2, [f32; 4])>,
    ) -> usize {
        let Some(cell) = self.chunks.get_mut(&key) else {
            return 0;
        };
        cell.dirty = false;
        let quads = L::cell_quads(self, key, read);

        if quads.is_empty() {
            // клетка опустела: сущность меша долой, запись удалить
            if let Some(cell) = self.chunks.remove(&key)
                && let Some((entity, _)) = cell.drawn
            {
                commands.entity(entity).despawn();
            }
            return 0;
        }

        let mesh = chunk_mesh(&quads);
        let Some(cell) = self.chunks.get_mut(&key) else {
            return 0;
        };
        match cell.drawn.take() {
            Some((entity, existing)) => {
                meshes
                    .insert(existing.id(), mesh)
                    .expect("хэндл меша чанка жив");
                // границы членов уехали — честный AABB переписывается вместе
                // с мешем
                if let Some(half) = L::HONEST_HALF {
                    commands.entity(entity).insert(honest_aabb(&quads, half));
                }
                cell.drawn = Some((entity, existing));
            }
            None => {
                let mesh = meshes.add(mesh);
                let mut chunk = commands.spawn((
                    L::Chunk::default(),
                    Mesh2d(mesh.clone()),
                    MeshMaterial2d(handle.0.clone()),
                    Transform::from_xyz(0.0, 0.0, L::Z),
                    DespawnOnExit(AppState::Playing),
                    Name::new(L::name(key)),
                ));
                // границы меша — не из вершин (см. [`PointLayer::HONEST_HALF`]):
                // у слоя с честными границами — AABB по членам и запрет
                // авто-границ, который иначе перезаписал бы их при каждой
                // замене меша (`AssetChanged`); у остальных отсечение
                // выключено вовсе
                match L::HONEST_HALF {
                    Some(half) => {
                        chunk.insert((honest_aabb(&quads, half), NoAutoAabb));
                    }
                    None => {
                        chunk.insert(NoFrustumCulling);
                    }
                }
                let entity = chunk.id();
                cell.drawn = Some((entity, mesh));
            }
        }
        let cost = L::cost(quads.len());
        L::stash(cell, quads);
        cost
    }

    /// Старт мира «очистить»: сущности чанков деспавнятся вместе с
    /// хранилищем. Для слоя, чьё поле — состояние прогона: рестарт проходит
    /// мимо `Loading`, компоненту `DespawnOnExit` там не сработать.
    pub(crate) fn wipe(&mut self, commands: &mut Commands, drawn: impl Iterator<Item = Entity>) {
        for entity in drawn {
            commands.entity(entity).despawn();
        }
        self.chunks.clear();
    }

    /// Старт мира «перечитать»: члены — все живые (`fresh`: клетка → новые
    /// данные адаптера), каждая живая клетка — грязная. Меш живой клетки
    /// переживает перечитывание, если его сущность ещё жива; осиротевшие
    /// клетки (и мёртвые сущности при живой клетке) чанк теряют.
    pub(crate) fn adopt(
        &mut self,
        mut fresh: HashMap<IVec2, PointCell<L>>,
        commands: &mut Commands,
        drawn: &Query<Entity, With<L::Chunk>>,
    ) {
        for (key, old) in self.chunks.drain() {
            match fresh.get_mut(&key) {
                // живость сущности — страховка: поле, пережившее сцену, не
                // должно тащить мёртвый меш в живую клетку
                Some(cell) => cell.drawn = old.drawn.filter(|(entity, _)| drawn.contains(*entity)),
                None => {
                    if let Some((entity, _)) = old.drawn
                        && drawn.contains(entity)
                    {
                        commands.entity(entity).despawn();
                    }
                }
            }
        }
        self.chunks = fresh;
    }

    /// Сцена уходит: сущности чанков снимает `DespawnOnExit`, хранилище —
    /// этот шов, у владельца слоя (как `navigation::clear_map_backends`).
    /// Переживи поле сцену — кольцо перестройки в прогреве нового мира
    /// обходит клетки прошлого: все члены мертвы, опустевшая клетка ставит
    /// despawn уже снятой сущности (обзор №74: 712 предупреждений на Тулу).
    pub(crate) fn clear(&mut self) {
        self.chunks.clear();
    }

    /// Ключи кольца догоняющего прохода: не-грязные клетки, **отсортированные**
    /// по `(y, x)` — соседние клетки карты идут в соседних шагах кольца, и
    /// бюджет кадра ложится на кусок карты, а не на порядок хеш-таблицы.
    fn ring_keys(&self, fresh: &HashSet<IVec2>) -> Vec<IVec2> {
        let mut keys: Vec<IVec2> = self
            .chunks
            .iter()
            .filter(|(key, cell)| !cell.dirty && !fresh.contains(*key))
            .map(|(key, _)| *key)
            .collect();
        keys.sort_by_key(|key: &IVec2| (key.y, key.x));
        keys
    }
}

/// Углы квада — против часовой; намотка треугольников держится на этом порядке.
const CORNERS: [Vec2; 4] = [
    Vec2::new(-1.0, -1.0),
    Vec2::new(1.0, -1.0),
    Vec2::new(1.0, 1.0),
    Vec2::new(-1.0, 1.0),
];

/// Честные границы чанка: центры квадов (членов слоя) ± `half`, z ±1. Не из
/// вершин — см. [`PointLayer::HONEST_HALF`].
fn honest_aabb(quads: &[PointQuad], half: f32) -> Aabb {
    let (mut min, mut max) = (Vec2::MAX, -Vec2::MAX);
    for quad in quads {
        min = min.min(quad.centre);
        max = max.max(quad.centre);
    }
    Aabb::from_min_max((min - half).extend(-1.0), (max + half).extend(1.0))
}

/// Меш чанка из его квадов: по четыре вершины и два треугольника на квад,
/// порядок квадов — порядок рисования (у трупа — лужа и брызги раньше тела;
/// между членами слоя сортировки и в спрайтах не было). Поворот — в самих
/// вершинах: угол уходит с CPU, и шейдеру он не нужен. uv при этом считается
/// из *неповёрнутого* угла — интерполяция между повёрнутыми вершинами даёт
/// тот же пиксель текстуры, что повернутый спрайт. Зеркало глифа живёт тоже
/// в uv: квад квадратный, зеркальная геометрия его не меняет, и намотка от
/// зеркала не зависит.
pub(crate) fn chunk_mesh(quads: &[PointQuad]) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    let count = quads.len();
    let mut positions = Vec::with_capacity(count * 4);
    let mut colors = Vec::with_capacity(count * 4);
    let mut quad_attr = Vec::with_capacity(count * 4);
    let mut cells = Vec::with_capacity(count * 4);
    let mut indices = Vec::with_capacity(count * 6);
    for quad in quads {
        let base = positions.len() as u32;
        let (sin, cos) = quad.angle.sin_cos();
        let cell_u = quad.cell as f32 / Glyph::COUNT as f32;
        for corner in CORNERS {
            positions.push([
                corner.x * cos - corner.y * sin,
                corner.x * sin + corner.y * cos,
                0.0,
            ]);
            colors.push(quad.tint);
            quad_attr.push([quad.centre.x, quad.centre.y, quad.half, quad.floor_px]);
            let u = if quad.flip { -corner.x } else { corner.x };
            cells.push([
                cell_u + (u + 1.0) * 0.5 / Glyph::COUNT as f32,
                (1.0 - corner.y) * 0.5,
            ]);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base + 2, base + 3, base]);
    }
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh.insert_attribute(ATTRIBUTE_QUAD, quad_attr);
    mesh.insert_attribute(ATTRIBUTE_CELL, cells);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::mesh::VertexAttributeValues;

    use crate::human::{Attire, FarTag, Human};
    use crate::loading::WorldStarted;
    use crate::movement::SimPosition;

    use super::super::bake::{self, CorpseChunk, CorpseField, CorpseLayer, DespawnQueue};
    use super::super::far::{self, FarCrowdChunk, FarCrowdField, FarLayer, POINT_HALF_BOUND};

    /// Стендовый слой: маленькая клетка и маленький бюджет, чтобы механику
    /// двигателя (бюджет, кольцо) гонять не 12 000 квадов дальнего слоя.
    /// Хранение — как у трупного поля (квады в клетке).
    #[derive(Component, Default)]
    struct TestChunk;
    #[derive(Default)]
    struct TestStorage(Vec<PointQuad>);
    #[derive(Resource)]
    struct TestLayer;
    impl PointLayer for TestLayer {
        type Data = TestStorage;
        type Chunk = TestChunk;
        const CELL: f32 = 100.0;
        const Z: f32 = 9.0;
        const HONEST_HALF: Option<f32> = Some(2.0);
        const BUDGET: usize = 3;
        const RING: bool = true;

        fn cost(quads: usize) -> usize {
            quads
        }

        fn name(key: IVec2) -> String {
            format!("test_chunk_{}_{}", key.x, key.y)
        }

        fn cell_quads(
            field: &mut PointField<Self>,
            key: IVec2,
            _read: &dyn Fn(Entity) -> Option<(Vec2, [f32; 4])>,
        ) -> Vec<PointQuad> {
            let Some(cell) = field.chunks.get_mut(&key) else {
                return Vec::new();
            };
            std::mem::take(&mut cell.data.0)
        }

        fn stash(cell: &mut PointCell<Self>, quads: Vec<PointQuad>) {
            cell.data.0 = quads;
        }
    }

    fn quad(at: Vec2) -> PointQuad {
        PointQuad {
            centre: at,
            half: 1.0,
            floor_px: 1.0,
            tint: [0.5; 4],
            cell: 0,
            flip: false,
            angle: 0.0,
        }
    }

    /// Минимальный член дальнего слоя: запросы слоя читают позицию и тон,
    /// членство садится руками (семантика обсервера яруса — предмет
    /// `far::tests`).
    fn far_member(app: &mut App, at: Vec2) -> Entity {
        app.world_mut()
            .spawn((
                Human,
                FarTag,
                SimPosition::new(at),
                Attire(Color::hsl(200.0, 0.4, 0.5)),
            ))
            .id()
    }

    fn seat_far(app: &mut App, entity: Entity, key: IVec2) {
        app.world_mut()
            .resource_scope(|_, mut field: Mut<FarCrowdField>| {
                let cell = field.cell(key);
                cell.data.members.insert(entity, ());
                cell.dirty = true;
            });
    }

    fn put_test_quad(app: &mut App, key: IVec2, quad: PointQuad) {
        app.world_mut()
            .resource_scope(|_, mut field: Mut<PointField<TestLayer>>| {
                let cell = field.cell(key);
                cell.data.0.push(quad);
                cell.dirty = true;
            });
    }

    fn put_corpse_quad(app: &mut App, key: IVec2, quad: PointQuad) {
        app.world_mut()
            .resource_scope(|_, mut field: Mut<CorpseField>| {
                let cell = field.cell(key);
                cell.data.quads.push(quad);
                cell.dirty = true;
            });
    }

    fn test_app() -> App {
        let mut app = App::new();
        app.init_resource::<PointField<TestLayer>>()
            .init_resource::<Assets<Mesh>>()
            .insert_resource(PointMaterialHandle(Handle::default()));
        app
    }

    fn far_app() -> App {
        let mut app = App::new();
        app.init_resource::<FarCrowdField>()
            .init_resource::<Assets<Mesh>>()
            .insert_resource(PointMaterialHandle(Handle::default()))
            .add_observer(far::on_world_started);
        app
    }

    fn corpse_app() -> App {
        let mut app = App::new();
        app.init_resource::<CorpseField>()
            .init_resource::<DespawnQueue>()
            .init_resource::<Assets<Mesh>>()
            .insert_resource(PointMaterialHandle(Handle::default()))
            .add_observer(bake::on_world_started);
        app
    }

    fn chunk_entities<T: Component>(app: &mut App) -> Vec<Entity> {
        app.world_mut()
            .query_filtered::<Entity, With<T>>()
            .iter(app.world())
            .collect()
    }

    fn rebuild_far(app: &mut App) {
        app.world_mut()
            .run_system_once(far::rebuild_far_chunks)
            .expect("перестройка дальнего слоя");
        app.world_mut().flush();
    }

    fn rebuild_corpses(app: &mut App) {
        app.world_mut()
            .run_system_once(bake::rebuild_dirty_chunks)
            .expect("перестройка трупного поля");
        app.world_mut().flush();
    }

    /// Прогнать перестройку стендового слоя: механизм — метод поля, системе
    /// взяться неоткуда — ресурсы вынимаются, метод зовётся руками.
    fn rebuild_test(app: &mut App, ring: &mut usize) {
        let mut field = app
            .world_mut()
            .remove_resource::<PointField<TestLayer>>()
            .expect("поле в мире");
        let mut meshes = app
            .world_mut()
            .remove_resource::<Assets<Mesh>>()
            .expect("меши в мире");
        let handle = PointMaterialHandle(app.world().resource::<PointMaterialHandle>().0.clone());
        let mut commands = app.world_mut().commands();
        field.rebuild(&mut commands, &mut meshes, &handle, ring, &read_none);
        drop(commands);
        app.world_mut().insert_resource(field);
        app.world_mut().insert_resource(meshes);
        app.world_mut().flush();
    }

    /// Меш сущности чанка и его вершины-позиции.
    fn verts(app: &App, entity: Entity) -> usize {
        let handle = app
            .world()
            .get::<Mesh2d>(entity)
            .expect("меш на сущности чанка")
            .0
            .clone();
        app.world()
            .resource::<Assets<Mesh>>()
            .get(&handle)
            .expect("меш чанка жив")
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .expect("позиции")
            .len()
    }

    /// Квады мешей дальнего слоя: источник правды точки — мир, хранилище
    /// квадов не держит, читается собранный меш с сущности чанка.
    fn far_quad_attrs(app: &mut App) -> Vec<[f32; 4]> {
        let entities = chunk_entities::<FarCrowdChunk>(app);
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

    /// Рестарт: `on_restart` деспавнит членов **до** события — живых членов в
    /// момент события нет, поле пусто: и хранилище, и сущности чанков (рестарт
    /// не проходит `Loading`, `DespawnOnExit` до них не дотягивается).
    /// Матрица жизни, путь «рестарт», оба слоя.
    #[test]
    fn a_restart_wipes_the_field_and_its_chunk_entities() {
        // дальний: пешка ушла до события
        let mut app = far_app();
        let pawn = far_member(&mut app, Vec2::new(100.0, 200.0));
        seat_far(&mut app, pawn, FarLayer::key(Vec2::new(100.0, 200.0)));
        rebuild_far(&mut app);
        assert_eq!(chunk_entities::<FarCrowdChunk>(&mut app).len(), 1);

        app.world_mut().despawn(pawn);
        app.world_mut().trigger(WorldStarted);
        app.world_mut().flush();

        assert!(
            app.world().resource::<FarCrowdField>().chunks.is_empty(),
            "новый прогон — слой пуст"
        );
        assert!(
            chunk_entities::<FarCrowdChunk>(&mut app).is_empty(),
            "сущности чанков деспавнены"
        );

        // трупный: хранилище с квадами и живая сущность — стираются тоже
        let mut app = corpse_app();
        put_corpse_quad(&mut app, IVec2::ZERO, quad(Vec2::ONE));
        rebuild_corpses(&mut app);
        assert_eq!(chunk_entities::<CorpseChunk>(&mut app).len(), 1);

        app.world_mut().trigger(WorldStarted);
        app.world_mut().flush();

        assert!(app.world().resource::<CorpseField>().chunks.is_empty());
        assert!(chunk_entities::<CorpseChunk>(&mut app).is_empty());
    }

    /// Вход в `Live`: у слоёв разный параметр старта мира. Дальнее поле
    /// перечитывает живых членов (стирание оставило бы пешку со скрытым
    /// спрайтом без точки — обзор №74: 10 238 пешек на Туле), меш живой
    /// клетки остаётся на месте — город не мигает; трупное поле стирается,
    /// даже когда его сущность жива.
    #[test]
    fn live_entry_rereads_far_and_wipes_corpse_fields() {
        // дальний: член жив — перечитан, клетка грязная, меш пережил
        let mut app = far_app();
        let pawn = far_member(&mut app, Vec2::new(100.0, 200.0));
        seat_far(&mut app, pawn, IVec2::ZERO);
        rebuild_far(&mut app);
        let chunk = chunk_entities::<FarCrowdChunk>(&mut app)[0];

        app.world_mut().trigger(WorldStarted);
        app.world_mut().flush();

        let field = app.world().resource::<FarCrowdField>();
        let cell = field
            .chunks
            .values()
            .next()
            .expect("клетка пережила событие");
        assert!(
            cell.data.members.contains_key(&pawn),
            "членство перечитано по живому миру"
        );
        assert!(cell.dirty, "меш пересобирается: состав мог поменяться");
        assert_eq!(chunk_entities::<FarCrowdChunk>(&mut app).len(), 1);
        assert_eq!(
            chunk_entities::<FarCrowdChunk>(&mut app)[0],
            chunk,
            "чанк той же клетки не пересоздан"
        );
        rebuild_far(&mut app);
        assert_eq!(far_quad_attrs(&mut app).len(), 1, "точка на месте");

        // трупный: «очистить» — живая сущность не спасает
        let mut app = corpse_app();
        put_corpse_quad(&mut app, IVec2::ZERO, quad(Vec2::ONE));
        rebuild_corpses(&mut app);
        assert_eq!(chunk_entities::<CorpseChunk>(&mut app).len(), 1);

        app.world_mut().trigger(WorldStarted);
        app.world_mut().flush();

        assert!(app.world().resource::<CorpseField>().chunks.is_empty());
        assert!(chunk_entities::<CorpseChunk>(&mut app).is_empty());
    }

    /// Сущность меша может уйти раньше записи о ней — сцена сняла её
    /// (`DespawnOnExit`), а поле пережило. Перечитывание не тащит мёртвый меш
    /// в живую клетку: перестройка завела бы точки в несуществующей сущности,
    /// и клетка осталась бы без чанка навсегда.
    #[test]
    fn live_entry_drops_the_mesh_entity_the_scene_already_took() {
        let mut app = far_app();
        let pawn = far_member(&mut app, Vec2::new(100.0, 200.0));
        seat_far(&mut app, pawn, IVec2::ZERO);
        rebuild_far(&mut app);
        let chunk = chunk_entities::<FarCrowdChunk>(&mut app)[0];

        app.world_mut().despawn(chunk);
        app.world_mut().trigger(WorldStarted);
        app.world_mut().flush();

        let field = app.world().resource::<FarCrowdField>();
        let cell = field.chunks.values().next().expect("клетка жива");
        assert!(
            cell.drawn.is_none(),
            "мёртвая сущность не уехала в живую клетку"
        );
        rebuild_far(&mut app);
        assert_eq!(
            chunk_entities::<FarCrowdChunk>(&mut app).len(),
            1,
            "клетка завела новый меш"
        );
        assert_eq!(far_quad_attrs(&mut app).len(), 1, "точка на месте");
    }

    /// Клетка опустела — из хранилища уходит и запись, и сущность меша.
    /// (На стендовом слое: у дальнего ту же ветку гоняет его собственный пин
    /// про promote, у трупного клетки не пустеют вовсе.)
    #[test]
    fn an_emptied_cell_loses_both_the_entry_and_the_mesh_entity() {
        let mut app = test_app();
        let mut ring = 0;
        put_test_quad(&mut app, IVec2::ZERO, quad(Vec2::ONE));
        rebuild_test(&mut app, &mut ring);
        assert_eq!(
            chunk_entities::<TestChunk>(&mut app).len(),
            1,
            "меш заспавнен"
        );

        // члены ушли: хранилище опустело, клетка — грязная
        app.world_mut()
            .resource_scope(|_, mut field: Mut<PointField<TestLayer>>| {
                let cell = field.cell(IVec2::ZERO);
                cell.data.0.clear();
                cell.dirty = true;
            });
        rebuild_test(&mut app, &mut ring);

        assert!(
            app.world()
                .resource::<PointField<TestLayer>>()
                .chunks
                .is_empty(),
            "запись удалена"
        );
        assert!(
            chunk_entities::<TestChunk>(&mut app).is_empty(),
            "сущность деспавнена"
        );
    }

    /// Сущность меша клетки спавнится один раз и растёт на месте: хэндл один
    /// на жизнь клетки, замена содержимого (`insert`, а не `add`) не плодит
    /// ассетов. Оба слоя.
    #[test]
    fn a_cell_spawns_its_mesh_once_and_grows_in_place() {
        // трупный: квадов копятся
        let mut app = corpse_app();
        put_corpse_quad(&mut app, IVec2::ZERO, quad(Vec2::ONE));
        rebuild_corpses(&mut app);
        let chunk = chunk_entities::<CorpseChunk>(&mut app)[0];
        let handle = app
            .world()
            .get::<Mesh2d>(chunk)
            .expect("меш на месте")
            .0
            .id();
        assert_eq!(verts(&app, chunk), 4, "один квад — четыре вершины");

        put_corpse_quad(&mut app, IVec2::ZERO, quad(Vec2::new(2.0, 2.0)));
        rebuild_corpses(&mut app);
        assert_eq!(
            chunk_entities::<CorpseChunk>(&mut app).len(),
            1,
            "чанк один и тот же"
        );
        assert_eq!(
            app.world()
                .get::<Mesh2d>(chunk)
                .expect("меш на месте")
                .0
                .id(),
            handle,
            "хэндл не сменился"
        );
        assert_eq!(verts(&app, chunk), 8, "плюс квад — плюс четыре вершины");

        // дальний: второй член — тот же рост
        let mut app = far_app();
        let first = far_member(&mut app, Vec2::new(100.0, 200.0));
        seat_far(&mut app, first, IVec2::ZERO);
        rebuild_far(&mut app);
        let chunk = chunk_entities::<FarCrowdChunk>(&mut app)[0];
        assert_eq!(verts(&app, chunk), 4, "одна точка — четыре вершины");

        let second = far_member(&mut app, Vec2::new(3.0, 4.0));
        seat_far(&mut app, second, IVec2::ZERO);
        rebuild_far(&mut app);
        assert_eq!(
            chunk_entities::<FarCrowdChunk>(&mut app).len(),
            1,
            "чанк один и тот же"
        );
        assert_eq!(
            chunk_entities::<FarCrowdChunk>(&mut app)[0],
            chunk,
            "сущность не пересоздана"
        );
        assert_eq!(verts(&app, chunk), 8, "плюс точка — плюс четыре вершины");
    }

    /// Бюджет ограничивает проход: три из пяти грязных клеток перестроены за
    /// кадр, две ждут следующего. (Стендовый слой гоняет механику budgets
    /// маленькими числами; у трупного поля та же единица — клетка, у дальнего
    /// — квад, но ветка одна.)
    #[test]
    fn the_budget_bounds_the_rebuild_pass() {
        let mut app = test_app();
        let mut ring = 0;
        for i in 0..5u32 {
            put_test_quad(
                &mut app,
                IVec2::new(i as i32, 0),
                quad(Vec2::new(i as f32 * 100.0 + 10.0, 10.0)),
            );
        }
        rebuild_test(&mut app, &mut ring);
        assert_eq!(
            chunk_entities::<TestChunk>(&mut app).len(),
            3,
            "бюджет 3 единицы — три клетки"
        );
        let dirty = app
            .world()
            .resource::<PointField<TestLayer>>()
            .chunks
            .values()
            .filter(|cell| cell.dirty)
            .count();
        assert_eq!(dirty, 2, "две клетки остались грязными");

        rebuild_test(&mut app, &mut ring);
        assert_eq!(
            chunk_entities::<TestChunk>(&mut app).len(),
            5,
            "хвост догнали"
        );
        let dirty = app
            .world()
            .resource::<PointField<TestLayer>>()
            .chunks
            .values()
            .filter(|cell| cell.dirty)
            .count();
        assert_eq!(dirty, 0, "грязных не осталось");
    }

    /// Кольцо догоняющего прохода идёт по отсортированным клеткам: бюджет
    /// кадра ложится на кусок карты (соседние клетки — соседние шаги кольца),
    /// а не на порядок хеш-таблицы; курсор съедает ровно остаток бюджета.
    #[test]
    fn the_catch_up_ring_walks_sorted_keys_and_advances_its_cursor() {
        let mut app = test_app();
        let mut ring = 0;
        // пять клеток не по порядку сортировки
        for (i, (x, y)) in [(2, 0), (0, 1), (1, 1), (0, 0), (1, 0)]
            .into_iter()
            .enumerate()
        {
            put_test_quad(
                &mut app,
                IVec2::new(x, y),
                quad(Vec2::new(x as f32 * 100.0 + 10.0, y as f32 * 100.0 + 10.0)),
            );
            let _ = i;
        }
        // первый проход: 3 грязных, бюджет исчерпан — кольцо не шло
        rebuild_test(&mut app, &mut ring);
        // второй: 2 грязных и один шаг кольца из остатка
        rebuild_test(&mut app, &mut ring);
        assert_eq!(ring, 1, "кольцо успело один шаг из остатка бюджета");

        let fresh = HashSet::default();
        let keys = app
            .world()
            .resource::<PointField<TestLayer>>()
            .ring_keys(&fresh);
        assert_eq!(keys.len(), 5, "все чистые клетки в кольце");
        assert!(
            keys.windows(2)
                .all(|pair| (pair[0].y, pair[0].x) < (pair[1].y, pair[1].x)),
            "кольцо по отсортированным ключам, а не {keys:?}"
        );

        // третий проход: чистых грязных нет, кольцо съедает весь бюджет
        rebuild_test(&mut app, &mut ring);
        assert_eq!(ring, 4, "от первой: (1 + 3) % 5");
    }

    /// Первый пин на отсечение. Ловушка, пойманная живьём дважды: углы квадов
    /// в меше единичные, позиции мира несёт атрибут — границы из
    /// `ATTRIBUTE_POSITION` отсекли бы чанк радиусом ~1.4 м у нуля, и камера
    /// видела бы поле только у угла карты. Поэтому границы не читаются из
    /// вершин: у дальнего слоя — честный AABB по членам (камера отсекает
    /// чанки за кадром по-настоящему), у трупного границы нет вовсе.
    #[test]
    fn chunk_bounds_are_not_read_off_the_unit_corners() {
        // precondition ловушки: позиции-вершины — единичные углы, не мир
        let mesh = chunk_mesh(&[quad(Vec2::new(5000.0, 7000.0))]);
        match mesh.attribute(Mesh::ATTRIBUTE_POSITION).expect("позиции") {
            VertexAttributeValues::Float32x3(values) => {
                assert!(
                    values
                        .iter()
                        .all(|corner| corner[0].abs() <= 1.0 && corner[1].abs() <= 1.0),
                    "углы единичные, мир несёт атрибут: {values:?}"
                );
            }
            other => panic!("позиции — Float32x3, а не {other:?}"),
        }

        // дальний: AABB по членам, не по углам, и запрет авто-границ
        let mut app = far_app();
        let at = Vec2::new(5000.0, 7000.0);
        let pawn = far_member(&mut app, at);
        seat_far(&mut app, pawn, FarLayer::key(at));
        rebuild_far(&mut app);
        let chunk = chunk_entities::<FarCrowdChunk>(&mut app)[0];
        let aabb = app
            .world()
            .get::<Aabb>(chunk)
            .expect("честные границы на месте");
        let half = POINT_HALF_BOUND;
        let (min, max) = (aabb.min(), aabb.max());
        assert!(
            (min.x - (at.x - half)).abs() < 1e-4 && (min.y - (at.y - half)).abs() < 1e-4,
            "нижний угол границ — член минус полугабарит, а не {min:?}"
        );
        assert!(
            (max.x - (at.x + half)).abs() < 1e-4 && (max.y - (at.y + half)).abs() < 1e-4,
            "верхний угол границ — член плюс полугабарит, а не {max:?}"
        );
        assert!(
            app.world().get::<NoAutoAabb>(chunk).is_some(),
            "авто-границы запрещены"
        );
        assert!(
            app.world().get::<NoFrustumCulling>(chunk).is_none(),
            "отсечение работает по-настоящему"
        );

        // трупный: границ нет вовсе — отсечение выключено
        let mut app = corpse_app();
        put_corpse_quad(&mut app, CorpseLayer::key(at), quad(at));
        rebuild_corpses(&mut app);
        let chunk = chunk_entities::<CorpseChunk>(&mut app)[0];
        assert!(
            app.world().get::<NoFrustumCulling>(chunk).is_some(),
            "отсечение выключено"
        );
        assert!(
            app.world().get::<Aabb>(chunk).is_none(),
            "ложных границ нет"
        );
    }
}
