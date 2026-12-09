#!/bin/bash
# Move the oldest link sections out of NOTES.md into docs/run-history/.
#
# chain-run's compaction step. NOTES.md holds the permanent sections, the
# convention section («След сессии») and, newest first, one section per link
# («# NOTES — Обзор №N …»), separated by «---». When more than five link
# sections have accumulated, the oldest leave: whole, from their header to the
# next separator, into one run-history file under a header line with the cut
# date. Done by hand this was eight requests of cut-and-append with an
# assertion script per attempt (звено №89); done here it is one call, checked
# before anything is written and again after.
#
#   tools/notes-archive.sh <count> [link-number]
#
#   <count>        how many of the oldest link sections to move; the newest
#                  section always stays
#   [link-number]  the link compacting, for the header line
#
# Anything the script does not recognise — no separator in front of the first
# moved section, a header count that does not add up, a run-history file that
# already exists — is refused with exit 1 and NOTES.md untouched. A mismatch
# after the write restores the original and exits 1 too.
#
# Tests run it on copies: NOTES_ARCHIVE_FROM=<file> and NOTES_ARCHIVE_TO=<dir>
# replace the real paths and skip the main-checkout check.
set -euo pipefail

fail() { echo "notes-archive: $*" >&2; exit 1; }

count="${1:-}"
link="${2:-}"
case "$count" in
  ''|*[!0-9]*) fail "usage: tools/notes-archive.sh <count> [link-number]" ;;
esac
[ "$count" -ge 1 ] || fail "count must be at least 1"
if [ -n "$link" ]; then
  case "$link" in
    *[!0-9]*) fail "link-number must be a number, got '$link'" ;;
  esac
fi

here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
notes="${NOTES_ARCHIVE_FROM:-$root/NOTES.md}"
out_dir="${NOTES_ARCHIVE_TO:-$root/docs/run-history}"
if [ -z "${NOTES_ARCHIVE_FROM:-}" ] && [ -f "$root/.git" ]; then
  fail "run it in the main checkout — $root is a worktree"
fi
[ -f "$notes" ] || fail "no NOTES.md at $notes"
[ -d "$out_dir" ] || fail "no run-history directory at $out_dir"

# Link sections are told from the permanent sections' own header
# («# NOTES — qwe, …») by «Обзор №»; they sit newest first.
headers=$(grep -n '^# NOTES — Обзор №' "$notes" | cut -d: -f1)
total=$(printf '%s\n' "$headers" | grep -c .) || true
[ "$total" -gt "$count" ] ||
  fail "$total link section(s) in NOTES.md, asked to move $count — the newest stays"

# The first moved section is the (total − count + 1)-th; the cut begins at the
# separator in front of it — «---», with blank lines around it (one or two:
# the links vary) — and the kept head above it ends the way the file ends
# today: its last content line and one newline.
start=$(printf '%s\n' "$headers" | sed -n "$((total - count + 1))p")
sep=$((start - 1))
while [ "$sep" -ge 1 ] && [ -z "$(sed -n "${sep}p" "$notes")" ]; do
  sep=$((sep - 1))
done
[ "$(sed -n "${sep}p" "$notes")" = "---" ] || fail "no «---» separator above line $start"
kept_lines=$((sep - 1))
while [ "$kept_lines" -ge 1 ] && [ -z "$(sed -n "${kept_lines}p" "$notes")" ]; do
  kept_lines=$((kept_lines - 1))
done
[ "$kept_lines" -ge 1 ] || fail "nothing would stay in NOTES.md"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cp "$notes" "$tmp/orig"

head -n "$kept_lines" "$tmp/orig" > "$tmp/kept"
tail -n "+$start" "$tmp/orig" > "$tmp/moved"

# Both halves must be what their names say before anything is written.
moved=$(grep -c '^# NOTES — Обзор №' "$tmp/moved") || true
[ "$moved" -eq "$count" ] || fail "the moved tail holds $moved link section(s), not $count"
grep -q '^## След сессии' "$tmp/kept" || fail "the cut would take the convention section"
grep -q '^# NOTES — Обзор №' "$tmp/kept" || fail "the cut would take every link section"
if grep -q '^## След сессии' "$tmp/moved"; then
  fail "the moved tail holds the convention section"
fi

# The run-history file is named by the month of the cut and the link numbers
# moved — the convention of the files already there.
numbers=$(grep '^# NOTES — Обзор №' "$tmp/moved" | sed -E 's/^# NOTES — Обзор №([0-9]+).*/\1/')
first=$(printf '%s\n' "$numbers" | head -n 1)
last=$(printf '%s\n' "$numbers" | tail -n 1)
case "$first$last" in
  *[!0-9]*) fail "cannot read the link numbers from the moved headers" ;;
esac
month=$(date +%Y-%m)
if [ "$first" = "$last" ]; then
  name="$month-links-$first.md"
else
  name="$month-links-$last-$first.md"
fi
target="$out_dir/$name"
[ ! -e "$target" ] || fail "$target already exists"
if [ -n "$link" ]; then
  header="# Archived from NOTES.md $(date +%Y-%m-%d) (chain-run compaction, звено №$link)"
else
  header="# Archived from NOTES.md $(date +%Y-%m-%d) (chain-run compaction)"
fi

{ printf '%s\n\n' "$header"; cat "$tmp/moved"; } > "$target"
cp "$tmp/kept" "$notes"

# After the move: the kept head is the old head, the archived body the old tail.
if ! cmp -s "$tmp/kept" "$notes" || ! cmp -s "$tmp/moved" <(tail -n +3 "$target"); then
  cp "$tmp/orig" "$notes"
  rm -f "$target"
  fail "the written halves differ from the planned ones — NOTES.md restored"
fi

echo "archived $count link section(s) №$first..№$last to docs/run-history/$name"
echo "NOTES.md: $total -> $((total - count)) link sections, $(wc -l < "$tmp/orig" | tr -d ' ') -> $(wc -l < "$notes" | tr -d ' ') lines"
