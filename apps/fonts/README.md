# fonts

Download freely licensed reading fonts (serif, sans, slab, mono, accessible, world scripts) into the folder
Rosie reads user fonts from. Rust, static; downloads over HTTPS (ureq + rustls, certificates validated, webpki
roots). No telemetry: the only requests are the font files and the signed list.

Status: core library and Rosie UI done (`src/app.rs`, binary `fonts`); not yet tried on the device.

## Using it

- List: filter (All, Serif, Sans, Slab, Mono, Accessible, World), paged list with the name preview, "Serif · 4
  styles · 1.2 MB" and the state (Installed, Update, Incomplete, a percentage while downloading). "Update list"
  fetches the signed list and says what it found in one line.
- Detail: preview (a real paragraph in the font once installed), category, styles, scripts, designer, licence,
  size. Download / Update / Repair, or Remove (with a confirm screen). A progress bar with "3.1 of 12.7 MB" and
  Cancel while downloading; progress is redrawn at most every 2 s and only after a 5 % step.
- One job at a time. Cancel keeps the partial files; downloading again resumes (HTTP Range).
- Wi-Fi is checked first: off -> "Wi-Fi is off." with "Turn on Wi-Fi" (waits up to 20 s, then continues the
  download); radio on but not connected -> "Not connected to a network" with Retry.
- After installing: choose the font in the reader's Settings > Font and layout > Font.
- Keys: page keys turn pages, Back goes back (exits from the list), Home exits. Leaving cancels a running job.

## Files

- Fonts: `<ROSIE_BOOKS>/fonts/` (eros `/mnt/ext1/fonts`). Licence: `<Name>-LICENSE.txt` beside them.
- Downloads go to `<ROSIE_BOOKS>/fonts/.rosie-fonts-partial/` and are renamed into place only after every file
  is checked (sha256 and a font parse), so the reader never sees half a family.
- `<ROSIE_APP_DATA>/installed.json` (what was installed, for update detection),
  `<ROSIE_APP_DATA>/catalogue.json` + `.minisig` (cached signed list).

## The catalogue

Curated and checksum-pinned (URLs at fixed commits, sha256 and size per file). Source: `catalogue.src.toml`;
`cargo run -p xtask -- fonts-catalogue` downloads, checks and writes `catalogue.json` (with previews), which is
compiled into the app. The app refreshes it from the signed `fonts-catalogue.json` in the rosie-apps releases
(minisign, Rosie release key); a list is used only if its signature verifies and its version is newer.

## Screenshots

`FONTS_DEMO=<scene>` (list, list-world, detail, installed, progress, offline, error-space, remove-confirm):
seeded data, no networking. Scripts in `sim/`; images `docs/screenshots/fonts-*.png`. The `installed` scene
copies any TTF found on the computer into `$ROSIE_BOOKS/fonts` to render a real sample.

## Tests

`cargo test -p rosie-fonts`: core unit tests, a local HTTP server test, and `tests/flow.rs` (taps through the UI
with an in-memory transport: filter, open, download, Wi-Fi off, turn on Wi-Fi, remove, low storage; they need
`../rosie/assets/fonts/Bitter-Regular.ttf` and skip silently without it).

## Not done

Not run on the device or against GitHub over TLS. No search box. Update list runs only when asked. No
uninstall of fonts that were not installed by this app.

The icon is `icon.svg`.
