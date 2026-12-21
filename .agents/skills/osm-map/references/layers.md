# Other layers — water, yard, pitches, rails, tram, industry, wagons, fences

The layers that are neither roads, parking, buildings nor trees. Each bullet is a
`SKILL.md` Rendering bullet as it stood, moved here so the skill itself stays a map.

## Water

- **Rims** (`map/spawn.rs::push_area` over `MeshBuilder::push_inset_band`) — each area
  polygon is followed, in the same builder, by a gradient band along its outer ring and
  along every hole: `edge` colour on the contour, the fill colour at the far edge. The
  width clamp, the side of a hole's band and the push-order rule are the two functions'
  rustdoc. **Water is not rimmed** — see **Shoal**.
- **Shoal** (`crates/qwe_osm/src/layers/water.rs::mesh_water_areas`, the `water` layer at `Z_POND`) — the
  light shallows of area water, as a **distance field to the nearest bank**: the colour at
  a point depends only on how far the nearest bank is, `WATER_SHORE_COLOR` on it and
  `WATER_COLOR` at `WATER_SHORE_WIDTH` (6 m). Why it replaced a rim, the nested offsets
  and the band assembled from rings are the module's rustdoc.
  - **Union first** (`i_overlay`, NonZero), **the bands of the water gaps in that same
    union** (`split_channels`, under **Waterways** below). **The union is an intersection
    with the map** (the `min..max` window, inflated by `WATER_CLIP_MARGIN` 50 m — wider
    than the shoal, so the shoal along the cut lies off the map): Overpass hands a lake's
    multipolygon over whole, and meshing every shoal band of a 38 km lake mostly outside
    the map hung `spawn_map` for minutes; clipped, 30 ms. Never drop the clip.
- **Waterways** (`crates/qwe_osm/src/layers/water.rs::mesh_water_lines`, the `waterways` layer at `Z_WATERWAY` 2.02,
  `SurfaceKind::Water`) — the open channels, two decisions deep:
  - **Water lies over every road ribbon and under the bridge shadow — both layers**:
    area water at `Z_POND`, the channels a hair above it — **CONTEXT.md's z-layers
    invariant** owns the rule, its reason and its price. Guardrail: stray blue over the
    roads can be the polygon, not the ribbon — lifting the `waterways` layer alone proves
    nothing.
  - **The mouth. The gap.** The cut at every bank with the reach past it, and the
    stretch cut at both ends whose band goes to the area water's union
    (`CONTEXT.md`, **WaterLine**), are the module's rustdoc (`split_channels`,
    `mesh_water_lines`, `WaterIndex::open_runs`); the cut is one for both layers, so
    «где кончается полигон» must have one answer, not two.

## Ground

- **The yard** — what stops the city from being a beige sheet with buildings on it.
  - **Worn paths were tried here and removed.** A straight 1.1 m strip of bare earth from
    every OSM entrance to the nearest kerb — the desire lines — looked bad on the city
    and was taken out by the author's call; the commits describing it (`map/paths.rs`,
    `Z_WORN_PATH`) are history, not a missing file.
    Don't reintroduce a straight door-to-road strip. The uniform-grid index stays — it is
    the door generator's own (`crates/qwe_osm/src/entrances/index.rs`), extracted while this layer
    existed and its only surviving trace; it has since become `crates/qwe_osm/src/grid.rs::Grid` (**The uniform grid** in `SKILL.md`).
- **Pitches** (`map/pitch.rs`) — sports and children's grounds, the thing a courtyard is
  actually *made of* on an aerial photo. One surface layer at `Z_PITCH` 2.005 and one
  markings layer at 2.006 — a whole 0.001 apart, since a z-step under that is not worth
  trusting to the depth buffer — the parking pair's shape exactly: the paint is flat
  `ColorMaterial`, the surface carries `SurfaceKind::Ground` (a neutral mottle — a
  football field must not get the street's asphalt grain). The kind, the colours, what
  is marked and when are the module's own doc and `CONTEXT.md`, **Pitches**.

## Rails and tram

- **Rail layers** (the drawing — prism, LOD table, crossing deck — in
  `crates/qwe_osm/src/layers/rail.rs`, its own zoom LOD like the tram's; `map/rail.rs` in the
  game holds the zoom bucket resource, the z places and the spawn) —
  the **track**, not a map
  symbol: a ballast prism, ties across it and two steel rails on the gauge. Three merged
  meshes for a ground track (plus the level-crossing deck between ties and steel, and three
  more for a track on a bridge — both below), `RailLayerTag`; their places in the
  ladder, and why three meshes rather than one, are `map/z.rs`'s doc and the module's.
  - **`RAIL_LODS`** — five buckets over the camera zoom range, and they change the
    *drawing*, not its size (the rungs, the screen-size floors and the dash's contrast
    floor are the table's and the tests' rustdoc). The second number that must hold
    across buckets is the **tie duty cycle**, ~40% (the real 0.26 m in 0.65) — measured
    live: at 31% the ties stop being a texture, become sparse marks, and the two white
    rails outweigh them into a ladder.
  - **What a bucket costs**: meshing cost rises by an order of magnitude from the
    coarsest bucket to the deepest (measured on the `rail meshing:` log line), paid once
    at world entry (**Zoom buckets** in `SKILL.md`) — and it is still the cost a denser
    tie step would multiply, so treat bucket 0's 65 cm as the floor.
  - **Track bridges** — `RailLine::bridge` (`bridge=*` except `no`, read in
    `parse_way`). Such a track is drawn in three layers of its own,
    `rail_bridge_ballast` / `_ties` / `_steel`, **without a shoulder** and with its bed
    capped at `rail::deck_width`; the z places, the butt cap and their reasons are
    `map/z.rs`'s and `push_tracks`' docs. The slab and
    parapet edges of a *neighbouring* deck stay visible where they overhang the
    neighbour's ramp past the seam — that is the decks' real outline, which the round cap
    painted over. The slab, parapet and shadow
    under it are the road layer's (`roads.md`, **Bridge layers**). A bridge track never
    forms a **level crossing**, is never a **rail gap** end (`crates/qwe_osm_loader/src/parse/rails.rs::free_ends`),
    and holds no **standing wagons**. It does keep its **car keepout**
    (`cars/rails.rs`).
  - **Level crossings** (`rail::mesh_level_crossings`, layer `rail_crossings`) —
    where a ground track crosses an at-grade street, found by geometry and laid by the
    road layer; the function's rustdoc says why it is the road's. The rail layer has no `RoadShape` and should not grow one; the road layer has it
    and already rebuilds on it. The price: the deck stays on every zoom bucket, over the
    dash sign too (on the last bucket the 9 m `min_bed` ballast sticks out of the 6.1 m
    deck by ~1.5 m a side, about a pixel there).
- **Tram** (the drawing in `crates/qwe_osm/src/layers/tram.rs`; `map/tram.rs` in the game
  holds the toggle, the zoom bucket resource and the rebuild — its own module so a zoom-LOD
  step never rebuilds the road/rail meshes) — a thin blue line with perpendicular cross ties, the
  Yandex/2GIS convention; `TRAM_COLOR` is the only thing separating the two (Yandex dark
  red, 2GIS blue) and we take 2GIS's blue, since red on this map already means kremlin
  wall. Line and ties share one colour, so both go in one mesh (`TramLayerTag`, `Z_TRAM`
  2.6 — above the rail steel at crossings, name `tram`) — self-overlap costs nothing,
  and there is no dash layer for a tram. The zoom LOD (`TRAM_LODS`), the fixed style and
  `TramStyle` — the one-row toggle, off by default, deliberately not a field of
  `RoadStyle` — are the two modules' rustdoc. `RailLine::width` from parse is ignored for
  trams. **The tracks are the laid ones, not `MapData::rails`**: `rebuild_tram` reads the
  `TramTracks` resource the road build writes (`roads.md`, **Laid tracks**), and the layer
  is meshed twice on entry (`layer-seam.md`, **When a layer rebuilds**).

## Industry, standing stock, fences

- **Industry** (drawn in `crates/qwe_osm/src/layers/industry.rs`; `map/industry.rs` is the game's
  adapter — the toggle, the height mode's answers, names, z and materials) — the industrial
  belt. Five layers from two sources (`Structure` and `PipeLine`, see **MapData — the parsed
  model** in `SKILL.md`). What the layer draws and why — the cylinder «like a house», the
  sweep, the near half of the wall, the rim, the pipeline — is the crate module's
  rustdoc; the toggle, the gate and the entry are the adapter's and `layer-seam.md`,
  **When a layer rebuilds**. **One registration carrying all three conditions, never three registrations** — this
  is the layer the rule is written from; the rule itself lives once, on `roads::rebuilds_on`'s
  doc.
- **Standing wagons** (`map/wagons.rs`) — the same generator as the cars, aimed at the one
  place that stayed empty: a station throat. On a photo half of it is standing stock, and
  without that the yard reads as a track diagram.
  - **But service track is not a station, and density follows the place.** What says it
    is **the fan** — the module's doc (`Fan::width_at`, `FAN_FILL`). **Rejected:
    `railway=station` / `landuse=railway`** — neither is in the query (a
    `QUERY_VERSION` bump), and a station node does not say where the station ends.
  - **Rakes, not rows**: `RAKE_MIN..=RAKE_MAX` cars coupled at `COUPLED_GAP`, then
    `GAP_MIN..GAP_MAX` of empty track, seeded from the track's first point
    through the shared `seed::seed_from_point`. The rake length is a **count** — as `f32` bounds the pair
    was half-open and the truncating cast ate the 16-car rake, and `range` itself rounds
    up to the outer bound on some generator states (the rustdoc of `Lcg::range`,
    `crates/qwe_osm/src/seed.rs`).
  - **The shadow is the point**: a 3.8 m body against a 13.9 × 3.1 m footprint throws its
    shadow by the same `shadow_length_scale()` as the buildings — 3.8 × 0.6 ≈ 2.3 m under
    the default 59° sun, half a wagon's length once the sun drops to 30° and a whole one at
    the 15° minimum — and that is what makes a rake read as solid objects rather than paint.
  - The walk along the whole track, its own zoom bucket, the raw-OSM level and the entry
    are the module's doc; the frame that orders a reload is `layer-seam.md`, **When a layer
    rebuilds**.
- **Fences** (drawing in `crates/qwe_osm/src/layers/fences.rs`, the world side —
  `map/fences.rs`) — `barrier=fence|wall|retaining_wall|hedge`, a thin ribbon **and its
  shadow**, and the shadow is the point.
  - **`FenceLine` is a separate type, not `WallLine` with a flag.** A fence blocks the
    navmesh **with gaps** at its physical 0.3 m, not at the drawn width (pure decoration
    would strand nobody, but the gaps and the default gates answer that argument; the
    measurement is in the navigation-deep skill), and **the gaps are drawn as gaps**, by
    the author's call. The gaps are recomputed on every rebuild (`fence_gaps`, 8.7 ms on
    Tula) rather than cached: the layer rebuilds on a zoom crossing or a settled sun, not
    per frame.
  - **And the stretch under a bridge is not drawn at all** (`qwe_osm::fences::BridgeDecks`),
    the one place the drawn fence and the blocking one part on purpose; the capsule, the
    reserve and the boolean on the shadow are the rustdoc of `fences/decks.rs` and
    `layers::fences::push_shadows`.
  - **A see-through fence casts no shadow** (`FenceKind::Railing` — every `fence_type`
    in `SEE_THROUGH_FENCES`; the list and the mixed case are `fence_kind`'s rustdoc). The
    case that brought it: a metre-high `metal` median railing swept a solid 2 m shadow
    onto the asphalt and read as a dark bar between the carriageways. Navigation does not
    look at the kind — the band is the same 0.3 m.
