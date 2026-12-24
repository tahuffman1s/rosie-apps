//! The screens.

use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::rosie_ui::Rect;
use rosie_app::ui::app_status_bar;
use rosie_app::{app_frame, Ctx, Icon};

use super::article::PageView;
use super::page::Kind;
use super::{Dl, Load, Msg, Screen, Tab, WikiApp, HEADER_H};
use crate::catalog::{self, Edition};
use crate::store::{self, size_text, thousands, TextSize, SUBDIR};

const ABOUT: &str = "Wiki reads Wikipedia and its sister projects without a connection. Download an edition once over Wi-Fi, then look things up anywhere.";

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

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.truncate(out.trim_end().len());
    out.push('\u{2026}');
    out
}

impl WikiApp {
    pub(super) fn main_view(&mut self, cx: &Ctx) -> El<Msg> {
        match self.screen {
            Screen::Article if self.reading.is_some() => self.article_view(cx),
            Screen::Search => {
                let body = self.search_view(cx);
                app_frame(cx, "Search", Msg::Back, body)
            }
            Screen::Contents if self.reading.is_some() => {
                let body = self.contents_view();
                app_frame(cx, "Contents", Msg::Back, body)
            }
            Screen::Text => {
                let body = self.text_view();
                app_frame(cx, "Text", Msg::Back, body)
            }
            Screen::Catalog => {
                let body = self.catalog_view(cx);
                app_frame(cx, "Get a wiki", Msg::Back, body)
            }
            Screen::Languages => {
                let cur = self.settings.lang.clone();
                let rows = self.langs.iter().enumerate().map(|(i, l)| {
                    let mut row = list_row(l.name.clone()).on_tap(Msg::Language(i));
                    if l.code == cur {
                        row = row.trailing(Trailing::El(icon(Icon::Check).el()));
                    } else if l.count > 0 {
                        row = row.trailing(Trailing::Text(thousands(l.count as u64)));
                    }
                    row.el()
                });
                let body = self.list(rows);
                app_frame(cx, "Language", Msg::Back, body)
            }
            Screen::Projects => {
                let cur = self.settings.project.clone();
                let rows = catalog::PROJECTS
                    .iter()
                    .enumerate()
                    .map(|(i, (code, about))| {
                        let mut row = list_row(catalog::project_name(code))
                            .subtitle(*about)
                            .on_tap(Msg::Project(i));
                        if *code == cur {
                            row = row.trailing(Trailing::El(icon(Icon::Check).el()));
                        }
                        row.el()
                    });
                let body = self.list(rows);
                app_frame(cx, "Kind of wiki", Msg::Back, body)
            }
            Screen::Edition(i) if self.edition(i).is_some() => {
                let e = self.edition(i).unwrap();
                let body = self.edition_view(i, &e);
                app_frame(cx, "Edition", Msg::Back, body)
            }
            Screen::Book(i) if i < self.books.len() => {
                let body = self.book_view(i);
                app_frame(cx, "Wiki", Msg::Back, body)
            }
            Screen::DeleteBook(i) if i < self.books.len() => {
                let b = &self.books[i];
                let body = column(vec![])
                    .gap(XL)
                    .padding(Insets::xy(MARGIN, XXL))
                    .push(label(format!("Delete {}?", b.title), TITLE).center().lines(4).el())
                    .push(label(format!("The file is deleted from the reader and {} are freed. You can download it again.", size_text(b.size)), BODY).center().el())
                    .push(primary("Delete", Msg::Delete(i)).el())
                    .push(secondary("Keep", Msg::Back).el())
                    .spacer()
                    .el();
                app_frame(cx, "Delete wiki", Msg::Back, body)
            }
            Screen::Places => {
                let body = self.places_view();
                app_frame(cx, "Save downloads to", Msg::Back, body)
            }
            Screen::Folder => {
                let body = self.folder_view();
                app_frame(cx, "Save downloads to", Msg::Back, body)
            }
            _ => {
                let body = match self.tab {
                    Tab::Read => self.read_view(),
                    Tab::Library => self.library_view(),
                };
                let tabs = vec![
                    (Icon::Book, "Read".to_string()),
                    (Icon::Library, "Library".to_string()),
                ];
                let col = column(vec![])
                    .flex(1, body)
                    .fixed(TABBAR_H, tab_bar(tabs, self.tab as usize, Msg::Tab).el());
                app_frame(cx, "Wiki", Msg::Close, col.el())
            }
        }
    }

    /// A paged list that fills the screen.
    fn list(&self, rows: impl Iterator<Item = El<Msg>>) -> El<Msg> {
        column(vec![])
            .padding(Insets::new(S, 0, 0, 0))
            .flex(
                1,
                paged(self.list_page(), Msg::PagePrev, Msg::PageNext)
                    .report(self.sink.clone())
                    .items(rows)
                    .el(),
            )
            .el()
    }

    // ---------------------------------------------------------------- read

    fn read_view(&self) -> El<Msg> {
        let Some(book) = self.book() else {
            let text = if self.books.is_empty() {
                ABOUT.to_string()
            } else {
                "None of the files in the library can be read. Download an edition again."
                    .to_string()
            };
            return notice(
                text,
                vec![primary("Get a wiki", Msg::OpenCatalog)
                    .icon(Icon::Download)
                    .el()],
            );
        };
        let field = text_field("", "Search articles")
            .on_tap_at(|_| Msg::OpenSearch)
            .trailing_icon(Icon::Search, Msg::OpenSearch);
        let buttons = row(vec![])
            .gap(M)
            .flex(
                1,
                secondary("Main page", Msg::MainPage).icon(Icon::Home).el(),
            )
            .flex(
                1,
                secondary("Random article", Msg::Random)
                    .icon(Icon::Hero("sparkles"))
                    .el(),
            );
        let mut col = column(vec![])
            .gap(M)
            .padding(Insets::new(M, 0, 0, 0))
            .push(pad(label(book.title.clone(), HEADLINE).lines(2).el()))
            .push(pad(label(book.facts(), CAPTION).lines(1).el()))
            .fixed(FIELD_H, pad(field.el()))
            .push(pad(buttons.el()));
        let visits = self.visits();
        if visits.is_empty() {
            return col
                .push(pad(label(
                    "Articles you read are listed here, to pick up again.",
                    CAPTION,
                )
                .center()
                .el()))
                .spacer()
                .el();
        }
        let rows = visits
            .iter()
            .enumerate()
            .map(|(i, v)| {
                list_row(v.title.clone())
                    .trailing(Trailing::Chevron)
                    .on_tap(Msg::OpenVisit(i))
                    .el()
            })
            .collect::<Vec<_>>();
        col = col
            .push(pad(label("Read lately", LABEL.color(INK_2)).lines(1).el()))
            .flex(
                1,
                paged(self.list_page(), Msg::PagePrev, Msg::PageNext)
                    .report(self.sink.clone())
                    .items(rows)
                    .el(),
            );
        col.el()
    }

    fn search_view(&mut self, cx: &Ctx) -> El<Msg> {
        let mut field = text_field(&self.query, "Search articles")
            .focused(self.typing)
            .on_tap_at(Msg::QFocus);
        if self.typing {
            field = field.cursor(self.q_cursor());
        } else if !self.query.is_empty() {
            field = field.trailing_icon(Icon::Close, Msg::QClear);
        }
        let mut col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, 0, 0))
            .fixed(FIELD_H, pad(field.el()));
        let hits = self.hits.clone();
        if hits.is_empty() {
            let text = if self.query.trim().is_empty() {
                "Type the beginning of a title.".to_string()
            } else {
                format!("No title begins with \u{201c}{}\u{201d}. Titles are searched from their first letters.", self.query.trim())
            };
            col = col
                .push(pad(label(text, CAPTION).center().lines(3).el()))
                .spacer();
        } else {
            let n = hits.len();
            let list = paged(self.list_page(), Msg::PagePrev, Msg::PageNext)
                .report(self.sink.clone())
                .uniform(n, ROW_H, move |_, i| {
                    list_row(hits[i].title.clone()).on_tap(Msg::OpenHit(i)).el()
                });
            col = col.flex(1, list.el());
        }
        if self.typing && !cx.has_keyboard() {
            col = col.push(
                keyboard(self.kb, Msg::Key)
                    .cursor_keys(true)
                    .enter_label("Open")
                    .el(),
            );
        }
        col.el()
    }

    fn article_view(&mut self, cx: &Ctx) -> El<Msg> {
        let Some(reading) = self.reading.clone() else {
            return spacer_el();
        };
        let title = match &self.note {
            Some(n) => shorten(n, 44),
            None => shorten(&self.cur.1, 28),
        };
        let head = header(title)
            .back(Msg::Back)
            .action(Icon::Search, Msg::OpenSearch)
            .action(Icon::List, Msg::OpenContents)
            .action(Icon::Font, Msg::OpenText);
        let page = PageView {
            reading,
            typo: self.typo(),
            page: self.page,
            prev: Msg::PagePrev,
            next: Msg::PageNext,
            link: Msg::Link,
            r: Rect::default(),
        };
        let bar = app_status_bar(cx);
        column(vec![])
            .fixed(STATUS_H, bar.el())
            .fixed(HEADER_H, head.el())
            .flex(
                1,
                padding(Insets::new(S, MARGIN, 0, MARGIN), page.el()).el(),
            )
            .el()
    }

    fn contents_view(&self) -> El<Msg> {
        let Some(r) = &self.reading else {
            return spacer_el();
        };
        let sections = r.borrow().doc.sections();
        if sections.is_empty() {
            return notice("This article has no sections.", vec![]);
        }
        let top = sections.iter().map(|s| s.0).min().unwrap_or(2);
        let rows = std::iter::once(list_row("Beginning").on_tap(Msg::Section(0)).el()).chain(
            sections.into_iter().map(move |(level, title, block)| {
                // Deeper headings are set in from the left.
                let depth = level.saturating_sub(top).min(3) as usize;
                let row = list_row(format!("{}{}", "\u{2003}".repeat(depth), title))
                    .on_tap(Msg::Section(block));
                row.el()
            }),
        );
        self.list(rows.collect::<Vec<_>>().into_iter())
    }

    fn text_view(&self) -> El<Msg> {
        let sizes: Vec<String> = TextSize::ALL
            .iter()
            .map(|s| s.label().to_string())
            .collect();
        let at = TextSize::ALL
            .iter()
            .position(|s| *s == self.settings.size)
            .unwrap_or(1);
        column(vec![])
            .gap(M)
            .padding(Insets::new(M, MARGIN, 0, MARGIN))
            .push(label("Size", LABEL.color(INK_2)).lines(1).el())
            .push(segmented(sizes, at, Msg::Size).el())
            .push(label("Typeface", LABEL.color(INK_2)).lines(1).el())
            .push(segmented(vec!["Serif".into(), "Sans".into()], usize::from(!self.settings.serif), Msg::Face).el())
            .push(divider().el())
            .push(label("An encyclopedia is a reference work giving summaries of knowledge, either general or of a particular field.", self.typo().style(Kind::Para)).el())
            .spacer()
            .push(primary("Done", Msg::Back).el())
            .fixed(M as u32, spacer_el())
            .el()
    }

    // ---------------------------------------------------------------- library

    /// The download under way, stopped or failed: what the library and an edition show of it.
    fn download_card(&self) -> Option<El<Msg>> {
        match (&self.dl, &self.pending) {
            (
                Dl::Running {
                    edition, progress, ..
                },
                _,
            ) => {
                let text = if progress.checking() {
                    format!("Checking {}\u{2026}", shorten(&edition.title, 30))
                } else {
                    format!("{}: {}", shorten(&edition.title, 26), progress.text())
                };
                Some(
                    row(vec![])
                        .gap(M)
                        .cross(Cross::Center)
                        .flex(1, progress_bar(progress.fraction(), text))
                        .fixed(140, secondary("Stop", Msg::Stop).el())
                        .el(),
                )
            }
            (dl, Some(e)) => {
                let got = self.part_size(e);
                let why = match dl {
                    Dl::Failed(why) => format!("{why} "),
                    _ => String::new(),
                };
                let text = format!(
                    "{why}{}: {} of {} downloaded.",
                    shorten(&e.title, 30),
                    size_text(got),
                    size_text(e.size)
                );
                let buttons = row(vec![])
                    .gap(M)
                    .flex(1, primary("Go on", Msg::Resume).icon(Icon::Download).el())
                    .flex(1, secondary("Discard", Msg::Discard).icon(Icon::Trash).el());
                Some(
                    column(vec![])
                        .gap(S)
                        .push(label(text, BODY).lines(4).el())
                        .push(buttons.el())
                        .el(),
                )
            }
            (Dl::Failed(why), None) => Some(label(why.clone(), BODY.weight(500)).lines(4).el()),
            _ => None,
        }
    }

    fn library_view(&self) -> El<Msg> {
        let mut col = column(vec![]).gap(M).padding(Insets::new(S, 0, M, 0));
        let card = self.download_card();
        if self.books.is_empty() && card.is_none() {
            let text = self.lib_note.clone().unwrap_or_else(|| format!("No wiki is on the reader yet. Downloads are saved to {}; ZIM files you copy there yourself are found too.", self.shown(&self.dir)));
            return notice(
                text,
                vec![
                    primary("Get a wiki", Msg::OpenCatalog)
                        .icon(Icon::Download)
                        .el(),
                    secondary("Save downloads to\u{2026}", Msg::OpenPlaces).el(),
                ],
            );
        }
        if let Some(card) = card {
            col = col.push(pad(card)).push(divider().el());
        }
        let cur = self.zim_name.clone();
        let rows = self.books.iter().enumerate().map(|(i, b)| {
            let sub = match &b.broken {
                Some(why) => format!("Cannot be read: {why}"),
                None => b.facts(),
            };
            let mut row = list_row(b.title.clone())
                .subtitle(sub)
                .on_long(Msg::BookInfo(i));
            if b.broken.is_none() {
                row = row.on_tap(Msg::OpenBook(i));
            } else {
                row = row.on_tap(Msg::BookInfo(i));
            }
            if b.name == cur {
                row = row.trailing(Trailing::El(icon(Icon::Check).el()));
            }
            row.el()
        });
        let foot = self.lib_note.clone().unwrap_or_else(|| {
            format!(
                "Tap a wiki to read it, hold it for more. {} free on {}.",
                size_text(self.free_space()),
                self.place_name()
            )
        });
        col.flex(
            1,
            paged(self.list_page(), Msg::PagePrev, Msg::PageNext)
                .report(self.sink.clone())
                .items(rows.collect::<Vec<_>>())
                .el(),
        )
        .push(pad(label(foot, CAPTION).center().lines(3).el()))
        .push(self.save_to_row())
        .push(pad(secondary("Get a wiki", Msg::OpenCatalog)
            .icon(Icon::Download)
            .el()))
        .el()
    }

    fn book_view(&self, i: usize) -> El<Msg> {
        let b = &self.books[i];
        let mut col = column(vec![])
            .gap(M)
            .padding(Insets::new(M, 0, M, 0))
            .push(pad(label(b.title.clone(), HEADLINE).lines(3).el()));
        if !b.description.is_empty() {
            col = col.push(pad(label(b.description.clone(), BODY).lines(4).el()));
        }
        if let Some(why) = &b.broken {
            col = col.push(pad(label(
                format!("The file cannot be read: {why}. Delete it and download it again."),
                BODY.weight(500),
            )
            .el()));
        } else {
            col = col.push(
                list_row("Articles")
                    .trailing(Trailing::Text(thousands(b.articles.unwrap_or(0))))
                    .el(),
            );
            if let Some(d) = store::month_year(&b.date) {
                col = col.push(list_row("As of").trailing(Trailing::Text(d)).el());
            }
        }
        col = col
            .push(
                list_row("Size")
                    .trailing(Trailing::Text(size_text(b.size)))
                    .el(),
            )
            .push(list_row("File").subtitle(self.shown(&b.path)).el());
        if b.broken.is_none() {
            col = col.push(pad(primary("Read", Msg::OpenBook(i)).icon(Icon::Book).el()));
        }
        col.push(pad(secondary("Delete", Msg::AskDelete(i))
            .icon(Icon::Trash)
            .el()))
            .spacer()
            .el()
    }

    // ---------------------------------------------------------------- where downloads go

    /// The row that tells where downloads are saved and opens the choice.
    fn save_to_row(&self) -> El<Msg> {
        let row = list_row("Save downloads to")
            .trailing(Trailing::Text(shorten(&self.shown(&self.dir), 30)));
        if self.downloading() {
            row.el()
        } else {
            row.on_tap(Msg::OpenPlaces).el()
        }
    }

    fn places_view(&self) -> El<Msg> {
        let mut col = column(vec![]).padding(Insets::new(S, 0, M, 0));
        for (i, v) in self.places.iter().enumerate() {
            let free = (self.worker.free)(&v.root);
            let mut sub = format!("{} free", size_text(free));
            sub.push_str(if v.fat {
                "  \u{b7}  FAT32, files up to 4 GB"
            } else {
                "  \u{b7}  exFAT, files of any size"
            });
            let mut row = list_row(v.label.clone())
                .subtitle(sub)
                .on_tap(Msg::Place(i));
            row = if self.dir.starts_with(&v.root) && self.volume_label() == v.label {
                row.trailing(Trailing::El(icon(Icon::Check).el()))
            } else {
                row.trailing(Trailing::Chevron)
            };
            col = col.push(row.el());
        }
        let mut text = format!(
            "Downloads are saved to {} now. Pick where the folder is to be.",
            self.shown(&self.dir)
        );
        if self.places.len() < 2 {
            text.push_str(" With an SD card in the reader, the card is offered here too.");
        }
        if self.pending.is_some() {
            text.push_str(" The unfinished download is given up when the folder changes.");
        }
        col.push(padding(Insets::xy(MARGIN, M), label(text, CAPTION).center().el()).el())
            .spacer()
            .el()
    }

    fn folder_view(&self) -> El<Msg> {
        let here = self.browse == self.dir;
        let mut col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, M, 0))
            .push(pad(label(self.shown(&self.browse), TITLE).lines(2).el()));
        if self.folders.is_empty() {
            col = col
                .push(pad(label("No folders in here.", CAPTION).el()))
                .spacer();
        } else {
            let rows = self
                .folders
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    list_row(name.clone())
                        .trailing(Trailing::Chevron)
                        .on_tap(Msg::Into(i))
                        .el()
                })
                .collect::<Vec<_>>();
            col = col.flex(
                1,
                paged(self.list_page(), Msg::PagePrev, Msg::PageNext)
                    .report(self.sink.clone())
                    .items(rows)
                    .el(),
            );
        }
        let hint = if here {
            "Downloads are saved here now.".to_string()
        } else {
            "Tap a folder to look inside it.".to_string()
        };
        col = col.push(pad(label(hint, CAPTION).center().lines(1).el()));
        // A folder of its own keeps the wikis apart from books: offered where there is none.
        let own = self
            .browse
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(SUBDIR))
            || self.folders.iter().any(|f| f.eq_ignore_ascii_case(SUBDIR));
        if !own {
            col = col.push(pad(primary(
                format!("Make a \u{201c}{SUBDIR}\u{201d} folder here"),
                Msg::MakeFolder,
            )
            .icon(Icon::Plus)
            .el()));
            col = col.push(pad(secondary("Save right here", Msg::UseFolder).el()));
        } else if !here {
            col = col.push(pad(primary("Save here", Msg::UseFolder)
                .icon(Icon::Check)
                .el()));
        }
        col.el()
    }

    /// The label of the storage downloads go to.
    fn volume_label(&self) -> String {
        self.shown(&self.dir)
            .split(" / ")
            .next()
            .unwrap_or("")
            .to_string()
    }

    // ---------------------------------------------------------------- the catalogue

    fn catalog_view(&self, cx: &Ctx) -> El<Msg> {
        let lang = catalog::language_name(&self.langs, &self.settings.lang);
        let mut col = column(vec![])
            .padding(Insets::new(S, 0, M, 0))
            .push(
                list_row("Language")
                    .trailing(Trailing::Text(lang))
                    .on_tap(Msg::OpenLanguages)
                    .el(),
            )
            .push(
                list_row("Kind of wiki")
                    .trailing(Trailing::Text(
                        catalog::project_name(&self.settings.project).to_string(),
                    ))
                    .on_tap(Msg::OpenProjects)
                    .el(),
            )
            .push(self.save_to_row());
        let list = match &self.editions {
            Load::Ready(list) => list.clone(),
            Load::Failed(why) => {
                let mut buttons = vec![primary("Try again", Msg::Retry).el()];
                if cx.wifi_connected() == Some(false) {
                    buttons.push(
                        secondary("Turn on Wi-Fi", Msg::WifiOn)
                            .icon(Icon::Wifi)
                            .el(),
                    );
                }
                return col.flex(1, notice(why.clone(), buttons)).el();
            }
            _ => {
                return col
                    .flex(1, notice("Asking Kiwix what there is\u{2026}", vec![]))
                    .el()
            }
        };
        if list.is_empty() {
            let text = if self.too_large > 0 {
                self.too_large_note()
            } else {
                "Kiwix has nothing of this kind in this language. Try another.".to_string()
            };
            return col.flex(1, notice(text, vec![])).el();
        }
        let have: Vec<bool> = list.iter().map(|e| self.has_edition(e)).collect();
        let n = list.len();
        let rows = paged(self.list_page(), Msg::PagePrev, Msg::PageNext)
            .report(self.sink.clone())
            .uniform(n, ROW_H, move |_, i| {
                let e = &list[i];
                let row = list_row(e.title.clone())
                    .subtitle(e.facts())
                    .on_tap(Msg::OpenEdition(i));
                if have[i] {
                    row.trailing(Trailing::El(icon(Icon::Check).el())).el()
                } else {
                    row.trailing(Trailing::Chevron).el()
                }
            });
        let mut foot = format!(
            "{} free on {}.",
            size_text(self.free_space()),
            self.place_name()
        );
        if self.too_large > 0 {
            foot = format!("{foot} {}", self.too_large_note());
        }
        col = col
            .flex(1, rows.el())
            .push(pad(label(foot, CAPTION).center().lines(4).el()));
        col.el()
    }

    fn edition_view(&self, i: usize, e: &Edition) -> El<Msg> {
        let mut col = column(vec![])
            .gap(M)
            .padding(Insets::new(M, 0, M, 0))
            .push(pad(label(e.title.clone(), HEADLINE).lines(3).el()));
        if !e.summary.is_empty() {
            col = col.push(pad(label(e.summary.clone(), BODY).lines(4).el()));
        }
        col = col.push(
            list_row("Contents")
                .trailing(Trailing::Text(store::flavour(&e.flavour).to_string()))
                .el(),
        );
        if e.articles > 0 {
            col = col.push(
                list_row("Articles")
                    .trailing(Trailing::Text(thousands(e.articles)))
                    .el(),
            );
        }
        if let Some(d) = store::month_year(&e.date) {
            col = col.push(list_row("As of").trailing(Trailing::Text(d)).el());
        }
        col = col.push(
            list_row("Size")
                .trailing(Trailing::Text(size_text(e.size)))
                .el(),
        );
        let free = self.free_space();
        let part = self.part_size(e);
        let running = matches!(&self.dl, Dl::Running { .. });
        let this = match (&self.dl, &self.pending) {
            (Dl::Running { edition, .. }, _) => edition.url == e.url,
            (_, Some(p)) => p.url == e.url,
            _ => false,
        };
        if self.has_edition(e) {
            let at = self
                .books
                .iter()
                .position(|b| b.name == e.file_name())
                .unwrap_or(0);
            col = col
                .push(pad(primary("Read", Msg::OpenBook(at))
                    .icon(Icon::Book)
                    .el()))
                .push(pad(label("This edition is on the reader.", CAPTION)
                    .center()
                    .el()));
        } else if this {
            if let Some(card) = self.download_card() {
                col = col.push(pad(card));
            }
            if running {
                col = col.push(pad(label("The download goes on while you read. Keep the reader on Wi-Fi; if it stops, it picks up where it left off.", CAPTION).center().el()));
            }
        } else if running {
            col = col.push(pad(label(
                "Another download is under way. Stop it in the library to get this one.",
                BODY.color(INK_2),
            )
            .center()
            .el()));
        } else if e.size.saturating_sub(part) + crate::worker::SPARE > free {
            let text = format!("Not enough room: this edition needs {}, {} has {} free. Delete something first, or save downloads somewhere else.", size_text(e.size), self.place_name(), size_text(free));
            col = col.push(pad(label(text, BODY.weight(500)).el()));
        } else {
            col = col.push(pad(primary(
                format!("Download {}", size_text(e.size)),
                Msg::Download(i),
            )
            .icon(Icon::Download)
            .el()));
            if let Dl::Failed(why) = &self.dl {
                col = col.push(pad(label(why.clone(), BODY.weight(500)).el()));
            } else {
                let mut text = format!("{} free on {}.", size_text(free), self.place_name());
                if self.pending.is_some() {
                    text.push_str(" The unfinished download in the library is given up.");
                }
                col = col.push(pad(label(text, CAPTION).center().el()));
            }
        }
        col.spacer().el()
    }
}

fn progress_bar(fraction: f32, text: String) -> El<Msg> {
    progress(fraction).label(text).el()
}
