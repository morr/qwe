# AGENTS.md

This file provides guidance to coding agents when working with code in this repository.

## Required Reading

**`CONTEXT.md` — load its Reading map plus the section for the area you touch, before
touching any domain or simulation code.** It is the
domain glossary: what a navtile, flee fan, chase claim, bridge corridor, or prune pass
*is*, which invariants hold (fill order, z-ranges, TickStage ordering, telemetry math), and
where each concept lives. The sections are independent glossaries — the Reading map at
the top names them; reading the file whole is a phase change, not the default load.

**A change to the domain model is a change to the agent-facing docs, in two tiers, both
in the same change.** The paragraph above is written from the reader's side; this is the
writer's side. **In `CONTEXT.md`** — a new term, a renamed or retired one, a changed
invariant: the glossary is what the *next* session reads, so an old name left standing
there is how the code ends up with two vocabularies for one thing. **In the domain skill
that owns the area** — a new step in a mechanism, a moved responsibility, a changed
threshold, a type that stops existing. That skill is what the next session reads
*instead of the code*, so a rule left standing there after the code stopped obeying it is
worse than no rule at all — and you already have the skill loaded, because touching that
area required loading it. Nothing enforces either tier automatically: no file was edited,
so no hook can fire.

**A decision that changes the project's global logic gets a row in `docs/decisions.md`,
in the same change.** Gameplay shape, scale and speed targets, behavior contracts,
cross-module architecture — anything the owner may later want to revisit, as opposed to
a module's internal mechanics. A session working autonomously records its own such
decisions there, marked as its own (`звено №N автономно`), with **«Доложено владельцу:
нет»** and **«Статус: действует, ждёт подтверждения»**; the link's NOTES report flips
Доложено to «да» in the same commit, and the owner's explicit word later flips the
status. Revised or overturned decisions get a new row pointing at the old one, never a
silent edit. The file is what answers «какие решения приняты и какие ждут
подтверждения?» — for the owner and for every link after a compaction.

This file is the *how to work here*; `CONTEXT.md` is the *what this project is*.

## Skills

Skills hold the detail; this file holds the map. Load them — don't reconstruct their content from here. Loading is ZCode's skill command, or in pi (which has no such tool) a `read` of `.agents/skills/<name>/SKILL.md` — the same Read works in ZCode too.
**Load the skill before the work, not before the edit**; several may apply at once (a panel row driven by a demon slider: `ui-panels` + `species-behavior`).

**A skill carries what the code cannot say by itself** — mechanisms, invariants, traps,
canon, and decision rules; the repository's code is the working example. Nothing that a
grep over the repo reproduces belongs in a skill: constant values and defaults,
enumerations of helpers and their signatures, flag and parameter tables, code examples
duplicating the files the skill already references. The test applies to every line, when
a skill is written and when it is updated: a line derivable from reading the code is a
candidate for deletion.

| What you touch | Skill |
|---|---|
| any git operation — staging, committing, branching, rebasing, history | `git` |
| running the app, BRP, screenshots, the trace log | `live-app` |
| any Bevy API — components, systems, observers, queries, UI nodes, plugin wiring | `bevy` |
| `map/*`, `crates/qwe_osm/*`, `crates/qwe_osm_loader/*` — the whole OSM pipeline and every layer it renders, whatever the module is called (the crates have no ECS: there `osm-map` alone is enough) | `osm-map` |
| `navigation/*`, `movement/*` (incl. separation, slots), `grid.rs` (the navtile), `tests/{navigation,movement}.rs` | `navigation-deep` |
| `rng.rs`, `determinism/*`, `sim_yard.rs`, `tick_stage.rs`, `tests/determinism.rs`, `examples/acceptance/*`, anything a replay depends on | `determinism` |
| `human/*`, `demon/*`, `silhouette/*`, `portal.rs`, `movement/wander.rs`, `slices.rs`, `spatial.rs`, `telemetry.rs`, `tests/spatial.rs` | `species-behavior` |
| `loading.rs`, `restart.rs`, `city.rs`, `map/osm/load_thread.rs` | `world-lifecycle` |
| `sim_time.rs` + `sim_time/regulator.rs` (the regulator's constants stay at the top of `sim_time.rs`) | `sim-speed` |
| `ui/*`, `camera.rs`, `post.rs`, `prefs.rs`, `dev.rs`, `flags.rs` | `ui-panels` |
| `examples/demos/*` — a gallery also takes the skill of what it draws (`*_gallery` and `roads` → `osm-map`, `blood_gallery` → `species-behavior`, `crowd_demo` → `navigation-deep`) | `ui-panels` |
| `examples/{audit,bench}/*` — by subject: `polymesh_*`, `navmesh_probe`, `pathfinding_bench`, `polymesh_bench`, `dispatch_bench` → `navigation-deep`; `map_meshing`, `pocket_probe`, `fence_prune_audit` → `osm-map` | — |

- **`CONTEXT.md` names the terms; the domain skills carry the mechanism behind them** — that is why they are in this table rather than in the glossary.
- **`src/settings.rs` has no domain skill on purpose, and that is a decision, not a gap.** What is left in it is by definition what more than one owner reads — the projection scale, the numbers two modules both need — so no single domain owns the file; a constant that *does* have one owner belongs beside that owner and is gated by that owner's row (see "Code Conventions"). The map's z-ladder is such an owner-owned invariant: it lives in `map/z.rs` with its assert block, not here. Editing it needs `bevy` and the skill of whatever module the change is really about.
- **Re-check the table when the work spreads to an area you didn't expect at the start** — the misses are never in the module the session is about, always in the one it drifts into (a UI change that ends up moving a threshold, a navigation fix that touches the replay contract).
- **Two `PreToolUse` hooks enforce the table** (`.agents/hooks/`, wired in `.zcode/config.json` for ZCode and `.pi/hooks.json` for pi): `require-skill.sh` denies an `Edit`/`Write` of a gated path — every `.rs` under `src/`, `tests/`, `examples/` needs `bevy`, plus the domain skill of its row (`crates/qwe_osm/src/` and `crates/qwe_osm_loader/src/` need only `osm-map`: the crates have no ECS to ask about); `guard-bash.sh` denies a mutating git command without `git`, `cargo run` of the app or a `brp` call without `live-app`, a foreground heavy cargo command (`build`/`run`/`test`/`clippy`/`check`/`bench`/`doc`/`nextest`, and `tools/check.sh`), one of those piped through `tail`/`head`/`grep`/`rg`/`less`/`more`, `--features bevy/dynamic_linking`, a cargo command whose build directory nobody seeded (see "Running cargo so progress stays visible"; exemption: the literal `# cold-build`), and a command that **writes** a source file (`.rs`, `.wesl`, any `.md`, `Cargo.toml`) instead of Edit/Write — a `python3 - <<PY … write_text()`, a `sed -i`, a `cat > file`. That last one is what closes the hole under the other hook: `require-skill.sh` only ever sees `Edit`/`Write`, so a file rewritten from Bash skipped the skill gate entirely. Its one exemption is the mechanical sweep this file already allows, and it is spelled rather than guessed — put the literal `# mechanical-sweep` in the command. `record-skill.sh` (PostToolUse/Skill|Read) is what tells them which skills the session has loaded — a `Skill` call in ZCode, or a `Read` of a `SKILL.md` in either harness, which is how pi loads one. They are the net, not the trigger — a deny costs the whole rejected call, so load ahead of the action.
- **After a compaction, load the gated skills again before the first gated action** — the first edit, the first git command, the first `brp` call. A continued session gets a new session id, so the record starts empty however many skills the previous context had loaded; and that same compaction truncated the skills' text away, so the call is due on its own merits. Doing it up front costs one load each, while waiting for the hook to say it costs a rejected call each, and the rejected call is the *edit*, not the load.

What each one carries, starting with the three engine-level skills:

- **`git` — MANDATORY before any git operation** (staging, committing, branching, rebasing, history inspection, conflict resolution). Blocking prerequisite: do NOT run git commands until it is loaded.
- **`live-app` — before running the app** (`cargo run`, smoke-testing in the real app, querying the live world over BRP on port 15702). The skill is engine-level and shared with zxc; **this project's inventory lives in `.agents/live-app-project.md`** (ready markers, `SimSpeed` vs `Time<Virtual>`, screenshots, camera, registered types, toggles) and `.agents/live-app.json` configures the `brp` CLI for it. Read the appendix together with the skill.
- **`bevy` — when writing or debugging Bevy code.** 0.19/0.20 API facts that
  training data gets wrong (zxc pins 0.19, this repo 0.20; the skill marks the
  divergences inline).

Those three are symlinks into `zxc/.agents/skills/` — editing one edits zxc's copy too (see Reference Points).

The links are absolute on purpose. A relative `../../../zxc` resolves only from the main checkout: a session launched inside `.worktrees/<name>` would list none of the three, and with the hooks above that is a deny nothing can lift — the skill the hook asks for cannot be loaded. On another machine, or after moving zxc, relink them: `ln -sfn <zxc>/.agents/skills/<x> .agents/skills/<x>` for `bevy`, `git`, `live-app`.

**Domain skills** — this project's own (not symlinked), the detail layer behind `CONTEXT.md`'s summaries. Each carries the measurements and design rationale its `CONTEXT.md` section only concludes:

- **`osm-map` — before changing the OSM pipeline or map rendering** (all of `map/*` and the two OSM crates, whatever the module is called): parse/model detail, entrance generation statistics, tree planting, merged-mesh rendering, style resources. Its `references/osm-coverage.md` is the **tag coverage audit** (which OSM tags reach the map, with per-city counts, and the `tools/osm_audit/` scripts that regenerate them) — read it before widening the Overpass query, and widening the query or adding a `parse_way` branch means updating it in the same change. `references/tree-algo.md` is the watabou crown-algorithm write-up, and `references/buildings-{heights,landmarks,material,clutter,garages}.md` carry the buildings layer — height modes, temples and the fortress, inferred storeys, roof material and clutter, arches — which `SKILL.md` only summarises. `SKILL.md` itself is the map and the shared invariants; the mechanisms are split by subject so a session reads only its own: `references/parse-{seam,buildings,geometry}.md` (the parse seam, the passes and their tests), `references/roads.md` and the `roads-*.md` subjects it indexes (sidewalks and verges, paired halves and medians, sections and tapers, markings, junctions and junction paint, kerb returns, roundabouts, merges, bridges and asphalt wear, the `roads` gallery), `references/parking-{layout,big-lot,parked-cars}.md` (the lot layout, the big lot's kerb and gores, parked cars), `references/layers.md` (water, rails, tram, fences, industry, wagons, pitches).
- **`navigation-deep` — before changing navigation or movement internals** (`navigation/*`, `movement/*`): navmesh fill mechanics (bridge curbs, waterways, passages), backends and the dispatch pipeline, polymesh, rescue, separation, destination slots.
- **`determinism` — before changing anything a replay depends on** (`rng.rs`, `determinism/*`): seed derivation, the per-decision RNG stream, `PawnId`/`Species` identity, `SimTick`, the `SimPipeline` sets, the deterministic dispatcher (retire tick, dispatch rate, FIFO key), the frozen backend, the replay yards and what they pin.
- **`species-behavior` — before changing pawn behaviour or how a pawn is drawn** (`human/*`, `demon/*`, `silhouette/*`, `portal.rs`, `movement/wander.rs`, `slices.rs`, `spatial.rs`): the two decision ladders, wander/flee/chase/devour, the flee fan, `PanicRecoil`, `Pace`, chase claims and the lunge, the demon spawner, corpses, the spatial grids, the behavior slices (`slices.rs` — one family declaration per species: the marker writer, the gated registration, the pin), plus the look layer — the silhouette atlas and its mips, the screen-size floor and the two LOD systems, the portal vortex and its stain.
- **`world-lifecycle` — before changing how a world comes up or is torn down** (`loading.rs`, `restart.rs`, `city.rs`, `map/osm/load_thread.rs`): the states and the warmup hold, `SimBootPlugin`, the load thread, the `WorldStarted` seam and its run-state resets, restart slots, the city switch.
- **`sim-speed` — before changing simulation speed machinery** (`sim_time.rs` + `sim_time/regulator.rs`): SimSpeed/SimLoad, the regulator, the frame-budget guard, TickDebt.
- **`ui-panels` — before changing UI** (`ui/*`, `camera.rs`, `post.rs`, `prefs.rs`): panel internals, the tabbed shell and its section order, the slider/row kits, camera start view, persistence.

**Caveat on the `bevy` skill:** it is shared with zxc, which is still on 0.19 — this repo is on 0.20, so the skill marks the 0.19/0.20 divergences inline. Its "0.20 deltas" section, the 0.20-marked forms and `references/api_0_20.md` are engine-level and apply here; `references/api_0_19.md` and the 0.19-marked forms describe **zxc**. Its "This project's conventions" section and the other references describe **zxc's** machinery — `crate::prelude::*`, `exclusive_state_tags!`, `config()`, `log_state_change!`/`log_event!`, z-index constants, the `debug_ui` feature. None of that exists in this project; don't introduce it just because the skill mentions it.

## Project Overview

QWE is a 2D demon-invasion simulation prototype built with **Bevy 0.20** (Rust, edition
2024): the Tula city center generated from OpenStreetMap data, 20 000 wandering humans,
demons spawning from a portal. ECS with a plugin-based modular design; the simulation
runs in `FixedUpdate`, the world spawns in `OnEnter(AppState::Playing)` after the OSM
map loads. The OSM data is two crates of their own without ECS or rendering: the
loading — the extract's window and Overpass query, the parse, the snapshot, the cache
and the download — in `crates/qwe_osm_loader`, and under it `crates/qwe_osm` — the map
model, the street network and the mesh builder the map's layers are drawn with; the
game reads them as `qwe_osm_loader::…` and `qwe_osm::…`. Full domain picture — `CONTEXT.md`. Where it is heading as a game — the
pillars, the milestones and the open decisions — `VISION.md` (in Russian, by the
author's choice; its candidate terms enter `CONTEXT.md` only with the code that carries
them). The nearest milestone broken into steps — `ROADMAP.md` (same language, same
rule for its terms).

## Reference Points

Two local checkouts to consult before inventing a pattern or guessing at an API.

### Upstream Bevy examples — `~/develop/bevy/bevy/examples`

A checkout of the Bevy repo at **release 0.20.1**, matching the version this project
builds against. Official, compiling, first-party examples — the authoritative answer for
"how is this API actually used in 0.20". Prefer them over recalled pre-0.20 syntax, which
is frequently wrong.

Relevant subdirectories: `2d/`, `ui/`, `ecs/`, `state/`, `app/`, `input/`, `camera/`,
`picking/`, `remote/` (BRP, incl. `integration_test.rs`), `dev_tools/`, `window/`,
`asset/`, `time/`. Grep them for a type name to find every real usage:

```bash
grep -rn 'OrthographicProjection' ~/develop/bevy/bevy/examples/
```

The full source is next to it — `~/develop/bevy/bevy/crates/` — when an example is not
enough and the implementation has to be read.

### Sibling project — `~/develop/bevy/zxc`

A mature Bevy project by the same author, still on Bevy 0.19. Use it for project-level shape (how things
are organised here), and the upstream examples for engine API questions. Worth reading:

- `main.rs` — plugin registration order, `DefaultPlugins` / window / log setup
- `src/*/` — module layout (`mod.rs` plugin, `components.rs`, `systems.rs`), state-tag
  state machines, observer usage
- `Cargo.toml` — the working set of zxc's Bevy 0.19 feature flags and companion crate versions
- `AGENTS.md` — the conventions this file is derived from

Two rules:

- **Read-only.** Do not edit anything under `zxc/` while working on this project. The one
  exception is `.agents/skills/` — those are symlinked here, so a skill edit is shared by
  design and lands in zxc's git history; commit it there separately.
- **Copy patterns, not scale.** ZXC carries a lot of machinery (RON config, async
  pathfinding, task queue, egui debug UI) this project does not have. Take the idiom, not
  the whole subsystem.

## A screenshot from the user — where on the map is it?

The user's screenshots are screen regions from a macOS utility, not game pins. The map
position is printed **in the picture**: the last line of the top-right telemetry panel,
`zoom/x/y cursor_x/cursor_y`, in map metres. Read it with `tools/shot_coords <png> [px py]`
(the png path is the `[Image: source: …]` line), then list what is there with
`tools/osm_near x y [radius]`. A geo coordinate from outside the map — a note, a
tracker point — projects into the same metres with `tools/geo2map <lat> <lon>`; it
lifts the projection from `osm_near`, so no session re-derives it by hand.
**Never take the position from `brp cam`**: that is where
the live camera is now, not where the shot was taken. Details are in
`.agents/live-app-project.md` ("Where a screenshot was taken") and in `osm-map`.

**A translucent yellow shape over the map is the cursor UI pointing, not a map layer.**
When the shot has an element highlighted by the point inspector's `highlight` checkbox
(a translucent yellow shape on the map, its row picked in the hits list), that
highlighted feature **is the subject of the question**: the user selected it on purpose.
(A translucent **non-yellow** shape — orange, green, magenta — is a **pinned**
highlight, `\`-pinned in the cursor UI, listed under the hits list after a divider; the
same reading applies, and its colour matches its `p …` row.)
`tools/shot_coords` reads the hits list together with the camera line and marks the
picked row — identify the feature by its line (`z … label #id`; `#id` goes to
`tools/osm_near --id`) and investigate **that feature** — why it is there, why it looks
or lies the way it does. The highlight overlay itself (`inspector_highlight`, drawn
above every map layer at `Z_INSPECTOR_HIGHLIGHT`) is not part of the question: never
spend the session explaining how the highlight works when the user is asking about the
highlighted thing.
**But the picked row is the entry point, not the verdict on the culprit.** What the
user calls an artifact is a *visual defect* — a seam, a kink, a wrong-coloured patch —
and it lives where the highlighted feature meets the layers under it at least as often
as inside the feature itself (one session explained the picked `pocket residential`
triangle in full while the complaint was about the crooked road *beneath* it). Read the
rows below the picked one too, in z order — the layers the feature sits on — and make
the answer's first sentence name what you take the artifact to be, so a wrong reading
dies in one user reply instead of after an investigation built on it.

## Build & Development Commands

```bash
cargo build --verbose       # Build
cargo run                   # Run (prefer the live-app skill)
cargo test --verbose        # Run all tests
cargo clippy -- -D warnings # Lint (warnings are errors)
```

Run a single test:
```bash
cargo test test_name --verbose
```

### Running cargo so progress stays visible

A cold `cargo build` here takes minutes. Two hard rules:

- **Always run `cargo build` / `run` / `test` / `clippy` in the background — never as a
  blocking tool call.** A foreground cargo command blocks the session with nothing on
  screen. The form is the harness's: **ZCode** — its background-run option
  (`run_in_background: true`), which streams to a task the user can watch live and
  notifies on exit; **pi** — its Bash call has no such option, so detach the process from
  an ordinary call and poll the log: `nohup cargo build > /tmp/qwe-cargo.log 2>&1 &`,
  then `tail -n 40 /tmp/qwe-cargo.log` until cargo has finished.
- **Never pipe cargo through `tail` / `head` / `grep`.** The pipe buffers everything until
  the process ends, so no progress is visible, and cargo drops its progress bar when
  stderr is not a tty. Use `--message-format=short` when the output needs to be smaller;
  read the tail of the finished log instead of pre-trimming it.

**Three workspace members, one target directory.** The game (`qwe`, the root package) and
the two OSM crates (`crates/qwe_osm_loader` — the loading, on top of `crates/qwe_osm` —
the model and the meshing; neither has ECS or rendering) share `target/`, the lockfile and
the lints. A bare `cargo build` / `test` / `clippy` covers all three — `default-members` in
the root `Cargo.toml` — so the commands need no `-p`. `-p` builds one alone:
`cargo check -p qwe_osm_loader` is seconds and rebuilds no engine crate, which is what the
split is for — a change to the parse rebuilds the loader and the model, not the game.
Whatever a crate needs from a dependency's feature it declares itself — inside
the full build the game's features are unified with the crates' and hide a missing one
(`glam/serde` was one).

**A second checkout builds only what it changed — but only if its `target/` was seeded.**
An empty build directory means bevy and ~400 registry crates from scratch: 7m29s, measured.
A `target/` cloned from the main checkout means qwe and the vendored polyanya only: 1m30s,
and the clone itself is copy-on-write — ~20s and zero disk. Nothing seeds a new
worktree by itself — neither harness has a tool event for one, a worktree is made from
Bash with `git worktree add` — so run the seed by hand:
`tools/seed-worktree-target.sh [target-dir]`. Two things to keep straight: **never share one
`CARGO_TARGET_DIR` between checkouts** — the two builds clobber each other's `libqwe`,
because the hash is workspace-relative — and **do not invent a build-directory name**. Each
checkout uses its own plain `target/`; a `CARGO_TARGET_DIR=…/target-perf` is a directory no
seed fills, which is how one session paid the 7m29s in full. `guard-bash.sh` denies a cargo
command whose build directory holds no fingerprints while the main checkout's `target/`
does; when an empty one is the actual point (timing a cold build) say so with the literal
`# cold-build` in the command.

**`target/` leaks object files, and `tools/prune-target-objects.sh` is what bounds it.** On
macOS the dev profile's debuginfo is `unpacked`: the DWARF stays in the codegen units'
`.o` files, which rustc hard-links from its incremental session into `deps/` (and
`examples/`) under a fresh per-session name. When the session is replaced the `deps/` link
stays behind, so every rebuild of every qwe target — lib, unit tests, bin, each `tests/*.rs`,
each example — left one more set: 77 506 such files, 127 GB of a 133 GB `deps/`, plus
51 000 more (11 GB) in `examples/`, until the disk filled. The script deletes the
single-linked ones — no session holds them any more, no binary's debug map points at them —
and only in the incremental naming, so the registry crates' objects (their only debuginfo)
are never touched. `tools/check.sh` runs it after every check; after a day of plain `cargo
test` / `cargo run`, run it by hand (`tools/prune-target-objects.sh [target-dir]`). No
`[profile]` change was needed, so nothing rebuilt: backtraces keep their line numbers.

`dynamic_linking` is already enabled in `Cargo.toml` — never pass `--features bevy/dynamic_linking`.

First `cargo run` downloads the OSM extract from Overpass into `assets/osm/` (gitignored
cache); subsequent runs are offline. Deleting the cache file forces a re-download.

## Verification After Each Task

After completing any task, run the whole suite as **one** background run, in the
harness's background form ("Running cargo so progress stays visible"):

```bash
# build + test + clippy + fmt of exactly the files you changed
# ZCode — Bash with run_in_background: true:
tools/check.sh src/changed_a.rs src/changed_b.rs
# pi — detached from an ordinary Bash call, then poll the log:
nohup tools/check.sh src/changed_a.rs src/changed_b.rs > /tmp/qwe-check.log 2>&1 &
```

It stops at a broken build (test/clippy would just repeat the same errors),
runs test and clippy even if the other fails, fmt-s only the files given
(nightly rustfmt), and ends with one `check: OK` / `check: FAILED (…)` line —
read the tail of its log, not four separate outputs. All three workspace members
are in the run — the game's tests and the two OSM crates' own; a changed file of a crate
is passed like any other, by its path under `crates/`. The individual
commands (`cargo build --verbose`, `cargo test --verbose`,
`cargo clippy -- -D warnings`) are still fine when only one of them is needed.

For changes that only manifest at runtime (behavior, rendering, UI), verify in the live
app too — the `live-app` skill (BRP counts, telemetry, `TakeScreenshotEvent`) is the
tool for that, not guessing from code.

### Performance check

**Every task ends with a judgement call on performance, stated out loud.** First reason
about it empirically — could this change have made anything slower? Look for the usual
suspects:

- new work per frame or per fixed step, especially anything iterating entities, tiles or
  map features;
- new work per map element at load (parse, navmesh fill, meshing) — the map carries tens
  of thousands of buildings and roads, so an innocent nested loop is quadratic;
- more geometry in a merged mesh, more entities, more gizmos;
- a new allocation, lock, or index rebuilt on every call instead of once.

If the answer is a confident **no**, say so in one line and move on — do not measure for
the sake of measuring.

If the answer is **yes or maybe**, measure before and after and report the numbers.
What to measure, by kind of change:

- load-time work — the timings already logged (`navmesh filled in …`, `pruned … in …`),
  or wrap the new step in `Instant::now()` the same way;
- per-frame work — `fps` / frame time from the diagnostics overlay in the live app, on
  the same city and the same camera position, and the `sim/*_ms` diagnostics for
  simulation systems;
- memory or entity count — `brp count`, the `entities:` line in the overlay.

Then **give a verdict**: the cost is negligible and stays; the cost is real and here is
the optimisation; or the cost is real, here is what it buys, and it is the user's call.
Never report "probably fine" without either the reasoning or the numbers behind it.

## Context discipline for long sessions

Context grows ~1–1.4K tokens per turn and is re-read from cache by every following turn —
one measured session grew its context to 570K over 409 turns and burned 114.6M tokens,
99.6% of them cache re-reads. Three rules keep a session cheap:

- **A file over ~30K characters is read in full once.** `meshing.rs`,
  `parking.rs`, `crates/qwe_osm/src/model.rs`, `inspect.rs` and `crates/qwe_osm_loader/src/parse.rs` joined the split pattern in October 2026;
  the November 2026 wave split `roads.rs`, `roads/tests.rs`, `crates/qwe_osm/src/meshing/ribbon.rs`,
  `buildings/layers.rs`, `buildings/tests.rs`, `buildings/material.rs`,
  `buildings/clutter.rs`, `buildings/roofs.rs`, `buildings/temples.rs`,
  `cars/mod.rs`, `human/systems.rs`, `human/lod.rs`, `sim_time.rs`, `trees.rs`,
  `footprint.rs` — every file that was above ~55K
  (parent `foo.rs` keeps the interface and re-exports, subjects live in `foo/`). In the
  session that sized this rule the
  predecessors (`corners.rs`, `roads/tests.rs`, `references/roads.md`, since split)
  were each read 11–13 times. After the first full
  read, return to them with `Read offset`/`limit` or `Grep` with an anchor; a second
  full read is a phase change (before committing, after a compaction), not a refresh.
  `docs/context-diet-plan.md` tracks the split of the oversized files themselves.
- **A long autonomous agent gets a worktree of its own and a NOTES.md.** Parallel
  sessions in the main checkout turn every commit into staging surgery (`git apply
  --cached` of hand-cut patches); a seeded `target/` makes the worktree nearly free.
  Neither harness has an `EnterWorktree` tool: in **pi** the session's cwd is fixed, so
  enter it with the global pi extension's `enter_worktree(<path>)` tool or
  `/worktree enter <path>` command (it forks the session into the worktree) and leave it
  with `exit_worktree` / `/worktree exit`; in **ZCode**, `cd <worktree path>` in a Bash
  call — the harness adopts the directory as the session's working directory. The agent
  keeps its decisions and per-task status in
  `NOTES.md` in the worktree — after a compaction, re-reading 5K of notes replaces
  holding 500K of context. One agent — one item of the work list; a list is a loop of
  agents with a short handoff each, not one marathon runner.
- **Compact at the boundaries.** Finishing one road fix (its commits landed, check.sh
  is green) in a long session → ask the owner to run `/compact` before the next one (the
  agent cannot run it itself — a self-queued `/compact` is read as plain text), or spawn
  the next one fresh. Never carry a finished task's context into the next task.

## Cargo Features & Dependencies

`bevy` is pulled in with `default-features = false` — only `2d`, `ui`, `dynamic_linking`,
`bevy_dev_tools`, `bevy_remote`, `bevy_camera_controller`, `pan_camera`, `default_font`,
plus `bevy_settings` (persisted UI options, `src/prefs.rs`) and `bevy_feathers`
(first-party panel widgets, `src/ui/theme.rs`).
There is no 3d stack and no audio; adding a feature that needs them means editing
`Cargo.toml` deliberately, not by accident.

Current third-party crates and why they exist:

- `pathfinding` — A*/Dijkstra/Fringe/BFS over the navmesh grid
- `bevy_northstar` — hierarchical HPA*/Theta* (its `Grid` is used directly, without the
  crate's plugin)
- `polyanya` — polygonal navmesh (`navigation/polymesh/`): CDT + agent-radius
  inflation of vector obstacles; used directly, no bevy integration. Vendored from
  upstream master (`vendor/polyanya`, see `[patch.crates-io]`); since 0.18 it shares
  glam 0.33 with bevy 0.20, so its `Vec2` **is** bevy's `Vec2`
- `rand` 0.10 — gameplay randomness (`rand::rng()`, `random_range`)
- `serde` / `serde_json` — the roads tests and the roads gallery read an Overpass answer
- `i_overlay` — boolean union of building shadow sweeps, so the translucent shadow
  layer never overlaps itself
- `qwe_osm` (path, `crates/qwe_osm`) — the map model, the street network, the mesh
  builder and the map's layers that stand on it — `MapData`, `MeshBuilder`, `layers` —
  a crate without ECS or rendering that the game reads as `qwe_osm::…`. It is a workspace
  member, not a module: what it needs from its dependencies (`glam`, `bevy_color`,
  `bevy_platform`, `tracing` — the versions bevy already pulls — and `earcutr`) it
  declares in its own `Cargo.toml`, features included. Code there imports by name, never
  `bevy::prelude::*`: a glob is how a Bevy type (`Srgba`, once) hid in the model
- `qwe_osm_loader` (path, `crates/qwe_osm_loader`) — the loading, on top of `qwe_osm`:
  the extract's window and Overpass query, the parse into `MapData`, the snapshot form,
  the cache files, the download door with its mirrors and the window cropper; the game
  reads it as `qwe_osm_loader::…`. The network side (`ureq`) moved here with the
  download door, which is why the list above no longer carries it; its dependencies it
  declares the same way, in its own `Cargo.toml`.

Before adding anything else, check `~/develop/bevy/bevy/crates/` for a first-party
option — 0.19/0.20 absorbed a lot of what used to need crates (e.g. first-party `PanCamera`
covers what `bevy_pancam` did in zxc). Don't copy zxc's dependency set; it predates
those additions.

## Code Conventions

- Each feature is a Bevy plugin registered in `main.rs`; typical module layout is
  `mod.rs` (plugin), `components.rs`, `systems.rs`, plus `behavior.rs` for a species'
  state machine (demon, human)
- State tags use `*Tag` suffix; plugins use `*Plugin` suffix; event/observer handlers
  use `on_*` prefix
- World spawning goes in `OnEnter(AppState::Playing)` under `WorldInitSet`
  (`Navmesh → Spawn`), never in `Startup`; per-tick simulation goes in `FixedUpdate`
  inside a `TickStage` stage — the order is one list, `tick_stage.rs::TickStage::ORDER`,
  and the world gate rides `SimPipeline`, not the stage
- **Every entity of the game world carries `DespawnOnExit(AppState::Playing)`** — see
  "World entities" below. Adding a spawn site without it leaks the entity into the next
  city.
- Tuning constants (sizes, speeds, radii) are never inline in a system. Where
  they live is decided by **who reads them**: `src/settings.rs` holds what belongs to the
  world as a whole — a number two modules both read, the map
  size, a spawn rate; the z-ladder with its assert block is the map's own invariant and
  lives in `map/z.rs`. A number with exactly one owner belongs **beside that owner**: a
  slider's `_MIN`/`_MAX`/`_STEP` range beside the resource whose field it bounds — or,
  when that field is the panel's twin of a parse-model value, beside the value
  (`LANE_WIDTH_MIN/MAX/STEP` sit with `RoadShape` in `crates/qwe_osm/src/model/roads.rs`, not with
  `RoadShapeKnobs`) — (the range
  is part of the model — it says which values that field may take, and a panel only renders
  it; a value or resource that clamps on read, like `RoadShape`, `PolymeshDebug` or
  `SunStyle`, does so there), a rule
  of a decision ladder beside its `decide.rs`. "It is a constant" is not itself a reason to
  put it in `settings.rs`
- **A setting the map is built with is a plain value; the panel holds its Bevy
  twin.** The values the map build reads (`RoadShape`, `RawOsm` — in `qwe_osm::model`;
  `TreeRowPlacement` — in `map/trees/planted.rs`) are plain data — no `Component`, `Resource` or
  `Reflect` derive — because they live outside the ECS — in the OSM crates, which have none, or on the load thread. The roles live on a twin in the panel's
  module, joined to the value by `From` (`RoadShape` ↔ `RoadShapeKnobs`,
  `map/roads/shape.rs`). A new slider over something the parse reads gets the same pair;
  a derive on the model type is how Bevy gets back in.
- Clippy `type_complexity` is allowed globally; `wildcard_imports` warns
- Formatting: block indent style, reorder imports (`.rustfmt.toml`); fmt needs the
  nightly rustfmt (see Verification)
- Keyboard/mouse gates belong in the schedule as run conditions
  (`run_if(input_just_pressed(..))`), not as an early `return` inside the system

## UI input must not reach the game world

**A mouse event that lands on a UI panel belongs to the UI and to nothing else.** A click
on a button, a drag of a slider, a scroll over a panel must never also pan or zoom the
camera, select or command anything in the world, or trigger a world-space gizmo — the
panels sit *over* the map, so every one of those reads as the map reacting to a click the
user aimed at a widget.

Anything reading raw mouse state (`ButtonInput<MouseButton>`, `CursorMoved`,
`AccumulatedMouseScroll`) to act on the world therefore has to check first. The idiom is
`bevy::picking::hover::HoverMap` — if any hovered entity has a `Node`, the pointer is over
the UI (`camera.rs::pointer_over_ui`, ported from `zxc/src/input.rs`). Systems driven by
`Pointer<…>` observers on world entities need no gate: UI picking already consumes those.

For a **drag**, decide once, in the frame of the press, and hold that decision until the
button is released (`camera.rs::DragPan`). A per-frame "is the cursor over UI" test breaks
the moment a drag leaves the panel — pulling a slider to its end hands the rest of the
gesture to the camera.

## World entities — the `DespawnOnExit` rule

Switching the city (`City` resource, panel at the bottom centre) reloads the world by
sending the app back to `AppState::Loading`. Nothing despawns the previous city by hand:
the scene is cleared **only** by `DespawnOnExit(AppState::Playing)` on each entity.

So: **anything spawned while `Playing` that belongs to the world — a unit, a corpse, a
map mesh, a tree, an overlay, a marker, a projectile — must be spawned with
`DespawnOnExit(AppState::Playing)`.** No exceptions, including entities spawned from
observers, `FixedUpdate` systems, or dev tools. Current spawn sites (keep this list in
step when adding one):

| entity | file |
|---|---|
| ground mesh, merged area layer meshes (landuse/parks/woods/grass/sand/parking + its markings/water), waterway ribbons, tree-row band | `map/spawn.rs` (through `map/surface.rs::spawn_layers`) |
| road layers — **common, spawned once with no `LodStep`** (`roads.rs::spawn_road_common_layers`): eleven ribbons (alleys/sidewalks/road medians/unpaved roads/roads/lot sidewalks + lot lines/bridge shadows/bridge curbs (`bridge_casings`)/bridges/walls — track bridges' slabs, parapets and shadows included), the level-crossing decks (`rail_crossings`), the ring islands' lawn (`ring_islands`) and their mapped grass without the rim (`ring_island_grass`), and the eight paint layers of `roads/paint.rs` (wear mask + wear, zebras, islands, lanes + axes, bridge lanes + axes), the latter tagged `(RoadLayerTag, PaintTag)` — the mixed layers take the near step's corner rounds with the common middle appended once; **step-owned, one per verge step with `LodStep`** (through the one road entry `map/roads.rs::adopt_road_build` — `spawn_map`, `rebuild_roads` and the `show_road_steps` completion; layers laid by `spawn_road_meshes`): `road_verges`, `road_verge_lawns`, `road_verge_yards`, and the ground-green paving scraps (`sidewalk_scraps`, split out of `sidewalks` by perf-journal 33) | `map/roads/build.rs` (split build `build_roads_steps`) + `map/roads/common.rs` (`RoadCommon::take_common_layers`) |
| rail layers (ballast/ties/steel, and the same three for a track on a bridge) | `map/rail.rs::spawn_rails` (same helper) |
| parked cars | `map/cars/mod.rs::rebuild_cars` (through `surface::spawn_layers`; geometry — `cars/body.rs`) |
| standing wagons | `map/wagons.rs::rebuild_wagons` (same helper) |
| industry layers (pipes + cylinder shadow/wall/top) | `map/industry.rs::rebuild_industry` (same helper) |
| tram mesh | `map/tram.rs::rebuild_tram` (same helper) |
| fence lines + their shadows (one mesh) | `map/fences.rs::rebuild_fences` (world entry + prediction drift) and `::apply_fence_rebuild` (the background step swap) — both through `surface::spawn_layers` |
| building layers (facades/roofs/shadows/extrusion) | `map/buildings/mod.rs::spawn_building_meshes` (same helper, from `rebuild_buildings` and `spawn_map`) |
| tree crowns (an entity per tree on the near zoom step, merged `tree_crowns` chunks on the far ones) + shadows | `map/trees/mesh.rs::spawn_tree_meshes` (the chunks and shadows through `surface::spawn_layers`; the crown entities through `CrownStream::spawn_next`, also batched from `::stream_tree_crowns`; build — `::mesh_trees`, geometry — `trees/crown.rs`) |
| portal (vortex quad) + portal stain | `portal.rs::spawn_portal` |
| humans (and corpses — same entity, retagged) | `human/systems/spawn.rs::spawn_population` |
| blood pool and blood spatter — two **children** of the corpse, no component of their own: despawn is recursive | `human/corpse.rs::blood_pool` / `::blood_spatter` |
| corpse chunks — one mesh per 500 m cell of baked corpses (`CorpseChunk`); fresh corpses are sprites (the row above), baked ones leave the entity list | `silhouette/bake.rs::rebuild_dirty_chunks` |
| far crowd chunks — one mesh per 250 m cell of far (`FarTag`) humans as dots (`FarCrowdChunk`); the far pawn keeps its hidden sprite entity, only the drawing moves to the chunk | `silhouette/far.rs::rebuild_far_chunks` |
| demons | `demon/systems.rs::spawn_demon` |
| demon halo — a **child** of the demon, no component of its own: despawn is recursive | `demon/look.rs::halo` |
| souls (kill sparks, despawn themselves in `FixedUpdate`) | `human/soul.rs::release_soul` |
| navmesh overlay | `ui/debug/overlays.rs::sync_navmesh_overlay` |
| conifer noise overlay | `ui/debug/overlays.rs::sync_conifer_noise_overlay` |
| road network overlay | `ui/debug/overlays.rs::sync_road_network_overlay` (through `surface::spawn_layers`; geometry — `map/roads/network_overlay.rs`) |
| rut lines overlay | `ui/debug/overlays.rs::sync_rut_overlay` (through `surface::spawn_layers`; geometry — `map/roads/ruts.rs`, lines from `roads::build_roads`) |
| OSM contours overlay | `ui/debug/overlays.rs::sync_osm_contours_overlay` (through `surface::spawn_layers`; geometry — `map/osm/contours_overlay.rs`, from the snapshot `crates/qwe_osm/src/contours.rs`) |
| polymesh overlay | `ui/navigation/overlay.rs::sync_polymesh_overlay` |
| inspector highlight layer (the selected hit under the cursor, checkbox-gated) and the pinned-highlight layers (one mesh for all pins) | `ui/inspector.rs::sync_inspector_highlight` / `::sync_pinned_highlights` (both through `surface::spawn_layers`, marker `InspectorHighlightMarker`) |
| test walker | `dev.rs::on_spawn_test_walker` |

Not world entities, and deliberately without the component: the cameras — the main one
(`camera.rs`) and the offscreen-shot camera (`dev.rs::on_offscreen_shot`, which despawns
itself a frame after the pin) — the UI panels (`ui/*`, hidden/shown via `GameUiRoot`),
the loader screen (`loading.rs`, has its own despawn on `PlayPhase::Live`), the vignette
node (`post.rs`, a UI node that lives across cities).

The rule is backed at runtime by `loading.rs::warn_leftover_world_entities`: on every
entry into `Loading` it warns about anything that still has a `Transform` and is neither a
camera nor a UI node. A `world reload: N scene entities survived Playing` line in the log
means a spawn site is missing the component — fix the site, don't silence the warning.

### Where a mass despawn may happen

**Never despawn world entities from the middle of `Update`.** Every `Update` system that
touches pawns — `human::pick_wander_targets`, `dispatch_pathfinding_requests`,
`listen_for_pathfinding_tasks` — hands the schedule a command buffer that is applied at
the end of the run. A despawn from a system or observer in the same schedule kills the
entities those buffers name, and the buffer then panics with `Entity despawned`.

The two existing mass despawns are both outside `Update` by design: the city switch runs
in `StateTransition` (`DespawnOnExit`), and restart on R triggers from `PreUpdate` after
`InputSystems` (`restart.rs`). The `WorldStarted` resets ride the same two slots — the far
crowd's and the baked corpse field's observers despawn their chunk entities from the same
commands the event itself arrives in (`silhouette/far.rs`, `silhouette/bake.rs`; a restart
passes no `Loading`, so `DespawnOnExit` cannot clear them). `escape` despawns a single
human inside `FixedUpdate`, where the chained stage sets give it a sync point. A new
despawn site belongs in one of those slots — silencing the command errors instead only
hides the ordering mistake.

## Bevy Time Types

`Res<Time>` is a context-sensitive alias — use it for **delta accumulation and timers** in any schedule:
- In `Update` → resolves to `Time<Virtual>` (virtual/scaled delta)
- In `FixedUpdate` → resolves to `Time<Fixed>` (per-step virtual delta)

**Never use `Res<Time<Virtual>>.delta_secs()` for timer accumulation inside `FixedUpdate`.** `Time<Virtual>` is updated once per frame; when FixedUpdate runs multiple times per frame (at high time_scale), each run gets the full frame delta, causing timers to advance `time_scale`× too fast.

Use `Res<Time<Virtual>>` when you need **`elapsed_secs()`** — the current total virtual time.

Use `Res<Time<Real>>` only for things that must ignore pause and time_scale.
