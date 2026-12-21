# Inkblot

Picture logic puzzles (nonograms) drawn for e-ink: work out from the numbers which squares are
black, and a picture appears. App id `eros.inkblot`, no permissions. No network, no account:
everything is on the reader.

## Using it

The start screen has the pictures, the blot of the day, ink blots and the rules. Back goes back
(and leaves from the start screen); Home leaves. Every puzzle is kept as you left it.

- **Pictures**: 30 drawn pictures, 6 of 5 by 5 squares to learn with and 24 of 10 by 10. The
  gallery shows a number until you begin one, your squares in grey while it is in progress, and
  the picture with its name once it is found.
- **Blot of the day**: one ink blot per day, the same left and right as if the sheet had been
  folded, and the same on every reader with the same version of the app. It follows from the
  date alone. If the device's clock was never set, there is none until it is.
- **Ink blots**: as many more as you like, made on the reader. One in progress is offered again.
  When a blot is solved, the app says what it sees in it. It is not a doctor.
- **Marking**: a tap puts the mark chosen under the board (Fill or Cross out) and a tap on a mark
  wipes it. Holding a square puts the other mark; the page keys change the tool.
- **Clues**: the numbers of a line turn pale when its black squares have the right runs (which
  does not mean they are in the right place). Tapping pale numbers crosses out the rest of the
  line.
- **Hint**: the first press points at a line, the second does what the line tells. If a mark is
  wrong, the hint points at that first, and the second press clears it.
- **Undo**: up to 200 steps, until you leave the puzzle.

## The puzzles

No puzzle ever needs a guess. `solve::solvable` solves as a patient player does, one line at a
time, noting what is the same in every way to place the line's runs. A puzzle solved like this
has exactly one solution. The tests hold every drawn picture to it, and a blot that fails is
thrown away and another one spilt.

The pictures are in `pictures.txt`, a name and then rows of `#` and `.`, drawn for this app. To
add one, draw it and run the tests: they name the pictures that need a guess, and changing a
square or two usually mends it. The gallery is one page of 30, so more need a pager. A picture's
name is its key in the saved state.

A release that changes `blot::blot` changes the blots of the days after it (a test pins one).

## Files

`$ROSIE_APP_DATA` (`/mnt/ext1/eros/app-data/eros.inkblot/`): `state.json` with the marks on every
picture begun, the blot of the day and the blot in progress, and how many were solved, written
through a temporary file after every mark. A missing or unreadable file is a fresh start.

## Screenshots

From the simulator (`INKBLOT_DEMO=<scene>`, scripts in `sim/`, fixed day 2026-12-21).

![home](../../docs/screenshots/inkblot-home.png)
![home-played](../../docs/screenshots/inkblot-home-played.png)
![gallery](../../docs/screenshots/inkblot-gallery.png)
![play](../../docs/screenshots/inkblot-play.png)
![small](../../docs/screenshots/inkblot-small.png)
![hint](../../docs/screenshots/inkblot-hint.png)
![mistake](../../docs/screenshots/inkblot-mistake.png)
![found](../../docs/screenshots/inkblot-found.png)
![blot](../../docs/screenshots/inkblot-blot.png)
![help](../../docs/screenshots/inkblot-help.png)
![noclock](../../docs/screenshots/inkblot-noclock.png)

Regenerate one:

```
ROSIE_PLATFORM=sim ROSIE_APP_DATA=$(mktemp -d) ROSIE_SIM_ROOT=$(mktemp -d) \
  INKBLOT_DEMO=play ROSIE_SIM_SCRIPT=apps/inkblot/sim/play.txt ROSIE_SIM_OUT=out.png \
  cargo run -p rosie-inkblot
```

## Tests

`cargo test -p rosie-inkblot`: clues, the line solver against trying every line there is, every
picture and a year of blots solvable without a guess, saving and a broken file, and headless UI
runs with scripted touches and keys (`tests/ui.rs`).

## Status

Sim only; not yet run on the device.

## Modules

`grid` (pictures, clues, the board), `solve` (the line solver, hints), `puzzles` (the drawn
pictures), `blot` (blots and what is seen in them), `store` (what is saved), `ui` (state and
messages; `views` the screens; `widgets` the board and the pictures; `demo` scenes).
