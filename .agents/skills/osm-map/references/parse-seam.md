# The parse seam — reading the elements, finishing the map

Detail behind `crates/qwe_osm_loader/src/parse.rs` — with the element half in `crates/qwe_osm_loader/src/parse/elements.rs`, the
way reading in `crates/qwe_osm_loader/src/parse/ways.rs`, ring assembly in `crates/qwe_osm_loader/src/parse/relations.rs` and the finishing
passes in `crates/qwe_osm_loader/src/parse/finish.rs` — and the parse tests. Siblings: `parse-buildings.md`
(the building readings and passes) and `parse-geometry.md` (the geometry passes —
sidewalks, blocks, lots, pockets, rings). `SKILL.md` keeps the model (**MapData**) and
the map of the pipeline; tag coverage lives in `references/osm-coverage.md`.

## The parse seam: reading the elements, then finishing

`parse(json, bounds, knobs)` is two halves with a line between them, and the line is what
makes a single pass reachable. The **window** (`GeoBounds`) is the parse's other input
that is not in the Overpass answer: the parse asks it its size in metres (`GeoBounds::size`)
and the planting puts nothing past that edge — where the map ends is the window's
say-so, never `settings::MAP_SIZE`, which the parse does not read. `GeoBounds::project` is
the one door every map coordinate passes, and it `debug_assert`s the metre is finite:
the JSON carries no NaN or infinity, so a non-finite metre means a latitude or longitude
past `f32` or a window with a zero scale — in release the metre goes on, but **a way with such a point is no way**: `parse::project_points` (through `GeoBounds::metres`, the projection without the assert) answers `None` and an `error!` names the way; a relation member the same. The four node readers still take the point as is. **`ParseKnobs
{ shape, navtile, raw }`** (`model/knobs.rs` — the model's: `MapData::knobs` stores it and
the parse only consumes it) are
the parse's inputs that are not in the Overpass answer: the road shape, of which the parse
reads the **lane width** (the sections — and by the width the houses, blocks and lots
move; the other four numbers are a way to draw), the navtile size (the
door generator's clearance, one tile in front of a door, carried by
`entrances::FootprintIndex`) and the **Raw OSM** level (below). **The parse reads no process global** —
`Default` is the knobs' defaults (3.3 m, and the parse's own nominal navtile
`NOMINAL_NAVTILE_SIZE`, 2 m — `src/grid.rs` of the game asserts that its default equals
it, so the
panel opens on the size the doors are cut for) — the fixture, the tests, the bench and the replay parse with it; the game's
load thread gets the knobs from `loading.rs::start_job`, the roads gallery the shape off
its own `RoadShapeOnMap`. `finish_parse` stores them in the map as
**`MapData::knobs`** — the snapshot of what the world was parsed with, which the
world-reload condition (`city.rs::parse_knobs_diverged`, through
`ParseKnobs::diverged` — the snapshot's own comparison, the one the snapshot file of
`snapshot.rs` is judged by too: the lane width, the navtile and the raw level, none of
the other shape numbers), the paint's global
(`roads::shape::adopt_lane_width`) and the roundabout legs (`roads::leg_sections`) read;
**A shape number that is not a number reads as its default** — the `RoadShape` getters
(`f32::clamp` passes NaN as is): a `nan` in `settings.toml` made every street width NaN
through the sections, and `NaN != NaN` in `diverged` reloaded the world forever. The group
is not on `prefs::Scale` — the door is the model's getter, and the snapshot file is named by
that same getter: a width that is not a number names the snapshot like the default, and each
is accepted for the other (pinned by `snapshot::a_lane_width_that_is_not_a_number_names_the_snapshot_like_the_default`).
The knobs stay the exception: **the snapshot is the one source that can hold a number the
parse never wrote** — bincode carries any bits of an `f32` — so `snapshot::decode` refuses a
line whose width, verge or verge probe is not a number as a corrupt file (pinned by
`snapshot::a_snapshot_with_a_line_that_is_not_a_number_is_corrupt`), the same for a tagged
building height or storey count, a structure radius or height, a tree crown radius or row
spacing (`snapshot::a_snapshot_with_a_size_that_is_not_a_number_is_corrupt` — it also pins
that a non-number in the knobs still decodes), and for a street network whose way points
past the road list (`snapshot::a_snapshot_with_a_street_pointing_past_the_roads_is_corrupt`),
and the ribbons need no
door of their own (`meshing/tests.rs::a_ribbon_with_a_width_that_is_not_a_number_lays_nothing`).
**A point gets no door on purpose** — the release parse writes a node position that is not a
number legally (`GeoBounds::project` asserts only in debug), so a point is held where it is
read: the consumers and their pins are the snapshot's own paragraph in `CONTEXT.md`.
a map built by hand in a test carries the defaults.

- **`read_elements(response, bounds) -> (MapData, Pending, ReadReport)`** (`crates/qwe_osm_loader/src/parse/elements.rs`) —
  the element loop and nothing else. What comes out is *raw*: houses still standing in water, churches
  without a faith, skewed outlines, no doors, no trees. `Pending` is what has nowhere to go
  yet: the entrances (Overpass hands out nodes before ways, so at that moment the
  buildings do not exist). The roads with no `sidewalk*` tag at all, whose sidewalks the
  blocks around decide once the buildings are read, need no list there: they carry
  `SidewalkSide::Inferred` on the `RoadLine` itself.
  Its last act is the **OSM contours** snapshot (`contours.rs`, `MapData::osm_contours`):
  a copy of every road axis (streets and paths apart), every other line (rails,
  watercourses, fences, walls, tree rows, pipes) and every ring of every area vector and
  road area — the geometry before a single finishing pass moved it. Only points; the tags
  are on the map already. `ReadReport` logs its size (`osm parse: N contour points kept
  for the OSM overlay in …`). The overlay draws it —
  `contours_overlay.rs::mesh_osm_contours`, the drawing half; the snapshot itself is data
  and travels with the parse: street axes
  magenta with a square on each vertex (an OSM node; none on a vertex that is not a
  number — the axis is cut there by the ribbon), paths cyan, other lines blue, area
  rings yellow, flat material at `Z_OSM_CONTOURS_OVERLAY` 29.5 over the network overlay — in the Debug tab
  (`OSM contours`) and in the roads gallery (`Contours`, `ROADS_CONTOURS=1`). It is the
  cheap half of the **raw OSM** question («data or our parse?»): no reload, one frame.
- **`finish_parse(&mut MapData, &Pending, ParseKnobs) -> PassReport`** (`crates/qwe_osm_loader/src/parse/finish.rs`) — the
  **eight** finishing passes
  (step 0 is the street sections, `qwe_osm::network::sections`, since the width they
  set is read by the passes after them — and right before them the roundabout tail Ys
  are straightened, `qwe_osm::network::rings::straighten_tails`, which moves nodes and cuts a
  way and so must run before the network is assembled; `references/roads.md`, **A tail
  Y is straightened in the data**) in their one correct order. **That order is their
  interface.** The numbered list (0–7), each with its "why here", lives on
  `finish_parse`'s doc comment; a pass's own doc comment only points at its step number.
  The list does not plant trees: the parser leaves the tag facts on `MapData` — tree rows,
  tree nodes, the area vectors (`references/model.md`) — and the game places the trees,
  in its own load lane (`src/map/trees/planting.rs`, `references/trees.md`), by the
  window of the extract. `RawOsm::Draw` (no generated trees) is therefore the planting's
  rule now: it reads `knobs.raw` on the assembled map.
- **The ground pockets are not one of the eight steps.** `osm/ground_pockets.rs::fill_ground_pockets`
  reads the drawing — the corner fans the renderer lays (`corner_paving_contours`) — so the
  module stands outside `parse/` and the sowing runs **after** `finish_parse`, from
  `osm/assemble.rs`, the door to the map as the game
  sees it, with its own `osm parse:` line. The sowing used to stand between the lot pull and the
  doors; then it moved after the parse, and the planting — still a parse step then — stopped
  seeing the green the pockets grow (detail and the measurement — `parse-geometry.md`,
  **Ground pockets sown with grass**). Since the planting left the parse too it runs on the
  assembled map, after the pockets: a forest tree avoids the meadow a pocket grows.
- **Two doors over one parse, and which one a caller takes is a rule.** `parse(json, …)`
  and `parse_response(&response, …)` are the parse alone: the map comes back **without
  ground pockets**, and that is what the fixtures want — `fixture::Overpass::parse`
  goes through `parse`, so a fixture scene has no pockets however many roads and blocks
  it lays, and a parse test never depends on the drawing. The parse doors take the
  **window** (`GeoBounds`), never a city: the city is resolved into its window on the
  game's side (`City::extract().bounds()`), so below the doors nothing knows a `City`.
  `osm/assemble.rs` is the door of
  everything that draws or plays the map: `assemble(json, …)` (the text — the load door's
  `download::assemble_logged`) and
  `assemble_response(&response, …)` (an already deserialized answer — the roads gallery
  cuts its windows out of one, and the diagnostic tests read a file) are the loader
  crate's two (`qwe_osm_loader::assemble`), which take the finisher as a parameter — the
  game's door hands them its own, `finish`, the pockets. Either way it is the parse
  followed by the pockets, under the same Raw OSM rule as every other pass. A test that
  needs pockets on a scene of its own sows them by name — that is what
  `osm/ground_pockets/tests.rs` does; one that needs them on a real city loads it through the
  assemble door (`roads/tests/support.rs`). The rule is pinned on one scene spoken in OSM
  tags — twice: by the crate, with a finisher of its own
  (`the_door_is_the_parse_and_the_finish`), and by the game with its pockets
  (`assemble.rs`'s own test, `the_assembled_map_is_the_parse_and_the_pockets`): the
  same JSON gives no pocket through `parse`, one through `assemble` and the same map
  otherwise, and none under Raw OSM.
- **A pass never counts steps along an edge by hand** — `qwe_osm::along::steps(length, step)`;
  the ceiling is a million steps, far above any city edge, so a real city is sampled exactly
  as before. Places that count a bare `.ceil() as usize` (zero allowed) take
  `along::ceil_count`, a `.floor() as usize` — `along::floor_count`: the cap on the
  cast instead, so a zero-length edge still gives zero.
- **A narrow pass takes a pass context, not the whole map** (`crates/qwe_osm_loader/src/parse/lots.rs::PaveLotsCtx`,
  the pilot): `pave_lots(PaveLotsCtx)` — a struct of shared references to exactly what the
  pass reads (`roads`, `buildings`, `parks`, `woods`, `grass`, `sand`, `water`, `fences`)
  and the one `&mut` it writes (`parking`). The field list is the pass's contract with the
  map — what is not in it is not touched — and a test builds it by hand, empty slices
  standing for the inputs its scene has none of. `<Pass>Ctx::of(&mut MapData)` is the
  bridge `finish_parse` calls it through. The same shape carry `crates/qwe_osm_loader/src/parse/pavements.rs`
  (`InferPavementsCtx`: roads in and out, three green layers in) and `crates/qwe_osm_loader/src/parse/faiths.rs`
  (`ResolveFaithsCtx`: buildings, the one field it both reads and writes) — a converted
  pass lives in its own `parse/` module with its tests beside it. A pass that follows
  **ten fields or more** stays on `&mut MapData` — its footprint is the map itself
  (`sections::apply`, `square_skewed_houses` and
  `pull_houses_off_sidewalks` — ten and eleven fields through `vertex_uses`/`Obstacles` —
  `pull_areas_to_roads`; the ground pockets are not a pass of this list at all — their
  sowing stands outside the parse, `osm/ground_pockets.rs`).
- **The surroundings measure is an explicit input.** `finish_parse` builds
  `qwe_osm::surroundings::Surroundings` once, over the buildings left after the drowned pass, and
  hands it to `infer_sidewalks(&mut roads, &Surroundings)` — no lazy `OnceCell`, no reader
  rebuilding it; the parse is the one place outside the cars layer that asks it.
- **Raw OSM** — `ParseKnobs::raw: RawOsm` (`Off` / `Parse` / `Draw`), a plain value of the
  model (`model/knobs.rs`): its Bevy roles — a persisted settings group `debug.raw_osm`, the Debug tab's
  `Raw OSM` row beside `Navtile`, the gallery's `Raw OSM` row / `ROADS_RAW=parse|draw` —
  sit on the twin **`RawOsmKnobs`** (`map/osm/raw_osm.rs`, the `RoadShapeKnobs` shape), and
  the load thread and `parse_knobs_diverged` convert the knob into the level. With any
  level on, `finish_parse`
  skips: `qwe_osm::network::rings::straighten_tails`; `qwe_osm::network::sections::apply` — replaced by
  **`sections::apply_raw`**, which still glues the network (the drawing and the network
  overlay read it, and gluing changes no data) but infers no lanes: only a way with a
  `lanes` tag gets the section width, the rest keep the class width `road_class` read, and
  `lanes` stays `None` on them; `drop_buildings_in_water`; `infer_sidewalks`,
  `infer_pavements`, `verges::measure_footways_beside_streets` — replaced by
  `drop_untagged_sidewalks` (every `SidewalkSide::Inferred` becomes `None`: **a sidewalk
  only where `sidewalk*` says so**); `resolve_faiths`; `square_skewed_houses`,
  `pull_houses_off_sidewalks`, `pull_areas_to_roads` and, as its own line of the same
  step, `pave_lots` (with the `LotKind::Ground` it settles — every lot stays what
  `area_kind` read); `generate_entrances`. The ground pockets are skipped by the same
  rule, but by the door that sows them — they are not one of the steps. **`attach_entrances` stays** — a
  mapped door is data. Planting runs (the tree nodes are data), and on the `Draw` level its
  woods and rows are thrown away: no generated trees. The `Draw` level also stands no cars
  and no wagons (`cars::park_on`, `wagons::mesh_wagons`) and draws roads raw
  (`references/roads.md`). **The draw additions are an enumerated set**
  (`map/osm/raw_osm.rs::DrawBuildout`: decorated roads, lot/pitch markings, parked cars,
  standing wagons, planted trees) — `RawOsm::Draw` disables it whole, and each consumer asks
  `raw_osm::disables(raw, DrawBuildout::…)` for its own member; a new draw build-out joins
  the enum and its `ALL` line instead of growing a private branch. The list and the question
  live on the game's side, beside the knob: the parse knows only the level (on `Draw` it
  plants no woods and rows), and the question is a free function because the level is the
  parse's type and a method cannot be hung on it from here. The skipped passes report
  zeros, and
  `PassReport` opens with an `osm parse: RAW OSM (…)` line so the zeros are not read as
  "nothing to do". The world comes up on it: navmesh and spawn read roads and outlines, and
  the gates only lose the plots whose doors were generated. Pinned by
  `raw_osm_skips_the_finishing_passes` and — since planting became the game's own load
  lane, pinned in the planting tests rather than the parse's —
  `raw_draw_keeps_only_the_tree_nodes`.
- **The reports are values**, not prints. `parse_response` logs both of them through
  `tracing` at the end of the load, as one contiguous block; a test compares the counters, which before meant
  reading stderr. A pass that still prints on its own prints *before* that block — the door
  generator's two warnings (`crates/qwe_osm/src/entrances/mod.rs`) precede it; moving them into a report is
  work inside `entrances/`.

Two facts the order carries, both pinned by tests that can only exist now that a pass can
be called alone:

- **Attaching the mapped doors comes before squaring the skewed houses.** An entrance holds
  the *node's* coordinate; while it is attached to the house the same centimetre key
  carries it onto the straightened outline. `squaring_before_attaching_loses_the_door` runs
  the two passes in both orders and shows the second one drops the door.
- **`vertex_uses` is computed twice on purpose.** Squaring (step 4) and pulling houses off
  the sidewalks (step 5) both ask "is this vertex shared?", and the outlines **move**
  between them — a count taken before squaring answers about the old map. This was
  reported as duplicated work; it is not.

## Testing the parse

`crates/qwe_osm_loader/src/parse/tests.rs` is where a tag rule is pinned, and the fixture it uses is
`fixture::Overpass` (`crates/qwe_osm_loader/src/fixture.rs`) — a scene stated in **map metres**, turned into an Overpass
response, fed through the real `parse`:

```rust
let map = Overpass::new(window())
    .way(&[("railway", "rail")], vec![sw, ne])
    .way(&[("railway", "platform")], vec![sw, ne])       // dropped: whitelist
    .area(&[("natural", "wood")], square(CENTER, 110.0)) // area = closed way
    .node(&[("entrance", "main")], sw)
    .relation(&[("natural", "water")], &[("outer", …), ("inner", …)])
    .parse();
```

Four things about it worth knowing before writing a case:

- **Metres, not degrees.** Points are unprojected with `GeoBounds::unproject`, so a test
  builds its scene in the same numbers it asserts on (`CENTER`, `corners(half)`); the
  round trip is pinned by `unproject_returns_the_point_project_started_from`.
- **The window is the fixture's own.** `Overpass::new(…)` takes a `GeoBounds`, and
  `fixture::window()` is the test window — `fixture::WINDOW` metres around the equator and
  the prime meridian, `fixture::CENTER` at its middle. Which city's geo center and which
  map size build a window is the game's business (`City::extract().bounds()`), so no fixture
  knows a `City`. One exception, by the rule above: the scene the game's **assemble**
  door is tested on stands in a city's own window — the fixture's window has to be the
  window of the extract handed to the door, and the game's test hands it a city's
  (`assemble.rs`'s test); the crate's own test uses the fixture window.
- **It goes through the JSON text**, not around it: deserialization of the Overpass DTO
  is part of what these tests cover. That is why the builder emits a string rather than
  handing `Element`s to an inner function.
- **`area` closes the ring, `way` does not, `relation` members are left as given** —
  OSM cuts an outer ring into several open ways, and assembling one from the pieces is
  itself under test.
- **Scenes are shared** where they repeat: `wood_scene()` (planting rules are checked as
  subtractions from a full wood), `tree_row(tags)`, `fixture()`.

A new tag reaching the map means a case here — a builder line and an assertion, not a
new JSON literal. Coverage of tags overall is the audit in `references/osm-coverage.md`.

A case need not go through the whole pipeline. Three routes, and the choice is what is
under test:

- **The fixture through the real `parse`** — a tag rule, which is most cases. The route
  above. The map comes back **without ground pockets** — they are the assemble door's
  (**Two doors over one parse**): a fixture tests the parse's rules, not the drawing.
  `Overpass::parse()` parses with `ParseKnobs::default()`; `parse_with(knobs)` names
  the lane width or the navtile itself — no global to lock, so such a test runs in
  parallel with the rest (`a_wider_lane_widens_the_section`). Expected road widths are
  functions of the knobs too (`residential_half(ParseKnobs::DEFAULT)` rather than a bare
  3.8), so a test states which lane width its number belongs to.
- **`read(scene)`** (the helper in `tests.rs`) — the fixture's JSON through `read_elements`
  alone, so the *raw* map can be asserted on before any pass touches it
  (`reading_the_elements_leaves_the_passes_undone`), or `finish_parse` called on it as one
  value-returning step (`finishing_the_parse_reports_what_each_pass_did`).
- **A pass called by name on a `MapData` built by hand** — no JSON, no `GeoBounds`, none of
  the other passes (`a_pass_runs_on_a_hand_built_map`, `squaring_runs_on_its_own`,
  `pulling_houses_off_the_sidewalks_runs_on_its_own`,
  `pulling_the_blocks_to_the_roads_runs_on_its_own`, `resolving_the_faiths_runs_on_its_own` —
  every one of them on a scene that makes the pass's counter **non-zero**, since a pass
  that did nothing proves nothing about being called). This is
  also the only way to test the *order*: `squaring_before_attaching_loses_the_door` runs the
  same two passes both ways round.
  **The geometry under the passes has its own unit tests**, one step below the pass —
  `fit_rectangle`, `fit_ell` and `closest_between_segments` take rings and segments, not a
  `MapData`, so they are asserted on directly
  (`a_fitted_rectangle_keeps_the_area_the_centroid_and_the_winding`,
  `a_fitted_ell_squares_its_corners_and_refuses_what_is_not_an_ell`,
  `the_closest_pair_of_two_segments_is_none_only_when_they_cross`).
