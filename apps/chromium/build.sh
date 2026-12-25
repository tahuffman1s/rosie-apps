#!/bin/sh
# Builds the Chromium app. See README.md beside this file.
#
#   apps/chromium/build.sh            the package's contents, from the engine named in
#                                     upstream.env (or the one built here); leaves
#                                       target/<rust target>/release/chromium         the app
#                                       target/<rust target>/release/chromium.files/  payload.tar.zst,
#                                                                                     chromium-version
#                                     which `xtask package` puts into the package with app.toml
#
# The engine, which takes a four-core machine many hours and is therefore built rarely
# (.github/workflows/chromium.yml) and kept as a release of this repository:
#
#   apps/chromium/build.sh source     upstream's source with overlay/ and patches/, and the
#                                     compilers it names, in $CHROMIUM_WORK/src
#   apps/chromium/build.sh engine [SECONDS]
#                                     build it, for so long at most; run it again to go on.
#                                     Exit code 75: the time was up
#   apps/chromium/build.sh payload    pack what the device needs of it:
#                                     $CHROMIUM_WORK/payload.tar.zst
#   apps/chromium/build.sh manifest   app.toml from app.toml.in, for upstream.env's release
#   apps/chromium/build.sh version    the app's version for that release
#
# Needs: curl, tar, ar, xz, zstd, unzip, patch, python3, go (1.26 or later, or one that fetches
# it), ninja, gperf, the 32-bit libgcc and libc (lib32gcc-s1) for the parts of V8 that run
# while it is built; about 30 GB in CHROMIUM_WORK (default target/chromium) for the engine. Downloads are checked against
# sha256 sums: those of the source and the fonts are here and in upstream.env, those of the
# compilers are in the source itself.
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
W=${CHROMIUM_WORK:-$ROOT/target/chromium}
DL=$W/dl
SRC=$W/src
OUT=$SRC/out/eros
TREE=$W/tree
RUST_TARGET=${RUST_TARGET:-armv7-unknown-linux-musleabihf}
RELEASE=$ROOT/target/$RUST_TARGET/release
FILES=$RELEASE/chromium.files
GCS=https://commondatastorage.googleapis.com
REPO=${GITHUB_REPOSITORY:-tahuffman1s/rosie-apps}
# Rosie's store refuses a package that unpacks to more than this (MAX_PACKAGE in
# crates/rosie-app/src/store.rs).
STORE_LIMIT=$((64 * 1024 * 1024))
# Only for a network that does not reach Chromium's own package server.
GN_CONDA=gn-0.0.20261028191142-hee9eb32_0.conda
GN_CONDA_SHA256=3621cc915e61ae77f5784e1e2db9b07505eea3de3947dd1da577eb7365e1895f

# Ubuntu 22.04 as it was on a day, for the C library. For its security updates: a newer day
# with the packages of that day (dists/jammy-updates/main/binary-armhf/Packages.xz).
UBUNTU=https://snapshot.ubuntu.com/ubuntu/20261224T000000Z
UBUNTU_DEBS='g/glibc/libc6_2.35-0ubuntu3.19_armhf.deb 2d2979db5a5a14ebcf0b8609e8fc722fcfcabc9ecc5954107d8cc9b3d3bab745
e/expat/libexpat1_2.4.7-1ubuntu0.13_armhf.deb 2a46d5e1f71e4307f54e4091c225afa1b40fa46005bacd227e696ecd856ee2fd
g/gcc-12/libgcc-s1_12.3.0-1ubuntu1~22.04.5_armhf.deb 4ef652b34a0311eafe06fd127b69eac4ae666e84df7c98d8015c39dacd21100f'

# shellcheck disable=SC1091
. "$HERE/upstream.env"
ENGINE_TAG=chromium-engine-$CHROMIUM_VERSION-$ENGINE_BUILD

die() {
    echo "build.sh: $*" >&2
    exit 1
}

# name url sha256
fetch() {
    mkdir -p "$DL"
    if [ ! -f "$DL/$1" ]; then
        echo "fetch $1"
        curl -fsSL --retry 5 --retry-delay 5 -o "$DL/$1.part" "$2"
        mv "$DL/$1.part" "$DL/$1"
    fi
    echo "$3  $DL/$1" | sha256sum -c - >/dev/null ||
        die "sha256 of $1 is $(sha256sum "$DL/$1" | cut -d' ' -f1), expected $3"
}

# Chromium's a.b.c.d as the three numbers of an app: a.c.(d*100 + n), n counting our packages.
app_version() {
    echo "$CHROMIUM_VERSION" | awk -F. -v n="$PACKAGE_BUILD" '{ printf "%d.%d.%d\n", $1, $3, $4 * 100 + n }'
}

manifest() {
    sed "s/@VERSION@/$(app_version)/" "$HERE/app.toml.in" >"$HERE/app.toml"
}

# A download that the source names in its DEPS: prints object name and sha256.
#   path in the source, start of the object's name
from_deps() {
    python3 -I - "$SRC/DEPS" "$1" "$2" <<'PY'
import sys
path, dep, start = sys.argv[1:]
scope = {"Str": str}
scope["Var"] = lambda n: scope["vars"][n]
exec(open(path).read(), scope)
for o in scope["deps"][dep]["objects"]:
    if o["object_name"].startswith(start):
        print(o["object_name"], o["sha256sum"])
        break
else:
    sys.exit("DEPS has no %s for %s" % (start, dep))
PY
}

get_gn() {
    rm -rf "${W:?}/gn"
    mkdir -p "$W/gn"
    rev=$(sed -n "s/^  'gn_version': '\(git_revision:[0-9a-f]*\)',/\1/p" "$SRC/DEPS")
    if [ -n "$rev" ] && curl -fsSL --retry 3 -o "$W/gn/gn.zip" "https://chrome-infra-packages.appspot.com/dl/gn/gn/linux-amd64/+/$rev"; then
        unzip -q "$W/gn/gn.zip" -d "$W/gn"
    else
        echo "note: no gn from chrome-infra-packages.appspot.com; taking conda-forge's"
        fetch "$GN_CONDA" "https://conda.anaconda.org/conda-forge/linux-64/$GN_CONDA" "$GN_CONDA_SHA256"
        (cd "$W/gn" && unzip -q "$DL/$GN_CONDA" && zstd -dcq pkg-*.tar.zst | tar -xf - && mv bin/gn gn)
    fi
    chmod +x "$W/gn/gn"
}

gen() {
    mkdir -p "$OUT"
    cmp -s "$HERE/args.gn" "$OUT/args.gn" || cp "$HERE/args.gn" "$OUT/args.gn"
    log=$W/gn.log
    (cd "$SRC" && "$W/gn/gn" gen out/eros --script-executable="$(command -v python3)") >"$log" 2>&1 || {
        cat "$log" >&2
        die "gn gen failed"
    }
    if grep -A1 "Build argument has no effect" "$log" >&2; then
        # Upstream dropped or renamed it: something may be built again that was cut.
        die "args.gn names arguments this Chromium does not have"
    fi
    tail -n 1 "$log"
}

source_tree() {
    [ ! -e "$SRC" ] || die "$SRC is there already"
    tarball=chromium-$CHROMIUM_VERSION-lite.tar.xz
    fetch "$tarball" "$GCS/chromium-browser-official/$tarball" "$CHROMIUM_SHA256"
    rm -rf "${W:?}/unpack"
    mkdir -p "$W/unpack"
    tar -C "$W/unpack" -xf "$DL/$tarball"
    mv "$W/unpack/chromium-$CHROMIUM_VERSION" "$SRC"
    rmdir "$W/unpack"
    # Room for the build on a small machine.
    [ -z "${CI:-}" ] || rm -f "${DL:?}/${tarball:?}"

    # overlay/ only adds files; one that upstream has too means somebody has to look.
    (cd "$HERE/overlay" && find . -type f) | while IFS= read -r f; do
        [ ! -e "$SRC/$f" ] || die "overlay/$f would replace a file of upstream's $CHROMIUM_VERSION"
        mkdir -p "$SRC/$(dirname "$f")"
        cp "$HERE/overlay/$f" "$SRC/$f"
    done
    for p in "$HERE"/patches/*.patch; do
        patch -d "$SRC" -p1 --no-backup-if-mismatch <"$p" || die "$(basename "$p") does not fit $CHROMIUM_VERSION"
    done

    # The compilers, as the source's own scripts and DEPS name them.
    (cd "$SRC" && python3 tools/clang/scripts/update.py && python3 tools/rust/update_rust.py &&
        for a in arm i386 amd64; do python3 build/linux/sysroot_scripts/install-sysroot.py --arch=$a; done)
    # shellcheck disable=SC2046
    set -- $(from_deps src/third_party/llvm-libclang Linux_x64/)
    fetch libclang.tar.xz "$GCS/chromium-browser-clang/$1" "$2"
    mkdir -p "$SRC/third_party/llvm-libclang"
    tar -C "$SRC/third_party/llvm-libclang" -xf "$DL/libclang.tar.xz"
    # shellcheck disable=SC2046
    set -- $(from_deps src/third_party/node/linux "")
    fetch node.tar.gz "$GCS/chromium-nodejs/$1" "$2"
    mkdir -p "$SRC/third_party/node/linux"
    tar -C "$SRC/third_party/node/linux" -xf "$DL/node.tar.gz"
    get_gn
    # Where steps of the build look for tools that Chromium's own checkout puts there.
    mkdir -p "$SRC/buildtools/linux64" "$SRC/third_party/cpython3/host/bin" "$SRC/third_party/dawn/tools/golang"
    cp "$W/gn/gn" "$SRC/buildtools/linux64/gn"
    ln -sf "$(command -v python3)" "$SRC/third_party/cpython3/host/bin/python3"
    ln -sfn "$(go env GOROOT)" "$SRC/third_party/dawn/tools/golang/linux-amd64"
    gen
}

engine() {
    [ -d "$SRC" ] || source_tree
    gen
    code=0
    timeout --signal=INT --kill-after=120 "${1:-0}" ninja -C "$OUT" headless_shell || code=$?
    [ "$code" != 124 ] || exit 75
    exit "$code"
}

# The libraries the engine needs, each with what it needs itself. Not the sysroot's: those
# are stubs to link against, names without code.
libraries() {
    rm -rf "${W:?}/lib"
    mkdir -p "$W/lib"
    while read -r path sum; do
        name=$(basename "$path")
        fetch "$name" "$UBUNTU/pool/main/$path" "$sum"
        ar p "$DL/$name" data.tar.zst | zstd -dc | tar -C "$W/lib" -xf -
    done <<EOF
$UBUNTU_DEBS
EOF
    python3 -I - "$W/lib" "$TREE" "$SRC/third_party/llvm-build/Release+Asserts/bin/llvm-readelf" <<'PY'
import os, shutil, subprocess, sys
root, tree, readelf = sys.argv[1:]
where = {}
for d, _, names in os.walk(root):
    if d.endswith("/arm-linux-gnueabihf"):
        for f in names:
            where.setdefault(f, os.path.join(d, f))
def run(*args):
    return subprocess.run([readelf, *args], capture_output=True, text=True, check=True).stdout
def needed(path):
    return [l.split("[", 1)[1].rstrip("]") for l in run("-d", path).splitlines() if "(NEEDED)" in l]
todo = needed(os.path.join(tree, "headless_shell")) + ["ld-linux-armhf.so.3"]
have = set()
while todo:
    n = todo.pop()
    if n in have:
        continue
    if n not in where:
        sys.exit("%s is in none of the packages" % n)
    have.add(n)
    dst = os.path.join(tree, n)
    shutil.copyfile(os.path.realpath(where[n]), dst)
    if " .text " not in run("-SW", dst):
        sys.exit("%s has no code in it" % n)
    todo += needed(dst)
print("libraries: " + " ".join(sorted(have)))
PY
}

fonts() {
    mkdir -p "$TREE/fonts"
    cp "$HERE/fonts.conf" "$TREE/fonts.conf"
    fetch dejavu-fonts-ttf-2.37.tar.bz2 https://github.com/dejavu-fonts/dejavu-fonts/releases/download/version_2_37/dejavu-fonts-ttf-2.37.tar.bz2 \
        fa9ca4d13871dd122f61258a80d01751d603b4d3ee14095d65453b4e846e17d7
    fetch Inter-4.1.zip https://github.com/rsms/inter/releases/download/v4.1/Inter-4.1.zip \
        9883fdd4a49d4fb66bd8177ba6625ef9a64aa45899767dde3d36aa425756b11e
    for f in DejaVuSerif DejaVuSerif-Bold DejaVuSansMono DejaVuSansMono-Bold; do
        tar -C "$TREE/fonts" -xf "$DL/dejavu-fonts-ttf-2.37.tar.bz2" --strip-components=2 "dejavu-fonts-ttf-2.37/ttf/$f.ttf"
    done
    tar -xOf "$DL/dejavu-fonts-ttf-2.37.tar.bz2" dejavu-fonts-ttf-2.37/LICENSE >"$TREE/fonts/LICENSE-DejaVu"
    for f in Regular Bold Italic BoldItalic; do
        unzip -qjo "$DL/Inter-4.1.zip" "extras/ttf/Inter-$f.ttf" -d "$TREE/fonts"
    done
    unzip -qp "$DL/Inter-4.1.zip" LICENSE.txt >"$TREE/fonts/LICENSE-Inter"
}

payload() {
    [ -x "$OUT/headless_shell" ] || die "no engine: run build.sh engine"
    rm -rf "${W:?}/tree"
    mkdir -p "$TREE"
    "$SRC/third_party/llvm-build/Release+Asserts/bin/llvm-strip" -o "$TREE/headless_shell" "$OUT/headless_shell"
    for f in headless_lib_data.pak headless_lib_strings.pak icudtl.dat snapshot_blob.bin; do
        cp "$OUT/$f" "$TREE/$f"
    done
    libraries
    fonts
    cp "$SRC/LICENSE" "$TREE/LICENSE-Chromium"
    # The licences of everything that is linked in, by upstream's own tool.
    (cd "$SRC" && PATH="$W/gn:$PATH" python3 tools/licenses/licenses.py license_file "$TREE/LICENSES-third-party.txt" \
        --gn-target //headless:headless_shell --gn-out-dir out/eros)
    {
        echo "glibc, libgcc and expat are Ubuntu 22.04's, unchanged. Source: https://launchpad.net/ubuntu/+source/glibc,
.../gcc-12 and .../expat, in the versions of these packages:"
        echo "$UBUNTU_DEBS" | cut -d' ' -f1
        for l in libc6 gcc-12-base libexpat1; do
            [ ! -f "$W/lib/usr/share/doc/$l/copyright" ] || cat "$W/lib/usr/share/doc/$l/copyright"
        done
    } >"$TREE/LICENSE-libraries"
    echo "$CHROMIUM_VERSION" >"$TREE/version"
    chmod -R u=rwX,go=rX "$TREE"
    # The same bytes from the same inputs: sorted, no times, no owners.
    (cd "$TREE" && tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -cf - .) |
        zstd -q -T0 -19 --long=25 -f -o "$W/payload.tar.zst"
    echo "payload: $(du -h "$W/payload.tar.zst" | cut -f1), unpacked $(du -sh "$TREE" | cut -f1)"
    sha256sum "$W/payload.tar.zst"
}

app() {
    if [ -n "$ENGINE_SHA256" ]; then
        fetch "$ENGINE_TAG.tar.zst" "https://github.com/$REPO/releases/download/$ENGINE_TAG/payload.tar.zst" "$ENGINE_SHA256"
        packed=$DL/$ENGINE_TAG.tar.zst
    else
        packed=$W/payload.tar.zst
        [ -f "$packed" ] || die "upstream.env names no built engine and there is none here (build.sh engine, build.sh payload)"
    fi
    [ -f "$HERE/app.toml" ] || manifest
    grep -q "^version = \"$(app_version)\"" "$HERE/app.toml" ||
        die "app.toml is not of Chromium $CHROMIUM_VERSION, package $PACKAGE_BUILD (build.sh manifest writes it)"
    (cd "$ROOT" && cargo build --release --locked --target "$RUST_TARGET" -p eros-chromium)
    rm -rf "${RELEASE:?}/chromium.files"
    mkdir -p "$FILES"
    cp "$packed" "$FILES/payload.tar.zst"
    echo "$CHROMIUM_VERSION" >"$FILES/chromium-version"
    size=$(($(stat -c %s "$packed") + $(stat -c %s "$RELEASE/chromium") + 65536))
    [ "$size" -le "$STORE_LIMIT" ] || die "the package would unpack to $size bytes; Rosie's store takes $STORE_LIMIT at most"
    echo "built: $RELEASE/chromium and $FILES ($size bytes)"
}

case "${1:-app}" in
app) app ;;
source) source_tree ;;
engine) engine "${2:-0}" ;;
payload) payload ;;
manifest) manifest ;;
version) app_version ;;
*)
    echo "usage: $0 [app|source|engine [SECONDS]|payload|manifest|version]" >&2
    exit 2
    ;;
esac
