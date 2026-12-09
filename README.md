# rosie-apps

Optional apps for [Rosie](https://github.com/tahuffman1s/rosie), the e-reader interface of eros
(PocketBook InkPad Lite PB970). Nothing here is installed by default: Rosie's App Store lists the
apps from this repository's signed release index and installs the ones you pick.

| App | Id | What it does |
|---|---|---|
| [Terminal](apps/terminal/README.md) | `eros.terminal` | VT100/xterm terminal on a pty running `/bin/sh`, on-screen keyboard, partial e-ink refresh, font size |
| [Calendar](apps/calendar/README.md) | `eros.calendar` | Month, week and day views over local iCalendar files in `/mnt/ext1/eros/calendar/`, reminders while open |
| [Notes](apps/notes/README.md) | `eros.notes` | Plain-text and Markdown notes in `/mnt/ext1/notes/`, list, editor, search |
| [Files](apps/files/README.md) | `eros.files` | Browse internal storage and the SD card; copy, move, rename, delete with confirmation; sizes and free space |
| [LocalSend](apps/localsend/README.md) | `eros.localsend` | Send and receive files with the official LocalSend apps (protocol v2); books land in the library |
| [Buttons](apps/buttons/README.md) | `eros.buttons` | Remap the device keys (writes `/mnt/ext1/eros/keymap.toml`, see [docs/keymap.md](docs/keymap.md)); key test view |

Screenshots from the simulator are in [docs/screenshots/](docs/screenshots/).

## Layout

- `apps/<name>/`: one crate per app. The core logic is a UI-free library with unit tests; the UI
  (`src/main.rs` and its modules) is built on the `rosie-app` SDK. Each has `app.toml`, `icon.png`,
  `sim/` scripts and a README.
- `xtask/`: packaging, index and signing tool (`cargo run -p xtask -- <command>`).
- `.github/workflows/release.yml`: builds every app static for `armv7-unknown-linux-musleabihf`,
  packages, signs the index and publishes a release on a `v*` tag. See [docs/release.md](docs/release.md).

The app format and SDK are described in Rosie's `docs/apps.md`. The `rosie-app` and
`rosie-update` dependencies are declared once in the root `Cargo.toml` (path for local work, git
pinned to a commit for CI).

## Building

```
cargo test                                                       # host
cargo build --release --target armv7-unknown-linux-musleabihf    # device (Bootlin toolchain, .cargo/config.toml)
ROSIE_PLATFORM=sim ROSIE_SIM_SCRIPT=apps/notes/sim/edit.txt ROSIE_SIM_OUT=out.png cargo run -p rosie-notes
```

Licence: AGPL-3.0, like Rosie.
