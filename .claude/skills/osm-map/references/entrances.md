# Entrances — real doors and the generator

Detail behind `crates/qwe_osm/src/entrances/`. The summary lives in `CONTEXT.md`; the coverage
counts per city live in `osm-coverage.md` next to this file.

## Real OSM doors

**Entrances** (`crates/qwe_osm_loader/src/parse/elements.rs::parse_entrance` + `crates/qwe_osm_loader/src/parse/finish.rs::attach_entrances`) — `entrance=*` **nodes**
(the only nodes the Overpass query asks for), minus `NON_WALKABLE_ENTRANCES`
(`no` = not a door at all, `garage`, `emergency`). An entrance in OSM is normally a
*shared node of the building outline*, so attachment is an exact vertex lookup on a
1 cm grid, not a nearest-neighbour search — it lands 82% of Tula's, 79% of Berlin's,
65% of Paris's. The rest are orphans (porch nodes, buildings outside the bbox) and are
dropped with a count on stderr. Overpass emits nodes before ways, so entrances are
buffered through the element loop and attached after it. Coverage is thin everywhere
(Tula 491 doors / 7 723 buildings; NY and Tokyo ~300 city-wide) — hence the generator
below. Real OSM doors always win *as points*: they are never moved. They are dropped in
exactly one case — a door that falls in an **arch** goes, because there is no wall there to
hang it on (see "An arch is not a wall" below).
They no longer stop the generator, though — a building mapped with one door is a
building mapped **halfway**, and it gets the rest of its cohort (see "topped up, not
skipped" below).

## Generated entrances

**Generated entrances** (`crates/qwe_osm/src/entrances/`) — synthetic doors for the ~98% of
buildings OSM leaves without one, with every parameter measured off the buildings that
*do* have them (5 cities, 14 941 attached doors; Tokyo's mirror 502'd and it carries
~310 doors city-wide, so it is absent from the sample). Two measurements drive the
whole algorithm:

- **A door faces the street.** Median angle between the outline edge's outward normal
  and the bearing to the nearest road: **0.0–0.9°** per city; 95.6% of real doors are
  within 45°, 98% within 90°. Distance from door to nearest road: median **0.7 m**,
  p90 5.8 m. So each outline edge is scored `road_distance + angle × 20 m/rad`
  (`ENTRANCE_FACING_PENALTY`), best-first, and doors go on the winning edges. A
  building with no road in reach still gets a door — it would otherwise vanish as a
  wander target.
- **Door count follows length, not area.** Doors per 100 m of perimeter run 4.4 (shed)
  down to 0.65 (station), so a linear density is wrong. And **length beats area as the
  axis**: across 10 358 mapped buildings the mean runs 1.22 → 1.26 → 1.53 → 2.04 →
  2.96 over the length bands, and length keeps separating *inside* a single area band
  (at 800–2500 m²: 1.90 at 40–70 m against **3.11** at ≥ 120 m). By residual variance,
  length alone (1.073) is no worse than area alone (1.078), and length + area + height
  is the best combination tried (1.036 against an ungrouped 1.229).
- **Building length** (`equivalent_length`) — the long side of the rectangle with the
  same area *and* perimeter: `L = (P + √(P² − 16A)) / 4`. Derived from those two rather
  than from an AABB, which doubles the reading for a diagonally-oriented slab, and
  which measures size rather than elongation. A shape more compact than any rectangle
  (`P² < 16A`) has no elongation and falls back to `P / 4`.
- **Abandoned mapping, and why the naive mean is unusable.** Averaging over *every*
  building with ≥ 1 mapped door gives 2.73 doors at 120–200 m and 3.70 at ≥ 200 m —
  that is **one door per 94 m and per 133 m of building**. No such building exists.
  The cause is mappers who tag one door and stop; those buildings drag the mean down,
  and the longer the building the worse the damage. Restricting to buildings with
  **≥ 2** mapped doors removes exactly that failure and gives 3.35 / 4.18 / 4.42 for
  the 70–120 / 120–200 / ≥ 200 m bands. That is the estimator the cohorts use above
  40 m. It is not unbiased either — selecting on ≥ 2 cannot produce a 1-door result —
  so below 40 m the full-sample means are kept, where "one door" is the true answer
  and mapping is complete anyway. For reference the ≥ 3-door selection (mapping
  unambiguously enumerated) reads 4.40 / 5.48 / 5.67, so the values below are the
  conservative end of the plausible range, not the middle.
- **Entrance cohorts** (`crates/qwe_osm/src/entrances/cohorts.rs`) — length × height, with area as a
  demotion guard. Height only
  separates the long bands (at 70–120 m: 1.86 low vs 2.23 tall; at ≥ 120 m: 2.64 vs
  3.07 — about ±10% either side of the band); on short buildings it is noise (1.27 vs
  1.22). `p10 = 1` in every cohort, so the floor is always 1 door; `max` is the p90 of
  the same selection the mean comes from.

  | cohort | length | height | what it is | mean | max |
  |---|---|---|---|---|---|
  | hut | < 20 m | any | garage, kiosk, small detached house | **1.2** | 2 |
  | house | 20–40 m | any | terrace section, small block, shop | **1.35** | 3 |
  | row | 40–70 m | any | long shop, school wing | **2.0** | 4 |
  | block | 70–120 m | < 12 m | wide low corpus | **3.0** | 6 |
  | block, tall | 70–120 m | ≥ 12 m | apartment/office corpus | **3.7** | 6 |
  | slab | 120–200 m | < 12 m | long low corpus | **3.8** | 8 |
  | slab, tall | 120–200 m | ≥ 12 m | the *dom-korabl* | **4.6** | 8 |
  | quarter | ≥ 200 m | < 12 m | a whole block under one outline | **4.0** | 8 |
  | quarter, tall | ≥ 200 m | ≥ 12 m | — | **4.9** | 8 |

  A building with **no** height lands in the low branch (measured "unknown" tracks the
  low rows). **Area guard:** below `COHORT_SMALL_AREA` (800 m²) a long building is
  demoted to `row` — a 100 × 4 m garage row is long but has no podyezdy, and the
  measured 120–800 m² × 70–120 m cell is 1.46, not the long cohort's 3+.
- **The pitch law beats the cohort mean, and drives the count.** The two measurements
  contradicted each other and the cohort table lost. Independent evidence for a fixed
  pitch: (a) the median gap between adjacent real doors is 26.7 m pooled, 22.6 m in
  Tula; (b) in the only exhaustively-enumerated sample anywhere — Tula's
  `entrance=staircase` *podyezdy*, which mappers list by convention — metres of length
  per door holds at **21.8–27.4 m in every length band**, from a 40 m house to a 200 m
  slab (1.43 → 3.26 → 3.58 → 5.75 doors). A cohort mean of 4 doors on a 200 m building
  means one door per 60 m and is incompatible with both. So `entrance_count` takes
  `length / ENTRANCE_SPACING`, and the cohort supplies only the **ceiling** (a 200 m
  factory is not a dom-korabl) and the small-building case where the pitch law yields
  zero.
- **Spacing** — `ENTRANCE_SPACING` 25 m is the measured median gap between adjacent
  doors (26.7 m pooled; 22.6 m in Tula, where *podyezdy* are the best-enumerated doors
  anywhere in the sample). `ENTRANCE_MIN_SPACING` 12 m is the hard floor — the measured
  p10 is 4.5 m, but a navtile is 2 m, so doors closer than ~10 m resolve to the same
  tile and are not distinct targets. `facade_capacity` caps how many doors one edge
  absorbs so a long facade cannot hoard them.
- **The pitch is a property of the building, not of the module** (`mod.rs::DoorPitch`).
  A dwelling is measured in *подъезды* every 25 m; a **retail box**
  (`qwe_osm::model::is_big_box` — see **Retail box** in `parse-buildings.md`) has no подъезды at all, it
  has **entrance groups**, and between the lobbies of a «Магнит» or a «Лента» there are
  fifty-odd metres. So a big box carries `BIG_BOX_ENTRANCE_SPACING` 55 m and
  `BIG_BOX_MIN_SPACING` 45 m, its own cohort (`mean` 2, `max` 25 — a backstop the pitch
  law must never hit, set to what the law asks of the largest box in the cache: 25 groups
  on «Макси»'s 1390 m; the dwelling ceiling of 8 is under a third of that), and its count
  is taken off the **perimeter** instead
  of the equivalent length.
  Three separate defects, all reported from one frame of ТРЦ «Макси» (`building=yes` +
  `shop=mall`, **64 257 m², a 1390 m outer ring** — that is the ring `assemble_rings`
  builds out of the relation's two outer way-members; measuring the longer member alone
  gives 52 321 m² and 1126 m, and those figures stood here wrongly for a while), and each
  needed its own half of the fix:
  - **too few**: the ceiling of 8 is one door per 174 m of wall;
  - **too few again**: `equivalent_length` is 585 m on that 1390 m perimeter, because it
    answers "how elongated", which is the right question for a slab whose ends are blind
    and the wrong one for a box with entrances on every side. Hence the perimeter;
  - **all in one place**: facades are walked by *proximity to a road*, and on a
    kilometre-long outline the edges near the road are neighbours of each other, so every
    door landed in the one corner closest to the street. The minimum gap, nearly four
    times the dwelling one (45 m against 12), is what pushes the next door on round the
    building. Pinned by
    `a_shopping_centre_spreads_its_entrances_around_the_perimeter`.
- **A step in the outline is not a facade** (`ENTRANCE_MIN_FACADE` 6 m). OSM traces a
  block with two- to four-metre steps — a stair projection, a bay, the joint between two
  sections — and such an edge is often *nearer the street* than the wall it steps out of,
  so it scores first and used to take a подъезд: `facade_capacity` returned at least one
  door for any length at all. Reported from the map and confirmed by a per-facade dump: a
  ten-storey block put two doors on its 43 m street wall and the third on a 4 m stub by
  the corner, while its long wing stayed blank. Below the threshold an edge yields
  nothing and the doors fall through to the next real wall by score. The last-resort pass
  (a building with no free wall at all, or one made of nothing but steps — a 3 × 3 kiosk)
  still allows them, since a building with no door drops out of the wander targets.
- **An arch is not a wall** (`PassageIndex`) — a `tunnel=building_passage` road runs
  *through* the building and `buildings::arches` cuts the wall out for its full height, so
  a door there stands in a hole: `layers/walls.rs::push_doors` refuses to draw a leaf inside an
  existing opening, and the entrance survived anyway — the `doors` gizmo circling a gap and
  a pawn walking into it. Every candidate is now dropped within
  `road.width / 2 + ENTRANCE_ARCH_CLEARANCE` (3 m — about a panel, which is how far the
  patch around the opening reaches) of a passage centreline, and so is the courtyard twin
  of a through подъезд, since the far mouth of the same arch is exactly where the ray
  comes out. Lookups go through the same 60 m grid the road index uses, with each segment
  registered in the cells of its **inflated** box so one cell lookup answers. **The arch is
  the one rule the last-resort pass keeps**, and that is what makes the fallback two-level
  (`Pass::LastResort` → `Pass::Forced`): the pass drops the neighbour probe and the
  edge-length threshold, but it walks several points on several edges
  (`facade_capacity(.., stubs = true)`), so skipping the ones in a passage costs nothing
  while a door in a hole is not drawn at all. Only when *every* point of *every* edge is in
  an arch does `Pass::Forced` place the door regardless — a building with no door at all is
  worse. **A door mapped in OSM is measured against the arch as well**, and this is the one
  thing about a real door the generator may change: OSM puts the ends of a
  `building_passage` on the outline's own vertices (`buildings::arches`), which is exactly
  where an `entrance=*` node sits, so the two do coincide — rarely in the Tula extract, but
  at the same cost, a gap with a gizmo circling it. Such a door is **dropped, never moved**
  (moving a surveyed point is what this generator must not do), it stops counting towards
  `wanted`, and the cohort tops the building up on a free wall.
  Passages stay in `RoadIndex` and still score their facade: an arch
  wall usually *is* the street wall, and the доводка is about where the door lands on it,
  not about which wall wins.
- **Blocked walls** (`FootprintIndex`) — a wall a neighbour stands against carries no
  door. OSM buildings routinely touch, share an outline edge, or overlap outright, and
  a door placed there sits *inside* the neighbour: invisible from the street and
  unreachable. Every candidate point is probed `FootprintIndex::blocks_door` — one navtile
  (`ParseKnobs::navtile`, handed to `generate_entrances(map, navtile)` as an argument, 2 m
  by default) along the edge's outward normal — and a probe that lands inside another
  `AreaKind::Building` kills that slot; the facade simply yields fewer doors and the
  next one by score picks them up. The probe distance is also the smallest gap worth
  a door — less than a navtile of free space in front and nobody can stand there.
  Lookups go through a 30 m uniform grid over the building outlines, built once per
  map. A building **walled in on every side** (usually a corpus that a mapper also
  traced over as a block-wide outline) still gets one door on its best facade — it
  would otherwise vanish as a wander target — and the count of those is logged
  (`N buildings have no free wall for a door`).
- **A residential building is also counted by its plan and its height**
  (`plan_sections`), and that count is a **floor** under everything else — applied after
  the cohort ceiling, because the ceiling is drawn by length bands and is exactly what
  cannot see storeys. The cohort's blind spot was reported from the map: a Tula
  nine-storey 32 × 32 m block — a thousand square metres of plan, a hundred-odd flats —
  has an "equivalent length" of 32 m, lands in the *house / shop* band (mean 1.35) and
  came out with **one** door. The measurement barely contains such buildings: подъезды
  are enumerated exhaustively in Tula, and Tula's nine-storey blocks are long, where the
  pitch law already works.
  `ENTRANCE_FLOOR_PLATE` is 300 m² of plan per подъезд **at nine storeys** — four flats
  and a stair-and-lift core — which on a 12–14 m deep section reproduces the measured
  21–25 m pitch, so the new floor and the old pitch law agree where both apply.
  **Height enters as a square root**, not linearly: flats are plan × storeys, but a
  подъезд is a *stack*, so its own capacity grows with height too and a volume-linear
  count would charge for the height twice (a 200 m block would want a door every eight
  metres). It cannot cancel out either — a taller building spends more of its plan on a
  wider core with two lifts — so `sqrt(storeys / 9)`: 0.75 at five storeys, 1.0 at nine,
  1.37 at seventeen, 1.67 at twenty-five.
  Three exemptions: **not housing** (`Apartments` and `Other` only — a school, a mall or a
  warehouse is entered through its walls, not through stacks of flats); **not tall
  enough** — no height in the data at all, or under `SECTION_MIN_HEIGHT` (12 m, the same
  `COHORT_TALL_HEIGHT` by which the cohort tells a tall building from a low one), since a
  stack of flats is what the rule counts and a three-storey outline has none; and the
  **свечка**, a compact new tower (`TOWER_MIN_HEIGHT` 45 m with a plan under 900 m² and
  under 35 m long), where one lobby for the whole building is normal and the rule stands
  down.
- **A half-mapped building is topped up, not skipped.** A building with any mapped
  `entrance` used to be passed over whole, so a London block a quarter of a kilometre
  long kept the single door its mapper had marked before losing interest — the very
  behaviour the "two doors or more" threshold above guards the *measurement* against,
  left unguarded in the *generation*. Mapped doors now go into `place_along` as
  already-placed points: `wanted` is how many doors the building should end up with, the
  real ones count towards it and hold their spacing, and the generator only fills what is
  missing. Real doors are never moved and they stay first in the list; the one that is
  dropped is a door in an arch. Only the added ones are counted as generated in the log
  line — and that subtraction is **saturating**, because a building whose mapped doors all
  went into an arch ends up with a shorter list than it started with, which is zero
  generated, not a negative count.
- **A section's подъезд is through** (`through_doors`) — a panel section has two doors per
  подъезд, street and courtyard, standing opposite each other, and on an aerial photo
  that pairing is plain. It is **the same подъезд**, so the cohort count does not grow: the
  twin is added after placement, not asked for. **The point count does grow**, and nothing
  in the model tells the two apart: the courtyard leaf goes into `PolyArea::entrances` as an
  element of its own, and every consumer reads that list as entry points — a pawn's
  destination "into this building" is drawn from it uniformly (`human::building_target`, so
  half a long block's wander targets are now in the yard), the load line sums its length, the
  `doors` gizmo circles each point and `layers/walls.rs::push_doors` hangs a leaf on the wall for each.
  That is accepted, not overlooked — a подъезд really is entered from the yard as often as
  from the street — and until the model carries a pair (`at` + `through`) rather than a point,
  `generate_entrances` at least counts the twins as a term of their own: they are inside the
  `N generated` of the log line, and a second stderr line says how many of that N are
  courtyard halves rather than invented подъезды. A ray goes from each door into the
  building along its facade's inward normal, and the exit point qualifies only if it is
  `THROUGH_DEPTH_RANGE` (8–20 m) away on a wall facing back (`dot < -0.7`) and free of
  neighbours by the same clearance probe. Both ends of the range earn their keep: below
  8 m is a garage box, not a подъезд (a 100 × 4 m garage row is exactly the long-but-shallow
  shape the length gate alone would let through), and above 20 m is a **свечка** — a
  compact new tower, whose entrance is often single, and a second door on its back would
  read as a bug. `through_entrances` gates on use as well (`Apartments` or `Other` — the
  latter because `building=yes` is half the city and holds its panel blocks) and on
  `THROUGH_MIN_LENGTH` 40 m, below which the building is a house, not a section.
- **Determinism** — the count is the only random draw (`floor(mean)` plus one more with
  probability `frac(mean)`, which reproduces the cohort mean exactly), and its LCG is
  seeded from the building's own first vertex — same family as tree planting. A given
  building therefore gets the same doors on every launch, independent of extract order
  or of which buildings were parsed before it. Neighbours matter only through their
  geometry (the blocked-wall test above), never through parse order.
- **Seeing them** — the `doors` row of the Debug tab's Overlays section (`DebugDoors`,
  remembered by `prefs`) draws a gizmo circle on every entrance, real and generated
  alike. Same shape as `movepath`: per-frame gizmos culled to `DOORS_VIEW_SCREENS`
  around the camera, because ten thousand ungated gizmos cost a frame.

**Measurement bias, on the record:** the means come only from buildings that have at
least one door mapped, and a mapper who tags one door often stops there. So these are
lower bounds, most trustworthy for `hut`/`house` (a house really does have one door)
and least for the large cohorts.
