#!/bin/sh
# Tries fetch.sh with made-up releases: gh and curl are replaced by files in a folder.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
mkdir "$T/bin" "$T/web"

# gh api repos/<repo>/releases/<which> --jq ...: the file web/<repo>/<which>, one name a line
cat >"$T/bin/gh" <<'X'
#!/bin/sh
f=$WEB/${2#repos/}
[ -f "$f" ] && cat "$f" || { echo '{"message":"Not Found"}'; echo "gh: Not Found (HTTP 404)" >&2; exit 1; }
X
# curl ... -o <file> <address>
cat >"$T/bin/curl" <<'X'
#!/bin/sh
while [ $# -gt 1 ]; do [ "$1" != -o ] || out=$2; shift; done
cp "$WEB/${1#https://github.com/}" "$out" 2>/dev/null
X
chmod +x "$T/bin/gh" "$T/bin/curl"
export WEB="$T/web" PATH="$T/bin:$PATH" APPS_TXT="$T/apps.txt" LAST="$T/last.json"

# release REPO ID VERSION [VERSION IN APP.TOML]: a release; the last one made is the latest
release() {
    d=$WEB/me/$1/releases
    mkdir -p "$d/tags" "$d/download/v$3"
    printf 'id = "%s"\nversion = "%s"\n' "$2" "${4:-$3}" >"$T/app.toml"
    tar -czf "$d/download/v$3/$2-$3.tar.gz" -C "$T" app.toml
    printf 'v%s\n%s-%s.tar.gz\n' "$3" "$2" "$3" | tee "$d/latest" >"$d/tags/v$3"
}
entry() { echo "{\"id\":\"$1\",\"version\":\"$2\",\"url\":\"https://x.test/$1-$2\"}"; }
n=0
is() {
    n=$((n + 1))
    [ "$2" = "$3" ] || { printf 'FAILED: %s\nexpected:\n%s\ngot:\n%s\n' "$1" "$2" "$3"; exit 1; }
    echo "ok $1"
}
dl=https://github.com/me

release a eros.a 1.0.0
release a eros.a 1.1.0
release b eros.b 2.0.0
echo "{\"apps\":[$(entry eros.a 0.9.0),$(entry eros.b 1.9.0)]}" >"$LAST"

printf '# apps\neros.a me/a   # the latest\neros.b me/b latest\n' >"$APPS_TXT"
is "the latest is the default" "eros.a 1.1.0 $dl/a/releases/download/v1.1.0/eros.a-1.1.0.tar.gz
eros.b 2.0.0 $dl/b/releases/download/v2.0.0/eros.b-2.0.0.tar.gz" "$("$HERE/fetch.sh" list)"

for v in 1.0.0 v1.0.0; do
    printf 'eros.a me/a %s\n' $v >"$APPS_TXT"
    is "version $v is taken when named" "eros.a 1.0.0 $dl/a/releases/download/v1.0.0/eros.a-1.0.0.tar.gz" "$("$HERE/fetch.sh" list)"
done

printf 'eros.a me/a 7.7.7\neros.b me/b\n' >"$APPS_TXT"
is "a version that is not there: the store keeps what it has" "eros.a 0.9.0 https://x.test/eros.a-0.9.0
eros.b 2.0.0 $dl/b/releases/download/v2.0.0/eros.b-2.0.0.tar.gz" "$("$HERE/fetch.sh" list 2>"$T/err")"
is "and says so" 1 "$(grep -c '^::warning::eros.a stays at 0.9.0 .*v7.7.7 of me/a cannot be found' "$T/err")"
is "strict: it fails" failed "$(STRICT=1 "$HERE/fetch.sh" list >/dev/null 2>&1 && echo passed || echo failed)"

release b eros.b 2.1.0 6.6.6
printf 'eros.a me/a\neros.b me/b\neros.c me/c\n' >"$APPS_TXT"
"$HERE/fetch.sh" "$T/dist" >/dev/null 2>"$T/err"
is "a broken package holds nobody up" "eros.a-1.1.0.tar.gz
eros.a-1.1.0.tar.gz.url
keep" "$(ls "$T/dist")"
is "it is kept" eros.b "$(cat "$T/dist/keep")"
is "a new app without a release is left out" 1 "$(grep -c '^::warning::eros.c is left out' "$T/err")"

for bad in 'eros.a' 'eros.a me/a 1.0.0 x' 'eros.a me/a
eros.a me/b'; do
    echo "$bad" >"$APPS_TXT"
    is "a bad list fails: $(echo "$bad" | tr '\n' ';')" failed "$("$HERE/fetch.sh" list >/dev/null 2>&1 && echo passed || echo failed)"
done
echo "$n checks passed"
