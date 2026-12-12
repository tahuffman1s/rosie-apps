# Feeds

A feed reader for e-ink: follow blogs and news sites, fetch their articles when you ask and read
them offline, a page at a time. RSS 0.9x/1.0/2.0, Atom and JSON Feed. App id `eros.feeds`,
permissions `wifi`, `network`, `books-write`. No account, no server in between, no tracking.

## Using it

- First start: "Add a feed". Type a site's address (`example.com` is enough) and tap Find; the
  feeds the site publishes are listed with their article counts. Tap one to subscribe. The
  articles the search already fetched are there at once.
- Or "Browse feeds by topic": the feed directory that comes with the app, about 190 well-known
  feeds under News, Technology, Science, Books and writing, Ideas and essays, History and
  culture, Business, Environment, Health, Sports, Games, Food and home, Comics and fun, and
  Free software. Tap a feed to add it: it is fetched from its own site there and then, and
  the row says Added. Typing words instead of an address ("space", "guardian") looks in the
  directory.
- Feeds screen: "All articles" and one row per feed with its unread count. Tap a feed for its
  articles, hold it for its details (address, last update, Refresh, Mark all read, Remove).
  One status line says how old the articles are, "Updating… 3 of 12", or why a refresh could
  not happen.
- Article list: newest first, `Unread | All`, Mark all read, Refresh. Tap to read; hold an
  article to mark it read or unread. The list does not reshuffle while you read from it.
- Article: text set in pages (no scrolling). Page keys, a swipe, or a tap on the right or left
  of the page turn it; past the last page comes the next article of the list.
  - **Full text** fetches the article's page and keeps its readable part, for feeds that carry
    only a summary.
  - **In reader** saves the article as an HTML file under `Feeds/<feed>/` in the library and
    opens it in Rosie's reader (dictionary, highlights, fonts).
  - **Keep unread** puts it back.
- Settings: refresh when opened (on by default, when the feeds are more than 30 minutes old),
  articles kept per feed (50, 100, 200), text size, serif or sans, OPML import and export.
- Back goes up a screen (exits from the feeds screen); Home exits.

## Finding feeds (the discoverer)

`src/discover.rs`, usable on its own: `cargo run -p rosie-feeds --example discover -- <address>`.
Given what was typed it does, in order:

1. Makes an address of it (`https://` is added; `feed:` links work; words that cannot be an
   address are refused without a request).
2. Fetches it. If the answer is a feed, that is the result.
3. Otherwise reads the page for the feeds it names: `<link rel="alternate">` with a feed type
   (resolved against `<base href>`), then links on the page that look like feeds
   (`/feed`, `rss.xml`, `.atom`, ...) on the same site.
4. Adds the known places of some sites that do not always say: YouTube channel
   (`/channel/<id>`) and playlist pages, Reddit subreddits and users, GitHub repositories
   (releases, commits, tags) and users, GitLab projects, Medium, Bluesky profiles, Hacker News,
   Substack, WordPress.com, Tumblr, Blogspot and fediverse profiles (`/@name`).
5. Fetches and parses each candidate (at most 8); only addresses that really are feeds are
   offered, with the title and article count from the feed itself.
6. If the page named nothing, tries the usual addresses (`/feed`, `/rss.xml`, `/atom.xml`,
   `/feed.xml`, `/index.xml`, ... next to the page and at the top of the site, at most 12).

It does not search the web by topic or name ("tech news"): that needs a search service, and
this app talks only to the sites you name. Words are looked up in the feed directory instead
(below). YouTube `@handle` pages are found only when the page itself names its feed.

## The feed directory

`directory.txt`, compiled into the app (`src/directory.rs`): `[Topic]` lines and
`Name | feed address | a few words` lines. Looking through it or searching it needs no
network and tells nobody anything; picking a feed fetches that feed from its publisher, as
adding it by address would. A feed is listed if its publisher offers it to everyone without
an account, and it reads well as text.

`cargo run -p rosie-feeds --example directory` fetches every address with the app's own code
and lists the ones that no longer answer with a feed (exit status 1 if any); run it after
changing the list. A new list ships with a new version of the app.

## Network

ureq 2 with rustls and the webpki root certificates, the same stack as Rosie's store; certificates
and host names are checked. Timeouts: connect 10 s, read 20 s, whole request 45 s; at most 5
redirects; gzip. Bodies are read through a size cap (feeds 4 MiB, pages 2 MiB) and parsed on
worker threads, three feeds at a time, never on the UI thread.

- Polite fetching: each feed is asked for with `If-None-Match` / `If-Modified-Since` from its
  last answer, so an unchanged feed costs one small request. Nothing is fetched in the
  background: only on start (if enabled and stale), on Refresh (at most once a minute per feed),
  and when you ask for a full text.
- Privacy: requests go from the device to the sites you subscribed to, as with a browser, with
  the User-Agent `rosie-feeds/<version> (+https://github.com/tahuffman1s/rosie-apps)`. No
  cookies are kept, images are not loaded, scripts are not run.
- States: Wi-Fi off (saved articles, "Turn on Wi-Fi" button, refresh once connected), waiting
  for Wi-Fi, not connected, clock not set (before 2024: no secure request is made and the
  screen says to set the date), HTTP errors, timeouts, TLS errors, "not a feed". A feed that
  fails keeps its saved articles and shows the reason in its row.

## Parsing

Hand-written and forgiving (`src/markup.rs`, `src/feed.rs`, `src/html.rs`): feeds in the wild are
often not well-formed XML. Handles CDATA, namespaces (`content:encoded`, `dc:`, `media:`),
`xml:base` and relative links, Atom `xhtml`/`html`/`text` content, RSS 1.0 (RDF), entities
including the Windows-1252 ones, UTF-8, UTF-16 and Latin-1/Windows-1252 encodings, and dates in
RFC 822 and RFC 3339 forms. Article HTML is reduced to headings, paragraphs, quotes, list items,
preformatted text and rules; images become "[Image: description]". Emphasis inside a paragraph
and links are not shown (the article's address is under the buttons).

Articles are identified by their id (guid), else their address, else title and date, so an
article that the feed edits is updated in place and one you have read does not come back.

## Limits

- 150 feeds; up to 500 articles read from one feed document; 50/100/200 kept per feed (unread
  ones are kept in preference to read ones); 256 KiB of text per article.
- Text only: no images, audio or video. Podcast feeds show their show notes.
- The bundled fonts cover Latin, Greek and Cyrillic. Other scripts (CJK, Arabic, ...) are not
  displayed properly and are slow to lay out.
- No feeds behind a login, no folders, no sync with other readers (OPML moves the list).

## Files

`$ROSIE_APP_DATA` (`/mnt/ext1/eros/app-data/eros.feeds/`):

- `settings.json`, `feeds.json` (subscriptions with their counts and validators).
- `feeds/<id>.json`: a feed's article list (titles, dates, read marks).
- `feeds/<id>.content.json`: the article texts, read only when an article is opened.

All written atomically; wrong-version, corrupt or oversized files are ignored. Start-up reads only
the two small files. OPML: import reads every `.opml` file in the top folder of the storage (or
the data folder); export writes `feeds.opml` there.

## Not done

- Refresh while the app is closed (the app model has no background hook).
- Tested in the simulator and against live sites from a development machine; not yet run on
  the device.
- The on-screen keyboard is Rosie's (Rosie 0.2.6 draws it over the app, as for every app); on
  an older Rosie and in the simulator the SDK's built-in one shows, as in the screenshots.

## Screenshots

From the simulator with made-up sites (`FEEDS_DEMO=<scene>`, scripts in `sim/`, fixtures in
`tests/fixtures/`):

![feeds](../../docs/screenshots/feeds-home.png)
![all articles](../../docs/screenshots/feeds-list.png)
![one feed](../../docs/screenshots/feeds-feed.png)
![article](../../docs/screenshots/feeds-article.png)
![second page](../../docs/screenshots/feeds-article-2.png)
![full text](../../docs/screenshots/feeds-fulltext.png)
![browse feeds](../../docs/screenshots/feeds-browse.png)
![a topic](../../docs/screenshots/feeds-topic.png)
![words look in the directory](../../docs/screenshots/feeds-words.png)
![add a feed](../../docs/screenshots/feeds-add.png)
![typing](../../docs/screenshots/feeds-add-kb.png)
![feeds found](../../docs/screenshots/feeds-found.png)
![none found](../../docs/screenshots/feeds-notfound.png)
![feed details](../../docs/screenshots/feeds-info.png)
![remove](../../docs/screenshots/feeds-confirm.png)
![settings](../../docs/screenshots/feeds-settings.png)
![offline](../../docs/screenshots/feeds-offline.png)
![clock not set](../../docs/screenshots/feeds-clock.png)
![error](../../docs/screenshots/feeds-error.png)
![first start](../../docs/screenshots/feeds-empty.png)

```
ROSIE_PLATFORM=sim ROSIE_APP_DATA=$(mktemp -d) ROSIE_SIM_ROOT=$(mktemp -d) ROSIE_BOOKS=$(mktemp -d) FEEDS_DEMO=found \
  ROSIE_SIM_SCRIPT=apps/feeds/sim/found.txt ROSIE_SIM_OUT=out.png cargo run -p rosie-feeds
```
