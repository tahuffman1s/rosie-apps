#!/bin/sh
# Runs Inkfiend in the sim with a script: apps/inkfiend/sim/run.sh <script> <books folder> [out.png]
# The books folder holds the WAD files (none come with the app). INKFIEND_TRACE=1 prints what
# goes to the panel; INKFIEND_DUMP=<file> writes the engine's last picture and palette, raw.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
data=$(mktemp -d)
cargo build --release -p rosie-inkfiend --manifest-path "$root/Cargo.toml"
ROSIE_PLATFORM=sim ROSIE_APP_DATA="$data" ROSIE_BOOKS="$2" ROSIE_SIM_SCRIPT="$1" \
    ROSIE_SIM_OUT="${3:-out.png}" "$root/target/release/inkfiend"
