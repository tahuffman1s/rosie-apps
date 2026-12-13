# Hidden Word

A word-guessing game drawn for e-ink: find the hidden word in six guesses. App id
`eros.hiddenword`, permission `books-read` (only to read installed dictionaries). No network, no
account: everything is on the reader.

## Using it

The start screen has the word of the day, practice, the practice word length, hard mode,
statistics and the rules. Back goes back (and leaves from the start screen); Home leaves.

- **Word of the day**: one word of 5 letters per day, the same on every reader with the same
  version of the app. It is picked from the date alone, so nothing is fetched. The row says how
  today's word stands (in progress, solved in N guesses, not found). A round left unfinished
  can be finished until midnight; the next day has its own word. If the device's clock was
  never set, there is no word of the day until it is; practice still works.
- **Practice**: a random word of 4, 5, 6 or 7 letters, as often as you like. A round in
  progress is kept and offered again; "Next word" under a finished round starts another.
- **Guessing**: type with Rosie's keyboard (or a USB keyboard) and press Guess (Enter). A guess
  must be a word of the list and have the full length; otherwise the line above the board says
  why and nothing is used up.
- **Marks**: the panel has no colours, so the marks are tones. A black tile is a letter in its
  place, a grey tile a letter of the word in another place, a white tile with a pale letter is
  not in the word. A letter is marked as often as the word has it. Under the board the alphabet
  is laid out like the keyboard, each letter with the best mark it has had; letters ruled out
  lose their box and fade.
- **Hard mode**: a letter you have found must be used in every guess that follows, a black
  one in its place. A guess that does not is refused with the reason.
- **When a round ends**: the word, the number of guesses, for the word of the day the days in
  a row, and what the word means if WordNet or GCIDE is installed (with the Dictionaries app;
  read from `<books>/dictionaries`, the first 420 characters of the article).
- **Statistics**: rounds played, share won, current and best streak, and how many guesses the
  won rounds took, kept apart for the word of the day and for practice. The streak of the
  word of the day counts days in a row; a day without it ends the streak.

## Words

Two lists per word length, compiled into the app (about 340 KiB together):

| Letters | Can be the hidden word | Accepted as a guess |
|---|---|---|
| 4 | 1,453 | 3,204 |
| 5 | 2,006 | 6,510 |
| 6 | 2,946 | 10,908 |
| 7 | 3,725 | 15,602 |

Both come from [SCOWL](http://wordlist.aspell.net/) (Spell Checker Oriented Word Lists, Kevin
Atkinson; free to use, copy, modify and distribute, see `lists/COPYRIGHT`), taken from the npm
package `wordlist-english` 1.2.1. Hidden words are common words that every dialect of English
spells the same way (SCOWL sizes 10 to 35, so neither "color" nor "colour"), without plain
plurals and verb forms of a shorter word and without the vulgar or grim words in
`lists/exclude.txt`. Guesses are taken from all dialects and sizes up to 70. To rebuild the
lists:

```
npm pack wordlist-english@1.2.1 && tar -xzf wordlist-english-1.2.1.tgz
python3 apps/hiddenword/lists/build.py package/ apps/hiddenword/lists/
```

The word of the day is `daily(day)` in `src/words.rs`: the list of 5-letter hidden words is
gone through in a fixed shuffled order, one word per day counted from 1970-01-01 in local time,
so no word comes back before all the others have had their day (about five and a half years).
A release that changes the list changes the words of the days after it.

## Files

`$ROSIE_APP_DATA` (`/mnt/ext1/eros/app-data/eros.hiddenword/`): `state.json` with the two
rounds in progress, the settings and the statistics, written through a temporary file after
every guess. A missing or unreadable file is a fresh start; a round in it that cannot be played
(an unknown word, a wrong length) is dropped.

## Screenshots

From the simulator (`HIDDENWORD_DEMO=<scene>`, scripts in `sim/`).

![home](../../docs/screenshots/hiddenword-home.png)
![home-played](../../docs/screenshots/hiddenword-home-played.png)
![play](../../docs/screenshots/hiddenword-play.png)
![typing](../../docs/screenshots/hiddenword-typing.png)
![unknown](../../docs/screenshots/hiddenword-unknown.png)
![hard](../../docs/screenshots/hiddenword-hard.png)
![six](../../docs/screenshots/hiddenword-six.png)
![won](../../docs/screenshots/hiddenword-won.png)
![meaning](../../docs/screenshots/hiddenword-meaning.png)
![lost](../../docs/screenshots/hiddenword-lost.png)
![stats](../../docs/screenshots/hiddenword-stats.png)
![stats-empty](../../docs/screenshots/hiddenword-stats-empty.png)
![help](../../docs/screenshots/hiddenword-help.png)
![noclock](../../docs/screenshots/hiddenword-noclock.png)

Regenerate one:

```
ROSIE_PLATFORM=sim ROSIE_APP_DATA=$(mktemp -d) ROSIE_SIM_ROOT=$(mktemp -d) ROSIE_BOOKS=$(mktemp -d) \
  HIDDENWORD_DEMO=play ROSIE_SIM_SCRIPT=apps/hiddenword/sim/play.txt ROSIE_SIM_OUT=out.png \
  cargo run -p rosie-hiddenword
```

Scenes use fixed words and a fixed day (2026-12-12). The `meaning` scene writes a one-word
dictionary named like WordNet under `$ROSIE_BOOKS/dictionaries`, so give it a scratch folder.

## Tests

`cargo test -p rosie-hiddenword`: the lists (sorted, fixed width, every hidden word accepted),
the word of the day (fixed, no repeat within a pass), marking with repeated letters, winning
and losing, hard mode, statistics and streaks, saving and a broken file, and headless UI runs
with scripted touches and keys (`tests/ui.rs`: the word of the day found on the on-screen
keyboard, a practice round typed and lost, the next word, length and hard mode, no clock, the
meaning from a dictionary, every scene).

## Status

Sim only; not yet run on the device. The meaning was read from a dictionary written by the
tests in StarDict's format, not from an installed WordNet or GCIDE.

## Modules

`words` (the lists, the word of the day, random words), `game` (a round and its marks), `store`
(what is saved, statistics), `define` (meanings from installed dictionaries), `ui` (state and
messages; `views` the screens; `widgets` the board, the letters and the bars drawn by hand;
`demo` scenes).
