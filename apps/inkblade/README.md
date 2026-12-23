# Inkblade

A 3D sword-fighting game for the reader's e-ink panel, **played with a pen**. App id
`eros.inkblade`, no permissions, no network, no account, and no sound: the reader has no speaker.

You are a knight of ink on islands of paper that float in the dark. There is no stick and no
button to strike with: you draw what happens.

![Title](../../docs/screenshots/inkblade-title.png)
![A line being drawn](../../docs/screenshots/inkblade-play.png)
![A piece cut out, and stains under the page](../../docs/screenshots/inkblade-cut.png)

## Playing

- **Draw a line** on the island. While the finger is down, time all but stands still. Lift it, and
  the knight runs the line and cuts all it crosses, once for each crossing: scribble over a
  tough one. Nothing hurts the knight on its way. The second foe in one line is worth twice, the
  third three times. To take a line back, end it below the picture.
- **Draw a ring** and that piece of the island falls out, with everybody on it. It is gone for
  good, so mind what you stand on. The floor inside darkens while the line closes; a piece can be
  about nine squares large.
- **Turn the page**: either page key, or the page's corner at the bottom. The island has a back.
  Whoever was here is under the paper now, harmless, and shows through as a stain with eyes.
  In a while (the stain darkens) they come through. Rings cut both sides at once.
- **Ink** is what a line costs. It comes back slowly, and at once from ink spilt on the floor: draw
  through it. A pen held still drips. A short step is always free.
- **Marks** show where a blow will land when they are full. Draw a line out of one, or run
  through it as it lands, and the foes are slow for a second.
- A cleared floor gives three **gifts**; draw a line to one and go on. Every fifth floor has the
  great blot. There is no last floor.

| Foe | Does | Mind |
|---|---|---|
| Blot | leaps on you | one or two crossings |
| Paper golem | slams the floor | a line hardly cuts it: cut the floor instead |
| Ink bottle | throws drops | full of ink |
| Lancer | runs its lance along a lane | runs off an edge, also one you have just cut |
| Moth | dives, and goes through the page and back | flies: no hole takes it |
| Great blot | leaps, rings, rain, helpers | climbs out of a hole, the worse for it |

Keys: page keys turn the page, Menu pauses, Home closes; on a USB keyboard Space and Esc. A run is
kept as each floor begins. The game pauses by itself after 40 seconds without a touch.

On the title: how fast the foes are, and **Motion**: "smooth" is 25 pictures a second,
"steady" sends a part of the picture again only when the panel has shown it whole (0.12 s), for a
system or a cold day that does not keep up.

## Why a pen

The panel shows a thing an eighth of a second after it happens. Games of quick thumbs suffer
from that; a line on paper does not. While the pen is down the world hardly moves, so the
panel has nothing to draw but the line, which it is quickest at (every 24 ms). And what
an e-reader has anyway, sheets, ink, and page keys, is what the game is about.

## The picture on e-ink

It is the look of Inkfiend and Inkboy: black and white dots only, greys as a 4 by 4 pattern
fixed to the screen, the panel's quickest mode, nothing flashing in play.

- **The camera stands still** (`src/raster.rs`). An island is drawn when its floor begins and
  when a piece is cut out of it; a picture then redraws only the tiles of 20 by 20 dots that
  figures are in, some 30 of 1920.
- **A figure keeps the dots inside it.** Faces are one flat grey and the pattern does not move
  with them, so only its edges turn.
- **So it is sent at every look, 25 times a second** (`src/pace.rs`). The panel starts an idle
  dot on its next frame (12 ms) whatever others are doing.
- **The page turns in eight strips** from the right, as fast as the panel starts them.
- **Ink lines around everything**, chalk white before the dark, at the panel's own 800 by 960 dots.
- **A new floor flashes the whole screen once.** That is where the quick mode's shadows go.

`examples/panel.rs` is a model of the panel (each dot driven by itself, ten frames of 12 ms from
white to black). The dots that are wrong at a time, against the game as it is at that moment, a
bot playing for 15 seconds:

| Floor | Every look (40 ms) | Inkfiend's gap (120 ms) |
|---|---|---|
| 3 | 2669 | 4536 |
| 5, the great blot | 5863 | 9762 |
| 7 | 2264 | 3873 |

About 65 small updates go out a second.

## Checks

`cargo test -p rosie-inkblade`: the renderer, the rules (lines, rings, the page, ink; every
blow is announced), the paper (what is cut is gone on both sides; there is always somewhere to
stand), the sender, what is kept; the app driven in the sim (`tests/ui.rs`), and whole runs
played by a bot that draws, which must never get stuck.

- `sim/run.sh <script> [out.png]` runs a script in the sim. `INKBLADE_TRACE=1` prints each
  update.
- `cargo run --release -p rosie-inkblade --example balance`: how far bots of different
  attention get at each pace.
- `... --example film -- <folder> <floor> <seconds>`: pictures of the bot playing, and the time
  to draw one. `... --example panel -- <floor> <seconds> [folder]`: the same as the panel shows it.

## Not known yet

It has not run on the PB970. The device build was run under emulation and draws the same
pictures as on a computer. How closely the line follows a finger on the real panel, how the
smooth motion looks, and the difficulty for people rather than bots are to be tried.

## More settings

On the title, beside FOES and MOTION. Each is as the game has always been until it is
changed; the new ones have been tried in the sim only, not on the panel.

- **MOTION: QUICK.** After SMOOTH and STEADY: the picture is looked at 60 times a second
  (not 25) and a tile may go at every look.
- **DOTS: BLUE.** Blue noise in the place of the ordered pattern: greys without the grid.
- **STILL: CLEANED.** A picture that stands still is shown once more in greys, which takes
  the quick mode's shadows away.
