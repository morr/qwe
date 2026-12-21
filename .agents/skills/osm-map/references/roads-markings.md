# Roads — markings, the paint layer

The lane lines, their breaks, the transverse paint. The hub is `roads.md`; the junction
side of the paint (zebras, stop lines, who breaks) is `roads-junction-paint.md`
(**Junction paint**), the turn wear and arrows `roads-bridges-wear.md` (**Turn paths**),
the asphalt the lines lie on `roads-bridges-wear.md` (**Asphalt wear**).

- **Markings — the paint layer** (`map/roads/paint.rs`, shader `assets/shaders/paint.wesl`).
  The lane lines are **geometry off the street axis**, not a pattern of the asphalt
  shader any more (the why is in the rustdoc of `paint.rs`):
  - **One lane frame** (`meshing::LaneFrame`, built by `paint::lane_frame(lanes)`; the
    frame itself — **Lane frame** in `CONTEXT.md`). The **asphalt fill gets the same frame**
    (`MeshBuilder::set_lanes`, `roads::road_lanes` — every carriageway, one lane included)
    and lays its ruts on it (**Asphalt wear** in `roads-bridges-wear.md`), so the ruts sit exactly between the lines.
  - **Taper**: the frame drifts from the narrow section's to the wide one's over the
    wedge (`MeshBuilder::set_lane_taper` for the asphalt, `paint::narrow_frame(...).lerp`
    for the lines). **A one-way wedge adds its lanes at
    one kerb** (`paint::wedge_drift` — there the grid node is shifted by the whole
    difference of half widths; which kerb, and the left-turn pocket that sends
    the new lanes to the far side, is in its rustdoc). The axes in OSM run
    straight through such a seam, so the shared lines slide over the wedge by that shift
    rather than stay put — the only way to keep the asphalt continuous. **A line that the
    narrow section lacks is not painted on the wedge until its lane has room**: it starts
    **at full strength** where the distance to the nearer bound
    reaches `BIRTH_WIDTH` of a lane (`paint::births`). **The axis on a widening wedge is the narrow
    section's**: a 4-lane body's double solid (`DOUBLE_AXIS_LANES`) starts at the end of
    a wedge from under four lanes, and over the wedge the axis is the single one, solid
    or dashed by the approach rule (`a_widening_paints_no_fading_lines_and_a_single_axis`).
    The markings were
    not checked against Yandex/2GIS/ГОСТ Р 52289 — the default decision stands.
    `the_wedge_asphalt_and_the_wedge_paint_share_one_grid`
    pins that both land on one grid.
    **Between two two-way sections the axis leads** (`paint::seam_origin`, carried as
    `WedgeEnd::origin`): the seam frame is the seam way's own frame
    (`lane_frame(seam)`, whatever the wedge's shape — the narrow neighbour on a
    narrowing wedge, the wide one on a counter-taper, `Taper::seam` — **Tapers** in
    `roads-streets-network.md`) with its node
    placed so that the wedge way's axis line lands on the seam way's axis, and the lerp
    then carries the axis to its own place over the wedge. The shift is snapped to whole
    half lanes and taken only up to one lane;
    a one-way side, or a shift over a lane, leaves the frame to the wedge's shape rule.
    Pinned by `roads/paint/tests.rs::the_axis_runs_through_a_seam_of_different_splits`.
  - **Dashes by the street's arclength** (`paint::street_stations` over the network's
    ordered ways and the axis paths): 2 m dash, 6 m gap (Yandex draws about 1 : 2.5), and
    the phase runs through a seam.
  - **Solid near a junction**: the last `APPROACH` before a junction break (not a
    **quiet** one — a corner node's, `LineBreaks::quiet`, **Junction paint** in
    `roads-junction-paint.md`) — for a
    **lane line only on the approach**, in the direction its lanes flow
    (`paint::flows_forward` by the line's side of the axis and `MapData::traffic_side`, a
    one-way road forward): leaving a junction a lane line is dashed at once.
    `paint::approach_spans` finds the gap edges on the to-break profile, and the line goes
    out in pieces of `LineKind::Dashed` and `LineKind::Solid`; the shader only draws what
    the kind says. The **axis** of an
    open street is split the same way into `AxisDashed` / `AxisSolid`, but
    symmetrically — it separates two flows, so it is solid `APPROACH` on **both** sides of
    a break (`paint::near_spans`) — **and at a node the street passes through**: a
    leading road that does not yield (**Junction paint** in `roads-junction-paint.md`) gets no break there, only
    a `solid` zone in its `LineBreaks` (the reach its break would have had), and the axis is solid
    `APPROACH` either side of it (ГОСТ 1.1 at a side street).
    `Painter::paint` takes both lists as one `paint::LineBreaks` — handed out
    per road by `PaintBreaks::of` (**Junctions** in `roads-junctions.md`), never assembled by hand. A **ring's**
    lines and its closed axis keep the old rule (solid by to-break alone): a
    ring's entries are not worth splitting a closed strip for. The axis of a two-way street with 4+ lanes is a **double solid** (half a metre read as two separate lines, merging into one
    once the gap is under ~2 px); a two-lane two-way street has a
    dashed axis; a one-way street and a one-lane street have none. **The axis is the
    border between the flows** (`paint::axis_offset`), not the middle of the
    carriageway: `RoadLine::lanes_backward` lanes run against the points, the rest along
    them on the traffic side's half, so the axis lies on a lane border. Without the split
    the lanes divide in half and an odd count gives its extra lane to the flow along the
    points — a three-lane two-way street gets a dashed axis, a five-lane one a double
    solid. `lane_count` and the lane frame do not move: the carriageway stays centred on the
    way, only which of its borders is the axis changes. The stop line of a two-way arm
    runs from its kerb to that axis, and the lanes of an arm (`turns::arm_lanes`) split
    at it.
  - **Geometry**: one strip per line (`MeshBuilder::push_paint_strip`, miter joins),
    wider than the line itself. `to-break` comes from
    `meshing::break_profile` — the same `GapProfile` the asphalt ribbon uses, so the
    lines stop at the same junction gaps.
  - **Transverse paint** (**Junction paint** in `roads-junction-paint.md`): a stop line is a strip across the
    lanes in the lane-line mesh (dashed for give-way); a
    zebra is **one quad** in its own mesh whose bars
    the shader draws by the coordinate across the road and fades by `visible()` into a
    plain light plank — so a far zebra is a mean tone, not a flicker. **A zebra is whole
    bars only** (`paint::whole_bars`): its ends step inward by
    `FIT_STEP` until the cross-section there — both long edges of the plank
    and its middle — lies on street asphalt (`paint::PaintGround` — the triangles the
    `roads` layer has already laid; `Carriageway` road areas are
    another mesh and are not probed), the span left takes as many whole bars as fit, and the
    plank shrinks to exactly them, centred in the span; the shader's first bar starts at the
    plank's end (`ZEBRA_FIRST_BAR`). **The ends grow outward first**: the ends
    step outward while the whole end section stays on asphalt, up to `ZEBRA_REACH` —
    past that it is the junction's field, not the crossing's carriageway — and then retreat
    inward as before, so a plank either reaches the kerb or misses it by less than one bar.
    No bar fits — no zebra
    (`roads/paint/tests.rs::a_zebra_is_whole_bars_centred_between_the_kerbs`). **A stop line is trimmed to the
    same asphalt** (`paint::trim_stop_line`): its ends step inward by the
    same `FIT_STEP` until the cross-section — the line's edges and its middle — lies on
    the street asphalt.
    A line whose middle is off the street asphalt is not touched — a bridge deck's
    asphalt is another layer, and the line's own is with it; a `Carriageway` area *is*
    street asphalt and keeps the line whole. Nothing left — no line.
  - **Layers**: `road_paint_wear_mask` + `road_paint_wear` at `Z_ROAD_WEAR_MASK` /
    `Z_ROAD_WEAR` (the turn paths' wear in two passes, under every line — **Turn paths**
    in `roads-bridges-wear.md`), then `road_paint_zebras` + `road_paint_lanes` +
    `road_paint_axes` at `Z_ROAD_PAINT` (above every
    street fill, **under** a parking lot — a lot laid over the carriageway hides its lines
    as it did when the asphalt shader drew them), `road_paint_islands` at
    `Z_ROAD_ISLANDS` (the hatched gores and splitter islands — above a lot's
    asphalt and its double line; hidden with the zebras, `PaintTag::Zebras`;
    **The paint is the road paint layer's** in `parking-big-lot.md`), and `bridge_paint_lanes` +
    `bridge_paint_axes` at `Z_BRIDGE_PAINT` (a street's paint under an overpass must not
    lie over the deck).
  - **LOD**: the shader fades lane lines and stop lines to `LANE_ZOOM_MAX`,
    zebras to `ZEBRA_ZOOM_MAX` (their bars are gone into the plank by
    ~0.25) and axes and the turn wear to `AXIS_ZOOM_MAX`; `PaintLods` hides the meshes by
    `Visibility` (`paint::show_paint`, `PaintTag` attached to the layer at its birth in
    `Painter::layers`) — **no rebuild** at
    a threshold. The gallery
    does not run the ladder and relies on the shader fade.
  - **`RoadPaintStyle`** (group `road_paint`): `paint` (0.7 — Yandex's lines are
    about 60 % white; 0.85 read heavier than the reference on 05 and 18) — the line opacity,
    `wear` — the rut amplitude, `turn_wear` — the turn
    paths' rut amplitude (ranges and defaults in `paint.rs`). All three uniforms
    (`surface::retune_surface_materials`), a knob drag rebuilds nothing; the Markings
    toggle of `RoadStyle` still decides whether the paint layer is built at all.

  **Lane count** (`roads::lane_count`): `RoadLine::lanes`, which after the parse every street
  and drive carries (**Sections** in `roads-streets-network.md`); only a road built by hand in a test falls back
  to the width default of the model. **A roundabout is no exception
  any more**: the "always one lane on a ring" rule went once the
  junction paint could break a line at each entry and the closed ribbon stopped showing its
  seam (**Ribbon** in `roads-streets-network.md`) — see **Roundabouts** in `roads-rings.md`.
  **`lane_markings=no`** (`RoadLine::lane_markings`, `crates/qwe_osm_loader/src/parse/tags.rs::has_lane_markings`)
  overrides the count: `Painter::paint` draws neither the axis nor the lane lines of such
  a street, however many lanes it has. The junction paint — zebras, stop lines,
  arrows — does not read it; the ruts do not either (the lane frame stays).
  **Breaks** — «to-break» is the signed distance to the nearest **marking break**
  (`meshing::Break`, passed as `RibbonBreaks::At`): negative inside a gap,
  so a paint line is **cut sharp** at the gap edge — the same
  antialiasing as its sides; a one-metre fade read as a blurred end.
  Junctions (`junctions::marking_breaks`) are computed **always** now, markings on or
  off — the ruts need them too. How the mesher lays the break points onto its own path is
  the rustdoc of `meshing::break_profile` and `meshing::Break`.
  **A line does not end in a hook** (`paint::hook_breaks`): where the
  path's link at a gap edge is turned over `HOOK_BEND` from its link `HOOK_REACH`
  back on the visible side, the end of every line bends sideways. The line then ends at the farthest vertex of those metres where the path left
  the straight by over `HOOK_START`. `Painter::paint` finds such edges on the profile of the cut
  breaks alone (a pocket or a throat gap is some lines' only), adds a break from that
  vertex to the edge (`HOOK_OVERLAP` into the found gap, which `break_profile`
  merges) and re-cuts the path. A hook of a **quiet** break is quiet too — found on the
  profile without the quiet breaks it is not, and it gets no solid approach. Pinned by `roads/paint/tests.rs::a_line_cut_at_a_break_ends_without_a_hook`.
