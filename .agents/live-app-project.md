# live-app: QWE specifics

Companion to the shared `live-app` skill (`.agents/skills/live-app/SKILL.md`), which
covers the mechanics of BRP and the `brp` CLI. This file is the inventory of *this* app:
what is registered, what actually drives time, how the world reloads. `.agents/live-app.json`
next to it configures `brp shot` / `brp speed` / `brp raise`.

Shorthand below: `b=.agents/skills/live-app/scripts/brp`.

## Launch: port 15704, always

Launched in the background, in the harness's form. The app's log — **the launch log**
(`$f` below) — is ZCode's task output file, or the file pi's detached launch was
redirected to:

```
# ZCode — a Bash call with run_in_background: true:
caffeinate -i env BRP_PORT=15704 cargo run 2>&1
# pi — no background-run option: detached from an ordinary Bash call, then poll the log:
nohup caffeinate -i env BRP_PORT=15704 cargo run > /tmp/qwe-15704.log 2>&1 &
```

**`caffeinate -i` — обязательная обёртка, не украшение** (найдено охотой 11.2026): процесс,
запущенный из агентского шелла, наследует фоновый QoS, и macOS App Nap троттлит его —
`ps -M` показывает класс `4T` на всех потоках, а мир ловит «монотики» 20–90+ мс на ровном
месте (типично по 1–3 тика, пачками раз в десятки секунд). Сprites под caffeinate такие
спайки исчезают: тик 64 человек — стабильные 0.23 мс, полная популяция — 0.93 мс на
спокойном мире. Симптом-чек: `ps -M -p <pid> | head` — колонка STAT с `4T` вместо `4U`.
Без caffeinate **все** замеры тиков и кадров недостоверны.

`taskpolicy -c <clamp>` не годится: его словарь клампов не содержит нужного класса.

The user keeps his own qwe open on the default 15702 most of the time, and a
second app on the same port does not fail loudly — it just makes every `brp` call
answer from *his* window (`main.rs::brp_port` reads `BRP_PORT`, default 15702).

**15703 is not an app port any more — it is every qwe's render world.** Since
Bevy 0.20 `RemoteHttpPlugin` starts a *second* BRP server, for the render
sub-app, on the engine's fixed `DEFAULT_RENDER_PORT` 15703 (`with_port` does not
touch it and 0.20.1 has no setter). So every running qwe — the user's on 15702
included — also listens on 15703 (`lsof -iTCP:15703` shows the same pid), and the
world behind it has no game in it: `rpc.discover` and `types` answer as if the
app were fine, while `Human`, `SimSpeed`, `LayerProbe` are all "not registered"
(2026-11-29: a session read that as a missing registration and went offline for
a `probe` the user's running app could have answered). `brp alive` / `wait` now
die on that port with a line saying so — the main world has no `RenderGraph`
schedule, the render one does.

`.agents/live-app.json` points the client at 15704, and the port is in the window
title (`qwe :15704`) so the two windows are told apart on screen.

If 15704 is taken too — a parallel agent session in the same repo — the launch
panics on the first lines of the launch log instead of running BRP-less:

```
BRP port 15704 is busy (Address already in use) — another qwe already holds it;
pick a free BRP_PORT
```

Then launch on 15705 and prefix every client call with the same port, because the
config still points at 15704: `BRP_PORT=15705 $b count Human`. A busy *default*
port only warns and disables BRP (`qwe (no brp)` in the title) — a second window
started by hand still runs.

**The parallel session is often the previous you.** A session continued after a
compaction gets a new id, and the app the previous context launched is very much
alive and holding 15704 — in ZCode its background task belongs to the old id, so
`TaskStop` answers `Task … is not running` or `No task found with ID` — so the
relaunch panics with the lines above. Stop it the way the app can hear: `$b quit`,
then `pgrep -f 'target/debug/qwe'` to confirm nothing is left. Same at the end of a
session: the harness's task list is not the inventory of running apps, `$b procs` is.

```bash
$b alive     # alive: qwe 0.1.0 on http://127.0.0.1:15704/ (pid 40321) — pid must be your launch's
$b procs     # both copies, with their ports and start times
```

**A refused connection is an instruction to launch, not to go offline.** When the
question is about a specific place on the map — a screenshot the user sent, a
suspicious frame — and no app answers on either port, do not fall back to reading
code and sampling screenshot pixels by hand: launch your own copy on 15704 (the
command above; a minute on a warm `target/`), `brp cam x y` to bring it to the
place, `brp probe` for the layers and features there, `brp shot` to compare against
the screenshot. One session met `ConnectionRefusedError` on both ports, declared it
would answer "from the code and the screenshot", and then spent the better part of
an hour hand-building the layer map `brp probe` answers in one call. The offline
path (`examples/audit/pocket_probe.rs` and the other audit examples) covers the
*parse algorithm itself* and the drawn **road** layers under a point (`osm-map`:
the drawn-geometry arbiter for when BRP is not an option) — the full layer answer,
every layer of the map at once, is the live app's.

Never `pkill -f target/debug/qwe` and never `brp quit` on 15702 — that kills the
user's session. Stop your own instance: in ZCode, `TaskStop` on the task that launched
it; in pi, `$b quit` on your own port, or `kill` of the pid `$b alive` prints.

`brp quit` is **not** a real exit path: it writes `AppExit` from `RemoteLast`, i.e. after
`Last`, so anything the app does on exit (`camera::save_camera_view_on_exit`) never runs.
To test a real quit, send the message the ✕ button sends, or the Esc key:

```bash
w=$($b window | grep -oE 'entity=[0-9]+' | cut -d= -f2)
$b msg WindowCloseRequested "{\"window\":$w}"
$b raise; $b msg KeyboardInput "{\"key_code\":\"Escape\",\"logical_key\":\"Escape\",\"state\":\"Pressed\",\"text\":null,\"repeat\":false,\"window\":$w}"
```

### Launch flags — environment, read once at launch (`src/flags.rs`)

The app reads its launch flags from the environment through one table, `src/flags.rs`:
every variable the game reads at launch is a row of it — the readers in `dev.rs`,
`main.rs`, `sim_time.rs`, `frame_phases.rs`, `ui/brp.rs` and the polymesh all go through
the table — and a test holds this list equal to the table: a flag missing here fails it,
and so does a name here that is not a row. **One refusal policy:** a value that does not
read as what its flag needs — `QWE_PERF_POP=2O000`, `QWE_PERF_FRAME_SPIKES=nan`,
`QWE_POLYMESH_CHUNK_M=0` — fails the launch with the flag's name and the value itself
(`QWE_PERF_POP is not a whole number: "2O000"`), before any plugin is built. An absent
flag is not a refusal: the feature runs as without it. A switch takes any value — `=1`,
`=true`, empty alike.

For a frame-time measurement launch with any of these in front of `cargo run`; without
them the app is unchanged:

- `BRP_PORT=<port>` — the remote protocol port (Launch, above): the agent's launch line
  sets it, so its instance does not fight the user's window for the default one. The same
  flag marks the window as agent-launched — the red badge in the corner. A port that is
  not a number, or a set port that is busy, fails the launch;
- `QWE_AGENT=1` — a demo gallery (`examples/demos/*`) has no port, so the launch line
  of a demo an agent runs sets this instead: `QWE_AGENT=1 cargo run --example roof_gallery`
  gets the same red badge through `ui::AgentBadgePlugin`. The game itself needs only
  `BRP_PORT`;
- `QWE_PERF_NOVSYNC=1` — `AutoNoVsync` (`dev.rs::perf_present_mode`). **Measured broken on
  this macOS (25.5, M1 Max, Metal, Bevy 0.20.1): wgpu has no uncapped present on Metal, so
  AutoNoVsync falls back to Fifo and `frame_time` stays pinned at ~16.7 ms — live or paused,
  every zoom (perf journal 35; the pause × near-zoom probe is the proof). The diagnostics
  fps is the display clock, not a cost signal; only the spike detector (`Time<Real>`)
  remains valid;**
- `QWE_PERF_NOAPPNAP=1` — an `NSProcessInfo` `userInitiated` activity (`dev.rs`), the
  in-app sibling of the `caffeinate -i` wrapper. **Mandatory in the launch line for
  measurement series, not an option** (chain run №19, 2026-11-20): a series launched
  without it degraded into App Nap mid-run — `ps -M` showed every thread `T`, and
  loads came out 2.4–2.7× slower from the third or fourth load on. The tell: ALL load
  steps jumping at once between adjacent loads of one series (a real regression moves
  one step); four measurements had to be thrown away;
- `QWE_PERF_WINDOW=WxH` — the logical window size (default 1920 × 1080), to compare the
  same frame across runs;
- `QWE_PERF_POP=<n>` — `n` humans instead of the stock population;
- `QWE_PERF_RENDER_DIAG=1` — `RenderDiagnosticsPlugin`: CPU time of every render pass
  (`render/<pass>/elapsed_cpu`) in the diagnostics log. Nearly empty on Bevy 0.20
  (only the sparse-buffer pass records) — for a real frame cut use the toggle below;
- `QWE_PERF_PHASE_SPIKES=<ms>` — every frame longer than the threshold logs three
  `frame_phases` lines: main-schedule segment walls (`pre`/`trans` — the world-entry
  spawn flush — /`fixed`/`update`/`post`/`inter` — the inter-frame extract+events wall),
  sprite-material pipeline brackets (`sprite scans`), and render-schedule phase walls
  (`render phases` — apply/alloc/meshprep/prepare/queue/sort/prepare/render). Perf
  journal 23: the warmup-storm "render spike" is the main-thread chain seen through
  the render clock — these lines are what dissects it;
- `QWE_PERF_FRAME_SPIKES=<ms>` — every frame longer than the threshold logs
  `frame spike: 43.2 ms (zoom 1.83, frame N)` (`Time<Real>`, so it works paused): the
  per-frame jerk detector the one-second `frame_time` averages hide. The zoom in the
  line ties the spike to the zoom-LOD threshold the wheel crossed that frame. The same
  threshold drives the **tick spike** (`sim_time.rs`): a fixed step past it logs
  `tick spike: … for N ticks` with the world context (humans/fleeing/wandering/moving/
  chasing/requests filed this tick) and two dissection lines — `tick spike dissect`
  (the last value of every `sim/*_ms`, minus the ones with no measurement — a system its
  gate skipped on that tick, the near `flee`/`escape` on an empty near tier or the
  spawner/horde on a tick outside `PlayPhase::Live`, has no part —
  plus `rest`, what no system's `Instant` covers:
  command flushes, sync points) and `tick spike segments` (the wall time of the chain
  slices between the boundary probes `head` and one per stage, named by
  `TickStage::probe_name` (`guard/tick/answers/spawner/demon_grid/demon_behavior/
  human_behavior/move/separation/dispatch`));
- `QWE_PERF_GPU_CUT=1` — the GPU frame cut (`gpu_cut.rs`): wgpu timestamp queries at the
  boundaries of the Core2d segments, a `gpu cut:` line once a second (the mean of the
  segments, with the zoom for matching). Asks the device for `TIMESTAMP_QUERY`, so it
  goes into the render plugin settings too (`dev.rs::render_plugin`);
- `QWE_PERF_GPU_SPIKES=<ms>` — with the cut on: a frame above the threshold logs a
  per-frame `gpu spike:` line;
- `QWE_POLYMESH_CHUNK_M=<m>` — the polymesh chunk side for offline runs
  (`polymesh::chunk_grid`); larger than the map gives the flat single layer, which is how
  "the hierarchy's fault" is told from "the geometry's fault". Without the flag —
  `POLYMESH_CHUNK_TARGET_METERS` (400 m); a positive side below 1 m is raised to 1 m.

Diagnostics that always exist (perf-journal 15): the per-system tick cut
`sim/{acquire,spawner,horde,panic,flee,far,escape,chase,souls,move,separation}_ms`
— the one registry behind everything spike-related (`diagnostics.rs::SPIKE_PARTS`:
registration, the `tick spike dissect` line, this list; `separation` is measured
per run, not per tick — it is gated to once per frame), the regulator's totals
`sim/{tick,wait,wait_peak}_ms` (`SimLoad`), and the `archetype census: N total` INFO line
every 5 s tracks the archetype-space churn — behaviour waves fill the space with new
component combinations, and the fill-up phase is what makes a fresh world's first
minutes expensive (perf journal 15; frozen census = calm world).
`sim/far_ms` is the camera-LOD far slices' cost (plan ×10 Phase 2): one of the eight
slice systems runs per tick, so the number is the price of an eighth of the
population stepping `dt = 8 ticks` at once. `count FarTag` next to
it says how big that eighth is.

## Ready markers in the log

`brp wait` only proves the port answers — the map is still loading at that point. The
log goes through, in order:

```
Overpass: …                                    # only on a cold cache: HTTP download
osm map: 7475 buildings (…), 17 water, …       # parsing done
navmesh: filled in …                           # navtiles rasterised
navmesh: pruned 18391 unreachable … in …       # prune pass
warmup: pawns on screen routed in 1.23s        # <- Playing/Live: the world is running
```

`warmup: pawns on screen routed` (or `warmup timed out`) is the ready line — before it the
simulation is deliberately paused behind the loader screen. `.agents/live-app.json` carries
that regex as `ready.pattern`, so one blocking call does the whole wait (port, then marker,
with a fail-fast on compile errors and panics):

```bash
$b ready $f            # after a launch or a city switch
$b smoke $f            # ready + resume/speed 10 + count Human/Demon/CorpseTag/Portal + shot
```

## Time: `SimSpeed`, not `Time<Virtual>`

`sim_time/regulator.rs::throttle_speed_to_frame_budget` writes `Time<Virtual>::set_relative_speed`
every frame from `SimSpeed.effective`, so a direct `Time<Virtual>` write survives one
frame. `brp speed N` is wired through `.agents/live-app.json` to `SimSpeed.requested` and
prints the resource back:

```bash
$b speed 15
# ok: SimSpeed.requested = 15
# {"actual": 7.41, "affordable": 8.4, "effective": 8.39, "requested": 15.0}
```

Five numbers, all meaningful: `requested` is the ask, `pipeline` is the ceiling on
«tick + peak wait per tick» (integral, sized to the **peak** wait; in a live run the wait
is separation — the pathfinding pool blocks only in the deterministic branch), `affordable`
is what the governor computed the machine can carry (already min-ed with `pipeline`),
`effective` is its command,
`actual` is measured virtual-over-real. **Budget simulated time by `actual`**: 20 s of
wall clock at `actual=7` is ~140 s of simulation, not 300. `brp time` shows the
`Time<Virtual>` side of the same thing.

When `effective` sits well below `requested`, the reason is on the panel's third line
(`tick 1.20 + 3.50 ms wait (pk 8.10)`) and in the `sim/tick_ms` / `sim/wait_ms` /
`sim/wait_peak_ms` diagnostics: CPU cost bounds it as
`1000 × SIM_FRAME_SHARE / (64 × tick_ms)`, the peak wait drives `pipeline` down.
`TickDebt` (`brp res get TickDebt`) shows the frame-budget guard: `deferred` is the total
virtual seconds ever pushed to later frames; if it grows during a run, bursts are being
smoothed instead of stretching frames.

`brp pause` / `resume` still work directly (the governor only writes speed).

The steady-state `sim/*_ms` values are **not a resource** — they print once a second
into the launch log's diagnostics block (`grep 'sim/' $f`; a system its gate skips prints
no row while it is skipped — on an empty near tier there are no `sim/flee_ms`/`sim/escape_ms`
rows at all), and a tick past the spike
threshold dissects every segment in place (`tick spike dissect` / `tick spike segments`
lines). `res get SimLoad` is the tick total at any moment, no log needed.

## Memory

BRP sees entity counts, not process memory — memory is read from the OS, and the
protocol is what makes the number mean anything:

```bash
$b pause                                  # right after the ready marker
sleep 6                                   # GPU keeps uploading meshes seconds after Live
vmmap --summary $($b alive | grep -oE 'pid [0-9]+' | cut -d' ' -f2) | grep 'Physical footprint'
```

- **dirty footprint, not RSS**: `ps` RSS counts pages the allocator has `MADV_FREE`d
  and can hand back — the gap ran to 1.4 G on Paris. `vmmap --summary`'s
  `Physical footprint` is what the kernel actually charges;
- **pause + stabilize 5–6 s first**: the seconds after `Live` keep uploading meshes
  (+1.3–1.6 G in bursts), and an unpaused sample swings ±1.4 G between identical
  loads — the "low" outliers of a series are undersamples, not effects;
- reference points: Tula ~1.8–1.9 G, Paris 2.2–2.3 G dirty.

## Screenshots

```bash
$b cam 3284 2969        # frame the portal first (`TULA_PORTAL_POS`, city.rs)
$b shot                 # raise window, trigger TakeScreenshotEvent, wait for the png
$b shot /tmp/frame.png  # same capture written exactly there — the path travels
                        #   inside the event (`path_field` in live-app.json), so the
                        #   app's working directory does not matter
```

`TakeScreenshotEvent` (also F12) is in `dev.rs`; the file is `screenshot.png` in the repo
root, overwritten every time, plus a `screenshot.small.png` copy downscaled to 1568 px —
**Read the small one**; the 3840×2160 original is only for `magick -crop` zoom-ins. The
window **must be visible** — `shot` raises it, but a full-screen editor over it still
wins; a black png means exactly that, not a broken renderer.

### Where a screenshot was taken — read the HUD, not the live camera

The **point inspector panel** (top-right, directly under the telemetry; the author's
requests call it **cursor ui**) begins with the
**camera line** `0.110/2374/2703 2510/2880`: `zoom/x/y` of the camera — metres per logical
pixel, then the frame centre in map metres — and, after a space, the map point under the
cursor (`-/-` when the cursor is outside the window **or over any UI panel**). It exists so a screenshot carries its
own position (`ui/inspector.rs::update_camera_text`; the line moved here from the telemetry,
which keeps only clock and pathfinding).

**For a screenshot the user pasted, this line is the answer, and `brp cam` is not.** The
live camera is where the user is looking *now*; by the time the question is typed it has
usually moved on — a past session searched OSM around the live camera, almost two
kilometres from the house in the picture, and had to be told to read the HUD. So:

```bash
tools/shot_coords <png>                  # OCR the camera line → centre, cursor, what the image covers in metres
tools/shot_coords <png> 812 430          # + an image pixel (the broken corner, the car) in metres
tools/osm_near 2374 2703 40              # the OSM features there, nearest first (see osm-map)
```

The png path of a pasted image is in the conversation (`[Image: source: …/image-cache/…]`).
**The user's screenshots are not taken by the game** — they are screen regions grabbed with
a macOS utility: cropped anywhere, often without the window centre in them, saved at 1× or
2×. `shot_coords` is built for exactly that and needs only the telemetry panel somewhere in
the picture. The panel is the ruler: its monospace columns give image px per logical px,
and its fixed spot at the window's top-right corner gives where the camera centre falls in
the image (it may be outside the crop, a negative pixel — that is fine). Pixels are pixels
of the png it was given; `brp shot` captures and their `.small.png` work the same way.

What the image cannot carry is the window's logical size: the script asks a running app
(`brp window` on 15702, then 15704) and else assumes 1920×1080 — say `--window WxH` when the
user's window is a different size, since the centre is placed half a window from the panel.
The cursor coordinate is exact and needs none of that; when the user pointed at the thing,
it is the best anchor. The zoom is printed to 3 decimals, so pixel → metre carries up to
±1 % at the closest zoom (0.05); screenshots from before that change have 2 decimals and
±10 % — the script reports which. No panel in the picture (`no zoom/x/y word
found`) — there is nothing to read; ask for a shot with the top-right panel in it rather
than falling back to `brp cam`.

### The offscreen shot — when the window cannot be seen

```bash
$b event OffscreenShotEvent '{}'                                   # 1568×980 from where the camera is
$b event OffscreenShotEvent '{"at":[2300,1900],"zoom":0.4,"path":"gsk.png"}'
```

`OffscreenShotEvent` (`dev.rs`) renders the frame into an **offscreen texture** with a
camera of its own and writes the png without the window server being involved at all. That
is the difference that matters: a **locked screen, a sleeping display or another window on
top all make `brp shot` return solid black**, and there is no way to tell that from a
rendering bug. This one keeps working — check `magick identify -format "%[fx:mean]"`, a
real frame is around 0.2–0.4.

Every field is optional: `at` (map metres) and `zoom` (metres per frame pixel) default to
the user camera's, `size` to 1568 × 980 (long edge exactly at the downscale threshold, so
the file reaches you unsquashed), `path` to `offscreen.png`. The camera carries the real
camera's HDR and bloom, so the picture is what the window would show **minus everything
drawn as UI** — on purpose: this is a picture of the map, not of the app. UI renders to the
default UI camera, which targets the window, while this one targets a texture. That is the
panels, and it is also the **vignette** (`post.rs` draws it as a UI node), so the corners of
the png are lighter than the corners of the window — not a broken vignette. It is captured on frame `WARMUP_FRAMES` (6) and despawns a
frame after that, not at the capture: the camera is what draws into the shot's texture, so
it has to outlive the request.

**A `zoom` that differs moves the user camera's zoom for the duration of the shot**, and
that is deliberate: the zoom-LOD layers pick their step from `Single<&PanCamera>`, i.e.
from the user camera. The rails and the road verge steps hold **every** step's meshes
at once and a crossing only flips visibility (`zoom::show_lod_layers`), but parked cars
and tram still **rebuild** on a crossing and roof clutter flips a shader uniform
(`buildings::material::show_roof_clutter`) — without the sync a far shot
showed rail ties that are not drawn at that scale and hid the cars that are. The zoom is
restored when the shot's camera despawns, and `WARMUP_FRAMES` is 6 rather than 2
precisely to give the rebuilding layers the frames to rebuild.

The file is written asynchronously like every screenshot, and — unlike `brp shot` — nothing
here waits for it. **Wait on the reader, not on the path.** `until [ -f x ]` returns the
moment the file is created, which is before it holds a whole png: `ls` finds it and `magick
identify` answers `improper image header`, a line that reads exactly like a broken renderer.

```bash
rm -f gsk.png                                  # a stale png would pass the test below
$b event OffscreenShotEvent '{"path":"gsk.png"}'
until magick identify gsk.png >/dev/null 2>&1; do sleep 0.2; done
```

The loop body sleeps: `do :; done` spins a core, and this machine is usually compiling.

**`brp shot-at` wraps the whole ritual** — stale file removed, event sent with
`at`/`zoom`/`path`, the file waited on until it settles, the `.small.png` copy written:

```bash
$b shot-at 2300 1900 0.4 gsk.png      # zoom is metres per frame pixel
$b shot-at 3827 4093 0.05 n9.png --scale 2   # same frame, twice the pixels
```

Use it instead of retyping the three lines; the manual form above is what it does and what
to fall back to when the wrapper's assumptions are in the way.

## Live shot or the batch gallery — which road to a frame

Two ways exist to get a png of the map, and picking the wrong one is how a session burns
an hour on relaunches:

- **The live app** (`BRP_PORT=15704 cargo run`, then `cam` / `shot-at` / `probe` /
  `hide`) — the world loads in ~2 s, every frame is a second, and hiding layers or probing
  points costs one call. **This is the default** for looking at anything, and the only way
  to ask the world questions (counts, telemetry, layers).
- **The roads gallery batch** (`ROADS_SHOT`/`ROADS_AT` … `cargo run --example roads`) —
  a fresh process per run: cargo check + link + window + cache read + crop + parse + mesh
  ≈ **100 s measured**, and a change of any parameter (a coordinate, `SCALE`) is a full
  relaunch. It exists for frames the live app cannot give: the gallery's own sample
  framing, its captions, `ROADS_RAW`/`ROADS_CONTOURS` overlays — and for before/after
  pairs of a fix, where **`ROADS_SHOTS=<manifest.json>` shoots the whole list in one
  run** (`[{"path":"n9_before.png","at":[3827,4093],"half":20,"scale":2}, …]` — a few
  seconds per extra frame, not 100).

Rule of thumb: one frame → live; N frames of the same windows → one `ROADS_SHOTS` run;
something only the gallery draws → the gallery. **Frames across revisions** (a review
round's before/after pairs, "было" at each fix commit's parent) →
`tools/gallery_batch <tasks-file>`: lines of `rev|city|env|manifest`, its own seeded
worktree per AGENTS.md, one gallery run per line, `tools/gallery_crop` over every frame
afterwards (the 1820×1820+866+36 sample-window crop the review pages use). The full
gallery environment reference lives in the osm-map skill (`references/roads-gallery.md`,
"The junction gallery").

## Camera

- `brp cam <x> <y>` moves the camera and sticks — coordinates are map metres, the map is
  `MAP_SIZE = 7600 × 5700` with the origin at the bottom-left corner. It was 5600 × 3700
  until the map was pushed out by a kilometre on every side, so **any `cam x y` written
  down before that points a kilometre south-west of what it meant** — add 1000 to both.
- **The `zoom` argument does not stick.** `PanCamera` (upstream `bevy_camera_controller`)
  re-applies its own `zoom_factor` to the transform scale every frame, and it derives
  `Component` without `Reflect` — so it is invisible to BRP and cannot be written. To
  actually zoom, feed the wheel and let `zoom_to_cursor` do it:

```bash
w=$($b window | grep -oE 'entity=[0-9]+' | cut -d= -f2)
$b hover 640 360 >/dev/null                     # zoom is cursor-anchored
$b msg MouseWheel "{\"unit\":\"Line\",\"x\":0.0,\"y\":-3.0,\"window\":$w,\"phase\":\"Moved\"}"
$b cam                                          # read the resulting zoom back
```

  Negative `y` zooms out. Range is clamped to `0.05 … 4.5`.

- **`hover` / `click` steer a virtual cursor and never move the real mouse.**
  The position lands in the `VirtualCursor` resource (`src/dev.rs`, written over
  `world.insert_resources`), which `zoom_to_cursor`, `drag_pan` and the point
  inspector read ahead of `Window::cursor_position()`; picking and `ButtonInput`
  get the two message channels (the channel note in the `brp` script explains
  the split). The position is sticky — it holds until the next `hover`, so a
  `MouseWheel` message after it anchors to it. `$b hover off` hands the cursor
  back to the real mouse. Writing `Window.physical_cursor_position` by hand (the
  pre-`VirtualCursor` way) makes `bevy_winit` warp the **real** cursor to the
  same spot — don't.

- **`key` presses a virtual key and never touches the real keyboard.** The
  key name (a bevy `KeyCode` variant: `Backslash`, `BracketRight`, `F12`) lands
  in the `VirtualKey` resource (`src/dev.rs`, written over
  `world.insert_resources`); `apply_virtual_key` converts it to a press+release
  on `ButtonInput<KeyCode>` in `PreUpdate`, so hotkeys (`]`/`[` selection
  cycling, `\` pin, F12) read the standard `just_pressed` path. Consumed on
  use — one resource write is one keypress; press again with another write.
  Key names are `KeyCode` variants — `KeyR`, not `r` (the error prints the list).
  One hotkey is read in `PreUpdate`, beside the injector — R (`restart.rs::trigger_restart`):
  today `key KeyR` prints `consumed` and restarts nothing — the reader runs before
  the injector; use `brp event RestartEvent`.

- Portal hint for Tula is `3284, 2969`; other cities put it at the map centre
  (`3800, 2850`) unless `city.rs` says otherwise.

## Registered types

Components / tags — `Human`, `Demon`, `Portal`, `Movable`, `SimPosition`,
`PreviousSimPosition`, `CorpseTag`, `TestWalker`, `PathfindingRequest`, `ChaseTarget`,
`ChaseRepath`, `FleeRepath`, `DevourUntil`, `WanderHeading`, `WanderPause`,
`MovableStateMovingTag`, `HumanWanderTag`, `HumanFirstWanderTag`, `HumanFleeTag`,
`PanicRecoil`, `Pace`, `Attire`, `DemonWanderTag`, `DemonChaseTag`, `DemonLungeTag`,
`DemonDevourTag`, `DemonHalo` (one per demon, a child entity), `BloodPool` (one per
corpse, a child entity), `Silhouette`, `SoulMote`
(kill sparks, alive ~1.4 sim-seconds each), `PawnId`, `WanderIndex`, `NeedsWanderTarget`,
`RequestedAt`, `RetireAt`, `FarTag` (the camera LOD's far tier — `count FarTag` is the
far share of the population; the slice markers `FarSlice<N>` and `DemonSlice<S>` are not
reflectable),
`LodDwell` (the demote dwell, `u8`), `CorpseChunk` (a baked corpse chunk — the 500 m
cells of the corpse field; `count CorpseChunk` is how many pieces of baked corpses the
world carries, `CorpseTag` counts only the fresh, sprite ones), `FarCrowdChunk` (the far
crowd's 250 m dot-mesh cells — the far-LOD counterpart of `CorpseChunk`; `count
FarCrowdChunk` is how many pieces the far crowd is drawn in), `WarpOrigin` (where
a demon wanders away from — the portal, for every demon; `get` on a demon entity prints it).

Resources — `City`, `SimSpeed`, `SimLoad` (the regulator's tick/wait totals;
`res get SimLoad` is the tick total at any moment), `TickDebt` (the frame-budget
guard — a growing `deferred` means bursts are being smoothed), `TickSpikeThreshold`
(the tick-spike dissection trigger, writable over BRP),
`Telemetry`, `Census` (the per-frame state
counters — `res get Census` answers what a handful of `count` calls used to
assemble; the `wave` field is the horde's waves-so-far count), `PopulationSize`,
`PendingPopulation` (the batched spawn's queue:
`count`/`cursor` of the settlement, only while it runs — the resource is removed
once the population has settled), `BakeQueue` (a resource — the entity queue of
settled bodies waiting for the baker, `res get BakeQueue` prints it; at the city
zoom it drains the same frame it fills, thanks to the instant blood spread),
`VirtualCursor` (the agent's
virtual cursor, written by `brp hover` / `click`), `VirtualKey` (the agent's
virtual keypress, written by `brp key`), `PortalPos`, `PathfindingAlgorithm`,
`DemonStyle`, `DemonSpawner`, `HordeStyle` (the horde waves' settings group) +
`HordeSchedule` (run state: `next_wave_tick`, `wave_index`, the pending release
queue `release` — the wave's progress over BRP; a write to it
by hand would hand out uncommitted spawns, treat it read-only), `HumanStyle`,
`SeparationStyle`,
`BuildingHeightMode`, `TreeStyle` (its `.shape` field is the `TreeShape` enum — the
type is registered for the `res set TreeStyle .shape` deserialization but is not itself
a resource), `TreeRowStyle`, `ConiferNoiseStyle`,
`RoadStyle`, `RoadShapeKnobs` / `RoadShapeOnMap` (a write to `RoadShapeKnobs` reaches the map
through `RoadShapeOnMap` after 0.35 s of quiet — `settle_road_shape`; `.lane_width`
reloads the world), `RoadPaintStyle` (uniforms — nothing rebuilds), `CarStyle`,
`TramStyle`, `IndustryStyle`, `SurfaceStyle`,
`DrawMovePaths`, `DebugGrid`, `DebugNavmesh`, `DebugDoors`, `DebugRoadNetwork`, `PolymeshDebug`,
`NavtileBase`, `CameraPositionMode`, `SavedCameraView`, `InspectorHighlight` (the point
inspector's highlight checkbox — on by default, persisted in the game like every
settings group),
`WorldSeed`, `Determinism`, `SimTick`, `RestartPending`, `LayerProbe` (the last layer-probe
report, written by `ProbeLayersEvent` — both `dev.rs`, driven by `brp probe`); the map's
layer entities are found by the `MapLayer` marker (`brp layers`, also `dev.rs`'s probe).

No PRNG state is stored anywhere to look at: a pawn carries `PawnId`, `Species` +
`WanderIndex` (all registered), and its stream is re-derived from those plus
`WorldSeed` at every decision.

Writing `WorldSeed` or `Determinism` over BRP restarts the world — the same path
the panel uses (`RestartPending`, consumed in `PreUpdate`).

Events — `TakeScreenshotEvent`, `OffscreenShotEvent`, `SpawnTestWalkerEvent` (dropped
outside `Playing`, like `RestartEvent`), `RestartEvent`, `ProbeLayersEvent` (the
`brp probe` driver).

Anything not in this list is invisible to `get` / `res get` until it gets
`#[derive(Reflect)]` + `#[reflect(Component)]`/`#[reflect(Resource)]` + `register_type`.
A name in this list that *is* registered but is not currently in the world
(`PendingPopulation` after the settlement) errors the read — that is the
"removed once settled" contract, not a broken registration. And a `count` on a
*resource* name answers 1 whenever the resource is present — Bevy 0.20 matches
resources as query entities — so `count BakeQueue` is a presence check, not a
queue length; read the queue itself with `res get`.

## Everyday queries

```bash
$b count Human Demon CorpseTag              # the workhorse
$b speed 30; $b delta 30 Telemetry Human CorpseTag DemonChaseTag
                                            # "does it grow/drain/leak" in 30s flat
$b run 300 --pause                          # 300 sim-secs, ≤60s wall, freeze after
$b res get Telemetry                        # {"escaped": 0, "killed": 220, "baked": 198}
$b count CorpseChunk CorpseTag              # baked chunks vs fresh corpses (plan ×10 Phase 3)
$b res get SimTick                          # a newtype prints its inner value bare: 1449
$b texts pathfinding                        # "pathfinding: 259 in flight, 19268 queued, 0.16 ms avg\nanswers:   31.0/frame,   1.4% failed\nentities: 23272"
$b with Portal --ids
$b count HumanFleeTag DemonChaseTag DemonDevourTag MovableStateMovingTag   # moving tag = near walkers only (№109); far walkers — `res get FarWalking`, both together — `Census.moving`; HumanFleeTag = near fleers only (№129), both tiers — `count FleeRepath` (= `Census.fleeing`)
```

The telemetry invariant is worth checking after any behaviour change —
`killed + escaped + alive == population`, the population read live from
`res get PopulationSize` (CONTEXT.md; `QWE_PERF_POP` and the replay yard run
other sizes than the stock `HUMAN_COUNT`). **Pause first** (`$b pause`): at
high sim speed the two BRP reads land in different ticks and the sum looks broken when it
isn't.

The `texts pathfinding` overlay is the cheapest perf read there is — in-flight and queued
requests plus the average search time, already computed by the app.

## Toggles and modes

```bash
$b res set DebugDoors .0 true         # tuple structs: field .0
$b res set DebugGrid .0 true
$b res set DebugRoadNetwork .0 true   # оверлей сети улиц: строка `Road network` вкладки Debug
$b res set DebugNavmesh .0 true       # grid overlay: the `Show` row under Algo: Navmesh
$b res set PolymeshDebug .enabled true            # Algo: Navmesh (false) ⇄ Polymesh (true)
$b res set PolymeshDebug .show false              # polymesh overlay off, routing untouched
$b res set DrawMovePaths .0 true
$b res set BuildingHeightMode . '"Shadows"'      # whole resource: path `.`
$b res set TreeStyle .shape '"Conifer"'
$b res set TreeStyle .woods false                 # источники деревьев: лес
$b res set TreeStyle .standalone false            # …одиночные natural=tree
$b res set TreeRowStyle .enabled false            # …аллеи (панель Tree rows)
$b res set PathfindingAlgorithm . '"Hpa"'
$b res set RoadStyle .sidewalks false             # тротуары / разметка улиц
$b res set RoadStyle .markings false
$b res set RoadShapeKnobs .taper 20               # форма дорог (5..20): до карты доезжает через RoadShapeOnMap
$b res set RoadPaintStyle .paint 0.5              # краска 0..1 — юниформ, без пересборки
$b res set CarStyle .visible false                # слой припаркованных машин
$b res set CarStyle .occupancy 1.0                # …и доля занятых мест, 0..1
$b res set IndustryStyle .visible true            # промзона: цилиндры и теплотрассы (по умолчанию off)
$b res set SurfaceStyle .texture 0.0              # фактура поверхностей: 0 — плоские заливки
```

### Which layer draws a glitch — `layers` / `probe` / `hide`

A visual glitch (a jagged edge, a wrong colour) is identified in three moves, each one
`brp` call. Every layer the map spawns carries the `MapLayer` marker (`surface.rs`), which
is what makes the first two possible without dumping entities:

```bash
$b probe 3827 4093          # what covers the point: layers top-first, with z,
                            #   covering triangles and the nearest vertices
$b layers road              # the id table: name, entity, z (top of the stack first)
$b hide road_paint_lanes    # elimination: exact name, or every substring match
$b shot-at 3827 4093 0.05   # reshoot the same framing, compare crops
```

`probe` is the first call to make: it answers "which layers are over this pixel and at what
z" in one request (`ProbeLayersEvent` → the `LayerProbe` resource, `dev.rs`), replacing the
hour-long pixel arithmetic a hunt used to spend before this existed. The report ends with
the **`features at the point (semantic index)`** section — what `MapData` puts at the point
(`road residential 8.0 m, sidewalks`, `building apartments, 12 m`, `tree`, `waterway
stream 2.5 m`, `parking lot kerbside`…), top layer first: the answer to "what *is* this",
not just which mesh draws it. The section carries the model's answer in full now: a band
the road drew itself is a hit of its own — `sidewalk (auto, tagged)` / `sidewalk (auto,
inferred)` for the two reasons the parse puts a sidewalk there — and every hit
that came out of the extract ends with its OSM id, `#179102449`: `tools/osm_near --id
179102449` prints that element's tags and vertices. Generated bands inherit the road's
  way id. **The verge zone answers with the drawn pieces** (`roads::DrawnPieces`,
  recorded by world entry and each full rebuild, at that build's verge zoom step — not
  the current zoom: a threshold crossing toggles layer visibility without a rebuild):
  `verge paving (auto)` / `verge lawn (auto)` /
  `verge yard (auto)`, `paving scrap (auto)`, `road corner (auto)`, `sidewalk corner
  (auto)` — a hit per piece contour, highlight included, so a pale patch at a crossing
mouth is selectable as the paved verge run it is; the pieces inherit the owner road's
way id, junction pieces carry none. The same list lives in the **point inspector panel** (top
right, under the telemetry) and updates with the cursor — a screenshot of it answers both
questions at once. The panel's **highlight checkbox** (`InspectorHighlight`, BRP-writable)
draws the selected hit's whole shape (`inspector_highlight` layer, translucent
yellow, above every debug overlay) and highlights its row — **`]`/`[` cycle the
selection** (`]` next, `[` previous)
through the hits under the cursor (1 → 2 → 3 → 1); with it on, one screenshot
carries the element's form in the frame, no `shot-at` framing arithmetic needed; the
layer is clipped to the sample's viewport, so a highlight for an object bigger than the
window stops at its frame. Coordinates are map metres; in the roads gallery they are the
current sample's own map metres — the viewport under the cursor, else the framed one
(panel and probe subtract the same `InspectOrigin` shift). `hide` + reshoot
is the confirmation step — the layer whose disappearance removes the glitch is the culprit;
`show <name>` brings it back, and a restart rebuilds the world anyway. Restore with the
same insert of `"Visible"` is history: `show` does it.

The layers with no style toggle at all (verge tile, verge lawns/yards, medians) hide the
same way — every spawned layer is in `layers`, not only the toggleable ones. Names are the
`LayerMesh` names, the same the spawn-site table in AGENTS.md lists.

**Chasing a road defect — the probe ladder, before any temporary code.** Every hunt used
to reinvent its own diagnostics (env-gated dumps, `QWE_NO_*` render flags, in-session mesh
probes — written, rebuilt per flag, removed). The built-in ladder (`dev.rs`, above)
replaces most of it, in this order: `probe x y` (which layers cover the point, their z,
the nearest vertices) → `layers` + `hide <name>` + `shot-at` (elimination) →
`tools/osm_near --verts` (the OSM truth under the metres). Only when the question is
inside one algorithm — a value mid-computation, a branch that maybe never fires — write a
temporary probe, and then: gate it on an env var **beside the code it reads** (named after
the pass it gates), log one line per run (not a dump), and remove it with its test
in the same change that closes the defect. A red-green test over the pure build
(`mesh_roads` and friends) usually pins the mechanism better than the probe that found it
— the probe answers "what", the test holds "always".

Hotkey equivalents in the app: `R` restart, `G` gizmos (doors + movepath), `N` the
navigation overlay of whichever backend is selected, `M` movepath, `Space` pause,
`=`/`-` speed. The bottom-left button row has the layer toggles, the **Navigation**
panel above it picks the pathfinding backend (`Algo`) and shows only that backend's
settings, the bottom-centre panel switches city — find them with `brp texts` / `brp ui-at`
rather than hardcoding pixels, the layout moves.

## Restart and city switch

```bash
$b event RestartEvent                      # same as R: respawn population, reset Telemetry;
                                            #   no new `warmup:` line — the restart stays in Live
$b res set City . '"Paris"'                # full reload: Playing -> Loading -> Playing
$b res set City '"Paris"'                  # the same write, path omitted
$b ready $f --next                         # wait for THIS reload's warmup line — the log
                                           #   already holds the previous world's, and a
                                           #   plain `ready` returns instantly
```

An R restart — the real key; `brp key KeyR` does not reach it — writes no new `warmup:`
line, so `ready --next` waits for nothing after it. Its markers: `restart: despawning N
scene entities` in the log, `res get SimTick` back near 0.

A city switch re-downloads the Overpass extract on a cold cache (slow, network) and
re-runs navmesh fill + prune, so wait for the ready marker above, not a fixed sleep. It
also exercises the `DespawnOnExit(AppState::Playing)` rule — a
`world reload: N scene entities survived Playing` warning in the log means a spawn site is
missing the component (see AGENTS.md).
