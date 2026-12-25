#!/bin/sh
# Tries the built app before anybody gets it: starts KOReader against a pretend eros
# (sim.sh), has it open a book, turn a page, type with Rosie's keyboard, open its menu and leave on the Home key, and
# fails unless all of that happened.
#
#   apps/koreader/smoke.sh        upstream's x86_64 build with the overlay (build.sh host)
#   apps/koreader/smoke.sh -a     the ARM package's own files under qemu-arm (build.sh)
#   SMOKE_OUT=dir                 where the picture and the logs go (default target/koreader)
#
# This is what stands between a new upstream release and the store: the "koreader"
# workflow commits the new release only after both runs pass, and the release workflow
# runs the ARM one again on what it publishes.
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
OUT=${SMOKE_OUT:-$ROOT/target/koreader}
mkdir -p "$OUT"
name=smoke-host
[ "${1:-}" = -a ] && name=smoke-arm
png=$OUT/$name.png

fail() {
    echo "smoke: $*" >&2
    echo "--- KOReader's output (end) ---" >&2
    tail -n 40 "$png.txt" >&2 || true
    exit 1
}

code=0
EROS_TEST_INPUT=1 "$HERE/sim.sh" -K "$@" -t 240 -s "$HERE/sim/smoke.txt" -o "$png" - || code=$?
[ "$code" = 0 ] || fail "KOReader left with code $code"
grep -q "stack traceback" "$png.txt" && fail "KOReader reported an error"
grep -q "Tearing down UIManager with exit code: 0" "$png.txt" || fail "KOReader did not close down by itself"
# The keyboard is Rosie's: asked for, typed through, given back, and none of KOReader's.
grep -q "^show 800 1" "$png.kbd" || fail "Rosie's keyboard was not asked for"
grep -q "^hide" "$png.kbd" || fail "Rosie's keyboard was not given back"
grep -q "eros test: typed \[hi\]" "$png.txt" || fail "what Rosie's keyboard typed did not arrive"
# Two for the first picture, then the page turn and the menu.
updates=$(wc -l <"$png.log")
[ "$updates" -ge 5 ] || fail "only $updates panel updates: the page turn or the menu did not happen"
grep -q "waveform 2 flags 1" "$png.log" || fail "no flashing update was sent"
echo "smoke: passed ($name: $updates panel updates, picture in $png)"
