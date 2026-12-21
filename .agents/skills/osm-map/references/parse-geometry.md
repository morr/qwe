# Parsing — the geometry passes

The geometry half of the parse: the way readings (`crates/qwe_osm_loader/src/parse/ways.rs`) and the passes that move or cut way
geometry (`crates/qwe_osm_loader/src/parse/tags.rs::path_width`, `crates/qwe_osm_loader/src/parse/rails.rs`, `crates/qwe_osm_loader/src/parse/verges.rs`,
`crates/qwe_osm_loader/src/parse/pavements.rs`, `crates/qwe_osm_loader/src/parse/block_pull.rs`, `crates/qwe_osm_loader/src/parse/lots.rs`). The seam they hang on —
`ParseKnobs`, `read_elements`/`finish_parse`, the pass order, how a parse is tested — is
`parse-seam.md`; the building readings and passes are `parse-buildings.md`. The ground
pockets (`osm/ground_pockets.rs`) are not among these passes — the module stands outside the
parse, in the game — but their mechanism is still described here, at the end.

## Reading

- **Path width** (`crates/qwe_osm_loader/src/parse/tags.rs::path_width`, in `parse_way`, not a pass — it reads only
  the way's own tags). A path's width is not one class constant: a `width=1 surface=mud`
  trail beside a street is not a boulevard, and the park's alleys, trails and yard paths
  are not all one width. A plausible
  `width` tag decides, clamped; without it the kind and the surface do — the values are on
  the function's rustdoc. **Footbridges and arches keep the class 3.5**: their band is the
  corridor the navmesh carves (the navigation-deep skill) and a `width=1` footbridge
  would narrow a river crossing to a tile.

## Finishing passes

- **Rail gaps stitched across a street** (`crates/qwe_osm_loader/src/parse/rails.rs::stitch_rail_gaps`, step 1
  right after the drowned buildings) — OSM routinely breaks a spur exactly at the road it
  crosses: two `railway=rail` ways stop at the two kerbs and the crossing itself is not
  mapped (`level_crossing` nodes are not even in the query). Two **free** ends of
  tracks of the same `RailKind` (never a tram) are
  joined into one way when the gap crosses the axis of a road the track can cross at
  grade — `RoadLine::is_at_grade`,
  the level crossing's own predicate: a street or a service drive, not a bridge, not a
  passage. The rest of the pair's conditions, and why the street one is load-bearing, are
  on the module's rustdoc.
- **Sidewalks of untagged streets** (`crates/qwe_osm_loader/src/parse/sidewalks.rs::infer_sidewalks`, right after the drowned
  buildings, which must not count) — a residential / unclassified / living street with no
  `sidewalk*` key (`SidewalkSide::Inferred` — the tristate is the whole "who is asked")
  keeps its band only where the buildings around it average at least
  `SIDEWALK_STOREYS_MIN` storeys (`qwe_osm::surroundings::Surroundings::storeys_at`) and loses it to `[None; 2]`
  otherwise; an unpaved one lost it already in `tags.rs::untagged_sidewalks`. The rule itself — `roads.md`,
  **Sidewalks**.
- **Sidewalks left to a separate footway** (`crates/qwe_osm_loader/src/parse/verges.rs::measure_footways_beside_streets`,
  right after the pavements pass, whose answer it reads) — OSM maps a sidewalk either as a
  `sidewalk*` tag or as its own `footway` along the kerb, and the street then should say
  `sidewalk=separate`. Often it does not, and the rule band lay a metre from the mapped
  `footway=sidewalk` — two parallel sidewalks with a strip of grass between. The pass asks
  every **carriageway** (any class, the arterials
  too — `infer_sidewalks` asks only residential ones) for each **`Inferred`** side: a probe
  hits a side when a **paved** path
  (`RoadLine::is_paved_path` — a sand trail beside the street is not its sidewalk) runs
  parallel on that side. The side goes only if the
  **median lawn** — kerb to the footway's near edge (axis minus the path's half width) —
  is at least `SEPARATE_LAWN`. A footway closer than that keeps the band, which
  then lies under it (both are pavement, the overlap is invisible): taken away, it left a
  metre of bare ground between the kerb and the footway, and at a corner a hole down to
  the ground framed by the kerb returns. The same pass then gives every side
  of a paved carriageway whose probes found such a footway — the probe window reaching
  `VERGE_REACH` past the kerb for this, `VERGE_REACH_TWO_WAY` on a two-way
  street — band or no band — a **verge**:
  `RoadLine::verges`, the median distance from the kerb to the footway's axis, and
  **its profile** `RoadLine::verge_profile` — `(metres along the points, verge)` at every
  probe that found a footway, a **slanted** link included: the footway turns at the
  corner and drifts off the street, and a verge of one width left a wedge of ground
  between itself and the footway. Only the
  renderer reads it (**Sidewalks** in `roads.md`: sidewalk tile under the greens). **A piecewise drop was tried and rejected**: a side
  with a footway along part of it losing the band only there left bare ground between
  the kerb and the footway wherever the pass had set no verge (the verge is laid for a
  side only past the share) — drop the side whole. And what reads as a sidewalk beside a
  bridge approach may be the approach band's half-disc past the deck curb
  (`roads.md`, **Bridge layers**), not a footway at all. The consequences are the ones `sidewalk=separate`
  already had: no band means no kerb pocket on an arterial side (`qwe_osm::model::kerb_parking`)
  and no rule zebra there.
- **Pavement of untagged footways** (`crates/qwe_osm_loader/src/parse/pavements.rs::infer_pavements`, beside the
  sidewalks pass). `RoadLine::pavement` leaves `parse_way` from
  `tags.rs::tagged_pavement`:
  `surface` decides, without it the kind does — the two vocabularies are on its rustdoc;
  a bare `footway`
  stays `None`. The pass then probes each `None` path
  against parks, woods and grass: more than
  half the probes in green → `Unpaved`, else `Paved`. **A link between paved paths stays
  paved**: a footway the probes sent to the sand whose two ends (not a ring) are both
  vertices of paved paths — tagged, paved by kind or paved by the
  probes — is set back to `Paved`, in one pass (a link standing on another such link stays
  a trail). The spokes of a ring island run over
  the lawn from the paved ring footway to the steps of the central square; drawn as sand,
  they left the steps as paved stubs with round caps on it. How
  it is drawn — `roads.md`, **Paved paths**.
- **Blocks pulled to the roads** (`crates/qwe_osm_loader/src/parse/block_pull.rs::pull_areas_to_roads`, step 6) — the same mismatch
  as the house pull, read from the other side. The road's width is a class constant and its sidewalk is the
  renderer's, while a `landuse` block is traced along the red line or the plot fences, so
  between the yard and the drawn sidewalk a strip of bare ground is left showing. On a
  photo a yard runs up to the
  kerb, and a seam of ground beside the pavement reads as an unpainted layer.
  - **The vertex moves, not the block**, and it moves **under** the asphalt: a vertex whose
    gap to the road's **mapped edge** (`SidewalkProfile::mapped_edge`) is within `LANDUSE_GAP_MAX` is pulled to the road's axis until it
    stands `LANDUSE_OVERLAP` inside the band.
  - **A corner at a crossing goes under both streets** (`pull_corner`): a vertex just
    pulled under one band is slid along that street under the second one, when that one
    lies across,
    outward from the fill and within `LANDUSE_CORNER_GAP_MAX`. Such a corner may start
    that far off — it stands back from the crossing on the bisector, farther than its
    edges do from either street — and a vertex beyond `LANDUSE_GAP_MAX` moves only if it
    finds the second street.
  - **Green only grows**, and that single rule is what keeps the pass safe: a vertex moves
    only when the move leads **outward from the fill**, which is read **locally off the
    ring**. `point_in_area` also has
    nothing to say where the projection lands exactly on the outline — which is every road
    that ends against a block, and was two of the four corners of the courtyard test scene.
    **One exception moves a vertex inward**: the nearest road is a **walkway**
    (`RoadClass::Alley` — a sidewalk mapped as its own footway) lying inside the fill
    within `SIDEWALK_TUCK_MAX`, and a carriageway lies outward within
    `LANDUSE_GAP_MAX`. The vertex then goes **to the footway's axis** — not
    `LANDUSE_OVERLAP` past its edge.
    **A vertex lying under another walkway** — the block's corner under the crossing
    path the sidewalk meets at the junction — is tucked the same way, to the nearest
    walkway it is *not* under.
    A vertex under a
    carriageway is still left alone — under what is **drawn** of it, though.
    **A vertex in the bare side's verge** (`crates/qwe_osm_loader/src/parse/block_pull.rs::in_bare_verge`, `Edge::gap`): the
    mapped edge is one for both sides, so beside a street with a sidewalk on one side
    only, a vertex beyond the kerb of the side without one (`sidewalk=separate|no`, the
    `Edge::bare` flag) but within the other side's band counted as «under the road» and
    stayed. Such a
    vertex goes to the **nearer drawn rim**: the footway
    (tucked, when `tuck` allows) or the kerb. The
    gap to the drawn rim of a bare side (`Edge::gap`) is used there and in `tuck`'s
    «street beyond» — and nowhere else: measured everywhere, the nearest road flipped
    from street to footway on vertices outside the band as well, and the edges came out
    zigzag between the two. What the
    vertex rules still miss the area cut below takes.
  - **Slivers of yard on the verge tiles are cut out by area** (`crates/qwe_osm_loader/src/parse/verges.rs::
    cut_verges_from_blocks`, right after the vertex pull, before the lots). The rules
    above decide **per vertex**, and the edge between two decided vertices is straight:
    at a footways' fork one vertex of the hook can stand outside the phantom band while
    its neighbours go under the footway, and a sliver of yard stays on the tiles. So the
    block is asked as an area: it is
    intersected with the **paved strip** of every verge — from
    the street's axis to `paved_verge(verge_at)` past the kerb (`crates/qwe_osm/src/model/roads.rs::paved_verge`,
    the model's rule; the drawing lays the same tile), less `VERGE_CUT_INSET`. Of that intersection only the **thin**
    pieces are subtracted (`is_sliver`). **Only the tiles** are asked: the lawn of a verge wider than 4 m is the
    yard's own grass. A block with no sliver keeps its rings as they
    were — no re-tracing, no drift; one cut in two becomes two `PolyArea`s of the same
    kind. Nothing reads `landuse` by index, so
    the split is free.
  - Bridges and passages give no segments; everything else that is drawn does,
    alleys included — a footpath with a seam of ground beside it reads the same way.
  - **The parking lots reach their roads in the same step, by a different construction**
    — `crates/qwe_osm_loader/src/parse/lots.rs::pave_lots`, a **polygon closing**, its own line of step 6 right
    after `pull_areas_to_roads`.
    - **The vertex pull was here first and was removed.** None of
      it is a threshold to tune: a ring whose vertices move independently has no way to
      stay smooth. Do not bring the pull back for lots.
    - **The construction.** `base` = the lot ∪ the bands of the streets beside it
      (`road_pieces`; `RoadClass::Street` only — a footpath is not what a lot is entered from; the band
      of a carriageway includes its sidewalks — only those it draws, never a
      `sidewalk=separate|no` one). **A kerbside lot** (`parking=street_side`,
      `LotKind::Kerbside`) takes the carriageway band **without** the
      sidewalk: the closing then fills the sidewalk strip between it and the kerb, and the
      pocket is cut into the sidewalk instead of standing behind it — a lay-by separated
      from the lanes by a strip of drawn sidewalk has nothing to drive in from. Only the street the pocket **runs along** loses its
      sidewalk (`runs_along`); a cross street at the pocket's end, inside the closing radius,
      keeps its band whole, so the pocket stops at the edge of that sidewalk instead of
      paving its corner to the kerb. `closed` = `base` offset **out by the
      radius and back in**. `closed − base`
      is what the closing added, and a piece of it is kept only if it lies **between the
      lot and a road** (`between`: a vertex within `TOUCH` of the lot's rings — or
      of a **drive**, a street with no sidewalk, whose asphalt is the lot's own — and a
      vertex on some road band). A notch in the outline (the lawn in the corner of an
      L-shaped lot) touches no road; a wedge between two streets touches no lot. Kept
      pieces grow by `LANDUSE_OVERLAP` — **and only there**: the grown ring is
      intersected with the road bands. The largest shape of lot ∪ pieces is
      the new outline, **holes included** — the island of a roundabout at the lot's edge
      stays ground.
    - **A kept piece holds on by an edge, never by a point** (`contact_run` +
      `holds_by_an_edge`): the
      longest run of the piece's edges lying on the lot's ring, or on the kerb
      of a drive, must be at least that long **and at least the piece's own
      thickness** (`strip_thickness`). The price is a neck narrower than ~3.25 m
      along the lot's edge.
    - **A lot lies on no carriageway** (`Around::retreated`, before `grown`): a
      ring whose vertices come under the kerb (`RoadLink::kerb`, streets only —
      a drive's asphalt is the lot's own) is moved **whole** off the road, along the
      road's normal, by its deepest penetration — never trimmed and never pulled
      vertex by vertex (the lesson of the removed vertex pull). A penetration past
      `RETREAT_MAX` or past `RETREAT_SHARE` of the lot's thickness means
      the lot is a lane mapped on the road and it stays where it lies. And the
      ring must lie on the carriageway **along at least `RETREAT_EDGE` of its
      perimeter** — edges with both ends under a kerb, each under its
      own street segment: a strip whose tip alone comes under a wider street
      section stays.
    - **The apron** (`Around::walls`, `BUILDING_APRON`) — last, and on every lot      whether it grew or not: **every** house near it, of any size, swollen by the apron
      and subtracted. `KEEP_BUILDING_AREA` is a
      different question — what the *added* asphalt may not crawl over — and stays.
    - **The lot kind is settled last** (`settled_kind`): once every lot is paved, a lot
      that is not `Kerbside` becomes `LotKind::Ground` if its **paved** outline reaches
      `GROUND_MIN_AREA`, else `Yard`. The render reads the kind
      (`PolyArea::is_ground_lot`) and measures nothing.
    - **What the asphalt does not crawl over** is subtracted from the kept pieces, and
      `between` is asked again: a building of `KEEP_BUILDING_AREA` or more, greenery,
      water — and **fences**, as a band of
      `FENCE_HALF` either side of the line.
    - **A piece an obstacle cut must still hold a band as wide as the fence**
      (`REMNANT_HALF_WIDTH` = `FENCE_HALF`, `fits_band`). The subtraction runs **per piece**, and a piece that lost more than
      `CUT_AREA` to it keeps only such remnants. An **uncut** piece is not
      tested: a thin strip between the outline and the band is exactly what the closing is
      for.
    - **The fill as a whole goes through an opening** (`THIN_FILL_HALF_WIDTH`) — the same sliver question as the
      remnant rule above, but **before the pieces are split**, because the sliver may be
      glued to an honest piece and no per-piece filter sees it. The closing's sliver in
      the corner between two bands — the **collar** at a drive's mouth — and the
      thin **tongue** along a kerb both read as asphalt butts over foreign paving. The honest
      lot-to-road strips are wider and live; a `street_side` pocket is **exempt** —
      reaching the kerb across the sidewalk is its contract.
    - **The road band itself is not part of the lot** — a lot is entered *from* that
      road, and the layout stripes whatever the outline holds. **Except a drive with the
      lot's asphalt on both sides of it** (`sandwiched`): without that a lot falls apart into
      strips along its own drives and no row fits any of them.
    - **What it changed besides the edge, and it is a correction**: the vertex pull went
      to the *farthest* road, so a pocket or a strip lying against a street was stretched
      **over the street** and striped there. Lots shrank to their honest area; what
      puts stalls back on such a strip is the layout's pocket rule (**Pockets** in
      `references/parking-layout.md`).
    - **Cost, and why it is threaded.** A lot costs half a dozen `i_overlay` calls, and
      the price of a call is the call, not the geometry, so a city's lots cost seconds single-threaded. Lots are independent, so
      `pave_lots` hands them to the map's one fan-out
      (`crates/qwe_osm/src/parallel.rs::in_parallel`); a `dev` number here is a real number — **Cost** in
      `references/parking-big-lot.md`.
      Two things that were measured on the way: subtract
      obstacles from the *kept* pieces, not from everything added, and filter them by the
      pieces' bounds (the river's outline otherwise goes into a boolean for every lot on
      the embankment); glue road pieces into one stroke per road, not per link.
- **Ground pockets sown with grass** (`osm/ground_pockets.rs::fill_ground_pockets`, into
  `MapData::pockets`) — not a step of `finish_parse`: it runs after the whole parse, from
  `osm/assemble.rs` (`parse-seam.md`, **The ground pockets are not one of the eight steps**).
  **The price, measured** on the 13 cached cities (~460 k trees) while the planting was
  still a parse step behind the pockets: it no longer saw
  the green the pockets grow, and 110 of 359 364 wood trees stood elsewhere or newly on a
  grown lawn — Berlin 12 moved, Moscow NE 44, Moscow NW +17, Ryazan +31, Rostov 3, Moscow
  C and Moscow E 1 each; Tula, Paris, Kaluga, Oryol, Belgorod and Devils Lake bit-identical.
  Standalone trees and tree rows do not change at all (they ask `solid`, not `blocked`).
  That price is paid back since the planting left the parse (snapshot form 7).
  What it closes: a scrap of bare ground **enclosed** by what
  is drawn, which no tag describes and the vertex pull cannot reach — the wedge's corner
  stands on the footways' junction, where the block has no vertex to move — no vertex rule
  can fill it.
  - **The rule is a hole of the union.** Covers: every road but bridges and arches as a
    band of its mapped edge,
    **bevel joins and square caps** (a round join is a dozen points, and the union's price
    is points: round → bevel took the whole pass from 229 to ~120 ms on Tula); **a road's
    pieces are unioned into one cover by the road's cover builder** (the band overlaps its
    verge bands along the whole axis — without that, every tile window resolves the same
    overlaps again; Paris: the tile pass −25 %); each
    verge side (`RoadLine::verge_at`) as a band from the axis to the kerb plus the verge;
    the outlines of blocks,
    parks, woods, grass, sand, water, lots and pitches; and **every ring island** — the
    raw loop of a roundabout (`qwe_osm::network::rings::islands`). A loop the figure test rejects (a
    long road round a square) gets
    no lawn and stays an ordinary cover-less interior.
    **The drawn corner fans are covers too**
    (`map/roads.rs::corner_paving_contours`): the bands are
    measured off the axes and know nothing of the roundings. They cost one extra `Drawn::new` + `kerb_returns` per load
    (~70 ms on Tula, inside the pass's own `osm parse:` line) and split the former
    bridge holes at junctions into pieces whose rims follow the drawn kerb.
  - **A hole is sown** when it is at most `POCKET_AREA_MAX`, touches
    a paved road's band and touches **no** dirt path or unpaved street
    (a waste plot crossed by trails).
  - **Which grass** (`Scene::grass_near`, the verge lawn's rule, not a third one): a
    vertex within `POCKET_NEAR` of a **block's** ring gives that block's kind; else one
    within `POCKET_NEAR` of a mapped **park or lawn** (`parks`, `grass`)
    gives `Grass` — the meadow, drawn without a rim in the lawn layer, as the verge beside
    them (`roads/walls.rs::Meadows`) — and **merges into that very green** (`merge_into_green`):
    the grown hole and the green's ring are unioned, and the result replaces the green.
    The merge goes
    to the one green whose ring the nearest pocket vertex answers for; a pocket whose
    nearest vertex stands farther from the ring than the
    growth reaches (`LANDUSE_OVERLAP`) stays a separate sowing. Else `Residential`, the yard grass every other verge lawn
    is — but only from `LONE_POCKET_MIN` up: a smaller lone hole is a gap between
    paving bands (a sidewalk corner at a crossing). (A green pocket in the
    tiles that *is* drawn — what the kerb pad and the crossings leave of a **verge lawn** —
    is not a hole of this union at all: the verge covers it here, and the render tiles it
    over, `roads/scraps.rs`, `references/roads.md` **A lawn scrap is tiled**.)
    **In a junction mouth the block does not win**: a raw ring touching a drawn corner
    fan (`Scene::in_mouth`) is the street
    corner's edge, not the block's yard — `grass_near` skips the block there and asks
    the verge lawn's rule alone (meadow, else yard), exactly how
    `roads/walls.rs::Meadows` colours the verge beside it.
  - **A green apron** (`Scene::green_aprons`) — the same question's second half,
    for strips that are never holes: a band of bare ground between a mapped green's
    **outer** edge and the kerb of a paved band, up to `GREEN_GAP_MAX` wide, is
    sown meadow from the green's edge to the very kerb. At its ends such a strip *leaks*
    into the open, so "what is enclosed"
    cannot see it. The band belongs to a paved **path** (`RoadClass::Alley`, kerb = the
    band's edge) or to a **street** — and a street's own verge decides: the strip along
    it starts at the edge of what the street draws itself, its sidewalk band or its
    verge lawn, whichever reaches further, so the
    apron is sewn to the band only where that edge falls short of the green's edge —
    the question is "does a covering verge lawn reach the strip", not "is there a
    verge". Asking streets without
    the verge gate measured ~3000 aprons lying on their own verge lawns' colour (the
    restriction's reason); a service drive has no sidewalk band and is not asked. The
    apron asks the green's edge **after** the merges: a merged pocket grows the green
    toward the band, and the strip is open from the grown edge. A dirt path gets no apron — ground by it is a waste plot, as for
    a pocket.
  - **Tiles**: `TILE` cells touched by a road link, a window of `MARGIN` around each;
    a hole counts only when it lies wholly in the window and its bbox centre lies in the tile (one tile owns it). Covers poking
    past the window are clipped to it (`ground_pockets.rs::clipped_to_rect`):
    a curved road's bbox is several times its geometry, and unclipped every window paid for
    the whole run of every road its bbox touched (Paris: union input −37 %, the tile pass
    1.22 → 0.49 s, journal entry 36; the integer grid of `i_overlay` is derived from the
    window's input bbox, so the cut also moved a few pocket rings by up to a hair —
    `SNAPSHOT_VERSION` 2). Tiles and the
    road bands go across threads through a counter (`in_parallel`) and the results are put back in tile order.
  - **A pocket is not a block** (`MapData::pockets`, drawn in the block layer by
    `spawn.rs`): the verge's yard test does not ask it — yard grass by default, a
    meadow only beside `parks` / `grass` (`Meadows::beside`, `references/roads.md`,
    **Sidewalks**) — so a pocket does not reach that choice at all.

## During the read

- **Every area ring is cleaned of needles** (`parse.rs::collapse_slivers` in
  `crates/qwe_osm_loader/src/parse/relations.rs::push_area`,
  the one choke point every parsed area flows through). Only local needles collapse:
  a self-touching ring whose halves meet far from the touching vertex still needs the door
  snapped at the assembly step.
