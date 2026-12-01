//! Сглаживание осевой по Chaikin — одно на все ленты карты.
//!
//! Осевую сглаживают дороги, рельсы, трамвай, водотоки, ряд припаркованных
//! машин и зелёная полоса под аллеей. Само правило при этом одно: срезать
//! изломы круче [`MIN_SMOOTH_ANGLE`], зажав длину среза шириной ленты, — и
//! жило оно посреди дорожного модуля, между палитрой дорожных слоёв и сборкой
//! мостовых теней, откуда его и тянули к себе пять чужих модулей.
//!
//! **Сглаживание работает на копии.** `RoadLine::points` и `width` несут на
//! себе навмеш, арки, посадку деревьев и генератор входов; ни одному из них
//! нельзя поехать оттого, что поменялся рисунок. Поэтому [`smooth_path`]
//! возвращает `Cow`: без сглаживания — заимствованные точки OSM, без
//! копирования вовсе.
//!
//! Сколько раз гнать осевую через Chaikin, решает вызывающий: у игры это ручка
//! `Smoothing` (`map/smooth.rs`), она уезжает в `settings.toml` через
//! `Reflect` и потому живёт в игре, а сюда приходит числом проходов.

use std::borrow::Cow;
use std::f32::consts::PI;

use glam::Vec2;

/// Изломы мельче Chaikin не срезает: прямые участки обязаны остаться точками
/// OSM, иначе сглаживание съедает и без того редкую геометрию длинных улиц.
const MIN_SMOOTH_ANGLE: f32 = 10.0 * PI / 180.0;
/// Доля сегмента, отрезаемая с каждой стороны излома (классический Chaikin).
const CHAIKIN_CUT: f32 = 0.25;

/// Сглаживание осевой на копии — общее для дорог, рельсов и зелёной полосы под
/// аллеей. Длина среза зажата шириной ленты, поэтому ширина здесь параметр, а
/// не константа. `passes` — сколько раз осевая прогоняется через Chaikin перед
/// построением ленты: ноль — осевая ровно по данным OSM, без копирования.
pub fn smooth_path(points: &[Vec2], width: f32, passes: usize) -> Cow<'_, [Vec2]> {
    smooth_pinned(points, width, passes, false, |_| false)
}

/// [`smooth_path`], не трогающее вершины, для которых `pinned` — да, и знающее
/// про кольцо. Зовёт его осевая дороги: у дороги закреплены концы арки и узлы,
/// общие с другими дорогами.
///
/// `closed` — замкнутый way (последняя точка повторяет первую). Такой путь
/// сглаживается **по циклу**: шов для Chaikin — обычный излом, а не пара
/// закреплённых концов. Иначе на шве оставался единственный несрезанный угол
/// кольца, а лента получала там два торцевых полудиска поверх собственного
/// асфальта.
pub fn smooth_pinned(
    points: &[Vec2],
    width: f32,
    passes: usize,
    closed: bool,
    pinned: impl Fn(Vec2) -> bool + Copy,
) -> Cow<'_, [Vec2]> {
    let least = if closed { 4 } else { 3 };
    if passes == 0 || points.len() < least {
        return Cow::Borrowed(points);
    }
    let mut path = points.to_vec();
    for _ in 0..passes {
        path = chaikin(&path, width, closed, pinned);
    }
    Cow::Owned(path)
}

/// Срезание углов по Chaikin: излом заменяется парой точек на прилежащих
/// сегментах. Срезаются только изломы круче [`MIN_SMOOTH_ANGLE`], а длина
/// среза зажата шириной дороги — иначе на длинных сегментах осевая уезжает от
/// данных OSM на десятки метров и дорога перестаёт совпадать с домами.
/// Концы пути и вершины, для которых `pinned` — да, закреплены; у кольца
/// (`closed`) концов нет — срезается каждый излом, шов в том числе.
fn chaikin(points: &[Vec2], width: f32, closed: bool, pinned: impl Fn(Vec2) -> bool) -> Vec<Vec2> {
    // у кольца последняя точка повторяет первую: идём по циклу без неё, а в
    // конце замыкаем обратно
    let ring = if closed {
        &points[..points.len() - 1]
    } else {
        points
    };
    let count = ring.len();
    let mut path = Vec::with_capacity(count * 2 + 1);
    if !closed {
        path.push(ring[0]);
    }
    let corners = if closed { 0..count } else { 1..count - 1 };
    for index in corners {
        let previous = ring[(index + count - 1) % count];
        let (corner, next) = (ring[index], ring[(index + 1) % count]);
        if pinned(corner) {
            path.push(corner);
            continue;
        }
        let (Some(incoming), Some(outgoing)) = (
            (corner - previous).try_normalize(),
            (next - corner).try_normalize(),
        ) else {
            path.push(corner);
            continue;
        };
        if incoming.angle_to(outgoing).abs() < MIN_SMOOTH_ANGLE {
            path.push(corner);
            continue;
        }
        let back = (corner.distance(previous) * CHAIKIN_CUT).min(width);
        let forward = (next.distance(corner) * CHAIKIN_CUT).min(width);
        path.push(corner - incoming * back);
        path.push(corner + outgoing * forward);
    }
    match (closed, path.first().copied()) {
        (true, Some(first)) => path.push(first),
        _ => path.push(ring[count - 1]),
    }
    path
}

#[cfg(test)]
mod tests;
