# MTG

A Magic: The Gathering companion drawn for e-ink: a life counter for two to four players, dice
and a coin, and card lookup on Scryfall. App id `eros.mtg`, permissions `wifi`, `network` (only
the card lookup uses the network). No account, no tracking.

## Using it

Three tabs at the bottom: Life, Dice, Cards. Back goes back (and leaves from the first screen);
Home leaves.

### Life

- One panel per player. The table is drawn sideways (landscape) for the device lying on its
  long side, its top at the screen's left edge; New game has a switch for upright. The far
  side of the table is drawn upside down for the players sitting across (another switch).
- Tap the left half of a panel to take 1 life, the right half to give 1 (the − and + show the
  sides). Hold for 5. Life goes below zero.
- The strip under the life total shows poison, the most commander damage from one opponent, and
  commander tax. Tap it for the player's sheet: life in steps of 1, 5 and 10, poison, commander
  casts (tax is 2 per cast), and commander damage from each opponent. Commander damage is
  damage, so it takes the life with it (and gives it back when you correct it).
- A player at 0 life or less, 10 poison, or 21 damage from one commander is greyed with the reason.
  Nothing is locked: keep counting if the table rules otherwise.
- A change shows beside the total for a few seconds ("−7"), so several taps read as one
  amount. Log (between the two sides) lists everything that happened in the game, newest
  first; quick taps on one counter are one line.
- Undo (between the two sides) takes back the last change, up to 100 of them, also a new game.
- New game: 2, 3 or 4 players, starting life 20, 25, 30 or 40.
- The game is saved as you play (`game.json`), so sleep, leaving the app or a restart lose nothing.

### Dice

d6, 2d6, d20 and a coin flip on one tap each. "Roll several" picks 1 to 10 dice and rolls
that many d4, d6, d8, d10, d12 or d20, drawn as dice (pips for d6, the die's outline with its
number for the others) with their sum. "Who goes first?" picks among the players of the
current game. The last result is drawn large with a roll count (so the same result twice is
visibly a new roll); earlier results are listed under it. Random numbers are xorshift64*
seeded from `/dev/urandom`, without modulo bias.

### Cards

- Type a card name, or part of one (on-screen or USB keyboard; Enter searches). Scryfall's search
  syntax works too: `t:dragon c:r`, `o:"draw a card"`. Exact name matches are listed first,
  then names that start with what you typed. The first 175 matches are listed.
- A card has four parts. **Card** is laid out like a card: a name band with the mana cost,
  the card's picture (tap to enlarge) beside the set, rarity, artist, price and tags for the
  formats it is legal in, then type, power/toughness or loyalty and the rules text, for every
  face of double-faced and split cards. Under it, "What the keywords mean" explains every
  keyword on the card. **Picture** is the card image in 16 greys (Turn over for the back of a
  double-faced card; tap to go back). **Rulings** has date, source and text. **Legality &
  price** lists every format, prices, set, artist, EDHREC rank and Reserved List.
- Mana and tap symbols are the real ones (Scryfall's symbol pictures, fetched once and kept),
  in costs, in lists and inside the rules text. Until a symbol has arrived, its letter in a
  circle stands in.
- The last 20 cards you opened are listed under Recent and can be read without a connection;
  their pictures are kept too (60 pictures at most, oldest removed first).
- Lists turn pages with the pager, the page keys or a swipe left/right.

### Collection

- Keeps the cards you own on the reader, imported from [ManaBox](https://manabox.app).
- In ManaBox: open your collection (or a binder or list), choose Export, and save it as CSV.
  Send the file to the reader with the LocalSend app or copy it over USB, into any folder.
- **Import from ManaBox** looks through the reader's storage for ManaBox exports (three folders
  deep, hidden folders skipped) and lists them newest first; tap one to import. Importing
  replaces the collection, so a fresh export brings it up to date.
- The list shows name, set, collector number, rarity, foil and how many you own, sorted by
  name. The field on top filters by name or set as you type.
- Tap a card to open its full page (fetched from Scryfall by the exact printing; needs Wi-Fi
  unless it is among the recent cards).
- Any card page, from search or the collection, shows **You own N** when it is in your
  collection (all printings counted).

### Keywords

- About 90 keywords, each explained in a sentence or two; built in, so it works without Wi-Fi.
- Type in the field on top to search: keywords whose name starts with what you typed come
  first, then names that contain it, then keywords whose explanation mentions it.
- "Keywords" on a card page opens this tab showing only that card's keywords; "Show all" or
  typing in the search field brings back the full list. Back returns to the card.

## Data source and terms

[Scryfall](https://scryfall.com/docs/api): `GET api.scryfall.com/cards/search` and
`/cards/:id/rulings` over HTTPS, pictures from the addresses in the card object
(`cards.scryfall.io`, the `large` JPEG, 672x936), symbols from `svgs.scryfall.io/card-symbols/`. As Scryfall asks: a `User-Agent`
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
`recent.json` (recently opened cards), `img/<card id>-<side>.jpg` (their pictures), `sym/<symbol>.svg`
(mana symbols), `collection.json` (the imported collection). All written
through a temporary file; a missing or unreadable file is ignored.

## Screenshots

From the simulator (`MTG_DEMO=<scene>`, scripts in `sim/`). The card screens are real answers
from Scryfall (`MTG_DEMO=live:<query>`).

![life](../../docs/screenshots/mtg-life.png)
![collection](../../docs/screenshots/mtg-collection.png)
![filter](../../docs/screenshots/mtg-filter.png)
![import](../../docs/screenshots/mtg-import.png)
![life3](../../docs/screenshots/mtg-life3.png)
![life2](../../docs/screenshots/mtg-life2.png)
![portrait](../../docs/screenshots/mtg-portrait.png)
![player](../../docs/screenshots/mtg-player.png)
![log](../../docs/screenshots/mtg-log.png)
![setup](../../docs/screenshots/mtg-setup.png)
![d6](../../docs/screenshots/mtg-d6.png)
![2d6](../../docs/screenshots/mtg-2d6.png)
![d20](../../docs/screenshots/mtg-d20.png)
![4d8](../../docs/screenshots/mtg-4d8.png)
![10d6](../../docs/screenshots/mtg-10d6.png)
![3d12](../../docs/screenshots/mtg-3d12.png)
![coin](../../docs/screenshots/mtg-coin.png)
![first](../../docs/screenshots/mtg-first.png)
![typing](../../docs/screenshots/mtg-typing.png)
![results](../../docs/screenshots/mtg-results.png)
![recent](../../docs/screenshots/mtg-recent.png)
![card](../../docs/screenshots/mtg-card.png)
![faces](../../docs/screenshots/mtg-faces.png)
![walker](../../docs/screenshots/mtg-walker.png)
![symbols](../../docs/screenshots/mtg-symbols.png)
![image](../../docs/screenshots/mtg-image.png)
![rulings](../../docs/screenshots/mtg-rulings.png)
![info](../../docs/screenshots/mtg-info.png)
![glossary](../../docs/screenshots/mtg-glossary.png)
![glossary-search](../../docs/screenshots/mtg-glossary-search.png)
![glossary-card](../../docs/screenshots/mtg-glossary-card.png)
![nomatch](../../docs/screenshots/mtg-nomatch.png)
![offline](../../docs/screenshots/mtg-offline.png)

Regenerate one:

```
ROSIE_PLATFORM=sim ROSIE_APP_DATA=$(mktemp -d) ROSIE_SIM_ROOT=$(mktemp -d) MTG_DEMO=life \
  ROSIE_SIM_SCRIPT=apps/mtg/sim/life.txt ROSIE_SIM_OUT=out.png cargo run -p rosie-mtg
```

Scenes without `live:` read `tests/fixtures` and never use the network. `live:<query>` scenes
search the real Scryfall through the `curl` program (for development machines behind a proxy);
`cargo run -p rosie-mtg --example fetch -- [--curl] "<query>"` does a search, rulings and picture
on the command line. Without `MTG_DEMO` the sim uses the app's own client.

## Tests

`cargo test -p rosie-mtg`: the game rules (life below zero, commander damage moving life, ranges,
save and load), dice ranges, Scryfall parsing (faces, nulls, a broken card in a list, ordering,
addresses), the worker with an injected transport (404 as no match, offline, rulings, picture
decode and its cache), and headless UI runs with scripted touches (`tests/ui.rs`: taps on both
sides of the table, long press, the player sheet, undo, saving, new game, search to card to
rulings and image, every scene).

## Status

Sim only; not yet run on the device. Searching, card parsing, rulings, pictures and symbols were
run against the real Scryfall (2026-12-12) through `curl`; the app's own HTTPS client (the same
ureq and rustls setup as the Weather app) could not be run from the build machine, which sits
behind a proxy. The fixtures in `tests/fixtures` are written by hand in Scryfall's format, and
`card.jpg` there is a drawn stand-in used only by tests. `manabox.csv` is written by hand to
ManaBox's export columns; no export from a real ManaBox account has been imported yet.

## On the device

- When the life table comes on screen or its seats change (another tab, a player's sheet, New
  game, Undo across a new game), the screen is refreshed in full, so nothing of the picture
  before it is left on the panel.
- A touch on the table inverts only the small square around the minus or plus sign, not half a
  panel: large quick inversions over the big digits were more than the panel kept up with.
- The app's output, including the message of a crash, is in
  `/mnt/ext1/eros/app-data/eros.mtg/log.txt`.

## Modules

`game` (the table and its log), `dice`, `collection` (ManaBox CSV import, filter), `glossary` (keywords), `scryfall` (addresses, card model, parsing), `net` (transport,
worker thread, picture cache), `ui` (state and messages; `views` the screens; `widgets` the
player panel, dice and mana symbols drawn by hand; `demo` scenes).
