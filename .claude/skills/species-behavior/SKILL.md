---
name: species-behavior
description: Use when working on pawn behaviour in qwe — the human and demon decision ladders (human/decide.rs, demon/decide.rs), their behavior.rs state machines, wander/flee/chase/devour, the flee fan, PanicRecoil, Pace, chase claims and the lunge, the demon spawner, corpses, the spatial grids and the tick stage order (TickStage) — and on how a pawn is drawn: the silhouette atlas and its glyphs (silhouette/, silhouette/figure.rs), the screen-size floor and the two LOD systems, the portal vortex and its stain (portal.rs). Deep detail behind CONTEXT.md's Simulation and Look summaries.
---

# Species behaviour — deep detail

Detail behind `src/human/`, `src/demon/`, `src/movement/wander.rs` and `src/spatial.rs`;
the drawing half of a pawn — `src/silhouette/`, `src/portal.rs`, the looks — lives in
`references/look.md`.
`CONTEXT.md` names the states and the invariants; this file is the mechanism behind them and
the measured reason each rung sits where it does.

**Changing that mechanism is changing this file, in the same turn** — a new rung, a moved
threshold, a changed claim rule, a component that stops existing. This file is what the next
session reads instead of the code. The term itself still goes to `CONTEXT.md`.

Neighbouring skills: pathfinding, separation and destination slots are `navigation-deep`
(`references/crowd.md` for the crowd lab); the RNG stream every decision draws from is
`determinism`.

## References

- **`references/look.md`** — how a pawn is drawn: the silhouette atlas and its glyphs, the
  corpse pose and tint, the panic tint, the demon's halo, blood (pool, spatter, growth),
  the screen-size floor and the two LOD systems, and the portal vortex with its stain.

## The fixed step

**TickStage** (`tick_stage.rs`, `FixedUpdate`): the tick runs as one ordered list —
`Guard → Tick → Answers → Spawner → DemonGrid → DemonBehavior → HumanBehavior → Move →
Separation → Dispatch` (`TickStage::ORDER`; the set chain, the tick-probe segments and the
schedule inspection test derive from it, and stages carry no gate — `CONTEXT.md`'s).
`SimPosition` / `PreviousSimPosition`, the pinned order around them and the reason demons
act first are `CONTEXT.md`'s. The one lesson that lives
here: **the demon spawner sits in `Spawner`, before `DemonGrid`/`DemonBehavior`, for the
chain edge** — the edge is what puts a sync point between the spawn commands and the
first demon-reading system, and the grid observer fires on that flush, so a demon is in
the grid on the tick it is born. With no edge the flush landed on either side of the
grid update depending on the executor. `DemonGrid` itself is an empty ordering slot
since the demon grid went incremental (plan ×10 Phase 6) — kept so the seam in the stage
list and the tick-probe segments does not move.

**Movable** — the state machine and its transitions are `CONTEXT.md`'s. What lives here:
`to_idle` cancelling an undispatched `PathfindingRequest` (with its `RequestedAt`) is what
keeps a human calming down from leaving a flee search to be computed and thrown away.

## Spatial grids

**`SpatialGrid<T>`** — a uniform grid per marker type (`Demon`, `Human`);
cells hold **entities only**, positions read live from `SimPosition` through the `pos_of`
closure every query takes — storing `Vec2` in cells would go stale by up to a cell size.

**Both pawn grids are incremental** (the demon grid kept a full rebuild per tick while
its population was ~100; the ×10 cap of 3500 made the rebuild a dissect line of its
own, and plan Phase 6 switched it over — pinned by the content-equivalence test in
`spatial.rs`).

- Spawn and death/despawn are observers, `On<Add<Human>>` / `On<Remove<Human>>`
  (and the same pair on `Demon`); a step or a separation push reports itself through
  `SpatialGrid::moved`, which relocates only across a cell boundary — the cost scales
  with crossings, not population, **and the rule lives in the grid rather than in each
  mover**.
- **The human grid keeps a lane of wanderers** — a flag per slot beside the entities,
  the cell's own order. Three writers and no more: `on_human_added` sets it from the
  bundle's `HumanWanderTag`, `On<Add/Remove<FleeRepath>>` flip it at onset and calm-down
  — the flag means *not fleeing*, both tiers: a far fleer keeps its `HumanWanderTag`
  (№129, see Camera LOD) — and `insert` carries it across a cell boundary. A stale `true` is harmless (the
  query still filters); a stale `false` is a missed panic, which is why hand-built yards
  insert wanderers with `insert_in_lane`. `panic_pass` tests the flag before `get`. A
  second grid of its own was rejected: `swap_remove` and the push of a calmed-down
  runner order a cell's wanderers differently there, and the panic order with them.
- **Every `SimPosition` move goes through the `PawnEdit` door (`movement/position.rs`),
  and the door reports, for both species.** The fields are private, so a writer that
  bypasses the door does not compile; the door has three moves — step (`apply_step`),
  teleport (`teleport`, a rescue or a LOD tier change — `insert`, both ends collapsed)
  and push (`push`, separation and the lunge; the past survives only for a pawn that
  stepped this tick). The near step (`move_moving_entities`), the far slice step
  (`far_slice`) and the separation push take the same door. Of the rescue sites the full
  scan on a polymesh rebuild, the answer path (`movement/pathfinding/accept.rs`) and the
  far slice's lift out of impassable ground teleport through the door in place; the one on
  promote — a far fleer lifted there (`assign_lod_tiers`) — cannot write during its rect
  walk, because the walk holds the
  grid shared, so the door collects the teleports (`DeferredRelocations`) and the system
  flushes them right after (pinned by
  `a_fleeing_pawn_rescued_on_promote_moves_in_the_grid_and_on_screen`). The lunge,
  which moves demon `SimPosition` outside the mover system, is a push and reports in
  `chase` itself.
- **A radius wider than a cell widens the ring by itself.** The panic radius walks
  3 × 3 cells, the calm-down ring (×1.5) walks 5 × 5 — "the cell is at least the
  radius" is not a rule the search leans on, and a walk pinned to 3 × 3 would calm a
  fleer down with a demon still in the ring (pinned by the two second-ring tests in
  `tests/spatial.rs`).

**A tie in distance is broken by `PawnId`, not by traversal order** — `order_of`, a second
closure the search calls *only* on exact equality, so the key never costs anything on the
common path. Ties are rare (5 in 3.84 M searches over five simulated minutes on Tula), but
the alternative rule is "whoever the cell walk reached last", i.e. the history of spawns and
deaths. The ordering doctrine is `movement/order.rs`; why it matters is `determinism`.

## The decision ladder

`human/decide.rs`, `demon/decide.rs`. A species' rules live in a **pure** `decide(&…Sense,
…) -> …Action`, and `behavior.rs` only **applies** the answer — swap tags, queue a path
request, call the kill function — so the *order* of the rungs, which is half of what these
rules are, is readable in one place instead of spread over `continue`s. The shape is
`CONTEXT.md`'s. (`Entity` appears in exactly one place — `demon::decide::Victim`, so the
ladder can *name* the victim it picked; the rule's point, no world and no queries, is
intact.)

Three things deliberately stay outside `decide`:

- **Expensive senses** are asked lazily through a closure, at most once: the demon's
  `line_of_sight` only once the distance already permits a lunge; the human's threat through
  the `ThreatProbe` the ladder itself picks (exact nearest-demon search on decision ticks,
  cell occupancy between them).
- **Anything that touches the world** stays in the system, but its *terms* come out of
  `decide`: the target-switch search is run by `chase`, while its radius and chaser limit are
  a `SwitchRule` the ladder returned.
- **RNG rolls** stay in `behavior.rs` — the decision stream must advance on exactly the ticks
  it advanced on before (`determinism`). Not every roll hangs off a rung: the flee repath
  period (`panic_pass`, the shared Wander → Flee record) and the devour pause
  (`demon::behavior::kill_human`, a plain
  **function `chase` calls**) are rolled on a *transition*, and each still costs the pawn one decision
  number.

## The wander skeleton

`movement/wander.rs` — the *order* of one target-picking step, shared by both species (the
chain is `CONTEXT.md`'s). Only **where** a pawn wants to go is per-species — for the human
that policy is `human/systems/wander.rs::choose_target`, a pure function; the demon's is the two
lines around `away` in its own system. The skeleton deliberately does **not** open the
`SimRng` — the species does, in its own place, or the decision stream would advance on
pawns that took no decision this tick. The chase repath (`demon/behavior.rs`) and the flee
repath (`human/behavior.rs`) go through `request_wander_path` too — no hand-written copy of
that tail is left. `WANDER_MAP_MARGIN` is the one map inset, in `settings.rs`.

## Human

States in `human/behavior.rs`, rules in `human/decide.rs`: **Wander** ⇄ **Flee**, plus
**Escape** and the terminal **Corpse**.

**The ladder application is one mechanism for both tiers** (plan К3): the transition
records — panic onset (`panic_pass`), the flee rungs (`flee_pass`), the accepted wander
target's tail (`accept_wander_target`) and the escape ( `escape_at_border`) — live in
`human/behavior.rs`; the flee systems of the two tiers only supply their own query,
tempo (`dt`), route (request vs direct path) and urgency (`UrgentPath`), and the onset
takes both tiers in one pass, reading the tier off `Has<FarTag>`.
The tiers therefore roll identical dice by construction; the cross-tier pin
`the_same_pawn_rolls_the_same_dice_in_both_tiers` (`human/lod/tests.rs`) holds it.
The wander target choice itself stays per-tier by design: the near pawn takes building
errands (`choose_target`), the far one strolls only.

### Population size and the batched spawn

**`PopulationSize`** (`human/components.rs`) — the count the spawn settles; its `Default`
is `HUMAN_COUNT`, **200 000 since the ×10 plan** (owner's decision,
`docs/population-x10-plan.md`; the first regular population was 20 000). The resource
exists so a stand with a small world pins its own: the replay yard (64),
`examples/acceptance/determinism_replay` (20 000, pinned so the acceptance run does not
grow with the default), `QWE_PERF_POP` in the game. The readers stay in step by a type,
not by discipline: all three take the **`PopulationSpawn`** `SystemParam`
(`human/systems/spawn.rs` — navmesh, `HumanStyle`, `WorldSeed`, `PopulationSize`,
`Silhouettes`).

- **Settlement goes through a pump** (`human/systems/spawn.rs::pump_pending_population`):
  `PopulationSpawn::spawn` inserts the **`PendingPopulation`** queue instead of
  spawning, and each pump call spawns `SPAWN_BATCH` (2 000) pawns from placements
  `place_population` computed once on the first call — the shared placement stream
  lives and dies inside that one call (`determinism`). The queue is BRP-readable
  (`res get PendingPopulation`: `count`/`cursor`; the placements vector is
  `#[reflect(ignore)]`d — 200k positions are not a reply). Registered twice, like the rest
  of the pipeline: tick-bound in `FixedUpdate` (`SimPipeline::BothModes`, before
  `TickStage::Tick`) — the entity count at a given tick must not depend on fps; in
  `Update` (`SimPipeline::Live`) for the live half — during Warmup the fixed schedule
  is paused and `poll_warmup` waits for requests, so the population must exist and file
  them as batches land, and after `Live` the live half keeps running there (live mode
  is not claimed by replay).
- **Restart goes through the same queue** — `on_restart`'s scene despawn happens before
  `PopulationSpawn::spawn` re-inserts `PendingPopulation`, and the pump raises the
  population over the next ticks/frames. The census invariant stands down while the
  queue exists (`census.rs`): the pump's cursor moves immediately, its batch's spawns
  land on the next sync point, and a census between the two clocks reads one batch
  short — link №46 dropped the app on exactly that during a 200k restart. The resource
  leaves in the same command flush as the last batch, so "queue gone" means the census
  sees the whole population; cumulative settlement errors are still caught at drain.
- **Batching cannot move a single RNG throw** — pinned by
  `human/systems/tests.rs::batching_does_not_change_the_population` (one batch == ten
  batches == the whole-flash `spawn_population`, bit-for-bit).
- **An app that wants another size inserts it after `add_plugins`** —
  `determinism::replay::replay_app` does exactly that, and swapping the two lines would
  silently put the whole 200 000 back into the replay test.
- Demo stands do not use it: `crowd_demo` hand-spawns its own pawns with the same bundle
  (`scenario.rs::spawn_pawn`) because `HumanPlugin` would settle the whole city.

### Wander

**`WanderPause` is drawn per arrival, not stood at every one** — `roll_wander_pause`
(`human/systems/wander.rs`), the share and the 2–10 s range are `CONTEXT.md`'s. A target is a
point of the passer-by's route, not the errand he went out for.

- **The roll goes on the target, not on the human.** A permanently hurrying fifth of the
  population would be two sorts of pedestrian instead of one who sometimes stops.
- **It is thrown at the choice of the next target** — the tail of `pick_wander_targets`,
  out of the same `WanderIndex::next` decision stream as the target itself, because that is
  where the pause is reloaded anyway; arrival knows nothing about the next target.
- **A zero pause costs no step**: a `Timer` in `Once` mode is finished on its first `tick`
  (`elapsed >= duration`), so "no pause" needs no separate state. Zero at spawn is the same
  mechanism — every human walks from the first frame.

Unconditional in exactly one place: **calm-down** (`FleeAction::CalmDown`,
`human/behavior.rs`) always stands the full pause, no share roll.

**WanderHeading** — the direction a human is walking, kept between walks (`CONTEXT.md`).
Every next target is picked inside a `WANDER_CONE` around it; a building errand
samples `WANDER_BUILDING_TRIES` random buildings and takes the first inside the cone.

**`HumanFirstWanderTag`** — the very first target after spawn is always the *near* stroll,
never a building errand; dropped when that target is picked. `PanicRecoil` overrides it.
The first sift does not re-ask: a miss falls to `sift_target_far`
(`FIRST_WANDER_SIFT_TILES` 4) and the request leaves in the same frame — the ring makes
no decision-stream rolls, so it cannot change the chosen target, only its landing tile;
a wide-ring miss still waits for the next frame. Live mode only: the replay keeps the
plain re-ask, because its requests are filed by the tick.

**Pace** — a human's personal speed multiplier (the normalized storage and the 35 % ceiling
are `CONTEXT.md`'s); effective speed is `base × (1 + Pace × HumanStyle::spread)`, applied
to *both* bases (walk and flee). Every writer of a human's `Movable::speed` goes through
`Pace::speed`: the spawn (`spawn_population`), the **Speed spread** slider
(`sync_human_pace`), and both sides of the Wander ⇄ Flee transition — `panic` on the way in,
`FleeAction::CalmDown` on the way out. It is a component, not something derived from
`Movable::speed` — that field is overwritten on every Wander ⇄ Flee transition.

`sync_human_pace` applies slider moves, picking the base off `Has<HumanFleeTag>`. Its gate
is `systems::spread_changed` — a `Local`-backed compare of `HumanStyle::spread`, not
`resource_changed::<HumanStyle>`: the resource also carries `body_radius` (a slider on the
Nav tab), and gating on the whole resource re-tuned all 20 000 humans on every 0.01 m step
of a radius drag.

### Flee

The panic radius, the repath period, the hysteresis, the cell `panic` pass and the
flee fan are `CONTEXT.md`'s. What lives here:

- **The near `flee` and `escape` are gated by `near_fleer_exists`** (`run_if` with
  `escape`'s own filter — a live query, no resource: a new resource shifts the recorded
  run): skipped while no near fleer has rows, which is the whole run at the city zoom. The
  executor asks a system's own condition once that system is ready — after the
  `ApplyDeferred` node on its incoming edge — so a near pawn `panic` set fleeing this tick
  is seen the same tick, and a skipped system keeps its sync points (they are nodes of
  the chain, not of the bodies). Gate at the system, never at a stage or a wrapping set: a
  set's condition is folded once per schedule run, at its first system — for
  `TickStage::HumanBehavior` that is before `panic`. On an empty near tier `flee`'s body
  still built the set of chased targets (7–8 µs a tick, №127); the skip removes it. The
  skipped systems write no `sim/flee_ms`/`sim/escape_ms`; the skip's tail
  `clear_skipped_near_flee` (`run_if(not(near_fleer_exists))`, last in the same chain) clears
  both histories on every skipped tick, so the reader sees «not measured» — no row in the
  once-a-second block, no part in `tick spike dissect` — never the last value measured.
- **Onset is one cell pass for both tiers, every tick** (`panic_pass`, run by the near
  `panic` — the far tier has no onset system of its own, and the slice sees the
  `FleeRepath` through the sync points of the near chain `panic` → `flee` → `escape`).
  Demons come from the `Query`, never from the incremental demon grid: the old per-demon
  walk read the same query, so the set of panicking pawns is the same by construction
  (pinned against a brute-force walk by
  `panic_takes_the_same_wanderers_as_a_brute_force_walk`). The old walk paid nine cell
  visits per demon per tier — 0.45 ms a tick on 3 500 demons in a world without humans
  (perf journal 75) — and one `Query::get` per pair "demon × human in its cells"; now
  each human cell around an occupied demon cell is visited once and each **wanderer** in
  it is asked once — runners are skipped by the lane flag before any `get` (№118; until
  then each cost one, 60–67 % of the visited entities). The demons of the 3 × 3 around a
  human cell are gathered lazily, at the cell's first wanderer. What stays: a wanderer
  outside the radius but inside the 3 × 3 is measured
  against every demon of that block — the worst case "a horde and calm pawns in the same
  cells" is still demons per wanderer. **The marked cells are listed in first-visit
  order** — demon cells in the query's order, each 3 × 3 block x-then-y — and that list
  is the order of the panic records and of the fleers' rows in their archetype. It is a
  contract, not an accident: never sort it, never rebuild it from a coverage mask
  scanned by cell number (the mask candidate of link 118 was declined for exactly this,
  №119 — its second pass would cost what the marking costs today, plus the first), and
  keep both branchless the way they are: the demon-cell opening of stage 1 (№120 — the
  list is its first `occupied` slots, the counter outliving the tick for the next clear)
  and the cell marking of stage 2 (№119); the order is pinned by
  `panic_marks_cells_in_first_visit_order_not_by_cell_number`.
- **The first repath happens on the panic tick itself** — `panic_pass` inserts
  `FleeRepath`
  already due (`Timer::almost_finish`), so `flee_pass`, chained right after it, takes the decision
  rung on that same tick; otherwise a walking human (`Moving`, so no `needs_path`) would
  keep its stroll path at flee speed for up to a full repath period.
- **The exact nearest-demon search runs only on a fleeing human's decision ticks** — between
  them it only checks demon-grid *cell occupancy* (`any_in_cells_around`). The every-tick
  exact search used to cost 40 % of the sim tick.
- A fleeing near human carries **`UrgentPath`** (it comes and goes with `HumanFleeTag`) — the
  dispatcher's "may not wait for the camera" marker; see `navigation-deep`. The far
  pawn never carries it — no request to make urgent; the calm-down record removes the
  marker unconditionally, which on the far tier is a no-op command.

**Escape** — a fleeing human within `ESCAPE_MARGIN` of the map border despawns,
`telemetry.escaped += 1`. It is a despawn inside `FixedUpdate`, where the chained stage
sets give it a sync point (see CLAUDE.md, "Where a mass despawn may happen").

**The far flee form is a value path: `FleeRepath` alone (№129).** A far pawn's panic
onset inserts only the timer — one archetype move, one observer — under a standing
`HumanWanderTag`; it never gets `HumanFleeTag` (the far dot reads `Attire`, the sprite
is hidden). `PanicWanderers` drops it by `Without<FleeRepath>`, the lane follows
`Add/Remove<FleeRepath>`, and everything that asks "is it fleeing" on both tiers reads
the timer: `census` (`wandering` = the tag without the timer), `sync_human_pace`,
`assign_lod_tiers`. The slice's `fleeing` is `repath.is_some()`. Demote takes
`(UrgentPath, HumanFleeTag)` and keeps the timer; promote removes `HumanWanderTag` and
inserts `(HumanFleeTag, UrgentPath)` in one flush — otherwise `pick_wander_targets`
would pick the runner. A demoted near fleer therefore carries the timer without the
tag: both shapes are legal, the timer is the fact. A hand-built yard runner needs the
timer — a bare `HumanFleeTag` on a far pawn is not a runner any more (the old
`a_far_runner_escapes_at_the_edge` shape). Pinned by
`panic_marks_far_cells_in_first_visit_order_not_by_cell_number` (the №119 order holds on
the far form too) and `census_counts_a_far_runner_as_fleeing_not_wandering`. The
literal "no archetype move" was declined: the timer needs a home (`Movable` is exactly
64 B) and the lane would want hand-written writers; see perf journal 87.

### PanicRecoil

The vector, the two filters (`RECOIL_CONE`, `RECOIL_MIN_ERRAND`), the
never-a-stroll rule and the no-buildings exception are `CONTEXT.md`'s. What lives here:

- **Why it is stored rather than synthesised.** It used to be built at the calm-down site as
  the negated `WanderHeading`, which dragged the **flee fan** in with it: ±0.6 rad (34°) of
  the ±45° cone spent before the ~13° of staleness — over budget on the comments' own
  numbers, and silently broken by any widening of the fan. Taking the ban **before** the fan
  is applied removes the coupling outright: the two angles no longer have to be compared at
  all.
- It is born in `human::decide`, where the demon's position is an input — the calm-down
  branch fires *because* the search found nobody, so it has nothing to build a ban from and
  leaves the stored one alone. Since the first repath lands on the panic tick, a fleeing
  human practically always carries a ban; the no-ban state survives only as the initial
  one, before a human has ever panicked.
- **The component is permanent, the value is the state** (`PanicRecoil(Option<Vec2>)`,
  `#[require]` on `Human`). It used to be inserted on every flee repath and removed at the
  first successful pick — two archetype moves per fleeing human per repath cycle (hundreds
  per second in a storm, thousands at 30×), and an "is present" axis doubling the
  archetype space the behaviour waves fill. Measured on the live Paris storm (perf journal
  15): the tick spikes and the elevated per-tick cost of the first ~10 minutes of a world
  are archetype-space churn, and the recoil was its one continuous generator. Writing
  `Some`/`None` in place costs no archetype move; the corpse strips the component with the
  rest (`to_corpse`).
- Rejected candidates are dropped **before** the "best-aligned of the 8" fallback, which
  used to hand back a building nearly 180° from the heading — straight at the demon;
  nothing acceptable → re-roll next frame, dropped at the first successful pick.
- On the no-buildings fallback stroll the cone is tested **after** `clamp_to_map`, which
  turns the direction around at the map edge.

### Camera LOD (far tiers and slices)

`human/lod.rs` — the ×10 plan's Phase 2. A pawn outside the camera lives cheap; the tier
assignment and the far behaviour are **`SimPipeline::Live` only** (under the determinism
toggle `FarTag` is never inserted — pinned by
`lod::tests::no_far_tag_appears_in_a_deterministic_run`).

- **`FarTag` + `FarSlice<0..7>`** — the tier marker and the slice marker (`PawnId % 8`,
  `const`-generic because an archetypal filter is the only way a slice system avoids
  walking all 200k). The slice markers — both families', the demon's
  `DemonSlice<0..3>` too — are written by **one mechanism** (`src/slices.rs`:
  `slice_markers!` declares a family — the single marker writer, the all-markers set
  for `remove_far`, and the `SLICES` list; `slice_gated!` registers the gated copies).
  `LodDwell(u8)` is the demote hysteresis **as a value**
  (`#[require]`d on `Human`, zero at spawn — the settlement wave goes far without
  waiting — `LodDwell::FULL` after a promote). The sprite is `Visibility::Hidden`;
  `to_corpse` strips the far set and restores a visible sprite. The far pawn is
  still drawn — a dot in the far crowd layer (`silhouette/far.rs`, the drawing half:
  `references/look.md`, **The far crowd layer**; ×10 Phase 5).
- **`assign_lod_tiers`** (`Update`, fires on camera movement like
  `resize_silhouettes_on_zoom`, on a `LOD_HEARTBEAT` pass with the camera standing
  still — a far walker enters the frame by foot, so promote may not wait for the
  camera to move — plus a catch-up mode while transitions exceed
  `LOD_TRANSITION_BATCH` per pass): demote walks the near set (`Without<FarTag>`),
  promote walks the **human grid** rectangle of the frame. The boundary rule is the one
  copy of `waits_for_camera` at `VIEW_MARGIN` — at the city zoom (≥
  `WANDER_DISPATCH_MAX_ZOOM`) Near empties on the first pass, no dwell. Demote cancels a
  pending request (`to_idle`) and drops `UrgentPath`; promote mid-flee **restores**
  `UrgentPath`, re-checks passability (a fleeing straight line owes nothing to the tile
  underfoot) and lets the near `flee` file the real request next tick — no rolls are
  spent on the transition, so a pawn's personality does not depend on its tier.
  **A far pawn never holds a request** — neither `PathfindingRequest` nor the
  `Pathfinding` state: the only request writers are near passes, and the `Update` pair
  `assign_lod_tiers → pick_wander_targets` is a plain `.chain()`, whose edge carries the
  sync point — the demote applies before the picker, which filters `Without<FarTag>`.
  That sync point is a lock, not a by-product (`chain_ignore_deferred` would hand a
  pawn demoted this frame a request to sleep on until promote; №105's finding, №112's
  reading — pinned by `a_pawn_demoted_this_frame_is_not_picked_this_frame`).
- **A far pawn keeps the value form** (№109, the price of a far wander cycle was
  two `NeedsWanderTarget` archetype moves — №104). The slice reads
  `Movable.state` (`needs_path()` / `is_walking()`), never the tags; departure is
  `Movable::to_moving_far` — the target marker stays **frozen** on a far pawn
  (every stop on it is a `to_idle` re-inserting what stands, a no-op) and the
  moving tag is never inserted; promote returns the near form **by state**
  (`Moving` → moving tag, no target tag; `Idle`/`PathfindingError` → target tag;
  `Pathfinding` → nothing — the request left on demote). Demote is unchanged: a
  walker leaves with its moving tag and its first stop removes it. Separation
  reads «tag or state», because a far walker stands in the frame's collection
  rectangle until promote. **The far walkers' census is the slice's own tally**
  (`FarWalking`, a per-slice count with a lag ≤ 8 ticks) — a second archetypal
  counter is impossible: with no moves, a standing and a walking far pawn share
  an archetype. Pins: `a_far_pawn_cycle_moves_no_archetype`,
  `the_same_path_by_the_same_slice_under_tags_and_under_values`,
  `promote_returns_the_near_form`, `the_slice_tallies_its_walkers`.
- **`far_slice::<S>`** — eight registrations, `tick % 8 == S`, declared once by
  `slice_gated!` in `human/mod.rs` (one gate fn per copy, copies serialized
  `chain_ignore_deferred`; the registration pin — the tick partition and the
  marker↔gate correspondence — lives in `slices.rs`'s tests), one pass over its
  own eighth: no panic onset of its own — the near `panic` takes both tiers in one cell
  pass and the slice reads the `FleeRepath` it inserted this tick; wandering is
  **stroll only** (no building errands) with `line_of_sight`
  gating the target — path `[target]`, no request, no direct line → a 1–2 s cooldown
  (`FAR_STROLL_RETRY`, №110 — it was 0.5–1 s, and the ray rejects 90–95 % of attempts),
  then re-roll,
  the accepted-target tail shared as `accept_wander_target`; flight is the
  **same application** as the near ladder — `flee_pass`, one mechanism for both tiers
  (`human/behavior.rs`), so the same stream rolls in the same order by construction,
  not by two kept-in-sync copies (repath period, flee step, calm-down pause — timers
  tick slice-time `dt = 8 ticks`); **a standing far fleer without a line of sight asks
  the threat on its repath timer's beat and on the first slice after an event, not on
  every slice (№110)** — a walking one still runs `flee_pass` every slice (its tick
  without a decision is a cheap cell check), a standing one paid ≈500 ns per ask (the
  nearest-demon search is one cold read, №97), and 90–95 % of the flee decisions were
  such asks: ≈40 % of the slice body in storm. The beat is the pawn's own
  `FLEE_REPATH_PERIOD` (0.7–1.2 s), rounded to slices, so the reaction delay is ≤1.2 s
  of sim time, ≈0.5 s on average; an event that arms `Movable::ground_stale` is asked
  on the next slice. Between the beats the slice itself ticks the timer — without that
  tick the beat never comes. No new component, field or roll; the near tier and
  `flee_pass` are untouched, so the cross-tier dice pins hold as they are. Pins:
  `a_standing_far_runner_without_a_line_asks_on_its_repath_beat`,
  `a_far_runner_asking_after_a_stop_does_not_wait_for_the_beat`; the step is
  `step_along_path` with `dt = 8 ticks` and no separation modifiers; **a far pawn standing on a grid-impassable
  tile is lifted on its own slice** — the gate is `needs_target` (`state.needs_path()`)
  plus `Movable::ground_stale`,
  set by `to_idle`, `to_pathfinding_error`, demote and a fresh `Movable`, cleared by the
  check, so the lookup runs on the first slice after an event instead of on every slice (a
  cold lookup per standing pawn was 19 % of the slice body in storm, №97) — then
  `coast_allows` (a
  grid index, no mesh query; the far tier walks by grid lines and owes nothing to the
  mesh), the landing is `nearest_free_point`, the promote re-check's rule — because no
  line of sight ever passes from the tile such a pawn stands on, and without the lift it
  stands there for good while demons gather at the wall beside it. **A site that moves a
  standing far pawn or changes the grid under it must arm the flag** — a missed one is a
  pawn stuck for good (№92); each site has its pin in `lod/tests.rs`. A site that
  stops a fleeing far pawn *without* arming the flag costs it no more than one repath
  period of waiting before its first ask — not a stuck pawn. A separation push
  need not: it is gated by the same `is_passable`. The grid has no writer in `Playing` —
  only the load thread writes it, and a restart or a city switch respawns every pawn
  fresh (armed); the mesh rebuild's `rescue_trapped_entities` need not either, its
  `allows` being stricter than `coast_allows`. Escape at the border
  is the shared
  `escape_at_border` checked on the slice into the same telemetry. The per-pawn
  passes drop far pawns by
  `Without<FarTag>`: `interpolate_movable_transforms`, `move_moving_entities`,
  `pick_wander_targets`, `flee`, `escape` — `panic` is the exception, it takes both
  tiers (under the toggle the filters cut
  nobody). The near `flee`/`escape` are also `run_if(near_fleer_exists)` — skipped
  while no near fleer has rows, sync points intact (see Flee). On promote, `Transform` and `PreviousSimPosition` are both written from
  `SimPosition` — the interpolation must not pull from a slice-stale past.

### Corpse

The transition is **`human::to_corpse`**, one entry point, and it is where a corpse is
defined — `demon::behavior::kill_human` only says that it happened. `to_corpse` calls
**`movement::strip_movement`**, which drops the movement footprint via
`remove_with_requires::<Movable>` (so `Movable`'s `#[require]` stays the single record of
what a movable entity drags along) plus the runtime pieces `#[require]` cannot reach —
request, tick stamp, retire deadline, destination claim, `UrgentPath`.

Deliberately kept on the body: `PawnId` / `WanderIndex` (a pawn's identity, useful in
debug) and `Pace` / `WanderHeading` (the spawn roll — unreadable without `Movable`).

**A fresh corpse is not forever.** When its pool has finished spreading, `spread_blood`
— the same pass that removes `BloodSpread` — puts the body on the **`BakeQueue`** (at the
city zoom the growth is sub-pixel anyway, so the pool lands full at once and the body
queues on its first frame — the spread animation and the instant fill are the same
code path for the queue). The baker (`silhouette/bake.rs`, `SimPipeline::Live`) rewrites
the triple as three quads of its corpse chunk and queues the body for despawn; the
despawn is the slot in `FixedUpdate`'s `HumanBehavior` tail beside `rise_souls` — mass
despawns do not run from `Update`. No renderer (replay, tests, the blood gallery) → the
material resource never appears, nothing bakes, corpses stay entities. Accounting:
`Telemetry.baked` grows monotonically per run, `Census.corpses` counts only the fresh.
**The field does not outlive its run**: the bake's `WorldStarted` observer despawns the
chunk entities together with the storage — on a restart `DespawnOnExit` cannot do it (no
`Loading` pass), and without the reset the previous run's blood rendered on and new kills
spawned a second entity per cell (обзор №61, поймано живьём). The chunk mechanism itself
is the shared **chunk field** (`silhouette/field.rs`, `PointField`); the corpse field and
the far crowd layer are its two adapters (store-vs-read quads, cells-vs-quads budget,
wipe-vs-reread on `WorldStarted`, no-bounds-vs-honest-Aabb) — the life matrix of both
lives in `field.rs`'s tests.

The drawn half — pose, tint, the blood children, baking and the point material — is
`references/look.md`; the summary is `CONTEXT.md`'s **Corpse look** entry.

## Demon

States in `demon/behavior.rs`, rules in `demon/decide.rs`: **Wander** (target biased away
from the portal) → **Chase** → **Devour** → Wander. A demon carries `UrgentPath` always,
and `movement::BodyScale::DEMON` — its body is the one thing movement would otherwise have
to infer from the species. The look — the `Ember` glyph and the halo — is
`references/look.md`.

### Wander

**A point in the `DEMON_WANDER_CONE` around the away-from-**`WarpOrigin`**
vector, `DEMON_WANDER_RANGE` out** — the policy is `CONTEXT.md`'s. The origin
rides on the demon (`WarpOrigin`, `#[require]`d by `Demon`): the portal for every demon
since the waves of 2026-11-29 left the random hearth — the whole species
policy is "away from where you came from". At the map
edge `clamp_to_map` turns the direction inward — that is all there is to the border, there
is no separate border rule. Against the human's stroll: a wider
cone and a walk two to three times longer, and **no errand branch at all** — a demon never
picks a building, so the 80/20 roll and `pick_building_ahead` are human-only. No
`WanderPause` analogue and no `WanderHeading` — the next target is taken the very tick
`Movable::to_idle` hands `NeedsWanderTarget` back. `WanderIndex::ready()` at spawn puts the
first target on the demon's first tick.

**Three draws from the decision stream on every pick, in this order: fallback angle → cone
rotation → distance.** The first is the argument of `normalize_or`, which takes a *value*,
not a closure — it is rolled even when the demon is far from its origin and the fallback is
thrown away. Making it lazy would drop a draw on nearly every pick and desynchronise every
recorded replay (`determinism`): if it ever changes, it changes as a replay-breaking change,
not as a tidy-up.

### Acquisition and give-up

**Enter when the nearest human within `DEMON_AGGRO_RADIUS` still has a free claim
slot and carries no `ChaseBan`** — `acquire_targets` walks the *human* grid
(`nearest_in_range_where` with the `ChaseClaims::is_full` filter and the ban check), so a
victim that already has its two chasers — or was just given up as unreachable — is skipped,
not queued behind them. A demon takes aggro on the first tick it exists, the initial burst
included.

**The first chase path is requested on the tick the demon takes aggro** — `acquire_pass`
inserts `ChaseRepath` already due (`almost_finish`), the mirror of the human's `panic`
inserting `FleeRepath` that way. A fresh timer left a walking wanderer (`Moving` gives
neither `repath_due` nor `needs_path`) on `Hold` for the whole throttle period: up to
`DEMON_CHASE_REPATH` — five-odd metres at full speed — along its wander leg, away from the
victim it had just found. The one delay that survives is the `WaitForPath` guard under
"Repath and the switch rung": a demon acquired while its own first search is in flight
still waits for that answer, and turns on the tick it lands.

**Give up past ×1.5 that radius** — `RADIUS_HYSTERESIS`, the same enter/exit pattern as the
human's calm-down. It is the **first rung of `decide`** after the dead-target check: checked
before the kill, the lunge and the repath gate, so a demon dragged out of the ring leaves on
that same tick, and the two give-up exits — `GaveUp` and `Unreachable` ("A failed search
waits for the throttle") — are the ones that free a claim slot.

The two species' radii are not symmetric, and the ordering is worth holding: the human's
panic radius is longer than the demon's acquisition radius, so the demon almost always
starts its chase on an already-fleeing target.

### Chase claims

**Max 2 chasers per target**, counted by `ChaseClaims` (`demon/claims.rs`) — a value rebuilt
each tick from the `ChaseTarget`s of the demons in the query; **there is no standing claim
between ticks**, only the table's capacity: each system keeps its table in a `Local` cell and
refills it in place (`ChaseClaims::refilled`, reserve first), so the storm's rebuild allocates
nothing. **It cannot become a resource to share one build between acquisition and `chase`**:
the tables do come out equal (link №123 checked them tick by tick), but a new resource in the
world shifts the recorded replay run (`a_recorded_run_keeps_its_fingerprint` fails at tick 121
with demon logic unchanged) — a shared table is a replay-breaking change, the owner's word.
Only the two give-up exits, **`GaveUp`** and **`Unreachable`**, release a
slot, because after `Kill` and `LostTarget` the victim is gone and nobody will claim it
anyway; a **switch** moves one slot instead, with `ChaseClaims::transfer`.

### Repath and the switch rung

Repath is throttled (`DEMON_CHASE_REPATH`), and on that same tick the demon may **switch**
target — **a rung of the ladder, not a tail after it**: the search is a lazy sense
(`better_victim`) that `decide` asks only on the repath rung, and the answer is
`ChaseAction::Switch { to: Victim }`.

- Sharing its target: it takes any *unclaimed* human no farther than **×1.5** its current
  distance — this is what breaks up a pincer.
- Otherwise: whoever is nearer than **×0.7** of the current target — the anti-flip-flop
  margin, since near-equidistant victims would trade the demon back and forth every repath
  tick.
- Both cases require **`line_of_sight`** to the candidate, checked on the search winner only.
- A candidate under a `ChaseBan` is not offered in either case — the same presence check
  acquisition uses.

**These three live in `demon/decide.rs`, not `settings.rs`, on purpose.**
`MAX_CHASERS_PER_TARGET`, `SWITCH_DISTANCE_FACTOR`, `CLOSER_SWITCH_FACTOR` are rules of the
ladder — same placement as `FLEE_STEP`/`FLEE_SPREAD` in `human/decide.rs`, while the metres
the ladder consumes (`DEMON_AGGRO_RADIUS`, `DEMON_LUNGE_RANGE`, `KILL_DISTANCE`,
`RADIUS_HYSTERESIS`) do come from `settings.rs`. What moves to `settings.rs` is a constant
more than one owner reads — both species declaring it (`WANDER_MAP_MARGIN`), or a knob the
panel and the model share. A knob's own `_MIN`/`_MAX`/`_STEP` range is *not* such a
constant: it bounds its resource's field — the panel only renders it — so it belongs beside
that resource. `HumanStyle`, `DemonStyle` and `HordeStyle` keep their fields private behind
the **knob scale** (`prefs::Scale`; the mechanism is the ui-panels skill's): an accessor and
a setter per field, both fitting the value into the slider's range, so no reader decides for
itself whether a garbage value would hurt it. The file and BRP write the field through
reflection, and every field here has a consumer that does not survive garbage —
`DemonStyle::interval` into `Duration::from_secs_f32` (a negative or a NaN panics), an
unbounded `cap` (it fills the world), `HordeStyle::wave_size` into `Vec::with_capacity`
(beyond `isize` it dies there; merely huge, it holds the navmesh under trillions of scatter
tries), `wave_every` into the tick arithmetic (NaN or negative through `as u64` — zero ticks,
a wave every tick), a zero `wave_len` (the release queue never drains), a zero
`HumanStyle::body_radius` (every rest distance collapses). `speed`/`lunge`/`spread` were the
ones that only *looked* wrong with garbage — "the reader decides whether it matters" is the
rule under which a NaN `speed` reached a demon. Don't relocate anything here to "comply"
with the tuning-constants rule.

**A chaser with no first path yet skips the repath tick and waits.** Repathing cancels the
in-flight search, and whenever the pipeline answers slower than the victim changes tiles the
demon cancelled every answer and stood frozen at the portal. Once the first path lands,
coasting covers the repath gaps and cancelling becomes safe.

**The throttle clock runs only on the rungs the ladder reaches.** `chase` *asks*
`ChaseRepath` (`remaining() <= time.delta()`) and ticks it on `Hold`, `Repath` and `Switch`
only — `Lunge` and the wait freeze it, and nothing else in the code ticks it. The timer is
born at Wander → Chase already due (the first path to the victim goes out at once), and the
`Repath` that spends it restarts the full period, so the first *chase* path gets a whole
throttle period of walking instead of being repathed away the tick after it lands. After a
**lunge** the freeze delays
nothing — the lunge's `to_idle` empties the path and an answer arriving meanwhile is dropped
(`accept_answer` accepts only in `Pathfinding`), so on the tick the lunge is cancelled the
demon is `Idle` with a clean `ChaseMisses`, and the repath/switch rung fires whatever the
timer says — the one bypass the repath gate keeps. What survives is the throttle's *phase*:
that repath advances the frozen
remainder rather than a fresh period, so the **next** repath — and with it the next chance
to switch victim — may come one tick later instead of `DEMON_CHASE_REPATH` later. The
throttle is a floor between *timer-driven* repaths, not between repaths.

### A failed search waits for the throttle; a target that keeps missing ends the chase

**A failed search is not a lost path.** The repath gate has exactly one bypass: a demon that
is `Idle` with `ChaseMisses == 0` — a path dropped with no search having failed, i.e. a
cancelled lunge — asks on that same tick. `PathfindingError` waits for `DEMON_CHASE_REPATH`
like every timer-driven repath. Until 2026-12-11 `needs_path()` bypassed the gate for both
states, and a demon at a victim the mesh cannot seat filed a request **every tick** —
20–35 failures a second per demon until the end of the world (№92: 68.6 % of all answers in
Paris, 642 of 676 chasing demons standing still in the empty world). The pin that encoded
the loop, `a_lost_path_repaths_without_waiting_for_the_timer`, went with it.

**`ChaseMisses` counts the retries, and `Unreachable` ends the chase at
`GIVE_UP_AFTER_RETRIES` (2)** — a rung of `decide` after the lunge and before the repath
gate, taken in any `needs_path` state. Until link №111 (2026-12-17) it was gated on
`!has_path` — a demon on a stale path kept walking and retrying on the throttle, on the
premise that a target on the move may come back onto the mesh. Measured on Paris with a
probe over the chase's filings: of 7 590 retries filed by a demon walking a stale path
(`PathfindingError` with a path) 22 succeeded (19 of 1 191 after the first miss, 2 of 1 018
after the second, 1 of 2 391 after the third, 0 of 2 984 from the sixth on), while the
count ran on to 6+ — half of the city's «goal off mesh» refusals were those retries. The
victims are far fleers standing deep off the mesh: the grid-only sift returns their own
tile, and the nearest tile the mesh seats is over 4.5 m away (or none within the rescue
ring), so seating the goal on the mesh cannot reach them either. The stale path stays
under the demon after the exit — `back_to_wander` touches no `Movable` — and the wander
picker, let in by the `NeedsWanderTarget` a `needs_path` state carries, moves it onto a
new target. Pinned by `a_demon_still_walking_gives_up_once_the_misses_are_spent` and
`a_demon_walking_a_stale_path_gives_up_and_bans_its_victim`. `chase` increments the
count on a `Repath` issued from `PathfindingError`,
and also when `request_wander_path` could not file at all — a target no grid sift seats;
otherwise that demon re-asks every tick and leaves no trace in the search tallies. A
`Switch` zeroes the count: the misses belonged to the previous victim.

**A repath filed from a standstill to the demon's own tile is a miss too.** The sifted
goal comes back as the tile underfoot when the only passable tile near the victim is the
one the demon stands on: the victim is off the grid, inside the impassable tile behind a
wall. The tile path then answers "already there" and the lunge has no line of sight (it
is sampled to the victim's own tile), so the demon is stuck for good — and the answer is
a *successful* search, invisible to `ChaseMisses` and to every failure counter. Until
2026-12-12 such a demon re-requested every `DEMON_CHASE_REPATH` until the end of the
world (№92, Belgorod after the surrender rule: 38 of 70 chasers stood so). Now
`chase` counts that request like a failed retry, only for a demon with no path underfoot
(`stood_still`: a walker's target is still changing) and never twice for one request —
the `Repath` arm has already counted the one filed from `PathfindingError`. Two standing
replies later the demon surrenders and bans the victim like any other unreachable one.
Pinned by `a_demon_standing_at_an_off_grid_victim_gives_up_and_bans_it` and
`a_walking_chaser_is_not_counted_for_a_goal_underfoot`.

**The count is cleared by walking, not by filing.** `chase` zeroes `ChaseMisses` when it
finds the demon `Moving` with a path underfoot. Clearing it on the request instead would let
the count outlive the attempt that succeeded, and the next empty path — the cancelled lunge
of a demon standing *at* its victim — would read as `Unreachable`
(`a_walked_path_clears_the_miss_count`).

**The memory is a mark on the victim, not a cooldown on the demon** —
`ChaseBan { until, at }`, inserted by `chase` on the `Unreachable` exit: `until = SimTick +
CHASE_BAN_TICKS` (15 s at the 64 Hz step), `at` the victim's position on that tick.
Acquisition is pure distance: without a memory the same demon takes the same victim within
four ticks and the surrender reads as twitching in place. The mark sits on the victim
because the unreachability is a property of the victim's spot, not of the demon: with a
per-demon cooldown every newcomer would try, pause and leave at the same yard entrance in
turn. Both filters read it as a presence check (`Query<(), With<ChaseBan>>` + `contains`):
acquisition (`acquire_pass`) and the switch search in `chase`.

**A `ChaseBan` is about the victim's *spot*.** It is in force until its tick and only
while the victim stays within `CHASE_BAN_RADIUS` (2 m, one navtile) of `at`. The far-tier
fleers that fuel the loop stand `Idle` (№92: eleven of eleven sampled), so for them the
mark holds its full term; a victim that moves on — walks out of the yard, or is lifted onto
the mesh and runs when the camera promotes it — is fair game within a tick or two of moving.
Either way the lift is two compares per mark per tick, and no mesh query is made. **Don't
replace the spot rule with `Walkable::allows` per mark per tick**: `PolymeshBuild::contains`
is a BVH point query with a retry, marks run to thousands in a storm, and at 30× the pass
runs 1 900 times a second — by a rough count, not a measurement, of the order of a
millisecond per tick at two thousand marks, on a tick that is 3.9 ms in the storm. The
price of the spot rule: a victim that became reachable
*without moving* — the miss was the demon's own (`StartOffMesh`), or the two sit in different
mesh components (`ComponentsApart`, 0.4–3 % of the chase misses after №91) — stays off
limits until the term ends. Marking it is still right: acquisition is pure distance, and
without the mark the same demon takes it back next tick and twitches.

**`lift_chase_bans` keeps presence meaning "in force", and runs before acquisition** —
`TickStage::DemonBehavior`, `BothModes`, `.before(pick_wander_targets)`; the explicit edge
is what gives the sync point, so a lifted mark is gone for the acquisition of the same tick.
That is why both filters can be a plain presence check.

**`back_to_wander` needs no `Movable` here.** `Unreachable` fires only in a `needs_path`
state, where `NeedsWanderTarget` already stands, so the wander picker raises the demon on
the next tick; the hysteresis `GaveUp` still leaves an in-flight search alone (below, under
"What each exit from a chase strips").

### Lunge, kill, devour

**Lunge** — inside `DEMON_LUNGE_RANGE` *and* with `line_of_sight`, the demon drops its
path and steps `SimPosition` straight at the target at its speed plus `DemonStyle::lunge`.
Without it a chase never converts: a tile path aims at the tile *center* while the victim
keeps moving inside it, and the last ~1.4 m is never closed. A lunging demon carries
**`DemonLungeTag`** (set/cleared in `chase`); `draw_lunge_paths` draws its arrow at the
victim's live position. The lunge is the tick's only `SimPosition` writer for that demon
(it is `to_idle`d and excluded from separation), and it **collapses
`PreviousSimPosition` onto the landing point** — writers own the snapshot, and a stale
end would leave the demon trembling around the corpse for the whole devour pause.

**Kill** at `KILL_DISTANCE` is applied by a direct call, `kill_human` in `demon/behavior.rs`,
from `chase`'s loop — no event, no observer (its launch alone cost ≈11 µs of ≈30–40 µs per
kill, link №106). A `killed_this_tick` HashSet dedupes double kills within one command
flush. The function also
**releases a soul** at the victim's `SimPosition` — the visible side of `Telemetry::killed`;
the spark is `CONTEXT.md`'s **Soul** entry.

**What the remaining ≈28–33 µs per kill is made of (link №121, stub arms fitted per window on
chasers and kills):** the soul and the two blood spawns ≈6 µs, the corpse's own transition
≈5–8, the demon's side (`to_idle` + the chase set off + Devour on) at most ≈2 — the resolution
of the stand is ±4 µs, a calibration arm of eight extra archetype moves on the corpse read −3.
The rest is the application of the kill's thirteen commands and the observer runs each
`remove`/`insert` flushes. A kill is ≈7–10 archetype moves, not thirty: `remove::<T>()` is one
move per call whatever the bundle, and `with_child` spawns into the final archetype. Merging
the two `strip_movement` removes buys one or two moves ≈ 0.005 ms a tick — below a link's
0.01 ms threshold, so the kill chain is not a lever while the work stays in the tick; the
only larger one is moving the soul and blood out of it, which is the owner's word (link №113).

**What each exit from a chase strips is one list plus one exception.** The list is
`ChaseComponents` (`demon/components.rs`) — the five chase components, removed whole by
both exits. `kill_human` removes `PathfindingTask` / `PathfindingRequest` on top,
because an answer landing in Devour would `to_moving` the demon off the corpse; it may,
because it calls `Movable::to_idle` first. `back_to_wander` touches no `Movable`, so it
must **not** cancel the search: a demon left in `MovableState::Pathfinding` with no request
and no `NeedsWanderTarget` never wanders again.

**Devour** — pause `DEMON_DEVOUR_PAUSE` with a sine **pulse** ×1 →
`DEVOUR_PULSE_MAX_SCALE` over `DEVOUR_PULSE_PERIOD`, scale reset on exit.
All four numbers live in `settings.rs`, none inline in `demon/behavior.rs`. The pause is
rolled **in `kill_human`, from the demon's own decision stream** — so a kill advances
the killer's `WanderIndex` by one, the only such advance outside a decide-driven system. It
stays deterministic because `kill_human` is called inside `chase`, in the same
`FixedUpdate` tick; moving the kill to `Update`, or rolling the pause from a shared
generator, breaks replay (`determinism`).

### Speed

**`DEMON_SPEED`** — one base for every state, `HUMAN_FLEE_SPEED × 1.35` (true of the
*average* human since `Pace`); **no per-state demon speeds** — the rule is `CONTEXT.md`'s.
The `DemonStyle::lunge` multiplier is applied at the one line in `chase` that steps
`SimPosition`, never written into `Movable::speed`. `Movable::speed` is written once, at
spawn; `sync_demon_speed` applies slider moves (gated by `demon_speed_changed`, a
`Local` compare of the style's `speed` field — the human's `spread_changed` mirrored;
not `resource_changed::<DemonStyle>`, which a step of any other slider would also
fire).

### The spawner

**`DemonSpawner`** — the burst, the interval, the cap in **`DemonStyle { cap, interval,
speed, lunge }`** (sliders of the Sim tab's Demon section, persisted; `DEMON_CAP` /
`DEMON_SPAWN_INTERVAL` are only its `Default`) and the `PlayPhase::Live` invariant are
`CONTEXT.md`'s. The burst is capped too (`DEMON_INITIAL_BURST.min(cap)`, fanned over the
reduced count), and the timer's period is re-synced inside `tick_spawner`, because restart
and city switch rebuild `DemonSpawner` whole. **A portal-born demon gets no passability
check of its own**: it appears on the rim (`PORTAL_DIAMETER / 2 + PORTAL_RIM_MARGIN`), and
the ground under that circle is vouched for by the portal snap's clearance, not here — the
mechanism and its pin are `navigation-deep`'s ("prune_unreachable and the portal snap"). **The background pace** is the
owner's revision of 2026-11-29: the waves are the main source, the background is a slow
trickle — one demon per sim-second — that only seeps between them. (Until then the
interval was 0.03 s, the phase-4 ×10 decision that filled the cap in ~110 sim-seconds and
drowned the waves; the wave hearth was drawn anywhere on the map at the same time.) A
persisted `settings.toml` written before that revision still carries the old interval —
the default moves only for a fresh file or after the Debug tab's `reset`.

### The horde

**`demon/horde.rs`** — waves over the background, the plan ×10's phase 4.
`HordeStyle { wave_size, wave_every, wave_len }` is a persisted settings group (three more
rows of the Demon section); zero `wave_size` is waves off — the background-only world.
`HordeSchedule { next_wave_tick, wave_index, release }` is run state,
reset by `WorldStarted`; it lives in the same `TickStage::Spawner` chain, after
`tick_spawner` — burst, background and wave are one order class. The rhythm: when
`SimTick` reaches `next_wave_tick`, the wave plays from the **clean stream of its number**
(`stream(seed, Demon, HORDE_WAVE_KEY + wave_index)` — created and dropped in one call,
`determinism`), drawing release positions (rejection-sampled passable within
`WAVE_SCATTER` 50 m of **the portal**, portal centre fallback) and the lull
(`wave_every × (1 ± 0.25)`); then the schedule advances. The portal position is an input
of `plan_wave` beside the navmesh, not a draw: the owner's revision of 2026-11-29 moved
the wave out of the random map-wide hearth it had under plan ×10, so the stream no longer
draws a hearth tile (a replay-breaking change — the wave stream's draw count changed).
A wave stands as a patch rather than on the portal rim because a hundred-odd demons on one
circle are crushed by separation on their first tick. The release spills `wave_len`
demons per tick through the same `spawn_demon` — the command burst is spread. **The cap is
common to both sources** (owner's decision): a wave commits `min(wave_size, free)`, the
release queue counts against the cap (`HordeSchedule::pending()` — `tick_spawner` checks
`spawned + pending`), a partial wave is legal, a full cap turns waves into empty lulls.
Every demon carries the portal as its **`WarpOrigin`** (the component every demon has,
`#[require]`d by `Demon`), so a wave disperses away from the portal like the background.
The first wave goes out with the initial burst (`next_wave_tick`
starts at 0). Diagnostics: `sim/horde_ms`; `Census.wave` is the waves-so-far count, also
printed in the tick-spike line.

**A demon acts from the first tick it exists**, the initial burst included — held by the
schedule, not by luck: the spawner sits in `TickStage::Spawner`, before `DemonBehavior`, and
in `SimPipeline::BothModes` (`demon/mod.rs`) — the spawn flush on that edge is what seats the
newborn in the incremental demon grid (the `Add<Demon>` observer), so it is targetable at once. The `Live`-only rule is not covered by the
warmup hold — that pause belongs to `sim_time` and space unpauses it — which is why the
`WorldStarted` reset is matched on the precondition **no demon may be alive when a run
starts** (`demon::on_world_started` says so). On such a tick — outside `Live`, with the
pause lifted — the spawner writes no `sim/spawner_ms`/`sim/horde_ms` while the other
`sim/*_ms` are re-measured; the skip's tail `clear_skipped_spawner`
(`run_if(not(in_state(PlayPhase::Live)))`, in `TickStage::Spawner` after the spawn chain)
clears both histories, so a warmup tick reads «not measured», never the previous run's
numbers (pinned by `a_tick_outside_live_leaves_the_spawner_unmeasured`). A `DemonSpawnPause` staging
existed and was removed on request; staging an entrance again means a new component,
not reviving that one.

**Acquisition is quartered in `Live`** (`ACQUIRE_SLICE_TICKS` = 4, `demon/components.rs`):
every wandering demon gets a `DemonSlice<S>` at spawn (`PawnId % 4`), and
`acquire_slice::<S>` runs only on ticks where `SimTick % 4 == S` — one quarter per tick,
so a fresh demon waits up to 3 ticks for its first target, invisible next to the
spawner's rate. Exactly one slice per tick also means every pass sees complete
`ChaseClaims`: a claim made this tick lands before the next quarter runs, so nothing
overclaims. The slices and the deterministic `acquire_targets` share `acquire_pass`; the
wiring is the far tier's slice mechanism (`src/slices.rs` — `slice_gated!` in
`demon/mod.rs`, `Live`-only, `pick_wander_targets` → slices → `chase`), and under the
determinism toggle the slices don't exist — the whole pass runs every tick, so the replay
never sees the quartering.

## Telemetry

`{killed, escaped}`, BRP-readable; `killed` is what the **Souls reaped** HUD counter shows
(`ui/stats.rs`, first in the left column, outside the settings tabs — panel internals live
in the **ui-panels skill**). The Sim tab's **World** section is a different thing: seed and
determinism row, no telemetry. The outcomes grow incrementally, from events; the per-state
side of the ledger is **Census** (`census.rs`): humans/demons/corpses/souls/fleeing/
wandering/moving/chasing/wave, recomputed once per **frame** in `Update` — never per tick — by
`count_census`; HUD and the tick-spike reporter (`sim-speed` skill) read the resource, BRP
answers `res get Census`. The invariant `alive + killed + escaped == PopulationSize` is
debug-checked there per frame, in `PlayPhase::Live` — the `Warmup` of a reload still
carries the previous run's telemetry (an R restart passes no `Warmup`), and the check also
stands down while the
batched spawn's queue exists (the clock mismatch above). The check-paused rule is
`CONTEXT.md`'s.
