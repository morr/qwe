# Polymesh — the polygonal navmesh and routing

Detail behind `navigation/polymesh/`. The summary lives in `CONTEXT.md` (Navigation).

## Poly navmesh

**Poly navmesh** (`navigation/polymesh/` — `build.rs` builds the mesh, `seams.rs`
computes the shared chunk borders, `stitch.rs` sews the layers together, `path.rs`
searches the result; Nav tab — `ui/navigation/`) — a *polygonal* polyanya mesh
triangulated from the same vector sources the grid fill rasterizes, recovering the
fidelity the 2 m grid loses (bridge curbs, narrow waterways). While the Polymesh backend
is on and the mesh is built, **it is the pathfinding backend** — see **Polygonal
routing** below. It is on **by default** (`PolymeshDebug::enabled`): the polygonal
search is the world's navigation, and the grid is the fallback (while the mesh builds,
and when the Nav tab is switched back to `Navmesh` by hand). `show` defaults
to *off* for the same reason — a default-on backend with a default-on overlay would
bury a fresh install's city under polygon edges.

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
The funnel then loops on it: measured on `examples/polymesh_bench`, at radius 0.2 query
#131 hangs forever and eats all the memory, at radius 0 the same 300 queries pass. Instead
every outer contour of the boolean is offset by `inflate_ring` (the same miter offset the
road ribbons use) and the results are unioned again — the union also resolves the
self-intersections miter leaves on sharp reflex corners. The per-chunk triangulation
repeats the statement (`build.rs::chunk_layer`): the radius is already baked into the
contours, so `set_agent_radius` is not called there either.

**What the union costs is not cell density** (journal 64): the inflated contours carry
only buildings, water and walls — the densest Paris cell holds 121 contours against
`DENSE_MIN`'s 512 — so the shadow quadrant split (`union_of_dense`) is dead weight here,
and the phase cut shows the price sits in the single serial final union of the cell
results (~226 ms of Paris's ~245 ms stage, grouping ~1 ms, the parallel cell pass
~28 ms). Merging the cell results in 4×4 blocks first moved it nowhere (~185+25 ms) —
i_overlay over merged figures is near-linear, there is no superlinear raw-sweep wall
like the shadows had (journal 25). The chunked build stays 0.05–0.7 s across cities;
the seconds in «polymesh build 0.3–20 s» are the flat single-layer mode. Candidate
closed, do not re-open without a new mechanism.

**Every polyline is collapsed at `DEGENERATE_SPAN` (1 cm) before it reaches
`miter_offsets`** — both the band outlines (`ribbon_outline`) and the agent-radius
inflation (`inflate_ring`). On a zero-length step `miter_offsets` substitutes `Vec2::X`
for the missing normal, and the vertex offset turns by up to 180° (a band running west
swaps its two edges) or spikes out to `MITER_LIMIT · half_width`. The zero-length step
does not come from OSM — no cached city has two identical adjacent nodes, the shortest
way step measured is 1.3 cm — it comes from f32: i_overlay's integer grid (~4 µm at map
scale) is finer than an f32 ulp out there (0.2–0.5 mm), so a boolean micro-edge is
returned as a repeated vertex, and a derived centerline (a bridge curb band, itself
`miter_offsets` output) already reaches a 0.49 mm step in Paris. The renderer's own
merge (`width / 4`, `MeshBuilder::push_ribbon`) is deliberately **not** reused: on a
16 m primary that is 4 m, and the mesh footprint would drift away from the grid fill's.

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
the repo root writes the cache and the snapshot through the game's load door (the binary
does not start directly — dynamic bevy needs cargo's rpath). The precondition exists in the cached set —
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
Not a delta: **walls and watercourses end round like the grid's capsule** (since №76 —
`extended_ends`, the same helper the arch uses; a butt-cut ribbon left 7 tiles of dry
ground past Tula's stream ends and 5 of passage past Moscow's wall ends).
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
(`PolymeshDebug`, persisted — on by default, so the usual path *is* a build on entering
the world). **At world entry the build comes from the load thread's polymesh lane**
(`map/prepare.rs::build_polymesh_for`, handed to `PolyNavmesh::set_ready` in the
`Done` branch — the async build never starts). **The panel key rides with the build**
(`PolymeshBuild::built_for` — stamped by the lane under the snapshot panel, by the panel
task under its own key; `set_ready` copies it verbatim, so a panel radius changed mid-load
is *not* satisfied by the ready mesh and the first Playing frame starts the regular async
rebuild — pinned in `polymesh::tests`); in-game rebuilds (the radius slider)
still run on `AsyncComputeTaskPool`
(`PolyNavmesh` resource: `PolymeshBuild` + generation counter + in-flight task,
cleared by `navigation::clear_map_backends` on `OnExit(AppState::Playing)` alongside
`NorthstarGrid` — map-derived state leaves with the scene, the world-lifecycle skill).
`PolymeshBuild`
carries the obstacle contours next to the mesh on purpose: polyanya stores only
**walkable** polygons, so without them the overlay could not paint what is blocked.
Those contours are the **inflated** ones, kept after the offset-and-union step, so the
overlay fill sits flush against the mesh edges — there is no agent-radius gap to read
off the screen and no radius left to subtract a second time.
A radius-slider step supersedes the in-flight build, and superseding **cancels** it
through an `Arc<AtomicBool>` — the same machinery `NorthstarGrid` uses and for the same
reason: the task body is synchronous, so dropping the `Task` throws away the result but
not the work. Measured on Tula: **~5 s at radius 0, ~20 s at any non-zero radius** (the
obstacle inflation dominates), and one drag across the slider queues a build per step —
without the flag five superseded builds ran all cores to completion. Checks sit before
each long stage (boolean, clip, `as_navmesh`, `merge_polygons`); inside `i_overlay` and
`spade` there is nowhere to look.

**Chunked by default** (`POLYMESH_CHUNK_TARGET_METERS` = 400 m, capped at `MAX_CHUNKS` = 240
layers): the map is cut into a grid of polyanya layers stitched along seams computed
once in world coordinates, and the search runs over the chunk graph. Now that the
divergence is fixed (see below) the hierarchy is the default, and it wins on both
numbers (Tula, 500 queries, radius 0.2, `examples/polymesh_bench`): **build 0.31 s vs
5.72 s** flat — each chunk triangulates from its own small edge set — and **5.66 ms
mean / 43 ms worst vs 6.18 / 104**, same misses. `QWE_POLYMESH_CHUNK_M` set larger than
the map returns the flat single layer, which is how "hierarchy's fault" is told apart
from "geometry's fault". The flag is a row of the launch flag table (`src/flags.rs`;
`ui-panels`, "Launch flags"): a value that is not a length (`0`, negative, `nan`, `inf` —
all of them parse as `f32`) fails the launch with the flag's name and the value, at
startup rather than inside the background build. A positive one is raised to
`CHUNK_MIN_METERS` = 1 m. `chunk_grid`'s own parameter keeps the fallback to
`POLYMESH_CHUNK_TARGET_METERS` for a degenerate value (tests pass one), because `map / 0`
saturates `as_uvec2` to `u32::MAX`, the `u32` product wraps back under the cap, and the
build used to be handed a `u32::MAX × u32::MAX` grid (a multiply-overflow panic inside
the async task in dev).

**Where the numbers live.** The world-scale ones are in `settings.rs` with the
`POLYMESH_` prefix — `POLYMESH_SEARCH_DELTA`/`_STEPS`, `POLYMESH_MAP_EDGE_MARGIN`,
`POLYMESH_CHUNK_TARGET_METERS`, `POLYMESH_FLAT_CHUNK_METERS`. **`POLYMESH_AGENT_RADIUS_*`
is not among them**: it is a slider range, it clamps `PolymeshDebug::agent_radius` on the
read (`PolymeshDebug::radius`), so it lives in `polymesh/mod.rs` beside that resource —
the tolerance above still sets its ceiling, and that doc comment names it across the
module boundary. What stays beside its own
code is what is a rule of the algorithm rather than a knob over the world: `MAX_CHUNKS`
(polyanya's 8-bit layer index), the f32 tolerances (`SIMPLIFY_EPSILON`, `SEAM_QUANTUM`,
`SEAM_EPSILON`, `WALK_EPSILON`, `WALK_PROBE`), `SEAM_STEP_METERS`, the search budget
(`SEARCH_POPS_PER_POLYGON`, `SEARCH_STEPS_PER_POLL`, `MIN_SEARCH_POLLS`) and `COST_SCALE`.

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
one point and radiate out of it (`Show` + movepath). `examples/polymesh_corner_audit`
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
offline repro (`examples/polymesh_seam_audit -- <radius>`, which prints both counts per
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

**The chain the edge loop walks runs corner to corner** (№91). Before, the loop read
`pairs.windows(2)` alone, and the two end stretches of every seam — chunk node → first paired
vertex, last paired vertex → next node — never got an edge, although both ends of each are
stitched (the node by the separate grid-node pass, the pair by the seam itself) and
`successors` crosses them like any inner edge. A region whose only seam frontage was such a
stretch — it sits in a chunk's corner — was a level-1 component of its own: 471 of the 481
pockets of the №90 census. Now the loop walks `[corner pair, pairs…, corner pair]`: an end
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
counts them: New York has 4 of 140, every other city of the panel has none. Such a layer
is deliberately left *un-baked* — with polyanya 0.16's bvh2d, building the finder over an
empty shape list recursed forever and killed the process with a stack overflow in the
`AsyncComputeTaskPool` worker. The guard in `Layer::bake_polygon_finder` was upstreamed
as vleue/polyanya#152 and ships with the vendored master (0.17 also moved the finder
from bvh2d to an rstar `RTree`); every reader of `baked_polygons` already branches on
`None` into the linear scan, which over zero polygons correctly answers "not on the
mesh". Repro over all six cities: `examples/audit/polymesh_empty_layer_repro.rs`.

## Polygonal routing

**Polygonal routing** (`Backend::search` → `polymesh::search_polymesh`, the one body both
dispatchers in `movement/pathfinding.rs` spawn; `find_path_polymesh` is its `.ok()`, called
by the benches, the audits, the demos and the parity tests) — with the Polymesh backend
on, both dispatchers route through the polygonal mesh and the `PathfindingAlgorithm` cycler
is bypassed.
**While the mesh is still building** (0.3–20 s, the agent-radius modes — the range
lives in `navigation/mode.rs`) `Pathfinder::polymesh_build()` is `None`
and the grid serves the request — the same fallback shape HPA* uses while
`NorthstarGrid` builds.

A path is a **world-space polyline** (`Movable::path: VecDeque<Vec2>`,
`PathfindingResult::path: Option<Vec<Vec2>>`), always including its start point: the
consumer drops the first waypoint and reads a single-element path as "already there".
polyanya's `Path::path` omits the start, so `find_path_polymesh` prepends it; the grid
backends still return tiles and the dispatcher maps them through `tile_center`, so both
look identical downstream.

**The snapped start is a waypoint, not a silent jump.** `locate` seats both ends of the
request on the mesh and the funnel runs from the *seated* point, so a polyline that opened
with the pawn's raw position had one leg no one checked — the funnel vouches for its own
links, `smoothed` only for the shortcuts it makes. When the seat moved the start,
`find_path_polymesh` keeps it as the second point: the unchecked part is then the snap hop
alone, at most the endpoint tolerance long. The mesh cannot do better on its own — inflation
band and real wall are the same "not on the mesh" to it, and a seat can still land across a
barrier thinner than the tolerance (a bridge curb, a sliver surviving the polygon
difference); the un-inflated truth lives in the grid `Navmesh`, which the search does not
hold.

**Seating an endpoint is a ladder of three steps** (`PolymeshBuild::locate`), not one round
tolerance: `get_closest_point` with the chunk hint (`Coords::on_layer` — straight into that
layer's BVH instead of a linear scan over all of them), then the same call *without* the
hint (right at a seam the free space may already be across it, in the neighbour), then
`get_closest_point_towards(point, the other end of the same request)` — a straight walk
towards the partner in `POLYMESH_SEARCH_DELTA` steps that **does not check what it crosses**.
The third step buys the case the rings structurally cannot reach (they are arcs, not
circles — see *Endpoint tolerance* below), and for a start it means "step towards the goal
through whatever is in between"; it is only safe because the seat then enters the polyline
as its own point. Read the miss numbers with that ladder in mind: the **96 % → 0.6 %** pair
is from `26b016a`, *before* the towards-step existed (`546f6d0`, a day later); the radius
ladder further down is measured *with* it; and `examples/audit/polymesh_miss_audit`
classifies a seat through `nearest_free_point`, which has only the first two steps — its
`walled` verdict is stricter than what `locate` actually manages.

The **goal stays a tile** (`MovableState`, `PathfindingRequest`,
`MovableReachedDestinationEvent`): it is the identity that discards a stale answer and
the arrival test. Only waypoints became metric. The polygonal query therefore starts at
the pawn's real `SimPosition` and ends at `tile_center(end_tile)`.

A **missed goal is `PathfindingError`, not a fallback**: with a non-zero agent radius a
target picked by tile passability can land inside an inflated obstacle, and polyanya
only snaps endpoints within `search_delta * (search_steps - 1)` (0.1 m by default). The cost of that
choice is visible in the speed panel as `answers: N/frame, X % failed` — a pawn whose
own position is off-mesh fails *every* repath and stands still, so the number is worth
watching. How that percentage is computed — the dispatcher's `AnswerTally`
(`references/pipeline.md`).

**A miss names itself** (`search_polymesh` → `Result<Vec<Vec2>, PolymeshMiss>`;
`find_path_polymesh` is its `.ok()`): `StartOffMesh` / `GoalOffMesh` — an end deeper than
the seating ladder; `ComponentsApart` — both ends seated, in different components of the
level-1 graph; `NoPathInCorridor` — the graph promised a route and the funnel found none
in the open corridor. The verdict rides `PathfindingResult::missed` into `AnswerTally`,
whose `pathfinding/failed_apart` counter holds the third class: the share of `X % failed`
that a geometry fix can remove. The rest of `failed` is an end under an inflated contour,
which the next target heals.

**A pocket is where `ComponentsApart` comes from** — a component of the mesh other than
the portal's that grid-free tile centres seat into (`PolymeshBuild::seat`: the seat within
the circular tolerance and the component holding it; `seat.position == point` is the exact
"on the mesh"). The grid reaches a pocket — targets are sifted by tile passability — and
the mesh does not, so every request across the pocket's rim fails.
`examples/audit/polymesh_pocket_audit` censuses the pockets per city and attributes each
pocket's **door** (the nearest tile seated in another component) by querying it on the
**flat** mesh down a radius ladder: open on the flat mesh at the live radius ⇒ **seam**
(the hierarchy's fault); open only at a smaller radius ⇒ **inflation** (a passage under
`2 × radius` that a tile centre still clears); closed even at radius 0 ⇒ **fill rules**
(the grid sees a door the mesh never had).

**The seam class was the corner stretch of a chunk seam, and it is closed** (radius 0.2, the
13 cached cities). №90's census before the fix: 481 pockets — **471 seam**, 4 inflation
(1 990 tile centres, three quarters of them one Belgorod yard behind a 0.30–0.40 m passage),
6 fill-rule pockets (257 tile centres); every one of the 471 seam doors lay within one
subdivision step (20 m) of a **chunk node**, free on both sides, with every seam vertex
paired and no stitch dropped — the Paris garden of №77's lattice ((1301, 1301), 298 tile
centres; door 6.4 m from the node (1266.7, 1315.4)) among them. The cause was the missing
ends in the graph's seam chain (above); №91 closed it in `stitch_chunks` — not in the
inflation or the tolerances. After: **10 pockets, 0 seam** — the same 4 inflation (Belgorod
1 / 1 490, Moscow-East 2 / 489, Paris 1 / 11 tile centres) and the same 6 fill-rule ones
(Rostov 1 / 58, Moscow-East 1 / 15, Paris 2 / 85, Berlin 2 / 99); Tula's mesh is one
component where it had 34 holding tile centres, and the stitch line of Tula counts 1 620
graph edges where it counted 1 462. A pocket still `seam` with a door within 20 m of a
chunk node would be a residue of another kind (an unpaired vertex inside an end stretch, a
per-chunk clip or simplify that disagrees with the flat build) — its own analysis, not a
tolerance.

**What the class costs live** (Tula, 200k, demon cap 3500, ×30 asked, default start view,
radius 0.2; the counters are cumulative over the run): the young world has none — the
first 200k–300k answers fail by `StartOffMesh` only. The class arrives with the storm and
stays. A 1.2M-answer run (≈950 sim-s, the kills still mounting) ended at 3.8 % of answers,
93 % of failures (45 409 of 48 954); a 10.9M-answer run of the same scenario settled, once
the kills had stopped, at **~2.4 % of every answer, two thirds of every failure** (284 845
of 442 818; `GoalOffMesh` 1.2 % of answers, `StartOffMesh` 0.25 %, `NoPathInCorridor` 0
throughout) — the number №65 saw as "1.7–3.1 % failed", and the reason a short probe reads
zero. That world emptied by answer ~3M (184 331 humans killed, 15 624 escaped), and in the
demon-only world after it the class kept its rate: the late misses are **wandering**
demons whose target tile sits in a pocket — picked by grid passability, refused by the
mesh, re-requested from the rim. 12 497 distinct start → goal pairs, and the top six —
three goal tiles inside Tula's pockets 24, 10 and 35, two start tiles each — hold
116 000 of them, 15–22 thousand apiece: the repath loop the plan's step (в) is about, in
its wander face as much as its chase one. After №91, same scenario, 10.7M answers:
`ComponentsApart` **0** and `NoPathInCorridor` 0 — every miss together is 1 519 (0.014 % of
answers: `StartOffMesh` 1 221, `GoalOffMesh` 298), all of it in the young world; between
2.8M and 10.7M answers not one search failed. The loop lost its fuel: a demon whose target
sits in a former corner pocket now gets its path.

That reading was one run's luck. The №92 probe — the same two receivers, the tally split
by who asked (`DemonChaseTag`, any other demon, `HumanFleeTag`, a calm human; live mode,
200k, cap 3500, speed 30, one fresh launch per city) — found the loop alive after №91 on
the other miss classes, and the census pockets its smaller part. Per run, failures of
chasing demons as `GoalOffMesh` / `ComponentsApart`: Tula, a second run, 25 596 failures on
3.2M answers (0.80 %; 13 878 / 0; three stuck demons in the empty world — two chasers of
one victim and a wanderer — where №91's run had had 1 519); Belgorod 334 391 (10.4 %;
242 649 / 82 872); Moscow East 273 067 (8.8 %; 260 040 / 11 064); Paris 3 294 201 on 4.8M
(68.6 %; 3 262 368 / 12 680). Once the kills stop, the misses are 97–99 % **chasing**
demons in the three pocket cities (the wandering face 0.4–2.4 % of the failures) and
55–67 % in Tula: 45 of 66, 60 of 109 and 642 of 676 chasing demons stood still
re-requesting, 20–35 failures a second each at ~60 fps — one per two frames: the frame
rate, not the throttle, sets the rate in live mode. At Belgorod's inflation pocket stood
12 of its 60; at Moscow's, two; at Paris's, none. The victims sampled over BRP (eleven of
eleven, four cities) are `HumanFleeTag` + `FarTag` humans standing `Idle` 8–36 m from
their chasers: far-tier fleers holed up where the mesh has nothing under the goal tile.
The pockets were never the loop's main fuel — a victim the mesh cannot seat is.

**The chase face of that loop is closed by rule (2026-12-11, decision 44 in
`docs/decisions.md`).** A chasing demon no longer re-requests on every tick after a miss:
the retry waits for `DEMON_CHASE_REPATH`, the second retry without a path ends the chase
(`ChaseAction::Unreachable`), and the victim carries a `ChaseBan` that acquisition and the
switch rung skip — until its tick, or until it moves more than `CHASE_BAN_RADIUS` off the
spot it was given up at (`lift_chase_bans`). The rule and its traps: species-behavior, "A failed search waits for
the throttle". What it does **not** touch is the wandering face — a demon whose own start
is off the mesh (`StartOffMesh`) keeps re-picking wander targets — and the human mirror
(`human/decide.rs`: a fleeing human with a lost path re-asks past its throttle; measured
empty in №92, 2–408 failures a run). A miss here still costs what it cost: the change is
in how often the demon asks again.

Coasting and the demon lunge's `line_of_sight` stay **grid** tests: they are cheap
guards against walking into a wall, not path searches.

One knob exists only because the default fails at city scale, measured on Tula
(40 199 polygons after merging, 20 000 pawns, 30×):

- **Endpoint tolerance** (`POLYMESH_SEARCH_DELTA * (POLYMESH_SEARCH_STEPS - 1)` = 0.75 m, a bit under half a
  navtile — the rings run `0..steps` at radius `delta * step`, so the last one is the third,
  not the fourth, and each is an arc of `step/(step+1)` of the turn, swept **clockwise from
  +Y**, whose *first* hit wins, not its nearest — at the last step that leaves a quarter
  turn, the sector from due west back to due north, never sampled at all
  (`Layer::get_closest_point_inner`)). polyanya
  defaults to 0.1 m, half the minimum agent radius, and that is not enough: 80 % of wander
  targets are building outline vertices, and the grid calls a tile passable when its
  centre clears the polygon by a centimetre. **96 % of requests failed** with the
  default against 3.5 % on the grid; at 0.75 m it is **0.6 %**.

**`contains` is tolerant by the first ring only.** The endpoint ladder walks four rings;
`PolymeshBuild::contains` — what `Backend::walkable().allows` asks — stops at one:
polyanya's `Layer::get_point_location` tries the point and eight probes at
±`POLYMESH_SEARCH_DELTA` (0.25 m; 0.35 m diagonally), so a point up to 0.25 m inside an
obstacle is still *on-mesh*. Measured on Tula at the default radius 0.2: about 57.5
thousand grid-free tile centres are exactly off-mesh yet pass `allows` — the inflation is
smaller than the ring, so at 0.2 it does not exist for the passability check. The
strictness the rescue relies on holds only for a radius above the ring
(`polymesh::tests::a_point_within_the_agent_radius_of_a_wall_is_off_the_mesh` runs at
1.0, which the slider cannot reach); the concession itself is pinned by
`an_inflation_below_the_localisation_ring_is_invisible_to_contains`.

**The in-flight cap is not a polymesh knob** — there is one limit for both backends;
its rationale lives with the dispatcher (`references/pipeline.md`).

The same arithmetic sets the **ceiling of the agent radius slider**
(`POLYMESH_AGENT_RADIUS_MAX` = 0.6, range 0.2–0.6): the tolerance rescues a goal that
sits inside the inflation by less than 0.75 m, and the inflation grows with the radius,
so the two meet. Misses over the ladder (`examples/polymesh_miss_audit`, 600 queries,
the seeded set of `polymesh_bench`): 0.5 % at 0.2–0.3, 1.0 % at 0.4, 1.7 % at 0.6,
2.7 % at 0.7, then the cliff — 6.7 %, 12.3 %, **20.7 % at 1.0**, where 47 % of goals no
longer sit on the mesh at all and 88 % of the misses are the goal walled in, not a
search that ran out. Physics agrees with the number: a human is 0.5 m across
(`HUMAN_SIZE` is the doubled, readable size), so 0.6 is already twice the real body.
The audit is the tool for that question — it splits each miss into an endpoint that
never sat on the mesh and one that sat in another connected component.

**Divergence, resolved twice over.** A single search used to allocate unbounded memory
(flat ~3 GB, then past 17 GB in seconds, OS kill): polyanya's iteration budget caps
only queue *pops* while `successors` pushes fans of nodes unchecked. Fixed at the root:
exact node repeats — same polygon, root and interval — are deduplicated, killing the
cycle where a corner vertex on a seam's collinear edge chain spins equal-cost nodes
around its polygon ring forever (root_history only drops strictly worse nodes). That fix
was born in the vendored copy and upstreamed as vleue/polyanya#151 (merged reworked, via
a search-node arena), like the immediate `NotFound` return (#150) — both now arrive with
the vendored master itself. What stays a **local `QWE:` patch** in `vendor/polyanya` (a
`[patch.crates-io]` path dep) is `Mesh::get_path_on_layers` — the polled search honoring
blocked layers with `Coords` ends, which upstream does not have — and two more:
**dedup from the first pop** (`SearchInstance::new`, `recording: true`) and the
**empty-layer skip** in the unhinted branch of `Mesh::get_closest_point_on_layers`
(`get_closest_point_inner` walks a layer's polygons, so a layer holding nothing can
never answer; a sparse mesh — the replay yard, one working layer among 234 — paid every
unhinted `seat_here` fallback a walk of all of them, and its 96-tick run went from
≈25 s to ≈1.5 s on the skip with the same fingerprint, link 152; the empty layer is
pinned in `a_chunk_fully_covered_by_an_obstacle_builds_an_empty_layer`).
The #151 rework gates the dedup
on a stall detector (`STALL_LIMIT`: 512 pops in a row without `f` rising — the
`stalled_pops`/`last_f` fields stay only to keep the upstream diff small and the test
constructors in `lib.rs` compiling), and on our chunk seams that detector never
fires: the rings are many and short, `f` rises between them and resets the counter.
Belgorod, radius 0.2, a 2.6 km corridor of 3010 polygons: 111 647 of 133 317 pops were
exact repeats, the budget ran out and the game panicked; with dedup always on it is 26 ms.
Cost on healthy searches is noise (Tula, 1000 queries, `polymesh_bench`: 10.52 vs
10.31 ms mean, 82 vs 77 worst, same RSS). A search spending tens of pops per open polygon
while the Tula set spends ~1.3 is the signature of this class — count repeats of the full
node key before blaming the budget. Belt and braces on top:
`bounded_path` is the **only door to polyanya** — the corridor branch included, via that
`get_path_on_layers` (the blocking `path_on_layers` is not used, its internal
limit counts the whole mesh and cannot be interrupted). The external work budget scales
to the open polygon count (40 pops each, min 4096 polls — 10 was measured on the flat
mesh and starved healthy long corridor routes, which converge at ×2; see
`examples/audit/polymesh_budget_repro`), and an exhausted budget is a **panic in
every build**, with both endpoints in the message: a diverging search must kill the
game so the geometry (or the degenerate start/goal, or the search spinning its own
repeats — the Belgorod case above) gets fixed, not
silently eat the async pool — live symptom of the silent version was demons frozen at
the portal, an idle-looking pipeline and 400 %+ CPU. A one-way seam (`verify_seams`)
panics in debug for the same reason. Third layer — the **live** receiver's alone:
`PathfindingTask` carries its spawn time, and `listen_for_pathfinding_tasks` panics on a
task older than `PATHFINDING_TASK_HANG_SECS` — a search hung in any *new* way (a lock, a
loop in another backend) surfaces as a crash, never as pawns quietly standing still. The
spawn time is wall-clock from dispatch, so the age **includes the wait in the pool's FIFO** —
behind the other searches in flight (≤ `MAX_PATHFINDING_IN_FLIGHT`) and behind the northstar
and polymesh builds, one pool thread each; the oldest age of a saturated storm is about *in
flight × mean search ÷ free threads*. The live world measures no wait of its own (the
deterministic receiver's `sim/wait_*` is the other branch), so the margin is read by a
temporary probe (`.chain-run/hang159/` — `probe159.patch`). Measured in the
Paris@0,4 / 200k / cap 3500 storm (звено №159): oldest age 1,6 s against searches of
≤ 6,9 ms, up to 664 in flight and ~7 000 queued — 12× under the limit. A 25–27 s SIGSTOP of
the whole process did **not** trip it, at 80–200 tasks in flight: on resume the pool answers
before the live receiver's first poll, and the check runs only on a task still pending.
The deterministic receiver (`apply_pathfinding_results`) has no such deadline on purpose: it
waits in `block_on`, and a wall-clock assert would make a replay depend on the machine —
there a hang of that new kind is a stall, not a crash. The budget panic above is
unaffected: it fires on the pool thread in both modes. Measured after the fix: 2000 chunked queries,
0.7 % missed, 5.3 ms mean, 42 ms worst, flat memory.

The panel's own build is the one panic nothing catches: `sync_polymesh_build` runs
`build_polymesh` on an `AsyncComputeTaskPool` task, and a panic there (the one-way-seam assert on
Paris at agent radius 0.4, link 155) is re-raised by the next `check_ready` in
`poll_polymesh_build` — a resumed payload, so the log holds one panic record, the worker's, and
no second one for the main thread. The whole process exits with 101 one frame later; there is no
old mesh to keep playing on. The load-lane build of the same radius is the soft case — see the
`world-lifecycle` skill.

The panel build is not the only uncaught task — it is the only one with a panic real data
reaches. The other four `AsyncComputeTaskPool` sites (`map/fences.rs`, `navigation/northstar.rs`,
`movement/pathfinding.rs`, read in link 156) have no `catch_unwind` either and die the same way
through their own `check_ready`, but their bodies hold nothing a live map trips: fence meshing
reaches only bounds-checked indices, `total_cmp` sorts and i_overlay adapters that assert on NaN
or absurd extents; the northstar build reaches `bevy_northstar`'s «at least 3» builder guards and
`set_nav` inside its own bounds; a path search reaches the budget panic at `path.rs:391` on
purpose (every build) and otherwise only mesh/graph consistency unwraps — an off-grid tile or a
NaN position comes back as `None`, never as a panic. Third-party `debug_assert!`s on these paths
are unwound in release builds.
