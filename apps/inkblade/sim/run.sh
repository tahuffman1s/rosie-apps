#!/bin/sh
# Runs Inkblade in the sim with a script: apps/inkblade/sim/run.sh <script> [out.png]
# INKBLADE_TRACE=1 prints what goes to the panel.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
data=$(mktemp -d)
cargo build -q --release -p rosie-inkblade --manifest-path "$root/Cargo.toml"
ROSIE_PLATFORM=sim ROSIE_APP_DATA="$data" ROSIE_SIM_SCRIPT="$1" \
    ROSIE_SIM_OUT="${2:-out.png}" "$root/target/release/inkblade"
