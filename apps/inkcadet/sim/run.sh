#!/bin/sh
# Runs Inkcadet in the sim with a script: apps/inkcadet/sim/run.sh <script> <books folder> [out.png]
# The books folder holds your own PINBALL.DAT or CADET.DAT (none comes with the app).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
data=$(mktemp -d)
cargo build --release -p rosie-inkcadet --manifest-path "$root/Cargo.toml"
ROSIE_PLATFORM=sim ROSIE_APP_DATA="$data" ROSIE_BOOKS="$2" ROSIE_SIM_SCRIPT="$1" \
    ROSIE_SIM_OUT="${3:-out.png}" "$root/target/release/inkcadet"
