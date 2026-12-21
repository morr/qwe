# Crowd — separation and destination slots

Detail behind `movement/separation/` and `movement/destination.rs`. The summaries live
in `CONTEXT.md` (Simulation).

## Separation

**Separation** (`movement/separation/`, toggle in the Nav tab, persisted)
— soft pairwise anti-overlap: pawns on screen keep their body radii apart; the radius
knob and why it is wider than half the sprite — `CONTEXT.md` and the doc of
`HUMAN_BODY_RADIUS`. Deliberately local and cosmetic, four
gates in order: **the mode** (`separation_runs`) — no separation under determinism, and
none on the grid backend either (`PolymeshDebug::enabled` off; why — the doc of
`separation_runs` and of `ContinuousSpace`). The panel treats this exactly like determinism
(`separation_allowed_by_mode`, the one rule shared
by the schedule and the panel), and `SeparationHolds` is cleared as soon as the mode
turns the run off.
Then: the toggle; **once per rendered frame** (it lives in `FixedUpdate`
right after `move_moving_entities`; at 30x that schedule runs ~1920 ticks/s and even 0.03 ms per tick
would eat ~6% of a real second; the run's
outputs — holds, steer, block — serve every tick until the next run: freshness is
per-frame by charter, the one residual speed dependence, bounded at one frame of
staleness and released per tick against fresh positions); **zoom
below `CITY_ZOOM`** — farther out a
pawn is 1–2 px and overlap does not read. Candidates come from both coarse grids via
`for_each_in_rect` over the viewport (`VIEW_MARGIN` slack), then a throwaway fine grid
(`separation_cell()` — its size rule is in its doc) resolves pairs; the run is
**dt-invariant**: one long dt equals N
short ones, so separation behaves the same at every sim speed (the decay and its
clamps — the docs of `SEPARATION_RATE`, `SEPARATION_MAX_SPEED` and `SEPARATION_MAX_STEP`;
the split by mobility — `DEMON_MOBILITY`).

Rules that keep the push from fighting the walk it is correcting, each fixing a
symptom that was visible on screen:

- **the longitudinal push is kept on purpose** (`damp_along_heading`, share
  `SeparationStyle::backstep`, default `SEPARATION_BACKSTEP` **1.0 — nothing is damped
  at all**) — the retired `across_heading` and the funnel sweep that fixed the knob at
  1.0: the doc of `SEPARATION_BACKSTEP` in `separation/tuning.rs`;
- **the pawn behind gives way** (`shares`) — for a pair on roughly the same course
  where **exactly one** has the other in front, the
  follower takes the entire correction and the leader none; the two conditions of a
  queue, the converging pair (`opposed`) and `yields` picking the yielder by `PawnId`:
  the doc of `shares` in `separation/pairs.rs`;
- **a walker squeezes past a stander** (`pass_squeeze`, `SEPARATION_PASS_SQUEEZE` 0.6) —
  in a pair where exactly one is walking the rest distance shrinks to 60 % for as long as
  the pass lasts; what it does for the destination-slot lattice is in the doc of the
  constant. Squeezing the **pass**, not the crowd, is the whole
  point — the earlier `compress` knob shrank by neighbour count, i.e. hardest exactly
  where the crowd stands still, and a settled crowd ended up permanently overlapped (93 %
  of a pawn's time inside another body on the lab's funnel);
- **a fifth of pawns dodge left** (`left_share`, `SEPARATION_LEFT_SHARE` 0.2) — the
  personal and stable side, the two pictures one side for everyone produces, and the
  street measurement: the doc of the constant and of `side_of` in `separation/pairs.rs`;
- **head-on pairs step right** (`sidestep`, strength `SeparationStyle::sidestep`) — why
  a head-on pair has no lateral component otherwise: the doc of `sidestep` in
  `separation/pairs.rs`. Whatever `backstep` does with that
  correction it stays collinear, so in the push branch the sidestep is the *only*
  lateral component such a pair ever gets and it must stay above zero (the steering
  below is the other answer, and it bends the walk instead of the push);
- **a blocked pawn steers aside** (`SeparationSteer`, strength `SEPARATION_STEER` 1.0) —
  the push moves a **position**, steering turns the **heading** of the walk; the head-on
  spread of exactly 0.00 m it answers: the docs of `SeparationSteer` and
  `SEPARATION_STEER`. Its release within `steer_release` of a waypoint and its
  **drop for the tick whose deflected step would land in an impassable tile**
  (`Walkable::coast_allows`, grid-only like coasting) are `movement/step.rs` — the
  refusal walks the plain course, it does not halt;
- **a blocked pawn eases off** (`SeparationHolds`, share `SeparationStyle::hold`,
  default `SEPARATION_HOLD` **1.0 — i.e. no easing off at all**, since steering solves
  the same problem better; every fraction below 1 measurably ruins convergence) — who
  is held and who never is, the equilibrium the hold breaks, the arrival it is granted
  within the rest distance of its goal (`BodyScale`), and the bracing that is counted
  for everyone: the docs of `SeparationHolds`, `SEPARATION_HOLD`, `BodyScale` and
  `advance_stuck` in `separation/solver.rs`.

A push into an impassable tile is dropped (`rescue_*` only
catches failed path searches, it would never find a pawn squeezed into a wall). The sim
is knowingly camera-dependent — the user's viewport-only
optimization accepts that; off-screen crowds still stack and pay nothing.
`sim/separation_ms` measures **per run** (~60/s), not per tick like its `sim/*_ms`
neighbours.

**The crowd demo** — reproduced and measured on demand by
`examples/demos/crowd_demo/` — a windowed scene running the real `separate_pawns` on
an empty navmesh, with the crowd arranged into the cases that are otherwise waited for
(a pile, a funnel, counter-flowing columns, a walled corridor, real wander AI), a
body-radius gizmo per pawn and a live count of overlapping pairs. It navigates the way
the game does — `find_path_polymesh` over an empty `MapData`, on the default-on
polymesh backend; why separation only exists there, why the corridor walls live in
`MapData::walls` as well as in the grid and why there is no key to switch the scene to
the grid backend — the demo's module doc. A query that finds no path leaves the pawn
standing and
ticks a `path misses` counter — falling back to a straight line would walk it through
the wall and read as a working scenario. Traps that scene made visible and any
measurement of separation has to respect: **count only pawns inside the camera rect**,
**allow a millimetre tail** and **measure lateral spread against the crowd's own mean,
not the map centre** (each with its reason in the demo's module doc and `metrics.rs`),
and **a scenario's spawn spacing has to be re-checked against `HUMAN_BODY_RADIUS`**
(the
columns kept a 1.2 m step through the 0.45 → 0.9 m radius change and spawned already
overlapping, so the run measured recovery from the spawn, not flow).

**The separation lab** (`SeparationLab`, `SeparationStats`, `SeparationSteer`;
`tools/separation_lab/`, findings in its `REPORT.md`) — the numeric knobs of separation,
split in two by type: `SeparationLab`'s own fields **are live in the game** (where each
default lives, and why neither type is a `SettingsGroup` — the doc of `SeparationLab`).
Everything the game does *not* run sits in `SeparationLab::experiments`
(`SeparationExperiments`) — every one
off by default, so those branches of the solver never execute in a game build, and a
`lab.experiments.…` read is the marker that says so; promoting a knob to the game means
**moving the field**, which `game_defaults_keep_every_experiment_off` forces you to
notice. What `SeparationStats` counts is **one run of the
world**, not the session, and what the lab made visible before `SeparationSteer`
answered it — the docs of `SeparationStats` and `SeparationSteer`; the one trap of the
steer, `Movable::last_direction` staying the **desired** heading, is at the step
(`movement/step.rs`).

## Destination slots

**Destination slot** (`movement/destination.rs`) — the reservation that stops two pawns
from being aimed at the same point. A **slot** is a `k × k` block of navtiles,
claimed by one pawn
(`DestinationClaim`, reverse-indexed by the `DestinationClaims` resource); its goal is
strictly the block's **centre** tile, and the lattice follows the
`HumanStyle::body_radius` slider (the Nav tab's `Slots`
group, and the crowd demo). Why a block and not a tile or a fractional lattice, why the
centre is fixed, and the one-tile floor that belongs to the sum in
`slot_side_with_slack` — the module doc of `destination.rs`.

The radius lives with the **human**, not with separation, precisely because slots read it
too and they run even when separation is toggled off — while it sat in `SeparationStyle`
the panel printed `off` under determinism and the knob went on reshaping the slot
lattice. A taken
slot moves the goal outward by ring search (`nearest_tile_where`,
`DestinationClaims::claim_slot`), bounded by the
`SlotSearch` resource, `CLAIM_SEARCH_METERS` 16 m by default and a slider in the crowd
demo (not a `SettingsGroup` — its doc says why); the keys of the search and the branch
where nothing is free
inside the bound are the doc of `claim_slot`. A
pawn that finds nothing also loses its previous claim, so a
saturated crowd churns reservations. **Free is measured by the active backend**
(`Backend::walkable()`, `assign_destination_slots`), not the bare grid — the doc of the
system says why; on the grid backend the two answers coincide, so
the replay yard sees no difference.

### Who gets which slot — `SlotMatching`

Ring search per pawn is only *one* of the two ways the goals of a batch are handed out,
and not the default one. The single entry point for both is the free function
`claim_batch` (`movement/destination.rs`), used by `assign_destination_slots` in the game
and by `drive_routes` in the crowd demo; the mode is `SlotLab::matching`. The grouping
of a batch, and why a group of one goes to `claim_slot` in either mode — the doc of
`claim_batch`.

- **`SlotMatching::Greedy`** — pawn after pawn, in the order the batch arrived: each one
  ring-searches for the nearest free slot to the goal (`claim_slot` above).
- **`SlotMatching::Batch`** (`#[default]`, `DestinationClaims::claim_group`) — slot after
  slot, **from the rim of the bunch inward**; why the rim first — the doc of the variant.

Batch became the default because the measurement paid
for it on every criterion (`tools/separation_slots_lab/REPORT.md`, 3.1: `net` −23 %,
`travel` −36 %, `through` −70 %, idle drift −49 %, and `sep_ms` *falls* because the crowd
spreads out). Its price against `n` ring searches and its failure mode are the doc of
`claim_group`.

`SlotLab` (`Reflect` resource, registered in `MovementPlugin`) is to slots what
`SeparationLab` is to separation: a measuring rig whose default reproduces the shipped
behaviour; which of its knobs the game reads and which are the demo's alone — its doc.

The claim is **not** released on arrival: a pawn standing on its slot is exactly the
occupancy being modelled. It moves on the next target selection, and is released by an
`On<Remove, DestinationClaim>` observer on despawn (escape, restart, city switch) and by
the corpse strip (`human/corpse.rs::to_corpse`). Hook point is a single system,
`assign_destination_slots` over `Added<PathfindingRequest>`, registered in both
dispatcher chains; the `Update` registration needs an explicit
`.after(human::pick_wander_targets)`, or the request reaches the dispatcher unslotted
every so often. The `Added` filter is why `Movable::to_pathfinding` removes the old request before
inserting a new one (`references/pipeline.md`). Who is excluded — chase and flee — why
this runs in **both** modes with no camera gate, and the determinism of the assignment
(no `HashMap` iteration in the output, the batch sorted nearest-pawn-first with
`order::pawn_key` as the tie-break) — the module doc of `destination.rs`.
