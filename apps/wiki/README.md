# Wiki

Wikipedia without a connection. The app downloads an edition of Wikipedia (or Wiktionary,
Wikivoyage, Wikibooks, Wikiquote, Wikisource, Wikiversity, Wikinews) from Kiwix once over
Wi-Fi and then reads it anywhere: search by title, follow links, turn pages. App id
`eros.wiki`, permissions `wifi`, `network`, `books-write`. No account, no tracking: the app
talks only to Kiwix, and only when you open the list of editions or download one.

Articles are not shown as web pages. The app reads each article's HTML and sets it itself in
Rosie's own type (Literata or Inter), in pages that fit the screen, in the greys of the panel:
headings, paragraphs, lists, quotes, tables, pictures with their captions, formulas.

## Using it

Two tabs at the bottom: Read and Library. Back goes back (and leaves from the first screen);
Home leaves. Lists and articles turn pages with the page keys or a swipe.

### Getting a wiki

**Get a wiki** (on the first screen while there is none, and in the Library) asks Kiwix what
there is.

- Pick the **language** (those with the most editions first; languages in a writing the
  reader has no font for are left out) and the **kind of wiki**.
- The list shows every edition that fits the reader, smallest first, with what it holds:
  *Introductions only* (the first section of each article), *Without pictures*, *With
  pictures*, its size and its date. Besides the whole Wikipedia there are selections: a
  best-of, medicine, physics, chemistry, history, single subjects.
- Storage formatted as FAT32 (the reader's own, and most cards) holds at most 4 GB in one
  file, so larger editions (the whole English Wikipedia is over 50 GB) are left out; the
  list says how many. What does fit in English: the selections, and whole Wikipedias of
  smaller languages. A card formatted as exFAT has no such limit, and with downloads saved
  to it the larger editions are listed too. The app reads the format from the card itself;
  **Save downloads to** shows it for each storage, and the list says why editions are left
  out. A FAT32 card has to be formatted as exFAT on a computer to hold them.
- An edition's page has its facts and **Download**. The download goes on while you read
  and shows in the Library; **Stop** keeps what there is and **Go on** takes it up from
  there, also after the reader was switched off. A connection that drops is taken up again
  by itself. The file is checked against Kiwix's checksum before it is used; a damaged one
  is thrown away.
- Not enough room is said before anything is fetched.

### Where downloads are saved

Downloads go to the `wiki` folder of the reader's books unless you choose otherwise. **Save
downloads to** (in the Library and above the list of editions) shows the reader's storage and,
when one is in, the SD card (or a USB drive), each with its free space. Tap one to see its
folders; go into any folder and **Save here**, or **Make a "wiki" folder here** to give the
wikis a folder of their own.

- The Library lists the wikis of the folder you chose, of the reader's own `wiki` folder and
  of the `wiki` folder of every storage, so changing the folder hides none of them.
- With the card out, downloads go to the reader until it is back; the choice is kept.
- The folder cannot be changed while a download runs; an unfinished one is given up when it
  changes.

ZIM files you copy into one of those folders yourself (over USB, or with the Files app) are
found too.

### Reading

- **Search articles** finds titles from their first letters as you type, however they are
  capitalised; Enter opens the first. Search is by title only (see Limits).
- **Main page** opens the edition's own start page; **Random article** any article.
- **Read lately** lists the articles you opened, newest first.
- In an article: tap the right two thirds of the page to turn it forward, the left third to
  turn back. Underlined words are links: tap one to go there, Back returns to the article and
  the page you came from. A link to an article the edition does not have says so.
- The header has search, the article's **contents** (its sections, tap to jump) and **text**:
  four sizes, serif or sans.
- Long articles are set while you read: the page count appears when the whole article is set.

### Library

The wikis on the reader, with the one being read ticked. Tap one to read it; hold it for its
details (articles, date, size, file) and **Delete** (asked first).

## Screens

![home](../../docs/screenshots/wiki-home.png)
![search](../../docs/screenshots/wiki-search.png)
![article](../../docs/screenshots/wiki-article.png)
![article-2](../../docs/screenshots/wiki-article-2.png)
![table](../../docs/screenshots/wiki-table.png)
![contents](../../docs/screenshots/wiki-contents.png)
![text](../../docs/screenshots/wiki-text.png)
![library](../../docs/screenshots/wiki-library.png)
![places](../../docs/screenshots/wiki-places.png)
![folder](../../docs/screenshots/wiki-folder.png)
![catalog](../../docs/screenshots/wiki-catalog.png)
![edition](../../docs/screenshots/wiki-edition.png)
![downloading](../../docs/screenshots/wiki-downloading.png)
![paused](../../docs/screenshots/wiki-paused.png)
![languages](../../docs/screenshots/wiki-languages.png)
![offline](../../docs/screenshots/wiki-offline.png)

## How it works

- `zim`: a reader for the ZIM format (versions 5 and 6, old and new namespaces, clusters
  stored, xz- or zstd-compressed, the title index and the list of front articles), written
  for this app and checked entry by entry against libzim on real files. It reads only what
  a page needs: an article is one seek and one cluster.
- `html`: turns an article's HTML into blocks (heading, paragraph, list item, quote, table,
  figure, note) and drops what is furniture on paper: navigation boxes, edit links,
  reference marks, hidden elements.
- `ui/page`: sets the blocks in type: line breaking, bold and italic runs, super- and
  subscript, links, tables with column sizing and row spans (a table too wide for the
  screen is listed row by row), pictures scaled and turned into greys, pages.
- `catalog`, `net`, `worker`: Kiwix's OPDS list, HTTPS (rustls, certificates verified), and
  the download on a background thread with resume and checksum. Files come from the mirror
  Kiwix's load balancer picks, with Kiwix's own mirror as the fallback.
- `zimw`: writes small ZIM files, for the tests and the demo scenes only.

## Limits

- Search is by the beginning of a title. The full-text index inside ZIM files is a Xapian
  database, which the app does not read.
- References and footnotes are left out, as are navigation boxes, audio, video and maps.
- Formulas are shown as their pictures where the edition has them, else as their TeX source.
- The reader has fonts for Latin, Greek and Cyrillic writing. Words in other writings inside
  an article show as boxes.
- One file can be at most 4 GB on FAT32 storage. Files larger than that (on an exFAT card)
  have not been tried on the device.
- One download at a time.

## Development

```sh
cargo test -p rosie-wiki
# A scene in the simulator (scenes are listed in src/ui/demo.rs):
ROSIE_PLATFORM=sim ROSIE_SIM_SCRIPT=apps/wiki/sim/article.txt ROSIE_SIM_OUT=out.png cargo run -p rosie-wiki
# Against the real servers: list a language and download its smallest edition.
cargo run --release -p rosie-wiki --example fetch -- eng wikipedia /tmp/wiki
# Look into a ZIM file, or see an article as blocks or as a page:
cargo run --release -p rosie-wiki --example zimdump -- file.zim
cargo run --release -p rosie-wiki --example wikitext -- file.zim Article_path
cargo run --release -p rosie-wiki --example wikipage -- file.zim Article_path out.png 0
```

The demo scenes and the tests use a small made-up wiki (written by `zimw`) and a trimmed copy
of Kiwix's list; no test needs the network.

The text of Wikipedia is licensed CC BY-SA; each edition carries its own licence line, which
the app shows at the end of every article.
