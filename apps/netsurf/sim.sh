#!/bin/sh
# Runs the host build of the NetSurf app (apps/netsurf/build.sh host) on a pretend panel.
#
#   apps/netsurf/sim.sh <url, or "" for the start page> <out.pgm> [seconds]
#
# The screen is written to <out.pgm> (825x1200, grey) each time the browser shows something,
# and <out.pgm>.log gets a line per e-ink update ("full"/"part" x y w h). Input: set
# EROS_INPUT_DIR to a folder holding a FIFO named event0 and write `struct input_event`
# records to it (multitouch protocol B, or key codes as on the device).
set -eu
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
APP=${NETSURF_WORK:-$ROOT/target/netsurf}/host-app
[ -x "$APP/bin/netsurf" ] || { echo "run apps/netsurf/build.sh host first" >&2; exit 1; }
url=${1-}
out=${2:?out.pgm}
secs=${3:-10}
# the app's data folder: a fresh one, unless ROSIE_APP_DATA names one to keep
if [ -n "${ROSIE_APP_DATA:-}" ]; then
    data=$ROSIE_APP_DATA
else
    data=$(mktemp -d)
    trap 'rm -rf "$data"' EXIT
fi
: "${EROS_INPUT_DIR:=$data}"
export EROS_INPUT_DIR
cd "$APP"
ROSIE_APP_DIR=$APP ROSIE_APP_DATA=$data EROS_FB_SIM=$out timeout "$secs" bin/netsurf -f eros ${url:+"$url"} || [ $? = 124 ]
