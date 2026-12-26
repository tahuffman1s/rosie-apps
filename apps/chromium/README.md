# Chromium

[Chromium](https://www.chromium.org/)'s own engine as an app: upstream's stable release, built
for the reader with everything left out that it cannot use, in a frame made with Rosie's SDK.
App id `eros.chromium`, role `browser` (it can be chosen in Settings, Default apps, Web
browser, and then opens the links that other apps hand to Rosie), permissions `wifi`,
`network`, `books-read`, `books-write`, `power`.

Status: the engine is built and `smoke.sh` passes with it: the ARM engine under qemu-arm, the
app on Rosie's simulated panel. It has **not run on the device**, so nothing is known yet of its
speed there or of whether 512 MB are enough for heavy pages.

## Using it

The screen, top to bottom: Rosie's status bar, a bar with back, forward, the address,
reload (stop while a page loads), the menu and close, the page, and a line with the page's
title and "page / pages".

- Tap the address and type an address, or words to search for (DuckDuckGo's page without
  scripts, which is there in a fraction of the time). Bookmarks that match are listed.
- A tap is a click. A swipe up or down, or the page keys, turn the page; a swipe sideways
  moves a page that is wider than the screen. Back goes back, Menu opens the menu, Home
  leaves.
- **Rosie's quick settings** (light, Wi-Fi, airplane mode, refresh, sleep) open as in every
  app: a swipe down from the top edge or a tap on the status bar. The page under them stays
  where it is. A page that found no connection opens by itself when Wi-Fi is on again.
- **The keyboard** is Rosie's. It comes when a field on the page gets the focus, the page
  makes room and moves the field above it, and it goes with the field. A USB keyboard types
  into pages and into the address (Ctrl+L), and the on-screen one stays away while one is
  attached.
- A link that opens a new window opens in the same page: there is one.
- What is not a page (a book, a PDF, an archive) is saved to `Downloads` in the books folder;
  the line under the page says when it is there, and a tap opens it in the reader.
- The menu: bookmarks, the size of pages (125 to 200 %), "Skip ads and trackers", and
  "Forget everything" (cookies, log-ins, the cache).
- "Skip ads and trackers" is on unless switched off: nothing is loaded from the advertising and
  measuring networks in [blocked-hosts.txt](blocked-hosts.txt). It is a short list of large
  ones, not a full ad blocker.

## What is cut

`args.gn` is the whole of it, with reasons. Compared with the same source and the same
target with upstream's defaults, 39,007 build steps are left of 67,874. Left out: GPU
drivers (Vulkan, WebGPU, OpenGL, SwiftShader), video and sound codecs and devices, printing
and the PDF viewer (PDFs go to the reader), WebNN and models that run on the device, WebXR,
the DevTools front end, D-Bus, the desktop. What there is of a browser around the page
upstream (`//chrome`: tabs, extensions, sync, the updater) is not in it at all: the engine is
upstream's headless shell. The engine is 91 MB, 110 MB with its data and fonts; the package is
51 MB.

Kept: all of Blink and V8 with its compilers and WebAssembly, HTTP/2 and HTTP/3, the
certificate checks.

And while it runs:

- **The page's clock is the panel's.** The compositor draws at most eight pictures a second
  (`--eros-frame-ms=125`), where it would draw sixty that nobody sees. Animations, scrolling
  and `requestAnimationFrame` run at that pace.
- **No picture is encoded.** The page goes from the compositor to the app as grey pixels in
  shared memory, only the part that changed.
- One process for the browser, the network and drawing, one for pages; Chromium's own mode
  for devices of 512 MB; a limit on V8's memory. `engine.rs` has all of it.

## How it is put together

| | |
|---|---|
| `shell/` | the app that Rosie starts (Rust, static musl): Rosie's SDK, the panel, the DevTools protocol on a pipe |
| `overlay/` | files added to Chromium's source: one output device for the compositor |
| `patches/eros.patch` | what is changed in it: a few lines in twelve files, to use that device, draw at a scale, tune for the Cortex-A7, leave out the DevTools front end and speech recognition by a model, and find the package's glibc |
| `args.gn` | the build's switches |
| `upstream.env` | the release of Chromium, and the built engine |
| `app.toml.in` | the manifest; `app.toml` is made from it once there is an engine |

- **The frame** is Rosie's SDK and widgets throughout (`ui.rs`).
- **The page is drawn with [Tusche](https://github.com/tahuffman1s/tusche)** (`paper.rs`). What
  changes goes out at once as black and white dots, tile by tile, in the panel's direct mode
  where it has one; 0.3 s after it stands still it is shown again in the panel's 16 greys.
  Every twelfth time a tile's clean-up is a flash. Between changes the panel is off.
- The SDK does not know the page: it is a hole in its screen. A layer before the display
  keeps the SDK's updates out of the hole, lets a full refresh take the page along (after
  sleep), and draws over what the hole leaves behind.
- **The engine and the app** talk over the DevTools protocol on a pipe (`page.rs`,
  `engine.rs`). There is no port that anybody else could connect to. When the pipe closes the
  engine leaves, so it never outlives the app.

## Security

Read this before you log in anywhere with it.

- **There is no sandbox.** Chromium builds its sandbox from things eros's kernel does not have
  (namespaces, seccomp), and on eros everything runs as root. The process that runs pages is
  therefore started as the user `nobody`: a page that breaks out of the engine cannot write
  to the panel, the books, the system or other processes, but it can read what everybody can
  read, and that is everything on the reader's FAT volume, the books and other apps' data
  included. The process that talks to the network is root.
- It is as safe as its version is new. The workflow below follows every stable release.
- Cookies are stored unencrypted in the app's data folder; there is no keyring.

## Following upstream

`upstream.env` names the release. The app's version says which it is: Chromium `a.b.c.d` is
`a.c.(d*100 + n)`, `n` counting our packages of it (`PACKAGE_BUILD`), so `159.8154.11201` is the first of
`159.0.8154.112`.

Nothing builds the engine by itself. `.github/workflows/chromium.yml`, started by hand
(Actions, chromium, Run workflow), does all of it; until then the app stays on the release it
has, without upstream's later security fixes:

1. `track.sh` asks Google's version history for the stable release that everybody gets on
   Linux. Nothing newer: done.
2. The engine is built from the official source tarball, in stages that hand the tree on,
   since a job may run for six hours. The build stops if a patch does not fit, if upstream has a file that
   the overlay adds, or if upstream no longer knows a switch of `args.gn`: something that was
   cut could otherwise come back unnoticed.
3. `smoke.sh` runs the ARM engine under qemu-arm with the app on Rosie's simulated panel: it opens
   a page, runs its script, scrolls, follows a link, types into a field, and checks the
   panel's picture.
4. Only if all of that passed, the engine is published as a pre-release
   (`chromium-engine-<version>-<n>`; the store reads the latest *release*, which stays the
   apps'), the new pin and `app.toml` are committed to `main`, and the release workflow is
   started. Devices then see an update in the App Store.

A release that fails is not committed and the run fails: the store keeps what it had.

The engine can also be built on another machine: `track.sh`, then `build.sh engine` and
`build.sh payload` and `smoke.sh`, upload `payload.tar.zst` as the pre-release that `track.sh`
named, and commit its sha256 as `ENGINE_SHA256` with the new `app.toml` (`build.sh manifest`).
The first one was made that way.

After a change to `patches/`, `overlay/` or `args.gn`, start the workflow by hand with
"rebuild". A change to `shell/` alone needs no new engine: raise `PACKAGE_BUILD` in
`upstream.env`, run `build.sh manifest`, and push both files, as with any app's version.

## What is in the package

| | |
|---|---|
| `bin/chromium` | the app, static armv7 musl |
| `payload.tar.zst` | the engine, packed; unpacked to `engine/` at the first start after an install or an update, then removed (Rosie's store takes no package of more than 64 MiB) |
| `engine/headless_shell` | Chromium |
| `engine/*.so*` | glibc, libgcc and expat of Ubuntu 22.04 (`UBUNTU` in `build.sh`): the ones in upstream's sysroot are stubs without code. eros has musl; the engine names its loader by its full path, and nothing else on the system sees these |
| `engine/fonts/` | Inter (Rosie's interface font) and DejaVu Serif and Sans Mono. Fonts from the Fonts app (`/mnt/ext1/fonts`) are used too; Chinese, Japanese and Korean need one |

## Trying it off the device

```
cargo test -p eros-chromium                  # the app, on the simulated panel, without an engine
apps/chromium/build.sh engine                # source, compilers, build: hours, 30 GB
apps/chromium/build.sh payload
apps/chromium/sim.sh -o /tmp/out.png https://example.com/     # the ARM engine under qemu-arm
apps/chromium/smoke.sh                       # what the workflow runs
apps/chromium/build.sh                       # the package's contents
```

## Licence

Chromium is BSD-3-Clause with parts under other licences; the package has `LICENSE-Chromium`
and `LICENSES-third-party.txt`, made by upstream's own tool from what is linked in.
`overlay/` and `patches/` are under Chromium's licence. The app (`shell/`) is AGPL-3.0, as this
repository is, and is a program of its own. "Chromium" is upstream's name for its open
source project; this build is not made or endorsed by it.

## Not done yet

- A run on the device, and what only it can show: speed, memory with heavy pages, refresh
  quality, touch feel, sleep and wake, Rosie's real quick settings and keyboard over it.
- Log-in windows of the HTTP kind (Basic), choosing files to upload, more than one page.
- Zooming with two fingers; the size of pages is set in the menu and starts the engine again.
