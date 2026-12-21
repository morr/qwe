---
name: navigation-deep
description: Use when working on navigation or movement internals in qwe — the navmesh fill (bridge curbs, waterways, passages), pathfinding backends (A*/HPA*/northstar, polymesh), the request/dispatch/task pipeline, repath/coasting, rescue, pawn separation and destination slots. Deep detail behind CONTEXT.md's Navigation and Simulation sections.
---

# Navigation & movement — deep detail

This is the detail layer behind the **Navigation** and crowd parts of the
**Simulation** summaries in `CONTEXT.md`. The invariants (fill order, what blocks and
what doesn't, no corner cutting) live there; this file is the map — what exists, where
it lives, which reference carries the mechanism.

Five deep dives live next to this file and are read on demand:

- `references/grid-fill.md` — the grid navmesh fill mechanics: fences and their gaps,
  default gates, bridge curbs, waterways and culverts, passages, row-spans, the portal
  snap.
- `references/pipeline.md` — the dispatcher and backend internals: the northstar build
  and its mode branch, `Backend` collection, `NavMode`, the in-flight cap.
- `references/polymesh.md` — the polygonal navmesh: build, chunking/seams/stitching,
  corridor + string-pulling.
- `references/polymesh-routing.md` — the polymesh search: endpoint seating, the miss
  verdicts and the pockets behind `ComponentsApart`, the `contains` concession, the
  divergence fixes and the vendored polyanya; read it before touching
  `navigation/polymesh/path.rs`, a miss verdict, or a rescue that asks the mesh.
- `references/crowd.md` — pawn separation (all rules and their measured reasons, the
  separation lab) and destination slots.

When a change here introduces or retires a concept, update the matching summary bullet
in `CONTEXT.md` and the detail here in the same change.

## Navtile size

A `CONTEXT.md` term (**Navtile**, under Coordinates & units); the parse's side of it —
osm-map `references/parse-seam.md`.

**The northstar chunk scales with the tile** to stay 50 world metres — 25 tiles at 2 m, 50 at
1 m. With the chunk pinned at 25 tiles a 1 m build took ten times longer (~14 s → ~140 s,
measured on the 5600 × 3700 map of that time).

Cost of 1 m, measured on that same map: northstar build ~1.3× longer (~14 s vs ~11 s),
HPA* ×1.7 CPU, +1.6 GB RSS; the build's absolute numbers and their history — the module
doc of `northstar.rs`. A change to the navtile size is simulation input — it breaks a
replay in flight (`determinism`).

## The grid navmesh

A `CONTEXT.md` term (**Navmesh**) — the type, its storage contract and the split of the
work by role.

- **Fill order matters** (`fill_from_mapdata`): water areas block → **linear waterways
  block** (all but culverts) → **bridge curbs block** → **bridge decks carve passable
  strips back** (`bridge=yes` roads) → buildings block → walls block → **fences block,
  minus their gaps** → **building passages carve back through them**. One line per rule;
  the mechanics of every one — `references/grid-fill.md`:
  - **fences and their gaps** (`fill_fences`, `footprint::fence_gaps`) — the gap kinds,
    the mask-cut-not-carve idiom, the drawn-vs-blocking fence;
  - **default gates** (`open_sealed_fences`, stored in `MapData` as `FenceLine::gates`) —
    the pocket/door rule, the street-side pick, the gate rounds and spacing;
  - **bridge curbs and deck carves** (`fill_base`, `BridgeBands`) — the outward ownership
    probe, the carve short of the curb, the seal pass;
  - **linear waterways, culverts exempt** (`WaterLine::tunnel`) — the culvert portal cap;
  - **a rasterized polyline is a 4-connected chain** (`set_polyline`) — the centerline
    walk and why;
  - **building passages** (`PASSAGE_MAX_WIDTH`) — carved last, width-capped, end-extended
    half a width in both fills;
  - **row-span rasterization** (`row_spans`) — holes subtracted as intervals;
  - **ordinary roads and rails never touch the grid** — the fill only subtracts; rendering
    and rasterisation are independent paths over one `RoadLine`;
  - **prune_unreachable and the portal snap** (`reach.rs`, `snap_portal_position`) —
    4-connectivity, the ring search and its cap. The gates-then-prune pair is normally one
    call (`open_gates_and_prune`), but the loader's overlapped load (a hidden entry fence
    bucket, `prepare::build_overlapped_world`) splits it across lanes keeping the order:
    `open_sealed_fences` on the navmesh lane, then `prune_unreachable` + `drop_gate_scratch`
    on a second wave — the prune starts only after the gates lane joins, so a sealed plot
    with a door still opens before its pocket is thrown away.
- **PortalPos** — a `CONTEXT.md` term (the city's `*_PORTAL_POS` is only a hint); the
  snap mechanics — `references/grid-fill.md`.

## Viewport — the value the gates ask

**`Viewport`** (`camera.rs`) — what the value *is*: a `CONTEXT.md` term (**Viewport**,
under Coordinates & units).

**It has no `Default`, on purpose** — the `Backend` precedent: a placeholder frame would
quietly claim half the map is on screen and every gate would pass. A stand that raises
the gates inserts the resource itself, and `sync_viewport`
inserts it on the first frame in the game.

**Seven gates use it and each keeps its own margin on purpose**, because each asks a
different question: warmup (`loading.rs::poll_warmup`) counts what the player can
actually see; the pathfinding dispatcher, separation and the human camera LOD
(`human/lod.rs`) share `VIEW_MARGIN`, so pawns at the edge do not stall on a small camera
move; the silhouette resize pass (`silhouette/mod.rs::resize_silhouettes_on_zoom`)
refreshes the silhouettes standing in the frame first, so a
silhouette at the edge counts as visible; the
movepath and door gizmos add wide margins because debug drawing wants context around
the frame.

**None of them asks for the camera any more** — they take `Res<Viewport>`. The one place
that still does is `sync_viewport`, and there the `PanCamera` half of `Single<&Transform,
(With<Camera2d>, With<PanCamera>)>` is load-bearing: a `dev::OffscreenShotEvent` raises a
second `Camera2d` for `WARMUP_FRAMES` frames and one more, and a `Single` matching two
entities makes
the executor skip the system **silently** — which used to mean those frames with no
dispatch and, at 30×, dozens of ticks with no separation, every time a screenshot was
taken. Now it means the same frames on a slightly stale frame, which nothing can see.
The filter is still what keeps the
offscreen camera out; a headless world that raises `ViewportPlugin` must put `PanCamera` on
its camera for the same reason it spawns a `PrimaryWindow`. A stand with no camera at all
inserts the resource instead.

## Backends & the pipeline

- **PathfindingAlgorithm** (`navigation/astar.rs`) — runtime-switchable resource, cycled
  in the Nav tab; **its default is HPA\***, the rest stay switchable for comparison. The
  numbers and the fallback —
  `references/pipeline.md`.
- **NorthstarGrid** (`navigation/northstar.rs`) — `bevy_northstar` `OrdinalGrid` built
  once from the final navmesh, wrapped in `Arc`. Until it lands the dispatcher **falls back to flat A\*** for
  HPA*/Theta* requests; **only the selected backend is built** (`northstar_wanted`). The
  crate traps, the recorded divergence and where the build starts and why —
  `references/pipeline.md`.
- **Backend** (`navigation/backend.rs`) — the active backend as one cloneable `Send`
  snapshot: the grid navmesh Arc + the selected algorithm (+ the northstar hierarchy once
  built), or the polymesh overriding all of it. One snapshot, two writers (live re-takes
  per frame, deterministic frozen at `WorldStarted`), one collector — the write/collect
  mechanics, the answer diagnostics, the `SimPipeline` residency rule —
  `references/pipeline.md`.
- **NavMode** (`navigation/mode.rs`) — the backend question as a value, the only place
  the four resources are combined (`Pathfinder::mode`); a value, not a resource, taken
  fresh by each consumer. The truth table and the mode branch of the northstar build —
  `references/pipeline.md`.
- **PathfindingRequest → dispatcher → PathfindingTask** (`movement/`) —
  `Movable::to_pathfinding` only queues a `PathfindingRequest`;
  `dispatch_pathfinding_requests` turns requests into `AsyncComputeTaskPool` tasks; a
  `CONTEXT.md` term. The internals
  (`queue_key`, the pause and zoom economics, the `Added`-filter re-target rule, the
  repath reply lag) — `references/pipeline.md`.
- **The step itself** (`movement/step.rs::step_along_path`) — all five rules of one
  pawn-step (arrive, coast, hold, steer, slide) as one function over plain values that
  touches no `Entity`, `Commands` or query — the same shape as `human::decide` /
  `demon::decide`; the module doc of `step.rs` says the rest.
  Both course changes the step makes on its own are gated on passability, which is what
  the `Walkable` argument is for: coasting **halts** on an impassable tile, steering is
  **dropped for that tick** and the pawn walks its plain course. `slide` is not gated —
  it is a lab knob, off by default, and only ever shortens the step.
- **Coasting** (`step_along_path`) — an entity whose path is exhausted while the
  state is still `Pathfinding` keeps moving along `Movable::last_direction` (the
  direction of its last step) as long as the tile ahead is passable; a zero vector,
  a wall or the map edge ends the coast (tag removed). Arrival is not
  coasting: state `Moving` + empty path still means `to_idle` — a wanderer must stop
  at its destination. Before coasting, 26–42% of fleeing humans stood at any instant
  at 30× (measured); the reply (`to_moving`) or `PathfindingError` ends the coast.
  When the reply lands, up to `REPATH_TRIM_LIMIT` (`settings.rs`) leading waypoints are
  dropped — the drift it answers and why each drop is geometry-gated: the constant's doc.
- **Rescue** (`movement::rescue_from_impassable`) — a pawn standing on an impassable tile
  moves to the nearest free point (`Walkable::nearest_free_point`); the ways in, the
  trigger and the two steps of the landing — the rustdoc of `movement/systems.rs` and of
  `Walkable::nearest_free_point` (`navigation/backend.rs`).
  **What counts as free is the active backend** (`Backend::walkable()`); `contains` is
  tolerant by the first ring only (`references/polymesh-routing.md`).
  The same `allows` re-checks the mesh snap of the first step
  (`.filter(|&snapped| self.allows(snapped))`), so the mesh answer can never
  land a pawn on a blocked grid tile — a failed re-check falls through to the ring search.
  **`allows` and the search's seating of a start are two different tests, and a pawn can
  fall between them.** **The search's own verdict outranks `allows`**:
  `accept_answer` treats a `StartOffMesh` answer as a stuck pawn whenever the pawn's
  current position does not seat (`Walkable::seats_on_mesh`) and hands it to
  `rescue_unseatable`. Measured after the
  rule, same city and age: wanderer start misses 7 505 → 25 per run (Paris: 7 419 → 62),
  241 seat rescues (Paris: 588), every one cured in place — median 2.2 m, the farthest
  7.4 m and 23.8 m — and only 0 and 2 of them on a spot `allows` calls free.
  `rescue_trapped_entities` is `rescue_from_impassable` as a full pass — `allows` and
  `nearest_free_point`, **not** the seating test above, so a pawn on a tile centre that
  passes `allows` without seating is not its customer. It runs in exactly one place:
  **every completed mesh build**, the first frame of a world included (the rustdoc of
  `rescue_trapped_entities`). It arms nothing
  for the far slice's lift (`Movable::ground_stale`, `species-behavior`): `allows` is
  stricter than the grid-only `coast_allows`, so whoever the scan leaves in place passes
  that check too.
  It is also the **head of the `Update` movement chain** — explicitly `.before`
  `human::pick_wander_targets` and, through the chain, before
  `dispatch_pathfinding_requests` (`movement/mod.rs`); the first frame of a world, the
  empty pass and the radius change — the schedule comment in `movement/mod.rs` and the
  rustdoc of `rescue_trapped_entities`.
- **tiny_city / parity tests** (`map/world_fixtures.rs`, `navigation/parity_tests.rs`) —
  one `MapData` fixture with a zone per fill-rule class — the Paris start-area incident
  class among them. The parity
  tests build BOTH fills from it and assert identical verdicts on reachability pairs
  and single-point probes; the grid side runs fill + `prune_unreachable` from the
  `portal` landmark because the mesh drops unreachable pockets at build time. Probes
  stand farther from edges than one navtile and the agent-radius inflation, so the
  tests compare fill rules, not discretisation. ~50 ms per test — they run in every
  `cargo test`, unlike the offline audits that need a downloaded city.
- **pathfinding_bench** (`examples/bench/pathfinding_bench.rs`) — offline comparison of all six
  algorithms without booting Bevy: reads the OSM cache, rebuilds the navmesh exactly as
  the map-load thread does, and replays that *same* seeded task list per algorithm. Run it
  after touching `successors`, costs, or the navmesh fill.
- **line_of_sight_bench** (`examples/bench/line_of_sight_bench.rs`) — offline price of the
  grid ray (`navigation::line_of_sight`) against candidate walks, per ray family (wander,
  flee, lunge). Every candidate is first compared verdict by verdict with the library
  function: a variant claimed to be equivalent must give 0 mismatches, or the example exits
  with 1 — a replacement for the ray keeps that gate, because a different verdict is a
  different world (more "no direct path" answers mean more pathfinding requests), not a
  speed-up. The strict variants (`segment`, `supercover`) are in the table to price that
  difference, not as drops-in.
