# Dictionaries

`eros.dictionaries` — download freely licensed dictionaries for the reader's word lookup
(long-press a word in a book; pick the dictionary in Settings, Reading, Dictionary).

- **Catalogue**: 311 dictionaries in 41 languages, shipped with the app (`catalogue.json`) and
  refreshable from a signed copy published with each rosie-apps release ("Check for new").
  Every entry pins its file by HTTPS URL, size and SHA-256; nothing is re-hosted, the app
  downloads from the publisher.
  - Monolingual English (Debian `dict-*` packages, trixie, dictd format converted on the
    device): WordNet 3.0 (Princeton licence), GCIDE (GPL-2.0+), FOLDOC (GFDL-1.1+), the
    Jargon File and the Devil's Dictionary (public domain).
  - 306 FreeDict StarDict builds (https://freedict.org, versioned releases): bilingual pairs,
    most from WikDict (Wiktionary, CC BY-SA 4.0), Ding German-English (GPL-3 + AGPL-3),
    JMdict Japanese (EDRDG, CC BY-SA 3.0, with the EDRDG acknowledgement) and others (GPL).
    Dictionaries under 5000 headwords or marked small, low quality or unstable by FreeDict are
    left out.
  - Left out: CC-CEDICT and JMdict/EDICT direct (only rolling, unversioned files, so no
    checksum can be pinned; FreeDict's JMdict builds are included instead), proprietary
    dictionaries, sources without HTTPS or with terms against automated download.
- **Install** (`src/install.rs`): free-space check (download + installed size + 8 MB) before any
  request; resumable download to `<app-data>/downloads/*.part` (Range), size and SHA-256
  verified; streamed unpacking (`.tar.xz`, `.tar.gz`, `.deb`; xz on a thread with a bounded
  pipe; members with absolute or `..` paths refuse the archive; links and devices are never
  created; entry, file and total size limits) into `<app-data>/staging/<id>`; the result is
  opened with Rosie's own StarDict code and must answer a sample lookup; licence files, an
  `ABOUT.txt` (source, URL, checksum, licence, attribution) and `installed.json` are written
  beside it; then it is renamed to `/mnt/ext1/dictionaries/<id>/` (an old version is moved
  away first and deleted last). Any failure leaves the dictionaries folder untouched; a
  partial download is kept for resuming, a corrupt one is deleted. Leftovers of an
  interrupted run are cleared at start.
- **Layout on the device**: `/mnt/ext1/dictionaries/<id>/<id>.ifo .idx .dict [.syn]` plus
  `COPYING`/`copyright`/`README`, `ABOUT.txt`, `installed.json`. The data file is a plain
  `.dict`: Rosie's reader up to eros 0.2.0 cannot read real dictzip `.dict.dz` files (fixed in
  Rosie for the next release). Plain files also look up fastest; the price is space (for
  example German-English: 36 MB download, 244 MB installed; WordNet 11 MB / 34 MB). Storage is
  the internal volume only: eros mounts no SD card and the reader looks only in
  `/mnt/ext1/dictionaries`.
- **Network**: `ureq` with rustls and the webpki roots (as Rosie's updater and store), HTTPS
  only (also across redirects), 15 s connect and 60 s read timeouts, no telemetry, user agent
  `rosie-dictionaries`. Wi-Fi off or not connected is reported before starting.
- **UI**: languages (English first) → dictionaries (monolingual first, then from and into the
  language) → detail with sizes, free space, licence and attribution, Download / Update /
  Remove / Licence / Try a word. One download at a time; progress redraws only on a 5 % step
  or a phase change. Test lookups run on a thread. Page keys turn pages, Back goes back.
- **Permissions**: `wifi`, `network`, `books-write`.

## Building the catalogue

```
cargo run -p rosie-dictionaries --release --bin dict-catalogue -- build \
    --cache target/dict-catalogue-cache --report target/dict-catalogue-report.md
```

reads `catalogue.src.toml`, downloads every file once, checks it against the publisher's own
checksum (FreeDict's SHA-512, Debian's SHA-256 from the Packages index), unpacks it with the
app's code, opens it, picks and checks a sample word, reads the licence from the dictionary and
writes `catalogue.json`. Bump `version` in the source file for every published change (the app
takes a refreshed list only if its version is higher). The release workflow publishes it as
`dictionaries-catalogue.json` with a minisign signature by the Rosie release key.

## Tests and screenshots

```
cargo test -p rosie-dictionaries                                   # host
cargo test -p rosie-dictionaries -- --ignored                      # real HTTPS and real samples
apps/dictionaries/sim/render.sh docs/screenshots                   # DICTIONARIES_DEMO scenes
```
