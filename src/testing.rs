//! Помощники юнит-тестов игры, которым нужно что-то вокруг мира: временный
//! каталог на диске и закладка мусора в поле группы настроек. В боевую
//! библиотеку и в интеграционные тесты не собирается.

use bevy::reflect::{Reflect, ReflectMut, ReflectRef};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static SEED: AtomicU32 = AtomicU32::new(0);

/// Кладёт значение в поле группы настроек той рукой, какой его кладут
/// запись по BRP и файл настроек: напрямую через отражение, минуя сеттер.
/// Для пинов «мусор в поле → что читает аксессор» — через сеттер такой мусор
/// не пропустить, он подрежет.
pub fn plant_raw<T: Reflect, V: Reflect>(group: &mut T, field: &str, value: V) {
    match group.reflect_mut() {
        ReflectMut::Struct(group) => {
            *group
                .field_mut(field)
                .unwrap_or_else(|| panic!("у группы нет поля {field}"))
                .try_downcast_mut::<V>()
                .unwrap_or_else(|| panic!("поле {field} другого типа")) = value;
        }
        _ => panic!("группа настроек — структура"),
    }
}

/// Обратное [`plant_raw`]: значение в самом поле — «что лежит», а не «что
/// читает аксессор». Поля группы закрыты, иначе их не увидеть.
pub fn raw<'a, T: Reflect, V: Reflect>(group: &'a T, field: &str) -> &'a V {
    match group.reflect_ref() {
        ReflectRef::Struct(group) => group
            .field(field)
            .unwrap_or_else(|| panic!("у группы нет поля {field}"))
            .try_downcast_ref::<V>()
            .unwrap_or_else(|| panic!("поле {field} другого типа")),
        _ => panic!("группа настроек — структура"),
    }
}

/// Временный каталог теста: уникальный по тегу и процессу, удаляется на выходе
/// из области видимости.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "qwe-{tag}-{}-{}",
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
