//! Солнце карты в мире: ползунки секции Sun, их оседание на карту и система,
//! которая ставит солнце в глобаль. Само светило — куда падает тень и сколько
//! метров тени даёт метр высоты — лежит в `qwe_osm::sun` процессной глобалью и
//! читается сборкой мешей (проза о том, кто и когда вправе её читать, — там);
//! здесь только то, чему нужны ресурс, расписание и `settings.toml`.
//!
//! Раньше это были две константы (`SHADOW_DIR` и `SUN_ELEVATION_DEG`), и
//! менять их можно было только пересборкой. Час съёмки, между тем, — главное,
//! что задаёт вид города с воздуха: полуденный снимок с короткими тенями и
//! вечерний с длинными косыми это два разных города. Теперь это ползунки
//! секции Sun.
//!
//! # Ползунок и карта — разные солнца
//!
//! [`SunStyle`] — то, что стоит на ползунке; [`SunOnMap`] — то, которым карта
//! **уже собрана**, и именно его видит глобаль. Между ними [`settle_sun`]:
//! пересборка по одному делению ползунка стоит сотню миллисекунд на зданиях
//! плюс полтора десятка тысяч деревьев, а делений на шкале семь десятков, так
//! что протяжка через всю шкалу без задержки — это десяток секунд замороженных
//! кадров и столько же перезаписей `settings.toml`. Тот же довод и то же
//! лекарство, что у `camera::track_camera_view`.

use bevy::prelude::*;
use bevy::settings::{ReflectSettingsGroup, SettingsGroup};
use qwe_osm::sun;

pub use qwe_osm::sun::{SUN_AZIMUTH_DEFAULT, SUN_ELEVATION_DEFAULT};

pub const SUN_AZIMUTH_MIN: f32 = 0.0;
/// Верх шкалы — не 360: это то же солнце, что и на нуле, а ползунок с
/// одинаковыми концами даёт 73 положения на 72 направления и залипание вместо
/// оборота через ноль.
pub const SUN_AZIMUTH_MAX: f32 = 355.0;
pub const SUN_AZIMUTH_STEP: f32 = 5.0;
/// Минимум не нулевой: на пяти градусах котангенс уходит за десяток, и тень
/// всякого дома накрывает полквартала.
pub const SUN_ELEVATION_MIN: f32 = 15.0;
pub const SUN_ELEVATION_MAX: f32 = 80.0;
pub const SUN_ELEVATION_STEP: f32 = 1.0;

// Умолчание каждого ползунка — внутри его же диапазона.
const _: () = {
    assert!(SUN_AZIMUTH_DEFAULT >= SUN_AZIMUTH_MIN && SUN_AZIMUTH_DEFAULT <= SUN_AZIMUTH_MAX);
    assert!(
        SUN_ELEVATION_DEFAULT >= SUN_ELEVATION_MIN && SUN_ELEVATION_DEFAULT <= SUN_ELEVATION_MAX
    );
};

/// Сколько покоя нужно ползунку, чтобы солнце доехало до карты, с реального
/// времени: меньше четверти секунды — и внутри протяжки всё равно набегают
/// пересборки, больше полусекунды — и отпущенный ползунок ощутимо «думает».
const SUN_SETTLE: f32 = 0.35;

/// Час съёмки: азимут и высота солнца, градусы. Ползунки секции Sun,
/// сохраняются между запусками; правка пересобирает всё, что освещено, —
/// зданиевые слои с тенями, кроны, машины, вагоны, ограды, промзону, дорожные
/// слои (в них запечена тень моста) и юниформ материала кровель.
#[derive(Resource, Reflect, SettingsGroup, Clone, Copy, PartialEq, Debug)]
#[reflect(Resource, SettingsGroup, Default)]
#[settings_group(group = "sun")]
pub struct SunStyle {
    /// Откуда светит, градусы по часовой стрелке от севера. Дефолтные 300°
    /// (запад-северо-запад) дают тень вправо-вниз под 30° — ровно прежнюю
    /// константу `SHADOW_DIR`: свет из верхнего левого угла, как рисуют тени
    /// картографы.
    pub azimuth: f32,
    /// Высота над горизонтом, градусы. 59° — полдень середины лета на широте
    /// Тулы, тот час, когда город и снимают с воздуха.
    pub elevation: f32,
}

impl Default for SunStyle {
    fn default() -> Self {
        Self {
            azimuth: SUN_AZIMUTH_DEFAULT,
            elevation: SUN_ELEVATION_DEFAULT,
        }
    }
}

impl SunStyle {
    /// Азимут, приведённый к обороту: 400° это 40°, −30° это 330°.
    pub fn azimuth(&self) -> f32 {
        if self.azimuth.is_finite() {
            self.azimuth.rem_euclid(360.0)
        } else {
            SUN_AZIMUTH_DEFAULT
        }
    }

    /// Высота, зажатая в диапазон ползунка.
    ///
    /// Зажимает **чтение**, а не ползунок, — по тому же поводу, что и
    /// `PolymeshDebug::radius()`: настройка персистится, и в `settings.toml`
    /// значение может прийти откуда угодно — из записи по BRP, из правки
    /// файла руками, из версии, где границы шкалы стояли другие. Ноль здесь
    /// даёт бесконечный котангенс, то есть NaN-геометрию в `earcutr` и
    /// `i_overlay`, отрицательная высота — тень в сторону солнца, а 90 —
    /// нулевой свип.
    pub fn elevation(&self) -> f32 {
        if self.elevation.is_finite() {
            self.elevation.clamp(SUN_ELEVATION_MIN, SUN_ELEVATION_MAX)
        } else {
            SUN_ELEVATION_DEFAULT
        }
    }
}

/// Солнце, которым карта **собрана**: ползунок оседает в него через
/// [`SUN_SETTLE`] покоя, и уже его правка запускает пересборки
/// (`retuned::<SunOnMap>` в `map/mod.rs`) и запись настроек.
#[derive(Resource, Reflect, Clone, Copy, PartialEq, Debug, Default)]
#[reflect(Resource, Default)]
pub struct SunOnMap(pub SunStyle);

/// Стартовое солнце: настройки лежат на `SunStyle` ещё до первого расписания,
/// и карта обязана собраться с ними, а не с компайл-таймовым дефолтом.
/// `set_if_neq` — чтобы дефолтный запуск не считался правкой солнца.
pub fn seed_sun(sun: Res<SunStyle>, mut on_map: ResMut<SunOnMap>) {
    on_map.set_if_neq(SunOnMap(*sun));
}

/// Оседание ползунка: солнце доезжает до карты, когда его перестали крутить.
pub fn settle_sun(
    sun: Res<SunStyle>,
    mut on_map: ResMut<SunOnMap>,
    time: Res<Time<Real>>,
    mut idle: Local<f32>,
) {
    if on_map.0 == *sun {
        *idle = 0.0;
        return;
    }
    if sun.is_changed() {
        *idle = 0.0;
        return;
    }
    *idle += time.delta_secs();
    if *idle >= SUN_SETTLE {
        on_map.0 = *sun;
    }
}

/// Ресурс — в глобаль. Единственная система, которая её пишет.
pub fn apply_sun(sun: Res<SunOnMap>) {
    apply_sun_style(sun.0);
}

/// Солнце — в глобаль **без мира**: офлайн-инструментам
/// (`examples/bench/map_meshing`), у которых нет ни приложения, ни расписания,
/// а тени они собирают теми же билдерами, что игра.
///
/// Без этого вызова свип теней меряется при компайл-таймовом дефолте статиков —
/// численно том же [`SunStyle::default`], но нигде не заявленном: прогон молча
/// зависел бы от того, что в нём не написано.
pub fn apply_sun_style(sun: SunStyle) {
    sun::set_sun(sun.azimuth(), sun.elevation());
}

#[cfg(test)]
mod tests {
    use super::*;
    use qwe_osm::sun::{shadow_length_scale, sun_at};

    /// Ползунок доезжает до карты не сразу: пока его крутят, `SunOnMap` стоит
    /// на месте, и ни одна пересборка не заказана.
    #[test]
    fn the_slider_settles_into_the_map_only_after_a_pause() {
        let mut app = App::new();
        app.init_resource::<SunStyle>()
            .init_resource::<SunOnMap>()
            .init_resource::<Time<Real>>()
            .add_systems(Update, settle_sun);
        app.update();

        // деление ползунка
        app.world_mut().resource_mut::<SunStyle>().elevation = 20.0;
        app.update();
        assert_eq!(
            app.world().resource::<SunOnMap>().0.elevation,
            SUN_ELEVATION_DEFAULT
        );

        // ещё не досчитали
        let step = std::time::Duration::from_secs_f32(SUN_SETTLE / 2.0);
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(step);
        app.update();
        assert_eq!(
            app.world().resource::<SunOnMap>().0.elevation,
            SUN_ELEVATION_DEFAULT
        );

        // ползунок отпущен и покой набрался
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(step);
        app.update();
        assert_eq!(app.world().resource::<SunOnMap>().0.elevation, 20.0);
    }

    /// Высота вне шкалы приходит из `settings.toml` и по BRP; котангенс от
    /// нуля — бесконечность, а дальше NaN-геометрия в триангуляции.
    #[test]
    fn an_out_of_range_elevation_is_clamped_on_read() {
        let broken = SunStyle {
            azimuth: 400.0,
            elevation: 0.0,
        };
        assert_eq!(broken.elevation(), SUN_ELEVATION_MIN);
        assert_eq!(broken.azimuth(), 40.0);

        let nan = SunStyle {
            azimuth: f32::NAN,
            elevation: f32::NAN,
        };
        assert_eq!(nan.elevation(), SUN_ELEVATION_DEFAULT);
        assert_eq!(nan.azimuth(), SUN_AZIMUTH_DEFAULT);

        let _sun = sun_at(0.0, broken.elevation());
        assert!(shadow_length_scale().is_finite());
    }
}
