//! The screens.

use std::collections::HashSet;
use std::rc::Rc;

use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{app_frame, Ctx, Icon};

use super::{AddPhase, Dl, Load, Msg, OpdsApp, Open, Screen, Tab, F_PASS, F_URL, F_USER};
use crate::directory::CATALOGS;
use crate::store::BOOKS_SUBDIR;
use crate::text::ellipsize;
use crate::url;

const ABOUT: &str = "OPDS is how libraries and bookshops list their books for reading apps. Add the address of a catalog (your own Calibre, Kavita or Komga server, or a public library) to browse it and download books to the reader.";

fn pad(el: El<Msg>) -> El<Msg> {
    padding(Insets::xy(MARGIN, 0), el).el()
}

/// A centred message with optional buttons under it.
fn notice(text: impl Into<String>, buttons: Vec<El<Msg>>) -> El<Msg> {
    let mut col = column(vec![])
        .gap(L)
        .padding(Insets::xy(MARGIN, XL))
        .push(label(text, BODY).center().el());
    for b in buttons {
        col = col.push(b);
    }
    col.el()
}

/// A question with the button that does it and the one that does not.
fn confirm(question: String, what: &str, yes: (&str, Msg)) -> El<Msg> {
    column(vec![])
        .gap(XL)
        .padding(Insets::xy(MARGIN, XXL))
        .push(label(question, TITLE).center().lines(4).el())
        .push(label(what, BODY).center().el())
        .push(primary(yes.0, yes.1).el())
        .push(secondary("Keep", Msg::Back).el())
        .spacer()
        .el()
}

impl OpdsApp {
    pub(super) fn main_view(&mut self, cx: &Ctx) -> El<Msg> {
        match self.screen {
            Screen::Add => {
                let title = if self.editing.is_some() {
                    "Change catalog"
                } else {
                    "Add a catalog"
                };
                let body = self.add_view(cx);
                app_frame(cx, title, Msg::Back, body)
            }
            Screen::Browse if !self.shelves.is_empty() => {
                let title = self
                    .shelf()
                    .map_or(String::new(), |s| ellipsize(&s.title, 34));
                let body = self.browse_view(cx);
                app_frame(cx, &title, Msg::Back, body)
            }
            Screen::Book if self.open.is_some() => {
                let body = self.book_view();
                app_frame(cx, "Book", Msg::Back, body)
            }
            Screen::Source(id) if self.sources.get(id).is_some() => {
                let body = self.source_view(id);
                app_frame(cx, "Catalog", Msg::Back, body)
            }
            Screen::RemoveSource(id) => {
                let name = self
                    .sources
                    .get(id)
                    .map(|s| s.title.clone())
                    .unwrap_or_default();
                let body = confirm(
                    format!("Remove {name}?"),
                    "Books you downloaded from it stay in the library.",
                    ("Remove", Msg::RemoveSource(id)),
                );
                app_frame(cx, "Remove catalog", Msg::Back, body)
            }
            Screen::RemoveBook(i) if i < self.downloads.books.len() => {
                let name = self.downloads.books[i].title.clone();
                let body = confirm(
                    format!("Delete {name}?"),
                    "The file is deleted from the reader. You can download it again.",
                    ("Delete", Msg::Delete(i)),
                );
                app_frame(cx, "Delete book", Msg::Back, body)
            }
            _ => {
                let body = match self.tab {
                    Tab::Catalogs => self.catalogs_view(),
                    Tab::Downloads => self.downloads_view(),
                };
                let tabs = vec![
                    (Icon::Globe, "Catalogs".to_string()),
                    (Icon::Download, "Downloads".to_string()),
                ];
                let col = column(vec![])
                    .flex(1, body)
                    .fixed(TABBAR_H, tab_bar(tabs, self.tab as usize, Msg::Tab).el());
                app_frame(cx, "OPDS", Msg::Close, col.el())
            }
        }
    }

    // ---------------------------------------------------------------- home

    fn catalogs_view(&self) -> El<Msg> {
        if self.sources.list.is_empty() {
            return notice(
                ABOUT,
                vec![primary("Add a catalog", Msg::Add).icon(Icon::Plus).el()],
            );
        }
        let rows = self.sources.list.iter().map(|s| {
            let sub = if s.user.is_empty() {
                url::display(&s.url)
            } else {
                format!("{}  \u{b7}  {}", url::display(&s.url), s.user)
            };
            list_row(s.title.clone())
                .subtitle(sub)
                .trailing(Trailing::Chevron)
                .on_tap(Msg::OpenSource(s.id))
                .on_long(Msg::Source(s.id))
                .el()
        });
        column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, M, 0))
            .flex(
                1,
                paged(self.page, Msg::PagePrev, Msg::PageNext)
                    .report(self.sink.clone())
                    .items(rows)
                    .el(),
            )
            .push(pad(label(
                "Hold a catalog to change or remove it.",
                CAPTION,
            )
            .center()
            .lines(1)
            .el()))
            .push(pad(secondary("Add a catalog", Msg::Add)
                .icon(Icon::Plus)
                .el()))
            .el()
    }

    fn downloads_view(&self) -> El<Msg> {
        if self.downloads.books.is_empty() {
            let text = format!("Books you download from a catalog are listed here. They are saved in the {BOOKS_SUBDIR} folder and appear in the library like any other book.");
            return notice(self.note.clone().unwrap_or(text), vec![]);
        }
        let rows = self.downloads.books.iter().enumerate().map(|(i, b)| {
            let ext = b
                .path
                .extension()
                .map_or(String::new(), |e| e.to_string_lossy().to_uppercase());
            let sub = [b.author.as_str(), b.from.as_str()]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join("  \u{b7}  ");
            let mut row = list_row(b.title.clone())
                .trailing(Trailing::Text(ext))
                .on_tap(Msg::OpenSaved(i))
                .on_long(Msg::AskDelete(i));
            if !sub.is_empty() {
                row = row.subtitle(sub);
            }
            row.el()
        });
        let foot = self
            .note
            .clone()
            .unwrap_or_else(|| "Tap a book to read it. Hold it to delete it.".into());
        column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, M, 0))
            .flex(
                1,
                paged(self.page, Msg::PagePrev, Msg::PageNext)
                    .report(self.sink.clone())
                    .items(rows)
                    .el(),
            )
            .push(pad(label(foot, CAPTION).center().lines(2).el()))
            .el()
    }

    fn source_view(&self, id: u32) -> El<Msg> {
        let Some(s) = self.sources.get(id) else {
            return spacer_el();
        };
        let login = if s.user.is_empty() && s.pass.is_empty() {
            "None".to_string()
        } else {
            s.user.clone()
        };
        column(vec![])
            .gap(M)
            .padding(Insets::new(M, 0, M, 0))
            .push(pad(label(s.title.clone(), HEADLINE).lines(3).el()))
            .push(list_row("Address").subtitle(s.url.clone()).el())
            .push(list_row("Login").trailing(Trailing::Text(login)).el())
            .push(pad(primary("Open", Msg::OpenSource(id))
                .icon(Icon::Book)
                .el()))
            .push(pad(secondary(
                "Change address or login",
                Msg::EditSource(id),
            )
            .el()))
            .push(pad(secondary("Remove", Msg::AskRemoveSource(id))
                .icon(Icon::Trash)
                .el()))
            .spacer()
            .el()
    }

    // ---------------------------------------------------------------- add

    fn add_view(&mut self, cx: &Ctx) -> El<Msg> {
        let field = |i: usize, hint: &str| -> TextField<Msg> {
            let mut f = text_field(&self.fields[i], hint)
                .focused(self.focus == Some(i))
                .on_tap_at(move |at| Msg::Field(i, at));
            if self.focus == Some(i) {
                f = f.cursor(self.cursor(i));
            }
            f
        };
        let eye = Icon::Hero(if self.show_pass { "eye-slash" } else { "eye" });
        let pass = field(F_PASS, "Password")
            .masked(!self.show_pass)
            .trailing_icon(eye, Msg::TogglePass);
        let login = row(vec![])
            .gap(M)
            .flex(1, field(F_USER, "User name").el())
            .flex(1, pass.el());
        let plain =
            self.fields[F_URL].trim().starts_with("http://") && !self.fields[F_PASS].is_empty();
        let hint = match &self.phase {
            AddPhase::Checking => "Looking for the catalog\u{2026}".to_string(),
            AddPhase::Failed(why) => why.clone(),
            AddPhase::Idle if plain => "With http:// the password travels unprotected. Fine on your own network; use https:// elsewhere.".to_string(),
            AddPhase::Idle => "User name and password only if the catalog asks for them.".to_string(),
        };
        let strong = matches!(self.phase, AddPhase::Failed(_));
        let mut col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, 0, 0))
            .push(pad(label("Address of the catalog", LABEL.color(INK_2))
                .lines(1)
                .el()))
            .fixed(FIELD_H, pad(field(F_URL, "example.org/opds").el()))
            .fixed(FIELD_H, pad(login.el()))
            .push(pad(label(
                hint,
                if strong { BODY.weight(500) } else { CAPTION },
            )
            .lines(3)
            .el()));
        if self.focus.is_some() {
            col = col.spacer();
            if !cx.has_keyboard() {
                let enter = if self.editing.is_some() {
                    "Save"
                } else {
                    "Add"
                };
                col = col.push(
                    keyboard(self.kb, Msg::Key)
                        .cursor_keys(true)
                        .enter_label(enter)
                        .el(),
                );
            }
            return col.el();
        }
        let submit = if self.editing.is_some() {
            "Save"
        } else {
            "Add catalog"
        };
        col = col.push(pad(primary(submit, Msg::Submit).el()));
        if self.editing.is_none() {
            let rows = CATALOGS.iter().enumerate().map(|(i, c)| {
                list_row(c.title)
                    .subtitle(c.about)
                    .trailing(Trailing::Chevron)
                    .on_tap(Msg::Pick(i))
                    .el()
            });
            col = col
                .push(pad(label("Or pick a public catalog", LABEL.color(INK_2))
                    .lines(1)
                    .el()))
                .flex(
                    1,
                    paged(self.page, Msg::PagePrev, Msg::PageNext)
                        .report(self.sink.clone())
                        .items(rows)
                        .el(),
                );
        } else {
            col = col.spacer();
        }
        col.el()
    }

    // ---------------------------------------------------------------- browse

    fn browse_view(&mut self, cx: &Ctx) -> El<Msg> {
        let Some(shelf) = self.shelf() else {
            return spacer_el();
        };
        let feed = match &shelf.feed {
            Load::Ready(f) => f.clone(),
            Load::Failed(why) => {
                let mut buttons = vec![primary("Try again", Msg::Retry).el()];
                if shelf.login_failed {
                    buttons.push(secondary("Change the login", Msg::FixLogin).el());
                } else if cx.wifi_connected() == Some(false) {
                    buttons.push(
                        secondary("Turn on Wi-Fi", Msg::WifiOn)
                            .icon(Icon::Wifi)
                            .el(),
                    );
                }
                return notice(why.clone(), buttons);
            }
            _ => {
                return notice(
                    format!("Opening {}\u{2026}", ellipsize(&shelf.title, 60)),
                    vec![],
                )
            }
        };
        let mut col = column(vec![]).gap(S).padding(Insets::new(S, 0, 0, 0));
        if feed.search.is_some() {
            let mut field = text_field(&self.query, "Search this catalog")
                .focused(self.q_open)
                .on_tap_at(Msg::QFocus);
            if self.q_open {
                field = field.cursor(self.q_cursor());
            } else if !self.query.is_empty() {
                field = field.trailing_icon(Icon::Close, Msg::QClear);
            }
            col = col.fixed(FIELD_H, pad(field.el()));
            if self.q_open {
                col = col
                    .push(pad(label("A title, an author or a subject.", CAPTION)
                        .center()
                        .lines(1)
                        .el()))
                    .spacer();
                if !cx.has_keyboard() {
                    col = col.push(
                        keyboard(self.kb, Msg::Key)
                            .cursor_keys(true)
                            .enter_label("Search")
                            .el(),
                    );
                }
                return col.el();
            }
        }
        if feed.entries.is_empty() {
            let text = match shelf.searched() {
                Some(terms) => format!("No book matches \u{201c}{terms}\u{201d}. Check the spelling, or try fewer words."),
                None => "Nothing is listed here.".to_string(),
            };
            return col.flex(1, notice(text, vec![])).el();
        }
        let saved: Rc<HashSet<String>> = Rc::new(
            self.downloads
                .books
                .iter()
                .map(|b| b.href.clone())
                .collect(),
        );
        let more: Option<String> = feed.next.as_ref().map(|_| match &shelf.more {
            Load::Loading => "Getting more\u{2026}".to_string(),
            Load::Failed(why) => format!("More could not be had. Tap to try again. {why}"),
            _ => "More\u{2026}".to_string(),
        });
        let n = feed.entries.len();
        let total = n + more.is_some() as usize;
        let list = paged(self.page, Msg::PagePrev, Msg::PageNext)
            .report(self.sink.clone())
            .uniform(total, ROW_H, move |_, i| {
                let Some(e) = feed.entries.get(i) else {
                    return list_row(more.clone().unwrap_or_default())
                        .trailing(Trailing::El(icon(Icon::Download).el()))
                        .on_tap(Msg::More)
                        .el();
                };
                let title = if e.title.is_empty() {
                    "Untitled".to_string()
                } else {
                    e.title.clone()
                };
                let row = list_row(title).on_tap(Msg::OpenEntry(i));
                if !e.is_book() {
                    let first = e.summary.lines().next().unwrap_or("");
                    let row = if first.is_empty() || first == e.title {
                        row
                    } else {
                        row.subtitle(first)
                    };
                    return row.trailing(Trailing::Chevron).el();
                }
                let author = e.author_line();
                let row = if author.is_empty() {
                    row
                } else {
                    row.subtitle(author)
                };
                let mark = if e.files.iter().any(|f| saved.contains(&f.href)) {
                    Trailing::El(icon(Icon::Check).el())
                } else {
                    match e.files.first() {
                        Some(f) => Trailing::Text(f.format.label().to_string()),
                        None => Trailing::None,
                    }
                };
                row.trailing(mark).el()
            });
        col.flex(1, list.el()).el()
    }

    // ---------------------------------------------------------------- book

    fn book_view(&mut self) -> El<Msg> {
        let Some(o) = self.open.as_ref() else {
            return spacer_el();
        };
        let e = &o.entry;
        let mut items: Vec<El<Msg>> = vec![hero(o)];
        items.extend(self.download_items(o));
        if !e.summary.is_empty() {
            items.push(divider().el());
            items.extend(e.summary.lines().map(|p| label(p, BODY_SERIF).el()));
        }
        if !e.categories.is_empty() {
            items.push(
                label(e.categories.join("  \u{b7}  "), CAPTION)
                    .lines(3)
                    .el(),
            );
        }
        if !e.related.is_empty() {
            items.push(divider().el());
            items.extend(
                e.related.iter().enumerate().map(|(i, (title, _))| {
                    secondary(ellipsize(title, 48), Msg::OpenRelated(i)).el()
                }),
            );
        }
        paged(self.page, Msg::PagePrev, Msg::PageNext)
            .report(self.sink.clone())
            .gap(M)
            .padding(Insets::new(S, MARGIN, 0, MARGIN))
            .items(items)
            .el()
    }

    /// The buttons that download the book's files, or read the ones already there.
    fn download_items(&self, o: &Open) -> Vec<El<Msg>> {
        let e = &o.entry;
        if e.files.is_empty() {
            let why = if e.locked {
                "This catalog offers the book only to buy or to borrow, which cannot be done from the reader."
            } else {
                "The catalog has no file of this book in a format the reader opens."
            };
            return vec![label(why, BODY.color(INK_2)).el()];
        }
        let mut v: Vec<El<Msg>> = Vec::new();
        let running = match &o.dl {
            Dl::Running { file, progress, .. } => Some((*file, progress.clone())),
            _ => None,
        };
        let mut first = true;
        for (i, f) in e.files.iter().enumerate() {
            if let Some(saved) = self.downloads.find(&f.href) {
                let name = saved
                    .path
                    .file_name()
                    .map_or(String::new(), |n| n.to_string_lossy().to_string());
                v.push(
                    primary(format!("Read ({})", f.format.label()), Msg::Read(i))
                        .icon(Icon::Book)
                        .el(),
                );
                v.push(
                    label(format!("Saved as {BOOKS_SUBDIR}/{name}"), CAPTION)
                        .center()
                        .lines(2)
                        .el(),
                );
                first = false;
            } else if let Some((_, p)) = running.as_ref().filter(|(file, _)| *file == i) {
                let text = format!("Downloading {}: {}", f.format.label(), p.text());
                v.push(
                    row(vec![])
                        .gap(M)
                        .cross(Cross::Center)
                        .flex(1, progress(p.fraction()).label(text).el())
                        .fixed(140, secondary("Stop", Msg::Cancel).el())
                        .el(),
                );
            } else if running.is_none() {
                let text = format!("Download {}", f.label());
                let b = if first {
                    primary(text, Msg::Download(i))
                } else {
                    secondary(text, Msg::Download(i))
                };
                v.push(b.icon(Icon::Download).el());
                first = false;
            }
        }
        if let Dl::Failed(why) = &o.dl {
            v.push(label(why.clone(), BODY.weight(500)).el());
        }
        v
    }
}

/// The cover beside the title, the authors and the facts of the edition.
fn hero(o: &Open) -> El<Msg> {
    let e = &o.entry;
    let mut facts = column(vec![]).gap(S).push(
        label(
            if e.title.is_empty() {
                "Untitled".to_string()
            } else {
                e.title.clone()
            },
            HEADLINE,
        )
        .lines(5)
        .el(),
    );
    if !e.authors.is_empty() {
        facts = facts.push(label(e.author_line(), TITLE).lines(3).el());
    }
    let mut line: Vec<String> = Vec::new();
    if e.published.len() >= 4 {
        line.push(e.published[..4].to_string());
    }
    if !e.language.is_empty() {
        line.push(e.language.to_uppercase());
    }
    if !line.is_empty() {
        facts = facts.push(label(line.join("  \u{b7}  "), CAPTION).lines(1).el());
    }
    if !e.publisher.is_empty() {
        facts = facts.push(label(e.publisher.clone(), CAPTION).lines(2).el());
    }
    let (w, h) = (220u32, 330u32);
    let pic: El<Msg> = match &o.cover {
        Load::Ready(img) => column(vec![]).push(image(img.clone()).el()).spacer().el(),
        Load::Loading => center(label("Getting the cover\u{2026}", CAPTION).center().el()).el(),
        // No cover: the title and the facts take the whole width.
        _ => return facts.el(),
    };
    sized(
        None,
        Some(h),
        row(vec![])
            .gap(L)
            .cross(Cross::Start)
            .fixed(w, pic)
            .flex(1, facts.el())
            .el(),
    )
    .el()
}
