#!/bin/sh
# Runs the KOReader app on this computer against a pretend eros: a file for the panel, a
# FIFO for the touch screen and keys, folders for the light and the battery.
#
#   apps/koreader/sim.sh [-a] [-K] [-s SCRIPT] [-o OUT.png] [-t SECONDS] [-k DIR] [BOOK]
#
#   (default)   upstream's x86_64 build with the overlay (apps/koreader/build.sh host),
#               started by the launcher as Rosie starts it
#   -a          the ARM package itself (apps/koreader/build.sh) under qemu-arm
#               ($QEMU_ARM, default qemu-arm-static or qemu-arm), with its own glibc
#   -K          pretend Rosie's on-screen keyboard is there: KOReader's requests for it
#               (ROSIE_KEYBOARD) are collected in OUT.png.kbd, and KOReader leaves the
#               keyboard's rows empty; type with `soft` steps in the script
#   -s SCRIPT   input to play, see sim/tools.py (default: none)
#   -o OUT.png  the panel at the end, upright (default target/koreader/sim.png);
#               OUT.png.log lists the panel updates, OUT.png.txt is KOReader's output
#   -t SECONDS  how long to let it run before asking it to leave (default 12); a run
#               that leaves by itself (a `key 114`, Home, in the script) ends then
#   -k DIR      keep the pretend device in DIR (its data folder too) instead of a
#               folder that is thrown away
#   BOOK        a file to open, as ROSIE_OPEN (`-` for a small EPUB made here)
#
# It ends KOReader with SIGTERM, as Rosie does; the exit code is KOReader's. Under
# qemu-arm the signal does not arrive the way it does on a kernel (qemu keeps signals to
# itself, and KOReader reads this one through a signalfd): end such a run with Home.
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
W=${KOREADER_WORK:-$ROOT/target/koreader}
TREE=$W/tree

arm=0
kbd=0
script=
out=$W/sim.png
secs=12
keep=
while getopts "aKs:o:t:k:" o; do
    case $o in
    a) arm=1 ;;
    K) kbd=1 ;;
    s) script=$OPTARG ;;
    o) out=$OPTARG ;;
    t) secs=$OPTARG ;;
    k) keep=$OPTARG ;;
    *) exit 2 ;;
    esac
done
shift $((OPTIND - 1))
book=${1:-}

if [ -n "$keep" ]; then
    D=$keep
    mkdir -p "$D"
else
    D=$(mktemp -d)
    trap 'rm -rf "$D"' EXIT
fi
rm -rf "$D/input" "$D/sys" "$D/app"
mkdir -p "$D/input" "$D/sys/backlight/frontlight-a" "$D/sys/backlight/frontlight-b" \
    "$D/sys/power_supply/axp20x-battery" "$D/data" "$D/books/eros/rosie" "$D/app"
python3 -c "import sys; open(sys.argv[1], 'wb').write(b'\xff' * (1200 * 825))" "$D/fb"
mkfifo "$D/input/event0"
for b in a b; do
    echo 0 >"$D/sys/backlight/frontlight-$b/brightness"
    echo 255 >"$D/sys/backlight/frontlight-$b/max_brightness"
done
echo 73 >"$D/sys/power_supply/axp20x-battery/capacity"
echo Discharging >"$D/sys/power_supply/axp20x-battery/status"
echo freeze >"$D/sys/power_state"
echo 3600 >"$D/books/eros/rosie/utc_offset"
if [ "$book" = - ]; then
    book=$D/books/test.epub
    python3 "$HERE/sim/tools.py" book "$book"
fi
: >"$out.log"

export EROS_FB_DEV="$D/fb" EROS_FB_LOG="$out.log" EROS_INPUT_DIR="$D/input"
export EROS_BACKLIGHT_DIR="$D/sys/backlight" EROS_POWER_SUPPLY_DIR="$D/sys/power_supply"
export EROS_POWER_STATE="$D/sys/power_state" EROS_SLEEP_HOOK="$D/none"
export ROSIE_APP_ID=eros.koreader ROSIE_APP_DATA="$D/data" ROSIE_BOOKS="$D/books" ROSIE_PLATFORM=sim
[ -n "$book" ] && export ROSIE_OPEN="$book"
unset ROSIE_KEYBOARD
reader=
if [ "$kbd" = 1 ]; then
    rm -f "$D/kbd"
    mkfifo "$D/kbd"
    # Held open for reading and writing, so it is there before KOReader looks for it
    # and does not end when KOReader closes its end.
    cat <>"$D/kbd" >"$out.kbd" &
    reader=$!
    export ROSIE_KEYBOARD="$D/kbd"
fi

if [ "$arm" = 1 ]; then
    QEMU=${QEMU_ARM:-$(command -v qemu-arm-static || command -v qemu-arm || true)}
    [ -n "$QEMU" ] || {
        echo "sim.sh -a needs qemu-arm (set QEMU_ARM)" >&2
        exit 1
    }
    [ -d "$TREE/koreader" ] || {
        echo "run apps/koreader/build.sh first" >&2
        exit 1
    }
    # The launcher's part, by hand: qemu-arm runs one program, it cannot start the
    # launcher's children.
    cd "$TREE/koreader"
    export KO_HOME="$ROSIE_APP_DATA" LUA_INIT=@eros/init.lua LC_ALL=C TZ="<+0100>-1:00:00"
    export STARDICT_DATA_DIR="$ROSIE_BOOKS/dictionaries"
    set -- "$QEMU" "$TREE/glibc/ld-linux-armhf.so.3" --library-path "$TREE/koreader/libs:$TREE/glibc" \
        ./luajit reader.lua ${book:+"$book"}
else
    [ -d "$W/host-tree" ] || {
        echo "run apps/koreader/build.sh host first" >&2
        exit 1
    }
    # As installed: the launcher and the payload, which the launcher unpacks first.
    cp "$W/host-payload.tar.gz" "$D/app/payload.tar.gz"
    mkdir -p "$D/app/bin"
    cp "$W/host-launcher" "$D/app/bin/koreader"
    export ROSIE_APP_DIR="$D/app" EROS_KOREADER_LOADER=none
    # eros's tar is busybox's without gzip. One that knows -z would hide a launcher that
    # asks for it (2026.7.100 did, and could not unpack itself on the device).
    mkdir -p "$D/bin"
    cat >"$D/bin/tar" <<EOF
#!/bin/sh
case "\$1" in *z*) echo "tar: unrecognized option: z" >&2; exit 1 ;; esac
exec $(command -v tar) "\$@"
EOF
    chmod +x "$D/bin/tar"
    export PATH="$D/bin:$PATH"
    set -- "$D/app/bin/koreader"
fi

"$@" >"$out.txt" 2>&1 &
pid=$!
if [ -n "$script" ]; then
    SIM_FB="$D/fb" python3 "$HERE/sim/tools.py" play "$D/input/event0" "$script" $([ "$arm" = 1 ] && echo arm) &
    player=$!
fi
# Until it leaves by itself (a Home key in the script) or the time is up.
n=0
while kill -0 "$pid" 2>/dev/null && [ "$n" -lt $((secs * 5)) ]; do
    sleep 0.2
    n=$((n + 1))
done
[ -n "$script" ] && kill "$player" 2>/dev/null || true
code=0
if kill -0 "$pid" 2>/dev/null; then
    kill -TERM "$pid"
    # Rosie gives an app two seconds; an emulated one gets some more.
    n=0
    while kill -0 "$pid" 2>/dev/null && [ "$n" -lt 50 ]; do
        sleep 0.2
        n=$((n + 1))
    done
    if kill -0 "$pid" 2>/dev/null; then
        echo "sim: KOReader did not leave on SIGTERM; killed" >&2
        kill -KILL "$pid"
    fi
fi
wait "$pid" || code=$?
[ -n "$reader" ] && kill "$reader" 2>/dev/null || true
python3 "$HERE/sim/tools.py" png "$D/fb" "$out"
echo "sim: KOReader left with code $code; $out, $(wc -l <"$out.log") panel updates"
exit "$code"
