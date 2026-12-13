# NetSurf

The [NetSurf](https://www.netsurf-browser.org/) web browser, version 3.11, as an app: its
framebuffer front end with a screen and input backend for eros. App id `eros.netsurf`,
permissions `wifi`, `network`.

Status: runs in the simulator below (pages, HTTPS, touch, keyboard, Home). 0.1.0 was the first
build to run on the device; 0.2.0, with Rosie's look, has **not yet run on the device**.

## Using it

The screen, top to bottom: Rosie's status bar (time in the system's 12/24 h format, Wi-Fi,
battery), the toolbar, the page, and a line with what is loading and "page / pages".

- Toolbar: close (X), back, forward, start page (the house), the address, bookmark (the
  star), reload. While a page loads, reload is a stop button.
- The star keeps the page you are on; the star again lets it go. Bookmarks are listed on the
  start page and kept in `app-data/eros.netsurf/bookmarks.tsv`.
- A link to something that is not a page (a book, an archive) is saved to `Downloads` in the
  books folder, where Rosie's library finds it. The line under the page says how far it is;
  when a book is done it says "Tap here to read it", and a tap leaves the browser and opens
  the book in Rosie's reader.
- A sideways swipe moves a page that is wider than the screen.
- The Power key puts the device to sleep, as in Rosie's own apps; the next press wakes it
  to the same page.
- A USB keyboard types into the address and into pages (the on-screen keyboard stays away
  while one is attached); arrows, Page Up/Down, Home and End move the page, Esc goes back.
  A USB mouse works through Rosie, as in every app: click, wheel, side button for Back.
- Tap the address: it empties, the keyboard comes up. Type an address, or words to search
  for (anything with a space or without a dot goes to FrogFind, a search made for simple
  browsers; the search field on the start page does the same), then
  Enter. Putting the keyboard away without Enter brings the page's address back.
- Tap a text field on a page: the keyboard comes up and the page moves so the field is above
  it. The keyboard is Rosie's own, the one every app has (Rosie draws it over the browser);
  where Rosie offers none, the browser draws one of its own with the same layout. Shift for
  one capital, `?123` for symbols, the chevron puts it away.
- Tap a link to follow it. Swipe up or down, or press the page keys, to move a screen at a
  time (less a strip, so a line cut by the edge is whole on the next screen). Nothing scrolls
  smoothly: the panel could not keep up.
- Home leaves the browser. A swipe down from the top edge is left to Rosie (quick settings).
- Pages are drawn at 150 %: the panel has 150 dots an inch where pages count on 96, so most
  sites show their phone layout. `scale:<percent>` in a `Choices` file changes it.
- It starts on its own page: a search field and a few sites that read well here.
- What it shows well: pages that are text, pictures (PNG, JPEG, GIF, BMP, SVG) and CSS.
  JavaScript is NetSurf's own small engine: enough for simple scripts, not for web apps or
  most log-in pages. No WebP, no video, no sound.
- Cookies are kept in the app's data folder (`app-data/eros.netsurf/Cookies`). A `Choices` file
  there (NetSurf's options, `name:value` lines) overrides the app's own `res/Choices`.

## What is in the package

| | |
|---|---|
| `bin/netsurf` | NetSurf 3.11, static armv7 musl, with zlib, libpng, libjpeg, FreeType, expat, OpenSSL and curl linked in |
| `res/` | NetSurf's own resources (messages, default style sheets, toolbar pictures) |
| `res/fonts/` | Inter (Rosie's interface font: the browser's own text and pages' sans-serif), DejaVu Serif and Sans Mono; their licences beside them |
| `res/start.html` | the start page |
| `res/ca-bundle.crt` | Mozilla's CA certificates as published by the curl project |
| `res/Choices` | our defaults: pages at 150 %, JavaScript on |

## Licence

NetSurf is GPL version 2 only (with its exception for linking OpenSSL); it is a program of its
own here and links nothing from this repository's Rust code or from Rosie's SDK, which are AGPL.
`eros/eros.c` is MIT, as libnsfb is, so that it can be built into NetSurf. The package is built
by `build.sh` from the upstream source archives named and checksummed in it, plus
`eros/netsurf-3.11-eros.patch` and `eros/eros.c`: that is the complete source of the binary.

## How it is put together

- `eros/eros.c`: a libnsfb surface named `eros`.
  - Screen: NetSurf draws into a 825x1200 32-bit picture; `update` turns the changed area to
    8-bit grey, writes it rotated into `/dev/fb0` (1200x825) and remembers the area. The areas
    are shown with `EROS_IOC_UPDATE` when NetSurf next waits for input, so a page redraw is a
    few panel updates. First picture: one full GC16 refresh. After that partial GL16 updates
    with the driver's automatic fast mode; every 8th page-sized update is a full refresh.
  - Input: all `/dev/input/event*`. One finger (multitouch protocol B, slot 0): a tap is a
    click where it went down, a vertical swipe is Page Down / Page Up. Page keys likewise;
    Home quits. No pointer is drawn.
- `eros/eros.c` also: reads USB keyboards (it carries the text Rosie looks for,
  `rosie-sdk-input:typed:1`, so Rosie leaves them to it), looks for newly plugged input
  every few seconds, and sleeps on the Power key the way `rosie-platform` does (lights off,
  `/usr/sbin/eros-sleep pre`, `freeze` to `/sys/power/state`, `post`, lights back, one full
  refresh).
- `eros/eros_ui.c`, `eros/icons/`: Rosie's look, bookmarks, the start page (written to the
  data folder with the bookmarks in it) and downloads. The status bar (reads Rosie's `utc_offset` and
  `time_format`, the battery and `wlan0` in sysfs) and the line under the page, drawn with
  Rosie's greys, sizes and corner radius; the toolbar pictures are Heroicons (MIT) rendered
  once to PNG, which NetSurf builds in. GPL-2.0 like NetSurf.
- The on-screen keyboard is Rosie's, as in every app, when Rosie offers it. `eros.c`
  asks for it through `ROSIE_KEYBOARD` (`show <first row> 1`, `hide`), leaves its rows alone
  while it is up (nothing drawn there reaches the panel, touches there are dropped) and takes
  the keys Rosie sends on its input node (`EV_MSC` 0x40, the character) as the keys of a US
  keyboard; `eros_ui.c` only keeps a blank strip over the bottom of the page for it. See
  "The on-screen keyboard" in Rosie's `docs/apps.md`. Without Rosie's keyboard
  (`ROSIE_KEYBOARD` unset or not to be opened, as in `sim.sh`) `eros_ui.c` draws a keyboard
  of its own in that strip, laid out like Rosie's (pictures in `eros/icons/kb_*.png`), and
  says so in the app's log; a USB keyboard or `EV_MSC` records written to the input FIFO
  type too.
- `eros/netsurf-3.11-eros.patch`, what it changes in NetSurf:
  - libnsfb: compiles the `eros` surface.
  - Window: status bar, toolbar (close, back, forward, address, reload/stop), page, bottom
    line; no scroll bars, no pointer animation; page turns with an overlap; page number.
  - Text field: Rosie's frame and font; a tap empties it and raises the keyboard.
  - Keyboard: raised by a caret in the page too, put away when the caret goes; the page is
    moved so the caret is above it.
  - Address entry: search for what is not an address. Start page from the app folder.
  - Home and star buttons; Esc/Back, Home/End and sideways keys; the download table.
  - Zoom: the window's scale comes from the `scale` option, and the layout is given text
    widths measured at the drawn size (otherwise scaled lines lose their ends).
  - Cookies under `$ROSIE_APP_DATA`, CA certificates from `$ROSIE_APP_DIR/res`.
  Resources and fonts are found through `${ROSIE_APP_DATA}` and `${ROSIE_APP_DIR}/res`
  (build options). With only the `ram` and `eros` surfaces built in, `eros` is the default,
  so the app needs no arguments.
- `build.sh`: downloads (sha256-checked) and cross-builds the libraries and NetSurf with the
  toolchain the release workflow uses, and leaves `target/<target>/release/netsurf` and
  `netsurf.files/`, which `xtask package` packs with `app.toml` and the icon.
  Not built in: WebP, JPEG XL, video, RISC OS sprites, and libnslog (its filter parser
  crashes at start with a current flex).

## Trying it off the device

```
apps/netsurf/build.sh host                      # needs the host's curl, openssl, png, jpeg, freetype, expat headers
apps/netsurf/sim.sh https://example.com/ /tmp/out.pgm 10    # "" for the start page
```

`sim.sh` runs the same code on a pretend panel (`EROS_FB_SIM`): the screen goes to the PGM file,
`<file>.log` lists the panel updates, and input events can be written to a FIFO (see the script).

## Not done yet

- A run of 0.2.0 or later on the device (0.3.0 with Rosie's keyboard included): refresh quality, speed, memory use, touch feel, and the
  parts only hardware can show (sleep and wake, a real USB keyboard, Rosie's mouse).
- A history list and a text size control in the app (`scale` in `Choices` for now).
- Keyboard layouts other than US on a USB keyboard.
