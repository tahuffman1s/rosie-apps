//! The screens.

use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{app_frame, Ctx};

use super::widgets::{bars, board, strip, tiles};
use super::{Mode, Msg, Screen, WordApp, DAILY};
use crate::game::{Game, Mark, State, MAX_GUESSES};
use crate::words::LENGTHS;

fn pad(el: El<Msg>) -> El<Msg> {
    padding(Insets::xy(MARGIN, 0), el).el()
}

fn guesses(n: usize) -> String {
    if n == 1 {
        "1 guess".into()
    } else {
        format!("{n} guesses")
    }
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

impl WordApp {
    pub(super) fn main_view(&mut self, cx: &Ctx) -> El<Msg> {
        match self.screen {
            Screen::Home => app_frame(cx, "Hidden Word", Msg::Close, self.home_view()),
            Screen::Game => {
                let title = match (self.mode, self.game().and_then(|g| g.day)) {
                    (Mode::Daily, Some(day)) => {
                        format!("Word of the day \u{b7} {}", date_text(day))
                    }
                    (Mode::Daily, None) => "Word of the day".into(),
                    (Mode::Practice, _) => "Practice".into(),
                };
                let body = self.game_view(cx);
                app_frame(cx, &title, Msg::Back, body)
            }
            Screen::Stats => app_frame(cx, "Statistics", Msg::Back, self.stats_view()),
            Screen::Help => app_frame(cx, "How to play", Msg::Back, self.help_view()),
        }
    }

    /// How today's word stands, for the start screen.
    fn daily_status(&self) -> String {
        if self.clock_read && self.today.is_none() {
            return "Set the date and time in Rosie\u{2019}s settings to play it.".into();
        }
        match self.todays() {
            None => "A new word every day, the same for everyone.".into(),
            Some(g) => match g.state() {
                State::Playing if g.guesses.is_empty() => "Started. Six guesses to find it.".into(),
                State::Playing => format!(
                    "In progress: {} of {MAX_GUESSES} guesses made.",
                    g.guesses.len()
                ),
                State::Won => format!(
                    "Solved in {}. A new word comes tomorrow.",
                    guesses(g.guesses.len())
                ),
                State::Lost => "Not found today. A new word comes tomorrow.".into(),
            },
        }
    }

    fn home_view(&self) -> El<Msg> {
        let len = self.save.length;
        let practice = match self.practice_going() {
            Some(g) if !g.guesses.is_empty() => format!(
                "Go on: {} of {MAX_GUESSES} guesses made, {len} letters.",
                g.guesses.len()
            ),
            _ => format!("A random word of {len} letters, as often as you like."),
        };
        let pick = LENGTHS.iter().position(|l| *l == len).unwrap_or(1);
        let lengths = row(vec![])
            .flex(
                1,
                column(vec![
                    label("Practice word length", BODY).lines(1).el(),
                    label(format!("The word of the day has {DAILY} letters."), CAPTION)
                        .lines(1)
                        .el(),
                ])
                .gap(2)
                .el(),
            )
            .fixed(
                300,
                segmented(
                    LENGTHS.iter().map(|l| l.to_string()).collect(),
                    pick,
                    Msg::Length,
                )
                .el(),
            )
            .gap(M)
            .cross(Cross::Center)
            .padding(Insets::xy(MARGIN, M));
        column(vec![
            list_row("Word of the day")
                .title_style(TITLE)
                .subtitle(self.daily_status())
                .trailing(Trailing::Chevron)
                .on_tap(Msg::Daily)
                .el(),
            list_row("Practice")
                .title_style(TITLE)
                .subtitle(practice)
                .trailing(Trailing::Chevron)
                .on_tap(Msg::Practice)
                .el(),
            lengths.el(),
            divider().inset(MARGIN).el(),
            list_row("Hard mode")
                .subtitle("Letters you have found must be used in the guesses that follow.")
                .trailing(Trailing::Toggle(self.save.hard))
                .on_tap(Msg::ToggleHard)
                .el(),
            list_row("Statistics")
                .trailing(Trailing::Chevron)
                .on_tap(Msg::Stats)
                .el(),
            list_row("How to play")
                .trailing(Trailing::Chevron)
                .on_tap(Msg::Help)
                .el(),
        ])
        .spacer()
        .push(pad(label(
            "Played on the reader, without a connection. Word lists from SCOWL.",
            CAPTION,
        )
        .center()
        .el()))
        .padding(Insets::new(S, 0, L, 0))
        .el()
    }

    fn game_view(&self, cx: &Ctx) -> El<Msg> {
        let Some(game) = self.game() else {
            return pad(label("No round is open.", BODY).center().el());
        };
        let over = game.state() != State::Playing;
        let line = match (&self.note, over) {
            (Some(note), _) => label(note.clone(), LABEL.weight(700)),
            (None, true) => label("", LABEL),
            (None, false) => {
                let hard = if self.save.hard {
                    " \u{b7} Hard mode"
                } else {
                    ""
                };
                label(
                    format!(
                        "Find the word of {} letters. Guess {} of {MAX_GUESSES}{hard}",
                        game.len(),
                        game.guesses.len() + 1
                    ),
                    LABEL.color(INK_2),
                )
            }
        };
        let mut col = column(vec![])
            .fixed(40, pad(line.center().lines(1).el()))
            .push(pad(board(game, &self.entry).el()));
        if over {
            return col.flex(1, self.result_view(game)).el();
        }
        col = col.fixed(M as u32, spacer_el()).push(pad(strip(game).el()));
        if cx.has_keyboard() {
            // A USB keyboard types; nothing to show but how to send the guess.
            col.spacer()
                .push(pad(label("Type your guess and press Enter.", CAPTION)
                    .center()
                    .el()))
                .fixed(L as u32, spacer_el())
                .el()
        } else if self.kb_open {
            col.spacer()
                .push(keyboard(self.kb, Msg::Key).enter_label("Guess").el())
                .el()
        } else {
            col.spacer()
                .push(pad(secondary("Show the keyboard", Msg::ShowKeyboard).el()))
                .fixed(L as u32, spacer_el())
                .el()
        }
    }

    /// What is under the board when the round is over.
    fn result_view(&self, game: &Game) -> El<Msg> {
        let word = game.answer.to_uppercase();
        let (head, sub) = match game.state() {
            State::Won => (
                format!("Solved in {}", guesses(game.guesses.len())),
                format!("The word is {word}."),
            ),
            _ => ("Not this time".to_string(), format!("The word was {word}.")),
        };
        let mut col = column(vec![
            label(head, HEADLINE).center().lines(1).el(),
            label(sub, BODY).center().lines(1).el(),
        ])
        .gap(S);
        if game.day.is_some() {
            let s = &self.save.daily_stats;
            let streak = s.streak_on(self.today);
            let days = if streak == 1 {
                "1 day".to_string()
            } else {
                format!("{streak} days")
            };
            col = col.push(
                label(
                    format!("Days in a row: {days} \u{b7} Best: {}", s.best),
                    CAPTION,
                )
                .center()
                .lines(1)
                .el(),
            );
        }
        col = col.fixed(S as u32, spacer_el());
        match &self.meaning {
            Some(m) => {
                col = col
                    .push(label(m.text.clone(), BODY_SERIF).lines(5).el())
                    .push(label(m.source.clone(), CAPTION).lines(1).el());
            }
            None if !self.has_dictionary => {
                col = col.push(label("Install WordNet or GCIDE with the Dictionaries app to read what the word means here.", CAPTION).center().el());
            }
            None => {}
        }
        let next = match self.mode {
            Mode::Daily => primary("Practice", Msg::Practice),
            Mode::Practice => primary("Next word", Msg::Next),
        };
        col.spacer()
            .push(
                row(vec![])
                    .flex(1, secondary("Statistics", Msg::Stats).el())
                    .flex(1, next.el())
                    .gap(M)
                    .el(),
            )
            .padding(Insets::new(L, MARGIN, L, MARGIN))
            .el()
    }

    fn stats_view(&self) -> El<Msg> {
        let tab = self.stats_tab.min(1);
        let s = self.stats(tab);
        let streak = if tab == 0 {
            s.streak_on(self.today)
        } else {
            s.streak
        };
        let number = |value: String, name: &str| {
            column(vec![
                label(value, DISPLAY).center().lines(1).el(),
                label(name, CAPTION).center().lines(1).el(),
            ])
            .gap(XS)
            .el()
        };
        let numbers = row(vec![])
            .flex(1, number(s.played.to_string(), "Played"))
            .flex(1, number(format!("{}%", s.percent()), "Won"))
            .flex(
                1,
                number(
                    streak.to_string(),
                    if tab == 0 {
                        "Days in a row"
                    } else {
                        "Wins in a row"
                    },
                ),
            )
            .flex(1, number(s.best.to_string(), "Best"))
            .cross(Cross::Start);
        let mut col = column(vec![
            segmented(
                vec!["Word of the day".into(), "Practice".into()],
                tab,
                Msg::StatsTab,
            )
            .el(),
            numbers.el(),
            label("Guesses needed", TITLE).el(),
            bars(s.dist).el(),
        ])
        .gap(XL);
        if s.played == 0 {
            col = col.push(label("Nothing played yet.", CAPTION).center().el());
        }
        col.padding(Insets::xy(MARGIN, L)).el()
    }

    fn help_view(&self) -> El<Msg> {
        use Mark::*;
        let legend = |mark: Mark, text: &str| {
            row(vec![])
                .fixed(60, tiles(&[("a", &[mark])]).el())
                .flex(1, label(text, BODY).el())
                .gap(M)
                .cross(Cross::Center)
                .el()
        };
        column(vec![
            label(format!("Find the hidden word in {MAX_GUESSES} guesses. Every guess must be a real word. After each guess the tiles show how close it was:"), BODY).el(),
            tiles(&[("stone", &[Miss, Near, Miss, Miss, Hit])]).el(),
            legend(Hit, "Black: the letter is in the word, in this place."),
            legend(Near, "Grey: the letter is in the word, in another place."),
            legend(Miss, "White: the letter is not in the word."),
            label("A letter can be in the word more than once; it is marked as often as the word has it. The letters under the board show what you have learnt about each one.", BODY).el(),
            label(format!("The word of the day has {DAILY} letters and is the same for everyone on the same day. Practice words have 4 to 7 letters and never run out. In hard mode, a letter you have found must be used in every guess that follows, a black one in its place."), BODY).el(),
        ])
        .gap(L)
        .padding(Insets::xy(MARGIN, L))
        .el()
    }
}
