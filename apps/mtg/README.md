# MTG

A Magic: The Gathering companion drawn for e-ink: a life counter for two to four players, dice
and a coin, and card lookup on Scryfall. App id `eros.mtg`, permissions `wifi`, `network` (only
the card lookup uses the network). No account, no tracking.

## Using it

Three tabs at the bottom: Life, Dice, Cards. Back goes back (and leaves from the first screen);
Home leaves.

### Life

- One panel per player, seats clockwise from the top left. The far side of the table is drawn
  upside down for the players sitting across (switch it off in New game).
- Tap the left half of a panel to take 1 life, the right half to give 1 (the − and + show the
  sides). Hold for 5. Life goes below zero.
- The strip under the life total shows poison, the most commander damage from one opponent, and
  commander tax. Tap it for the player's sheet: life in steps of 1, 5 and 10, poison, commander
  casts (tax is 2 per cast), and commander damage from each opponent. Commander damage is
  damage, so it takes the life with it (and gives it back when you correct it).
- A player at 0 life or less, 10 poison, or 21 damage from one commander is greyed with the reason.
  Nothing is locked: keep counting if the table rules otherwise.
- Undo (between the two sides) takes back the last change, up to 100 of them, also a new game.
- New game: 2, 3 or 4 players, starting life 20, 25, 30 or 40.
- The game is saved as you play (`game.json`), so sleep, leaving the app or a restart lose nothing.

### Dice

d6, 2d6 (shown as two dice and their sum), d20, coin flip, and "Who goes first?" among the
players of the current game. The last result is drawn large with a roll count (so the same
result twice is visibly a new roll); earlier results are listed under it. Random numbers are
xorshift64* seeded from `/dev/urandom`, without modulo bias.

### Cards

- Type a card name, or part of one (on-screen or USB keyboard; Enter searches). Scryfall's search
  syntax works too: `t:dragon c:r`, `o:"draw a card"`. Exact name matches are listed first,
  then names that start with what you typed. The first 175 matches are listed.
- A card has four parts: **Card** (laid out like a card: a name band with the mana cost as
  symbols, the picture beside the set, rarity, artist, price and tags for the formats it is
  legal in, then type, power/toughness or loyalty and the rules text with its symbols drawn
  inline, for every face of double-faced and split cards; tap the picture for full size),
  **Image** (the card picture in 16
  greys; Turn over for the back of a double-faced card), **Rulings** (date, source, text) and
  **Info** (legality per format, prices, set, artist, EDHREC rank, Reserved List).
- The last 20 cards you opened are listed under Recent and can be read without a connection;
  their pictures are kept too (60 pictures at most, oldest removed first).
- Lists turn pages with the pager, the page keys or a swipe left/right.

## Data source and terms

[Scryfall](https://scryfall.com/docs/api): `GET api.scryfall.com/cards/search` and
`/cards/:id/rulings` over HTTPS, pictures from the addresses in the card object
(`cards.scryfall.io`, the `large` JPEG, 672x936). As Scryfall asks: a `User-Agent`
(`rosie-mtg/<version> (+https://github.com/tahuffman1s/rosie-apps)`) and an `Accept` header on
every request, at least 120 ms between API requests (they ask for 50 to 100), recent cards and pictures kept on
the device, card pictures shown whole and unaltered apart from the panel's greys, and no
paywall. One search is one request; a card's picture is fetched when you open the card, its rulings
only when you open that part. Only what you type is sent.

Card names, text and images are © Wizards of the Coast. The app is unofficial Fan Content
permitted under the Fan Content Policy; not approved or endorsed by Wizards, and not affiliated
with Scryfall. The Info part of every card says so.

## Network

ureq 2 with rustls and the webpki root certificates, the same stack as Rosie's store and updater.
Timeouts: connect 10 s, read 20 s, whole request 45 s. Bodies are read through a size cap
(search 6 MiB, rulings 512 KiB, picture 3 MiB) and parsed or decoded (`jpeg-decoder`) on a worker
thread, never on the UI thread. A search without matches is Scryfall's 404 and shown as "No card
matches". Errors are worded for the user: no connection (with Turn on Wi-Fi when it is off),
timeout, 429, server errors, TLS, and the clock not set (before 2024 no request is made).

## Files

`$ROSIE_APP_DATA` (`/mnt/ext1/eros/app-data/eros.mtg/`): `game.json` (the game on the table),
`recent.json` (recently opened cards), `img/<card id>-<side>.jpg` (their pictures). All written
through a temporary file; a missing or unreadable file is ignored.

## Screenshots

From the simulator (`MTG_DEMO=<scene>`, scripts in `sim/`):

![life, four players](../../docs/screenshots/mtg-life.png)
![life, three players](../../docs/screenshots/mtg-life3.png)
![life, two players](../../docs/screenshots/mtg-life2.png)
![player sheet](../../docs/screenshots/mtg-player.png)
![new game](../../docs/screenshots/mtg-setup.png)
![d6](../../docs/screenshots/mtg-d6.png)
![2d6](../../docs/screenshots/mtg-2d6.png)
![d20](../../docs/screenshots/mtg-d20.png)
![coin](../../docs/screenshots/mtg-coin.png)
![first player](../../docs/screenshots/mtg-first.png)
![typing](../../docs/screenshots/mtg-typing.png)
![results](../../docs/screenshots/mtg-results.png)
![recent](../../docs/screenshots/mtg-recent.png)
![card](../../docs/screenshots/mtg-card.png)
![double-faced card](../../docs/screenshots/mtg-faces.png)
![planeswalker](../../docs/screenshots/mtg-walker.png)
![symbols in rules text](../../docs/screenshots/mtg-symbols.png)
![image (a drawn stand-in, not a real card)](../../docs/screenshots/mtg-image.png)
![rulings](../../docs/screenshots/mtg-rulings.png)
![info](../../docs/screenshots/mtg-info.png)
![no match](../../docs/screenshots/mtg-nomatch.png)
![offline](../../docs/screenshots/mtg-offline.png)

Regenerate one:

```
ROSIE_PLATFORM=sim ROSIE_APP_DATA=$(mktemp -d) ROSIE_SIM_ROOT=$(mktemp -d) MTG_DEMO=life \
  ROSIE_SIM_SCRIPT=apps/mtg/sim/life.txt ROSIE_SIM_OUT=out.png cargo run -p rosie-mtg
```

Demo scenes read `tests/fixtures` and never use the network. Without `MTG_DEMO` the sim uses the
real network.

## Tests

`cargo test -p rosie-mtg`: the game rules (life below zero, commander damage moving life, ranges,
save and load), dice ranges, Scryfall parsing (faces, nulls, a broken card in a list, ordering,
addresses), the worker with an injected transport (404 as no match, offline, rulings, picture
decode and its cache), and headless UI runs with scripted touches (`tests/ui.rs`: taps on both
sides of the table, long press, the player sheet, undo, saving, new game, search to card to
rulings and image, every scene).

## Status

Sim only; not yet run on the device. **The fixtures in `tests/fixtures` are written by hand** in
Scryfall's documented format (the machine this was built on could not reach Scryfall), and
`card.jpg` is a drawn stand-in: the app has not yet made a request to the real API. The sample
rulings are test text, not Scryfall's.

## Modules

`game` (the table), `dice`, `scryfall` (addresses, card model, parsing), `net` (transport,
worker thread, picture cache), `ui` (state and messages; `views` the screens; `widgets` the
player panel, dice and mana symbols drawn by hand; `demo` scenes).
