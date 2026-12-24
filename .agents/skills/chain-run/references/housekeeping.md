# Housekeeping — the run's state under its bounds

Every link adds to the chain's state and, until 2026-12-24, nothing left it:
`docs/deepening-plan.md` reached 444 KB over 104 sections and the permanent
sections of NOTES.md 389 KB — the two files each link reads whole, the bulk
of its 311–353K context. Three places, each with what it holds and who cleans
it; one gauge tells when.

## The gauge — `tools/chain-health.sh [link]`

One command: a link runs it before its handoff is written (step 8), the first
link after a restart runs it before the work is picked, the owner runs it
whenever the run looks heavy. One line per place, then a verdict. The bounds
are the owner's decision of 2026-12-24 and live in the script alone.

| place | bound | over it |
|---|---|---|
| the plan, once its closed sections have left | 60 KB | REVISE |
| NOTES.md, «След сессии» | 50 KB | REVISE |
| NOTES.md, above the first link section | 150 KB | REVISE |
| closed sections in the plan | — | ARCHIVE |

`.chain-run/`, `docs/run-history/` and the worktrees are measured for the
record, with no bound yet.

## What each file holds

- **A link's own section in NOTES.md** is its report — the one place a report
  is written. It leaves through `tools/notes-archive.sh` (Compaction).
- **`docs/deepening-plan.md`** holds the open only: deferred work with its
  trigger, the owner's questions, and «Открытые вопросы — сводка» — the
  leftovers carried out of closed sections. From a link it gets a new open
  section, or a mark on an item the link finished.
- **The permanent sections of NOTES.md** hold what the next links must know:
  the directives, the measurements, the lessons, the taken angles and one
  live list of candidates. What waits for the owner is the plan's to carry —
  the summary — and «След сессии» points at it. A link adds its line and
  strikes the candidate it took.

## The marks

A mark ends a header line of the plan; `tools/plan-archive.sh` reads no body,
only these.

- ` · ЗАКРЫТО (звено №N — <basis>)` — the section's own work is finished; the
  script moves it whole into `docs/run-history/`. The plan is uncommitted, so
  that archive file is the only history a closed section has.
- `; остатки: 2, 3` inside that parenthesis — the `### ` blocks, by their
  ordinal, that are still open: each leaves for «Открытые вопросы — сводка»
  under `### Из «<the section>»`, its own headers one level down; the archived
  copy is without them.
- ` — закрыто (звено №N — <basis>)` — an answered `### ` question, or a
  carried leftover.
- ` · ЖДЁТ СЛОВА ВЛАДЕЛЬЦА` — the section waits for the owner; after a
  closed mark it means every carried leftover does, and the script passes it
  on to their provenance headers. A leftover with no `### ` header of its own
  gets one first — the one line a curator ever adds to a body.
- `<basis>` says where the evidence is, in 60 characters: the NOTES section,
  a commit subject, a perf-journal entry, `path:line`.

The mark is made by whoever finishes the item, in the same change.

## The housekeeping link — the form «ревизия»

**When.** The previous link's health line says REVISE, or the first link after
a restart finds REVISE before the work is picked. A fresher steer from the
owner outranks it; the link records the hold in «След сессии».

**No worktree and no code.** Its one item is the state itself, in the main
checkout; its handoff carries `branch: none`.

**The judgement is the `curate` agent's** (`.pi/agents/curate.md`,
`.zcode/agents/curate.md`): the chain's model, in a context that dies with its
report, on a budget. One scope per launch: `notes` once, `plan` once per range
of `## ` headers — the ranges side by side, since each marks only the headers
of its range and ends with a self-check. Its message names the range, the
caller for the marks (`звено №N`) and the list file.

**The link reads reports, not files.** The counts each report claims against
`grep -c '^## .*· ЗАКРЫТО' docs/deepening-plan.md` and the like; three closed
headers against their basis; a `NEEDS_OWNER` first line to «След сессии». A
report without its list file is asked for again, once.

**Then the handoff**, like any link's: `branch: none`; `plan-archive:` the
count; `distill:` the strike list the `notes` report names; notes edits — the
link's own section (what was closed, carried and struck; the sizes before and
after; the owner's questions as one list) and the `EDIT:` proposal of the
`notes` list, when there is one. `link-tail` runs the distill while NOTES.md
is still clean in git, applies the edits, runs both archives, commits NOTES.md
and the run-history files.

**The owner's word decides** what a revision never closes: whether an order
of hers still stands — a list a directive created, a trigger she set. Its
items close by evidence like any other; whether the list stands goes to the
report. When the open part alone is over a bound after the revision, the
link's section says so with the number: the bound is the owner's to move.
