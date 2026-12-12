# OPDS

A browser for OPDS catalogs, the format libraries, bookshops and book servers use to list their
books for reading apps. Add a catalog by its address, browse and search it, and download books
straight into the library. App id `eros.opds`, permissions `wifi`, `network`, `books-write`.
No account of its own, no tracking: the app talks only to the catalogs you add.

## Using it

Two tabs at the bottom: Catalogs and Downloads. Back goes back (and leaves from the first
screen); Home leaves. Lists turn pages with the page keys or a swipe.

### Catalogs

- **Add a catalog** opens a form: the address, and a user name and password if the catalog
  asks for them. `example.org/opds` is enough: without `http://` or `https://` the app tries
  the secure address first and the plain one second (most servers at home have no
  certificate). `opds://` addresses work too. The app fetches the address and adds the catalog
  under the name it gives itself; an address that is a web page and not a catalog is refused
  with a hint.
- Under the form is a short list of public catalogs to add with one tap (Project Gutenberg,
  Standard Ebooks, Wolne Lektury, Ebooks libres et gratuits, Gallica, unglue.it).
- Works with what speaks OPDS: Calibre's content server (`<address>:8080/opds`), calibre-web,
  Kavita, Komga, COPS, and the public catalogs above.
- Tap a catalog to browse it. Hold it for its details: open, change the address or login,
  remove (asked first; downloaded books stay).
- Up to 60 catalogs.

### Browsing

- A catalog is shelves inside shelves. A row with an arrow is a shelf; a row with a format
  (EPUB, PDF) is a book; a tick marks a book already downloaded. Back climbs out one shelf at
  a time and comes back to the page of the list you were on.
- A long shelf comes in parts: **More…** at its end fetches the next part and adds it to the
  list.
- When the catalog can be searched, a search field is above the list. Results are a shelf like
  any other.
- A shelf that needs a login says so and offers to change it.

### A book

The cover (when the catalog has one), title, authors, year, language, publisher, the
description, subjects, and links the catalog gives to related shelves ("More by this author").

- One button per file the reader opens: EPUB first, then FB2, MOBI, AZW3, PDF, DjVu, CBZ, CBR,
  DOCX, ODT, RTF, text. Formats the reader does not open are not offered.
- A download shows how far it is and can be stopped. Leaving the page stops it.
- A downloaded file's button becomes **Read**, which hands the book to Rosie's reader.
- Books only for sale or to borrow (DRM) are shown with a note: that cannot be done from the
  reader.

### Downloads

Books are saved as `OPDS/<Title> - <Author>.<format>` under the books folder, so they are in
Rosie's library like any other book. The Downloads tab lists them, newest first: tap to read,
hold to delete (asked first). A file deleted elsewhere drops off the list. A name already taken
gets " (2)".

## How it works

- **Formats read:** OPDS 1.x (Atom, also not quite well-formed), OPDS 2.0 (JSON: navigation,
  publications, groups), single-entry documents, and plain Atom feeds with enclosures. Links are
  resolved against the address the document came from (after redirects) and `xml:base`.
- **Search:** an OpenSearch description is fetched and its catalog template used; templates
  given directly in the feed (`{searchTerms}`) and OPDS 2.0 templates (`{?query}`) work without
  that step.
- **Login:** HTTP Basic. The user name and password are sent only to the catalog's own host
  and port, never to another host a cover or a book file lives on, and never from an `https`
  catalog to an `http` address. They are kept as typed in the app's data folder
  (`sources.json`). Over `http://` they travel unprotected, which the form says when it applies.
- **Network:** ureq with rustls (certificates verified, gzip), 10 s to connect, at most 5
  redirects. Catalog documents up to 8 MB, covers up to 6 MB, books up to 2 GB. A book is
  written to a hidden `.part` file and renamed when complete, so a broken download leaves
  nothing in the library. A web page that arrives instead of a book (a login page) is refused.
- **Covers:** JPEG and PNG, decoded off the UI thread and scaled to 420 px wide. Fetched for
  the book page only, not for lists.
- Everything from the network runs on worker threads; the screen never waits.

Data in `/mnt/ext1/eros/app-data/eros.opds/`: `sources.json` (the catalogs), `downloads.json`
(the downloaded books), `log.txt`.

## Screenshots

Demo scenes on made-up data (`OPDS_DEMO=<scene>`, scripts in `sim/`):

![home](../../docs/screenshots/opds-home.png)
![add](../../docs/screenshots/opds-add.png)
![add-kb](../../docs/screenshots/opds-add-kb.png)
![browse](../../docs/screenshots/opds-browse.png)
![books](../../docs/screenshots/opds-books.png)
![book](../../docs/screenshots/opds-book.png)
![downloading](../../docs/screenshots/opds-downloading.png)
![book-saved](../../docs/screenshots/opds-book-saved.png)
![search](../../docs/screenshots/opds-search.png)
![results](../../docs/screenshots/opds-results.png)
![downloads](../../docs/screenshots/opds-downloads.png)
![source](../../docs/screenshots/opds-source.png)
![login](../../docs/screenshots/opds-login.png)
![locked](../../docs/screenshots/opds-locked.png)

Others: `empty`, `add-error`, `add-login`, `remove`, `delete`, `offline`, `noresults`.

Regenerate one:

```
ROSIE_PLATFORM=sim ROSIE_APP_DATA=$(mktemp -d) ROSIE_SIM_ROOT=$(mktemp -d) OPDS_DEMO=book \
  ROSIE_SIM_SCRIPT=apps/opds/sim/book.txt ROSIE_SIM_OUT=out.png cargo run -p rosie-opds
```

Scenes read `tests/fixtures` and never use the network. `OPDS_DEMO=live:<address>` adds a real
catalog through the `curl` program (for development machines behind a proxy). Without
`OPDS_DEMO` the sim uses the app's own client.

## Tests

`cargo test -p rosie-opds`: OPDS 1.x and 2.0 parsing (shelves, books, formats by media type and
by address, books only for sale, web pages refused), search templates and OpenSearch
descriptions, URLs, character sets, the login's scope, the stores, the worker with an injected
transport (address fallback, login, search, covers, downloads that never overwrite and leave
nothing when they fail or are stopped), and headless UI runs with scripted touches
(`tests/ui.rs`: add a catalog from the keyboard, browse to a book, download and read it, More,
search, remove a catalog, delete a download, every scene).

## Status

Sim only; not yet run on the device, and **not yet run against a real catalog**: the machine it
was built on reaches neither a public catalog nor a local server. The fixtures in
`tests/fixtures` are written by hand to the OPDS 1.2 and OpenSearch specifications. The
addresses of the public catalogs in `src/directory.rs` are from memory and unchecked; one that
has moved shows the "not an OPDS catalog" or "could not reach" message and can be fixed there.

Not there yet: facets (a catalog's own sort and filter links), covers in lists, authentication
other than HTTP Basic (OAuth, the "Authentication for OPDS" document), borrowing.

## Modules

`opds` (feed model, Atom and JSON parsing, search templates), `xml`, `text` and `url` (shared
shape with the Feeds app), `net` (transport, Basic login and its scope), `worker` (jobs:
catalog, search, cover, download), `store` (catalogs, downloads, file names), `directory`
(public catalogs), `ui` (state and messages; `views` the screens; `demo` scenes and the
fixture transport).
