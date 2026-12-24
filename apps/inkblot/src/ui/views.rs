//! The screens.

use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{app_frame, Ctx};

use super::widgets::{board_view, draft, frame, ink};
use super::{InkApp, Msg, Round, Screen, Which};
use crate::grid::{Board, Picture};
use crate::{blot, puzzles};

/// Side of a picture's frame in the gallery, and of the picture in it.
const FRAME: u32 = 124;
const THUMB: u32 = 100;

fn pad(el: El<Msg>) -> El<Msg> {
    padding(Insets::xy(MARGIN, 0), el).el()
}

/// "12 December" for a day number (days since 1970-01-01).
fn date_text(day: i64) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let t = rosie_app::rosie_platform::LocalTime::from_unix(day * 86_400, 0);
    format!("{} {}", t.day, MONTHS[(t.month as usize).clamp(1, 12) - 1])
}

impl InkApp {
    pub(super) fn main_view(&mut self, cx: &Ctx) -> El<Msg> {
        match (self.screen, &self.round) {
            (Screen::Gallery, _) => app_frame(cx, "Pictures", Msg::Back, self.gallery_view()),
            (Screen::Help, _) => app_frame(cx, "How to play", Msg::Back, help_view()),
            (Screen::Play, Some(r)) => {
                let title = match r.which {
                    Which::Picture(i) => format!("Picture {}", i + 1),
                    Which::Daily => match self.save.daily.as_ref().and_then(|d| d.day) {
                        Some(day) => format!("Blot of the day \u{b7} {}", date_text(day)),
                        None => "Blot of the day".into(),
                    },
                    Which::Blot => "Ink blot".into(),
                };
                let body = if r.over {
                    self.over_view(r)
                } else {
                    self.play_view(r)
                };
                app_frame(cx, &title, Msg::Back, body)
            }
            _ => app_frame(cx, "Inkblot", Msg::Back, self.home_view()),
        }
    }

    fn home_view(&self) -> El<Msg> {
        let daily = match self.todays() {
            _ if self.clock_read && self.today.is_none() => {
                "Set the date and time in Rosie\u{2019}s settings to play it.".into()
            }
            None => "A new one every day, the same for everyone.".into(),
            Some(r) if r.solved => format!("Solved: {}.", blot::reading(r.seed).to_lowercase()),
            Some(_) => "In progress.".to_string(),
        };
        let blots = match self.blot_going() {
            Some(_) => "Go on with the one you began.",
            None => "Made as you ask for them. They never run out.",
        };
        let (solved, all) = (self.save.pictures_solved(), puzzles::all().len());
        let shown = self
            .todays()
            .filter(|r| r.solved)
            .map_or(20_799, |r| r.day.unwrap_or(0));
        column(vec![
            list_row("Pictures")
                .title_style(TITLE)
                .subtitle(format!("{solved} of {all} found."))
                .trailing(Trailing::Chevron)
                .on_tap(Msg::Gallery)
                .el(),
            list_row("Blot of the day")
                .title_style(TITLE)
                .subtitle(daily)
                .trailing(Trailing::Chevron)
                .on_tap(Msg::Daily)
                .el(),
            list_row("Ink blots")
                .title_style(TITLE)
                .subtitle(blots)
                .trailing(Trailing::Chevron)
                .on_tap(Msg::Blot)
                .el(),
            list_row("How to play")
                .trailing(Trailing::Chevron)
                .on_tap(Msg::Help)
                .el(),
        ])
        .spacer()
        .push(ink(&blot::blot(blot::day_seed(shown)), 360).el())
        .spacer()
        .push(pad(label(self.counts(), CAPTION).center().el()))
        .padding(Insets::new(S, 0, L, 0))
        .el()
    }

    fn counts(&self) -> String {
        match (self.save.dailies_solved, self.save.blots_solved) {
            (0, 0) => "Played on the reader, without a connection.".into(),
            (d, b) => format!("Blots of the day solved: {d} \u{b7} Other blots: {b}"),
        }
    }

    fn gallery_view(&self) -> El<Msg> {
        let items = puzzles::all().iter().enumerate().map(|(i, (name, p))| {
            let saved = self.save.pictures.get(*name);
            let begun = saved
                .and_then(|r| Board::from_text(&r.marks, p.size))
                .filter(|b| !b.is_blank());
            let (inside, title): (Option<El<Msg>>, &str) = match (saved, begun) {
                (Some(r), _) if r.solved => (Some(ink(p, THUMB).el()), name),
                (_, Some(b)) => (Some(draft(&b, THUMB).el()), "Begun"),
                _ => (None, if p.size <= 5 { "Small" } else { " " }),
            };
            let number = inside.is_none().then_some(i + 1);
            let mut layers = vec![frame(number, FRAME).el()];
            layers.extend(inside);
            // "A cat" is "Cat" under its picture.
            let short = title
                .split_once(' ')
                .filter(|(a, _)| matches!(*a, "A" | "An"))
                .map_or(title.to_string(), |(_, rest)| {
                    rest[..1].to_uppercase() + &rest[1..]
                });
            tappable(
                column(vec![
                    overlay(layers).el(),
                    label(short, CAPTION).center().lines(1).el(),
                ])
                .gap(2)
                .el(),
                Msg::Open(i),
            )
            .el()
        });
        column(vec![grid(5, S, M, items.collect()).el()])
            .padding(Insets::new(S, MARGIN, 0, MARGIN))
            .el()
    }

    fn play_view(&self, r: &Round) -> El<Msg> {
        let n = r.picture.size;
        let line = match &r.hint {
            Some(h) => label(h.text(), LABEL.weight(700)),
            None => label(
                format!("{n} by {n} squares. Hold a square for the other mark."),
                LABEL.color(INK_2),
            ),
        };
        let undo = if self.can_undo() {
            secondary("Undo", Msg::Undo).el()
        } else {
            label("", LABEL).el()
        };
        column(vec![])
            .fixed(48, pad(line.center().lines(1).el()))
            .spacer()
            .push(pad(board_view(
                &r.picture,
                &r.board,
                r.hint.map(|h| h.line),
                Msg::Tap,
                Msg::Long,
                Msg::CrossLine,
            )
            .el()))
            .spacer()
            .push(pad(segmented(
                vec!["Fill".into(), "Cross out".into()],
                usize::from(self.crossing),
                Msg::Tool,
            )
            .el()))
            .push(pad(row(vec![])
                .flex(1, undo)
                .flex(1, secondary("Hint", Msg::Hint).el())
                .gap(M)
                .el()))
            .gap(M)
            .padding(Insets::new(0, 0, L, 0))
            .el()
    }

    fn over_view(&self, r: &Round) -> El<Msg> {
        let (head, sub, next) = match (r.which, self.seed()) {
            (Which::Picture(i), _) => {
                let left = puzzles::all().len() - self.save.pictures_solved();
                let sub = match left {
                    0 => "That was the last one. The gallery is complete.".to_string(),
                    1 => "One picture is still to be found.".into(),
                    n => format!("{n} pictures are still to be found."),
                };
                // The next one not found yet, from here on and round again.
                let all = puzzles::all();
                let open = |j: &usize| !self.save.pictures.get(all[*j].0).is_some_and(|r| r.solved);
                let next = (1..all.len()).map(|k| (i + k) % all.len()).find(open);
                (
                    all[i].0.to_string(),
                    sub,
                    next.map_or(primary("Pictures", Msg::Back), |j| {
                        primary("Next picture", Msg::Open(j))
                    }),
                )
            }
            (_, seed) => (
                blot::reading(seed.unwrap_or(0)),
                "\u{2026}or that is what your reader sees. What do you see?".into(),
                primary("Another blot", Msg::NextBlot),
            ),
        };
        column(vec![])
            .spacer()
            .push(ink(&r.picture, 560).el())
            .spacer()
            .push(label(head, HEADLINE).center().lines(2).el())
            .push(label(sub, BODY).center().lines(2).el())
            .spacer()
            .push(
                row(vec![])
                    .flex(1, secondary("Play again", Msg::Again).el())
                    .flex(1, next.el())
                    .gap(M)
                    .el(),
            )
            .gap(S)
            .padding(Insets::new(L, MARGIN, L, MARGIN))
            .el()
    }
}

fn help_view() -> El<Msg> {
    let p = Picture::parse([".#.#.", "#####", "#####", ".###.", "..#.."]).expect("a picture");
    // Half solved: the first three rows are done.
    let b = Board::from_text("x#x#x##########..........", 5).expect("a board");
    let nothing = |_: usize| Msg::Help;
    column(vec![
        label("Find the squares that are black. The numbers say how long the runs of black squares in a row or column are, in order, with at least one white square between two runs.", BODY).el(),
        board_view(&p, &b, None, nothing, nothing, |_| Msg::Help).el(),
        label("Tap a square to fill it, tap again to wipe it. Cross out squares you know are white. Holding a square puts the other mark, and the page keys change the tool.", BODY).el(),
        label("Numbers turn pale when their line has the right runs. Tap pale numbers to cross out the rest of the line.", BODY).el(),
        label("You never have to guess: some line always tells what comes next. Hint shows which one, and pressed again, what it tells.", BODY).el(),
    ])
    .gap(M)
    .padding(Insets::new(S, MARGIN, S, MARGIN))
    .el()
}
