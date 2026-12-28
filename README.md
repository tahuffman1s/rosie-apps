# rosie-apps

The store of [Rosie](https://github.com/tahuffman1s/rosie), the e-reader interface of eros
(PocketBook InkPad Lite PB970): links to the apps, each of which has a repository of its own.
Nothing here is installed by default; Rosie's App Store lists these and installs the ones you pick.

| App | Id | What it does |
|---|---|---|
| [Terminal](https://github.com/tahuffman1s/rosie-terminal) | `eros.terminal` | VT100/xterm terminal on a pty running `/bin/sh`, on-screen keyboard, partial e-ink refresh, font size |
| [Calendar](https://github.com/tahuffman1s/rosie-calendar) | `eros.calendar` | Month, week, day and agenda views over local iCalendar files in `/mnt/ext1/eros/calendar/` and CalDAV accounts (iCloud, Fastmail, Nextcloud, Radicale, ...; not Google), two-way sync with offline edits, reminders while open |
| [Notes](https://github.com/tahuffman1s/rosie-notes) | `eros.notes` | Plain-text and Markdown notes in `/mnt/ext1/notes/`, list, editor, search |
| [Files](https://github.com/tahuffman1s/rosie-files) | `eros.files` | Browse internal storage and the SD card; copy, move, rename, delete with confirmation; sizes and free space |
| [LocalSend](https://github.com/tahuffman1s/rosie-localsend) | `eros.localsend` | Send and receive files with the official LocalSend apps (protocol v2); books land in the library |
| [Fonts](https://github.com/tahuffman1s/rosie-fonts) | `eros.fonts` | Download freely licensed reading fonts (checksum-pinned, signed list) into `/mnt/ext1/fonts` for the reader |
| [Dictionaries](https://github.com/tahuffman1s/rosie-dictionaries) | `eros.dictionaries` | Download freely licensed dictionaries (WordNet, GCIDE, 300+ FreeDict/Wiktionary pairs; checksum-pinned, signed list) into `/mnt/ext1/dictionaries` for the reader's word lookup |
| [Buttons](https://github.com/tahuffman1s/rosie-buttons) | `eros.buttons` | Remap the device keys (writes `/mnt/ext1/eros/keymap.toml`, see [docs/keymap.md](https://github.com/tahuffman1s/rosie-buttons/blob/main/docs/keymap.md)); key test view |
| [Weather](https://github.com/tahuffman1s/rosie-weather) | `eros.weather` | Current conditions, next 24 h and 10 days for saved places (Open-Meteo, no account), cached for offline use |
| [Feeds](https://github.com/tahuffman1s/rosie-feeds) | `eros.feeds` | Feed reader (RSS, Atom, JSON Feed): finds a site's feeds from its address, a directory of feeds to browse by topic, keeps articles for offline reading in pages, full-text fetch, send to the reader, OPML |
| [MTG](https://github.com/tahuffman1s/rosie-mtg) | `eros.mtg` | Magic: The Gathering companion: life counter for 2 to 4 players (below zero, poison, commander damage and tax, undo), d6, 2d6, d20 and coin, card lookup on Scryfall with rules text, rulings, legality and the card image, keyword glossary, collection imported from ManaBox |
| [OPDS](https://github.com/tahuffman1s/rosie-opds) | `eros.opds` | Browser for OPDS book catalogs (OPDS 1.x and 2.0): add your own Calibre, Kavita or Komga server or a public library, browse and search it, HTTP Basic login, download books into the library and open them in the reader |
| [Hidden Word](https://github.com/tahuffman1s/rosie-hiddenword) | `eros.hiddenword` | Word-guessing game: find the hidden word in six guesses, marked in black, grey and white for the panel; a word of the day picked from the date, practice rounds with words of 4 to 7 letters, hard mode, statistics, the word's meaning from an installed dictionary; no network |
| [Inkblot](https://github.com/tahuffman1s/rosie-inkblot) | `eros.inkblot` | Picture logic puzzles (nonograms): the numbers tell which squares are black and a picture appears; 30 drawn pictures, an ink blot of the day picked from the date and as many more blots as you like, none of which needs a guess; hints, undo; no network |
| [Inkboy](https://github.com/tahuffman1s/rosie-inkboy) | `eros.inkboy` | Plays your own Game Boy and Game Boy Color game files: buttons on the screen that can be held, the place in a game kept by itself, three save slots, fast forward, and a picture drawn quickly while it moves and in clean greys when it stands still; comes with a practice room and no games; no sound |
| [Wiki](https://github.com/tahuffman1s/rosie-wiki) | `eros.wiki` | Wikipedia without a connection: downloads editions from Kiwix (Wikipedia and its sister projects, many languages; resumable, checksum-checked) and reads the ZIM files itself, with articles set natively in pages (tables, pictures, links), search by title, contents and history |
| [NetSurf](https://github.com/tahuffman1s/rosie-netsurf) | `eros.netsurf` | Web browser: NetSurf 3.11 (GPL-2.0, a separate C program) with a screen and touch backend for eros; pages turn instead of scrolling |
| [Chromium](https://github.com/tahuffman1s/rosie-chromium) | `eros.chromium` | Web browser: upstream Chromium's own engine, cut down for the reader (software drawing, no video, no printing, eight pictures a second), in Rosie's frame with her keyboard, the page drawn through Tusche; can be the app that opens links; moved to a newer upstream release by a job that is started by hand |
| [Calculator](https://github.com/tahuffman1s/rosie-calculator) | `eros.calculator` | Basic and scientific calculator: the answer shown as you type, usual precedence, per cent as on a desk calculator, trigonometry in degrees or radians, powers, roots, logarithms, factorials, a history of 100 calculations to reuse answers from, USB keyboard; no network |
| [Inkfiend](https://github.com/tahuffman1s/rosie-inkfiend) | `eros.inkfiend` | The Doom engine (doomgeneric, GPL-2.0) in black and white dots made for the panel: plays WAD files you provide, or Freedoom (a free game for the engine, fetched on request); buttons on the screen that can be held, page keys fire and use, USB keyboard, the game's own saves; comes with no game data; no sound |
| [Inkblade](https://github.com/tahuffman1s/rosie-inkblade) | `eros.inkblade` | A 3D sword-fighting game played with a pen: draw a line on the island and the knight of ink runs it, cutting what it crosses, while time nearly stands still; draw a ring and that piece of the paper falls out for good; turn the page with the page keys and fight on its back; its own renderer in black and white dots, 25 pictures a second; runs kept between floors; no network, no sound |
| [Inkcadet](https://github.com/tahuffman1s/rosie-inkcadet) | `eros.inkcadet` | 3D Pinball - Space Cadet (the SpaceCadetPinball engine) in black and white dots, with the game's own menus and panel; needs your own `PINBALL.DAT` or `CADET.DAT` |
| [Inksaga](https://github.com/tahuffman1s/rosie-inksaga) | `eros.inksaga` | Inksaga: The Palimpsest Crown, an old-school turn-based fantasy RPG made for the page: tap to walk, draw glyphs with a finger to cast, scribble on walls to take rubbings, turn the reader upside down to walk the back of the world; ten chapters, seven companions, three guilds, three endings; in sixteen greys; no network, no sound |
| [Almanac](https://github.com/tahuffman1s/rosie-almanac) | `eros.almanac` | The sky, a day to a page: the moon's phase and when it rises and sets, sunrise and sunset, how long the day is and whether the light is coming or going, a month of moons; worked out on the reader for a city you choose; no network |
| [KOReader](https://github.com/tahuffman1s/rosie-koreader) | `eros.koreader` | KOReader, the document reader (EPUB, PDF, DjVu, CBZ, FB2 and more): upstream's own release, unchanged, with a screen, touch, light and sleep layer for eros and Rosie's keyboard; can be the reader that opens the books you open in Rosie; follows upstream by itself (a daily job builds, tries and publishes each new release) |

## How it works

- Each app is tested, built and released in its own repository, by the workflow they share
  ([app.yml](.github/workflows/app.yml)): a push to its `main` with a new version becomes a release.
- [store/apps.txt](store/apps.txt) is the list of apps and their repositories, and of the
  version of an app that should not be in its latest one.
- After a release, and every hour, [store.yml](.github/workflows/store.yml) looks at the releases. If one is
  new, it makes an index with the address, size and sha256 of every package, signs it with Rosie's
  release key and releases it here. Rosie reads that index and downloads the apps from their own
  repositories.
- When the [Rosie SDK](https://github.com/tahuffman1s/rosie-sdk) changes, the apps that use the changed
  part of it are tested with it and released again by themselves.

[docs/release.md](docs/release.md) has the formats, and how to add an app. The app format and how to
make an app are in the SDK's [docs/apps.md](https://github.com/tahuffman1s/rosie-sdk/blob/main/docs/apps.md).

Licence: AGPL-3.0, like Rosie.
