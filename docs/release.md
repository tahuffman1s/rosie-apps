# Releasing rosie-apps

## Cutting a release

1. Bump each changed app's crate version and its `apps/<id>/app.toml` `version` (they must match; `package` fails otherwise).
2. Push a tag `v*` (for example `v2026.12.1`).
3. `.github/workflows/release.yml` builds every app for `armv7-unknown-linux-musleabihf` in release mode, then runs:

```
cargo run -p xtask --release -- package --target armv7-unknown-linux-musleabihf --out dist/
cargo run -p xtask --release -- index --out dist/ --base-url https://github.com/<owner>/rosie-apps/releases/download/<tag>
printf '%s' "$ROSIE_SIGNING_KEY" > "$RUNNER_TEMP/rosie.key"
cargo run -p xtask --release -- sign --key "$RUNNER_TEMP/rosie.key" dist/index.json dist/*.tar.gz
cargo run -p xtask --release -- verify --pubkey keys/rosie-release.pub dist/index.json dist/*.tar.gz
```

   `ROSIE_SIGNING_KEY` is a repo secret holding the full text of the unencrypted minisign secret key file. `xtask` is built on `rosie-app` (feature `store`) and `rosie-update`, so packing, signing and index verification are Rosie's own code. Sign only `index.json` and the `.tar.gz` files (not the `.minisig` files). The workflow uploads everything in `dist/` to the GitHub release.

`xtask` also has `keygen <dir>` (writes `rosie.pub` and an unencrypted `rosie.key`). The public key in `keys/rosie-release.pub` is the same one Rosie ships.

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
