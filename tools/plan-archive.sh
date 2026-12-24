#!/bin/bash
# Move the closed sections of docs/deepening-plan.md into docs/run-history/.
#
# chain-run's housekeeping step for the plan. The plan holds only what is
# open; a section closes where it was closed — its header ends with
# «· ЗАКРЫТО (<caller> — <basis>[; остатки: n, n])» (chain-run, Housekeeping).
# This script moves every such section, whole, from its header to the next
# «## » header, into one run-history file under a header line with the cut
# date. The plan is uncommitted by design, so that file is the only history a
# closed section has. The «остатки» ordinals name the «### » blocks of a closed
# section that are still open: each leaves the section for the plan's
# «## Открытые вопросы — сводка» section, whole, under a provenance header
# («### Из «…»», its own headers one level down) — the archived copy of the
# section is without it, and the ordinals in the archived header say which
# blocks left. A carried block whose provenance header later ends with « —
# закрыто (» leaves the same way: every line ends up archived exactly once.
# Both marks on one header — closed, then «· ЖДЁТ СЛОВА ВЛАДЕЛЬЦА» — mean
# every carried leftover waits for the owner: the mark passes on to their
# provenance headers.
#
#   tools/plan-archive.sh [link-number]
#
#   [link-number]  the link running the housekeeping, for the header line
#
# Anything the script does not recognise is refused with exit 1, every
# violation listed at once, and the plan untouched: a section marked both
# closed and waiting for the owner with nothing to carry, an остатки ordinal
# with no «### » block behind it, blocks to carry and no summary section, a
# closed section holding a block that reads as a leftover («Что осталось»,
# «Отложено», «ждёт») neither carried nor marked closed, a run-history file
# that already exists. Before anything is written the two halves are checked
# against the original line for line, and a mismatch after the write restores
# the original and exits 1 too.
#
# Tests run it on copies: PLAN_ARCHIVE_FROM=<file> and PLAN_ARCHIVE_TO=<dir>
# replace the real paths and skip the main-checkout check.
set -euo pipefail

fail() { echo "plan-archive: $*" >&2; exit 1; }

link="${1:-}"
if [ -n "$link" ]; then
  case "$link" in
    *[!0-9]*) fail "link-number must be a number, got '$link'" ;;
  esac
fi

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
plan="${PLAN_ARCHIVE_FROM:-$root/docs/deepening-plan.md}"
out_dir="${PLAN_ARCHIVE_TO:-$root/docs/run-history}"
if [ -z "${PLAN_ARCHIVE_FROM:-}" ] && [ -f "$root/.git" ]; then
  fail "run it in the main checkout — $root is a worktree"
fi
[ -f "$plan" ] || fail "no docs/deepening-plan.md at $plan"
[ -d "$out_dir" ] || fail "no run-history directory at $out_dir"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cp "$plan" "$tmp/orig"

# The split: every line goes to «kept» or «moved»; the carried blocks are
# appended to the summary section once its last line is written. The checks
# collect every violation before the split is refused.
if ! stats=$(LC_ALL=C awk -v kept="$tmp/kept" -v moved="$tmp/moved" '
  function bad(msg) { print msg > "/dev/stderr"; ne++ }
  /^## / {
    if (s > 0) { end[s] = NR - 1; if (q[s] > 0) qend[s, q[s]] = NR - 1 }
    s++
    h2[s] = $0; start[s] = NR; q[s] = 0; secof[NR] = s; line[NR] = $0
    if (index($0, "· ЗАКРЫТО") > 0) closed[s] = 1
    if (index($0, "ЖДЁТ СЛОВА ВЛАДЕЛЬЦА") > 0) owner[s] = 1
    if (index($0, "## Открытые вопросы — сводка") == 1) sum = s
    next
  }
  /^### / {
    q[s]++
    if (q[s] > 1) qend[s, q[s] - 1] = NR - 1
    qstart[s, q[s]] = NR; qh[s, q[s]] = $0
  }
  { secof[NR] = s; line[NR] = $0 }
  END {
    if (s == 0) { print "no «## » section in the plan" > "/dev/stderr"; exit 3 }
    end[s] = NR; if (q[s] > 0) qend[s, q[s]] = NR
    if (closed[sum]) bad("the summary section is never closed")
    nclosed = 0; ncarry = 0; ncc = 0; ne = 0
    for (i = 1; i <= s; i++) {
      if (!closed[i]) continue
      nclosed++
      mine = 0
      p = index(h2[i], "остатки: ")
      if (p == 0) {
        if (owner[i]) bad("closed and waiting for the owner, with no остатки: " h2[i])
        continue
      }
      rest = substr(h2[i], p + length("остатки: "))
      cut = length(rest) + 1
      e = index(rest, ")"); if (e > 0 && e < cut) cut = e
      e = index(rest, " · "); if (e > 0 && e < cut) cut = e
      n = split(substr(rest, 1, cut - 1), a, ",")
      for (j = 1; j <= n; j++) {
        gsub(/ /, "", a[j])
        if (a[j] == "") continue
        if (a[j] !~ /^[0-9]+$/ || a[j] + 0 < 1 || a[j] + 0 > q[i]) {
          bad("остатки names a block the section lacks: " h2[i]); continue
        }
        if (carried[i, a[j] + 0]++) {
          bad("остатки names one block twice: " h2[i]); continue
        }
        ncarry++; mine++
      }
      if (owner[i] && mine == 0) bad("closed and waiting for the owner, with no остатки: " h2[i])
    }
    if (ncarry > 0 && sum == 0)
      bad("остатки to carry, but the plan has no «## Открытые вопросы — сводка» section")
    for (i = 1; i <= s; i++)
      for (j = 1; j <= q[i]; j++)
        if (closed[i] && !carried[i, j] && index(qh[i, j], " — закрыто (") == 0 &&
            qh[i, j] ~ /Что осталось|[Оо]сталось|[Оо]тложен|[Жж]дёт/ && i != sum)
          bad("a closed section holds a leftover not named in остатки: " qh[i, j] \
              "  — in: " substr(h2[i], 1, 90))
    if (ne) exit 3
    if (sum > 0) for (j = 1; j <= q[sum]; j++)
      if (index(qh[sum, j], " — закрыто (") > 0) { cc[sum, j] = 1; ncc++ }
    for (i = 1; i <= NR; i++) {
      sec = secof[i]
      out = kept
      skip = 0
      if (closed[sec]) {
        out = moved
        for (j = 1; j <= q[sec]; j++)
          if (carried[sec, j] && i >= qstart[sec, j] && i <= qend[sec, j]) { skip = 1; break }
      } else if (sum > 0 && sec == sum && q[sec] > 0) {
        for (j = 1; j <= q[sec]; j++)
          if (i >= qstart[sec, j] && i <= qend[sec, j]) { if (cc[sec, j]) out = moved; break }
      }
      if (!skip) print line[i] > out
      if (sum > 0 && sec == sum && i == end[sum])
        for (c = 1; c <= s; c++) {
          if (!closed[c]) continue
          t = h2[c]; sub(/^## /, "", t); sub(/ · ЗАКРЫТО.*$/, "", t)
          for (j = 1; j <= q[c]; j++) {
            if (!carried[c, j]) continue
            print "### Из «" t "»" (owner[c] ? " · ЖДЁТ СЛОВА ВЛАДЕЛЬЦА" : "") > out
            for (k = qstart[c, j]; k <= qend[c, j]; k++) {
              l = line[k]; sub(/^### /, "#### ", l); print l > out
            }
          }
        }
    }
    printf "closed=%d carried=%d closed_carried=%d\n", nclosed, ncarry, ncc
  }' "$tmp/orig"); then
  fail "the plan is not in the shape the script expects — nothing was written"
fi
eval "$stats"
[ "$closed" -gt 0 ] || [ "$closed_carried" -gt 0 ] || {
  echo "nothing to archive: no section is marked closed"
  exit 0
}

# Both halves must be what their names say before anything is written.
# Together they are the original line for line — provenance headers aside,
# and a carried block's headers one level down.
norm() { LC_ALL=C grep -v '^### Из «' | LC_ALL=C sed 's/^#### /### /' | LC_ALL=C sort; }
h2_all=$(grep -c '^## ' "$tmp/orig") || true
h2_kept=$(grep -c '^## ' "$tmp/kept") || true
h2_moved=$(grep -c '^## ' "$tmp/moved") || true
h2_closed_kept=$(grep -c '^## .*· ЗАКРЫТО' "$tmp/kept") || true
[ "$h2_kept" -eq $((h2_all - closed)) ] || fail "the kept half holds $h2_kept sections, expected $((h2_all - closed))"
[ "$h2_moved" -eq "$closed" ] || fail "the moved half holds $h2_moved sections, not $closed"
[ "$h2_closed_kept" -eq 0 ] || fail "a closed section stayed in the kept half"
cmp -s <(head -n 1 "$tmp/kept") <(head -n 1 "$tmp/orig") ||
  fail "the cut would take the plan's first line"
if ! cmp -s <(cat "$tmp/kept" "$tmp/moved" | norm) <(norm < "$tmp/orig"); then
  fail "the two halves together are not the original — nothing was written"
fi

month=$(date +%Y-%m)
k=1
while [ -e "$out_dir/$month-deepening-plan-$k.md" ]; do k=$((k + 1)); done
name="$month-deepening-plan-$k.md"
target="$out_dir/$name"
if [ -n "$link" ]; then
  header="# Archived from docs/deepening-plan.md $(date +%Y-%m-%d) (chain-run housekeeping, звено №$link)"
else
  header="# Archived from docs/deepening-plan.md $(date +%Y-%m-%d) (chain-run housekeeping)"
fi

{ printf '%s\n\n' "$header"; cat "$tmp/moved"; } > "$target"
cp "$tmp/kept" "$plan"

# After the move: the kept half is the new plan, the moved half the archive's body.
if ! cmp -s "$tmp/kept" "$plan" || ! cmp -s "$tmp/moved" <(tail -n +3 "$target"); then
  cp "$tmp/orig" "$plan"
  rm -f "$target"
  fail "the written halves differ from the planned ones — the plan is restored"
fi

echo "archived $closed section(s) and $closed_carried carried block(s) to docs/run-history/$name"
echo "carried $carried open block(s) into «Открытые вопросы — сводка»"
echo "docs/deepening-plan.md: $(wc -c < "$tmp/orig" | tr -d ' ') -> $(wc -c < "$plan" | tr -d ' ') bytes"
