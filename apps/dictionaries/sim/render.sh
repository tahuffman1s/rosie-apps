#!/bin/sh
# Usage: apps/dictionaries/sim/render.sh OUTDIR   (from the repository root)
# Renders every demo scene of the Dictionaries app in the simulator (seeded data, no network).
set -e
out="${1:?usage: render.sh OUTDIR}"
mkdir -p "$out"
cargo build -q -p rosie-dictionaries --bin dictionaries
for s in home language detail detail-installed installed progress lookup licence nospace remove offline; do
    root=$(mktemp -d)
    DICTIONARIES_DEMO=$s ROSIE_PLATFORM=sim ROSIE_SIM_ROOT="$root" ROSIE_APP_DATA="$root/data" \
        ROSIE_SIM_SCRIPT=apps/dictionaries/sim/scene.txt ROSIE_SIM_OUT="$out/dictionaries-$s.png" \
        ./target/debug/dictionaries >/dev/null
    rm -rf "$root"
done
