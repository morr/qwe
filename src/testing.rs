//! Помощники юнит-тестов игры, которым нужно что-то вокруг мира — пока один:
//! временный каталог на диске. В боевую библиотеку и в интеграционные тесты
//! не собирается.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static SEED: AtomicU32 = AtomicU32::new(0);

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
