# Polymesh — the polygonal navmesh (build, seams, stitch)

Detail behind `navigation/polymesh/`; the search, its misses and the divergence fixes are
in `references/polymesh-routing.md`. The summary lives in `CONTEXT.md` (Navigation).

## Poly navmesh

**Poly navmesh** (`navigation/polymesh/`) — a *polygonal* polyanya mesh
triangulated from the same vector sources the grid fill rasterizes, recovering the
fidelity the 2 m grid loses (bridge curbs, narrow waterways). While the Polymesh backend
is on and the mesh is built, **it is the pathfinding backend** — see
`references/polymesh-routing.md`. It is on **by default**, and the grid is the fallback while it builds;
why `show` is off by default — the `PolymeshDebug` doc.

The whole fill order collapses into one boolean (`i_overlay` difference):
union(water ∪ non-culvert waterways ∪ buildings ∪ walls ∪ fences minus their road gaps ∪
**outer** bridge curb bands) − union(bridge decks ∪ passages), where the areas' **ring holes
enter the union reversed** so NonZero subtracts them, clipped to the map rect **outset** by
`POLYMESH_MAP_EDGE_MARGIN` (an inset clip would leave a walkable sliver along the map edge for
paths to sneak around a river; polyanya digests obstacles crossing its outer boundary —
triangle walkability is a point-in-polygon test of the triangle center), then CDT via
`polyanya::Triangulation`.

**The agent radius is inflated here, before the CDT, and never by
`Triangulation::set_agent_radius`** — that call is made nowhere in `src/`. polyanya inflates
each obstacle ring on its own (`input/triangulation.rs::inflate_obstacles`, a `.map()` over
the interiors) and does **not** union the result; on a city map that is always an invalid
input — neighbouring houses stand 30–40 cm apart, contours inflated by 0.2 m intersect, and
CDT gets a self-intersecting constraint set whose adjacency no longer matches the geometry.
The funnel then loops on it: measured on `examples/bench/polymesh_bench`, at radius 0.2 query
#131 hangs forever and eats all the memory, at radius 0 the same 300 queries pass. Instead
every outer contour of the boolean is offset by `inflate_ring` (the same miter offset the
road ribbons use) and the results are unioned again — the union also resolves the
self-intersections miter leaves on sharp reflex corners.

**What the union costs is not cell density** (journal 64): the inflated contours carry
only buildings, water and walls — the densest Paris cell holds 121 contours against
`DENSE_MIN` — so the shadow quadrant split (`union_of_dense`) is dead weight here,
and the phase cut shows the price sits in the single serial final union of the cell
results (~226 ms of Paris's ~245 ms stage, grouping ~1 ms, the parallel cell pass
~28 ms). Merging the cell results in 4×4 blocks first moved it nowhere (~185+25 ms) —
i_overlay over merged figures is near-linear, there is no superlinear raw-sweep wall
like the shadows had (journal 25). The chunked build stays 0.05–0.7 s across cities;
the seconds in «polymesh build 0.3–20 s» are the flat single-layer mode. Candidate
closed, do not re-open without a new mechanism.

**Every polyline is collapsed at `DEGENERATE_SPAN` (1 cm) before it reaches
`miter_offsets`** — both the band outlines (`ribbon_outline`) and the agent-radius
inflation (`inflate_ring`); the zero-length step, where it comes from and why the
renderer's own merge is not reused: the constant's doc, `build.rs`.

**A ring hole is not an obstacle, but a hole of the *result* still is.** The input holes
are subtracted the way the grid's `row_spans` subtracts them (reversed contour + NonZero,
so a shed mapped inside a courtyard raises the winding back to +1 and stays solid); what
is dropped is a hole the *union* still has after the carves — `shape.first()` keeps only
outer contours, everywhere: the union output, the `obstacles` kept for the overlay, and
the per-chunk clip. That is exactly `prune_unreachable`'s verdict — a courtyard with no
arch is a pocket nothing reaches. The distinction is load-bearing for **islands**: Île de
la Cité and Île Saint-Louis are inner rings of the `natural=water` multipolygon "La
Seine", and Paris's portal hint (`MAP_CENTER_PORTAL_POS`) stands on the first of them.
Dropping the input hole buried the whole island — `contains(portal) == false`, every
street on it painted blocked by the overlay — while the grid walked it fine. Subtracting
it instead makes the island a hole of the water region, and the bridge decks then cut the
water ring open, so the island joins the outer contour. No bridge, no opening: an island
nothing reaches stays a dropped hole, as it should. **One case where the two verdicts
part:** the portal standing inside the pocket. `prune_unreachable` measures reachability
*from the portal*, so there the grid keeps the pocket and prunes the rest of the map,
while the mesh still drops it — the whole walkable world is off-mesh. That is the replay
yard (`world_fixtures::crowded_yard`: one building over the whole map, the yard its only
hole, the portal in the middle) — its mesh is 234 empty layers, and
`tests/determinism.rs::a_run_on_a_frozen_mesh_backend_replays_after_a_restart` runs on
it (link 152; the pin says what it does and does not hold). Pinned by
`polymesh::tests::an_island_is_walkable_once_a_bridge_reaches_it`;
`examples/audit/polymesh_start_area` checks every city's **snapped** portal against the
mesh — 21 of 21 on it: 13 at №77 (both navtiles) and №153's re-run (radius 0.2, 2026-12-18:
`free by the grid` 519–978 of 1 064 per city, the largest snap move 109 m in Kaluga), the
other 8 at №157 (radius 0.2, 2026-12-19; `free by the grid` 542–903, the largest snap move
325 m in London; New York carries 8 empty chunk layers of 234 — water: the harbour south of
the Battery `[(1, 3), (2, 3)]`, the East River `[(9, 8), (10, 10), (9, 12)]`, the Hudson's
column with its piers `[(0, 10), (0, 11), (0, 12)]`; the per-cell census of №158 found 0
grid-free tile centres in all eight, 2026-12-19). A city without a cache is
fetched without the app: `cargo run --example polymesh_empty_layer_repro -- 0.2 <slug>` from
the repo root (the binary does not start directly — dynamic bevy needs cargo's rpath). The precondition exists in the cached set —
Belgorod's yard behind a 0.30–0.40 m passage holds 1 490 grid-free tile centres — so what
keeps the portal out of such yards is where the hints fall, not a check. The probe lines
are two verdicts: `off the mesh: the probe seats nowhere, no path searched` — the probe
point itself is off the mesh, reachability untested — and `NO PATH` — seated on the mesh,
cut off from the portal. Berlin's four probes all read the former while 742 lattice
points reach.

Deliberate deltas from the grid: the **diagonal seal pass has no analogue** (patches
raster corner-contact only), and deck/joining widths are **verbatim** — the grid's
`±tile·√2` corrections compensate wandering tile centers, which vectors don't have.
The deck carve is therefore `road.width`, the carriageway the renderer fills, *not*
the grid's `width + curb`: the curb bands live just outside the carriageway, and a
carve that wide eats half of the barrier it is supposed to leave standing.
Not a delta: **walls and watercourses end round like the grid's capsule** (since №76;
`references/grid-fill.md`).
The grid's **outward probe** — which curb tile is an interior seam of a composite
bridge (carriageway + its sidewalk way, mapped separately) and which is the outer
boundary — becomes the direct vector statement of the same intent: each way's curb
bands **minus the full drawn bands of every other bridge way and the ribbons of the
joining roads**. Covered by a neighbour ⇒ interior seam ⇒ open; uncovered ⇒ outer
edge ⇒ blocks. On a big city that
is hundreds of bridges, not a few dozen — the differences alone were 1.21 s on Paris
(408 bridges) before the AABB prefilter and the parallel chunks
(`footprint::CurbCoverage`, journal 22); the coverage rule itself is unchanged.

**A joining road opens the curb and nothing else** — the grid's rule, and since №76
the mesh's too. The grid only refrains from blocking the curb tiles a joining road's
panel covers (`references/grid-fill.md`); it never opens water, a building or a wall
under that road. So the road's ribbon (`road.width`, butt-ended like the grid's
rectangle — the `+tile·√2` chain allowance is a raster need) is subtracted **from the
curb bands, next to the other bridge ways' bands** (`blocker_shapes`), never from the
global carves. As a carve it cut through whatever lay along the road — exactly on tile
centres, 1 973 house tiles and 641 water tiles stood under joining roads in Paris, 630
and 33 in Moscow, one house and three stream tiles in Tula; all zero after the change.
Pinned by
`parity_tests::a_joining_road_opens_the_curb_and_nothing_else_in_both_fills`.

**What the two fills disagree about, measured** (№76; every tile centre of the map,
radius 0.2, exact predicate — the centre lies on the mesh, `nearest_free_point(p) ==
Some(p)`). «Grid blocked, mesh on» is the known deltas; what is left of it — 83 tiles in
Paris and 22 in Moscow, under a building and under no carve — is not broken down. Tula
42 080 = seal 34 020 + pockets the grid's prune closed 6 206 + curbs (a bridge narrower
than a tile, or a composite one's interior seam) 1 592 + the deck strip outside the
grid's shortened carve 209 + stream bends 53. Paris 112 335 = seal 73 416 + pockets
33 867 + curbs 1 860 + deck over water
2 788 + deck over houses 314, the rest under 100. Moscow 199 423 = seal 177 917 +
pockets 15 533 + curbs 2 635 + deck over water 2 580 + deck over houses 716, the rest
under 100. «Grid on, mesh off» — 57 909 / 99 295 / 103 008 — is the inflation ring.
Before №76 the first column also carried the joining roads' cuts (4 / 2 614 / 663 tiles)
and the cut-off ends of streams and walls (7 / 0 / 5), and 33 / 368 / 55 grid-free tiles
hid in them; they are the ordinary inflation ring now. Mesh build time did not move:
162–169 → 162 ms on Tula, 832 → 822–851 on Paris, 618 → 586 on Moscow (test profile,
single runs, ±3 %); an after → before → after of the dev-profile build on Berlin and
Paris stayed inside the run-to-run spread (worst reading, by the minimum: +1.8 % on
Paris, +0.3 % on Berlin).

**Conditional and async**: nothing builds while the Polymesh backend is off
(`PolymeshDebug`, persisted). **At world entry the build comes from the load thread's polymesh lane**
(`map/prepare.rs::polymesh_lane` → `build_polymesh_for`, handed to `PolyNavmesh::set_ready` in the
`Done` branch — the async build never starts). **The panel key rides with the build**
(`PolymeshBuild::built_for`; `set_ready` copies it verbatim — the field's doc — so a panel radius changed mid-load
is *not* satisfied by the ready mesh and the first Playing frame starts the regular async
rebuild — pinned in `polymesh::tests`); in-game rebuilds (the radius slider)
still run on `AsyncComputeTaskPool`
(`PolyNavmesh`,
cleared by `navigation::clear_map_backends` on `OnExit(AppState::Playing)` alongside
`NorthstarGrid` — map-derived state leaves with the scene, the world-lifecycle skill).
A radius-slider step supersedes the in-flight build, and superseding **cancels** it
through an `Arc<AtomicBool>` — the same machinery `NorthstarGrid` uses and for the same
reason: the task body is synchronous, so dropping the `Task` throws away the result but
not the work. Measured on Tula: **~5 s at radius 0, ~20 s at any non-zero radius** (the
obstacle inflation dominates), and one drag across the slider queues a build per step —
without the flag five superseded builds ran all cores to completion.

**Chunked by default** (`POLYMESH_CHUNK_TARGET_METERS` = 400 m, capped at `MAX_CHUNKS` = 240
layers): the map is cut into a grid of polyanya layers stitched along seams computed
once in world coordinates, and the search runs over the chunk graph. Now that the
divergence is fixed (see `references/polymesh-routing.md`) the hierarchy is the default, and it wins on both
numbers (Tula, 500 queries, radius 0.2, `examples/bench/polymesh_bench`): **build 0.31 s vs
5.72 s** flat — each chunk triangulates from its own small edge set — and **5.66 ms
mean / 43 ms worst vs 6.18 / 104**, same misses. `QWE_POLYMESH_CHUNK_M` set larger than
the map returns the flat single layer, which is how "hierarchy's fault" is told apart
from "geometry's fault". The flag's validation at launch (`src/flags.rs`; `ui-panels`,
"Launch flags"), the floor of `chunk_grid` and the degenerate-side trap it guards: the
`chunk_grid` doc, `polymesh/mod.rs`.

**Where the numbers live** — the split between `settings.rs` and `navigation/polymesh/`:
`CONTEXT.md`, *Cross-references*.

**A level-1 node is a connected component of one chunk, not the chunk** (`ChunkComponents`,
`GraphNode`, `node_of` in `polymesh/mod.rs`; the flood fill is `stitch.rs::components_of`,
over shared **edges** — two polygons pinched at a single vertex are not neighbours for
polyanya's `successors` either, and a vertex fill would promise a passage the search cannot
find). A chunk cut in two by a river is therefore two nodes, and the graph never joins them:
an edge is only ever built between components of two *neighbouring* chunks, out of the seam
chain `stitch_chunks` walks — the paired vertices and the two seam ends (see below) — so
nothing inside a chunk is connected by fiat. That is also
what makes the graph the **reachability answer**: with more than one layer polyanya skips
its island check (`vendor/polyanya/src/lib.rs`, `if self.layers.len() == 1`, marked `TODO`;
the polled search in `async_helpers.rs` carries the same gate), so on a chunked mesh
`astar` returning `None` in `polymesh/path.rs` *is* the verdict "unreachable" and there is
nothing under it that would say so. A flat mesh is the other way round: one layer, the baked
islands fire, and there is no graph at all.

**The corridor is the route plus a corner fill** (`PolymeshBuild::corridor`): the
low-level polyanya query sees only the chunks of the components the level-1 A* walked, every
other layer blocked — *and* the fourth chunk of each 2×2 block the route turns in. Chunks
are joined four-connected (an edge is a shared seam **segment**, not a point), so a diagonal
is always a staircase A→B→C; with only those three open the free region has a reflex
corner, the shortest path must round its vertex, and that vertex is a chunk grid node.
polyanya's funnel lands on it *exactly* — with a non-empty `blocked_layers` any vertex
touching a blocked layer counts as a corner — and on screen dozens of paths converge on
one point and radiate out of it (`Show` + movepath). `examples/audit/polymesh_corner_audit`
counts it: on Tula (400 queries, radius 0.4) a bend exactly on a grid node fell from
**40.9 % of paths to 16.2 %** with the corner fill, 7.2 → 3.15 m per bend, path length
against the straight line 1.090 → 1.061 (a flat mesh gives 1.037). It is paid for in
open area — the corridor grows from 9.6 to 12.9 chunks and `polymesh_bench` goes
5.61 → 6.23 ms mean, 45 → 75 ms worst, same misses — and only routes with a turn pay.
The added chunk is the expensive kind: it sits *on* the straight line to the goal, so
its polygons carry the smallest heuristic and get expanded first, all of them.
Opening the whole ring of neighbours instead, or filtering turns by "the straight
start→goal line touches that chunk", were both measured and rejected (the filter saves
a few percent of the time and gives back most of the bends).

**The polyline is then string-pulled** (`smoothed` / `segment_clear`): a waypoint is
dropped when the straight cut past it lies wholly on the mesh, tested by walking
polygons — not by sampling, which would step over a gap between buildings. The walk
crosses seams the way polyanya's own `successors` does (the polygon shared by both
endpoints of an edge), and it is deliberately conservative: an ambiguous crossing
(exactly through a vertex, a start that never sat on the mesh) counts as blocked.
Two subtleties cost a full debugging round each, both because **every waypoint is a
mesh vertex**: the walk must start from a point a centimetre *along* the segment (a
vertex belongs to several polygons, and the one localisation returns can be behind the
cut — the walk then finds no exit and reports "clear" without moving; that let 10 % of
smoothed segments run through blocks, one for 3.2 km), and a crossing at the very end
of the segment is an arrival, not an exit. Corridor and smoothing fix *different*
things and are both kept: the corridor shortens the route (1.090 → 1.061), smoothing
removes the bend that remains (16.2 % → 5.1 % of paths, 20 bends over 396 paths) and
costs 0.3 ms of the 6.5 ms mean.

**The chunk outline is built to come out bit-identical on both sides, and three mechanisms
do it** (`seams.rs`). `seam_points` collects every crossing of an obstacle contour with a
grid line once for the whole map and hands both neighbours the same list. `SEAM_STEP_METERS`
= 20 m subdivides each side on top of that: without it CDT puts a vertex on the outer
contour only where an obstacle touches it, two neighbours share nothing but the chunk
corners, and the stitched polygons become neighbours *through a point* instead of along an
edge — the search then walks garbage adjacency, measured at **140 GB in seconds**. Both the
grid node and the subdivision point are computed as a function of the node index and the
step (`node_coord`, `seam_point`), never as `origin + lerp`: `x*s + s` and `(x+1)*s` are
different f32 numbers, and the funnel compares its interval ends to vertex coordinates by
exact equality, so a last-bit disagreement on every seam stops it converging (a minute to
OOM on a map of two walls). `SEAM_QUANTUM` = 1 cm is the grid all of it is rounded onto —
nodes, corners, subdivision points, crossings, and every clipped obstacle vertex
(`build.rs::chunk_layer`) — because the two neighbours cut their shared border in separate
i_overlay calls that return last-bit-different points; an unpaired vertex there leaves the
seam **one-way**, and on that asymmetry the funnel again stops converging and the process
dies of OOM. Pinned by `seams::tests::neighbouring_chunks_share_the_seam_bit_for_bit`.

**Seam vertex sets are allowed to differ** between two neighbours, and the stitch is
written for that. Only the chunk *outline* is global (`chunk_outline`, above); the obstacles
themselves are clipped, simplified and triangulated per chunk, so a half-metre slit
between inflated contours can stay open in one chunk and close in its neighbour, and
spade can split a boundary edge at an intersection only one side knows about. A vertex
without a partner is therefore normal (Tula: 0–9 per map depending on radius, logged as
`seam vertices face a wall on the other side`) — an earlier `debug_assert` demanding
zero was measuring an invariant that never held, and it killed the build task whenever
the radius slider landed on the wrong value.
What is *not* allowed is a **one-way seam** (`verify_seams`), and `unstitchable` keeps
it impossible by construction: an unpaired vertex is dangerous exactly when it sits
strictly inside a segment the blind side keeps as a whole edge **and** the rich side
holds both ends of that segment in one polygon — then stitching would hand the
neighbour's edge a crossing its own two halves cannot answer. Such a segment is left
unstitched (both ends dropped, since stitching addresses vertices, not edges), and in a
debug build that is a **panic**: the mesh saved itself, but the geometry is broken and
the dev build says so at once. The message is written to be read by an agent handed the
log — what broke, what it costs, which functions to fix, what *not* to do, and the
offline repro (`examples/audit/polymesh_seam_audit -- <radius>`, which prints both counts per
radius with coordinates). The sample it names is collected under `debug_assertions`
only. On Tula the assert fires on none of the nine slider radii — usually the extra
vertex splits the polygon too, so no shared polygon survives and nothing one-way can
form.

**A gap in the pair list is therefore normal, and the level-1 graph edge is measured
against the polygon ring because of it** (`shared_edge_polygon`). Unpaired vertices
never enter `pairs`, and `unstitched.dropped` removes cancelled stitches from it, so two
entries adjacent in the list need not be adjacent on the seam. "Both ends lie in one
polygon" lies on such a gap — one convex polygon's ring spans the whole stretch — and
the graph would promise a crossing over an unstitched segment: `successors` would not
find it, `bounded_path` returns `None`, and every pawn whose cheapest level-1 route uses
that edge gets a permanent `PathfindingError`. Ring adjacency is exactly what
`successors` looks for and `verify_seams` checks, and on a healthy seam it is the same
test: polygons are convex after `merge_polygons`, so the vertices they carry on the seam
line are consecutive in the ring.

**The chain the edge loop walks runs corner to corner** (№91). The loop walks
`[corner pair, pairs…, corner pair]`: an end
enters only when **both** layers hold a vertex on that node (a node under an obstacle has
none), and the same ring-adjacency test is asked on both sides, so a stretch broken by an
unpaired vertex still gives nothing. A debug build refuses a graph edge its window cannot
cross (`verify_crossings`: both vertices of the window must hold a common polygon of the
neighbour layer after the stitch — the predicate `successors` uses). A false edge does not
merely keep a pocket shut: A* would prefer it to a longer honest route, and the funnel would
answer `NoPathInCorridor` where the search used to succeed.

**`mesh.bake()` sits between the layers and the stitch.** After `merge_polygons`, which
starts by un-baking and runs per chunk inside `chunk_layer` — and, the load-bearing half,
strictly *before* `stitch_chunks`: `Mesh::bake` says it "must be called before stitching"
and `Layer::bake` "must be called on an unstitched layer", because `bake_islands_detection`
walks `vertex.polygons` while stitching rewrites exactly those indices through
`U32Layer::from_layer_and_polygon` (the same reason `components_of` runs before the stitch).
The build does not end there: the stitch and then `set_search_delta` / `set_search_steps`
follow. Baking is what makes the mesh queryable at scale: without it point location
is a linear scan over every polygon, twice per query, and an unreachable goal burns the
full `polygons.len() * 10` budget instead of failing at once on the island check.

A chunk can come out **fully blocked** — a river, a solid block of buildings, and the
layer has zero polygons. That is legal, and `polymesh chunked … N layers fully blocked`
counts them: New York has 8 of 234 at radius 0.2 (the cells are listed under *Poly navmesh*),
every other city of the panel has none. Such a layer
is deliberately left *un-baked* — with polyanya 0.16's bvh2d, building the finder over an
empty shape list recursed forever and killed the process with a stack overflow in the
`AsyncComputeTaskPool` worker. The guard in `Layer::bake_polygon_finder` was upstreamed
as vleue/polyanya#152 and ships with the vendored master (0.17 also moved the finder
from bvh2d to an rstar `RTree`); every reader of `baked_polygons` already branches on
`None` into the linear scan, which over zero polygons correctly answers "not on the
mesh". Repro, every city of the panel: `examples/audit/polymesh_empty_layer_repro.rs`.
