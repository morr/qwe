# Polymesh — polygonal routing, misses and divergence

The routing half of the polygonal navmesh; the build, the seams and the stitch are in
`references/polymesh.md`. The summary lives in `CONTEXT.md` (Navigation).

## Polygonal routing

**Polygonal routing** (`Backend::search` → `polymesh::search_polymesh`; `find_path_polymesh` is its
`.ok()`) — with the Polymesh backend on, both dispatchers route through the polygonal mesh.
**While the mesh is still building** (0.3–20 s, the agent-radius modes — the range
lives in `navigation/mode.rs`) `Pathfinder::mode` is `Mesh(Pending)`
and the grid serves the request — the same fallback shape HPA* uses while
`NorthstarGrid` builds.

A path is a **world-space polyline** (`Movable::path: VecDeque<Vec2>`,
`PathfindingResult::path: Option<Vec<Vec2>>`). polyanya's `Path::path` omits the start, so `find_path_polymesh` prepends it; the grid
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

A **missed goal is `PathfindingError`, not a fallback**: with a non-zero agent radius a
target picked by tile passability can land inside an inflated obstacle. The cost of that
choice is visible in the speed panel as `answers: N/frame, X % failed` — a pawn whose
own position is off-mesh fails *every* repath and stands still, so the number is worth
watching.

**A miss names itself** (`search_polymesh` → `Result<Vec<Vec2>, PolymeshMiss>`;
`find_path_polymesh` is its `.ok()`): the verdicts are a `CONTEXT.md` term (*Miss verdict*;
the tally counter — `references/pipeline.md`), and the rustdoc of `PolymeshMiss` says what
each one means.

**A pocket is where `ComponentsApart` comes from** — a component of the mesh other than
the portal's that grid-free tile centres seat into (`PolymeshBuild::seat` — a `CONTEXT.md`
term, *Seat*). The grid reaches a pocket — targets are sifted by tile passability — and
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
ends in the graph's seam chain (`references/polymesh.md`, **The chain the edge loop walks runs corner to corner**); №91 closed it in `stitch_chunks` — not in the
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
`docs/decisions.md`).** The rule and its traps: species-behavior, "A failed search waits for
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
so the two meet. Misses over the ladder (`examples/audit/polymesh_miss_audit`, 600 queries,
the seeded set of `polymesh_bench`): 0.5 % at 0.2–0.3, 1.0 % at 0.4, 1.7 % at 0.6,
2.7 % at 0.7, then the cliff — 6.7 %, 12.3 %, **20.7 % at 1.0**, where 47 % of goals no
longer sit on the mesh at all and 88 % of the misses are the goal walled in, not a
search that ran out. Physics agrees with the number: a human is 0.5 m across
(`HUMAN_SIZE` is the doubled, readable size), so 0.6 is already twice the real body.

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
on a stall detector (`STALL_LIMIT`: 512 pops in a row without `f` rising), and on our chunk seams that detector never
fires: the rings are many and short, `f` rises between them and resets the counter.
Belgorod, radius 0.2, a 2.6 km corridor of 3010 polygons: 111 647 of 133 317 pops were
exact repeats, the budget ran out and the game panicked; with dedup always on it is 26 ms.
Cost on healthy searches is noise (Tula, 1000 queries, `polymesh_bench`: 10.52 vs
10.31 ms mean, 82 vs 77 worst, same RSS). Belt and braces on top:
`bounded_path` is the **only door to polyanya** — the corridor branch included, via that
`get_path_on_layers` (the blocking `path_on_layers` is not used, its internal
limit counts the whole mesh and cannot be interrupted). The external work budget scales
to the open polygon count (the constants' doc in `path.rs`), and an exhausted budget is a **panic in
every build**, with both endpoints in the message: a diverging search must kill the
game so the geometry (or the degenerate start/goal, or the search spinning its own
repeats — the Belgorod case above) gets fixed, not
silently eat the async pool — live symptom of the silent version was demons frozen at
the portal, an idle-looking pipeline and 400 %+ CPU. Third layer — the **live** receiver's alone:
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
reaches. The other three `AsyncComputeTaskPool` sites (`map/fences.rs`, `navigation/northstar.rs`,
`movement/pathfinding.rs`, read in link 156) have no `catch_unwind` either and die the same way
through their own `check_ready`, but their bodies hold nothing a live map trips: fence meshing
reaches only bounds-checked indices, `total_cmp` sorts and i_overlay adapters that assert on NaN
or absurd extents; the northstar build reaches `bevy_northstar`'s «at least 3» builder guards and
`set_nav` inside its own bounds; a path search reaches the budget panic at `path.rs:391` on
purpose (every build) and otherwise only mesh/graph consistency unwraps — an off-grid tile or a
NaN position comes back as `None`, never as a panic. Third-party `debug_assert!`s on these paths
are unwound in release builds.
