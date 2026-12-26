# Releasing rosie-apps

## Cutting a release

1. Bump each changed app's crate version and its `apps/<id>/app.toml` `version` (they must match; `package` fails otherwise). A new app counts as a change.
2. Push to `main`. The workflow compares the apps' ids and versions with `index.json` of the latest release; when they differ it releases, under the latest release's tag with its last number raised by one (`v0.3.6` gives `v0.3.7`). The tag is created with the release, on the commit that was built. A push that changes no app version is built and tested but not released. To choose the tag yourself, push a `v*` tag instead: it is released as it is.
3. `.github/workflows/release.yml` builds every app for `armv7-unknown-linux-musleabihf` in release mode, then runs:

```
cargo run -p xtask --release -- package --target armv7-unknown-linux-musleabihf --out dist/
cargo run -p xtask --release -- index --out dist/ --base-url https://github.com/<owner>/rosie-apps/releases/download/<tag>
printf '%s' "$ROSIE_SIGNING_KEY" > "$RUNNER_TEMP/rosie.key"
cp apps/fonts/catalogue.json dist/fonts-catalogue.json
cargo run -p xtask --release -- sign --key "$RUNNER_TEMP/rosie.key" dist/index.json dist/fonts-catalogue.json dist/*.tar.gz
cargo run -p xtask --release -- verify --pubkey keys/rosie-release.pub dist/index.json dist/fonts-catalogue.json dist/*.tar.gz
```

   `ROSIE_SIGNING_KEY` is a repo secret holding the full text of the unencrypted minisign secret key file. `xtask` is built on `rosie-app` (feature `store`) and `rosie-update`, so packing, signing and index verification are Rosie's own code. Sign only `index.json` and the `.tar.gz` files (not the `.minisig` files). The workflow uploads everything in `dist/` to the GitHub release.

`xtask` also has `keygen <dir>` (writes `rosie.pub` and an unencrypted `rosie.key`). The public key in `keys/rosie-release.pub` is the same one Rosie ships.

## KOReader: releases that make themselves

The KOReader app (`apps/koreader`) follows upstream. `.github/workflows/koreader.yml` runs every day
and, when `koreader/koreader` has a newer release than `apps/koreader/upstream.env` names, builds the
app from it, runs `apps/koreader/smoke.sh` on x86_64 and on the ARM package under qemu-arm, commits
the new `upstream.env` and `app.toml` version to `main` as `github-actions[bot]`, and starts this
release workflow with `release: true` (a push made with the workflow token starts no workflow, a
`workflow_dispatch` does). The release workflow then sees a changed app version and releases as for
any push to `main`. A release of upstream's that does not build or pass is not committed; the run
fails and tries again the next day. Details: [apps/koreader/README.md](../apps/koreader/README.md).

Started by hand without `release: true`, the release workflow builds and tests without releasing,
as before.

## Chromium: an engine built apart

The Chromium app (`apps/chromium`) moves to upstream's stable releases in the same way, but only when started by hand, by
`.github/workflows/chromium.yml`. Its engine takes hours to build, so that workflow builds it
in stages and keeps it as a pre-release of this repository
(`chromium-engine-<version>-<n>`); `apps/chromium/upstream.env` has its sha256 sum, and the
release workflow only fetches it. Pre-releases do not count as the latest release, so the
store's index stays where it is. The
first engine, 159.0.8154.112, was built by hand with the same `build.sh`. Details:
[apps/chromium/README.md](../apps/chromium/README.md).

## Apps with a repository of their own

An app can live in its own repository instead of `apps/`, with its crate, `app.toml` and icon at
the top. Its `.github/workflows/app.yml` only calls the shared one here
(`.github/workflows/app.yml`), which tests and builds it and, on `main`, makes a release
`v<version>` with the package when `app.toml` has a new version.

`store/apps.txt` lists these apps (id and repository). `store.yml` looks every hour whether one of
them has a release the store does not have yet and starts the release workflow, which downloads
the package without a token, as the reader does (the repository has to be public), and writes its
address, size and sha256 into the signed index. The package itself stays where it is, and the
signing key stays here.

To move an app out: make the repository, release it there, make it public, and only then, in one
change, remove it from `apps/` and the root `Cargo.toml` and add it to `store/apps.txt`.

## Package layout

`dist/<id>-<version>.tar.gz`, a gzip tar built by Rosie's `store::pack` (files at the top level, sorted, mtime 0; the exec is 0755). Layout, per `rosie/docs/apps.md`: `app.toml` (`id` like `eros.<name>`, `exec = "bin/<name>"`), `icon.svg` (or `.png`), and the binary at the `exec` path. `xtask package` stages each app and packs it:

Each package is signed as `<file>.minisig` (trusted comment `file:<name>`, untrusted comment `signature from rosie-update`).

## index.json

```json
{"format":1,"generated":"2026-12-09T10:00:00Z",
 "apps":[{"id":"eros.notes","name":"Notes","version":"0.1.0","description":"...","author":"...",
          "min_rosie":"0.2.0","permissions":["wifi"],
          "url":"<base-url>/eros.notes-0.1.0.tar.gz","sha256":"<hex>","size":123,"icon_png":"<base64 PNG>","icon_svg":"<base64 SVG>"}]}
```

These are Rosie's `store::Index` / `IndexEntry` types. `generated` is RFC 3339 UTC. For a PNG icon, `icon_png` is its base64. For an SVG icon, `icon_svg` is the base64 of the SVG and `icon_png` is a 128x128 greyscale PNG rasterised from it at packaging time, for older Rosie releases that only read `icon_png`. `size` and `sha256` describe the package file. `url` is the base URL plus the file name; the signature is at `url + ".minisig"`. Apps are sorted by file name.

## How Rosie verifies

1. Fetch `index.json` and `index.json.minisig`; verify with `keys/rosie-release.pub` via `rosie_app::store::verify_index`. Reject on failure.
2. For an app to install, check `min_rosie`, download `url`, and compare its length and SHA-256 with `size` and `sha256`.
3. Optionally also fetch `<url>.minisig` and verify the package with `rosie_update::verify_file`.
4. Only then `store::install`.

## Fonts catalogue

The Fonts app (`apps/fonts`) ships its font list built in (`apps/fonts/catalogue.json`, compiled into the
binary) and can refresh it from `fonts-catalogue.json` + `.minisig` of the latest release, signed with the
same Rosie release key; the app takes it only if the signature verifies and its `version` is higher.

To change the list: edit `apps/fonts/catalogue.src.toml` (bump `version`), run
`cargo run -p xtask -- fonts-catalogue` (downloads every file, checks it is a static TTF/OTF that parses,
records sha256 and size, renders the preview images, writes `catalogue.json`), then
`cargo run -p xtask -- fonts-verify` (re-checks every URL and checksum). Commit both files; the next `v*`
release publishes and signs `fonts-catalogue.json`. Devices with an older app pick the new list up with
"Update list"; a new app release also carries it built in.
