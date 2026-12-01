//! Солнце карты: азимут и высота над горизонтом — одна пара чисел, которой
//! отвечает всё, что на карте освещено или отбрасывает тень.
//!
//! Час съёмки — главное, что задаёт вид города с воздуха: полуденный снимок с
//! короткими тенями и вечерний с длинными косыми — это два разных города.
//! Ползунки секции Sun и их оседание на карту — у игры (`map/sun.rs` у неё);
//! здесь — само светило: процессная глобаль, которую читает сборка мешей.
//!
//! **Читается глобалью, а не аргументом**: направление света нужно тону грани
//! ([`shade_by_light`]), свипу теней ([`crate::shadow`]), коробкам на
//! кровле, машинам — всё это чистые функции глубоко внутри сборки мешей, и
//! протаскивать пару чисел через каждую значило бы переписать полдюжины
//! сигнатур. Глобаль — и то, что позволяет сборке идти в потоке загрузки, где
//! ECS нет вовсе.
//!
//! # Что лежит в глобали
//!
//! Не градусы, а уже посчитанные вектор тени и котангенс высоты. Чтение идёт
//! на всякое видимое ребро и всякую точку кольца тени — сотни тысяч раз за
//! сборку слоя, — а `sin`/`cos` из-под атомика компилятор из цикла не
//! выносит: атомик не подлежит CSE, и тригонометрия считалась бы на каждый
//! вызов заново. Поэтому её считает один раз [`set_sun`], а чтение остаётся
//! тем дешёвым `load`, каким его и описывает эта строка.
//!
//! # Кто пишет глобаль и кто вправе её читать
//!
//! Пишет игра — одной системой (`apply_sun` в её `map/sun.rs`; вне приложения
//! — `apply_sun_style`, которым офлайн-бенч ставит солнце без мира и
//! расписания), и запускается она дважды: разово в `Startup` после посева и
//! до сборки материала кровель, который печёт свет в юниформ на всю жизнь
//! процесса, а дальше каждый кадр в `PreUpdate`. Запись идёт безусловно, и
//! держится всё на порядке внутри кадра. Отсюда предел, который надо знать,
//! добавляя читателя:
//!
//! - читать солнце можно **на главном потоке — в `Startup` после посева и
//!   дальше между `PreUpdate` и концом `Update`**: там сидят и разовая сборка
//!   материалов (`Startup`), и сборка мира на входе в состояние
//!   (`StateTransition`), и пересборки слоёв (`Update`);
//! - читатель в `PostUpdate`, в рендер-мире или в фоновом потоке (загрузка
//!   OSM солнце не читает — и не должна начать) увидит четыре независимых
//!   атомика в произвольной стадии обновления, то есть направление от одного
//!   солнца с длиной от другого. Такому читателю полагается ресурс `SunOnMap`
//!   игры, а не эти функции.

use std::sync::atomic::{AtomicU32, Ordering};

use bevy_color::{Mix, Srgba};
use glam::Vec2;

/// Азимут по умолчанию, градусы по часовой стрелке от севера: 300° дают тень
/// вправо-вниз под 30° — прежнюю константу `SHADOW_DIR`: свет из верхнего
/// левого угла, как рисуют тени картографы. Диапазон и шаг ползунка — у игры:
/// они про панель, а не про свет.
pub const SUN_AZIMUTH_DEFAULT: f32 = 300.0;

/// Высота по умолчанию, градусы: полдень середины лета на широте Тулы, тот
/// час, когда город и снимают с воздуха. Все длины теней на карте
/// калибровались под это солнце — поэтому оно же и делитель [`sun_stretch`].
pub const SUN_ELEVATION_DEFAULT: f32 = 59.0;

/// Тень дефолтного солнца (300° / 59°), посчитанная заранее: статики
/// инициализируются в компайл-тайме, а `sin`/`cos`/`tan` в `const fn` нет.
/// Что эти числа — ровно формула от [`SUN_AZIMUTH_DEFAULT`] и
/// [`SUN_ELEVATION_DEFAULT`], пинует `the_precomputed_default_is_the_formula`.
const DEFAULT_SHADOW_DIR: Vec2 = Vec2::new(0.866_025_4, -0.5);

/// `cot 59°` — метров тени на метр высоты при дефолтном солнце.
const DEFAULT_SHADOW_PER_METER: f32 = 0.600_860_6;

/// Готовые числа, а не градусы, — см. «Что лежит в глобали».
static SHADOW_X: AtomicU32 = AtomicU32::new(DEFAULT_SHADOW_DIR.x.to_bits());
static SHADOW_Y: AtomicU32 = AtomicU32::new(DEFAULT_SHADOW_DIR.y.to_bits());
static SHADOW_PER_METER: AtomicU32 = AtomicU32::new(DEFAULT_SHADOW_PER_METER.to_bits());
static SHADOW_STRETCH: AtomicU32 = AtomicU32::new(1.0f32.to_bits());

fn load(cell: &AtomicU32) -> f32 {
    f32::from_bits(cell.load(Ordering::Relaxed))
}

/// Куда падает тень в плане, единичный вектор. Азимут отсчитывается как на
/// компасе — от севера по часовой стрелке, — и тень падает **от** солнца:
/// солнце на юго-востоке (135°) кладёт тень на северо-запад.
pub fn shadow_dir() -> Vec2 {
    Vec2::new(load(&SHADOW_X), load(&SHADOW_Y))
}

/// Направление **на солнце** в плане — то, к чему повёрнута освещённая грань.
pub fn sun_light() -> Vec2 {
    -shadow_dir()
}

/// Метров тени на метр высоты — котангенс высоты солнца.
pub fn shadow_length_scale() -> f32 {
    load(&SHADOW_PER_METER)
}

/// Во сколько раз тень длиннее той, что даёт дефолтное солнце. То же число,
/// что [`shadow_length_scale`], только отнесённое к калибровке: длины, которые
/// подбирались на глаз под 59° — зажим теней зданий, высоты теней крон, —
/// умножаются на него и тем самым едут за высотой солнца, не переставая
/// давать при дефолте ровно прежнюю картинку.
pub fn sun_stretch() -> f32 {
    load(&SHADOW_STRETCH)
}

/// Тон поверхности по повороту её наружной нормали (в плане) к свету
/// [`sun_light`]: к свету — светлее базового на `lit_mix`, от света — темнее
/// на `shaded_mix`, в обоих случаях пропорционально косинусу. Одно правило
/// для стен и скатов домов и для граней цилиндров промзоны
/// ([`crate::layers::industry`]). Смешивание — в sRGB, в котором заданы вся
/// палитра и рампа тонов крыш (`roof_color` у игры): одинаковая константа
/// даёт одинаковый видимый шаг, а `Srgba` в сигнатуре делает пространство
/// явным.
pub fn shade_by_light(base: Srgba, outward: Vec2, lit_mix: f32, shaded_mix: f32) -> Srgba {
    let lit = outward.dot(sun_light());
    if lit >= 0.0 {
        base.mix(&Srgba::WHITE, lit * lit_mix)
    } else {
        base.mix(&Srgba::BLACK, -lit * shaded_mix)
    }
}

/// Солнце — в глобаль: азимут и высота в градусах, уже приведённые к шкале
/// (игра зажимает их на чтении ползунка, `SunStyle::elevation` у неё). Кто и
/// когда вправе писать — в прозе модуля.
pub fn set_sun(azimuth: f32, elevation: f32) {
    let azimuth = azimuth.to_radians();
    // север это +Y, восток +X; тень направлена противоположно солнцу
    let dir = -Vec2::new(azimuth.sin(), azimuth.cos());
    let per_meter = 1.0 / elevation.to_radians().tan();
    SHADOW_X.store(dir.x.to_bits(), Ordering::Relaxed);
    SHADOW_Y.store(dir.y.to_bits(), Ordering::Relaxed);
    SHADOW_PER_METER.store(per_meter.to_bits(), Ordering::Relaxed);
    SHADOW_STRETCH.store(
        (per_meter / DEFAULT_SHADOW_PER_METER).to_bits(),
        Ordering::Relaxed,
    );
}

/// Замок на процессное солнце для тестов — и крейта, и игры.
///
/// Глобаль одна на процесс, а `cargo test` гоняет тесты параллельными
/// потоками в одном процессе: пока один тест держит своё солнце, полтора
/// десятка тестов в `buildings/tests.rs` и `trees/tests.rs` игры ассертят
/// дефолтное направление. Поэтому и постановка своего солнца, и чтение
/// дефолтного идут через один и тот же гард. Игре он виден под фичей
/// `test-support`.
#[cfg(any(test, feature = "test-support"))]
static SUN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Держатель солнца: пока гард жив, солнце процесса стоит на заказанном
/// значении и никакой другой тест его не читает; на `Drop` возвращается
/// дефолт.
#[cfg(any(test, feature = "test-support"))]
pub struct SunGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

#[cfg(any(test, feature = "test-support"))]
impl Drop for SunGuard {
    fn drop(&mut self) {
        set_sun(SUN_AZIMUTH_DEFAULT, SUN_ELEVATION_DEFAULT);
    }
}

/// Солнце на время теста. Отравленный замок берётся как есть: одно упавшее
/// утверждение не должно превращаться в полтора десятка чужих падений.
#[cfg(any(test, feature = "test-support"))]
pub fn sun_at(azimuth: f32, elevation: f32) -> SunGuard {
    let guard = SUN_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    set_sun(azimuth, elevation);
    SunGuard(guard)
}

/// Дефолтное солнце на время теста — для всех, кто просто читает
/// [`shadow_dir`] и ждёт от него константы.
#[cfg(any(test, feature = "test-support"))]
pub fn default_sun() -> SunGuard {
    sun_at(SUN_AZIMUTH_DEFAULT, SUN_ELEVATION_DEFAULT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shadow_falls_away_from_the_sun() {
        // солнце на востоке — тень на запад
        {
            let _sun = sun_at(90.0, 45.0);
            let shadow = shadow_dir();
            assert!(shadow.x < -0.99, "{shadow:?}");
            assert!(sun_light().x > 0.99);
        }
        // на юге — тень на север
        let _sun = sun_at(180.0, 45.0);
        let shadow = shadow_dir();
        assert!(shadow.y > 0.99, "{shadow:?}");
    }

    /// Предвычисленный дефолт обязан совпадать с формулой: статики нельзя
    /// инициализировать тригонометрией, и разъехаться этим двум числам с
    /// [`SUN_AZIMUTH_DEFAULT`]/[`SUN_ELEVATION_DEFAULT`] ничто, кроме этого
    /// теста, не мешает.
    #[test]
    fn the_precomputed_default_is_the_formula() {
        let azimuth = SUN_AZIMUTH_DEFAULT.to_radians();
        let expected = -Vec2::new(azimuth.sin(), azimuth.cos());
        assert!(
            DEFAULT_SHADOW_DIR.distance(expected) < 1e-6,
            "{DEFAULT_SHADOW_DIR:?} vs {expected:?}"
        );
        let expected = 1.0 / SUN_ELEVATION_DEFAULT.to_radians().tan();
        assert!(
            (DEFAULT_SHADOW_PER_METER - expected).abs() < 1e-6,
            "{DEFAULT_SHADOW_PER_METER} vs {expected}"
        );
    }

    /// Дефолт — прежние `SHADOW_DIR` и `SHADOW_LENGTH_SCALE` дословно.
    /// Допуск на порядок жёстче прежнего: в 0.01 по длине укладывался целый
    /// градус высоты, то есть «то же число» проверялось слабее, чем звучало.
    #[test]
    fn the_default_keeps_the_light_in_the_upper_left_corner() {
        let _sun = default_sun();
        let shadow = shadow_dir();
        assert!((shadow.x - 0.866).abs() < 1e-3, "{shadow:?}");
        assert!((shadow.y + 0.5).abs() < 1e-3, "{shadow:?}");
        assert!((shadow_length_scale() - 0.6).abs() < 1e-3);
        assert!((sun_stretch() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_lower_sun_makes_a_longer_shadow() {
        {
            let _sun = sun_at(315.0, 30.0);
            assert!(shadow_length_scale() > 1.7);
            assert!(sun_stretch() > 2.8);
        }
        let _sun = sun_at(315.0, 60.0);
        assert!(shadow_length_scale() < 0.6);
        assert!(sun_stretch() < 1.0);
    }

    /// Грань к свету светлеет, от света темнеет — на заданную долю, помноженную
    /// на косинус, — а стоящая к свету ребром не меняется вовсе.
    #[test]
    fn a_face_toward_the_light_lightens_and_away_darkens() {
        let _sun = default_sun();
        let base = Srgba::new(0.5, 0.5, 0.5, 1.0);
        let toward = shade_by_light(base, sun_light(), 0.26, 0.26);
        let away = shade_by_light(base, -sun_light(), 0.26, 0.26);
        assert!((toward.red - 0.63).abs() < 1e-4, "{toward:?}");
        assert!((away.red - 0.37).abs() < 1e-4, "{away:?}");

        let across = Vec2::new(-sun_light().y, sun_light().x);
        let edge_on = shade_by_light(base, across, 0.26, 0.26);
        assert!((edge_on.red - 0.5).abs() < 1e-5, "{edge_on:?}");
    }
}
