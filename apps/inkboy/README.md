# Inkboy

Plays Game Boy and Game Boy Color games on the reader, from game files you own. App id
`eros.inkboy`, permissions `books-read` (to find the game files) and `wifi` and `network`
(only to fetch each game's art once, which can be switched off). No account, and no sound:
the reader has no speaker.

Inkboy comes with no games. It has one small program of its own, the practice room, where a
figure walks around so that the buttons can be tried.

The timings of the picture are still to be tuned by eye on the device. See
[What is not known yet](#what-is-not-known-yet).

## Using it

- **Getting games onto the reader**: copy files ending in `.gb` or `.gbc` into the books
  folder from a computer, in any folder up to five deep. "LOOK AGAIN" in the list finds them.
  The list shows each game by its file name without tags such as "(USA)" or "[!]", says
  whether it is a Game Boy or a Game Boy Color game, and how long it has been played.
- **Starting**: tap a game. The game you played last is offered at the top with a picture of
  where you stopped; "Continue" goes on from that exact moment.
- **The buttons** are below the picture: a direction pad, A and B, Select and Start. A button
  is held for as long as a finger is on it, a finger can slide from one direction to another,
  and two fingers hold two buttons. Between two directions the pad presses both. A button
  held is drawn pressed: A, B, Select and Start sink onto their shadows, the pad tips and
  the arm held turns grey. Menu, Fast, Select and Start are black pills like A and B; Menu
  goes down before the menu comes, and Fast stays down while it is on. It is sent in the panel's quickest mode, that button's part of
  the screen alone (the buttons are drawn in black and white only, shadows as a fine
  checkerboard, so that mode draws them exactly). Keys and a keyboard press them too.
- **Keys**: the page-forward key presses A and the page-back key presses B (can be switched
  off). A USB keyboard plays too: arrows, X for A, Z for B, Enter for Start, Backspace or
  right Shift for Select, Tab for fast forward, Esc for the menu.
- **Fast**: runs the game at 2, 3 or 5 times its speed (3 unless changed) while it is on, for
  long walks and slow text.
- **The menu**: tap the picture or "Menu" (or press the Menu or Back key). It shows the
  picture and offers Resume, Save, Load, fast forward, starting over, the settings, and the
  way back to the list.
- **Leaving**: Home closes the app from anywhere. The power key puts the reader to sleep in
  the middle of a game and wakes up in it. A game left alone for five minutes pauses itself.

## Saving

- **Your place** is written down whenever you leave a game, close the app or put the reader
  to sleep, and once a minute while playing. Opening the game goes on from there.
- **The game's own save** (what the cartridge battery kept) is written within two seconds of
  the game changing it. It is the `.sav` format other emulators use, including the clock of
  games that have one, which runs on while the reader is off. A `.sav` file lying next to a
  game file is picked up the first time the game is played; after that Inkboy keeps its own.
- **Three files** in the pause menu keep moments to come back to, each with its picture and
  the time it was saved. Loading a file goes on from it at once.
- **Start over** switches the game off and on: the game's own save and the files stay.

Everything is in the app's data folder, under `saves/<file name of the game>/`: `battery.sav`,
`auto.state` and `auto.shot`, `slot1.state` to `slot3.state` with their `.shot` pictures, and
`meta.json`; the art in `art/`. Removing the app removes them.

## The console's front and the game's art

The picture sits in the front of a console: for a Game Boy game a dark grey one with two
lines across the top and a round lower right corner, for a colour game a black one round
at every corner, both with a power light. In the band above the picture is a label with the
game's art (`src/art.rs`):

- its **logo**, from the [libretro thumbnail collection](https://github.com/libretro-thumbnails)
  (`Named_Logos`, which only the Game Boy set has);
- else the **front of its box** (`Named_Boxarts`) beside its name;
- else its **name**, in the app's letters.

The collection names its pictures after the No-Intro name of the game, which is what most
game files are called: that name is asked for straight away. Otherwise the collection's list
of names is fetched once from GitHub (kept for a month) and the game is looked for in it by
the words of its file name, then of the title in its header (all of them must be there; the
shortest name wins, the USA or world release first). The art arrives while the game plays,
and is kept in `art/` in the app's data folder; a game found to have none is asked about
again a week later; while offline nothing is kept and nothing waits. "Game art" in the
options switches it off. The logos and boxes belong to their makers; none comes with the
app.

## The look

Everything around the game is drawn in big square dots, as on the consoles it plays
(`src/pixel.rs`, `src/ui/kit.rs`): letters of the app's own (`src/font.rs`, five dots by
seven), frames with stepped corners, buttons standing on hard shadows, checkered greys, and
a direction pad and round keys made of squares. A button in the menus lights when a finger
touches it and goes down onto its shadow when the finger lets go, before the screen it
leads to (the panel shows the two in turn). A game not played yet is a wrapped
cartridge marked NEW; one that has been played shows where it was left and a level, which
goes up by one for every half hour played and means nothing. Under the list is a tip, a
different one on each page. Apart from buttons going down, nothing moves: the panel is
slow, and what stands still stays sharp.

## The picture on e-ink

The game runs at its real speed, 59.7 pictures a second. The panel cannot show that many, so
Inkboy looks at the picture 25 times a second (at once after a button) and runs the
pictures between without drawing them.

- Each game dot is five panel dots, so the picture is 800 by 720. It is cut into tiles of
  eight game dots (the games' own tiles), and the reader's screen mode for games decides
  tile by tile what goes to the panel (`rosie_app::game` in the Rosie SDK).
- A tile that changes is sent at once, in the panel's quickest mode, black and white. It
  does not wait for the panel to finish what it was drawing: a button shows on the next
  panel frame. The picture is black and white dots only: each game dot is five by five
  panel dots, and its grey is a fixed pattern of them, the same for every game dot of that
  grey (8 of 25 dots for the Game Boy's light grey, 17 for its dark grey, 26 steps for a
  colour game). A game dot keeps its sharp square edges, and a part that does not change in
  the game does not flicker.
- A tile that changes all the time is sent about eight times a second: the quick mode
  takes 0.12 seconds to turn a dot, and a picture sent sooner is never seen whole. The other
  tiles do not wait for it.
- Changes are gathered and sent every 40 ms rather than with every picture of the game.
  An animation that changes the whole screen (a battle) sent sixty times a second had all
  the panel's updates in flight within a few pictures, and then nothing went out for up to
  a quarter of a second: a jolt.
- Nothing is ever cleaned into greys and nothing flashes, also when the picture stands
  still. (Up to 0.5 a picture that stood still for a second was drawn in clean greys, and
  its next change then took about a quarter of a second, in the mode that drives dots
  away from greys: a stutter after every pause. 0.2.0 also cleaned tiles while others
  moved, which shimmered.)
- On eros with the turn-around driver (the system release after 0.2.3) a dot that is still
  on its way from the last picture is turned around when the game changes its mind, instead
  of finishing first: that removes the longest waits. On an older system the same pictures
  arrive, a little later.
- The game's own save and the minute's keeping of your place are written by a thread of
  their own, so the game never waits for the storage.

Colour games are shown by their brightness. Games played in turns (role-playing games,
puzzles, board and card games) suit the panel well; games that scroll all the time are
playable; games of quick reflexes are not.

## What it plays

The core is written for this app (`src/core`), for a slow processor and a slow screen: it
makes no sound and can run a frame without drawing it.

| Part | State |
|---|---|
| Processor | every instruction, with the timing of each memory access; interrupts and HALT to the cycle |
| Picture | background, window and objects a line at a time, for both consoles; colour palettes, both halves of video memory, per-tile attributes. A line the game writes to while it is being sent (scroll, palettes, the control register, the window's place) is drawn dot by dot from that write on, as the console's own circuit does it, with its oddities |
| Picture timing | the screen's states, its interrupts and the moments video and object memory are closed to the game, to the dot on the Game Boy; the length of a line's drawing follows scrolling, the window and the objects on it |
| Timers and interrupts | yes, with the odd cases of writing to a timer as it reloads |
| Object memory copy | a byte a cycle after its start-up delay, with object memory closed meanwhile |
| Colour console extras | double speed, the two kinds of video memory copy (with the time they take), banked work memory |
| Cartridges | plain, MBC1 (also the collections of several games), MBC2, MBC3 (with clock), MBC5 (also the rumble ones, without rumble), HuC1 (its infrared port sees nothing) |
| Sound | nothing is played, but the chip runs to the tick of its own clock: the four channels with their frequency counters, envelopes, sweep, noise register and wave table, the sequencer off the divider, and the level registers of the colour console (as its last chip revision, CPU CGB E, has them). It is only worked out when a game looks, so it costs no speed |
| Link cable | nothing connected: a transfer takes its time and ends with no answer |
| Not there | MBC6, MBC7 (tilt), HuC3, the camera, infrared, Super Game Boy borders, what a copy into object memory does to the objects of the line being sent |

A game on a cartridge type that is not there is listed and says so when tapped. A Game Boy
game is played as on a Game Boy (four shades), not as on a Game Boy Color with added colours.

No part of a console's built-in start-up program is included; a game starts with the machine
in the state that program leaves it in.

## Checks

`cargo test -p rosie-inkboy` runs:

- unit tests of the cartridge clock, the save files, the picture scaling and the button
  areas;
- the practice room played on the core: walking, the walls, the save states, and the same
  picture as a colour game;
- the app driven headless in the sim with scripted touches and keys (`tests/ui.rs`): playing,
  leaving and going on, slots, games found in the books folder, a broken file, keys and a
  keyboard, sleep, and every scene below.

It also checks that states saved by 0.2.1 and by 0.4.0 still load (the kind of state
changed in 0.3.0 and again in 0.5.0; old ones are read, and the game goes on from them), and
that a state saved after a copy to object memory, as nearly every game makes, comes back.

The core was also run against the community's test programs, which are not in this
repository. With `INKBOY_TEST_ROMS` set to a folder that holds them, `tests/conformance.rs`
runs them; without it, it does nothing. These pass:

- Blargg's `cpu_instrs` (all 11), `instr_timing` and `mem_timing` (all 3);
- `dmg-acid2` and `cgb-acid2` (Matt Currie), compared dot for dot with reference pictures.

With `INKBOY_TEST_SUITES` set to the unpacked collection
[c-sp/game-boy-test-roms](https://github.com/c-sp/game-boy-test-roms) (7.0), the same file
checks that every program named in `tests/passing.txt` still passes. That list is what
passes, 871 programs; 0.2.1 passed 356 of them.

| Suite | Passes | In 0.3.0 | In 0.2.1 | What is left |
|---|---|---|---|---|
| Mooneye | 112 of 115 | 95 | 62 | a glitch of the Game Boy Pocket alone, one judged by eye (its picture matches), one that is a tool |
| Mooneye, wilbertpol's additions | 115 of 121 | 95 | not measured | the same two, three for a logic analyser that give no verdict, one tool |
| gbmicrotest | 479 of 513 | 479 | 265 | programs that give no verdict; two expect what their own notes contradict |
| Blargg, all of it | 57 of 58 | 43 | 23 | `oam_bug` single 7 writes its report over its own code and never ends; the collection passes the same check |
| SameSuite | 69 of 78 | 8 | 4 | seven for other revisions of the sound chip than the one modelled (CGB E), two for the Super Game Boy |
| age | 39 of 47 | 6 | 2 | five judged by picture (they match, see below), two more pictures for other models, and `oam-write-dmgC`, one column of which its author could not explain either |

Pictures are checked by the test too: `tests/pictures.txt` holds a sum of the picture of
each program whose picture matched the collection's reference, taken at that moment, and
the test draws each both ways (a line at a time, and every line dot by dot) and wants the
same sum from both. 41 programs: `dmg-acid2`, `cgb-acid2`, `mbc3-tester`, `firstwhite`,
`bully`, five scribbltests, two turtle-tests, all 24 mealybug tearoom tests that have a
reference for the first Game Boy, and age's `m3-bg-bgp`, `m3-bg-lcdc` and `m3-bg-scx` (the
last two also in double speed). `cgb-acid-hell` matches too, which makes 42. `strikethrough` does not match (objects during a copy into
object memory). Of the Gambatte programs that the collection can judge for the console
their header asks for, 2400 of 3283 give the expected picture (2032 before the dot-by-dot
drawing).

`cargo run --release -p rosie-inkboy --example survey -- <folder of a suite> <fib|micro|serial>`
prints how every program in a folder goes (`fib` for Mooneye, SameSuite and age).

Many of these programs are written for one model of the console and say so in their file
name (`boot_regs-mgb`, `ly_lyc-C`, `stat-mode-ncmE`). Both the survey and the test run
each on the model it names (`core::model_for_test` reads the name): the first Game Boy and
its early revision, the Pocket, the Super Game Boy and its successor, the Game Boy Color in
three revisions, with a colour or a first-generation cartridge in it, and the Advance. The
app itself goes on choosing by the cartridge alone.

`cargo run --release -p rosie-inkboy --example bench -- game.gbc` measures the core. On the
build machine (a 2.3 GHz Xeon core) it runs a busy colour program at about 80 times real
speed when every frame is drawn and 130 times when none is; the closer timing of 0.3.0 cost
a few percent.

## What is not known yet

Nothing here has run on the PB970. In particular:

- how many pictures a second the panel gives in its quick mode, and how they look;
- whether the panel reports itself busy in a way the app can use (if not, it sends a picture
  at most every 90 ms);
- whether the touch screen reports two fingers;
- the speed of the core on the reader's processor;
- no commercial game was tried: none is available here. The checks above are the evidence
  that games will run.

## Screens

| | |
|---|---|
| ![The list of games](../../docs/screenshots/inkboy-library.png) | ![Playing, picture standing still](../../docs/screenshots/inkboy-play.png) |
| ![Playing with fast forward, picture moving](../../docs/screenshots/inkboy-moving.png) | ![The menu of a paused game](../../docs/screenshots/inkboy-paused.png) |
| ![Loading a file](../../docs/screenshots/inkboy-load.png) | ![A reader without games](../../docs/screenshots/inkboy-empty.png) |

Also in `docs/screenshots`: `inkboy-save`, `inkboy-restart`, `inkboy-settings`, `inkboy-help`.
The games in the pictures are the practice room under made-up names.

To draw them again:

```
ROSIE_PLATFORM=sim ROSIE_SIM_ROOT=/tmp/inkboy ROSIE_APP_DATA=/tmp/inkboy/data \
ROSIE_BOOKS=/tmp/inkboy/books INKBOY_DEMO=library ROSIE_SIM_SCRIPT=apps/inkboy/sim/library.txt \
ROSIE_SIM_OUT=docs/screenshots/inkboy-library.png cargo run -p rosie-inkboy
```

The first line of each script in `sim/` names its scene.

## Names

Game Boy and Game Boy Color are trademarks of Nintendo. Inkboy is not made, endorsed or
supported by Nintendo. Play only games you have the right to play.
