//! Сшивка чанков: компоненты связности слоя, поиск общих рёбер и сборка
//! отдельных слоёв в один меш с графом переходов между ними.
//!
//! Фаза **после** CDT: считать компоненты можно только до сшивки (она метит
//! индексы в `vertex.polygons` номером слоя), а сшивать — только когда все слои
//! построены. Подразбиение общей кромки, которое делает сшивку возможной, живёт
//! в [`super::seams`] и работает до триангуляции.

use bevy::prelude::*;

use super::seams::node_world;
use super::{ChunkComponents, ChunkGraph, GraphNode, chunk_index};
// `chunk_cell` зовёт только `panic_on_split_seam` под `debug_assertions` —
// в release-сборке импорт рядом с остальными висит мёртвым грузом.
#[cfg(debug_assertions)]
use super::chunk_cell;
use qwe_osm::parallel::in_parallel;

/// Компоненты связности слоя: flood fill по соседству полигонов через общие
/// вершины. Считать можно только **до** сшивки — она метит индексы в
/// `vertex.polygons` номером слоя, и обход по ним уедет за границы массива.
/// Своё, а не `Layer::bake_islands_detection`: его результат лежит в
/// `pub(crate)` поле и наружу не отдаётся.
pub(super) fn components_of(layer: &polyanya::Layer) -> ChunkComponents {
    let count = layer.polygons.len();
    let mut of_polygon = vec![u32::MAX; count];
    let mut centers: Vec<Vec2> = Vec::new();

    for root in 0..count {
        if of_polygon[root] != u32::MAX {
            continue;
        }
        let id = centers.len() as u32;
        of_polygon[root] = id;
        let mut sum = Vec2::ZERO;
        let mut members = 0.0;
        let mut stack = vec![root];

        while let Some(current) = stack.pop() {
            let polygon = &layer.polygons[current];
            let mut center = Vec2::ZERO;
            let mut corners = 0.0;
            let count = polygon.vertices.len();
            for index in 0..count {
                let first = polygon.vertices[index] as usize;
                let Some(vertex) = layer.vertices.get(first) else {
                    continue;
                };
                center += vertex.coords;
                corners += 1.0;
                // сосед — только через РЕБРО: polyanya переносит поиск через
                // общее ребро, и два полигона, соприкоснувшиеся одной
                // вершиной (защемление на углу препятствия), для неё не
                // связаны. Заливка по вершинам склеивала бы их в одну
                // компоненту, граф обещал бы проход, поиск бы его не нашёл —
                // и выжег бы весь бюджет итераций
                let second = polygon.vertices[(index + 1) % count] as usize;
                let Some(neighbour) = shared_polygon_excluding(layer, first, second, current)
                else {
                    continue;
                };
                if of_polygon.get(neighbour) == Some(&u32::MAX) {
                    of_polygon[neighbour] = id;
                    stack.push(neighbour);
                }
            }
            if corners > 0.0 {
                sum += center / corners;
                members += 1.0;
            }
        }
        centers.push(if members > 0.0 {
            sum / members
        } else {
            Vec2::ZERO
        });
    }

    ChunkComponents {
        of_polygon,
        centers,
    }
}

/// Полигон, которому принадлежат обе вершины, — то есть их общее ребро.
/// Считать можно только до сшивки: она метит индексы номером слоя.
fn shared_polygon(layer: &polyanya::Layer, first: usize, second: usize) -> Option<usize> {
    shared_polygon_excluding(layer, first, second, usize::MAX)
}

/// Полигон, в кольце которого эти две вершины стоят **рядом**, — то есть
/// полигон по нашу сторону настоящего ребра между ними, а не просто общий.
/// Ровно так ребро видит и поиск: `successors` переносит его через ребро, обе
/// вершины которого держат один чужой полигон, и разделённые третьей вершиной
/// концы никакого перехода не дают.
///
/// Считать можно только до сшивки: она метит индексы номером слоя.
fn shared_edge_polygon(layer: &polyanya::Layer, first: usize, second: usize) -> Option<usize> {
    layer
        .vertices
        .get(first)?
        .polygons
        .iter()
        .find(|&&polygon| {
            polygon != u32::MAX
                && layer.polygons.get(polygon as usize).is_some_and(|ring| {
                    let ring = &ring.vertices;
                    (0..ring.len()).any(|at| {
                        let pair = (ring[at] as usize, ring[(at + 1) % ring.len()] as usize);
                        pair == (first, second) || pair == (second, first)
                    })
                })
        })
        .map(|&polygon| polygon as usize)
}

/// Есть ли между вершинами **ребро**, а не просто общий полигон.
fn shared_edge(layer: &polyanya::Layer, first: usize, second: usize) -> bool {
    shared_edge_polygon(layer, first, second).is_some()
}

/// То же, но мимо заданного полигона — для обхода соседей: у ребра их два, и
/// нужен тот, с которого не начинали.
fn shared_polygon_excluding(
    layer: &polyanya::Layer,
    first: usize,
    second: usize,
    skip: usize,
) -> Option<usize> {
    let others = &layer.vertices.get(second)?.polygons;
    layer
        .vertices
        .get(first)?
        .polygons
        .iter()
        .find(|&&polygon| {
            polygon != u32::MAX && polygon as usize != skip && others.contains(&polygon)
        })
        .map(|&polygon| polygon as usize)
}

/// Допуск совпадения вершин на шве, метры. Оба соседа режут одни и те же
/// глобальные контуры одной и той же прямой, так что координаты обязаны
/// совпадать; допуск покрывает только потерю точности f32 при переносе в
/// локальные координаты чанка.
pub const SEAM_EPSILON: f32 = 1e-3;

/// Совпадают ли две точки шва в пределах допуска. Именованный предикат, а не
/// сравнение на месте: допуск задан в метрах, а сравнивается квадрат
/// расстояния, и описка `<= SEAM_EPSILON` в одной из копий сдвинула бы допуск
/// молча.
fn same_point(one: Vec2, two: Vec2) -> bool {
    one.distance_squared(two) <= SEAM_EPSILON * SEAM_EPSILON
}

/// Итог разбора непарных вершин одного шва.
struct Unstitched {
    /// номера пар в `pairs`, стежок которых пришлось отменить
    dropped: Vec<usize>,
    /// сколько непарных вершин оказались опасными
    dangerous: usize,
    /// первая из них: точка и слой, у которого её нет. Собирается **только в
    /// отладочной сборке** — читает её один `debug_assert!`, в релизе поле
    /// не существует и заполнять его незачем
    #[cfg(debug_assertions)]
    first: Option<(Vec2, usize)>,
}

/// Пара вершин на конце шва — узле сетки чанков: наша и соседская. `None`,
/// если хоть у одного слоя в этом узле вершины нет (узел под препятствием):
/// конца нет, и замыкать им цепочку не на чем. Поиск тот же, что у отдельного
/// прохода по узлам (`same_point`), — только по спискам вершин самого шва:
/// угол чанка — вершина внешнего контура, в `get_vertices_on_segment` он есть.
fn corner_pair(
    mesh: &polyanya::Mesh,
    chunk: usize,
    neighbour: usize,
    here: &[usize],
    there: &[usize],
    corner: Vec2,
) -> Option<(usize, usize)> {
    let at_corner = |layer: usize, list: &[usize]| {
        list.iter()
            .copied()
            .find(|&vertex| same_point(mesh.layers[layer].vertices[vertex].coords, corner))
    };
    Some((at_corner(chunk, here)?, at_corner(neighbour, there)?))
}

/// Разбор непарных вершин одного шва: какие стежки придётся отменить.
///
/// Опасна не всякая непарная вершина, а лежащая **строго внутри отрезка,
/// который у соседа остался цельным ребром, притом что у нас концы этого
/// отрезка лежат в одном полигоне**. Сшивка склеивает списки полигонов в самих
/// вершинах, так что оба конца отдадут соседу этот общий полигон, и его цельное
/// ребро найдёт переход в наш слой — а наши две половинки того же ребра
/// обратного перехода не найдут, потому что лишняя вершина между ними ничего не
/// получила. Односторонний шов и есть то, на чём воронка перестаёт сходиться
/// (см. `verify_seams`).
///
/// Отменяется стежок обоих концов: сшивка адресует вершины, а не рёбра, и
/// «не переносить поиск через этот отрезок» выражается только так. Соседние
/// отрезки при этом тоже теряют стежок, поэтому проверка и сделана точной —
/// на Туле она не срабатывает ни разу ни на одном из девяти радиусов слайдера,
/// хотя непарных вершин там от нуля до девяти на карту.
fn unstitchable(
    mesh: &polyanya::Mesh,
    chunk: usize,
    neighbour: usize,
    ends: &[Option<(usize, usize)>; 2],
    pairs: &[(usize, usize)],
    lonely: &[(Vec2, usize)],
) -> Unstitched {
    // цепочка вдоль шва: сшитые пары плюс его концы. Концы сшивает отдельный
    // проход по узлам сетки чанков, но отрезок от конца до первой пары — такое
    // же настоящее ребро, и лишняя вершина рвёт его так же. Ту же цепочку —
    // уже без номеров пар — обходит и сбор рёбер графа в `stitch_chunks`
    let mut chain: Vec<((usize, usize), Option<usize>)> = Vec::with_capacity(pairs.len() + 2);
    chain.extend(ends[0].map(|pair| (pair, None)));
    chain.extend(
        pairs
            .iter()
            .enumerate()
            .map(|(index, &pair)| (pair, Some(index))),
    );
    chain.extend(ends[1].map(|pair| (pair, None)));

    let mut dropped = Vec::new();
    let mut dangerous = 0;
    #[cfg(debug_assertions)]
    let mut first = None;
    for &(point, blind) in lonely {
        // вершины идут вдоль шва по порядку, так что соседние в цепочке и есть
        // концы отрезка
        let inside = chain.windows(2).position(|window| {
            let [((first, _), _), ((second, _), _)] = window else {
                return false;
            };
            strictly_inside(
                mesh.layers[chunk].vertices[*first].coords,
                mesh.layers[chunk].vertices[*second].coords,
                point,
            )
        });
        let Some(at) = inside else {
            continue;
        };
        let rich = if blind == chunk { neighbour } else { chunk };
        let end = |layer: usize, index: usize| {
            let ((mine, other), _) = chain[index];
            if layer == chunk { mine } else { other }
        };
        // Опасность собирается из двух половин, и порознь каждая безобидна.
        // У слепой стороны отрезок должен быть **цельным ребром** — иначе там
        // стена, и переносить поиск некуда. У богатой концы отрезка должны
        // лежать в одном полигоне — тогда сшивка отдаст его обоим концам
        // чужого ребра, и оно найдёт переход, которого с нашей стороны нет:
        // лишняя вершина разбила дорогу к нему надвое. Обычно лишняя вершина
        // заодно разрезает полигон, общего у концов не остаётся, переход не
        // собирается — и шов честно молчит (на Туле так во всех замеренных
        // случаях, потому проверка и стоит из двух половин, а не из одной).
        if !shared_edge(&mesh.layers[blind], end(blind, at), end(blind, at + 1))
            || shared_polygon(&mesh.layers[rich], end(rich, at), end(rich, at + 1)).is_none()
        {
            continue;
        }
        dangerous += 1;
        #[cfg(debug_assertions)]
        if first.is_none() {
            first = Some((point, blind));
        }
        dropped.extend(chain[at].1);
        dropped.extend(chain[at + 1].1);
    }
    dropped.sort_unstable();
    dropped.dedup();
    Unstitched {
        dropped,
        dangerous,
        #[cfg(debug_assertions)]
        first,
    }
}

/// Лежит ли точка на отрезке, не совпадая с его концами.
fn strictly_inside(from: Vec2, to: Vec2, point: Vec2) -> bool {
    let along = to - from;
    let length = along.length();
    if length <= SEAM_EPSILON {
        return false;
    }
    let ratio = (point - from).dot(along) / (length * length);
    let margin = SEAM_EPSILON / length;
    ratio > margin && ratio < 1.0 - margin
}

/// Узлы графа уровня 1: по одному на компоненту связности каждого чанка.
/// Центроид компоненты лежит в координатах слоя, узел — в мировых, поэтому к
/// нему прибавляется `offset` слоя. Возвращает и таблицу «чанк → номера его
/// узлов», которой сшивка адресует рёбра.
fn graph_nodes(
    mesh: &polyanya::Mesh,
    components: &[ChunkComponents],
) -> (Vec<Vec<u32>>, Vec<GraphNode>) {
    let mut node_of: Vec<Vec<u32>> = Vec::with_capacity(components.len());
    let mut nodes: Vec<GraphNode> = Vec::new();
    for (chunk, chunk_components) in components.iter().enumerate() {
        let offset = mesh.layers[chunk].offset;
        let ids = chunk_components
            .centers
            .iter()
            .map(|&center| {
                nodes.push(GraphNode {
                    chunk: chunk as u8,
                    center: center + offset,
                });
                nodes.len() as u32 - 1
            })
            .collect();
        node_of.push(ids);
    }
    (node_of, nodes)
}

/// Сшивка соседних чанков и граф уровня 1 одним проходом.
///
/// Пары вершин ищутся **по совпадению мировых координат**, а не `zip`'ом
/// отсортированных списков, как в примере из тестов polyanya: zip парует по
/// порядку вдоль кромки и молча спарит не то, если с одной стороны вершин
/// окажется больше.
///
/// `stitch_at_vertices` зовётся ровно один раз на весь меш: он метит индексы
/// номером слоя через `+=`, и второй вызов пометил бы их повторно.
pub(super) fn stitch_chunks(
    mesh: &mut polyanya::Mesh,
    grid: UVec2,
    chunk_size: Vec2,
    components: &[ChunkComponents],
) -> ChunkGraph {
    let (node_of, nodes) = graph_nodes(mesh, components);
    let mut edges: Vec<Vec<(u32, f32)>> = vec![Vec::new(); nodes.len()];
    // пары компонент, у которых есть общий ОТРЕЗОК шва. Одного достаточно и
    // один же необходим: polyanya переносит поиск через общее ребро, а
    // соприкосновение в точке (или в двух точках по разные стороны
    // препятствия) она не пройдёт — граф, пообещавший там проход, выжжет весь
    // бюджет итераций, разворачивая фронт по всему коридору. Отсюда множество,
    // а не счётчик: порога «сколько отрезков» здесь нет и заводить его не надо,
    // а точечное касание отсекается само — одна общая вершина не даёт ни
    // одного окна `windows(2)` со смежностью в кольце (см. ниже)
    let mut touching: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::new();
    let mut stitches: Vec<((u8, u8), Vec<(usize, usize)>)> = Vec::new();
    // окна швов, давшие ребро графа: в отладочной сборке после сшивки
    // проверяется, что поиск проходит каждое (`verify_crossings`)
    #[cfg(debug_assertions)]
    let mut crossings: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut seam_vertices = 0;
    let mut weak_seams = 0;
    let mut blind_vertices = 0;
    let mut split_edges = 0;
    // первое опасное место целиком — только для сообщения ассерта: по нему
    // сразу видно, какой шов и какую точку смотреть. В релизе не собирается
    #[cfg(debug_assertions)]
    let mut first_split: Option<(Vec2, usize, usize)> = None;

    for y in 0..grid.y {
        for x in 0..grid.x {
            let chunk = chunk_index(grid, UVec2::new(x, y));
            // сосед справа и сосед сверху — каждый шов обходится один раз
            for (neighbour, along_y) in [
                (x + 1 < grid.x).then(|| (chunk + 1, true)),
                (y + 1 < grid.y).then(|| (chunk + grid.x as usize, false)),
            ]
            .into_iter()
            .flatten()
            {
                // общая кромка одна и та же для обоих соседей — слои живут в
                // мировых координатах, локальных больше нет
                let node =
                    |node_x: u32, node_y: u32| node_world(UVec2::new(node_x, node_y), chunk_size);
                let (start, end) = if along_y {
                    (node(x + 1, y), node(x + 1, y + 1))
                } else {
                    (node(x, y + 1), node(x + 1, y + 1))
                };

                let here = mesh.layers[chunk].get_vertices_on_segment(start, end);
                let there = mesh.layers[neighbour].get_vertices_on_segment(start, end);
                if here.is_empty() || there.is_empty() {
                    continue;
                }

                // концы шва — узлы сетки чанков, общие сразу для двух или
                // четырёх слоёв. Попарный обход «правый сосед и верхний» их
                // связывает несимметрично, поэтому здесь они пропускаются, а
                // сшиваются отдельным проходом всеми парами сразу (см. ниже).
                // В `pairs` они по-прежнему не входят, зато входят в цепочку
                // шва для графа: отрезок от узла до первой пары сшит с обоих
                // концов — узел тем самым проходом, пару — сам шов
                let corners = [start, end];
                let on_corner =
                    |world: Vec2| corners.iter().any(|&corner| same_point(corner, world));
                let mut pairs = Vec::new();
                // вершины, оставшиеся без пары, — вместе со слоем, у которого
                // их нет. Считаются с обеих сторон: чей слой оказался богаче на
                // вершину, шву безразлично
                let mut lonely: Vec<(Vec2, usize)> = Vec::new();
                for &vertex in &here {
                    let world = mesh.layers[chunk].vertices[vertex].coords;
                    if on_corner(world) {
                        continue;
                    }
                    let matched = there.iter().find(|&&other| {
                        same_point(mesh.layers[neighbour].vertices[other].coords, world)
                    });
                    let Some(&other) = matched else {
                        lonely.push((world, neighbour));
                        continue;
                    };
                    // добить до побитового совпадения: поиск сверяет концы
                    // интервала воронки с координатами вершин точным
                    // равенством, и остаточное расхождение в младшем разряде
                    // мешает ей сходиться
                    let snapped = mesh.layers[chunk].vertices[vertex].coords;
                    mesh.layers[neighbour].vertices[other].coords = snapped;
                    pairs.push((vertex, other));
                }
                // спаренные вершины соседа теперь побитово равны нашим, так что
                // непарные у него ищутся простым «нет в парах»
                for &vertex in &there {
                    let world = mesh.layers[neighbour].vertices[vertex].coords;
                    if !on_corner(world) && !pairs.iter().any(|&(_, other)| other == vertex) {
                        lonely.push((world, chunk));
                    }
                }
                // концы цепочки: пара вершин на узле сетки — наша и соседская.
                // Нет вершины хоть у одного слоя (узел под препятствием) —
                // конца нет, и окна на этом краю шов не образует
                let ends = [
                    corner_pair(mesh, chunk, neighbour, &here, &there, start),
                    corner_pair(mesh, chunk, neighbour, &here, &there, end),
                ];
                let unstitched = unstitchable(mesh, chunk, neighbour, &ends, &pairs, &lonely);
                split_edges += unstitched.dangerous;
                blind_vertices += lonely.len() - unstitched.dangerous;
                #[cfg(debug_assertions)]
                if first_split.is_none()
                    && let Some((point, blind)) = unstitched.first
                {
                    let rich = if blind == chunk { neighbour } else { chunk };
                    first_split = Some((point, blind, rich));
                }
                if !unstitched.dropped.is_empty() {
                    pairs = pairs
                        .iter()
                        .enumerate()
                        .filter(|(index, _)| !unstitched.dropped.contains(index))
                        .map(|(_, &pair)| pair)
                        .collect();
                }
                // ребро графа — не «вершины совпали», а **общий отрезок шва**:
                // polyanya переносит поиск через ребро, и пара компонент,
                // соприкоснувшихся в точке (или в двух точках по разные
                // стороны препятствия), проход не даёт. Граф, пообещавший
                // такой проход, стоит очень дорого: коридор построен, а цели
                // в нём не достичь.
                //
                // Вершины идут вдоль шва по порядку
                // (`get_vertices_on_segment` сортирует), но **соседние в
                // списке пар — не всегда соседние на шве**: в список не
                // попадают непарные вершины, а `unstitched.dropped` выкидывает
                // из него ещё и отменённые стежки. На такой дыре «обе вершины
                // лежат в одном полигоне» врёт: кольцо одного выпуклого
                // полигона держит весь участок целиком, и признак дал бы ребро
                // через несшитый отрезок. Поэтому спрашивается смежность в
                // кольце — ровно то, что ищет `successors` и проверяет
                // `verify_seams`. На здоровом шве это то же самое: полигоны
                // выпуклы после `merge_polygons`, и вершины на прямой шва
                // стоят в кольце подряд.
                //
                // Цепочка — с концами: отрезок от узла сетки до первой пары
                // сшит с обеих сторон (узел — отдельным проходом по узлам,
                // первую пару — сам шов), и `successors` проходит его как
                // любой внутренний. Без концов в цепочке область, чей
                // единственный выход на шов — такой отрезок (она сидит в углу
                // чанка), оставалась отдельной компонентой графа: 471 из 481
                // карманов переписи №90. Конец входит в цепочку, только если
                // вершина на узле есть у обоих слоёв, а смежность в кольце
                // спрашивается по-прежнему с обеих сторон — ребра через
                // несшитый отрезок цепочка не даст
                let mut chain: Vec<(usize, usize)> = Vec::with_capacity(pairs.len() + 2);
                chain.extend(ends[0]);
                chain.extend(pairs.iter().copied());
                chain.extend(ends[1]);
                for window in chain.windows(2) {
                    let [(here_from, there_from), (here_to, there_to)] = window else {
                        continue;
                    };
                    let (Some(polygon_here), Some(polygon_there)) = (
                        shared_edge_polygon(&mesh.layers[chunk], *here_from, *here_to),
                        shared_edge_polygon(&mesh.layers[neighbour], *there_from, *there_to),
                    ) else {
                        continue;
                    };
                    let (Some(&from), Some(&to)) = (
                        components[chunk].of_polygon.get(polygon_here),
                        components[neighbour].of_polygon.get(polygon_there),
                    ) else {
                        continue;
                    };
                    #[cfg(debug_assertions)]
                    crossings.push((chunk, neighbour, *here_from, *here_to));
                    touching.insert((
                        node_of[chunk][from as usize],
                        node_of[neighbour][to as usize],
                    ));
                }
                if pairs.len() < 2 {
                    weak_seams += 1;
                }
                if pairs.is_empty() {
                    continue;
                }
                seam_vertices += pairs.len();
                stitches.push(((chunk as u8, neighbour as u8), pairs));
            }
        }
    }

    // Узлы сетки чанков — точки, принадлежащие сразу двум или четырём слоям.
    // Попарный обход выше их пропускает: «правый сосед и верхний» такую точку
    // связывает несимметрично, и кольцо соседей выходит несогласованным.
    // Оставить её несшитой, однако, нельзя: примыкающий к ней отрезок шва
    // становится тупиковым — общего полигона у его концов в соседнем слое нет,
    // `successors` отбраковывает ребро как cul-de-sac, и поиск видит на месте
    // отрезка стену длиной в шаг подразбиения. Таких стен по четыре на каждый
    // узел сетки, и на них разваливались обходы длиной больше пары чанков.
    // Лечится не пропуском, а полнотой: сшиваем все пары сразу, и кольцо
    // вокруг точки снова замкнуто.
    for node_y in 0..=grid.y {
        for node_x in 0..=grid.x {
            let world = node_world(UVec2::new(node_x, node_y), chunk_size);
            let mut sharing: Vec<(u8, usize)> = Vec::new();
            for (dx, dy) in [(-1i32, -1i32), (0, -1), (-1, 0), (0, 0)] {
                let (cell_x, cell_y) = (node_x as i32 + dx, node_y as i32 + dy);
                if cell_x < 0 || cell_y < 0 || cell_x >= grid.x as i32 || cell_y >= grid.y as i32 {
                    continue;
                }
                let chunk = chunk_index(grid, UVec2::new(cell_x as u32, cell_y as u32));
                let found = mesh.layers[chunk]
                    .vertices
                    .iter()
                    .position(|vertex| same_point(vertex.coords, world));
                if let Some(vertex) = found {
                    // та же побитовая привязка, что и на самом шве
                    mesh.layers[chunk].vertices[vertex].coords = world;
                    sharing.push((chunk as u8, vertex));
                }
            }
            for first in 0..sharing.len() {
                for second in (first + 1)..sharing.len() {
                    stitches.push((
                        (sharing[first].0, sharing[second].0),
                        vec![(sharing[first].1, sharing[second].1)],
                    ));
                }
            }
        }
    }

    // порядок обхода `touching` — это порядок рёбер в списках смежности, а он
    // разрешает ничьи в поиске: два равных по стоимости коридора выбираются
    // тем, чьё ребро легло раньше. `std::HashSet` перемешивает обход своим
    // случайным `RandomState`, то есть от запуска к запуску, — сортировка по
    // ключу делает граф (а с ним и найденные пути) воспроизводимым
    let mut touching: Vec<(u32, u32)> = touching.into_iter().collect();
    touching.sort_unstable();

    for (from, to) in touching {
        let weight = nodes[from as usize]
            .center
            .distance(nodes[to as usize].center);
        edges[from as usize].push((to, weight));
        edges[to as usize].push((from, weight));
    }

    if weak_seams > 0 {
        warn!("polymesh: {weak_seams} seams stitched by fewer than two vertices");
    }
    // Вершина шва без пары — не ошибка постройки, а её обычный остаток:
    // глобальным (`seam_points`) задан только контур чанка, а сами препятствия
    // режет и упрощает каждый чанк у себя, и щель шириной в полметра между
    // раздутыми контурами может остаться открытой у одного соседа и закрыться
    // у другого. Пары такой вершине нет, потому что у соседа в этом месте
    // стена, — сшивать нечего, и падать не на чем.
    if blind_vertices > 0 {
        debug!(
            "polymesh: {blind_vertices} seam vertices face a wall on the other side \
             (normal, not an error: the neighbour has no free space there to pair with)"
        );
    }
    // А вот отрезок, оставшийся у соседа цельным ребром, — уже не остаток, а
    // сорванный инвариант: сшитый, он даёт переход, который находится только с
    // одной стороны (см. `verify_seams`), и на этом воронка перестаёт сходиться.
    // Постройка себя спасает — такие отрезки не сшиваются вовсе, шов на них
    // становится стеной, — но в отладочной сборке это повод остановиться и
    // чинить геометрию, а не жить со стеной посреди шва.
    if split_edges > 0 {
        warn!("polymesh: {split_edges} seam segments left unstitched — see stitch_chunks");
    }
    #[cfg(debug_assertions)]
    panic_on_split_seam(first_split, split_edges, grid);
    if !stitches.is_empty() {
        // ровно один вызов на весь меш: он метит индексы номером слоя через
        // `+=`, и второй вызов пометил бы их повторно
        mesh.stitch_mark_and_append(None, stitches, false);
        // переупорядочивание соседей — самая дорогая часть сшивки (разрез
        // заезда 19: 108 из 113 мс `stitch_internals` на Париже). Вершина от
        // вершины не зависит, вход — только чтение слоёв: считаем по вершинам
        // в потоках и применяем серийно — те же списки соседей, что у
        // серийного reorder внутри `stitch_internals`
        let items: Vec<(usize, usize)> = mesh
            .layers
            .iter()
            .enumerate()
            .flat_map(|(layer, layer_)| (0..layer_.vertices.len()).map(move |v| (layer, v)))
            .collect();
        let orders = in_parallel(&items, |&(layer, vertex)| {
            mesh.compute_vertex_order(layer, vertex)
        });
        let mut reordered: Vec<Vec<Vec<u32>>> = mesh
            .layers
            .iter()
            .map(|layer| vec![Vec::new(); layer.vertices.len()])
            .collect();
        for (&(layer, vertex), order) in items.iter().zip(orders) {
            reordered[layer][vertex] = order;
        }
        mesh.apply_neighbor_order(reordered);
    }
    #[cfg(debug_assertions)]
    verify_crossings(mesh, &crossings);
    #[cfg(debug_assertions)]
    verify_seams(mesh);

    ChunkGraph {
        node_of,
        nodes,
        region: graph_regions(&edges),
        edges,
        seam_vertices,
    }
}

/// Компоненты связности графа целиком: номер компоненты для каждого узла.
///
/// Узел графа — компонента **одного чанка**, а связность через швы — это
/// рёбра. «В одной компоненте меша» значит «в одной строке этого списка»:
/// поиск отказывает как раз там, где его концы сели в разные.
fn graph_regions(edges: &[Vec<(u32, f32)>]) -> Vec<u32> {
    let mut region = vec![u32::MAX; edges.len()];
    let mut components = 0u32;
    for root in 0..edges.len() {
        if region[root] != u32::MAX {
            continue;
        }
        region[root] = components;
        let mut stack = vec![root as u32];
        while let Some(node) = stack.pop() {
            for &(neighbour, _) in &edges[node as usize] {
                if region[neighbour as usize] == u32::MAX {
                    region[neighbour as usize] = components;
                    stack.push(neighbour);
                }
            }
        }
        components += 1;
    }
    region
}

/// Разбитый шов: постройка спаслась, не сшив отрезок, но геометрия сломана — в
/// отладочной сборке это повод остановиться. Сообщение длинное сознательно: его
/// читает не только человек, но и агент, которому скормили лог падения, — и по
/// нему должно быть видно, что именно сломано, чем это грозит, что чинить и чем
/// воспроизвести без приложения.
#[cfg(debug_assertions)]
fn panic_on_split_seam(first_split: Option<(Vec2, usize, usize)>, split_edges: usize, grid: UVec2) {
    let Some((point, blind, rich)) = first_split else {
        return;
    };
    let cell = |chunk: usize| chunk_cell(grid, chunk);
    let (blind, rich) = (cell(blind), cell(rich));
    panic!(
        "polymesh: BROKEN CHUNK SEAM GEOMETRY — {split_edges} seam segment(s) had to be \
         left unstitched, first at {point} between chunks {rich} and {blind}.\n\
         WHAT HAPPENED: chunk {rich} has a vertex strictly inside a seam segment that chunk \
         {blind} keeps as one whole edge, and {rich} holds both ends of that segment in a \
         single polygon. Stitching those ends would give {blind}'s edge a crossing into \
         {rich} that {rich}'s own two halves cannot answer — a ONE-WAY SEAM (see \
         `verify_seams`), on which polyanya's funnel stops converging and one query eats \
         memory until the process is killed. `stitch_chunks` defended itself by not \
         stitching that segment: the seam is a wall there, the mesh is safe but poorer.\n\
         WHAT TO FIX: the per-chunk geometry, so both neighbours cut their shared border at \
         the same points — `chunk_layer` (i_overlay clip plus `Triangulation::simplify`, \
         both computed per chunk) and `seam_points` (the global crossings, the only part \
         that is shared today). Do NOT 'fix' this by deleting this assert, by widening \
         `SEAM_EPSILON`, or by stitching the segment anyway.\n\
         NOT THIS FAILURE: an unpaired seam vertex on its own is normal — it means the \
         neighbour has a wall there and nothing to pair with; those are counted separately \
         in the `seam vertices face a wall on the other side` debug line.\n\
         REPRODUCE OFFLINE, no app needed:\n\
         cargo run --release --example polymesh_seam_audit -- <agent radius>\n\
         It prints, per radius, every unpaired seam vertex with its coordinates and both \
         chunks, what each side has within 2 m of it, and where obstacle contours cross \
         that seam line."
    );
}

/// Проверка графа, только в отладочной сборке: **ребро графа обязано иметь
/// переход, которым идёт `successors`** — обе вершины окна шва держат один
/// общий полигон соседнего слоя. Ровно это ищет и сам поиск (`instance.rs`,
/// `other_side`); не найдя, он отбраковывает ребро как cul-de-sac — коридор
/// построен, а цели в нём не достичь, `NoPathInCorridor`. И не только карман
/// останется закрыт: A* предпочтёт такое ребро честному длинному маршруту, и
/// поиск, раньше уходивший в обход, откажет.
///
/// Проверка нужна потому, что концы окон сшивает не сам шов, а отдельный
/// проход по узлам сетки: окно «узел → первая пара» держится сразу на двух
/// проходах, и, разошедшись, они обещали бы маршрут, которого воронка не
/// найдёт. В релизе не существует.
#[cfg(debug_assertions)]
fn verify_crossings(mesh: &polyanya::Mesh, crossings: &[(usize, usize, usize, usize)]) {
    use super::layer_of;

    for &(chunk, neighbour, from, to) in crossings {
        let layer = &mesh.layers[chunk];
        let crossed = layer.vertices[from].polygons.iter().any(|packed| {
            *packed != u32::MAX
                && layer_of(*packed) == neighbour
                && layer.vertices[to].polygons.contains(packed)
        });
        assert!(
            crossed,
            "polymesh graph edge without a crossing: seam window {:?}-{:?} of chunk {chunk} into \
             {neighbour} gave a level-1 edge, but its two vertices hold no common polygon of \
             layer {neighbour} after stitching — the seam chain and the grid-node pass disagree \
             (corner_pair / the node pass in stitch_chunks); do NOT delete this assert",
            layer.vertices[from].coords, layer.vertices[to].coords,
        );
    }
}

/// Проверка сшивки, только в отладочной сборке: **каждый шов обязан быть
/// двусторонним**.
///
/// Именно этот инвариант и ломался, причём молча. `successors` переходит в
/// соседний слой по ребру, у которого обе вершины лежат в одном полигоне того
/// слоя. Если два чанка разошлись в наборе вершин на общей кромке — у соседа
/// ребро цельное, у нас разбитое лишней вершиной надвое, — то переход
/// находится только в одну сторону. Меш при этом выглядит здоровым: путь
/// строится, короткие маршруты проходят, а воронка на длинных перестаёт
/// сходиться, очередь растёт без предела и процесс умирает от OOM. Дешевле
/// уронить постройку здесь с внятным сообщением, чем ловить это потом.
#[cfg(debug_assertions)]
fn verify_seams(mesh: &polyanya::Mesh) {
    use super::{layer_of, polygon_of};

    for (index, layer) in mesh.layers.iter().enumerate() {
        for (number, polygon) in layer.polygons.iter().enumerate() {
            let ring = &polygon.vertices;
            for position in 0..ring.len() {
                let here = &layer.vertices[ring[position] as usize];
                let next = &layer.vertices[ring[(position + 1) % ring.len()] as usize];
                // ребро ведёт в другой слой ровно тогда, когда обе его вершины
                // держат один и тот же чужой полигон — так его находит и
                // `successors`
                let Some(&across) = here.polygons.iter().find(|packed| {
                    **packed != u32::MAX
                        && layer_of(**packed) != index
                        && next.polygons.contains(packed)
                }) else {
                    continue;
                };
                let other = &mesh.layers[layer_of(across)];
                let ring_there = &other.polygons[polygon_of(across)].vertices;
                let mirrored = (0..ring_there.len()).any(|at| {
                    let one = other.vertices[ring_there[at] as usize].coords;
                    let two =
                        other.vertices[ring_there[(at + 1) % ring_there.len()] as usize].coords;
                    (one == here.coords && two == next.coords)
                        || (one == next.coords && two == here.coords)
                });
                assert!(
                    mirrored,
                    "polymesh seam is one-way: edge {:?}-{:?} of polygon {number} in layer {index} \
                     leads into polygon {} of layer {}, which has no matching edge — the two \
                     chunks cut their shared border differently (see SEAM_QUANTUM, seam_points)",
                    here.coords,
                    next.coords,
                    polygon_of(across),
                    layer_of(across),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Дыра в списке пар — выброшенный стежок (`unstitchable`) или непарная
    /// вершина — делает соседние в списке вершины НЕсоседними на шве. Общий
    /// полигон у них при этом остаётся: кольцо одного выпуклого полигона
    /// держит весь участок целиком. Ребро графа уровня 1 обязано считаться по
    /// кольцу, иначе оно обещает переход через несшитый отрезок — `successors`
    /// его не находит, `bounded_path` отдаёт `None`, и пешка с оптимальным
    /// маршрутом через этот шов навсегда получает `PathfindingError`.
    #[test]
    fn a_gap_in_the_seam_pair_list_is_not_a_graph_edge() {
        // один выпуклый полигон, у которого сторона на шве (x = 100) разбита
        // на три ребра четырьмя коллинеарными вершинами
        let corners = [
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 0.0),
            Vec2::new(100.0, 10.0),
            Vec2::new(100.0, 20.0),
            Vec2::new(100.0, 30.0),
            Vec2::new(0.0, 30.0),
        ];
        let vertices = corners
            .iter()
            .map(|&point| polyanya::Vertex::new(point, vec![0, u32::MAX]))
            .collect();
        let ring = (0..corners.len() as u32).collect();
        let layer = polyanya::Layer::new(vertices, vec![polyanya::Polygon::new(ring, false)])
            .expect("layer");

        // вершины 1 и 4 — концы дыры: соседние в отфильтрованном списке пар,
        // но на шве между ними ещё две вершины
        assert!(
            shared_polygon(&layer, 1, 4).is_some(),
            "признак «общий полигон» на дыре даёт ложное «отрезок свободен»"
        );
        assert!(
            shared_edge_polygon(&layer, 1, 4).is_none(),
            "через несшитый участок шва перехода нет — ребра графа быть не должно"
        );
        assert_eq!(
            shared_edge_polygon(&layer, 1, 2),
            Some(0),
            "соседние на шве вершины по-прежнему дают ребро"
        );
    }

    /// `same_point` сравнивает квадрат расстояния с квадратом допуска, то есть
    /// сам допуск — метры (`SEAM_EPSILON`), а не `SEAM_EPSILON²`.
    #[test]
    fn the_seam_tolerance_is_a_distance_not_its_square() {
        let origin = Vec2::ZERO;
        assert!(same_point(origin, Vec2::new(SEAM_EPSILON * 0.9, 0.0)));
        assert!(!same_point(origin, Vec2::new(SEAM_EPSILON * 1.1, 0.0)));
        // а квадрат допуска (1e-6 м) — это не допуск: такая точка ещё «та же»
        assert!(same_point(
            origin,
            Vec2::new(SEAM_EPSILON * SEAM_EPSILON, 0.0)
        ));
    }

    /// Два слоя, один шов — и готовый граф: как в мире, только вручную.
    /// Левый чанк — два свободных прямоугольника с препятствием между, правый
    /// свободен только напротив верхнего. Шов x = 100: у левого на нём четыре
    /// вершины — узлы (100, 0) и (100, 100) плюс (100, 40) и (100, 60); у
    /// правого — вершина (100, 60) и узел (100, 100).
    ///
    /// Первая половина — пин: окно «узел → пара» — настоящий отрезок шва, обе
    /// его вершины сшиты (узел — проходом по узлам сетки, пару — сам шов), и
    /// без концов в цепочке верхний прямоугольник левого не связан с правым
    /// вовсе. На таких окнах сидят карманы в углах чанков (№90: 471 из 481).
    ///
    /// Вторая — сторож: у нижнего прямоугольника левого по ту сторону шва
    /// препятствие, вершины на узле (100, 0) у правого слоя нет, конца нет, и
    /// окно «нет общего полигона по обеим сторонам» ребра не даёт.
    #[test]
    fn seam_ends_close_the_graph_chain_only_where_both_layers_hold_the_node() {
        let left_points = [
            Vec2::new(0.0, 0.0),
            Vec2::new(100.0, 0.0),
            Vec2::new(100.0, 40.0),
            Vec2::new(0.0, 40.0),
            Vec2::new(0.0, 60.0),
            Vec2::new(100.0, 60.0),
            Vec2::new(100.0, 100.0),
            Vec2::new(0.0, 100.0),
        ];
        let right_points = [
            Vec2::new(100.0, 60.0),
            Vec2::new(200.0, 60.0),
            Vec2::new(200.0, 100.0),
            Vec2::new(100.0, 100.0),
        ];
        // каждой вершине — её собственные полигоны плюс свободный слот, как у
        // слоя из построения
        let layer = |points: &[Vec2], rings: &[&[u32]]| {
            let vertices = points
                .iter()
                .enumerate()
                .map(|(index, &point)| {
                    let mut own: Vec<u32> = rings
                        .iter()
                        .enumerate()
                        .filter(|(_, ring)| ring.contains(&(index as u32)))
                        .map(|(polygon, _)| polygon as u32)
                        .collect();
                    own.push(u32::MAX);
                    polyanya::Vertex::new(point, own)
                })
                .collect();
            let polygons = rings
                .iter()
                .map(|ring| polyanya::Polygon::new(ring.to_vec(), false))
                .collect();
            polyanya::Layer::new(vertices, polygons).expect("layer")
        };
        let left = layer(&left_points, &[&[0, 1, 2, 3], &[4, 5, 6, 7]]);
        let right = layer(&right_points, &[&[0, 1, 2, 3]]);
        let components = vec![components_of(&left), components_of(&right)];
        let mut mesh = polyanya::Mesh {
            layers: vec![left, right],
            ..Default::default()
        };

        let graph = stitch_chunks(
            &mut mesh,
            UVec2::new(2, 1),
            Vec2::new(100.0, 100.0),
            &components,
        );

        // узлы: 0 — нижний прямоугольник левого, 1 — верхний, 2 — правого
        assert_eq!(graph.nodes.len(), 3);
        assert_eq!(graph.node_of, vec![vec![0, 1], vec![2]]);
        let neighbours =
            |node: usize| -> Vec<u32> { graph.edges[node].iter().map(|&(next, _)| next).collect() };
        assert!(
            graph.edges[0].is_empty(),
            "a stretch whose far side is an obstacle gives no edge"
        );
        assert_eq!(
            neighbours(1),
            vec![2],
            "the window node → pair must be a graph edge"
        );
        assert_eq!(neighbours(2), vec![1]);
        assert_eq!(graph.region, vec![0, 1, 1]);
    }
}
