---
name: species-behavior
description: Use when working on pawn behaviour in qwe — the human and demon decision ladders (human/decide.rs, demon/decide.rs), their behavior.rs state machines, wander/flee/chase/devour, the flee fan, PanicRecoil, Pace, chase claims and the lunge, the demon spawner, corpses, the spatial grids and the tick stage order (TickStage) — and on how a pawn is drawn — the silhouette atlas and its glyphs (silhouette/, silhouette/figure.rs), the screen-size floor and the two LOD systems, the portal vortex and its stain (portal.rs). Deep detail behind CONTEXT.md's Simulation and Look summaries.
---

# Species behaviour — deep detail

Detail behind `src/human/`, `src/demon/`, `src/movement/wander.rs` and `src/spatial.rs`;
the drawing half of a pawn — `src/silhouette/`, `src/portal.rs`, the looks — lives in
`references/look.md`.
`CONTEXT.md` names the states and the invariants; this file is the mechanism behind them and
the measured reason each rung sits where it does.

**Changing that mechanism is changing this file, in the same turn** (`AGENTS.md`, "Required
Reading"); the term itself still goes to `CONTEXT.md`.

Neighbouring skills: pathfinding, separation and destination slots are `navigation-deep`
(`references/crowd.md` for the crowd lab); the RNG stream every decision draws from is
`determinism`.

## References

- **`references/look.md`** — how a pawn is drawn: the silhouette atlas and its glyphs, the
  corpse pose and tint, the panic tint, the demon's halo, blood (pool, spatter, growth),
  the screen-size floor and the two LOD systems, and the portal vortex with its stain.

## The fixed step

**TickStage** (`tick_stage.rs`, `FixedUpdate`): the ordered list, what derives from
`TickStage::ORDER` — the empty `DemonGrid` slot included — `SimPosition` /
`PreviousSimPosition`, the pinned order around them and the reason demons act first are
`CONTEXT.md`'s. The one lesson that lives
here: **the demon spawner sits in `Spawner`, before `DemonGrid`/`DemonBehavior`, for the
chain edge** — the edge is what puts a sync point between the spawn commands and the
first demon-reading system, and the grid observer fires on that flush, so a demon is in
the grid on the tick it is born. With no edge the flush landed on either side of the
grid update depending on the executor.

**Movable** — the state machine and its transitions are `CONTEXT.md`'s. What lives here:
`to_idle` cancelling an undispatched `PathfindingRequest` (with its `RequestedAt`) is what
keeps a human calming down from leaving a flee search to be computed and thrown away.

## Spatial grids

**`SpatialGrid<T>`** — the cells, the live `pos_of` read, the incremental maintenance
and the `PawnEdit` door reporting every move for both species are `CONTEXT.md`'s
(**SpatialGrid<T>**, **SimPosition / PreviousSimPosition**). What lives here:

- **The human grid keeps a lane of wanderers** (`CONTEXT.md`): a stale `true` is harmless (the
  query still filters); a stale `false` is a missed panic, which is why hand-built yards
  insert wanderers with `insert_in_lane` and `panic_pass` tests the flag before `get`. A
  second grid of its own was rejected: `swap_remove` and the push of a calmed-down
  runner order a cell's wanderers differently there, and the panic order with them.
- The one rescue site that cannot write through the door in place is **promote** — a far
  fleer lifted there (`assign_lod_tiers`) cannot write during its rect walk, because the
  walk holds the grid shared, so the door collects the teleports (`DeferredRelocations`) and
  the system flushes them right after (pinned by
  `a_fleeing_pawn_rescued_on_promote_moves_in_the_grid_and_on_screen`).
- **A radius wider than a cell widens the ring by itself** — "the cell is at least the
  radius" is not a rule the search leans on, and a walk pinned to 3 × 3 would calm a
  fleer down with a demon still in the ring (pinned by the two second-ring tests in
  `tests/spatial.rs`).

**A tie in distance is broken by `PawnId`, not by traversal order** — `CONTEXT.md`'s.
Ties are rare (5 in 3.84 M searches over five simulated minutes on Tula), but
the alternative rule is "whoever the cell walk reached last", i.e. the history of spawns and
deaths. The ordering doctrine is `movement/order.rs`; why it matters is `determinism`.

## The decision ladder

`human/decide.rs`, `demon/decide.rs`. The shape and the three things that deliberately
stay outside `decide` — the expensive senses asked lazily, the world-touching work whose
*terms* still come out of `decide`, the RNG rolls — are `CONTEXT.md`'s; where the stream
actually advances is `determinism`'s. (`Entity` appears in exactly one place —
`demon::decide::Victim`, so the ladder can *name* the victim it picked; the rule's point,
no world and no queries, is intact.)

## The wander skeleton

`movement/wander.rs` — the *order* of one target-picking step, shared by both species, is
`CONTEXT.md`'s, and so is its not opening the `SimRng`. The per-species policy — for the
human `human/systems/wander.rs::choose_target`, a pure function; for the demon the two
lines around `away` in its own system — is where the skill's "where a pawn wants to go"
lives.

## Human

States in `human/behavior.rs`, rules in `human/decide.rs`: **Wander** ⇄ **Flee**, plus
**Escape** and the terminal **Corpse**. The ladder application is **one mechanism for both
tiers** (plan К3) — `CONTEXT.md`'s, **Human** states; the cross-tier pin is
`the_same_pawn_rolls_the_same_dice_in_both_tiers` (`human/lod/tests.rs`). The wander
target choice itself stays per-tier by design: the near pawn takes building errands
(`choose_target`), the far one strolls only.

### Population size and the batched spawn

**`PopulationSize`**, the pump, the two registrations, the census standing down while the
queue exists and the batching pin are `CONTEXT.md`'s (**PopulationSize**, **Batched spawn**,
**Telemetry**); the BRP read (`res get PendingPopulation`) is `.agents/live-app-project.md`'s.
Two traps live here:

- **An app that wants another size inserts it after `add_plugins`** —
  `determinism::replay::replay_app` does exactly that, and swapping the two lines would
  silently put the whole 200 000 back into the replay test.
- Demo stands do not use it: `crowd_demo` hand-spawns its own pawns with the same bundle
  (`scenario.rs::spawn_pawn`) because `HumanPlugin` would settle the whole city.

### Wander

**`WanderPause` is drawn per arrival, not stood at every one** — `roll_wander_pause`
(`human/systems/wander.rs`), the share and the 2–10 s range are `CONTEXT.md`'s; the three
reasons — the roll goes on the target, not on the human; it is thrown at the choice of the
next target, out of the same decision stream; a zero pause costs no step — are that
function's doc. A target is a
point of the passer-by's route, not the errand he went out for.

Unconditional in exactly one place: **calm-down** (`FleeAction::CalmDown`,
`human/behavior.rs`) always stands the full pause, no share roll.

**`HumanFirstWanderTag`** — the very first target is always the *near* stroll, and its
first sift does not re-ask: `CONTEXT.md`'s, **HumanFirstWanderTag**.

**Pace** — `CONTEXT.md`'s; the one rule here is that every writer of a human's
`Movable::speed` goes through `Pace::speed`, because that field is overwritten on every
Wander ⇄ Flee transition.
`sync_human_pace` applies slider moves, picking the base off `Has<FleeRepath>`. Its gate
is `systems::spread_changed` — a `Local`-backed compare of `HumanStyle::spread`, not
`resource_changed::<HumanStyle>`: the resource also carries `body_radius` (a slider on the
Nav tab), and gating on the whole resource re-tuned all 20 000 humans on every 0.01 m step
of a radius drag.

### Flee

The panic radius, the repath period, the hysteresis, the cell `panic` pass and the
flee fan are `CONTEXT.md`'s. What lives here:

- **Gate at the system, never at a stage or a wrapping set** (`near_fleer_exists`): a
  set's condition is folded once per schedule run, at its first system — for
  `TickStage::HumanBehavior` that is before `panic`. The gate is a live query, no
  resource: a new resource shifts the recorded run. On an empty near tier `flee`'s body
  still built the set of chased targets (7–8 µs a tick, №127); the skip removes it. What
  a skipped system reads in the diagnostics is `sim-speed`'s.
- **The marked cells of the panic pass are listed in first-visit order**, and that list
  is the order of the panic records and of the fleers' rows in their archetype. It is a
  contract, not an accident: never sort it, never rebuild it from a coverage mask
  scanned by cell number (the mask candidate of link 118 was declined for exactly this,
  №119 — its second pass would cost what the marking costs today, plus the first); the
  order is pinned by `panic_marks_cells_in_first_visit_order_not_by_cell_number`. The
  pass's measurements: the old per-demon walk paid nine cell
  visits per demon per tier — 0.45 ms a tick on 3 500 demons in a world without humans
  (perf journal 75) — and one `Query::get` per pair, of which the runners were 60–67 %
  before the lane (№118); the worst case "a horde and calm pawns in the same
  cells" is still demons per wanderer.
- **The first repath happens on the panic tick itself** — `panic_pass` inserts
  `FleeRepath`
  already due (`Timer::almost_finish`), so `flee_pass`, chained right after it, takes the decision
  rung on that same tick; otherwise a walking human (`Moving`, so no `needs_path`) would
  keep its stroll path at flee speed for up to a full repath period.
- The every-tick exact nearest-demon search used to cost 40 % of the sim tick; the
  decision-tick gate and the cell-occupancy probe between them are `flee_pass`'s doc.

**Escape** — `CONTEXT.md`'s; the despawn sits inside `FixedUpdate`, where the chained stage
sets give it a sync point (AGENTS.md, "Where a mass despawn may happen").

**The far flee form is a value path: `FleeRepath` alone (№129)** — `CONTEXT.md`'s,
**Camera LOD**. What it does not say: a hand-built yard runner needs the
timer — a bare `HumanFleeTag` on a far pawn is not a runner any more (the old
`a_far_runner_escapes_at_the_edge` shape); both shapes are legal on a demoted near
fleer, the timer is the fact. Pinned by
`panic_marks_far_cells_in_first_visit_order_not_by_cell_number` (the №119 order holds on
the far form too) and `census_counts_a_far_runner_as_fleeing_not_wandering`. The
literal "no archetype move" was declined: the timer needs a home (`Movable` is exactly
64 B) and the lane would want hand-written writers; see perf journal 87.

### PanicRecoil

The vector, the two filters (`RECOIL_CONE`, `RECOIL_MIN_ERRAND`), the
never-a-stroll rule and the no-buildings exception are `CONTEXT.md`'s; why the ban is taken
in `human::decide` before the flee fan is applied is `FleeAction::Flee::ban`'s doc. What
lives here:

- Since the first repath lands on the panic tick, a fleeing human practically always carries
  a ban; the no-ban state survives only as the initial one, before a human has ever
  panicked.
- Measured on the live Paris storm (perf journal
  15): the tick spikes and the elevated per-tick cost of the first ~10 minutes of a
  world are archetype-space churn, and the old insert-per-repath recoil was its one
  continuous generator — two archetype moves per fleeing human per repath cycle,
  hundreds per second in a storm, thousands at 30×.
- On the no-buildings fallback stroll the cone is tested **after** `clamp_to_map`, which
  turns the direction around at the map edge.

### Camera LOD (far tiers and slices)

`human/lod.rs` — the ×10 plan's Phase 2. The tiers, the markers, `LodDwell`, the
transition rules and the slice's behaviour are `CONTEXT.md`'s (**Camera LOD**); a far
pawn is still drawn — a dot in the far crowd layer (`references/look.md`, **The far
crowd layer**). `FarSlice<0..7>` is `const`-generic because an archetypal filter is the
only way a slice system avoids walking all 200k. What lives here:

- **A far pawn never holds a request** — neither `PathfindingRequest` nor the
  `Pathfinding` state: the only request writers are near passes, and the `Update` pair
  `assign_lod_tiers → pick_wander_targets` is a plain `.chain()`, whose edge carries the
  sync point — the demote applies before the picker, which filters `Without<FarTag>`.
  That sync point is a lock, not a by-product (`chain_ignore_deferred` would hand a
  pawn demoted this frame a request to sleep on until promote; №105's finding, №112's
  reading — pinned by `a_pawn_demoted_this_frame_is_not_picked_this_frame`).
- The value form (№109) was chosen over the tag form because the price of a far wander
  cycle was two `NeedsWanderTarget` archetype moves (№104). Promote returns the near
  form **by state** (`Moving` → moving tag, no target tag; `Idle`/`PathfindingError` →
  target tag; `Pathfinding` → nothing — a defensive arm: demote turns a waiting pawn
  `Idle`, so promote never meets a far pawn in `Pathfinding`, and the pin builds that
  state by hand).
- **The far slice's one measurement its doc lacks**: a standing far fleer's ask paid ≈500 ns
  (the nearest-demon search is one cold read, №97) — 90–95 % of the flee decisions were
  such asks, ≈40 % of the slice body in storm, and a cold ground lookup per standing
  pawn was another 19 %. The rest of the №110 rhythm — the beat rounded to slices, the
  cooldown, the lift gate — is `far_slice`'s doc (`human/lod.rs`).
- **A site that moves a standing far pawn or changes the grid under it must arm
  `Movable::ground_stale`** — a missed one is a
  pawn stuck for good (№92); each site has its pin (`lod/tests.rs`; the error transition's
  in `movement/components.rs`). The grid has no writer in `Playing` —
  only the load thread writes it, and a restart or a city switch respawns every pawn
  fresh (armed); the mesh rebuild's `rescue_trapped_entities` need not arm it either,
  its `allows` being stricter than `coast_allows`.

### Corpse

The transition (`human::to_corpse`), what it strips and what is deliberately kept on the
body are `CONTEXT.md`'s (**CorpseTag**) and `to_corpse`'s doc. **A fresh corpse is not
forever**: the baking and the despawn slot are `references/look.md`'s (**Corpse
baking**), and **the field does not outlive its run** — the bake's `WorldStarted`
observer despawns the chunk entities together with the storage; without the reset the
previous run's blood rendered on and new kills spawned a second entity per cell (обзор
№61, поймано живьём).

## Demon

States in `demon/behavior.rs`, rules in `demon/decide.rs`: **Wander** (target biased away
from the portal) → **Chase** → **Devour** → Wander. A demon carries `UrgentPath` always,
and `movement::BodyScale::DEMON` — its body is the one thing movement would otherwise have
to infer from the species. The look — the `Ember` glyph and the halo — is
`references/look.md`.

### Wander

The policy — the cone around the away-from-`WarpOrigin` vector, the portal as every
demon's origin, no `WanderPause` analogue and no `WanderHeading` — is `CONTEXT.md`'s.

**Three draws from the decision stream on every pick, in this order: fallback angle → cone
rotation → distance.** The first is the argument of `normalize_or`, which takes a *value*,
not a closure — it is rolled even when the demon is far from its origin and the fallback is
thrown away. Making it lazy would drop a draw on nearly every pick and desynchronise every
recorded replay (`determinism`): if it ever changes, it changes as a replay-breaking change,
not as a tidy-up.

### Acquisition and give-up

**Enter when the nearest human within `DEMON_AGGRO_RADIUS` still has a free claim
slot and carries no `ChaseBan`** — `CONTEXT.md`'s (**Demon** states). A demon takes aggro
from the first tick it exists, the initial burst included — in `Live` its acquisition
quarter may lag that by up to 3 ticks (The horde).

**The first chase path is requested on the tick the demon takes aggro** — `CONTEXT.md`'s;
the why: a fresh timer left a walking wanderer (`Moving` gives
neither `repath_due` nor `needs_path`) on `Hold` for the whole throttle period: up to
`DEMON_CHASE_REPATH` — five-odd metres at full speed — along its wander leg, away from the
victim it had just found. The one delay that survives is the `WaitForPath` guard under
"Repath and the switch rung": a demon acquired while its own first search is in flight
still waits for that answer, and turns on the tick it lands.

The two species' radii are not symmetric, and the ordering is worth holding: the human's
panic radius is longer than the demon's acquisition radius, so the demon almost always
starts its chase on an already-fleeing target.

### Chase claims

**Max 2 chasers per target**, a value rebuilt each tick with no standing claim between
ticks — `CONTEXT.md`'s (**Demon** states); each system keeps its table in a `Local` cell and
refills it in place (`ChaseClaims::refilled`, reserve first), so the storm's rebuild allocates
nothing. **It cannot become a resource to share one build between acquisition and `chase`**:
the tables do come out equal (link №123 checked them tick by tick), but a new resource in the
world shifts the recorded replay run (`a_recorded_run_keeps_its_fingerprint` fails at tick 121
with demon logic unchanged) — a shared table is a replay-breaking change, the owner's word.

### Repath and the switch rung

Repath is throttled (`DEMON_CHASE_REPATH`), and on that same tick the demon may **switch**
target — **a rung of the ladder, not a tail after it**: the search is a lazy sense
(`better_victim`) that `decide` asks only on the repath rung, handing it a `SwitchRule`
(the radius and the chaser limit), and the answer is `ChaseAction::Switch { to: Victim }`.
The two cases — ×1.5 for an *unclaimed* human (it breaks up a pincer), ×0.7 for a nearer
one (the anti-flip-flop margin) — and their filters are `decide`'s doc.

**These three live in `demon/decide.rs`, not `settings.rs`, on purpose.**
`MAX_CHASERS_PER_TARGET`, `SWITCH_DISTANCE_FACTOR`, `CLOSER_SWITCH_FACTOR` are rules of the
ladder — same placement as `FLEE_STEP`/`FLEE_SPREAD` in `human/decide.rs`, while the metres
the ladder consumes (`DEMON_AGGRO_RADIUS`, `DEMON_LUNGE_RANGE`, `KILL_DISTANCE`,
`RADIUS_HYSTERESIS`) do come from `settings.rs`. What moves to `settings.rs` is a constant
more than one owner reads — both species declaring it (`WANDER_MAP_MARGIN`), or a knob the
panel and the model share. A knob's own `_MIN`/`_MAX`/`_STEP` range is *not* such a
constant: it bounds its resource's field — the panel only renders it — so it belongs beside
that resource. The style groups' private fields behind the **knob scale** are `ui-panels`'
(`prefs::Scale`); each field's doc names what garbage would do there. Don't relocate
anything here to "comply" with the tuning-constants rule.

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
remainder rather than a fresh period (unless it had already run out), so the **next** repath — and with it the next chance
to switch victim — may come one tick later instead of `DEMON_CHASE_REPATH` later. The
throttle is a floor between *timer-driven* repaths, not between repaths.

### A failed search waits for the throttle; a target that keeps missing ends the chase

**A failed search is not a lost path.** The gate's one bypass and the wait are `CONTEXT.md`'s
(**Demon** states). Until 2026-12-11 `needs_path()` bypassed the gate for both
states, and a demon at a victim the mesh cannot seat filed a request **every tick** —
20–35 failures a second per demon until the end of the world (№92: 68.6 % of all answers in
Paris, 642 of 676 chasing demons standing still in the empty world). The pin that encoded
the loop, `a_lost_path_repaths_without_waiting_for_the_timer`, went with it.

Until link №111 (2026-12-17) the misses count was gated on
`!has_path` — a demon on a stale path kept walking and retrying on the throttle, on the
premise that a target on the move may come back onto the mesh. Measured on Paris with a
probe over the chase's filings: of 7 590 retries filed by a demon walking a stale path
(`PathfindingError` with a path) 22 succeeded (19 of 1 191 after the first miss, 2 of 1 018
after the second, 1 of 2 391 after the third, 0 of 2 984 from the sixth on), while the
count ran on to 6+ — half of the city's «goal off mesh» refusals were those retries. The
victims are far fleers standing deep off the mesh: the grid-only sift returns their own
tile, and the nearest tile the mesh seats is over 4.5 m away (or none within the rescue
ring), so seating the goal on the mesh cannot reach them either. The stale path stays
under the demon after the exit (pinned by `a_demon_still_walking_gives_up_once_the_misses_are_spent` and
`a_demon_walking_a_stale_path_gives_up_and_bans_its_victim`). `chase` increments the
count on a `Repath` issued from `PathfindingError`,
and also when `request_wander_path` could not file at all — a target no grid sift seats;
otherwise that demon re-asks every tick and leaves no trace in the search tallies. A
`Switch` zeroes the count: the misses belonged to the previous victim.

**A repath filed from a standstill to the demon's own tile is a miss too** — `CONTEXT.md`'s.
Until
2026-12-12 such a demon re-requested every `DEMON_CHASE_REPATH` until the end of the
world (№92, Belgorod after the surrender rule: 38 of 70 chasers stood so). `chase` counts
that request only for a demon with no path underfoot (`stood_still`) and never twice for
one request — the `Repath` arm has already counted the one filed from `PathfindingError`.
Pinned by `a_demon_standing_at_an_off_grid_victim_gives_up_and_bans_it` and
`a_walking_chaser_is_not_counted_for_a_goal_underfoot`.

**The count is cleared by walking, not by filing.** `chase` zeroes `ChaseMisses` when it
finds the demon `Moving` with a path underfoot. Clearing it on the request instead would let
the count outlive the attempt that succeeded, and the next empty path — the cancelled lunge
of a demon standing *at* its victim — would read as `Unreachable`
(`a_walked_path_clears_the_miss_count`).

**The memory is a mark on the victim, not a cooldown on the demon** — `CONTEXT.md`'s
(**Demon** states). Acquisition is pure distance: without a memory the same demon takes the same victim within
four ticks and the surrender reads as twitching in place. The mark sits on the victim
because the unreachability is a property of the victim's spot, not of the demon: with a
per-demon cooldown every newcomer would try, pause and leave at the same yard entrance in
turn.

**A `ChaseBan` is about the victim's *spot*.** The far-tier
fleers that fuel the loop stand `Idle` (№92: eleven of eleven sampled), so for them the
mark holds its full term; a victim that moves on is fair game within a tick or two of moving.
**Don't
replace the spot rule with `Walkable::allows` per mark per tick**: `PolymeshBuild::contains`
is a BVH point query with a retry, marks run to thousands in a storm, and at 30× the pass
runs 1 900 times a second — by a rough count, not a measurement, of the order of a
millisecond per tick at two thousand marks, on a tick that is 3.9 ms in the storm. The
price of the spot rule: a victim that became reachable
*without moving* — the miss was the demon's own (`StartOffMesh`), or the two sit in different
mesh components (`ComponentsApart`, 0.4–3 % of the chase misses after №91) — stays off
limits until the term ends.

**`lift_chase_bans` keeps presence meaning "in force", and runs before acquisition** —
the explicit edge is what gives the sync point, so a lifted mark is gone for the acquisition of the same tick.
That is why both filters can be a plain presence check.

**`back_to_wander` needs no `Movable` here.** `Unreachable` fires only in a `needs_path`
state, where `NeedsWanderTarget` already stands, so the wander picker raises the demon on
the next tick; the hysteresis `GaveUp` still leaves an in-flight search alone
(`ChaseComponents`' doc).

### Lunge, kill, devour

**Lunge** — `CONTEXT.md`'s (**Demon** states). Without it a chase never converts: a tile
path aims at the tile *center* while the victim keeps moving inside it, and the last ~1.4 m
is never closed. The lunge is the tick's only `SimPosition` writer for that demon
(it is `to_idle`d and excluded from separation), and it **collapses
`PreviousSimPosition` onto the landing point** — writers own the snapshot, and a stale
end would leave the demon trembling around the corpse for the whole devour pause.

**Kill** at `KILL_DISTANCE` is applied by a direct call, `kill_human` in `demon/behavior.rs`,
from `chase`'s loop — no event, no observer (its launch alone cost ≈11 µs of ≈30–40 µs per
kill, link №106).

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

**Devour** — the pulse and the rolled pause are `CONTEXT.md`'s (**Demon** states). The
pause stays deterministic because `kill_human` is called inside `chase`, in the same
`FixedUpdate` tick; moving the kill to `Update`, or rolling the pause from a shared
generator, breaks replay (`determinism`).

### Speed

**`DEMON_SPEED`** — one base for every state, **no per-state demon speeds** — the rule is
`CONTEXT.md`'s (**DEMON_SPEED**). The `DemonStyle::lunge` multiplier is applied at the one
line in `chase` that steps `SimPosition`, never written into `Movable::speed`;
`sync_demon_speed`'s gate is `demon_speed_changed` — the human's `spread_changed` mirrored.

### The spawner

**`DemonSpawner`** — the burst, the interval, the cap in `DemonStyle`, the `PlayPhase::Live`
invariant and the background pace are `CONTEXT.md`'s (**DemonSpawner**, **Horde**). What
lives here: the burst is capped too (`DEMON_INITIAL_BURST.min(cap)`, fanned over the
reduced count), and the timer's period is re-synced inside `tick_spawner`, because restart
and city switch rebuild `DemonSpawner` whole. **A portal-born demon gets no passability
check of its own**: it appears on the rim, and the ground under that circle is vouched for
by the portal snap's clearance, not here — the
mechanism and its pin are `navigation-deep`'s ("prune_unreachable and the portal snap").
A persisted `settings.toml` written before the 2026-11-29 revision still carries the old
interval — the default moves only for a fresh file or after the Debug tab's `reset`.

### The horde

**`demon/horde.rs`** — waves over the background; `HordeStyle`, `HordeSchedule`, the clean
stream of the wave's number, the scatter around the portal, the common cap and the first
wave with the burst are `CONTEXT.md`'s (**Horde**). What lives here:

- The schedule lives in the same `TickStage::Spawner` chain, after `tick_spawner` — burst,
  background and wave are one order class.

**A demon acts from the first tick it exists** — The fixed step. The `Live`-only rule of the
spawner is not covered by the warmup hold — that pause belongs to `sim_time` and space
unpauses it — which is why the `WorldStarted` reset is matched on the precondition **no
demon may be alive when a run starts**. What a skipped spawner reads in the diagnostics is
`sim-speed`'s. A `DemonSpawnPause` staging
existed and was removed on request; staging an entrance again means a new component,
not reviving that one.

**Acquisition is quartered in `Live`** — `CONTEXT.md`'s (**Demon** states). Exactly one
slice per tick also means every pass sees complete
`ChaseClaims`: a claim made this tick lands before the next quarter runs, so nothing
overclaims.

## Telemetry

`{killed, escaped, baked}`, BRP-readable; `killed` is what the **Souls reaped** row of the
HUD's counter block shows (`ui/stats.rs`, the block first in the left column, outside the
settings tabs — panel internals live in the **ui-panels skill**). The Census, the per-frame
count, the invariant and its two stand-downs are `CONTEXT.md`'s (**Telemetry**).
