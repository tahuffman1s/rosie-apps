#!/bin/sh
# Follows upstream: points this app at Chromium's stable release for Linux.
#
#   apps/chromium/track.sh                    look; if stable is newer than upstream.env,
#                                             rewrite upstream.env for it
#   apps/chromium/track.sh 160.0.8200.50      the same for a release you name
#   apps/chromium/track.sh --rebuild          the same release once more, with our own
#                                             changes to it (raises ENGINE_BUILD and PACKAGE_BUILD)
#
# Prints `changed=true|false`, `version=` and `tag=` (also to $GITHUB_OUTPUT when that is
# set); `changed=true` also while the release named here has no engine yet. It changes
# upstream.env and nothing else: .github/workflows/chromium.yml builds and tries the result
# before it commits anything.
#
# "Stable" is what Google's version history says is served to everybody. The source comes
# from the official tarballs, which appear some hours after a release: until then there is
# nothing to do.
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
# shellcheck disable=SC1091
. "$HERE/upstream.env"
API=https://versionhistory.googleapis.com/v1/chrome/platforms/linux/channels/stable/versions/all/releases
TARBALLS=https://commondatastorage.googleapis.com/chromium-browser-official

say() {
    echo "$1"
    [ -z "${GITHUB_OUTPUT:-}" ] || echo "$1" >>"$GITHUB_OUTPUT"
}

# version, engine build, sha256 of the engine if there is one
finish() {
    if [ -n "$3" ]; then say "changed=false"; else say "changed=true"; fi
    say "version=$1"
    say "tag=chromium-engine-$1-$2"
    exit 0
}

put() {
    python3 -I - "$HERE/upstream.env" "$@" <<'PY'
import re, sys
path, *pairs = sys.argv[1:]
s = open(path).read()
for p in pairs:
    name, value = p.split("=", 1)
    s, n = re.subn(r"^%s=.*$" % name, "%s=%s" % (name, value), s, flags=re.M)
    assert n == 1, name
open(path, "w").write(s)
PY
}

if [ "${1:-}" = --rebuild ]; then
    put "ENGINE_BUILD=$((ENGINE_BUILD + 1))" "PACKAGE_BUILD=$((PACKAGE_BUILD + 1))" ENGINE_SHA256=
    finish "$CHROMIUM_VERSION" "$((ENGINE_BUILD + 1))" ""
fi

version=${1:-}
if [ -z "$version" ]; then
    version=$(curl -fsSL --retry 5 --retry-delay 5 "$API?filter=endtime=none,fraction=1&order_by=version%20desc&pageSize=1" |
        python3 -I -c 'import json, sys; print(json.load(sys.stdin)["releases"][0]["version"])')
fi
echo "$version" | grep -qxE '[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+' || {
    echo "track.sh: '$version' is not a version of Chromium" >&2
    exit 1
}

# Never backwards.
newest=$(printf '%s\n%s\n' "$CHROMIUM_VERSION" "$version" | sort -V | tail -n 1)
if [ "$version" = "$CHROMIUM_VERSION" ] || [ "$newest" != "$version" ]; then
    finish "$CHROMIUM_VERSION" "$ENGINE_BUILD" "$ENGINE_SHA256"
fi
sum=$(curl -fsSL --retry 3 "$TARBALLS/chromium-$version-lite.tar.xz.hashes" | awk '$1 == "sha256" { print $2 }') || sum=
if [ -z "$sum" ]; then
    echo "track.sh: $version is released, its source is not there yet" >&2
    finish "$CHROMIUM_VERSION" "$ENGINE_BUILD" "$ENGINE_SHA256"
fi
put "CHROMIUM_VERSION=$version" "CHROMIUM_SHA256=$sum" ENGINE_BUILD=1 PACKAGE_BUILD=1 ENGINE_SHA256=
finish "$version" 1 ""
