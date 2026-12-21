# CONTEXT

Domain glossary for QWE. Use these terms verbatim in commit messages, hypotheses, test
names, and code identifiers. If a concept you need isn't here, that's a signal — either
you're inventing language the project doesn't use (reconsider) or the file has a real gap
(update it in the same change that introduces the concept).

**What belongs here, and how much.** This file holds *terms and invariants*; the
*mechanisms and their justifications* live in seven detail skills —
`.agents/skills/{osm-map, navigation-deep, sim-speed, ui-panels, determinism,
species-behavior, world-lifecycle}` — loaded on demand (see AGENTS.md, "Skills").
Budget per entry: **~5–10 lines** — what the term is, the invariant(s) that hold, where it
lives, at most a one-line why, then a pointer to the skill that owns the mechanism. A
measurement's *conclusion* stays here ("25 m is the measured median pitch"); the
methodology, the tables and the derivations go to the skill. A "this was tried and was
wrong because…" guardrail is one line, not a paragraph. **An entry that wants a table, a
derivation or a war story is telling you it belongs in a skill.** When a change touches a
concept, update the summary here and the detail in the skill **in the same change** — a
stale glossary is worse than none.

## Reading map

The sections are independent glossaries; the load mandate ("before touching any domain or
simulation code") is **this map plus the one section your work touches** — the rest is
read on demand, and reading the file whole is a phase change, not the default load.

- **Project shape** · **Coordinates & units** — what QWE is; metres, origin, map size.
- **App lifecycle** — app states, the warmup hold, restart, the city switch.
- **OSM map pipeline** — half this file: the parse seam, the map model, roads,
  buildings, parking, trees, the merged-mesh layers.
- **Navigation** — the navtile, the navmesh fill, pathfinding backends, the crowd.
- **Determinism** — the seed, the RNG streams, identity, the frozen replay.
- **Simulation** — the two decision ladders, wander/flee/chase/devour, the portal.
- **Look** — how pawns are drawn: silhouettes, LODs, the vortex.
- **UI & debug** — panels, HUD, camera, the speed regulator, launch flags.
- **Naming conventions** · **Cross-references** — the closing lists.

## Project shape

**QWE** is a 2D real-time simulation prototype: a **demon invasion of the Tula city
center**. The map is generated from real OpenStreetMap data at first launch. 20 000
humans wander the streets; demons pour out of a portal, chase and devour them; humans
panic and flee off-map. Built on **Bevy 0.20 ECS** — one plugin per feature, registered
in `main.rs`. The OSM data is **two workspace crates**, neither with ECS or rendering:
`qwe_osm_loader` (`crates/qwe_osm_loader`) — the loading, from the Overpass extract and
its parse to the snapshot and the cache — on top of `qwe_osm` (`crates/qwe_osm`) — the
map model, the street network and the mesh builder the map's layers are drawn with. The
game reads them as `qwe_osm_loader::…` and `qwe_osm::…`, and every path under
`crates/qwe_osm_loader/src/` or `crates/qwe_osm/src/` named in this file belongs to one
of them.

## Coordinates & units

- World units are **meters**. Origin — **south-west corner** of the map, y grows north.
  All world coordinates are positive. `MAP_SIZE = 7600 × 5700` m — it was 5600 × 3700 until
  the map was pushed out by a kilometre on every side, and since the bbox keeps its geo
  centre, **that move shifted every absolute map coordinate by +1000 on both axes**: the
  portal hints moved with it, and a `cam x y` written down before it points a kilometre
  south-west of what it meant.
  **The same move invalidated every per-city count in these docs and in the skills**: the
  bbox grew by 2.1×, Tula from 7751 to 14597 buildings and 4649 to 7706 roads. A `Tula: N`
  below was measured on the 5600 × 3700 bbox unless the line says which cache it comes
  from — re-measure before quoting one, don't carry it forward.
- **Navtile** — navigation grid cell, **2 m by default, runtime-switchable to 1 m** via the
  `navtile:` cycler in the Debug tab. Grid size is derived as `MAP_SIZE / navtile_size()`
  (3800 × 2850 tiles at 2 m); the live value is a process-global atomic
  (`grid::navtile_size()`), written only in `OnEnter(Loading)`, and **a filled `Navmesh`
  carries its own `grid_size`/`tile_size` snapshot** so stale snapshots never index against
  the switched atomic — the fill and the navmesh-side queries convert through
  `Navmesh::to_tile` / `Navmesh::tile_center`, never the global pair. Switching reloads the
  world like a city switch, except the camera stays put. `grid.rs`: `world_to_tile` /
  `tile_center`, for callers with no `Navmesh` at hand. Costs and the chunk scaling —
  **navigation-deep skill**.
- **Post-processing** (`post.rs`) — the camera renders to an HDR target with **bloom**
  thresholded at 1.1, so only what draws itself above 1.0 glows — the portal vortex, demon
  halos, soul sparks — and the map's white markings and light roofs do not; tonemapping is
  off so the map palette is untouched. The map's edges are smoothed by **`Antialias`**
  (`post.rs`, persisted, the Debug tab's `Antialias` row, on by default): `Msaa::Sample4`
  on the user's camera and on the offscreen-shot one — ribbon edges are bare geometry, and
  without it they stair-step on a close-up while the paint beside them is smoothed by its
  own shader. The galleries run `Sample4` too. A full-screen **vignette** is
  a UI node under the panels, `Pickable::IGNORE` (detail in the `ui-panels` skill).
- **Viewport** (`camera.rs`) — the piece of the world in frame, as a value **and a
  resource**: `centre`, `half_extent`, `zoom` (world m per logical pixel). `contains`
  — **the edge counts as inside**. `ViewportPlugin` recomputes it once per frame before the
  fixed loop; the resource holds exactly the frame, and each of the seven visibility gates
  adds **its own margin** with `with_margin` (warmup 1.0, dispatcher, separation and the
  human camera LOD `VIEW_MARGIN` 1.2, silhouette resize 1.25, movepath gizmos 3.0, door
  gizmos 1.5), because each asks a different
  question — the table is in the **navigation-deep skill**. No `Default`, like `Backend`:
  a stand inserts it. Not Bevy's `Camera::viewport`, which is in pixels.
- **Geo anchor** — a `*_GEO_CENTER` per city (Tula's puts the kremlin near frame center),
  beside `City` in `city.rs`, which is the only reader; the portal hints
  (`TULA_PORTAL_POS`, `NY_PORTAL_POS`, `MAP_CENTER_PORTAL_POS`) live there with them.
  Projection is local equirectangular (`GeoBounds` in `crates/qwe_osm_loader/src/overpass.rs`, built by
  `GeoBounds::around` from a center, a size and the metres-per-degree — the game's window
  around a city is `City::extract().bounds()`, `Extract` in the same file): bbox SW
  corner → (0,0), f64 math, `MAP_SIZE`-sized bbox derived from the center, with
  `METERS_PER_DEG_LAT` beside `GeoBounds` — that one belongs to the projection, not to a
  city. `GeoBounds::project` is the one door every map coordinate passes, and it
  `debug_assert`s the metre is finite; in release a way whose point is not a number is
  no way (`parse::project_points`).
- **Z-layers** — constants in `map/z.rs` (the ladder is the map's invariant, not a
  shared number — `settings.rs` keeps only what the whole world reads), bottom to top:
  ground → ring islands
  (0.05) → verge lawns (0.08) → verge yards (0.09) → verges (0.1) → landuse works →
  landuse yards → parks → woods → tree-row band casing → tree-row band → grass → ring
  island grass (0.65) → sand → alleys (1.5) → sidewalks (1.6) → road medians (1.7) →
  unpaved roads (1.8) → roads (2.0) → road wear mask
  (2.0002) → road wear (2.0003) → road paint (2.0005) →
  parking (2.001) → lot
  sidewalks (2.002) → lot lines (2.003) → road islands (2.0035) → parking markings
  (2.004) → pitches (2.005) →
  pitch markings → water (2.01) → waterways (2.02) → rail ballast (2.03) → rail ties →
  level-crossing decks → rail steel → wagons (2.045) → bridge shadows (2.05) → bridge
  casings → bridges → bridge paint (2.25) → track-bridge ballast, ties, steel (2.3) →
  tram (2.6) → cars → fences (2.75) → pipe shadows (2.76) →
  pipes (2.77) → portal stain → corpses → portal → industry shadows (4.55) → buildings (5) →
  roof shadows (5.05) → industry walls (5.06) → industry tops (5.07) → units → souls (18)
  → tree shadows → trees (20). Three live in their
  own modules: `Z_BUILDING_SHADOW` 4.5, `Z_FACADE` 4.9, `Z_ROOF_SHADOW` 5.05
  (`map/buildings/mod.rs`); `Z_WALL` 5.1 is in the shared stack (`map/z.rs`).
  Units are y-sorted:
  `unit_z(y) = Z_UNIT_BASE − y · Y_SORT_FACTOR` (the base is derived — building ceiling
  plus the full-map sag plus slack, ≈17.4 on the current map; the literal 10 was what a
  bigger map once invalidated). **Invariant: the unit z
  range must stay above buildings (5) for any y ≤ MAP_SIZE.y** — a bigger map once sank
  northern units under roads. **Invariant: a road lies over water only as a bridge** —
  area water and open waterways both sit above every road ribbon and below the bridge
  shadow, because the navmesh blocks both and only a bridge carves them (a narrow river
  arm is mapped as a ribbon or as a polygon, so one rule covers both); the price is
  water cutting an embankment sidewalk or footway mapped against the bank, and a street
  over an unmapped culvert.

## App lifecycle

Summary; the mechanism — **world-lifecycle skill** (states and the warmup hold,
`SimBootPlugin`, the load thread, the `WorldStarted` seam, restart slots, the city switch).

- **AppState** (`loading.rs`) — `Loading → Playing`. `Loading` shows the loader screen
  (progress, red error + **Retry**). **All world spawning happens in `OnEnter(Playing)`**,
  never in `Startup` — and spawning *only*: the meshing of every map layer (buildings,
  roads, surfaces, trees, rails, cars' placement, the polymesh) is done by the load
  thread, `OnEnter(Playing)` puts ready lists into the world.
- **PlayPhase** (sub-state of `Playing`) — `Warmup → Live`. During Warmup the world exists
  but `Time<Virtual>` is **paused** and the loader stays up counting pawns still routing
  *inside the camera view*; the routing half takes **~0.15 s**, timeout 10 s — the logged
  `warmup:` line's number is bigger because the entry frame runs inside the phase
  (2.19–2.32 s on a cold process). The pause bites **immediately**: `pause_world` zeroes
  the frame's virtual delta (`advance_by(ZERO)`), which `First` counted before the
  transition — without that the entry frame ticked 1–2 times *before* the
  **WorldStarted** announcement, and a deterministic run began on the leftovers of that
  invisible pre-announce run (diverging between boots with the entry frame's timing;
  fixed in разрез №44). `Live` despawns the
  loader and reveals the game UI (`GameUiRoot`).
- **WorldInitSet** — ordering inside `OnEnter(Playing)`: `Navmesh → Spawn`. The navmesh must
  be filled before the population spawns, or humans land in the river.
- **SimBootPlugin** (`loading.rs`) — one world bring-up shared by the game and the replay
  app: the two states, the `WorldInitSet` chain, the warmup pause, the **WorldStarted**
  announcement on entering `Live` (chained before the unpause).
- **MapLoadJob / JobState** (`map/osm/load_thread.rs`) — background `std::thread` doing
  everything that needs no ECS: `Connecting → Downloading → Parsing → BuildingNavmesh →
  Pruning → BuildingMeshes → Done | Failed`, every state a line on the loader screen.
  **The load is one overlapped shape** (`prepare::build_overlapped_world`): the first
  wave runs buildings ∥ roads ∥ **the planting lane** ∥ the navmesh lane (fill → snap →
  gates on a **clone** of the map), then a second wave starts as the gates lane joins —
  prune ∥ polymesh ∥ **fences** (the fences lane
  reads gate openings through `fence_gaps`, so it builds from a clone with the gates
  already open; serial pre-66 builds had the gates merged in first). The planting lane's
  set lands in `world.trees` only once it joins, and only then start its two readers —
  the surfaces+trees+rails+cars lane and the inspect index; buildings, roads and the
  navmesh need no trees and run beside it. The polymesh lane
  follows the Navmesh panel's toggle, and a panic in any lane surfaces as `Failed`. The
  clone's gates merge into `MapData` after all lanes join. The serial prefix this
  replaced (`fill → gates → prune` before the lanes, gated by the entry fence bucket)
  is gone: the fence lane that once kept it serial cost 2.3–2.8 s before journal 63
  cut it to ~1.0 s, the meshing wall became the roads lane, and hiding the prefix
  behind it now nets −0.39 s on the owner's Paris view and −0.27 s on Tula (journal 66).
  A serial construction survives only as the pin's reference (`prepare.rs`
  `build_world_meshes`, `#[cfg(test)]`). `Done` carries the whole
  world: the map (`WorldMap`), the portal, the prebuilt `InspectIndex` and the meshed layers
  (`WorldMeshes` in a
  `PreparedMeshes` resource), styles snapshotted at thread start (including the entry
  zoom — the fence layer is built for the bucket the camera will open on;
  `camera::next_entry_zoom`). **Rule: heavy init
  belongs in this thread, not in `OnEnter(Playing)`** — no frame is drawn inside a schedule.
- **WorldStarted** (`loading.rs`, event) — "the world begins a new run", the single seam
  both lifecycle paths share, fired on entering `PlayPhase::Live` and on every restart. All
  run state (`SimClock` + `TickDebt`, `SimTick` + the frozen `Backend`, `Telemetry`,
  `DemonSpawner` + `HordeSchedule`, `SeparationStats`, `BakeQueue`) is reset by observers of it, each in its owning
  module (`grep "On<WorldStarted>"`), and two of them also despawn entities — the far crowd
  chunks and the baked corpse chunks with their storage (a restart passes no `Loading`, so
  `DespawnOnExit` cannot reach them). The two announcements do not hold the same world: a
  restart has no pawns yet (despawned before the event), the `Live` entry holds the warmup's —
  a reset whose state was filled during the warmup must be **re-read from the world**, not
  wiped (the far crowd field; wiping it left the pawns that went far behind the loader
  without a dot, обзор №74). **Membership is held from the outside**, not by hand: what the
  run fingerprint sees — by `a_restart_replays_the_run`, the rest of the world (component
  sets and reflected resources) — by `a_restart_rebuilds_the_same_world`. Map-derived state
  (`NorthstarGrid`, `PolyNavmesh`) is **not** run state — a restart keeps the map; it is
  cleared with the scene on leaving `Playing`, like the far crowd field, which describes the
  live scene rather than the run.
- **RestartEvent** (`restart.rs`, R key or BRP) — despawns pawns and corpses, fires
  **WorldStarted**, respawns the population; the navmesh persists, and so does every
  map layer — the three that enter by their own rebuild in the `OnEnter(Playing)` chain
  (wagons, industry, tram) are neither despawned nor remeshed: `OnEnter` never refires
  for a restart and no observer of it reads a layer. Pinned by
  `src/map/industry/tests.rs::a_restart_keeps_the_layers_that_enter_by_their_own_rebuild`
  (the replay world of `a_restart_rebuilds_the_same_world` has no `MapPlugin` and never
  sees a layer; that stand registers no reset owner either — with all of them, the replay
  plugin list plus `SimTimePlugin`, on both announcements, it is `mod resets` in the same
  file). Under **Deterministic**
  this replays the previous run tick for tick. It passes through no state: the phase stays
  `Live`, `Time<Virtual>` is not paused, there is no loader and no routing hold, and ticks
  run while the pump settles the population — tick 1 holds the first batch exactly as at
  the cold entry under **Deterministic**, which is why the replay holds; a player's pause is
  kept (a reload drops it). The R reader is `trigger_restart` — `PreUpdate` after
  `InputSystems`, gated on `AppState::Playing` and on no focused text field — and it
  reads the real `ButtonInput<KeyCode>`. A BRP `key` reaches it only through
  `VirtualKey` and `apply_virtual_key` (`dev.rs`), its sibling in the same slot with no
  ordering edge: today it lands one system too late and `brp key KeyR` restarts nothing
  — use `brp event RestartEvent`; the fix awaits the owner's word.
- **RestartPending** (`restart.rs`, resource) — "a restart was ordered", the only way to ask
  for one from anywhere but R (a changed **world seed**, a flipped **Deterministic**).
  Consumed in `PreUpdate` after `InputSystems` — the same slot R uses, because a mass
  despawn may not happen in `Update` (AGENTS.md). Always `to_portal: true`.
- **City** (`city.rs`, resource, persisted) — `Tula | Ryazan | Kaluga | Oryol | Rostov |
  Belgorod | Moscow{Center, North, NorthEast, East, SouthEast, South, SouthWest, West,
  NorthWest} | NewYork | Paris | Berlin | London | Tokyo | DevilsLake`, each with its geo center, portal hint and cache slug. `MAP_SIZE` and
  therefore the derived `grid_size()` are shared, so switching city never resizes the
  navmesh. UI — a select at
  bottom centre (`ui/city.rs`).
- **City switch = full world reload** — writing `City` sends the app back to
  `AppState::Loading`; the scene is torn down, the new extract downloaded and parsed, the
  same navmesh refilled, the camera reset. Gated on `in_state(Playing)`: restarting a load
  on top of a running one would put two threads into one navmesh. A settled new navtile
  size, **lane width** (the `RoadShapeKnobs` slider) or a new **Raw OSM** level reload the
  same way, same city,
  camera kept.
- **`DespawnOnExit(AppState::Playing)`** — the *only* thing that clears the old city. Every
  world entity must carry it; the rule and the list of spawn sites live in **AGENTS.md**
  ("World entities"), and `loading.rs::warn_leftover_world_entities` warns when something
  survived.

## OSM map pipeline

Summary; the mechanism — **osm-map skill** (entrance statistics in
`references/entrances.md`, planting and crowns in `references/trees.md`, the tag coverage
audit in `references/osm-coverage.md`, the crown algorithm in `references/tree-algo.md`).
**Where things live:** the loading and the parse are the loader crate
(`crates/qwe_osm_loader/src/`, read as `qwe_osm_loader::…`) — what names an extract, its
window, its Overpass query and its cache file name (`Extract`), the download and its one
load door (`download::load`: snapshot → cache → network; whoever holds the network loader
may remove and write files, a reader without one touches nothing), the cache files — on
top of the model and the street network (`crates/qwe_osm/src/`, read as `qwe_osm::…`);
`map/osm/` in the game keeps what needs the game — the load thread and the assembled
map's door.

- **Overpass** — the Overpass API, queried once per city with `[out:json]` + `out geom`;
  bbox is `MAP_SIZE` around the `City` geo center; mirrors in `OVERPASS_URLS` tried in
  order. **Bump `QUERY_VERSION` in `crates/qwe_osm_loader/src/overpass.rs` whenever the query gains
  tags** (currently 15), or existing caches keep serving extracts that lack them.
- **Driving side** (`TrafficSide: Right | Left`, `MapData::traffic_side`) — the
  `driving_side` tag of the country boundary the map's centre lies in (`is_in`, a second
  `out tags` output). No answer means `Right`.
- **Cache** — `assets/osm/{slug}_{lat}_{lon}_{w}x{h}_v{QUERY_VERSION}.json` (gitignored);
  written only after a successful parse, and **exactly one current file per city**
  (`Store::prune`). The junction gallery reads the same file, so a query bump
  reaches it by itself.
- **Binary snapshot** — the serialized `MapData` (bincode) beside the JSON cache; the form —
  version, file name, encoding — is `crates/qwe_osm_loader/src/snapshot.rs`, the files are
  the same crate's (`qwe_osm_loader::store`, the one `Store` over both files); on a warm start the load thread
  reads it **instead of parsing**. Written
  after a successful parse, named after the cache file plus `s{SNAPSHOT_VERSION}` and the
  `ParseKnobs`, one current file per city, corrupt file self-heals like the cache. The
  header also stamps the JSON file's size and mtime — a re-downloaded extract under the
  same name invalidates. **Bump `SNAPSHOT_VERSION` whenever the parse changes what lands
  in `MapData`**: the file name cannot see a parse change, and a stale snapshot decodes
  silently instead of failing. What a same-version file **is** still judged by: **a line
  whose width or verge, a tagged building height or storey count, a structure radius or
  height, a tree crown radius or row spacing that is not a number — and a street network
  pointing past the road list — are corrupt on read**. Bincode carries any bits of an `f32`,
  the parse writes only finite numbers and glues the network over the final road list, so
  such a map comes from a damaged file; the game pays one parse and rewrites it. The knobs
  are never judged — a non-number in them reads as the default. A flipped bit that stays a
  number (a sign, an exponent) is the hole a checksum would close — the owner's call.
  **Points are judged by nobody on purpose** — the release parse writes a node position
  that is not a number legally — so each consumer of a point holds it where it reads it,
  never by a range.
- **Overpass fixture** (`crates/qwe_osm_loader/src/fixture.rs::Overpass`) — a test scene stated in **map
  metres** and fed through the real `parse` — so it comes back **without ground pockets**
  (**The assembled map**): a fixture tests the parse's rules, not the drawing. **Add a
  tag case here, not another literal.**
- **MapData** (`crates/qwe_osm/src/model.rs`) — the parsed map as plain data: a value the game,
  the tests and the offline benches all work with, no world needed. The per-field
  catalog — provenance, consumers, invariants — is the **osm-map skill**,
  `references/model.md`.
- **WorldMap** (`map/world_map.rs`) — the parsed map as the world holds it: a thin
  Bevy resource carrying `MapData` (and dereferencing to it) beside the **planted trees**
  (`PlantedTrees`, in the MapData list below) — what a system takes as
  `Res<WorldMap>` and what stays resident after spawn (debug, rebuilds). The two are
  split so that the data lives in the model crate (no ECS) and only the carrier
  stays with the game. The tree set rides the carrier rather than the data because it
  is world state, not city fact: **the game plants** (`trees::plant_trees`, its own lane
  of the load thread — the parse leaves only the tag facts), the set is recomposed on
  the fly under the panel knobs, and the planting lane hands its result to the carrier,
  since every lane reads `MapData` at once. `WorldMap::new` is a world **without**
  trees (the load thread fills them); `WorldMap::planted` is the door for a map
  assembled outside the load thread.
  - **The ten `Vec<PolyArea>` and `AreaKind` are not the same fact twice** — the vector
    says which *layer* an area is drawn in, the kind says which *member of that layer* it
    is, and three vectors hold more than one member. The layer set itself is enumerated
    once — **`AreaLayer`** (`crates/qwe_osm/src/model/areas.rs`): a descriptor table where a layer names its
    `MapData` field, its contours-snapshot and probe-index membership and its probe hit
    (an `AreaTag` — what the area lies on — plus a label; the inspector maps the tag
    to its z, the model does not know the drawing order; pockets are in the index but
    deliberately not in the contours snapshot — the snapshot is taken before the pass
    that seeds them). The contours snapshot, the inspect index and the plain surface
    layers take their membership from it; a new area kind is a `MapData` field plus
    one row.
  - **PolyArea** — polygon with holes, rings open. `AreaKind: Building | Kremlin | Water |
    Park | Wood | Grass | Sand | Residential | Industrial | Parking | Pitch(PitchKind)`;
    **only Wood carries trees**; `colours` are the **tagged colours** (`building:colour` /
    `roof:colour`), read so far only by churches (**Crown** below). Residential/Industrial
    are the `landuse` **blocks** — the fill under everything else, no effect on navigation
    or planting; **a residential block is drawn as a yard**, industrial keeps the cold
    grey. **Parking** is asphalt with marked stalls (**Parking lots** below); its **lot
    kind** is the parse's answer, read and never re-derived (`Kerbside` | `Ground` |
    `Yard`; a lot whose asphalt is not on the ground is no area at all). **Pitch** — a
    sports or children's ground (**Pitches** below). Buildings carry `height`, `storeys`,
    `entrances: Vec<Vec2>` and `building_use`.
  - **RoadNode** / **RoadArea** — the v15 junction vocabulary (`MapData::road_nodes`,
    `road_areas`): crossings, signals, stop / give-way, mini-roundabouts, turning
    circles, island points; closed carriageway / walkway / island outlines from
    `area:highway`, `highway` + `area=yes`, `traffic_calming=island`. A crossing or an
    island point on a two-way street is a **safety island** — a kerbed lens over the
    asphalt and its paint — and the closed line an area also arrives as is **not laid as
    a ribbon** (`roads/islands.rs`). A `pos` that is not a number is **no mark**: the
    release parse writes such a node position legally, so node paint drops it before
    its grid, and breaks, islands and turning circles hold it by distance — a comparison
    a non-number never passes.
  - **RoadLine** — centerline + width **from its section** (`crates/qwe_osm_loader/src/parse/tags.rs::path_width` for a
    path; footbridges and arches keep the class 3.5, their band is a navmesh corridor) — **finite and bounded by
    its source**: a tag passes `parse_measure` and a range, a section is at most 8 lanes of the scaled lane width,
    so no consumer checks a width — and the snapshot, the one source that can carry other bits,
    refuses such a line on read (`snapshot.rs::decode`);
    `RoadClass: Street | Alley`; `highway: Highway` — **`Highway::is_street` is what makes
    a carriageway, not the width**; `bridge` / `passage` flags, and the model names the
    questions asked of them as a **predicate lattice** — three overlapping, not nested
    predicates: **`carves_navmesh`** (either flag, any class), **`is_at_grade`** (a Street
    on the ground — a driveway too, deliberately: what a ground track may cross and a
    stall may be reached from), `is_carriageway` (a street carriageway, bridges included).
    **`carves_navmesh` is the
    one predicate the drawers ask**: an arch keeps its OSM centerline (neither smoothed,
    paired, ringed, tapered nor stitched); a bridge is smoothed and paired and takes a
    **taper** at a ground/bridge seam like any seam — **and at that seam every ribbon ends
    square** (deck, approach sidewalk band and verge, apron; `bridges::seam_ends`); a
    **footbridge** mapped inside a street deck is moved out past its edge, one mapped
    beside it within 3 m gets a **slit apron** (`roads/aprons.rs`, render only — the curb
    stays the navmesh's edge); a path onto a footbridge widens into its curbs; a paired
    deck's median lies on the deck.
    `oneway`, `roundabout` — the notion is **`RoadLine::is_roundabout`, tag or shape**: a
    closed one-way way is a ring too. A **Ring** (`crates/qwe_osm/src/network/rings.rs`, the figure the
    drawing in `roads/rings.rs` lays) is such ways chained
    into a loop and drawn as one smooth ellipse through its nodes, **one section for all
    arcs, its asphalt one closed fill** along the whole loop, a kerb round its island and
    a lawn over it; approaches enter by a tangent arc; a **Y-tail is straightened by the
    parse** (`qwe_osm::network::rings::straighten_tails`, before the sections); a **web** (`Rings::webs`) is
    asphalt filling the slit between the ring and a street running along it outside.
    `lanes: Option<u8>` — the section's count, below; `parking_aisle` is read by the stall
    layout only (see **Parking lots** below); `pavement: Option<Pavement>` — a **paved
    path** is drawn in the sidewalk layer, an unpaved one the sand trail of the alley
    layer. On a street only the `surface` tag sets it: an **unpaved street** has its own
    layer `unpaved_roads` under the asphalt, **no paint at all**, and two dirt roads meet
    with a small corner; a street ending at a dirt road stops at its kerb
    (`KerbReturns::setback`). A surface change along a way **pins the seam**
    (`axis.rs::Run::stitch`, `resurfaced`) — it holds like a seam another street joins.
  - **Street** (**RoadNetwork**, `MapData::network`) — ways glued end to end through their
    seams: the **most collinear pair of ends of one `Highway` class** continues one
    street. Rings and closed ways are streets of one way; paths are in none.
  - **Section** (`crates/qwe_osm/src/network/sections.rs`, first pass of `finish_parse`) — the lane
    count (from `lanes`, else the nearest tagged way of its street, else a default by
    class) and the width that follows: lanes × the **lane width** (a `RoadShape` knob,
    3.3 m) + a 0.5 m edge each side; a lone short jump is cut to its neighbours; a
    two-way way carries its **split** between the flows. **The only roads stage that
    moves the model** — the parse passes after it read the width.
  - **Taper** (`crates/qwe_osm/src/tapers.rs`, the seam search in `crates/qwe_osm/src/tapers/seams.rs`) — where the way
    goes on with a different width, the wider one starts at the narrower's width and widens
    over `RoadShape::taper` metres per metre of difference; per side only the kerb with no
    other carriageway arm narrows; **any node under the wedge reads the wedge's width
    there**; an obtuse continuer **grows the mouth** instead (`crates/qwe_osm/src/tapers/seams.rs::widen_mouth`).
    Drawing only.
  - **Street axis** (`map/roads/axis.rs`) — the drawn centerline of a whole street, not of
    a way: within the **curve tolerance** the street is simplified and each bend becomes
    an arc; a node shared with a third road stays exactly in place. Bridges, arches and
    paths keep the per-way Chaikin `centerline`. **The ribbon, the sidewalk band and the
    parked cars all stand on it.** Drawing only.
  - **Lane frame** (`meshing::LaneFrame`) — where a carriageway's lanes lie across its
    axis: a grid node `origin` and the bounds `low..high`, boundaries at
    `origin + k · lane width` (the one lane width of the city). **One frame for the ruts
    and the lines.** On a taper it drifts from the narrow section's to the wide one's,
    and when the parity changes the grid slides by half a lane over the taper; a
    **one-way** wedge adds its lanes at one kerb (`paint::wedge_drift`).
  - **Paint layer** (`map/roads/paint.rs`, shader `paint.wesl`) — the lane lines as
    **geometry** off the street axis, not a pattern of the asphalt shader: dashes **by
    the street's arclength** (the phase does not restart at a seam), a lane line solid
    for the last 25 m of its **approach** to a junction break, the axis of a two-way
    street of 4+ lanes as a double solid — **the axis is the border between the flows**;
    across a taper it starts on the seam way's frame and drifts over the wedge. **A line
    never ends in a hook.** `PaintLods` hides the paint past its zoom maxima without a
    rebuild; `RoadPaintStyle` is uniforms only. Detail — `roads-markings.md`.
  - **Junction paint** (`map/roads/node_paint.rs`) — where the paint layer breaks at a
    junction and what it draws there, **on its own breaks rather than the asphalt ones**.
    Overlapping junction zones form one **cluster**; the **arm edge** — where the arm's
    cross-section leaves the other roads' asphalt — is what zebras, stop lines and turn
    paths measure from; a **link** (an arm that never leaves the junction's asphalt) gets
    no rule paint; **main through** decides who keeps its lines through a cluster (ends
    there, a crossroads, a higher rank, or signals break it); on every breaking arm a
    **zebra** and a **stop line** by rule or OSM; **the plank cuts every carriageway whose
    section passes through it**; a zebra is drawn as **whole bars** only. Every output
    leaves as a typed view of its own; the fields are closed inside `node_paint`. Detail —
    `roads-junction-paint.md`.
  - **Turn paths** (`map/roads/turns.rs`) — a lane-to-lane Bézier for every allowed
    maneuver (`turn:lanes`, else the rule), with 5 m tails; drawn as **turn wear**, two
    faint ruts **like a shadow** — where ruts overlap the pixel takes the strongest, not
    their sum. The same maneuvers give the **lane arrows** (toggle `RoadStyle::arrows`).
    Detail — `roads-bridges-wear.md` (**Turn paths**).
  - **Kerb pocket** (`map/roads/pockets.rs`) — a parking bay cut into the sidewalk beside
    the carriageway, where the parked cars stand: by `parking:<side>=street_side`, or by
    rule on trunk/primary/secondary; **never along a lot's frontage**. The **parking law**
    — what a side turns out to be (`KerbParking` by the tag, `kerb_parking` by the rule)
    and which streets park at all (`parkable`) — is a fact of the city, kept with the
    OSM model (`crates/qwe_osm/src/model/roads.rs`); `pockets.rs` only lays the bays out along the
    side. One answer
    (`pockets::all_kerbsides`) for the ribbon and for `map::cars`. Detail —
    `roads-sidewalks.md` (**Kerb pockets**).
  - **Sidewalk sides** — `sidewalk=*` decides which sides carry a sidewalk band; an
    **untagged** street has none on an unpaved surface, and a residential-class street
    has them only where the surroundings average 3+ storeys (`qwe_osm_loader::parse::sidewalks::infer_sidewalks`,
    over **`Surroundings`**); any
    carriageway loses an untagged side to a **separately mapped footway** beside it.
    A side with such a footway alongside carries a **verge** (`RoadLine::verges`,
    **by place** — `verge_profile` follows a footway that drifts or turns): sidewalk tile
    under every green; a verge wider than 4 m is a **lawn** under a narrow tile strip at
    the kerb — yard grass by default, a meadow only beside a mapped lawn or park — and
    from 2 m/px (`VergeLods`) a verge wider than 5 m is not drawn at all. A corner behind
    the lawn is a **kerb pad** of tile along the kerb arc. What the pad, a crossing path
    and a footway pressed to the kerb leave of the lawn is a **lawn scrap**
    (`roads/scraps.rs`): a small piece of verge lawn enclosed by paving, tiled over in
    `road_verges`; the same question asked of **ground green** lays its scraps in
    `sidewalk_scraps` — a step's own layer (`Z_SIDEWALK`, sidewalk material), not the
    common `sidewalks`: the common layer must not carry a step's tail. The per-side
    decision is a **`SidewalkSide`** tristate on the `RoadLine`:
    `Tagged`, `Inferred`, `None`. The whole drawn composition of the verge — tile, lawn,
    yard, scraps, the corner pieces of `corners` — is collected by the road build into
    **`DrawnPieces`** (`DrawnPiece`, `PieceKind`), and the semantic index answers the
    verge zone with those pieces, not with a model band — the ones of the verge zoom
    step of the **last rebuild**: a threshold crossing toggles layer visibility without
    a rebuild, so a hit can name a wide-verge contour hidden on the far step or miss
    wide bands a zoom-in reveals. Detail — `roads-sidewalks.md`.
  - **Paired halves** (`crates/qwe_osm/src/network/pairs.rs`, `Pairs`) — a divided street as OSM
    draws it: two opposite one-way ways of one class side by side, up to `PAIR_MAX_GAP`
    between the kerbs. Found once, by `axis::street_axes`, and **aligned** there — the
    halves are set at the run's median gap from the midpoint, fading out at a run's end
    and at a foreign node — so the ribbons and the parked cars stand on the aligned axis.
    **A half has no sidewalk on its paired side.** Drawing only: `RoadLine::points` do
    not move; a half's answers are asked of `Pairs` (`beside`, `partners`, `is_paired`,
    `across_median`, `band_pieces`), the fields are closed to `network/*`.
  - **Median** (`roads/medians.rs`, one door `medians::draw`) — what lies between the
    halves: up to the **median gap** (`RoadShape::median_gap`) asphalt under both ribbons
    with a double solid, wider a lawn with a kerb and a rounded nose; a zebra across both
    halves cuts a **passage** through the lawn, not an end to it. A median a tram runs
    in is a **tram bed** (`Median::carries_tram`): each half widened by an inner lane
    without marking, the double solid between the tracks. A **tram band** is the lighter
    asphalt along a tram track under a street (`roads/tram_band.rs`); both lie along the
    **laid tracks** (`roads/tram_lay.rs`, `TramTracks`), not the OSM ones. The median
    opens only at a break of **both** halves facing each other. Detail —
    `roads-pairs-medians.md`.
  - **RailLine** — `railway=*` centerline; `RailKind: Active | Tram | Disused` *is* the
    drawing style; underground track is dropped. The rail branch of `parse_way` runs
    before `highway` and **falls through** — a way can be both street and track. A
    **rail gap** (a track broken at a street's kerbs) is stitched at parse. The
    kind/bridge pair is asked through the model's predicates, not re-derived:
    **`is_ground_track`** (non-tram, on the ground — level crossings, standing wagons)
    and its mirror **`is_track_bridge`** (non-tram on a bridge — a **track bridge** rides
    the road layer's bridge layers); a **level crossing** is found **by geometry**, not by
    tag, and laid along the street **as drawn**. Tram is `map/tram.rs` (the drawing —
    `qwe_osm::layers::tram`), drawn only while
    `TramStyle::visible`, along the laid tracks.
  - **WallLine** — `barrier=city_wall` (the kremlin), 3 m, impassable. **Drawn only where
    no fortress building stands on it** (`roads/walls.rs::Fortresses`); the navmesh still
    blocks the whole line.
  - **FenceLine** — a plot boundary: `FenceKind: Fence | Railing | Wall | Hedge`, plus
    the **default gates** the load adds. **Impassable in the navmesh with gaps**
    (`FENCE_BAND_WIDTH` is the physical thickness, not the drawn width — see **Fence
    gap** under Navigation). The parse branch falls through.
  - **WaterLine** — a *linear* watercourse; `tunnel: bool` marks a **culvert**: not
    drawn, and the only watercourse kind that does **not** block the navmesh. Drawn only
    **outside area water**; a stretch cut at **both** ends is a **water gap** — its band
    goes into the area water's union, and the ribbon layer does not draw it at all.
    Render-only; the navmesh blocks the whole channel band.
  - **TreeRow / TreeNode** — `natural=tree_row` avenues and single surveyed trees, with
    optional `spacing`/`radius` from tags.
  - **Planted trees** (`PlantedTrees`, `map/trees/planted.rs` — on **WorldMap**, not on
    `MapData`) — the three planted sources the game's planting yields
    (`standalone`, `woods`, `rows`: single surveyed trees, the forest, the
    avenues under every layout — `map/trees/planting.rs`) and the **set** the renderer
    reads (`TreeSet`), always
    composed under a known `TreeCompose` (the avenue layout plus which sources are on). A
    position and its appearance threshold are **one value** (they enter through one `push`
    and cannot drift apart). **The prefix rule**: the density slider shows the beginning of
    the set, not a filter — a step up only ever adds trees and never moves the standing ones.
- **The parse seam** (`crates/qwe_osm_loader/src/parse.rs`; the halves live in `crates/qwe_osm_loader/src/parse/elements.rs` and
  `crates/qwe_osm_loader/src/parse/finish.rs`) — reading the elements and finishing the map are
  two things, and either half is callable alone. **`read_elements`** runs the Overpass
  element loop and stops; **`finish_parse`** runs the finishing passes (the street
  sections first), **and that order is their interface** — all steps written down whole
  on that function. The **ground pockets are not among the steps** — the pass reads
  the drawn corner fans, so it is sown after `finish_parse`, by the **assembled map**'s
  door. Both halves report as values; `parse_response` prints them. Order invariants:
  mapped doors attach **before** skewed houses are squared, and `vertex_uses` is
  deliberately computed **twice** (the outlines move between its two readers). A narrow
  pass takes a **pass context** instead of `&mut MapData`; a pass that follows ten fields
  or more stays on the whole map. Detail — `parse-seam.md`.
- **The assembled map** (`map/osm/assemble.rs`) — the map as the game sees it: the parse
  **followed by the ground pockets**, and nothing else different. Two doors over one
  parse, and which one a caller takes is a rule. **`parse`** (`qwe_osm_loader::parse::parse` from the
  JSON text, `qwe_osm_loader::parse::parse_response` from a deserialized answer) returns the map
  **without** pockets and belongs to the fixtures and the parse tests; it takes the
  **window** (`GeoBounds`), not a city. **`assemble`**
  (`qwe_osm_loader::assemble`, which takes the finisher as a parameter — the game's door
  hands it the pockets) belongs to everything that draws or
  plays the map — the load thread, the offline tools, the roads gallery, the replay. A
  **fixture scene has no ground pockets**, however many roads and blocks it lays; a test
  that needs them sows them by name (`fill_ground_pockets`) or loads a city through the
  assemble door.
- **OSM contours** (`crates/qwe_osm/src/contours.rs`, the data; the overlay that draws it —
  `map/osm/contours_overlay.rs`) — the map's geometry as the element loop read it, **before
  any finishing pass**, drawn as an overlay. **The contour sits on the defect — the data;
  it does not — our processing.**
- **Raw OSM** (`model/knobs.rs::RawOsm`, `ParseKnobs::raw`; the setting row holds its Bevy
  twin `RawOsmKnobs`, `map/osm/raw_osm.rs`) — the map with our own additions
  switched off, to tell a data defect from a processing one: **`Parse`** skips every
  finishing pass but the mapped doors; **`Draw`** adds no drawing additions on top —
  it disables the whole **`DrawBuildout`** set, the enumerated draw build-outs
  (decorated roads, lot/pitch markings, parked cars, standing wagons, planted trees);
  a consumer asks `raw_osm::disables` for its own member, so the integrity of the level
  is the list's, not branch discipline. A parse input, so switching it
  **reloads the world**.
- **ParseKnobs** (`crates/qwe_osm/src/model/knobs.rs`) — the parse's inputs that are not in the Overpass
  answer: `shape` (the whole `RoadShape`, of which the parse reads the lane width),
  `navtile`, `raw`. `parse` **reads no process global**; the map keeps a snapshot
  (`MapData::knobs`) — what the world was parsed with, what the reload compares against
  (`ParseKnobs::diverged`: the lane width, the navtile and the raw level; the other four
  numbers of the shape redraw the layers and never reload the world). **A shape number
  that is not a number reads as its default, an infinite one as the edge of its scale**
  (`RoadShape` getters — `f32::clamp` passes
  NaN as is): a `nan` in `settings.toml` otherwise gave every street a NaN width and, since
  `NaN != NaN`, reloaded the world forever. The panel's slider is not dead on it either:
  the drag observer (`ui/knob.rs::on_knob_dragged`) treats a current value that is not a
  number as different from the dragged step and writes the step over it, so one drag takes
  the `nan` out of the resource. The bar never holds a non-number either: the row shows
  one at the start of its scale (`ui/slider.rs::shown_value`), the label prints the field
  as it is — `NaN m`, never `OSM` — and `retarget` moves a bar off a non-number, so after
  a reset or a BRP write the bar follows the label. The file keeps the `nan` until that
  slider is touched: a save writes the group as it stands, and TOML carries the literal.
- **Building height** (`crates/qwe_osm_loader/src/parse/tags.rs::building_height`) — metres from `height` or
  (`building:levels` + `roof:levels`) × 3 m; outside 2–600 m counts as no tag. `None` is
  normal and common (coverage varies wildly by city, logged on load).
- **Squared house** (`crates/qwe_osm_loader/src/parse/squaring.rs::square_skewed_houses`) — a small skewed-quad or skewed-L
  house is replaced at parse by a rectangle of the same centroid and area, or a
  right-angled L; not when a vertex is shared with another building, a line, or one of
  the three area layers whose **edge is drawn**. Everything downstream sees the
  straightened outline.
- **Pulled-back house** (`crates/qwe_osm_loader/src/parse/house_pull.rs::pull_houses_off_sidewalks`) — a building whose
  outline reaches into a street's **verge edge** is moved at parse, whole and with its
  doors, straight away from the street, by at most 6 m — **its row with it**, so the
  facade line stays straight; a shift that would crowd something is shortened or
  dropped. Not for churches, fortresses, shared vertices, or a street through the house.
- **Block pulled to the road** (`crates/qwe_osm_loader/src/parse/block_pull.rs::pull_areas_to_roads`) — a `landuse` block's
  edge traced along the plot line leaves bare ground against the drawn sidewalk; a
  vertex near the road's edge is pulled **under** the asphalt, **green only grows**
  (the move must lead outward from the fill), and slivers left on the verge tiles are
  then **cut out by area** (`crates/qwe_osm_loader/src/parse/verges.rs`). Render-only in effect.
- **Lot paved to its roads** (`crates/qwe_osm_loader/src/parse/lots.rs::pave_lots`) — a parking lot reaches its
  roads **as a polygon, not vertex by vertex**: lot and road bands are **closed** and
  only the pieces lying **between the lot and a road** are kept — and each kept piece
  **holds on by an edge, not by a tangent point** (the corner rounding where a drive
  enters the lot is not asphalt); buildings, greenery,
  water and fences are subtracted; **a fill thinner than `THIN_FILL_HALF_WIDTH` is
  trimmed**; last, the lot steps back an **apron** from every house. **A lot lies on no
  carriageway**: a ring that comes under a street's kerb is moved whole off the road to
  the kerb (the sidewalk may stay under it), unless it lies on the road by more than
  half its thickness — then it is a lane mapped on the road and stays. **The pass reports
  the two events apart** (`PavedLots { grown, trimmed }`). Lots are paved **across
  threads**. Detail — `parse-geometry.md`.
- **Ground pocket** (`osm/ground_pockets.rs::fill_ground_pockets`, `MapData::pockets`) — a
  scrap of bare ground **enclosed** by what is drawn that no tag describes: a **hole of
  the union** of the covers — the road bands and verges, the areas, **and the drawn
  corner fans** (`map/roads.rs::corner_paving_contours`, so a junction mouth's coverage
  follows the kerb the game actually draws) — found per tile; a hole touching a paved
  road, touching no dirt path and small enough is sown with grass — beside a block that
  block's grass, else a mapped meadow **merged into that very green**, else the yard
  grass; **in a junction mouth** (the ring touches a drawn kerb return) the block does
  not win — the corner is the verge's edge, and the verge's own colour law decides.
  **A pocket is not a block** — a verge next to it does not turn to yard grass. A
  **green apron** (`Scene::green_aprons`) asks the same question of strips that are
  never holes. Sown **after the parse**, not among its steps — the pass reads the drawn
  corner fans — and by the **assembled map**'s door alone: a fixture scene has none. The
  planting runs after it too, on the assembled map, so a wood tree avoids the green a
  pocket grows (until snapshot form 7 the planting was a parse step and saw none of it:
  110 of 359 364 wood trees across the 13 cached cities stood otherwise). Detail —
  `parse-geometry.md`.
- **Inferred storeys** (`crates/qwe_osm/src/buildings/heights.rs`) — a fact of the city: what a
  building without a `height`
  tag is drawn as: **the shape of the footprint decides**, the way an eye reads an
  aerial photo (a long thin box a panel section, a compact large one a tower, a small
  one an old low building, the rest a generic block; industrial/commercial/church
  footprints are measured in **metres of span**). The slot inside each group comes from
  the building's own **seed** — stable across rebuilds and modes. **The tag always
  wins.** Detail — `buildings-heights.md`.
- **Building use** (`crates/qwe_osm_loader/src/parse/tags.rs::building_use`) — the **drawing class** of a building,
  `BuildingUse: House | Apartments | Commercial | Retail | Industrial | Garage |
  GarageBlock | Church(Sacred) | Public | Other`, from `building=*`, then `shop=*`, then
  `amenity=*`. **`Sacred { faith, form }`** rides inside `Church`: **`Faith`** from
  `religion` + `denomination` (`Unknown` does not survive the parse —
  `qwe_osm_loader::parse::faiths::resolve_faiths` gives a part the faith of its church, anything else the
  city's majority), **`SacredForm: Nave | Tower | Dome | Annex`**. **Fortress** —
  `AreaKind::Kremlin` is told also by `building=wall` ≥ 6 m and `man_made=tower` +
  `tower:type=defensive` (Tula carries no `historic` at all). **`garages` (plural) is its
  own class** — drawn as rows of boxes (**Garage rows** below). Each class owns a
  (roof, wall) colour pair in `map/buildings/`. Detail — `parse-buildings.md`.
- **Retail box** (`BuildingUse::Retail`, `qwe_osm::model::is_big_box`) — a building that **is** a
  shop, split from `Commercial`. **Size, storeys and height decide as much as the
  class**: `is_big_box` (footprint ≥ 1200 m², ≤ 3 storeys, height ≤ 17 m) is the one
  predicate — **the storey count is what tells a mall from a box**. What it decides: the
  **height** (a trading level is 4.5 m), the **roof** (membrane, the skylight grid, the
  roof plant) and the **wall** (`WallKind::BigBox`, a cassette facade with a **brand
  band** in the building's tagged colour). A corner shop keeps a shopfront and an
  ordinary flat roof. Detail — `parse-buildings.md`, `buildings-material.md`.
- **Skylight grid** and **roof plant** (`map/buildings/clutter.rs`) — what a big box's
  roof carries and nothing else does: a **regular lattice** of skylights plus a **row**
  of air-handling units — **the deliberate exception to "a cell grid places a feature,
  it never *is* the feature"**: real skylights stand on the frame's columns, by the
  ruler.
- **House footprint** (`crates/qwe_osm/src/buildings/footprint.rs::HouseFootprint`) — a fact of the
  city, kept with the OSM model and read by the drawing layer: the **minimum-area
  bounding rectangle** of a building's outline, the one owner of "which way this
  building faces and how big it is". Computed **once per building** at the start of the
  layer build (`mesh_buildings`) and handed down ready-made to everyone who used to
  recount their own `min_area_rect` on the same vertices — the roof texture axis and the
  gable ridge, the building class (its shape branch and the deep-hull test), the balcony
  long axis, the gable rectangle, the temple `Plan`, and the heights behind
  `height_of`/`lift_of_footprint`. Only geometry that **cuts the outline itself** still
  measures its own rings: garage cut pieces, a temple's west pieces, cross-gable pieces.
  Callers outside the layer build (the car layer, tests, galleries) pass no footprint
  and the lazy path computes one on the spot.
- **Building class** (`crates/qwe_osm/src/buildings/classify.rs::classify`) — **what the building
  turned out to be**, a fact of the city decided **once per building**: one match over
  `BuildingUse` ×
  footprint × thresholds names a **`BuildingKind`** (Fortress wall/tower, Temple,
  Garage, House, Shed, Housing/DeepHull/Office by **`Shape`** — Section | Tower |
  Block | Low, BigBox, Shop, Store, Hall, Public) and computes with it the **height**
  (tag, else the kind's table), the **facade storeys** (height over the kind's tier) and
  the **pitched-cohort flag** (the private sector without a courtyard). Heights, roof
  and wall material, and roof clutter all read the class instead of re-deriving the same
  branching — which had drifted: a tagged small `Other` box taller than the low-rise
  bound took a private-sector tile gable over panel walls. **The storeys guard is the
  rule**: a small untagged box is a private house only while it stays low — the tag's
  height outranks the footprint, and roof, walls and pitched cohort agree with it. A
  hull **deeper than housing** (`DEEP_HULL_MIN`, by both the bounding-box and the
  equivalent-rectangle span) is its own class. The class, the heights and the footprint
  live with the OSM model (`crates/qwe_osm/src/buildings/`) — the drawing layer reads them, it does
  not own them. Detail — `classify.rs`,
  `buildings-heights.md`, `buildings-material.md`.
- **City context** (`map/buildings/mod.rs::CityContext`) — the layer build's shared
  inputs, computed **once per build** in `mesh_buildings` and handed to every builder:
  the **`Sanctuary`**, the **garage runs** and the **arch passages** (in flat modes the
  facade builder used to cut its own). The galleries build one house and make their own.
- **Roofing** (`map/buildings/roofs.rs::roofing`) — the *shape* of a roof,
  **inferred**, not read. The private sector is **gabled** — five **`GableForm`s**
  (gable, half-hip, gambrel, lean-to, cross gable), a dormer, the **hip** now the rare
  case; everything else is **flat**. A **tent** is assigned, never chosen: a church and
  a fortress take their **`LandmarkRoof`** by faith and kind. **`RoofShape`** is the same
  kinds as an *input* — only `roof_gallery` asks for one, and a refusal there stays a
  refusal. **`shape_facts`** hands out the numbers the choice is made from. **One roof
  assembly for both modes** (`layers/roofing.rs::push_roofing`): the flat modes call it without
  the lean — no lifted ridge, no frontons, no dormers. Detail —
  `buildings-heights.md`, `buildings-landmarks.md`.
- **Roof material** (`map/buildings/material.rs`; the kinds and per-class tables in
  `material/kinds.rs`, the classification in `crates/qwe_osm/src/buildings/classify.rs`) —
  what a roof is *covered with*:
  `RoofKind`, picked deterministically from the **building class** and a **seed hashed
  from the building's first vertex**. The colour comes from the material's
  own palette — **the per-use roof and wall colours are gone**: a wall is picked the
  same way (**`WallKind`**, its own ten-slot table per class, plus `GarageDoors` by
  geometry and `Sacred` for a church). Texture from **`RoofMaterial`** (shader
  `roof.wesl`) reading the **`Roof` attribute** — **one code dictionary for all of it**
  (`0` no texture, roofings, garage runs, wall claddings, a door leaf). **Roof age** is
  the second thing the seed carries (patch count, water, fading) — **a wall has no age**
  (it returns before the common roof pass). **A wall's coordinates are the wall's own**
  (`meshing::WallFrame`): the vertex carries its **panel and storey in whole cells**, so
  edges never cut a panel and corner seams meet — the shader takes `fract` and needs no
  metres. The cladding decides the seams, the **openings** and whether there are
  **balconies**; **who gets balconies is decided on the CPU** and rides the seed's value
  (`WallFrame::marked`). **A door is not drawn by the shader's dice: it comes as
  geometry, from the data** — a patch plus the leaf (`layers/walls.rs::push_doors`); **an arch
  gets the same patch**. Above the last storey the wall keeps a **cornice** of plain
  cells. **A roof is darker than the walls under it, deliberately.** Detail —
  `buildings-material.md`.
- **Crown** (`map/buildings/temples.rs`) — what stands **above a church's roof** (cupolas
  on drums, a bell tower — **tiers** — a spire, a dome, minarets). **A standalone bell
  tower is boxless** — the whole building is that crown from the ground. Colours come
  from the tags first, the church's seed otherwise. **A crown stands on its church,
  whole** — the tower takes the church's own west projection, a cupola sits on the roof's
  platform, not the outline. **`Sanctuary`** is the city's churches assembled; a raised
  part is **boxless** too. **Crowns are laid after every building of the layer**, not per
  house. A fortress wall carries **merlons**. A **balcony** is a stack of bands laid out
  by the **period of a section**, not per column; **a window is the only thing here that
  replaces the surface colour**. Detail — `buildings-landmarks.md`, `buildings-material.md`.
- **Garage rows** (`map/buildings/garages.rs`) — a cooperative drawn as **rows of
  boxes**. Outlines within 2 m are stitched into a **run**; **every member takes one
  shared seed** — but **the geometry belongs to the piece, not the run** (`GarageRect`):
  each outline is **cut into near-rectangular pieces** at a reflex vertex, and the axis,
  the cell grid and the roof are each piece's own. A piece that reads as a garage is a
  **ribbon** (`RoofKind::GarageRow`, a seam on every bay boundary) or a **cooperative**
  (`GarageBlock`, bay seams plus a darkened aisle per row boundary — shading, not a
  hole). **The wall of a run says the same from the side** (`WallKind::GarageDoors`): a
  **gate in every cell**, only on the walls running along the piece's axis. **The grid
  is the piece's own, in whole cells, rounded down** — the remainder spread evenly over
  all the bays. Detail — `buildings-garages.md`.
- **Roof shadows** (`map/buildings/shadows.rs::roof_shadow_builder`) — the layer that
  carries each building its **taller neighbours' shadow sweeps clipped to its own
  footprint** (merged, not stacked), sitting **over** the building layers the ground
  shadow sits under. **A pitched roof takes none**; a neighbour casts only if it is 3 m
  taller; the drawn bodies of the neighbours are subtracted. Detail — `buildings-heights.md`.
- **Roof clutter** (`map/buildings/clutter.rs`; the placement engine in
  `clutter/placement.rs`) — what stands *on* the roof, each item a
  small oblique box with its own **opaque** shadow, placed by the building's seed, every
  candidate rejected unless all four corners fall inside the footprint **and the place is
  free**. Which items follow the **material**, not the use. **The clutter is the only
  thing zoom changes about buildings** — a negative material slot collapsed in the
  vertex stage, no rebuild.
- **Lean** (`qwe_osm::lean`, `Lean` — a rule of the crate; `map/buildings` re-exports it) — which way the *top* of a building is
  displaced: **one oblique skew for every building**, which is what a **satellite**
  frame looks like. It carries the **base key of the draw order** (the far end written
  first); who covers whom is decided **pair by pair** (`order.rs::draw_order`), and once
  more **inside** a house (`wall_order`). **The sun is independent of it** — the lean is
  the camera, the shadow is the light. Detail — `buildings-heights.md`.
- **Sun** (`map/sun.rs` for the knobs, `qwe_osm::sun` for the light itself) — one light for
  the whole map, as **two knobs**:
  **azimuth** (default 300°) and **elevation** (default 59°, the summer noon of Tula's
  latitude), from which **`shadow_length_scale()` = cot(elevation)** and **`sun_stretch()`**
  — what every length calibrated at 59° is multiplied by. **It is read through a process
  global**, not a `Res` (the readers are pure functions deep inside mesh building); what
  the global holds is the ready shadow vector and cotangent, not the angles. **In the app
  only `apply_sun` writes it** — once in `Startup` after `seed_sun`, then every frame in
  `PreUpdate`; everywhere else a reader takes **`SunOnMap`** as a resource.
- **`SunOnMap`** — the sun the map is *built* with, as against `SunStyle`, the sun on the
  slider. `settle_sun` moves one into the other after 0.35 s of quiet, and it is
  `SunOnMap` that both the global and every rebuild follow — one division of the slider
  would otherwise cost a full building rebuild with its shadow union per step.
- **Soft shadow** (`map/buildings/shadows.rs::shadow_builder`) — every contour of the
  shadow union carries a **penumbra band fading to zero alpha**, **tapered per vertex by
  `penumbra()`**: a shadow meets its own building hard and blurs with distance — the
  contact edge gets no band at all. What goes into the union is still the silhouette
  sweeps, **built once per layer build** (`ShadowSweeps`) and handed to both shadow
  layers. Both carry **`BuildingShadowTag`**, not `BuildingLayerTag` — they rebuild only
  when the height mode or the sun changes.
- **Map seed** (`crates/qwe_osm/src/seed.rs`) — one Park–Miller LCG (`Lcg`) and one point hash
  (`seed_from_point`) shared by everything the map *layers* scatter. **The seed is the
  object's own reference point** — its first vertex — never its index in the extract, so
  a zoom rebuild, a height-mode switch and a restart move nothing. **The one exception
  is the crown pool**: a tree's variant is `index % variants` over the planted set keyed
  by the pool's global seed (`crown.rs::variant_rng`), not a point — planting is
  deterministic, so the assignment survives the same rebuilds; a fresh extract re-plants
  anyway. The parse stage keeps
  its own point-seeded `lcg_seeded_by` (same module, a different LCG; rewiring it onto
  `Lcg` would move every door and every tree).
- **Arclength walk** (`crates/qwe_osm/src/along.rs`) — `arclengths` + `place_on_path`, the one walk along
  a polyline's **whole** length, shared by every layer that places objects along linear
  geometry; the defect it exists against is a per-link walk that drops short links and
  resets at every vertex. **Both edges of `[0, total]` are inside.** `densify` lives
  beside it — original vertices kept exactly; the pair alignment keeps its own copy whose
  arclengths come off the OSM links.
- **Shape vocabulary** (`crates/qwe_osm/src/shapes.rs`) — the one dialect of `i_overlay` on the map:
  `Contour` / `Shape`, `ARC`, `RING_EPSILON` with `is_ring`, `oriented` / `area_contours`
  (the CCW-outer, CW-hole winding NonZero needs), the area helpers and `stroke` — points
  only, no meshing in it; `push_shape`, which lays a `Shape` into a `MeshBuilder`, is the
  meshing's (`qwe_osm::meshing`). **`stroke` takes «closed ring» as an argument**: a road ring
  is stroked closed, the parse strokes its road pieces open whatever shape they come out.
- **Entrances** — real `entrance=*` nodes attach by exact vertex lookup; coverage is
  thin, so `crates/qwe_osm/src/entrances/` **generates** doors for the rest. **How a building is
  doored is a property of the building** (`DoorPitch`): a dwelling by its **length** at a
  measured pitch, a **retail box** by its **perimeter** with wide floors — entrance
  groups; walls a neighbour stands against get none, **a door never stands in an arch**,
  and the result is deterministic per building. **Real doors are never moved** (an arch
  door is the one dropped) **and a half-mapped building is topped up**. A **section's
  подъезд is through** — the courtyard half added as its own `entrances` element, the
  cohort count unchanged. Detail — `entrances.md`.
- **Trees** (`src/map/trees/planting.rs` — the game's, run as its own lane of the load
  thread) — planted **only inside Wood polygons** plus
  standalone trees and avenues; deterministic LCGs seeded by geometry. **Planting runs
  once at the density ceiling**; the slider shows a monotone **prefix**. **Crown
  geometry** is all in `CrownParams` (`map/trees/crown.rs`); **the city is drawn with
  `CrownParams::default()`**, whose seed picks the **crown set**. **The crown is coloured
  by a material of its own** (`CrownMaterial`, shader `crown.wesl`). **Crown detail
  follows the zoom step**: near, an entity per tree; far, light fills **merged into
  chunks** — and **the trees are built once for every zoom step**, split by density band,
  a crossing flipping `Visibility` only. The near step's crown entities are **streamed**
  (`CrownStream`). Detail — `trees.md`, `tree-algo.md`.
- **Pitches** (`map/pitch.rs`) — sports and children's grounds, **over every road ribbon**
  and parking, under water: OSM runs yard footways across a field, and on a photo the
  field is whole. `PitchKind` decides the surface colour; **only `Soccer` and `Hard` get
  markings**, and only when the outline fills its `min_area_rect` frame.
- **Parking lots** (`map/parking.rs`) — an `AreaKind::Parking` area is asphalt (**over
  every road ribbon and sidewalk**, under pitches and water) with its **stalls drawn on
  it** in flat paint. `stalls_beside` lays them out under one law: **a car has to be able
  to drive to every stall.** Where the lot is driven OSM draws — **`service=parking_aisle`**,
  the only thing the layout reads out of the road network; stalls go **by the pocket
  between neighbouring aisles**, the stall's **depth is a field, not a constant**. A lot
  with no aisle gets an **invented** layout: rows along the **longest side of the
  outline**, `row — aisle — pair` across and `ROW_BLOCK` cross drives along. Three rules
  decide **which stalls exist at all**: a run of at least two, asphalt in front of the
  nose (**reachable**), and — on an aisle-driven row — clearance to the outline. **The
  markings and the cars read the same `ParkingLayout`** — computed once per world load,
  not per rebuild. **The lot's asphalt is the road's** (`PARKING_COLOR` *is*
  `roads::ROAD_COLOR`, same `SurfaceKind::Street`), so the lot has **no rim**; its
  outline clips every ribbon exactly. A lot under `MIN_AREA` gets no markings.
  Detail — `parking-layout.md`.
  **Big lot** (`LotKind::Ground`, ≥ 8000 m² paved) — the one kind that does **not** hide
  every road on it: a **through road** is shown by its **kerb** alone — **a polygon, not
  ribbons** (`roads/lots.rs`) — and a paved **median** gets its double solid again in
  `lot_lines`. **No stall stands under a through road or its kerb.** Detail —
  `parking-big-lot.md`.
  **Gore** (`roads/gores.rs`) — the splitter island at a roundabout: the wedge between
  entry, exit and ring is **asphalt with diagonal hatching**, not a triangle of sidewalk.
  A property of the network at every ring: a wedge counts only if it touches **two
  arms**, an arm closing only over its **fan**; the whole wedge is asphalt, the wedge
  without its thin tips is what gets hatched — the outline is an **area**, never a strip
  along the contour, so it cannot overlap itself. A **mouth** is the same island where no
  ring is; a **splitter** — the same island **by rule** on a two-way approach that leaves
  the ring along its ray; a **fork gore** — the same hatching ahead of the nose of a
  sharp fork away from a ring. **Closedness of a way is read off the raw OSM points,
  never off the drawn path** — a style knob must not decide whether a way is a ring.
  Detail — `parking-big-lot.md`, `roads-merges.md`.
- **Asphalt wear** (`surface.wesl`, `SurfaceParams::wear`) — an asphalt road on a photo
  is never one tone. **Wheel ruts in the lane frame**, so they follow the lane and not
  the compass, **zero-mean**; **kerb dirt was removed**; **repair patches were tried here
  and removed** — a per-cell fill is a chequerboard aligned to the compass; **don't
  reintroduce one**. The ruts **fade out in a junction gap**. Wear rides the **lane
  frame**: every carriageway gets one, whatever `RoadStyle.markings` says; the amplitude
  is its own knob. Detail — `roads-bridges-wear.md` (**Asphalt wear**).
- **Industry** (drawn by `qwe_osm::layers::industry`, placed in the world by the game's
  adapter `map/industry.rs`) — what gives an industrial belt away from the air:
  **round spots and their shadows** (`MapData::structures`, cylinders — shadow as a
  **sweep**, the visible wall the **near** half, the top with a darker rim; a structure
  whose centre is not a number is not drawn at all — its wall and rim are plain quads) and the
  overhead **pipelines** (`MapData::pipes`) — **only an explicitly above-ground pipeline
  is kept** (the inverse of the rail and waterway rule: an untagged pipeline is buried).
  Neither touches the navmesh. **`IndustryStyle::visible` is the whole style surface, off
  by default** — a toggle rebuilds this layer and nothing else.
- **Standing wagons** (`map/wagons.rs`) — wagons go **only on service track** (from
  `service=siding|yard|spur`), never on the running line; density follows the place — a
  station is a **fan** of neighbouring tracks and each rake takes the share that width
  gives. They stand in **rakes** with empty stretches between, stepped along the **whole
  track's arclength**. Decoration only, **no style knobs** — the layer comes off by zoom
  alone.
- **Fences** (drawn by `qwe_osm::layers::fences`, put in the world by `map/fences.rs`) —
  `barrier=fence|wall|retaining_wall|hedge` as a line and,
  more to the point, **its shadow** — in a private-house district the grid of plot
  boundaries is the texture of the whole district. The shadow is a **sweep**, and the
  sweeps of all fences are **unioned** (translucent shadows must not stack). **A gap is
  drawn as a gap** — the line and the shadow are laid from `qwe_osm::fences::fence_pieces`, the
  fence minus the same gap discs the navmesh opens, **and minus what a bridge deck
  covers** (`qwe_osm::fences::BridgeDecks`) — the one place the drawn fence and the blocking
  one part. The drawn width **grows as you zoom out** (`FENCE_LODS`); the layer
  disappears past 0.9 m/px. A step build is **seconds on a big city** (the shadow union
  over ten thousand pieces), so a threshold crossing builds the new step in a background
  task and swaps it in atomically — the old layer stays on screen until the new one
  lands (`fences::FenceBuild`); only the world-entry build runs inline, under the
  loader. A task thrown away — by a newer crossing or by the next world's entry — loses its
  **result**, not its build: the build has no `await`, so it runs to the end on its pool thread
  (fanning out over all cores in the shadow stages) and is dropped silently, since only the swap
  prints the report. Detail — `layers.md`.
- **Bridge shadow** (`map/roads/bridges.rs`, `Z_BRIDGE_SHADOW` 2.05) — a bridge deck
  throws the same shadow every other object does, drawn under the bridge and over
  whatever it crosses — except what the z ladder draws above bridges. The invariants,
  all in `map/roads/bridges.rs`: **a bridge is a chain of ways, not one way** (what is
  glued is the *arithmetic* — the span and the distance to a free end — never the
  geometry); **height follows the span**; **a span under 35 m casts only over a gap**
  (water or rail, never a road); **the offset tapers to zero at the free ends** and is
  clamped by the span left ahead; **the band's cross-section stands across the deck, not
  across the offset path**; the band is 1 m wider than the deck; **the edge is soft**;
  **the cores of all bridges are unioned**, the penumbra laid per bridge before the
  union. Detail — `roads-bridges-wear.md` (**Bridge layers**).
- **Parked cars** (`map/cars/`) — a row of cars along every **carriageway** (the same
  `is_carriageway` that decides sidewalks and markings), minus bridges and roundabouts.
  The pitch is walked along the **whole street's arclength**; the row **breaks where the
  kerb pockets do** (`pockets::row_breaks`) and under a bridge deck. A **one-way**
  carriageway gets a single row on the driving side (`oneway=-1` is normalized at parse
  by reversing the way); **every car faces the traffic of its own kerb**. Cars also
  **fill the lots** — occupancy **falls with the lot's size**. **Yard rows** are the one
  place cars stand along a `service` drive, only among multi-storey housing, every body
  **probed**. **How densely either parks is decided by the surroundings**: the reading —
  the area-weighted mean height within 120 m — is the crate's **`Surroundings`**
  (`crates/qwe_osm/src/surroundings.rs`, the built-up area around a point; the same reading
  decides whether an untagged street gets sidewalks, `qwe_osm_loader::parse::sidewalks::infer_sidewalks`), and
  the factor over it is the car layer's own (`cars/surroundings.rs` — a car is a game object,
  not a map property); it multiplies both shares. **A car is not a
  rectangle** (`cars/body.rs`): a rounded silhouette with a cabin, by **body type**; each
  casts its own swept shadow, **not unioned** with neighbours'. **Decoration only** — in
  no navmesh and no simulation, deliberately. One merged mesh, a zoom bucket dropping
  **detail** before the layer. Detail — `parking-parked-cars.md`.
- **The shadow rules** (`crates/qwe_osm/src/shadow.rs`) — seven layers cast a shadow (buildings, fences,
  cars, wagons, industry, bridges, roof clutter) and three things are common to all of
  them. **`length(height)`** is where `shadow_length_scale()` lives; **`offset(height)`**
  is that length as a vector — **the shadow starts under the object** and flows out from
  under it; **`penumbra(direction)`** is the soft-edge share — zero where the shadow meets
  what casts it, full at the far end. **`push_union`** unions the sweeps (NonZero, so a
  translucent layer never doubles on itself) and lays the tapered band. **The crowns are
  the eighth caster and stay outside it** — a crown's shadow length is a drawn length of
  its own. **The light stays a process global** on purpose: it is what lets one build run
  on the load thread, in a test and in the offline bench.
- **The uniform grid** (`crates/qwe_osm/src/grid.rs::Grid<T>`) — the one spatial index of the map.
  **The cell size belongs to the grid** (`Grid::new(size)`); `insert` puts the value in
  **every cell its box touches**, which is what makes a one-cell `at(point)` complete
  rather than approximate. A box that is not of this world — non-finite, inverted, or past
  `MAX_INSERT_CELLS` cells — is refused with an `error!`. A length walked along a line is
  bounded the same way: `along::steps` (at least one), `along::ceil_count` (zero is a
  legitimate count) and `along::floor_count` (whole steps only) in
  `crates/qwe_osm/src/along.rs` are the only step counts, all capped at
  `MAX_SAMPLE_STEPS`, so an endless edge costs a million iterations, not the load. A cursor
  loop over a link's length is a step count too: `MeshBuilder::push_dashes` and `push_ticks`
  (`crates/qwe_osm/src/meshing/paint.rs`) bound `while remaining > left` with
  `along::steps(link, the smaller interval)`, which is never below the loop's real count.
  A count
  that is not a length — trees asked by one wood, lane lines across a body, a merge ramp's
  vertices — is capped by its owner (`trees/planting.rs`, `roads/paint/painter.rs`,
  `roads/paint.rs`), and a floor that comes after a ceiling is bounded by neither —
  `entrances::plan_sections` is applied after the cohort's `max` on purpose, so it refuses a
  plan that is not a number or is past `MAX_PLAN_AREA`; `place_along` needs no door of its
  own (a facade without a direction is skipped, its slots are bounded by `wanted`). The
  primitives refuse a link whose length is not finite themselves:
  `along::densify` and `along::cut` end the line at the link's start, `along::nearest_on_path`
  skips the link (its closest point would be NaN), and `along::up_to_endless` is the slice
  for the sites that draw from raw points (`roads/walls.rs::bare_runs`,
  `roads/verges.rs::push_verges`, `parse/verges.rs::verge_rings`,
  `parse/verges.rs::footway_probes` — its cursor loop `while at < total` reads the length,
  `merges/mouths.rs::shift_half`, `tram_lay.rs::lay`, `roads/paint/painter.rs::paint`,
  `roads/corners/gather.rs::road_arms` — its path and the raw axis length together, as
  `roads/verges.rs`, `cars/street.rs::park_along`, `cars/yard.rs::park_drive`,
  `wagons.rs::stand_along` — and the fan `Fan::new`, `osm/ground_pockets.rs::Scene::of` — its
  street links and the road covers of `road_covers`, `roads/merges.rs::along_path` and the
  fallback point of `::partner_left`, `roads/node_paint.rs::Walk::new`,
  `network/pairs/align.rs::densify` — its own copy — and the stitch grid of
  `network::stitches`); the road following a moved node (`Pairs::follow_moved_nodes`) ends
  its walk where the length stops being a number, and the ring webs (`roads/rings.rs::webs_along`)
  cut the approach; the ribbon itself cuts its axis (`crates/qwe_osm/src/meshing/ribbon.rs::push_ribbon_shaped`,
  which is where the ribbons of the raw-roads style, `roads/ruts.rs`, `osm/contours_overlay.rs`
  and the rings of `roads/rings.rs` are closed — a cut ring is no longer closed; what is laid
  as plain quads guards itself — the contour overlay's vertex **squares** skip a vertex that
  is not a number, and an industry structure with such a centre is not drawn at all
  (`qwe_osm::layers::industry::mesh_industry`: its shadow and top would be refused by the
  earcut door, its wall and rim would carry the non-number); the stroke of a raw
  axis is cut by the dictionary itself — `qwe_osm::shapes::stroke` ends the line at such a
  link, which is where the inspector's outline of a way, the kerbs of the big lots, the
  gores' network strokes, the tram bands and the lot pieces of the parse are closed — and a
  loop with such a link is no ring (`network::rings::figure`), so no island is outlined over
  a broken loop; a walk
  `while step <= total` over such an axis never ends —
  `place_on_path` answers every finite `at` — so the axis is cut before its length is
  taken (the parked rows, the corner arms, the lane lines, the wagon rakes, the node
  paint's `Walk`); `roads/medians.rs::densified` ends
  the lawn there, an axis with such a link has no frontage
  (`roads/pockets.rs::frontage`), and a parking lot with a vertex that is not a number
  gets no layout (`parking.rs::ParkingLayout::new` — `aisles::lanes_of` walks to the
  lot's bound, and an infinite bound never ends); `try_normalize` before the count is
  the door in `tram_bands`, `parallel_rows` and `merlons`. `MeshBuilder::push_convex` skips a
  contour with a non-finite vertex like the earcut door, and `Surroundings::new` indexes no
  house whose centre or area is not finite. **A query frame has no door in the grid**:
  `near_each` walks the whole `i32` range on an infinite corner, so the frame is cut at its
  source — `geometry::finite_bounds` beside `ring_bounds` answers `None` for a ring with a
  vertex that is not a number (house pulling, roof shadows, `scraps::near_lawn`, the lawn
  and green rings of the scrap search — `roads/scraps.rs::find`, `::find_green`, the `taken`
  rings of the mouths — `roads/gores/mouths.rs`), the bounds
  of a drawn axis are taken from the cut axis (`roads/tram_band.rs`, `roads/tram_lay.rs`), a
  link frame skips the endless link (`roads/node_paint/zebras.rs::breaks_across_zebras`,
  `layers/rail.rs::mesh_level_crossings`), and a point frame refuses a point that is not a
  number (`roads/gores.rs::at_ring`). Only a **bounds frame** can wait — one corner finite,
  the other not; a frame of one point (`point ± reach`, the reach finite) cannot, whatever
  the point is: an infinite component saturates both corners to the same cell and a `NaN`
  one puts both in cell (0, 0), so it answers "nothing near" or asks the world origin —
  which is why the arrow setbacks (`roads/paint/painter.rs`), the signs of a cluster
  (`node_paint/cluster.rs`), the ends of a zebra (`node_paint/zebras.rs`) and the tram
  partner search (`tram_lay.rs::on_bed`) carry no door. `near` is **sorted and deduped** —
  an invariant, not a
  convenience: `HashMap` iteration order must not reach the geometry. `near_each` is the
  raw form; `pairs()` the candidate enumeration; `cell_of` the escape hatch for the one
  ring-walking caller. **`FrameGrid` is the packed twin for a one-shot build** — all
  boxes known up front, the same cells laid out contiguously over their common frame
  (count, then scatter: no hash, no per-cell allocation); `for_each_pair` is its raw
  pair enumeration in a fixed order, and a frame past `MAX_FRAME_CELLS` keeps the hash
  cells. Its callers are two union-finds whose root is the smaller index — the shadow
  cluster search and the junction paint's cluster grouping (`map/roads/node_paint.rs::clusters`) —
  which is why raw, repeated pairs are enough for them. **`spatial.rs` is a different animal** and stays outside; so does
  the planting's `Occupied` grid (`map/trees/planting/index.rs`), on the opposite convention.
- **Footprint bands** (`map/footprint.rs`; the fence-gap machinery and the bridge-deck cut
  are the crate's, `crates/qwe_osm/src/fences.rs`, read here through its re-exports) — the
  strips linear geometry occupies on the
  ground, as **(centerline, width)** values — the width policy (`casing_width`,
  `bridge_curb_width`, `RoadLine::curb_width`) is the road model's, `crates/qwe_osm/src/model/roads.rs`;
  what a band means on
  the ground — blocking or carving — the consumer's fill order decides, the band itself
  carries no role. One
  construction, three consumers: the grid fill rasterizes, the mesh build outlines, the
  renderer draws its own smoothed copy. **A drawn band and a blocking band match by
  construction, not by discipline.**
- **Merged meshes** — one merged mesh per layer, then **chunked by what it is made of**:
  earcut triangulation, per-vertex colors over the flat `ColorMaterial` or the
  **surface** / **roof** materials; a polygon with a non-finite vertex is skipped and
  counted like a degenerate one (earcutr unwraps a `None` on a ring whose every x is
  non-finite and otherwise emits NaN triangles or an `Err`; the ribbon ends at the
  start of such a link — `push_ribbon_shaped` cuts its axis, so does the taper
  `push_taper_sided`; an inset band (`push_inset_band*`) is not laid on a ring with
  a non-finite vertex, its fill was already skipped, and
  `qwe_osm::shapes::area_contours` gives such an area no contour either — every
  `i_overlay` entry panics in any build on a non-finite coordinate — and on a finite one past
  the adapter's world, `|x| <= 2^60` m (i_float 5.0), while inside it the figure is scaled into
  29 bits, which costs precision and not a panic; a paint strip has no door
  of its own, its callers' lines are cut or built finite; **no stroke checks its width** — an
  infinite one panics the stroke (`Invalid offset bounds`), a NaN draws nothing, so a width is
  made finite where it is born, never where it is spent; a ribbon needs no door of its own — under a
  width that is not a number its merge keeps the first point of the axis alone, and it lays
  nothing, uncounted). Opaque layers (`LayerMesh::into_chunks`, cell
  `MAP_CHUNK` 1000 m) are cut into map-cell chunks so frustum culling works — a whole
  city is no longer one draw call and one AABB. Translucent shadow sweeps (`Blend` —
  the union would double where a cut crosses), **paint** and **crown** layers stay one
  mesh each. The building **extrusion** is chunked whole buildings per cell, with a z
  band across the chunks (`BUILDING_CHUNK_Z_BAND`) so the painter's order between cells
  survives. Trees are individual entities on the near zoom step only; their far crowns
  and all their shadows are merged meshes cut by density band and 1 km chunk.
- **The layer seam** — building a layer and putting it in the world are two things, and
  the line between them is `map/surface.rs`. A converted module offers **one pure
  function**, `mesh_<layer>(data, style) -> (Vec<LayerMesh>, Report)`: no `Commands`, no
  `Assets`, so the game, a test and the offline bench all call one and the same function.
  **`LayerMesh`** is one type for every layer of the map; **`MaterialSpec`** **names** the
  material instead of carrying a `Handle` — the only thing that would have dragged Bevy
  into the build. Every spawned layer entity carries the **`MapLayer`** marker — what
  `brp layers` / `hide` / `probe` select by. The rebuild half of the seam is
  **`surface::swap_layers`** — despawn by query filter, spawn through `spawn_layers`,
  one call for every `rebuild_*` and overlay; the mesh call and its report stay with
  the caller. Two modules return more than a
  `Vec<LayerMesh>`: **`buildings`** (shadows carry their own tag) and **`trees`** (a
  scatter, not a merged mesh, on the near step). **A zoom cutoff and a visibility toggle
  belong in the build, not in the system**: **"not drawn" is a state of the report, never
  a zero in a counter.** **When a layer rebuilds is the layer's own business** —
  `rebuilds_on()` beside its `rebuild_*`; **one condition, one registration** (two copies
  in one schedule can both fire and spawn the layer twice — conditions are summed with
  `or_else`). Detail — `layer-seam.md`.
  **Ribbon** (`push_ribbon`) — constant-width band along a polyline with join/cap knobs;
  **a closed way is drawn as a closed ribbon** (`RibbonShape::closed`, taken from the
  path itself): a ring has no ends, so no caps. **Junction geometry is not computed as a
  union** — ribbons overlap in one opaque layer, an arm ending in a junction ends
  **square** on the node, and the kerb returns and outer corners fill the rest; **keep
  the road layer opaque, and its colour a function of world position only**. What *is*
  computed are **junction nodes** — a node shared by two or more carriageways, found by
  coordinate match on a 5 cm grid; they feed the markings.
  - **Drawn** (`map/roads/drawn.rs`) — the **prepared roads**: the map's roads as they
    are drawn, their shared nodes and street axes, stitches, tapers and merges, built
    once per `mesh_roads`; the fields are closed, consumers ask. The OSM roads stay
    beside it in `MapData`.
  - **Axis** (`Drawn::axis(i, Axis)`) — **which of a road's axes a consumer takes**,
    named in the type: `Nodal` (after smoothing, before stitches; ends are OSM points) or
    `Ribbon` (with the stitches). The OSM points are the third axis and stay on
    `RoadLine::points`.
  - **Pinned nodes** — Chaikin smoothing never cuts a shared node; the street axis pins
    only nodes shared with another **carriageway**.
  - **Kerb return** (`map/roads/corners.rs`) — the rounded corner between two arms of a
    shared node of **one class**, pushed into that class's fill layer **before** any
    ribbon. The radius goes by the **minor class of the pair**, scaled by
    `RoadShape::corner_radius`. **The sidewalk turns with it** — the same wedge on the
    band edges, on an arc of the **same centre**, the radius smaller by exactly the
    sidewalk width. A corner on curved edges is a **bend**; two arms 155°–178° apart at
    different widths get the **wide kerb's wedge** instead. All of it comes out as one
    `KerbReturns` value **laid by the module itself** (`KerbReturns::lay`) — **the layer
    order is `corners`' invariant**, and the fields are closed inside the module. Detail —
    `roads-corners.md`.
  - **Nose** (`corners.rs::nose`) — the rounded tip of the island between two arms of a
    **sharp fork**: an arc of a small radius where the two edges have parted by two
    radii, found by walking the arms' **axes**.
  - **Junction** (for the drawn asphalt) — a node's class group of three arms or more,
    or two meeting at an angle: an arm that **ends** there ends **square** on the node,
    unless it is a path arm whose cut no corner piece would cover; between two neighbour
    arms more than 180° apart the **outer corner** is a fan from the node.
  - **Merge** (`map/roads/merges.rs`) — a node where both halves of one pair end on a
    two-way way of their `Highway`. It is **not a junction** — no square ends, no
    corners — and each half's outer kerb runs into the continuation's kerb over a **merge
    wedge**. The paint runs through a **pure** merge; a merge **at a crossing** is drawn
    as the **pair up to the crossing** instead (`merges/mouths.rs::split_mouths`). A
    **Y-fork** is a merge too when its node is pure. Detail — `roads-merges.md`.
  - **Stitch** — a straight render-only segment appended to a **loose end** up to the
    centreline of the nearest road ahead, when that road's drawn edge is at most
    `STITCH_MAX_GAP` away and the segment crosses no building or water. A street is
    carried only by a street; a footway is carried by anything.
  - **Driveway crossing** — a footway way under 20 m both of whose ends are **ends of
    streets**: drawn as asphalt at the narrower drive's width. A crosswalk is not one.
- **Surface material** (`map/surface.rs`, shader `surface.wesl`) — the ground, the area
  layers, water and the road fills are drawn by **`SurfaceMaterial`**: the vertex colour
  stays the base, the shader multiplies in procedural noise **by world position** —
  identical in any two overlapping ribbons. **Every octave fades by pixel size**, so
  nothing shimmers — that rule lives in **`assets/shaders/noise.wesl`** and is imported
  by all four map shaders (surface, roof, crown, paint). One material per **`SurfaceKind`**; **`SurfaceStyle::texture`**
  scales amplitudes and retunes uniforms without rebuilding. A mesh for it is built with
  **`MeshBuilder::with_surface_coords`** — the **`Ribbon` attribute** in metres, zeros on
  polygons.
- **Rims** (`map/spawn.rs::push_area`) — every area polygon carries a gradient band along
  its contour, holes included. **Width is clamped to 0.6 × area / perimeter**, so a thin
  median strip never bleeds its rim onto the road.
- **Shoal** (`qwe_osm::layers::water::mesh_water_areas`) — water has **no rim**: its lighter shore
  is a **distance field to the nearest bank**, over all water polygons **unioned** first.
  A **waterway ribbon** carries the same field on its edges from the shader.
- **Sidewalk profile** (`crates/qwe_osm/src/model/roads.rs`, `RoadLine::sidewalk()`) — one answer to "what
  sidewalk does this road have" for the parse and the renderer: the sides (the
  **`SidewalkSide`** tristate) and the **band by class**. **Derived from the current
  `width`, never stored** (the renderer's clones change the width). Three edges come off
  it, three on purpose: the **mapped edge** (blocks and lots pulled to it), the **verge
  edge** (houses pushed off it) and the **kerb edge** (a lot's stalls clear of it).
- **Sidewalks & markings** (`map/roads.rs`) — a **carriageway** (by class, never by
  width) is asphalt grey and gets a light **sidewalk band** at `Z_SIDEWALK` — under the
  street ribbon, **over the alley one**; **never a bridge deck**, which has its curb
  instead. Lane lines are the **Paint layer** above; where they stop is **Junction
  paint**. **Junctions** (`junctions::Junctions`) owns the marking breaks, the junction
  paint and the kerb row's breaks in one value — **the five sets of breaks a road
  carries, none merged into another; each consumer takes its own set as a type of its
  own**, so a swap is a compile error: the **base**, the **asphalt**, the paint **cut**
  and **solid**, and the **row** (`pockets::RowBreaks`). Wider fills are pushed after
  narrower ones, and a junction's **leading road** after all of its arms.
- **Style resources** — each is BRP-writable, persisted, and a change rebuilds only its
  own layers from the unchanged `MapData`: **RoadStyle**, the road shape — its data is
  **RoadShape** (the OSM model's, `crates/qwe_osm/src/model/roads.rs`: the five numbers, their ranges
  beside it, clamped on read), its sliders are **RoadShapeKnobs** (`map/roads/shape.rs`,
  the settings resource that turns into the data by `From`); the map follows
  **RoadShapeOnMap**, the settled copy of the sliders that
  settles 0.35 s after the last slider step — from the first Playing frame on: the copy is
  seeded in `Startup`, after the first `OnEnter(Loading)`, so the cold-entry road layers keep the
  default shape until a retune (the settings paragraph says it in full); **a settled new lane width is a world
  reload** — the parse reads it). **Any smoothing works on a *copy*** — `RoadLine::points`
  are load-bearing for navmesh, arches, planting and entrances. Then
  **BuildingHeightMode**, **TreeStyle**, **TreeRowStyle**, **ConiferNoiseStyle**,
  **SurfaceStyle** and **RoofStyle** (the last two: uniforms only, no rebuild).
  **`CrownParams` is deliberately not one of them.** Rail and tram answer to **no style
  resource** for their *geometry* — it is a function of the camera zoom (a **zoom
  bucket** each), so a smoothing knob that moved the centerline would slide the track
  against its own ballast. **TramStyle**, **CarStyle**, **IndustryStyle** — `visible`
  (± occupancy for cars) alone, each toggling its own rebuild and nothing else.
- **map_meshing** (`examples/bench/map_meshing.rs`) — offline measurement of the layer
  build, **from the Overpass cache with no window and no GPU** — that is the point: macOS
  App Nap slows an invisible window, and absolute numbers follow the machine's power
  state, so **a run is compared with a run, never with the log**. Run it after touching a
  building or car layer builder.

## Navigation

Summary; the mechanism and the measurements — **navigation-deep skill** (polymesh in
`references/polymesh.md` and `references/polymesh-routing.md`, grid fill in
`references/grid-fill.md`, dispatcher & backends in `references/pipeline.md`, separation & slots
in `references/crowd.md`).

- **Navmesh** (`navigation/navmesh.rs` — the type, its storage and the world↔tile
  conversions; the work on it is split by role into `navmesh/{raster,fill,gates,reach}.rs`)
  — `Vec<bool>` passability grid, index
  `x * grid_size.y + y`, out-of-bounds reads impassable. `successors` — 8-way, diagonals
  only when both adjacent orthogonal tiles are passable (**no corner cutting**).
- **Fill order matters** (`fill_from_mapdata`): water areas block → **linear waterways
  block** (all but culverts) → **bridge curbs block** → **bridge decks carve passable
  strips back** → buildings block → walls block → **fences block, minus their gaps** →
  **building passages carve back through them**. Without bridges the Упа river bisects the
  map and no cross-river path exists.
- **Fence gap** (`qwe_osm::fences::fence_gaps`, reached in the game as
  `footprint::fence_gaps`) — where a fence stays open: a non-bridge road
  whose **centerline crosses** the fence, **ends on it**, or is a **loose end dropped short
  of it** and aimed at it (the stitch's `STITCH_MAX_GAP`, since it is the same sloppy
  mapping), and a **default gate**. Never mere band overlap — a street running along a
  fence covers it end to end with its nominal width. A gap is cut **out of the fence
  mask**, never carved into the grid, so it cannot open the house or water it touches.
  A bridge opens nothing — a span runs over a fence, not through it — and the stretch it
  hides on the picture (`qwe_osm::fences::BridgeDecks`, see **Fences** under the OSM map) is a
  drawing cut only.
- **Default gate** (`FenceLine::gates`, `Navmesh::open_sealed_fences`) — a 3.5 m gate the
  load thread opens between fill and prune where a fence cut off a pocket that holds a door
  or is at least 400 m², on the fence side **nearest a carriageway**: OSM rarely maps
  gates, and schools, churches and works are fenced whole — and entered from the street. Stored in `MapData`, so the polygonal mesh, built later from it, gets the same
  gates.
- **Bridge curbs are impassable** — the same two bands the renderer draws; on dry spans they
  stop a pawn stepping off the deck sideways. **A joining road opens the curb and nothing
  else** — joining means sharing a node with the bridge way; its panel lifts the blocking
  from the curb tiles it covers (in the polygonal mesh its ribbon is subtracted **from the
  curb bands only**) and never opens water, a building or a wall underneath it.
- **Linear waterways block, unlike rails** — water is crossed by bridge, not waded;
  **culverts do not block at all**. The health check after any change here is the
  **pruned-tile count** in the log: a jump of thousands means a watercourse severed a
  district.
- **Walls and watercourses end round, like the grid's capsule** — half a width past the
  last node; a watercourse's end at a culvert mouth is cut flat (`water_line_caps`). The
  polygonal mesh extends its ribbons the same way (`polymesh/build.rs::extended_ends`).
- **A rasterized polyline is a 4-connected chain, by construction** — `set_polyline` walks
  the centerline tile by tile on top of the capsule test, because a thin slanted band
  otherwise degenerates into corner-touching tiles that northstar and `line_of_sight` slip
  through. Pinned by `tests/navigation.rs`. The walk adds its steps saturating and refuses
  one longer than `MAX_WALK_TILES` with an `error!` — the saturating grid rule.
- **Ordinary roads do not touch the navmesh** — the grid starts all-passable and the fill
  only subtracts; roads enter it solely through the `bridge`/`passage` carves. **Rails do
  not touch it either, deliberately** (pinned): blocking an unbroken cross-city line would
  let `prune_unreachable` amputate half the map.
- **Building passage** (арка) — `tunnel=building_passage` / `covered=…` sets
  `RoadLine::passage`; carved passable **last**, width capped by `PASSAGE_MAX_WIDTH`.
  Without it, arch-only courtyards get sealed by the prune. **The carve reaches half its
  width past both ends in both fills** — the grid's capsule by construction, the polygonal
  mesh by extending the ribbon (`polymesh/build.rs::extended_ends`): a butt-cut ribbon left a
  hair of `city_wall` band at the gate towers' mouths, and the whole Tula kremlin became a
  dropped hole of the obstacle union.
- **prune_unreachable** — BFS flood from the portal; unreachable pockets become impassable,
  because an A* to an unreachable target floods the whole region (a 12 000 request backlog
  once "froze" the crowd). **It keeps the portal's own component**: a portal inside a sealed
  pocket keeps the pocket and closes everything else — the `pruned N unreachable tiles` line
  of the load log is the tell.
- **ArcNavmesh** — `Arc<RwLock<Navmesh>>`; async tasks read it off-thread. Filled and pruned
  by the map-load thread while the loader is up.
- **PortalPos** (resource) — the actual portal position; the city's `*_PORTAL_POS`
  (`city.rs`) is only a hint,
  `snap_portal_position` spirals to the nearest tile with clearance, between fill and prune.
  The spiral is **capped at `PORTAL_SEARCH_METERS`** (400 m, `settings.rs`); past the cap
  the load thread warns and keeps the raw hint.
  **The clearance square** (`portal_clearance_tiles` tiles each way) is sized to hold the
  **demon rim** — the circle `PORTAL_DIAMETER / 2 + PORTAL_RIM_MARGIN` out, where a
  portal-born demon appears — with at least half a tile to spare on either navtile size
  (pinned). It is checked before the gates and the prune, and the prune can only shrink it:
  `examples/audit/polymesh_start_area` checks the square after both.
  **The snap reads the grid alone**: the polygonal mesh is built without the portal and drops
  a hole of the obstacle union whatever the grid kept, so a hint inside a sealed courtyard
  that holds the square stays there — the grid keeps the courtyard and closes the world, the
  mesh keeps the world and drops the courtyard. Nothing at load time compares the two; the
  audit's `on mesh exactly` line is the comparison (13 cached cities on the mesh at №77 and
  at №153's re-run at the live radius; the 8 cities without a cache were never measured).
  **The agent radius does not reach the snap either**: the slider rebuilds the mesh in play
  without re-snapping, so a portal seated at one radius is not guaranteed a seat at another
  (a yard gap the grid holds open closes under inflation — №154; on the 13 cached cities the
  portal stays on the mesh exactly at every step of the slider). A finished build the portal
  does not seat on only logs `portal … does not sit on the mesh` (`warn_portal_off_mesh`).
- **PathfindingAlgorithm** (`navigation/astar.rs`) — runtime-switchable: A* / Dijkstra /
  Fringe / BFS / **HPA*** (45× cheaper than flat A* at ~15 % longer paths) / Theta*.
- **NorthstarGrid** (`navigation/northstar.rs`) — `bevy_northstar` `OrdinalGrid`, built
  lazily (tens of seconds on the current map — the measurement and its history live in the
  module doc) **only when a northstar algorithm is selected**; until it lands the
  dispatcher falls back to flat A*. **Every grid path answer starts with the request's
  start tile, whichever backend produced it** — the acceptance reads one element as
  "already there" and drops the first of the rest; the crate strips the start off HPA*
  and keeps it for Theta*, `find_path_northstar` restores it. **The hierarchy is built
  with no neighbor filter**, so unlike the flat grid it crosses a chain of
  corner-touching tiles (a recorded divergence, pinned).
- **Backend / Walkable** (`navigation/backend.rs`) — the active backend as one cheap-clone
  `Send` snapshot, and **the resource the whole simulation reads** (`Res<Backend>`). The two
  modes differ not in type but in **who writes it**: live re-takes it every frame, under
  determinism it is frozen for the run. **It has no `Default` on purpose**, so **every
  system taking `Res<Backend>` must sit in a `SimPipeline` set** (the one reader outside
  them, the Nav panel, takes it as `Option<Res<Backend>>`: it lives across worlds, where
  the resource is absent). `walkable()` is the
  passability view: `allows`/`nearest_free_point` are backend-strict, `sift_target` /
  `line_of_sight` / `coast_allows` stay deliberately grid-only. **One concession on the
  mesh:** `PolymeshBuild::contains` accepts a point up to one localisation probe
  (`POLYMESH_SEARCH_DELTA`, 0.25 m) inside an obstacle, so the default agent radius
  (0.2 m) is below what `allows` can see — the inflation bites only at a larger radius.
  **Invariant: outside
  `navigation/`, `ui/` and the load seam (`loading.rs` and `map/prepare.rs` — the warmup
  knob and the mesh hand-off name these types because they sit on the map→nav boundary;
  plus a doc-comment mention of `PolymeshDebug::radius()` in `map/sun.rs`, a citation of
  the clamp-on-read precedent, not a reader), the names `PolymeshBuild` /
  `PolymeshDebug` / `PathfindingAlgorithm` do not appear** —
  the door for "run this world on the flat grid" is
  **`navigation::use_flat_grid(&mut World)`**.
- **NavMode** (`navigation/mode.rs`) — which backend is active **right now**, as one value:
  `Grid(Flat | HierarchyPending{wanted} | Hierarchy(g))` and `Mesh(Pending | Ready(b))`,
  computed in exactly one place (`Pathfinder::mode`). A *value*, not a resource, and taken
  fresh by each consumer — the loader gate must see the live situation even in a
  deterministic run, where `Backend` is frozen.
- **PathfindingRequest → dispatcher → PathfindingTask** (`movement/`) — requests become
  async tasks with **visibility gating** (peaceful wanderers off-screen or at zoom ≥
  `CITY_ZOOM` wait; **`UrgentPath` always dispatches**) and **priority**
  (urgent first, nearest-to-camera, cap `MAX_PATHFINDING_IN_FLIGHT` 1024); the wanderer
  half is gathered from the queue index below, not scanned. **The live
  dispatcher stands while the player pauses** (`live_dispatch_runs`) — urgent requests
  included; they pile up and leave on the first unpaused frame. The warmup pause is the
  exception: the warmup waits for exactly these answers.
- **UrgentPath** (`movement/components.rs`) — "this pawn may not wait for the camera". The
  species own it: a demon and the test walker carry it always, a human only while panicking;
  `strip_movement` takes it off a corpse. **Movement asks `Has<UrgentPath>` and names no
  species at all.**
- **BodyScale** (`movement/components.rs`) — how many times this pawn's body is bigger than
  a human's (`HUMAN` 1.0, `DEMON` the `DEMON_RADIUS_RATIO` 2×), a **ratio** because the
  radius itself is a live slider (`HumanStyle::body_radius`). Required by `Movable`, so
  every movable pawn has one; the demon writes `BodyScale::DEMON` at spawn, everyone else
  takes the human default. `move_moving_entities` reads the rest distance off it
  (`BodyScale::rest`) instead of asking `Has<Human>` — separation still derives its own
  radius from `Has<Demon>`, both from the same ratio.
- **Repath on the move** — `to_pathfinding` keeps the current path; a pawn walks the old one
  while the new is computed. `MovableStateMovingTag` means "has a path **or is coasting**" —
  on near pawns; a far pawn walks without it («идёт» is `MovableState::is_walking()`), and
  separation reads «tag or state».
  **Coasting** — a pawn whose path ran out mid-repath keeps walking `last_direction` over
  passable tiles; on reply, up to `REPATH_TRIM_LIMIT` leading waypoints are trimmed.
- **Rescue** (`movement::rescue_from_impassable`) — a pawn on an impassable tile is moved to
  the nearest passable one. **Trigger is a failed search**, not a clock; what counts as free
  is the *active backend*. A full pass runs only after every completed polymesh build, and
  it runs **ahead of that frame's target picking and dispatch** (`movement/mod.rs`). The
  first frame of a world counts as a build, but its pass is empty: the population pump
  has delivered nothing on that frame yet.
  **A `StartOffMesh` answer at a pawn that still does not seat is a stuck pawn whatever
  `allows` says** (`movement::rescue_unseatable`): `allows` and the search's seating of a
  start are different tests, and a tile centre can pass the first and fail the second — so
  the pawn moves to the nearest grid-passable tile centre lying on the mesh *exactly*
  (`Walkable::nearest_seatable_point`), a point every search starts from without a snap.
- **find_passable_tile_near** — target tile or its 8 neighbors only; callers tolerate `None`.
- **Poly navmesh** (`navigation/polymesh/`) — a polygonal polyanya mesh from the same vector
  sources the grid rasterizes, ring **holes subtracted** as the grid subtracts them; **the
  default pathfinding backend**, the grid serving as fallback while it builds (0.3–20 s,
  async, cancellable). polyanya is **vendored** (`vendor/polyanya`, edits marked `QWE:`);
  `bounded_path` is the only door to it, an exhausted budget **panics** by design — on the
  pool thread, re-raised on whichever receiver polls the task, in both modes. The age limit
  `PATHFINDING_TASK_HANG_SECS` is the **live** receiver's watchdog alone; the deterministic
  one waits in `block_on` with no deadline. The age is wall-clock **from dispatch**, queue
  wait in the pool included, and the live world measures no wait of its own. Measured in the
  Paris@0,4 / 200k / cap 3500 storm (звено №159): oldest age 1,6 s, 12× under the limit; a
  25–27 s stop of the whole process did not trip it — the pool answered before the live
  receiver's first poll.
- **Chunk graph** (`polymesh/stitch.rs::stitch_chunks`, `ChunkGraph`) — the level-1 graph of
  the chunked poly navmesh: a **node is a connected component of one chunk**, an edge joins
  components of two *neighbouring* chunks that share a seam **segment** — any segment of the
  seam chain, **its two ends included**: the stretch from a chunk node to the first paired
  seam vertex is stitched at both ends (the node by the grid-node pass), so it carries an
  edge like any inner stretch, and a component is never cut off merely because its whole
  seam frontage lies in a chunk's corner. `search_polymesh` A*s over it and hands polyanya
  the corridor of chunks. It is also **the reachability answer** — polyanya's island check is
  off whenever there is more than one layer, so `astar → None` means "unreachable"; on a flat
  mesh the baked islands answer instead. An **empty layer** is a chunk whose every point is
  covered by obstacles — water, wherever the map has it (New York: 8 of 234 at radius 0.2 —
  the harbour south of the Battery, the East River, the Hudson's column with its piers); it
  holds no component and no edge, a point inside it seats nowhere but across a seam, so a
  search from or to it is `StartOffMesh` / `GoalOffMesh` and the grid ring of *Rescue* is the
  only way out; `examples/audit/polymesh_empty_layer_repro` censuses each such cell: grid-free
  tile centres inside it and how deep.
- **Polygonal routing** (`Backend::search` → `search_polymesh`; `find_path_polymesh` is its
  `.ok()` for the benches and audits) — paths are **world-space polylines**
  (`VecDeque<Vec2>`, start point included); **the goal stays a tile** (identity for
  stale-answer filtering and arrival). A missed goal is `PathfindingError`, not a fallback —
  watch `answers: N/frame, X % failed` on the speed panel. Endpoint tolerance is 0.75 m
  (`POLYMESH_SEARCH_DELTA · (POLYMESH_SEARCH_STEPS − 1)`), which also sets the agent-radius slider ceiling
  (0.6 m). **A start that had to be snapped stays in the polyline as its own second point**,
  so every segment after that snap hop is one the funnel or `smoothed` vouched for. Coasting
  and lunge `line_of_sight` stay grid tests.
- **Miss verdict** (`PolymeshMiss`, `search_polymesh`) — why a polygonal search answered `None`:
  `StartOffMesh` / `GoalOffMesh` (an end sits deeper than the seating tolerance), `ComponentsApart`
  (both ends seated, in different **components of the mesh**), `NoPathInCorridor`. It rides
  `PathfindingResult::missed` into `AnswerTally`, whose third counter `pathfinding/failed_apart`
  is the share `ComponentsApart` takes of `X % failed` — its seam part is closed (№91), what
  remains is the census's residue; the other misses a new target heals — except a
  `StartOffMesh` at a pawn that still does not seat: that one is a stuck pawn, and *Rescue*
  lifts it. **Seat** (`PolymeshBuild::seat`) — where a point seats on the mesh within the circular
  tolerance and which component of the mesh holds it; `seat.position == point` is the exact
  "on the mesh". A **pocket** is a component of the mesh other than the portal's that grid-free
  tile centres seat into — the source of every `ComponentsApart`;
  `examples/audit/polymesh_pocket_audit` censuses them and attributes each pocket's door to the
  **seam**, the **agent-radius inflation** or the **fill rules** (flat mesh × radius ladder).
- **tiny_city / parity tests** (`map/world_fixtures.rs`, `navigation/parity_tests.rs`) — the
  shared `MapData` fixture from which **both fills** are built and must agree probe by probe:
  the executable form of "one rule for both fills". Run after touching either fill; **new
  fill rules add a zone here, not a hand-built `MapData`.**
- **pathfinding_bench** (`examples/bench/pathfinding_bench.rs`) — offline comparison of all
  six algorithms over a seeded wander-shaped task list. Run it after touching `successors`,
  costs, or the navmesh fill.

## Determinism

Summary; the mechanism — **determinism skill** (seed derivation, the decision stream, the
`SimPipeline` sets, the deterministic dispatcher, the replay yards and what they pin).

- **World seed** (`rng.rs::WorldSeed`, persisted, panel row *Seed*) — the one number every
  simulation draw descends from. It governs the **simulation**, not the map: trees and
  entrances are seeded by their own coordinates and are reproducible without it. Capped at
  `i64::MAX` (`MAX_SEED`).
- **Seed derivation** — `seed_for(world_seed, domain, key)`, two rounds of splitmix64.
  `RngDomain: Population | Human | Demon`. **Nothing stores live RNG state**, so a restart
  has no RNG to reset — every stream is re-derived.
- **Placement stream** (`rng.rs::stream`, `RngDomain::Population`) — the one shared
  generator, held by `place_population` (`human/systems/spawn.rs`) across the whole
  placement pass. Legal precisely because its consumer is a fixed `0..count` loop
  inside one call rather than a query traversal, and everything personal (colour,
  `Pace`, heading) still comes from the pawn's own decision stream. The batched
  pump computes **all** placements on its first call and keeps them in
  `PendingPopulation` — slicing the entity spawns across calls must not slice the
  shared stream, or the exception would turn into a generator living in a resource.
  The horde's wave stream (`demon::horde`, keys from `HORDE_WAVE_KEY`, the upper
  half of the key space) is the same shape: created and drained inside one call.
- **Decision stream** (`rng.rs::WanderIndex::next`, humans *and* demons) — a `SimRng` is
  built **per decision** and dies with it, seeded from `(PawnId, decision number)`: the
  pawn's observable identity plus which choice this is, never the history of a stream. So
  draws do not depend on query iteration order, on neighbours, or on how many draws the
  previous decision consumed. **Position is deliberately not an input** — it would close
  every pawn's trajectory into a cycle. It also advances on **transitions**, not only on
  ladder rungs — a kill costs the demon one decision number, rolled for the devour pause in
  `kill_human`, the function `chase` calls on its `Kill` rung (the sites are listed in the
  determinism skill).
- **Species** (`rng.rs`, component) — the other half of a pawn's personal number. `PawnId` is
  unique only *within* a species, so every mixed ordering (`movement::order::pawn_key`) puts
  species first. **Variant order is part of the replay contract** — `Demon` is declared
  first.
- **PawnId** (`rng.rs`) — a pawn's spawn ordinal within its species and run. Used wherever a
  stable "personal number" is needed: the RNG seed key, the flee-fan angle, the separation
  axis, the dispatcher tiebreak, the spatial-grid tiebreak. **Never `Entity`** — entity
  indices are recycled in a different order after a restart.
- **SimTick** (`determinism/mod.rs`) — the step counter, incremented at the head of the
  `FixedUpdate` chain. **The unit of replay**: world state is a function of `(seed,
  settings, SimTick)`. Not `SimClock`, which counts virtual seconds and loses whatever
  `max_delta` discarded. **Compare states by tick, never by wall clock.**
- **Deterministic** (`determinism/mod.rs::Determinism`, panel toggle) — gates *scheduling*, not
  the dice. On: *human* target picking moves to `FixedUpdate` (the demons' already runs there
  in both modes), answers land on a fixed tick, the dispatcher stops looking at the camera,
  the backend is frozen, separation is off, **the camera LOD does not exist** (`FarTag` is
  never inserted — the replay runs full AI without a camera). A run is
  deterministic or not from tick 0, so flipping it (like changing the seed) orders a restart
  via `RestartPending`, `to_portal: true`.
- **SimPipeline** (`determinism/mod.rs`) — the toggle in the schedule: **three** system sets
  — `Live`, `Deterministic`, `BothModes` — gated once for every schedule they appear in. A
  system declares its branch with `.in_set(..)` and **never reads the mode**. One body
  sits in both branches on purpose — `pick_wander_targets` (Update for live,
  FixedUpdate `Deterministic` for the replay), the mode told to it by
  `Option<Res<Determinism>>` where it widens the first-wander sift ring. **The sets
  also carry the world gate** (`in_world`), so "no set" reads as "lives outside the world",
  not "both modes".
- **Retire tick** (`RetireAt`, `PATHFINDING_RETIRE_TICKS = 8`) — the deadline is stamped **at
  dispatch, not when the request was filed**: a request that leaves the queue on tick `D` is
  applied on exactly `D + 8`, waiting on the search if it has not finished. The queue wait
  before `D` is on top of that (a long queue is normal here — see *Dispatch rate*), so what
  replays identically is not one fixed end-to-end latency but the deadline itself: `D` and
  `D + 8` both follow from integer state. That wait removes "when did the OS get around to
  it" from the simulation. **The constant must not scale with `SimSpeed`.**
- **Dispatch rate** (`PATHFINDING_WANDER_UNITS_PER_TICK` 128 / `_URGENT_` 64) — how much
  leaves the queue each tick, measured in *predicted search cost* (an integer), not in
  requests; the queue arithmetic is its own unit-tested module
  (`movement/pathfinding/budget.rs`). **Never reuse `MAX_*_IN_FLIGHT` here** — those cap
  concurrent searches behind the visibility gate. **A long queue is the normal state of
  this mode**; at 30× it settles around 2–5×.
- **RequestedAt** — the tick a request was filed; the deterministic dispatcher's FIFO key is
  `(requested_at, species, pawn_id)`, all integers. **The camera does not appear in it at
  all.**
- **Frozen backend** — in this mode `Backend` is written once, on **WorldStarted**, and
  never refreshed; warmup waits for the wanted backend instead (tens of seconds of
  northstar build on first entry into a city on HPA — the number is in `northstar.rs`'s
  module doc — deliberately; restarts do not pay it). A restart waits for nothing:
  announced in `Live` while the wanted backend still builds (a panel switch mid-run, then
  R before the build lands), the run keeps the grid fallback until the next restart —
  `on_world_started` warns. In `Warmup` the restart's announcement is followed by the
  `Live` entry's own one, taken on the built backend, with no tick between them. The Nav
  tab's `Algo` row marks it too: its value reads `<Navmesh|Polymesh> (fallback)` while
  `navigation::snapshot_stale` holds — determinism on and the frozen snapshot not the
  selected backend (a restart mid-build, or a switch of `Algo`/`Pathfind` with no restart
  after it). The row reads the frozen `Backend` and writes nothing. A radius or `Chunks` step
  is the same class without the mark: it rebuilds the mesh in place in either mode, orders no
  restart, and under determinism the frozen snapshot keeps the old-radius mesh until the next
  restart — `snapshot_stale` sees a mesh as a mesh (pinned by
  `tests/determinism.rs::a_radius_change_under_determinism_asks_no_restart_and_lights_no_fallback_mark`).
  **No
  pawn warmup in this mode.** A cold entry and a city switch wait for no polymesh build: the
  load thread builds it (`map/prepare.rs::polymesh_lane`) and `loading::poll_job` hands it to
  `PolyNavmesh::set_ready` in `Loading`, so the seeded and the announced snapshots are both the
  mesh one on any machine; the mesh branch of the frozen snapshot is pinned next to its observer
  (`determinism::tests::a_ready_mesh_at_the_announcement_is_what_the_frozen_snapshot_carries`),
  while the replay yard itself stays on flat A*.
- **NeedsWanderTarget** (`movement/components.rs`) — marker held exactly on `Idle` and
  `PathfindingError` — on **near** pawns; without it each `FixedUpdate` run would scan all
  17 000 wanderers. On a far pawn the marker is frozen: the slice reads
  `MovableState::needs_path()`, departure (`Movable::to_moving_far`) does not remove it,
  and promote restores the near form by state.
- **Replay check** (`determinism/replay.rs`, `tests/determinism.rs`,
  `examples/acceptance/determinism_replay.rs`) — three claims: the same seed replays tick for
  tick, a ragged frame rate does not change the run, a different seed does. Two conditions
  make it bite, both learned the hard way: **the world must actually move** and **the scene
  must be crowded**. `a_restart_replays_the_run` and `a_restart_rebuilds_the_same_world`
  run their second half in the *same* `App` — that is what catches state outliving the
  reset: the first by the run fingerprint, the second by everything the fingerprint does not
  carry (each project component set with its entity count, each resource's value).
  `a_recorded_run_keeps_its_fingerprint` is the **golden fingerprint** — the yard on three
  recorded seeds at three horizons (up to 10 000 ticks, into the horde's waves) compared not
  with another run but with the values recorded on master; every
  change in behaviour moves it and re-records it in the same commit, a change that claims to
  keep behaviour must leave it standing (decision 49).
- **Frame rate does not matter.** `Time<Fixed>`'s step is constant regardless of fps and of
  `SimSpeed`; a slow machine replays the same run more slowly.
- **The replay contract** — 1:1 holds only while `DemonStyle` / `HumanStyle` /
  `SeparationStyle` / the algorithm / the navtile size are left alone mid-run. Sliders are
  simulation input. Not enforced by code. **Not claimed**: float reproducibility across
  machines, or replaying a run made with the toggle *off*.

## Simulation

Summary; species behaviour — **species-behavior skill**; the crowd (separation, slots) —
**navigation-deep skill**, `references/crowd.md`.

- **TickStage** (`tick_stage.rs`, `FixedUpdate`) — the tick as one ordered list: `Guard →
  Tick → Answers → Spawner → DemonGrid → DemonBehavior → HumanBehavior → Move → Separation
  → Dispatch`. `TickStage::ORDER` is the single source: the set chain, the tick-probe
  segments (`TickSegments`) and the schedule inspection test derive from it, and plugins
  place systems in stage sets instead of cross-plugin `.before`/`.after` edges. Stages are
  order-only — no gate: the world gate rides `SimPipeline`. `DemonGrid` is an empty
  ordering slot since the demon grid went incremental (plan ×10 Phase 6): the spawn
  commands flush on the edge to `DemonBehavior`, where the grid observer seats the
  newborn demon. **Demons act before humans so a kill lands before
  `escape`** — a human is never counted both killed and escaped in one tick.
- **SimPosition / PreviousSimPosition** — simulation-space positions; `Transform` is
  interpolated between them in `RunFixedMainLoop`. Systems mutate `SimPosition`, **never
  `Transform.translation.xy`**. **Both fields are private — position is written only
  through the `PawnEdit` door (`movement/position.rs`)**: a move is one of three door
  methods that maintain the interpolation ends and the species grid together. The *step*
  writes the tick-start point (a walker's interpolation span) and collapses both ends
  when the pawn stands, stops or is pushed while standing; the *teleport* (rescue, LOD
  tier change) collapses both ends onto the landing point; the *push* (separation, the
  demon lunge) writes the position whole and collapses the past only for a pawn that
  did not step this tick. Reading stays free (`get`, `Deref`). The spawner runs in
  `Spawner`, before `DemonGrid`, and the step in `Move`, after `HumanBehavior`, because
  behavior may move `SimPosition` itself (the demon lunge).
- **Movable** — `{speed, path: VecDeque<Vec2>, state, last_direction, ground_stale}` with `MovableState:
  Idle | Pathfinding(goal) | Moving(goal) | PathfindingError(goal)`. **Waypoints are in
  world metres, the goal is a tile** (*Polygonal routing*); `last_direction` is the heading
  of the last step, i.e. the coasting vector (*Repath on the move*). `to_pathfinding`
  queues the search and keeps the current path; **`to_idle` is the only transition that
  stops movement** — and it stops it whole: path, `MovableStateMovingTag`, and the
  `PathfindingRequest` with its `RequestedAt`, dispatched or not — a dispatched request
  lives on under its task (both leave together at acceptance), and the already-paid
  task itself is not touched. `to_idle` and `to_pathfinding_error` are also the two
  transitions that arm `Movable::ground_stale` — the far slice's lift re-checks the
  ground underfoot only while it is set. The same flag lets a standing far fleer ask
  about the threat on the first slice after the event (№110).
  **`to_pathfinding` re-files a queued request instead of overwriting it** (remove +
  insert, with `RequestedAt`): both consumers filter on `Added<PathfindingRequest>`,
  and an overwrite arms only `Changed`.
- **SpatialGrid<T>** — uniform grid per marker type (`Demon`, `Human`, and
  movement's `QueuedWander` — the live dispatcher's index of queued peaceful requests),
  60 m cells (the panic radius is a 3×3 cell walk; a wider radius — the calm-down
  ring — widens the ring by itself; the panic onset buckets demons into the same cells
  from the outside — `cell_index`, `cell`, `cells_around`). Cells hold **entities
  only** — positions are read live through the `pos_of` closure. **A tie in distance is
  broken by `PawnId`, not by traversal order** (`order_of`, called only on exact equality).
  **The human grid keeps a lane of wanderers** — one flag per slot beside the entities,
  in the cell's own order; the flag means *not fleeing*, both tiers — the spawn
  observer reads `HumanWanderTag` off the bundle, `On<Add/Remove<FleeRepath>>` flip it at
  onset and calm-down (№129), a cell move carries it), and **the panic onset asks only the
  lane** — a runner costs a flag test, not a `Query::get`; the asked sequence is the
  cell minus the runners, so the panicking set and its order are unchanged (№118).
  **Both pawn grids are incremental** (observers + `SpatialGrid::moved` across cell
  boundaries) — the demon grid kept a full rebuild per tick while its population was
  ~100, and went incremental with the ×10 cap of 3500 (plan Phase 6; **every move goes
  through the `PawnEdit` door, which reports to the species grid** — the step near or by
  far slice and the separation push through `moved`, the lunge as a push, each rescue
  teleport through `insert`). **The queued-wanderer grid is
  maintained by request-lifecycle observers alone** — a queued wanderer stands until
  dispatch and may drive away before acceptance (repath on the move), so its cell can
  go stale; that is fine, because the grid decides **whom** to read, not where they
  stand — the dispatcher reads positions live.
- **Decision ladder** (`human/decide.rs`, `demon/decide.rs`) — a species' rules live in a
  pure `decide(&…Sense, …) -> …Action`: plain values in, one enum variant out, no
  `Commands`, no queries, tested without an `App`. `behavior.rs` only applies the answer, so
  the *order of the rungs* is readable in one place. Deliberately outside: **expensive
  senses** (asked lazily, at most once), **anything touching the world** (its *terms* still
  come out of `decide`), and **the RNG rolls** (the decision stream must advance on exactly
  the ticks it did before).
- **Wander skeleton** (`movement/wander.rs`) — the *order* of one target-picking step,
  shared by both species: the `NeedsWanderTarget` query (whose contract a debug-assert
  guard, `assert_ready_to_pick`, pins to `MovableState::needs_path()`) → the species'
  policy → `point_in_cone` / `clamp_to_map` → `request_wander_path` →
  `heading_towards`. Only **where** a pawn wants to
  go is per-species. It deliberately does **not** open the `SimRng`.
- **PopulationSize** (`human/components.rs`, resource) — how many humans the spawn
  settles. **No knob, and not a `settings.rs` value**: its `Default`
  *is* `HUMAN_COUNT` (200 000 since the ×10 plan, owner's decision
  `docs/population-x10-plan.md`; the first regular population was 20 000) and the game
  never changes it; the resource exists so a stand with a small world can pin its own —
  the replay yard (`determinism::replay::replay_app`'s `population` argument;
  `tests/determinism.rs` runs 64), the acceptance example `determinism_replay` (20 000,
  pinned so its runtime does not grow with the default), `QWE_PERF_POP` in the game.
  Read at three sites that must stay in step — `human::spawn_humans` under
  `WorldInitSet::Spawn`, `restart::on_restart` and the pump, all through the
  `PopulationSpawn` `SystemParam`, so a restart respawns the same number.
  **It is the right-hand side of the telemetry invariant** — see Telemetry.
- **Batched spawn** (`human/systems/spawn.rs`, ×10 plan Phase 1) — the settlement goes through
  a **pump**: `spawn_humans` and `on_restart` insert the `PendingPopulation` queue
  instead of spawning, and `pump_pending_population` spawns `SPAWN_BATCH` (2 000)
  pawns per call from placements computed once on the first call. Registered twice,
  like the rest of the pipeline: **`FixedUpdate`, `SimPipeline::BothModes`, before
  `TickStage::Tick`** — batch-ness is bound to the tick, the entity count at a given
  tick must not depend on fps; **`Update`, `SimPipeline::Live`** — during Warmup the
  fixed schedule stands paused while `poll_warmup` waits for requests, so the
  population must exist and file them as batches land, and after `Live` the live half
  continues there (live mode is not claimed by replay). Batching cannot move a single
  RNG throw — pinned by `batching_does_not_change_the_population`; the census
  invariant stands down while the queue exists — the pump's cursor moves
  immediately while its batch's spawns land on the next sync point, so between
  those two clocks the census is not honest — and cumulative settlement errors
  are still caught once the queue drains (the resource and the last batch land
  in the same command flush).
- **Human** states (`human/behavior.rs`): **Wander** (`WanderPause` 2–10 s, rolled per
  arrival and drawn by only `HUMAN_WANDER_PAUSE_SHARE` 20 % of them — the rest pick the
  next target the same frame; 80 % a building errand anywhere in the city — the real
  pathfinding load — and 20 % a 20–40 m stroll) ⇄ **Flee** (a demon within
  `HUMAN_PANIC_RADIUS` 60 m; the first repath on the panic tick itself, then every
  0.7–1.2 s, stepping 40–60 m away), calm-down at ×1.5
  radius hysteresis. The application of the ladder is **one mechanism for both tiers** —
  `panic_pass` / `flee_pass` / `accept_wander_target` / `escape_at_border` in
  `human/behavior.rs`; the flee systems of the two tiers supply only their own query,
  tempo, route and urgency, so both tiers roll identical dice by construction. The
  Wander → Flee
  check is **one cell pass per tick for both tiers** (`panic_pass`, run by the near
  `panic` in `BothModes`): demons are bucketed by grid cell once, every human cell around
  an occupied demon cell is visited once, every human in it is asked once — the same set
  the per-demon walk produced, at a cost that tracks the demons and the crowd near them,
  not demons × crowd. **Flee fan** — a non-chased fleeing human
  rotates its away-vector by a deterministic per-entity angle (±0.6 rad) so crowds spread;
  chased humans flee straight. **Escape** — a fleeing human within `ESCAPE_MARGIN` of the
  border despawns, `telemetry.escaped += 1`.
- **WanderHeading** — the direction a human is walking, kept between walks; every next
  target is picked inside a `WANDER_CONE` (±60°) around it. Without it pawns wobbled in
  place. `flee` rewrites it to the away-vector on every repath.
- **PanicRecoil** — a unit vector *toward* the demon, written on **every flee repath** and
  **never queried live** (`pick_wander_targets` must stay off the demon grid). The component
  is **permanent** (`#[require]` on `Human`, `Option<Vec2>` inside): flee writes `Some`, the
  first successful pick writes `None` in place — presence is not a state, and no archetype
  move is spent on it. While `Some`, the next target must be an errand outside `RECOIL_CONE`
  (±45°) and farther than `RECOIL_MIN_ERRAND` (90 m); nothing acceptable → re-roll next
  frame, **never a stroll** — except on a map with no buildings at all, where the fallback
  stroll is filtered by the cone alone, with no distance floor.
- **HumanFirstWanderTag** — the very first target after spawn is always the *near* stroll,
  never an errand. Measured: errands first routed the on-screen pawns in 3.9 s, strolls
  first in 0.15 s. `PanicRecoil` overrides it. The first stroll **does not re-ask**: when
  the target tile fails the 8-neighbour sift, a wide ring (`sift_target_far`,
  `FIRST_WANDER_SIFT_TILES` 4) stands the request in the same frame — no fresh rolls, the
  ring only moves the landing tile; on the entry storm ~30 % of first asks missed
  otherwise and the warmup paid their trickle for a dozen frames. Live mode only — the
  deterministic replay keeps the plain re-ask.
- **Pace** — a human's personal speed multiplier, rolled once at spawn and stored
  **normalized** (−1…+1), applied to *both* bases through `Pace::speed`. Normalized storage
  is what lets the **Speed spread** slider widen the ordering the crowd already rolled
  instead of re-dealing it. Ceiling 35 % is derived: above it the fastest humans outrun the
  slowest demon setting.
- **Camera LOD** (`human/lod.rs`, ×10 plan Phase 2) — outside the camera a pawn lives
  cheap: the tier marker **`FarTag`** plus a **slice** marker `FarSlice<0..7>`
  (`PawnId % 8`), sprite hidden, no pathfinding requests. **`SimPipeline::Live` only**:
  under the determinism toggle far pawns do not exist — the replay runs full AI (pinned by
  `no_far_tag_appears_in_a_deterministic_run`). Tiers are assigned by `assign_lod_tiers`
  (`Update`, on camera movement — the `resize_silhouettes_on_zoom` pattern — plus a
  `LOD_HEARTBEAT` pass every 4 frames: a far walker enters the frame by foot, so promote
  does not wait for the camera to move), a budget of
  `LOD_TRANSITION_BATCH` transitions per pass with a catch-up mode that runs every frame
  while the settlement wave drains; **the boundary rule is one for the whole project** —
  `waits_for_camera` at `VIEW_MARGIN`: at the city zoom (≥ 0.75) Near empties entirely on
  the first pass, no dwell. `LodDwell` (a value, `#[require]`d on `Human`) is the demote
  hysteresis at the frame edge: fresh pawns carry zero (the settlement wave goes far
  without waiting), a promoted pawn carries `LodDwell::FULL` passes. Transitions carry the
  seams: **promote mid-flee** restores `UrgentPath` and re-checks passability (a fleeing
  straight line owes nothing to the tile underfoot) — the real flee request is filed by
  `flee` on the next tick from the same stream rolls; **demote cancels a pending request**
  (`to_idle`) and drops urgency. **A far pawn keeps the value form** — in flee too: a
  far fleer is `FleeRepath` under a standing `HumanWanderTag`, no `HumanFleeTag` (№129;
  promote returns the near tags, demote takes them; "fleeing", both tiers, reads
  `FleeRepath` — census, pace sync, the lane). The slice reads
  `Movable.state` (`needs_path()` / `is_walking()`), departure is `Movable::to_moving_far`
  — the target marker stays frozen, the moving tag is never inserted, so a far wander
  cycle moves no archetype (`a_far_pawn_cycle_moves_no_archetype`) — and promote returns
  the near form of the tags by state. **Far slices** (`far_slice::<S>`, eight registrations,
  `tick % 8 == S`, declared by the shared **slice mechanism** — `src/slices.rs`, the one
  marker writer, gate and registration for both families with one registration pin):
  one pass over its own eighth per tick — no panic onset of its own (the near
  `panic` takes both tiers in one cell pass, and the slice reads the `FleeRepath` it
  inserted this tick), the same flee-ladder application as the near tier (`flee_pass` — one mechanism,
  same rolls by construction: period, step, calm-down pause — a pawn's personality does
  not depend on its tier); **a standing far fleer asks the threat on its repath timer's
  beat — its own 0.7–1.2 s period, the same as a walking one — and on the first slice
  after an event (`Movable::ground_stale`), not on every slice (№110: those asks were
  ≈40 % of the slice body in storm)**, walking by a straight line
  (`line_of_sight` → path `[target]`, no request; no direct line → a 1–2 s cooldown
  (`FAR_STROLL_RETRY`), then re-roll;
  **a far pawn standing on an impassable tile is lifted on its own slice** — on the
  first slice after an event that could have changed the ground underfoot, not on every
  slice: the gate is `needs_target` plus `Movable::ground_stale`, armed by `to_idle`,
  `to_pathfinding_error`, demote and a fresh `Movable`, and consumed by the check itself —
  because no line of sight ever passes from the tile it stands on; the landing is the
  promote re-check's rule, `nearest_free_point`),
  the step is `step_along_path` with `dt = 8 ticks`, escape at the border is checked on the
  slice into the same telemetry. The per-pawn passes drop far pawns by filter —
  `interpolate_movable_transforms`, `move_moving_entities`, `pick_wander_targets`,
  `flee`, `escape` are `Without<FarTag>`; `panic` is the exception, it takes both tiers in
  one pass (under the determinism toggle the filters cut
  nobody). The near `flee` and `escape` are **skipped while they have no rows**
  (`near_fleer_exists`, a `run_if` with `escape`'s own filter — at the city zoom Near
  empties and both cost nothing); the chain's sync points are separate schedule nodes
  and survive the skip, so the slice still reads the `FleeRepath` `panic` inserted this
  tick. `to_corpse` strips the far set and restores a visible sprite — a fresh corpse is
  drawn as always.
- **Far crowd layer** (`silhouette/far.rs`, ×10 plan Phase 5) — the drawing half of the far
  tier: a far pawn is a **dot** in a chunk mesh of the chunk field's point material
  (`shaders/point.wesl`), always `HUMAN_MIN_PX` screen pixels (the shader applies the
  floor from the zoom uniform — **a zoom change rebuilds nothing**, sprite and dot meet
  seamlessly at the frame edge). Demons stay sprites at every zoom. The field
  (`FarCrowdField`) is keyed by a 250 m grid — half the corpse's cell, far pawns number
  hundreds of thousands; each chunk is a `HashMap<Entity, ()>` of members, **the world is
  the source of truth**: position read from `SimPosition`, tint from `Attire` at rebuild —
  so the slice tick writes nothing (a walker moves 0.35 m per slice — sub-pixel at the
  layer's zooms, a dot may lag its pawn by a few rebuilds). Membership has one writer, the
  `Insert<FarTag>` observer (demote); removal nobody does — the rebuild itself drops
  promoted/corpse/despawned members (the query stops matching) and walkers who crossed a
  cell, and deletes an emptied chunk whole. The field describes the live scene: it leaves
  with the scene on `OnExit(AppState::Playing)`, and `WorldStarted` **re-reads** its
  members from the world (empty after a restart — no pawns yet; kept through the `Live`
  entry, where the warmup's far pawns already carry `FarTag`). Rebuild runs `Update`/`Live`, budgeted in
  quads (`REBUILD_QUAD_BUDGET` 12 000/frame — a hot cell of Paris reads tens of thousands
  of members, so the frame cost is capped in points, not chunks): dirty chunks first, the
  rest by a ring over sorted cell keys. Chunks carry an **honest `Aabb`** (centres ± `POINT_HALF_BOUND`) —
  a 2D mesh does get an auto-Aabb, from its unit-corner positions, and that one drops
  the whole chunk off-origin (the corpse chunks' trap, closed there by
  `NoFrustumCulling`); the far chunk carries `NoAutoAabb` instead. `Z_FAR_CROWD` — above corpses, under the portal. Without a renderer
  the rebuild is gated by the material handle, like the baker. The chunk-field mechanism
  both point layers share — cell storage, mesh-entity lifecycle, the budgeted rebuild
  pass, the no-bounds-from-vertices rule and the life seams — is `silhouette/field.rs`
  (`PointField` with a `PointLayer` adapter per layer; the shared quad is `PointQuad`).
- **CorpseTag** — a killed human: behavior/movement components removed, the body drawn
  as a lying human figure at `Z_CORPSE` (the **corpse look**, see Look: pose, heading and
  mirror by `Entity` bits — cosmetics, not run state; **blood** under the chest, see
  Look), not in the human spatial grid. The transition is **`human::to_corpse`**, one
  entry point; `demon::behavior::kill_human` only says that it happened. It calls
  **`movement::strip_movement`**, so `Movable`'s `#[require]` stays the single record of
  what a movable entity drags along. Once its blood has finished spreading, the corpse
  is **baked** into a chunk mesh and its three entities despawn — see Look's **corpse
  baking**; `Census.corpses` counts only the fresh ones, `Telemetry.baked` the total.
- **Demon** states (`demon/behavior.rs`): **Wander** (a point in the `DEMON_WANDER_CONE`
  (1.3 rad half-angle) around the away-from-**origin** vector (`WarpOrigin`: the portal —
  for every demon, background and wave alike),
  `DEMON_WANDER_RANGE` 40–120 m;
  no `WanderPause` analogue and no stored `WanderHeading` — the next target is picked the
  same frame the demon goes idle) → **Chase** (nearest human within `DEMON_AGGRO_RADIUS`
  45 m with a free claim slot and no `ChaseBan`; give-up at ×1.5 radius hysteresis,
  67.5 m, and give-up on an unreachable target, **Unreachable**) → **Devour** →
  Wander. **Acquisition runs in quarters in the live mode** (plan ×10 Phase 6): a demon
  carries a **`DemonSlice<S>`** marker (`PawnId % 4`, set at spawn by the same slice
  mechanism as the far tier — `src/slices.rs`) and takes aggro on
  its slice's tick — a delay of at most 3 ticks, invisible; under the determinism toggle
  the whole pass runs every tick as before (the Ф2 pattern: the deterministic run has no
  slices). **Chase claims** —
  **max 2 chasers per target**
  (`ChaseClaims`, `demon/claims.rs`), a value rebuilt each tick; there is no standing claim
  between ticks, only the two give-up exits, **GaveUp** and **Unreachable**, release a slot,
  and a switch *transfers* one. Repath
  throttle 0.4 s (`DEMON_CHASE_REPATH`; the first path to the victim is requested on the
  tick the demon takes aggro; a failed search waits for the same throttle — the gate's one
  bypass is a path lost with no search having failed, a cancelled lunge), and on that tick
  the demon may **switch** target — **a rung of the ladder,
  not a tail after it**. **Unreachable** — two retries (`ChaseMisses`, cleared by walking a
  path: a failed search, or a repath filed from a standstill to the demon's own tile — the
  victim stands off the grid behind a wall, the tile path answers "already there" and there
  is no line of sight for a lunge) end the chase, stale path or none (until звено №111 a
  demon still walking a stale path kept retrying — on Paris 0,3 % of those retries
  succeeded):
  the demon wanders off, and the victim carries a **`ChaseBan`** until tick +
  `CHASE_BAN_TICKS` (15 s) — lifted earlier once it moves more than `CHASE_BAN_RADIUS`
  (2 m) from the spot it was given up at (`lift_chase_bans`, before acquisition); a banned
  human is neither acquired nor offered
  as a switch. **Lunge** — inside `DEMON_LUNGE_RANGE` (6 m) *and* with
  `line_of_sight`, the demon drops its path and steps `SimPosition` straight at the target;
  without it a chase never converts. Kill at `KILL_DISTANCE` is applied by a direct call to
  `kill_human` from `chase` — no event, no observer. **Devour** — pause 1.5–2 s with a sine pulse ×1 → ×1.5; the pause
  is rolled in `kill_human` from the demon's **decision stream**, so a kill advances its
  `WanderIndex`.
- **DEMON_SPEED** — one base for every state, `HUMAN_FLEE_SPEED × 1.35`. **Do not
  reintroduce per-state demon speeds**: the only multipliers are the two user ones,
  `DemonStyle::speed` and `DemonStyle::lunge`.
- **DemonSpawner** — initial burst at the portal rim, then one demon per interval up to the
  cap; cap and interval live in **`DemonStyle`**, `DEMON_CAP` / `DEMON_SPAWN_INTERVAL` are
  only its `Default`. Lowering the cap never despawns demons already out. **The spawner runs
  only in `PlayPhase::Live`, and that is an invariant**: it hands out `PawnId`s from a
  counter `WorldStarted` resets, so a burst fired before the announcement deals the same
  numbers twice. Matching precondition: **no demon may be alive when a run starts**. It runs
  in `Spawner`, **before `DemonBehavior`**, and the spawn commands flush on the stage edge —
  the grid observer seats the newborn demon, so it is in the grid and acts on the
  tick it is born on.
- **Horde** (`demon/horde.rs`) — waves on top of the background trickle: every lull the
  **portal itself** releases `HordeStyle::wave_size` demons over the next ticks, `wave_len`
  per tick, as a patch of rejection-sampled passable ground within 50 m of the portal
  (owner's decision 2026-11-29, revising plan ×10's point 1: the hearth used to be drawn
  anywhere on the map). The waves are the main source; the background is a slow trickle
  (1 demon/sim-second) that only seeps between them. Zero `wave_size` is waves off — the
  background-only world. **The cap is common to both sources** (owner's decision, plan ×10): a wave
  releases `min(wave_size, free room)`, a partial wave is legal, and at a full cap waves
  degenerate into empty lulls — an accepted trade. The release queue counts against the
  cap too (the background does not fill the room a pending wave has committed). The
  schedule — **`HordeSchedule`**, run state `WorldStarted` resets — is a pure function of
  `(seed, SimTick)`: every wave parameter (release scatter, lull) is drawn
  from the **clean stream** of its number, `stream(seed, Demon, HORDE_WAVE_KEY +
  wave_index)`, keys in the upper half of the key space; created and dropped inside one
  call, like the population placement stream. Every demon — wave-born or background —
  carries the portal as its **`WarpOrigin`**, so the away vector and the draw count are
  the same for both. The first wave goes out together
  with the initial burst (`next_wave_tick` starts at 0). A demon is born only through the
  one `spawn_demon`, so `PawnId`s stay consecutive across sources
  (`every_spawned_demon_advances_the_counter_exactly_once`).
- **Separation** (`movement/separation/`, Nav tab, persisted) — soft pairwise
  anti-overlap, **on-screen only, cosmetic by charter**: pawns keep their body radii
  apart (a resting human pair at 1.8 m, against a 1.0 m `HUMAN_SIZE`). The radius is a
  knob — **`HumanStyle::body_radius`**, and `HUMAN_BODY_RADIUS` 0.9 m is only its
  `Default`; the demon's is never a separate knob, always `2 ×` it
  (`separation::demon_radius`, `DEMON_RADIUS_RATIO`, default `DEMON_BODY_RADIUS` 1.8 m).
  Runs **only on the
  polymesh backend and never under determinism** (grid waypoints re-collapse any push), once
  per rendered frame, below `CITY_ZOOM`; the run is **dt-invariant** — overlap
  decays as `exp(-rate · t)` of virtual time under a `max_speed · dt` ceiling
  (`max_step` is only a teleport guard), so one frame at 30x equals thirty frames
  at 1x. Lunging demons are exempt; the one
  deliberate breach of "cosmetic" is `SeparationHolds` + rest-distance arrival forgiveness.
  Measured on demand by `examples/demos/crowd_demo/`.
- **Destination slot** (`movement/destination.rs`) — the reservation that stops two pawns
  from being aimed at the same point: a `k × k` navtile block per claimed goal, goal
  strictly the block's **centre** tile; a taken slot ring-searches outward. Claims are
  released on next target selection, despawn, or corpse strip — **not on arrival** (a
  standing pawn *is* the occupancy). **Chase and flee are excluded** by design. Runs in
  **both** modes — it is simulation, not cosmetics.
- **Telemetry** — `{killed, escaped, baked}`, BRP-readable; `killed` is the **Souls reaped** HUD
  counter (`ui/stats.rs`), *not* a row of the Sim tab's **World** section — that section
  holds the seed and the determinism row. Outcomes grow incrementally, from events; the
  per-state side is **Census** (`census.rs`): humans/demons/corpses/souls/fleeing/
  wandering/moving/chasing/wave, counted **once per frame** in `Update` — never per tick —
  by one system; `moving` is the near tag count (`Without<FarTag>`) plus the slices' tally
  `FarWalking` (lag ≤ 8 ticks — a far walker carries no tag to count); the HUD, the
  tick-spike reporter and BRP (`res get Census`) read that
  snapshot. Invariant (debug-checked per frame in `PlayPhase::Live`, `census.rs` —
  the `Warmup` of a reload still carries the previous run's telemetry; an R restart
  passes no `Warmup`):
  `killed + escaped + alive == PopulationSize` — the number the spawn actually
  read, not the constant: in the game that is the default `HUMAN_COUNT`, in a replay run
  whatever `replay_app` was given. The check stands down while the batched spawn's
  queue (`PendingPopulation`) exists: its cursor moves immediately, its spawns land on
  the next sync point (Batched spawn). At high sim speed BRP reads are
  skewed — pause before asserting.

## Look

How pawns are drawn over the map — the map's own rendering is the **osm-map skill**; the
pawn half of the mechanism, `silhouette/` and `portal.rs` included, is the
**species-behavior skill**, and the camera's bloom the **ui-panels skill**. There are no
art assets and no artist: every shape here is a formula, every colour a constant beside
its draw call.

- **Silhouette** (`silhouette/`) — a pawn's on-map shape: one procedural **atlas**
  (`Silhouettes` resource, `Glyph::COUNT` cells — `Disc`, `Ember`, `Halo`, ten blood
  pools and ten spatters of `silhouette/blood.rs`, and the four corpse figures of
  `silhouette/figure.rs`; the three families carry a variant number, and `Glyph::cell()`
  is the atlas index) plus the `Silhouette { body, min_px }`
  component — the body in metres and a **screen-size floor** in logical px
  (`HUMAN_MIN_PX` 2, `DEMON_MIN_PX` 5), so at city zoom a human stays a grain and a demon
  a point instead of vanishing. Two invariants: **`Sprite::custom_size` belongs to this
  module** — spawn sets the body, the module's two LOD systems write the size — and in an
  app without a renderer (replay, tests) the resource stays `None` and pawns are plain
  squares, which is not an error (`HumanPlugin` / `DemonPlugin` / `PortalPlugin` only
  `init_resource` it, `SilhouettePlugin` in `main.rs` fills it). Rasterisation, the mip
  chain, the one-image batching argument and the two LOD passes — **species-behavior
  skill**.
- **Attire** (`human/components.rs`, palette in `human/look.rs`) — a human's own colour,
  the three spawn draws of its decision stream, cool and muted (hue 170–290°): **warm on
  the map means demons and panic**. Separate from `Sprite::color` because of the **panic
  tint** — `On<Add, HumanFleeTag>` paints the sprite `PANIC_COLOR` (amber, one for all,
  so the panic front reads as a spreading stain), `On<Remove, HumanFleeTag>` restores the
  attire. Transitions only, never per frame.
- **Corpse look** (`human/corpse.rs`, figures in `silhouette/figure.rs`) — a killed human
  is a **lying figure**, not an ellipse: head, torso and limbs as capsules on a skeleton
  in metres of `CORPSE_HEIGHT`, four poses (sprawled, prone, curled, crumpled), sixteen
  headings and a mirror, all from the `Entity` bits (`corpse_pose`). Limbs are drawn
  thicker than anatomy so the pose survives crowd zoom. The tint is the pawn's own
  attire **drained** (`corpse_tint`), so the dead keep their clothes; under the chest the
  **blood** below.
- **Blood** (`silhouette/blood.rs`, spawned by `human/corpse.rs`) — what a corpse leaves on
  the ground, as **two** children, because they are two events: a **pool** (`BloodPool`,
  lobes welded into one stain plus a rivulet) that **spreads** from `SPREAD_START` to full
  over `SPREAD_SECS` of sim time (`spread_blood` in `Update`; `BloodSpread` comes off when
  full, so the pass costs the last seconds' kills, not the map's corpses), and a
  **spatter** (`BloodSpatter`) — a cast-off fan of drops, small ones far and drawn out
  into commas, that lands whole and never grows, in a cell 1.8× wider. Ten glyphs of
  each — **the count costs nothing per frame**: cells are rasterised once at startup and
  the batch is still one texture — shape seeded from the variant number; which pair a body gets, plus its own spin,
  size and tint, comes from the `Entity` bits (`blood_look`). Size and tint walk in
  **four quantised steps** each (`BLOOD_STEPS`, the attire bar): the sprite material
  cache keys on exact colour and `custom_size` bits, so continuous blood paid it an
  entry per corpse and the per-frame eviction pass grew with the corpses — steps cap
  each layer at 640 keys. **Thickness sets both alpha
  and shade**: the sprite colour is the *thin film* and the glyph darkens the deep middle,
  so a small drop is thin because it is small. At the city zoom (≥
  `CITY_ZOOM`, one with the other 0.75 gates) the growth is sub-pixel and the
  animation is skipped: the pool lands full at once and the corpse goes to baking
  immediately. Every stain side by side on three grounds: `cargo run --example
  blood_gallery`.
- **Corpse baking** (`silhouette/bake.rs`, Фаза 3 ×10) — a settled corpse leaves the
  sprite world: when its pool has finished spreading, `spread_blood` — the same pass that
  removes `BloodSpread` — puts the body on the **`BakeQueue`** (at the city zoom the pool
  lands full and the body is queued on its first frame); the **baker**
  (`bake_queued_corpses`, `Update`, only with a renderer) rewrites the triple as three
  quads of its **corpse chunk** (`CorpseField`, a fixed 500 m grid) and queues the body
  for despawn, which happens in `FixedUpdate`, the tail of `HumanBehavior` beside
  `rise_souls`. The quads are placed by the body's `GlobalTransform`, which the baker may
  read **in the death frame**, before `PostUpdate` propagation — so the corpse transition
  (`lay_down`) writes both transforms, local and global, at the death spot. Chunks are
  drawn by the **point material** (`PointMaterial`,
  `shaders/point.wesl`): the same atlas as fresh sprites, but the quad is expanded in
  the vertex shader from centre + half-size + floor, so the screen-size floor follows
  the zoom without a mesh rebuild; rotation and mirror are baked at mesh build — the
  corners carry the heading (the stains heading + spin), the uv carries the mirror. The
  baked look is computed by the same pure functions that drew the fresh one
  (`corpse_pose` / `blood_look` / `corpse_tint`), so a baked corpse is indistinguishable
  from the fresh one at the same zoom; a run without a renderer (replay, tests) never
  bakes and keeps corpses as entities. `Telemetry.baked` counts the baked,
  `Census.corpses` the fresh; entity growth stops at «alive + fresh». The chunk field
  the baker feeds is one instance of the shared **chunk field** (`silhouette/field.rs`,
  `PointField`): cell storage, the mesh-entity lifecycle, the budgeted rebuild pass and
  the «no bounds from vertices» rule live there — the corpse field is the adapter that
  stores its quads, pays the budget in cells and wipes on `WorldStarted`.
- **Demon look** (`demon/look.rs`) — the `Ember` glyph in a five-shade crimson → orange
  ring (`demon_tint`) plus a **halo**: a child entity (`DemonHalo`, the `Halo` glyph,
  three bodies wide, z −0.01) that inherits the devour pulse and dies with its parent.
- **Portal** (`portal.rs`, `assets/shaders/portal.wesl`) — a `Mesh2d` quad with a
  `PortalMaterial` (`Material2d`): a log-spiral vortex computed per pixel from
  `globals.time` — no spritesheet, no frames. Violet on purpose: red is demons, amber is
  panic, blue is water and tram. Its rim is **HDR** (> 1.0) so it blooms; under it a
  **portal stain** (the `Halo` glyph, dark violet, 2.6 portals wide) at `Z_PORTAL_STAIN`
  — above roads, below corpses.
- **Soul** (`human/soul.rs`) — a golden HDR spark (`SoulMote`) released by the kill
  (`demon::behavior::kill_human`, called from `chase`) at the victim's position, rising 6 m over 1.4 s of sim time and fading; it is
  the visible side of `Telemetry::killed`. Lives at `Z_SOUL` above every unit. Stepped
  and despawned in `FixedUpdate` (`rise_souls`, the tail of `HumanBehavior`) — a world
  entity may not be despawned from `Update`. Not the `Souls { earned, spent }` currency of
  `ROADMAP.md` — that is a separate concept, a resource the same kill (`kill_human`) will
  increment; the mote counts nothing and is only the visible side of the kill.
- **Bloom** (`post.rs`) — what makes every HDR colour above glow: the portal rim, the
  demon halos, the souls, and later spells. The setup and its threshold are under
  **Post-processing** in App lifecycle; the tuning — **ui-panels skill**.

## UI & debug

Summary; panel internals — **ui-panels skill**; the speed regulator — **sim-speed skill**.

- **UI input never reaches the world** — the panel sits over the map, so a click, drag or
  scroll that lands on it must not also drive the camera or anything in the world.
  `camera.rs::drag_pan` decides *in the press frame* whether the gesture belongs to the UI
  (`pointer_over_ui` over `HoverMap`) and holds that verdict until release; `zoom_to_cursor`
  runs under `not(hovering_ui)`. The rule and the idiom — **AGENTS.md**.
- **Two layers.** **HUD**, always on screen: run counters (`ui/stats.rs`) in the left
  column; the **right-edge column** (`ui/speed.rs`, the same flex column as the left
  one) with the telemetry + **Speed button** left of it and the **point inspector**
  (`ui/inspector.rs`) below the telemetry; the **City** select bottom centre
  (`ui/city.rs`), hotkey help (`ui/hotkeys.rs`), the agent **BRP** badge (`ui/brp.rs`).
  And **one settings panel**
  with four tabs (`ui/shell.rs`): **Map**, **Nav**, **Sim**, **Debug**. `Tab` (or the `-`/`+`
  button, or a click on the open tab) collapses it to the tab strip; the open tab and the
  collapsed flag are a persisted settings group (`UiShellState`). **Section order inside a
  tab is `SectionSlot`'s declaration order** (`sort_sections`), because the sections are
  spawned by one system per section plugin.
- **Point inspector** (`ui/inspector.rs`) — the HUD panel under the telemetry, the
  second child of the right-edge column (**cursor ui** in the author's requests is this
  panel plus its highlight layer): the camera
  line `zoom/x/y cx/cy` (moved here from the telemetry, read from screenshots by
  `tools/shot_coords`) and the live list of what the map draws under the cursor, from the
  **semantic index** (`map/inspect.rs::InspectIndex` — a `Grid` over the `MapData`
  features **plus the drawn road pieces** (`roads::DrawnPieces`: the verge's tile/lawn/
  yard composition, paving scraps, junction corner pieces — recorded by world entry and
  each full rebuild, at that build's verge zoom step, so a hit answers what the last
  build drew — verge zone included, wide-verge pieces following the rebuild's step,
  not the current zoom), built once per load; a change of `WorldMap` or of the road
  shape rebuilds it in full, a change of the drawn pieces alone — the base reads nothing
  else — only applies the piece pass (at world entry the load thread lands the base
  while still `Loading` and `spawn_map` the pieces a frame later: the piece pass, not
  the ≈200 ms full rebuild it used to pay), all ordered after `roads::rebuild_roads`, so
  the rebuild that a road shape edit triggers sees the new pieces at once (one full
  rebuild, not one on the stale pieces and a second one next frame); a road node or a
  structure whose point is not a number is not indexed, nor is an area ring, a
  road-area outline, a drawn piece or a way link with a vertex that is not a number —
  `prebuild` and `apply_pieces` check the frame (`finite_bounds`, a skipped link),
  since the grid panics on such a frame in a debug build; a
  hit carries the feature label and the z of the layer it draws in, top layer first; bare
  ground is **not** a hit —
  an empty list reads `-`). **The panel's state is one object**
  (`ui/inspector/state.rs` — hits, selection, the row window that follows it, pins
  with their colours, the working copy of the checkbox): its systems only turn
  events into the state's operations and draw what it answers, so the panel's
  rules — a pin only with the checkbox on, the window follows the selection, a
  map change erases the pins — are tested without an app (the `ui-panels` skill
  carries the traps and the label dictionary; the mechanism is the module doc of
  `ui/inspector/`). **When to recompute is a comparison of the whole input
  set** — the same state remembers the last set (the index generation, the gallery
  shift and viewport, the road style, the tree density): the hits remember the set
  they were computed on, a highlight layer the set it was drawn on. **Kerb parking pockets answer too** — `parking pocket
  (auto, tagged)` by the `parking:<side>` tag, `(auto, inferred)` by the sparse rule: they exist
  only as drawn geometry, so the index rebuilds their polygons on the nodal axis
  (`roads::pockets::kerb_pocket_outlines`, the same lift as the parked cars) and stores
  them itself — the one model answer computed on the drawn axis. **`]`/`[` cycle the
  selection** through the hits under the cursor — `]` forward, `[` backward, both
  wrapping (a recompute resets it to the top) — the selected hit's row and, with the
  highlight checkbox on (**on by default**, game and gallery alike — remembered between
  launches in the game, `InspectorHighlight`), the map layer both follow it. **`\` pins the selected
  hit** (highlight checkbox only — pin is part of the highlight; `\` on the same
  selection un-pins, **Backspace clears all pins**): it keeps a highlight of its own
  **after the cursor leaves** — a six-colour palette, orange first, the
  hover yellow not in it (a pin keeps its colour for life: un-pinning frees it
  for the next pin, survivors never recolour) — and the panel lists the pins under
  the hits list as an
  indent, a rule and one `p …` line per pin tinted its colour (the `p` lead keeps
  `tools/shot_coords` from mixing pins into the live hits); **hovering a pinned
  element hatches it yellow + its pin colour** instead of the plain yellow fill.
  Overlapping pins mesh
  into **one layer** with a **45° hatch** over the overlaps (screen-relative, stripes
  from the bottom-left to the top-right, a **zoom-adaptive width** — `pin_stripe`
  targets 14 logical px), its stripes cycling the colours of **all** the pins
  covering the region — three overlapping rotate three colours; each pin
  carries its **own dense border** (`PIN_BORDER_ALPHA` 0.85, `stripe * 0.25` wide,
  along its full contour), so an intersection reads as the borders crossing; a
  `WorldMap` change (city switch, gallery sample crossing) clears all
  pins. `InspectOrigin` — the
  world→map shift: zero in the game, in the roads gallery the shift of the **current**
  sample — the one whose viewport the cursor is in, else the framed one — so the panel,
  the highlight and `brp probe` all speak the current sample's map metres (`tools/osm_near`
  reads them directly). **`InspectViewport`** (`map/inspect.rs`, default `Whole`) is the cursor's viewport,
  written every frame beside the origin: `Inside` (the window in map metres — the panel is
  visible only while the cursor is inside it), `Outside` (between windows), `Whole` (the
  game: the whole map is one window). The **highlight layer** goes the opposite way of the
  panel — drawn at `map + InspectOrigin` (`LayerMesh::offset`) — and is clipped to the
  viewport (`InspectViewport::clip`): it never spills out of a sample window, even when
  the object is bigger. **A cursor over any UI panel stops being a map point**: the
  camera line reads `-/-`, the hits clear and the highlight despawns — the same
  `pointer_over_ui` gate the camera drag uses, because the world under a panel is not
  what the user is aiming at.
- **Knob** (`ui/knob.rs`) — a panel row **bound to one field of one resource**, in two
  shapes: `spawn_knob` (slider) and `spawn_cycle_row` (button that cycles a value).
  `app.add_knobs::<R>()` registers the label/thumb sync systems **once per
  resource**, however many knobs it has; the drag observer itself rides each slider row
  (the slider kit's spawn attaches it). **Use it for any panel row driven by a resource**;
  the Nav tab's rows are the deliberate exception, since their text is computed
  from several resources at once.
- **Widgets & theme** (`ui/theme.rs`) — the controls are first-party **`bevy_feathers`**,
  themed by `create_dark_theme()` with colour overrides only. The plaques are **translucent**
  over the map and the text is **brighter** than feathers': the panel keeps its legibility
  with type, not with an opaque fill. `PanelWidgetsPlugin` installs `FeathersCorePlugin` —
  **not** the `FeathersPlugins` group, since `TabNavigationPlugin` would let Tab+Space both
  press a button and pause the sim. Everything that is not a widget is coloured by **design
  tokens**; **no hand-written UI colours are left**. A **value row rests transparent**;
  **"active" is `ButtonVariant::Primary`**. Every container node comes from `ui_node` /
  `ui_row` / `ui_column`, which carry the `ThemedText` marker — every container *between a
  font source and a label*, that is; a root is the source itself (`InheritableFont` requires
  the marker) and stays a bare `Node`.
- **Shared kits** — `ui/slider.rs` (the layer under the knob kit) and `ui/rows.rs`
  (`spawn_value_row`; a row whose click does nothing gets `bevy::ui::InteractionDisabled`).
  **Use these, don't hand-roll a panel row.**
- **Debug tab** (`ui/debug/`) — the grid / doors / movepath / noise / **road network**
  (`DebugRoadNetwork`: every street its own colour, a dot on each seam) / **rut lines**
  (`DebugRutLines`: the lane axes with their two wheel lines at `RUT_OFFSET` in orange,
  the junction turn curves and tails in green — the two sources of asphalt wear, taken
  from the same road build as `RutLines`, never recomputed) / **OSM contours**
  (`DebugOsmContours`: the data before our passes, over the map) overlay rows — each
  bool toggle is a **`DebugToggle`** resource: the impl names the row label, and one
  `add_debug_toggle` line registers the row sync over `register_pref` — the
  `Camera start` and `Navtile` cyclers (global settings, deliberately not under a backend
  section), the **`Raw OSM`** cycler beside `Navtile` (**Raw OSM** above — a parse input,
  so it reloads the world) and **`reset`** (`prefs::ResetSettings`). The navmesh overlay is **one merged
  mesh** (per-tile entities once cost 330 k); the noise overlay is one CPU-built texture
  sprite. **The overlay hotkeys `N`, `G` and `M` carry no state gate — the gate stands on what
  reads the resource**: the layers under `in_state(AppState::Playing)` with a redraw on
  `OnEnter(AppState::Playing)`; the movepath gizmos (`movement::draw_move_paths`, the reader of
  `DrawMovePaths`) under the toggle alone — gizmos, no entity, and nothing to draw while no world is
  up — so a press while a world loads lands on the world that comes in and persists in `settings.toml`
  (`debug.movepath`); `R` is gated on `AppState::Playing` because it rebuilds the world.
- **Camera start view** (`camera.rs`) — `CameraPositionMode` (`reset | save`, persisted):
  where the camera stands when the world comes up. **RR** (double R within 0.5 s) and
  `RestartEvent { to_portal: true }` go to the portal at `START_ZOOM` regardless of mode. A
  city switch always resets to the new portal.
- **Sim speed** (`sim_time.rs` + `sim_time/regulator.rs`) — Space pauses; `=`/`-` walk `SPEED_LADDER` (1-2-5-10-20-30);
  **`MAX_SIM_SPEED` 30× is a deliberate product cap**. **SimSpeed** `{requested, pipeline,
  affordable, effective, actual}` — a regulator throttles `effective` to what the machine
  carries, and `guard_frame_budget` hard-stops a frame's fixed loop at `SIM_FRAME_BUDGET_MS`,
  booking stripped ticks into **TickDebt**. **`actual` is the only honest reading.** Set speed
  over BRP with `res set SimSpeed .requested N`, never `brp speed`. The regulator's memory is
  reset by **WorldStarted**. **SimClock** — virtual seconds of the current world, zeroed by
  the same observer; compare states by `SimTick`, not by it.
- **Tunable resource** (`prefs.rs`) — a resource the user retunes from a panel, a hotkey or
  a BRP write. Three things are asked of one: persistence (a `bevy::settings::SettingsGroup`
  in `settings.toml`), the run condition **`retuned::<T>`** (`changed && !added` — where *added*
  means first inserted into the world: a re-insert through `insert_resource` marks a resource
  changed only, so `retuned` filters a condition's first run, never a later re-insert) gating
  whatever rebuilds on it, and — for a knob a garbage value can hurt — the
  **knob scale** (**`Scale`**): the group's fields are private, read through accessors and
  written through setters, and both fit the value into the slider's range, because the
  file and BRP reach a field through reflection, where no hook sits, and a reader must
  never decide for itself whether to defend against garbage.
  **The file is laid over the world once, in `PrefsPlugin::build`, before any schedule runs** —
  a restored group is never a writer during `Loading`: the load thread's `StyleSnapshot`
  (`OnEnter(Loading)`) and the world-entry gates read the same restored value — one exception:
  the road shape's four drawing knobs. The first `OnEnter(Loading)` precedes the `Startup` that
  seeds **RoadShapeOnMap**, so the cold-entry snapshot carries the default shape and no road
  rebuild follows (`retuned` is silent on its first run; the panel's first show is no writer
  either — its knob sync only reads). A knob written **during** `Loading` (BRP only) reaches no
  `retuned`-gated layer either — buildings, trees and fences like the roads: the condition is
  evaluated on every frame, `Loading` included, so its change window closes in the loading frame
  the write landed in, and world entry spawns the thread's meshes (for trees the set, the conifer
  field and the tree-row band are rebuilt from the live knobs, the crowns are not); only the car
  placement key, the fence zoom bucket and the polymesh key catch up
  (`loading::tests::a_knob_moved_during_loading_is_not_retuned_in_the_first_playing_frame`). Industry, the
  standing wagons and the tram lose nothing: they have no snapshot fields, and their entry is their own unconditional
  `rebuild_*` in the `OnEnter(Playing)` chain, meshed in the entry frame from the live resources — so a
  height mode written mid-load tilts the cylinders while the houses stay under the snapshot, until the next
  retune (`tests/map.rs`, links №149 and №167; the tram is then meshed once more by the first `Update` —
  the entry lays its `TramTracks` unconditionally for the rut overlay, and `retuned` would not filter that
  frame: the re-insert marks it changed, never added, link №169 — `layer-seam.md`). One wagon
  input is not live, though: the raw OSM level is read off the parse's snapshot
  (`MapData::knobs`), so a flip reaches the wagons through the reload it orders and never
  through `rebuilds_on` — one made in the frame that orders the reload needs no catch-up
  (the knob is a resource that lives through `Loading`, and `OnEnter(Loading)` reads it into
  the new parse), one made mid-load orders one more reload on the first `Playing` frame
  (`wagons::tests::reload`, link №171). And the first
  frame sees every group as added *and* changed — exactly what `retuned` filters
  (`prefs::tests::a_restored_setting_is_never_retuned`,
  `loading::tests::the_thread_snapshot_reads_the_panel_restored_from_the_settings_file`,
  `loading::tests::the_cold_entry_snapshot_carries_the_default_road_shape`,
  `shape::tests::the_seed_is_never_a_retune`). **The frame that orders a reload is still a `Playing`
  frame**: roads and cars skip their rebuild in it (`rebuilds_on` asks `city::world_reloading` —
  `RoadShapeOnMap` is both their input and a reload trigger); the other five layers need no guard,
  and a retune coinciding with that frame costs one mesh, which leaves with the scene
  (`roads/tests/guard.rs::a_departing_frame_wakes_the_tram_guard_only_on_a_coinciding_retune`; its step 4
  and `wagons::tests::reload::a_zoom_step_in_the_departing_frame_remeshes_once_and_leaves_with_the_scene`
  take a **zoom-step crossing** for the retune: `update_zoom_bucket` runs in that frame as in any other
  `Playing` one — the tram remeshes, the wagons' far step is empty so theirs is a despawn; the cars stay
  behind their guard, a fence crossing only queues a background build that the next world's entry
  discards. The step is a resource and survives `Loading`: the entry chain re-seeds every bucket from
  the re-placed camera (`seed_zoom_bucket`), and the camera is placed only on the new world's entry —
  a city switch never crosses a step by itself, it takes a wheel event in the very frame of the
  `City` write, which the panel rules out and only BRP can arrange, link №172). The
  sun in a condition is an input, never a leftover: a layer with a shadow reads it off the process
  global (`qwe_osm::sun`), never as a `mesh_*` argument
  (`wagons::tests::the_wagon_shadow_follows_the_sun`).
  Persistence is one call at the resource's own plugin —
  **`app.register_pref::<T>()`** (`init_resource` + `register_type` + `track_pref` at
  once; a forgotten member of the hand-written trio was a silent failure, and
  `tests/prefs.rs` pins the pairing, with the deliberate exceptions named there);
  `PrefsPlugin` is registered **after every plugin that owns settings groups** — the
  registry scan needs the earlier `register_type` calls; the only plugin after it,
  `QuitOnEscPlugin`, registers none. **In a worktree `settings.toml` is local** — `<checkout>/.settings/`,
  gitignored, seeded from the OS file on first launch — so parallel instances of the app
  don't overwrite each other's choices; the main checkout keeps the OS file.
  **`ResetSettings`** puts every group back to its `Default`, found
  through the type registry, **never a list**, so a new tunable is covered the day it is
  declared. **`SavePrefs`** is the one door to the library's save command — every save site
  (`save_prefs`, `ResetSettings`, both camera saves) queues it — and before handing over the
  file it clamps, by the same registry walk, every unsigned integer above TOML's `i64`: the
  file is written whole whenever any group changed, and `bevy_settings` serializes through an
  `unwrap()`, so one such value (only a BRP write brings one) used to crash the app on the
  next save from anywhere. A group is marked changed only when something was really clamped —
  that mark rewrites the file and rebuilds crowns, roads and buildings.
- **dev.rs** — `TakeScreenshotEvent` (BRP-triggerable) → `screenshot.png` (gitignored);
  **`OffscreenShotEvent`** → the same frame rendered into an **offscreen texture** by a
  camera of its own, with its own centre, zoom and size, and written without the window
  server: a locked screen or a covering window turns the ordinary screenshot solid black
  and this one still works. It carries the real camera's **bloom**, but nothing drawn as UI:
  UI renders to the default UI camera, and that one targets the *window*, so the panels
  **and the vignette** (`post.rs` draws it as a UI node) are out of the frame and its
  corners are lighter than the window's. `IsDefaultUiCamera` on the main camera names that
  camera outright instead of leaving it to bevy's fallback; it is not what keeps the UI out
  of the shot. A **differing zoom is applied to the user camera for the duration of the
  shot**, because the zoom-LOD layers keep one mesh for all views and read their step from
  that camera. The event itself moves it (a BRP event is applied in `RemoteLast`, after `Last`)
  and `capture_offscreen` puts it back in its seventh `Update`; the shot camera stands those
  seven `Update`s (six rendered frames, `WARMUP_FRAMES`). The zoom-LOD buckets follow the
  written zoom — on the way back in that `Update` or the next one, since `capture_offscreen`
  has no ordering edge to them. The way-back value is read off the user camera **at the
  event**, so a second shot inside the window would inherit the first shot's zoom — a known hole,
  on the deepening plan. The shot is the wheel's only fellow writer of the user zoom over BRP:
  like the wheel it can flip a bucket in the frame of a `City` write, at the same price;
  `tools/gallery_batch` never reaches it — it runs the roads example, which has no `AppState`, no
  `update_zoom_bucket` and sends no BRP. For the frames of a shot the
  world holds a **second `Camera2d`**, so every query for the user's camera filters by
  **`With<PanCamera>`** — a bare `Single<…, With<Camera2d>>` then matches two entities and
  is skipped silently.
  `SpawnTestWalkerEvent` for A/B path checks; frame-time diagnostics.
  **`ProbeLayersEvent` → `LayerProbe`** (`brp probe x y [r]`): what the map draws at a
  point — layers over it top-first with z, covering triangles and the nearest vertices —
  as one query, replacing hide-and-reshoot elimination and in-session temporary probes.
  The report ends with the **semantic index** section (the same hits the point inspector
  shows live): features of `MapData` at the point **and the drawn road pieces** — the
  verge's tile/lawn/yard, scraps, junction corners — with their layer z — the answer to
  "what *is* this" beside the layers' "which mesh draws it". Works in the roads gallery
  too (it inserts `WorldMap` and the probe's input resources itself).
- **Launch flags** (`src/flags.rs`) — the environment variables the app reads at launch
  (`BRP_PORT`, `QWE_PERF_*`, `QWE_POLYMESH_CHUNK_M`, `QWE_AGENT`) as one static table with
  no Bevy in it: some flags must act before `DefaultPlugins` is built, so a resource will
  not do. A row is a `Flag<T>` — its `Kind` says how the text reads — or a `Switch`; the
  environment is read **once**, `flags::read_all()` being the first line of `main.rs`, and
  a stand without `main` reads a row at its first use. **One refusal policy:** a value that
  does not read as what its flag needs fails the launch naming the flag and the value
  (`QWE_PERF_POP is not a whole number: "2O"`); an absent flag reads as `None` and the
  feature runs as without it. The refusal belongs at launch: `QWE_POLYMESH_CHUNK_M` is
  read on a background thread, where a panic would drown. The reader-facing list — the
  flags section of `.agents/live-app-project.md` — is held equal to the table by a test,
  both ways.
- **BRP** — `RemoteHttpPlugin` on port 15702; drive it via the `live-app` skill's `brp`
  script only.

## Naming conventions worth preserving

- **`*Tag`** — marker/state components (`HumanFleeTag`, `DemonDevourTag`, `CorpseTag`).
  **`*Plugin`** — one per feature module. **`on_*`** — event/observer handlers.
- **Пешки** — the user's word for humans/units in feedback; maps to `Human`.
- **Behavior module** — per-species state machine lives in `behavior.rs`
  (`demon/behavior.rs`, `human/behavior.rs`), separate from `systems.rs` (spawning,
  wander targets).
- **Hysteresis** — every enter/exit radius pair uses `RADIUS_HYSTERESIS = 1.5` on exit;
  keep new radii consistent with this pattern.
- **macOS occlusion throttling** — a fully covered window parks the main thread; fps and
  BRP timings are only meaningful with the window visible. Not a perf bug.

## Cross-references

- World-wide tuning constants: `src/settings.rs` (sizes, speeds, radii, spawn rates,
  the projection scale `METERS_PER_DEG_LAT`) — what belongs to the world as a
  whole, i.e. what more than one
  owner reads. The z-ladder is not one of them: the map's draw order is an invariant
  of the map, so it lives in `map/z.rs` with its assert block. **A number with exactly one owner lives beside that owner**, and "it is a
  constant" is not a reason to move it here. Not there: a number that *is* a rule of a
  decision ladder rather than a knob
  over it stays beside its `decide.rs` — `MAX_CHASERS_PER_TARGET` and the ×1.5/×0.7 switch
  factors in `demon/decide.rs`, `FLEE_STEP`/`FLEE_SPREAD`/`ESCAPE_MARGIN` in
  `human/decide.rs`. A constant both species declare moves to `settings.rs`
  (`WANDER_MAP_MARGIN`). A slider's `_MIN`/`_MAX`/`_STEP` range belongs to the resource
  whose field it bounds: the range is part of the model — it says which values that field
  may take, and the panel only renders it — the agent-radius range is exactly that and lives
  in `navigation/polymesh/`, where `PolymeshDebug::radius()` also clamps on read. Same split in the polymesh for the rest: the world-scale metres
  are in `settings.rs` under the `POLYMESH_` prefix (endpoint tolerance, map-edge
  margin, chunk sides), while the rules of the algorithm stay in `navigation/polymesh/` —
  `MAX_CHUNKS` (polyanya's layer-index width), the f32 tolerances (`SEAM_EPSILON`,
  `SEAM_QUANTUM`, `SIMPLIFY_EPSILON`, `WALK_*`), the search budget and `COST_SCALE`.
  Also not there: what a gizmo *looks like* and each visibility gate's own view margin —
  `MOVEPATH_COLOR`/`MOVEPATH_ARROW_TIP`/`MOVEPATH_VIEW_SCREENS` (`movement/systems.rs`),
  `DOOR_*` (`ui/debug/overlays.rs`), `VIEW_MARGIN` (`movement/mod.rs`) — they live beside
  the draw call or the gate, see `camera::Viewport::with_margin`. And not there either: the
  **geo anchor** — the `*_GEO_CENTER` per city and the `*_PORTAL_POS` hints live beside
  `City` in `city.rs`, its only reader; only `METERS_PER_DEG_LAT` stays, because it belongs
  to the projection rather than to a city.
  Detail — **species-behavior** and **navigation-deep** skills.
- OSM pipeline: `crates/qwe_osm_loader/src/{overpass,download,parse,snapshot,assemble}.rs`
  on top of `crates/qwe_osm/src/{model,buildings,network,meshing,layers}.rs`; in the game —
  `src/map/osm/{load_thread,assemble,ground_pockets,raw_osm}.rs`; rendering:
  `src/map/{meshing,spawn}.rs`. Detail — **osm-map skill** (`SKILL.md` is the map; its
  `references/` carry the parse passes, roads, parking and cars, the other layers,
  buildings, trees, doors, the tag coverage audit and the crown-algorithm write-up).
- Navigation: `src/navigation/{navmesh,astar,northstar,polymesh}`; movement/interpolation:
  `src/movement/`. Detail — **navigation-deep skill** (crowd and slots in
  `references/crowd.md`).
- World bring-up, restart, city switch: `src/{loading,restart,city}.rs`,
  `src/map/osm/load_thread.rs`. Detail — **world-lifecycle skill**.
- Determinism and replay: `src/rng.rs`, `src/determinism/`. Detail — **determinism skill**.
- Species behaviour: `src/human/`, `src/demon/`, `src/movement/wander.rs`, `src/spatial.rs`.
  Detail — **species-behavior skill**.
- Speed & regulator: `src/sim_time.rs` + `src/sim_time/regulator.rs`. Detail — **sim-speed skill**.
- UI: `src/ui/`, camera: `src/camera.rs`. Detail — **ui-panels skill**.
- Tests: the integration suites `tests/navigation.rs` (synthetic navmesh + hand-built
  `MapData`), `tests/spatial.rs`, `tests/movement.rs`, `tests/determinism.rs`,
  `tests/map.rs`; everything else is a **unit-test module beside the module it tests** —
  a `tests.rs` in the module's own directory —
  `navigation/navmesh/{raster,fill,gates,reach}/tests.rs`, `map/rail/tests.rs`,
  `map/zoom/tests.rs`, `sim_time/tests.rs`, … — three dozen of them today, in the parse
  crate too (`crates/qwe_osm/src/{seed,smooth,grid}/tests.rs`, …).
