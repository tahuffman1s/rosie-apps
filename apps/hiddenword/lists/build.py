#!/usr/bin/env python3
"""Builds the word lists of Hidden Word from SCOWL, as packed in the npm package
wordlist-english 1.2.1 (JSON files, one per dialect and frequency class).

    npm pack wordlist-english@1.2.1 && tar -xzf wordlist-english-1.2.1.tgz
    python3 apps/hiddenword/lists/build.py package/ apps/hiddenword/lists/

answers-N.txt: words to find. Dialect-neutral words of the frequency classes 10 to 35 (so
neither "color" nor "colour"), without plain inflections of a shorter word (plurals and verb
forms in -s, -es, -ed, -d) and without the words in exclude.txt.
words-N.txt: words accepted as a guess. Every dialect, classes 10 to 70.
Both: lowercase a-z only, sorted, one word per line (the app searches them as fixed-width
records).
"""
import glob
import json
import os
import re
import sys

LENGTHS = (4, 5, 6, 7)
ANSWER_CLASSES = (10, 20, 35)
GUESS_CLASSES = (10, 20, 35, 40, 50, 55, 60, 70)


def load(src, dialect, classes):
    words = set()
    for c in classes:
        for f in glob.glob(os.path.join(src, f"{dialect}-words-{c}.json")):
            with open(f, encoding="utf-8") as fh:
                words |= {w for w in json.load(fh) if re.fullmatch("[a-z]+", w)}
    return words


def inflected(word, known):
    """Whether `word` is a plain -s, -es, -ed or -d form of a word in `known`."""
    stems = []
    if word.endswith("ies") or word.endswith("ied"):
        stems.append(word[:-3] + "y")
    if word.endswith("es") or word.endswith("ed"):
        stems += [word[:-2], word[:-1]]
        if len(word) > 4 and word[-3] == word[-4]:
            stems.append(word[:-3])  # "hopped"
    if word.endswith("s") and not word.endswith("ss"):
        stems.append(word[:-1])
    return any(len(s) >= 2 and s in known for s in stems)


def main():
    src, out = sys.argv[1], sys.argv[2]
    here = os.path.dirname(os.path.abspath(__file__))
    with open(os.path.join(here, "exclude.txt"), encoding="utf-8") as fh:
        exclude = {line.strip() for line in fh if line.strip() and not line.startswith("#")}
    common = load(src, "english", ANSWER_CLASSES)
    guesses = set()
    for dialect in ("english", "american", "australian", "british", "canadian"):
        guesses |= load(src, dialect, GUESS_CLASSES)
    for n in LENGTHS:
        answers = sorted(w for w in common if len(w) == n and w not in exclude and not inflected(w, guesses))
        accepted = sorted(w for w in guesses if len(w) == n)
        assert set(answers) <= set(accepted)
        for name, words in ((f"answers-{n}.txt", answers), (f"words-{n}.txt", accepted)):
            with open(os.path.join(out, name), "w", encoding="ascii", newline="\n") as fh:
                fh.write("".join(w + "\n" for w in words))
        print(n, len(answers), "answers,", len(accepted), "accepted")


if __name__ == "__main__":
    main()
