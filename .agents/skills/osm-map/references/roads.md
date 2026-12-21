# Roads — the hub

Detail behind `map/roads.rs`, `map/roads/*` and the street half of `surface.wesl`.
`SKILL.md` keeps what every layer shares — the layer seam, the noise rule, the shadow
rules, zoom buckets — and the `RoadLine` model; the surface material and its `Ribbon`
attribute are in `layer-seam.md` (**Surface material**); the big
lot's kerb, the boulevard's double line over the lot and the gores at a roundabout are in
`parking-big-lot.md` (**A big lot shows the road through it**); the parse passes that read a
road's width are in `parse-geometry.md`. This file is the map: the phases of the build
and which subject file carries which piece.

## The phases of the build

- **The phases of the build** — `build_roads` is a thin door now (raw OSM returns
  early; otherwise `road_skeleton` + the one step final, plus the merged composition
  over it). The phases live in
  three places, the section banners (`// ── name ──`) in their bodies the authoritative
  inventory. `road_skeleton`: the drawn network (`Drawn::new`, which carries no step of
  its own), the small islands, the paint's street stations, the junctions, the turn
  paths, the ribbon axes and the
  approach splitters. `RoadCommon::new`: each
  step's corner rounds, then the shared middle — merge edges, kerbs, pockets, turning
  circles, the fill order, gores, ring islands and mouths, merge ramps, the medians of
  paired halves, road areas and safety islands, the lot layers, the rings' island
  grass, node paint, tram, crossings, walls, and the **ribbons** (asphalt, sidewalk
  bands, verges, paint, tapers, bridge decks), laid street-wise in threads
  (`roads/ribbon_lane.rs`). The one final — `finish_step_split` (the split door,
  plus the common layers out): what a step owns
  (verge bands, lawn scraps — paving, then green), and the layer assembly, z-sorted,
  with the report.

## The subject files

The bold titles are the section names the other references point at
(`references/roads.md`, **Section** now resolves through this index).

- `roads-sidewalks.md` — **Sidewalks** (the band, the `sidewalk=*` sides, **Paved
  paths**, **Unpaved streets**, the tile overlaps), the **verges** and their lawns
  (**A lawn scrap is tiled**, the kerb pads, **One profile for the parse and the
  renderer**), **Kerb pockets**.
- `roads-pairs-medians.md` — **Paired halves**: **Finding**, **Queries**, **Alignment**,
  the **Paved median**, the **Lawn**, the pocket at a median end, the **Tram bed**, the
  **Laid tracks** and the **Tram band**, **Where it opens**.
- `roads-streets-network.md` — **Streets, sections, tapers**, the **network overlay**
  and the **OSM contours overlay**, **Raw OSM, drawing level**, the **one-off window**,
  the **Ribbon** primitive, and **The drawn network**: **`Drawn`** and its three
  **`Axis`**es, **The street axis** (smoothing, pinned nodes), **Stitches**, **Lane
  width is a world reload**, **Smoothing off the street axis**.
- `roads-markings.md` — **Markings — the paint layer**: the **One lane frame**, the
  taper paint, the dashes, the solid approaches, **Transverse paint**, the paint layers
  and their z, the **LOD**, **`RoadPaintStyle`**, **Lane count**, **Breaks**.
- `roads-junctions.md` — **Junctions** (the shared nodes, the **five sets of breaks**,
  the **fill order**), **Driveway crossings**, **Turning circles**, **Safety islands
  and carriageway areas**.
- `roads-junction-paint.md` — **Junction paint**: the clusters, who breaks and who
  leads, the zebras and stop lines, the ring entries and exits, the link arms.
- `roads-corners.md` — **Kerb returns**: the fillet and its radius by class, the butt
  ends, the **outer corner** fan, the **nose**, the **bend**, the obtuse-corner wedge,
  the **fork gore**, the small paved islands, and **The sidewalk turns with the kerb**.
- `roads-rings.md` — **Roundabouts**: the fit, the pinned nodes, **bend_approach**, the
  Y-legs and **A tail Y is straightened in the data**, the webs, one section and the
  closed fill, the island lawn and grass.
- `roads-merges.md` — **Merges**: the wedge, the ramp, the merge axis, the nose asphalt,
  and **split_mouths** at a crossing.
- `roads-bridges-wear.md` — **Turn paths** (the wear and the lane arrows), **Bridge
  layers** (shadows, decks, curbs, seam ends, slit aprons), **Asphalt wear** (the lane
  ruts, the rut lines overlay).
- `roads-gallery.md` — **The junction gallery** `examples/demos/roads`.

Cross-subject facts, one line each: the **fill order** (narrow first, leaders last, per
junction) is an invariant of the ribbon pass — mechanics in `roads-junctions.md`;
the layer z's are named in their owning subjects, the shared seam in `SKILL.md`; `RoadJoin`/`ROAD_JOIN` live in `roads/shape.rs` (beside
`RoadStyle`), `Smoothing` in `map/smooth.rs`.

- **Chasing a road defect** — the probe ladder for road layers lives in the live-app
  debugging skill (`.agents/live-app-project.md`, "Which layer draws a glitch").

## RoadStyle and RoadShape

The style/geometry resources themselves, their ranges and the rebuild/reload/settle
mechanics live in `CONTEXT.md` (**Style resources**); this is the roads-side residue:

- **RoadStyle** toggles (`ui/roads.rs` / `ui/road_paint.rs`) — the paint layer toggle in
  **Markings** (`roads-markings.md`), the lane arrows in **Turn paths**
  (`roads-bridges-wear.md`).
- **RoadShape plumbing** — the shape's **data** (`RoadShape`) is the OSM model's
  (`qwe_osm::model`, beside `RoadLine`) — the parse reads the lane width off it, the
  drawing all five. The sliders are the app's: **`RoadShapeKnobs`** (`roads/shape.rs`).
- The **lane width** reload mechanics and the **smoothing** off the street axis are in
  `roads-streets-network.md` (**Sections**, **Smoothing off the street axis**).
