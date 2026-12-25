#!/bin/sh
# Tries the built engine with the app before anybody gets it: opens a page of sim/site.py,
# follows a link, scrolls and types, and fails unless all of that arrived at the site and
# the page is on the panel.
#
#   apps/chromium/smoke.sh       after build.sh payload
#   SMOKE_OUT=dir                where the pictures and logs go (default target/chromium)
#
# This is what stands between a new upstream release and the store (chromium.yml).
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
OUT=${SMOKE_OUT:-${CHROMIUM_WORK:-$ROOT/target/chromium}}
mkdir -p "$OUT"

rm -f "${OUT:?}/smoke.port" "${OUT:?}/smoke.log"
: >"$OUT/smoke.log"
python3 "$HERE/sim/site.py" "$OUT/smoke.port" "$OUT/smoke.log" &
site=$!
trap 'kill "$site" 2>/dev/null || true' EXIT
n=0
while [ ! -s "$OUT/smoke.port" ]; do
    n=$((n + 1))
    [ "$n" -lt 100 ] || { echo "smoke: the site did not start" >&2; exit 1; }
    sleep 0.1
done
url=http://127.0.0.1:$(cat "$OUT/smoke.port")/

fail() {
    echo "smoke: $*" >&2
    echo "--- what the site was asked for ---" >&2
    cat "$OUT/smoke.log" >&2
    echo "--- the app and the engine (end) ---" >&2
    tail -n 30 "$OUT"/smoke-*.png.txt >&2 || true
    exit 1
}
asked() { grep -qE "^$1" "$OUT/smoke.log"; }

"$HERE/sim.sh" -s "$HERE/sim/first.txt" -o "$OUT/smoke-first.png" "$url" || fail "the app did not leave well"
asked '/drawn\?width=550&dpr=1\.5	' || fail "the page's script did not run, or the page is not 550 wide at 150 %"
asked '/scrolled\?y=[1-9]' || fail "the page key did not move the page"
asked '/scrolled\?y=0' || fail "the page key did not move it back"
grep -q 'agent=.*Headless' "$OUT/smoke.log" && fail "it calls itself a robot"

"$HERE/sim.sh" -s "$HERE/sim/second.txt" -o "$OUT/smoke-second.png" "$url" || fail "the app did not leave well"
asked '/second	cookie=seen=yes' || fail "the tap did not follow the link, or the cookie is gone"
asked '/typed\?hi&' || fail "what was typed did not arrive"
[ "$(grep -c '^/drawn' "$OUT/smoke.log")" -ge 3 ] || fail "the arrow did not go back to the first page"

# The box that the first page's script draws, black beside white, just below the bar.
python3 "$HERE/sim/look.py" "$OUT/smoke-first.png" || fail "the page is not on the panel"
echo "smoke: passed (pictures in $OUT)"
