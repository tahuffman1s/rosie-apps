# KOReader

[KOReader](https://koreader.rocks/), the document reader, as an app: upstream's own release
with a device layer for eros added beside it. App id `eros.koreader`, role `reader` (it can be
chosen in Settings, Default apps, and then opens the books you open in Rosie), permissions
`books-read`, `books-write`, `light`, `power`, `network`.

Status: runs in the simulator below, as upstream's x86_64 build and as the ARM package itself
under qemu-arm with the package's own glibc (start, a book from `ROSIE_OPEN`, page keys,
touch, menus, text entry through Rosie's keyboard channel, the sleep path, leaving on Home and
on SIGTERM). It has **not yet run on the device**: refresh quality, speed, memory use, touch
feel, the frontlight, a real sleep and wake, and the first-start unpacking on the device's own
storage are all unseen.

## What it is, and what it is not

It is mainline KOReader: the files of upstream's release, unchanged. This repository holds no
copy of KOReader and patches none of its files. What is added:

| | |
|---|---|
| `overlay/eros/init.lua` | run by LuaJIT before `reader.lua` (`LUA_INIT`): answers `require("device")` with the eros device, so upstream's `frontend/device.lua` never has to know eros |
| `overlay/frontend/device/eros/` | the device: screen (`framebuffer.lua`, `eink_h.lua`), input (`input.lua`), light and battery (`powerd.lua`), Rosie's keyboard (`softkeyboard.lua`), and `device.lua` which ties them to Rosie's rules for apps |
| `launcher/koreader.c` | the package's one static program: unpacks at first start, sets the environment, runs KOReader, runs it again when it asks to be restarted |

The overlay only adds files. If a release of upstream's ever has a file of the same name, the
build stops.

It is not khome (the KOReader-based interface eros ran before Rosie): no launcher of its own
underneath, no app store, nothing that replaces Rosie. It is an app that Rosie starts and that
goes back to Rosie.

## Using it

- Start it from Apps, or make it the reader (Settings, Default apps, Reader): a book opened
  in Rosie then opens in KOReader, and closing KOReader brings you back to where you were.
  Rosie cannot see your place in a book that KOReader has open.
- Home leaves KOReader (it saves first). So does Exit in its menu. The page keys turn pages;
  Menu and Back do what they do in KOReader.
- The Power key puts the device to sleep behind KOReader's own sleep screen (its cover or
  message settings apply); the next press wakes it to the same page.
- The top 40 rows of the screen are Rosie's, in every app: a tap there, or a swipe down from
  the top edge, opens Rosie's quick settings (light, Wi-Fi, airplane mode, refresh, sleep).
  KOReader does not get a touch that begins there. Its own top menu opens with a tap just
  below, as far down as an eighth of the screen.
- Wi-Fi, the clock, power off and restart are Rosie's. KOReader has no switch for them here
  and takes the network as it finds it: switch Wi-Fi on in the quick settings before using
  Wikipedia, OPDS, sync or a dictionary download. Offline, those say they could not connect.
- The on-screen keyboard is Rosie's, the one every app has: KOReader leaves the bottom 400
  rows empty and Rosie draws its keyboard there. KOReader's own keyboard is not used at
  all, so its keyboard settings (layouts, key size) do nothing; languages, Shift and the
  symbol pages are Rosie's. Rosie's keyboard is upright: a text field opened while the
  screen is turned turns the screen upright until the keyboard is put away.
- The light: KOReader's light control and Rosie's quick settings move the same two LED
  strings with the same arithmetic.
- Fonts from the Fonts app (`/mnt/ext1/fonts`) are offered in KOReader's font menu, and
  dictionaries from the Dictionaries app (`/mnt/ext1/dictionaries`, StarDict) answer its
  word lookup; dictionaries KOReader downloads itself go to the same folder.
- Its settings, history, cache, own plugins and patches are in the app's data folder
  (`app-data/eros.koreader`, KOReader's `KO_HOME`): they outlive an update and go with the
  app when it is removed. A book's reading position is kept beside the book, as KOReader does.
- Updates come from Rosie's App Store. KOReader's own updater is switched off.
- The first start after an install or an update takes longer: KOReader is unpacked (see
  below), and the screen says so.

## What is in the package

| | |
|---|---|
| `bin/koreader` | the launcher, static armv7 musl |
| `payload.tar.gz` | everything below, packed; the launcher unpacks it beside itself at the first start and removes it |
| `koreader/` | upstream's Kobo build of the release (hard-float ARMv7, as eros is) with the overlay; without Kobo's own start and Wi-Fi scripts, its screen tools, its updater and the SSH server |
| `koreader/sdcv` | the launcher again, standing in for upstream's dictionary program, which is `sdcv.bin` beside it |
| `glibc/` | glibc 2.36 and libgcc for armhf from Debian 12, unchanged, with their copyright files |

Why a glibc: KOReader is built against glibc and loads its libraries at run time; eros has
musl and no glibc. The launcher starts KOReader's programs through the package's own loader,
by path (`glibc/ld-linux-armhf.so.3 --library-path ...`). Nothing is installed into the
system and nothing outside the app's folder is used; the system's own programs never see
these libraries (`LD_LIBRARY_PATH` is not set).

Why packed: Rosie's store takes no package of more than 64 MiB unpacked, and KOReader with
its fonts is 86. As long as `payload.tar.gz` is there the next start unpacks again, so an
unpacking that was cut short (power, a full volume) starts over. It needs the system's `gunzip`
and `tar` (busybox, in every eros system; that `tar` has no `-z`, so the launcher pipes one
into the other) and about 130 MiB free while it runs.

## Following upstream

`upstream.env` names the upstream release and the sha256 of its two files that are used.
The app's version says which release it is: `vYYYY.MM.N` is `YYYY.M.(N*100 + n)`, `n`
counting our own changes to the package of that release, so `2026.7.100` is the first
package of `v2026.07.1` and `2026.7.101` would be the second. `build.sh` refuses a version
that does not belong to the release in `upstream.env`.

`.github/workflows/koreader.yml` runs every day:

1. `track.sh` asks GitHub for the latest release of `koreader/koreader` (the stable
   releases, not the nightly builds). Nothing newer: done.
2. Otherwise it writes the new release and checksums into `upstream.env` and the new
   version into `app.toml`, and the workflow builds the app from it: `build.sh host` and
   `build.sh`. The build checks that the places in upstream's Lua the device layer leans on
   are still there (`check_upstream` in `build.sh` lists them) and that every library the
   ARM files name is in the package.
3. `smoke.sh` and `smoke.sh -a` run the result, on x86_64 and as the ARM package under
   qemu-arm: open a book, turn a page, type into a text field through Rosie's keyboard
   channel, open the menu, leave on Home. The pictures and logs
   are kept as the run's `koreader-smoke` artifact.
4. Only if all of that passed, the two files are committed to `main` and the release
   workflow is started, which builds everything, runs the ARM smoke test again and publishes
   the store index with the new version. Devices then see an update in the App Store.

A release that fails any step is not committed. The run fails, GitHub mails the owner, and
the next day tries again; the store keeps the last release that worked. Fixing it means
changing the overlay, and then either waiting for the next run or starting the workflow by
hand (it takes a release name too).

To change the package without a new upstream release, raise the last number of `version` in
`app.toml` by one and push, as with any app.

What the device layer leans on in upstream, all of it long-standing: `require("device")`
going through `package.preload`; the generic device's `onPowerEvent`; `device/input.lua`
taking a backend it is given and offering `registerEventAdjustHook`; the `Exit` event; the
framebuffer base class (`ffi/framebuffer.lua`) and blitbuffer's `getPhysicalRect`; the
`VirtualKeyboard` class's `init`, `addKeys`, `setLayer`, `onShow`, `onCloseWidget`, `addChar`, `delChar`,
`leftChar`, `rightChar`; `KO_HOME`, `EXT_FONT_DIR`, `STARDICT_DATA_DIR`.

## How it is put together

- **Screen** (`framebuffer.lua`): KOReader draws into `/dev/fb0` (1200x825, 8-bit grey),
  turned a quarter turn for the upright screen, and each refresh it asks for is sent with the
  eros driver's own `EROS_IOC_UPDATE`. Full and flashing refreshes are GC16 on every pixel of
  the area; partial and interface refreshes are GC16 on changed pixels (Rosie's own choice;
  GL16 leaves ghosts on this panel); taps, highlights and the like are A2. The first update
  is a flashing one of the whole screen. It uses none of KOReader's mxcfb code.
- **Input** (`input.lua`): an event-device reader written with the FFI, in place of
  `libkoreader-input.so`, because Rosie's rules sit below KOReader's gestures: touches that
  begin in the top 40 rows are left out, Rosie's own input node (its mouse as touches, a USB
  keyboard as the device's keys, the on-screen keyboard's keys) is read like a device, and
  SIGTERM is read as a file descriptor so KOReader can save and close.
- **Keyboard** (`softkeyboard.lua`): KOReader's keyboard widget is subclassed, not
  replaced: it builds an empty band instead of keys, asks Rosie through `ROSIE_KEYBOARD`
  (`show <top> 1`, `hide`), keeps the band's rows off the panel while Rosie has them, and
  what Rosie types goes through the methods KOReader's own keys call. There is no way
  back to KOReader's keys: where Rosie's keyboard cannot be asked for, the band stays
  empty and the log says so. When the screen is turned, the widget turns it upright,
  has the dialog build itself again, and turns it back when the keyboard closes.
- **Sleep** (`device.lua`): KOReader's sleep screen, then the light off, the system's
  `eros-sleep pre`, `freeze` to `/sys/power/state`, `eros-sleep post`, the light back, and a
  full refresh, as `rosie-platform` does.
- **Exit** (`eros/init.lua`): KOReader ends by closing its Lua state, which unloads every
  library. With the ARM build and this glibc that ended in a segmentation fault under
  qemu-arm, after everything was saved; whether a device does the same is not known. The
  process therefore ends without that last step.

## Trying it off the device

```
apps/koreader/build.sh host          # upstream's x86_64 build with the overlay
apps/koreader/sim.sh -o /tmp/out.png -        # opens a small EPUB; the panel as a picture
apps/koreader/sim.sh -K -s script.txt -       # with Rosie's keyboard pretended; see sim/tools.py
apps/koreader/build.sh               # the package (needs the armv7 musl toolchain)
apps/koreader/sim.sh -a -            # the ARM files under qemu-arm (QEMU_ARM, or qemu-arm-static)
apps/koreader/smoke.sh [-a]          # what the workflows run
```

`sim.sh` gives KOReader a file for the panel, a FIFO for the touch screen and keys, and
folders for the light, the battery and the sleep file; `<out>.log` lists the panel updates.

## Licence

KOReader is AGPL-3.0, as this repository is; its source is upstream's, at the tag in
`upstream.env` (https://github.com/koreader/koreader). The libraries it brings have their
own licences, listed by upstream. glibc is LGPL-2.1 and libgcc GPL-3.0 with the GCC Runtime
Library Exception; both are Debian's builds, unchanged, with their copyright files in
`glibc/` and their source at https://snapshot.debian.org/. `launcher/koreader.c` is MIT.
The notice shown at first start is set in Noto Sans (SIL Open Font License).

## Not done yet

- A run on the device, and what only it can show (see Status).
- The exit crash under qemu-arm, looked at properly.
- KOReader's keyboard settings are still in its menus, where they do nothing.
- A USB keyboard types into KOReader only as the keys Rosie translates (page keys, Enter,
  Back, Home, Menu), not as text.
- Nightly builds of upstream: only its releases are followed.
