# Roads — junctions, driveway crossings, turning circles, safety islands

The junction as the build sees it: the shared nodes and the five sets of breaks, the
fill order, the crossings a driveway chain becomes, the disc at a dead end, and the
island and area outlines. The hub is `roads.md`; the paint side of a junction is
`roads-junction-paint.md` (**Junction paint**), the corner pieces `roads-corners.md`
(**Kerb returns**), the row breaks of the parked cars `roads-sidewalks.md`
(**Kerb pockets**).

- **Junctions** (`map/roads/junctions.rs`) — computed from **shared nodes**, not segment
  intersections: Overpass `out geom` gives no node ids, but a node shared by two ways
  projects to the same `Vec2` on both (quantised to 5 cm to be
  safe). Participants are carriageways (`is_carriageway`); the reach rule — a junction, a
  continuation, a dead end — is the rustdoc of `marking_breaks` there. Segment intersection was
  rejected on purpose: a bridge over a street shares no node with it and must not break
  either line, which the node rule cannot do wrong. A service drive or a footway joining a
  street is not a participant and leaves the street's line whole. Count and time are in
  the `road meshing:` log line (`junctions N`).
  **A stitch is a node too** (`junctions::with_stitches`, over `Stitches::targets` — **Stitches**
  in `roads-streets-network.md`; the mechanism is the rustdoc of `with_stitches`) —
  without it the stitched end joins with
  no break, no zebra and ruts fading at its OSM end, short of the street.
  These are the **asphalt breaks** — the ruts fade and the medians open on them. The paint
  layer breaks on its own set (**Junction paint** in `roads-junction-paint.md`), where a main road keeps its lines,
  and the street fill takes `NodePaint::asphalt` — these minus the ones on a junction's
  **leading** road, whose ruts run through (**Turn paths** in `roads-bridges-wear.md`). The medians keep the
  unrewritten set: a median opens at a crossing whoever leads it
  (`roads/medians/tests.rs::the_median_base_keeps_the_break_a_leading_road_lost`).
  **`Junctions`** (`junctions.rs`) is the one value `mesh_roads` asks all of this of: its
  `new` owns the three computations over the shared nodes. Out of them come **five sets of
  breaks per road, and merging any two is a regression, not a simplification** — each
  leaves through a door of its own and **as a type of its own**, so a consumer handed the
  wrong set does not compile — the doors, the types and the consumers are the
  rustdoc of `Junctions`, concluded in `CONTEXT.md`, **Sidewalks & markings**.
  `RowBreaks` is an owned value that **only `pockets::row_breaks` /
  `row_breaks_over` produce** — what keeps `all_kerbsides` and `park_cars` off the base.
  What the paint *draws* leaves through `node_paint()` as views of its own, exactly like
  the breaks — `pockets()`, `marks()`, `junctions()` — so `NodePaint` owns all of its
  vectors and no field leaves the module. Pinned by
  `roads/drawn/tests.rs::row_breaks_ignore_stitches_but_paint_breaks_do_not`: a stitched side street
  is a junction for the base and the paint and a dead end for the row. `leading()` — one
  flag per road — is what the fill order sorts by. **The nodes are
  walked once** — the pass, `restrict` and `stitch` over it are the rustdoc of
  `Junctions::new`; the nodes are the same for paint and base
  (`roads/drawn/tests.rs::one_shared_node_pass_feeds_both_base_and_paint`), and only the
  reach of a break differs (`a_ring_arc_base_break_reaches_by_the_osm_width`), read off the
  map's widths. The car layer still walks its own (`mesh_cars` builds no `Junctions`): its
  `Drawn::nodal` has no stitches and no paint, so `mesh_cars` calls
  `pockets::row_breaks` itself. The one change from outside is `add_splitters` — a
  splitter island (**Roundabouts** in `roads-rings.md`), whose rustdoc there says what it
  cuts; pinned by `roads/rings/tests.rs::a_splitter_gap_reaches_both_asphalt_and_paint`.
  **Junction geometry is not computed as a union**: roads are independent polylines
  drawn overlapping in one opaque layer. Originally the `Round` caps were what made a
  junction *look* joined — the caps of the ways meeting at a node overlapped into a
  rounded blob, the osm-carto way. Now an arm ending in a junction ends **square** on the
  node, and the junction's own pieces — the kerb returns and the outer corners — fill the
  rest (**Kerb returns** in `roads-corners.md`). The fill order is **narrow first, wide last** (`mesh_roads` sorts by width), so
  the main road's fill and its gapped line lie over the side street's end — and a road that
  **leads** some junction goes after all the others whatever its width: its ruts run
  through the node, and a wider side street laid over them would cut them. «After all the
  others» is **per junction** (`roads::fill_order`, its rustdoc). This is why the
  road layer must stay opaque with a world-position colour: transparency or a per-way tint
  would expose every crossing.
- **Driveway crossings** (`driveway_crossings`, its rule is its rustdoc) — the
  substitution is made in `Drawn::new` (`roads: Vec<Cow<RoadLine>>`: the crossing drawn
  as a `Street` in place of the alley), and everything below reads `Drawn::roads`, not
  `map.roads`.
- **Turning circles** — a `RoadNodeKind::TurningCircle` on the free end of a street
  (not shared, not a bridge or an arch) gets a disc of `turning_radius` in `roads` and a
  sidewalk ring of the road's own sidewalk; `turning circles N` in the report, pinned
  by `a_turning_circle_widens_the_dead_end`.
- **Safety islands and carriageway areas** (`map/roads/islands.rs`, `RoadIslands`) — the
  first reader of the islands and `RoadArea` outlines; what each kind is drawn as, and
  into which layer, is the module doc there. The residue:
  - **An island node** on a **two-way** carriageway of two lanes or more becomes a kerbed
    lens on the drawn axis. A one-way
    street has no room between opposing lanes for it and gets none.
  - The lens and an `Island` outline are sidewalk-coloured and go into the
    **`lot_sidewalks`** layer (`Z_LOT_SIDEWALK` 2.002). The stroke of a flare around the
    island is not drawn.
  - **Tula has almost none of it** (no island at all, one `crossing:island`, a dozen
    service-yard outlines — `references/osm-coverage.md`), so the gallery check
    is Berlin (`ROADS_CITY=berlin`, samples 4–6: `area:highway=traffic_island` at
    Rosenthaler Platz and the boulevards, `area:highway=primary|tertiary` outlines,
    signalized crossings with islands). The report counts `safety islands N + A areas,
    carriageway areas C, walkway areas W`.
