#!/bin/sh
# Builds the NetSurf app: NetSurf's framebuffer front end with the eros surface
# (apps/netsurf/eros), as one static armv7 musl binary, and stages what the package holds.
#
#   apps/netsurf/build.sh            build everything; leaves
#                                      target/<rust target>/release/netsurf         the binary
#                                      target/<rust target>/release/netsurf.files/  res/ (fonts, CA
#                                                                                   certificates, ...)
#                                    which `xtask package` puts into the package with app.toml
#   apps/netsurf/build.sh deps       only the libraries NetSurf needs
#   apps/netsurf/build.sh host       a build for this computer, for apps/netsurf/sim.sh
#
# Needs: make, gcc, perl, curl, tar, patch, flex, bison and libpng with its headers (host:
# NetSurf converts its toolbar pictures with a tool it builds), and the Bootlin toolchain the
# release workflow uses in $TC (default ~/toolchain/<TC_NAME>). gperf and pkg-config are
# built here when the host has none. Everything is downloaded once into target/netsurf/dl
# and checked against the sha256 sums below.
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
W=${NETSURF_WORK:-$ROOT/target/netsurf}
DL=$W/dl
SRC=$W/src
HOSTP=$W/host
PFX=$W/arm
TC=${TC:-$HOME/toolchain/armv7-eabihf--musl--stable-2026.08-1}
TRIPLE=arm-buildroot-linux-musleabihf
JOBS=${JOBS:-$(nproc 2>/dev/null || echo 4)}

NETSURF_V=3.11
ZLIB_V=1.4
PNG_V=1.6.59
JPEG_V=9f
FREETYPE_V=2.15.0
OPENSSL_V=3.5.10
CURL_V=8.24.0
EXPAT_V=2.11.0
DEJAVU_V=2.37
INTER_V=4.1
CACERT_V=2026-12-03
RUST_TARGET=${RUST_TARGET:-armv7-unknown-linux-musleabihf}
GPERF_V=3.1
PKGCONF_V=2.3.0

mkdir -p "$DL" "$SRC" "$HOSTP/bin" "$PFX"
export PATH="$HOSTP/bin:$PATH"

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

# archive -> $SRC/<dir> (fresh)
unpack() {
    rm -rf "${SRC:?}/$2"
    tar -C "$SRC" -xf "$DL/$1"
}

have() { command -v "$1" >/dev/null 2>&1; }

host_tools() {
    if ! have gperf; then
        fetch gperf-$GPERF_V.tar.gz https://ftp.gnu.org/pub/gnu/gperf/gperf-$GPERF_V.tar.gz \
            588546b945bba4b70b6a3a616e80b4ab466e3f33024a352fc2198112cdbb3ae2
        unpack gperf-$GPERF_V.tar.gz gperf-$GPERF_V
        (cd "$SRC/gperf-$GPERF_V" && ./configure --prefix="$HOSTP" >/dev/null && make -j"$JOBS" >/dev/null && make install >/dev/null)
    fi
    if ! have pkg-config; then
        fetch pkgconf-$PKGCONF_V.tar.xz https://distfiles.ariadne.space/pkgconf/pkgconf-$PKGCONF_V.tar.xz \
            3a9080ac51d03615e7c1910a0a2a8df08424892b5f13b0628a204d3fcce0ea8b
        unpack pkgconf-$PKGCONF_V.tar.xz pkgconf-$PKGCONF_V
        (cd "$SRC/pkgconf-$PKGCONF_V" && ./configure --prefix="$HOSTP" --disable-shared >/dev/null && make -j"$JOBS" >/dev/null && make install >/dev/null)
        ln -sf pkgconf "$HOSTP/bin/pkg-config"
    fi
    for t in flex bison perl make python3 patch; do
        have "$t" || { echo "missing host tool: $t" >&2; exit 1; }
    done
}

cross_env() {
    [ -x "$TC/bin/$TRIPLE-gcc" ] || { echo "no toolchain in $TC (set TC)" >&2; exit 1; }
    export PATH="$TC/bin:$PATH"
    export CC="$TRIPLE-gcc" AR="$TRIPLE-ar" RANLIB="$TRIPLE-ranlib" STRIP="$TRIPLE-strip"
    export PKG_CONFIG_LIBDIR="$PFX/lib/pkgconfig"
    export PKG_CONFIG_PATH=
    export CFLAGS="-Os -ffunction-sections -fdata-sections"
}

# step name: run "$@" once
step() {
    name=$1
    shift
    if [ ! -f "$PFX/.done-$name" ]; then
        echo "== $name"
        "$@"
        touch "$PFX/.done-$name"
    fi
}

b_zlib() {
    fetch zlib-$ZLIB_V.tar.xz https://github.com/madler/zlib/releases/download/v$ZLIB_V/zlib-$ZLIB_V.tar.xz 4f11c512053d7bab8d9e9b89bde3575add3e4c50a383b42ef6cb837035fc5a7c
    unpack zlib-$ZLIB_V.tar.xz zlib-$ZLIB_V
    (cd "$SRC/zlib-$ZLIB_V" && ./configure --static --prefix="$PFX" >/dev/null && make -j"$JOBS" >/dev/null && make install >/dev/null)
}

b_png() {
    fetch libpng-$PNG_V.tar.xz https://download.sourceforge.net/libpng/libpng-$PNG_V.tar.xz d80dd2a38a37f803cb9b6ac7b14bd6e74ddc3b654780a8380bdf93523fdb4389
    unpack libpng-$PNG_V.tar.xz libpng-$PNG_V
    (cd "$SRC/libpng-$PNG_V" && CPPFLAGS="-I$PFX/include" LDFLAGS="-L$PFX/lib" ./configure --host=$TRIPLE --prefix="$PFX" --disable-shared --disable-tools --disable-tests >/dev/null && make -j"$JOBS" >/dev/null && make install >/dev/null)
}

b_jpeg() {
    fetch jpegsrc.v$JPEG_V.tar.gz https://www.ijg.org/files/jpegsrc.v$JPEG_V.tar.gz 04705c110cb2469caa79fb71fba3d7bf834914706e9641a4589485c1f832565b
    unpack jpegsrc.v$JPEG_V.tar.gz jpeg-$JPEG_V
    (cd "$SRC/jpeg-$JPEG_V" && ./configure --host=$TRIPLE --prefix="$PFX" --disable-shared >/dev/null && make -j"$JOBS" >/dev/null && make install >/dev/null)
}

b_freetype() {
    fetch freetype-$FREETYPE_V.tar.xz https://download.savannah.gnu.org/releases/freetype/freetype-$FREETYPE_V.tar.xz 93cd47eb719c325107f2d3cf087d06299e944c3b48a40b55537302304dea1dd5
    unpack freetype-$FREETYPE_V.tar.xz freetype-$FREETYPE_V
    (cd "$SRC/freetype-$FREETYPE_V" && ./configure --host=$TRIPLE --prefix="$PFX" --disable-shared --with-zlib=yes --with-png=yes --without-harfbuzz --without-brotli --without-bzip2 --without-librsvg >/dev/null && make -j"$JOBS" >/dev/null && make install >/dev/null)
}

b_openssl() {
    fetch openssl-$OPENSSL_V.tar.gz https://github.com/openssl/openssl/releases/download/openssl-$OPENSSL_V/openssl-$OPENSSL_V.tar.gz 809c73022dfbda5dc7c6c6908cb838d59cbbace61c02f4e6b5cbf0b3c456ca03
    unpack openssl-$OPENSSL_V.tar.gz openssl-$OPENSSL_V
    # Configure prefixes CC itself.
    (cd "$SRC/openssl-$OPENSSL_V" && CC=gcc AR=ar RANLIB=ranlib ./Configure linux-armv4 --cross-compile-prefix="$TRIPLE-" --prefix="$PFX" --libdir=lib --openssldir=/etc/ssl \
        no-shared no-tests no-apps no-docs no-dso no-engine no-legacy no-comp no-ui-console -Os >/dev/null && make -j"$JOBS" >/dev/null 2>&1 && make install_sw >/dev/null 2>&1)
}

b_curl() {
    fetch curl-$CURL_V.tar.xz https://curl.se/download/curl-$CURL_V.tar.xz fc2186817a3966cc99567da5d7284bcd5ed0538d654a634f666ebeeeebe4b174
    unpack curl-$CURL_V.tar.xz curl-$CURL_V
    (cd "$SRC/curl-$CURL_V" && ./configure --host=$TRIPLE --prefix="$PFX" --disable-shared --enable-static \
        --with-openssl="$PFX" --with-zlib="$PFX" --without-ca-bundle --without-ca-path \
        --without-libpsl --without-brotli --without-zstd --without-nghttp2 --without-libidn2 --without-librtmp --without-libssh2 \
        --disable-ldap --disable-ldaps --disable-rtsp --disable-dict --disable-telnet --disable-tftp --disable-pop3 --disable-imap \
        --disable-smb --disable-smtp --disable-gopher --disable-mqtt --disable-manual --disable-docs --disable-ntlm --disable-websockets \
        --disable-unix-sockets --disable-alt-svc >/dev/null && make -j"$JOBS" >/dev/null && make install >/dev/null)
}

b_expat() {
    fetch expat-$EXPAT_V.tar.xz https://github.com/libexpat/libexpat/releases/download/R_$(echo $EXPAT_V | tr . _)/expat-$EXPAT_V.tar.xz 61e7614b602201c28a189dafee78f5bceaee192bbde46a930752ff09cf5542fa
    unpack expat-$EXPAT_V.tar.xz expat-$EXPAT_V
    (cd "$SRC/expat-$EXPAT_V" && ./configure --host=$TRIPLE --prefix="$PFX" --disable-shared --without-xmlwf --without-examples --without-tests --without-docbook >/dev/null && make -j"$JOBS" >/dev/null && make install >/dev/null)
}

deps() {
    host_tools
    cross_env
    step zlib b_zlib
    step png b_png
    step jpeg b_jpeg
    step freetype b_freetype
    step openssl b_openssl
    step curl b_curl
    step expat b_expat
}

# NetSurf's makefiles find the compiler as <triple>-gcc on PATH and know no sysroot of ours:
# wrappers that add the static flag and where the libraries above are.
cross_wrappers() {
    mkdir -p "$W/cross/bin"
    for t in gcc g++; do
        printf '#!/bin/sh\nexec "%s/bin/%s-%s" -static -isystem "%s/include" -L"%s/lib" "$@"\n' "$TC" "$TRIPLE" "$t" "$PFX" "$PFX" >"$W/cross/bin/$TRIPLE-$t"
    done
    for t in ar ranlib strip ld nm objcopy; do
        printf '#!/bin/sh\nexec "%s/bin/%s-%s" "$@"\n' "$TC" "$TRIPLE" "$t" >"$W/cross/bin/$TRIPLE-$t"
    done
    printf '#!/bin/sh\nexec "%s" --static "$@"\n' "$(command -v pkg-config)" >"$W/cross/bin/pkg-config"
    chmod +x "$W/cross/bin"/*
}

# NetSurf's source with the eros surface, fresh, in $1
netsurf_src() {
    fetch netsurf-all-$NETSURF_V.tar.gz https://download.netsurf-browser.org/netsurf/releases/source-full/netsurf-all-$NETSURF_V.tar.gz \
        4dea880ff3c2f698bfd62c982b259340f9abcd7f67e6c8eb2b32c61f71644b7b
    rm -rf "$1"
    mkdir -p "$1"
    tar -C "$1" -xf "$DL/netsurf-all-$NETSURF_V.tar.gz" --strip-components=1
    (cd "$1" && patch -s -p1 <"$HERE/eros/netsurf-$NETSURF_V-eros.patch")
    cp "$HERE/eros/eros.c" "$1/libnsfb/src/surface/eros.c"
    # Rosie's look: the status bar, keyboard and page line, and the pictures of the toolbar
    # and the keyboard (drawn from Heroicons, as Rosie's are; NetSurf builds them in)
    cp "$HERE/eros/eros_ui.c" "$HERE/eros/eros_ui.h" "$1/netsurf/frontends/framebuffer/"
    cp "$HERE"/eros/icons/*.png "$1/netsurf/frontends/framebuffer/res/icons/"
}

# What is not built in: the old sprite and video formats, WebP and JPEG XL (two more
# libraries; the pictures show as broken), and libnslog, whose filter parser crashes at start
# when its lexer comes from a current flex (NetSurf then logs with its plain logger).
NS_CONFIG='NETSURF_FB_FONTLIB=freetype NETSURF_USE_WEBP=NO NETSURF_USE_JPEGXL=NO NETSURF_USE_ROSPRITE=NO NETSURF_USE_VIDEO=NO NETSURF_USE_NSLOG=NO'

# NetSurf's libraries and its one host tool, nsgenbind, in the source tree $1 for HOST $2:
# the first two steps of NetSurf's top Makefile. (Its third, NetSurf itself, is run by the
# callers: through the top Makefile the $${VAR} of the paths below would be expanded away,
# and with the cross compiler named for it nsgenbind would be built for ARM too.)
ns_libs() {
    inst=$1/inst-framebuffer
    build=$(gcc -dumpmachine)
    mkdir -p "$inst/include" "$inst/lib" "$inst/bin"
    for l in buildsystem libwapcaplet libparserutils libcss libhubbub libdom libnsbmp libnsgif libnsutils libutf8proc libnspsl libsvgtiny libnsfb; do
        make install --directory="$1/$l" HOST="$2" BUILD="$build" PREFIX="$inst" Q=@ WARNFLAGS='-Wall -W -Wno-error' DESTDIR= -j"$JOBS"
    done
    make install --directory="$1/nsgenbind" HOST="$build" BUILD="$build" PREFIX="$inst" Q=@ DESTDIR= -j"$JOBS"
}

b_netsurf() {
    cross_wrappers
    netsurf_src "$SRC/netsurf"
    (
        # cross_env's CC would also compile nsgenbind; the makefiles find <triple>-gcc themselves
        unset CC AR RANLIB STRIP CFLAGS PKG_CONFIG_LIBDIR
        inst=$SRC/netsurf/inst-framebuffer
        export PATH="$W/cross/bin:$PATH:$inst/bin" PKG_CONFIG_PATH="$inst/lib/pkgconfig"
        ns_libs "$SRC/netsurf" $TRIPLE
        make --directory="$SRC/netsurf/netsurf" TARGET=framebuffer HOST=$TRIPLE BUILD="$(gcc -dumpmachine)" -j"$JOBS" \
            GCCSDK_INSTALL_CROSSBIN="$W/cross/bin" GCCSDK_INSTALL_ENV="$PFX" $NS_CONFIG $NS_FONTS "$NS_PATHS_RES" "$NS_PATHS_FONT"
    ) >"$W/build.log" 2>&1 || { tail -n 40 "$W/build.log" >&2; exit 1; }
}

# $${VAR} reaches NetSurf as ${VAR} and is looked up when it starts: the app's data folder
# (a Choices file of the owner's there wins), then the app's own res folder.
NS_PATHS_RES='NETSURF_FB_RESPATH=$${ROSIE_APP_DATA}:$${ROSIE_APP_DIR}/res:$${NETSURFRES}'
NS_PATHS_FONT='NETSURF_FB_FONTPATH=$${ROSIE_APP_DIR}/res/fonts'
# Rosie's interface font for pages' sans-serif too; "fantasy" is the slot the interface
# itself draws with (eros_ui.c, fbtk/text.c). Serif and monospace stay DejaVu.
NS_FONTS='NETSURF_FB_FONT_SANS_SERIF=Inter-Regular.ttf NETSURF_FB_FONT_SANS_SERIF_BOLD=Inter-Bold.ttf NETSURF_FB_FONT_SANS_SERIF_ITALIC=Inter-Italic.ttf NETSURF_FB_FONT_SANS_SERIF_ITALIC_BOLD=Inter-BoldItalic.ttf NETSURF_FB_FONT_FANTASY=Inter-Medium.ttf NETSURF_FB_FONT_CURSIVE=Inter-Italic.ttf'

# the app's res folder into $2, from the NetSurf source in $1
stage_res() {
    fetch dejavu-fonts-ttf-$DEJAVU_V.tar.bz2 https://github.com/dejavu-fonts/dejavu-fonts/releases/download/version_$(echo $DEJAVU_V | tr . _)/dejavu-fonts-ttf-$DEJAVU_V.tar.bz2 \
        fa9ca4d13871dd122f61258a80d01751d603b4d3ee14095d65453b4e846e17d7
    fetch cacert-$CACERT_V.pem https://curl.se/ca/cacert-$CACERT_V.pem e356a5219f234da64b8589947e3a6f1ed9fc0906358c8d354d804bf3c0ff2f12
    rm -rf "$2"
    mkdir -p "$2/fonts"
    # NetSurf's own resources (its res folder is links into resources/)
    (cd "$1/netsurf/frontends/framebuffer/res" && for f in *; do
        [ "$f" = fonts ] || cp -rL "$f" "$2/"
    done)
    unpack dejavu-fonts-ttf-$DEJAVU_V.tar.bz2 dejavu-fonts-ttf-$DEJAVU_V
    for f in DejaVuSerif DejaVuSerif-Bold DejaVuSansMono DejaVuSansMono-Bold; do
        cp "$SRC/dejavu-fonts-ttf-$DEJAVU_V/ttf/$f.ttf" "$2/fonts/"
    done
    cp "$SRC/dejavu-fonts-ttf-$DEJAVU_V/LICENSE" "$2/fonts/LICENSE-DejaVu"
    # Inter, the font of Rosie's interface (same release and checksum as rosie/assets/fonts)
    fetch Inter-$INTER_V.zip https://github.com/rsms/inter/releases/download/v$INTER_V/Inter-$INTER_V.zip \
        9883fdd4a49d4fb66bd8177ba6625ef9a64aa45899767dde3d36aa425756b11e
    python3 - "$DL/Inter-$INTER_V.zip" "$2/fonts" <<'PY2'
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
for w in ("Regular", "Medium", "Bold", "Italic", "BoldItalic"):
    open(f"{sys.argv[2]}/Inter-{w}.ttf", "wb").write(z.read(f"extras/ttf/Inter-{w}.ttf"))
open(f"{sys.argv[2]}/LICENSE-Inter", "wb").write(z.read("LICENSE.txt"))
PY2
    cp "$DL/cacert-$CACERT_V.pem" "$2/ca-bundle.crt"
    cp "$HERE/res/Choices" "$HERE/res/start.html" "$2/"
    cp "$HERE/eros/icons/LICENSE-heroicons" "$2/LICENSE-heroicons"
    cp "$1/netsurf/COPYING" "$2/COPYING-NetSurf"
}

# the binary and res/ where `xtask package` takes them
stage() {
    out=$ROOT/target/$RUST_TARGET/release
    mkdir -p "$out"
    rm -rf "$out/netsurf.files"
    mkdir -p "$out/netsurf.files"
    stage_res "$SRC/netsurf" "$out/netsurf.files/res"
    cp "$SRC/netsurf/netsurf/nsfb" "$out/netsurf"
    "$TC/bin/$TRIPLE-strip" "$out/netsurf"
    file "$out/netsurf" 2>/dev/null || true
    du -sh "$out/netsurf" "$out/netsurf.files"
}

# For this computer, with its own libraries (curl, openssl, png, jpeg, freetype, expat):
# the app folder apps/netsurf/sim.sh runs, target/netsurf/host-app.
host() {
    host_tools
    netsurf_src "$W/host-src"
    (
        inst=$W/host-src/inst-framebuffer
        # a pkg-config built here does not know the system's folders
        export PATH="$PATH:$inst/bin"
        export PKG_CONFIG_PATH="$inst/lib/pkgconfig:/usr/lib/pkgconfig:/usr/share/pkgconfig:/usr/lib/$(gcc -dumpmachine)/pkgconfig:/usr/lib/x86_64-linux-gnu/pkgconfig"
        ns_libs "$W/host-src" "$(gcc -dumpmachine)"
        make --directory="$W/host-src/netsurf" TARGET=framebuffer -j"$JOBS" $NS_CONFIG $NS_FONTS "$NS_PATHS_RES" "$NS_PATHS_FONT"
    ) >"$W/build-host.log" 2>&1 || { tail -n 40 "$W/build-host.log" >&2; exit 1; }
    rm -rf "$W/host-app"
    mkdir -p "$W/host-app/bin"
    stage_res "$W/host-src" "$W/host-app/res"
    cp "$W/host-src/netsurf/nsfb" "$W/host-app/bin/netsurf"
    echo "$W/host-app"
}

case "${1:-all}" in
deps) deps ;;
host) host ;;
all)
    deps
    echo "== netsurf"
    b_netsurf
    stage
    ;;
*)
    echo "usage: $0 [all|deps|host]" >&2
    exit 1
    ;;
esac
