#!/bin/sh
# The apps of apps.txt, from the latest releases of their repositories.
#
#   store/fetch.sh list     prints "<id> <version> <address of the package>" for each
#   store/fetch.sh DIR      puts each package into DIR, and beside it <package>.url, its
#                           address, which `xtask index` writes into the index; and the
#                           *-catalogue.json that an app's release has (Fonts, Dictionaries)
#
# Needs gh (GH_TOKEN) and curl. Downloads are made without a token, as the reader makes them:
# an app that nobody could install fails here.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)

die() {
    echo "fetch.sh: $*" >&2
    exit 1
}

sed 's/#.*//' "${APPS_TXT:-$HERE/apps.txt}" | awk 'NF { print $1, $2 }' | while read -r id repo; do
    release=$(gh api "repos/$repo/releases/latest" --jq '.tag_name, .assets[].name') ||
        die "$repo has no release"
    at=https://github.com/$repo/releases/download/$(echo "$release" | head -n 1)
    # The one package of the release: <id>-<version>.tar.gz
    name=$(echo "$release" | grep "^$id-[0-9].*\.tar\.gz$") || die "the latest release of $repo has no package of $id"
    [ "$(echo "$name" | wc -l)" = 1 ] || die "the latest release of $repo has several packages of $id"
    version=${name#"$id"-}
    version=${version%.tar.gz}
    if [ "$1" = list ]; then
        echo "$id $version $at/$name"
        continue
    fi
    mkdir -p "$1"
    curl -fsSL --retry 3 -o "$1/$name" "$at/$name" || die "$at/$name cannot be downloaded; is $repo public?"
    toml=$(tar -xOzf "$1/$name" app.toml)
    { echo "$toml" | grep -qx "id *= *\"$id\"" && echo "$toml" | grep -qx "version *= *\"$version\""; } ||
        die "$name is not $id $version by its app.toml"
    echo "$at/$name" >"$1/$name.url"
    for c in $(echo "$release" | grep -- '-catalogue\.json$' || true); do
        curl -fsSL --retry 3 -o "$1/$c" "$at/$c"
    done
    echo "$id $version"
done
