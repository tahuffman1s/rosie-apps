#!/bin/sh
# The apps of apps.txt, from the releases of their repositories: the latest one, or that of the
# version which apps.txt names.
#
#   store/fetch.sh list     prints "<id> <version> <address of the package>" for each
#   store/fetch.sh DIR      puts each package into DIR, and beside it <package>.url, its
#                           address, which `xtask index` writes into the index; and the
#                           *-catalogue.json that an app's release has (Fonts, Dictionaries)
#
# An app whose release is missing or broken does not hold up the others. With LAST, the index.json
# that the store has now, it stays as it is there: `list` prints it from LAST, and DIR/keep gets its
# id, for `xtask index --keep`. An app that LAST does not have is left out. Both are warnings, or,
# with STRICT=1, a failure at the end.
#
# Needs gh (GH_TOKEN), curl and jq. Downloads are made without a token, as the reader makes them:
# an app that nobody could install fails here.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
LAST=${LAST:-}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Why an app cannot be taken; the caller goes on with the next.
problem() {
    echo "$*" >"$tmp/why"
    return 1
}

# find ID REPO VERSION: sets at, name, version and release
find_release() {
    case "$3" in
        latest) which=latest; what="the latest release of $2" ;;
        *) which=tags/v$3; what="release v$3 of $2" ;;
    esac
    release=$(gh api "repos/$2/releases/$which" --jq '.tag_name, .assets[].name' 2>"$tmp/err") ||
        problem "$what cannot be found: $(tail -n 1 "$tmp/err")" || return 1
    at=https://github.com/$2/releases/download/$(echo "$release" | head -n 1)
    # The one package of the release: <id>-<version>.tar.gz
    name=$(echo "$release" | grep "^$1-[0-9].*\.tar\.gz$") || problem "$what has no package of $1" || return 1
    [ "$(echo "$name" | wc -l)" = 1 ] || problem "$what has several packages of $1" || return 1
    version=${name#"$1"-}
    version=${version%.tar.gz}
    [ "$3" = latest ] || [ "$3" = "$version" ] || problem "$what has version $version" || return 1
}

# download ID DIR: what find_release found; DIR gets all of it or nothing
download() {
    rm -rf "$tmp/app"
    mkdir "$tmp/app"
    curl -fsSL --retry 3 -o "$tmp/app/$name" "$at/$name" ||
        problem "$at/$name cannot be downloaded; is its repository public?" || return 1
    toml=$(tar -xOzf "$tmp/app/$name" app.toml) || problem "$name has no app.toml" || return 1
    { echo "$toml" | grep -qx "id *= *\"$1\"" && echo "$toml" | grep -qx "version *= *\"$version\""; } ||
        problem "$name is not $1 $version by its app.toml" || return 1
    echo "$at/$name" >"$tmp/app/$name.url"
    for c in $(echo "$release" | grep -- '-catalogue\.json$' || true); do
        curl -fsSL --retry 3 -o "$tmp/app/$c" "$at/$c" || problem "$at/$c cannot be downloaded" || return 1
    done
    mv "$tmp/app"/* "$2/"
}

sed 's/#.*//' "${APPS_TXT:-$HERE/apps.txt}" | awk '
    NF == 0 { next }
    NF == 1 || NF > 3 { print "apps.txt: not \"id repository [version]\": " $0 >"/dev/stderr"; bad = 1; exit }
    seen[$1]++ { print "apps.txt: " $1 " is there twice" >"/dev/stderr"; bad = 1; exit }
    { v = NF == 3 ? $3 : "latest"; sub(/^v/, "", v); print $1, $2, v }
    END { exit bad }' >"$tmp/apps"

if [ "$1" != list ]; then
    mkdir -p "$1"
    : >"$1/keep"
fi
failed=0
while read -r id repo want; do
    if find_release "$id" "$repo" "$want" && { [ "$1" = list ] || download "$id" "$1"; }; then
        if [ "$1" = list ]; then echo "$id $version $at/$name"; else echo "$id $version"; fi
        continue
    fi
    failed=1
    was=
    [ -z "$LAST" ] || was=$(jq -r --arg id "$id" '.apps[] | select(.id == $id) | "\(.id) \(.version) \(.url)"' "$LAST")
    if [ -z "$was" ]; then
        echo "::warning::$id is left out of the store: $(cat "$tmp/why")" >&2
    else
        echo "::warning::$id stays at $(echo "$was" | cut -d' ' -f2) in the store: $(cat "$tmp/why")" >&2
        if [ "$1" = list ]; then echo "$was"; else echo "$id" >>"$1/keep"; fi
    fi
done <"$tmp/apps"
[ "${STRICT:-}" != 1 ] || [ "$failed" = 0 ]
