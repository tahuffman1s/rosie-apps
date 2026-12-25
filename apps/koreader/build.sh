#!/bin/sh
# Builds the KOReader app out of upstream's own release: nothing of KOReader is compiled
# here. See README.md beside this file.
#
#   apps/koreader/build.sh           the package's contents; leaves
#                                      target/<rust target>/release/koreader          the launcher
#                                      target/<rust target>/release/koreader.files/   payload.tar.gz
#                                    which `xtask package` puts into the package with app.toml,
#                                    and target/koreader/tree: koreader/ and glibc/, what the
#                                    payload holds and the launcher unpacks on the device
#   apps/koreader/build.sh host      upstream's build for this computer (x86_64) with the same
#                                    overlay, for apps/koreader/sim.sh: target/koreader/host-tree
#   apps/koreader/build.sh check     what `build.sh` checks at its end, on what is already built
#
# What goes in: upstream's Kobo build of the release named in upstream.env (hard-float
# ARMv7, as eros is), Debian's glibc for armhf (eros has musl and no glibc), the files in
# overlay/ (the eros device layer: they only add, they replace nothing of upstream's), and
# launcher/koreader.c.
#
# Needs: curl, tar, ar, python3, readelf, and the Bootlin toolchain the release workflow
# uses in $TC (default ~/toolchain/<TC_NAME>, else ../eros/third_party/armv7-musl).
# Every download is kept in target/koreader/dl and checked against a sha256 sum.
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
W=${KOREADER_WORK:-$ROOT/target/koreader}
DL=$W/dl
RUST_TARGET=${RUST_TARGET:-armv7-unknown-linux-musleabihf}
OUT=$ROOT/target/$RUST_TARGET/release
FILES=$OUT/koreader.files
# What the payload holds: koreader/ and glibc/.
TREE=$W/tree
# Rosie's store refuses a package that unpacks to more than this (MAX_PACKAGE in
# crates/rosie-app/src/store.rs); what it unpacks is the launcher and the payload.
STORE_LIMIT=$((64 * 1024 * 1024))

# shellcheck disable=SC1091
. "$HERE/upstream.env"
BASE=https://github.com/koreader/koreader/releases/download/$KOREADER_TAG

# Debian 12 (bookworm) armhf, from snapshot.debian.org, where a file stays for good.
DEBIAN=https://snapshot.debian.org/archive/debian/20261201T000000Z/pool/main
LIBC6_DEB=libc6_2.36-9+deb12u14_armhf.deb
LIBC6_SHA256=758c68b92654747025b48476a45c315bf16df1321224abdd9be672bfd120be45
LIBGCC_DEB=libgcc-s1_12.2.0-14+deb12u1_armhf.deb
LIBGCC_SHA256=f58562bf01efd6112b914182147ee149e0d4c90869046e31844da8803669eeb3
# Only for libgcc's copyright file, which Debian keeps in this package.
GCCBASE_DEB=gcc-12-base_12.2.0-14+deb12u1_armhf.deb
GCCBASE_SHA256=aa50f90c440377b9219830ed3e658aedcb0a1c1bb47733eb05cf65545012f563
# What KOReader's programs and libraries take from the system (their DT_NEEDED, checked
# below), and what glibc itself opens by name for host names.
GLIBC_FILES="ld-linux-armhf.so.3 libc.so.6 libm.so.6 libdl.so.2 libpthread.so.0 librt.so.1 libutil.so.1 libresolv.so.2 libgcc_s.so.1"

# Of upstream's Kobo package, what is for Kobo's own system or has no use here:
# its start scripts and Wi-Fi scripts, its screen tools, its updater (Rosie's App Store
# brings updates), and the SSH server (eros has its own).
DROP="koreader.sh nickel.sh enable-wifi.sh disable-wifi.sh obtain-ip.sh release-ip.sh restore-wifi-async.sh
fbink fbdepth tar zsync2 spinning_zsync dropbear dbclient scp sftp-server update_once.marker ota
plugins/SSH.koplugin"
# Upstream's own programs that KOReader starts by name: each becomes <name>.bin with the
# launcher in its place (launcher/koreader.c).
PROGRAMS="sdcv"

mkdir -p "$DL"

# name url sha256
fetch() {
    if [ ! -f "$DL/$1" ]; then
        echo "fetch $1"
        curl -fsSL --retry 5 --retry-delay 5 -o "$DL/$1.part" "$2"
        mv "$DL/$1.part" "$DL/$1"
    fi
    echo "$3  $DL/$1" | sha256sum -c - >/dev/null || {
        echo "sha256 of $1 is $(sha256sum "$DL/$1" | cut -d' ' -f1), expected $3" >&2
        exit 1
    }
}

# The app's version says which upstream release it is: v2026.07.1 is 2026.7.1NN, NN
# counting our own changes to the package of that release (README.md).
check_version() {
    python3 - "$HERE/app.toml" "$KOREADER_TAG" <<'EOF'
import re, sys
toml, tag = sys.argv[1], sys.argv[2]
version = re.search(r'^version\s*=\s*"([^"]+)"', open(toml).read(), re.M).group(1)
m = re.fullmatch(r"v(\d{4})\.(\d{1,2})(?:\.(\d+))?", tag)
if not m:
    sys.exit("upstream.env: KOREADER_TAG %s is not vYYYY.MM[.N]" % tag)
year, month, patch = int(m.group(1)), int(m.group(2)), int(m.group(3) or 0)
a, b, c = (int(x) for x in version.split("."))
if (a, b, c // 100) != (year, month, patch):
    sys.exit("app.toml: version %s is not a build of %s (expected %d.%d.%d to %d.%d.%d)"
             % (version, tag, year, month, patch * 100, year, month, patch * 100 + 99))
EOF
}

# Adds overlay/ to the tree $1. A file of ours that upstream has too stops the build:
# then upstream has changed under us and somebody has to look.
add_overlay() {
    (cd "$HERE/overlay" && find . -type f | sort) | while IFS= read -r f; do
        f=${f#./}
        if [ -e "$1/$f" ]; then
            echo "overlay/$f would replace a file of upstream's $KOREADER_TAG" >&2
            exit 1
        fi
        mkdir -p "$1/$(dirname "$f")"
        cp "$HERE/overlay/$f" "$1/$f"
    done
}

# What the device layer leans on in upstream's Lua. A release that moves one of these
# fails here, with the name, instead of on somebody's device.
check_upstream() {
    python3 - "$1" <<'EOF'
import os, re, sys
tree = sys.argv[1]
want = [
    ("reader.lua", r'require\("setupkoenv"\)'),
    ("frontend/device.lua", r"^local dev = probeDevice\(\)"),
    ("frontend/device/generic/device.lua", r"^function Device:onPowerEvent\(ev\)"),
    ("frontend/device/generic/device.lua", r"^function Device:rescheduleSuspend\("),
    ("frontend/device/generic/powerd.lua", r"^function BasePowerD:read_int_file\("),
    ("frontend/device/input.lua", r"^\s*if self\.input then"),
    ("frontend/device/input.lua", r"^function Input:registerEventAdjustHook\("),
    ("frontend/device/devicelistener.lua", r"^function DeviceListener:onExit\("),
    ("frontend/ui/uimanager.lua", r"^function UIManager:forceRePaint\("),
    ("frontend/ui/widget/virtualkeyboard.lua", r"^function VirtualKeyboard:addKeys\(\)"),
    ("frontend/ui/widget/virtualkeyboard.lua", r"^function VirtualKeyboard:onCloseWidget\(\)"),
    ("frontend/ui/widget/virtualkeyboard.lua", r"^function VirtualKeyboard:addChar\("),
    ("frontend/ui/widget/virtualkeyboard.lua", r"^function VirtualKeyboard:setLayer\("),
    ("frontend/ui/widget/inputdialog.lua", r"^function InputDialog:reinit\(\)"),
    ("frontend/ui/widget/inputdialog.lua", r"^\s+parent = self,"),
    ("frontend/apps/reader/modules/readerview.lua", r"^function ReaderView:onSetRotationMode\("),
    ("frontend/ui/widget/inputtext.lua", r"^function InputText:onCloseKeyboard\(\)"),
    ("frontend/datastorage.lua|datastorage.lua", r'os\.getenv\("KO_HOME"\)'),
    ("frontend/fontlist.lua", r'os\.getenv\("EXT_FONT_DIR"\)'),
    ("frontend/apps/reader/modules/readerdictionary.lua", r'os\.getenv\("STARDICT_DATA_DIR"\)'),
    ("ffi/framebuffer.lua", r"^function fb:refreshFullImp\("),
    ("ffi/blitbuffer.lua", r"getPhysicalRect"),
]
bad = []
for names, pattern in want:
    text = None
    for name in names.split("|"):
        path = os.path.join(tree, name)
        if os.path.isfile(path):
            text = open(path, encoding="utf-8", errors="replace").read()
            break
    if text is None:
        bad.append("%s: not there" % names)
    elif not re.search(pattern, text, re.M):
        bad.append("%s: no %s" % (names, pattern))
if bad:
    sys.exit("upstream's Lua is not what the eros device layer expects:\n  " + "\n  ".join(bad))
EOF
}

# Every library the ARM programs and libraries name is in the package.
check_needed() {
    python3 - "$TREE" <<'EOF'
import os, subprocess, sys
root = sys.argv[1]
have, elfs = set(), []
for d, _dirs, files in os.walk(root):
    for f in files:
        p = os.path.join(d, f)
        with open(p, "rb") as fh:
            if fh.read(4) != b"\x7fELF":
                continue
        elfs.append(p)
        have.add(f)
missing = []
for p in elfs:
    out = subprocess.run(["readelf", "-dW", p], capture_output=True, text=True).stdout
    for line in out.splitlines():
        if "(NEEDED)" in line:
            name = line.split("[", 1)[1].rstrip("]")
            if name not in have:
                missing.append("%s needs %s" % (os.path.relpath(p, root), name))
        if "(SONAME)" in line:
            have.add(line.split("[", 1)[1].rstrip("]"))
# A second pass, now that every soname is known.
missing = [m for m in missing if m.rsplit(" ", 1)[1] not in have]
if missing:
    sys.exit("libraries that are not in the package:\n  " + "\n  ".join(sorted(set(missing))))
print("check: %d ARM files, every library they name is in the package" % len(elfs))
EOF
}

check_all() {
    check_version
    check_upstream "$TREE/koreader"
    check_needed
    file "$OUT/koreader" | grep -q "statically linked" || {
        echo "$OUT/koreader is not statically linked" >&2
        exit 1
    }
    [ "$(cat "$TREE/koreader/git-rev")" = "$KOREADER_TAG" ] || {
        echo "the package holds KOReader $(cat "$TREE/koreader/git-rev"), upstream.env says $KOREADER_TAG" >&2
        exit 1
    }
    size=$(($(stat -c %s "$FILES/payload.tar.gz") + $(stat -c %s "$OUT/koreader") + 65536))
    [ "$size" -le "$STORE_LIMIT" ] || {
        echo "the package would unpack to $size bytes; Rosie's store takes $STORE_LIMIT at most" >&2
        exit 1
    }
}

toolchain() {
    TC=${TC:-$HOME/toolchain/armv7-eabihf--musl--stable-2026.08-1}
    [ -x "$TC/bin/arm-linux-gcc" ] || TC=$ROOT/../eros/third_party/armv7-musl
    [ -x "$TC/bin/arm-linux-gcc" ] || {
        echo "no armv7 musl toolchain: set TC (see .github/workflows/release.yml)" >&2
        exit 1
    }
}

# data.tar.* of a .deb into a fresh folder: deb, folder
unpack_deb() {
    rm -rf "$2"
    mkdir -p "$2"
    (cd "$2" && ar x "$DL/$1" && tar -xf data.tar.*)
}

build_device() {
    check_version
    toolchain
    fetch "koreader-kobo-$KOREADER_TAG.zip" "$BASE/koreader-kobo-$KOREADER_TAG.zip" "$KOREADER_KOBO_SHA256"
    fetch "$LIBC6_DEB" "$DEBIAN/g/glibc/$LIBC6_DEB" "$LIBC6_SHA256"
    fetch "$LIBGCC_DEB" "$DEBIAN/g/gcc-12/$LIBGCC_DEB" "$LIBGCC_SHA256"
    fetch "$GCCBASE_DEB" "$DEBIAN/g/gcc-12/$GCCBASE_DEB" "$GCCBASE_SHA256"

    rm -rf "$W/kobo" "$FILES" "$TREE"
    mkdir -p "$W/kobo" "$FILES" "$TREE/glibc" "$OUT"
    python3 -m zipfile -e "$DL/koreader-kobo-$KOREADER_TAG.zip" "$W/kobo"
    mv "$W/kobo/koreader" "$TREE/koreader"
    for f in $DROP; do
        [ -e "$TREE/koreader/$f" ] || echo "note: upstream's $KOREADER_TAG has no $f (DROP in build.sh)"
        rm -rf "${TREE:?}/koreader/$f"
    done
    add_overlay "$TREE/koreader"

    unpack_deb "$LIBC6_DEB" "$W/libc6"
    unpack_deb "$LIBGCC_DEB" "$W/libgcc"
    unpack_deb "$GCCBASE_DEB" "$W/gccbase"
    for f in $GLIBC_FILES; do
        src=$(find "$W/libc6" "$W/libgcc" -name "$f" \( -type f -o -type l \) | head -n 1)
        [ -n "$src" ] || {
            echo "$f is in neither $LIBC6_DEB nor $LIBGCC_DEB" >&2
            exit 1
        }
        cp -L "$src" "$TREE/glibc/$f"
    done
    cp "$W/libc6/usr/share/doc/libc6/copyright" "$TREE/glibc/COPYRIGHT-glibc.txt"
    cp "$W/gccbase/usr/share/doc/gcc-12-base/copyright" "$TREE/glibc/COPYRIGHT-libgcc.txt"
    printf '%s\n' "glibc and libgcc for armhf, unchanged, from Debian 12:" "  $LIBC6_DEB  sha256 $LIBC6_SHA256" \
        "  $LIBGCC_DEB  sha256 $LIBGCC_SHA256" "Their source: https://snapshot.debian.org/package/glibc/ and .../gcc-12/" \
        >"$TREE/glibc/README.txt"

    "$TC/bin/arm-linux-gcc" -static -Os -Wall -Wextra -o "$OUT/koreader" "$HERE/launcher/koreader.c"
    "$TC/bin/arm-linux-strip" "$OUT/koreader" 2>/dev/null || true
    for p in $PROGRAMS; do
        [ -f "$TREE/koreader/$p" ] || {
            echo "upstream's $KOREADER_TAG has no program $p (PROGRAMS in build.sh)" >&2
            exit 1
        }
        mv "$TREE/koreader/$p" "$TREE/koreader/$p.bin"
        cp "$OUT/koreader" "$TREE/koreader/$p"
    done
    cp "$HERE/upstream.env" "$TREE/koreader/eros/upstream.env"

    # The same bytes from the same inputs: sorted, no times, no owners.
    (cd "$TREE" && tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -cf - koreader glibc) |
        gzip -n -9 >"$FILES/payload.tar.gz"

    check_all
    echo "built: $OUT/koreader and $FILES/payload.tar.gz ($(du -sh "$FILES" | cut -f1), $(du -sh "$TREE" | cut -f1) unpacked)"
}

build_host() {
    [ -n "${KOREADER_LINUX_X86_64_SHA256:-}" ] || {
        echo "upstream.env has no KOREADER_LINUX_X86_64_SHA256" >&2
        exit 1
    }
    fetch "koreader-linux-x86_64-$KOREADER_TAG.tar.xz" "$BASE/koreader-linux-x86_64-$KOREADER_TAG.tar.xz" \
        "$KOREADER_LINUX_X86_64_SHA256"
    rm -rf "$W/host" "$W/host-tree"
    mkdir -p "$W/host"
    tar -C "$W/host" -xf "$DL/koreader-linux-x86_64-$KOREADER_TAG.tar.xz"
    mv "$W/host/lib/koreader" "$W/host-tree"
    add_overlay "$W/host-tree"
    check_upstream "$W/host-tree"
    cc -O1 -Wall -Wextra -o "$W/host-launcher" "$HERE/launcher/koreader.c"
    (cd "$W" && rm -rf host-payload && mkdir host-payload && ln -s ../host-tree host-payload/koreader &&
        tar -czhf host-payload.tar.gz -C host-payload koreader && rm -rf host-payload)
    echo "built: $W/host-tree"
}

case "${1:-all}" in
all) build_device ;;
host) build_host ;;
check) check_all ;;
*)
    echo "usage: $0 [all|host|check]" >&2
    exit 2
    ;;
esac
