---
name: osm-map
description: Use when working on the OSM pipeline or map rendering in qwe — the Overpass query/mirrors/cache, the two OSM crates (qwe_osm_loader — the loading, the parse; qwe_osm — the MapData model, the street network), building heights, entrance generation, tree planting and crowns, merged-mesh rendering, road/rail/tram/bridge layers, building and tree style resources. Deep detail behind CONTEXT.md's OSM section.
---

# OSM map pipeline — deep detail

This is the detail layer behind the **OSM map pipeline** summary in `CONTEXT.md`:
how the downloaded data becomes `MapData` and pixels.

This file is the **map and the invariants** every layer shares; the mechanisms live in
the reference files next to it, read on demand — **read the
one your change is about, not all of them**. A cross-reference «**X** below/above»
inside any of them (or inside this file) names a bullet by its bold title; this index
says which file holds it:

- `references/parse-seam.md` — the parse seam (`ParseKnobs`, `read_elements` /
  `finish_parse`, pass contexts), the two doors over it (`parse` for the fixtures,
  `assemble` for the map the game sees) and **Testing the parse**.
- `references/parse-buildings.md` — the building readings and finishing passes (heights,
  building use, churches, the fortress, drowned buildings, squaring, houses pulled off
  the sidewalks).
- `references/parse-geometry.md` — the geometry passes (path width, rail gaps, the
  sidewalk/pavement passes, blocks pulled to the roads, ground pockets, ring assembly).
- `references/model.md` — the **MapData field catalog**: per type, every field's parse
  provenance, consumers and the invariants it carries.
- `references/roads.md` — the roads hub: the phases of `build_roads` and the index to
  the subject files. `RoadStyle`/`RoadShape` ranges live in
  `CONTEXT.md`, the hub keeps the roads-side residue.
- `references/parking-layout.md` — the parking layout (stalls, aisles, the lot outline
  and its parse).
- `references/parking-big-lot.md` — the big lot: its kerb and the gores at a roundabout
  (the owner of the gore law).
- `references/parking-parked-cars.md` — the parked cars (`map/cars/`).
- `references/layer-seam.md` — the layer seam's per-layer stories: the converted
  modules, the report states, the checklist for converting the next module, and the
  surface material with its shader.
- `references/layers.md` — water (rims, shoal, waterways), the yard, pitches, rails,
  tram, industry, standing wagons, fences.
- `references/osm-coverage.md` — the **tag coverage audit** (in Russian): which OSM
  tags reach the map, which are downloaded and thrown away, which are never asked for,
  with per-city counts, and how to regenerate them (`tools/osm_audit/`).
- `references/entrances.md` — the door generator: the measured statistics behind the
  cohort table, the pitch law, blocked walls, determinism.
- `references/buildings-heights.md` — how a house is drawn: the height modes and their
  shadow sweeps, inferred storeys. Its siblings: `buildings-landmarks.md` (temples and
  the fortress, the arches), `buildings-material.md` (the roof and wall material with
  its shader), `buildings-clutter.md` (what stands on a roof), `buildings-garages.md`
  (the garage rows).
- `references/trees.md` — planting (woods, standalone, rows, density/thresholds) and
  rendering (crowns, TreeStyle/TreeRowStyle, conifer stands).
- `references/tree-algo.md` — the watabou Village Generator crown algorithm (in
  Russian), reverse-engineered from `Village.js`; the ground truth `map/trees/crown.rs`
  is written against.

## From a screenshot to the OSM feature

A map bug usually arrives as a screenshot. Two scripts
turn it into OSM ids:

```bash
tools/shot_coords <png> [px py]        # the HUD camera line → centre / cursor / pixel in map metres
tools/osm_near <x> <y> [radius]        # ways, relations and nodes there, nearest first, d=0 inside
tools/osm_near --id 179102449          # one element: all tags, every vertex
```

**Position comes from the screenshot's HUD** (the camera line of the top-right **point
inspector** panel, `zoom/x/y cx/cy`), never from `brp cam` — the live camera has moved
since the picture was taken. The caveats of a cropped shot, the `brp probe` report and
the label dictionary are `.agents/live-app-project.md` ("Where a screenshot was taken",
"Which layer draws a glitch") and `ui-panels`.
**A translucent yellow shape in the shot is the inspector's highlight — the user's
pointer, not a map layer and not the question.** The overlay draws at
`Z_INSPECTOR_HIGHLIGHT`, above every map layer, so it also outlines parts the map itself
hides under roads and paint — judge the feature on the map beneath the overlay. The
reading of the hits list — the pinned colours, the picked row as the entry point, not the
verdict — is `AGENTS.md`, "A screenshot from the user".
`osm_near` reads the newest
`assets/osm/<city>_*.json` and
projects with the centre and size from its name, i.e. the same metres as `SimPosition` and
`brp cam`; to confirm the pick live, `brp cam x y` then `brp shot`.
**With no app running, the same questions are answered offline:**
`cargo run --example pocket_probe -- x y [city]` prints the ground pockets, the
coverage bands and the **drawn road layers' z stack** at a point, plus a z-ordered
render of what `mesh_roads` draws with a layer legend — the drawn-geometry arbiter
when BRP is not an option. `tools/layer_colors [r g b | png px py]` maps a colour —
typed in or sampled from a screenshot pixel — to the layer colour constants it matches
(`ROAD_COLOR`, `SIDEWALK_COLOR`, …), which names the layer a strange-coloured patch on
a screenshot belongs to.

## Download & cache

- **Overpass** — the Overpass API (`overpass-api.de`), queried once with `[out:json]` +
  `out geom` (inline geometry, no node lookup). The full tag list lives in the query
  itself (`Extract::query`, `crates/qwe_osm_loader/src/overpass.rs`); the per-tag, per-city audit
  is `references/osm-coverage.md`.
  `QUERY_VERSION` may only **grow**; the version history is in the `QUERY_VERSION` doc
  comment and `references/osm-coverage.md`.
- **Driving side** — a second `out tags` output after `out geom` (the `is_in` →
  `rel(pivot)["driving_side"]` → `out tags` chain); `out tags`, never `out geom` — a
  country's border geometry is megabytes. The rest — the country boundary, the mirrors
  without areas, the `Right` default — is `CONTEXT.md`, **Driving side**, and the
  `Extract::query` and `driving_side` docs (`crates/qwe_osm_loader/src/overpass.rs`,
  `parse/ways.rs`).
- **Mirrors** — `OVERPASS_URLS` in `crates/qwe_osm_loader/src/download.rs` is tried in order, the
  VK/Mail.ru instance first; what a busy mirror answers and the two checks it forced are
  the rustdoc of `download_from` and `validate_answer` there.
- **One load door** — `download::load(store, extract, knobs, finish, fetch, report)`:
  snapshot →
  JSON cache → network, with the self-healing and the answer check inside; its rustdoc
  (`crates/qwe_osm_loader/src/download.rs`) says who may remove and write files, what
  `LoadStep` and `LoadError` are values for, and how the gallery's `download::extract`
  heals its own cache.
- **Cache** — `assets/osm/tula_{lat}_{lon}_{w}x{h}_v{QUERY_VERSION}.json` (gitignored).
  Parameters live in the file name, so changing settings invalidates it. Written
  **only after a parse that validates as a city**; the three broken shapes self-heal the
  same way — deleted, re-downloaded (`crates/qwe_osm_loader/src/download.rs`, the `load`
  doc; review №29). Second launch never touches the network.
- **Binary snapshot** — the serialized `MapData` (bincode) beside the JSON cache, read
  **instead of the parse** on a warm start (Paris: parse 5.5 s → read ~0.5 s, journal
  entry 18). The rules — the two ways a file is invalidated, what is judged corrupt on
  read, the knobs that are never judged, the `SNAPSHOT_VERSION` discipline — are in
  `CONTEXT.md`, **Binary snapshot**, and in the docs of
  `crates/qwe_osm_loader/src/snapshot.rs` (review №29 — the self-heal and the roadless
  snapshot; №188 — the hole a checksum would close, the owner's call).
- **The cache has a second reader** — the junction gallery (`examples/demos/roads`)
  reads it through `download::extract` and cuts its windows out with
  `qwe_osm_loader::crop` (`crates/qwe_osm_loader/src/crop.rs`), so a query bump reaches the gallery with no step of its own
  (`references/roads-gallery.md`).
- **One file per city** — every load first runs `Store::prune`: what it deletes and why
  across all cities at once is its own doc (`crates/qwe_osm_loader/src/store.rs`; `CONTEXT.md`, **Cache**).

## MapData — the parsed model

`crates/qwe_osm/src/model.rs` — plain data; the world holds it through `WorldMap` (`map/world_map.rs`). The **field catalog** —
per type, every field's parse provenance, consumers and invariants, starting with why
the ten `Vec<PolyArea>` layers are not `AreaKind` written twice — is
`references/model.md`. **RoadLine** —
centerline + width from its section, its point order already normalized by the parse;
the rest of the fields are in `references/model.md`.

## The shadow rules — `crates/qwe_osm/src/shadow.rs`

Seven layers cast a shadow — buildings, fences, cars, wagons, industry, bridges, roof
clutter — and `length`, `offset` and `penumbra` are the same for all of them (`CONTEXT.md`, **The shadow rules**).

**The crowns are the eighth caster and stay outside on purpose** (`trees/crown.rs`):
their length is a drawn length of its own (`CrownParams::shadow_height_base`, the conifer
cone's `3h`), multiplied by `sun_stretch()` right where it is written — `shadow::length`
would say something different about them, so they call the sun directly.

- **`length(height)`** is the one place `shadow_length_scale()` is applied — *"a shadow
  length written without `sun_stretch()` is a bug in the making: it will look right at
  default and wrong at both ends of the slider."* Clamps stay with their owner and are
  applied **after** it.
- **`push_union(builder, contours, blur)`** — the union and the tapered band
  (`CONTEXT.md`, **The shadow rules**). Above a threshold the union runs **tiled**
  (`TILE` 256 m): contours grouped by the cell of their first point, each cell unioned
  on its own thread, the cell results
  merged by clusters of touching shapes, each on its own thread (perf journal 67 —
  city-size inputs (buildings, fences) pay seconds, not tens of seconds; the geometry
  is the same union, the vertex order is not the single-shot one. The fill and band
  stage that follows takes **runs of figures per job** (`MESH_CHUNK`), not one builder per
  figure: a builder per figure costs about a microsecond of serial time per figure, a
  third of the union wall on a city input (perf journal 91); the vertex order does not
  depend on the run size. A cell that is itself
  dense (above `DENSE_MIN`) is split into quadrants by first point,
  recursively down to a 32 m lattice (`shadow.rs::split_dense`): the union cost over
  raw overlapping sweeps is superlinear, and one dense cell in its own thread was the
  whole shadow stage of the Paris private sector (perf journal 25). The leaf cap sits
  below the single-call threshold and was set by measurement: a lone leaf of ~500 raw
  sweeps still held the wall of the Paris fence difference (perf journal 89). At the
  lattice floor a group still above the threshold is **cut by count**, in input order: a
  leaf is a subset of figures, never a window, so any partition gives the same set
  (a clip that does not touch the leaf's bbox changes nothing). That is what
  splits real geometry denser than the lattice — the Paris garden hedges, 81 ways
  and ~1.9 k sweeps in one 32 m cell (perf journal 88). Only the shadow
  variant splits (`push_union` → `union_of_dense`); the polymesh union keeps the plain
  grouping — its shapes feed the CDT, and re-pinning its geometry wants the probe's
  bit-in-bit protocol.

**Only buildings and fences go through `push_union`; the other five stay outside it, and
each for a measured reason.** The cars do not union at all (a 6 m pitch against a metre
of sweep, and `i_overlay` over 22 k cars would cost more than the layer); the bridge
tapers by `rise` rather than by direction, because a deck hangs in the air and its
penumbra is uniform all the way round; the roof clutter's shadow is **opaque**, drawn in
the roof's own colour inside the merged building mesh, so it has no band to lay; the
wagons get a translated quad, the cheap version the card asked for (a 13.9 m body at a
6 m pitch, and at 15° the copy does detach — the stated price); the industry writes its
circle sweep out by hand and lays it as a plain polygon, since a disc has no contour to
hand `i_overlay`. They call `length`/`offset` like everyone else — what differs is the
policy above them.

## The uniform grid — `crates/qwe_osm/src/grid.rs::Grid<T>`

Every "what is near this point" answer on the map comes from one type.

- **`insert(min, max, value)` puts the value in every cell its box touches** (`CONTEXT.md`,
  **The uniform grid**).
  **A box that is not of this world is refused**: a non-finite corner is a
  `debug_assert`, and in release is skipped the same way; an inverted box (`min` above
  `max` on an axis) or one over `MAX_INSERT_CELLS` is skipped with an `error!`.
  **The choice of a step count** (`crates/qwe_osm/src/along.rs`) is two questions: may
  the count be zero, and which way does it round — `steps` on a zero-allowed site adds
  a second vertex on a zero-length link, a ceiling on a floor site adds a candidate at
  the tail of a row. A hand-written `(length / step).ceil() as usize` or `.floor() as
  usize` is a recurrence of the №184/№187 class, and so is a hand-written cursor loop
  over a link: its bound is `along::steps(link, the smaller interval)` — every iteration
  eats at least that, so the bound is never below the real count. The
  counters that clamp by hand (`arc_steps`,
  `Ring::steps`) count angle, not length. A bounded count is not the whole guard —
  the probe site refuses a non-finite link itself, in the form №189 gave `fan_head`: the
  line ends at the link (or the whole has none, as `KerbLots::frontage`). What a probe
  does there follows from three facts, not from reading each site: `lerp` is
  `a·(1−s) + b·s`, so the first share on an endless link is `inf·0`; `try_normalize`
  answers `None` on a non-finite link, which is a door where the count is never reached;
  `place_on_path` returns `None` or a finite point off the path — never NaN for a finite
  `at`. A NaN probe is dropped only where a range test meets it (`band_edge`); a negated
  test (`covers`) lets it through.
  A raw length beside a cut line is the trap: `verge_at` on a NaN arclength panics
  in `partition_point`, so the scale's numerator is cut too.
  **Rings finite by construction need no door**: an `i_overlay` output (the mouths' holes,
  the pockets of `osm/ground_pockets.rs` and the greens it merges), a kerb-returns outline
  (`corners/shapes.rs`: cut arms, unit directions, constant radii, and halves finite by
  their source — a street's width is its section, at most 8 lanes of the scaled lane width;
  a path's is `path_width`, which passes `parse_measure` and `PATH_WIDTH_READ`; a verge is
  a distance clamped at zero — `verge_lawns` among them) and a junction island
  (`corners::small_islands`: its perimeter test refuses a vertex that is not a number).
  The `taken` rings of the mouths are not all of that kind (splitter islands, the closing
  bodies), so their frame is `finite_bounds`.
  **No stroke checks its width** — a width is made finite where it is born, never
  where it is spent, and a clamp is not a door (`casing_width`, `bridge_curb_width`,
  `sidewalk_band` pass NaN through); the stroke, ribbon and mesh doors are `CONTEXT.md`'s,
  **Merged meshes**.
  **The map's own grids keep the same rule**: `osm/ground_pockets.rs::tiles_of` refuses a
  road segment frame past `MAX_SEGMENT_TILES` with an `error!`, and the point grids with a
  `±1` neighbourhood — `Occupied::crowded` (`map/trees/planting/index.rs`), parking's
  `Placed`, the separation's fine grid and `navigation::nearest_tile_where` — add their
  neighbours saturating: a point beyond the i32 cells sits on a saturated key, where a plain
  `cell + 1` overflowed.
  The skip is the net, not the fix; the fix is wherever the geometry broke.
- **`FrameGrid::from_boxes` is the packed twin for a one-shot build** — every box known
  before the first pair is asked, no point queries; a frame past `MAX_FRAME_CELLS` keeps
  the hash cells — the dense layout is an optimisation, not a new way to fail. The
  layout and its two callers are `CONTEXT.md`'s, **The uniform grid**, and the type's
  own doc; prices before/after — the journal entries of links №183 and №185.
- **The map is `bevy_platform::collections::HashMap`, not `std`'s** — the same
  `hashbrown`, with `foldhash` in place of SipHash. **The swap also removes a nondeterminism rather than adding one**:
  std seeds SipHash per process, so a map iterated for its values handed out a different
  order every run, while bevy's `FixedHasher` has a fixed seed.
- **`cell_of` is public for one caller**, `entrances::RoadIndex`, which walks cells in
  **rings** outward — its ring bounds are saturating: a point beyond the i32 cells sits at
  `i32::MAX`, where a plain `centre + ring` overflowed.

## Footprint bands

`map/footprint.rs` — the strips linear geometry occupies on the ground, `Band { line,
width }`, one construction for every consumer; the width policy is the road model's
(`crates/qwe_osm/src/model/roads.rs`) and a drawn band matches the blocked one by
construction — the terms are `CONTEXT.md`'s, **Footprint bands**.

`CurbCoverage` also lives here: the shared *inputs* of the composite-bridge curb
decision — the bridge and joining-roads lists, filtered by one `ways_joined`.
`ways_joined` is reached only through an AABB prefilter
(`boxes_may_join`, bridge boxes precomputed once, both inflated by `JOIN_EPSILON`):
roads are tens of thousands and bridges hundreds, ~1% of them join, so the unfiltered
product cost about a second per call against 19 ms with it — and `build` runs twice per
load, once for the grid fill and once for the mesh build. The decision itself is
deliberately NOT unified: the grid blocks curb tiles by a directional outward probe, the
mesh subtracts band polygons, and both survive the "primary's nominal 16 m swallows its
parallel sidewalk" trap in their own way — a shared point-coverage test reproduces
neither (with slack it opens the composite's outer barrier, without slack it crumbles
the curb chain into dashes). Analysed and rejected once already; re-attempting it means
going through the curb pin tests
(`navmesh/fill/tests.rs`) and the parity tests.

## Rendering

- **One RNG and one point seed for the whole of `map/*`** (`crates/qwe_osm/src/seed.rs`) — everything a
  layer scatters must survive a rebuild — a zoom-bucket crossing, a height-mode switch,
  a restart — so the layers share two primitives instead of copying them. A copy of either
  primitive is the defect this module exists against. The primitives themselves, the crown
  exception and the load-time stages' own `lcg_seeded_by` are `CONTEXT.md`'s, **Map seed**,
  and the module's own doc.
- **Measuring the layer build** — `cargo run --example map_meshing -- [city slug]` prints
  vertices and milliseconds per layer for every height mode × clutter bucket, plus the
  car layer's rows with its junction breaks split out, straight from the Overpass cache
  (why it is offline, and why a run is compared with a run and never with the log — the
  example's module doc). The entry points `map::measure_layers` / `map::measure_cars` call
  exactly the builders `mesh_buildings` calls; `measure_layers` takes just the two
  decisions the measurement reads (height mode + roof clutter), not a `BuildingPlan` —
  its `shadows` field would have been ignored. **Rails and tram get a row per zoom
  bucket** (`ZoomBucket::at(index)`, which exists for this) — their buckets differ in
  *what is drawn*, not in size — and **the tram is measured switched on**, though it
  ships off: the bench is about what the layer costs, not about whether it is shown.
  **Fences are measured now** (`measure_fences`, journal 17/19 — a step build is seconds
  on a big city, which is why the layer builds in the background). **Unmeasured:
  `wagons`, `industry` and the trees** (both `mesh_trees` and
  `spawn::mesh_tree_row_band`): the first two are cheap single-pass layers with no
  ladder worth a row per step, the trees (a crown pool plus a scatter, ~15 k entities)
  want a different row shape — a row for any of them is a `measure_*` plus a `row(...)`
  line in the bench.
- **Merged meshes** (`crates/qwe_osm/src/meshing.rs`; per-layer geometry lives in the
  layer's own module) — **one
  merged mesh per layer**: `MeshBuilder`
  triangulates polygons via `earcutr` (holes supported, degenerate contours and contours
  with a non-finite vertex skipped + counted) and emits per-vertex colors. Which layers
  ride the flat `ColorMaterial`, the
  roof material or the surface material is in `CONTEXT.md`; the parking **markings** are
  the exception that proves the rule — paint over asphalt, so that layer stays on the
  flat `ColorMaterial`, while the parking asphalt itself is `SurfaceKind::Street` (it
  *is* asphalt). The chunking that follows — opaque layers by map cell so frustum
  culling works, `Blend` / `Paint` / `Crown` whole — is `CONTEXT.md`, **Merged meshes**;
  trees are individual entities on the near zoom step and merged `tree_crowns` chunks on
  the far ones (**Crown detail by zoom** in `references/trees.md`).
- **The layer seam** (`map/surface.rs`) — building a layer and putting it in the world
  are two things, and this is the line between them. The contract — one pure function
  `mesh_<layer>(data, style)`, the `surface::swap_layers` adapter, the report staying with
  the caller — is `CONTEXT.md`'s, **The layer seam**; a layer without a report must not
  invent one — `ui/debug/overlays.rs` passes `show.then(|| build())` as the layers, so a
  toggle-off rebuild needs no branch.
  **A layer with a second caller gets one door for both** — `spawn_<layer>_meshes(...)`,
  taking what is already built so the build stays
  outside the world. `buildings` and `roads` have one each (`spawn_building_meshes`,
  `spawn_road_meshes`), because `spawn_map` spawns their layers at world entry and a
  `rebuild_*` respawns them on a style or bucket change. The trigger is the **number of
  callers, not the number of tags**: without the door `spawn.rs` would have to know the
  layer's tag and the "spawn, then `info!`" order. A module with one caller (the surfaces)
  needs none. **The road world enters by one tail** — `roads::adopt_road_build`; what
  it hands and replaces, and its three callers, are `src/map/roads/adopt.rs`'s own doc.
  **At world entry the builds run in the load thread, not in the systems** — the
  same pure functions under a `StyleSnapshot`, their lists shipped through the
  `PreparedMeshes` resource (world-lifecycle skill). The `rebuild_*` adapters keep
  calling the mesh functions inline — a style change re-meshes just that layer.
  - **`LayerMesh`** — `{ builder, z, offset, name, material: MaterialSpec }`, **one type for
    every layer of the map**, not a type per module. That is the point: a module read as
    `-> Vec<LayerMesh>` is read the same way as any neighbour. `name` is the entity's
    `Name` in the live world, i.e. what a BRP query looks it up by. `offset` is the
    layer's xy shift in the world — world = map + shift: map layers stand in map
    coordinates and carry `Vec2::ZERO`, and whoever draws a map-space layer in a
    shifted world sets it (`LayerMesh::offset`, the roads gallery's
    `map/inspect.rs::InspectOrigin`). The near-step tree crowns (`CrownStream`, entity per tree) are not
    layer meshes and carry no marker.

  The converted modules, the report states, the trees/cars/buildings shapes of the seam,
  `rebuilds_on()`, and the checklist for converting the next module — all in
  `references/layer-seam.md`.
- **The noise rule** — the zoom rule is one function,
  `visible(wavelength, px)` with `px = fwidth(world position)`: an octave shorter than 1.5 px
  contributes nothing and one longer than 4 px contributes fully — the noise is centred, so
  a faded octave shifts no brightness, and zooming out makes a surface smoother, never
  brighter or shimmering. That rule is **not this shader's own**: the shared library
  `assets/shaders/noise.wesl` holds the helpers, and each shader imports only the
  names it calls, so a rule that must not drift is kept in one place.
  **Only what more than one shader calls moves there**: `dash_distance` (lane dashes)
  stays in `paint.wesl` and `band` (the drive between garage rows) in `roof.wesl`,
  each with a single consumer. The surface material itself — the dropped sprite grain,
  and where the noise params and the `Ribbon` attribute are documented — is in
  `references/layer-seam.md`.
- **Zoom buckets** (`map/zoom.rs`) — the one mechanism behind every zoom LOD: each layer
  names its own table with a `ZoomLods` marker type, and the module's doc carries the
  selection rule and its three generic systems. Of them, `show_lod_layers::<T, F>` is the
  crossing paragraph below, and `seed_zoom_bucket::<T>` seeds the bucket on world entry,
  from the camera the world opens on. The bucket is not persisted (the camera dictates
  it), and `Default` is the farthest, cheapest bucket.
  **A crossing itself costs what the layer decides to make it cost**, and the
  expensive layers decided to make it nothing: the rails (`rail::spawn_rails`) and
  the road verges (`spawn_map`) lay **every**
  step of their table once at world entry (meshed by the load thread,
  `map/prepare.rs`), each layer tagged
  `zoom::LodStep(index)`, only the camera's step visible — a crossing flips
  `Visibility` (`zoom::show_lod_layers`, idempotent, every frame) and pays no
  rebuild. That is where a near crossing used to cost the frame: rail 30–70 ms,
  the verge step a full `rebuild_roads` of 380–480 ms. The price is load time
  (the sum of all steps, ~90 ms rails + ~400 ms the second road step on Tula)
  and GPU memory for the hidden steps. The roads' style/sun/shape rebuild still
  builds **one** step and despawns the other — the first crossing after it
  rebuilds the missing step in `roads::show_road_steps`, so a style change pays
  the second build once, on the next crossing, not eagerly. **Fences left
  that group** (perf-journal 17): their step build is the shadow sweep + union
  over ten thousand pieces — 1.2–2.3 s on Paris — so the crossing spawns a
  background build (`fences::FenceBuild`, the task holds cloned fences+roads)
  and the new mesh is swapped in atomically — new spawn and old despawn in one
  command batch, no frame without the layer, no frame with both; a stale result
  (threshold crossed again, sun settled meanwhile) is dropped by generation.
  The world-entry build left the frame too (perf-journal 19): the load thread meshes
  the entry bucket's step (`fences::entry_layers`, the zoom from
  `camera::next_entry_zoom` in the `StyleSnapshot`), and `rebuild_fences` spawns from
  `PreparedMeshes` when its own bucket matches — a drift (the prediction and the camera
  disagree) falls back to the in-frame build, which is the only thing that keeps the
  camera decision and its copy honest. The paint has no
  `LodStep`: its geometry does not depend on the verge step (identical vertex
  counts in both builds' reports), so it is spawned once by whichever build ran
  for the current step and `show_paint` owns its visibility alone — the reason
  `show_road_steps` filters `Without<paint::PaintTag>`.
  **The road world went split** (perf-journal 33): what the steps hold in the
  world is only what differs between them — `road_verges`, `road_verge_lawns`,
  `road_verge_yards` and the ground-green paving scraps (`sidewalk_scraps`, their
  own layer since the split: the merged build appended the tail to `sidewalks`,
  and a common sidewalk layer must not carry a step's tail). Everything the
  steps held bit-identically — asphalt, sidewalks, alleys, medians, walls,
  crossings, bridges, paint — spawns **once**, from `RoadCommon::take_common_layers`
  into `spawn_road_common_layers` with `RoadLayerTag` and **no** `LodStep`. The rest — the
  mixed layers, `show_road_steps`, the step a rebuild throws away, the split and the
  merged doors with their reports — is `roads/build.rs`'s own doc (`RoadStepsBuild`).
- **Buildings** (`map/buildings/`) — the layer set a house is drawn as; the mechanism,
  the measurements and the rationale are in the `references/buildings-*.md` files (the
  header index names them), and the module names in `map/buildings/` say what each
  file builds (`order.rs` is the painter's order). Which layers exist at all is decided
  by **`BuildingHeightMode`** (`CONTEXT.md`, **Style resources**).
