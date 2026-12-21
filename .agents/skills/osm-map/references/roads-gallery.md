# Roads — the junction gallery, `examples/demos/roads`

The one gallery whose input is OSM data, not hand-written geometry: how its samples are
cut, checked against the game, and shot in batches. The hub is `roads.md`; the sample
toggles mirror the knobs described in `roads.md` (**RoadStyle and RoadShape**).

`QWE_AGENT=1 cargo run --example roads` shows a city's typical road junctions in a column —
each with its full address and **game coordinates** in a caption to the left of its
window; the samples and what each of them shows are the manifests `data/<city>.json`
(Tula's numbered samples are the working examples of the `roads-*.md` subjects), and
Ryazan, Kaluga, Oryol, Rostov and Belgorod have columns of their own (`ROADS_CITY=<slug>`).
**The column is a list of junction *types*, one sample per type, with no target count**;
the rules for adding one are written out in the rustdoc of `examples/demos/roads/samples.rs`.
It is the place to look at a road-network defect end to end:

- **A sample is a window of the game's own Overpass cache, cut at start-up** — the
  gallery reads `assets/osm/<city>_…_vN.json` once (`qwe_osm_loader::download::extract`),
  deserializes it and
  cuts every window out of the elements with **`qwe_osm_loader::crop`**. So **a sample
  always equals the game**: raise `QUERY_VERSION` and the new tags and nodes are in the
  samples from the next start.
  Each sample goes through the game's `assemble_response` and then
  the game's `mesh_*` and `spawn_*` doors. **No parked cars, by the
  author's call**: the gallery is about the carriageway and the junction, and a kerb row
  covers exactly those — the edge, the kerb return, the markings by the crossing.
- **A frozen sample is the exception, not the rule** — `data/<city>/<name>.json` beside
  the manifest wins over the cache. That is how a bug repro is pinned and how "edit a tag
  in the file, press `F5`" still works. The file is made by `ROADS_DUMP=<dir>`, which
  writes every sample as the gallery cut it.
- **The manifest** `data/<city>.json` lists the samples — its fields, and how a new one
  is added (`tools/osm_near`, `"at"` in map metres, the gallery logging the `geo` to
  write in its place), are in the rustdoc of `samples.rs`. Berlin is there for the sections:
  `lanes` is on about half of its streets (Tula: 97 %), so several of its samples show
  the lane count inferred by class next to the tagged one; `06_taper_on_a_bend` is
  Leipziger Straße's taper on a bend.
- **Cost**: reading and deserializing the city's cache and cutting the windows —
  see the `roads: extract … read in …` log line; the cut itself is milliseconds behind a
  per-element bounding-box prefilter and a node → roads index for `joining_roads`.
- **What the cut does — and a way is never clipped**: the rule per element, and why a
  way stays whole, are the module doc of `crates/qwe_osm_loader/src/crop.rs`.
- **The layers are clipped to the window as meshes** — `MeshBuilder::clip_to_rect`, so
  nothing inside the window moves. A ground-coloured mask over the rest
  **cannot work** — the why is in the module doc of `main.rs`. Crowns are entities,
  not a layer: they are kept by their centre.
- **Checked against the game** (offscreen shots of the same spots): roads,
  markings, kerb returns, sidewalks, buildings, shadows and lots with their stalls come out
  identical; a difference means the gallery has drifted from the game's pipeline. Worth
  knowing if the cars ever come back: a lot's cars
  match the game to the car, **the kerb rows do not and cannot** — an accepted car spends
  several RNG rolls, and how many are accepted upstream depends on the buildings along the
  *whole* street, which a window does not hold. Same rule, another draw.
- **Game coordinates are real**: a sample is projected with its city's `GeoBounds`, and is
  moved into the column by shifting the spawned entities after spawn (`place_new`) —
  the why, and the inspector highlight layer that places itself instead, are in the
  module docs of `main.rs` and `ui/inspector.rs`.
- **The reference beside each window is a Yandex Maps screenshot of the same extent** —
  `data/<city>/<name>.yandex.png`, drawn to the right of the render at the same size
  (a missing file just leaves the place empty). The recipe — the extent by arithmetic,
  the frame centre measured with a `&pt=lon,lat` marker, a live browser driven by the
  agent — is in the docs of `examples/demos/roads/samples.rs` («Эталон»).
- The panel mirrors the game's (`examples/demos/roads/panel.rs`); a change rebuilds
  every sample, and the gallery settles the knobs like the game before re-assembling.
  The environment variables — `ROADS_SHOT`, `ROADS_SHOT_SCALE`, `ROADS_SAMPLE`,
  `ROADS_CITY`, `ROADS_DUMP` — are listed in the module doc of
  `examples/demos/roads/main.rs`.
- **A list of frames in one run — `ROADS_SHOTS=manifest.json`**: the format and its
  defaults are in the module doc of `examples/demos/roads/main.rs`, the `ShotHold` /
  `ShotFrameDone` contract in `gallery_shot.rs`. A run costs ~100 s (cargo + window +
  cache + crop), every extra frame a couple of seconds — that is the point: a
  before/after tour of five spots used to be five relaunches. The live-app alternative for a single frame is
  `brp shot-at` on the running game (`.agents/live-app-project.md`, "Live shot or
  the batch gallery").
- **The gallery answers `brp probe`**: it listens on the same `BRP_PORT` contract as
  the game (`dev::brp_port`), and the point inspector panel (top
  right, `UiInspectorPlugin::standalone()`) shows the same list under the cursor.
  Coordinates are the **current sample's own map metres**, not the shifted column's
  (`InspectOrigin` — **UI & debug** in `CONTEXT.md`): the sample under the cursor is
  re-parsed into the `MapData` resource (~40 ms per crossing), so the semantic index
  answers for it rather than for the last one built — and `tools/osm_near` reads the
  metres directly.
- **Frames across revisions — `tools/gallery_batch <tasks-file>`**: lines of
  `rev|city|env|manifest`, one gallery run per line — the review rounds'
  before/after collector ("было" on each fix commit's parent, one revision's entries
  grouped into one manifest). Its worktree (`.worktrees/gallery-batch`, target cloned
  from the main checkout — never a shared `CARGO_TARGET_DIR`), the crop of every frame
  by `tools/gallery_crop` and the progress file are described in the script's header.
  Run it in the background — it is minutes per revision. **Wait on the file, not on a
  clock** — poll `<tasks-dir>/progress.log`, never a fixed sleep: frames
  arrive every ~90 s and a clock wait idles past them.
- **Captions are always drawn**, even where they run under the panel or off the screen.
