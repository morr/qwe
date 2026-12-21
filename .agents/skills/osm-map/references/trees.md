# Trees — planting and rendering

Detail behind `src/map/trees/planting.rs` and `map/trees/`. The crown drawing algorithm has
its own write-up in `tree-algo.md` next to this file; this one covers where trees
stand, how density works, and which resources restyle them.

## Planting

- **The planting is the game's, not the parse's.** Planted trees are world state, not a
  property of the map (decision 33), so `qwe_osm` leaves only the tag facts — tree rows,
  tree nodes, the area vectors — and `plant_trees` runs in the game, as **its own lane of
  the load thread** (`prepare::build_overlapped_world`, first wave, beside buildings and
  roads; about 0.2 s on Tula and 0.43 s on Paris). Only two lanes wait for it — the small
  lane (crowns and the conifer field over the planted set) and the inspector index; the
  navmesh, the buildings and the roads start with it. The set is composed from its result
  under the style snapshot's `TreeCompose` before those two readers start, and nothing is
  cached: every load pays the planting again (decision 35 — no second cache; it is absent
  from the snapshot file since form 7). It runs on the **assembled** map, after the ground
  pockets, so a forest tree avoids the meadow a pocket grows. `RawOsm::Draw` is its rule
  now: the generated trees (forest and avenues, under every layout) are not planted at
  all, the surveyed nodes stay. Outside the load thread the door is `WorldMap::planted`
  (the roads gallery assembles its maps synchronously); `WorldMap::new` is a world without
  trees. The health line is the lane's own: `trees planted: N of M asked, …`.
- **Trees** (`planting.rs::plant_woods`) — planted **only inside Wood polygons**,
  never across a whole park (avenues are separate, see **Tree rows** below):
  deterministic LCG seeded per wood polygon, rejection sampling
  inside the polygon, never on buildings or within `TREE_KERB_CLEARANCE` (0.5 m) of a road
  edge (park alleys count as roads) or `TREE_WALL_CLEARANCE` (1.5 m) of a building wall,
  the latter measured from the **crown** edge. Also rejected inside water or within
  `TREE_SHORE_CLEARANCE` (3 m) of a shoreline — a pond is drawn *over* the park fill, so
  an unfiltered tree grew out of the water — and anywhere inside a Grass or Sand polygon
  (a lawn is a lawn; overhang from a neighbouring tree is fine). The same shore clearance
  applies to a **linear** watercourse, measured from the ribbon edge (`NearbySegments`,
  the per-segment index shared with roads); culverts are excluded, since above a pipe
  there is ground and a tree on it is legitimate.
- **Standalone trees** (`planting.rs::plant_standalone`) — single surveyed trees from
  `natural=tree` nodes, planted **first**, before the forest and the rows, so both keep
  `TREE_MIN_SPACING` from them via the shared `Occupied` grid. A node is dropped when the
  procedural planting already covers it: inside any Wood polygon, or within
  `TREE_MIN_SPACING` (6 m) of a `tree_row` centerline. Also dropped when
  `Obstacles::solid` (in a building or water), when the trunk stands on a road bed or
  its casing (`Obstacles::on_road` — our synthesized roads are wider than real ones, so
  a pavement tree routinely lands "in the asphalt"), or on `Occupied::crowded` (a
  duplicate node). Kerb-side and lawn trees survive: unlike the road clause of
  `blocked`, `on_road` has no crown gap — the same reasoning as
  `TreeRowPlacement::Keep`. Every standalone tree gets
  `appears_at = 0` (a surveyed tree is visible at any density), radius from
  `diameter_crown` or rolled in the forest range from an LCG seeded by the node's own
  coordinates. They ride in front of the forest in the planted set, so everything
  downstream needs no new code.
- **Tree rows** (`planting.rs::plant_rows`) — avenues from `natural=tree_row`, walked
  along the polyline instead of sampled inside a polygon. Row trees land in the same
  planted set, so everything downstream — crowns, the merged shadow layer, the
  conifer field, the density prefix — applies without a line of new rendering code.
  - **A row carries a green band under it** (`spawn.rs::mesh_tree_row_band`, spawned by
    `spawn.rs::rebuild_tree_row_band`) — a ribbon
    of `TREE_ROW_BAND_WIDTH` (10 m) in `WOOD_COLOR` at `Z_TREE_ROW_BAND`. On the map an
    avenue is a wood one crown wide, and without the band its crowns hang over bare
    asphalt while every park tree stands on green. The band is deliberately narrower than
    the full crown reach (12 m) so crowns overhang its edge — otherwise the eye reads the
    stripe instead of the trees. It sits just above `Z_WOOD` and therefore *under* alleys
    and roads, exactly as the wood fill does inside a park.
    It is its **own entity**, not part of the merged `woods` mesh, because it carries the
    same three knobs the road ribbons do — **join, smoothing (Chaikin), casing** — reusing
    `roads::push_ribbon` / `qwe_osm::smooth::smooth_path` / `qwe_osm::model::casing_width` verbatim. The knobs are separate
    from the Roads section's on purpose: an avenue's polyline and a street's come from
    different data, and the band must read as *wood* even where the roads are left raw.
    Defaults differ from roads accordingly — smoothing `Light` (a street may turn a
    corner, a wood never does) and casing off (a second green outline reads as one more
    path alongside the avenue).
  - **Spacing comes from the data when the data has it** — and the *Row spacing* toggle
    decides whether we listen. On `OSM` (default) `TreeRow::spacing` (from `spacing`, or
    the row length spread over `count`) fixes the planting, and every tree of such a row
    gets `appears_at = 0`: the slider does not thin what the map already decided. On
    `slider`, or when the tags are absent, the row is planted at `TREE_MIN_SPACING` (the
    same physical floor as the forest) and thresholds come from the slider, below. A
    spacing that is not a positive finite number counts as absent — the parse never
    writes one, a hand-built map or a broken snapshot can. So can a ring or a link with
    a vertex that is not a number: the obstacle indices, the woods grid and the row
    grid skip such a frame and such a link; the node itself is refused earlier —
    `inside` fails on it.
  - **Spacing is derived from the forest, not chosen.** A wood at density `d` holds one
    tree per `TREE_AREA_PER_TREE / d` m², so its neighbours sit roughly `√(410/d)` apart —
    `row_spacing_at(d)`. A row targets exactly that, so the threshold of slot `n` is
    `density_for_row_spacing(length / n)` = `n² · 410 / length²`. The **square** is the
    whole point: the wood is two-dimensional and a row is one-dimensional, and the earlier
    linear formula (a flat 9 m at `d == 1`) made every avenue about twice as dense as the
    park beside it — a solid green sausage next to a sparse wood, and it pinned the row to
    `TREE_MIN_SPACING` at slider settings where the forest never comes near that floor.
  - **Ranks are bit-reversed** (van der Corput, `scattered_ranks`). On a line the "first
    n in order" is its *beginning*, so a natural order would show half the avenue and
    half bare ground. Reversing the index bits makes every prefix spread over the whole
    row while keeping thinning monotone.
  - **`TreeRowPlacement`, a toggle in the Tree rows section.** The section holds the
    Bevy-facing twin `TreeRowPlacementKnobs` (`map/trees.rs`): the model's enum is a plain
    value, the twin carries the setting role and the row labels, and `tree_compose` converts
    one into the other. Road widths here are
    *synthesised* from the highway class (8–16 m) and know nothing about real kerbs, so a
    mapped avenue routinely lies inside our road polygon. **`Keep`** (default) trusts the
    OSM position and rejects only what can never be right — inside a building or in water
    (`Obstacles::solid`); the full check would erase exactly the boulevard rows the
    feature exists for. **`Slide`** runs the full `Obstacles::blocked` and walks a
    blocked tree forward along the row in 1 m steps, at most one planting step, then
    gives up on it. Both respect the forest's `Occupied` grid, so a row crossing a wood
    never stacks on a forest tree.
  - **Every layout is planted at load.** `TreeRowLayout` = placement × `osm_spacing`, and
    both axes move *positions*, so all four combinations are planted up front into the
    world's `PlantedTrees` (`RowTrees`, `map/trees/planted.rs` — `references/model.md`);
    flipping either toggle only recomposes the set
    (`PlantedTrees::recompose`) plus a
    conifer resample (`trees::recompose_row_trees`).
    Planting on click would mean rebuilding `Obstacles` — index grids over ~7 000
    buildings and every road — which is far too expensive for a UI toggle; four passes
    over a few hundred rows are not. The load log prints all four counts.
- **Tree density** — base density is 1 / `TREE_AREA_PER_TREE` (410 m² of wood outline) at
  `TreeStyle::density == 1`; the slider multiplies it, `TREE_DENSITY_MIN` (0.25) …
  `TREE_DENSITY_MAX`, step 0.25 — the whole range, default included, lives in `src/map/trees/planting.rs`,
  where the ceiling is computed from the planting; the resource only renders it. Planting runs once at the ceiling, so
  the planted set holds the densest forest and the slider only **shows a prefix** of it —
  never a replant, which would reshuffle every position and make the whole forest jump on
  each step.
- **The zoom caps the prefix too** (`trees.rs::TREE_LODS`, `TreeZoomBucket`, the
  `map/zoom.rs` mechanism): the entity step engages **only below 0.2 m/px** (a crown
  2–6 m across is at least 10 px there; entry 13 — above that bound the whole city's
  crowns stood as entities on any zoom up to the old bound of 2.0, Paris 28.6k against
  ~200 a frame saw); from 0.2 to 3.5 m/px the density is `min(slider, 3)` (at density
  ≤ 3, incl. the default 1.0, nothing thins), beyond it `min(slider, 2)`. A 2–6 m crown
  is 1–3 px at the full zoom-out, where the `Wood` fill under it carries the forest, and
  every crown is an entity plus its share of the merged shadow mesh. Because it is the same
  prefix, a crossing only drops the tail — standing crowns never move — and surveyed
  trees (threshold 0) stay on every step. **`mesh_trees` builds every step at once** and
  takes no bucket: everything it returns — crown entities, merged crown chunks, shadow
  layers — carries the `TreeLodMask` of the steps that draw it. The mesh build and the
  crown stream live in `map/trees/mesh.rs` (`trees.rs` keeps the styles, the LOD table
  and the rebuild chain; the names are re-exported from `map::trees`). The crossing is **not** a
  condition of the tree chain's `rebuilds_on` — it runs `stream_tree_crowns` (below) and
  `show_tree_lod` (`switches_on`, on `TreeLodShown`), which only flips `Visibility`;
  the set, the conifer field, the tree-row band and
  every mesh are left alone. The bucket reaches the build only through
  `spawn_tree_meshes`, which spawns each piece visible or hidden for the current step.
  - **Crown entities are streamed, not respawned at once and not kept hidden**
    (`CrownStream`, `stream_tree_crowns`, `TreeLodShown`). The merged far chunks are
    built once and only toggled, but the near step's entities are a different matter:
    spawning 95 k of them on the crossing (Kaluga; Tula 16 k) was three or four heavy
    frames, and the first fix — keep them spawned and hidden on the far steps — was
    measured and rejected: an A/B of one binary (Kaluga, full zoom-out, paused, locked
    screen) gave `PostUpdate` 9–17 ms without them against 23–24 ms with them hidden,
    `main` 15–28 against 35–37 — every frame of the zoom-out paid for crowns nobody saw.
    So `spawn_tree_meshes` returns the placements and handles as a `CrownStream`
    (placements + the spawned entities as a **prefix** of them); on the way into the near
    step `stream_tree_crowns` spawns `CROWN_SPAWN_BATCH` (4096) a frame, **hidden**, and
    `TreeLodShown` — the step `show_tree_lod` shows, which only here lags
    `TreeZoomBucket` — stays on the far step until the last batch is in, so the merged
    crowns cover the ~24 frames (Kaluga; Tula 4) and nothing pops in piecemeal. On the
    far steps the step is shown at once (crown entities hidden in that frame) and the
    entities leave `CROWN_DESPAWN_BATCH` (16384) a frame. A world entry or a style
    rebuild at the near step spawns them all at once, under the loader or the edit.
    The **merged chunks and shadow layers are warmed at world entry** (`begin_layer_warmup`
    + `warm_layers`, two frames): a layer spawned hidden renders for the first time only
    on its first threshold crossing, and that frame paid the render's first preparation
    of ~3.5 M vertices — measured once per world at 0.9–10 s of frozen frames (a world
    opened on the near step, first crossing of 2.0 outward); the second identical
    crossing was clean. One warm frame shows every `MapLayer` of the trees, the second
    restores the mask visibility — the price lands under the loader.
    Side effect worth knowing: an `OffscreenShotEvent` that zooms from far to near
    captures on its sixth frame, before Kaluga's 24 batches are in — such a shot shows
    the merged crowns.
  - **Merged crowns are split by density band too** (`detailed_bands`): a far step with a
    lower cap hides the tail band's chunks instead of rebuilding. Bands run from the first
    trees of the set, so the tail band's chunks sit **above** the head's in z and a
    higher-numbered crown stays on top across bands as it does inside a chunk;
    `CROWN_CHUNK_Z_STEP` is 1/256 so 3 bands × 63 chunks fit `Z_TREE..+1`.
  - **Shadows by density band** (`step_counts`, `density_bands`, `TreeLodMask`,
    `TreeLayer`): step `b` draws the prefix `counts[b]`, the counts do not grow from
    near to far, so band `b` — trees `counts[b + 1]..counts[b]` — is drawn on steps
    `0..=b`. `mesh_trees` builds one `tree_shadows` layer per band on every rebuild (all
    steps at once, each on its own z, `TREE_SHADOW_Z_STEP` 1/1024 over `Z_TREE_SHADOW`),
    spawned with its mask and a `Visibility` for the current step; `show_tree_lod`
    flips them with `set_if_neq`. Before, the whole shadow mesh was rebuilt and uploaded
    on every crossing — Tula 1.3–4.6 M vertices (~183 MB), Kaluga 10–15 M (~600 MB) — for
    a prefix that differs only in its tail. Splitting the mesh changes nothing on screen:
    every tree shadow is one colour at one alpha, and alpha-blending one colour is
    order-independent, so overlaps darken exactly as they did inside one mesh.
  - **The far steps draw a thinned shadow** (`CrownVariant::far_shadow`,
    `crown.rs::shadow_templates`): the same shadow, from the same rolled height, laid
    over the far crown's thinned outer ring (`far_ring_step`, **The far crown** below) —
    the conifer's ring is untouched, so the fan template is the very same one and its
    union is not run twice. So a density band seen by both
    detail kinds gets two layers — full template for the `Full` steps, thin for the
    `Merged` ones — each with its own mask. Measured by the round-2 prototype: Kaluga's
    far shadow layer **14.9 M → 3.55 M vertices**, build 88 → 24 ms; area within ±10 % of
    the full shadow. From 2 m/px a
    shadow is a couple of pixels, so the ring's scallops are invisible. Cost: the thin
    layers are built and held alongside the full ones (≈ +¼ of the shadow vertices).
  - **Shadows are chunked like the merged crowns** (`chunk_of`, `sorted_chunks`, the same
    `CROWN_CHUNK` 1 km squares): every (band × template) layer is split into one mesh per
    chunk holding a trunk, each on its own z. A whole-forest mesh is never culled, so at
    the default view (0.4 m/px, a ~640 m frame) the GPU walked every shadow vertex of the
    city; now the frustum drops the chunks outside the frame — roughly nine in ten.
    **No seam**: a tree's shadow lies in its trunk's chunk only, so nothing is duplicated
    across a border (overlaps across it darken exactly as inside one mesh — the band
    bullet above). At most
    `2 × TREE_LODS.len()` kinds × 9 × 7 chunks fit `Z_TREE_SHADOW..+1` at
    `TREE_SHADOW_Z_STEP` 1/1024. Cost: up to 5 kinds × 48 chunks = 240 shadow entities instead of 5 (Tula 34 chunks,
    Kaluga 48), of which a step shows at most a third; a culled one costs a frustum test.
- **Crown detail by zoom** (`TreeLod::detail`, `CrownDetail`) — the near step draws
  `Full` crowns, an **entity per tree** over its variant's shared mesh; the two far steps
  draw `Merged` crowns: **no entity per tree at all**, the crowns baked into
  `tree_crowns` `LayerMesh`es, one per `CROWN_CHUNK` (1000 m) square of the map that
  holds a trunk, through `surface::spawn_layers` like every other layer.
  - **Why not merge the full crowns everywhere** — a full crown is ~1000 vertices
    (cotton 950–1200, conifer ~360, palm ~500), because the outline and the band strokes
    are ribbons with round joins; instanced, those vertices exist once per variant,
    merged they exist once per *tree*: 95 k Kaluga crowns × ~1100 × 36 bytes is gigabytes.
    So merging needs a light crown, and the light crown is only right where its detail is
    invisible anyway.
  - **The far crown** (`crown.rs::far_crown`, `CrownVariant::far`) is one fill: the
    outer ring thinned by an even step of `len / FAR_CROWN_RING` (32), rounded **down** —
    the cotton ring (144–188) comes out at 32–37, while the conifer (32) and palm (48)
    rings are kept whole: their vertices alternate spike/notch, and a step of 2 cut every
    spike at once (the palm lost 11 % of its area); grown by half the outline stroke (the full
    crown's silhouette ends on the stroke's outer edge, not on the ring — to ±10 % of
the silhouette's area), and painted with the full crown's **average colour** — foliage mixed toward
the ink by the share of the fill the strokes cover (`crown_builder` measures it,
`MeshBuilder::area_since`). The merged crown serves the whole 0.2–3.5 range
(entry 13): from 2 m/px the strokes (12 % and 6 % of a 2–6 m radius) are
tenths of a pixel and the average is what the eye got anyway; at 0.2–0.6 they
would be 1–3 px, and their absence — a slightly softer, darker crown — is the
accepted price for dropping the entity step there.
  - **Tint and ball light survive the merge** — brightness in the vertex colours, the
    crown-local coordinate on `ATTRIBUTE_CROWN` (the canopy material below).
  - **Draw order**: a chunk emits its crowns **in `TreeSet` order** (the order of the
    set, so a crown with a higher index lies on top — the per-index order the entities
    had before the draw-group z, without its `% 512` wrap), and triangle order inside one mesh *is* draw order. The
    chunks each get their own z (`CROWN_CHUNK_Z_STEP` 1/256, ordered by the chunk's
    place on the map — south row first, west to east), because crowns overlap across a
    chunk seam and an equal z would hand their order to the `Transparent2d` sort — the
    blinking trap of the shadows below. At most 9 × 7 chunks of each of the three density
    bands fit `Z_TREE..Z_TREE + 1`.
  - **Why 1000 m chunks**: the merged range starts at 0.2 m/px, where a 1600 px window
    is 320 m and a 1 km chunk does not cull at all — accepted, because the whole merged
    forest is ~1.5M vertices on Paris, an order cheaper than the entity step the chunks
    replaced there (entry 13). From ~0.6 m/px (a ~1 km frame) culling starts dropping
    whole chunks, and by 2 m/px the window is ≥ 3.2 km wide, almost half the 7.6 km map;
    a 1 km chunk is a third of such a frame, so a panned view still culls whole chunks,
    while the whole map is at most 8 × 6 = 48 draws (Tula 34, Kaluga 48) against ~120
    instanced groups before. Smaller chunks add draws at the full zoom-out, where there
    is nothing to cull; larger ones stop culling at all. Opaque map layers chunk too
    (`LayerMesh::into_chunks`) — at the same 1000 m cell (`MAP_CHUNK`), which is why
    the crowns' cell equals it: 1000 m is the map's one chunk size; translucent shadow
    sweeps, paint and crown layers stay whole.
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
  - **The draw-group z (`crown_z`) stays** — it is what batches the near step's entities
    into ~120 draws; the far steps do not use it.
- **The density ceiling is derived, not chosen** (`planting.rs`) — `TREE_MIN_SPACING` (6 m)
  caps how dense a forest can *physically* get: random placement with a hard-core exclusion
  saturates near `RSA_JAMMING_FRACTION / (π·(d/2)²)` trees per m² — one per ~52 m² at
  d = 6, i.e. ~7.9× the base. `TREE_PLANTING_DENSITY` is that number times
  `TREE_DENSITY_HEADROOM` (0.8, because the approach to saturation is asymptotic), and
  `TREE_DENSITY_MAX` is it rounded up to a slider step — **6.5×** today. It is computed so
  that editing the spacing can't silently strand the top of the slider. Raising the ceiling
  beyond this does nothing; the lever for a denser forest is `TREE_MIN_SPACING`.
- **The appearance threshold** — the density at which each tree appears. It is not a field
  of its own: the planted set is a **`TreeSet`**, and position and threshold enter it
  together through the single `TreeSet::push`, both arrays private and sorted ascending by
  threshold, so "same length, same order" cannot be broken from outside. Threshold is
  `(rank within its wood + 1) · TREE_AREA_PER_TREE / wood area`, so every wood contributes
  exactly its own share at any density, *including* woods that hit saturation and never
  filled their ask. Row trees carry their own threshold (see **Tree rows**), and a row
  whose spacing came from OSM carries `0` — it stands whole at every step of the slider.
  `TreeSet::visible_count` is a `partition_point` — thinning is
  monotone (a step up only adds trees) and exact, where the earlier hash-share thinning
  drifted ~20% sparse at 1× because it divided by the nominal ceiling the map never reached.
- **Asked vs planted** — the log line
  `osm parse: N trees planted of M asked, a/b/c/d in R tree rows (keep/slide x osm/slider)
  in T` is the health check: Tula plants 15 356 of 21 155 (73%). The shortfall is real and expected —
  a wood outline contains alleys, lawns and ponds where nothing can stand, and the last
  few percent of saturation costs unbounded attempts. `ATTEMPTS_PER_TREE` (60) is the knob:
  doubling it from 30 bought +740 trees for +67 ms of load.
- **Planting is indexed, not scanned** — `blocked()` (is this spot taken by a building,
  road, pond, lawn?) runs once per rejection-sampling attempt, tens of thousands of times,
  and a linear pass over 7 475 buildings and every road was almost the whole planting cost
  (615 ms on Tula). Candidates now come from uniform cell grids over the same padded AABBs
  (`NearbyAreas`, and `NearbySegments` — roads and watercourses indexed **per segment**,
  because a river's AABB spans the map; the cell carries the ribbon width, since the two
  sources index different vectors). They live in `src/map/trees/planting/index.rs`, the same idiom as
  `crates/qwe_osm/src/entrances/index.rs`; the precise tests behind the
  lookup are unchanged, so the planted set is identical.

## Rendering & styles

- **Tree crowns** (`map/trees/crown.rs`, algorithm write-up — `tree-algo.md` next to
  this file) — Watabou-style
  procedural trees: a jittered 12-gon **bloated** into a cloud outline (recursive
  outward midpoint extrusion), ink outline, dashed inner **bands** shaded away from the
  light, and a **long shadow** — the crown silhouette stretched ×1.4 along the 30°
  shadow axis on `Z_TREE_SHADOW`. Each shape shades its bands its own way, as watabou
  does: cotton by single edges through the RNG (`drawShaded1`), **conifer by chevrons
  with no RNG at all** (`drawShaded2` — base→spike→base in one deterministic stroke, so
  a tier is one unbroken zigzag on the shadow side and the lit side stays clean; the
  innermost band, lifted to the top, reads as the fir's tip), palm by whole leaves
  (`drawShaded4`). The conifer outline is built by `cone_outline`, which keeps every
  notch readable under the 12%-of-radius ink: a notch narrower than two strokes reads as
  a black needle inside the crown, one shallower than one stroke as a flat-topped bump —
  the first is opened by nudging the offending base vertex across its neighbours' chord,
  the second by a floor on spike height (watabou's `len^1.5` leaves short edges stubby).
  Cloud and palm skip the pass — their sub-stroke ripple is meant to melt into the ink.
  A tree's «height» `h` (`0.4 + 0.8·gauss3`, per crown variant) picks
  its shadow: long, or plain offset, or — for a conifer — the **cone fan** of shrinking
  silhouettes along the shadow (`drawConiferShadow`), unioned with `i_overlay` so the
  translucent copies never stack into double darkness. `TREE_VARIANTS` unit-radius crown meshes are reused
  across all trees; per tree — variant, quantized brightness tint and radius as
  `Transform::scale` (on the near zoom step; the far steps merge, see **Crown detail by
  zoom** below).
  **A near-step crown's z is its draw group, not its index** (`trees/mesh.rs::crown_z`): every
  (pool, variant, tint) group gets its own band of `1/128` above `Z_TREE`, and inside it
  a 2⁻¹⁸ micro-step by the tree's rank in the group (so no two crowns share a z, the
  blinking trap below). The reason is batching: `Transparent2d` sorts by z alone, the
  visible-entity order before it is parallel and chunked, so only an equal z range puts
  identical mesh + material next to each other, and only adjacent identical items batch
  into one draw. With `index % 512` neighbours in z were nearly always different
  variants — ~16 k draws on Tula at full zoom-out, ~120 now: 17.6 → 15.9 ms a frame on
  Tula, 58.8 → 28.6 ms on Kaluga (no vsync, paused). The price: where two crowns of
  different groups overlap, the group number decides which is on top.
  Geometry RNG is a deterministic Lehmer LCG (same family as tree planting).
  **Shadows are one merged mesh** (`tree_shadows`, like `building_shadows`), not an
  entity per tree: the silhouette template of each variant is baked into it with the
  tree's offset and radius. A blended `Mesh2d` lands in the sorted `Transparent2d`
  phase, and a thousand of them sharing one z alongside the pawn sprites lose a
  random one or two per frame — the tree shadow visibly blinks. One mesh, one phase
  item, no blinking (and one draw call instead of hundreds). It is now a few hundred
  merged meshes at most — one per density band × shadow template × 1 km chunk (see
  **The zoom caps the prefix too**) — each on its own z, which keeps the same guarantee:
  the trap is many items on **one** z, not a few items on distinct ones.
- **The canopy material — `CrownMaterial`** (`map/trees/canopy.rs`, shader
  `assets/shaders/crown.wesl`, registered as a `Material2dPlugin` in `map/mod.rs`) —
  the crown is drawn by a `Material2d` of its own rather than by `ColorMaterial`, because
  a flat fill is what made it read as clip art. The geometry is untouched (watabou draws
  the right *silhouette*); what the shader adds is what a canopy has from above and a
  drawing does not:
  - **the ball**: the side facing `map::sun_light` is `LIT` 0.20 brighter and the far
    side darker, plus a `RIM` 0.10 falloff by the **square** of the radius. It reads the
    crown-**local** coordinate — the mesh is unit-radius, so that vector *is* the
    direction from the trunk, and a crown entity needs no attribute for it. A merged far
    chunk has world positions, so there it rides `meshing::ATTRIBUTE_CROWN`
    (`MeshBuilder::with_crown_coords` / `push_crown`); `CrownMaterial::specialize` sees
    the attribute in the mesh layout and sets `CROWN_LOCAL`, so one material draws both;
  - **the leaf ripple**: `fbm3` at a `LEAF_SCALE` 0.9 m wavelength by **world** position,
    `LEAF_AMP` 0.16 of shade, so two neighbouring trees of the same variant are not
    copies of each other — **up close only**. `visible` fades the top octave out between
    0.225 and 0.6 m/px and the lower ones earlier, so from about 0.6 m/px the ripple is
    gone and same-variant crowns are twins again (the ball is lit off the local
    coordinate, which is identical for all of them). That is the intended trade: the
    defect this shader answers is «вблизи это клипарт»;
  - the shade goes cooler and the light warmer, the same tint law as the roofs
    (`vec3(0.30, 0.10, -0.25)` against the roof's `(0.35, 0.15, -0.30)` — a touch gentler,
    a canopy is not a roof slope).
  All four ride one **`shading`** uniform, fed from `settings::CROWN_SHADING` (1.0) by
  `CrownMaterial::of` itself. It is deliberately **not** a slider — the canopy is lit
  exactly as much as everything else on the map, and a knob for it would be a knob for
  «switch the sun off for trees» — so the zero case is unreachable and the shader does
  not branch on it.
  The per-tree brightness slot moved from a grey `ColorMaterial` into the uniform's
  **`brightness`** (never `tint`: in this project that word is the hue shift, as in
  `SurfaceParams::tint` and the shader's own local), so there are exactly as many
  materials as before (one per `tint_factors` slot) — for the crown entities. A merged
  chunk bakes the factor into its **vertex colours** (`push_crown`: the shader's first
  step is `color × brightness`, and a linear interpolation commutes with a constant, so
  the pixel is the same) and is drawn by the one app-wide `CrownMaterialHandle` at
  brightness 1 (`MaterialSpec::Crown`, created in `Startup` by `init_crown_material`,
  its `light` rewritten by `rebuild_trees`, which the settled sun already triggers).
  **The ink is mixed toward the foliage** by `INK_FOLIAGE_MIX` 0.62 in `crown_mesh`:
  from the air a crown has no outline, it has a shaded edge. This is a code-level mix and
  not a new `details` default on purpose — that colour is persisted, so a new default
  would never reach anyone who has already played.
- **TreeStyle** (resource, BRP-writable) — the watabou «Style settings → Trees» tab:
  `foliage`, `details` (ink), `variance` (brightness spread), `shape`, `conifer_share`
  and `noise_mix` (see Conifer stands below), `density` (planting multiplier, see Tree
  density above), plus the two source toggles — `woods` (forest polygons) and
  `standalone` (individual `natural=tree` trees). **TreeShape** is `Cotton | Conifer | Palm | Mixed` — cloud
  outline (`bloat`), spiky cone (`Spiker::simple`), bent fronds (`Spiker::bent`), and
  conifer stands among cloud crowns. Any change reruns `rebuild_trees` (despawn
  `TreeTag`, respawn from the planted set's positions); the source toggles
  additionally rerun `recompose_row_trees` first, because they change the position set
  itself rather than the look. The section lives in `ui/trees.rs`, first in the **Map
  tab** — cycling rows for the palette fields plus three slider rows: `Density`,
  `Conifer share` and `Noise mix` (the last two hidden outside `TreeShape::Mixed`).
- **TreeRowStyle** (resource, BRP-writable, persisted; section `ui/tree_rows.rs`, Map tab,
  under Trees) — the avenue knobs, split from TreeStyle the way Buildings is: `enabled` (rows
  on/off — removes both the row trees and the green band), `placement`
   (`TreeRowPlacementKnobs` — see Tree rows above), `osm_spacing`, and the band's `join` / `smoothing` / `casing`
  (see Tree rows above). Which sources end up in the planted set is captured by
  **`TreeCompose`** (layout + woods/rows/standalone flags, `map/trees/planted.rs`) — the
  composition `PlantedTrees` was built for rides with it, so `recompose_row_trees`
  re-merges only when the composition actually changed. Crown look is inherited from `TreeStyle`.
- **Conifer stands / conifer field** (`map/trees/conifer.rs`, `ConiferField` resource) —
  which trees of a `Mixed` forest are spruce. Conifers grow in **stands**: a patch of
  forest is conifer almost entirely, and between patches there is almost none. So the
  species is **not** a function of the tree's index in the planted set (that carries no
  geography and would scatter single conifers among the cloud crowns) but of an
  **fbm-simplex field of the trunk's world position** — neighbouring trees read nearly
  the same value and turn conifer together. The fbm parameters live in
  **`ConiferNoiseStyle`** (resource, persisted, BRP-writable): `wavelength` (default
  400 m sets the stand size, ~120–250 m across), `octaves`, `lacunarity`, `persistence`
  — tunable at runtime from the **Noise section** (`ui/noise.rs`, last in the Map tab;
  its knobs — not the section — are hidden while the `noise` overlay is off, and its own
  first row `Show` is that very toggle; ranges modeled on zxc's noise sliders; garbage
  values (BRP, an old settings file) clamp on read in accessors — `1/wavelength` on a
  zero fed `inf` into the noise positions, and unbounded `octaves` looped the resample
  for billions of iterations). The seed
  stays fixed, so a city looks the same every run.
  - The cut is an **empirical quantile** of the field's values at the trees, not a fixed
    noise level: fbm is bell-distributed, so «everything above 0.9» would give a share
    unrelated to the one asked for. The quantile makes `TreeStyle::conifer_share` an
    exact share at any noise parameters, and clustering is unaffected — the trees kept
    are still the ones on the peaks. 0 % / 100 % are special-cased to «nobody» / «all».
  - **Mix jitter** (`TreeStyle::noise_mix`, «Noise mix» slider next to Conifer share) —
    stands need not be solid: each tree's value gets `mix · jitter` added at resample
    time, where jitter ∈ ±0.5 is a position-hashed (murmur3 finalizer), deterministic
    per-trunk offset. It pushes trees across the threshold both ways — deciduous
    inclusions inside stands and lone spruces deep in deciduous masses, deeper the
    higher the mix. Baked **before** the quantile, so the share stays exact at any mix;
    hashed by **position**, not index, so composition toggles and density thinning never
    flip a standing tree's species. Mix 0 restores solid stands (test-pinned).
  - Values are sampled once per city in `build_conifer_field` (`WorldInitSet::Spawn`,
    before `spawn_map`); only the threshold moves when the share slider does. Noise or
    mix edits resample via `retune_conifer_field` in the rebuild chain (it no-ops when
    the field is already sampled for the current params — `ConiferField` remembers what
    it was sampled with, plus a `generation` counter the overlay uses as cache key).
  - Species is **orthogonal to density thinning**: the quantile runs over all planted
    trees while the density slider spawns a prefix of them (`TreeSet::visible_count`), and that
    prefix is a spatially uniform subsample, so the share among spawned trees holds and a
    tree does not change species as the slider is dragged.
  - The **noise** debug toggle (`ui/debug/overlays.rs::sync_conifer_noise_overlay`) shows the
    field as one CPU-built 512² texture sprite over the whole map on
    `Z_CONIFER_NOISE_OVERLAY`: grey ramp = field value, green = at or above the current
    threshold, i.e. the stands the current share will produce. Green also covers built-up
    areas — the field is defined everywhere, trees only grow in Wood polygons. The
    overlay draws the **un-jittered** field: at mix > 0 single crowns deliberately sit
    on the «wrong» side of the green boundary.

## Seeing every crown at once

`QWE_AGENT=1 cargo run --example tree_gallery` — the exhaustive gallery of crowns the game can
draw: `TreeShape::CONCRETE` (3 shapes with their own geometry; `Mixed` has none, it
resolves to Cotton/Conifer before the mesh is built) × `TREE_VARIANTS` (12), each cell
with its own shadow — long, offset or conifer fan, picked by the `h` rolled per variant,
which is why one row carries three different shadows. `H` toggles the shadow layer, `G`
cycles the ground under it (wood / park / pavement — the map's own three colors), `L`
the captions.

It is not a re-implementation: a cell is built by **`trees::crown_variant(shape,
variant, style, params)`**, the same call `mesh_trees` fills its variant pool with, and
the shadows go into one merged mesh through `push_template` exactly as the game's
`tree_shadows` layer does. The shadow template carries `SHADOW_COLOR` in its **vertices**
(as every other shadow of the map does), so the gallery's shadow material is a plain
blended `ColorMaterial` — the game's `MaterialSpec::Blend` — and not a coloured one.
`crown_variant` exists for this — when the crown pipeline
grows an axis (a new shape, a new shadow kind), the gallery shows it without a line of
its own, so the axis must be added there rather than in the example.

Its left panel drives **`CrownParams`** — every knob the crown geometry has, live:
base vertices, jitter, lobe (the "size" of the bump over an edge, and because both
`bloat` and `Spiker` grow their bump as the square root of edge/lobe, a *smaller* lobe
gives a *puffier* outline), bands, strokes, spike floor, shadow numbers, seed.
`CrownParams` lives in `crown.rs`; **its `Default` is field-for-field the constants the
city is drawn with**, which is what lets the whole `map::trees` test suite keep pinning
the game without a single changed expectation. The game itself passes
`CrownParams::default()` and grows no panel for them.

The panel carries one knob that is **not** `CrownParams` and **not** the game's value:
"Variance" in the `Цвет` group is `TreeStyle::variance`, and the gallery starts it at
**0** against the city's 0.35 — one flat green over every cell is what makes a shape
difference read, and set 5 was picked by eye in exactly that mode. That single departure
is why the reset button is labelled «Сброс» and not «Сброс к игре»: it restores the
gallery's own default — the game's geometry, the flat colour.

`CrownParams::seed` picks the **crown set**: same rules, a different `TREE_VARIANTS`
silhouettes. A single variant cannot be re-rolled — the set is one seed and the variant
its index within it — so a bad silhouette is dropped by changing the whole set. The city
runs on **seed 5**, chosen by eye in the gallery: set 0 had a conifer whose base vertices
landed too evenly, leaving low spikes (height grows as `len^1.5`) and one flattened
flank that read as a rendering fault among the other firs. The set stride is deliberately
not a multiple of the per-variant stride — with equal strides `BASE + seed·s + variant·s`
collapses to `BASE + (seed + variant)·s`, i.e. the seed slides the same row of crowns by
one cell instead of reseeding it, and a bad variant merely moves to its neighbour.

Knobs whose value differs per shape (12 base vertices vs 16 on a conifer, jitter 1/3 vs
1/4, band lift 0.15/0.12/0.1) are **multipliers**, not absolutes: one slider moves all
three shapes and keeps their proportions, where an absolute would erase the difference
and need three sliders per quantity. Absolute are only the quantities with no per-shape
value — stroke widths and the shadow geometry.

`TREE_GALLERY_SHOT=path.png` takes one frame and exits, the shared `gallery_shot.rs` the
roof, wall and car galleries use. The example has no remote endpoint, so that is the only
way a session can look at its own work on the crowns. The frame is rendered into a texture,
so it carries the scene without the UI panel.

Two things the panel had to borrow from the game rather than invent, and both are the
kind of thing that silently looks wrong: the widget kit (`qwe::ui::knob` over
`qwe::ui::slider` — the rows are `spawn_knob` with a `SliderBinding<Tuning>` per knob,
so the drag observer and the slider sync are the game's), and
the **font** — `apply_panel_font` lives in `UiPlugin`, which an example does not load, so
the panel inserts `InheritableFont` (feathers' Fira Sans + `PANEL_FONT`) on its own root.
Without it every label falls back to bevy's built-in font, which carries no Cyrillic and
renders the whole panel as tofu.
