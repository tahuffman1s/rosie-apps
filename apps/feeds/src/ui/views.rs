//! Widget trees of the screens.

use rosie_app::rosie_ui::canvas::Canvas;
use rosie_app::rosie_ui::icons::Icon;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::Ctx as WCx;
use rosie_app::rosie_ui::widget::*;
use rosie_app::rosie_ui::Rect;
use rosie_app::{app_frame, Ctx};

use super::article::{PageView, Typo};
use super::{FeedsApp, Msg, Net, Phase, Scope, Screen};
use crate::date::fmt_age;
use crate::directory::Entry;
use crate::store::MAX_FEEDS;
use crate::url;

/// Height of a line of the article list: two title lines and a caption.
const ENTRY_H: u32 = 116;
const ENTRY_TITLE: TextStyle = TextStyle::new(Family::Sans, 11.5, 400, 1.25);
/// Left edge of an article line's text (the unread dot sits before it).
const ENTRY_X: i32 = MARGIN + 24;

const PRIVACY: &str =
    "The address you type is fetched from this device. Nothing is sent anywhere else.";
const BROWSE_NOTE: &str =
    "This list comes with the app. Adding a feed fetches it from its own site.";
const ABOUT: &str = "Feeds reads RSS, Atom and JSON feeds straight from the sites that publish them. \
There is no account and no server in between: the sites see this device\u{2019}s address, as with a browser. \
Articles and what you have read stay on the device.";

/// One line of the article list: an unread dot, the title on up to two lines, feed and age.
struct EntryRow {
    title: String,
    sub: String,
    read: bool,
    tap: Msg,
    long: Msg,
    /// Where the unread dot goes (set while drawing the title).
    dot: std::cell::Cell<i32>,
    r: Rect,
}

impl Widget<Msg> for EntryRow {
    fn measure(&mut self, _: &mut WCx, max_w: u32, _: u32) -> (u32, u32) {
        (max_w, ENTRY_H)
    }
    fn layout(&mut self, _: &mut WCx, r: Rect) {
        self.r = r;
    }
    fn draw(&self, cx: &mut WCx, c: &mut Canvas) {
        let r = self.r;
        let w = (r.w as i32 - ENTRY_X - MARGIN).max(40) as u32;
        let st = if self.read {
            ENTRY_TITLE.color(INK_2)
        } else {
            ENTRY_TITLE.weight(700)
        };
        let sub = CAPTION.color(INK_2);
        // One-line titles sit with their caption in the middle of the row.
        let (_, th) = cx.text.measure(&self.title, &st, Some(w), Some(2));
        let (_, sh) = cx.text.measure(&self.sub, &sub, Some(w), Some(1));
        let y = r.y + (r.h as i32 - (th + 6 + sh) as i32) / 2;
        self.dot.set(y + 14);
        cx.text.draw(
            c,
            &self.title,
            &st,
            Rect::new(r.x + ENTRY_X, y, w, th + 8),
            TextAlign::Left,
            Some(2),
        );
        cx.text.draw(
            c,
            &self.sub,
            &sub,
            Rect::new(r.x + ENTRY_X, y + th as i32 + 6, w, sh + 8),
            TextAlign::Left,
            Some(1),
        );
        if !self.read {
            c.fill_circle((r.x + MARGIN + 6) as f32, self.dot.get() as f32, 6.0, INK);
        }
        c.fill_rect(
            Rect::new(
                r.x + MARGIN,
                r.bottom() - 1,
                r.w.saturating_sub(2 * MARGIN as u32),
                1,
            ),
            LINE,
        );
    }
    fn rect(&self) -> Rect {
        self.r
    }
    fn tap(&self, x: i32, y: i32) -> Option<(Msg, Rect)> {
        self.r.contains(x, y).then(|| (self.tap.clone(), self.r))
    }
    fn long_press(&self, x: i32, y: i32) -> Option<Msg> {
        self.r.contains(x, y).then(|| self.long.clone())
    }
}

fn pad(el: El<Msg>) -> El<Msg> {
    padding(Insets::xy(MARGIN, 0), el).el()
}

/// A centred message with buttons under it.
fn message(lines: &[&str], buttons: Vec<El<Msg>>) -> El<Msg> {
    let mut col = column(vec![]).gap(L).padding(Insets::xy(MARGIN, L));
    for l in lines {
        col = col.push(label(l.to_string(), BODY).center().el());
    }
    for b in buttons {
        col = col.push(b);
    }
    col.el()
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

impl FeedsApp {
    // ---------------------------------------------------------------- feeds

    pub(super) fn home_view(&mut self, cx: &Ctx) -> El<Msg> {
        if self.subs.feeds.is_empty() {
            return self.empty_view(cx);
        }
        let (status, wifi_button) = self.home_status();
        let mut head = column(vec![])
            .gap(S)
            .padding(Insets::new(S, MARGIN, 0, MARGIN));
        head = head.push(
            row(vec![])
                .gap(S)
                .flex(1, secondary("Add feed", Msg::OpenAdd).icon(Icon::Plus).el())
                .flex(
                    1,
                    secondary("Refresh", Msg::Refresh)
                        .icon(Icon::Hero("arrow-path"))
                        .el(),
                )
                .flex(
                    1,
                    secondary("Settings", Msg::OpenSettings)
                        .icon(Icon::Hero("cog-6-tooth"))
                        .el(),
                )
                .el(),
        );
        head = head.push(label(status, BODY.weight(500)).center().lines(2).el());
        if wifi_button {
            head = head.push(
                primary("Turn on Wi-Fi", Msg::WifiOn)
                    .icon(Icon::Hero("wifi"))
                    .el(),
            );
        }
        let now = self.now();
        let off = self.utc_offset;
        let mut list =
            paged(self.home_page, Msg::PagePrev, Msg::PageNext).report(self.sink.clone());
        let unread = self.subs.unread();
        list = list.item(
            list_row("All articles")
                .subtitle(count(self.subs.feeds.len(), "feed", "feeds"))
                .leading(icon(Icon::Hero("newspaper")).el())
                .trailing(Trailing::Text(if unread == 0 {
                    String::new()
                } else {
                    unread.to_string()
                }))
                .title_style(BODY.weight(700))
                .on_tap(Msg::OpenAll)
                .el(),
        );
        let n = self.subs.feeds.len();
        for (i, f) in self.subs.feeds.iter().enumerate() {
            let sub = match (&f.error, f.last_ok) {
                (Some(e), _) => format!("Not updated: {e}"),
                (None, 0) => "Not fetched yet".into(),
                (None, t) => format!(
                    "{} \u{b7} updated {}",
                    url::host_of(if f.site_url.is_empty() {
                        &f.url
                    } else {
                        &f.site_url
                    }),
                    fmt_age(t, now, off)
                ),
            };
            let mut r = list_row(f.title.clone())
                .subtitle(sub)
                .leading(
                    icon(Icon::Hero(if f.error.is_some() {
                        "exclamation-triangle"
                    } else {
                        "rss"
                    }))
                    .el(),
                )
                .trailing(Trailing::Text(if f.unread == 0 {
                    String::new()
                } else {
                    f.unread.to_string()
                }))
                .title_style(if f.unread > 0 { BODY.weight(700) } else { BODY })
                .on_tap(Msg::OpenFeed(f.id))
                .on_long(Msg::FeedInfo(f.id));
            if i + 1 == n {
                r = r.no_divider();
            }
            list = list.item(r.el());
        }
        let col = column(vec![])
            .gap(S)
            .padding(Insets::new(0, 0, S, 0))
            .push(head.el())
            .flex(1, list.el())
            .push(pad(label(
                "Hold a feed for its details.",
                CAPTION.color(INK_2),
            )
            .center()
            .lines(1)
            .el()));
        app_frame(cx, "Feeds", Msg::Close, col.el())
    }

    fn empty_view(&mut self, cx: &Ctx) -> El<Msg> {
        let mut col = column(vec![])
            .gap(XL)
            .padding(Insets::xy(MARGIN, XXL))
            .push(row(vec![]).spacer().fixed(120, icon(Icon::Hero("rss")).size(120).el()).spacer().el())
            .push(label("No feeds yet", TITLE).center().el())
            .push(label("Follow blogs, news sites and podcasts\u{2019} show notes. Type a site\u{2019}s address and Feeds finds what it publishes, or pick from the feeds that come with the app.", BODY).center().el());
        if let Some(n) = &self.notice {
            col = col.push(label(n.clone(), BODY.weight(500)).center().el());
        }
        col = col
            .push(primary("Add a feed", Msg::OpenAdd).icon(Icon::Plus).el())
            .push(
                secondary("Browse feeds by topic", Msg::OpenBrowse)
                    .icon(Icon::Hero("rectangle-stack"))
                    .el(),
            )
            .push(
                secondary("Settings and import", Msg::OpenSettings)
                    .icon(Icon::Hero("cog-6-tooth"))
                    .el(),
            )
            .spacer();
        app_frame(cx, "Feeds", Msg::Close, col.el())
    }

    // ---------------------------------------------------------------- article list

    pub(super) fn entries_view(&mut self, cx: &Ctx) -> El<Msg> {
        let title = self.scope_title();
        let unread = self.scope_unread();
        let total = self.rows.borrow().len();
        let mut head = column(vec![])
            .gap(S)
            .padding(Insets::new(S, MARGIN, 0, MARGIN));
        head = head.push(
            segmented(
                vec!["Unread".into(), "All".into()],
                usize::from(!self.settings.unread_only),
                Msg::Filter,
            )
            .el(),
        );
        let mut buttons = row(vec![])
            .gap(S)
            .flex(
                1,
                secondary("Mark all read", Msg::MarkAllRead)
                    .icon(Icon::Hero("check"))
                    .el(),
            )
            .flex(
                1,
                secondary("Refresh", Msg::Refresh)
                    .icon(Icon::Hero("arrow-path"))
                    .el(),
            );
        if let Scope::Feed(id) = self.scope {
            buttons = buttons.flex(
                1,
                secondary("Details", Msg::FeedInfo(id))
                    .icon(Icon::Hero("information-circle"))
                    .el(),
            );
        }
        head = head.push(buttons.el());
        let status = match (&self.notice, self.refreshing) {
            (Some(n), _) => n.clone(),
            (None, Some(p)) => format!(
                "Updating\u{2026} {} of {}",
                (p.done + 1).min(p.total),
                p.total
            ),
            (None, None) => match self.blocked {
                Some(Net::Off) => "Wi-Fi is off.".into(),
                Some(Net::Waiting) => "Waiting for Wi-Fi\u{2026}".into(),
                Some(Net::Down) => "Not connected to Wi-Fi.".into(),
                _ if self.clock_unset => {
                    "The device clock is not set, so feeds cannot be fetched.".into()
                }
                _ => format!("{unread} unread"),
            },
        };
        head = head.push(label(status, CAPTION.color(INK_2)).center().lines(1).el());

        let body: El<Msg> = if total == 0 {
            let any = match self.scope {
                Scope::All => self.subs.feeds.iter().any(|f| f.total > 0),
                Scope::Feed(id) => self.subs.get(id).is_some_and(|f| f.total > 0),
            };
            if any && self.settings.unread_only {
                message(
                    &[
                        "Nothing unread.",
                        "\u{201c}All\u{201d} shows the articles you have read.",
                    ],
                    vec![],
                )
            } else {
                message(&["No articles yet.", "Tap Refresh to fetch them."], vec![])
            }
        } else {
            let rows = self.rows.clone();
            paged(self.entries_page, Msg::PagePrev, Msg::PageNext)
                .report(self.sink.clone())
                .uniform(total, ENTRY_H, move |_, i| {
                    let rows = rows.borrow();
                    let r = &rows[i];
                    EntryRow {
                        title: r.title.clone(),
                        sub: r.sub.clone(),
                        read: r.read,
                        tap: Msg::OpenEntry(i),
                        long: Msg::ToggleRead(i),
                        dot: Default::default(),
                        r: Rect::default(),
                    }
                    .el()
                })
                .el()
        };
        let mut col = column(vec![])
            .gap(S)
            .padding(Insets::new(0, 0, S, 0))
            .push(head.el())
            .flex(1, body);
        if total > 0 {
            col = col.push(pad(label(
                "Hold an article to mark it read or unread.",
                CAPTION.color(INK_2),
            )
            .center()
            .lines(1)
            .el()));
        }
        app_frame(cx, &title, Msg::Back, col.el())
    }

    // ---------------------------------------------------------------- article

    pub(super) fn article_view(&mut self, cx: &Ctx) -> El<Msg> {
        let rows = self.rows.borrow().len();
        let Some(o) = &self.open else {
            return app_frame(cx, "Article", Msg::Back, column(vec![]).el());
        };
        let full = if o.loading {
            "Getting\u{2026}"
        } else if o.full {
            "Get again"
        } else {
            "Full text"
        };
        let buttons = row(vec![])
            .gap(S)
            .flex(
                1,
                secondary(full, Msg::FullText)
                    .icon(Icon::Hero("document-text"))
                    .el(),
            )
            .flex(
                1,
                secondary("In reader", Msg::OpenInReader)
                    .icon(Icon::Hero("book-open"))
                    .el(),
            )
            .flex(
                1,
                secondary("Keep unread", Msg::KeepUnread)
                    .icon(Icon::Hero("bookmark"))
                    .el(),
            );
        let note = match (&o.note, o.loading, o.full) {
            (Some(n), _, _) => n.clone(),
            (None, true, _) => format!(
                "Getting the full text from {}\u{2026}",
                url::host_of(&o.url)
            ),
            (None, false, true) => format!("Full text from {}", url::host_of(&o.url)),
            (None, false, false) if o.url.is_empty() => String::new(),
            (None, false, false) => url::display(&o.url),
        };
        let page = PageView {
            pieces: o.pieces.clone(),
            stamp: o.stamp,
            typo: Typo {
                size: self.settings.text_size,
                serif: self.settings.serif,
            },
            page: o.page,
            laid: self.laid.clone(),
            prev: Msg::PagePrev,
            next: Msg::PageNext,
            has_prev: o.index > 0,
            has_next: o.index + 1 < rows,
            r: Rect::default(),
        };
        let title = format!("{} of {rows}", o.index + 1);
        let col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, MARGIN, 0, MARGIN))
            .push(buttons.el())
            .fixed(28, label(note, CAPTION.color(INK_2)).center().lines(1).el())
            .flex(1, page.el());
        app_frame(cx, &title, Msg::Back, col.el())
    }

    // ---------------------------------------------------------------- add a feed

    pub(super) fn add_view(&mut self, cx: &Ctx) -> El<Msg> {
        let a = &self.add;
        let mut field = text_field(&a.query, "Site or feed address")
            .focused(a.kb_open)
            .on_tap_at(Msg::FocusField);
        if a.kb_open {
            field = field.cursor(a.cursor);
        }
        let mut col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, M, 0))
            .fixed(FIELD_H, pad(field.el()));
        let privacy = pad(label(PRIVACY, CAPTION.color(INK_2)).center().lines(2).el());
        if a.kb_open {
            col = col
                .push(pad(label("For example: nasa.gov, a blog\u{2019}s address, a YouTube channel or a subreddit. Or a few words, to look in the feed directory.", CAPTION.color(INK_2)).center().lines(2).el()))
                .push(padding(Insets::new(M, MARGIN, 0, MARGIN), secondary("Browse feeds by topic", Msg::OpenBrowse).icon(Icon::Hero("rectangle-stack")).el()).el())
                .spacer();
            if !cx.has_keyboard() {
                // Edge to edge, as in every app: the keyboard has its own margin.
                col = col.push(
                    keyboard(a.kb, Msg::Key)
                        .cursor_keys(true)
                        .enter_label("Find")
                        .el(),
                );
            }
            return app_frame(cx, "Add feed", Msg::Back, col.el());
        }
        let again = || primary("Try again", Msg::RunSearch).el();
        let body: El<Msg> = match &a.phase {
            Phase::Idle => message(
                &["Type the address of a site and Feeds looks for the feeds it publishes.", "The address of a feed itself works too. Or pick from the feeds that come with the app."],
                vec![
                    primary("Type an address", Msg::FocusField(a.query.chars().count())).el(),
                    secondary("Browse feeds by topic", Msg::OpenBrowse).icon(Icon::Hero("rectangle-stack")).el(),
                ],
            ),
            Phase::Searching(_) => {
                let p = self.worker.progress();
                message(&["Looking for feeds\u{2026}", &p], vec![])
            }
            Phase::WaitNet(_, Net::Off) => message(&["Wi-Fi is off, so the site cannot be reached."], vec![primary("Turn on Wi-Fi", Msg::WifiOn).icon(Icon::Hero("wifi")).el()]),
            Phase::WaitNet(_, Net::Waiting) => message(&["Waiting for Wi-Fi\u{2026}"], vec![]),
            Phase::WaitNet(..) => message(&["The device is not connected to Wi-Fi. Connect to a network in Rosie\u{2019}s Wi-Fi settings, then try again."], vec![again()]),
            Phase::Failed(_, e) => message(&[&e.message()], vec![again()]),
            Phase::Listed(q, hits) if hits.is_empty() => message(
                &[
                    &format!("No feed in the directory matches \u{201c}{q}\u{201d}."),
                    "Type the address of the site instead (example.com), or look through the directory by topic.",
                ],
                vec![
                    primary("Change the words", Msg::FocusField(a.query.chars().count())).el(),
                    secondary("Browse feeds by topic", Msg::OpenBrowse).icon(Icon::Hero("rectangle-stack")).el(),
                ],
            ),
            Phase::Listed(_, hits) => {
                let head = match (&self.notice, hits.len()) {
                    (Some(n), _) => n.clone(),
                    (None, 1) => "1 feed in the directory. Tap it to add it.".into(),
                    (None, n) => format!("{n} feeds in the directory. Tap one to add it."),
                };
                let list = self.entry_list(hits, self.add_page);
                column(vec![]).gap(S).push(pad(label(head, BODY.weight(500)).center().lines(2).el())).flex(1, list).el()
            }
            Phase::Results(q, found) if found.is_empty() => message(
                &[
                    &format!("No feed found at {}.", url::display(q)),
                    "Some sites have none. Others keep it on another page: try the address of the blog or news section, or of the feed itself.",
                ],
                vec![primary("Change the address", Msg::FocusField(a.query.chars().count())).el()],
            ),
            Phase::Results(_, found) => {
                let now = self.now();
                let off = self.utc_offset;
                let full = self.subs.feeds.len() >= MAX_FEEDS;
                let mut list = paged(self.add_page, Msg::PagePrev, Msg::PageNext).report(self.sink.clone());
                for (i, f) in found.iter().enumerate() {
                    let added = self.subs.by_url(&f.url).is_some();
                    let n = f.feed.entries.len();
                    let articles = match f.latest() {
                        _ if n == 0 => "no articles yet".to_string(),
                        Some(t) => format!("{}, newest {}", count(n, "article", "articles"), fmt_age(t, now, off)),
                        None => count(n, "article", "articles"),
                    };
                    let trailing = if added {
                        Trailing::Text("Added".into())
                    } else if full {
                        Trailing::Text(String::new())
                    } else {
                        Trailing::El(icon(Icon::Plus).el())
                    };
                    let mut r = list_row(f.title())
                        .subtitle(format!("{} \u{b7} {articles}", url::display(&f.url)))
                        .trailing(trailing)
                        .title_style(if added { BODY } else { BODY.weight(700) });
                    if !added && !full {
                        r = r.on_tap(Msg::Subscribe(i));
                    }
                    if i + 1 == found.len() {
                        r = r.no_divider();
                    }
                    list = list.item(r.el());
                }
                let head = match (&self.notice, found.len()) {
                    (Some(n), _) => n.clone(),
                    (None, 1) => "1 feed found. Tap it to add it.".into(),
                    (None, n) => format!("{n} feeds found. Tap one to add it."),
                };
                column(vec![]).gap(S).push(pad(label(head, BODY.weight(500)).center().lines(2).el())).flex(1, list.el()).el()
            }
        };
        col = col.flex(1, body).push(privacy);
        app_frame(cx, "Add feed", Msg::Back, col.el())
    }

    // ---------------------------------------------------------------- feed directory

    /// A page of directory feeds: tap one to subscribe.
    fn entry_list(&self, entries: &[Entry], page: usize) -> El<Msg> {
        let full = self.subs.feeds.len() >= MAX_FEEDS;
        let mut list = paged(page, Msg::PagePrev, Msg::PageNext).report(self.sink.clone());
        for (i, e) in entries.iter().enumerate() {
            let added = self.subs.by_url(&e.url).is_some();
            let adding = self.picking.as_ref().is_some_and(|p| p.url == e.url);
            let trailing = if added {
                Trailing::Text("Added".into())
            } else if adding {
                Trailing::Text("Adding\u{2026}".into())
            } else if full {
                Trailing::Text(String::new())
            } else {
                Trailing::El(icon(Icon::Plus).el())
            };
            let mut r = list_row(e.name.clone())
                .subtitle(format!("{} \u{b7} {}", e.about, url::host_of(&e.url)))
                .trailing(trailing)
                .title_style(if added { BODY } else { BODY.weight(700) });
            if !added && !adding && !full {
                r = r.on_tap(Msg::Pick(e.url.clone()));
            }
            if i + 1 == entries.len() {
                r = r.no_divider();
            }
            list = list.item(r.el());
        }
        list.el()
    }

    pub(super) fn browse_view(&mut self, cx: &Ctx) -> El<Msg> {
        let dir = self.directory.clone();
        let total: usize = dir.iter().map(|t| t.feeds.len()).sum();
        let mut list =
            paged(self.browse_page, Msg::PagePrev, Msg::PageNext).report(self.sink.clone());
        for (i, t) in dir.iter().enumerate() {
            let added = t
                .feeds
                .iter()
                .filter(|e| self.subs.by_url(&e.url).is_some())
                .count();
            let mut sub = count(t.feeds.len(), "feed", "feeds");
            if added > 0 {
                sub.push_str(&format!(" \u{b7} {added} added"));
            }
            let mut r = list_row(t.name.clone())
                .subtitle(sub)
                .trailing(Trailing::Chevron)
                .on_tap(Msg::OpenTopic(i));
            if i + 1 == dir.len() {
                r = r.no_divider();
            }
            list = list.item(r.el());
        }
        let head = match &self.notice {
            Some(n) => n.clone(),
            None => format!(
                "{} in {}. Pick a topic.",
                count(total, "feed", "feeds"),
                count(dir.len(), "topic", "topics")
            ),
        };
        let mut col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, S, 0))
            .push(pad(label(head, BODY.weight(500)).center().lines(2).el()))
            .flex(1, list.el());
        if self.browse_from != Screen::Add {
            col = col.push(pad(secondary("Type an address instead", Msg::OpenAdd)
                .icon(Icon::Plus)
                .el()));
        }
        col = col.push(pad(label(BROWSE_NOTE, CAPTION.color(INK_2))
            .center()
            .lines(2)
            .el()));
        app_frame(cx, "Browse feeds", Msg::Back, col.el())
    }

    pub(super) fn topic_view(&mut self, cx: &Ctx, i: usize) -> El<Msg> {
        let dir = self.directory.clone();
        let Some(t) = dir.get(i) else {
            return app_frame(cx, "Browse feeds", Msg::Back, column(vec![]).el());
        };
        let head = match (&self.notice, &self.picking) {
            (Some(n), _) => n.clone(),
            (None, Some(e)) => format!("Getting {}\u{2026}", e.name),
            (None, None) => "Tap a feed to add it.".into(),
        };
        let list = self.entry_list(&t.feeds, self.topic_page);
        let col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, S, 0))
            .push(pad(label(head, BODY.weight(500)).center().lines(2).el()))
            .flex(1, list)
            .push(pad(label(BROWSE_NOTE, CAPTION.color(INK_2))
                .center()
                .lines(2)
                .el()));
        app_frame(cx, &t.name, Msg::Back, col.el())
    }

    // ---------------------------------------------------------------- feed details

    pub(super) fn info_view(&mut self, cx: &Ctx, id: u32) -> El<Msg> {
        let Some(f) = self.subs.get(id).cloned() else {
            return app_frame(cx, "Feed", Msg::Back, column(vec![]).el());
        };
        let now = self.now();
        let off = self.utc_offset;
        let busy = self.refreshing.is_some();
        let updated = if f.last_ok == 0 {
            "Never".to_string()
        } else {
            fmt_age(f.last_ok, now, off)
        };
        let mut col = column(vec![]).padding(Insets::new(S, 0, M, 0));
        col = col.push(pad(label(f.title.clone(), TITLE).lines(2).el()));
        let mut facts: Vec<(&str, String)> = vec![("Feed address", url::display(&f.url))];
        if !f.site_url.is_empty() {
            facts.push(("Site", url::display(&f.site_url)));
        }
        facts.push((
            "Articles",
            format!("{} saved, {} unread", f.total, f.unread),
        ));
        facts.push(("Last updated", updated));
        for (k, v) in facts {
            col = col.push(list_row(k).subtitle(v).el());
        }
        let mut foot = column(vec![])
            .gap(S)
            .padding(Insets::new(L, MARGIN, 0, MARGIN));
        if let Some(e) = &f.error {
            foot = foot.push(label(format!("The last update failed. {e}"), BODY.weight(500)).el());
        } else if busy {
            foot = foot.push(label("Updating\u{2026}", BODY.weight(500)).el());
        }
        foot = foot
            .push(
                secondary("Refresh this feed", Msg::RefreshFeed(id))
                    .icon(Icon::Hero("arrow-path"))
                    .el(),
            )
            .push(
                secondary("Mark all read", Msg::MarkFeedRead(id))
                    .icon(Icon::Hero("check"))
                    .el(),
            )
            .push(
                secondary("Remove feed", Msg::AskRemove(id))
                    .icon(Icon::Trash)
                    .el(),
            );
        col = col.push(foot.el()).spacer();
        app_frame(cx, "Feed details", Msg::Back, col.el())
    }

    pub(super) fn confirm_view(&self, cx: &Ctx, id: u32) -> El<Msg> {
        let name = self
            .subs
            .get(id)
            .map(|f| f.title.clone())
            .unwrap_or_default();
        let col = column(vec![])
            .gap(XL)
            .padding(Insets::xy(MARGIN, XXL))
            .push(label(format!("Remove {name}?"), TITLE).center().lines(3).el())
            .push(label("Its saved articles are deleted too. Articles you sent to the reader stay in the library.", BODY).center().el())
            .push(primary("Remove", Msg::ConfirmRemove(id)).el())
            .push(secondary("Keep", Msg::Back).el())
            .spacer();
        app_frame(cx, "Remove feed", Msg::Back, col.el())
    }

    // ---------------------------------------------------------------- settings

    pub(super) fn settings_view(&mut self, cx: &Ctx) -> El<Msg> {
        let s = &self.settings;
        let on_off = |b: bool| if b { "On" } else { "Off" }.to_string();
        let rows: Vec<(&str, &str, String, Msg)> = vec![
            (
                "Refresh when opened",
                "When the feeds are more than half an hour old",
                on_off(s.refresh_on_open),
                Msg::CycleRefreshOnOpen,
            ),
            (
                "Articles kept per feed",
                "Older ones are dropped, read ones first",
                s.keep.count().to_string(),
                Msg::CycleKeep,
            ),
            (
                "Text size",
                "",
                s.text_size.label().into(),
                Msg::CycleTextSize,
            ),
            (
                "Article font",
                "",
                (if s.serif { "Serif" } else { "Sans" }).into(),
                Msg::CycleFont,
            ),
            (
                "Import feeds",
                "From an .opml file in the top folder of the storage",
                String::new(),
                Msg::ImportOpml,
            ),
            (
                "Export feeds",
                "To feeds.opml in the top folder of the storage",
                String::new(),
                Msg::ExportOpml,
            ),
        ];
        let mut col = column(vec![]).padding(Insets::new(0, 0, M, 0));
        for (title, sub, value, m) in rows {
            let mut r = list_row(title).on_tap(m);
            r = if value.is_empty() {
                r.trailing(Trailing::Chevron)
            } else {
                r.trailing(Trailing::Text(value))
            };
            if !sub.is_empty() {
                r = r.subtitle(sub);
            }
            col = col.push(r.el());
        }
        let mut foot = column(vec![])
            .gap(S)
            .padding(Insets::new(L, MARGIN, 0, MARGIN));
        if let Some(n) = &self.notice {
            foot = foot.push(label(n.clone(), BODY.weight(500)).el());
        }
        foot = foot
            .push(label("About", TITLE).el())
            .push(label(ABOUT, BODY.color(INK_2).weight(400)).el());
        col = col.push(foot.el()).spacer();
        app_frame(cx, "Settings", Msg::Back, col.el())
    }
}
