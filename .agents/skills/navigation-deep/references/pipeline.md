# Pathfinding pipeline — backends, NavMode, dispatcher

Detail behind `navigation/{astar,backend,mode,northstar.rs}` and
`movement/pathfinding.rs` (the dispatchers and receivers; the deterministic budget
queue and the answer acceptance live beside them in
`movement/pathfinding/{budget,accept}.rs`). The rules summary lives in the
navigation-deep skill; the terms in `CONTEXT.md` (Navigation, Determinism).

## PathfindingAlgorithm

**PathfindingAlgorithm** (`navigation/astar.rs`) — runtime-switchable resource, cycled
in the Nav tab (the six algorithms are a `CONTEXT.md` term).
**Its default is HPA\*** — 45× cheaper than flat A* per `examples/bench/pathfinding_bench.rs`
(10.1 ms vs 458 ms mean, 365 ms vs 4.8 s worst case, 2026-11-23 on the current Tula map;
28× on the 5600 × 3700 map before it) at ~15% longer paths. The other
five stay switchable for comparison. **But the default backend is the polymesh, not
HPA\***: `PolymeshDebug` is on by default and overrides the grid branch entirely —
HPA* answers only while the mesh is off or not yet built.

## NorthstarGrid

**NorthstarGrid** (`navigation/northstar.rs`) — `bevy_northstar` `OrdinalGrid` built
once from the final navmesh (after pruning; chunk sized to 50 world metres — see the
navtile-size section of the skill), wrapped in `Arc`. Long paths cost ~0.5 ms vs ~40 ms for
flat A*. The build is tens of seconds and grows with the map (the numbers and their
history are in the module doc of `northstar.rs`), so it runs as an
`AsyncComputeTaskPool` task started on `OnEnter(PlayPhase::Live)` **in the live branch
only** (the deterministic branch starts it earlier — next section) and picked up by
`poll_northstar_build`; until it lands, `NorthstarGrid::get()` is `None` and the
dispatcher **falls back to flat A\*** for HPA*/Theta* requests. Doing it inline cost
11 s of frozen loader screen (on the map of that time); starting it before the warmup ends
made it fight the warmup's A* for cores through rayon (85 ms per search instead of 36 ms).
**Only the selected backend is built** (`northstar_wanted`): the hierarchy serves
HPA*/Theta* on the grid, so with `Algo: Polymesh`, or with a flat grid algorithm
picked, that build of every core is skipped entirely.
**An answer from the hierarchy starts with the request's start tile, like every other
grid answer** — the acceptance stands on it; a `CONTEXT.md` term, and the crate's own
contract and the №73 history — the rustdoc of `find_path_northstar`. The bounds check
before `pathfind` and the size it is asked of — the rustdoc of `grid_point`.
**The hierarchy is built with no neighbor filter** (`grid_settings`), so unlike the
flat grid it crosses a chain of corner-touching tiles — a recorded divergence, not a
norm, pinned.
The crate's `filter::NoCornerClipping` is the flat grid's own rule and closes it; the
price of the whole build and of every search is the deepening plan's open number.

## Where the build starts is a mode branch — three registrations of `start_northstar_build`

**Where the build starts is a mode branch — three registrations of
`start_northstar_build`** (`navigation/mod.rs::NavigationPlugin`, all
`run_if(northstar_wanted)`): `OnEnter(PlayPhase::Live)` in `SimPipeline::Live` (after the
warmup, for the core contention above); `OnEnter(PlayPhase::Warmup)` in
`SimPipeline::Deterministic` (before it); and `Update` on
`resource_changed::<PathfindingAlgorithm>`/`<PolymeshDebug>` under
`in_state(PlayPhase::Live)`, in no set and therefore in both modes — the lazy re-start on
a panel switch. **Putting the deterministic run on the live site would hang the loader
forever**, not merely pick a worse backend: `poll_warmup` returns early while
`Pathfinder::mode().is_building()` holds, and `is_building()` covers
`HierarchyPending { .. }` — including `wanted: true`, "not started yet". That early return
sits before the `elapsed` increment, so `WARMUP_TIMEOUT` can never fire, and the phase
whose `OnEnter` would start the build is exactly the one the warmup is holding:
"Building navigation..." with nothing building. The core-contention argument does not
carry over either — in this mode the warmup computes nothing (`FixedUpdate` is paused,
and there is no pawn warmup), so waiting the build out *is* its job. Without the wait the
frozen `Backend` taken at `WorldStarted` would carry `hierarchy: None` and the whole run
would go on flat A* while the panel reads HPA*. The polymesh needs no such branch:
`sync_polymesh_build` already runs in `OnEnter(AppState::Playing)`
(`WorldInitSet::Spawn`), before the warmup in both modes. A restart on R crosses no
`OnEnter` (`restart.rs::on_restart`), so no site fires and the previous run's hierarchy is
reused — that is the determinism skill's "restarts do not pay it".
**Two holes around the frozen backend, recorded in the deepening plan (обзор №73) —
warned, not fixed.**
A restart on the loader screen does freeze `hierarchy: None`, but no tick runs on it:
`poll_warmup` holds and the `Live` entry announces again, on the built backend. What costs
a run is a restart in `Live` inside the build window a panel switch opens — the whole run
answers through the grid while the panel reads HPA*; `determinism::on_world_started` warns
there, the fix waits for the owner's word. And the lazy `Update` site
sits in no mode set: under determinism a panel switch starts a build the frozen run never
reads (`Algo` and `Pathfind` are not dimmed there, unlike `Separation`).

## Backend — one snapshot, two writers, one collector

**Backend** (`navigation/backend.rs`) — the active backend as one cloneable `Send`
snapshot: the grid navmesh Arc + the selected algorithm (+ the northstar hierarchy once
built), or the polymesh overriding all of it. It is **the resource the whole simulation
reads** (`Res<Backend>`). **It has no `Default`, on purpose**:
An absent resource is loud, unlike a silently wrong geometry. The cost is that **every
system taking `Res<Backend>` must sit in a `SimPipeline` set**, which carries the world
gate (`in_world`) along with the mode branch — the rustdoc of `Backend` has the story.

`Pathfinder::backend()` takes the live
snapshot, handed to the simulation as the `Res<Backend>` resource; the deterministic
mode writes it once on `WorldStarted` and freezes it for the run, while the live mode
re-takes it every frame in `PreUpdate` (`refresh_backend`); `spawn_path_task` moves it into the
async task, so both dispatchers share `Backend::search` and the modes can only differ
in WHEN an answer is collected, never in what is computed — both receivers call one
`accept_answer`. The `answered`/`failed`/`failed_apart` trio is written by
`AnswerTally`'s **`Drop`**, not at the end of the system: "every counter on every run,
including zeros" is what makes the panel's ratio-of-means valid; how it was lost twice
and what stays per-mode — the rustdoc of `AnswerTally` and of `accept_answer`
(`movement/pathfinding/accept.rs`). `failed_apart` is the part of
`failed` whose verdict is `ComponentsApart`: the search names its miss where it returns
(`PathfindingResult::missed`, `PolymeshMiss` — `CONTEXT.md`, *Miss verdict*; the pockets —
`references/polymesh-routing.md`),
the tally only counts it. The speed panel still shows the pair only.

`Backend::walkable()`
returns the passability view `Walkable` (read lock taken once per system run — lazily
in the collectors, where it is only needed under rescue); which of its tests are
backend-strict and which stay grid-only — a `CONTEXT.md` term (**Backend / Walkable**),
the reasons — the methods' rustdoc. The boundary around the names `PolymeshBuild` /
`PolymeshDebug` / `PathfindingAlgorithm` is a `CONTEXT.md` term too (same entry), and
so is the replay door `use_flat_grid(&mut World)`.

## NavMode

**NavMode** (`navigation/mode.rs`) — the backend question as a value, and the only place
the four resources are combined (`Pathfinder::mode`). `Grid(Flat | HierarchyPending {
wanted } | Hierarchy(g))` × `Mesh(Pending | Ready(b))`. The "is the mesh toggled on" question is deliberately not a
table method: its consumers read the toggle itself (`ContinuousSpace` for the
separation gate — its rule lives in `references/crowd.md` — and the panel sections
directly, inside the `PolymeshDebug`
visibility boundary; `MovementPlugin` is raised in tests without navigation, so it cannot
see a `NavMode`). The truth table is pinned by two tests in the
module, which is the point: before, each column was assembled in a different file from a
different combination of resources, and there was nowhere to compare them.
`HierarchyPending { wanted }` is what keeps `northstar_wanted` honest — `wanted` is
"not started yet" (`NorthstarGrid::is_missing`), so the build is still ordered
exactly once.

## The dispatcher

**PathfindingRequest → dispatcher → PathfindingTask** (`movement/`) —
`Movable::to_pathfinding` only queues a `PathfindingRequest`;
`dispatch_pathfinding_requests` turns requests into `AsyncComputeTaskPool` tasks
(polled with `check_ready`).

**Visibility gating** and **the live dispatcher standing while the player pauses**
(`live_dispatch_runs`) — the warmup pause the exception — are `CONTEXT.md` terms; the
why and the measured prices are in the rustdoc of `waits_for_camera`,
`shows_whole_city` and `live_dispatch_runs`.

**Priority** (`priority::` in `movement/pathfinding.rs`): demons and fleeing humans
(`URGENT`) go before wandering humans in frame (`WANDER_ON_SCREEN`), within a
priority nearest-to-camera-center first, capped at `MAX_PATHFINDING_IN_FLIGHT`
(`settings.rs` — sized for the 30× repath rate, see its doc). The order only bites
when the cap binds — in normal play in-flight sits around 100. Gate and priority
together are one pure function, `pathfinding.rs::queue_key` — the whole rule as a
value, so the four branches are tested without a camera or a window. The visibility
half is `waits_for_camera` — the one rule, shared with load warmup: `queue_key` adds
the dispatcher's `VIEW_MARGIN`, warmup asks with 1.0 (exactly the frame).

**The queue index** (`pathfinding.rs::QueuedWander`) — the wanderer half of the pass is
not a scan of every standing request. Measured (`examples/bench/dispatch_bench.rs`,
20 k pending, dev profile): the scan part was ~110–170 µs a frame at a storm camera and
~90 µs at the overview zoom, where the zoom cut drops every wanderer and the pass paid
the scan anyway. The dispatcher now gathers candidates from the `SpatialGrid` cells
covering the frame (~20–90 µs; ~2 µs at the overview zoom) and lets `queue_key` do the
precise test; how the index is kept, and why a stale entry skews only WHO gets read,
never WHERE — the rustdoc of `QueuedWander`. What the index does **not** fix is the pass's
dominant cost: the **task-spawn loop** — `AsyncComputeTaskPool::spawn` wakes a worker per task
(~0.5–1.7 µs each with an idle pool, cheaper into a saturated one), ~0.4–1.3 ms a frame
at the storm's 712–1024 dispatches — and the candidate pick when in-frame
candidates exceed the budget (a top-k selection, ~20 µs; the full sort it replaced was
~160 µs).

**Who is urgent is not this module's business**: the species write
`movement::UrgentPath` and the dispatcher asks `Has<UrgentPath>`.

**A request is cancelled only by `to_idle`** (`Movable::stop_moving` removes it together
with `RequestedAt`) — nothing else takes it off. **Dispatch does not consume it**: the
task rides on top of the live request and both are removed in one command at acceptance
(one archetype move instead of two; the queued-wanderer grid entry rides until
acceptance too). Leaving a request on a
pawn that has gone `Idle` therefore buys a full A* whose answer `accept_answer` drops on
its first check.

**A re-target replaces the request, it does not overwrite it**: `to_pathfinding` removes
`PathfindingRequest` and `RequestedAt` and inserts a fresh request in the same command
chain, because both consumers filter on `Added<PathfindingRequest>`; what a
re-targeted pawn used to keep, and why the window is not exotic — the rustdoc of
`Movable::to_pathfinding`.

**Repath on the move** — `to_pathfinding` keeps the current path and the
`MovableStateMovingTag`, so an entity walks its old path while the new one is
computed. Dispatch and pickup both live in `Update`, so a reply
costs 2–3 frames — and a frame carries `speed × 1/fps` virtual seconds, so at 30×
the reply lags by 1–1.5 virtual seconds while a fleeing human repaths every ~1 s:
the old path routinely runs out before the reply lands.

## The in-flight cap is not a polymesh knob

**The in-flight cap is not a polymesh knob.** There is one limit for both backends,
`MAX_PATHFINDING_IN_FLIGHT` in `settings.rs`; no `MAX_POLYMESH_PATHFINDING_IN_FLIGHT` exists.
The mesh search's memory is bounded by its step
budget (`polymesh/path.rs::SEARCH_POPS_PER_POLYGON`), the slots by that one cap; the full
rationale lives in the constant's own doc comment.
