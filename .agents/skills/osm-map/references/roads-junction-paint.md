# Roads — junction paint

What the paint layer does at a junction: the clusters, who breaks and who leads, the
zebras and stop lines on the arms, the ring entries and exits, and the breaks the
asphalt keeps. Code: `map/roads/node_paint.rs`. The hub is `roads.md`; the break sets
it rewrites live in `roads-junctions.md` (**Junctions**), the line geometry and the
transverse paint rules in `roads-markings.md` (**Markings**), the turn wear the leading
road exempts in `roads-bridges-wear.md` (**Turn paths**).

- **Junction paint** (`map/roads/node_paint.rs`, `NodePaint` — built by `Junctions::new` in
  `roads-junctions.md`
  on the ribbon axes — **always**, markings on or off: with markings off it paints
  nothing, but the leading roads and the junction arms it finds are the asphalt's, not the
  paint's) — what the paint layer does at a junction. It starts from the asphalt breaks
  and rewrites them per road. The module doc of `node_paint.rs` and the rustdoc of its
  `cluster`, `zebras` and `ends` halves carry every rule below with its reason; here are
  the map, the decisions and the pins:
  - **Clusters**: junction nodes (`junctions::with_stitches`, `SharedNode::is_junction` —
    the same rule as the asphalt breaks, stitches included) whose **zones** overlap are one
    junction — one set of arms,
    one break per road (the zone, the union-find and the orphan dash it prevents: the
    module doc and `clusters`).
  - **Corner nodes** (`is_corner`, its rustdoc): a seam of two **different streets** whose
    drawn axes leave it at an angle is a paint node too. Both streets pass nowhere there,
    so both break,
    but a corner is not a crossroads: its breaks are **quiet** (`NodePaint::quiet`,
    `LineBreaks::quiet` — no solid approach before them, `paint::Painter::paint` takes the
    approach off the profile without them), and its arms get no `ArmPlan` — no zebra, no
    stop line; an OSM crossing on the arm stays a mid-block zebra. The turn paths still
    round the corner. A collinear seam is no corner
    (`roads/node_paint/tests.rs::a_collinear_seam_of_two_streets_stays_unbroken`).
  - **Who breaks**: an **arm** is where a road leaves the cluster (a piece between two
    nodes of one cluster is inside it); a street **passes** a cluster when it has two arms
    there (a ring always passes). A road breaks its paint when the cluster is signalized,
    when its
    street does not pass, or when another road outranks it — the rank law, the signs and
    the pair half are the module doc. So a side street **joining** a through street — even
    of the same class — does
    not break its lines: the dashes run through the junction on the same axis, and the
    report counts it as `main through`. **A crossroads is not a joining** (`crossed`; the
    OSM split it guards against is the comment in `paint_cluster`). **A crossroads of any
    class breaks the higher road too**: no
    road paints its lanes through the field of a real crossroads — a double solid through
    the node reads as «no left turn». A crossed main road does not
    only break its lines, it **yields** — a deliberate choice, kept on review: `crossed`
    drops its `leads`, so its own arms get stop lines and rule zebras, `Junction::leading`
    is empty (it is no longer laid over the arms in `fill_order`) and `turns.rs` gives it
    no through ruts. The bent through road is the other case: `bent_roads` breaks
    its lines and keeps its priority. A **joining** street of any
    rank — one foreign arm at the node, a T, a slip — never cuts it — pinned by
    `roads/node_paint/tests.rs::a_crossing_of_any_class_breaks_the_primary_but_a_joining_street_does_not`. Signals
    aside, such a road **leads** the junction
    (`Junction::leading`), and so does a ring road whatever the approaches' class — a ring
    has priority; an approach never leads a ring node. The leading road loses its asphalt breaks there
    (`NodePaint::asphalt`): the ruts run through, signals or not.
    **A leading road whose drawn axis bends at the node leads with its lines broken**
    (`bent`): a two-way road (every arm of its street two-way — a one-way
    has no axis to show a corner, and a divided half fans out of its fork gently) whose
    two arms do not leave the node on one line within `PASS_ALIGN` 15°
    (the echo of `SHARED_MAX_BEND`), or whose drawn path has a **kink** under the break
    (why the chord is 2 m is the rustdoc of `PASS_CHORD`). Such a road
    breaks like a yielding one (not `main through`), but it keeps its priority: no zebra and
    no stop line across it (its arms get no `ArmPlan`), the side street still yields. Pinned by
    `roads/node_paint/tests.rs::a_through_street_turning_at_a_t_node_breaks_its_lines` and
    `a_slight_bend_or_a_one_way_turn_stays_through`.
  - **Zebras and stop lines on the arms that break**: the rule and its conditions (the
    OSM crossing on the arm, `CrossingMode::Generated`, the sidewalks, the rank, the room
    to the next node, the rule zebra a marked OSM crossing on the same street forbids),
    the queue room behind a stop line, the halves' one line, the one plank over a paved
    median, the touching OSM zebras and the overlaps are the module doc and the rustdoc of
    `node_paint/cluster.rs` and `node_paint/zebras.rs`. The residue:
    - **The line is trimmed to the laid asphalt** (`paint::trim_stop_line` — **Transverse paint** in `roads-markings.md`).
      **A stop line needs room for a queue behind it** (`STOP_QUEUE_ROOM`) — the rule
      drops 1–3 % of the lines per city; ring entry lines are exempt.
    - **The edge of an arm is where its cross-section leaves the other roads' asphalt**
      (`node_paint::clear_reach`). The rule zebra, the stop line and the turn paths
      and arrows (`JunctionArm::edge`) measure from it, and the lane lines break from the
      node to the outermost paint. A **link**
      with no paint — an arm whose section never left within
      `EDGE_SEARCH` — breaks up to where its **lines** leave the other roads' asphalt
      (`lines_edge`). The turn paths keep
      the arm's edge as it was. Pinned by
      `roads/node_paint/tests.rs::a_fork_branch_keeps_its_line_off_the_lanes_of_the_main_road` and
      `a_shallow_slip_off_a_wide_street_starts_its_line_past_that_street`.
    - **Not at a ring**: an approach
      is fitted into the ring tangentially and runs over its asphalt for tens of metres, so
      the other roads' asphalt would push the edge past the crossing; the turn paths keep
      the break reach there. **The paint of a ring entry is set by the ring alone**
      (`RingEntry`, `ring_entry`); **a ring exit has a throat** (`node_paint::Throat`,
      `throat_on`) — both with their rustdoc; pinned by
      `roads/rings/tests.rs::a_long_tangential_ring_entry_yields_and_keeps_its_lines_off_the_ring`
      and `roads/rings/tests.rs::a_ring_exit_breaks_the_outer_ring_line_across_its_throat`.
    - **An arm that never leaves the junction's asphalt is a link** (`JunctionArm::link`,
      `ArmPlan::link`) — a throat of a complex junction, not an approach to it. Zebras
      that land on one another — the two branches of a fork at
      one node, an OSM crossing beside a rule one — are reduced to one (`without_overlaps`,
      the last step of `NodePaint::new`, after the mid-block crossings); the report's `zebras N`
      is the count after it. Just before it, **two OSM zebras on different carriageways
      touching end to end become one plank** (`join_touching`); the lines' breaks and the
      stop lines stay each half's own — pinned by
      `two_osm_zebras_touching_end_to_end_become_one_plank` (`roads/node_paint/tests.rs`).
  - **A paint gap spills over a way end** (`node_paint::spill_over_ends`, its rustdoc):
    the spill is handed, as a
    break from that end, to the one other carriageway ending at the same point — only at a
    plain continuation, never at a junction node, where every road has its own break and a
    leader keeps its lines.
  - **Mid-block crossings**: every marked OSM crossing on a carriageway not taken by an
    arm is a zebra with a gap in the lines around it, and stop lines on both approaches
    if it is signalized. A crossing inside a break already there is skipped.
  - **The plank cuts other carriageways too** (`breaks_across_zebras`, its rustdoc).
  - **Pocket**: when a street passes without breaking and its arm on the far side has
    fewer lanes, the lines of the wide arm that lie outside the narrow one's lane frame
    end at the junction edge (`Pocket`, one extra break for those lines only —
    `meshing::break_distances` re-measures to-break on the already cut path) — solid for
    the approach, as a turn pocket reads — instead of running into the junction.
  - **Short runs**: a run of lines under `MIN_RUN` 6 m between two breaks is closed. A
    way end that is a pure seam into a way with **fewer lanes** (`narrowing_ends`) counts
    as a break here.
  - **The median's double solid** breaks on the paint breaks as well (both halves'
    zebras and stop lines, `medians::crossing_breaks` over them), not only on the asphalt
    ones; a piece of the double solid under
    `MEDIAN_MIN_RUN` 6 m between two breaks or between a break and the run's end is
    closed as well (`medians::bridge_short_pieces`) — both with their rustdoc. A midline no break touches stays as
    it is. **The paved
    median keeps the full paint breaks, zebra and stop lines together** — unlike the lawn,
    which a zebra only cuts a passage through.
  - Not drawn from data: `footway=crossing` ways are not parsed (the crossing node is
    what Tula maps). Islands and `RoadArea` outlines are drawn by **Safety islands** in
    `roads-junctions.md`.
  The report counts `junctions N (C clusters, main through T), zebras Z (O from OSM),
  stop lines S, pockets P`.
