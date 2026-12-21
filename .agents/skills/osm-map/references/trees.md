# Trees — planting and rendering

Detail behind `src/map/trees/planting.rs` and `map/trees/`. The crown drawing algorithm has
its own write-up in `tree-algo.md` next to this file; this one covers where trees
stand, how density works, and which resources restyle them.

## Planting

- **The planting is the game's, not the parse's.** Planted trees are world state, not a
  property of the map (decision 33), so `qwe_osm` leaves only the tag facts — tree rows,
  tree nodes, the area vectors — and `plant_trees` runs in the game, as **its own lane of
  the load thread** (`prepare::build_overlapped_world`, first wave, beside buildings and
  roads). The rest of the lane's story — who waits for it, the cost on every load, no
  second cache, the `RawOsm::Draw` level, the door outside the load thread
  (`WorldMap::planted`) — is decision 35 in `docs/decisions.md` and the module docs of
  `planting.rs` and `WorldMap`; the run after the ground pockets is `CONTEXT.md`,
  **Ground pocket**.
- **Trees** (`planting.rs::plant_woods`) — planted **only inside Wood polygons**,
  never across a whole park (avenues are separate, see **Tree rows** below):
  deterministic LCG seeded per wood polygon, rejection sampling
  inside the polygon. The clearances — kerb, wall from the **crown** edge, shore (a
  linear watercourse too, culverts excluded), the lawn — are the constants' own docs
  beside the function and `planting/index.rs`.
- **Standalone trees** (`planting.rs::plant_standalone`) — single surveyed trees from
  `natural=tree` nodes, planted **first**, before the forest and the rows; which nodes
  are dropped, and why a kerb-side tree survives, is the function's own doc.
- **Tree rows** (`planting.rs::plant_rows`) — avenues from `natural=tree_row`, walked
  along the polyline instead of sampled inside a polygon. Row trees land in the same
  planted set, so everything downstream — crowns, the merged shadow layer, the
  conifer field, the density prefix — applies without a line of new rendering code.
  - **A row carries a green band under it** (`spawn.rs::mesh_tree_row_band`, spawned by
    `spawn.rs::rebuild_tree_row_band`) — a ribbon
    of `TREE_ROW_BAND_WIDTH` (10 m) in `WOOD_COLOR` at `Z_TREE_ROW_BAND`. On the map an
    avenue is a wood one crown wide, and without the band its crowns hang over bare
    asphalt while every park tree stands on green.
    It is its **own entity**, not part of the merged `woods` mesh, because it carries the
    same three knobs the road ribbons do — **join, smoothing (Chaikin), casing**. The knobs are separate
    from the Roads section's on purpose: an avenue's polyline and a street's come from
    different data, and the band must read as *wood* even where the roads are left raw.
    Why the band is narrower than the crown reach and why its defaults differ from the
    roads' — the constant's and the function's own docs in `spawn.rs`, plus
    `TreeRowStyle::default`.
  - **Spacing comes from the data when the data has it** — and the *Row spacing* toggle
    decides whether we listen. On `OSM` (default) `TreeRow::spacing` (from `spacing`, or
    the row length spread over `count`) fixes the planting, and every tree of such a row
    gets `appears_at = 0`: the slider does not thin what the map already decided. On
    `slider`, or when the tags are absent, the row is planted at `TREE_MIN_SPACING` (the
    same physical floor as the forest) and thresholds come from the slider (the formula
    is `plant_rows`' own doc). A
    spacing that is not a positive finite number counts as absent — the parse never
    writes one, a hand-built map or a broken snapshot can; a non-finite ring or link is
    refused the same way, each at its own index.
- **Tree density** — base density is 1 / `TREE_AREA_PER_TREE` (410 m² of wood outline) at
  `TreeStyle::density == 1`; the slider multiplies it, and the whole range, default
  included, lives in `src/map/trees/planting.rs`,
  where the ceiling is computed from the planting; the resource only renders it. Planting
  runs once at the ceiling, so the planted set holds the densest forest and the slider
  only **shows a prefix** of it — never a replant, which would reshuffle every position
  and make the whole forest jump on each step.
- **The zoom caps the prefix too** (`trees.rs::TREE_LODS`, `TreeZoomBucket`, the
  `map/zoom.rs` mechanism; the table, its bounds and the Paris count behind the 0.2 m/px
  entry step — perf journal entry 13 — are `TREE_LODS`' own doc): from 0.2 to 3.5 m/px
  the density is `min(slider, 3)` (at density ≤ 3 nothing thins — the default 4.0 is
  capped to 3 there), beyond it `min(slider, 2)`. Because it is the same
  prefix, a crossing only drops the tail — standing crowns never move — and surveyed
  trees (threshold 0) stay on every step. The mesh build and the
  crown stream live in `map/trees/mesh.rs` (`trees.rs` keeps the styles, the LOD table
  and the rebuild chain; the names are re-exported from `map::trees`). The crossing is **not** a
  condition of the tree chain's `rebuilds_on` — it runs `stream_tree_crowns` (below) and
  `show_tree_lod` (`switches_on`, on `TreeLodShown`), which only flips `Visibility`;
  the set, the conifer field, the tree-row band and
  every mesh are left alone.
  - **Crown entities are streamed, not respawned at once and not kept hidden**
    (`CrownStream`, `stream_tree_crowns`, `TreeLodShown`; the batch sizes and the lag of
    the shown step are `CrownStream`'s own doc). The merged far chunks are
    built once and only toggled, but the near step's entities are a different matter:
    spawning 95 k of them on the crossing (Kaluga; Tula 16 k) was three or four heavy
    frames, and the first fix — keep them spawned and hidden on the far steps — was
    measured and rejected: an A/B of one binary (Kaluga, full zoom-out, paused, locked
    screen) gave `PostUpdate` 9–17 ms without them against 23–24 ms with them hidden,
    `main` 15–28 against 35–37 — every frame of the zoom-out paid for crowns nobody saw.
    Into the near step the crowns come in batches, hidden, and the shown step lags until
    the last one is in, so the merged crowns cover the ~24 frames (Kaluga; Tula 4) and
    nothing pops in piecemeal.
    The **merged chunks and shadow layers are warmed at world entry** (`begin_layer_warmup`
    + `warm_layers`, two frames; what the two frames do is `warm_layers`' own doc): the
    first crossing of a layer spawned hidden paid the render's preparation of ~3.5 M
    vertices — measured once per world at 0.9–10 s of frozen frames (a world opened on
    the near step, first crossing of 2.0 outward); the second identical crossing was clean.
    Side effect worth knowing: an `OffscreenShotEvent` that zooms from far to near
    captures on its sixth frame, before Kaluga's 24 batches are in — such a shot shows
    the merged crowns.
  - **Shadows by density band** (`step_counts`, `density_bands`, `TreeLodMask`,
    `TreeLayer`; the bands, their masks and their layers are `density_bands`' and
    `shadow_layers`' own doc). Before, the whole shadow mesh was rebuilt and uploaded
    on every crossing — Tula 1.3–4.6 M vertices (~183 MB), Kaluga 10–15 M (~600 MB) — for
    a prefix that differs only in its tail. Splitting the mesh changes nothing on screen:
    every tree shadow is one colour at one alpha, and alpha-blending one colour is
    order-independent, so overlaps darken exactly as they did inside one mesh.
  - **The far steps draw a thinned shadow** (`CrownVariant::far_shadow`,
    `crown.rs::shadow_templates`; the same shadow over the far crown's thinned ring —
    **The far crown** below — and the two layers per shared band are `shadow_templates`'
    and `shadow_layers`' own doc). Measured by the round-2 prototype: Kaluga's
    far shadow layer **14.9 M → 3.55 M vertices**, build 88 → 24 ms; area within ±10 % of
    the full shadow. Cost: the thin
    layers are built and held alongside the full ones (≈ +¼ of the shadow vertices).
  - **Shadows are chunked like the merged crowns** (`chunk_of`, `sorted_chunks`, the same
    `CROWN_CHUNK` 1 km squares; the no-seam rule is `shadow_layers`' own comment). A
    whole-forest mesh is never culled, so at
    the default view (0.4 m/px, a ~640 m frame) the GPU walked every shadow vertex of the
    city; now the frustum drops the chunks outside the frame — roughly nine in ten.
    Cost: up to 5 kinds × 48 chunks = 240 shadow entities instead of 5 (Tula 34 chunks,
    Kaluga 48), of which a step shows at most a third; a culled one costs a frustum test.
- **Crown detail by zoom** (`TreeLod::detail`, `CrownDetail`) — the near step draws
  `Full` crowns, an **entity per tree** over its variant's shared mesh; the two far steps
  draw `Merged` crowns: **no entity per tree at all**, the crowns baked into
  `tree_crowns` `LayerMesh`es, one per `CROWN_CHUNK` (1000 m) square of the map that
  holds a trunk, through `surface::spawn_layers` like every other layer.
  - **Why not merge the full crowns everywhere** — a full crown is ~1000 vertices
    (cotton 950–1200, conifer ~360, palm ~500); instanced, those vertices exist once per
    variant, merged once per *tree* — the arithmetic is `far_crown`'s own doc. So merging
    needs a light crown, and the light crown is only right where its detail is
    invisible anyway.
  - **The far crown** (`crown.rs::far_crown`, `CrownVariant::far`; the thinning step, the
    rings kept whole and the average colour are `far_crown`'s own doc). Measured: a
    step of 2 on the palm cut every spike and cost it 11 % of its area; grown by half the
    outline stroke, the silhouette's area stays within ±10 %. The merged crown serves the
    whole 0.2–3.5 range (entry 13): from 2 m/px the strokes are tenths of a pixel and the
    average is what the eye got anyway; at 0.2–0.6 they
would be 1–3 px, and their absence — a slightly softer, darker crown — is the
accepted price for dropping the entity step there.
  - **Why 1000 m chunks** — the culling arithmetic, the Paris vertex count and the
    `MAP_CHUNK` equality are `CROWN_CHUNK`'s own doc (`trees.rs`), and which layers chunk
    and which stay whole is `CONTEXT.md`, **Merged meshes**. Measured: the whole map is
    at most 8 × 6 = 48 draws (Tula 34, Kaluga 48) against ~120 instanced groups before.
  - **What it bought** (no vsync, paused, window unlocked; medians of 8–12 one-second
    samples): Kaluga at the full zoom-out **28.1–28.6 → 10.6–12.2 ms** a frame, entities
    85.6 k → 21.2 k; Tula 29.5 k → 21.2 k entities, its frame time within the noise
    (11–15 ms both ways — 8 k crowns were no longer its bottleneck). The bucket crossing
    **into** a far step stops respawning entities: the hitch frame went 88–114 → 44–76 ms
    on Tula and 633–906 → 371–573 ms on Kaluga (build 145–200 ms: 2.7 M merged vertices).
    What is left of the Kaluga hitch is mostly the **tree shadow mesh** — 10–14 M
    vertices for the whole forest, rebuilt and uploaded on every crossing — the next
    candidate (a light far shadow template, the same move). Crossing into the near step
    still respawned every crown (Kaluga ~750–800 ms, Tula ~130 ms). All three are gone
    since: the shadows are built once per band (above), thinned on the far steps, the
    merged far chunks stay in the world behind their masks, and the near step's crown
    entities are streamed in and out in batches (`CrownStream`, above).
- **The density ceiling is derived, not chosen** (`planting.rs`) — the saturation
  arithmetic behind `TREE_DENSITY_MAX` (**6.5×** today) is the constants' own docs. It is computed so
  that editing the spacing can't silently strand the top of the slider. Raising the ceiling
  beyond this does nothing; the lever for a denser forest is `TREE_MIN_SPACING`.
- **The appearance threshold** — the density at which each tree appears; the formula,
  the one-value `TreeSet` and the monotone prefix are its own doc
  (`map/trees/planted.rs`) and `CONTEXT.md`, **Planted trees**. The thinning is exact:
  the earlier hash-share thinning drifted ~20% sparse at 1× because it divided by the
  nominal ceiling the map never reached.
- **Asked vs planted** — the log line
  `trees planted: N of M asked, S standalone of K tree nodes, a/b/c/d in R tree rows
  (keep/slide x osm/slider) in T` is the health check: Tula plants 15 356 of 21 155 (73%).
  The shortfall is real and expected — the reason is `TREE_AREA_PER_TREE`'s and
  `TREE_DENSITY_HEADROOM`'s own doc. `ATTEMPTS_PER_TREE` (60) is the knob:
  doubling it from 30 bought +740 trees for +67 ms of load.
- **Planting is indexed, not scanned** — `blocked()` (is this spot taken by a building,
  road, pond, lawn?) runs once per rejection-sampling attempt, tens of thousands of times,
  and a linear pass over 7 475 buildings and every road was almost the whole planting cost
  (615 ms on Tula). The indices live in `src/map/trees/planting/index.rs`, the same idiom as
  `crates/qwe_osm/src/entrances/index.rs`, and carry their own docs.

## Rendering & styles

- **Tree crowns** (`map/trees/crown.rs`, algorithm write-up — `tree-algo.md` next to
  this file) — Watabou-style
  procedural trees: a jittered 12-gon **bloated** into a cloud outline (recursive
  outward midpoint extrusion), ink outline, dashed inner **bands** shaded away from the
  light, and a **long shadow** — the crown silhouette stretched ×1.4 at the default sun,
  along the sun's shadow axis, on `Z_TREE_SHADOW`. The per-shape shading, the conifer's
  `cone_outline` and the shadow kinds are `tree-algo.md`, §6 and §9, and the functions'
  own docs.
  **Shadows are one merged mesh** (`tree_shadows`, like `building_shadows`), not an
  entity per tree: a blended `Mesh2d` lands in the sorted `Transparent2d`
  phase, and a thousand of them sharing one z alongside the pawn sprites lose a
  random one or two per frame — the tree shadow visibly blinks. The
  trap is many items on **one** z, not a few items on distinct ones — so every merged
  layer has its own z, and a near-step crown's z is its draw group, not its index
  (`trees/mesh.rs::crown_z`; the batching arithmetic and its measurements are that
  function's own doc).
- **The canopy material — `CrownMaterial`** (`map/trees/canopy.rs`, shader
  `assets/shaders/crown.wesl`, registered as a `Material2dPlugin` in `map/mod.rs`) —
  the crown is drawn by a `Material2d` of its own rather than by `ColorMaterial`, because
  a flat fill is what made it read as clip art. The geometry is untouched (watabou draws
  the right *silhouette*); the ball, the leaf ripple, the `shading` uniform, the
  brightness slot and `CROWN_LOCAL` are the shader's and `canopy.rs`'s own docs, and
  the ink mix toward the foliage is the deliberate departure from watabou —
  `tree-algo.md`, §8. What the docs do not say:
  - the shade goes cooler and the light warmer, the same tint law as the roofs — a
    touch gentler, a canopy is not a roof slope;
  - a merged chunk bakes the tree's brightness into its **vertex colours**
    (`push_crown`: the shader's first step is `color × brightness`, and a linear
    interpolation commutes with a constant, so the pixel is the same).
- **TreeStyle** (resource, BRP-writable) — the watabou «Style settings → Trees» tab:
  the fields are on the struct (`map/trees.rs`), the panel is `ui-panels`'
  (`references/panels.md`, Map tab — Trees), and what a change rebuilds — `rebuild_trees`
  after `recompose_row_trees` when the toggles move the position set — is
  `rebuilds_on`'s own doc.
- **TreeRowStyle** (resource, BRP-writable, persisted; section `ui/tree_rows.rs`, Map tab,
  under Trees) — the avenue knobs, split from TreeStyle the way Buildings is; `enabled`
  removes both the row trees and the green band, the rest is **Tree rows** above and the
  struct's own docs, the panel is `ui-panels`', `references/panels.md`. Which sources
  end up in the planted set is captured by **`TreeCompose`** (`map/trees/planted.rs`;
  `CONTEXT.md`, **Planted trees**). Crown look is inherited from `TreeStyle`.
- **Conifer stands / conifer field** (`map/trees/conifer.rs`, `ConiferField` resource) —
  which trees of a `Mixed` forest are spruce: the stands, the mix jitter
  (`TreeStyle::noise_mix`), the quantile cut behind `conifer_share`, the resample chain
  and the noise debug overlay (`ui/debug/overlays.rs::sync_conifer_noise_overlay`) are
  the module's own doc; the noise sliders (`ConiferNoiseStyle`) and their panel are
  `ui-panels`', `references/panels.md`, the Noise section.
  - Species is **orthogonal to density thinning**: the quantile runs over all planted
    trees while the density slider spawns a prefix of them (`TreeSet::visible_count`), and that
    prefix is a spatially uniform subsample, so the share among spawned trees holds and a
    tree does not change species as the slider is dragged.

## Seeing every crown at once

`QWE_AGENT=1 cargo run --example tree_gallery` — the exhaustive gallery of crowns the game can
draw; the grid, the keys, `TREE_GALLERY_SHOT=path.png`, the panel's one knob that departs
from the game's value and the borrowed font are the example's own module doc
(`examples/demos/tree_gallery/main.rs`, `panel.rs`, `params.rs`), the knobs are
`CrownParams`' own doc. What the docs do not say:

- **When the crown pipeline grows an axis (a new shape, a new shadow kind), the gallery
  shows it without a line of its own, so the axis must be added there rather than in
  the example.** A cell is built by **`trees::crown_variant(shape,
  variant, style, params)`**, the same call `mesh_trees` fills its variant pool with.
- `CrownParams::default()` is field-for-field the constants the city is drawn with, which
  is what lets the whole `map::trees` test suite keep pinning the game without a single
  changed expectation.
