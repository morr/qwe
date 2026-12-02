//! Помощники юнит-тестов крейта, которым нужно что-то вокруг разбора:
//! временный каталог на диске, выгрузка окна фикстур и общая сцена «город».
//! В библиотеку не собирается.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use glam::Vec2;

use crate::fixture::{Overpass, window};
use crate::overpass::{Extract, LatLon};
use qwe_osm::fixture::{WINDOW, square};

static SEED: AtomicU32 = AtomicU32::new(0);

/// Временный каталог теста: уникальный по тегу и процессу, удаляется на выходе
/// из области видимости.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "qwe-osm-loader-{tag}-{}-{}",
            std::process::id(),
            SEED.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("создать временный каталог");
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Выгрузка с этим слагом — окном фикстур вокруг экватора. Сцена теста стоит
/// в метрах вокруг экватора, и окно выгрузки обязано совпасть с окном
/// фикстуры — иначе разбор отсечёт всю сцену. Центру и размеру тестам файлов
/// и двери сверки нет: они смотрят на слог и имя файла.
pub fn extract(slug: &str) -> Extract {
    Extract {
        slug: slug.to_string(),
        center: LatLon { lat: 0.0, lon: 0.0 },
        size: WINDOW,
    }
}

/// Общая сцена крейта «город»: дом и улица в окне фикстур. Тесты файлов и
/// дверей разбирают её, а не собирают свою копию литералами.
pub fn city_scene() -> Overpass {
    Overpass::new(window())
        .area(
            &[("building", "yes")],
            square(Vec2::new(500.0, 500.0), 30.0),
        )
        .way(
            &[("highway", "secondary")],
            vec![Vec2::ZERO, Vec2::new(200.0, 0.0)],
        )
}

/// Та же сцена без улиц: дом есть, дорог нет — валидный ответ, каким
/// зеркало отвечает под лимитом.
pub fn roadless_scene() -> Overpass {
    Overpass::new(window()).area(
        &[("building", "yes")],
        square(Vec2::new(500.0, 500.0), 30.0),
    )
}
