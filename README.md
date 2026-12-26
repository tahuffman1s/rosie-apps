# rosie-apps

Optional apps for [Rosie](https://github.com/tahuffman1s/rosie), the e-reader interface of eros
(PocketBook InkPad Lite PB970). Nothing here is installed by default: Rosie's App Store lists the
apps from this repository's signed release index and installs the ones you pick.

| App | Id | What it does |
|---|---|---|
| [Terminal](apps/terminal/README.md) | `eros.terminal` | VT100/xterm terminal on a pty running `/bin/sh`, on-screen keyboard, partial e-ink refresh, font size |
| [Calendar](apps/calendar/README.md) | `eros.calendar` | Month, week, day and agenda views over local iCalendar files in `/mnt/ext1/eros/calendar/` and CalDAV accounts (iCloud, Fastmail, Nextcloud, Radicale, ...; not Google), two-way sync with offline edits, reminders while open |
| [Notes](apps/notes/README.md) | `eros.notes` | Plain-text and Markdown notes in `/mnt/ext1/notes/`, list, editor, search |
| [Files](apps/files/README.md) | `eros.files` | Browse internal storage and the SD card; copy, move, rename, delete with confirmation; sizes and free space |
| [LocalSend](apps/localsend/README.md) | `eros.localsend` | Send and receive files with the official LocalSend apps (protocol v2); books land in the library |
| [Fonts](apps/fonts/README.md) | `eros.fonts` | Download freely licensed reading fonts (checksum-pinned, signed list) into `/mnt/ext1/fonts` for the reader |
| [Dictionaries](apps/dictionaries/README.md) | `eros.dictionaries` | Download freely licensed dictionaries (WordNet, GCIDE, 300+ FreeDict/Wiktionary pairs; checksum-pinned, signed list) into `/mnt/ext1/dictionaries` for the reader's word lookup |
| [Buttons](apps/buttons/README.md) | `eros.buttons` | Remap the device keys (writes `/mnt/ext1/eros/keymap.toml`, see [docs/keymap.md](docs/keymap.md)); key test view |
| [Weather](apps/weather/README.md) | `eros.weather` | Current conditions, next 24 h and 10 days for saved places (Open-Meteo, no account), cached for offline use |
| [Feeds](apps/feeds/README.md) | `eros.feeds` | Feed reader (RSS, Atom, JSON Feed): finds a site's feeds from its address, a directory of feeds to browse by topic, keeps articles for offline reading in pages, full-text fetch, send to the reader, OPML |
| [MTG](apps/mtg/README.md) | `eros.mtg` | Magic: The Gathering companion: life counter for 2 to 4 players (below zero, poison, commander damage and tax, undo), d6, 2d6, d20 and coin, card lookup on Scryfall with rules text, rulings, legality and the card image, keyword glossary, collection imported from ManaBox |
| [OPDS](apps/opds/README.md) | `eros.opds` | Browser for OPDS book catalogs (OPDS 1.x and 2.0): add your own Calibre, Kavita or Komga server or a public library, browse and search it, HTTP Basic login, download books into the library and open them in the reader |
| [Hidden Word](apps/hiddenword/README.md) | `eros.hiddenword` | Word-guessing game: find the hidden word in six guesses, marked in black, grey and white for the panel; a word of the day picked from the date, practice rounds with words of 4 to 7 letters, hard mode, statistics, the word's meaning from an installed dictionary; no network |
| [Inkblot](apps/inkblot/README.md) | `eros.inkblot` | Picture logic puzzles (nonograms): the numbers tell which squares are black and a picture appears; 30 drawn pictures, an ink blot of the day picked from the date and as many more blots as you like, none of which needs a guess; hints, undo; no network |
| [Inkboy](apps/inkboy/README.md) | `eros.inkboy` | Plays your own Game Boy and Game Boy Color game files: buttons on the screen that can be held, the place in a game kept by itself, three save slots, fast forward, and a picture drawn quickly while it moves and in clean greys when it stands still; comes with a practice room and no games; no sound |
| [Wiki](apps/wiki/README.md) | `eros.wiki` | Wikipedia without a connection: downloads editions from Kiwix (Wikipedia and its sister projects, many languages; resumable, checksum-checked) and reads the ZIM files itself, with articles set natively in pages (tables, pictures, links), search by title, contents and history |
| [NetSurf](apps/netsurf/README.md) | `eros.netsurf` | Web browser: NetSurf 3.11 (GPL-2.0, a separate C program) with a screen and touch backend for eros; pages turn instead of scrolling |
| [Chromium](apps/chromium/README.md) | `eros.chromium` | Web browser: upstream Chromium's own engine, cut down for the reader (software drawing, no video, no printing, eight pictures a second), in Rosie's frame with her keyboard, the page drawn through Tusche; can be the app that opens links; moved to a newer upstream release by a job that is started by hand |
| [Calculator](apps/calculator/README.md) | `eros.calculator` | Basic and scientific calculator: the answer shown as you type, usual precedence, per cent as on a desk calculator, trigonometry in degrees or radians, powers, roots, logarithms, factorials, a history of 100 calculations to reuse answers from, USB keyboard; no network |
| [Inkfiend](apps/inkfiend/README.md) | `eros.inkfiend` | The Doom engine (doomgeneric, GPL-2.0) in black and white dots made for the panel: plays WAD files you provide, or Freedoom (a free game for the engine, fetched on request); buttons on the screen that can be held, page keys fire and use, USB keyboard, the game's own saves; comes with no game data; no sound |
| [Inkblade](apps/inkblade/README.md) | `eros.inkblade` | A 3D sword-fighting game played with a pen: draw a line on the island and the knight of ink runs it, cutting what it crosses, while time nearly stands still; draw a ring and that piece of the paper falls out for good; turn the page with the page keys and fight on its back; its own renderer in black and white dots, 25 pictures a second; runs kept between floors; no network, no sound |
| [Inkcadet](apps/inkcadet/README.md) | `eros.inkcadet` | 3D Pinball - Space Cadet (the SpaceCadetPinball engine) in black and white dots, with the game's own menus and panel; needs your own `PINBALL.DAT` or `CADET.DAT` |
| [Almanac](apps/almanac/README.md) | `eros.almanac` | The sky, a day to a page: the moon's phase and when it rises and sets, sunrise and sunset, how long the day is and whether the light is coming or going, a month of moons; worked out on the reader for a city you choose; no network |
| [KOReader](apps/koreader/README.md) | `eros.koreader` | KOReader, the document reader (EPUB, PDF, DjVu, CBZ, FB2 and more): upstream's own release, unchanged, with a screen, touch, light and sleep layer for eros and Rosie's keyboard; can be the reader that opens the books you open in Rosie; follows upstream by itself (a daily job builds, tries and publishes each new release) |

Screenshots from the simulator are in [docs/screenshots/](docs/screenshots/).

## Layout

- `apps/<name>/`: one crate per app. The core logic is a UI-free library with unit tests; the UI
  (`src/main.rs` and its modules) is built on the `rosie-app` SDK. Each has `app.toml`, `icon.svg`,
  `sim/` scripts and a README.
- `crates/tusche-rosie/`: Rosie's display as a panel of [Tusche](https://github.com/tahuffman1s/tusche),
  the dot renderer Inkboy, Inkfiend and Inkblade draw through (greys as dots, tiles, and the
  pacing of what goes to the panel). Tusche is declared once in the root `Cargo.toml`, pinned to a
  commit.
- `apps/chromium/`: Chromium's engine, built from upstream's source by its own workflow, and
  the app around it, a crate in `shell/` ([apps/chromium/README.md](apps/chromium/README.md)).
- `apps/netsurf/`, `apps/koreader/`: not crates. Each has a `build.sh` that leaves its binary and
  a `<name>.files/` folder for the package; KOReader is not compiled at all but taken from
  upstream's release ([apps/koreader/README.md](apps/koreader/README.md)).
- `xtask/`: packaging, index and signing tool (`cargo run -p xtask -- <command>`).
- `.github/workflows/release.yml`: builds every app static for `armv7-unknown-linux-musleabihf`,
  packages, signs the index and publishes a release on a `v*` tag. See [docs/release.md](docs/release.md).
- `.github/workflows/koreader.yml`: every day, moves the KOReader app to upstream's latest release
  if it builds and passes its smoke test, and starts the release workflow.
- `.github/workflows/chromium.yml`: the same for Chromium's stable releases, but only when
  started by hand; it builds the engine in stages (`chromium-stage.yml`) and keeps it as a pre-release.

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
