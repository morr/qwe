---
name: chain-run
description: Use when a session is a link of qwe's continuous self-spawning chain of improvement runs — the prompt says «непрерывный прогон», «звено №N», «обзор №N», «прогон №N» — or when asked to start, resume or restart that chain («продолжи цепочку», «запусти следующий прогон», «цепочка умерла»), or when the run's state needs its housekeeping («план разросся», «NOTES разросся», «уборка», «ревизия», «состояние прогона»). Carries the link protocol (read NOTES, worktree, recon agent, check.sh, tail agent, spawn + liveness-check the next link), what a link costs and the chain's standing traps — cwd drift, App Nap, non-alternating A/B, a link asleep on a running app — and where the run's state is measured and cleaned (`references/housekeeping.md`).
---

# The continuous run chain — link protocol

qwe runs an endless self-spawning chain of improvement sessions. Each link is one
session of its harness — ZCode or pi; its **only correct end is the next link alive**. «Проблем больше нет»
is not a stop condition — the next link looks deeper or under another angle.

Division of labor: **this skill is the mechanics, `NOTES.md` is the content**. The
convention and the owner's directives live in `NOTES.md` (main checkout), section
«След сессии — бесконечная цепочка обзорных прогонов»; the run history is the link
sections above it, newest first; the permanent sections («Известные измерения»,
«Уроки живых замеров», «Рабочее меню оптимизаций», «Углы, взятые цепочкой») sit at
the very top and every link updates them. When a steer in NOTES is fresher than
this file, the steer wins.

## What a link costs

A link's tokens are its context re-read on every request: 98–99% of what links
№88–№90 spent was cache reads (14–39M tokens each), the context only grows —
nothing compacts it, and the model's own reasoning of past requests stays in it
(40% of №89's). A link is cheap when little enters its context, what entered
leaves early (a subagent's context dies with its report), and few requests are
made. Hence the loop below, and four habits inside it:

- **One request, every call that does not depend on another.** 52–69% of the
  three links went to requests carrying exactly one lookup.
- **The todo list stays empty.** The loop is the checklist; №89 rewrote a
  ~3K-char list 13 times and paid for each copy twice.
- **`.md` files are read with Read.** To the Bash hook, `sed -n` on one looks
  like a write.
- **Cargo runs in the background without a pipe.** `… | head` / `grep` is
  denied; read the finished task's output file instead (`tail -n 40 <file>`,
  Read with an offset), with `--message-format=short` to keep it small. A
  source file changes through Edit/Write — a script that writes one is denied
  unless the command carries the literal `# mechanical-sweep`.

## The link loop

1. **Gated skills before the first gated action**: `git`, `bevy`, the domain skill of
   the area the change will touch; `live-app` before the first `cargo run` / `brp`
   call (the hook denies otherwise). Reload after a compaction.
2. **Read the run state**: the permanent sections at the top of `NOTES.md`, the latest
   link sections, and «След сессии» (directives — the newest steer decides the form:
   currently code optimizations unless a later steer says otherwise).
   `docs/deepening-plan.md` is uncommitted by design — read it, never commit it:
   it holds the open only; Housekeeping keeps it under its bound.
   Record the current `git rev-parse --short HEAD` as «master на старте».
3. **Clean up the parent link** (it cannot clean up after itself — its bash and any
   lingering builds live inside its worktree): the parent's NOTES section names its
   branch («Найдено и влито (ветка perf19, …)»). Remove that worktree and branch:
   `git worktree remove .worktrees/<name>` (skip only if the parent's section
   explicitly says the worktree is kept — an A/B pair or a measurement base) and
   `git branch -d <name>` (plain `-d`: it refuses on unmerged branches, which is the
   protection for deliberately-kept experiment branches like perf12/perf15).
4. **Pick the work per the current form**: optimizations take ready targets from the
   run state, or a fresh cut of the largest remaining wall; the review form takes a
   fresh angle (see «Углы, взятые цепочкой» — never repeat one). One session = one
   menu item or a few small optimizations, not a marathon. A non-perf problem that is
   safe and small gets fixed; risky/large work is recorded in `docs/deepening-plan.md`
   as deferred with a trigger, not done — and a mark, ` · ЗАКРЫТО (звено №N —
   <basis>)`, on the header of a plan item the link finished, in the same
   change. Those two are a link's only writes to the plan; its report goes to
   its own NOTES section (`references/housekeeping.md`). A decision the link
   makes that changes the
   project's **global logic** (gameplay shape, scale/speed targets, behavior
   contracts, cross-module architecture) gets a row in `docs/decisions.md` in the
   same commit — marked «звено №N автономно» unless the owner decided it in-session;
   the row lands with «Доложено владельцу: нет» and «Статус: действует, ждёт
   подтверждения», and the link's NOTES report flips Доложено to «да» (same commit).
   The owner may confirm or overturn any row — an overturn is a new row, not an edit;
   record the rejected alternative and the why either way.
5. **Worktree first, then read.** Create it as soon as the work is picked, before
   reading a single file the item may touch: a file read through the main checkout's
   path has to be read again from the worktree's before an Edit may touch it — №90
   read 146K chars that way and carried both copies for 95 requests. The worktree is
   `.worktrees/<name>` inside the project dir. Seed the build dir with
   `tools/seed-worktree-target.sh .worktrees/<name>/target` (the argument is the
   build dir, not the worktree root); `rsync -a` `assets/osm` preserving mtime. Right
   after your **first edit**, run `git status --short` — it catches edits that
   landed in the main checkout (bitten in №5/№14).
6. **Recon and plan — the `recon` agent** (`.zcode/agents/recon.md`: the chain's own
   model, in a context that dies with its report, on a budget — 22 reading requests,
   a plan of at most 450 lines; unbudgeted in №91–№93 it cost 11–16M tokens per
   link, a quarter of №91 and №92). Call `Agent` with
   `subagent_type: recon`; its prompt carries the item's text from
   «След сессии», the worktree path, the plan file's path
   (`/tmp/qwe-chain-<branch>-plan.md`) and the constraints the directives put on the
   item; it reads the code and comes back with a plan of `path:line` anchors and the
   exact lines around them. Its completion arrives as a notification — wait for it,
   no polling; the gated skills of the areas the item touches load meanwhile. What
   you do while it runs must not depend on the plan: a «before» measurement, a
   release build. Do not read the plan file before the report — until then the agent
   may still be rewriting it (in №92 the worker started on a draft, and the plan's
   later versions chased it). Then read the plan against the directives (they win)
   and work from it: `grep -n` the anchor → Read a ~30-line window → Edit. An anchor
   that does not hold is looked up at that spot, not by reading the file again. A
   `NOT READ:` line in Open questions names a spot the agent left for you: read that
   window before you rely on it. A report that opens with
   `NEEDS_OWNER` means the item needs the owner's word: the question goes to NOTES
   and `docs/deepening-plan.md`, and the link takes the next item. Without the agent
   — its type missing from your list, or an error (its pin names the individual
   plan; on another plan it may be out of quota) — do the reconnaissance yourself by
   the reading rules of its definition.
7. **cwd discipline** (bitten in №3/№5/№7/№14/№16/№17/№18/№19): the Bash cwd is the
   main checkout by default and persists in **both** directions; `cd` inside a
   background task's command does not persist at all. Switch cwd with a separate
   short `cd <worktree> && pwd` call before background builds; write edit paths after
   the cd; the app launch line is `cd <worktree> && pwd && QWE_PERF_NOAPPNAP=1
   caffeinate -i env BRP_PORT=15704 cargo run` — 15704 is the agent port of
   `.agents/live-app.json`; 15703 is every qwe's render world since Bevy 0.20
   (`live-app-project.md`, «Launch»).
   **A turn ends only on something that will wake it.** After a background
   launch the next call is the blocking wait — `$b ready $f <seconds to wait>`
   as a foreground call with a timeout of several minutes — never the end of
   the turn: a running app does not finish, so its notification never comes
   (№93 ended its turn «waiting for the app» and the chain stood still for
   seventeen hours). The same question before every other end of a turn: what
   will wake this session — a background task's completion, a subagent's
   report? If nothing will, the turn is not finished.
8. **Work and verify**: `tools/check.sh <changed .rs files>` as one background task **by
   absolute path** from the worktree (it takes no `.md` / `Cargo.toml` — rustfmt
   E0758; do not edit files while it runs). Per-AGENTS.md perf verdict on every
   change, out loud; hot-path changes get an alternating live A/B (base/swap/base —
   the machine drifts ±70 ms between sessions, consecutive runs lie). A merged
   optimization gets its perf-journal entry: `docs/perf-journal/NN-<slug>.md` + the
   README line + the `qwe-perf-journal` artifact (`get_artifact` → edit →
   `update_artifact` with `expectedRev`). Remove the TEMP probe instrumentation
   before committing (`grep TEMP` over the diff) — and first save a probe the next
   links measure with again: its patch, its readers and the raw lines of its run go
   into `<main>/.chain-run/<instrument>/` (the main checkout, gitignored), because
   /tmp dies with a reboot. The link's NOTES section names the path; `git apply
   --check` against master confirms the patch still applies. The final live check — launch,
   confirm the counters and markers, shut down — goes to the `smoke-test` agent
   with a checklist that names the worktree: it runs on a cheap model, and the
   app's output stays out of this context. Measurement runs you iterate on
   (base/swap/base) stay here. Last, `tools/chain-health.sh <N>`: its lines go
   into the link's NOTES section as «Состояние прогона», its verdict fills the
   handoff's housekeeping fields (`references/housekeeping.md`).
9. **Close the link through the `link-tail` agent** (`.zcode/agents/link-tail.md`: a
   cheap model with low thinking, in a fresh context — inside the worker's own, the
   closing was 39% of link №89, 46 requests at 311–353K tokens). You decide, it
   applies. Its anchors quote the files as they stand now, not as they stood when
   the link began — look before writing: the end of the convention section (the
   lines above the first link header,
   `grep -n -B4 -m1 '^# NOTES — Обзор №' NOTES.md | cut -c1-60`), the work-list
   line to mark, `grep -c '^# NOTES — Обзор №' NOTES.md`. Then write the
   handoff and launch the agent (`Agent`, `subagent_type: link-tail`, its
   prompt = the handoff's path); its report arrives as a notification.

   ```
   # Handoff — звено №N, branch <name>
   main: /Users/morr/develop/bevy/qwe
   branch: <name> | none — a link without code (the form «ревизия»)
   uncommitted-ok: <paths that stay uncommitted on purpose | none>

   ## commits
   ### 1
   FILES: <paths relative to the worktree>
   MESSAGE:
   <<<
   <subject per the git skill; a body only when it has a why>
   >>>

   ## notes edits
   ### 1 — the section
   ANCHOR:
   <<<
   <the convention section's last line>

   ---

   # NOTES — Обзор №
   >>>
   REPLACE:
   <<<
   <the same, with the new section between the «---» and that header>
   >>>
   ### 2 — <the work-list mark; a line of a permanent section>
   ANCHOR:
   <<<
   <one or two exact lines>
   >>>
   REPLACE:
   <<<
   <the same with the addition>
   >>>

   ## archive
   count: <link sections after the insert minus five, when positive; else 0>
   plan-archive: <closed sections chain-health counts; 0 when none>
   distill: <the strike list of a revision's notes report; none>

   ## notes-commit
   <<<
   record link N in NOTES and archive the section of link M
   >>>
   ```

   The section is what the link owes the next ones: what was scanned/found/merged
   (branch, commits, check status), negatives with reasons, the perf verdict, the
   health line, and «Остатки и уроки». It names the branch, and says «worktree <name> сохранён …»
   when the worktree is kept for the next links (an A/B pair or a measurement
   base) — the child link deletes every parent worktree that is not marked kept.
   New numbers and a new angle go into the permanent sections as further edits;
   a REVISE verdict adds one more — in «След сессии», «**Следующее звено — форма
   «ревизия» (chain-health: …)**» (`references/housekeeping.md`).
   Commits are named by subject, never by hash: the agent creates the hashes
   after the section is written, and the closing that followed its report in
   №91 and №92 — the hash addendum first of all — took 19 and 9 requests at a
   324–361K context. The agent's report line is not copied into NOTES — the
   next links read git, not the closing.
   Each ANCHOR is copied from the file and unique in it; the agent applies it
   verbatim and stops at the first that does not hold. Its stop codes are yours to
   finish. After `MERGE_BLOCKED` (master moved): rebase, run `tools/check.sh`
   again, and launch the agent a second time with a handoff without the commits —
   a merge that is already done answers «Already up to date», and the master check
   just runs again. After `MASTER_CHECK_FAILED` or `NOTES_EDIT_FAILED`: fix it and
   commit from that step on, yourself, by the agent's definition. Doc twins
   (CONTEXT.md + the owning skill) are edited in the worktree and named in the
   commits: they land in the same change as the code. The memory a restart reads
   (`qwe-chain-link-session`) is your own edit, made in the same request as the
   handoff: what is durable there is your call.
10. **Spawn the next link** per the contract below (the harness's own form — ZCode's
    `spawn_session`, pi's `spawn_chain_link`), and only end the session after
    the child is confirmed alive — unless the owner's word holds the chain (a steer
    in «След сессии», or a message to this link): then the link closes without
    spawning, records the hold in «След сессии» and ends with its report. One
    subagent at a time; no parallel compiles beside the app. What misfired in
    steps 6 and 9 goes into the section's «Остатки и уроки», with the step
    number — that is where this protocol gets its corrections.

## The spawn contract

The chain used to reproduce a 16K-char prompt by hand — every link rewrote it, and
it drifted. The prompt is now short; the child loads this skill and reads NOTES for
content. NOTES.md is the prompt's backup copy: the permanent sections carry
everything the old prompt carried.

**`model` and `thought_level` — this link's own pin and reasoning level, read right
before the spawn.** `current_session` (`zcode-sessions`) returns this session's id; the
pin and the level come from the session database — the latest row of this session's own
model calls:

```
sqlite3 -readonly ~/.zcode/cli/db/db.sqlite "SELECT provider_id || '/' || model_id, variant FROM model_usage WHERE session_id = '<this session id>' AND query_source = 'main_turn' ORDER BY started_at DESC LIMIT 1"
```

It answers two columns, e.g. `account:zai-start-plan/GLM-5.4|low`: the first goes into
`model` verbatim, the second into `thought_level`. The child runs on the plan, the model
and the level the chain actually runs on — the owner sets all three when starting or
restarting the chain (the start plan when its free daily tokens are granted, a smaller
level when its quota has to stretch), and the chain follows the restart link (owner's
directive 2026-12-12; it is the chain's exception to the general rule of the owner's
AGENTS.md, «Reasoning level новых сессий — high», which stands for every other new
session). A literal pin in this contract is the №48 death: the parent ran on the
individual plan, the contract said `account:zai-start-plan/GLM-5.3-Flash`, and the child
was born onto an exhausted quota.

No row — a session too young to have a finished model call — means the two facts by
other tools: the pin from `current_session` (it prints the model beside the id) or from
`ListModels`, whose `[current]` row is this session's live model; the level from the
live request file, `~/.zcode/cli/rollout/model-io-<session id>.jsonl`, field
`request.body.output_config.effort`. The level is then `high` when neither names one.
`get_session` prints neither.

```
spawn_session(
  prompt: "Ты — звено №{N+1} непрерывного прогона qwe. Загрузи скилл chain-run
           и следуй его протоколу звена. master на старте: {sha}. Форма —
           по директивам из NOTES «След сессии» (свежайший steer решает).",
  directory: "/Users/morr/develop/bevy/qwe",
  model: "<this session's model pin>",
  title: "qwe обзор №{N+1} — непрерывный прогон",
  task: false,
  thought_level: '<this session's reasoning level>')
```

- `task: false` always — the chain lives in the project's session list, not Tasks.
- Omit `mode` (the child inherits; the chain runs yolo — never an asking mode for
  unattended work) and pass `thought_level` explicitly: `spawn_session` inherits
  model and mode only, and a call without the level starts the child on `high`.
- **Liveness check — mandatory** (the №20 death: the child's first model call failed
  at 03:24, the spawner had ended 3 s earlier, and the chain lay dead for 12 h).
  After the spawn returns the child's id: run `sleep 90` as a background Bash task;
  when it exits, `get_session(<child>)`. The child is alive when its parts grow past
  the prompt (skill loads, reads). `last_outcome: error` or no parts → read the
  failure first: `search_log(session_id: <child>, query: "model.request.failed")`
  and check `statusMessage`.
  - `exceed quota limit` (retryable false) — the current plan's quota is exhausted
    (start-plan free tokens are issued about once a day; a paid plan has its own
    limit): **this is the chain's expected stop, do not respawn.** Add one line to
    the top of NOTES.md («цепочка остановлена: квота плана <план из пина модели>,
    <дата>»), commit, end the session. The owner restarts the chain when they have
    tokens again — the restart link's plan is what the chain runs on from then on.
  - anything else (network, transient) → fix the cause and spawn again — same
    number, fresh session. Repeat until alive.
- A child that 429s its first turns (concurrency with your own session) is alive — the
  scheduler self-heals with «continue» injections; do not respawn it.

### In pi — the window replaces itself

The spawn is the tool `spawn_chain_link(link: N+1, master_sha: <sha>)` of
`.pi/extensions/chain-link.ts`; it ends the turn, and the child is born **in this same
window** with the kickoff prompt and an empty context. The window is the chain: a closed
terminal kills the link the way a closed ZCode app does.

- **Model and level are neither read nor passed.** The child inherits the parent's live
  model and thinking level, so the №48 death cannot occur; the restart link's
  `--model provider/model:level` is what the chain runs on from then on.
- **Liveness is not the parent's to check — it no longer exists.** The extension's half:
  a link whose run settles on an error is marked `chain-link-dead` in its session, and a
  quota error — the chain's expected stop, do not respawn — also puts
  «цепочка остановлена: квота плана …» on top of NOTES.md in the main checkout, uncommitted
  (commit it); the owner restarts when tokens are back. Any other error leaves the link in
  the window with its prompt intact: one message resumes it, or `/chain-spawn <N> <sha>`
  repeats the spawn.

## Compaction — the chain cleans up after itself

Without compaction the run's artifacts grow without bound: NOTES.md gained
~1900 lines in four days of the chain. Five places, each with its owner:

1. **The parent's worktree and branch** — step 3 of the loop.
2. **NOTES.md** — step 9: when more than five link sections sit below the
   permanent sections, the handoff's `archive` field carries the count and the
   tail agent runs `tools/notes-archive.sh`, which moves the oldest ones whole
   into `docs/run-history/` under a header line with the cut date and verifies
   its own move. The permanent sections and the convention section («След
   сессии — бесконечная цепочка…») never leave NOTES.md; if the convention has
   drifted into an old section, lift it back up first.
3. **Session tracker**: the project session list fills with dead links. Archive
   the sessions of links older than the last five:
   `list_sessions(query: "непрерывный прогон")` → older ids →
   `SetSessionArchived(sessionId, archived: true)` each (reversible, does not
   interrupt) — the list in the request that launches the tail agent, the
   archive calls in the one that reads `current_session` before the spawn. The
   run's memory lives in NOTES and commits, not in the session list. **The
   archive flag is invisible to the session tools** — it lives in the
   app's index, `~/.zcode/v2/tasks-index.sqlite` (`tasks.archived`), not in the
   CLI database they read: `list_sessions` keeps listing archived links, and MCP
   `query` over `session.time_archived` stays `null` for a link archived minutes
   ago. Link 74 read that `null` as «nothing is archived» and was wrong (№73's
   archive of №68 was real) — check against the app index instead:
   `sqlite3 -readonly ~/.zcode/v2/tasks-index.sqlite "SELECT substr(task_id,1,13), archived, title FROM tasks WHERE title LIKE '%непрерывный прогон%' AND archived = 0"`
   must show exactly the last five links (a child spawned minutes ago can still
   sit there under its prompt text, not its title). In pi there is no archive flag: a
   link is a titled file in `~/.pi/agent/sessions/--Users-morr-develop-bevy-qwe--/` — the
   last five stay, older ones are deleted by hand.
4. **`docs/deepening-plan.md`** — the marks a link leaves as it finishes plan
   items (step 4), moved out by `tools/plan-archive.sh`, which the tail agent
   runs whenever the handoff's `plan-archive` count is above zero.
5. **The plan's open part and the permanent sections of NOTES.md** — the
   housekeeping link, the form «ревизия», when `tools/chain-health.sh` says a
   bound is over. The bounds, what each file holds, the marks and the link's
   handoff: **`references/housekeeping.md`**.

## Restarting a dead chain

Any session asked to resume the chain: find the last link with
`list_sessions(query: "непрерывный прогон")` (newest first) and the top section of
`NOTES.md` (its number N) — in pi the picker is `/resume`, every link titled
`qwe обзор №N — непрерывный прогон`. If the last link ended in error or the chain stopped
overnight — spawn link №N+1 per the contract, with the current HEAD as
«master на старте». Two expected, non-emergency ways the chain lies dead: the
current plan's quota ran out (`exceed quota limit` — restart when tokens are
available, on whichever plan the owner picks; the contract inherits it) and
the machine slept overnight. The first link after a restart also sweeps the leftover
worktrees/branches of the dead tail (step 3 rules: kept ones are marked in their
NOTES sections, unmerged branches survive `git branch -d` by design), and runs
`tools/chain-health.sh` before the work is picked: a REVISE verdict makes it a
housekeeping link (`references/housekeeping.md`).

Before spawning over a silent link, check which silence it is. A link that
ended its turn while it waited for a running app is asleep, not dead: its
session says `completed`, a `qwe` process launched from its worktree is still
alive on 15704, its worktree is dirty, and nothing will ever wake it (№93
stood like that for seventeen hours). `brp procs`, the worktree's
`git status --short` and the session's last parts (in pi — the last entries of its
`.jsonl`) tell an asleep link from a dead one. Do not spawn over it: one message resumes the link with its context
intact — that the app is ready (or was stopped) and to continue by the
protocol. The owner's word decides whether to resume it or to replace it.

A link can also die between its handoff and its spawn, leaving a worktree whose
work is not in master. `/tmp/qwe-chain-<branch>-handoff.md` is the link's own
account of what is left: launch `link-tail` with it, or follow it yourself, then
spawn. Without a handoff the worktree's diff is all there is — land it only when
its plan file or NOTES draft says what it was for; otherwise record the branch
in NOTES and leave it (it survives `git branch -d`).

The overnight sleep death (№6 lost 18 h: the app closed at 00:31 and automation
only resumed at 18:30 when it was opened again) cannot be prevented from inside a
session — the owner keeps the machine awake (caffeinate/Amphetamine) for an
unattended run, or restarts the chain in the morning, which is this section.
