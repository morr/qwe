//! Ручки формы дорог — того, что двигает геометрию, а не краску: ширина
//! полосы, длина клина между сечениями, допуск оси, зазор разделительной и
//! радиус скругления бордюра. Сами числа — данные модели ([`RoadShape`],
//! `qwe_osm::model`), их читают разбор и рисование; здесь — ресурс ползунков и
//! то, как его значения доезжают до карты.
//!
//! Свой ресурс, а не поля [`RoadStyle`]: три цены
//! пересборки — три ресурса. `RoadPaintStyle` — юниформы, протяжка не стоит
//! ничего; `RoadStyle` — тумблеры слоёв, одна пересборка на клик; здесь —
//! ползунки, у которых каждое деление пересобирало бы оси, пары, узлы и ряд
//! машин всего города. Поэтому карта следует не за ручками
//! ([`RoadShapeKnobs`]), а за [`RoadShapeOnMap`] — копией, которая доезжает
//! до карты после паузы ([`settle_road_shape`]), тем же приёмом, что
//! `SunStyle` → `SunOnMap`.
//!
//! **Ширина полосы — особая**: её читает разбор (`qwe_osm::network::sections` —
//! ширина дороги из сечения, а по ширине двигаются дома, дворы и стоянки), так
//! что её смена — перезагрузка мира, как смена города или навтайла
//! (`city::reload_world`). Разбор получает её **аргументом**
//! (`qwe_osm::model::ParseKnobs`), а карта хранит снимок (`MapData::knobs`).
//! Краска, траектории и колея асфальта читают процессную глобаль
//! ([`lane_width`]), по той же причине, что солнце: протянуть параметр через
//! чистые функции краски — пять интерфейсов ради одного числа. Глобаль пишется
//! на входе в мир из снимка ([`adopt_lane_width`]) — мир целиком собран с
//! одной шириной полосы.

use std::sync::atomic::{AtomicU32, Ordering};

use bevy::prelude::*;
use bevy::settings::{ReflectSettingsGroup, SettingsGroup};

use super::node_paint::CrossingMode;
use crate::map::WorldMap;
use qwe_osm::meshing::{RibbonCap, RibbonJoin};
use qwe_osm::model::{LANE_WIDTH_DEFAULT, LANE_WIDTH_MAX, LANE_WIDTH_MIN, RoadShape};

/// Сколько ползунок должен простоять, чтобы форма доехала до карты, с.
const SHAPE_SETTLE: f32 = 0.35;

/// Ручки формы дорог; панель Roads и BRP, сохраняются между запусками. Пять
/// полей — те же, что у [`RoadShape`]: это он с ролями ресурса настроек, в
/// него ручки и превращаются. Значения вне шкалы (старый `settings.toml`,
/// BRP) обрезаются уже там, на чтении.
#[derive(Resource, Reflect, SettingsGroup, Clone, Copy, PartialEq, Debug)]
#[reflect(Resource, SettingsGroup, Default)]
#[settings_group(group = "road_shape")]
pub struct RoadShapeKnobs {
    pub lane_width: f32,
    pub taper: f32,
    pub curve_tolerance: f32,
    pub median_gap: f32,
    pub corner_radius: f32,
}

impl Default for RoadShapeKnobs {
    fn default() -> Self {
        RoadShape::default().into()
    }
}

impl From<RoadShapeKnobs> for RoadShape {
    fn from(knobs: RoadShapeKnobs) -> Self {
        Self {
            lane_width: knobs.lane_width,
            taper: knobs.taper,
            curve_tolerance: knobs.curve_tolerance,
            median_gap: knobs.median_gap,
            corner_radius: knobs.corner_radius,
        }
    }
}

impl From<RoadShape> for RoadShapeKnobs {
    fn from(shape: RoadShape) -> Self {
        Self {
            lane_width: shape.lane_width,
            taper: shape.taper,
            curve_tolerance: shape.curve_tolerance,
            median_gap: shape.median_gap,
            corner_radius: shape.corner_radius,
        }
    }
}

/// Форма, с которой карта **уже собрана**: осевшие ручки, за ними следуют
/// пересборки дорог и машин (`rebuilds_on`), а не за ползунком. Данные для
/// сборки — [`Self::shape`].
#[derive(Resource, Reflect, Clone, Copy, PartialEq, Debug, Default)]
#[reflect(Resource, Default)]
pub struct RoadShapeOnMap(pub RoadShapeKnobs);

impl RoadShapeOnMap {
    /// Осевшие ручки данными модели — со значениями, обрезанными по шкале.
    pub fn shape(&self) -> RoadShape {
        self.0.into()
    }
}

/// Стартовая форма: настройки лежат на ручках ещё до первого расписания, но
/// посев идёт в `Startup` — позже первого входа в `Loading` (тот — в стартовом
/// `StateTransition`). С сохранённой формой сходятся разбор (ширина полосы —
/// с самих ручек, `loading::ParseInputs`), машины и индекс пробы (их вход в
/// мир сверяет форму); дорожные слои холодного входа поток мешит под формой
/// по умолчанию, и пересборка их не догоняет: `retuned` первым прогоном
/// молчит.
pub fn seed_road_shape(knobs: Res<RoadShapeKnobs>, mut on_map: ResMut<RoadShapeOnMap>) {
    on_map.set_if_neq(RoadShapeOnMap(*knobs));
}

/// Оседание ползунка: форма доезжает до карты, когда его перестали тянуть.
pub fn settle_road_shape(
    knobs: Res<RoadShapeKnobs>,
    mut on_map: ResMut<RoadShapeOnMap>,
    time: Res<Time<Real>>,
    mut idle: Local<f32>,
) {
    if settled(&on_map.0, &knobs) {
        *idle = 0.0;
        return;
    }
    if knobs.is_changed() {
        *idle = 0.0;
    } else {
        *idle += time.delta_secs();
    }
    if *idle >= SHAPE_SETTLE {
        on_map.0 = *knobs;
    }
}

/// Ручки равны — в том числе не-число с теми же битами: `NaN != NaN`, и ручка
/// с `nan` из `settings.toml` не оседала бы никогда — копия на карте
/// перезаписывалась бы каждый кадр, заказывая пересборку слоёв.
fn settled(on_map: &RoadShapeKnobs, knobs: &RoadShapeKnobs) -> bool {
    let same = |a: f32, b: f32| a == b || a.to_bits() == b.to_bits();
    same(on_map.lane_width, knobs.lane_width)
        && same(on_map.taper, knobs.taper)
        && same(on_map.curve_tolerance, knobs.curve_tolerance)
        && same(on_map.median_gap, knobs.median_gap)
        && same(on_map.corner_radius, knobs.corner_radius)
}

/// Ширина полосы, с которой разобран текущий мир, в битах `f32`.
static LANE_WIDTH_BITS: AtomicU32 = AtomicU32::new(LANE_WIDTH_DEFAULT.to_bits());

/// Ширина полосы улицы, м — та, с которой разобран мир.
pub fn lane_width() -> f32 {
    f32::from_bits(LANE_WIDTH_BITS.load(Ordering::Relaxed))
}

/// Записать ширину полосы для краски. Игра пишет её на входе в мир из снимка
/// разбора ([`adopt_lane_width`]), витрина — перед разбором окон: мир красится
/// той шириной, с которой разобран.
pub fn set_lane_width(width: f32) {
    LANE_WIDTH_BITS.store(
        width.clamp(LANE_WIDTH_MIN, LANE_WIDTH_MAX).to_bits(),
        Ordering::Relaxed,
    );
}

/// Глобаль краски — из ширины, с которой разобрана карта (`MapData::knobs`).
/// На входе в мир, раньше его сборки и перенастройки материалов: краска,
/// траектории и колея асфальта ложатся по той же сетке полос, по которой
/// разбор вывел ширину дорог, даже если ручку тронули, пока мир грузился.
pub fn adopt_lane_width(map: Res<WorldMap>) {
    set_lane_width(map.knobs.shape.lane_width());
}

/// Чем закрыт излом ленты дороги.
#[derive(Reflect, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RoadJoin {
    /// Статус-кво до сглаживания: свой квад на сегмент, оба конца продлены на
    /// полуширины. Оставлен, чтобы можно было сравнить с прежней картинкой.
    Square,
    /// Сведение по биссектрисе с ограничением длины стыка.
    Miter,
    /// Дуга на внешней стороне излома + полудиск на торце — вид osm-carto.
    #[default]
    Round,
}

impl RoadJoin {
    pub const ALL: [Self; 3] = [Self::Square, Self::Miter, Self::Round];

    pub fn label(self) -> &'static str {
        match self {
            Self::Square => "Square",
            Self::Miter => "Miter",
            Self::Round => "Round",
        }
    }

    /// Излом и торец ленты `MeshBuilder`. `None` — `Square`: ленты у него нет
    /// вовсе, это `push_polyline` с продлёнными торцами. Одна таблица на всех,
    /// кто кладёт ленту дороги ([`super::push_ribbon`], [`ROAD_RIBBON`]) —
    /// разойдясь, они дали бы двум слоям одной улицы разные торцы.
    pub(super) const fn ribbon_shape(self) -> Option<(RibbonJoin, RibbonCap)> {
        match self {
            Self::Square => None,
            Self::Miter => Some((RibbonJoin::Miter, RibbonCap::Butt)),
            Self::Round => Some((RibbonJoin::Round, RibbonCap::Round)),
        }
    }
}

/// Стык и торец дорожной ленты. Выбора больше нет: углы и стыки узлов строит
/// полигон узла (`roads/corners.rs`), и `Square` держали только для сравнения
/// со старой картинкой. Сам [`RoadJoin`] остаётся ручкой полосы посадки
/// аллей (`TreeRowStyle`).
pub const ROAD_JOIN: RoadJoin = RoadJoin::Round;

/// [`ROAD_JOIN`] как излом и торец ленты `MeshBuilder`, развёрнутый на
/// компиляции: у дорожной ленты стык всегда лента, и ветки «`Square` — это
/// `push_polyline`» у заливки проезжей части нет.
pub(super) const ROAD_RIBBON: (RibbonJoin, RibbonCap) = match ROAD_JOIN.ribbon_shape() {
    Some(shape) => shape,
    None => panic!("ROAD_JOIN is not a ribbon join"),
};

/// Тумблеры дорожных слоёв; переключаются панелью (секции Roads и Road paint)
/// и BRP, сохраняются в настройках между запусками. Правка пересобирает
/// дорожные слои ([`super::rebuild_roads`]).
///
/// Прежние `join`, `smoothing` и `casing` ушли: стык строит полигон узла,
/// сглаживание стало допуском в метрах ([`RoadShape::curve_tolerance`]), а
/// тёмный кант — картографический приём, который с бордюром и тротуаром не
/// нужен. Их ключи в `settings.toml` с другой ветки читаются и молча
/// пропускаются: `bevy_settings` применяет только поля, которые у типа есть.
#[derive(Resource, Reflect, SettingsGroup, Clone, Copy, PartialEq, Debug)]
#[reflect(Resource, SettingsGroup, Default)]
#[settings_group(group = "roads")]
pub struct RoadStyle {
    /// Серая полоса тротуара вдоль улиц (не проездов) отдельным слоем под
    /// всеми лентами.
    pub sidewalks: bool,
    /// Разметка полос на проезжей части улиц — линия на каждой границе полос,
    /// с разрывами на перекрёстках; слой краски (`roads/paint.rs`). Колея
    /// асфальта от неё не зависит — у неё своя ручка (`RoadPaintStyle`).
    pub markings: bool,
    /// Зебры на плечах узлов и на переходах (`roads/node_paint.rs`).
    pub crossings: CrossingMode,
    /// Стоп-линии на плечах, что уступают, и у регулируемых переходов.
    pub stop_lines: bool,
    /// Стрелки на полосах подходов к узлу (`roads/turns.rs`).
    pub arrows: bool,
}

impl Default for RoadStyle {
    fn default() -> Self {
        Self {
            sidewalks: true,
            markings: true,
            crossings: CrossingMode::default(),
            stop_lines: true,
            arrows: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::knob::AddKnobsExt;

    /// Ползунок доезжает до карты не сразу: пока его тянут, `RoadShapeOnMap`
    /// стоит на месте, и пересборка не заказана.
    #[test]
    fn the_slider_settles_into_the_map_only_after_a_pause() {
        let mut app = App::new();
        app.init_resource::<RoadShapeKnobs>()
            .init_resource::<RoadShapeOnMap>()
            .init_resource::<Time<Real>>()
            .add_systems(Update, settle_road_shape);
        app.update();
        app.world_mut().resource_mut::<RoadShapeKnobs>().taper = 15.0;
        app.update();
        assert_eq!(app.world().resource::<RoadShapeOnMap>().0.taper, 10.0);
        let step = std::time::Duration::from_secs_f32(SHAPE_SETTLE / 2.0);
        for _ in 0..3 {
            app.world_mut()
                .resource_mut::<Time<Real>>()
                .advance_by(step);
            app.update();
        }
        assert_eq!(app.world().resource::<RoadShapeOnMap>().0.taper, 15.0);
    }

    /// Посев в `Startup` — не поворот ручки. Условие пересборки (`retuned`)
    /// первым прогоном видит ресурс добавленным и молчит, дальше изменение
    /// старше его прошлого прогона: дорожные слои холодного входа пересборка
    /// не догоняет, даже когда ручки восстановлены не по умолчанию. Пин
    /// статус-кво.
    #[test]
    fn the_seed_is_never_a_retune() {
        #[derive(Resource, Default)]
        struct Fired(usize);

        let mut app = App::new();
        app.init_resource::<RoadShapeKnobs>()
            .init_resource::<RoadShapeOnMap>()
            .init_resource::<Fired>()
            .add_systems(Startup, seed_road_shape)
            .add_systems(
                Update,
                (|mut fired: ResMut<Fired>| fired.0 += 1)
                    .run_if(crate::prefs::retuned::<RoadShapeOnMap>),
            );
        // ручки отличны от копии — как после восстановления из файла
        app.world_mut().resource_mut::<RoadShapeKnobs>().taper = 15.0;

        for _ in 0..3 {
            app.update();
        }

        assert_eq!(
            app.world().resource::<RoadShapeOnMap>().0.taper,
            15.0,
            "посев доехал в `Startup`"
        );
        assert_eq!(
            app.world().resource::<Fired>().0,
            0,
            "посев не заказывает пересборку ни в одном кадре"
        );

        // контроль: настоящее изменение копии условие ловит
        app.world_mut().resource_mut::<RoadShapeOnMap>().0.taper = 12.0;
        app.update();
        assert_eq!(app.world().resource::<Fired>().0, 1);
    }

    /// Ручка-не-число (`nan` из `settings.toml`) оседает, как любая другая:
    /// копия на карте — те же биты, и ни один кадр после первого не заказывает
    /// пересборку. До правки `NaN != NaN` перезаписывал копию каждый кадр.
    #[test]
    fn a_knob_that_is_not_a_number_settles_too() {
        #[derive(Resource, Default)]
        struct Fired(usize);

        let mut app = App::new();
        app.init_resource::<RoadShapeKnobs>()
            .init_resource::<RoadShapeOnMap>()
            .init_resource::<Time<Real>>()
            .init_resource::<Fired>()
            .add_systems(Update, settle_road_shape)
            .add_systems(
                Update,
                (|mut fired: ResMut<Fired>| fired.0 += 1)
                    .run_if(crate::prefs::retuned::<RoadShapeOnMap>),
            );
        // ручка и её копия на карте — одно и то же не-число, как после посева
        let knobs = RoadShapeKnobs {
            lane_width: f32::NAN,
            ..Default::default()
        };
        app.world_mut().insert_resource(knobs);
        app.world_mut().insert_resource(RoadShapeOnMap(knobs));
        app.update();

        let step = std::time::Duration::from_secs_f32(SHAPE_SETTLE * 2.0);
        for _ in 0..4 {
            app.world_mut()
                .resource_mut::<Time<Real>>()
                .advance_by(step);
            app.update();
        }
        assert_eq!(
            app.world().resource::<Fired>().0,
            0,
            "форма на карте не перезаписывается ни в одном кадре после первого"
        );
    }

    /// Первый показ панели — не писатель ручек: подписи и бегунки набор
    /// ручек (`ui/knob.rs::add_knobs`) только читает из ресурса, так что
    /// восстановленные не по умолчанию ручки
    /// после первого кадра не читаются как поворот — и не зажигают через
    /// `settle_road_shape` пересборку, которая скрыла бы дефект слоёв
    /// холодного входа. Живьём то же: с `taper = 15` в файле строк
    /// `road meshing:` на старте две, обе из потока загрузки (пересборка
    /// печатает свою). Пин статус-кво.
    #[test]
    fn the_first_show_of_the_knobs_is_no_retune() {
        #[derive(Resource, Default)]
        struct Fired(usize);

        let mut app = App::new();
        app.add_knobs::<RoadShapeKnobs>()
            .init_resource::<RoadShapeKnobs>()
            .init_resource::<Fired>()
            .add_systems(
                Update,
                (|mut fired: ResMut<Fired>| fired.0 += 1)
                    .run_if(crate::prefs::retuned::<RoadShapeKnobs>),
            );
        // ручки отличны от умолчания — как после восстановления из файла
        app.world_mut().resource_mut::<RoadShapeKnobs>().taper = 15.0;

        for _ in 0..3 {
            app.update();
        }
        assert_eq!(
            app.world().resource::<Fired>().0,
            0,
            "ни один кадр после первого не читает ручки как повёрнутые"
        );
        assert_eq!(app.world().resource::<RoadShapeKnobs>().taper, 15.0);

        // контроль: настоящий поворот условие ловит
        app.world_mut().resource_mut::<RoadShapeKnobs>().taper = 12.0;
        app.update();
        assert_eq!(app.world().resource::<Fired>().0, 1);
    }
}
