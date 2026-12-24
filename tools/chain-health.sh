#!/bin/bash
# Measure the run's growing state against its bounds — one command.
#
# chain-run's housekeeping gauge: a link runs it before its handoff is
# written, the first link after a restart runs it before its work is picked,
# and the owner runs it whenever the run looks heavy. One line per place, then
# a verdict:
#
#   ok       everything is under its bound;
#   ARCHIVE  closed plan sections wait for tools/plan-archive.sh (the tail
#            agent runs it from the handoff's plan-archive field);
#   REVISE   a bound is over — the next link takes the housekeeping form
#            (chain-run, Housekeeping).
#
# Exit status: 0 ok, 1 ARCHIVE, 2 REVISE. The bounds are the owner's decision
# of 2026-12-24 and live here and nowhere else; the places without a bound are
# measured for the record.
#
#   tools/chain-health.sh [link-number]
set -euo pipefail

link="${1:-}"

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
plan="$root/docs/deepening-plan.md"
notes="$root/NOTES.md"

# Bounds, in bytes: the plan once its closed sections have left; «След
# сессии»; everything of NOTES.md above the first link section. Set by the
# owner on 2026-12-24 from what the first revision left, with a third of
# headroom — over it, marking alone can bring the file back.
PLAN_OPEN_MAX=$((250 * 1024))
SLED_MAX=$((170 * 1024))
PERMANENT_MAX=$((350 * 1024))

human() {
  awk -v b="$1" 'BEGIN {
    if (b >= 1073741824) printf "%.1fG", b / 1073741824
    else if (b >= 1048576) printf "%.1fM", b / 1048576
    else printf "%.0fK", b / 1024
  }'
}

size_of() { [ -e "$1" ] && du -sk "$1" | awk '{printf "%d", $1 * 1024}' || echo 0; }

# <total bytes> <closed sections> <their bytes> <sections waiting for the owner>
read -r plan_bytes plan_closed plan_closed_bytes plan_owner <<<"$(LC_ALL=C awk '
  /^## / {
    s++
    b = length($0) + 1; total += b
    if (index($0, "· ЗАКРЫТО") > 0) { closed[s] = 1; nc++; cb += b }
    if (index($0, "ЖДЁТ СЛОВА ВЛАДЕЛЬЦА") > 0) no++
    next
  }
  { b = length($0) + 1; total += b; if (closed[s]) cb += b }
  /^### Из / { if (index($0, "ЖДЁТ СЛОВА ВЛАДЕЛЬЦА") > 0) no++ }
  END { printf "%d %d %d %d\n", total, nc, cb, no }' "$plan")"
plan_open=$((plan_bytes - plan_closed_bytes))

# <bytes of «След сессии»> <bytes above the first link section>
read -r sled_bytes perm_bytes <<<"$(LC_ALL=C awk '
  /^## След сессии/ { sled = 1 }
  /^# NOTES — Обзор №/ { link = NR }
  /^## / && $0 !~ /^## След сессии/ { sled = 0 }
  { b = length($0) + 1; if (sled) sb += b; if (!link) pb += b }
  END { printf "%d %d\n", sb, pb }' "$notes")"

chain_run=$(human "$(size_of "$root/.chain-run")")
history_files=$(find "$root/docs/run-history" -type f 2>/dev/null | wc -l | tr -d ' ')
history_size=$(human "$(size_of "$root/docs/run-history")")
worktrees=$(git -C "$root" worktree list 2>/dev/null | awk 'NR > 1 { n = split($1, p, "/"); printf "%s%s", (i++ ? ", " : ""), p[n] }')

if [ -n "$link" ]; then who="звено №$link"; else who="сеанс владельца"; fi
echo "chain health — $who, $(date '+%Y-%m-%d %H:%M')"
echo "  docs/deepening-plan.md    $(human "$plan_bytes"), открытого $(human "$plan_open") / предел $(human "$PLAN_OPEN_MAX"); закрытых секций $plan_closed, ждёт слова владельца $plan_owner"
echo "  NOTES «След сессии»       $(human "$sled_bytes") / предел $(human "$SLED_MAX")"
echo "  NOTES постоянные разделы  $(human "$perm_bytes") / предел $(human "$PERMANENT_MAX")"
echo "  .chain-run/ $chain_run, docs/run-history $history_files файлов ($history_size), worktrees: ${worktrees:-нет} — без предела"

verdict=ok
why_text=""
add_why() { why_text="${why_text:+$why_text; }$1"; }
if [ "$plan_closed" -gt 0 ]; then
  verdict=ARCHIVE
  add_why "план: закрытых секций $plan_closed — tools/plan-archive.sh"
fi
if [ "$plan_open" -gt "$PLAN_OPEN_MAX" ]; then
  verdict=REVISE
  add_why "план: открытого $(human "$plan_open") > $(human "$PLAN_OPEN_MAX")"
fi
if [ "$sled_bytes" -gt "$SLED_MAX" ]; then
  verdict=REVISE
  add_why "«След сессии»: $(human "$sled_bytes") > $(human "$SLED_MAX")"
fi
if [ "$perm_bytes" -gt "$PERMANENT_MAX" ]; then
  verdict=REVISE
  add_why "постоянные разделы NOTES: $(human "$perm_bytes") > $(human "$PERMANENT_MAX")"
fi

if [ "$verdict" = ok ]; then
  echo "verdict: ok"
  exit 0
fi
printf 'verdict: %s — %s\n' "$verdict" "$why_text"
case "$verdict" in
  ARCHIVE) exit 1 ;;
  REVISE) exit 2 ;;
esac
