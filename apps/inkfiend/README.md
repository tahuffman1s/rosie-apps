# Inkfiend

The Doom engine on the reader, drawn for its e-ink panel. App id `eros.inkfiend`, permissions
`books-read` (to find the game files) and `wifi` and `network` (only for "Get Freedoom"). No
account, and no sound: the reader has no speaker.

Inkfiend comes with **no game data**. The engine is [doomgeneric](https://github.com/ozkl/doomgeneric)
(commit `e257a09`), id Software's Doom source as released under the GPL, by way of Chocolate Doom;
it plays WAD files you provide. Put your own `.wad` files in the books folder, or tap "Get
Freedoom" to fetch [Freedoom](https://freedoom.github.io), a free game made for the engine, with
its own maps, pictures and monsters (BSD licence).

## Using it

- **The list of games**: every WAD in the books folder (up to five folders deep) and in the
  app's own `wads/` folder, whole games (IWADs) first, then add-ons (PWADs). A tap plays one.
  An add-on plays on the whole game played last, else the first on the list. "Get Freedoom"
  fetches Freedoom 0.13.0 from GitHub (24 MB, checked against a pinned SHA-256) and keeps
  `freedoom1.wad` (episodes) and `freedoom2.wad` (one long run of maps) with its licence.
- **The screen**: the game's picture across the top (800 by 500 dots), its buttons below. A
  button is held for as long as a finger is on it; a finger can slide from one to another, and
  several fingers hold several buttons. On the direction pad, a corner holds both directions
  beside it.

| Button | Does |
|---|---|
| Pad up and down | walk forward and back |
| Pad left and right | turn |
| STEP | step sideways (strafe) |
| FIRE | fire; **in the game's menus it chooses** (Enter) |
| USE | open doors, press switches; **in the menus it goes back** |
| RUN | run while it is lit (a tap turns it on and off) |
| GUN | the previous or next weapon |
| MAP | the map |
| MENU | the game's menu (new game, load, save, options, quit) |
| ENTER | Enter, for the game's questions and save names |
| LIGHT | how much the picture is brightened, in four steps (kept) |

- **Keys**: page forward fires, page back uses, Menu (or Back) opens the game's menu, Home
  closes the app (the game's settings are kept, as Quit in its menu does). Power puts the
  reader to sleep; the game's clock stops meanwhile, so waking does not run the minutes it slept.
- **A USB keyboard** plays as on a PC: arrows, Ctrl fires, Space uses, Shift runs, Alt strafes,
  `,` and `.` step, `[` and `]` change weapons, Tab is the map, Esc the menu, the number keys
  pick weapons, and save names can be typed.
- **Saving**: the game's own save and load, in its menu. A save slot starts with a name
  ("GAME 1"), so that Enter alone saves without a keyboard. Each game keeps its settings and
  saves in its own folder of the app's data, `games/<name>/`.
- **When the game stops with an error** (a broken or unknown WAD), its message is shown until
  the screen is tapped.

## The picture on e-ink

The engine draws 320 by 200 dots in 256 colours, 35 times a second. The panel shows black and
white dots fastest, and takes 0.12 seconds to turn one. What Inkfiend does with that comes from
Inkboy's picture (`apps/inkboy`, "The picture on e-ink"):

- **Dots, two and a half to a game dot.** The picture is 800 by 500 panel dots, two and three
  in turn to each of the game's, and every one is black or white (`src/dots.rs`), so all of it
  goes to the panel in its quickest mode and nothing ever flashes while playing.
- **Greys are a pattern fixed to the screen.** A dot is black when the game's grey there is
  darker than its place in a 4 by 4 ordered pattern (17 greys). The pattern does not move with
  the view: a wall that stands still is the same dots in every picture. Spreading the error
  from dot to dot instead (as photos are printed) made the whole picture boil at the smallest
  change.
- **Dots only turn when the grey clearly moved.** The engine's lights flicker and its textures
  shimmer when the view moves by less than a dot. A game dot whose grey moved by less than 10
  (of 255) since its dots were drawn keeps them; a real change is drawn from its grey alone, so
  a wall is the same dots again once something has passed in front of it.
- **What the game shows, not how it tints it.** The engine tints the whole palette red when the
  player is hurt and gold for a pickup. On the panel that was the whole screen in a new
  pattern, twice. The greys come from the game's base palette only: a hit changes the status
  bar, not the view.
- **Brighter and starker than the game.** Half of a typical view is darker than 14 % grey:
  shown as it is, nearly the whole screen was the same checkerboard. The greys are lifted and
  spread (`Light`, the third of four steps unless changed), so a view has black shadows, white
  lights and the patterns of the walls between them.
- **No melt.** The engine's melting change of screen is many whole pictures for nothing on
  e-ink: screens change at once.
- **When it goes out** (Tusche's presenter, [Tusche](https://github.com/tahuffman1s/tusche), with the pace in `src/run.rs`): the picture is looked at every 40 ms
  (at once after a button) and cut into tiles of 8 by 8 game dots. A small change (the status
  bar, a door ahead while standing) goes out at once; a tile that keeps changing goes again
  only when the panel has shown it whole. Walking or turning changes most of the view at every
  look: then the whole change waits until all of it is ready and goes out as one picture, about
  eight a second, never a patchwork of two views. At most 32 updates are counted in flight,
  and when the panel says it is full nothing goes for a moment, then all that waited goes as one.
- **The engine draws only when looked at.** It runs every game tic that is due in between (35
  a second, at its own speed whatever the panel shows), and draws one picture per look rather
  than one per tic.
- The buttons are black and white too: one going down or up is sent alone, in the quickest
  mode, and the picture is not touched.

Games of exploring and of shooting at a distance play well; fast fights are hard to follow at
eight pictures a second.

## The engine

`doom/` is doomgeneric's engine without its platform files (SDL, X11, Windows, sound), built
into the app by `build.rs` with the `cc` crate. What was changed for eros, each marked `eros`
in the source:

- `i_video.c`: `I_FinishUpdate` no longer converts the picture to 32-bit colour; the app reads
  the 8-bit picture itself.
- `m_config.c`: the settings file is read and written again (doomgeneric had it off), in
  the folder the app gives the engine (`eros_config_dir`) rather than the working folder.
- `i_system.c`: `I_Error` hands its message to the app (`eros_error`), which shows it;
  `I_Quit` closes the app (`eros_quit`).
- `d_main.c`: no melt between screens.
- `m_menu.c`: an empty save slot starts with a name, so that Enter alone saves.
- `eros.c` (new): the folder for settings and saves, the base palette, the picture, the menu's state, and the keys the buttons
  send (`eros_controls`, which also makes Enter answer the game's yes-or-no questions).

`src/engine.rs` gives the engine what doomgeneric asks of a platform (`DG_*`: time, sleep,
keys). A key let go of before the engine saw it down for a tic goes up after the next tic, or
a quick tap would be down and up within one tic and do nothing.

## Checks

`cargo test -p rosie-inkfiend` runs the unit tests (the dots, the sender, the buttons, finding
WADs, the zip reader, the keyboard) and the app headless in the sim (`tests/ui.rs`). With
`INKFIEND_TEST_WAD` set to a WAD (Freedoom's `freedoom1.wad` will do) it also starts a game,
walks and turns, and checks the picture is black and white dots.

`sim/run.sh <script> <books folder> [out.png]` runs a script in the sim. `INKFIEND_TRACE=1`
prints each update sent and the input; `INKFIEND_DUMP=<file>` writes the engine's last
picture and palette, raw, for tuning the greys.

## Screens

![No games yet: where to put them, and Freedoom](../../docs/screenshots/inkfiend-empty.png)

`docs/screenshots/inkfiend-empty.png` is made with `sim/empty.txt`. No picture of a game is
kept in the repository; `sim/play.txt` with a WAD of your own shows one.

## Not done yet

- A run on the device: speed of the engine and of the dots on the Cortex-A7, the timings of
  the picture, touch feel. The tuning so far is from the sim.
- Several add-ons at once, and choosing which game an add-on plays on.
- The engine's sound and music (the reader has no speaker).

## Licence

The app's own code is AGPL-3.0-or-later, like the rest of this repository. The engine in
`doom/` is GPL-2.0-or-later (`doom/COPYING`): id Software, the Chocolate Doom authors and the
doomgeneric authors. The app is distributed under the terms of both.

## The picture's settings

PICTURE, on the list of games, has four settings. Each is as the app has always been until
it is changed; none of the others has been tried on the panel yet, only in the sim.

- **MOTION.** STEADY: looked at 25 times a second, a tile again when the panel has shown it.
  BY SPEED: looked at 60 times a second, a tile at once where the dots it turns have arrived
  and held where they are still on their way, so gentle movement is smooth and fast
  movement comes as whole pictures. QUICK: 60 times a second, everything at once; closest
  to the game, and fast movement is a blur.
- **DOTS.** The ordered 4 by 4 pattern, or blue noise: greys without the grid of rows and
  columns.
- **GREYS.** Black and white dots, or the panel's quick mode of four greys.
- **AT REST.** A picture that stands still is shown once more in greys, which takes the
  quick mode's shadows away.
