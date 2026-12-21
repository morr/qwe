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
that is not in the Overpass answer: the game's planting asks it its size in metres (`GeoBounds::size`)
and puts nothing past that edge — where the map ends is the window's
say-so, never `settings::MAP_SIZE`, which the parse does not read. **`ParseKnobs
{ shape, navtile, raw }`** (`model/knobs.rs` — the model's: `MapData::knobs` stores it and
the parse only consumes it) are
the parse's inputs that are not in the Overpass answer: the road shape, of which the parse
reads the **lane width**, the navtile size and the **Raw OSM** level (below). **The parse reads no process global** —
`Default` is the knobs' defaults; the game's
load thread gets the knobs from `loading.rs::start_job`, the roads gallery the shape off
its own `RoadShapeOnMap`. `finish_parse` stores them in the map as
**`MapData::knobs`**. The group
is not on `prefs::Scale` — the door is the model's getter, and the snapshot file is named by
that same getter. What the snapshot file is judged by — and why a point is never judged —
is `CONTEXT.md`, **Binary snapshot**.

- **`read_elements(response, bounds) -> (MapData, Pending, ReadReport)`** (`crates/qwe_osm_loader/src/parse/elements.rs`) —
  the element loop and nothing else. `Pending` is what has nowhere to go
  yet — the entrances; the roads with no `sidewalk*` tag at all need no list there: they
  carry `SidewalkSide::Inferred` on the `RoadLine` itself.
  Its last act is the **OSM contours** snapshot (`contours.rs`, `MapData::osm_contours`):
  the geometry before a single finishing pass moved it, drawn by
  `contours_overlay.rs::mesh_osm_contours` in the Debug tab
  (`OSM contours`) and in the roads gallery (`Contours`, `ROADS_CONTOURS=1`). It is the
  cheap half of the **raw OSM** question («data or our parse?»): no reload, one frame.
- **`finish_parse(&mut MapData, &Pending, ParseKnobs) -> PassReport`** (`crates/qwe_osm_loader/src/parse/finish.rs`) — the
  **eight** finishing passes in their one correct order. **That order is their
  interface.** The numbered list (0–7), each with its "why here", lives on
  `finish_parse`'s doc comment; a pass's own doc comment only points at its step number.
  The list does not plant trees — the parser leaves the tag facts on `MapData`
  (`references/model.md`) and the game places the trees (`references/trees.md`).
- **The ground pockets are not one of the eight steps.** The sowing runs **after**
  `finish_parse`, from `osm/assemble.rs`, the door to the map as the game
  sees it — why is `CONTEXT.md`, **The parse seam** and **Ground pocket**; the pass itself
  is `parse-geometry.md`, **Ground pockets sown with grass**.
- **Two doors over one parse, and which one a caller takes is a rule.** `parse(json, …)`
  and `parse_response(&response, …)` are the parse alone: the map comes back **without
  ground pockets**, and that is what the fixtures want — `fixture::Overpass::parse`
  goes through `parse`, so a fixture scene has no pockets however many roads and blocks
  it lays, and a parse test never depends on the drawing. `osm/assemble.rs` is the door of
  everything that draws or plays the map: the parse
  followed by the pockets, under the same Raw OSM rule as every other pass. The rule —
  the window, never a city; the finisher as a parameter; the two tests that pin it — is
  `CONTEXT.md`, **The assembled map**, and the docs of the two `assemble.rs` (the crate's
  and the game's).
- **A narrow pass takes a pass context, not the whole map** (`crates/qwe_osm_loader/src/parse/lots.rs::PaveLotsCtx`,
  the pilot): `pave_lots(PaveLotsCtx)` — a struct of shared references to exactly what the
  pass reads and the one `&mut` it writes. The field list is the pass's contract with the
  map — what is not in it is not touched — and a test builds it by hand, empty slices
  standing for the inputs its scene has none of. The same shape carry `crates/qwe_osm_loader/src/parse/pavements.rs`
  (`InferPavementsCtx`) and `crates/qwe_osm_loader/src/parse/faiths.rs`
  (`ResolveFaithsCtx`) — a converted
  pass lives in its own `parse/` module with its tests beside it. A pass that follows
  **ten fields or more** stays on `&mut MapData` — its footprint is the map itself
  (`sections::apply`, `square_skewed_houses` and
  `pull_houses_off_sidewalks` — ten and eleven fields through `vertex_uses`/`Obstacles` —
  `pull_areas_to_roads`; the ground pockets are not a pass of this list at all — their
  sowing stands outside the parse, `osm/ground_pockets.rs`).
- **Raw OSM** — `ParseKnobs::raw: RawOsm` (`Off` / `Parse` / `Draw`), a plain value of the
  model (`model/knobs.rs`): its Bevy roles
  sit on the twin **`RawOsmKnobs`** (`map/osm/raw_osm.rs`, the `RoadShapeKnobs` shape), and
  the load thread and `parse_knobs_diverged` convert the knob into the level. With any
  level on, `finish_parse`
  skips every finishing pass but the mapped doors — **`attach_entrances` stays** — a
  mapped door is data; what each level skips is on `RawOsm`'s doc, and the enumerated
  draw additions on `DrawBuildout`'s. The `Draw` level also stands no cars
  and no wagons (`cars::park_on`, `wagons::mesh_wagons`) and draws roads raw
  (`references/roads.md`). **The world comes up on it**: navmesh and spawn read roads and
  outlines, and the gates only lose the plots whose doors were generated.
- **The reports are values**, not prints. `parse_response` logs both of them through
  `tracing` at the end of the load, as one contiguous block. A pass that still prints on
  its own prints *before* that block — the door generator's two warnings
  (`crates/qwe_osm/src/entrances/mod.rs`) precede it; moving them into a report is
  work inside `entrances/`.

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

A case need not go through the whole pipeline. Three routes, and the choice is what is
under test:

- **The fixture through the real `parse`** — a tag rule, which is most cases. The route
  above. `Overpass::parse()` parses with `ParseKnobs::default()`; `parse_with(knobs)` names
  the lane width or the navtile itself — no global to lock, so such a test runs in
  parallel with the rest. Expected road widths are
  functions of the knobs too (`residential_half(ParseKnobs::DEFAULT)` rather than a bare
  3.8), so a test states which lane width its number belongs to.
- **`read(scene)`** (the helper in `tests.rs`) — the fixture's JSON through `read_elements`
  alone, so the *raw* map can be asserted on before any pass touches it, or
  `finish_parse` called on it as one value-returning step.
- **A pass called by name on a `MapData` built by hand** — no JSON, no `GeoBounds`, none of
  the other passes — every one of them on a scene that makes the pass's counter
  **non-zero**, since a pass that did nothing proves nothing about being called. This is
  also the only way to test the *order*: `squaring_before_attaching_loses_the_door` runs the
  same two passes both ways round.
  **The geometry under the passes has its own unit tests**, one step below the pass —
  `fit_rectangle`, `fit_ell` and `closest_between_segments` take rings and segments, not a
  `MapData`, so they are asserted on directly.
