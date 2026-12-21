# The layer seam — per-layer stories

The contract itself — `mesh_*` pure builds, `LayerMesh`, `MaterialSpec`, the adapter
shape — lives in SKILL.md, **The layer seam**. This file is what sits behind it: how the
converted modules each take the seam's shape, what the reports say, the checklist for
converting the next module, and the surface material (`map/surface.rs` holds the seam and
the material in one module).

## Cutoff and toggle belong in the build

**A zoom cutoff or a visibility toggle belongs in the build, not in the system.** A
far-bucket fence, an invisible tram, an invisible industry layer all return **nothing to
draw**, so the despawn in the adapter is unconditional — and that comes in two shapes,
both pinned by tests:

- an **empty list**, when the cutoff also saves work before the build — the fence's
  far bucket returns `Vec::new()` and never calls `fence_gaps` (8.7 ms on Tula), and
  `mesh_cars` off or past the last step does neither breaks nor surroundings
  (`fences/tests.rs::the_far_bucket_draws_nothing`);
- the module's **usual layers with empty builders**, when there is nothing to save and
  the layer order is worth seeing in the test — the tram, the industry layer
  (`crates/qwe_osm/src/layers/tram/tests.rs` and
  `crates/qwe_osm/src/layers/industry/tests.rs::the_toggle_off_draws_nothing`; the game's
  adapter test checks the five stay described).

**A stepped layer takes the `ZoomBucket` itself, never a value already unrolled from
the LOD table** — every stepped `mesh_*` reads its own table inside the door.
Handing the build a bare width instead (`FENCE_LODS[bucket.index].width`, as
`rebuild_fences` did) leaves half the cutoff in the system: the test then has to index
the table by hand to say which step it means, and the door can be called with a width
no step of the ladder ever produces. With the bucket a test says `for_zoom(MAX_ZOOM)`
and asserts on the report (`FenceReport::width == 0.0`), which is where the layer
carries `hidden`.

Either is safe, because `surface::spawn_layer` skips an empty builder anyway. That is
the very thing the builds' own doc comments now say from the other side
(`cars::mesh_cars`, `industry::mesh_industry`) — a property of the shape rather than a
thing to remember. Do not confuse it with **«одно условие — одна регистрация»**, which
each layer's `rebuilds_on` states and `map/mod.rs` refers to: that one is about
**double registration spawning a layer twice**, which the seam neither removes nor
touches.

Whichever shape a module takes, it says so in its **report** — see below; the shape
decides what is in the list, the report decides what the log line says.

## The report is a value, not a log line

`FenceReport`, `RailReport`: the counters `info!` used to be made of, returned so a
test can assert on them. A module that logs nothing gets no report —
`spawn::mesh_tree_row_band` returns a bare `Vec<LayerMesh>`, deliberately; inventing a
report for symmetry would invent a number nobody reads. **The reports are not
symmetrical with each other, and are not meant to be.** Add a derive when something
uses it, not for the symmetry; a failure message wants `Display` anyway, which every
report has and which prints the log line itself.

**"The layer is not drawn" is a state of the report, never a zero in a counter.** So
the state is a **field** — or an existing one that already carries the fact — and the
counters keep saying what came in; which field, what `Display` prints and what *free*
means is each report's own doc.

**A `hidden` line at a world entry or a settled sun is the rebuild's own report, not a sign of
wasted work.** What to read in a live log is the count per entry, never the word
`hidden`: one for industry and the wagons, two for the tram (see **When a layer rebuilds**).

## The converted modules

**Ten modules, eleven layer doors**: `fences`, `rail`, `tram`, `wagons`, `industry`,
`cars`, `roads`, all of `spawn.rs` (the surface and paint layers plus the tree-row
band, its **second** door), `buildings` and `trees`.

**Count the modules when asking "is anything left".** The tree-row band lives in
`spawn.rs` and is not `trees` — that mistake is what once made the list read "all ten"
with `trees.rs` still spawning by hand.

## trees is a scatter, and the seam takes a different shape there

On the near zoom step a crown is an **entity per tree** — its own tint, its own
micro-step of z, its own scale — so it does not fit a `LayerMesh` at all, and
`mesh_trees(style, params, planted, field)` returns `TreeMeshes { pools, tints,
crowns, merged, shadows }` instead, **for every zoom step at once**; the step masks,
the crown stream and the merged chunks are `references/trees.md`, **Crown detail by
zoom**. What the seam itself bought:

- **`pools`** — the crown meshes, `TREE_VARIANTS` of them per concrete shape (`Mixed`
  has two pools, every other shape one), as plain `Mesh` **values**. A
  `Handle<Mesh>` would be the world, which is exactly what `MaterialSpec` keeps out
  of a build; the adapter uploads the pool to `Assets` and nothing else changes.
- **`crowns`** — `CrownPlacement { at, radius, z, shows, pool, variant, tint }`, one
  per tree the near step draws. This is what the conversion actually bought: the
  density prefix (`TreeSet::visible_count`), the species resolve off the conifer
  field, the tint slot and the z micro-step were all inside a Bevy system and
  unreachable from a test.
- **`shadows`** — the merged shadow meshes (`references/trees.md`). Their colour
  moved **into the vertices** (`shadow_template` pushes `SHADOW_COLOR`) so the layer
  can be a plain `MaterialSpec::Blend`, the way
  every other shadow on the map already was; before that the layer allocated a
  coloured `ColorMaterial` on every rebuild. `tree_gallery` lays its own grid and
  therefore does not go through `spawn_tree_meshes`, but it had to follow the colour:
  its shadow material is now a blended white one.

So `spawn_tree_meshes` is the adapter, and it is the **one** place on the map that
still writes `DespawnOnExit` by hand — for the near-step crown entities. Every merged
layer, the far crown chunks included, gets it from `spawn_layer`.

## cars is the one whose build is a layer rather than a mesh

Every other `mesh_*` takes the data it draws; `mesh_cars(bucket, style, &Drawn, map,
layout)` (`Drawn::nodal(map, shape)` — the prepared roads the row stands on, built by
the adapter with the settled `RoadShape`, so the curve tolerance and the taper move
the row with the ribbon; `references/roads.md`, **The drawn network**) takes the whole
`MapData` (as `mesh_roads` does) and does the **assembly** as well — junction breaks,
`Surroundings`, `park_cars`, `fill_lots` — because that assembly is exactly what the
cutoff and the toggle gate. The split of the door at the zoom crossing and the bench
that follows it are `references/parking-parked-cars.md`, **Caching and cost**.

**The steps the gallery repeats are the game's calls, not look-alikes**: it breaks the row with
`pockets::row_breaks` over `Tapers::of_map` (the bench takes the tapers off `Drawn`, the
gallery over an empty network and no nodes, as its axes are), never the bare
`marking_breaks(is_carriageway)`, which let a service drive leave a gallery row
unbroken and made the bench time a cheaper function than the game runs.

## Buildings was last, and not for being big

The two things peculiar to it — **`MaterialSpec::Roof`** and the **two tags** (`BuildingMeshes`,
`spawn_building_meshes`) — are the rustdoc of `src/map/buildings/mod.rs`.

The 13 surface layers still spawn with tag `()`, and after the conversion that
is visible as one line in the list rather than a silent argument. They are not
rebuilt by anything, so they have nothing to be found by; giving them a tag is worth
doing together with a reason to rebuild them, not before.

## When a layer rebuilds

**When a layer rebuilds is the layer's own business** — `rebuilds_on()`, a run
condition next to its `rebuild_*`, and `map/mod.rs` only wires it
(`roads::rebuild_roads.run_if(roads::rebuilds_on())`); why a gate lists what it lists is
the gate's own doc.

**The entry is a separate door from `rebuilds_on`**: a layer enters the world either from the
thread's meshes under the `StyleSnapshot` (`spawn_map`) — and then `rebuilds_on`, blind to a
mid-load write (link №145), is its only catch-up — or by its own `rebuild_*` standing
unconditionally in the `OnEnter(Playing)` chain, meshed in the entry frame from the live
resources (industry, wagons, tram — all three pinned in `tests/map.rs`, links №149 and №167;
what else follows from the chain, the restart included, is each `rebuilds_on`'s doc).
Converting a layer from the second kind to the first is the moment a mid-load write starts
getting lost. **The tram's entry is meshed twice**: the road adoption `spawn_map` runs lays
`TramTracks` unconditionally — the rut overlay's only entry signal — and `tram::rebuilds_on`
listens with a raw `resource_changed`, so the first `Update` remeshes the layer the entry chain
has just built. Two `tram meshing` lines per world entry are that and nothing else; why
`retuned::<TramTracks>` would not remove the duplicate, and the deferred Б4 that would, are
`src/map/tram.rs`, `rebuilds_on`'s doc.

**The frame that orders a reload is still a `Playing` frame, and only roads and cars guard against
it.** The frame and the price it saves (228.9 ms + inspect 44.9 ms on Tula, link №78) are
`city::world_reloading`'s doc. No input of the tram, the wagons, the industry layer, the fences, the trees or the
buildings orders a reload, and the tram's `TramTracks` is laid only by the road adoption
(`rebuild_roads` guarded, `spawn_map` entry-only), so a departing frame wakes one of them only when a
retune coincides with it — and that one mesh leaves with the scene under `DespawnOnExit`. A guard on
the tram would be a runtime change worth at most one tram meshing (1.3 ms at 16 tracks) on a
coincidental frame; status quo, pinned in
`src/map/roads/tests/guard.rs::a_departing_frame_wakes_the_tram_guard_only_on_a_coinciding_retune`
(link №170).

**A zoom-step crossing coinciding with that frame is the same retune seen from its writer.**
`update_zoom_bucket` runs in the ordering frame as in any other `Playing` one, so one
tram mesh, and for the wagons a bare despawn (their far step is empty), both leaving with
the scene; a fence crossing only queues a background build, whose **result**
the next world's entry throws away while the build itself runs to the end on its pool thread
(`CONTEXT.md`, **Fences**) — seconds on Paris across the load
window, milliseconds on Tula still inside the old world; a tree
crossing costs one crown batch.

**One layer takes its condition from another module**: `trees::rebuilds_on()` gates
the whole four-system chain, so the tree-row band, which
lives in `spawn.rs` and is not `trees` (see **The converted modules** above), is gated
from `trees.rs`. What rebuilds is the chain, so the chain is what the condition
belongs to.

- `trees::switches_on` goes through `IntoSystem::into_system` because a bare
  function-condition carries its own type marker; the other layers' `or_else` erases
  it. That is the only oddity in the shape.
- **A full layer registry was considered and rejected.** Declaring a layer as data —
  tag, triggers, build, z, material — and letting one generic system register it
  would close the double-spawn trap by construction, and the trap is real. It would
  also cost an associated-type-per-layer trait and one indirection between "what is
  drawn" and "when", to replace adapters that are now **one `surface::swap_layers`
  call each** — the rebuild form (despawn by query filter, spawn through
  `spawn_layers`) lives there, so a plain rebuild system has no body of its own left
  to fold into a registry. Most of what
  that card was written against is already gone: the per-rebuild material
  allocations, the redundant `is_empty` guards and the two modules writing
  `DespawnOnExit` by hand all went with the seam itself. What was left was the gates'
  prose living away from its layer, and that is what `rebuilds_on` fixes.

## Converting a module

Converting a module means: lift the build to `mesh_*` returning
`Vec<LayerMesh>`, derive `Clone, Copy` on its `*LayerTag` (`spawn_layers` hands the
tag to every layer), move any cutoff or toggle into the build — a zoom ladder as the
`ZoomBucket` itself, not as a width read out of the table by the adapter — drop its
`materials.add(...)` and its now-redundant `is_empty` guard, make its `rebuild_*` a
`surface::swap_layers` call (the mesh call and the report stay in the system, the
despawn-spawn pair goes), write its `rebuilds_on()`
beside the `rebuild_*` (**When a layer rebuilds** above), and write the tests the seam
has just made possible. Do not add a `MaterialSpec` variant before a module
needs it — the `Surface` one sat unconstructed until the tree-row band arrived, and
the compiler said so. A module whose entities are **not** one merged mesh per layer
(so far only `trees`) returns its own struct instead of a bare `Vec<LayerMesh>`, and
the rule that survives is the division, not the return type: the build says what is
drawn, the adapter says where it goes.

## Surface material

`map/surface.rs`, shader `assets/shaders/surface.wesl`, a `Material2d` with its own
vertex + fragment stage — procedural texture without a single asset: the vertex colour
is the base, and the fragment multiplies in noise sampled by **world position**, so two
overlapping ribbons of one layer get the same pixel (the junction trick survives). The
zoom rule (`visible(wavelength, px)`) and the shared `assets/shaders/noise.wesl`
library are in SKILL.md, **The noise rule**.

Per `SurfaceKind` a `SurfaceParams` uniform — the fields, what each does and where
the wear rides are the struct's rustdoc in `map/surface.rs`.

**This is the map's only grain.** A second one — `map/grain.rs`, a map-sized sprite
tiled with a 256 px seamless simplex texture — was written in the building-look
worktree and dropped when that branch was merged on top of this material; the commits
describing it are history, not a missing file. Don't reintroduce a sprite grain: two
noise fields over the same fills read as dirt, and the shader one already fades by
pixel size.

The material demands the **`Ribbon` vertex attribute** (`meshing::ATTRIBUTE_RIBBON`,
in metres); what the four numbers are, and why building, crown and overlay meshes are
built without it, is the `ribbon` field's doc in `crates/qwe_osm/src/meshing.rs`.
Where the breaks come from and why the mesher inserts a vertex at every kink of
*to-break* is `references/roads.md`, **Markings → Breaks**.
