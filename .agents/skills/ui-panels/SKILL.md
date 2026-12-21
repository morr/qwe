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
  order is strip order**. It collapses to the bare tab strip three ways: the `-`/`+`
  button, a click on the open tab (`on_tab_click`), and **`Tab`** — free because
  `TabNavigationPlugin` is deliberately not installed (`PanelWidgetsPlugin`'s doc in
  `ui/theme.rs`). `Pickable::IGNORE` is per-entity and does not propagate, so a
  subtree that must be transparent carries it on **every** node (the hotkey help does:
  plaque, rows and both labels). Wheel over the panel scrolls the body
  (`Overflow::scroll_y` + a `Scroll` entity event ported from bevy's
  `scroll_and_overflow` example).
- **Sections.** A panel asks for `spawn_section` (a column with a header band) or
  `spawn_block` (no header — the Nav tab, whose headers *are* rows). **`SectionSlot`'s
  declaration order is the order inside a tab** (`sort_sections`, one pass at the end
  of `Startup`; system order inside `UiBuildSet::Sections` is unspecified). A section
  that arrives
  **without** a `SectionSlot` sorts **last** and is named in a `warn!`: the enum exists
  so a forgotten slot cannot pass silently — a slotless section sorted to the top
  would look like a mysteriously first panel body.
- **Bloom** (`post.rs::camera_post_process`) — the bundle `camera.rs` adds. Only what
  is brighter than 1.0 draws itself so: the portal vortex and rim (`portal.rs`), the
  demon halo (~1.4 after alpha, `demon/look.rs`), the soul spark (`human/soul.rs`) —
  nothing on the map is. Intensity 0.25 — 0.4 reads as haze now that every demon
  carries a halo and every death a spark. The prefilter is 1.1 / 0.1 softness — the knee
  runs `threshold × softness` both ways, so it starts at 0.99 and pure white lane markings
  (1.0) contribute nothing; a 1.0 threshold made everything above 0.6 glow and hazed the
  whole map. Tonemapping stays off on purpose: every built-in curve recolours the map
  palette, and only the halo is wanted. That is `Tonemapping::Linear`, not `None`: since
  Bevy 0.20 `None` is a full passthrough that also drops the negative-channel clamp an
  additive bloom wants — `Linear` is what `None` used to be. UI is drawn after
  post-processing, so panels never bloom.
- **Antialias** (`post.rs::Antialias`, settings group `render`, default on) —
  HDR + bloom + the four `Material2d`s work with it unchanged. **Cost is memory, not
  frame time**: on a 4K window the multisampled HDR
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
  hundreds of ms. The debounce sits between the setting and the map, not inside the
  panel, precisely so a section stays a section. Ranges and per-knob rules —
  `references/panels.md`.
- **Vignette** (`post.rs::spawn_vignette`) — a full-screen `Node` with a radial
  `BackgroundGradient` (transparent at the centre, black at `VIGNETTE_ALPHA` in the
  corners). `GlobalZIndex(-1)` keeps it under every panel;
  `Pickable::IGNORE` keeps it out of `HoverMap` — without that it would be "a UI node
  under the cursor" everywhere and `pointer_over_ui` would hand the whole map to the UI.
  Not a `GameUiRoot`: it survives the city switch.
  The opaque loader root (z 0) covers it while `Loading` — the vignette frames the map,
  not the loader.

## HUD

- **Counters** (`ui/stats.rs`) — Pawns and Demons read **Census** (`census.rs`, the
  per-frame state census; the census mechanism and its invariant live in the
  **species-behavior skill** — `With<Human>` means alive, the component is stripped on
  death), Souls reaped is `Telemetry::killed`; first in the left column, **outside**
  the tabs: they are watched continuously — behind a tab choice they would be a
  keyhole on the simulation. In agent runs the red **BRP badge** (`ui/brp.rs`) owns
  that corner, and `offset_below_brp_badge` measures it and pushes every `BelowBrpBadge`
  node below (how a run is marked an agent's — `.agents/live-app-project.md`, "Launch
  flags").
- **Telemetry** (`ui/speed.rs`) — top-right, the **first child of the right-edge
  column** (`ui_right_column`). Fixed width + right-padded digits (no jitter) only work
  in a monospace face, so this root brings its **own** `InheritableFont` (FiraMono);
  `apply_panel_font` therefore skips roots that already have one. The panel's fixed
  columns are one half of the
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
  (`roads::DrawnPieces`): `verge paving (auto)` (the
  tile of the verge — the kerb strip, kerb pads, verge corner fillets, re-tiled lawn
  scraps; this is what a pale patch at a crossing mouth is), `verge lawn (auto)` (the
  meadow of a wide verge beside a mapped lawn), `verge yard (auto)` (yard grass — the
  default), plus `paving scrap (auto)` (a tiled wedge inside ground green),
  `road corner (auto)` and `sidewalk corner (auto)` (the junction corner pieces of
  `corners`): the
  highlight draws the piece's exact contour. The piece hits inherit the
  owner road's OSM id; junction pieces carry none. **A kerb parking pocket answers as
  `parking pocket
  (auto, tagged)`** (`parking:<side>` tag) or `parking pocket (auto, inferred)` (the sparse rule)
  — the pocket exists only as drawn geometry, so the index stores its polygon itself and
  rebuilds with the road shape. **A cursor over any UI panel stops being a map point**
  (`update_inspector_hits` and `update_camera_text` gate on
  `camera.rs::pointer_over_ui`). **The panel's state is
  one object** (`ui/inspector/state.rs`; its module doc is the map, the summary —
  `CONTEXT.md`, **Point inspector**): the systems are thin adapters — an event becomes
  one of its operations, a drawing starts with one of its questions. **An operation
  that changes nothing issues nothing**: the state keeps
  a revision counter per part of the show, a system remembers the counter it drew at
  and redraws only when it moves (the hover layer compares the small `highlight()` it
  drew instead). Two traps: the counter tracks the view **one way** — a changed
  view always moves it, but pins changed under
  a cleared checkbox move the shown-pins counter while the block stays hidden, and the
  adapter derives the same visibility and writes nothing; and an adapter's remembered
  counter starts as `None` — a fresh state's counter is `0`, and an adapter starting
  at `0` would never draw its first `-`. **When to recompute is one comparison**: the
  world's inputs — the index generation, the gallery shift, the viewport, the road
  style, the tree density — are one value (`Inputs`), handed to the state at the head
  of the chain (`note_inputs`, the panel's only reader of change detection); the hits
  remember the set they were computed on, a layer the set it was drawn on, and a
  reader whose set is still the state's does nothing. The price
  of "the whole set": a tree-density change redraws both layers once, though no
  shape depends on it — one-off per change, not per frame.
  **The two highlight layers sit on different depths, and that is not a ladder
  nicety**: the hover layer at `Z_INSPECTOR_HIGHLIGHT`, the pinned layer (`inspector_pins`)
  one notch below at `Z_INSPECTOR_PINS` — the why is the doc of the latter (`map/z.rs`):
  Bevy sorts transparent items by z alone, ties in extraction order — and that order
  drifts from frame to frame while the simulation runs. A third layer meant to stack
  against either gets its own depth too, never a shared one. A pinned element keeps a
  highlight **after the cursor leaves**, every pin in its own colour from `PIN_COLORS`
  (yellow, the hover colour, is deliberately not in the palette), both the map layer
  and its row's `BackgroundColor` in the panel, so a screenshot maps each highlighted
  region to its row; beyond the palette colours wrap and two pins may share one.
  `tools/shot_coords` OCRs the hits list too — the `z <depth> …` line
  shapes in `hit_line` and the `HIGHLIGHT_ROW_BG` tint are what that
  reader keys on, so changing either means re-checking the tool in the same change.
  Two modes: `UiInspectorPlugin::game()` and `UiInspectorPlugin::standalone()` (the
  roads gallery, whose per-frame wiring — `sync_hover_viewport`, `sync_current_map`
  (~40 ms per sample crossing) — is its own, `examples/demos/roads`; the persistence
  split, `register_pref` only in `game()`, is the plugin's doc).
- **Speed button** (`ui/speed.rs`) — left of the telemetry. It reads `Pointer<Click>` itself
  instead of `Activate` — `Activate` fires for *any* mouse button, so one right click
  would move both ways.
- **City select** (`ui/city.rs`) — one `FeathersMenu` (button + popup + item per
  city), not a button per city: exactly one is ever chosen — that is a select. The
  select and the label sync are re-exported from `qwe::ui`: the roads gallery puts the
  same select on its own panel and registers the label sync itself.

## Shared kits & layout

- **Widgets and theme** (`ui/theme.rs`) — `CONTEXT.md`, **Widgets & theme**, has the
  shape; four decisions, not detail:
  - **The plaques are translucent; the text carries the legibility.** `TEXT_MAIN` is
    white and `TEXT_DIM` the muted one, both well above feathers' own,
    which assume an opaque plaque and over a bright map read as grey on
    grey. Raising the alpha would be the wrong knob: the panel lies *on* the map, not
    instead of it.
  - **A value row rests transparent, a button goes blue.** Rows are
    `ButtonVariant::Plain`: a panel is ten rows in
    a stack, and `Normal` gave each its own grey brick. A row says its state in
    **words** on the right (`On`/`Off`, `Round`, `Polymesh`); `Primary`
    is for buttons that stand alone and say not their own
    value but "where am I" / "what state is the world in" — the open tab in the strip,
    pause on the speed button. Not the Debug tab's toggles (value rows printing
    `On`/`Off`), not the city (a `FeathersMenu` popup, no variant at all). Feathers
    does hover, press and disabled itself; panels never paint backgrounds.
  - **The font is feathers' own; the kits patch it onto the widgets**, which carry an
    `InheritableFont` of their own and would otherwise win.
  - **A container *between a font source and a label* comes from `ui_node` / `ui_row` /
    `ui_column`, never from a bare `Node`.** **The source itself is not such a
    container**: a root that brings its own
    font or is handed one by `apply_panel_font` *starts*
    the chain instead of standing in it — which is why the roots of `ui/hotkeys.rs`,
    `ui/speed.rs` and `ui/city.rs` are bare `Node`s and are right to be. Exceptions: a
    `Node` patched onto a widget's own `bsn!` scene
    (the slider adds a bare `ThemedText` because `FeathersSlider` does
    not), and a `Node` bundled with the very text it lays out (the `flex_grow: 1.`
    spacers). `warn_broken_font_chain` (debug builds, after `apply_panel_font`) is the
    arbiter: it names the offending node in the log and stays silent in exactly the
    cases above.
- **Knob kit** (`ui/knob.rs`) — what panels actually call; the shape (`spawn_knob`,
  `add_knobs::<R>()` once per resource, the drag observer on the slider row) is
  `CONTEXT.md`, **Knob**, and the module doc. Two binding shapes worth knowing: an
  integer knob casts in `get`/`set` and takes an integer step; a percent knob keeps the
  resource in 0..1 while `text` multiplies by 100. `add_knobs::<R>()` is
  **idempotent**: one resource is knobbed from two panels at once, and each panel must
  register what it uses rather than assume its neighbour did. **The module is `pub`;
  the demo galleries call it** (`examples/demos/*`) — a gallery still
  owns its **reset** button, which the kit has no notion of.
- **Slider kit** (`ui/slider.rs`) — the layer under the knob kit, and the one
  `crowd_demo` calls directly, since its fifteen knobs interleave three resources in
  one `const` slice that also feeds the presets. Free functions only — no systems,
  nothing registered by `UiPlugin`. The not-a-number rules of `shown_value`, `retarget`
  and `drag_writes` are their docs and `CONTEXT.md`, **ParseKnobs**. A caller that
  drives demo-local state instead of a resource writes the thumb-sync loop that
  `add_knobs::<R>()` would otherwise register itself.
- **Cycle rows** — the button half of the knob kit, for the values `bevy_ui` has no
  input field for: a `CycleBinding` whose `cycle` advances the field by itself.
  Deliberately not "next item of `ALL`": what cycles is
  enums, plain bools, colour palettes and step tables alike, and forcing them through
  one list would need a type per kind. The Debug tab's bool toggles sit one layer
  above: the **`DebugToggle`** trait + generic `spawn_toggle_row`, registered by
  one `add_debug_toggle` call — `references/panels.md`. `CycleBinding` is *not* a
  component — the click observer pins it,
  and the sync only needs it on the label. The rows that stay hand-written are the Nav
  tab's (`NavValueLabel`): their text is computed from **several** resources at once —
  a binding to one resource cannot express that. Their sync trio is gated the
  kit's way — one `run_if` naming every resource those texts read — and that list is
  the hand-written mirror a binding would carry: a
  row that starts reading one more resource must be added to it, or it goes
  stale until something else changes.
- **Value-row kit** (`ui/rows.rs`) — the layer under cycle rows, and what the
  Navigation panel calls directly. A row whose click
  currently does nothing gets first-party **`bevy::ui::InteractionDisabled`** from its
  panel, which both stops the highlight and swallows `Activate` — promising a reaction
  the click will not deliver is worse than not highlighting. There is no
  dimmed-disabled colour of our own: feathers simply stops repainting the row, so it
  keeps its *resting* colour — an inert row should look ordinary and merely not react.
- **Printing text**: a value that prints with a sign keeps the ASCII `+/-`, not `±` —
  the built-in font is a narrow subset and draws anything outside ASCII as an empty box.
- **Absolute nodes are the exception.** Inside a tab ordinary flex stacks the sections,
  and a section that hides itself (`Display::None`) is collapsed by the same flex.
- **A demo scene that calls the kits brings the theme *and* the font itself.**
  `PanelWidgetsPlugin` installs only feathers and the theme: `apply_panel_font` lives
  in `UiPlugin`, which no example can raise. Without an `InheritableFont` on the
  scene's own plaque every label falls back to bevy's default 20 px face, the slider
  rows grow out of the panel and the value text wraps. So a demo plaque is
  `ui_node(…)` + `panel_background()` + its own `InheritableFont`,
  group headers `panel_block_background()` + `panel_title`, labels `row_label` /
  `row_value`, and the plaques hang in a `Pickable::IGNORE` column anchored to both
  screen edges — the shell's own shape. No colour of its own anywhere: a scene painted
  past the theme stops being a preview of the game's panel, which is the only reason
  to look at it. And every scene adds **`qwe::ui::QuitOnEscPlugin`** beside
  `PanelWidgetsPlugin` (the game's own Esc-quit, `ui/quit.rs` — a demo does not write
  its own copy) and
  **`qwe::ui::AgentBadgePlugin`** (the red BRP badge), with `qwe::ui::BelowBrpBadge`
  on the top-left plaque so the badge does not cover it.

## Camera start view

- **Camera start view** (`camera.rs`) — **`CameraPositionMode`** (`reset | save`)
  decides where the camera stands at world start: `reset` — the snapped portal at
  `START_ZOOM`; `save` — the view in **`SavedCameraView`**, written by the debounced
  `track_camera_view` and by `save_camera_view_on_exit`; their ordering traps (after
  `bevy::window::ExitSystems`, on `Time<Real>`) are the docs on those two systems.
  A world entry with **another** city is a city switch and always resets to the
  new portal; the same city again leaves the camera where it is.
  **RR** — a second `RestartEvent` within `RESTART_DOUBLE_PRESS`
  — goes to the portal at `START_ZOOM` whatever the mode says: in
  `save` mode a single R is a no-op for the camera (the saved view follows it live),
  so the way back to the portal is the double press.

## Persistence & dev

- **Remembered UI options** (`prefs.rs`) — every UI-settable resource is a
  `bevy::settings::SettingsGroup`, so a click survives a
  restart (`CONTEXT.md`, **Tunable resource**, for the file and the plugin order).
  Delete the file to reset — or
  press the Debug tab's **`reset`** button, the same thing. **A worktree checkout keeps
  its own file instead**: `settings_app_name` detects the worktree by the `.git` **file**
  (a directory is the main checkout) and hands `SettingsPlugin` the absolute
  `<checkout>/.settings/` path as its app name —
  `Path::join` with an absolute path replaces the base, so reads and writes land in
  the checkout.

  **A knob's range belongs to its field (`prefs::Scale`).** A settings group whose
  consumers a garbage value can hurt closes its fields: a read is an accessor, a write a
  setter, and both fit the value into the slider's range. It has to sit on the field, not
  in one pass over the applied settings: the file and BRP write through reflection, where
  no hook sits, so between such a write and any cleanup there is a frame in which the tick
  reads the garbage. Reflection reaches a private field — derived code may — so both write
  paths keep working, and a reader (the tick, the spawner, a panel row) never decides for
  itself whether to defend. Other groups move onto it on the trigger "the next edit of that
  group" (`docs/deepening-plan.md`, К5), never in one sweep, and a group inside an OSM
  crate cannot import it at all. The pins live in `prefs.rs`'s tests: one table of
  garbage → what is read, every row planted **twice** — by reflection (`testing::plant_raw`)
  and by the setter — and every field of each group covered, or the pin fails on the
  missing row; a second test lays a real `settings.toml` with `nan`, `inf` and
  out-of-range numbers over the world.

  **`retuned::<T>`** (same module) gates every `rebuild_*`, the city reload and the
  determinism restart request — never hand-roll
  `resource_changed::<T>.and_then(not(resource_added::<T>))`; the why is its doc and
  `CONTEXT.md`, **Tunable resource**.
- **Launch flags** (`src/flags.rs`) — the one door to the environment the app reads at
  launch; the table, the one refusal policy and the test that holds
  `.agents/live-app-project.md` equal to it are `CONTEXT.md`, **Launch flags**, and the
  module doc. Two traps: the numbers are finite
  only, because `nan` and `inf` parse as `f32` and a threshold made of them never fires;
  and not launch flags, not in the table: the test harness's `QWE_DIAG_*` in the
  roads test support and the galleries' own `ROADS_*`.
- **dev.rs** — the screenshot and offscreen-shot events, the walker and the frame-time
  diagnostics: `CONTEXT.md`, **dev.rs**, and `.agents/live-app-project.md`. One law this
  layer adds: bevy's fallback UI camera is
  the highest-order camera **targeting the primary window**
  (`DefaultUiCamera::get` in bevy_ui) — that is why the main camera's
  `IsDefaultUiCamera` is a statement of intent against a future second *window* camera,
  and why the image-targeting offscreen camera was never a candidate for the fallback.
