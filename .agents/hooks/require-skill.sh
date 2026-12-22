#!/bin/bash
# PreToolUse/Edit|Write: deny an edit whose path has a mandatory skill that
# this session has not loaded.
#
# AGENTS.md's skill table says which skill to load before touching which
# module. The prose works when the module is what the session is *about*, and
# fails when the module shows up sideways: a UI change that ends up moving a
# navigation threshold, a navigation fix that touches the replay contract. This
# hook closes those misses mechanically — the same net minisklad's copy casts
# over its Ruby/JS/Sass file types.
#
# Fails open on anything unexpected — no session id, no path, unreadable state:
# the gate is a nudge, never a reason for the session to get stuck.

input=$(cat)
session=$(printf '%s' "$input" | jq -r '.session_id // ""')
# ZCode's edit tools name the file `file_path`, pi's `path`.
path=$(printf '%s' "$input" | jq -r '.tool_input.file_path // .tool_input.path // ""')
cwd=$(printf '%s' "$input" | jq -r '.cwd // ""')

[ -z "$session" ] && exit 0
[ -z "$path" ] && exit 0

root="${CLAUDE_PROJECT_DIR:-$cwd}"
[ -z "$root" ] && exit 0
case "$path" in
  "$root"/*) ;;
  *) exit 0 ;;   # outside the project (scratchpad, dotfiles, a sibling repo)
esac

rel="${path#"$root"/}"

# A worktree under .worktrees/<name>/ is the same repo: judge the path relative
# to the worktree, so the gate applies to the file's repo-relative path.
case "$rel" in
  .worktrees/*/*) rel="${rel#.worktrees/*/}" ;;
esac

# Never gated: the agent-configuration files themselves and docs.
case "$rel" in
  .agents/*|.zcode/*|.pi/*|*.md) exit 0 ;;
esac

required=""
add() { case " $required " in *" $1 "*) ;; *) required="$required $1" ;; esac; }

# Engine level: every Rust file of the app, its tests and its examples is Bevy
# code. vendor/ (polyanya) and tools/ (python) are not.
case "$rel" in
  src/*.rs|tests/*.rs|examples/*.rs) add bevy ;;
esac

# A change to the domain model is a change to the agent-facing docs — agent-docs,
# the global reference. Gated on what the file declares, in its content on disk or
# in the write: a component or a resource is a domain entity or its state.
case "$rel" in
  src/*.rs)
    content=$(cat "$root/$rel" 2>/dev/null; printf '%s' "$input" | jq -r '.tool_input.content // .tool_input.new_string // ""')
    printf '%s' "$content" | grep -qE 'derive\((.*[^A-Za-z_])?(Component|Resource)([^A-Za-z_]|$)' && add agent-docs ;;
esac

# Domain skills, one per row of the AGENTS.md table. A path may sit in two
# rows (movement/wander.rs, map/osm/load_thread.rs) — both skills are required.
case "$rel" in
  src/map/*|examples/demos/*_gallery/*|examples/demos/roads/*|examples/bench/map_meshing.rs|examples/audit/pocket_probe.rs|examples/audit/fence_prune_audit.rs) add osm-map ;;
  # The OSM crates (`crates/qwe_osm/` — the model, the facts of the city and
  # the drawing; `crates/qwe_osm_loader/` — the extract reader, the parse, the
  # snapshot and the load door) are the OSM set without Bevy: this skill alone
  # gates them — the engine rule above names `src/`, not `crates/`, on purpose.
  crates/qwe_osm/*|crates/qwe_osm_loader/*) add osm-map ;;
esac
case "$rel" in
  src/navigation/*|src/movement/*|src/grid.rs|tests/navigation.rs|tests/movement.rs) add navigation-deep ;;
  examples/demos/crowd_demo/*|examples/audit/polymesh_*|examples/audit/navmesh_probe.rs) add navigation-deep ;;
  examples/bench/pathfinding_bench.rs|examples/bench/polymesh_bench.rs|examples/bench/dispatch_bench.rs) add navigation-deep ;;
esac
case "$rel" in
  src/rng.rs|src/rng/*|src/determinism/*|src/sim_yard.rs|tests/determinism.rs|examples/acceptance/*) add determinism ;;
esac
case "$rel" in
  src/human/*|src/demon/*|src/silhouette/*|src/portal.rs|src/movement/wander.rs|src/spatial.rs|src/telemetry.rs|tests/spatial.rs) add species-behavior ;;
  examples/demos/blood_gallery/*) add species-behavior ;;
esac
case "$rel" in
  src/loading.rs|src/restart.rs|src/city.rs|src/map/osm/load_thread.rs) add world-lifecycle ;;
esac
case "$rel" in
  src/sim_time.rs|src/sim_time/*) add sim-speed ;;
esac
case "$rel" in
  src/ui/*|src/camera.rs|src/post.rs|src/prefs.rs|src/dev.rs|src/flags.rs|examples/demos/*) add ui-panels ;;
esac

[ -z "$required" ] && exit 0

state="/tmp/agent-skill-gate/$session"
missing=""
for skill in $required; do
  if ! grep -qxF "$skill" "$state" 2>/dev/null; then
    missing="$missing $skill"
  fi
done

[ -z "$missing" ] && exit 0

case " $missing " in
  *" agent-docs "*) where=" For agent-docs, the global reference, read $HOME/.agents/references/agent-docs/SKILL.md." ;;
  *) where="" ;;
esac

reason="Load the skill(s) first — AGENTS.md's skill table marks them required for this path, and they are not loaded in this session:${missing}. Load each — read \`.agents/skills/<name>/SKILL.md\` or use the harness's skill command — then repeat this edit.$where (Loading a skill again is harmless when one is already loaded, and expected after a compaction: the record is per session id, so a continued session starts empty — the same compaction truncated the skill's text away, so it needs loading anyway.)"

jq -n --arg reason "$reason" '{
  hookSpecificOutput: {
    hookEventName: "PreToolUse",
    permissionDecision: "deny",
    permissionDecisionReason: $reason
  }
}'

exit 0
