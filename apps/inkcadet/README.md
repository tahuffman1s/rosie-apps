# Inkcadet

3D Pinball - Space Cadet on the e-ink screen: the
[SpaceCadetPinball](https://github.com/k4zmu2a/SpaceCadetPinball) engine, in the game's own
window, laid out for a reader held upright. The table is drawn by Tusche.

**It comes with no game data, and does not fetch any.** Copy the files of a copy you own to the
reader's books folder (any folder in it, up to five deep):

- 3D Pinball for Windows: `PINBALL.DAT`, and the `.WAV` files beside it, or
- Full Tilt! Pinball: `CADET.DAT`, and its `SOUND` folder.

The reader has no speaker. The sound files are only read for how long they last, which some of
the light shows go by; the game plays without them. With both tables there, Options has a choice.

## Using it

| To | Touch | Reader's keys | USB keyboard |
|---|---|---|---|
| Flip | the left or right half of the table | page back, page forward | Z and /, or left and right |
| Pull the plunger | pull the knob beside the table down, let go | | hold Space, or down |
| Bump the table | the arrows above the plunger | | X, . and up |
| New game, pause | the buttons in the menu bar; the table goes on with a paused game | | F2, F3 |
| Open the menu | Game, Options, Help | menu | |
| Leave | X, or Game, Exit | Home | Esc |

The plunger's knob is where the finger is, and the ball goes as hard as the knob is far down when
it is let go: the scale beside the spring, and the number above it, say how hard. Pushed back to
the top, it launches nothing. A key pulls it as on the PC, further the longer it is held.

The top 40 dots of the screen are Rosie's: a tap there, or a swipe down from the top edge, opens
her quick settings. The game pauses itself for them, and when the reader sleeps, and waits for a
touch. Buttons act when the finger lifts from them, so that swipe can cross the menu bar.

The menus are the game's: Launch Ball, High Scores and Demo in Game; the players, the table, the
picture's brightness and Player Controls in Options. Sounds, music and window sizes are gone.
While a menu or dialog is open the game stands still.

A new high score is given its name on Rosie's own keyboard. Scores are kept for each table in the
app's data folder.

## The window

On the PC the side panel stands right of the table. Here it is cut in two, between its boxes and
where its picture is quietest, and stands above the table, so that the table can have two panel
dots for each of its own. The messages are written anew in the reader's type.

The table goes out in the panel's quickest mode, black and white, only where its dots turned.
*Options, Picture* lifts its greys in four steps; *Clean When Still* shows a table that stands
still once more, which takes shadows away. A bump does not shake the picture, as it does on the
PC: every dot of the panel would have to turn, twice.

## The engine

`cadet/` is SpaceCadetPinball at `cb9b7b8`. Changes are marked `eros`:

- SDL, SDL_mixer, Dear ImGui and the PC's window, options, sound and music are out; `platform.*`
  is what is left of them and `eros.cpp` is what the app calls.
- Files are found whatever the case of their names.
- It says which part of the table it drew, so only that is turned to grey: that was nearly all of
  the work of a look.
- The plunger can be put anywhere (`TPlunger::Pull`), not only pulled for a time.
- Text boxes and high scores are drawn and kept by the app. Two messages name buttons, not keys.
- An error in a data file ends in a message, not in a crash.

## Checks

`cargo test -p rosie-inkcadet` needs no data. To test the engine and a whole game, name your copy:

    INKCADET_TEST_DAT=/path/to/PINBALL.DAT cargo test --release -p rosie-inkcadet

`sim/run.sh <script> <books folder> [out.png]` runs the app in the simulator.

## Licence

The app is AGPL-3.0-or-later; the engine is MIT, copyright 2020-2021 Andrey Muzychenko
(`cadet/LICENSE`). The game and its data belong to their owners.
