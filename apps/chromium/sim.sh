#!/bin/sh
# Runs the app on this computer: the app itself built for it, on Rosie's simulated panel,
# with the ARM engine of build.sh payload under qemu-arm.
#
#   apps/chromium/sim.sh [-s SCRIPT] [-o OUT.png] [-k DIR] [ADDRESS]
#
#   -s SCRIPT   what is tapped and typed (Rosie's docs/apps.md, "Running on the computer");
#               `wait` takes real time here. Default: wait 60 s
#   -o OUT.png  the panel at the end (default target/chromium/sim.png); what the app and the
#               engine say goes to OUT.png.txt
#   -k DIR      keep the app's data in DIR instead of a folder that is thrown away
#   ADDRESS     what to open, as ROSIE_OPEN
#
# QEMU_ARM names qemu-arm if it is not in the path. The engine is some thirty times slower
# than on this computer: be patient with it.
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
W=${CHROMIUM_WORK:-$ROOT/target/chromium}
script=
out=$W/sim.png
keep=
while getopts "s:o:k:" o; do
    case $o in
    s) script=$OPTARG ;;
    o) out=$OPTARG ;;
    k) keep=$OPTARG ;;
    *) exit 2 ;;
    esac
done
shift $((OPTIND - 1))

QEMU=${QEMU_ARM:-$(command -v qemu-arm || command -v qemu-arm-static || true)}
[ -n "$QEMU" ] || { echo "sim.sh needs qemu-arm (set QEMU_ARM)" >&2; exit 1; }
[ -x "$W/tree/headless_shell" ] || { echo "run apps/chromium/build.sh payload first" >&2; exit 1; }
(cd "$ROOT" && cargo build -q --locked -p eros-chromium)

tmp=$(mktemp -d)
trap 'rm -rf "${tmp:?}"' EXIT
data=${keep:-$tmp/data}
# The loader's path in the engine is the one on the device; qemu looks for it in here.
app=$tmp/root/mnt/ext1/eros/apps/eros.chromium
mkdir -p "$app" "$data" "$tmp/books"
ln -s "$W/tree" "$app/engine"
cp "$W/tree/version" "$app/chromium-version"
[ -n "$script" ] || { script=$tmp/script; echo "wait 60000" >"$script"; }

export ROSIE_PLATFORM=sim ROSIE_APP_ID=eros.chromium ROSIE_APP_DIR="$app" ROSIE_APP_DATA="$data" ROSIE_BOOKS="$tmp/books"
export ROSIE_SIM_ROOT="$tmp/sim" ROSIE_SIM_OUT="$out" ROSIE_SIM_SCRIPT="$script"
export EROS_CHROMIUM_REAL_TIME=1 EROS_CHROMIUM_RUNNER="$QEMU -L $tmp/root"
[ $# -eq 0 ] || export ROSIE_OPEN="$1"
mkdir -p "$tmp/sim"
code=0
"${CARGO_TARGET_DIR:-$ROOT/target}/debug/chromium" >"$out.txt" 2>&1 || code=$?
echo "sim: the app left with code $code; $out"
exit "$code"
