# Roads — bridges, asphalt wear, turn paths

The three bridge layers and their shadows, the wear that keeps asphalt from being one
flat tone (lane ruts, turn paths, the rut overlay), and the lane arrows. Code:
`map/roads/bridges.rs`, `roads/aprons.rs`, `roads/footbridge.rs`, `roads/turns.rs`,
`surface.wesl`, `roads/ruts.rs`. The hub is `roads.md`; the lane frame the wear rides
on is `roads-markings.md` (**Markings**), the leading roads whose ruts run through are
`roads-junction-paint.md` (**Junction paint**).

- **Turn paths** (`map/roads/turns.rs`, `Turns::new` over `NodePaint::junctions()`
  (`roads-junction-paint.md`), on the ribbon axes) — the wear a junction gets from
  traffic crossing it. The arms, the lanes on an arm, the maneuvers, the curve and its
  tail are the module doc of `turns.rs`; what the code does not say:
  - **Drawn like a shadow**: a rut over a rut is no lighter, as a shadow over a shadow is
    no darker — the two passes of `PaintPass` (`paint/material.rs`, its rustdoc) are how.
    **An `i_overlay` union of the
    ruts was tried and dropped** — an order of magnitude slower than the two passes and a
    million vertices; what the mask cannot see is the asphalt's own ruts: a turn rut
    crossing the leading road's lane rut still adds to it.
  - **The wear stays on the asphalt** (`Painter::asphalt_pieces`, `PaintGround::under_wear`,
    their rustdoc), pinned by
    `roads/paint/tests.rs::wear_stops_at_the_kerb` and
    `::a_wear_segment_whose_rut_leaves_the_asphalt_is_dropped`.
  - **No guide dashes**: the 1.7 marking of a far turn was built from the same curves and
    dropped at the author's call — dashed arcs across the junction read as clutter.
  - **Lane arrows** (`Turns::arrows`, `LaneArrow`) — the rules, the setback along the
    lane, the second row are the rustdoc of `turns.rs` and `paint/painter.rs`; none are
    laid by rule where the approach has no choice — pinned by
    `roads/turns/tests.rs::no_rule_arrows_where_the_approach_has_no_choice`. Drawn under
    their own `RoadStyle::arrows` toggle, independent of `markings`.
  The report counts `turn paths W, arrows A, leading roads L`.
- **Bridge layers** (`map/roads/bridges.rs`, same `RoadLayerTag`) — a road with `bridge` leaves
  its class layers for the **three** `bridge_shadows` + `bridge_casings` + `bridges`.
  The **shadow** is the deck's own band, offset along `shadow_dir()` by
  the deck height through the usual `shadow_length_scale()`, on a blended material of its
  own. It sits **under** the deck and **over** what the bridge
  crosses — except what the z ladder draws above bridges: the rails, the tram line, wagons,
  parked cars, fences.
  **A track bridge goes through the same three layers** (`Bridges::push_track`, its
  rustdoc). The track itself (ballast without a
  shoulder, ties, steel) is `map::rail`'s, in its own layers above `Z_BRIDGE`
  (layers.md, **Rail layers**). The same road build also lays the **level-crossing decks**
  (`rail_crossings`, layers.md,
  **Rail layers**) along the ribbon axes it has just drawn.
  The decisions that make the shadow read instead of lie — a bridge is a connected chain
  of ways and only the arithmetic is glued; a span under `SHORT_SPAN` casts only over a
  gap; the height follows the span; the axis is densified; the offset ramps from zero at
  the free ends and is clamped by the span left ahead; the band is wider than the deck and
  its edge is soft, tapering by `rise`; the miter is taken on the deck's centerline; the
  cores are unioned, the penumbra laid per bridge before the union — are the rustdoc of
  `bridges.rs` (`bridge_shadow_path`, `BridgeSpan`, `probe_underneath`, the constants
  `SHORT_SPAN`…`PENUMBRA_SHARE`, `ShadowPoint`, `push_bridge_shadows`) and the list in
  `CONTEXT.md`, **Bridge shadow**. Measured, and not in the rustdoc: **the penumbra
  probe is filtered by the cores' bounding boxes** — the
  difference between a fifth of the road layer's time and nothing. Pinned by
  `roads/bridges/tests.rs::the_shadow_never_runs_past_the_abutment`.
  About the deck itself: the light concrete **curb** under the fill in the class color
  (`BRIDGE_CURB_COLOR`, `push_bridge_curb`, `qwe_osm::model::bridge_curb_width`) — the
  2GIS look, the always-drawn `bridge_casings` layer and the `Butt` caps are the rustdoc of
  `bridges.rs` and the module doc of `roads.rs`.
  **At a ground/bridge seam every ribbon ends square** (`bridges::seam_ends`); **the
  approach's sidewalk band runs into the deck curb**
  (`roads/ribbons.rs::push_sidewalk_to_seams`); a kinked seam is closed by two lips
  (`BAND_SEAM_OVERLAP`, the asphalt **apron** `DECK_SEAM_APRON`, the curb lip
  `Bridges::push_curb_lip`); **a deck takes a taper** at a seam with a lane change
  (`crates/qwe_osm/src/tapers/seams.rs::takes_taper`); **a footbridge mapped beside a
  street deck gets a slit apron** (`roads/aprons.rs`); **a path widens into its
  footbridge** (`roads/footbridge.rs::push_path_flare`); **a footbridge mapped inside a
  street deck is moved out** (`roads/axis.rs::place_bridge_sidewalks`, its ground path
  following with a fade — `Pairs::follow_moved_nodes`, `roads-pairs-medians.md`) — each
  with its rustdoc and its artifact. One price the rustdoc leaves out: in
  the wedge the drawn deck is narrower than the navmesh
  corridor, which is carved by the OSM width. Pinned by
  `roads/bridges/tests.rs::an_approach_sidewalk_tapers_into_the_deck_curb`,
  `an_approach_sidewalk_ends_square_at_the_bridge_head`,
  `an_approach_sidewalk_runs_under_a_kinked_deck_head`,
  `no_ground_shows_between_a_kinked_approach_and_the_deck_head` and the footbridge apron
  tests there.
  A track's bridge flag is read too — `push_track`, above. The curb is not
  just paint: the navmesh blocks the
  same bands (see **Bridge curbs are impassable** in
  `navigation-deep/references/grid-fill.md`).

  **The owner is `Bridges`** (`roads/bridges.rs`) — a value `mesh_roads` makes once and
  calls from inside its fill-order loop, not a layer module of its own: the **fill** is
  still pushed by the loop, into `Bridges::fills()`, so a deck stays in `fill_order` and
  takes its street's lane frame and asphalt breaks — pinned by
  `deck_fill_carries_its_streets_lane_frame`. The curb's width is the model's
  (`qwe_osm::model::bridge_curb_width`), the seam with the navmesh (`CONTEXT.md`,
  **Footprint bands**).
- **Asphalt wear** (`surface.wesl`, `SurfaceParams::wear`, on `SurfaceKind::Street` only)
  — what keeps a road from being one flat tone, in the **lane frame** so it follows the
  lane rather than the compass: **wheel ruts** — a polished band either side of each
  lane's middle, `RUT_OFFSET` / `RUT_SIGMA` in `roads/paint.rs`, the one owner of the
  rut profile for the shader and the turn paths; the amplitude is the **Wear** knob
  (`RoadPaintStyle::wear`). The lane cell, the zero mean, the fade at the kerb and in a
  junction gap and the gate on `high > low` are the comments of the wear block in
  `surface.wesl`.
  - **Kerb dirt was the second effect and is gone** (7 % darker over the outer 0.7 m).
    Bringing it back
    needs a gap the drive can make without cutting the lane dashes.

  **Repair patches were the third and are gone.** A 6 m cell of the *world* grid was
  hashed and, above a threshold, darkened whole; the `smoothstep` softened the hash, not
  the shape, so the patch's edge was exactly the cell boundary — a chequerboard oriented
  to the compass across any street that is not axis-aligned. It is literally the
  construction **A cell grid places a feature, it never *is* the feature**
  was written against after the same mistake on the roofs. The way back in, if it is
  wanted: the cell must be the *lane's* cell (the
  ribbon frame, so the grid turns with the road), and inside it the patch must be a
  rectangle smaller than the cell with a jittered centre and size, a crisp saw-cut edge
  and a seam — not a fill of the cell.

  **The rut lines overlay** (`roads/ruts.rs`, Debug → Overlays → **Rut lines**) draws
  where both sources of wear lie, out of the same build (`build_roads`, its rustdoc).
  With the toggle off the lines cost only
  their collection (axis and curve copies in the parallel chunks, one deep copy per
  verge step: 155–630 µs on Tula–Paris, under 0.2 % of the road lane — link 150),
  and they cannot be collected on demand: the axes and curves die with the build,
  so a lazy overlay would need the road skeleton again. The **known simplification** (a
  taper wedge, a merge ramp) is the module doc of `ruts.rs`.

  **And they fade out in a junction gap** — the `WEAR_FADE` gate and why it is five
  metres, not the dashes' one, are the comments of the wear block; the leading road that
  keeps its ruts through the node is **Junction paint** (`roads-junction-paint.md`), the
  ruts of the rest of the traffic are **Turn paths** above. The
  gate costs one `smoothstep` on the wear amplitude `w`, so anything added to the block later
  fades with the ruts. An areal fill of the same `Street` material carries no
  ribbon and stays flat — the **parking lot** among them, which shares the material and
  would otherwise have grown ruts across its stalls.
