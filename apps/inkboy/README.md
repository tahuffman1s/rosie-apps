# Inkboy

Plays Game Boy and Game Boy Color games on the reader, from game files you own. App id
`eros.inkboy`, permissions `books-read` (to find the game files) and `wifi` and `network`
(only to fetch each game's art once, which can be switched off). No account, and no sound:
the reader has no speaker.

Inkboy comes with no games: put your own `.gb`, `.gbc` and `.gba` files in the books folder.
With none, the shelf says so.

The timings of the picture are still to be tuned by eye on the device. See
[What is not known yet](#what-is-not-known-yet).

## Using it

Everything happens on the console's own screen: the app opens as a console switching on (its
power light comes on, and its name, in the leaning letters it has under the picture, drops
in, bounces, shines and sparkles), and its screen shows the games, the menus and the options. The intro begins once the
panel has finished the flash the app opens with, and moves in steps of 0.12 seconds, the
time the quick mode takes, so that none is lost on the way. The buttons below it work them all.

- **Getting games onto the reader**: copy files ending in `.gb`, `.gbc` or `.gba` into the books
  folder from a computer, in any folder up to five deep. "Find games" in the options finds
  new ones.
- **The shelf**: the games stand on a shelf as boxes. Left and right
  (or the page keys, or a tap on a box at the side) slide the shelf by one, in four even
  steps; under the box in the middle is a name plate, the game's name between two lines
  on each side, and a black tag with its console and how long it has
  been played. A or Start
  (or a tap on the box) plays it, from the moment it was left, after the console's
  intro again, the same as switching on; for a colour game "COLOR" then drops in under the
  name, its round letters one by one, each with a bounce, as on the front of a colour console. Any button skips it. Select or Menu opens the
  options. B (or a tap on the tag, or "Game info" in the options) shows what is known
  about the game in the middle (below). The shelf opens at the game played last.
- **Order and favourites**: "Sort" in the shelf's options puts the games by name (A-Z),
  the last played first (RECENT), the most played first (PLAYED) or by console. A
  favourite stands first whatever the order, with a star on its tag: the star at the top
  right of the box in the middle marks it (or unmarks it), as does "Favourite" in the
  options.
- **The buttons** are below the screen, on the console's grey body: a direction pad, A and B, Select and Start. A button
  is held for as long as a finger is on it, a finger can slide from one direction to another,
  and two fingers hold two buttons. Between two directions the pad presses both. A button
  held is drawn pressed: A, B, Select and Start sink onto their shadows, the pad tips and
  the arm held turns grey. Menu is a small round key with three bars, at the top of the
  controls in the middle (on an Advance, just under its controller's raised edge), beside it
  a key with a camera, the two together in the middle; MENU goes
  down when touched. The camera key takes a screenshot: the picture flashes
  white and says SAVED, and it is saved in colour, three times as large, in
  `Screenshots/` in the books folder ("Pokemon Red 001.png", the next number free). At the bottom left ◀◀ goes straight
  into the rewind (and in it, a step further back); at the bottom right ▶▶ is fast forward,
  down while it is on (on an Advance, Select, Start and these two are at the bottom of
  its controller). Up and to the right of A, and up and to the left of B, is a chunky
  bean, as a GameCube pad's X and Y beside its A: TURBO, marked with a lightning bolt, black as the other
  buttons, and down while a touch has it on; while it is on, the button held presses again and again, fifteen times a second.
  Only that button's part of the screen is sent, in the panel's quickest mode, which drives
  only the dots that change. Each button's shadow also lies under the button itself, so a
  button going down uncovers only shadow (black and white dots) and the body's grey is
  never touched. In the
  menus a direction held repeats.
- **Keys**: while playing, the page-forward key presses A and the page-back key presses B
  (can be switched off). A USB keyboard plays too: arrows, X for A, Z for B, Enter for
  Start, Backspace or right Shift for Select, Tab for fast forward, Esc for the menu.
- **Fast**: runs the game at 2, 3 or 5 times its speed while it is on. Each tap of ▶▶
  goes a step faster: off, ×2, ×3, ×5, then off again (the menu's Fast and the options'
  speed are there too).
  The picture shows ▶▶ and the speed in its top right, and runs as a tape run on would:
  bands of it torn sideways, streaks across it, as the rewind's run back.
- **The menu**: tap the screen or the console around it, or Menu (or press the Menu or Back
  key). The game pauses, lighter, behind a list: Resume, Rewind, Save, Load, Fast, Start
  over, Cheats, Options, Games (back to the shelf). B or Menu goes on playing.
- **Cheats**: the game's cheats by name, a page at a time (below); A or a tap switches one
  on or off (a star in its box), left and right turn the page. Those on stay on for the
  game, the next time too; the menu shows how many.
- **Rewind**: the last two minutes of the game, a moment every half second. Left and right
  (or a finger on the bar) go back and forth through them, showing each; A plays on from
  the one shown, B goes back to the menu and changes nothing. Going back, the picture runs
  as a tape run back would: bands of it torn sideways, streaks across it, a large ◀◀,
  until it stands still again.
- **Options**: a short first page whose rows each open a page of the options that belong
  together (A or right opens one, B or left goes back to the row it was opened from):
  - SHELF (on the shelf only): "Sort", "Game art", "Favourite", "Game info", "Find games"
    and "Surprise me", which turns the shelf to a game picked by chance.
  - Under the rows of every page, three small lines say what the chosen option does and
    what each of its settings costs or gives.
  - The pages: PICTURE holds how a game looks (SHADES, GREYS, CONTRAST, SIZE, MOVING IN,
    REFRESH); SPEED how smoothly it moves and how fast it runs (MOTION, DIRECT DRIVE, RUN
    AHEAD, LINES, ACCURACY, WAIT STATES, SPEED SHOWN); SYSTEM the rest (the recompiler,
    the RetroAchievements name, PAUSE AFTER, REWIND, HOURS PLAYED). PICTURE and SPEED
    each end in RESET, which puts that page's options back as they came: every grey and
    every line on the whole screen, 30 pictures a second in the direct mode, kept to
    the console's clock (the best picture that still runs at the game's speed). It is
    chosen twice: the first time it only asks ("SURE?").
  - PICTURE: SHADES (how dark Advance pictures are, a slider of nine steps: left and
    right, or a finger on a step); and for the Advance's picture GREYS (8, or the Game
    Boy's 4, which some games of few colours and much text look cleaner in) and SIZE:
    FULL, as wide as the screen, a game dot three or four panel dots; or SHARP, three
    panel dots a game dot, every dot alike and each grey a mark in its own square, a tenth
    smaller with the glass black around it. Letters and thin lines are cleaner sharp.
    CONTRAST says how much of the light and the dark goes to plain white and black:
    SOFT keeps more greys in a dark game, STRONG makes paper whiter and ink blacker.
    LINES, ALL or HALF: with HALF only every other line of an Advance picture is drawn,
    and the line under it shows the same; half the drawing, and half the detail up and
    down.
    REFRESH drives the whole screen clean every 1, 5 or 15 minutes while a game plays
    (a flash, which takes the ghosts of old pictures with it), or never.
    With an Advance game open the page sits at the foot of the screen and the game's
    picture stays clear above it, drawn again as SHADES, GREYS, SIZE or CONTRAST is
    changed, so what a step does is seen at once.
  - CONTROLS: fast forward's speed, the two turbo buttons (as the marks by A and B switch
    them), and the page keys; FAST KEY, whether ▶▶ switches fast forward with a tap or
    has it on only while held; REWIND KEY, whether ◀◀ opens the rewind with a tap or,
    held, goes back a moment every fifth of a second for as long as it is held (the
    picture running back) and plays on from there when let go; A AND B, as marked or swapped (the A button presses the
    game's B); and HAND, which puts the direction pad on the right and A and B on the
    left, for the left hand.
  - SYSTEM: the Advance's recompiler; ACCURACY, ACCURATE (the default: kept to the
    console's clock, as the tests have it) or FAST, where the recompiler keeps less
    exactly to it for speed: an interrupt or timer comes at the end of the block it falls
    in rather than to the clock, a wait goes straight on to the event, the cartridge read
    as data costs the same each time, and a game whose wait for the next picture is known
    (mGBA's list: the Advance Wars games, Final Fantasy Tactics Advance, Golden Sun: The
    Lost Age, Mega Man Battle Network and Zero, Metal Slug Advance, Pokémon Emerald, Super
    Mario Advance 2 to 4) has it skipped. A game that minds its timing may go wrong in
    FAST: ACCURATE puts it right. WAIT STATES, NORMAL or NONE: with NONE the cartridge and
    the slower work memory are as quick as the rest, so a game that slows down on the
    console in busy moments does so less; the reader does more for it, so it suits a game
    that runs at full speed already. Then the RetroAchievements name; SPEED SHOWN, how
    fast the game runs in the bottom right corner of its picture, worked out each second:
    OFF; SIMPLE, as a percentage (100% is the console's own speed; less, and the reader
    is not keeping up); FPS, in pictures a second (the Advance and Game Boy run about
    59.7); ADVANCED, the percentage and, for the Advance, where the time went after it in six short lines,
    as `detail` in `src/play.rs` tells them apart: the second core's milliseconds a
    picture, of which 16.7 is all there are, what the core counted, and the milliseconds
    in blocks, in the slow ways through the bus, drawing and keeping moments, the slow ways' time in the bus itself, and last the slow ways by kind (cartridge, registers, video memory, the rest) and the blocks made inside another); PAUSE AFTER, how long a game left alone goes on before it pauses itself
    (2, 5 or 15 minutes, or never); REWIND, how far back it goes (2 minutes, 1, or off,
    which also spares the reader keeping a moment every half second); and HOURS PLAYED,
    whether a round number of hours is told.

  The first page of the shelf's options goes on with ALBUM, the screenshots taken with
  the camera key, the newest first, one at a time and as large as fits, its name and
  which one it is under it (left and right, or a touch on that side of it, turn to the
  next; B or a touch in the middle goes back); and RECORDS, what has been played added
  up: the time in all, how many of the games were played, the one played most and for
  how long, the favourites and the screenshots. It ends with "Power off". The recompiler, ACCURACY,
  WAIT STATES, SHADES, GREYS, SIZE, CONTRAST, LINES, A AND B and the two turbo buttons changed while a game is open are that game's own,
  and come back with it; changed on the shelf they are every other game's. While a game
  is open the first page ends with THIS GAME: OWN when its options are unlike the others'
  (choosing it gives them up), AS ALL when they are the same, and then it follows them.
- **Hours played**: a game reaching 1, 2, 5, 10, 25, 50, 100 or 200 hours played says so
  in a box over it, as an achievement does. And Up, Up, Down, Down, Left, Right, Left,
  Right, B, A on the shelf switches the console on again, sparkles and all.
- **Leaving**: Home closes the app from anywhere (the screen clears and the light goes
  out). The power key puts the reader to sleep and wakes up where it was. A game left alone
  for five minutes pauses itself (the options' PAUSE AFTER says how long).

## Saving

- **Your place** is written down whenever you leave a game, close the app or put the reader
  to sleep, and once a minute while playing. Opening the game goes on from there.
- **The game's own save** (what the cartridge battery kept) is written within two seconds of
  the game changing it. It is the `.sav` format other emulators use, including the clock of
  games that have one, which runs on while the reader is off. A `.sav` file lying next to a
  game file is picked up the first time the game is played; after that Inkboy keeps its own.
- **Game clocks keep real time.** A Game Boy cartridge's clock (Pokémon Gold, Silver and
  Crystal) runs on while the game is closed: going back to where it was left, to a file or
  in the rewind does not turn it back, and a new one starts at the time of day. An
  Advance cartridge's (Pokémon Ruby, Sapphire and Emerald) always shows the reader's date
  and time of day.
- **Three files** in the pause menu keep moments to come back to, each with its picture and
  the time it was saved. Loading a file goes on from it at once.
- **The rewind** is kept in memory only (at most 32 MB, so a game with a big memory keeps
  fewer moments): it is gone when the game is left, a file is loaded or the game starts
  over.
- **Start over** switches the game off and on: the game's own save and the files stay.

Everything is in the app's data folder, under `saves/<file name of the game>/`: `battery.sav`,
`auto.state` and `auto.shot`, `slot1.state` to `slot3.state` with their `.shot` pictures, and
`meta.json`; the art in `art/`. Removing the app removes them.

## The console's front and the game's art

The screen sits in the front of a console, which goes from edge to edge of the reader's
screen, buttons and all: a dark grey one with two lines across the top, the same for every
game, Game Boy or colour, a dark lens around the picture with the console's name under it, as
the real ones have theirs ("INKBOY" in light slanted letters, and for a colour game "COLOR"
after it in round puffed-up letters, each its own grey and at its own height) and a power light that comes on when the console starts,
beats (dims for a moment every few seconds) while it is on, blinks while a game is paused
and goes out when it is switched off, with two lines across the top beside it. The picture
sits under a dark glass.

The boxes on the shelf are the fronts of the games' boxes from the [libretro thumbnail
collection](https://github.com/libretro-thumbnails) (`Named_Boxarts`; else a box drawn by
the app, with the game's name on it). Art is only looked for on the shelf (`src/art.rs`),
not while a game plays.

The collection names its pictures after the No-Intro name of the game, which is what most
game files are called: that name is asked for straight away. Otherwise the collection's list
of names is fetched once from GitHub (kept for a month) and the game is looked for in it by
the words of its file name, then of the title in its header (all of them must be there; the
shortest name wins, the USA or world release first). Art kept from before is there at once; new art arrives while the shelf is looked at, and is kept in `art/` in the app's data folder; a game found to
have none of a kind is asked about again a week later; while offline nothing is kept and
nothing waits. "Game art" in the options switches it off. The boxes belong to their makers; none comes with the app.

### Achievements

[RetroAchievements](https://retroachievements.org): log in under "Achievements" in the
options. On Wi-Fi the screen shows a QR code first: scanned with a phone on the same
network, it opens a login page the reader serves itself (`src/phone.rs`), where the
phone's own keyboard types the name and password; the reader logs in with them and the
screen goes back to the options. The page's address holds a secret made afresh each time,
and it is only served while the QR code shows. It is plain HTTP inside the local network:
the password crosses the Wi-Fi once, to the reader, and is not kept. A network that keeps
its devices apart (some guest networks) does not let the phone reach the page.

"Type it here instead" (or A) logs in on the reader, typing the name and password on Inkboy's keyboard
("QR" at the top goes back to the code): a grid of letters at the
bottom of the console's screen, as a game's own name screen (the direction pad and A, or a
finger; Select changes field, Start logs in; a USB keyboard types too). Anything in Inkboy
that needs words typed uses this keyboard (`src/keys.rs`). Only the token the server gives back is kept (`ra/` in the app's data
folder), not the password; choosing the row again logs out.

Opening a game then asks for its achievements (the game is known by the MD5 of its file),
and those not yet earned are tested after every picture. One earned pops up over the game:
a box with its picture, its name and its points springs up from the bottom as the game's
own text boxes, stars twinkling round it, and drops away again a few seconds later; earning
the last one says GAME MASTERED. "Achievements" in the pause menu lists them all, the
earned ones dark with a star, the others pale, with the points earned of all.

The conditions are tested by Inkboy's own reading of rcheevos' rules (`src/cheevo.rs`):
memory of each size, its value a picture ago and before it last changed, BCD, hits,
PauseIf, ResetIf, AddSource, SubSource, AddHits, SubHits, AndNext, OrNext, AddAddress,
Remember, ResetNextIf, alternatives. Floating point is not done: an achievement that needs
it is left out. Translated into steps, rcheevos' own tests of conditions and triggers agree
with it (128 of them; the rest need floating point or what is not done here). An
achievement is not given in the moment it is switched on, or right after a file is loaded
or the rewind used: its condition must first be false, as rcheevos has it.

The server's own notes, which come in a set as achievements that are true at once
("Warning: Unknown Emulator", as it does not know Inkboy; "Unsupported Game Version" for a
file of a game it knows otherwise), are left out: they popped up as an achievement worth
nothing each time a game started.

Achievements are earned in softcore (Inkboy has save files, the rewind and fast forward),
and not while a cheat is on (the list says so). One earned offline is kept and sent the
next time the game is opened online, with how long ago it was earned. Their set, what was
earned and their pictures are kept, so the list and the popups work offline too.

### Cheats

Nothing to type: the cheats come from the [libretro database](https://github.com/libretro/libretro-database)
(`cht/`), whose lists hold several thousand for these consoles, each with a name. A game's list
is found by the words of its file's name (then of the title in its header) among the names
of the lists, which are fetched from GitHub once a month; the list itself is fetched the
first time the cheats are opened and kept in `cheats/` in the app's data folder, so it is
there offline from then on (`src/cheats.rs`). "Game art" switched off keeps it from the net
too.

Only cheats Inkboy can do are offered. On the Game Boy and Game Boy Color: GameShark codes
(a byte of memory kept at a value after every picture, in a bank of the colour console's
work memory where the code says) and Game Genie codes (a byte of the game's program changed,
where it was a given byte; put back when switched off). On the Game Boy Advance:
CodeBreaker codes that are not encrypted (memory kept at a value, filled, ORed, ANDed or
added to, and conditions on memory or the buttons held). That is, of the database, 11,800
cheats for 1,374 of its 1,496 Game Boy games, 7,000 for 776 of 960 Color games and 6,650
for 495 of 517 Advance games; codes left out are those with a value to choose (`??`),
encrypted ones, and the Advance's GameShark and Action Replay codes.

### Game info

What is known about a game, in a box over the shelf: its developer, publisher, year,
genre, players and region from the [libretro database](https://github.com/libretro/libretro-database)
(`metadat/`), then what its own file says: the console, the title in its header, the
file's name, size and checksum, and how long and when it was last played. Left and right go
to the next game's; any other button or a tap closes it.

A game is found in the database by the checksum (CRC-32) of its file, so a renamed file is
still found; a Game Boy game is looked for in the Game Boy lists, then the Color ones (and
the other way round for a colour game). The database has a list for each kind of fact and
each console (about 100 to 350 KB each). Each is fetched from GitHub the first time it is
needed, kept in `meta/` in the app's data folder, and fetched again a month later
(`src/meta.rs`). While offline, or with "Game art" switched off, only kept lists are used:
the box says OFFLINE until they are had.

## The look

Everything is drawn in big square dots, as on the consoles it plays (`src/pixel.rs`,
`src/lcd.rs`): letters of the app's own (Tusche's font, five dots by seven), windows with a
double frame as games draw them, the chosen row in reverse, buttons standing on hard
shadows, and a direction pad and round keys made of squares. The console's own screens are
drawn at the panel's full sharpness, in black and white only (pictures as patterns of dots),
so they go to the panel tile by tile in its quickest mode just as the game does: a menu
opening over the game, the shelf sliding by one box, or the cursor moving changes only the
tiles that change, and nothing flashes.

## The picture on e-ink

The game runs at its real speed, 59.7 pictures a second. The panel cannot show that many, so
Inkboy looks at the picture 25 times a second (at once after a button), or 10 times a
second when the game needs nearly all the second core's time, and runs the pictures
between without drawing them. An Advance picture that is drawn is drawn on a thread of
its own, line by line as the game runs on: the core waiting for the panel draws it, and
the game's core only hands each line over, with the blocks of video memory written since
the line before.

- Each game dot is five panel dots, so the picture is 800 by 720. It is cut into tiles of
  eight game dots (the games' own tiles), and `play::Sender` (Tusche's sender, [Tusche](https://github.com/tahuffman1s/tusche)) decides what goes to the panel
  when, with the panel in its mode for games (`rosie_app::game` in the Rosie SDK).
- A tile that changes is sent at once, in the panel's quickest mode, black and white. It
  does not wait for the panel to finish what it was drawing: a button shows on the next
  panel frame. The picture is black and white dots only: each game dot is five by five
  panel dots, and its grey is a fixed pattern of them, the same for every game dot of that
  grey (8 of 25 dots for the Game Boy's light grey, 17 for its dark grey, and the same
  for a colour game). A game dot keeps its sharp square edges, and a part that does not change in
  the game does not flicker.
- A tile that changes all the time is sent about eight times a second: the quick mode
  takes 0.12 seconds to turn a dot, and a picture sent sooner is never seen whole. The other
  tiles do not wait for it.
- Changed tiles that touch (at a side or a corner) go out together, when all of them are
  ready. A character is bigger than a tile: sent tile by tile, one half of it could move a
  moment before the other, and it looked torn in two.
- A new screen goes out whole. When a third or more of the picture changes at once (a
  battle begins, the screen flashes or scrolls, a menu opens), sending each tile when it is
  ready showed a patchwork of two pictures for a moment, which looked like lag. Instead the
  change waits until every tile in it is ready and the game has finished drawing it (the
  picture stood still for a look, or 0.1 seconds passed), and goes out as one picture.
- When the panel takes no more (it is cold, or behind), nothing is sent for a moment
  (0.08 seconds, twice as long each time it is still full, up to 0.64), and then all that
  waited goes as one picture. Sending again at once, with every loop, piled more onto a
  panel that was behind: the picture froze and stuttered for a couple of seconds.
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
- An Advance picture's game dots are three or four panel dots, so each panel dot is asked
  which game dot it shows. That is worked out once for a row of them rather than by a
  division for each (a picture that scrolls is painted whole at every look): painting one
  takes half the time it did.

Colour games are shown in the first console's four greys, as its own games are: the
colours of each palette ranked from light to dark, never lighter than a colour's own
brightness and at most a grey darker (`tones` in `cores/gb/src/lib.rs`). Shown by their
brightness alone (up to 0.9.6) they were washed out, as their colours are mostly light. Games played in turns (role-playing games,
puzzles, board and card games) suit the panel well; games that scroll all the time are
playable; games of quick reflexes are not.

## What it plays

Inkboy is a front end (`src/`: the console on the screen, the shelf, the menus, the saves
and how pictures reach the panel) that plays each console through a core of its own crate,
behind one interface (`src/machine.rs`, `Machine`). The Game Boy and Game Boy Color are one
core, `inkboy-gb` (`cores/gb`), as the colour console runs the first one's games itself. It
is written for this app, for a slow processor and a slow screen: it makes no sound and can
run a frame without drawing it. The Game Boy Advance is a core of its own, `inkboy-gba`
(`cores/gba`), described below; a recompiler for it is under way.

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

A game on a cartridge type that is not there is on the shelf and says so when started. A Game Boy
game is played as on a Game Boy (four shades), not as on a Game Boy Color with added colours.

No part of a console's built-in start-up program is included; a game starts with the machine
in the state that program leaves it in.

### The Game Boy Advance

A game ending in `.gba` plays on the Advance: "INKBOY ADVANCE" under the screen, and L and
R as white tabs against the sides right under the glass (A and S on a keyboard). Under
the glass the controller is drawn raised, lit from above: a bright rim along its top and
left, a dark one along its right and bottom. The other buttons are in the middle of the
controller, between L and R and its bottom.

Its picture is drawn as the Game Boy's is, each grey a pattern of panel dots, but in eight
greys where the Game Boy has four, and as wide as the screen, 240 game dots across 800 panel dots (three or
four each) and 534 down, at the top as the Game Boy's picture is, the glass closing in
under it. The menus, the save files and the rewind are drawn to fit that shorter screen;
back on the shelf the console is the Game Boy again. The Advance's colours are mostly light
(its screen was dim and unlit), so their own brightness would look washed out: they are
darkened as that screen showed them, the lightest made white and the darkest black (a text
box's paper and a cloud are clean white, outlines and letters clean black), and each goes
to the nearest of eight greys. With four (up to 0.10.22) a sky's shading came out as three
bands and colours of a like brightness as one grey; eight show the shading, and tell a red
coat from blue trousers. SHADES
in the options chooses how much, from their own brightness to much darker (the fourth of
its nine steps unless changed). The greys are the same in
every picture, so they hold still as the picture changes, and the game's own fades show.

An Advance game starts with an intro of its own, after the Advance's: a ball of light runs
along the line of the name and leaves "INKBOY" behind it, bursts in a ring, a shine runs
back across the name, and "ADVANCE" comes up under it letter by letter. Each step of an intro goes to the
panel whole, as one picture, the moment it is drawn: not paced tile by tile as a game's
picture is, which held back the tiles that changed at every step.

| Part | State |
|---|---|
| Processor | the ARM7TDMI, ARM and Thumb, every mode's registers, interrupts, and the pipeline (a program that rewrites its next two instructions still runs the old ones); recompiled on the reader (see below), interpreted elsewhere |
| Memory | every region with its wait states from WAITCNT, and the prefetch buffer: up to eight halfwords of cartridge code read ahead while the processor is busy elsewhere, stopped by a read of the cartridge as data |
| Picture | a line at a time: tile and affine backgrounds, the three bitmap modes, objects (affine too), windows and the object window, blending, fades and mosaic |
| Timers, DMA, interrupts | the four timers (cascading too), the four DMA channels at once, at the blanks and for the sound FIFOs; each to the clock (a DMA starts two clocks after it is asked for, an interrupt reaches the processor three after, a timer starts a clock after its control is written) |
| Saves | battery RAM, 64K and 128K flash, EEPROM of 512 bytes or 8K, found by the save library's name in the game |
| BIOS | none is needed: its calls are done in Rust (division, square roots, arc tangents, copies, the decompressors, the affine helpers, waiting for interrupts), and reading it gives what the console's does |
| Sound | nothing is played; the FIFOs are fed, so games that wait on them go on |
| Cartridge clock | the S-3511 on the cartridge's pins (Pokémon Ruby, Sapphire and Emerald, Boktai), showing the reader's date and time of day (the hour without a PM flag, as mGBA: Emerald takes one for a broken clock) |
| Not there | the tilt sensor, another console on the link cable |

`cargo test -p inkboy-gba` runs Julian Smolka's test programs (github.com/jsmolka/gba-tests)
when `INKBOY_GBA_TEST_ROMS` points at them: every test of the ARM, Thumb, memory, BIOS, NES
and save programs passes.

With `INKBOY_FUZZARM` pointing at a checkout of DenSinH's FuzzARM (github.com/DenSinH/FuzzARM),
it runs its five ROMs of 10000 random instructions each: all pass, interpreted and
recompiled.

It also runs mGBA's test suite (github.com/mgba-emu/suite), two ways. `INKBOY_MGBA_OFFICIAL`
points at mGBA's own build of it (s3.amazonaws.com/mgba/suite-latest.zip), whose numbers
were measured with that build's code: `tests/mgba_official.rs` plays its menu (A on each
suite in turn) and reads what failed from the save memory. `INKBOY_MGBA_SUITE` points at a
build that runs without a person at the keys (`cores/gba/tests/mgba-suite/build.sh` makes
one, and gives `INKBOY_MGBA_LOG`): built here with another compiler, its C loops take other
clocks than the numbers expect in 20 of the timing checks and one of the edge cases. Both fail if a suite does worse
than it did. mGBA's own build:

| Suite | Interpreted | Recompiled |
|---|---|---|
| Memory | 1552 / 1552 | 1552 / 1552 |
| I/O reads | 130 / 130 | 130 / 130 |
| Timing | 2020 / 2020 | 2020 / 2020 |
| Timer count-up | 936 / 936 | 936 / 936 |
| Timer interrupts | 90 / 90 | 90 / 90 |
| Shifter | 140 / 140 | 140 / 140 |
| Carry | 93 / 93 | 93 / 93 |
| Multiply long | 72 / 72 | 72 / 72 |
| BIOS math | 615 / 615 | 615 / 615 |
| DMA | 1244 / 1244 | 1244 / 1244 |
| Serial port registers | 90 / 90 | 90 / 90 |
| Serial port timing | 4 / 4 | 4 / 4 |
| Misc. edge cases | 8 / 12 (see below) | 8 / 12 |

The four edge cases left are counts of a timer between two halts and around the H-blank
flag, one to three clocks off. The numbers the suite wants there are not ones a console
whose instructions always take the same clocks can give: the same eight-clock loop run
from the same place in a line is wanted 229 clocks long once and 227 the next time, and
two halts woken by the same interrupt, read three instructions apart, are wanted exactly
a line apart. They are left as they are.

How the clocks are counted: code from the cartridge costs what a sequential read of it
does, less what the prefetch buffer has read ahead (it reads while the processor works
inside or on other memory, up to eight halfwords; a read of the cartridge as data stops it
and empties it, and takes a clock more if it catches the buffer a clock before a halfword
is in). A jump and the refill of the pipeline after it are one step. The BIOS's waits for
an interrupt take the clocks the BIOS's code does. The H-blank flag goes up 1006 clocks
into a line, and its interrupt and its DMA are asked for six clocks after that.

The carry flag a multiply leaves is the one the processor's multiplier leaves, worked out
as zaydlang and calc84maniac found it to be (github.com/zaydlang/multiplication-algorithm),
in the short form NanoBoyAdvance has it in; the recompiler only works it out where a later
instruction of the block may read it. The serial port has its registers, as they read in
each of its modes, and a transfer on its own clock with nobody at the other end: it takes
its time, reads all ones and asks for its interrupt.

#### The picture's speed

A line is drawn from its layers a tile's row at a time (a background's, an object's),
the palettes kept as colours as they are written, the windows worked out once for the line,
and the layer under the top one only looked for where a blend wants it. `tests/picture.rs`
holds the picture still: two programs made for it (`tests/picture`: a game's usual screen
of four tile backgrounds, 128 objects and a blend; and every display register, the objects
and video memory set at random each picture, through all six modes) must draw what they
drew before. `INKBOY_PICTURE_TIME=1` prints how long their pictures take: the game's
screen, a hard one, in two thirds of the time it took. An affine background or a bitmap
that is neither turned nor scaled on a line (most are) goes straight across, a tile or a
row of the bitmap at a time: such a line in a half to a quarter of the time. A turned or scaled line passes by the dots before the map and is done at the first dot after it (the same dots, a little sooner; a test holds both ways to a dot at a time). A picture's greys are looked up in
a table made once for each step of SHADES.

A line is only drawn again when something it is drawn from changed since it was drawn:
video memory, the palettes, the objects or a display register, written with another value
than it had (a game standing still writes the same again each picture, which is no
change; a background's reference point counts whenever written, as it starts the
background from there). A screen that stands still, as most of a game played in turns
does, costs nothing to draw: 300 pictures of the game's screen standing still take a
thirtieth of the time they take moving.

#### Two cores

The reader's processor has two cores. While a game plays, the second runs its pictures
(every game's, the Game Boy's too) and the first puts the last ones it ran on the panel,
so neither waits for the other. A picture is shown one look after it is drawn, about a
sixtieth of a second. Saving, the rewind and the menus wait for the pictures in hand to
finish first. In the sim the pictures are shown as they are run, so a script sees what it
did.

#### The recompiler

RECOMPILER in the options goes ON, CHECKED, OFF (from the next picture on). OFF
interprets the game's code, more slowly, which tells whether a fault is the recompiler's.
CHECKED recompiles too, but runs each block the first time by both ways from the same
moment and compares them (the processor and the memories): one that came out unlike the
interpreter is interpreted from then on, and what differed (where the block is, its
instructions, and the registers or memory that differed) is written to `recompiler.log` in
the app's data folder (`/mnt/ext1/eros/app-data/eros.inkboy/` on the reader). Blocks are
only joined to one another once checked. It costs little in a game, whose code is mostly
the cartridge's and checked once; code that is written over and over is checked each time.
`tests/selfcheck.rs` runs it over games and test programs.

The interpreter's pipeline (the two instructions fetched ahead) is fetched again from
memory whenever it goes on from where recompiled code left off, which keeps none: before,
an interrupt on its way right after a BIOS call, as when waiting for the next picture, had
the interpreter run the instructions it had fetched long before.

A conditional instruction that sets the flags its own condition is of (ADCEQS, SUBNES: a
reader of bits written by hand has them) stored its result by the flags it had just set,
so the result was lost whenever the instruction made its own condition false. A block is
only checked the first time it runs, when such an instruction has mostly not yet run, so
CHECKED did not find it: The Sims Bustin' Out drew its first logo as noise with the
recompiler ON or CHECKED. The instruction and its store are now jumped over together on
the flags as they were before (`tests/conditional.rs`).

On the reader the game's code is recompiled: a block at a time (up to a jump, or 40
instructions) into the reader's own ARM code, which the Cortex-A7 runs directly. The two
processors share their instruction set, so most of a block is the game's own instructions
with the registers swapped, and the game's flags are the reader's flags while it runs. Thumb
instructions become the ARM instruction that does the same; a Thumb constant read from the
cartridge is put in as the number itself.

- **Memory**: reads and writes of the two work memories are done in the block itself, their
  clocks counted; everything else (I/O, video memory, the cartridge, the saves) goes through
  the bus as the interpreter's does.
- **The other registers of the game's**, read from memory into the reader's working
  registers, are not read again while a copy is still there: the code maker follows
  what each of r0 to r3 holds as it puts each instruction down, and forgets it wherever
  code is come to two ways or something not made here has run. Stores are never put off,
  so memory is always right. (The reader has no more registers to keep them in: sixteen
  of its own for the game's sixteen and all the recompiler's bookkeeping.)
- **The game's r0 to r4 are kept in registers of the reader's** in every block, and stay
  there when one block runs on into the next: an instruction that works on them is one
  instruction of the reader's, with nothing read from or written to memory. They are read
  from the processor's when the dispatcher calls a block and written back when one
  returns to it. (The other registers are read and written where they are used.)
- **Blocks run on into each other** while no event (a line, a timer, a DMA) is due. The
  game's flags stay in a register over the hand-over, and are only stored on the way out. An I/O
  write, or code being written over, sends them back to the dispatcher first: that and an
  event being due are one compare, against a clock every slow way through the bus sets.
- **Lines nobody watches are not events.** In a picture not drawn, with no interrupt or
  DMA on H-blank or a line asked for, a line going by changes only what DISPSTAT and VCOUNT
  read and where the affine backgrounds are. Those lines go by unstopped, up to the
  picture's end; reading those two registers, or writing any of the display's, catches them
  up first, to the clock they would have been at. The game sees the same as before, to the
  clock.
- **Waits**: a loop that only reads memory and compares what it reads, such as polling the
  line counter, is skipped in whole rounds up to the next event instead of being run round;
  the round the event comes in is the interpreter's.
- **Code in work memory** that is written over is made again, and only then: a write to
  a word no block was made from (data kept next to code), or of what is there already (a
  routine copied in again), is nothing to the code. A block whose code was changed is
  put by, eight versions of it at the most, and comes back unmade when the game changes
  its code back: a loop a game patches back and forth costs nothing made again. (Before,
  a program doing this ran slower recompiled than interpreted; now four times quicker.)
  The room of a version dropped for good is used again by the blocks made next, so a
  game that goes on patching does not fill the 16 MB of code and have it all thrown
  away: a test program that filled it in 3000 pictures now keeps under 140 KB.
- **A place inside a block** the processor is left at by an event (anywhere, that is) has
  no block of its own made until it has been come to sixteen times: the interpreter takes
  it to the block's end. Before, each such place had the rest of its block made again,
  and a game busy all picture long went on filling the room with copies seldom run again
  (Bustin' Out: some 100 blocks a second, 12 MB in a few minutes).
- **The cartridge read as data** has quick ways of its own, one for each of its regions
  and kind of load, that stay in the reader's code: they read the cartridge and count its
  clocks as the slow way would (the prefetch buffer stopped, a clock more if stopped a
  clock before the end of a halfword, the fetch after it a nonsequential one), from the
  numbers in the access's own record. They are for the plain case: code read through the
  prefetch buffer, a read inside the cartridge past its first 256 bytes (where the clock
  may answer), no DMA waiting, and the block's bound not run past; anything else goes the
  slow way. In a test program reading the cartridge, about three reads in four go the
  quick way, and it runs 13% quicker.
- **A slow access** (I/O, video memory, the cartridge) is told where its own record is
  (what its block had counted up to it, and how it ends) by its call, in a register: it
  looks nothing up. Before, each looked itself up by where it returned to, in a table of
  them all. The test programs that lean on slow accesses run about 9% quicker for it.
- **A block's bound**, the most clocks it can take, counts all that is only known as it
  runs: a multiply's clocks, the fetch after one, a shift by a register that may not
  happen, a literal's read. (A multiply that always happens has its first four clocks
  counted when the block is made.)
- **Clocks** are counted as the interpreter counts them, a multiply's and the prefetch
  buffer's too (what it has read ahead is kept in a register while blocks run), so timing
  is the same either way: `tests/busy.rs` runs a busy, game-like program (`tests/busy`,
  made for it) both ways and checks that they end in the same place with the same picture.
- **To the clock**: a block's time is counted at once, so it must not run across anything
  the game sees to the clock: a timer going round that asks for an interrupt the game has
  let in, a blank or a line that does, a DMA at a blank. A block only starts (or is run on
  into) if the most clocks it can take end before that; otherwise the interpreter goes up
  to it an instruction at a time. The most a block can take is counted closely: a load or
  a store that turns out slow (the cartridge as data, an I/O register) is not counted
  beforehand, and leaves the block there if what is left of it would then run across the
  event. Where the block does not end in time, short blocks of two instructions do,
  counted to the clock and running on into each other up to the event: the interpreter
  has the last few instructions before it, and the BIOS's seven around an interrupt.
- **Left to the interpreter**: mode changes, the BIOS calls, swaps and the rarer block
  transfers, and code in video memory.

Under qemu on a PC (not the reader), the busy program runs about nine times as fast
recompiled as interpreted. `INKBOY_GBA_INTERPRET=1` turns the recompiler off.

## Checks

`cargo test -p rosie-inkboy` runs:

- unit tests of the cartridge clock, the save files, the picture scaling and the button
  areas;
- the practice room played on the core: walking, the walls, the save states, and the same
  picture as a colour game;
- the app driven headless in the sim with scripted touches and keys (`tests/ui.rs`): playing,
  leaving and going on, the save files, the rewind, the options, games found on the shelf, a
  broken file, keys and a keyboard, sleep, and every scene below.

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
| ![Switching on](../../docs/screenshots/inkboy-boot.png) | ![The shelf of games](../../docs/screenshots/inkboy-shelf.png) |
| ![Playing, picture standing still](../../docs/screenshots/inkboy-play.png) | ![The menu of a paused game](../../docs/screenshots/inkboy-menu.png) |
| ![Going back with the rewind](../../docs/screenshots/inkboy-rewind.png) | ![Loading a file](../../docs/screenshots/inkboy-load.png) |
| ![What is known about a game](../../docs/screenshots/inkboy-info.png) | ![The options](../../docs/screenshots/inkboy-options.png) |
| ![A game's cheats](../../docs/screenshots/inkboy-cheats.png) | ![A game's achievements](../../docs/screenshots/inkboy-achievements.png) |
| ![An achievement earned](../../docs/screenshots/inkboy-popup.png) | ![Logging in to RetroAchievements with a phone](../../docs/screenshots/inkboy-phone.png) |
| ![Logging in on the reader](../../docs/screenshots/inkboy-login.png) | |

Also in `docs/screenshots`: `inkboy-start` (a game starting), `inkboy-moving`, `inkboy-save`, `inkboy-restart`,
`inkboy-empty`, `inkboy-advance-menu` (a homebrew Pong on the Advance), and `inkboy-advance`,
`inkboy-advance-sharp` and `inkboy-advance-options`: a town standing still, a program made
for these pictures (`cores/gba/tests/picture/town`), shown with `INKBOY_DEMO=file
INKBOY_DEMO_FILE=<the program>` as wide as the screen, sharp, and under its options.
The games in the pictures are the practice room (a small program used by the tests, where
a figure walks around) under made-up names; the facts about Lantern Cove, its cheats and its achievements are made up too.

To draw them again:

```
ROSIE_PLATFORM=sim ROSIE_SIM_ROOT=/tmp/inkboy ROSIE_APP_DATA=/tmp/inkboy/data \
ROSIE_BOOKS=/tmp/inkboy/books INKBOY_DEMO=shelf ROSIE_SIM_SCRIPT=apps/inkboy/sim/shelf.txt \
ROSIE_SIM_OUT=docs/screenshots/inkboy-shelf.png cargo run -p rosie-inkboy
```

The first line of each script in `sim/` names its scene.

## Names

Game Boy and Game Boy Color are trademarks of Nintendo. Inkboy is not made, endorsed or
supported by Nintendo. Play only games you have the right to play.

## Motion, four greys and running ahead

Three options on the picture's page. Each is as the app has always been until it is
changed; they have been tried in the sim only, not on the panel.

- **MOTION.** STEADY: the picture is looked at 25 times a second, a tile again when the
  panel has shown it, and a picture that changes all over (a map that scrolls) about six
  times a second. QUICK: 30 times a second, every tile at once, a scrolling map too. QUICK
  60: as QUICK, at every picture of the game (60 times a second) where the game has the
  time for it; where it has not, 30 as QUICK, and tried again when it has time to spare. BY
  SPEED: 30 times a second, a tile at once where the dots it turns have arrived and held
  where they are on their way. With either, a game that runs slow is looked at less often
  (20, 15, 10 times) until it runs at its speed. The speed shown with where the time went
  ends in a line for this, as "QD 33 L30 U30 F0 T2.1": the motion (Q, B or S; D with
  DIRECT DRIVE), how often the picture is looked at (ms), in the last second the looks,
  the times something went to the panel and the times the panel took no more, and the
  milliseconds one that went took to make into dots and hand to the panel.
- **MOVING IN.** DOTS: black and white, as ever. 4 GREYS: the panel's quick mode of four
  greys, in which the Game Boy's four shades are flat and an Advance picture's greys are
  patterns of two neighbouring ones.
- **RUN AHEAD.** 1 to 3: the picture shown is that many of the game's pictures ahead, with
  the buttons as they are, so that it is on the panel when the game gets there. It costs as
  many pictures run again for each one shown; the game itself is put back each time.
- **DIRECT DRIVE.** ON (as it comes): where the system has a direct mode (eros 0.2.6 and
  later, a panel at 10 °C or warmer) the moving picture is sent in it, each dot driven
  straight to where it should be, in half the fast mode's time. On any other system it
  changes nothing. OFF: always the fast mode. It does not apply with MOVING IN: 4 GREYS.
