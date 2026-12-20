---
name: osm-map
description: Use when working on the OSM pipeline or map rendering in qwe — the Overpass query/mirrors/cache, the two OSM crates (qwe_osm_loader — the loading, the parse; qwe_osm — the MapData model, the street network), building heights, entrance generation, tree planting and crowns, merged-mesh rendering, road/rail/tram/bridge layers, building and tree style resources. Deep detail behind CONTEXT.md's OSM section.
---

# OSM map pipeline — deep detail

This is the detail layer behind the **OSM map pipeline** summary in `CONTEXT.md`:
how the downloaded data becomes `MapData` and pixels.

**Where the loading and the parse live.** The OSM data is **two crates**, neither with
ECS or rendering. `qwe_osm_loader` (`crates/qwe_osm_loader/src/`) is the loading, from
the network to the model: the extract (`overpass` — its window, its Overpass query, the
answer), the parse (`parse`), the snapshot form, the cache files (`store`), the download
door (`download`) and the window cropper (`crop`); it stands on `qwe_osm`
(`crates/qwe_osm/src/`) — the map model, the street network, the mesh builder and the
map's layers that stand on it (`layers`). The game reads them as `qwe_osm_loader::…` and
`qwe_osm::…`, and their paths in this skill are written under `crates/qwe_osm_loader/src/`
and `crates/qwe_osm/src/`. `map/osm/` in the game keeps what needs the game: the load
thread, the assembled map's door (the crate's parse finished with the game's ground
pockets) and the overlay of the contours. Both crates have to build
on their own (`cargo check -p qwe_osm_loader`): a feature one needs from a dependency is
declared in its own `Cargo.toml`, never borrowed from the game's.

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
  the subject files — `roads-sidewalks.md` (sidewalks, verges, kerb pockets),
  `roads-pairs-medians.md` (divided streets and their medians, the tram band),
  `roads-streets-network.md` (streets, sections, tapers, the street axis, the ribbon,
  stitches), `roads-markings.md` (lane markings and their breaks), `roads-junctions.md`
  (the break sets, driveway crossings, turning circles, safety islands),
  `roads-junction-paint.md` (zebras, stop lines, who breaks), `roads-corners.md` (kerb
  returns), `roads-rings.md` (roundabouts), `roads-merges.md` (merges),
  `roads-bridges-wear.md` (bridge layers, asphalt wear, turn paths), `roads-gallery.md`
  (the junction gallery `examples/demos/roads`). `RoadStyle`/`RoadShape` ranges live in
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
  with per-city counts, and how to regenerate them (`tools/osm_audit/`). Widening the
  query or adding a `parse_way` branch means updating it in the same change — a
  feature that already exists must not get "added" twice.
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
turn it into OSM ids — before them, every session rewrote the projection by hand:

```bash
tools/shot_coords <png> [px py]        # the HUD camera line → centre / cursor / pixel in map metres
tools/osm_near <x> <y> [radius]        # ways, relations and nodes there, nearest first, d=0 inside
tools/osm_near --id 179102449          # one element: all tags, every vertex
```

**Position comes from the screenshot's HUD** (the camera line of the top-right **point
inspector** panel, `zoom/x/y cx/cy`), never from `brp cam` — the live camera has moved
since the picture was taken. The user's
screenshots are arbitrary screen regions from a macOS utility; `shot_coords` handles those
(the panel is its ruler) as long as the panel is in the crop. Details and caveats (window
size, zoom precision) — `.claude/live-app-project.md`, "Where a screenshot was taken". In
the **live app** the same question is one call: `brp probe <x> <y>` — its report lists the
drawn layers *and*, in the `features at the point (semantic index)` section, the map
features under the point. Beside the tagged features the list carries what the road
draws itself, in two halves: the sidewalk bands are model-measured, off the OSM axis by
the width law (smoothing and driveway crossings are not in them), while the verge zone
answers with the **drawn pieces** (`roads::DrawnPieces`) — kerb returns among them — so
a hit names the contour the last full build laid, at its verge zoom step rather than the
current zoom (a threshold crossing toggles layer visibility without a rebuild); for the
rest of the drawn geometry `brp probe`'s layer section is the arbiter. The label dictionary (including
the `#id` tail and its `tools/osm_near --id <id>` follow-up) is in `ui-panels`, the
inspector panel's skill.
**A translucent yellow shape in the shot is the inspector's highlight — the user's
pointer, not a map layer and not the question.** (A **non-yellow** translucent shape —
orange, green, magenta — is a **pinned** highlight instead: `\` in the cursor ui
pinned it, so it outlives the cursor and its colour names the pin's row in the
panel; same reading as the yellow one.) `tools/shot_coords` reads the hits
list together with the camera line and marks the row the user picked: the question is
about **that feature** — why it is there, why it looks or lies the way it does. **But
the picked row is the entry point, not the verdict on the culprit**: an artifact is a
*visual defect* — a seam, a kink, a wrong-coloured patch — and it lives where the
feature meets the layers under it as often as inside the feature itself, so read the
rows below the picked one too, in z order. The
overlay draws at `Z_INSPECTOR_HIGHLIGHT`, above every map layer, so it also outlines
parts the map itself hides under roads and paint — judge the feature on the map beneath
the overlay.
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
  The bbox is `MAP_SIZE` around the selected `City`'s geo center. `QUERY_VERSION`
  may only **grow**: caches stay on disk, so a reused number would silently
  serve extracts lacking the newer tags — bump it whenever the query gains tags. The
  version history is in the `QUERY_VERSION` doc comment and
  `references/osm-coverage.md`.
- **Driving side** — a second output after `out geom` (the `is_in` →
  `rel(pivot)["driving_side"]` → `out tags` chain): the tag is not on roads — OSM puts
  it on the **country boundary**, and everything inside inherits it. `out tags`, never
  `out geom` — a country's border geometry is megabytes.
  `is_in` needs areas, which not every mirror builds; an empty answer leaves
  `MapData::traffic_side` at `TrafficSide::Right` and logs it (`crates/qwe_osm_loader/src/parse/ways.rs::driving_side`,
  the innermost `admin_level` wins).
- **Mirrors** — `OVERPASS_URLS` in `crates/qwe_osm_loader/src/download.rs` is tried in order; the VK/Mail.ru
  instance leads (full planet, current data, the nearest pipe from here). On dense
  cities those answer 504 "server too busy", or worse, a **200 with an HTML error
  page** — hence the "response must start with `{`" check before a mirror is
  considered successful. A rate-limited mirror can also answer a **valid JSON with
  no map** (empty `elements`, or a remark) — that one passes the `{` check, so the
  parsed answer is validated as a city (`download.rs::validate_answer`, roads
  non-empty) before anything is cached.
- **One load door** — `download::load(store, extract, knobs, finish, fetch, report)`:
  snapshot →
  JSON cache → network, with the self-healing and the answer check inside. `finish` is
  the caller's finisher over the parsed map (`assemble::Finish`): the door runs the
  parse and hands the map to it, the game's pockets among them
  (`map/osm/assemble.rs::finish`), and writes the snapshot with that finish in it —
  a warm start reads the finished map and skips both. `fetch` is the
  network loader (`fetch_from_mirrors`); **whoever holds one may remove and write files** —
  the game heals broken files (deletes, re-downloads) and writes the snapshot after a
  parse — while `None` is a reader: it takes the snapshot, else the cache, else answers
  `LoadError::NoExtract`, and removes nothing (nothing could re-download in its place).
  `Store::prune` runs from the game's load thread, across all cities; the `extract` door
  runs its narrow one-slug form (`Store::prune_extract`) before it reads and heals its own
  unreadable cache the same way `load` does. `report` gets
  `LoadStep` values (`Connecting`/`Downloading`/`Parsing`) — the thread turns them into
  `JobState` (world-lifecycle skill); the file operations are `Store`'s
  (`crates/qwe_osm_loader/src/store.rs`).
  The errors are values too (`LoadError`), so a reader can tell "no extract — run the
  game" from "the file is broken and only the game can fix it".
- **Cache** — `assets/osm/tula_{lat}_{lon}_{w}x{h}_v{QUERY_VERSION}.json` (gitignored).
  Parameters live in the file name, so changing settings invalidates it. Written
  **only after a parse that validates as a city**; every broken shape self-heals the
  same way (deleted, re-downloaded): an unparseable file, an unreadable one (a write
  killed mid-way cuts UTF-8 mid-character, and `read_to_string` fails — review №29:
  before the fix that error bypassed the self-heal and Retry looped on the same file
  forever), and a map-less one. Second launch never touches the network.
- **Binary snapshot** — the serialized `MapData` (bincode) written after a successful parse
  and read **instead of the parse** on the next warm start. The form — version, file name,
  `encode`/`decode` — is `crates/qwe_osm_loader/src/snapshot.rs`; where the file
  lives, when it is written and deleted is the loader crate's too (`store`, `download`).
  (Paris: parse 5.5 s → read ~0.5 s, journal entry 18). The name is the extract file's name
  minus `.json` plus `s{SNAPSHOT_VERSION}` and the parse knobs (`k{lane}_{navtile}_{raw}`),
  so query/geo/size invalidation is inherited; the header additionally stamps the JSON
  file's size and mtime, because a re-downloaded extract keeps the name (deleting the JSON
  to force re-download stays the documented workflow). A corrupt or stale file is deleted
  and the parse runs as before — never an error up; a valid-format snapshot of a map
  with no roads counts as corrupt too (a poisoned one would otherwise serve a silently
  blank city on every warm start — review №29). So does a snapshot with a line whose width, verge or
  verge probe is not a number, a building whose tagged height or storey count is not a number,
  a structure or a tree with such a radius, height or row spacing, and a street network whose
  way points past the road list (its readers index `roads` directly and would panic after the
  file was already accepted): bincode carries any bits of an `f32`, the parse writes only
  finite numbers and glues the network over the final road list, and `decode` refuses the
  rest — the game pays one parse, a reader falls to
  the cache; the knobs — the header's and the map's — are not checked, they are read through the getters. A bit flip
  that stays a number (a sign, an exponent) passes — the hole a checksum would close, the
  owner's call since №188. **Bump `SNAPSHOT_VERSION` whenever a
  change alters what the parse puts into `MapData`** (a new pass, a new field, a changed
  threshold): the name cannot see a parse change, and a stale snapshot decodes silently —
  the same discipline as `QUERY_VERSION`, same reason.
- **The cache has a second reader** — the junction gallery (`examples/demos/roads`)
  reads it through `download::extract` — the cache, else the network; the cache is written
  and no snapshot — and cuts its windows out with
  `qwe_osm_loader::crop` (`crates/qwe_osm_loader/src/crop.rs`), so a query bump reaches the gallery with no step of its own
  (`references/roads-gallery.md`). The cropper builds Overpass elements and never a line of
  the model: a way comes out whole, its tags as it went, so a width stays the parse's word
  (pinned in `crop.rs`).
- **One file per city** — every load first runs `Store::prune`: anything under a
  known city slug that is not that city's current `Store::extract_path` or
  `Store::snapshot_path` is deleted (`.json` and `.bin` alike). The files themselves —
  paths, read, write, remove, prune — live in `crates/qwe_osm_loader/src/store.rs` behind one `Store`
  whose directory is a field (the game's `assets/osm`, a temp folder in a test). That is
  what retires extracts left by an old geo
  center, `MAP_SIZE` or `QUERY_VERSION` — tens of MB each. It sweeps **all** cities, not
  just the one being loaded; the current file of each city survives, so touring the
  cities is not a download per city per lap.

## MapData — the parsed model

`crates/qwe_osm/src/model.rs` — plain data; the world holds it through the thin `WorldMap` resource (`map/world_map.rs`), which stays resident after spawn and carries the planted tree set beside the data (`map/trees/planted.rs` — planted trees are not on `MapData` at all: the parse leaves the tag facts, and the game plants, in its own load lane). The **field catalog** —
per type, every field's parse provenance, consumers and invariants, starting with why
the ten `Vec<PolyArea>` layers are not `AreaKind` written twice — is
`references/model.md`. **RoadLine** —
centerline + width from its section, its point order already normalized by the parse;
the rest of the fields are in `references/model.md`.

## The shadow rules — `crates/qwe_osm/src/shadow.rs`

Seven layers cast a shadow — buildings, fences, cars, wagons, industry, bridges, roof
clutter — and three things are the same for all of them.

**The crowns are the eighth caster and stay outside on purpose** (`trees/crown.rs`):
their length is a drawn length of its own (`CrownParams::shadow_height_base`, the conifer
cone's `3h`), multiplied by `sun_stretch()` right where it is written — `shadow::length`
would say something different about them, so they call the sun directly.

- **`length(height)`** is the one place `shadow_length_scale()` is applied — *"a shadow
  length written without `sun_stretch()` is a bug in the making: it will look right at
  the default and wrong at both ends of the slider."* Clamps stay with their owner
  (`clamped_length` — the corridor `SHADOW_LENGTH_RANGE`, one for houses and for the
  industry cylinders; the roof edge for clutter) and are applied **after** it.
- **`offset(height)`** is that length as a vector. It is the displacement of the far end
  of a sweep, **not** where a silhouette is moved to: the shadow starts *under* the object.
- **`penumbra(direction)`** — the soft edge's share at a vertex: zero where the shadow
  meets what casts it, full at the far end, growing along a lateral side.
- **`push_union(builder, contours, blur)`** — union the sweeps (`i_overlay`, NonZero — a
  translucent layer must never double on itself) and lay the tapered band outward from
  the outer ring and inward from each hole. Above a threshold the union runs **tiled**
  (`TILE` 256 m): contours grouped by the cell of their first point, each cell unioned
  on its own thread (`crates/qwe_osm/src/parallel.rs::in_parallel`), the cell results
  merged by clusters of touching shapes, each on its own thread (perf journal 67 —
  city-size inputs (buildings, fences) pay seconds, not tens of seconds; the geometry
  is the same union, the vertex order is not the single-shot one. The fill and band
  stage that follows takes **runs of figures per job** (`push_union`, `MESH_CHUNK`
  32), not one builder per figure: a builder per figure is three vectors allocated
  in the worker and freed on the calling thread plus one append each — about a
  microsecond of serial time per figure, a third of the union wall on a city input
  (perf journal 91); the vertex order does not depend on the run size. A cell that is itself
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
  bit-in-bit protocol. Below the tiling threshold (tests, galleries) it is one call, as before.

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

**The light stays a process global** (`crates/qwe_osm/src/sun.rs`, four `AtomicU32`; the knobs
and the settle are the game's `map/sun.rs`), and that is a
decision, not an omission — the why and the stated price are in `CONTEXT.md`.

## The uniform grid — `crates/qwe_osm/src/grid.rs::Grid<T>`

Every "what is near this point" answer on the map comes from one type.

- **The step belongs to the grid** (`Grid::new(size)`) — an insert and a query cannot
  disagree about it. It stays an argument, not a module constant: the number is about
  the domain — the doors' road index and footprints, the shadows, the car surroundings
  each pick their own.
- **The primitives and the conveniences on top.** `near_each(min, max)` — everything in
  the touched cells **as is**, duplicates included, in a fully determined order (cells
  ascending by x then y, insertion order inside a cell); `cell(IVec2)` / `at(point)` are
  the one-cell lookups; `near(min, max)` sorts and dedups (needs `T: Ord`); `pairs()`
  is every pair sharing a cell, sorted and deduped.
- **`insert(min, max, value)` puts the value in every cell its box touches** — that
  invariant is what makes a one-cell `at` complete rather than approximate. An error
  there returns a silently incomplete answer, which is why it lives in one place.
  **A box that is not of this world is refused**: a non-finite corner is a
  `debug_assert`; an inverted box (`min` above `max` on an axis) or one over `MAX_INSERT_CELLS`
  is skipped with an `error!`. The cell count is a saturating product: the saturated sides reach
  2^32 each, and their plain `i64` product is 2^64 — it wrapped to zero in release and let the
  box through the limit.
  **A step count along a line is one of the three in `crates/qwe_osm/src/along.rs`** —
  `steps` (at least one), `ceil_count` (zero is a legitimate count), `floor_count` (whole
  steps only); the ceiling `MAX_SAMPLE_STEPS` sits beside them. The choice is two
  questions: may the count be zero, and which way does it round — `steps` on a
  zero-allowed site adds a second vertex on a zero-length link, a ceiling on a floor site
  adds a candidate at the tail of a row. A hand-written `(length / step).ceil() as usize`
  or `.floor() as usize` is a recurrence of the №184/№187 class, and so is a hand-written
  cursor loop over a link (`while remaining > left` in `MeshBuilder::push_dashes` /
  `push_ticks`): its bound is `along::steps(link, the smaller interval)` — every iteration
  eats at least that, so the bound is never below the real count; a count that is not a
  length is capped by its owner, by what bounds it in reality (trees per wood — the map
  window; lane lines across a body, a merge ramp's vertices — a small constant). A floor
  that comes after a ceiling is bounded by neither: `entrances::plan_sections` is applied
  after the cohort's `max` on purpose, so it refuses a plan that is not a number or is
  past `MAX_PLAN_AREA`. The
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
  **The primitives refuse such a link themselves**: `nearest_on_path` skips a link whose
  length is not finite — its closest point is NaN and no distance beats it; `densify` and
  `cut` end the line there, and `up_to_endless` is the slice for sites drawing from raw
  points. A raw length beside a cut line is the trap: `verge_at` on a NaN arclength panics
  in `partition_point`, so the scale's numerator is cut too. The axis is cut before a walk
  takes its length: `place_on_path` answers every finite `at`, so `while step <= total` on an
  endless axis never ends (the parked rows, the corner arms, the lane lines, the node
  paint's `Walk`, the footway probes — `parse/verges.rs::footway_probes`, the pairs' own
  `densify`, the stitch grid, the wagon rakes — `map/wagons.rs::stand_along`). A walk by
  length ends where its length stops being a number (`Pairs::follow_moved_nodes` — a NaN
  passes `>= FOLLOW_FADE` and wrote NaN into every finite vertex beyond it), and the ring
  webs (`roads/rings.rs::webs_along`) cut the approach like the rest. The street
  links and the road covers of `osm/ground_pockets.rs::Scene::of` cut the axis too: a raw
  stroke of an endless link panics in `i_overlay` in any build. That is every
  `i_overlay` entry, not only the stroke: `.overlay` and `.outline` panic the same
  way (`Invalid adapter bounds` / `Invalid offset bounds` — i_overlay 9.1 on
  i_float 5.0) on a non-finite coordinate in either operand — or a finite one past the
  adapter's world, `|x| <= 2^60` m; inside it the figure is scaled into 29 bits
  (`2^28/R` units per metre for a half-extent `R`), which costs precision, not a panic. The
  door for a raw
  axis is the dictionary's `qwe_osm::shapes::stroke`, which cuts its path; a stroke
  that builds its own `StrokeStyle` cuts its path by hand (`roads/gores/mouths.rs`,
  the approach strips of `roads/rings.rs::ring_island_cover`), and a loop with
  such a link is no ring, and so is a loop whose axes are not numbers after the fit
  (`network::rings::figure`). The polygon side has one
  door: `qwe_osm::shapes::area_contours` gives an area with a non-finite vertex
  no contour.
  **The query frame is the caller's**: `near` / `near_each` have no door — an infinite
  corner walks the whole `i32` range — so a frame taken from generated geometry refuses its
  source (`finite_bounds` beside `ring_bounds` for a ring, `up_to_endless` before the bounds
  of a drawn axis, a skipped endless link, a refused point); raw way points need none
  from the parse (`parse::project_points`), but a damaged snapshot carries them — a
  ring of raw points goes through `finite_bounds` (`map/inspect.rs::prebuild` and
  `apply_pieces`, `map/trees/planting.rs::plant_standalone`) and a link with an end
  that is not a number is skipped before `insert_segment` (`Vec2::min`/`max` would
  fold it onto the other end). The frame's shape says whether it needs one: a frame of one
  point — `point ± reach`, the reach finite — never waits, an infinite component saturates
  both corners to the same cell and a `NaN` one puts both in cell (0, 0); only a bounds
  frame with one finite corner and one not does. The reach is finite by its own bound, not
  by the point: `arrow_setback` keeps `behind` in a constant range, so the second row's
  reach (`repeat_setback`) is a sum of constants.
  **Rings finite by construction need no door**: an `i_overlay` output (the mouths' holes,
  the pockets of `osm/ground_pockets.rs` and the greens it merges), a kerb-returns outline
  (`corners/shapes.rs`: cut arms, unit directions, constant radii, and halves finite by
  their source — a street's width is its section, at most 8 lanes of the scaled lane width;
  a path's is `path_width`, which passes `parse_measure` and `PATH_WIDTH_READ`; a verge is
  a distance clamped at zero — `verge_lawns` among them) and a junction island
  (`corners::small_islands`: its perimeter test refuses a vertex that is not a number).
  The `taken` rings of the mouths are not all of that kind (splitter islands, the closing
  bodies), so their frame is `finite_bounds`.
  **No stroke checks its width**: `shapes::stroke` and the hand-built styles
  (`roads/gores/mouths.rs`, `ring_island_cover` of `roads/rings.rs`) cut the axis and spend
  the width as it is — an infinite one panics like a vertex (`Invalid offset
  bounds`), a NaN draws nothing (the layer silently vanishes), both pinned in
  `shapes/tests.rs`; a width is made finite where it is born, never
  where it is spent, and a clamp is not a door (`casing_width`, `bridge_curb_width`,
  `sidewalk_band` pass NaN through). A ribbon checks neither and needs no door: under a width
  that is not a number its merge (`width / 4`) keeps the first point of the axis alone, so
  `push_ribbon_shaped` returns before the first quad — nothing laid, nothing counted
  (`meshing/tests.rs`); the snapshot, the one source that can hold such a width, refuses it
  on read.
  **The mesh door**: `MeshBuilder::push_polygon` skips a contour with a non-finite vertex
  — earcutr unwraps a `None` on a ring whose every x is non-finite, otherwise emits NaN
  triangles or an `Err`. `push_convex` refuses such a contour the same way, so a fan never
  carries one. The ribbon ends at the start of such a link: `push_ribbon_shaped` cuts its
  axis, so every caller's **ribbons** are closed by that one door — the raw-roads style,
  the ruts and contours overlays, the rings — and a cut ring is no longer closed. Only the
  ribbons, though: what goes in as plain quads has no door (`push_quad` writes as is), so
  the contour overlay skips a vertex that is not a number before laying its square, and
  `layers::industry::mesh_industry` skips a structure whose centre is not a number — its
  wall and rim are quads. The taper
  (`push_taper_sided`) cuts its axis the same way; the inset band
  (`push_inset_band*`) refuses a ring with a non-finite vertex like
  `push_polygon`; `push_polyline` and `push_rails` need no door of their own
  (`try_normalize` skips the link, both rail lines go through
  `push_ribbon_shaped`). A paint strip has no
  door of its own: its callers' lines are cut or built finite (`roads/merges.rs::along_path`
  is one of them).
  **The map's own grids keep the same rule**: `osm/ground_pockets.rs::tiles_of` refuses a
  road segment frame past `MAX_SEGMENT_TILES` with an `error!`, and the point grids with a
  `±1` neighbourhood — `Occupied::crowded` (`map/trees/planting/index.rs`), parking's
  `Placed`, the separation's fine grid and `navigation::nearest_tile_where` — add their
  neighbours saturating: a point beyond the i32 cells sits on a saturated key, where a plain
  `cell + 1` overflowed.
  `as_ivec2` saturates a huge coordinate to
  `i32::MAX`, so one broken axis point had the double loop spread a single link over
  billions of cells — 12 GB and a load that never finished. The skip is the net, not the
  fix; the fix is wherever the geometry broke. **A node is quantized through
  `qwe_osm::network::node_key` alone**, and a point that is not a number gets its own key
  there, `(i32::MIN, i32::MIN)`: a hand-written `round() as i32` maps every NaN to zero,
  which seats a broken road end on the origin cell — the window's centre — as a shared
  node with the real one there. **A point that is not a number is no node at all** in
  `RoadNodes`: `new` skips it, `is_shared` / `roads_at` answer no, `alias` / `insert`
  refuse it. Every broken end shares that one key, and a shared bucket there let
  `Pairs::follow_moved_nodes` walk the roads of a broken node and write NaN into its
  finite neighbours — a walk by length never ends on NaN.
  **A `RoadNode.pos` that is not a number is no mark either** — `roads/node_paint.rs`
  drops it before `marks` and `near_marks`: `Grid::insert` panics on such a frame in a
  debug build, and on the warm path that is a Failed on every start with an accepted
  snapshot. The engine does not clean such a vertex out of a mesh for anyone: a mesh
  carrying one gets an `inf` AABB from Bevy (`map/meshing.rs`), so the door stays at
  the consumer, before `push_quad` — the industry layer judges its whole frame, centre
  ± radius, and its lift. **A way vertex that is not a number is no junction node
  either** — `roads/junctions.rs::shared_nodes` skips it: every such vertex shares
  `node_key`'s `(i32::MIN, i32::MIN)`, and their visits in one bucket made a junction
  whose `at` was NaN — its break never cleared in `cars/street.rs::clear_of_break`
  (the road lost its whole parked row), and `node_paint.rs::clusters` got a frame the
  grid panics on.
- **`insert_segment(from, to, pad, value)` is that insert for a link of a polyline**, and
  the box is the grid's arithmetic too: `from.min(to) - pad, from.max(to) + pad`. `pad` is
  `0.0` where the reach belongs to the query rather than to the value (`layers/water.rs`,
  `entrances::RoadIndex`, the parse's sidewalk grid, `footprint::StreetEdges`), and it is
  a **scalar**: `Vec2 - f32` is glam's own, so no caller writes a `Vec2::splat` any
  more.
- **`FrameGrid::from_boxes` is the packed twin for a one-shot build** — every box known
  before the first pair is asked, no point queries. Its cells are the grid's own, laid
  out contiguously over the frame of all boxes and built in two passes (count, scatter),
  so an insertion is two memory writes instead of a hash probe plus a `Vec` per cell;
  pairs come in a fixed order (rows by `y`, `x` first, insertion order inside a cell). A
  frame past `MAX_FRAME_CELLS` — a broken box carried a figure hundreds of kilometres
  away — keeps the hash cells: the dense layout is an optimisation, not a new way to
  fail. **Who may leave `pairs()` for it**: a union-find whose root is the smaller index —
  the shadow cluster search and the junction paint's cluster grouping
  (`roads/node_paint.rs::clusters`); its answer depends on neither pair order nor repeats.
  Prices before/after — the journal entries of links №183 and №185.
- **`near` sorts because the mesh must not move between runs**; `near_each` is the
  escape hatch for values that are not `Ord` (`layers/water.rs`
  indexes `(Vec2, Vec2)` edges) and for callers that already tolerate duplicates.
- **The map is `bevy_platform::collections::HashMap`, not `std`'s** (`bevy::platform` is
  that crate re-exported; the grid names it directly, as it leaves for a crate without
  Bevy) — the same
  `hashbrown`, with `foldhash` in place of SipHash. A city-wide index is tens of thousands
  of inserts (the stitches alone index 14 642 buildings and water bodies), so at that
  traffic the hash *is* the price of the index, and an `IVec2` key has no use for a
  DoS-resistant one. **The swap also removes a nondeterminism rather than adding one**:
  std seeds SipHash per process, so a map iterated for its values handed out a different
  order every run, while bevy's `FixedHasher` has a fixed seed. Still on `std`: the
  parse's and the reader's tag maps, which serde deserializes into.
- **`cell_of` is public for one caller**, `entrances::RoadIndex`, which walks cells in
  **rings** outward, stopping when what it found beats anything the next ring could
  hold — that strategy belongs to the caller, not the grid. Its ring bounds are
  saturating: a point beyond the i32 cells sits at `i32::MAX`, where a plain `centre + ring`
  overflowed.
- **`spatial.rs` is not this grid and does not move here.** The pawn grid is a dense `Vec`
  over the whole map with a reverse entity→cell index and a per-tick move of one entity at
  a time; it shares nothing with a `HashMap` of boxes built once per load but the word.

## The shape vocabulary — `crates/qwe_osm/src/shapes.rs`

The map's one vocabulary for `i_overlay`: `Contour`
(`Vec<[f32; 2]>`) and `Shape` (outer ring, then holes), with `oriented` / `area_contours`
giving the CCW-outer, CW-hole winding NonZero needs.

**`stroke` takes `ring` as an argument rather than asking `is_ring` itself**, and that is
the one place the two callers genuinely differ: a road ring is stroked closed, without
caps, while the parse strokes a run of road pieces open even when the run happens to come
back on itself.

## Footprint bands

`map/footprint.rs` — the strips linear geometry occupies on the ground, `Band { line,
width }` — what a band means on the ground the consumer's fill order decides, the band
carries no role —, one construction for every consumer (road decks, curbs and passages,
water channels (`None` for culverts), walls, fences with their `fence_gaps`). The width
policy lives in the model (`crates/qwe_osm/src/model/roads.rs`: `casing_width`, `bridge_curb_width`, and
`RoadLine::curb_width` / `curb_reach` over them): a curb always out-sticks a
casing by its larger share — 12% vs 8% of the width; the clamp ranges overlap on
0.8–1.0 but preserve that order for every width — because a curb is not just paint: the
same band blocks the navmesh, and the drawn strip must match the blocked one by
construction. Bands carry
the **centerline**, not a ready outline: the grid fill needs the centerline for its
4-connected-chain rasterization guarantee, the mesh build turns it into an outline, and
the renderer draws its own smoothed copy and takes only the widths (smoothing must not
move what blocks). The fence-gap machinery is the crate's — a city fact the grid fill, the
polymesh and the fence layer read alike: `crates/qwe_osm/src/fences.rs` (`fence_gaps`,
`FenceGapCache`, `FenceIndex`, `fence_pieces`) with the drawn deck cut beside it,
`fences/decks.rs` (`BridgeDecks`); the game reaches both through the parent's re-exports,
as it reaches `JOIN_EPSILON` (`qwe_osm::geometry`).

`CurbCoverage` also lives here: the shared *inputs* of the composite-bridge curb
decision — the bridge and joining-roads lists, filtered by one `ways_joined` (moved
from `navigation`). `ways_joined` is reached only through an AABB prefilter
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
  a restart — so the layers share two primitives instead of copying them. **`Lcg`** is the
  Park–Miller (Lehmer) generator of `Village.js` — `seed = 48271·seed mod 2³¹−1`, plus
  `range`/`gauss3`/`bell4` helpers. **`seed_from_point(Vec2)`**
  is the seed itself: the object's **own reference point** in
  centimetres — the first vertex of a footprint, the first point of a street — through three
  mixing rounds, never the object's index in the extract, which a re-parse is free to move.
  Callers: the building material and clutter, the cars, the wagons — **not the crowns**:
  a tree's variant is `index % variants` over the planted set keyed by the pool's global
  seed (`crown.rs::variant_rng`), not by a point; planting is deterministic, so the
  assignment survives the same rebuilds (the CONTEXT.md Map-seed bullet carries this).
  A copy of either primitive is the defect this module exists against.
  The load-time stages are deliberately not on it — doors (`crates/qwe_osm/src/entrances/`) and tree planting
  (`src/map/trees/planting.rs`) run on `lcg_seeded_by`, a different point-seeded LCG that lives in the
  same module because it is seeded the same way (a stream per element, by the object's own
  point), and rewiring them would move every door and every tree in every city.
- **Measuring the layer build** — `cargo run --example map_meshing -- [city slug]`
  (`examples/bench/map_meshing.rs`) prints vertices and milliseconds per layer for every
  height mode × clutter bucket, plus the car layer's rows with its junction breaks split
  out, straight from the Overpass cache, **no window and no GPU** — on macOS an
  invisible or minimised window is put under App Nap, so the `building meshing:` log
  line is only trustworthy while the screen is awake. The entry
  points `map::measure_layers` / `map::measure_cars` call exactly the builders
  `mesh_buildings` calls; `measure_layers` takes just the two decisions the measurement
  reads (height mode + roof clutter), not a `BuildingPlan` — its `shadows` field would
  have been ignored. **Absolute numbers still depend on the machine's power state**
  (with the display asleep everything is 2–3× slower), so compare runs, not runs against
  the log. **Shadows are measured at the default sun**: the sweep length and direction
  come from the process global of `crates/qwe_osm/src/sun.rs`, so the bench sets the sun itself
  (`map::apply_sun_style(SunStyle::default())`, azimuth/elevation in its header line);
  the live app builds with the sun from `settings.toml` — a second reason a log line and
  a run are not comparable. **Rails and tram get a row per zoom bucket**
  (`ZoomBucket::at(index)`, which exists for this) — their buckets differ in *what is
  drawn*, not in size — and **the tram is measured switched on**, though it ships off:
  the bench is about what the layer costs, not about whether it is shown. **Fences are
  measured now** (`measure_fences`, journal 17/19 — a step build is seconds on a big
  city, which is why the layer builds in the background). **Unmeasured:
  `wagons`, `industry` and the trees** (both `mesh_trees` and
  `spawn::mesh_tree_row_band`): the first two are cheap single-pass layers with no
  ladder worth a row per step, the trees (a crown pool plus a scatter, ~15 k entities)
  want a different row shape — a row for any of them is a `measure_*` plus a `row(...)`
  line in the bench.
- **Merged meshes** (`crates/qwe_osm/src/meshing.rs` — `MeshBuilder` and its core
  push/coords impl, plus subjects `meshing/{walls,chunks,ribbon,paint}.rs` (the
  wall frame types, chunk assembly — a second `impl MeshBuilder` block, the
  ribbon-laying impl with its own `ribbon/{profile,geometry}` — break profiles
  and path geometry —, paint strips); the game's `map/meshing.rs` is the thin
  half that wraps the builder's buffers in a `Mesh` — the three vertex attributes
  and `build_mesh`; per-layer geometry lives in the layer's own module) — **one
  merged mesh per layer**: `MeshBuilder`
  triangulates polygons via `earcutr` (holes supported, degenerate contours and contours
  with a non-finite vertex skipped + counted) and emits per-vertex colors. Which layers
  ride the flat `ColorMaterial`, the
  roof material or the surface material is in `CONTEXT.md`; the parking **markings** are
  the exception that proves the rule — paint over asphalt, so that layer stays on the
  flat `ColorMaterial`, while the parking asphalt itself is `SurfaceKind::Street` (it
  *is* asphalt). **Not one mesh per layer anymore — chunked by material**
  (`LayerMesh::into_chunks`, cell `MAP_CHUNK` 1000 m): opaque layers (`Flat` /
  `Surface` / `Roof`) are cut into map-cell chunks so frustum culling works;
  `Blend` (shadow sweeps — a cut would double the union), `Paint` and `Crown`
  layers stay whole. The building extrusion is chunked whole buildings per cell
  with a z band across the chunks (`BUILDING_CHUNK_Z_BAND`). Trees are individual
  entities on the near zoom step and merged `tree_crowns` chunks on the far ones
  (**Crown detail by zoom** in `references/trees.md`).
- **The layer seam** (`map/surface.rs`) — building a layer and putting it in the world
  are two things, and this is the line between them. A **converted** module offers one
  pure function, `mesh_<layer>(data, style) -> (Vec<LayerMesh>, <Layer>Report)`, and
  its system is a thin adapter — one `surface::swap_layers` call: it despawns what the
  query filter caught, spawns the new list through `spawn_layers`, and returns; the
  mesh call and the report stay with the caller (the report is the mesh door's value,
  and a layer without a report must not invent one — `ui/debug/overlays.rs` passes
  `show.then(|| build())` as the layers, so a toggle-off rebuild needs no branch).
  **A layer with a second caller gets one door for both** — `spawn_<layer>_meshes(...)`,
  taking what is already built so the build stays
  outside the world. `buildings` and `roads` have one each (`spawn_building_meshes`,
  `spawn_road_meshes`), because `spawn_map` spawns their layers at world entry and a
  `rebuild_*` respawns them on a style or bucket change. The trigger is the **number of
  callers, not the number of tags**: without the door `spawn.rs` would have to know the
  layer's tag and the "spawn, then `info!`" order. A module with one caller (the surfaces)
  needs none. **The road world enters by one tail** (`roads.rs::adopt_road_build`): the
  door takes the split build (`RoadStepsBuild`), what is handed — `AllSteps` (world
  entry), `CurrentStep` (the rebuild) or `MissingStep(step)` (the completion at a
  crossing) — and what it replaces (nothing, or everything with `RoadLayerTag`), and
  inside spawns the common layers, the handed steps and the paint through
  `spawn_road_meshes`/`spawn_road_common_layers`, which stay open for the `roads`
  gallery. All three callers (`spawn_map`, `rebuild_roads`, `show_road_steps`) go
  through it alone.
  **At world entry the builds run in the load thread, not in the systems** —
  `map/prepare.rs` calls the same pure functions under a `StyleSnapshot` and `Done` ships
  the lists through the `PreparedMeshes` resource (world-lifecycle skill); `spawn_map` and
  the entry spawn systems only put them into the world. The `rebuild_*` adapters keep
  calling the mesh functions inline — a style change re-meshes just that layer.
  - **`LayerMesh`** — `{ builder, z, offset, name, material: MaterialSpec }`, **one type for
    every layer of the map**, not a type per module. That is the point: a module read as
    `-> Vec<LayerMesh>` is read the same way as any neighbour. `name` is the entity's
    `Name` in the live world, i.e. what a BRP query looks it up by. `offset` is the
    layer's xy shift in the world — world = map + shift: map layers stand in map
    coordinates and carry `Vec2::ZERO`, and whoever draws a map-space layer in a
    shifted world sets it (`LayerMesh::offset`, the roads gallery's
    `map/inspect.rs::InspectOrigin`). `spawn_layer` also
    puts the **`MapLayer`** marker on every layer entity — what
    `brp layers` / `brp hide` / `brp probe` select from, so a layer is found by name
    without dumping the world's `Mesh2d`s (`.claude/live-app-project.md`, "Which layer
    draws a glitch"). The near-step tree crowns (`CrownStream`, entity per tree) are not
    layer meshes and carry no marker.
  - **`MaterialSpec`** — `Flat` / `Blend` / `Surface(SurfaceKind)` / `Roof` / `Paint(PaintPass)`
    / `Crown` (the one app-wide `CrownMaterialHandle`, for the merged far crowns). It **names** the
    material instead of carrying a `Handle`, and a handle is the only thing that would
    have dragged Bevy into the build: with a spec the build needs neither `Commands` nor
    `Assets`, so the game, a test and the offline bench call one and the same function.
    Resolving spec → handle lives in `spawn_layers` and only there.

  The converted modules, the report states ("the layer is not drawn" is a state of the
  report, never a zero in a counter), the trees/cars/buildings shapes of the seam,
  `rebuilds_on()`, and the checklist for converting the next module — all in
  `references/layer-seam.md`.
- **The noise rule** — the zoom rule is one function,
  `visible(wavelength, px)` with `px = fwidth(world position)`: an octave shorter than 1.5 px
  contributes nothing and one longer than 4 px contributes fully — the noise is centred, so
  a faded octave shifts no brightness, and zooming out makes a surface smoother, never
  brighter or shimmering. That rule is **not this shader's own**: the shared library
  `assets/shaders/noise.wesl` holds the helpers, and each shader imports only the
  names it calls (`roof.wesl` its own subset, `crown.wesl` only `fbm3`), so a rule
  that must not drift is kept in one place.
  **Only what more than one shader calls moves there**: `dash_distance` (lane dashes)
  stays in `paint.wesl` and `band` (the drive between garage rows) in `roof.wesl`,
  each with a single consumer. The surface material itself — the per-`SurfaceKind` noise
  params, the `Ribbon` attribute, the dropped sprite grain — is in
  `references/layer-seam.md`.
- **Zoom buckets** (`map/zoom.rs`) — the one mechanism behind every zoom LOD. Each
  layer keeps its own table — a full ladder, a single threshold (cars, wagons, roof
  clutter), the paint's three zoom maxima, or the verges' one bound (wide verges drop
  off it, `VERGE_ZOOM_MAX` in `roads-sidewalks.md`) — and names it with a marker type
  implementing `ZoomLods`
  (empty enums handing over the `max_zoom`s;
  the trees' table caps the density prefix, `references/trees.md`; the paint's
  and the trees' buckets only flip `Visibility`, the buildings' only a roof-material
  uniform — nothing is rebuilt — **Markings** in `roads-markings.md`,
  `references/buildings-material.md`). `ZoomBucket<T>` is the
  resource with the current index for that table;
  `for_zoom` is the single selection rule (first bucket whose bound is above the zoom,
  a zoom on the bound goes up — `zoom/tests.rs`). Three generic systems:
  `update_zoom_bucket::<T>` each Update via `set_if_neq`, so the `retuned`-gated
  `rebuild_*` runs only on a threshold crossing; `show_lod_layers::<T, F>` (the
  crossing paragraph below); and `seed_zoom_bucket::<T>` on world
  entry — in the `WorldInitSet::Spawn` chain, right before the layer's first
  `rebuild_*` and after `camera::place_camera_on_world_ready` (hence that system is
  `pub(crate)`), written without change detection so the build that follows stays the
  only one: the camera opens on the saved zoom (`position: save` is the default) or,
  on a city switch, on `START_ZOOM`, and neither matches the index the resource
  happened to hold — the first build went by the wrong bucket and the first Update
  redid it. The bucket is not persisted (the camera dictates it), and `Default` is the
  farthest, cheapest bucket.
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
  the second build once, on the next crossing, not eagerly. The cheap ladders
  (tram, cars past the placement cache, wagons) still rebuild per
  crossing — their builds cost 1–15 ms, under or about one frame, and
  precomputing them would buy load time and memory for nothing. **Fences left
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
  camera decision and its copy honest. The bucket is the fence layer's only catch-up: the sun
  is not in the snapshot (the lanes read the process global at mesh time), and `rebuilds_on` —
  `retuned`, evaluated every frame — never sees a sun that settled during `Loading` (link №145).
  The paint has no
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
  into `spawn_road_common_layers` with `RoadLayerTag` and **no** `LodStep` (the
  mixed layers take the near step's corner rounds — bit-identical across steps
  — with the common middle appended once). `show_road_steps` reads `LodStep`, so
  the common layers are never hidden by a step, and a style rebuild leaves the
  world deduplicated instead of returning it to two full copies; the step a
  rebuild throws away is completed by the first crossing with step-owned layers
  only. The two doors: the split one (`build_roads_steps`) returns
  `RoadStepsBuild { common, steps }`, whose step reports sum their own layers
  plus the common ones, so the `road meshing:` lines stay identical; the merged
  one (`build_roads_from`, bench/vitrines/tests) is a **composition over that
  same output** — the common layers and the step glued into the old full
  per-step layer set, the `sidewalk_scraps` tail appended back into
  `sidewalks` (`merged_picture`) — and its report lines remain the bit-for-bit
  control.
- **What a building turned out to be is a fact of the city, not a way to draw it** —
  it lives in `crates/qwe_osm/src/buildings/`, and the drawing layer reads it without owning it:
  **`BuildingClass`** (`classify.rs`) is what the building turned out to be — one
  match over use × footprint × thresholds, with the height (the tag, else the kind's
  table), the facade storeys and the pitched-cohort flag settled in the same pass;
  heights, roof and wall material and roof clutter read the class, and their branching
  may not re-derive the conditions. The **`HouseFootprint`** (`footprint.rs`) — the
  minimum-area bounding rectangle of the outline — is computed **once per building**
  at the start of `mesh_buildings` and handed down to every builder that used to run
  its own `min_area_rect` on the same vertices (roof axis, ridge rectangle, the class's
  shape branch and deep-hull test, balcony long axis, temple plan); rings cut out of
  the outline (garage pieces, temple west pieces, cross-gable pieces) still measure
  their own. Callers outside the assembly (the car layer, tests, galleries) pass no
  footprint and the lazy path computes one on the spot. The **inferred heights**
  (`heights.rs`) answer the class, and `map::cars` measures a quarter's storeys with
  the same `height_or_default` the building is drawn with. The module owns the borders
  the drawing used to declare on its own: the shed and the private-house footprint
  (`SHED_FOOTPRINT_MAX`, `SMALL_FOOTPRINT_MAX`), the balcony storey
  (`BALCONY_STOREYS_MIN` — also the classifier's private-house guard and the walls'
  `LOW_RISE_STOREYS`) and the building seed (`building_seed`).
- **Buildings** (`map/buildings/`) — the layer set a house is drawn as; the mechanism,
  the measurements and the rationale are in the `references/buildings-*.md` files (the
  header index names them), and the module names in `map/buildings/` say what each
  file builds (`order.rs` is the painter's order). The build's shared city inputs
  ride **`CityContext`** (`mod.rs`): the `Sanctuary`, the garage runs and the arch
  passages, computed once per build and passed to the builders. Which of
  the layers exist at all is **`BuildingHeightMode`**
  (resource, BRP-writable, persisted; section `ui/buildings.rs`, Map tab) — any
  change reruns `rebuild_buildings` (despawn
  `BuildingLayerTag` layers, respawn from the unchanged `MapData::buildings`).
