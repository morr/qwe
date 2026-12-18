//! Офлайн-замер цены луча прямой видимости против прохода по пересечённым тайлам.
//!
//! Bevy-приложение не поднимается: сетки — города из кеша Overpass (navmesh
//! заполняется и прунится ровно так же, как в игре) и три синтетических. Лучи
//! генерируются один раз из сида по семействам — прогулка и бегство человека,
//! бросок демона, равномерные, краевые, — и каждый вариант гоняет ОДИН И ТОТ ЖЕ
//! список. До замеров каждый вариант сверяется с `navigation::line_of_sight`
//! луч в луч: тождественные обязаны дать 0 расхождений, иначе пример выходит
//! с кодом 1.
//!
//! Профиль — тот же dev, что и у игры, поэтому цифры сравнимы с телеметрией,
//! но кеш здесь тёплый: промахи по сетке в ~11 МБ, которые платит живой мир,
//! в этом замере не видны.
//!
//! ```text
//! cargo run --example line_of_sight_bench -- [лучей] [раундов] [сетки,через,запятую]
//! cargo run --example line_of_sight_bench -- 1000000 9 Tula,Paris
//! ```
//!
//! Сетки: имена городов (`Tula`, `Paris`) и `empty`, `blocks`, `stripes`.

#[path = "../common/mod.rs"]
mod common;

use std::hint::black_box;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use bevy::math::{IVec2, Vec2};
use rand::RngExt;
use rand::SeedableRng;
use rand::rngs::StdRng;

use qwe::city::City;
use qwe::grid::tile_center;
use qwe::movement::clamp_to_map;
use qwe::navigation::{Backend, Navmesh, line_of_sight};
use qwe::settings::{DEMON_LUNGE_RANGE, HUMAN_WANDER_RANGE, MAP_SIZE, WANDER_CONE};

/// Дальность цели бегства человека — то же, что `FLEE_STEP` в `human::decide`
/// (модуль закрыт от примеров).
const FLEE_RANGE: (f32, f32) = (40.0, 60.0);

/// Сид генератора лучей: один и тот же набор при каждом запуске.
const SEED: u64 = 0x105_126;

/// Лучей на семейство по умолчанию.
const RAYS: usize = 1_000_000;

/// Раундов замера по умолчанию: в таблицу идёт медиана.
const ROUNDS: usize = 9;

/// Лучей семейства, на которых идёт замер (тождество проверяется на всех).
const TIMED_RAYS: usize = 200_000;

const SYNTHETIC: [&str; 3] = ["empty", "blocks", "stripes"];

/// Запас, м. Позиции луча считаются в f32 на масштабе карты (ulp до 4,9e-4 м
/// при 7600 м): проба ближе этого к границе тайла решается округлением, поэтому
/// её тайл берётся выражением самого эталона.
const SLACK: f64 = 0.01;

#[derive(Clone, Copy)]
struct Ray {
    from: Vec2,
    to: Vec2,
}

type Sight<'a> = dyn Fn(Vec2, Vec2) -> bool + 'a;

/// Что насчитал эталон на одном луче.
#[derive(Clone, Copy)]
struct Count {
    visible: bool,
    samples: u32,
    tiles: u32,
    /// Номер тайла, на котором луч оборвался; `u32::MAX` — не оборвался.
    stopped_at: u32,
}

// ——— эталон и копия ———

/// Тело `navigation::line_of_sight` дословно: варианты живут в примере и
/// инлайнятся в его цикл, а библиотечная функция зовётся вызовом — копия даёт
/// базу того же уровня оптимизаций.
fn reference(nav: &Navmesh, from: Vec2, to: Vec2) -> bool {
    let delta = to - from;
    let steps = (delta.length() / (nav.tile_size / 4.0)).ceil() as i32;
    (0..=steps).all(|step| {
        let point = from + delta * (step as f32 / steps.max(1) as f32);
        let tile = nav.to_tile(point);
        nav.is_passable(tile.x, tile.y)
    })
}

/// Тот же эталон со счётчиками — для статистики семейства.
fn reference_counted(nav: &Navmesh, from: Vec2, to: Vec2) -> Count {
    let delta = to - from;
    let steps = (delta.length() / (nav.tile_size / 4.0)).ceil() as i32;
    let mut tiles = 0;
    let mut previous: Option<IVec2> = None;
    for step in 0..=steps {
        let point = from + delta * (step as f32 / steps.max(1) as f32);
        let tile = nav.to_tile(point);
        if previous != Some(tile) {
            tiles += 1;
            previous = Some(tile);
        }
        if !nav.is_passable(tile.x, tile.y) {
            return Count {
                visible: false,
                samples: step as u32 + 1,
                tiles,
                stopped_at: tiles - 1,
            };
        }
    }
    Count {
        visible: true,
        samples: steps as u32 + 1,
        tiles,
        stopped_at: u32::MAX,
    }
}

/// Эталон + «тайл пробы равен предыдущему — не опрашивать». Контроль, а не
/// предложение: живой стенд №95 уже показал, что так дешевле не становится.
fn sample_runs(nav: &Navmesh, from: Vec2, to: Vec2) -> bool {
    let delta = to - from;
    let steps = (delta.length() / (nav.tile_size / 4.0)).ceil() as i32;
    let mut previous: Option<IVec2> = None;
    let mut last = true;
    (0..=steps).all(|step| {
        let point = from + delta * (step as f32 / steps.max(1) as f32);
        let tile = nav.to_tile(point);
        if previous != Some(tile) {
            last = nav.is_passable(tile.x, tile.y);
        }
        previous = Some(tile);
        last
    })
}

// ——— проход по границам тайлов ———

/// Один прогон обхода Amanatides–Woo в f64, t ∈ [0, 1] вдоль отрезка.
struct Run {
    tile: IVec2,
    t_enter: f64,
    t_exit: f64,
    /// Пробы эталона k_lo..=k_hi попадают в [t_enter, t_exit); каждая k < steps.
    k_lo: i32,
    k_hi: i32,
    /// Обе оси пересекаются в t_exit: отрезок точно проходит через угол тайла.
    corner: bool,
}

struct Walk {
    tile: IVec2,
    step: IVec2,
    t_max: (f64, f64),
    t_delta: (f64, f64),
    t_enter: f64,
    steps: i32,
}

/// Знак шага, t первой границы и t между границами — по одной оси.
fn axis(p: f64, d: f64, tile: i32, tile_size: f64) -> (i32, f64, f64) {
    if d == 0.0 {
        return (0, f64::INFINITY, f64::INFINITY);
    }
    let boundary = (tile + (d > 0.0) as i32) as f64 * tile_size;
    (
        if d > 0.0 { 1 } else { -1 },
        (boundary - p) / d,
        tile_size / d.abs(),
    )
}

impl Walk {
    fn new(nav: &Navmesh, from: Vec2, delta: Vec2, steps: i32) -> Self {
        let (size, start) = (f64::from(nav.tile_size), nav.to_tile(from));
        let (sx, t_x, dt_x) = axis(f64::from(from.x), f64::from(delta.x), start.x, size);
        let (sy, t_y, dt_y) = axis(f64::from(from.y), f64::from(delta.y), start.y, size);
        Self {
            tile: start,
            step: IVec2::new(sx, sy),
            t_max: (t_x, t_y),
            t_delta: (dt_x, dt_y),
            t_enter: 0.0,
            steps,
        }
    }

    fn next_run(&mut self) -> Run {
        let along_x = self.t_max.0 < self.t_max.1;
        let t_exit = if along_x { self.t_max.0 } else { self.t_max.1 };
        let steps = f64::from(self.steps);
        let k_lo = (self.t_enter * steps).ceil() as i32;
        let k_hi = ((t_exit * steps).ceil() as i32 - 1).min(self.steps - 1);
        let run = Run {
            tile: self.tile,
            t_enter: self.t_enter,
            t_exit,
            k_lo,
            k_hi,
            corner: self.t_max.0 == self.t_max.1,
        };
        if along_x {
            self.tile.x += self.step.x;
            self.t_max.0 += self.t_delta.0;
        } else {
            self.tile.y += self.step.y;
            self.t_max.1 += self.t_delta.1;
        }
        self.t_enter = t_exit;
        run
    }
}

/// Тайл пробы `k`: ближе `slack` к любой из границ прогона — выражением эталона
/// (там решает округление f32), иначе — тайл прогона.
fn end_tile(nav: &Navmesh, ray: (Vec2, Vec2, i32), k: i32, run: &Run, slack: f64) -> IVec2 {
    let (from, delta, steps) = ray;
    let t = k as f64 / f64::from(steps);
    let metres = (t - run.t_enter).abs().min((t - run.t_exit).abs()) * f64::from(delta.length());
    if metres < slack {
        nav.to_tile(from + delta * (k as f32 / steps as f32))
    } else {
        run.tile
    }
}

/// Обход по границам тайлов вместо точек через четверть тайла: одна итерация
/// на пересечённую границу, без делений и перевода на каждую пробу.
///
/// Тождественен эталону по построению: тайл каждой пробы либо вычислен его же
/// выражением (конец прогона ближе `slack` к границе), либо проба стоит не
/// меньше `slack` внутри своего прогона, куда округление f32 её не сдвинет.
/// Последняя проба — всегда выражение эталона: граница в t = 1 решается
/// округлением `to`, которое никаким t прохода не воспроизвести.
fn dda(nav: &Navmesh, from: Vec2, to: Vec2, slack: f64) -> bool {
    let delta = to - from;
    let steps = (delta.length() / (nav.tile_size / 4.0)).ceil() as i32;
    if steps <= 2 {
        return reference(nav, from, to);
    }
    let passable = |tile: IVec2| nav.is_passable(tile.x, tile.y);
    let end = nav.to_tile(from + delta);
    let mut walk = Walk::new(nav, from, delta, steps);
    loop {
        let run = walk.next_run();
        if run.k_lo >= steps {
            break;
        }
        if run.k_hi < run.k_lo {
            continue;
        }
        let ray = (from, delta, steps);
        let first = end_tile(nav, ray, run.k_lo, &run, slack);
        let last = end_tile(nav, ray, run.k_hi, &run, slack);
        // Средняя проба стоит не ближе шага проб (полтайла) от обеих границ.
        let middle = run.k_hi - run.k_lo >= 2;
        if !passable(first) || !passable(last) || (middle && !passable(run.tile)) {
            return false;
        }
    }
    passable(end)
}

/// Каждый тайл, чьё внутреннее пространство пересекает отрезок. Строже эталона:
/// срез угла короче четверти тайла эталон пропускает осознанно, здесь — нет.
/// `supercover` добавляет оба боковых тайла в точном угле.
fn segment(nav: &Navmesh, from: Vec2, to: Vec2, supercover: bool) -> bool {
    let delta = to - from;
    let passable = |tile: IVec2| nav.is_passable(tile.x, tile.y);
    let mut walk = Walk::new(nav, from, delta, 1);
    let start = walk.tile;
    if !passable(start) || !passable(nav.to_tile(from + delta)) {
        return false;
    }
    loop {
        let run = walk.next_run();
        if run.t_enter >= 1.0 {
            break;
        }
        if run.t_exit > run.t_enter && !passable(run.tile) {
            return false;
        }
        if supercover && run.corner {
            let (s, t) = (walk.step, run.tile);
            if !passable(IVec2::new(t.x + s.x, t.y)) || !passable(IVec2::new(t.x, t.y + s.y)) {
                return false;
            }
        }
    }
    true
}

/// Печать проб одного луча — для разбора расхождения: `LOS_DEBUG=from.x,from.y,to.x,to.y`
/// в битах f32 (формат строк `mismatches`).
fn debug_ray(nav: &Navmesh, from: Vec2, to: Vec2) {
    let delta = to - from;
    let steps = (delta.length() / (nav.tile_size / 4.0)).ceil() as i32;
    println!(
        "debug from {from:?} to {to:?} len {:.6} steps {steps} dda {} segment {}",
        delta.length(),
        dda(nav, from, to, SLACK),
        segment(nav, from, to, false),
    );
    let mut walk = Walk::new(nav, from, delta, steps);
    for step in 0..=steps {
        let point = from + delta * (step as f32 / steps.max(1) as f32);
        let tile = nav.to_tile(point);
        let t = step as f64 / f64::from(steps.max(1));
        while walk.t_enter <= t && walk.t_enter < 1.0 {
            let run = walk.next_run();
            println!(
                "    run tile {:?} t {:.9}..{:.9} k {}..={} corner {}",
                run.tile, run.t_enter, run.t_exit, run.k_lo, run.k_hi, run.corner
            );
        }
        println!(
            "  k {step:>4} t {t:.9} point {:.6},{:.6} tile {:?} passable {}",
            point.x,
            point.y,
            tile,
            nav.is_passable(tile.x, tile.y)
        );
    }
}

// ——— сетки ———

fn city_from_name(name: &str) -> Option<City> {
    City::ALL
        .into_iter()
        .find(|city| format!("{city:?}") == name)
}

fn synthetic(name: &str) -> Navmesh {
    let mut nav = Navmesh::default();
    let (width, height) = (nav.grid_size.x, nav.grid_size.y);
    let mut rng = StdRng::seed_from_u64(SEED);
    match name {
        "empty" => {}
        // Кварталы 3–12 тайлов, улицы каждые 20: случайная прогулка то видит
        // вдоль улицы, то упирается в стенку через несколько тайлов.
        "blocks" => {
            let mut x = 0;
            while x < width {
                let mut y = 0;
                while y < height {
                    let (w, h) = (rng.random_range(3..12), rng.random_range(3..12));
                    for tx in x..(x + w).min(width) {
                        for ty in y..(y + h).min(height) {
                            nav.set_passable(tx, ty, false);
                        }
                    }
                    y += h + rng.random_range(2..6);
                }
                x += rng.random_range(16..24);
            }
        }
        // Диагональные непроходимые полосы шириной в тайл, период 6: луч то и
        // дело идёт вдоль границы и проходит углы впритирку.
        "stripes" => {
            for tx in 0..width {
                for ty in 0..height {
                    if (tx + ty) % 6 == 0 {
                        nav.set_passable(tx, ty, false);
                    }
                }
            }
        }
        _ => panic!("unknown grid {name}"),
    }
    nav
}

// ——— семейства лучей ———

fn random_passable_tile(rng: &mut StdRng, nav: &Navmesh) -> IVec2 {
    loop {
        let candidate = IVec2::new(
            rng.random_range(0..nav.grid_size.x),
            rng.random_range(0..nav.grid_size.y),
        );
        if nav.is_passable(candidate.x, candidate.y) {
            return candidate;
        }
    }
}

/// Как `wander::point_in_cone`: поворот курса на ±`half_angle`, отступ на
/// дистанцию из `range`, прижим к карте. Броски в том же порядке.
fn cone_target(rng: &mut StdRng, from: Vec2, half_angle: f32, range: (f32, f32)) -> Vec2 {
    let heading = Vec2::from_angle(rng.random_range(0.0..std::f32::consts::TAU));
    let turn = rng.random_range(-half_angle..half_angle);
    let distance = rng.random_range(range.0..range.1);
    clamp_to_map(from + Vec2::from_angle(turn).rotate(heading) * distance)
}

fn generate_rays(nav: &Navmesh, family: &str, count: usize) -> Vec<Ray> {
    let mut rng = StdRng::seed_from_u64(SEED);
    let mut rays = Vec::with_capacity(count);
    match family {
        "wander" => {
            while rays.len() < count {
                let from = tile_center(random_passable_tile(&mut rng, nav));
                let to = cone_target(&mut rng, from, WANDER_CONE, HUMAN_WANDER_RANGE);
                rays.push(Ray { from, to });
            }
        }
        "flee" => {
            while rays.len() < count {
                let from = tile_center(random_passable_tile(&mut rng, nav));
                let to = cone_target(&mut rng, from, WANDER_CONE, FLEE_RANGE);
                rays.push(Ray { from, to });
            }
        }
        "lunge" => {
            while rays.len() < count {
                let from = tile_center(random_passable_tile(&mut rng, nav));
                let to = clamp_to_map(
                    from + Vec2::from_angle(rng.random_range(0.0..std::f32::consts::TAU))
                        * rng.random_range(0.0..DEMON_LUNGE_RANGE),
                );
                rays.push(Ray { from, to });
            }
        }
        "uniform" => {
            let uniform_point = |rng: &mut StdRng| {
                Vec2::new(
                    rng.random_range(0.0..MAP_SIZE.x),
                    rng.random_range(0.0..MAP_SIZE.y),
                )
            };
            while rays.len() < count {
                let from = uniform_point(&mut rng);
                let to = uniform_point(&mut rng);
                if (to - from).length() <= 120.0 {
                    rays.push(Ray { from, to });
                }
            }
        }
        // Пробы ровно на границах, старты ровно на границе, диагонали 45°,
        // проход через угол со сдвигом, нулевые лучи, концы за картой.
        "edge" => {
            let size = nav.tile_size;
            let half = size / 2.0;
            // 3800 и 2850 кратны тайлу: центр лежит ровно на границе четырёх.
            let centre = Vec2::new(MAP_SIZE.x / 2.0, MAP_SIZE.y / 2.0);
            let quarter = |k: i32| Vec2::new(k as f32 * half, 0.0);
            for k in 0..40 {
                rays.push(Ray {
                    from: centre,
                    to: centre + quarter(k),
                });
            }
            rays.push(Ray {
                from: centre + quarter(2),
                to: centre,
            });
            for k in 0..40 {
                let offset = quarter(k);
                rays.push(Ray {
                    from: centre,
                    to: centre + Vec2::new(offset.x, offset.x),
                });
            }
            for k in 0..40 {
                let offset = quarter(k);
                rays.push(Ray {
                    from: centre,
                    to: centre + Vec2::new(-offset.x, offset.x),
                });
            }
            for shift in [-1e-4, 1.0e-4] {
                rays.push(Ray {
                    from: centre + Vec2::new(shift, 0.0),
                    to: centre + Vec2::new(4.0 * size + shift, 4.0 * size),
                });
            }
            rays.push(Ray {
                from: centre,
                to: centre,
            });
            rays.push(Ray {
                from: centre,
                to: centre + Vec2::new(MAP_SIZE.x, 0.0),
            });
            rays.push(Ray {
                from: centre,
                to: centre - Vec2::new(MAP_SIZE.x, 0.0),
            });
            let base: Vec<Ray> = rays.clone();
            let total = base.len();
            rays.extend((0..count.saturating_sub(total)).map(|i| base[i % total]));
        }
        _ => panic!("unknown family {family}"),
    }
    rays
}

// ——— отчёт ———

fn percentile(sorted: &[u32], share: f64) -> u32 {
    sorted[((sorted.len() - 1) as f64 * share) as usize]
}

fn print_stats(counts: &[Count]) {
    let visible = counts.iter().filter(|count| count.visible).count();
    let mut samples: Vec<u32> = counts.iter().map(|count| count.samples).collect();
    samples.sort_unstable();
    let tiles: f64 = counts
        .iter()
        .map(|count| f64::from(count.tiles))
        .sum::<f64>()
        / counts.len() as f64;
    let stopped: Vec<u32> = counts
        .iter()
        .filter(|count| count.stopped_at != u32::MAX)
        .map(|count| count.stopped_at)
        .collect();
    let mean_stopped = if stopped.is_empty() {
        0.0
    } else {
        stopped.iter().map(|&at| f64::from(at)).sum::<f64>() / stopped.len() as f64
    };
    println!(
        "  rays {} visible {:.1}% samples mean {:.1} p50 {} p95 {} tiles mean {:.2} \
         stopped {:.1}% at tile mean {:.2}",
        counts.len(),
        100.0 * visible as f64 / counts.len() as f64,
        samples.iter().map(|&s| f64::from(s)).sum::<f64>() / samples.len() as f64,
        percentile(&samples, 0.5),
        percentile(&samples, 0.95),
        tiles,
        100.0 * stopped.len() as f64 / counts.len() as f64,
        mean_stopped,
    );
}

/// Несовпадения варианта с эталоном: всего и по направлениям, первые лучи —
/// битами, чтобы воспроизвести.
fn mismatches(nav: &Navmesh, rays: &[Ray], name: &str, run: &Sight<'_>) -> usize {
    let (mut stricter, mut looser, mut shown) = (0, 0, 0);
    let mut total = 0;
    for ray in rays {
        let expected = line_of_sight(nav, ray.from, ray.to);
        let got = run(ray.from, ray.to);
        if expected == got {
            continue;
        }
        total += 1;
        if expected {
            stricter += 1;
        } else {
            looser += 1;
        }
        if shown < 5 {
            shown += 1;
            println!(
                "    {name}: reference {expected}, variant {got}: \
                 from ({:#x}, {:#x}) to ({:#x}, {:#x})",
                ray.from.x.to_bits(),
                ray.from.y.to_bits(),
                ray.to.x.to_bits(),
                ray.to.y.to_bits(),
            );
        }
    }
    if total > 0 {
        println!("    {name}: stricter {stricter}, looser {looser}");
    }
    total
}

fn timed(run: &Sight<'_>, rays: &[Ray]) -> Duration {
    let started = Instant::now();
    let mut visible = 0usize;
    for ray in rays {
        visible += run(black_box(ray.from), black_box(ray.to)) as usize;
    }
    black_box(visible);
    started.elapsed()
}

fn nanos(duration: Duration, rays: usize) -> f64 {
    duration.as_secs_f64() * 1e9 / rays as f64
}

fn bench_family(nav: &Navmesh, name: &str, rays: &[Ray], rounds: usize) -> bool {
    println!("family {name}:");
    let counts: Vec<Count> = rays
        .iter()
        .map(|ray| reference_counted(nav, ray.from, ray.to))
        .collect();
    print_stats(&counts);
    let mean_samples =
        f64::from(counts.iter().map(|count| count.samples).sum::<u32>()) / counts.len() as f64;

    let shared = Arc::new(RwLock::new(nav.clone()));
    let backend = Backend::from_grid(shared);
    let walkable = backend.walkable();
    const REFERENCE: usize = 2;
    let variants = [
        "lib",
        "walkable",
        "reference",
        "sample_runs",
        "dda_exact",
        "dda_naive",
        "segment",
        "supercover",
    ];
    const MUST_MATCH: [usize; 3] = [2, 3, 4];

    // Макрос, а не замыкание: каждый вариант подставляется в свой цикл
    // дословно, как отдельная функция.
    macro_rules! variant {
        ($index:expr, $from:expr, $to:expr) => {
            match $index {
                0 => line_of_sight(nav, $from, $to),
                1 => walkable.line_of_sight($from, $to),
                2 => reference(nav, $from, $to),
                3 => sample_runs(nav, $from, $to),
                4 => dda(nav, $from, $to, SLACK),
                5 => dda(nav, $from, $to, 0.0),
                6 => segment(nav, $from, $to, false),
                _ => segment(nav, $from, $to, true),
            }
        };
    }

    let mut identical = true;
    let mut mismatch = [0usize; 8];
    for (index, variant) in variants.iter().enumerate() {
        let mismatched = mismatches(nav, rays, variant, &|from, to| variant!(index, from, to));
        mismatch[index] = mismatched;
        identical &= !MUST_MATCH.contains(&index) || mismatch[index] == 0;
    }

    let timed_rays = &rays[..rays.len().min(TIMED_RAYS)];
    let mut best = [Duration::MAX; 8];
    let mut samples: Vec<Vec<Duration>> = (0..8).map(|_| Vec::with_capacity(rounds)).collect();
    for _ in 0..rounds {
        // Раунд = каждый вариант по очереди на том же списке.
        for index in 0..variants.len() {
            let elapsed = timed(&|from, to| variant!(index, from, to), timed_rays);
            samples[index].push(elapsed);
            best[index] = best[index].min(elapsed);
        }
    }
    let mut median = |index: usize| {
        samples[index].sort();
        samples[index][rounds / 2]
    };
    let reference_nanos = nanos(median(REFERENCE), timed_rays.len());
    println!(
        "  {:<12} {:>9} {:>9} {:>9} {:>8}  mismatch",
        "variant", "ns/ray", "min", "ns/sample", "x ref"
    );
    for (index, name) in variants.iter().enumerate() {
        let ns = nanos(median(index), timed_rays.len());
        println!(
            "  {name:<12} {ns:>9.1} {:>9.1} {:>9.2} {:>8.2}  {}",
            nanos(best[index], timed_rays.len()),
            ns / mean_samples,
            ns / reference_nanos,
            mismatch[index],
        );
    }
    identical
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rays: usize = args.first().map_or(RAYS, |arg| arg.parse().expect("rays"));
    let rounds: usize = args
        .get(1)
        .map_or(ROUNDS, |arg| arg.parse().expect("rounds"));
    let names: Vec<String> = args.get(2).map_or_else(
        || {
            let mut all: Vec<String> = City::ALL.iter().map(|city| format!("{city:?}")).collect();
            all.extend(SYNTHETIC.iter().map(ToString::to_string));
            all
        },
        |arg| arg.split(',').map(ToString::to_string).collect(),
    );
    let families = ["wander", "flee", "lunge", "uniform", "edge"];

    if let Ok(bits) = std::env::var("LOS_DEBUG") {
        let values: Vec<f32> = bits
            .split(',')
            .map(|part| {
                f32::from_bits(
                    u32::from_str_radix(part.trim_start_matches("0x"), 16).expect("hex bits"),
                )
            })
            .collect();
        let [from_x, from_y, to_x, to_y] = values[..] else {
            panic!("LOS_DEBUG wants four values");
        };
        let nav = &common::build_navmesh(&mut common::load_map(City::Tula), City::Tula);
        debug_ray(nav, Vec2::new(from_x, from_y), Vec2::new(to_x, to_y));
        return;
    }

    let mut identical = true;
    for name in &names {
        let nav = match city_from_name(name) {
            Some(city) => {
                let started = Instant::now();
                // Город без кеша пропускается: полный прогон идёт по всем
                // городам списка, а кеш есть не у каждого.
                let Ok(mut map) = common::try_load_map(city) else {
                    println!("grid: {name} skipped, no map on disk");
                    continue;
                };
                let nav = common::build_navmesh(&mut map, city);
                println!(
                    "# grid {name} {}x{} in {:.1?}",
                    nav.grid_size.x,
                    nav.grid_size.y,
                    started.elapsed()
                );
                nav
            }
            None => synthetic(name),
        };
        let passable = (0..nav.grid_size.x)
            .flat_map(|x| (0..nav.grid_size.y).map(move |y| IVec2::new(x, y)))
            .filter(|tile| nav.is_passable(tile.x, tile.y))
            .count();
        println!(
            "grid: {name} {}x{} passable {passable}",
            nav.grid_size.x, nav.grid_size.y
        );
        for family in families {
            let list = generate_rays(&nav, family, rays);
            identical &= bench_family(&nav, family, &list, rounds);
        }
    }
    if !identical {
        eprintln!("line_of_sight_bench: a variant that must match the reference does not");
        std::process::exit(1);
    }
}
