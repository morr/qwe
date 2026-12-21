# Grid navmesh fill — mechanics

Detail behind `navigation/navmesh/{fill,gates,raster,reach}.rs`. The one-line fill rules
and their order live in the navigation-deep skill; the terms in `CONTEXT.md` (Navigation).

## The three fill steps

In code the fill is three steps — `fill_base` (everything up to the walls), `fill_fences`,
`carve_passages` — because `open_sealed_fences` re-lays the last two on a clone of the
first instead of refilling the city.

**The fence gap cache builds beside `fill_base`** (`fill_from_mapdata`), on a helper
thread while the base rasterizes — why the race is harmless, and where a navmesh that
never ran the fill gets its cache: the comment at the call and the one in `gates.rs`.
Measured: the fill step of the warm Paris entry 257 → 140 ms (journal 62).

## Ordinary roads and rails never touch the grid

**Ordinary roads do not touch the navmesh** (`CONTEXT.md`, Navigation) — and so road
**rendering** (`map/roads.rs`, `MeshBuilder::push_ribbon`) and
road **rasterization** (`Navmesh::set_polyline`) are two independent code paths
over the same `RoadLine`, and changing how a road is drawn cannot change where anything
walks. Changing `RoadLine::points` or `width` would change both at once.

**Rails do not touch the navmesh either, and deliberately so** — the doc of
`fill_from_mapdata`; `tests/navigation.rs` pins it.

## Fences block, with gaps

**Fences block, with gaps** (`Navmesh::fill_fences`, `footprint::fence_gaps`) — the
band is `FENCE_BAND_WIDTH` 0.3 m, physical, not the
zoom-grown drawn ribbon; the grid barely cares, the 4-connected centerline chain is what
blocks. The four kinds of **gap** `{ at, reach }`, why **never band overlap** (a street
running alongside a fence would have removed it end to end), and why a bridge cuts
nothing here but does on the picture (`qwe_osm::fences::BridgeDecks`, the osm-map skill)
— the doc of `fence_gaps` in `crates/qwe_osm/src/fences.rs`, and `CONTEXT.md`
(Navigation); `a_street_along_the_fence_leaves_it_whole` pins the overlap rule.

**The gap is cut out of the fence mask, never carved into the grid** — the bridge-curb
idiom; the `tile·√2` margin and why carving the road would reopen the house or water it
touches — the doc of `fill_fences` (`a_gate_does_not_open_the_house_behind_it`,
`a_footway_through_the_fence_opens_a_gate`). The polygonal mesh does the same in vectors:
all fence
ribbons **minus** 16-gon gap discs (circumscribed, so no hair of barrier survives at the
edge), one `Difference` into the blockers — never into the carves, which are subtracted
from the union of everything. **The renderer draws the same gaps**
(`qwe_osm::fences::fence_pieces` over the same discs, osm-map skill) — the grid alone cuts
`tile·√2` wider, a rasterisation allowance like the bridge deck's.

## Default gates

**Default gates** (`Navmesh::open_sealed_fences`, stored in `FenceLine::gates`) — run in
the load thread **between fill and prune**, from the snapped portal. The rule (a
**pocket** with a door or at least `SEALED_POCKET_MIN_AREA` 400 m², the point-blank
door, the gate tile on the street side, `GATE_ROUNDS`, `GATE_SPACING`) and the local
refill of a round (`fill.rs::refill_gate_boxes`, `gate_gap_boxes`, `passage_tiles`,
`extend_reachable`) are documented where they run — the rustdoc and comments of
`navmesh/gates.rs` and `navmesh/fill.rs` carry the Tula cases too. Pins:
`a_sealed_plot_gets_its_gate_on_the_street_side` and
`parity_tests::fences_block_and_gates_open_in_both_fills`. The rounds were verified bit
for bit against the full scan on five cities when the local refill landed (`1061ba59`);
no test in the repo holds that comparison.

Offline audit:
`cargo run --example fence_prune_audit -- [city]` builds the map with and without
fences and prints the audit numbers.

## Bridge curbs are impassable

**Bridge curbs are impassable** — the same two bands the renderer draws
(`footprint::curb_bands(road)` in `map/footprint.rs`, one construction for the grid
fill, the mesh build and the renderer, so the blocked strip matches the drawn one by
construction; why only the two longitudinal edges block — the doc of
`fill_from_mapdata`). All curbs block *before* any deck
carves — the render layering (curbs under fills) repeated in the grid, so at a
junction of two bridge ways one way's deck re-carves the other's curb and the bridge
is never walled across by its own curb. The deck carve that stops **half a tile
diagonal short of the curb centerline**, and why the barrier holds — the comment at it
in `navmesh/fill.rs::fill_base`.

A curb tile does
**not** block unconditionally: OSM cuts one physical bridge into several ways, so
each curb tile records
**every** way that owns it (`CurbTile::owners`) and the decision is an
**outward probe**. The probe, the `BridgeBands` spatial hash behind it and why the
index is exact, not approximate — the rustdoc of `CurbTile` and `BridgeBands` in
`navmesh/fill.rs`, the comments at the probe.

**The curb tiles live in `bevy::platform::collections::HashMap`, not `std`'s**, like
the map's indexes (the `bevy` skill says why in general, the osm-map skill what it
bought there). Here it bought **nothing measurable** and is kept only for one
vocabulary. **The swap cannot move the mesh**, which is what had
to be checked before making it in a replay-bearing fill: the blocking decision is taken
per tile from its own owners, and the seal pass collects into a `Vec` and applies
after the walk, so neither reads a neighbour the same round — the iteration order is
not an input to either.

A **joining** non-bridge
road opens the curb its panel covers, and the rule only refrains from
blocking, it never re-opens — the comment in `fill_base`. **The
polygonal mesh mirrors it the same way** (since №76): the road's ribbon is subtracted
from the curb bands only, never from the union of obstacles — as a global carve it let
the road walk through water and houses that the grid blocks here. After the
deck carves a **seal pass** restores the barrier where it degraded to corner contact
— the northstar `OrdinalGrid` (HPA*, Theta*) steps straight through it, the
thin-waterway hazard again; which of the two open orthogonal neighbours of such a
diagonal pair it blocks and why — the comment at the pass. Known cost of a
single-level grid: a street passing *under* a dry overpass gets the curb
bands stamped across it — passable where the street runs, blocked either side
of it.

## Linear waterways block, unlike rails

**Linear waterways block, unlike rails** — a `WaterLine` is water, and water is crossed
by bridge, not waded. The rail hazard they carry, and the two things that keep the map
connected and both are load-bearing — the bridge carve runs *after* this fill, and
**culverts do not block at all** (`WaterLine::tunnel`) — are in the doc of
`fill_from_mapdata`. The one place the fill stops short of the capsule is the
**culvert portal** (`set_polyline_capped`) — its doc, and the comment in `fill_base`.

## A rasterized polyline is a 4-connected chain, by construction

**A rasterized polyline is a 4-connected chain, by construction.** Why the capsule test
of `set_polyline` alone is not a barrier (the corner-touching band that northstar and
`line_of_sight` step through — the Tula stream), why the centerline walk is the answer
and a minimum width was rejected: the doc of `set_polyline`. Pinned by
`tests/navigation.rs`. The walk's arithmetic is the №184 rule: the step across a
boundary is added saturating, and a walk longer than `MAX_WALK_TILES` (far past the
map's diagonal — broken geometry upstream) is refused with an `error!` before it
starts, instead of billions of steps on the load thread. `line_of_sight` needs no
such cap: its probe steps a quarter tile and the ray leaves the grid within one
map diagonal.

## Building passage (арка)

**Building passage** (арка) — a road that runs *through* a building: OSM
`tunnel=building_passage`, or `covered=building_passage|yes` (both tag styles occur;
`tunnel=yes` is an underground tunnel and is **not** one). `crates/qwe_osm_loader/src/parse/tags.rs::is_building_passage`
sets `RoadLine::passage`; the navmesh carves those centerlines passable **last**, after
buildings and walls, and caps the width at `PASSAGE_MAX_WIDTH` — why both, in
`fill.rs` and `settings.rs`.
**The carve reaches half its width past both ends in both fills.** The grid gets it for
free — `set_polyline` is a capsule; the polygonal mesh extends the ribbon's end links
(`polymesh/build.rs::extended_ends`; the Tula kremlin case that forced it is in its
doc). Pinned by `polymesh/tests.rs::an_arch_opens_a_barrier_lying_right_at_its_mouth`;
`cargo run --example navmesh_probe -- tula <x,y> …` prints, for points and for every
passage near the first one, the grid and mesh verdicts side by side.
How the arch is drawn (the wall opening) is in the osm-map skill.

**Walls and watercourses end the same way in both fills** (since №76) — the mesh
extends a wall ribbon's two ends and a watercourse's free ends the way the grid's
capsule does (`extended_ends`, `water_line_caps` — an end at a
culvert mouth stays cut flat in both fills). Butt-cut, the mesh left dry ground past a
stream's end (7 tiles in Tula) and a gap past a wall's end (5 tiles in Moscow) where the
grid blocked. Pinned by `parity_tests::a_free_stream_end_is_round_in_both_fills` and the
«торец стены» probe of `a_wall_blocks_in_both_fills`.

## Row-span rasterization

**Row-span rasterization** (`row_spans`) — how an area is filled row by row, with
holes subtracted as intervals: the doc of `row_spans` and `ring_spans` in `raster.rs`.
Replaced a
point-in-polygon test per tile of the AABB, which on London's Thames (huge bbox × long
ring) cost 6.3 s of a 6.5 s fill; now 30 ms.

## prune_unreachable and the portal snap

**prune_unreachable** — the shared `reach::flood` from the portal, taken as a **world
point**; passable-but-unreachable
pockets (enclosed courtyards, islands) become impassable. Its 4-connectivity and the
early exit on a blocked start (`pruning_from_a_blocked_start_cuts_nothing`) — the doc
of `prune_unreachable`.

**PortalPos** (resource) — actual portal position. `snap_portal_position` spirals out to
the nearest tile with clearance derived from `PORTAL_DIAMETER`, capped at
`PORTAL_SEARCH_METERS` = 400 m (`settings.rs`, next to `PORTAL_DIAMETER`). Nothing clear
inside the cap ⇒
`None`, and the load thread (`map/prepare.rs::fill_navmesh_and_snap_portal`) logs
`no clear spot for portal` and keeps the raw hint — the prune flood then starts from
the unsnapped point and cuts nothing.

**What the clearance is for** — the **demon rim**, and why the square is checked on the
grid **before** the gates and the prune: the docs of `portal_clearance_tiles` and
`snap_portal_position` in `navigation/mod.rs`, pinned by
`the_snap_clearance_covers_the_demon_rim`;
`examples/audit/polymesh_start_area` reports the square after both.

**The audit reads the snapped portal, not the hint** (`examples/audit/polymesh_start_area`)
— how it builds the portal and what its three lines per city mean: the example's module
doc.

**The snap is grid-only — the one place the two fills' verdicts part** (№152 met it on the
replay yard, №153 read the live side): a hint inside a sealed courtyard that holds
the clearance square keeps the courtyard on the grid and loses it on the mesh, and every
search from the portal is a `StartOffMesh` (the doc of `snap_portal_position`).
Nothing at load time compares the portal with the mesh — the comparison is a measurement,
`examples/audit/polymesh_start_area` at the live radius (pass `0.2`: the example's own default
is `0.4`): `on mesh exactly = true`, the rim, the probes, and `free by the grid` in the
thousands (a sealed yard leaves a handful). Status quo, pinned by `snap_portal_position`'s
tests and `tests/determinism.rs`; a check in the load thread is the owner's word.

**The agent radius does not reach the snap** (№154). The grid does not depend on it, the snap
reads the grid, and the radius slider rebuilds the mesh in play without re-snapping
(`poll_polymesh_build`) — so a portal seated at 0.2 is not guaranteed a seat at 0.6: a yard
whose gap the grid keeps open can close under inflation and take the portal with it
(`a_yard_gap_the_grid_holds_open_closes_with_the_agent_radius_and_drops_the_portal`, the
mechanism is in its doc). The
same on a cold entry, where the thread builds the mesh for the radius saved in
`settings.toml`. On the cached cities it does not happen: `on mesh exactly = true` for all 13
at 0.3 / 0.5 / 0.6, the demon rim clean — the clearance square leaves the nearest contour
≥ 20 m from the portal, the rim 19 m. What stands is the trace, not a fix: a finished build
the portal does not seat on logs `portal … does not sit on the mesh built for agent radius …`
(`warn_portal_off_mesh`, from the poll and from the world entry) and moves nothing.
Moving the portal, or a snap over both fills, is the owner's word.
