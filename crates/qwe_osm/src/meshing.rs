//! Сборка слитых 2D-мешей слоёв карты: тысячи полигонов OSM в один меш с
//! вершинными цветами. Сборщик копит буферы и координаты фактуры, а укладывает
//! их в `Mesh` движка игра (`build_mesh` в её `map/meshing.rs`): стоковый
//! `ColorMaterial` умножает вершинные цвета, материал поверхностей — умножает
//! и кладёт поверх фактуру.

use bevy_color::{ColorToComponents, LinearRgba};
use glam::Vec2;

mod chunks;
mod paint;
mod ribbon;
mod walls;

pub use self::chunks::sorted_by_cell;
#[cfg(test)]
use self::ribbon::FAR_FROM_BREAKS;
pub use self::ribbon::RibbonShape;
pub use self::ribbon::geometry::butt_direction;
pub use self::ribbon::geometry::{merge_close_points, ribbon_merge_distance, ribbon_vertices};
pub use self::ribbon::profile::{break_distances, break_profile, to_break_beyond};
use self::walls::Frame;
pub use self::walls::{WallFrame, WallMark};
#[cfg(test)]
use crate::geometry::ARC_TOLERANCE;
use crate::shapes::{Shape, ring_of};

/// Координаты не-ленточной вершины.
const NO_RIBBON: [f32; 4] = [0.0; 4];

/// Вершина без фактуры — кайма, оборудование кровли. Нулевой код материала
/// гасит фактуру, и нулевые первые два числа тогда ни на что не влияют. Ни
/// стена, ни фронтон сюда больше не входят: у обоих код из `WallKind`
/// (`buildings::material` в игре).
const NO_ROOF: [f32; 4] = [0.0; 4];

/// Оборудование кровли: фактуры нет, как у [`NO_ROOF`] (фрагмент читает слот
/// материала через `max(…, 0)`, и минус там — тот же ноль), а **знак** слота —
/// метка для вершинного шейдера: на дальних ступенях зума он схлопывает такие
/// треугольники в точку (`RoofParams::clutter`). Так оборудование снимается с
/// карты без пересборки слоя зданий и без второго меша — и остаётся в том же
/// painter's порядке, что и дома.
const CLUTTER: [f32; 4] = [0.0, 0.0, -1.0, 0.0];

/// Шаг упаковки в слоте материала: код лежит в остатке от деления на него, а
/// частное — это **число этажей** стены (у кровли и у каймы ноль).
///
/// Зачем этажи вообще едут в шейдер: без них он не знает, где у стены **верх**,
/// а верх — это не мелочь оформления. Стена кончается карнизом, и пока
/// шейдеру был известен только низ (`storey < 0.5`), верхнее окно упиралось в
/// кровлю без единого сантиметра стены над собой; на снимке так не бывает
/// никогда, и первым в глаза бросается именно это.
///
/// Упаковка, а не пятое число атрибута: слот кода — единственное поле, где
/// есть свободный разряд, а лишний `f32` стоил бы четыре байта на каждой
/// вершине слоя зданий. Этажей у самого высокого дома OSM (600 м) двести, то
/// есть `32 · 200 + 16`, всё ещё целое в `f32` без потерь. Шаг был 16 и
/// поднят до 32 вместе с храмовой облицовкой: кодов стало **шестнадцать**
/// (шесть кровель, две гаражные ленты, семь облицовок и дверь), и дверь легла
/// бы ровно в разряд этажей. Следующий подъём — на тридцать втором коде,
/// вместе с зеркалом в `roof.wesl`.
pub const STOREY_STRIDE: u32 = 32;

/// Запас **сверх этажей**, в долях этажа: над последним этажом у дома есть
/// перекрытие, плита кровли и парапет, и вместе это около метра.
///
/// Он не рисуется, а **занимает место**, и в этом вся разница. Первая попытка
/// поправить «окна впритык к кровле» карниз просто закрашивала: полоса ложилась
/// внутрь тех же `1.0 - WINDOW_HIGH`, зазор от этого не менялся ни на пиксель, и
/// сверху лишь появлялась лишняя линия. Стена высотой ровно `этажи × 3 м` этого
/// запаса не имеет физически, поэтому его добавляет **рама**: координата этажа
/// растёт до `storeys + PARAPET_CELLS`, а не до `storeys`.
///
/// Целость счёта от этого не страдает — она про то, что **границы этажей**
/// целые, а не про то, где кончается стена: последний этаж по-прежнему
/// заканчивается на целом числе, и на углу дома обе стены заканчиваются
/// одинаково. Платой идут этажи, нарисованные короче на `1/(этажи + 0.15)`:
/// полтора процента у девятиэтажки, у двухэтажного дома заметнее, но там и
/// полметра под карнизом своё место стоят.
pub const PARAPET_CELLS: f32 = 0.15;

/// Разобрать слот материала обратно — код и число этажей. Зеркало
/// `roof.wesl`: там ровно те же две операции, и других мест, где этот слот
/// толкуют, быть не должно.
///
/// Только для тестов, и это не упущение: в самой игре слот **пишут**, а читает
/// его шейдер. Рядом с ним живёт `roof_coords_for_test` — тот же случай.
#[cfg(any(test, feature = "test-support"))]
pub fn unpack_material(slot: f32) -> (u32, f32) {
    let packed = slot.max(0.0).round() as u32;
    (packed % STOREY_STRIDE, (packed / STOREY_STRIDE) as f32)
}

/// Рамка кровли одного дома: длинная ось его контура, код материала
/// (`buildings::material::RoofKind::code` игры) и посев вариаций. `meshing` не
/// знает, что стоит за кодом, — он несёт четыре числа до шейдера.
#[derive(Clone, Copy, Debug)]
pub struct Roof {
    pub axis: Vec2,
    pub material: u32,
    pub seed: f32,
}

impl Roof {
    fn encode(self) -> [f32; 4] {
        [self.axis.x, self.axis.y, self.material as f32, self.seed]
    }
}

/// Раскладка полос проезжей части поперёк ленты, м от её осевой (плюс —
/// влево по ходу пути): узел сетки полос `origin` и границы проезжей части
/// `low..high`. Границы полос лежат в `origin + k · шаг полосы`; шаг один на
/// город, его знает шейдер. Одна раскладка на колею шейдера поверхностей и на
/// линии слоя краски (`roads/paint.rs` игры), поэтому на клине, где раскладка
/// плывёт от узкого сечения к широкому, колея идёт ровно между линиями.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LaneFrame {
    pub origin: f32,
    pub low: f32,
    pub high: f32,
}

impl LaneFrame {
    /// Раскладка на доле `t` пути от `self` к `to` — по ней клин переходит от
    /// узкого сечения к широкому.
    pub fn lerp(self, to: Self, t: f32) -> Self {
        Self {
            origin: self.origin + (to.origin - self.origin) * t,
            low: self.low + (to.low - self.low) * t,
            high: self.high + (to.high - self.high) * t,
        }
    }

    /// Координаты вершины ленты в этой раскладке.
    fn coords(self, across: f32, to_break: f32) -> [f32; 4] {
        [
            across - self.origin,
            to_break,
            self.low - self.origin,
            self.high - self.origin,
        ]
    }
}

/// Вершина линии слоя краски ([`MeshBuilder::push_paint_strip`]): длина улицы
/// в этой точке (по ней идут штрихи, и фаза не рвётся на шве ways), «до
/// разрыва» и видимость — ноль там, где линия рождается из клина.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PaintStation {
    pub along: f32,
    pub to_break: f32,
    pub alpha: f32,
}

/// Разрыв разметки: точка на дороге (перекрёсток, тупик) и полудлина разрыва
/// вдоль неё, м. Точка — мировая: лента проецирует её на свой путь сама,
/// поэтому узел OSM и сглаженная осевая, по которой лента построена, могут
/// расходиться.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Break {
    pub at: Vec2,
    pub reach: f32,
}

/// Где у ленты разрывы разметки.
#[derive(Clone, Copy)]
pub enum RibbonBreaks<'a> {
    /// Торцы ленты, и только они: «до разрыва» — до ближайшего торца.
    Ends,
    /// Заданный список. Торец, которого в списке нет, — стык с продолжением
    /// той же дороги: разметка идёт сквозь него.
    At(&'a [Break]),
}

/// Стык сегментов ленты на изломе.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RibbonJoin {
    /// Сведение по биссектрисе с ограничением `MITER_LIMIT`
    /// (`meshing::ribbon`).
    Miter,
    /// Дуга радиуса в полуширину на внешней стороне поворота — то же, что
    /// `stroke-linejoin: round` у Mapnik, которым нарисован osm-carto.
    Round,
}

/// Торец разомкнутой ленты.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RibbonCap {
    /// Срез ровно по последней точке пути.
    Butt,
    /// Полудиск радиуса в полуширину за последней точкой. Торцы двух дорог в
    /// общем узле перекрываются и сливаются в скруглённый стык — так узлы
    /// выглядят в OSM, где это `stroke-linecap: round`.
    Round,
}

#[derive(Clone, Default)]
pub struct MeshBuilder {
    positions: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
    skipped_polygons: usize,
    /// Локальные координаты ленты — четыре числа на вершину, по которым шейдер
    /// поверхностей в игре (`map::surface`) кладёт фактуру. У ленты без полос —
    /// `[поперёк, до разрыва, полуширина, 0]`: по ним вода кладёт отмель. У
    /// проезжей части с раскладкой полос ([`LaneFrame`]) — `[поперёк от узла
    /// сетки полос, до разрыва, нижняя граница, верхняя граница]`, всё от того
    /// же узла: колея шейдера лежит на той же сетке, что и линии слоя краски
    /// (`roads/paint.rs` игры). «До разрыва» — знаковое расстояние до края
    /// ближайшего разрыва разметки ([`RibbonBreaks`]): по нему гаснет колея у
    /// перекрёстка. У полигонов и прочей не-ленточной геометрии — нули.
    /// Координаты есть только у мешей, собранных через
    /// [`Self::with_surface_coords`]: зданиям, кронам и оверлеям они ни к чему,
    /// а это 16 байт на вершину.
    ///
    /// Слой краски несёт те же координаты со своим смыслом —
    /// `[поперёк от линии, по длине улицы, до разрыва, вид линии]`
    /// ([`Self::push_paint_strip`]).
    ribbon: Option<Vec<[f32; 4]>>,
    /// Раскладка полос для лент, которые лягут дальше — `[у начала, у конца]`
    /// ([`Self::set_lanes`], [`Self::set_lane_taper`]); у ленты постоянной
    /// ширины обе одинаковы, у клина ([`Self::push_taper`]) плывут. `None` —
    /// лента без полос.
    lanes: [Option<LaneFrame>; 2],
    /// Раскладка, плывущая вдоль ленты ([`Self::set_lane_profile`]): пары
    /// «метров от начала пути — раскладка» по возрастанию; пусто — вся лента
    /// в `lanes[0]`.
    lane_profile: Vec<(f32, LaneFrame)>,
    /// Рамка вершины для шейдера зданий (`buildings::material` в игре):
    /// последние два числа всегда `[код материала, посев]`, а первые два
    /// значат разное у кровли и у стены — код и говорит, как их читать.
    ///
    /// * **Кровля** — `[ось x, ось y, …]`, длинная ось дома. Фактура считается
    ///   по мировой координате, повёрнутой в эту ось, а не по развёртке,
    ///   поэтому координаты вершине не нужны, нужна только ось, и она
    ///   одинакова у всех вершин дома.
    /// * **Стена и гаражная лента** — номер ячейки по одной оси и по другой в
    ///   их **собственной** раме ([`WallFrame`]), и вот они у каждой вершины
    ///   свои. У стены это номер панели вдоль основания и этаж вверх по
    ///   подъёму, у ленты — номер бокса вдоль неё и номер ряда поперёк.
    ///   Глобальной сеткой ни то, ни другое не покрыть: сетка, не знающая, где
    ///   кончается стена или лента, режет у края панель, балкон и бокс
    ///   пополам.
    ///
    /// Отсюда и хранение: не аргумент каждого `push_*`, а состояние сборщика
    /// ([`Self::set_roof`] / [`Self::set_wall`]), как код разметки у лент.
    /// Рамки есть только у мешей, собранных через [`Self::with_roof_coords`].
    roof: Option<Vec<[f32; 4]>>,
    /// Чем заполняются рамки кровли у геометрии, которая ляжет дальше
    /// ([`Self::set_roof`] / [`Self::set_wall`]); нули — без фактуры.
    frame: Frame,
    /// Координата вершины внутри своей кроны единичного радиуса — для шейдера
    /// крон (`trees::canopy` в игре), когда кроны слиты в один меш (дальние
    /// ступени зума). У кроны-сущности эта координата и есть позиция вершины в
    /// её собственном меше; в слитом меше позиция уже мировая, и освещению
    /// «шара» нужна координата отдельно. Есть только у мешей, собранных через
    /// [`Self::with_crown_coords`].
    crown: Option<Vec<[f32; 2]>>,
}

impl MeshBuilder {
    /// Сборщик с локальными координатами лент — для слоёв, которые рисует
    /// `qwe::map::surface::SurfaceMaterial`; без них тот материал меш не примет.
    /// Что в координатах — у поля `ribbon`.
    pub fn with_surface_coords() -> Self {
        Self {
            ribbon: Some(Vec::new()),
            ..Self::default()
        }
    }

    /// Сборщик с рамками кровли — для зданиевых слоёв, которые рисует
    /// `qwe::map::buildings::material::RoofMaterial`; без рамок тот материал меш не
    /// примет. Что в рамке — у поля `roof`.
    pub fn with_roof_coords() -> Self {
        Self {
            roof: Some(Vec::new()),
            ..Self::default()
        }
    }

    /// Сборщик с координатами кроны. Геометрия,
    /// положенная в него напрямую, считается нарисованной в пространстве
    /// кроны единичного радиуса — её координата кроны равна позиции: так
    /// строится шаблон дальней кроны. Слитый меш набирается из шаблонов
    /// через [`Self::push_crown`].
    pub fn with_crown_coords() -> Self {
        Self {
            crown: Some(Vec::new()),
            ..Self::default()
        }
    }

    /// Раскладка полос лент, положенных после этого вызова: колея шейдера
    /// улиц лежит только по ней, и проезд без полос её не получает. Без
    /// координат поверхности раскладку некуда записать.
    pub fn set_lanes(&mut self, lanes: Option<LaneFrame>) {
        self.lanes = [lanes; 2];
        self.lane_profile.clear();
    }

    /// Раскладка клина ([`Self::push_taper`]), плывущая от `from` у его
    /// начала к `to` у конца.
    pub fn set_lane_taper(&mut self, from: Option<LaneFrame>, to: Option<LaneFrame>) {
        self.lanes = [from, to];
        self.lane_profile.clear();
    }

    /// Раскладка ленты [`Self::push_ribbon_shaped`], заданная по длине пути:
    /// `profile` — пары «метров от начала — раскладка» по возрастанию, между
    /// ними — по прямой, за крайними — крайние. Так колея половины идёт за
    /// линиями краски через клин слияния (`roads/merges.rs` игры): вершина ленты
    /// встаёт на каждую пару. Пустой профиль — вся лента в `body`.
    pub fn set_lane_profile(&mut self, body: Option<LaneFrame>, profile: Vec<(f32, LaneFrame)>) {
        self.lanes = [body; 2];
        self.lane_profile = profile;
    }

    /// Раскладка в `along` метрах от начала пути ленты.
    fn lanes_at(&self, along: f32) -> Option<LaneFrame> {
        let profile = &self.lane_profile;
        let (Some(first), Some(last)) = (profile.first(), profile.last()) else {
            return self.lanes[0];
        };
        if along <= first.0 {
            return Some(first.1);
        }
        if along >= last.0 {
            return Some(last.1);
        }
        let index = profile.partition_point(|&(at, _)| at <= along);
        let (from, to) = (profile[index - 1], profile[index]);
        let span = to.0 - from.0;
        let t = if span > 0.0 {
            (along - from.0) / span
        } else {
            1.0
        };
        Some(from.1.lerp(to.1, t))
    }

    /// Кровля, которой принадлежит геометрия после этого вызова; `None` —
    /// кайма, оборудование: всё, чему фактуры не полагается вовсе. Стена и
    /// гаражная лента сюда не ходят, у них [`Self::set_wall`].
    pub fn set_roof(&mut self, roof: Option<Roof>) {
        self.frame = Frame::Same(roof.map_or(NO_ROOF, Roof::encode));
    }

    /// Геометрия после этого вызова — оборудование кровли ([`CLUTTER`]): без
    /// фактуры, и дальние ступени зума прячут её в шейдере.
    pub fn set_clutter(&mut self) {
        self.frame = Frame::Same(CLUTTER);
    }

    /// Грань со своими ячейками (стена, гаражная лента), которой принадлежит
    /// геометрия после этого вызова: в отличие от кровли, рамка тут считается
    /// **у каждой вершины** по её месту в грани. `None` — рама вырождена,
    /// геометрия уходит без фактуры.
    pub fn set_wall(&mut self, wall: Option<WallFrame>) {
        self.frame = match wall {
            Some(wall) => Frame::Wall(wall),
            None => Frame::Same(NO_ROOF),
        };
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Накопленные треугольники в плоскости карты — тому, кто спрашивает, что
    /// слой уже кроет (`roads::paint::PaintGround`: асфальт под зеброй и
    /// стоп-линией).
    pub fn triangles(&self) -> impl Iterator<Item = [Vec2; 3]> + '_ {
        self.indices.chunks_exact(3).map(|triangle| {
            [0, 1, 2].map(|at| {
                let [x, y, _] = self.positions[triangle[at] as usize];
                Vec2::new(x, y)
            })
        })
    }

    /// Те же треугольники с цветом первой вершины — тестам, которым важно,
    /// **чем** точка накрыта: штриховка перекрытий пинов чередует цвета полос,
    /// и по одним позициям полосы не отличить от сплошной заливки.
    #[cfg(any(test, feature = "test-support"))]
    pub fn colored_triangles_for_test(&self) -> impl Iterator<Item = ([Vec2; 3], LinearRgba)> + '_ {
        self.indices.chunks_exact(3).map(|triangle| {
            let points = [0, 1, 2].map(|at| {
                let [x, y, _] = self.positions[triangle[at] as usize];
                Vec2::new(x, y)
            });
            let [r, g, b, a] = self.colors[triangle[0] as usize];
            (points, LinearRgba::new(r, g, b, a))
        })
    }

    /// Ближайшие к точке вершины — не дальше `radius`, ближними первыми, не
    /// больше `limit`; первое поле пары — **квадрат** расстояния (`radius`
    /// линейный, вызов `dev.rs::on_probe_layers` берёт корень). Пробе слоёв:
    /// вершины у точки говорят, где край слоя, когда треугольники точку уже
    /// не накрывают. Координаты слоя — мировые (адаптер сажает его с
    /// тождественным xy), так что точки сравниваются напрямую.
    pub fn nearest_vertices(&self, at: Vec2, radius: f32, limit: usize) -> Vec<(f32, Vec2)> {
        let mut hits: Vec<(f32, Vec2)> = self
            .positions
            .iter()
            .filter_map(|&[x, y, _]| {
                let point = Vec2::new(x, y);
                let d2 = point.distance_squared(at);
                (d2 <= radius * radius).then_some((d2, point))
            })
            .collect();
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        hits.truncate(limit);
        hits
    }

    /// Координаты ленты — тест проверяет по ним, что легло в атрибут.
    #[cfg(any(test, feature = "test-support"))]
    pub fn ribbon_coords_for_test(&self) -> Option<&[[f32; 4]]> {
        self.ribbon.as_deref()
    }

    /// Координаты кроны — тест проверяет по ним, что легло в атрибут.
    #[cfg(any(test, feature = "test-support"))]
    pub fn crown_coords_for_test(&self) -> Option<&[[f32; 2]]> {
        self.crown.as_deref()
    }

    /// Рамки кровли — тест проверяет по ним, что легло в атрибут.
    #[cfg(any(test, feature = "test-support"))]
    pub fn roof_coords_for_test(&self) -> Option<&[[f32; 4]]> {
        self.roof.as_deref()
    }

    fn push_vertex(&mut self, position: Vec2, rgba: [f32; 4], ribbon: [f32; 4]) {
        self.positions.push([position.x, position.y, 0.0]);
        self.colors.push(rgba);
        if let Some(coords) = &mut self.ribbon {
            coords.push(ribbon);
        }
        if let Some(frames) = &mut self.roof {
            frames.push(self.frame.at(position));
        }
        if let Some(local) = &mut self.crown {
            local.push(position.to_array());
        }
    }

    /// Координаты вершины ленты в текущей раскладке полос.
    fn coords(&self, across: f32, to_break: f32, half_width: f32) -> [f32; 4] {
        Self::coords_in(self.lanes[0], across, to_break, half_width)
    }

    fn coords_in(
        lanes: Option<LaneFrame>,
        across: f32,
        to_break: f32,
        half_width: f32,
    ) -> [f32; 4] {
        match lanes {
            Some(frame) => frame.coords(across, to_break),
            None => [across, to_break, half_width, 0.0],
        }
    }

    pub fn skipped_polygons(&self) -> usize {
        self.skipped_polygons
    }

    /// Сколько вершин уже накоплено — тестам, чтобы сравнивать объём
    /// геометрии, не разбирая готовый меш.
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// Накопленные вершины — только для тестов, которым надо проверить, куда
    /// именно легла геометрия (высота проёма арки, например).
    #[cfg(any(test, feature = "test-support"))]
    pub fn positions_for_test(&self) -> &[[f32; 3]] {
        &self.positions
    }

    /// Кроет ли точку хоть один треугольник — тестам, которым важно, что
    /// место закрыто слоем, а не какими вершинами.
    #[cfg(any(test, feature = "test-support"))]
    pub fn covers_for_test(&self, point: Vec2) -> bool {
        self.triangles().any(|[a, b, c]| {
            let sides =
                [(a, b), (b, c), (c, a)].map(|(from, to)| (to - from).perp_dot(point - from));
            sides.iter().all(|&side| side >= 0.0) || sides.iter().all(|&side| side <= 0.0)
        })
    }

    /// Накопленные цвета — тестам мягких краёв: «кайма гаснет» проверяется
    /// альфой на вершине, а по одним позициям её не отличить от ленты, которая
    /// просто шире.
    #[cfg(any(test, feature = "test-support"))]
    pub fn colors_for_test(&self) -> &[[f32; 4]] {
        &self.colors
    }

    /// Накопленные координаты ленты — тестам краски,
    /// которым важен вид линии (код в `w`), а не только где она легла.
    #[cfg(any(test, feature = "test-support"))]
    pub fn ribbon_for_test(&self) -> &[[f32; 4]] {
        self.ribbon.as_deref().unwrap_or(&[])
    }

    /// Полигон с дырками через earcut. Вырожденный/кривой и с не-конечной
    /// вершиной — пропуск со счётчиком, один плохой контур OSM не должен
    /// ронять всю карту.
    pub fn push_polygon(&mut self, outer: &[Vec2], holes: &[Vec<Vec2>], color: LinearRgba) {
        let holes: Vec<(&[Vec2], LinearRgba)> =
            holes.iter().map(|hole| (hole.as_slice(), color)).collect();
        self.push_polygon_graded((outer, color), &holes);
    }

    /// Полигон с дырками, у которого **каждое кольцо своего цвета**: цвет
    /// вершины — цвет её кольца, и между кольцами GPU тянет линейный градиент.
    /// Так кладётся отмель площадной воды
    /// ([`crate::layers::water::mesh_water_areas`]): полоса между
    /// двумя вложенными офсетами берега — внешнее кольцо светлее, дырка
    /// темнее. Треугольник, чьи три вершины легли на одно кольцо, закрашен
    /// ровно — на полосе в полметра это ошибка меньше одной ступени.
    pub fn push_polygon_graded(
        &mut self,
        outer: (&[Vec2], LinearRgba),
        holes: &[(&[Vec2], LinearRgba)],
    ) {
        if outer.0.len() < 3 {
            self.skipped_polygons += 1;
            return;
        }

        let count = outer.0.len() + holes.iter().map(|hole| hole.0.len()).sum::<usize>();
        let mut coordinates: Vec<f64> = Vec::with_capacity(count * 2);
        let mut colors: Vec<[f32; 4]> = Vec::with_capacity(count);
        let mut hole_starts = Vec::with_capacity(holes.len());
        for point in outer.0 {
            coordinates.push(point.x as f64);
            coordinates.push(point.y as f64);
            colors.push(outer.1.to_f32_array());
        }
        for (hole, color) in holes {
            hole_starts.push(coordinates.len() / 2);
            for point in *hole {
                coordinates.push(point.x as f64);
                coordinates.push(point.y as f64);
                colors.push(color.to_f32_array());
            }
        }

        // не-конечная вершина — битая геометрия: earcut на ней либо падает
        // (все x не конечны — `unwrap` в его `linked_list`), либо режет
        // треугольники с NaN и inf; фигура пропускается, как вырожденная
        if coordinates.iter().any(|value| !value.is_finite()) {
            self.skipped_polygons += 1;
            return;
        }
        let Ok(triangles) = earcutr::earcut(&coordinates, &hole_starts, 2) else {
            self.skipped_polygons += 1;
            return;
        };
        if triangles.is_empty() {
            self.skipped_polygons += 1;
            return;
        }

        let base = self.positions.len() as u32;
        for (chunk, rgba) in coordinates.chunks_exact(2).zip(colors) {
            self.push_vertex(Vec2::new(chunk[0] as f32, chunk[1] as f32), rgba, NO_RIBBON);
        }
        self.indices
            .extend(triangles.into_iter().map(|index| base + index as u32));
    }

    /// Уже собранная геометрия, приложенная со сдвигом и масштабом. Силуэт
    /// тени кроны один на вариант и повторяется под тысячами деревьев —
    /// триангулировать его каждый раз заново незачем.
    pub fn push_template(&mut self, template: &MeshBuilder, offset: Vec2, scale: f32) {
        let base = self.positions.len() as u32;
        self.positions
            .extend(template.positions.iter().map(|point| {
                [
                    point[0] * scale + offset.x,
                    point[1] * scale + offset.y,
                    point[2],
                ]
            }));
        self.colors.extend_from_slice(&template.colors);
        if let Some(coords) = &mut self.ribbon {
            match &template.ribbon {
                Some(source) => {
                    coords.extend(source.iter().map(|[across, to_break, half_width, mode]| {
                        [across * scale, to_break * scale, half_width * scale, *mode]
                    }))
                }
                None => coords.extend(std::iter::repeat_n(NO_RIBBON, template.positions.len())),
            }
        }
        if let Some(frames) = &mut self.roof {
            // рамка стены зависит от точки, поэтому считается по уже
            // перенесённой геометрии, а не по образцу
            let frame = self.frame;
            frames.extend(
                self.positions[base as usize..]
                    .iter()
                    .map(|point| frame.at(Vec2::new(point[0], point[1]))),
            );
        }
        if let Some(local) = &mut self.crown {
            // координата кроны — место в образце, до сдвига и масштаба
            local.extend(template.positions.iter().map(|point| [point[0], point[1]]));
        }
        self.indices
            .extend(template.indices.iter().map(|index| base + index));
    }

    /// Шаблон кроны единичного радиуса, приложенный к стволу `at` с радиусом
    /// `radius`, со слотом яркости `brightness`, **запечённым в цвет вершин**:
    /// у кроны-сущности этот множитель лежит в юниформе материала, а у слитого
    /// меша материал один на все кроны. Шейдер умножает цвет вершины на
    /// `brightness` первым же действием, и цвет по треугольнику интерполируется
    /// линейно, так что запекание даёт тот же пиксель.
    ///
    /// Координата кроны берётся из образца, если он её
    /// несёт, иначе — его позиция: образец нарисован в пространстве кроны.
    pub fn push_crown(&mut self, template: &MeshBuilder, at: Vec2, radius: f32, brightness: f32) {
        let base = self.positions.len() as u32;
        self.positions.extend(
            template
                .positions
                .iter()
                .map(|point| [point[0] * radius + at.x, point[1] * radius + at.y, point[2]]),
        );
        self.colors.extend(
            template
                .colors
                .iter()
                .map(|&[r, g, b, a]| [r * brightness, g * brightness, b * brightness, a]),
        );
        if let Some(coords) = &mut self.ribbon {
            coords.extend(std::iter::repeat_n(NO_RIBBON, template.positions.len()));
        }
        if let Some(frames) = &mut self.roof {
            frames.extend(std::iter::repeat_n(NO_ROOF, template.positions.len()));
        }
        if let Some(local) = &mut self.crown {
            match &template.crown {
                Some(source) => local.extend_from_slice(source),
                None => local.extend(template.positions.iter().map(|point| [point[0], point[1]])),
            }
        }
        self.indices
            .extend(template.indices.iter().map(|index| base + index));
    }

    /// Прямоугольник по AABB (для тайловых оверлеев).
    pub fn push_rect(&mut self, min: Vec2, max: Vec2, color: LinearRgba) {
        self.push_quad(
            [
                Vec2::new(min.x, min.y),
                Vec2::new(max.x, min.y),
                Vec2::new(max.x, max.y),
                Vec2::new(min.x, max.y),
            ],
            color,
        );
    }

    pub fn push_quad(&mut self, corners: [Vec2; 4], color: LinearRgba) {
        self.push_quad_gradient(corners, [color; 4]);
    }

    /// **Выпуклый** контур веером из первой вершины.
    ///
    /// [`Self::push_polygon`] умеет любой контур с дырами и потому зовёт
    /// `earcutr`; на десятке вершин это в разы дороже самой укладки, а
    /// вызывается на каждый кузов машины — двадцать две тысячи раз на город.
    /// Выпуклость здесь — обязанность вызывающего: на невыпуклом контуре веер
    /// заедет за его собственный край.
    pub fn push_convex(&mut self, outline: &[Vec2], color: LinearRgba) {
        // не-конечная вершина — битая геометрия: контур пропускается со
        // счётчиком, как `push_polygon` (там его бракует earcut)
        if outline.len() < 3 || outline.iter().any(|point| !point.is_finite()) {
            self.skipped_polygons += 1;
            return;
        }
        let base = self.positions.len() as u32;
        let rgba = color.to_f32_array();
        for &point in outline {
            self.push_vertex(point, rgba, NO_RIBBON);
        }
        for index in 1..outline.len() as u32 - 1 {
            self.indices.extend([base, base + index, base + index + 1]);
        }
    }

    /// Замкнутый веер вокруг `center` с цветом на каждую вершину обода — так
    /// рисуется ломтик купола (`buildings::temples` игры): свет на нём меняется по
    /// окружности, и плоский цвет на ломтик дал бы гранёный купол.
    pub fn push_fan_gradient(
        &mut self,
        center: Vec2,
        center_color: LinearRgba,
        rim: &[(Vec2, LinearRgba)],
    ) {
        if rim.len() < 3 {
            self.skipped_polygons += 1;
            return;
        }
        let base = self.positions.len() as u32;
        self.push_vertex(center, center_color.to_f32_array(), NO_RIBBON);
        for (point, color) in rim {
            self.push_vertex(*point, color.to_f32_array(), NO_RIBBON);
        }
        let count = rim.len() as u32;
        for index in 0..count {
            self.indices
                .extend([base, base + 1 + index, base + 1 + (index + 1) % count]);
        }
    }

    /// Треугольник одного цвета — грань шатра (`buildings::roofs::TentRoof` игры).
    pub fn push_triangle(&mut self, corners: [Vec2; 3], color: LinearRgba) {
        let base = self.positions.len() as u32;
        let rgba = color.to_f32_array();
        for corner in corners {
            self.push_vertex(corner, rgba, NO_RIBBON);
        }
        self.indices.extend([base, base + 1, base + 2]);
    }

    /// Квад с цветом на каждую вершину — для вертикального градиента стен
    /// экструдированных зданий.
    pub fn push_quad_gradient(&mut self, corners: [Vec2; 4], colors: [LinearRgba; 4]) {
        self.push_quad_full(corners, colors, [NO_RIBBON; 4]);
    }

    /// Квад с цветом и координатами ленты на каждую вершину.
    fn push_quad_full(
        &mut self,
        corners: [Vec2; 4],
        colors: [LinearRgba; 4],
        coords: [[f32; 4]; 4],
    ) {
        let base = self.positions.len() as u32;
        for ((corner, color), ribbon) in corners.into_iter().zip(colors).zip(coords) {
            self.push_vertex(corner, color.to_f32_array(), ribbon);
        }
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// Готовые буферы — то, из чего игра складывает `Mesh` движка
    /// (`build_mesh` в её `map/meshing.rs`): позиции, цвета, индексы и те
    /// координаты фактуры, под которые сборщик был заведён.
    pub fn into_buffers(self) -> Buffers {
        let Self {
            positions,
            colors,
            indices,
            ribbon,
            roof,
            crown,
            ..
        } = self;
        Buffers {
            positions,
            colors,
            indices,
            ribbon,
            roof,
            crown,
        }
    }
}

/// Буферы собранного меша — то, что отдаёт [`MeshBuilder::into_buffers`].
#[derive(Debug)]
pub struct Buffers {
    pub positions: Vec<[f32; 3]>,
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    /// Координаты ленты — у сборщика, заведённого с ними
    /// ([`MeshBuilder::with_surface_coords`]).
    pub ribbon: Option<Vec<[f32; 4]>>,
    /// Рамки кровли ([`MeshBuilder::with_roof_coords`]).
    pub roof: Option<Vec<[f32; 4]>>,
    /// Координаты кроны ([`MeshBuilder::with_crown_coords`]).
    pub crown: Option<Vec<[f32; 2]>>,
}

/// Фигура — в меш: внешнее кольцо с дырками. Словарь [`Shape`] знает только
/// точки (`shapes`); кладёт их в меш мешинг.
pub fn push_shape(builder: &mut MeshBuilder, shape: Shape, color: LinearRgba) {
    let mut rings = shape.iter().map(ring_of);
    let Some(outer) = rings.next() else {
        return;
    };
    let holes: Vec<Vec<Vec2>> = rings.collect();
    builder.push_polygon(&outer, &holes, color);
}

#[cfg(test)]
mod tests;
