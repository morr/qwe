# Parsing — the building readings and passes

The building half of the parse: the tag readings (`crates/qwe_osm_loader/src/parse/tags.rs`, the
building ones in its `buildings.rs`) and the passes that
move or re-classify a building outline (`crates/qwe_osm_loader/src/parse/faiths.rs`, the building passes of
`crates/qwe_osm_loader/src/parse/finish.rs` and their own subjects). The seam they hang on — `ParseKnobs`,
`read_elements`/`finish_parse`, the
pass order, how a parse is tested — is `parse-seam.md`; the geometry passes are
`parse-geometry.md`.

## Readings

- **Building height** (`crates/qwe_osm_loader/src/parse/tags.rs::building_height`) — metres, from two *independent*
  branches of OSM data that almost never co-occur: `height` verbatim, or else
  `building:levels` + `roof:levels` × `qwe_osm::model::STOREY_HEIGHT`; the tag-value zoo
  of `parse_measure` and the plausibility range are on the function. `None` is normal, not an
  error — and it is the majority in every city but the LiDAR-imported ones, so what fills
  it in matters: see **Inferred storeys** in `references/buildings-heights.md`.
- **Building use** (`crates/qwe_osm_loader/src/parse/tags.rs::building_use`) — `BuildingUse`, the class that
  picks two material tables — the **cladding** (`buildings/material/kinds.rs::wall_kind_of`) and
  the **roofing material** (`::kind_of`); neither colour comes from the class itself, both
  come from the chosen material's own palette (**Roof material** in
  `references/buildings-material.md`, bullet
  **The pick**). The three sources — `building=*`, else a big-format `shop=*`
  (**Retail box** below), else `amenity=*` — and the vocabulary are on the function;
  the class list is `CONTEXT.md`, **Building use**.
  `roof:shape` is **not** read; the roof shape is inferred instead — see **Gable roofs**
  in `references/buildings-heights.md` — with one exception below.
- **Retail box** (`crates/qwe_osm_loader/src/parse/tags.rs::is_big_format_shop`, `qwe_osm::model::is_big_box`) —
  `BuildingUse::Retail`, the building that **is** a shop, and the one class where the
  **footprint decides as much as the tag**. What it decides is `CONTEXT.md`, **Retail
  box**; the rest is on the code, each piece with its measurements: the `shop=*`
  whitelist and why it needed no `QUERY_VERSION` bump — `is_big_format_shop` and the
  `building=shop` arm of `building_use`; the chosen line of 1200 m², and the storey count
  that tells a mall from a box — `BIG_BOX_AREA_MIN`, `BIG_BOX_MAX_LEVELS`,
  `BIG_BOX_MAX_HEIGHT`, `is_big_box` and `PolyArea::storeys`; the trading level and its
  two bounds — `building_height`, `BIG_BOX_LEVEL_HEIGHT`, `BIG_BOX_MIN_LEVELS`; the
  untagged height — `heights.rs`, `BIG_BOX_HEIGHTS`. **The threshold is a chosen
  line, not a gap the data hands you**, and that is worth knowing before moving it.
  What 1200 m² says is that big format starts at a hypermarket of 1300–1400 m²
  («ДА!» 1363, «Верный» 1628), while a mall block of a thousand-odd still reads as an
  infill from the air; the price is that two buildings of nearly the same footprint are
  drawn differently, which is the cost of any single number here.
- **Places of worship** (`crates/qwe_osm_loader/src/parse/tags.rs::faith`, `sacred_form`;
  `crates/qwe_osm_loader/src/parse/faiths.rs::resolve_faiths`)
  — `BuildingUse::Church(Sacred { faith, form })`. `building=bell_tower|campanile|minaret`
  and `tower:type=bell_tower|minaret` are churches too (`form: Tower`); a part with
  `roof:shape=onion|dome` is `form: Dome` — the only reading of `roof:shape` in the parse.
  **Tagged colours** (`tags::area_colours` → `PolyArea::colours`, every building, not only
  churches) — the hex and CSS-name rule is on `tags::colour` and `CSS_COLOURS`. **Two things read
  them**: the temples (`temples::tagged_wall` / `tagged_roof` / `tagged_dome`,
  `references/buildings-landmarks.md`) and
  the retail box's **brand band** (`layers::brand_color`). Reading them on every house is a
  palette decision the private sector has not made.
  The faith by tags, the host chain of **`resolve_faiths`** (it runs right after
  the drowned-building pass) and the annexes are on the functions.
- **Fortress** (`crates/qwe_osm_loader/src/parse/tags.rs::is_fortification`) — `AreaKind::Kremlin`,
  on an outline carrying `building` only (`area_kind` asks nothing else); the four
  readings, and why `historic` alone does not do, are on the function.

## Finishing passes

- **Drowned buildings** (`crates/qwe_osm_loader/src/parse/finish.rs::drop_buildings_in_water`, step 1) — a building whose
  outline lies **entirely** inside a water polygon is dropped right after the element loop;
  why, and the per-city counts, are on the function. The count is in the `PassReport`
  (`osm parse: …`) when non-zero.
- **Squared houses** (`crates/qwe_osm_loader/src/parse/squaring.rs::square_skewed_houses`, step 4) — a small house outlined as a
  **skewed quad** or a skewed L is replaced by a rectangle (centroid and area kept) or a
  right-angled L. Taken: a
  4-vertex convex outline, `AreaKind::Building`, no holes, an `Other` of at most
  `SQUARE_AREA_MAX` 250 m² (the pitched-cohort threshold) or a `House` of at most
  `SQUARE_HOUSE_AREA_MAX` 400 m² (the tag already says private house, and a house is
  pitched at any size), with its worst corner
  `SQUARE_SKEW_MIN` 2° … `SQUARE_SKEW_MAX` 35° off square — under 2° the trace is
  already straight, over 35° it is a trapezoid by the plot. The ceiling went up from 20° on a
  measurement: **every** lone small quad above 20° was such a trace, none a real
  trapezoid — the shift cap is what guards the rest. **A skewed L is straightened too**
  — a six-vertex outline with exactly one reflex corner (a house with a wing), under
  the same area, skew and shift gates. The fit, and the shared-vertex rule
  with its explicit list
  (`vertex_uses`), are on the function, its constants and their docs.
  `Obstacles` (the pull below) carries its own, narrower list and does not close this
  hole — it is about what a moving house bumps into, not about a vertex two outlines share.
  The price: the render seed is the first vertex, so a squared house rolls
  its material and inferred storeys anew.
- **Houses pulled off the sidewalks** (`crates/qwe_osm_loader/src/parse/house_pull.rs::pull_houses_off_sidewalks`, step 5) — the street's
  width is a class constant and the sidewalk is added by the renderer
  (`RoadLine::sidewalk()`, the band by class), so an old house standing at the kerb in OSM came out with its
  wall on the drawn sidewalk and, in 2.5D, its roof on the asphalt. The game does not
  need metre accuracy, and a house on the pavement reads as a bug, so the house moves.
  The band (the **verge edge**, the tag not read), the row, the shift, the cap, the
  collisions (`Obstacles`) and what is left in place are on the function, its constants
  and `Obstacles` — each number with the measurement it came from. Three things the
  code does not say:
  - The band is measured on raw OSM points, not the smoothed centreline — the difference
    is centimetres.
  - Rows do not cross a way split (a junction usually splits the way anyway).
  - Collisions are not a sweep test: a house thinner than its shift could jump a line,
    which a ≤ 6 m move of a house does not.
