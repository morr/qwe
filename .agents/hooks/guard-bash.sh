#!/bin/bash
# PreToolUse/Bash: deny a command that breaks an AGENTS.md rule, or whose rule
# lives in a skill this session has not loaded.
#
# AGENTS.md carries these as prose: the `git` skill is mandatory before any git
# operation, the `live-app` skill before running the app, cargo always in the
# background and never through a pipe that hides its progress, no
# `--features bevy/dynamic_linking`. Prose holds while the rule is what the
# session is about and slips when the command shows up sideways — a quick
# `cargo test` in the middle of a refactor, a commit at the end of a long
# session that never loaded `git`. This hook is the net, the same trade
# minisklad's copy makes for its brand databases and test runner.
#
# Fails open on anything unexpected — no command, unreadable state: the gate is
# a nudge, never a reason for the session to get stuck.

input=$(cat)
session=$(printf '%s' "$input" | jq -r '.session_id // ""')
cmd=$(printf '%s' "$input" | jq -r '.tool_input.command // ""')
cwd=$(printf '%s' "$input" | jq -r '.cwd // ""')
background=$(printf '%s' "$input" | jq -r '.tool_input.run_in_background // false')

[ -z "$cmd" ] && exit 0

state="/tmp/agent-skill-gate/$session"
# No session id — no skill state exists at all; treat everything as loaded, or the
# deny is one nothing can lift: loading a skill in such a session records nothing
# (record-skill.sh exits on an empty session), so the advice could never be followed.
loaded() { [ -z "$session" ] || grep -qxF "$1" "$state" 2>/dev/null; }

# Command position: line start, after ; & | ( or $( — not any command that
# merely mentions the word (`grep cargo`, `echo git`) — and past any leading
# environment assignments or a wrapper with its options
# (`CARGO_TARGET_DIR=/x cargo build`, `CARGO_INCREMENTAL=0 cargo test`,
# `time cargo build`, `nice -n 10 cargo test`, `sudo -u me git commit`): the
# word after those is still the command. An assignment value with spaces
# inside quotes is not covered.
cmd_prefix='([A-Za-z_][A-Za-z0-9_]*=[^[:space:]]*[[:space:]]+|(env|time|nice|sudo|command|exec|nohup|setsid)([[:space:]]+[^[:space:];&|]+)*[[:space:]]+)*'
cmd_pos='(^|[;&|(]|\$\()[[:space:]]*'"$cmd_prefix"

reason=""

# --- git: mutating subcommands need the `git` skill (hard rules + message style).
# Reads — status, log, diff, show, rev-parse, ls-files, branch/worktree listings,
# fetch — stay open: the skill's rules are about what lands in history.
git_mutating='(add|commit|rebase|merge|checkout|switch|reset|push|pull|stash|cherry-pick|revert|restore|rm|mv|tag|am|apply|update-index|clean|notes)'
if printf '%s' "$cmd" | grep -qE "${cmd_pos}git[[:space:]]+(-C[[:space:]]+[^[:space:]]+[[:space:]]+)?(-c[[:space:]]+[^[:space:]]+[[:space:]]+)?${git_mutating}([[:space:]]|$)" ||
   printf '%s' "$cmd" | grep -qE "${cmd_pos}git[[:space:]]+(-C[[:space:]]+[^[:space:]]+[[:space:]]+)?worktree[[:space:]]+(add|remove|prune|move|lock|unlock)([[:space:]]|$)" ||
   printf '%s' "$cmd" | grep -qE "${cmd_pos}git[[:space:]]+(-C[[:space:]]+[^[:space:]]+[[:space:]]+)?branch[[:space:]]+.*(-[dDmMcCu]([[:space:]]|$)|--delete|--move|--copy|--set-upstream|--unset-upstream|--force)"; then
  if ! loaded git; then
    reason="This is a git operation and the \`git\` skill is not loaded in this session — AGENTS.md marks it mandatory before any git operation (hard rules: no \`Co-Authored-By\` trailer, stage by name, no --amend, no --no-verify; the commit message style). Load it — read \`.agents/skills/git/SKILL.md\` or use the harness's skill command — then repeat this command."
  fi
fi

# --- cargo: the heavy commands — the four AGENTS.md names (build, run, test,
# clippy) plus check, bench, doc and nextest, which compile just the same — and
# tools/check.sh, which wraps them, run in the background: a cold build takes
# minutes and a foreground call blocks the session with nothing on screen.
cargo_heavy="${cmd_pos}cargo[[:space:]]+(\+[^[:space:]]+[[:space:]]+)?(build|run|test|clippy|check|bench|doc|nextest)([[:space:]]|$)"
is_cargo=false
if printf '%s' "$cmd" | grep -qE "$cargo_heavy" || printf '%s' "$cmd" | grep -qE "${cmd_pos}([^[:space:]]*/)?tools/check\.sh([[:space:]]|$)"; then
  is_cargo=true
fi

if [ -z "$reason" ] && [ "$is_cargo" = true ]; then
  case "$cmd" in
    *--features*bevy/dynamic_linking*|*--features=*bevy/dynamic_linking*)
      reason="\`dynamic_linking\` is already enabled in Cargo.toml — never pass \`--features bevy/dynamic_linking\` (AGENTS.md, Build & Development Commands). Drop the flag and repeat." ;;
  esac
fi

if [ -z "$reason" ] && [ "$is_cargo" = true ] &&
   printf '%s' "$cmd" | grep -qE "(cargo[[:space:]]+[^|]*|tools/check\.sh[^|]*)\|[[:space:]]*([^[:space:]]*/)?(tail|head|grep|rg|less|more)([[:space:]]|$)"; then
  reason="Never pipe cargo through tail/head/grep — the pipe buffers everything until the process ends, so no progress is visible, and cargo drops its progress bar when stderr is not a tty. Run it in the background instead (use --message-format=short if the output must be smaller) and read the tail of the finished log: in ZCode, run_in_background: true; in pi, which has no such option, detach the process from an ordinary call — nohup cargo build > /tmp/qwe-build.log 2>&1 &."
fi

# A harness without a background-run option (pi) detaches the process from an
# ordinary call instead: the segment that runs cargo ends with `&`
# (`nohup cargo build > /tmp/qwe-build.log 2>&1 &`). Foreground is a heavy
# segment that does not — one blocking call is what the rule is about.
foreground_cargo() {
  local segments="${cmd//&&/$'\n'}"
  segments="${segments//;/$'\n'}"
  segments="${segments//|/$'\n'}"
  printf '%s\n' "$segments" |
    grep -E "$cargo_heavy|${cmd_pos}([^[:space:]]*/)?tools/check\.sh([[:space:]]|$)" |
    grep -qvE '&([[:space:]]*(!|disown))?[[:space:]]*$'
}

if [ -z "$reason" ] && [ "$is_cargo" = true ] && [ "$background" != "true" ] && foreground_cargo; then
  reason="Run cargo build / run / test / clippy / check / bench / doc / nextest (and tools/check.sh) in the background — a cold build here takes minutes and a foreground call blocks the session with nothing on screen (AGENTS.md, Running cargo so progress stays visible). ZCode: the Bash call's run_in_background: true. pi, which has no such option: detach the process from an ordinary call — nohup cargo build > /tmp/qwe-build.log 2>&1 & — and poll the log. Repeat this exact command in that form."
fi

# --- a build directory nobody seeded: 7m29s of bevy instead of 1m30s of qwe.
#
# Nothing seeds a worktree by itself: neither harness has a tool event for one —
# a worktree is made from Bash with `git worktree add` — and a custom
# CARGO_TARGET_DIR (`<worktree>/target-perf`) is a name the seed of `target/`
# would not have filled anyway. This check watches the build directory itself,
# so it sees both: whatever directory the command will actually compile into,
# if it holds no fingerprints while the main checkout's target does, the clone
# is owed first.
#
# A genuinely cold build — timing the build itself — is the one case the empty
# directory is the point, and it is spelled rather than guessed: put the literal
# `# cold-build` in the command.
if [ -z "$reason" ] && [ "$is_cargo" = true ] &&
   ! printf '%s' "$cmd" | grep -qF '# cold-build'; then
  # Where the command builds: a `cd` inside it wins over the tool's cwd, and an
  # explicit target directory wins over the checkout's own.
  build_cwd=$(printf '%s' "$cmd" |
    grep -oE '(^|[;&|(])[[:space:]]*cd[[:space:]]+[^[:space:];&|)]+' | tail -1 |
    sed -E 's/.*cd[[:space:]]+//')
  [ -z "$build_cwd" ] && build_cwd="$cwd"
  case "$build_cwd" in /*) ;; *) build_cwd="$cwd/$build_cwd" ;; esac

  target_dir=$(printf '%s' "$cmd" |
    grep -oE 'CARGO_TARGET_DIR=[^[:space:]]+' | tail -1 |
    sed -E 's/^CARGO_TARGET_DIR=//; s/^["'"'"']//; s/["'"'"']$//')
  if [ -z "$target_dir" ]; then
    target_dir=$(printf '%s' "$cmd" |
      grep -oE -- '--target-dir[[:space:]=]+[^[:space:]]+' | tail -1 |
      sed -E 's/^--target-dir[[:space:]=]+//; s/^["'"'"']//; s/["'"'"']$//')
  fi

  top=$(git -C "$build_cwd" rev-parse --show-toplevel 2>/dev/null)
  [ -z "$target_dir" ] && [ -n "$top" ] && target_dir="$top/target"
  case "$target_dir" in ""|/*) ;; *) target_dir="$build_cwd/$target_dir" ;; esac
  target_dir="${target_dir%/}"

  # The main checkout owns the target/ a seed copies from: --git-common-dir
  # resolves to <main>/.git from a worktree too.
  common=$(git -C "$build_cwd" rev-parse --path-format=absolute --git-common-dir 2>/dev/null)
  main_root=""
  [ -n "$common" ] && main_root=$(dirname "$common")
  [ -z "$main_root" ] && main_root="${CLAUDE_PROJECT_DIR:-}"

  if [ -n "$target_dir" ] && [ -n "$main_root" ] &&
     [ "$target_dir" != "$main_root/target" ] && [ -d "$main_root/target" ] &&
     [ ! -d "$target_dir/debug/.fingerprint" ] && [ ! -d "$target_dir/release/.fingerprint" ]; then
    reason="\`$target_dir\` holds no build artifacts, so this command compiles bevy and ~400 registry crates from scratch — measured at 7m29s here, against 1m30s for a seeded directory. Seed it first: \`tools/seed-worktree-target.sh $target_dir\` clones the main checkout's target/ copy-on-write (~20s, zero disk), after which cargo rebuilds only qwe and vendor/polyanya. Nothing is shared at build time, so this does not clobber the main checkout's libqwe. Unless you have a reason for a separate build directory, drop the custom CARGO_TARGET_DIR/--target-dir and let the checkout use its own \`target/\`, which is what the seed fills by default. If an empty directory is the actual point — you are timing a cold build — say so with the literal \`# cold-build\` in the command."
  fi
fi

# --- the live app: `cargo run` of the app itself and the `brp` CLI need the
# `live-app` skill (ready markers, SimSpeed vs Time<Virtual>, screenshots,
# shutdown). `cargo run --example …` is a headless yard, not the app — but the
# exemption holds only for the `cargo run` that carries the flag, so the
# command is split at ; & | and each segment is tested on its own
# (`cargo run --example x && cargo run` still runs the app).
if [ -z "$reason" ]; then
  is_app_run=false
  cargo_run="${cmd_pos}cargo[[:space:]]+(\+[^[:space:]]+[[:space:]]+)?run([[:space:]]|$)"
  while IFS= read -r segment; do
    if printf '%s' "$segment" | grep -qE "$cargo_run" &&
       ! printf '%s' "$segment" | grep -qE -- '--example([[:space:]=]|$)'; then
      is_app_run=true
    fi
  done <<<"$(printf '%s' "$cmd" | tr ';&|' '\n')"
  if printf '%s' "$cmd" | grep -qE "${cmd_pos}([^[:space:]]*/)?brp([[:space:]]|$)"; then
    is_app_run=true
  fi
  if [ "$is_app_run" = true ] && ! loaded live-app; then
    reason="This runs or drives the live app and the \`live-app\` skill is not loaded in this session — AGENTS.md marks it mandatory before running the app or querying it over BRP (launch in the background, ready markers, the brp CLI, screenshots, shutting it down; this project's inventory is .agents/live-app-project.md). Load it — read \`.agents/skills/live-app/SKILL.md\` or use the harness's skill command — then repeat this command."
  fi
fi

# --- source files are edited with Edit/Write, never rewritten from a script.
# The rule is AGENTS.md's ("Editing files — use Edit, not a Python script"), and
# it is the one that slips hardest: a session told to prefer Bash drifts into
# `python3 - <<PY … write_text()` call by call, and a `str.replace()` that
# matches nothing is a silent no-op. It also silently defeats the *other* gate —
# require-skill.sh only sees Edit|Write, so a file rewritten from Bash skips the
# domain-skill check entirely. One measured session made 154 such writes (132 of
# them .rs) against 124 Edits, and the gate fired on none of them.
#
# The exemption AGENTS.md grants — a genuinely mechanical sweep across many call
# sites, where Edit has no equivalent — is spelled, not guessed: the command
# carries the literal marker `# mechanical-sweep`.
if [ -z "$reason" ] && ! printf '%s' "$cmd" | grep -qF '# mechanical-sweep'; then
  # Bound forms first — the target is the token the construct writes to, so a
  # `grep src/x.rs > /tmp/out` is not mistaken for a rewrite of src/x.rs.
  targets=$(
    printf '%s' "$cmd" | grep -oE '(^|[^0-9<>])>>?[[:space:]]*[^[:space:];&|)"'"'"'<>]+' |
      sed -E 's/.*>>?[[:space:]]*//'
    printf '%s' "$cmd" | grep -oE '\btee[[:space:]]+(-a[[:space:]]+)?[^[:space:];&|)"'"'"'<>]+' |
      sed -E 's/^tee[[:space:]]+(-a[[:space:]]+)?//'
  )
  # Unbound forms — an in-place editor or an interpreter writing a file. Their
  # target is inside the script, so every path-looking token counts.
  if printf '%s' "$cmd" | grep -qE '(sed|perl)[[:space:]]+[^|;&]*(-[A-Za-z]*i|--in-place)|write_text\(|writeFileSync|File\.write|\.write\(|open\([^)]*["'"'"'][wa]'; then
    targets="$targets
$(printf '%s' "$cmd" | grep -oE '[A-Za-z0-9_./-]+\.(rs|wgsl|md|toml)')"
  fi

  root="${CLAUDE_PROJECT_DIR:-$cwd}"
  for target in $targets; do
    case "$target" in
      "$root"/*) target="${target#"$root"/}" ;;
      /*|~*) continue ;;   # outside the project (scratchpad, /tmp, a sibling repo)
    esac
    case "$target" in
      .worktrees/*/*) target="${target#.worktrees/*/}" ;;
    esac
    case "$target" in
      src/*.rs|tests/*.rs|examples/*.rs|benches/*.rs|crates/*/src/*.rs|assets/*.wesl|assets/*.wgsl|*.md|Cargo.toml|crates/*/Cargo.toml)
        reason="Edit and Write are how source files change here — never a script that rewrites one (AGENTS.md, \"Editing files — use Edit, not a Python script\"). This command writes \`$target\`: a \`str.replace()\` that matches nothing is a silent no-op, and a file rewritten from Bash also skips the domain-skill gate, which only watches Edit|Write. Grep the anchor, Read a window around it, then Edit against a line you have just seen. If this really is a mechanical sweep across many call sites — the one case a script wins — say so by putting the literal \`# mechanical-sweep\` in the command, assert on every replacement, and \`git diff\` afterwards."
        break ;;
    esac
  done
fi

[ -z "$reason" ] && exit 0

jq -n --arg reason "$reason" '{
  hookSpecificOutput: {
    hookEventName: "PreToolUse",
    permissionDecision: "deny",
    permissionDecisionReason: $reason
  }
}'
