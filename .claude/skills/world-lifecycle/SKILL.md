---
name: world-lifecycle
description: Use when working on how a qwe world comes up, restarts or is replaced — AppState/PlayPhase and the warmup hold (loading.rs), SimBootPlugin, WorldInitSet, the MapLoadJob background thread and its loader screen, the WorldStarted seam and run-state resets, RestartEvent/RestartPending, the City resource and the city-switch reload, DespawnOnExit enforcement. Deep detail behind CONTEXT.md's App lifecycle summary.
---

# World lifecycle — deep detail

Detail behind `src/loading.rs`, `src/restart.rs`, `src/city.rs` and
`src/map/osm/load_thread.rs`. `CONTEXT.md` names the states and the seams; this file is the
mechanism behind them, and why each piece sits in the schedule slot it does.

**Changing that mechanism is changing this file, in the same turn** — a new phase, a moved
reset, a new spawn site that has to be torn down, a changed loader state. This file is what
the next session reads instead of the code. The term itself still goes to `CONTEXT.md`.

## The two states

**AppState** (`loading.rs`) — `Loading → Playing`. `Loading` shows the loader screen
(progress text, red error + **Retry** button on failure). **All world spawning happens in
`OnEnter(Playing)`**, never in `Startup`.

**PlayPhase** (sub-state of `Playing`) — `Warmup → Live`.

**WorldInitSet** — ordering inside `OnEnter(Playing)`: `Navmesh → Spawn`. The navmesh must be
filled before the population spawns, or humans land in the river.

## Warmup

During **Warmup** the world exists but `Time<Virtual>` is **paused** and the loader screen
stays up reading "Routing pawns... N left".

`poll_warmup` counts pawns *inside the camera view* that still hold a `PathfindingRequest` /
`PathfindingTask` and flips to `Live` when none are left, or after `WARMUP_TIMEOUT` (logged
as a warning). `WARMUP_GRACE` keeps "no requests yet" from meaning "done".

**It counts only what the dispatcher will actually serve** — the zoom half goes through
`movement::waits_for_camera` (the dispatcher's own rule, warmup asking with margin 1.0 —
exactly the frame, what the player can actually see) and **`UrgentPath` for the species
half**. Until `UrgentPath` existed it re-derived the species half by hand, and "the same
cutoff" was only half true.

Reason for the hold: all 20 000 humans queue a path in the same frame, and without it the
visible ones stood still for the first seconds. Typical warmup **~0.15 s** — see
`HumanFirstWanderTag` in the `species-behavior` skill. **The logged line's number is
bigger than the routing half**: the Warmup phase begins when `Playing` is entered, so the
entry frame (map-mesh spawns + first GPU upload) runs *inside* it and lands in
`WarmupProgress.elapsed` — the line reads "routed in 2.19–2.32 s" on a cold Paris process
(entry frame 2.15–2.27 s + routing ~0.1 s; обзор №33, 2026-11-20). Read the line as
"how long the loader stayed up after the world was built", not as dispatcher throughput.

`Live` is what despawns the loader and reveals the game UI (`GameUiRoot`).

Under **determinism** the warmup means something else entirely — it waits for the wanted
navigation backend and skips the pawn count altogether; see the `determinism` skill.

## SimBootPlugin

`loading.rs` — how a world is brought up, **one implementation for the game and for the
replay app**: the two states, the `WorldInitSet` chain, the warmup pause, and the
**WorldStarted** announcement on entering `Live` (chained *before* the unpause).

The pause lives here rather than in `SimTimePlugin` even though it drives `Time<Virtual>`:
it is a property of the phase, not of the speed regulator — and the replay app cannot take
the regulator (it measures wall clock), so before the move it ticked during warmup while the
game did not, and had to announce the world start by hand to stay ahead of that tick.

**Unpausing in `StateTransition` takes effect from the next frame**: this frame's
`Time<Virtual>` was already advanced in `First`. Pinned by `loading.rs`'s own tests.

**The pause itself bites the very frame it is set in** — `pause_world` zeroes the
frame's already-counted delta (`advance_by(Duration::ZERO)`). Without that the
entry frame ran 1–2 unannounced ticks of the world before the `WorldStarted`
announcement — the deterministic run then started on that invisible run's
leftover, diverging between boots with the entry frame's timing (found in
разрез №44). The warmup pin now carries a real delta: without the zeroing it
leaks 16 ticks.

## MapLoadJob / JobState

`map/osm/load_thread.rs` — a background `std::thread` that prepares everything not needing ECS:

```
Connecting{attempt} → Downloading{bytes,total,bytes_per_sec} → Parsing
→ BuildingNavmesh → Pruning → BuildingMeshes
→ Done(LoadedWorld{map, portal, meshes}) | Failed(msg)
```

Polled via `Arc<Mutex<_>>` by `poll_job`; every state is a line on the loader screen. **The
load is one overlapped shape** (`prepare::build_overlapped_world`): a navmesh lane (fill →
snap → `open_sealed_fences` on a **clone** of the map) goes beside the meshing lanes; a
second wave starts once the gates lane joins — prune ∥ polymesh ∥ **fences**
(`prune_unreachable` + `drop_gate_scratch` — the gates-then-prune order holds: a fence that
sealed a plot with doors has to open before that plot is thrown away as unreachable). The
polymesh and fences lanes both read gates — the polymesh through the polygonal build
(navigation-deep skill), the fences through `fence_gaps`, whose merged gap list starts with
`fence.gates` — so both build from clones with the gates already open (each wave-two lane
holds its own clone; a `MapData` clone is megabytes, milliseconds against the meshing wall).
The clone's gates merge into the world's `MapData` after all lanes join, so the resource
sees the same gates the polygonal mesh was built from.

Until journal 66 the shape was picked by the entry fence bucket (`fences::entry_step_hidden`,
now `#[cfg(test)]`): a **visible** fence step kept a serial prefix (`fill → snap →
gates+prune`, then the lanes) because the fences lane was expensive there (2.3–2.8 s on
Paris) and the lanes' race for cores must not move its start — the run №12 lesson. Journal
63 cut the fences lane to ~1.0 s, the meshing wall became the roads lane, the gate lost its
reason, and the fences lane moved to the second wave: the overlapped shape now runs on
every entry zoom (−0.39 s owner's Paris view, −0.27 s Tula). A serial construction survives
only as the pin's reference (`prepare.rs::build_world_meshes`, `#[cfg(test)]` — lanes in
plain parallel groups, no overlap).

**The thread is thin: prune → `load` → meshing.** `download::load(store, extract, knobs,
finish, fetch, report)` — the loader crate's door (`qwe_osm_loader::download`, the osm-map
skill) — is the one door "city → map": snapshot (`qwe_osm_loader::store`) → JSON cache →
network, with the self-healing and the answer check inside. It takes
the cache directory, the finisher the parsed map is handed to — the game passes
`map/osm/assemble.rs::finish`, the ground pockets — the network loader
(`fetch_from_mirrors`, or `None` for the examples,
which then only read) and a `report` closure it hands `LoadStep` values to (the thread
turns them into `JobState` — the door writes no resource). A snapshot hit skips the JSON
read and the assembly entirely — the parse and the ground pockets — and shows as
`Parsing` on the loader; the gates and pruning above
run on the decoded map exactly as on an assembled one (the snapshot is written from the
assembled map, before any of those steps touch it).

**The meshing lanes run in waves around the navmesh lane** (`map/prepare.rs::
build_overlapped_world`): buildings ∥ roads (both verge steps) ∥ the planting lane ∥ the
navmesh lane start together; then prune ∥ polymesh ∥
fences (the entry bucket's step) behind the gates join — one
thread per group, since the
`MapData` is final by then and each group fills its own lists. **The planting lane**
(`trees::plant_trees`, about 0.2 s on Tula) is the game's — the parse leaves the tag
facts — and its result is world state, not map data (`WorldMap { map, trees }`, osm-map
skill): the set is composed from it and written into `world.trees`, the one write into
the world before entry, and only then start its two readers — the small lane (parking
layout, surfaces, trees — the conifer field and the crowns over the planted set — rails
of every zoom step, the car placement) ∥ the inspect index base; no lane writes into
`MapData`. The planting is joined **after the second wave is spawned**, so the wave
follows the navmesh whichever of the two lanes finishes first. Styles — height
mode, road style/shape, tree styles, car
occupancy, the polymesh panel, the **entry zoom** (`camera::next_entry_zoom`, the same
decision `place_camera_on_world_ready` makes at entry: the fences lane must know the
bucket the camera will open on) — arrive as a `StyleSnapshot` taken at thread start
(`loading.rs::MeshInputs` — `OnEnter(Loading)` and Retry); the settings groups are already
restored by then (`PrefsPlugin` at `App` build), so the snapshot reads the saved values — except
`RoadShapeOnMap`, seeded in `Startup`, after the first entry: the cold-entry snapshot carries the
default road shape, and **no road rebuild follows** — `rebuilds_on` stands on `retuned`, whose
change window closes on the loading frames (the condition is evaluated every frame, `Loading`
included), so the road layers keep the default shape until
a real retune — and the panel does not supply one: its first show is no writer
(`shape::tests::the_first_show_of_the_knobs_is_no_retune`; live, a cold start with a saved
`taper = 15` prints exactly the two thread `road meshing:` lines — a rebuild prints its own) or the next reload (`loading::tests::the_cold_entry_snapshot_carries_the_default_road_shape`,
`shape::tests::the_seed_is_never_a_retune`). What catches up at world entry is the car placement
(`rebuild_cars` re-places on a key mismatch) and the inspect index (the thread lands its
base while still `Loading`; the pieces come with `spawn_map` a frame later and are applied as
the piece pass alone — a full rebuild there built an unchanged base for ≈200 ms); the parse gets the saved lane width off the
sliders (`ParseInputs`). A knob changed mid-load reaches only the world-entry systems that
compare a key — the car placement (`CarPlacement::refresh`), the fence zoom bucket (`rebuild_fences`),
the polymesh panel
included: its key rides with the build (`PolymeshBuild::built_for`, stamped by the lane and
by the panel task, `set_ready` copies it verbatim), so a radius changed mid-load is stamped
with the snapshot key and the first Playing frame's `sync_polymesh_build` starts the regular
async rebuild (pinned in `polymesh::tests`). Buildings, trees and fences catch nothing
(`rebuilds_on` on `retuned`, link №145; pinned in
`loading::tests::a_knob_moved_during_loading_is_not_retuned_in_the_first_playing_frame`): entry
spawns the thread's meshes, and for trees the set, the conifer field and the tree-row band are
rebuilt from the live knobs while the crowns stay under the snapshot, until the next retune. Industry
and standing wagons are in neither list: no snapshot fields, and their entry is their own unconditional
`rebuild_*` in the `OnEnter(Playing)` chain, meshed in the entry frame from the live resources (the wagon
bucket seeded right before it by `seed_zoom_bucket`, bypassing change detection), so a mid-load write
reaches them — a height mode written mid-load tilts the cylinders while the houses stay under the
snapshot; the raw-OSM level the wagons read is the parse's (`MapData::knobs`), and one written mid-load
is caught by `city::parse_knobs_diverged` as a world reload on the first Playing frame, not by
`rebuilds_on` — while a flip in the frame that orders the reload is read by `ParseInputs` on the
next frame's `OnEnter(Loading)` and so reaches the new world's parse with no second reload (both
stand-pinned in `src/map/wagons/tests.rs`, module `reload`, link №171; the entry itself — `tests/map.rs`,
link №149). The
sun is not in the snapshot at all: the lanes read the process global (`sun::apply_sun`,
`PreUpdate`, no state gate) at mesh time, so a sun that settles mid-load reaches only the lanes
meshing after it. Side outputs of the thread's road build run at default too: `adopt_road_build`
re-inserts `TramTracks` and `RutLines` unconditionally on world entry and, on a road
rebuild, only when their value changed (the rut overlay's only entry signal is that
insert; both readers' meshes are functions of the value), so the first Playing frame
prints `tram meshing: hidden` (the tram is off — the crate only counts the tracks) and
runs an empty rut-overlay swap (the Debug toggle is off); a rebuild whose knobs left the
laid tracks and the rut lines alone does neither (pinned in
`roads/tests/adopt.rs::a_rebuild_with_the_same_side_outputs_reports_no_change`). The thread writes the
lane-width global itself (from `MapData::knobs`, the same value `adopt_lane_width` writes at
entry) and chunks the opaque layers (`into_chunks`) — the old entry-frame cost, split 15.7 s,
lives here now. The polymesh lane follows the Navmesh panel's toggle and hands its build to
`PolyNavmesh::set_ready` in the `Done` branch, so the async panel build never starts. A panic
in any lane is `Failed`, not a hung loader — and so is a panic **anywhere on the load
thread**: `start_load_thread` wraps the whole body (`run` — download, snapshot, assemble; the
overlapped `build_overlapped_world` with all its waves) in `catch_unwind`, and a caught
panic lands as `Failed("load thread panicked: <payload>")` with the Retry button showing.
A meshing lane joined by `prepare.rs::join` reports its own text instead — `polymesh meshing
panicked` — and the only trace in the log is the lane's own panic record. In `Failed` the app
is in `Loading`: the game UI is hidden and the city switch is gated on `Playing`, so a city
that fails on its saved knobs (Paris with the polymesh radius 0.4, link 155) fails again on
every Retry until the radius is changed from outside — a BRP write to `PolymeshDebug`
before Retry (measured, link 155: the world came up), or `settings.toml` before a launch.
The whole-thread catch is old (no review №25, 2026-11-20: before the catch those panics
stalled `JobState` mid-phase and the loader screen hung silently forever). The navmesh `RwLock`
and the job `Mutex` are
**poison-tolerant everywhere** (`unwrap_or_else(PoisonError::into_inner)` — `ArcNavmesh`
helpers, `Backend::grid`, the two overlapped-lane writes in `prepare.rs`,
`MapLoadJob::set`, and both `loading.rs` lock sites): a panic
holding the write guard poisons the lock for the rest of the process, and without
tolerance every Retry would panic on `PoisonError` forever — the recovery exists because
the next load overwrites the whole grid. Readers only run in `Playing`, which a failed
load never enters.

`Done` is the whole world: `poll_job` inserts the map (`WorldMap`), `PortalPos`, the prebuilt
**`InspectIndex`** and a
**`PreparedMeshes`** resource; `OnEnter(Playing)` then only *spawns* — `spawn_map` (parking
layout resource, surfaces, the road split build — common layers once, both steps' own
layers, buildings), `spawn_rails` (all steps),
`cars::seed_parked_cars` (the placement cache pre-filled), `trees::spawn_prepared_trees`,
and `fences::rebuild_fences` takes the entry-bucket fence layer out of `PreparedMeshes`
(each system takes its lists out of `PreparedMeshes` with `std::mem::take`; the fence
layer was built for the predicted entry zoom — a mismatch with the camera's bucket falls
back to the in-frame build). The cheap,
camera-bucket-dependent meshes (cars' bodies, wagons, industry, tram, the tree-row
band) are still built at entry — they cost 1–15 ms each.

- `total` is `None` in practice (chunked answers, gzip strips `content-length`), so the
  screen shows MB + rate.
- **`Connecting` is mostly Overpass computing the query server-side** — measured 62 s before
  the first byte on Paris. The screen says "Waiting for Overpass" and ticks seconds off
  `Time<Real>`; minutes here are normal, not a hang.

**Rule: heavy init belongs in this thread, not in `OnEnter(Playing)`** — no frame is drawn
inside a schedule, so work there freezes the loader on its last message. The meshing is the
rule's second application, after the navmesh: entry-frame cost measured 15.7 s on Paris
before the move (journal entry 10), ~1.5 s after it.

The query, the mirrors and the cache are the `osm-map` skill.

## WorldStarted — the run seam

`loading.rs`, event. "The world begins a new run" — the single seam both lifecycle paths
share. Fired from exactly **two** places:

- entering `PlayPhase::Live` (first launch, city switch);
- every restart (`on_restart` — it passes through no state, so `OnEnter` never refires for
  it).

**All run state is reset by observers of this event, each living in its owning module** —
`SimClock` + `TickDebt`, `SimTick` + the frozen `Backend`, `Telemetry`, `DemonSpawner` +
`HordeSchedule` (the horde's schedule and its pending release queue, `demon/horde.rs` —
the spawner's observer already carries the "no demons alive" precondition and the warning,
so the horde's own reset stays silent),
`SeparationStats` (the crowd-demo counters), `BakeQueue` (the corpse bake queue —
`human/corpse.rs`'s `reset_bake_queue`; a new run queues corpses fresh), and **two entity-carrying fields** — the baked
corpse field with its chunk entities (`silhouette/bake.rs`, wiped) and the far crowd field
with its chunk entities (`silhouette/far.rs`, **re-read from the world**, below; both
fields are `PointField` of the shared chunk-field module `silhouette/field.rs`, whose
tests carry the life matrix of both layers); the
component cannot cover them on the restart path, because a
restart passes through no state and `DespawnOnExit` never fires there. `grep "On<WorldStarted>"` enumerates them.

**The two announcements do not hold the same world.** A restart despawns the pawns *before*
it triggers the event and orders the new population after it — at the announcement there
are no pawns, so a wiped field is simply empty. The `Live` entry announces the warmup's own
population: anything that settled during the warmup — the population pump, the LOD demote,
the far crowd chunks — is already there, and its inserts fired *before* the event. A reset
of state that the warmup can fill must therefore be **re-read from the world**, not wiped:
the far crowd field was wiped, and the pawns that went far behind the loader kept `FarTag`
with a hidden sprite and no dot until a promote/demote cycle returned them — nothing
re-inserts an existing component, so the `Insert<FarTag>` observer never fired again
(10 238 pawns on Tula, обзор №74). Run state proper (`SimTick`, `Telemetry`, the spawner)
does not move during the warmup — the sim is paused — so a wipe is right for it.

**Membership is not kept by hand.** It is held from the outside by two pins in
`tests/determinism.rs`, both running the second run in the *same* `App`:
`a_restart_replays_the_run` compares run fingerprints — a forgotten reset diverges whether
or not anyone wrote it down — and `a_restart_rebuilds_the_same_world` compares what the
fingerprint does not carry: every component set of the project with its entity count, and
every resource's value through reflection (the four clocks and `SoulMote` excepted — they
outlive a restart by design). The second one is what catches a reset whose damage the
fingerprint cannot see: remove `CorpseTag` from `on_restart`'s despawn and the corpses of
the previous run survive the restart with the fingerprints still identical. What neither
sees is state invisible to the ECS inventory — unreflected resources (`Backend`,
`FarCrowdField`, `DestinationClaims`: listed by name, not by content) and entities without
a project component; such a reset needs its own pin next to its observer (the regulator has one in `sim_time`, the frozen
`Backend` one in `determinism`, the separation counters one in
`tests/movement.rs::a_new_run_inherits_no_separation_counters` — separation does not run
under determinism at all, so the fingerprint cannot see them; the chunk-entities one is
`silhouette/field.rs::a_restart_wipes_the_field_and_its_chunk_entities` (both layers) —
meshes are render
state, the fingerprint cannot see them either, and the old field rendered on after a
restart until the fix, обзор №61). Details — the `determinism`
skill.

**Map-derived state is not run state.** `NorthstarGrid` and `PolyNavmesh` are cleared by the
city switch alone — a restart keeps the map, and with it the northstar hierarchy (tens of
seconds of every core to rebuild; the numbers are in `northstar.rs`'s module doc).
**The map layers are not either**: the three that enter the world by their own
rebuild in the `OnEnter(Playing)` chain (wagons, industry, tram — no thread meshes)
survive a restart untouched — `OnEnter` never refires for it, no `RestartEvent` or
`WorldStarted` observer reads a layer, and none of their inputs moves. This needs
its own pin because the replay world has no `MapPlugin`:
`src/map/industry/tests.rs::a_restart_keeps_the_layers_that_enter_by_their_own_rebuild`
— a stand with no reset owner at all, where the event lands unanswered. The claim with
**every owner present** (the replay plugin list plus `SimTimePlugin`) and on both
announcements, the restart and the `Live` entry of a new world, is `mod resets` there.
The one remesh an R can bring is the camera's (below): the view returns to the start
one, and a zoom-bucket crossing rebuilds like any zoom. **State
that describes the live scene leaves with the scene** — on `OnExit(AppState::Playing)`, in
the owner's plugin, the slot `navigation::clear_map_backends` set: the far crowd field is
cleared there (`far::clear_far_field`; its chunk entities go by `DespawnOnExit`). A scene
storage that outlived `Playing` is not harmless: the far crowd field did, and in the new
city's warmup its rebuild ring walked the previous city's dead cells, a despawn of an
already-despawned mesh entity each — 712 warnings on Tula (обзор №74). The corpse field
still outlives the scene until `WorldStarted`; no effect was found (its rebuild walks
dirty cells only and swaps a mesh asset, never an entity) — clear it the same way if one
appears.

**Process-level state is neither.** The silhouette atlas (`Silhouettes`, filled once in
`Startup` by `SilhouettePlugin` — an asset, not a world entity, which is why it belongs in
`Startup` next to the camera and the UI shell rather than in `OnEnter(Playing)`) depends
on neither the city nor the run and survives a restart and a city switch alike;
`spawn_population`, `spawn_demon`, `on_restart`, `chase`'s `kill_human` and `spawn_portal`
read it as a plain resource. An app without `SilhouettePlugin`
(replay, tests) `init_resource`s it empty and draws squares — never a rebuild.

## Restart

**RestartEvent** (`restart.rs`, R key or BRP) — despawns humans / corpses / demons / walkers
(demon halos and blood pools are their children and go with them; souls are not on the list —
a `SoulMote` despawns itself, see `species-behavior`; the baked corpse chunks and the far
crowd chunks are not on the list either — their `WorldStarted` observers despawn them,
above), fires
**WorldStarted**, re-orders the population: `PopulationSpawn::spawn` inserts the
`PendingPopulation` queue (the despawn above has already happened), and the batched-spawn
pump (`species-behavior` skill) settles it over the next ticks/frames. The navmesh
persists: it is filled once per city. Under determinism this replays the previous run
tick for tick — the pump is tick-bound there, so the population exists on the same ticks
in every run.

**A restart passes no phase.** `on_restart` runs in `PreUpdate` through no state: the phase
stays `Live`, `Time<Virtual>` is untouched (a player's pause is kept; a reload drops it at
`resume_world`), no loader, no hold, `WarmupProgress` untouched. Ticks run while the pump
settles the population — under determinism exactly the cold entry's shape, so the replay
holds. The camera's observer of the same event carries the same `AppState::Playing` gate: a
bare `brp event RestartEvent` in `Loading` moves nothing.

**The R reader's slot.** The key is read by `trigger_restart` — `PreUpdate` after
`InputSystems`, gates `in_state(AppState::Playing)` and `not(typing_in_text_input)`;
`PlayPhase`, the city, determinism and the world's age are not gates. `just_pressed` lives
from one `InputSystems` to the next (the clear is the first line of `keyboard_input_system`),
so a hotkey read in `Update` sees any press; the R reader is the one read in `PreUpdate`,
a sibling of the BRP injector `dev.rs::apply_virtual_key` — same slot, no edge: today the
reader runs first and `brp key KeyR` restarts nothing (it prints `consumed` all the same;
the fix — an edge after the injector — awaits the owner's word; pinned in `restart.rs::tests`).
Rule: a hotkey read in `PreUpdate` after `InputSystems` is ordered after the injector, or a
`brp key` never reaches it. An R restart writes `restart: despawning N scene entities` and
no `warmup:` line.

**The hold is the player's pause.** Space or `brp resume` lifts it during `Warmup`, and
`FixedUpdate` ticks before the announcement. Under determinism there is no `Backend` until the
first one, so only the pump works: the whole population settles behind the loader, and the
entry run will not replay its seed (R after it is a clean run; `poll_warmup` warns).

**The restart seam is accepted in `Warmup` too** — its gates are `AppState::Playing` only; a
restart there re-orders the population under the loader and `poll_warmup` enters `Live` at
once: the hold is lost (live mode; under determinism the `Live` entry announces again, on the
built backend, so the fallback snapshot never ticks).

**RestartPending** (`restart.rs`, resource) — "a restart was ordered". The only way to ask
for one from anywhere but the R key: changing the **world seed** or flipping
**Deterministic**, whether from the panel or over BRP.

`trigger_pending_restart` consumes it in **`PreUpdate` after `InputSystems`** — the same slot
the R key uses and for the same reason: `on_restart` tears the scene down inside an observer,
so triggering it from `Update` would kill entities that sibling systems have already queued
commands for (CLAUDE.md, "Where a mass despawn may happen").

It always fires `RestartEvent { to_portal: true }`: a changed world setting means a
*different* world, and leaving the camera where it was makes the restart invisible.

**RR** (double press of R) and any `to_portal: true` restart move the camera to the
portal at `START_ZOOM` regardless of `CameraPositionMode` — the camera side is `ui-panels`.

## City and the city switch

**City** (`city.rs`, resource, remembered by `prefs.rs`) — which city the map is built
from; the enum in `city.rs` is the list. Moscow is nine extracts, one per administrative
okrug, since one `MAP_SIZE` frame covers only a sliver of it. Each city carries its **geo
center** (bbox center of the Overpass extract), its **portal hint** and its **cache slug**.
`MAP_SIZE` and therefore the derived `grid_size()` are shared, so switching city never
resizes the navmesh.

**A city switch is a full world reload.** Writing `City` (the select or BRP) sends the app
back to `AppState::Loading`:

1. leaving `Playing` despawns the scene (`DespawnOnExit`, below);
2. the load thread downloads / re-parses the new extract;
3. it refills the same navmesh (`fill_from_mapdata` resets it first) and re-snaps the portal;
4. `OnEnter(Playing)` rebuilds map and population and resets the camera
   (`camera.rs::place_camera_on_world_ready`).

`NorthstarGrid`, `PolyNavmesh` and `WarmupProgress` are reset on the way; run state waits for
**WorldStarted** on the new world's `Live` entry.

**The switch is gated on `in_state(Playing)`** — restarting a load on top of a running one
would put two threads into one navmesh.

**The frame that ordered the switch was still a `Playing` frame**: roads and cars skip their rebuild
in it (`rebuilds_on` asks `world_reloading`; the transition itself applies at the next frame's
`StateTransition`, so what that frame rebuilt lives one render), the other layers need no guard —
none of their inputs orders a reload; a retune coinciding with that frame costs one mesh, which
leaves with the scene. A zoom-step crossing needs a wheel event in that very frame: the switch
itself moves the camera only on the new world's entry (`place_camera_on_world_ready`), where every
bucket is re-seeded too (`seed_zoom_bucket`) — the stale step of the departing frame never reaches
the next world
(osm-map, `references/layer-seam.md`, the paragraph on the frame that orders a reload).

The same reload path is taken by the **navtile size** cycler, with one difference: the camera
stays where it was (same city, same spot under inspection). A settled new **lane width**
reloads the same way, and so does **Raw OSM** (`RawOsmKnobs`, Debug → World build):
`parse_knobs_diverged` (city.rs) builds the knobs as they stand — the settled
`RoadShapeOnMap`, the navtile resource, `RawOsmKnobs` converted into the parse's
`RawOsm` — and hands them to
`ParseKnobs::diverged`, the snapshot's own comparison against `MapData::knobs`: the list of
**parse inputs** lives at the snapshot — the lane width of the road shape, the navtile, the
raw level — so a new parse input joins the comparison there, with its line. The other four
numbers of the shape (`RoadShapeOnMap` holds all five) are a way to draw: the parse does
not read them, `diverged` does not compare them, and moving them rebuilds the layers
without a reload. It is a comparison, not a change window, so a flip made during `Loading` is
picked up on the next `Playing` frame; a knob resource may also be absent (a scene
without `MapPlugin`), which reads as "has not moved". The `retuned::<NavtileBase>` arm
stays in the condition — the change window is the navtile's own detector beside the
comparison.

**What the load thread parses with is an argument.** `start_job` (and the Retry button)
build `ParseKnobs { shape, navtile, raw }` from the knobs as they stand and hand them to
`start_load_thread`; the parse reads no global. `sync_navtile_size` still writes the navtile
atomic first, because the navmesh fill in the same thread reads it. The paint's lane-width
global is written on the other end, in `OnEnter(Playing)`, from `MapData::knobs`
(`roads::shape::adopt_lane_width`) — so the world is painted with the width it was parsed
with even if the knob moved while it loaded.

## DespawnOnExit — the only teardown

**`DespawnOnExit(AppState::Playing)` is the *only* thing that clears the old city.** Every
world entity must carry it. The rule and the list of spawn sites live in **CLAUDE.md**
("World entities") — keep that list in step when adding a spawn site.

`loading.rs::warn_leftover_world_entities` warns on every entry into `Loading` if something
with a `Transform` that is neither a camera nor a UI node survived. A `world reload: N scene
entities survived Playing` line in the log means a spawn site is missing the component — fix
the site, never silence the warning.
