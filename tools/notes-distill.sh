#!/bin/bash
# Strike listed paragraphs out of the permanent sections of NOTES.md.
#
# chain-run's housekeeping step for the permanent sections of NOTES.md (the
# convention, the directives and the three knowledge sections — everything
# above the first link section). The `curate` agent decides what is finished
# and leaves a list; this script takes the paragraphs out. NOTES.md is
# committed, so a struck paragraph stays in git: nothing else is archived.
#
#   tools/notes-distill.sh <list-file> [link-number]
#
#   <list-file>    one paragraph per line: the first 12–60 characters of its
#                  first line, copied exactly
#   [link-number]  the link running the housekeeping
#
# A paragraph is a block of consecutive non-blank lines. Refused, with
# NOTES.md untouched (exit 1): a NOTES.md already modified in git, an empty
# list, a prefix shorter than 12 characters, one that starts «## », «# NOTES»
# or «**Директива владельца», one that starts no paragraph above the first
# link section, or more than one that differ (identical copies are struck
# together). Before anything is written the kept half and
# the struck half are checked against the original line for line; a mismatch
# after the write restores the original and exits 1 too.
#
# Tests run it on copies: NOTES_DISTILL_FROM=<file> replaces the real path
# and skips the git check.
set -euo pipefail

fail() { echo "notes-distill: $*" >&2; exit 1; }

list="${1:-}"
link="${2:-}"
[ -n "$list" ] || fail "usage: tools/notes-distill.sh <list-file> [link-number]"
[ -f "$list" ] || fail "no list at $list"
if [ -n "$link" ]; then
  case "$link" in
    *[!0-9]*) fail "link-number must be a number, got '$link'" ;;
  esac
fi

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
notes="${NOTES_DISTILL_FROM:-$root/NOTES.md}"
[ -f "$notes" ] || fail "no NOTES.md at $notes"
if [ -z "${NOTES_DISTILL_FROM:-}" ]; then
  [ -f "$root/.git" ] && fail "run it in the main checkout — $root is a worktree"
  dirty=$(git -C "$root" status --short NOTES.md)
  [ -z "$dirty" ] || fail "NOTES.md is modified in git — commit or restore it first: $dirty"
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cp "$notes" "$tmp/orig"

# The list is read first, then NOTES.md: every line goes to «kept» or
# «struck» by the paragraph it belongs to.
if ! stats=$(LC_ALL=C awk -v struck="$tmp/struck" -v kept="$tmp/kept" '
  function para_text(j,   t, k) { t = ""; for (k = pstart[j]; k <= pend[j]; k++) t = t line[k] "\n"; return t }
FNR == NR { if ($0 != "") { n++; pref[n] = $0 }; next }
  /^# NOTES — Обзор №/ { if (linkstart == 0) linkstart = FNR }
  {
    line[FNR] = $0
    blank = ($0 ~ /^[[:space:]]*$/)
    if (!blank && (FNR == 1 || prevblank)) { np++; pstart[np] = FNR }
    if (blank && np > 0 && pend[np] == 0) pend[np] = FNR - 1
    prevblank = blank
  }
  END {
    if (linkstart == 0) linkstart = FNR + 1
    if (np > 0 && pend[np] == 0) pend[np] = FNR
    for (i = 1; i <= n; i++) {
      p = pref[i]
      if (length(p) < 12) { print "a prefix shorter than 12 characters: " p > "/dev/stderr"; exit 3 }
      if (p ~ /^## / || index(p, "# NOTES") == 1 || index(p, "**Директива владельца") == 1) {
        print "never struck: " p > "/dev/stderr"; exit 3
      }
      m = 0
      for (j = 1; j <= np; j++)
        if (pstart[j] < linkstart && index(line[pstart[j]], p) == 1) { m++; hit[m] = j }
      if (m == 0) { print "starts no paragraph above the link sections: " p > "/dev/stderr"; exit 3 }
      same = 1
      for (x = 2; x <= m && same; x++) if (para_text(hit[1]) != para_text(hit[x])) same = 0
      if (!same) { print "starts " m " different paragraphs: " p > "/dev/stderr"; exit 3 }
      for (x = 1; x <= m; x++) if (!(hit[x] in gone)) { gone[hit[x]] = 1; ns++ }
    }
    cur = 0
    for (i = 1; i <= FNR; i++) {
      if (cur < np && i == pstart[cur + 1]) cur++
      out = (cur in gone) ? struck : kept
      print line[i] > out
    }
    printf "listed=%d struck=%d linkstart=%d\n", n, ns, linkstart
  }' "$list" "$tmp/orig"); then
  fail "the list does not fit NOTES.md — nothing was written"
fi
eval "$stats"
[ "$listed" -gt 0 ] || fail "the list is empty"
[ "$struck" -gt 0 ] || { echo "nothing to strike"; exit 0; }

# Both halves must be what their names say before anything is written.
count() { LC_ALL=C grep -c "$1" "$2" || true; }
for pat in '^## ' '^\*\*Директива владельца'; do
  [ "$(count "$pat" "$tmp/kept")" -eq "$(count "$pat" "$tmp/orig")" ] ||
    fail "the cut would take a line matching $pat"
done
if ! cmp -s <(cat "$tmp/kept" "$tmp/struck" | LC_ALL=C sort) <(LC_ALL=C sort < "$tmp/orig"); then
  fail "the two halves together are not the original — nothing was written"
fi
# The link sections are untouched when the tail from the first one is the
# same text — in the kept half it starts as many lines earlier as were struck.
orig_lines=$(wc -l < "$tmp/orig" | tr -d ' ')
kept_lines=$(wc -l < "$tmp/kept" | tr -d ' ')
if ! cmp -s <(tail -n "+$((linkstart - orig_lines + kept_lines))" "$tmp/kept") <(tail -n "+$linkstart" "$tmp/orig"); then
  fail "the cut would touch the link sections"
fi

cp "$tmp/kept" "$notes"
if ! cmp -s "$tmp/kept" "$notes"; then
  cp "$tmp/orig" "$notes"
  fail "the written half differs from the planned one — NOTES.md is restored"
fi

echo "struck $struck paragraph(s) from the permanent sections of NOTES.md (full text in git: $(git -C "$root" rev-parse --short HEAD 2>/dev/null || echo HEAD):NOTES.md)"
echo "NOTES.md: $(wc -c < "$tmp/orig" | tr -d ' ') -> $(wc -c < "$notes" | tr -d ' ') bytes"
