//! Перепись карманов «сетка соединяет, меш нет»: где полигональный меш режет
//! город на компоненты, которых у сетки нет, и чья это вина — шва чанков,
//! раздувания радиусом агента или расхождения самих правил заливки.
//!
//! Живой отказ «оба конца на меше, а граф чанков отвечает no_route»
//! (`PolymeshMiss::ComponentsApart`) берётся из таких карманов: цель, выбранная
//! по сеточной проходимости, садится на меш в компоненту, отрезанную от
//! стартовой. Решётка 200 м (`polymesh_start_area`) карманы почти не видит —
//! они размером с двор; здесь считаются все, по центрам свободных тайлов.
//!
//! На город — три шага:
//!
//! - **перепись**: каждый центр тайла, свободного сеткой, сажается на меш тем
//!   же допуском, что цель живого запроса (`PolymeshBuild::seat`), и получает
//!   компоненту меша. Всё, что село не в компоненту портала, — карман.
//! - **дверь** кармана — пара «из кармана наружу»: тайл кармана и ближайший
//!   свободный тайл, севший в другую компоненту.
//! - **вина**: дверь запрашивается на плоском меше (один слой, без швов) по
//!   лестнице радиусов вниз от живого. Плоский на живом радиусе соединяет, а
//!   чанковый нет — **шов**. Соединяет только при меньшем радиусе —
//!   **раздувание**: проход у́же удвоенного живого радиуса (0.4 м), а сетка
//!   держит его центром тайла; ширина — между удвоенными радиусами «открылся»
//!   и «ещё закрыт». Не соединяет и без радиуса — **заливки**: сетка видит
//!   дверь, которой в меше нет вовсе.
//!
//! ```text
//! cargo run --release --example polymesh_pocket_audit -- [radius] [city ...] [--tile=x,y]
//! cargo run --release --example polymesh_pocket_audit -- 0.2 paris --tile=1301,1301
//! ```

#[path = "../common/mod.rs"]
mod common;

use std::time::Instant;

use bevy::math::{IVec2, Vec2};
use bevy::platform::collections::HashSet;
use qwe::city::City;
use qwe::navigation::{
    Navmesh, PolymeshBuild, PolymeshMiss, build_polymesh_for, search_polymesh, snap_portal_position,
};
use qwe_osm::MapData;
use qwe_osm::parallel::in_parallel;

/// Тайл, закрытый сеткой.
const BLOCKED: u32 = u32::MAX;
/// Тайл, свободный сеткой, на который меш не садится вовсе.
const WALLED: u32 = u32::MAX - 1;
/// Строк в одном задании переписи.
const ROWS_PER_JOB: i32 = 64;
/// Далеко ли от кромки кармана искать дверь, тайлов по свободным.
const DOOR_REACH: usize = 3;
/// Сколько карманов печатать поимённо — самые крупные.
const LISTED: usize = 12;
/// Шаг, которым маршрут двери снимается на чанковом меше, м.
const WALL_STEP: f32 = 0.25;

/// Чья вина — по тому, на какой из построек дверь кармана ещё соединяет.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Verdict {
    /// Плоский меш на живом радиусе соединяет, чанковый — нет.
    Seam,
    /// Соединяет только плоский меш с меньшим радиусом: `open_at` — радиус,
    /// на котором дверь открылась, `closed_above` — ближайший больший, на
    /// котором она ещё была закрыта.
    Inflation { open_at: f32, closed_above: f32 },
    /// Не соединяет и плоский меш без радиуса.
    Fillings,
}

impl std::fmt::Display for Verdict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Seam => write!(f, "seam"),
            Self::Inflation {
                open_at,
                closed_above,
            } => write!(
                f,
                "inflation, passage over {:.2} m up to {:.2} m",
                2.0 * open_at,
                2.0 * closed_above
            ),
            Self::Fillings => write!(f, "fillings"),
        }
    }
}

/// Карман: одна компонента меша, в которую сели центры свободных тайлов.
struct Pocket {
    component: u32,
    tiles: Vec<IVec2>,
    /// Сколько из них село ровно на меш (остальные — в пределах допуска).
    exact: usize,
    /// Кромка: тайлы, у которых есть сосед не в этой компоненте, — от них
    /// ищется дверь.
    rim: Vec<IVec2>,
    /// Тайл кармана и тайл наружу.
    door: Option<(IVec2, IVec2)>,
    verdict: Option<Verdict>,
    /// Маршрут двери по плоскому мешу на живом радиусе — для шва: по нему
    /// ищется, где чанковый меш ставит стену.
    route: Option<Vec<Vec2>>,
    /// Чем ответил последний плоский меш, на котором дверь была закрыта.
    last_miss: Option<PolymeshMiss>,
}

/// Итог переписи.
struct Census {
    /// Компонента меша в центре каждого тайла: [`BLOCKED`], [`WALLED`] либо
    /// `компонента << 1 | снят_в_пределах_допуска` (младший бит).
    labels: Vec<u32>,
    /// По компоненте: сколько центров село ровно на меш и сколько в пределах
    /// допуска.
    seats: Vec<[usize; 2]>,
}

fn main() {
    let mut radius = 0.2;
    let mut cities = Vec::new();
    // точки, чей карман печатается поимённо: `--tile=x,y` — тайл, `--at=x,y` —
    // мировые метры (те, что печатает `polymesh_start_area`)
    let (mut asked_tiles, mut asked_at) = (Vec::new(), Vec::new());
    for arg in std::env::args().skip(1) {
        let pair = |prefix: &str| {
            let value = arg.strip_prefix(prefix)?;
            let (x, y) = value.split_once(',')?;
            let number = |part: &str| part.parse::<f32>().expect("--tile=x,y / --at=x,y");
            Some((number(x), number(y)))
        };
        if let Some((x, y)) = pair("--tile=") {
            asked_tiles.push(IVec2::new(x as i32, y as i32));
        } else if let Some((x, y)) = pair("--at=") {
            asked_at.push(Vec2::new(x, y));
        } else if let Ok(value) = arg.parse::<f32>() {
            radius = value;
        } else {
            cities.push(
                City::ALL
                    .into_iter()
                    .find(|city| city.slug() == arg.to_lowercase())
                    .unwrap_or_else(|| panic!("unknown city {arg}")),
            );
        }
    }
    if cities.is_empty() {
        cities = City::ALL.to_vec();
    }

    for city in cities {
        // город без скачанной выгрузки — строка, а не паника: полный список
        // обязан доезжать до последнего города
        match common::try_load_map(city) {
            Ok(map) => audit(city, map, radius, &asked_tiles, &asked_at),
            Err(error) => println!("{city:?}: skipped ({error}); run the app once"),
        }
    }
}

fn audit(city: City, mut map: MapData, radius: f32, asked_tiles: &[IVec2], asked_at: &[Vec2]) {
    // как поток загрузки (`common::build_navmesh`), но портал остаётся на
    // руках: его компонента меша — та, от которой карманы отрезаны
    let mut navmesh = Navmesh::default();
    navmesh.fill_from_mapdata(&map);
    let hint = city.portal_hint();
    let portal = snap_portal_position(&navmesh, hint).unwrap_or(hint);
    navmesh.open_gates_and_prune(&mut map, portal, |_, _| {});

    let started = Instant::now();
    let mesh = build_polymesh_for(&map, radius, true).expect("not cancelled");
    let built = started.elapsed();
    let (chunks, chunk_size) = mesh.chunks();
    let started = Instant::now();
    let census = census(&navmesh, &mesh);
    println!(
        "{city:?}: mesh {}x{} chunks of {:.0} m, agent radius {radius}, built in {built:?}; \
         census in {:?}",
        chunks.x,
        chunks.y,
        chunk_size.x,
        started.elapsed()
    );
    let Some(main) = mesh.seat(portal).map(|seat| seat.component) else {
        println!("   the portal {portal:?} has no seat on the mesh — no main component");
        return;
    };
    let main_tiles: usize = census.seats[main as usize].iter().sum();
    println!(
        "   portal {portal:?} sits in component {main}, which holds {main_tiles} grid-free tile \
         centres; {} components of the mesh hold at least one",
        census
            .seats
            .iter()
            .filter(|seats| seats.iter().any(|&n| n > 0))
            .count()
    );

    let pockets = collect_pockets(&navmesh, &census, main);
    let tiles: usize = pockets.iter().map(|pocket| pocket.tiles.len()).sum();
    println!(
        "   {} pockets hold {tiles} grid-free tile centres ({:.3} % of them in pockets), \
         {} without a door within {DOOR_REACH} tiles of the rim",
        pockets.len(),
        100.0 * tiles as f32 / (tiles + main_tiles) as f32,
        pockets
            .iter()
            .filter(|pocket| pocket.door.is_none())
            .count()
    );

    let pockets = attribute(&map, &navmesh, radius, pockets);
    report(
        &mesh,
        &navmesh,
        &chunk_size,
        &pockets,
        asked_tiles,
        asked_at,
    );
}

/// Индекс тайла в плоской таблице переписи.
fn at(grid: IVec2, tile: IVec2) -> usize {
    (tile.y * grid.x + tile.x) as usize
}

fn seated(label: u32) -> bool {
    label < WALLED
}

/// Компонента меша в центре каждого тайла — тем же допуском, что сажает цель
/// живого запроса.
fn census(navmesh: &Navmesh, mesh: &PolymeshBuild) -> Census {
    let grid = navmesh.grid_size;
    let jobs: Vec<i32> = (0..grid.y).step_by(ROWS_PER_JOB as usize).collect();
    let parts = in_parallel(&jobs, |&first| {
        let mut labels = Vec::with_capacity(ROWS_PER_JOB as usize * grid.x as usize);
        for y in first..(first + ROWS_PER_JOB).min(grid.y) {
            for x in 0..grid.x {
                let centre = navmesh.tile_center(IVec2::new(x, y));
                if !navmesh.is_passable(x, y) {
                    labels.push(BLOCKED);
                } else if let Some(seat) = mesh.seat(centre) {
                    // совпавшая посадка — точка и так на меше: первый шаг
                    // посадки проверяет саму точку, без кольца проб
                    let snapped = u32::from(seat.position != centre);
                    labels.push((seat.component << 1) | snapped);
                } else {
                    labels.push(WALLED);
                }
            }
        }
        labels
    });
    let mut census = Census {
        labels: Vec::with_capacity(grid.x as usize * grid.y as usize),
        seats: Vec::new(),
    };
    for part in parts {
        for label in part {
            if seated(label) {
                let index = (label >> 1) as usize;
                if census.seats.len() <= index {
                    census.seats.resize(index + 1, [0; 2]);
                }
                census.seats[index][(label & 1) as usize] += 1;
            }
            census.labels.push(label);
        }
    }
    census
}

/// Карманы — все компоненты, кроме главной, где есть центры свободных тайлов.
fn collect_pockets(navmesh: &Navmesh, census: &Census, main: u32) -> Vec<Pocket> {
    let grid = navmesh.grid_size;
    let inside_grid = |tile: IVec2| (0..grid.x).contains(&tile.x) && (0..grid.y).contains(&tile.y);
    let component = |tile: IVec2| -> Option<u32> {
        if !inside_grid(tile) {
            return None;
        }
        let label = census.labels[at(grid, tile)];
        seated(label).then_some(label >> 1)
    };
    let mut pockets: Vec<Option<Pocket>> = census
        .seats
        .iter()
        .enumerate()
        .map(|(index, _)| {
            (index != main as usize).then(|| Pocket {
                component: index as u32,
                tiles: Vec::new(),
                exact: 0,
                rim: Vec::new(),
                door: None,
                route: None,
                verdict: None,
                last_miss: None,
            })
        })
        .collect();
    let mut seen = vec![false; pockets.len()];
    for y in 0..grid.y {
        for x in 0..grid.x {
            let Some(label) = component(IVec2::new(x, y)) else {
                continue;
            };
            let tile = IVec2::new(x, y);
            seen[label as usize] = true;
            let Some(pocket) = &mut pockets[label as usize] else {
                continue;
            };
            // кромка: сосед не в этой компоненте (закрыт сеткой, не сел на меш
            // или сел в другую)
            let on_rim = [IVec2::X, IVec2::NEG_X, IVec2::Y, IVec2::NEG_Y]
                .iter()
                .any(|&step| component(tile + step) != Some(label));
            if on_rim {
                pocket.rim.push(tile);
            }
            pocket.tiles.push(tile);
        }
    }
    let mut pockets: Vec<Pocket> = pockets
        .into_iter()
        .zip(seen)
        .filter_map(|(pocket, seen)| seen.then_some(pocket).flatten())
        .collect();
    for pocket in &mut pockets {
        pocket.exact = census.seats[pocket.component as usize][0];
        pocket.door = door(navmesh, census, pocket);
    }
    pockets
}

/// Ближайший свободный тайл другой компоненты меша — волной от кромки кармана
/// по свободным сеткой тайлам. Среди первой волны с кандидатом — тот, что сел
/// ровно на меш; при равенстве меньший по `(y, x)`, чтобы выдача повторялась.
fn door(navmesh: &Navmesh, census: &Census, pocket: &Pocket) -> Option<(IVec2, IVec2)> {
    let grid = navmesh.grid_size;
    let label = |tile: IVec2| census.labels[at(grid, tile)];
    let mut seen: HashSet<IVec2> = pocket.rim.iter().copied().collect();
    let mut wave: Vec<(IVec2, IVec2)> = pocket
        .rim
        .iter()
        .copied()
        .map(|tile| (tile, tile))
        .collect();
    for _ in 0..DOOR_REACH {
        // (ровно на меше, чем меньше тем раньше) + тайл наружу и тайл кармана
        let mut found: Option<((bool, (i32, i32)), IVec2, IVec2)> = None;
        let mut next = Vec::new();
        for (tile, origin) in wave {
            for step in [IVec2::X, IVec2::NEG_X, IVec2::Y, IVec2::NEG_Y] {
                let neighbour = tile + step;
                if seen.contains(&neighbour) || !navmesh.is_passable(neighbour.x, neighbour.y) {
                    continue;
                }
                seen.insert(neighbour);
                next.push((neighbour, origin));
                let other = label(neighbour);
                if seated(other) && (other >> 1) != pocket.component {
                    let rank = (other & 1 == 0, (-neighbour.y, -neighbour.x));
                    if found.as_ref().is_none_or(|old| old.0 < rank) {
                        found = Some((rank, neighbour, origin));
                    }
                }
            }
        }
        if let Some((_, outside, origin)) = found {
            return Some((origin, outside));
        }
        wave = next;
    }
    None
}

/// Вина каждого кармана с дверью: лестница плоских мешей, живой радиус вниз.
fn attribute(
    map: &MapData,
    navmesh: &Navmesh,
    radius: f32,
    mut pockets: Vec<Pocket>,
) -> Vec<Pocket> {
    let ladder = [radius, 0.75 * radius, 0.5 * radius, 0.25 * radius, 0.0];
    let mut closed_above = None;
    for &rung in &ladder {
        let pending = pockets
            .iter()
            .filter(|pocket| pocket.door.is_some() && pocket.verdict.is_none())
            .count();
        if pending == 0 {
            break;
        }
        let started = Instant::now();
        let flat = build_polymesh_for(map, rung, false).expect("not cancelled");
        println!(
            "   flat mesh at agent radius {rung:.2} for {pending} open questions, built in {:?}",
            started.elapsed()
        );
        for pocket in &mut pockets {
            let Some((inside, outside)) = pocket.door else {
                continue;
            };
            if pocket.verdict.is_some() {
                continue;
            }
            match search_polymesh(
                &flat,
                navmesh.tile_center(inside),
                navmesh.tile_center(outside),
            ) {
                Ok(route) => {
                    if rung == radius {
                        pocket.verdict = Some(Verdict::Seam);
                        pocket.route = Some(route);
                    } else {
                        pocket.verdict = Some(Verdict::Inflation {
                            open_at: rung,
                            closed_above: closed_above.unwrap_or(rung),
                        });
                    }
                }
                // прошёл лестницу до нуля и не открылся нигде — сетка видит
                // дверь, которой в меше нет вовсе
                Err(miss) => {
                    if rung == 0.0 {
                        pocket.verdict = Some(Verdict::Fillings);
                    }
                    pocket.last_miss = Some(miss);
                }
            }
        }
        closed_above = Some(rung);
    }
    pockets
}

/// Свёртка карманов по вердикту: карманы и тайлы.
fn tally(tally: &mut Vec<(Verdict, usize, usize)>, verdict: Verdict, tiles: usize) {
    match tally.iter_mut().find(|(seen, _, _)| *seen == verdict) {
        Some((_, pockets, sum)) => {
            *pockets += 1;
            *sum += tiles;
        }
        None => tally.push((verdict, 1, tiles)),
    }
}

/// Итог: свёртка по вердиктам и крупнейшие карманы поимённо.
fn report(
    chunked: &PolymeshBuild,
    navmesh: &Navmesh,
    chunk_size: &Vec2,
    pockets: &[Pocket],
    asked_tiles: &[IVec2],
    asked_at: &[Vec2],
) {
    let (mut verdicts, mut widths): (Vec<(Verdict, usize, usize)>, Vec<(Verdict, usize, usize)>) =
        (Vec::new(), Vec::new());
    for pocket in pockets.iter().filter(|pocket| pocket.door.is_some()) {
        let verdict = pocket.verdict.expect("a pocket with a door is attributed");
        // раздувание считается и одним классом, и по ширине прохода
        let inflated = matches!(verdict, Verdict::Inflation { .. });
        tally(
            if inflated { &mut widths } else { &mut verdicts },
            verdict,
            pocket.tiles.len(),
        );
    }
    let shown = |tally: &[(Verdict, usize, usize)]| {
        tally
            .iter()
            .map(|(verdict, pockets, tiles)| {
                format!("{verdict} — {pockets} pockets, {tiles} tiles")
            })
            .collect::<Vec<_>>()
            .join("; ")
    };
    println!("   verdicts: {}", shown(&verdicts));
    if !widths.is_empty() {
        println!("   by passage width: {}", shown(&widths));
    }
    // у скольких дверей кармана дверь стоит не дальше шага подразбиения (20 м)
    // от узла сетки чанков. До №91 отрезок «узел → первая спаренная вершина»
    // не давал ребра графа, и здесь сидели 471 из 481 карманов переписи; теперь
    // карман с дверью у узла — остаток другого рода (непарная вершина внутри
    // концевого отрезка, расхождение клипа чанков), и строка отличает его
    let door_mid = |pocket: &Pocket| {
        pocket.door.map(|(inside, outside)| {
            (navmesh.tile_center(inside) + navmesh.tile_center(outside)) * 0.5
        })
    };
    let on_seam = pockets
        .iter()
        .filter(|pocket| pocket.door.is_some())
        .map(|pocket| door_mid(pocket).expect("has a door"))
        .collect::<Vec<_>>();
    let near = |limit: f32| {
        on_seam
            .iter()
            .filter(|&&mid| to_node(mid, chunk_size) <= limit)
            .count()
    };
    println!(
        "   doors within 20 m of a chunk node: {} of {}; within 5 m: {}",
        near(20.0),
        on_seam.len(),
        near(5.0)
    );

    let mut listed: Vec<&Pocket> = pockets.iter().collect();
    listed.sort_by_key(|pocket| std::cmp::Reverse(pocket.tiles.len()));
    for pocket in listed.iter().take(LISTED) {
        println!("{}", describe(pocket, navmesh, chunk_size, chunked));
    }
    let mut asked: Vec<(String, IVec2)> = asked_tiles
        .iter()
        .map(|&tile| (format!("tile {tile:?}"), tile))
        .collect();
    asked.extend(asked_at.iter().map(|&point| {
        let tile = navmesh.to_tile(point);
        (
            format!("point ({:.0}, {:.0}), tile {tile:?}", point.x, point.y),
            tile,
        )
    }));
    for (what, tile) in asked {
        match pockets.iter().find(|pocket| pocket.tiles.contains(&tile)) {
            Some(pocket) => println!(
                "   asked {what}: {}",
                describe(pocket, navmesh, chunk_size, chunked)
            ),
            None => println!("   asked {what}: not in any pocket"),
        }
    }
}

/// Расстояние до ближайшей линии сетки чанков, м.
fn to_seam(point: Vec2, chunk_size: &Vec2) -> f32 {
    let axis = |value: f32, step: f32| (value - (value / step).round() * step).abs();
    axis(point.x, chunk_size.x).min(axis(point.y, chunk_size.y))
}

/// Расстояние до ближайшего узла сетки чанков — угла, общего двум или четырём
/// чанкам, м.
fn to_node(point: Vec2, chunk_size: &Vec2) -> f32 {
    let axis = |value: f32, step: f32| value - (value / step).round() * step;
    Vec2::new(axis(point.x, chunk_size.x), axis(point.y, chunk_size.y)).length()
}

/// Где чанковый меш перегораживает маршрут плоского: переходы компоненты по
/// маршруту, снятые на чанковом меше каждые [`WALL_STEP`] метров. Точка
/// маршрута, не севшая на чанковый меш ровно, читается как «вне меша»: у
/// плоского меша здесь свободно, значит стена появилась при разрезке.
fn walls(chunked: &PolymeshBuild, route: &[Vec2]) -> Vec<(Vec2, Option<u32>, Option<u32>)> {
    let component = |point: Vec2| {
        chunked
            .seat(point)
            .filter(|seat| seat.position == point)
            .map(|seat| seat.component)
    };
    let mut walls = Vec::new();
    let mut previous: Option<Option<u32>> = None;
    for window in route.windows(2) {
        let (from, to) = (window[0], window[1]);
        let steps = ((to - from).length() / WALL_STEP).ceil().max(1.0) as usize;
        for step in 0..=steps {
            let point = from.lerp(to, step as f32 / steps as f32);
            let current = component(point);
            if let Some(before) = previous
                && before != current
            {
                walls.push((point, before, current));
            }
            previous = Some(current);
        }
    }
    walls
}

/// Одна строка кармана — и, для шва, где чанковый меш перегораживает маршрут.
fn describe(
    pocket: &Pocket,
    navmesh: &Navmesh,
    chunk_size: &Vec2,
    chunked: &PolymeshBuild,
) -> String {
    let (low, high) = pocket
        .tiles
        .iter()
        .fold((IVec2::MAX, IVec2::MIN), |(low, high), &tile| {
            (low.min(tile), high.max(tile))
        });
    let door = match pocket.door {
        Some((inside, outside)) => {
            let mid = (navmesh.tile_center(inside) + navmesh.tile_center(outside)) * 0.5;
            format!(
                "door {inside:?}->{outside:?} at ({:.0}, {:.0}), {:.1} m from the nearest chunk seam, \
                 {:.1} m from the nearest chunk node",
                mid.x,
                mid.y,
                to_seam(mid, chunk_size),
                to_node(mid, chunk_size)
            )
        }
        None => "no door".to_string(),
    };
    let verdict = match (pocket.verdict, pocket.last_miss) {
        (Some(Verdict::Fillings), Some(miss)) => {
            format!("fillings (flat mesh without radius answered {miss:?})")
        }
        (Some(verdict), _) => verdict.to_string(),
        (None, _) => "-".to_string(),
    };
    let side = |component: Option<u32>| component.map_or("off".to_string(), |c| c.to_string());
    let walls = pocket.route.as_deref().map_or_else(String::new, |route| {
        let length: f32 = route.windows(2).map(|w| w[1].distance(w[0])).sum();
        let walls = walls(chunked, route);
        let shown: Vec<String> = walls
            .iter()
            .map(|(point, before, after)| {
                format!(
                    "({:.1}, {:.1}) {}->{} {:.1} m from a seam",
                    point.x,
                    point.y,
                    side(*before),
                    side(*after),
                    to_seam(*point, chunk_size)
                )
            })
            .collect();
        format!(
            "\n      walls on the chunked mesh along the {length:.0} m flat route: {}",
            shown.join("; ")
        )
    });
    format!(
        "   component {:>3}: {:>5} tiles ({:>5} exact)  x {}..{} y {}..{}  {door}  {verdict}{walls}",
        pocket.component,
        pocket.tiles.len(),
        pocket.exact,
        low.x,
        high.x,
        low.y,
        high.y,
    )
}
