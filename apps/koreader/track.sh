#!/bin/sh
# Follows upstream: points this app at KOReader's latest release.
#
#   apps/koreader/track.sh           look; if upstream has a newer release than
#                                    upstream.env names, rewrite upstream.env and the
#                                    version in app.toml for it
#   apps/koreader/track.sh v2026.08  the same for a release you name
#
# Prints `changed=true` or `changed=false` and `tag=<the release>` (also to
# $GITHUB_OUTPUT when that is set). It changes two files and nothing else: building and
# trying the result is apps/koreader/build.sh and sim.sh, and the "koreader" workflow
# does both before it commits anything.
#
# "Latest" is GitHub's latest release of koreader/koreader: its stable releases, not the
# nightly builds. The version in app.toml follows the release: vYYYY.MM.N becomes
# YYYY.M.(N*100), a release without .N counting as N = 0 (README.md).
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=koreader/koreader
# shellcheck disable=SC1091
. "$HERE/upstream.env"

say() {
    echo "$1"
    [ -z "${GITHUB_OUTPUT:-}" ] || echo "$1" >>"$GITHUB_OUTPUT"
}

tag=${1:-}
if [ -z "$tag" ]; then
    tag=$(curl -fsSL --retry 5 --retry-delay 5 ${GH_TOKEN:+-H "Authorization: Bearer $GH_TOKEN"} \
        "https://api.github.com/repos/$REPO/releases/latest" |
        python3 -c 'import json, sys; print(json.load(sys.stdin)["tag_name"])')
fi
case $tag in
v[0-9][0-9][0-9][0-9].[0-9]* | v[0-9][0-9][0-9][0-9].[0-9]*.[0-9]*) ;;
*)
    echo "track.sh: upstream's release is called '$tag', which is not vYYYY.MM[.N]" >&2
    exit 1
    ;;
esac

if [ "$tag" = "$KOREADER_TAG" ]; then
    say "changed=false"
    say "tag=$tag"
    exit 0
fi

# Never backwards: a release that was withdrawn upstream stays as it is here.
newer=$(python3 - "$KOREADER_TAG" "$tag" <<'PY'
import sys
def key(t):
    return [int(x) for x in t.lstrip("v").split(".")] + [0]
print("yes" if key(sys.argv[2])[:3] > key(sys.argv[1])[:3] else "no")
PY
)
if [ "$newer" != yes ]; then
    echo "track.sh: upstream's latest is $tag, older than $KOREADER_TAG here: nothing done" >&2
    say "changed=false"
    say "tag=$KOREADER_TAG"
    exit 0
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
base=https://github.com/$REPO/releases/download/$tag
sum() {
    curl -fsSL --retry 5 --retry-delay 5 -o "$tmp/$1" "$base/$1"
    sha256sum "$tmp/$1" | cut -d' ' -f1
}
kobo=$(sum "koreader-kobo-$tag.zip")
host=$(sum "koreader-linux-x86_64-$tag.tar.xz")

python3 - "$HERE" "$tag" "$kobo" "$host" <<'PY'
import re, sys
here, tag, kobo, host = sys.argv[1:]
p = here + "/upstream.env"
s = open(p).read()
s = re.sub(r"^KOREADER_TAG=.*$", "KOREADER_TAG=" + tag, s, flags=re.M)
s = re.sub(r"^KOREADER_KOBO_SHA256=.*$", "KOREADER_KOBO_SHA256=" + kobo, s, flags=re.M)
s = re.sub(r"^KOREADER_LINUX_X86_64_SHA256=.*$", "KOREADER_LINUX_X86_64_SHA256=" + host, s, flags=re.M)
open(p, "w").write(s)
parts = [int(x) for x in tag.lstrip("v").split(".")] + [0]
version = "%d.%d.%d" % (parts[0], parts[1], parts[2] * 100)
p = here + "/app.toml"
s = open(p).read()
s, n = re.subn(r'^version\s*=\s*"[^"]*"', 'version = "%s"' % version, s, count=1, flags=re.M)
assert n == 1, "app.toml has no version line"
open(p, "w").write(s)
PY
say "changed=true"
say "tag=$tag"
