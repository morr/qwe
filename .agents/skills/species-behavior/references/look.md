# Look: the silhouette atlas, blood and the portal

The drawing half of a pawn: `silhouette/` and `portal.rs`. `CONTEXT.md`'s **Look** section
owns the terms and the invariants — the atlas shape, the `custom_size` ownership, the
no-renderer `None` that is not an error, the per-species tints (`Attire`, `demon_tint`,
`corpse_tint`, the halo, the soul); this file is the mechanism and the measurements behind
them.

## The atlas

**One image for all `Glyph::COUNT` glyphs** — `CELL_PX` (128) per cell, one row, so
27 × 128 today — built once per process by `SilhouettePlugin` (`main.rs`) in `Startup`
(`build_atlas`): glyphs depend on neither the city nor the run, so neither a restart nor
a city switch rebuilds it, and the `Handle`s outlive every world. It logs a
`silhouette atlas: …` line with its own size and timing.

**The number of glyphs costs nothing per frame** — which is why the blood families are
ten variants each and not four. A cell is rasterised once at startup, a pawn picks its
glyph once at spawn, and the batch is still one texture; what grows is the build time and
the texture (a cell is 128 × 128 × 4 B ≈ 64 KB on mip 0, ~87 KB with its mips).

One image and not one per species **because sprites batch by texture**: humans, corpses
and demons interleave in y-sorted z, so a second texture would cut the batch at every
demon.

- **Cell 128 px, not 64** — at the closest zoom (0.05 m/px) a corpse cell is ~75 logical
  px, 150 physical on a retina display; at 64 the figure's limbs blur.
- **Signed distance with a one-pixel edge** (`EDGE_PX`): `texel()` returns *(shade,
  alpha)* per texel, where shade is a multiplier on the sprite colour — so one glyph
  serves every tint, and a pawn's colour never touches the texture.
- **Transparent texels carry the edge colour, not black**, or linear filtering would mix
  a black rim into the outline.
- **The mip chain is computed here**, 2×2 averaging down to 1×1 (`downsample`), and the
  image is sampled **linearly** even though the app runs on
  `ImagePlugin::default_nearest()`: a silhouette is a smooth figure, not pixel art, and a
  2–4 px dot off a 128 px texture sparkles at every step of a pawn without mips.
- **`Glyph`** — three lone shapes: `Disc` (human), `Ember` (demon: seven spikes, a bright
  core), `Halo` (the demon halo, the soul spark, the portal stain — any glow); and three
  **families that carry a variant number** — `Pool(i)`, `Spatter(i)` (blood) and
  `Corpse(i)` (the four poses). A family's cells sit **consecutively in atlas order**, and
  the cell index is **`Glyph::cell()`**, not the discriminant — that is what lets a family
  grow from four variants to ten without twenty new names. Take a variant through
  `Glyph::pool` / `spatter` / `corpse`, which reduce mod the family size; `Glyph::all()`
  walks the atlas in cell order, `Glyph::COUNT` is its length.
  `Glyph::pool_anchor` gives the chest of a pose in cell coordinates (−1…1), the
  centre for every other glyph. `Silhouettes::sprite(glyph, color, size)` is the only way
  to make a pawn sprite; `set_glyph` swaps a live sprite onto another glyph of the same
  atlas (a human becoming a corpse).
- **`Capsule`** (`silhouette/mod.rs`) — the shared drawing primitive: two circles and
  their hull, signed distance plus a bounding circle for culling. Both the corpse
  skeleton and every blood lobe and drop are built from it.
- **The corpse figure** (`silhouette/figure.rs`) — head, torso, arms and legs as capsules
  on a skeleton given **in heights** (1 = standing height), joints as angles off the body
  axis: head towards +x, feet towards −x, the left side +y. Limbs are drawn 1.5–2× thicker
  than anatomy on purpose — an honest 0.05-height arm is a fraction of a pixel at crowd
  zoom, and the body has to read as a *pose*, not as wire. All four poses share one square
  `CELL_SPAN` (1.4 heights) cell, because the sprite rotates to any angle and a rectangular
  cell would win nothing.
- **Look at it with your eyes**: `SILHOUETTE_DUMP=/tmp/atlas.png cargo test dump_atlas --
  --ignored` writes mip 0 to a PNG (transparency reads better on a grey background).

## Corpses and tints

The corpse is one of the four corpse glyphs of the silhouette atlas (`silhouette/figure.rs`),
in one of `CORPSE_HEADINGS` (16) directions, mirrored or not, all chosen from the `Entity`
bits through a splitmix hash (`human/corpse.rs::corpse_pose`). The tint is the human's own
`Attire` drained (`corpse_tint`: half the saturation, half the lightness), written by
`lay_down`, an entity command queued *after* the tag removal so the calm-down observer
restoring the attire cannot overwrite it. The same command lays the body at the death
spot and writes **both** transforms, local and global — the baker may read the global one
in this very frame (**Corpse baking**). The body's own `Silhouette` is rewritten to the
`CORPSE_SPAN` cell (`HUMAN_MIN_PX` floor), which is how the size lands on the sprite the same
frame; under the chest hang the **two blood children** of the next section.

**Panic tint** (`human/look.rs`) — details beyond `CONTEXT.md`'s **Attire** entry: the
remove observer also fires on the corpse transition (harmless: `to_corpse` paints the body
afterwards) and on despawn. A far fleer carries no `HumanFleeTag` (№129): its hidden
sprite is tinted at promote, by the same observer; the far dot reads `Attire` and is
never tinted. `Attire` itself is the three spawn draws of the decision
stream, now from a cool muted palette — the draw *count* is what must not change, since
`Pace` and the heading follow in the same stream.

The demon's look (`demon/look.rs`): y-sorting draws a neighbouring human *over* the halo;
`spawn_demon` gets the atlas through `DemonBirth`.

## Blood

`silhouette/blood.rs` draws it, `human/corpse.rs` spawns and grows it.

- **`BloodPool`** — the stain that *runs out from under the body*: a small core plus 5–8
  discs set on an **ellipse** of its own stretch and tilt (`POOL_STRETCH` up to 1.35 —
  blood runs downhill, and a round stain is a blot, not a pool; on the eye the stretch
  separates the variants more than anything else), all welded by a smooth minimum
  (`POOL_WELD` 0.14 — a hard union reads as a heap of pancakes), a crenellated rim (three
  harmonics, 0.028–0.010 of the half-cell) and 2–4 tapering **rivulets** with a sideways
  sway at the knee. A rivulet is given by **where it ends** (`POOL_RIVULET_REACH`
  0.58–0.78), not by its length: given a length it drowned inside the pool, whose lobes
  already reach 0.5–0.8, and only a two-pixel stub stuck out. Cell `POOL_RATIO` 0.75 of
  `CORPSE_SPAN`, z −0.02.
- **`BloodSpatter`** — the cast-off fan, thrown at one axis: 34–56 drops whose distance is
  biased towards the body (`u^1.6`), the fan widening and the drops shrinking with
  distance, one in seven fat (`SPATTER_FAT_SHARE`), each drawn out into a **comma whose narrow
  tail points along the flight**, plus 3–7 thrown back and 2–5 fat satellites at the
  pool's edge. Cell `SPATTER_RATIO` 1.35 of `CORPSE_SPAN`, z −0.03 (under the pool: the
  drops fell first).

  **The tail is measured in the drop's own radii**, and that is the one number this fan
  lives or dies by: given in cell units it made a small far drop a needle ten calibres
  long, and the whole spatter read as rake marks. Sixteen big drops read as spilt grain,
  too — many small ones are what reads as blood.

**Why not one sprite.** A single glyph would have to either grow its drops with the pool
(drops do not grow) or give up the growth, and its cell would have to cover the fan's
reach, costing the pool half its atlas resolution. One extra entity per corpse buys both.

**Thickness is the whole colour model.** `Stain::texel` turns *how deep inside the
contour* a texel sits into `depth` — **by the square root**, full at `DEPTH` 0.032 of the
half-cell — and from it into **alpha** (`FILM` 0.70 at the rim → 1.0 deep) and **shade**
(`CORE_SHADE` 0.55 deep → 1.0 at the rim). The root and the small `DEPTH` are what keep
that from going too far — with a linear ramp over 0.075 a drop of two hundredths never
reached half depth and the whole fan came out pink.

Two traps, both paid for once:

- **`shade` is read as sRGB** (the atlas is `Rgba8UnormSrgb`), so 0.55 is ≈0.26 of the
  light — a value picked as a linear fraction comes out near black.
- **transparency belongs to the glyph, not to the sprite colour.** `BLOOD_ALPHA` is 1.0
  and the `BLOOD_HUE` / `BLOOD_SATURATION` / `BLOOD_LIGHTNESS` triple's job is only to say
  *what colour thin blood is*. A translucent colour
  was tried first: on the pavement (linear 0.74 against blood's 0.3) even an eighth of the
  ground bleaching through turned the pool brown.

**Per-corpse variety** (`human/corpse.rs::blood_look`) — the pool glyph, the spatter glyph,
a spin for each (`BLOOD_SPINS` 64 steps, on top of the body's own rotation), a size
(0.80–1.20) and a tint (hue +0–12°, lightness ×0.78–1.14), all sliced out of
`splitmix64(entity ^ BLOOD_SALT)` at non-overlapping bit offsets. The salt is the point:
hashed with the pose's own bits, pose and pool would walk in step and four pairs would
become visible long before forty.

Size and tint are **quantised to four steps each** (`BLOOD_STEPS` — byte `>> 6` after
the hash, before the `Color`): the sprite-render material cache buckets on the *exact*
colour and `custom_size` bits and its eviction walks the whole cache every frame, so
continuous blood paid it an entry per corpse (pool and spatter) and the pass grew with
the corpses without a ceiling (~1 ms/frame at a 12.6k-corpse endgame). Steps cap each
layer at 10 glyphs × 4 × 4 × 4 = 640 keys, ≤ ~1300 on any battlefield. The decision
bit-flow is untouched — same scheme and same bar as the attire quantisation (journal
entry 02, `ATTIRE_*_STEP`); the step itself is below the eye, watched by
`blood_gallery`.

**Growth** (`spread_blood`, `Update`, `SimPipeline::BothModes`) — the pool opens ease-out
by writing `Silhouette::body` (never `custom_size` — that belongs to `silhouette`), and
pushes the pool into `FreshSilhouettes`. Ordered `.before(size_fresh_silhouettes)` so the
new size reaches the sprite in the same frame. Past `CITY_ZOOM` (0.75, one
value with the other city gates — owner's directive: from that far the growth is a pixel
and a half, there is nothing to watch) there is no animation: the pool lands full at
once, `BloodSpread` comes off, and the body goes to baking on its first frame. No
`Viewport` (the gallery, a replay) — the animation stays as it was.

**Look at it with your eyes**: `QWE_AGENT=1 cargo run --example blood_gallery` — every pool
and every spatter side by side, then a field of bodies built by the real `to_corpse`, on
three grounds. `BLOOD_GALLERY_SHOT=<path>` makes it screenshot itself and quit.

## Corpse baking

`silhouette/bake.rs` — the Phase 3 of the ×10 plan: a corpse whose blood has settled
leaves the sprite world, because at the endgame the corpse count is what grows entities
without bound (body + 2 blood children × 200k potential kills ≈ 600k entities, ~a
gigabyte of tables; baked it is ~125 MB of vertex data and no entities at all).

- **The trigger costs no scan.** `spread_blood` — the pass that removes `BloodSpread`
  anyway — pushes the body (`ChildOf` of the pool) onto the **`BakeQueue`**. A pool
  without a parent (the gallery) queues nothing.
- **The baker** (`bake_queued_corpses`, `Update`, `SimPipeline::Live` — under the determinism
  toggle there is no `Live` set and no baking: replays and deterministic yards keep corpses
  as entities; the point material gates only the chunk rebuild after it, and the gallery has
  no baker at all) takes `BAKE_BATCH` 256
  bodies per frame. The baked look is **not read off the sprites**: `corpse_quads`
  recomputes it from the same pure functions that drew it (`corpse_pose`, `blood_look`,
  `corpse_tint`) plus the body's `GlobalTransform` — pose, blood and tint live in
  `Entity` bits and `Attire`, so baking does not touch the sprite pipeline and works in
  a `World` with no atlas. **The baker may run in the death frame.** At the city zoom
  the pool lands full and `spread_blood` queues the body on its first `Update`, so the
  baker reads the `GlobalTransform` before `PostUpdate` propagation has recomputed it
  from the `Transform` the corpse transition has just written — translation *and*
  rotation: the stains sit by the body's world rotation. Hence `lay_down` writes both
  transforms. With the local one alone the baker read the global transform a far pawn
  had kept frozen since its demote (since spawn, for one that went far at once) and
  baked the body where the pawn *had been*, not where it died — live Tula, обзор №71:
  97.7 % of 11 400 corpses over a metre off, 7 % over 300 m. A yard without
  `TransformPlugin` has no propagation at all: a baker test that hands the corpse a
  *matching* pair of transforms cannot see it, the pin hands it a stale one. Three quads
  per corpse, **in draw order spatter → pool →
  body** (today's z-hierarchy of the triple; there is no corpse-to-corpse sorting and
  never was). The body lands on `DespawnQueue`; the despawn itself is a
  `FixedUpdate` system in the `HumanBehavior` tail beside `rise_souls` — mass despawns
  do not run from `Update` (AGENTS.md), and it skips ids that are no longer corpses
  (a queue tail from the previous world).
- **Corpse chunks** — `CorpseField`, a fixed 500 m grid (`CORPSE_CHUNK`, deliberately
  not `MAP_CHUNK`: a smaller cell is a cheaper rebuild; the corpse grid has its own
  trade-off), one `Vec<PointQuad>` per cell as the source of truth, one mesh entity
  per cell spawned lazily at the first corpse (`CorpseChunk` marker,
  `DespawnOnExit(Playing)`). A rebuild rewrites the cell's whole mesh from storage
  (`REBUILD_CHUNK_BUDGET` 4 dirty cells per frame); the `Handle<Mesh>` lives as long as
  the cell — contents are replaced with `Assets::insert`, no asset churn. Everything —
  the storage *and the mesh entities* — is cleared by `WorldStarted`, like the run
  counters; the entities have to go there, because a restart passes no `Loading` and the
  `DespawnOnExit` component never fires on that path. The chunk-field mechanism —
  the cell, the mesh-entity lifecycle, the budgeted rebuild pass, the «no bounds from
  vertices» rule and the life seams — is shared with the far crowd layer in
  `silhouette/field.rs` (`PointField`); the corpse field is the adapter that **stores
  its quads** in the cell, pays the budget in cells and **wipes** on `WorldStarted`
  (the shared quad `PointQuad` is what `CorpseQuad` used to name).
- **The point material** (`PointMaterial`, `shaders/point.wesl`) — the same atlas
  image as sprites; the quad is expanded in the vertex shader from
  `centre + half + floor_px` vertex attributes, with `Silhouette::drawn_size`'s exact
  formula against a zoom uniform that `sync_point_uniform` follows from the
  `Viewport`. Rotation and mirror never reach the shader: the corners go into the
  mesh already turned (`chunk_mesh` — heading for the body, heading + spin for the
  stains, the same world rotations the fresh sprites carry), and the uv is a
  per-vertex attribute computed from the *unturned* corner — the mirror lives there,
  and the winding never changes. A baked chunk never rebuilds on camera movement; a
  vertex is 52 bytes and the x10 endgame is ~125 MB of vertex data, not entities.
  `AlphaMode2d::Blend`, like sprites — the glyph edges are antialiased. The material
  and `chunk_mesh` live in `silhouette/field.rs`; Phase 5 (the far layer of live
  pawns) reuses both.
- **Accounting** — `Telemetry.baked` (per-run, reset with the rest), `Census.corpses`
  fresh only. The population invariant never involved corpses.

## The screen-size floor and the two LOD systems

`Silhouette { body, min_px }` carries the body in metres plus the floor in logical px on
the body's *smaller* side. `drawn_size(zoom)` (zoom = metres per logical px, i.e. the
camera `Transform`'s scale) stretches the body proportionally until its smaller side
reaches `zoom * min_px`, and never shrinks it below the body. Without the floor a 1 m human
is 0.2 px at city zoom and disappears; `SOUL_MIN_PX` 3 keeps a 1.4 s spark visible.

**`Sprite::custom_size` belongs to this module**, and to three writers inside it:
`Silhouettes::sprite` sets the body at spawn, and from then on the size is owned by two
chained `Update` systems. Nothing outside `silhouette/` writes the `custom_size` of an
entity that carries a `Silhouette` — a look system that wants a different size rewrites
the component, not the sprite. The two:

- **`size_fresh_silhouettes`** — every frame, over the `FreshSilhouettes` worklist, not a
  query filter. A `Changed<Silhouette>` filter is non-archetypal (`IS_ARCHETYPAL = false`),
  so it walked all ~20k+ silhouette sprites every frame for the handful that changed; the
  writers now enqueue themselves instead — an `Insert<Silhouette>` observer in the plugin
  (spawn, halo, blood children, souls) plus the push in `spread_blood`. A spawn or a corpse
  rewrite gets its size in the frame it appears, instead of waiting for the first wheel
  click. With no camera the list is left alone — entries wait for the first camera frame.
- **`resize_silhouettes_on_zoom`** — only when the camera actually moved (`Local` holds
  the last `Viewport` — zoom, centre, half-extent — so a pan counts as much as a wheel
  click), and even then **a budget, not the whole set**: `RESIZE_BATCH` (512) sprite
  writes per camera-move frame, split in two. Stale silhouettes standing in the frame
  (`Viewport` with the `RESIZE_VIEW_SCREENS` 1.25 margin) are rewritten first — a sharp
  zoom-in used to leave the visible pawns bloated at the previous zoom's floor size
  until the ring reached them (~40 frames on Tula); now the frame's pawns are corrected
  within the gesture, and the off-screen tail converges invisibly on the leftover
  budget, the ring cursor over the whole set as before. The pan half of the trigger
  heals the ring's blind spot: panning onto a region the ring has not reached rewrites
  its edges next frame instead of waiting for the next wheel click. Finding the visible
  ones is a read-only pass over every silhouette — cheap, because the amortization
  exists for the *writes* (each rewritten pawn drags the sprite pipeline: material,
  bounds, extract), not the reads. A write happens only when the size moved more than
  `RESIZE_TOLERANCE_PX` (half a logical pixel) — a write of the same value still marks
  the sprite changed and drags it through bounds, extract and the render phases, and at
  the near zoom (floor inactive, size = body) every wheel click used to pay 20 000 such
  no-op writes (measured 10.2026: they were not the zoom-jerk driver — the frame jitter
  of the same magnitude happens without them — but they were pure waste, and the full
  20 k rewrite did land on one frame). The tolerance holds a silhouette within half a
  pixel of the exact size at the moment of its check — one whose turn has not come in
  this lap stands at its last write and can sit past the tolerance until it.

Both ask for the **user's** camera — `With<Camera2d>` *and* `With<PanCamera>`, because a
`dev::OffscreenShotEvent` puts a second `Camera2d` in the world for seven `Update` frames and a
`Single` matching two entities is skipped without a word. `resize_silhouettes_on_zoom`
takes its frame from the `Viewport` resource where it exists, and computes it from the
camera and window with `Viewport::of` where it does not (`blood_gallery` has no
`ViewportPlugin`, and ordering one in would trip `sync_viewport`'s `.before(begin_sim_load)`
edge against a system the gallery never registers). Both return early when there is
no such camera, which is the same contract as the atlas:
without a renderer (replay, tests) `Silhouettes` stays `None`, `sprite()` hands back a
plain square `Sprite`, and **that is not an error**. `HumanPlugin` / `DemonPlugin` /
`PortalPlugin` only `init_resource::<Silhouettes>()`; `SilhouettePlugin` is what fills it,
so a test yard that spawns pawns or runs `chase` (its `kill_human` hands the atlas to the
corpse and the soul) must `init_resource` it too.

## The far crowd layer

`silhouette/far.rs` — ×10 plan Phase 5: a far pawn (`FarTag`, sprite hidden) is drawn as a
**dot** in a chunk mesh, the shared chunk field's point material (`point.wesl`) with the
same `Glyph::Disc` atlas cell and the pawn's own `Attire` tint. Demons stay sprites at
every zoom (3500 of them, the halo's bloom survives; the question of far halos closed
itself). The chunk-field mechanism — the cell, the mesh-entity lifecycle, the budgeted
rebuild pass with its catch-up ring, the «no bounds from vertices» rule and the life
seams — is shared with the corpse baking in `silhouette/field.rs` (`PointField`); the
far field is the adapter that **reads its quads from the world** at rebuild, pays the
budget in quads and **re-reads its members** on `WorldStarted`.

The whole design rests on one fact: **the world is the source of truth, not the field**.
The chunk rebuild reads each member's `SimPosition` and `Attire` and rebuilds the mesh
from scratch — nothing stores a dot's position. That is why the slice tick writes nothing:
a walker moves 0.35 m per slice (sub-pixel at the layer's zooms), so a dot that lags its
pawn by a few rebuilds is invisible, and the sim pays nothing for drawing. The floor is
applied by the shader from the zoom uniform (shared with the corpse chunks), so **a zoom
change rebuilds nothing** — the plan's original "resize dots on zoom with a window budget"
died when Phase 3 put the floor on the GPU; sprite and dot meet seamlessly at the frame
edge because both floors are `HUMAN_MIN_PX`.

Membership: one writer, the `Insert<FarTag>` observer (demote inserts the entity into its
250 m cell — **half the corpse's 500 m**, far pawns number 200k against thousands of
corpses, and rebuild cost is per member). Nobody removes membership: the rebuild drops
whose `FarTag` is gone (promote, corpse, despawn — the query stops matching) or who
crossed a cell (moved to the new cell's member set, that cell marked dirty), and deletes
an emptied chunk whole. Repeated demotes overwrite (`HashMap`, not a push) — an edge pawn
walks tiers up and down and a push would accumulate doubles for hours. Rebuild runs in
`Update`/`Live`, budgeted `REBUILD_QUAD_BUDGET` (12 000 quads/frame — a hot cell of
Paris holds tens of thousands of dots, so the budget is in points, not chunks): dirty
chunks first (a demoted pawn's dot must appear now), the rest by a ring over sorted
cell keys — dots refresh at the ring's pace, their lag is sub-pixel.

The field describes the **live scene**, and at the lifecycle seams it follows it. Leaving
`Playing` clears it together with the chunk entities (`clear_far_field`, registered on
`OnExit(AppState::Playing)` — a field that outlived the scene sent the rebuild ring through
the previous city's dead cells in the new world's warmup, a despawn of an already
despawned mesh entity each: 712 warnings on Tula, обзор №74). `WorldStarted` **re-reads**
the members from the world instead of wiping them. The two announcements differ in what the
world holds at that moment: a restart despawned the pawns *before* the event, so no far pawn
is alive and the layer empties, chunks included (a restart passes no `Loading`); the `Live`
entry holds the warmup's population, and the pawns that went far behind the loader already
carry `FarTag` — their `Insert<FarTag>` fired *before* the announcement and nothing
re-inserts it, so a wiped field left them with a hidden sprite and no dot until a
promote/demote cycle brought them back (10 238 pawns on Tula, ~5 % of the population). One
rule covers both: the members are every live far pawn, every live cell is dirty, a live
cell keeps its mesh entity (no blink on entering `Live`), and a dead mesh entity is never
carried into a live cell. Pins: the life matrix of both layers lives in
`field::tests` — `a_restart_wipes_the_field_and_its_chunk_entities`,
`live_entry_rereads_far_and_wipes_corpse_fields`,
`live_entry_drops_the_mesh_entity_the_scene_already_took` — and the far layer's own
`leaving_playing_clears_the_field_with_the_scene` pins the `OnExit` registration. The
corpse field is wiped rather than
re-read (a restart's `on_restart` despawns corpses before the event, and a corpse that
outlived the warmup is not a thing) — but it does outlive the scene until `WorldStarted`;
no effect was found (its rebuild walks dirty cells only and swaps a mesh asset, never an
entity).

The culling is the layer's own seam parameter (`PointLayer::HONEST_HALF`), and the layers
took it differently: this layer carries an **honest `Aabb`** (member centres ±
`POINT_HALF_BOUND`, rewritten with the mesh) — a `Mesh2d` entity gets an auto-Aabb from
its vertex positions in 0.20, and the unit corners would read as a 1.4 m radius at the
origin, the exact trap the corpse chunks hit — so the far chunk carries `NoAutoAabb` beside
the honest one; with real bounds the camera culls off-frame chunks for real.
The corpse chunks answered the same trap with `NoFrustumCulling` — no bounds at all. The
first pin on the choice is `field::tests::chunk_bounds_are_not_read_off_the_unit_corners`.
And the z is `Z_FAR_CROWD` 3.5 — above corpses (the living walk over the dead), under the
portal. Without a renderer the rebuild is gated by the material handle, like the baker;
the member sets still accumulate, and the replay yard does not raise any of it.

## Portal

`portal.rs` + `assets/shaders/portal.wesl` — a `Mesh2d` quad with `PortalMaterial`
(`Material2d`): a three-armed log-spiral vortex with fbm turbulence computed per pixel
from `globals.time`. No spritesheet, no frames, no `Update` system — the nine-frame 160 px
sheet it replaced read as pixel mush stretched over 36 m, and nobody is going to repaint
it. The Rust `PortalUniform`'s layout must stay in step with `PortalUniform` in the WGSL.
The rim is **HDR** (`PORTAL_RIM`, > 1.0) so the camera's bloom catches it; `PortalPos`
itself — the hint, the snap to a passable tile — is `navigation-deep`.
