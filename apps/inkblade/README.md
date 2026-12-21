# Inkblade

A 3D sword-fighting game made for the reader's e-ink panel. App id `eros.inkblade`, no
permissions, no network, no account, and no sound: the reader has no speaker.

You are a knight of ink on islands that float in the dark. Clear an island of its foes,
choose one of three gifts, go on to the next. Every fifth floor has a great blot. There is no
last floor; the best run is kept.

![Title](../../docs/screenshots/inkblade-title.png)
![Playing](../../docs/screenshots/inkblade-play.png)
![The great blot](../../docs/screenshots/inkblade-great.png)

## Playing

| Control | Does | Keys |
|---|---|---|
| Stick | walks; lean a thumb anywhere on the ring | arrows, WASD |
| SLASH | hold it: slash after slash. The blade turns to the nearest foe. Every third goes all the way round and throws foes back | page forward, Space |
| DASH | a quick step in which nothing hurts; crosses gaps | page back, X, Shift |
| BURST | clears the space around the knight, when its bar is full (hits and close calls fill it) | C |
| PAUSE | also by itself, 40 seconds after the last touch | Menu, Back, Esc |

- **Marks on the floor** show where a blow will land; it lands when the mark is full. Until it
  is half full any slash stops the foe, after that only the third.
- **Dash through a blow** as it lands and the foes are slow for a second.
- **The edge** works both ways: throw foes over it, or let a lancer run off it. A dash of your
  own that ends in the dark costs a heart.
- Hits in a row, without being hit, multiply the score up to five times.
- A run is kept as each floor begins. Home closes the app; "GO ON" goes on from that floor.

On the title: how fast the foes are (calm, brisk, fierce), which side the stick is on, and
**Motion**: "smooth" is 25 pictures a second, "steady" sends a part of the picture again only
when the panel has shown it whole (0.12 s), for a system or a cold day that does not keep up.

## The picture on e-ink

It is the look of Inkfiend and Inkboy: black and white dots only, greys as a 4 by 4 pattern
fixed to the screen, the panel's quickest mode, nothing flashing in play. Inkfiend's view turns
with the player, so all of it changes at every step and the panel shows about eight a second.
This game is built around what the panel is quick at instead:

- **The camera stands still** (`src/raster.rs`). An island is drawn once, when its floor
  begins. A picture then redraws only the tiles of 20 by 20 dots that figures are in: about 20 to
  70 of 1120.
- **A figure keeps the dots inside it.** Faces are one flat grey and the pattern does not move
  with them, so a figure that walks turns only the dots at its edges.
- **So it is sent at every look, 25 times a second** (`src/pace.rs`). The panel starts an idle
  dot on its next frame (12 ms) whatever others are doing, and the edges of one picture are
  mostly other dots than those of the last. A button starts a picture at once.
- **Ink lines around everything**, chalk white where a figure stands before the dark, drawn at the
  panel's own 800 by 560 dots.
- **Black is the knight, grey and white the rest**, and marks fill from the middle, in steps.
- **A new floor flashes the whole screen once.** That is where the quick mode's shadows go.
- **The rules allow for the panel's eighth of a second** (`src/world.rs`): blows are announced
  by at least 0.6 s at the game's own pace, a button pressed up to 0.28 s early counts, a slash
  finds its foe, and a hit stops the game for a moment.

`examples/panel.rs` is a model of the panel (each dot driven by itself, ten frames of 12 ms from
white to black) used to choose the gap. The dots that are wrong at a time, against the game
as it is at that moment, a bot playing for 15 seconds:

| Floor | Every look (36 ms) | Inkfiend's gap (120 ms) |
|---|---|---|
| 6 | 5933 | 9009 |
| 5, the great blot | 7607 | 12234 |

About 45 small updates go out a second.

## Checks

`cargo test -p rosie-inkblade`: the renderer (a figure that leaves puts every dot back; one that
moves turns only its edges), the rules (every blow is announced; a gift never rises under the
knight), the islands, the sender, the buttons, what is kept; the app driven in the sim
(`tests/ui.rs`), and whole runs played by a bot, which must never get stuck.

- `sim/run.sh <script> [out.png]` runs a script in the sim. `INKBLADE_TRACE=1` prints each
  update.
- `cargo run --release -p rosie-inkblade --example balance`: how far bots of different
  attention get at each pace.
- `... --example film -- <folder> <floor> <seconds>`: pictures of the bot playing, and the time
  to draw one. `... --example panel -- <floor> <seconds> [folder]`: the same as the panel shows it.

## Not known yet

It has not run on the PB970. The device build was run under emulation and draws the same
pictures as on a computer. A picture took 0.3 ms to draw on the build machine; the
Cortex-A7 is perhaps ten times slower, of the 40 ms there are. How the smooth motion looks
on the real panel, the feel of the stick, and the difficulty for people rather than bots are
to be tried.
