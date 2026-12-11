# NetSurf

The [NetSurf](https://www.netsurf-browser.org/) web browser, version 3.11, as an app: its
framebuffer front end with a screen and input backend for eros. App id `eros.netsurf`,
permissions `wifi`, `network`.

Status: first build. It runs in the simulator below (pages, HTTPS, touch, keyboard, Home);
it has **not yet run on the device**.

## Using it

- Tap a link to follow it. Tap the address bar, then the keyboard button (bottom right corner)
  to type an address; Enter loads it.
- Swipe up or down, or press the page keys, to move a screen at a time. Nothing scrolls
  smoothly: the panel could not keep up.
- Toolbar: back, history, forward, stop, reload.
- Home leaves the browser. Rosie's quick settings (swipe down from the top edge) are Rosie's
  own and should open over it; not tried yet.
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
| `res/fonts/` | DejaVu Sans, Serif and Sans Mono (their licence beside them) |
| `res/ca-bundle.crt` | Mozilla's CA certificates as published by the curl project |
| `res/Choices` | our defaults: finger-sized toolbar and scroll bars, on-screen keyboard, JavaScript on |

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
- `eros/netsurf-3.11-eros.patch`: compiles the surface into libnsfb, and makes NetSurf keep
  cookies under `$ROSIE_APP_DATA` and take CA certificates from `$ROSIE_APP_DIR/res`.
  Resources and fonts are found through `${ROSIE_APP_DATA}` and `${ROSIE_APP_DIR}/res`
  (build options, no patch). With only the `ram` and `eros` surfaces built in, `eros` is
  the default, so the app needs no arguments.
- `build.sh`: downloads (sha256-checked) and cross-builds the libraries and NetSurf with the
  toolchain the release workflow uses, and leaves `target/<target>/release/netsurf` and
  `netsurf.files/`, which `xtask package` packs with `app.toml` and the icon.
  Not built in: WebP, JPEG XL, video, RISC OS sprites, and libnslog (its filter parser
  crashes at start with a current flex).

## Trying it off the device

```
apps/netsurf/build.sh host                      # needs the host's curl, openssl, png, jpeg, freetype, expat headers
apps/netsurf/sim.sh https://example.com/ /tmp/out.pgm 10
```

`sim.sh` runs the same code on a pretend panel (`EROS_FB_SIM`): the screen goes to the PGM file,
`<file>.log` lists the panel updates, and input events can be written to a FIFO (see the script).

## Not done yet

- A run on the device: refresh quality, speed, memory use, touch feel.
- USB keyboards and mice: the surface reads only touch and the device's keys so far.
- Larger keys on NetSurf's on-screen keyboard; text size tuned for the panel.
- Sleep on the Power key while the browser is open.
