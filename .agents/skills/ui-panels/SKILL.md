---
name: ui-panels
description: Use when working on qwe's UI — the tabbed settings panel (Map / Nav / Sim / Debug) and its shell, the HUD (counters, telemetry, speed, city, hotkeys), the knob / slider / value-row kits, the feathers theme and its translucent plaques, the camera start view, prefs persistence. Deep detail behind CONTEXT.md's UI summary.
---

# UI & debug panels — deep detail

Detail behind `src/ui/` and `camera.rs`; the panel inventory lives in `CONTEXT.md`, and
the "UI input must not reach the game world" rule in `AGENTS.md` is non-negotiable.
**Changing that mechanism is changing this file, in the same change** — a new kit, a
moved row, a retired widget. The term still goes to `CONTEXT.md`; the detail lives only
here.

## References

- [`references/panels.md`](references/panels.md) — the per-tab bodies: every section's
  rows, ranges and wiring for **Map**, **Nav** (the one UI for both pathfinding
  backends), **Sim** and **Debug**.

## Layout

Two layers over the map: a **HUD** that is always on screen, and **one settings
panel** with four tabs (`ui/shell.rs`).

- **`ui/shell.rs`** — the shell. `SettingsTab { Map, Nav, Sim, Debug }`: **declaration
  order is strip order**; the open tab and the collapsed flag are a persisted settings
  group (`UiShellState`). It collapses to the bare tab strip three ways:
  the `-`/`+` button, a click on the open tab (`on_tab_click`), and **`Tab`** — free
  because `TabNavigationPlugin` is deliberately not installed (see the theme
  note below). The left column is `top`/`bottom`-anchored (a ceiling for the body to
  scroll against) and carries **`Pickable::IGNORE`**: it is taller than its content, and
  an invisible strip eating the map's clicks is what the UI-input
  rule forbids. The component is per-entity and does not propagate, so a
  subtree that must be transparent carries it on **every** node (the hotkey help does:
  plaque, rows and both labels). Wheel over the panel scrolls the body
  (`Overflow::scroll_y` + a `Scroll` entity event ported from bevy's
  `scroll_and_overflow` example; `clamp_scroll` is the tested part).
- **Sections.** A panel asks for `spawn_section` (a column with a header band) or
  `spawn_block` (no header — the Nav tab, whose headers *are* rows). **`SectionSlot`'s
  declaration order is the order inside a tab** (`sort_sections`, one pass at the end
  of `Startup`): the sections are spawned by one system per section plugin, and system
  order inside `UiBuildSet::Sections` is unspecified. A section that arrives
  **without** a `SectionSlot` sorts **last** and is named in a `warn!`: the enum exists
  so a forgotten slot cannot pass silently — a slotless section sorted to the top
  would look like a mysteriously first panel body.
- **Bloom** (`post.rs::camera_post_process`) — the bundle `camera.rs` adds: `Hdr`,
  `Tonemapping::Linear`, `DebandDither::Disabled` and `Bloom::NATURAL` at
  `BLOOM_INTENSITY` 0.25 — 0.4 reads as haze now that every demon carries a halo and
  every death a spark — `Additive` composite. Only what is brighter than 1.0 draws itself
  so: the portal vortex and rim (`portal.rs`), the demon halo (~1.4 after alpha,
  `demon/look.rs`), the soul spark (`human/soul.rs`) — nothing on the map is. The
  prefilter is `BLOOM_THRESHOLD` 1.1 / `BLOOM_THRESHOLD_SOFTNESS` 0.1 — the knee runs
  `threshold × softness` both ways, so it starts at 0.99 and pure white lane markings
  (1.0) contribute nothing; a 1.0 threshold made everything above 0.6 glow and hazed the
  whole map. Tonemapping stays off on purpose: every built-in curve recolours the map
  palette, and only the halo is wanted. That is `Tonemapping::Linear`, not `None`: since
  Bevy 0.20 `None` is a full passthrough that also drops the negative-channel clamp an
  additive bloom wants — `Linear` is what `None` used to be. UI is drawn after
  post-processing, so panels never bloom.
- **Antialias** (`post.rs::Antialias`, settings group `render`, default on) —
  `Msaa::Sample4` on the user's camera and on the offscreen-shot camera (`dev.rs`);
  `post::apply_antialias` (`retuned`) writes every
  `Camera2d` on a toggle. Default on because without it the map's ribbons — asphalt,
  kerbs, median noses, islands — stair-step on a close-up, while the paint beside them
  is smoothed by `paint.wesl` itself. HDR + bloom + the four `Material2d`s work with it
  unchanged. **Cost is memory, not frame time**: on a 4K window the multisampled HDR
  target and depth add ~400 MB; the frame was measured in the `roads` gallery
  offscreen at 7500×4750 (4× a 4K window) — medians within a millisecond.
  Hence the Debug tab's toggle (`4x` / `Off`); the galleries and
  `crowd_demo` run `Sample4` hard-wired.
- **Expensive-knob debounce** — the one place a panel is decoupled from what the map
  follows. **Sun** (`ui/sun.rs`) and the Roads shape sliders write their knob resource
  like any other kit row, but the map follows a **settled copy**: `map::sun::settle_sun`
  copies `SunStyle` into `SunOnMap`,
  `settle_road_shape` copies `RoadShapeKnobs` into
  `RoadShapeOnMap`, each after a quiet period — a rebuild per drag step would cost
  hundreds of ms. A knob that is not a number settles too: the copy is compared bit for
  bit, since `NaN != NaN` rewrote it every frame and ordered a layer rebuild each time. And it is not a dead slider: `on_knob_dragged` (`drag_writes`) treats a current value that is not
  a number as different from the dragged step (`NaN - x > EPSILON` is false, and the setter was
  never called), so the first drag writes a number over it. The debounce sits between the setting and the map, not inside the
  panel, precisely so a section stays a section. Ranges and per-knob rules —
  `references/panels.md`.
- **Vignette** (`post.rs::spawn_vignette`) — a full-screen `Node` with a radial
  `BackgroundGradient` (transparent to 55% of the far-corner radius, black at
  `VIGNETTE_ALPHA` in the corners). `GlobalZIndex(-1)` keeps it under every panel;
  `Pickable::IGNORE` keeps it out of `HoverMap` — without that it would be "a UI node
  under the cursor" everywhere and `pointer_over_ui` would hand the whole map to the UI.
  Not a `GameUiRoot`: it survives the city switch.
  The opaque loader root (z 0) covers it while `Loading` — the vignette frames the map,
  not the loader. Spawned once at `Startup`.

## HUD

- **Counters** (`ui/stats.rs`) — Pawns and Demons read **Census** (`census.rs`, the
  per-frame state census; the census mechanism and its invariant live in the
  **species-behavior skill** — `With<Human>` means alive, the component is stripped on
  death), Souls reaped is `Telemetry::killed`; first in the left column, **outside**
  the tabs: they are watched continuously — behind a tab choice they would be a
  keyhole on the simulation. `sync_world_counts` declares itself `.after` the census
  count (`crate::census::count_census`) so the panel shows this frame's snapshot; the
  counting cost — `iter().len()` on archetypal filters, a sum over archetypes — moved
  with the census. In agent runs the red **BRP badge** (`ui/brp.rs`) owns
  that corner, and `offset_below_brp_badge` measures it and pushes every `BelowBrpBadge`
  node below — `ComputedNode::size` is in *physical* px, so multiply by
  `inverse_scale_factor` or the offset doubles on a retina screen. The game marks an
  agent run by `BRP_PORT` (`main.rs`); a demo has no port, so its `AgentBadgePlugin`
  also takes `QWE_AGENT` — the variable an agent puts in the launch line of a demo it runs
  (`QWE_AGENT=1 cargo run --example …`); a demo launched without it gets the badge only
  through `BRP_PORT` — both are rows of the launch flag table (`src/flags.rs`, below).
- **Telemetry** (`ui/speed.rs`) — top-right, the **first child of the right-edge
  column** (`ui_right_column`, spawned in `UiBuildSet::Shell`; the column carries the
  `GameUiRoot` and `Pickable::IGNORE`, its `row_gap` is the telemetry–inspector gap):
  sim clock, pathfinding in-flight / avg ms, entity count. Fixed width + right-padded
  digits (no jitter) only work in a monospace face, so this root brings its **own**
  `InheritableFont` (FiraMono); `apply_panel_font` therefore skips roots that already
  have one (`Without<InheritableFont>`). The panel's fixed columns are one half of the
  ruler `tools/shot_coords` works from — changing its geometry, font or any of these
  format strings means re-measuring the constants at the top of that script in the same
  change.
- **Point inspector** (`ui/inspector.rs`) — the **second child of the right-edge
  column**, directly **below the telemetry** — the same flex-column trick the left
  edge uses; nothing measures a neighbour's `ComputedNode` any more. In the roads
  gallery there is no column (`UiSpeedPlugin` is not installed), so the panel stands
  at the screen edge itself and is visible from the first frame. Two FiraMono lines:
  the **camera line** `zoom/x/y cx/cy` and the **hits list** — what the map draws
  under the cursor, recomputed when the point moves over `INSPECTOR_QUERY_STEP`
  or the input set changes (below) Each hit prints `z  label`; the label dictionary
  (**its owner is `map/inspect/labels.rs`** — `hit_line`/`pinned_line`; this panel only
  prints what they return; `osm-map` points here): data features speak for
  themselves (`road residential 8.0 m, sidewalks`), a band the road drew itself carries
  the `(auto, …)` suffix — `sidewalk (auto, tagged)` (the sidewalk came from a
  `sidewalk=*` tag) / `sidewalk (auto, inferred)` (the parse inferred it) — and a hit that
  came out of the extract ends with its OSM id, `#179102449` (the tags are one
  `tools/osm_near --id <id>` away). **The verge zone answers with the drawn pieces**
  (`roads::DrawnPieces`, recorded by world entry and each full rebuild, at that build's
  verge zoom step — not the current zoom: a threshold crossing toggles layer visibility
  without a rebuild): `verge paving (auto)` (the
  tile of the verge — the kerb strip, kerb pads, verge corner fillets, re-tiled lawn
  scraps; this is what a pale patch at a crossing mouth is), `verge lawn (auto)` (the
  meadow of a wide verge beside a mapped lawn), `verge yard (auto)` (yard grass — the
  default), plus `paving scrap (auto)` (a tiled wedge inside ground green),
  `road corner (auto)` and `sidewalk corner (auto)` (the junction corner pieces of
  `corners`) — the model `verge (auto)` band hit is gone, replaced by these: the
  highlight draws the piece's exact contour. The piece hits inherit the
  owner road's OSM id; junction pieces carry none. **A kerb parking pocket answers as
  `parking pocket
  (auto, tagged)`** (`parking:<side>` tag) or `parking pocket (auto)` (the sparse rule)
  — the pocket exists only as drawn geometry, so the index stores its polygon itself and
  rebuilds with the road shape. The two knobs the list follows: `TreeStyle::density`
  (the tree prefix) and `RoadStyle::sidewalks` (turning it off removes the auto bands
  and the verge pieces, as it does from the drawing). **A cursor over any UI panel stops being a map point**
  (`update_inspector_hits` and `update_camera_text` gate on
  `camera.rs::pointer_over_ui`): the camera line reads `-/-`, the hits
  clear, the highlight despawns. The list is **one node per hit** (`sync_hits_rows`; a
  window of ≤ `INSPECTOR_MAX_LINES` rows that **follows the `]`/`[` selection** — the
  window is the state's, moved by minimal shifts, so the selected row stays visible
  however deep the cycle goes — + a `+N more` tail counted past the window; empty —
  a bare `-`; no `ground` row — bare ground is not a feature). **The panel's state is
  one object** (`ui/inspector/state.rs`): the hits and the selection, the row window
  that follows it, the pins with their colours and the working copy of the checkbox.
  The systems are thin adapters — an event becomes one of its operations (cursor came
  or left, brackets, `\`, Backspace, a map change, the checkbox), a drawing starts with
  one of its questions (rows with the tail, the shape to highlight and whose pin colour
  it carries, the pins to show) — and three rules that used to be checks across six
  systems live inside it: **a pin only with the checkbox on, the window follows the
  selection, a map change erases the pins**; all are tested without an app
  (`state.rs`). **An operation that changes nothing issues nothing**: the state keeps
  a revision counter per part of the show, a system remembers the counter it drew at
  and redraws only when it moves (the hover layer compares the small `highlight()` it
  drew instead). The checkbox *setting* stays in `InspectorHighlight`; `apply_checkbox`
  carries it into the state at the head of the chain, so keys and drawings of the same
  frame see a new value. Two traps: the counter tracks the view **one way** — a changed
  view always moves it (a table test: operation × arrangement), but pins changed under
  a cleared checkbox move the shown-pins counter while the block stays hidden, and the
  adapter derives the same visibility and writes nothing; and an adapter's remembered
  counter starts as `None` — a fresh state's counter is `0`, and an adapter starting
  at `0` would never draw its first `-`. **When to recompute is one comparison**: the
  world's inputs — the index generation, the gallery shift, the viewport, the road
  style, the tree density — are one value (`Inputs`), handed to the state at the head
  of the chain (`note_inputs`, the panel's only reader of change detection); the hits
  remember the set they were computed on, a layer the set it was drawn on, and a
  reader whose set is still the state's does nothing. There is no per-system list of
  resources to check — the three lists this replaced had already drifted apart (the
  hover layer did not list the road style its sidewalk-band shape reads). The price
  of "the whole set": a tree-density change redraws both layers once, though no
  shape depends on it — one-off per change, not per frame.
  **`]`/`[` cycle the selection** — `]` next, `[`
  previous, both wrapping (any hit recompute resets it
  to the top) — the **selected** hit's row carries a translucent-yellow
  `BackgroundColor` — the same element whose shape the **highlight checkbox** draws on
  the map (`InspectorHighlight`, a resource the checkbox's `ValueChange` observer writes
  and `sync_highlight_checked` mirrors back onto `Checked`, so a BRP write moves the
  widget too; **on by default** — `Default` is `true` — and remembered between launches
  in the game (a `SettingsGroup`; the gallery has no `SettingsPlugin`, so its checkbox
  always starts on — it sits at the screen edge outside every sample viewport and cannot be
  clicked); the layer itself is `sync_inspector_highlight`, the `surface::swap_layers`
  pattern
  at `Z_INSPECTOR_HIGHLIGHT` (`map/z.rs`), rebuilt only when what the state says to
  highlight changes (the selection, its pin, the checkbox) or the input set changes
  (below) — the stripe width included). **The two highlight layers sit on different
  depths, and that is not a ladder nicety**: the hover layer at `Z_INSPECTOR_HIGHLIGHT`,
  the pinned layer (`inspector_pins`) one notch below at `Z_INSPECTOR_PINS`. Bevy sorts
  transparent items by z alone, ties in extraction order — and that order drifts from
  frame to frame while the simulation runs. On one depth, a hovered shape overlapping a
  pin flipped between "hover on top" and "pin on top" every few frames while the game
  ran and stood still on pause; a third layer meant to stack against either gets its
  own depth too, never a shared one. **`\` pins the selected hit** — and
  pressed again on the same selection, un-pins it (a toggle by `FeatureRef`, done by
  the state; works only with the highlight checkbox on — pin is part
  of the highlight: with the checkbox off the key does nothing, and the panel hides
  the pinned block and layers while the pins themselves
  survive in the state and return with the next checkbox on). **Backspace clears all
  pins at once** (checkbox-gated by the same rule — a reset is about the whole
  set, no selection needed). A pinned element keeps a highlight **after the
  cursor leaves**: every pin draws in its own colour from `PIN_COLORS`
  (translucent colours by pin position — orange first; yellow, the hover
  colour, is deliberately not in the palette), both the map layer and its row's
  `BackgroundColor` in the panel, so a screenshot maps each highlighted region to its
  row. **A pin keeps its colour for life**: un-pinning never recolours the
  survivors — the freed colour goes to the next pin (`free_color`, the smallest
  unused index; beyond the palette colours wrap and two pins may share one). **Hovering a pinned
  element does not paint it plain yellow**: the hover layer hatches it **yellow +
  the pin's own colour** instead — the same `mesh_pins` with two identical fills
  (both end up in the "overlap", so the whole shape stripes), the same
  zoom-adaptive stripe width as the pin hatches; un-pinning returns the plain
  yellow fill. **Every pin carries its own border** — its fill colour, denser and
  more saturated on the eye (`PIN_BORDER_ALPHA` against the fill's alpha),
  a quarter of the stripe wide, stroked along the pin's **full** contour (`push_border`):
  an intersection reads as the borders **crossing each other** inside the overlap,
  not as an outline around it. The pinned block sits
  **under the hits list**: an indent, then a hairline rule, then one row per pin
  (`sync_pinned_rows`; hidden entirely — `Display::None` on `InspectorPinnedList`
  — while there is nothing pinned or the checkbox is off). Pinned rows lead with
  `p` instead of `z` (`pinned_line`): same columns, but `tools/shot_coords`
  collects only `z <depth> …` lines, so pins never mix into its hits list or its
  picked-row search. **All pins mesh into one layer** (`mesh_pins`, entity
  `inspector_pins`, markers `InspectorHighlightMarker` + `InspectorPinnedMarker`
  — the hover system's despawn excludes the second, and the gallery's `place_new`
  keeps skipping by the public first): the map is cut into **regions by pin set**
  — a point of a region is covered by exactly the pins of one set and by no
  other — and each pin's solid part is drawn **minus the
  other pins**; where two or more overlap the fill is a **45° hatch** — screen-relative,
  stripes running from the bottom-left to the top-right — whose stripes cycle
  **all** the covering pins' colours (three overlapping — three colours in the
  rotation). The stripe width is **zoom-adaptive**: `pin_stripe` targets
  `PIN_STRIPE_PX` (logical px) metres-per-pixel-wise, clamped, and
  `sync_pinned_highlights` rebuilds when the zoom shifts the width by more than a
  tolerance (`last_stripe`) — the stripes read the same at any zoom and never thin below
  legibility. Phase is anchored to the map origin; a sliver under 1 m² is a
  solid first colour of its set.
  The translucent layer therefore never doubles over itself, and `sync_pinned_highlights`
  redraws only on a pin/checkbox change, an input-set change (below) or a
  stripe-width shift.
  **A `WorldMap` change clears all pins** (city switch, the gallery's sample
  crossing, a tree-set rebuild): the pinned `FeatureRef`s pointed into the old map —
  the panel reports the change to the state at the head of its chain (`apply_map_change`),
  before the keys run, so a leftover pin never meets a `\` pressed for the new map.
  **A highlight in a user screenshot is the
  user's pointer, not the subject of the question**: a shot with a translucent yellow
  shape on it means the feature was selected on purpose — identify it by its row in the
  hits list (`z … label #id`) and investigate **that feature** (why it is there, why it
  looks the way it does) — but the picked row is the **entry point, not the verdict on
  the culprit**: an artifact is a visual defect that lives at the feature's seams with
  the layers under it as often as inside the feature, so the rows below the picked one
  are part of the question too; the highlight overlay itself needs no explanation, and
  since it
  draws above every map layer it also shows outlines the map itself hides under
  roads and paint. `tools/shot_coords` OCRs the hits list too — the `z <depth> …` line
  shapes in `hit_line`/`format_hits` and the `HIGHLIGHT_ROW_BG` tint are what that
  reader keys on, so changing either means re-checking the tool in the same change.
  **The layer is placed at `map +
  InspectOrigin`** (`LayerMesh::offset`) — the inverse of the panel's own world→map
  subtraction — **and clipped to the viewport** (`InspectViewport::clip`): it never
  spills out of a sample window, even when the object is bigger. In the roads gallery
  the one-shot batch shift `place_new` therefore skips the layer by the public
  `InspectorHighlightMarker` (every other mesh it catches must be shifted; this one
  carries its shift already). **`InspectorHighlight` is a `SettingsGroup` like every UI
  resource — but `register_pref`'d only in `game()` mode**: the standalone galleries have no
  `SettingsPlugin`, and a `track_pref` there would warn on every toggle. Two modes:
  `UiInspectorPlugin::game()` (a `GameUiRoot` — hidden until `PlayPhase::Live`, hidden
  on city switch) and `UiInspectorPlugin::standalone()` (the roads gallery: no states
  there, and the panel is visible only while the cursor is inside a sample
  viewport — each sample is its own viewport with its own map metres). The per-frame
  wiring is the gallery's (`examples/demos/roads`): `sync_hover_viewport` finds the
  viewport under the cursor and writes `InspectOrigin` (its shift, else the framed
  sample's — `brp probe` speaks the same metres) and `InspectViewport` (`Inside` the
  window / `Outside` between windows / `Whole` is the game's "no windows");
  `sync_current_map` re-parses the hovered sample's `MapData` (~40 ms per crossing) so
  the semantic index answers for what is under the cursor; `sync_inspector_visibility`
  hides the panel outside. `tools/shot_coords`
  reads the camera line; its geometry constants belong to **this** panel now.
- **Speed button** (`ui/speed.rs`) — left of the telemetry, a `Speed <value>` row-button.
  Left click walks the ladder up and wraps to 1x from its top step (`MAX_SIM_SPEED`),
  right click steps down; `Primary` while paused. It reads `Pointer<Click>` itself
  instead of `Activate` — `Activate` fires for *any* mouse button, so one right click
  would move both ways.
- **City select** (`ui/city.rs`) — one `FeathersMenu` (button + popup + item per
  city), not a button per city: exactly one is ever chosen — that
  is a select, and a row of buttons grew with each new city. The popup flips itself
  above the button when there is no room below. `sync_city_label` keeps the caption on
  the `City` resource, which `reset` and BRP also write. The select and the label sync
  are re-exported from `qwe::ui`: the roads gallery puts the same select on its own
  panel and registers the label sync itself.

## Shared kits & layout

- **Widgets and theme** (`ui/theme.rs`) — the controls are first-party `bevy_feathers`;
  the theme is `create_dark_theme()` with **colour overrides only**.
  **`PanelWidgetsPlugin`** installs `FeathersCorePlugin` plus `UiTheme` — a plugin of
  its own because the crowd demo calls the same kits and cannot bring up `UiPlugin`.
  Six decisions, not detail:
  - **`FeathersCorePlugin`, never the `FeathersPlugins` group.** The group also adds
    `TabNavigationPlugin`, and with it Tab focuses any panel widget (every control
    carries `TabIndex(0)`), after which Space both "presses" the focused button *and*
    pauses the simulation — the "UI input must not reach the game world" rule, and
    `typing_in_text_input` does not catch it because the focus is not on a text field.
    Without the plugin `TabIndex` / `FocusIndicator` simply do nothing.
  - **Everything that is not a widget is coloured by the same tokens**: backings
    `panel_background()` / `panel_block_background()`, labels `row_label` (`TEXT_DIM`)
    and `row_value` (`TEXT_MAIN`), titles `PANE_HEADER_TEXT`.
  - **The plaques are translucent; the text carries the legibility.** One near-black
    `UI_COLOR` at three alphas — pane body, header strip, nested block —
    so the city stays visible under the panel; `TEXT_MAIN` is
    white and `TEXT_DIM` the muted one (`MUTED_TEXT`), both well above feathers' own,
    which assume an opaque plaque and over a bright map read as grey on
    grey. Raising the alpha would be the wrong knob: the panel lies *on* the map, not
    instead of it.
  - **A value row rests transparent, a button goes blue.** Rows are
    `ButtonVariant::Plain` (`BUTTON_PLAIN_BG` = `Color::NONE`): a panel is ten rows in
    a stack, and `Normal` gave each its own grey brick. A row says its state in
    **words** on the right (`On`/`Off`, `Round`, `Polymesh`); `Primary`
    (`button_variant(is_active)`) is for buttons that stand alone and say not their own
    value but "where am I" / "what state is the world in" — the open tab in the strip,
    pause on the speed button. Not the Debug tab's toggles (value rows printing
    `On`/`Off`), not the city (a `FeathersMenu` popup, no variant at all). Feathers
    does hover, press and disabled itself; panels never paint backgrounds.
  - **The font is feathers' own** (`PANEL_FONT` = `size::MEDIUM_FONT`). One
    `apply_panel_font` system puts `InheritableFont` on every `GameUiRoot` except roots
    that brought their own (`Without<InheritableFont>` — the monospace telemetry).
    The kits patch the same size onto the widgets (which carry an `InheritableFont` of
    their own and would otherwise win).
  - **A container *between a font source and a label* comes from `ui_node` / `ui_row` /
    `ui_column`, never from a bare `Node`.** Propagation
    (`HierarchyPropagatePlugin::<TextFont, With<ThemedText>>`) *stops* at the first
    entity without `ThemedText` — a bare-`Node` wrapper between a root and its labels
    leaves everything below at the default 20 px. **The source itself is not such a
    container**: `InheritableFont` is
    `#[require(ThemedText, PropagateOver::<TextFont>)]`, so a root that brings its own
    font or is handed one by `apply_panel_font` carries the marker already and *starts*
    the chain instead of standing in it — which is why the roots of `ui/hotkeys.rs`,
    `ui/speed.rs` and `ui/city.rs` are bare `Node`s and are right to be. Exceptions: a
    `Node` patched onto a widget's own `bsn!` scene (`ui/rows.rs`, `ui/city.rs`,
    `ui/slider.rs` — the slider adds a bare `ThemedText` because `FeathersSlider` does
    not), and a `Node` bundled with the very text it lays out (the `flex_grow: 1.`
    spacers). `warn_broken_font_chain` (debug builds, after `apply_panel_font`) is the
    arbiter: it names the offending node in the log and stays silent in exactly the
    cases above.
  `spawn_panel_button` is the button kit; `spawn_panel_button_with` takes the caption
  as a bundle instead of a string, for the two-text cycler rows — the caption is a
  child rather than the scene's `@caption` because it comes from runtime strings.
- **Knob kit** (`ui/knob.rs`) — what panels actually call. A knob is a slider row bound
  to one field of one resource: `spawn_knob` with a `SliderBinding<R> { get, set,
  range, text }` — for a group with private fields (`prefs::Scale`, below) `get` and `set`
  are that field's accessor and setter — and `app.add_knobs::<R>()` registers the sync systems
  **once per resource** — not per knob, per panel or per
  field; the drag observer is a different layer, `slider.rs::spawn_slider_row`
  attaches it to every row it spawns. Two binding shapes worth knowing: an integer knob casts in `get`/`set` and
  takes an integer step; a percent knob keeps the
  resource in 0..1 while `text` multiplies by 100. `add_knobs::<R>()` is
  **idempotent** (memoised `TypeId`s in `RegisteredKnobs`): one resource
  is knobbed from two panels at once — `HumanStyle` is `Speed spread` in Human *and*
  `Body radius` in Navigation — and each panel must register what it uses rather than
  assume its neighbour did. **The module is `pub`; the demo galleries call it**
  (`examples/demos/*`): each keeps a `ParamSpec { label, group, binding }` table of its
  own and registers `add_knobs::<Tuning>()` beside `init_resource`. A gallery still
  owns its **reset** button, which the kit has no notion of, and `tree_gallery`
  compares it knob by knob through `binding.get` rather than `!=` on the whole
  `Tuning` — `CrownParams` is not `PartialEq`.
- **Slider kit** (`ui/slider.rs`) — the layer under the knob kit, and the one
  `crowd_demo` calls directly, since its fifteen knobs interleave three resources in
  one `const` slice that also feeds the presets. Free functions only — spawn a row,
  quantize a value, step the thumb back onto the stepped value, and `retarget` (move
  the thumb when the value arrived past it — over BRP, from saved settings, from a lab
  preset); no systems, nothing registered by `UiPlugin`. A value that is not a number
  never reaches the thumb: `shown_value` puts the row's spawn at the start of the scale
  and the label keeps printing the field; `retarget` and `drag_writes` compare with an
  explicit `is_nan` — `NaN - x` against `EPSILON` is false, and the bare compare silently
  skips the write. What keeps a panel's thumb on
  its value is `sync_knob_values::<R>` in `ui/knob.rs`, registered by
  `add_knobs::<R>()`; a caller that drives demo-local state instead of a resource
  writes that loop itself.
- **Cycle rows** — the button half of the knob kit, for the values `bevy_ui` has no
  input field for: `spawn_cycle_row(.., CycleBinding { cycle, text })` where `cycle`
  advances the field by itself. Deliberately not "next item of `ALL`": what cycles is
  enums, plain bools, colour palettes and step tables alike, and forcing them through
  one list would need a type per kind. Registered by the same `add_knobs::<R>()` as
  the sliders. The Debug tab's bool toggles sit one layer above: the **`DebugToggle`**
  trait (its only method is the row label) + generic `spawn_toggle_row`, registered by
  one `add_debug_toggle` call (`add_knobs` over `register_pref`) — details in
  `references/panels.md`. `CycleBinding` is *not* a component — the click observer pins it,
  and the sync only needs it on the label. The rows that stay hand-written are the Nav
  tab's (`NavValueLabel`): their text is computed from **several** resources at once
  (`Algo` from `PolymeshDebug` and, under determinism, the frozen `Backend` +
  `PathfindingAlgorithm`; `Separation` from determinism + backend + style) —
  a binding to one resource cannot express that. Their sync trio is gated the
  kit's way — one `run_if` naming every resource those texts read, the frozen
  `Backend` under determinism only (live `refresh_backend` re-takes it every
  frame) — and that list is the hand-written mirror a binding would carry: a
  row that starts reading one more resource must be added to it, or it goes
  stale until something else changes.
- **Value-row kit** (`ui/rows.rs`) — the layer under cycle rows, and what the
  Navigation panel calls directly (`spawn_value_row`, `next_in`,
  `on_off`). A row is a `FeathersButton` with its own scene rather than
  `spawn_panel_button_with`'s: it spans the panel, its left padding carries the
  nesting indent, its label stretches to push the value right. A row whose click
  currently does nothing gets first-party **`bevy::ui::InteractionDisabled`** from its
  panel, which both stops the highlight and swallows `Activate` — promising a reaction
  the click will not deliver is worse than not highlighting. There is no
  dimmed-disabled colour of our own: feathers simply stops repainting the row, so it
  keeps its *resting* colour — an inert row should look ordinary and merely not react.
- **Printing text**: a value that prints with a sign keeps the ASCII `+/-`, not `±` —
  the built-in font is a narrow subset and draws anything outside ASCII as an empty box.
- **Absolute nodes are the exception.** Inside a tab ordinary flex stacks the sections,
  and a section that hides itself (`Display::None`) is collapsed by the same flex; the
  only absolutely anchored nodes left are the two HUD edge columns, the settings panel
  itself, the hotkey help and the city select (and the speed button, which stands left
  of the right column).
- **A demo scene that calls the kits brings the theme *and* the font itself.**
  `PanelWidgetsPlugin` installs only feathers and the theme: `apply_panel_font` lives
  in `UiPlugin`, which no example can raise. Without an `InheritableFont` on the
  scene's own plaque every label falls back to bevy's default 20 px face, the slider
  rows grow out of the panel and the value text wraps. So a demo plaque is
  `ui_node(…)` + `panel_background()` + its own `InheritableFont { fonts::REGULAR,
  PANEL_FONT }` (`crowd_demo/panel.rs::panel_font`, `tree_gallery/panel.rs::spawn_panel`),
  group headers `panel_block_background()` + `panel_title`, labels `row_label` /
  `row_value`, and the plaques hang in a `Pickable::IGNORE` column anchored to both
  screen edges — the shell's own shape. No colour of its own anywhere: a scene painted
  past the theme stops being a preview of the game's panel, which is the only reason
  to look at it. And every scene adds **`qwe::ui::QuitOnEscPlugin`** beside
  `PanelWidgetsPlugin` (the game's own Esc-quit, `ui/quit.rs`: focused window only,
  not while typing — a demo does not write its own copy) and
  **`qwe::ui::AgentBadgePlugin`** (the red BRP badge), with `qwe::ui::BelowBrpBadge`
  on the top-left plaque so the badge does not cover it.

## Camera start view

- **Camera start view** (`camera.rs`) — **`CameraPositionMode`** (`reset | save`,
  default `save`, the `Camera start` row of the Debug tab, persisted) decides where the
  camera stands at world start: `reset` — the snapped portal at `START_ZOOM`;
  `save` — the x/y/zoom written into **`SavedCameraView`** (persisted, same `camera`
  settings group) by `save_camera_view_on_exit`, a `Last` system that fires on
  `AppExit` and saves synchronously. It must run **after `bevy::window::ExitSystems`**:
  window close writes `AppExit` from `exit_on_all_closed`, itself in `Last` —
  without the ordering the save silently ran too early and nothing was ever written. `track_camera_view` (Update, only in `save` mode) covers the exits
  no schedule can see — macOS Cmd-Q, `brp quit` (its `AppExit` comes from
  `RemoteLast`, after `Last`), a crash — by writing during play, **debounced after
  the camera stops and throttled while it keeps moving** — a
  per-frame write would rewrite `settings.toml` a hundred times per drag. The debounce
  runs on `Time<Real>` on purpose — first-party
  `SaveSettingsDeferred` ticks on virtual time, so it would never fire while paused
  and fire 30× early at 30x speed. The view is applied in three places, all through
  `start_view` + `apply_view`: camera spawn (`Startup`, portal *hint* — the snapped
  position isn't known yet), `place_camera_on_world_ready` (`OnEnter(Playing)`) and
  the `RestartEvent` observer, so R puts the camera where an app start would.
  A world entry that is **not** the first one is a city switch and always resets to
  the new portal. The same decision — first entry / city switch / same city — is
  readable **before** the entry: `camera::next_entry_zoom` (the load thread predicts
  the bucket the camera will open on; the fences layer is meshed for it), backed by
  the `LastWorldCity` resource (the previous world's city, `None` until the first
  entry). If the prediction and the camera ever drift apart, the layer built for the
  wrong bucket falls back to an in-frame build at entry — degradation, not a bug.
  **RR** — a second `RestartEvent` within `RESTART_DOUBLE_PRESS`
  (real time) — goes to the portal at `START_ZOOM` whatever the mode says: in
  `save` mode a single R is a no-op for the camera (the saved view follows it live),
  so the way back to the portal is the double press. `RestartEvent { to_portal: true }`
  asks for the same thing without the double press; world-setting restarts use it
  (`RestartPending`).

## Persistence & dev

- **Remembered UI options** (`prefs.rs`) — every UI-settable resource (`DebugGrid`,
  `PathfindingAlgorithm`, `TreeStyle`, `CameraPositionMode`, …) is a
  `bevy::settings::SettingsGroup`, so a click survives a
  restart. `SettingsPlugin` reads `settings.toml` from the OS settings dir (macOS:
  `~/Library/Preferences/com.github.morr.qwe/`) while the `App` is still being built,
  before any schedule; `PrefsPlugin` is registered **after every plugin that owns
  settings groups**, because that scan needs the other plugins' `register_type` calls to
  have run — only `QuitOnEscPlugin`, which registers none, comes after it. Delete the file to reset — or
  press the Debug tab's **`reset`** button, the same thing. **A worktree checkout keeps
  its own file instead**: `settings_app_name` detects the worktree by the `.git` **file**
  (a directory is the main checkout) and feeds `SettingsPlugin` the absolute path
  `<checkout>/.settings/` — `SettingsStore` builds `preferences_dir().join(app_name)`,
  and `Path::join` with an absolute path replaces the base, so reads and writes land in
  the checkout. On first launch `.settings/settings.toml` is seeded once from the OS file
  (`seed_worktree_settings`); it is gitignored, so parallel instances don't overwrite each
  other's choices. The main checkout keeps the OS file.

  **`prefs::ResetSettings`** is a `Command`, and it too is a registration rather than a
  list: it walks the type registry, keeps whatever carries `ReflectSettingsGroup`, and
  writes back that type's `ReflectDefault` (both from
  `#[reflect(Resource, SettingsGroup, Default)]`). Two details that are correctness,
  not polish: a group **already at its default is skipped**, because merely taking a
  `Mut` marks the resource changed and `retuned` would then order a crown / road /
  building / polymesh rebuild for nothing; and the command queues
  **`SavePrefs`** itself instead of trusting that something among the
  reset groups happened to be `track_pref`ed (`SavedCameraView` is not).
  `SavedCameraView` is reset like everything else and then immediately re-recorded by
  `track_camera_view` in `save` mode — right, since the setting is the *mode*, not
  where you happen to be looking. The registry walk both it and the save share is
  `prefs::visit_settings_groups` — the same type → `ComponentId` → resource entity
  chain `bevy_settings` uses to lay the file over the world.

  **A knob's range belongs to its field (`prefs::Scale`).** A settings group whose
  consumers a garbage value can hurt closes its fields: a read is an accessor, a write a
  setter, and both fit the value into the slider's range. It has to sit on the field, not
  in one pass over the applied settings: the file and BRP write through reflection, where
  no hook sits, so between such a write and any cleanup there is a frame in which the tick
  reads the garbage. Reflection reaches a private field — derived code may — so both write
  paths keep working, and a reader (the tick, the spawner, a panel row) never decides for
  itself whether to defend. `DemonStyle`, `HordeStyle` and `HumanStyle` are on it, and
  their rows' `get`/`set` are those accessors and setters — a drag writes through the same
  range the tick reads. Other groups move onto it on the trigger "the next edit of that
  group" (`docs/deepening-plan.md`, К5), never in one sweep, and a group inside an OSM
  crate cannot import it at all. The pins live in `prefs.rs`'s tests: one table of
  garbage → what is read, every row planted **twice** — by reflection (`testing::plant_raw`)
  and by the setter — and every field of each group covered, or the pin fails on the
  missing row; a second test lays a real `settings.toml` with `nan`, `inf` and
  out-of-range numbers over the world.

  **`prefs::SavePrefs` is the one door to the library's save command.** No site queues
  `SaveSettingsSync` itself: `save_prefs`, `ResetSettings` and both camera saves
  (`track_camera_view`, `save_camera_view_on_exit`) all go through it, because it does
  work the library's command cannot — first it clamps every unsigned integer above TOML's
  `i64`, across all groups, by the registry walk. `bevy_settings` serializes a group
  through `toml::Value::try_from(..).unwrap()`, and a save writes the **whole** file
  whenever any group changed, so one such value crashed the app on the next save from
  anywhere — the camera's included. Only a BRP write brings one (sliders are range-bound
  and the seed field is capped at `rng::MAX_SEED`). Folding the clamp into the command
  rather than a per-frame sanitizer system keeps the walk off the frames that save
  nothing and leaves no ordering edge to a saving system to get wrong.
  This is **not** the knob scale (below): that one guards the consumer's math inside the
  range the file carries fine; this one guards the file. **The trap is the change mark**: `reflect_mut`
  hands back a `Mut`, and the first `&mut` through it marks the group changed — a walk
  taken that way would mark ~30 groups on every save, which rewrites the file every frame
  and rebuilds crowns, roads and buildings in a loop. The walk therefore runs through
  `Mut::bypass_change_detection` and calls `set_changed` only on a group where something
  was really clamped; `tests/prefs.rs` pins both directions, and its garbage is planted
  by a registry walk of its own, so a field declared later is covered without touching
  the test.

  **Persisting is a registration, not a list**: `app.register_pref::<T>()` at the
  owner's plugin does the whole registration in one call — `init_resource` +
  `register_type` + `track_pref` (the last adds the one-line system that queues
  `SavePrefs` when `T` changes). A forgotten member of that old
  hand-written trio was a silent failure, and a hand-maintained mirror of the tracked
  list had already lost `RoadStyle`, whose edits only reached the disk if some
  *other* tracked resource happened to change in the same frame; `tests/prefs.rs`
  holds the pairing — every registered group is tracked and every tracked type is a
  registered group, with the deliberate exceptions named there. Deliberately
  untracked: `SavedCameraView` (changes every frame of a camera drag;
  `camera::track_camera_view` debounces it and saves by hand) and the slider-written
  `SunStyle`/`RoadShapeKnobs` (they write per drag step; the file gets them through their
  settled copies `SunOnMap`/`RoadShapeOnMap`, which *are* tracked).
  `IfChanged` re-checks
  the whole file's change ticks itself, so two resources changing in one frame still
  cost one write.

  **`retuned::<T>`** (same module) is the matching run condition — `changed && !added`.
  Settings are applied to resources while the `App` is built, so on the world's first
  frame every tunable reads as *changed*; a rebuild fired by that is at best redundant
  (the world was just built from those values) and at worst a panic — there is nothing
  spawned to despawn yet. Every `rebuild_*`, the city reload and the
  determinism restart request use it; do not hand-roll
  `resource_changed::<T>.and_then(not(resource_added::<T>))` again.
- **Launch flags** (`src/flags.rs`) — the one door to the environment the app reads at
  launch: a static table with no Bevy in it, because some flags have to act before
  `DefaultPlugins` is built. A new flag is a row: a `Flag<T>` whose `Kind` says how the
  text reads — `COUNT`, `MILLISECONDS`, `METERS`, `PORT`, `SIZE`; the numbers are finite
  only, because `nan` and `inf` parse as `f32` and a threshold made of them never fires —
  or a `Switch`, which takes any value (`=1`, `=true`, empty alike). The row goes into
  `ALL`, and the flags section of `.agents/live-app-project.md` is held equal to the
  table by a test, both ways. The environment is read once: `flags::read_all()` is the
  first line of `main.rs`, and a stand without `main` (a gallery, a replay yard) reads a
  row at its first use. **One refusal policy** — a value that does not read as what its
  flag needs fails the launch with the flag's name and the value. Three used to coexist
  (a panic, a warning with the default, and a silent `0` that switched the tick-spike
  reporter off), and the two readers of `QWE_PERF_FRAME_SPIKES` disagreed with each
  other. Not launch flags, and not in the table: the test harness's `QWE_DIAG_*` in the
  roads test support and the galleries' own `ROADS_*`.
- **dev.rs** — `TakeScreenshotEvent` (BRP-triggerable) → `screenshot.png`
  (gitignored) or the event's own `path` (`brp shot <file>` hands over an
  absolute one); **`OffscreenShotEvent`** → a second camera rendering into an offscreen
  texture (what that means for shots is in `CONTEXT.md`; details in
  `.agents/live-app-project.md`). One law this layer adds: bevy's fallback UI camera is
  the highest-order camera **targeting the primary window**
  (`DefaultUiCamera::get` in bevy_ui) — that is why the main camera's
  `IsDefaultUiCamera` is a statement of intent against a future second *window* camera,
  and why the image-targeting offscreen camera was never a candidate for the fallback.
  `SpawnTestWalkerEvent` for A/B path checks; frame-time diagnostics.
