pub mod camera;
pub mod census;
pub mod city;
pub mod demon;
pub mod determinism;
pub mod dev;
pub mod diagnostics;
pub mod frame_phases;
pub mod gpu_cut;
pub mod grid;
pub mod human;
pub mod loading;
pub mod map;
pub mod movement;
pub mod navigation;
pub mod portal;
pub mod post;
pub mod prefs;
pub mod restart;
pub mod rng;
pub mod settings;
pub mod silhouette;
pub mod sim_time;
// только для юнит-тестов: стенды поведения и помощники вокруг мира (временный
// каталог) — в боевую библиотеку и интеграционные тесты не собираются
#[cfg(test)]
pub mod sim_yard;
#[cfg(test)]
pub mod testing;
pub mod slices;
pub mod spatial;
pub mod telemetry;
pub mod tick_stage;
pub mod ui;
