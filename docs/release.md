# How the store is made

## Releasing an app

In the app's repository: raise `version` in `app.toml` (and in `Cargo.toml`, where it is the same
number; the packer checks) and push to `main`. The shared workflow (`.github/workflows/app.yml` here)
tests it, builds it static for `armv7-unknown-linux-musleabihf`, packs it with `xtask package` and
releases it as `v<version>`. A push with a version that is released already is only built and
tested. Within the hour the store has it; to have it at once, start the `store` workflow here by
hand (Actions, store, Run workflow).

What cargo alone does not build has a `ci.sh` in its repository, which the workflow runs instead
(NetSurf, KOReader, Chromium).

## Adding an app

1. A repository with the crate, `app.toml` and the icon at the top, and this as
   `.github/workflows/app.yml`:

   ```yaml
   name: app
   on:
     push:
       branches: [main]
     pull_request:
     workflow_dispatch:
   permissions:
     contents: write
   jobs:
     app:
       uses: tahuffman1s/rosie-apps/.github/workflows/app.yml@main
   ```
   and, for an app made with the SDK, `sdk.yml`, which follows it: copy the one of
   [rosie-notes](https://github.com/tahuffman1s/rosie-notes/blob/main/.github/workflows/sdk.yml).
2. It has to be public: the reader downloads from it.
3. When it has a release, a line in `store/apps.txt` here.

## The index

`.github/workflows/store.yml` runs every hour and on a push to `main`. `store/fetch.sh` asks each
repository of `store/apps.txt` for its latest release. When an id, version or address differs from
`index.json` of the latest release here, the packages are downloaded (without a token, as the reader
does), checked against their own `app.toml`, and written into a new index with address, size and
sha256. The index is signed and released under the last tag with its last number raised by one.

If one app of the list has no release, or cannot be downloaded, the run fails and the store stays as
it was.

`ROSIE_SIGNING_KEY` is a repository secret holding the full text of the unencrypted minisign secret key
file. It is only here: the apps' repositories cannot sign anything. The public key in
`keys/rosie-release.pub` is the same one Rosie ships. `xtask keygen <dir>` makes such a pair.

## Package layout

`<id>-<version>.tar.gz`, a gzip tar built by Rosie's `store::pack` (files at the top level, sorted, mtime 0; the exec is 0755). Layout, per `docs/apps.md` of the SDK: `app.toml` (`id` like `eros.<name>`, `exec = "bin/<name>"`), `icon.svg` (or `.png`), and the binary at the `exec` path. `xtask package` stages the app and packs it, with whatever its build left in
`<binary>.files/`. Packages are not signed: the signed index has their sha256.

## index.json

```json
{"format":1,"generated":"2026-12-09T10:00:00Z",
 "apps":[{"id":"eros.notes","name":"Notes","version":"0.1.0","description":"...","author":"...",
          "min_rosie":"0.2.0","permissions":["wifi"],
          "url":"https://github.com/tahuffman1s/rosie-notes/releases/download/v0.1.0/eros.notes-0.1.0.tar.gz","sha256":"<hex>","size":123,"icon_png":"<base64 PNG>","icon_svg":"<base64 SVG>"}]}
```

These are Rosie's `store::Index` / `IndexEntry` types. `generated` is RFC 3339 UTC. For a PNG icon, `icon_png` is its base64. For an SVG icon, `icon_svg` is the base64 of the SVG and `icon_png` is a 128x128 greyscale PNG rasterised from it at packaging time, for older Rosie releases that only read `icon_png`. `size` and `sha256` describe the package file. `url` is where the app's own repository released it. Apps are sorted by file name.

## How Rosie verifies

1. Fetch `index.json` and `index.json.minisig`; verify with `keys/rosie-release.pub` via `rosie_app::store::verify_index`. Reject on failure.
2. For an app to install, check `min_rosie`, download `url`, and compare its length and SHA-256 with `size` and `sha256`.
3. Only then `store::install`.

## Catalogues

Fonts and Dictionaries refresh their lists from `fonts-catalogue.json` and
`dictionaries-catalogue.json` (each with `.minisig`) of the latest release here. The files come from
the releases of those two apps and are signed here with the index. A new list therefore needs a
new version of its app.
