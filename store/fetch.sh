#!/bin/sh
# The apps of store/apps.txt, from the latest releases of their repositories.
#
#   store/fetch.sh versions      prints "<id> <version>" for each
#   store/fetch.sh DIR           puts each package into DIR, and beside it <package>.url, where
#                                it is: `xtask index` writes that into the index
#
# Needs gh (GH_TOKEN) and, for DIR, curl. Downloads are made without a token, as the reader
# makes them, so an app that nobody could install fails here.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)

die() {
    echo "fetch.sh: $*" >&2
    exit 1
}

list=$(sed 's/#.*//' "${APPS_TXT:-$HERE/apps.txt}" | awk 'NF { print $1, $2 }')
[ -n "$list" ] || exit 0
echo "$list" | while read -r id repo; do
    # The one package of the release: <id>-<version>.tar.gz
    name=$(gh api "repos/$repo/releases/latest" --jq '.assets[].name' | grep "^$id-.*\.tar\.gz$") ||
        die "the latest release of $repo has no package of $id"
    [ "$(echo "$name" | wc -l)" = 1 ] || die "the latest release of $repo has several packages of $id"
    version=${name#"$id"-}
    version=${version%.tar.gz}
    if [ "$1" = versions ]; then
        echo "$id $version"
        continue
    fi
    tag=$(gh api "repos/$repo/releases/latest" --jq .tag_name)
    url=https://github.com/$repo/releases/download/$tag/$name
    mkdir -p "$1"
    curl -fsSL --retry 3 -o "$1/$name" "$url" || die "$url cannot be downloaded; is $repo public?"
    tar -xOzf "$1/$name" app.toml >"$1/.app.toml"
    grep -qx "id *= *\"$id\"" "$1/.app.toml" && grep -qx "version *= *\"$version\"" "$1/.app.toml" ||
        die "$name is not $id $version by its app.toml"
    rm -f "$1/.app.toml"
    echo "$url" >"$1/$name.url"
    echo "fetched $name from $repo"
done
