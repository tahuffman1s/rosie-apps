//! The screens around the game: the list of games, the menu of a game that is paused, the
//! save slots, the settings and the help.

use rosie_app::rosie_platform::LocalTime;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{app_frame, Ctx};

use super::{picture, InkApp, Msg, Screen};
use crate::shelf::{play_time, Game, Picture, SLOTS, SPEEDS};

/// Games on a page of the list, with and without the "Continue" card above it.
const ROWS: usize = 7;
const ROWS_UNDER_CARD: usize = 4;

fn per_page(card: bool) -> usize {
    if card {
        ROWS_UNDER_CARD
    } else {
        ROWS
    }
}

pub(super) fn pages(games: usize, card: bool) -> usize {
    games.div_ceil(per_page(card)).max(1)
}

fn pad(el: El<Msg>) -> El<Msg> {
    padding(Insets::xy(MARGIN, 0), el).el()
}

fn para(s: &str) -> El<Msg> {
    pad(label(s, BODY).lines(6).el())
}

fn heading(s: &str) -> El<Msg> {
    pad(label(s, TITLE).lines(1).el())
}

/// "12 December, 14:05" at the reader's own time.
fn when(unix: i64, offset: i32, h24: bool) -> String {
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
    let t = LocalTime::from_unix(unix, offset);
    format!(
        "{} {}, {}",
        t.day,
        MONTHS[(t.month as usize).clamp(1, 12) - 1],
        t.clock_text(h24)
    )
}

/// A white picture: an empty frame where a game's picture will be.
fn blank() -> std::rc::Rc<rosie_app::rosie_ui::canvas::GreyImage> {
    picture(vec![255; crate::core::W * crate::core::H])
}

fn notice(s: &str) -> El<Msg> {
    pad(label(s, LABEL.weight(600)).lines(3).el())
}

impl InkApp {
    pub(super) fn main_view(&mut self, cx: &Ctx) -> El<Msg> {
        let name = self
            .session
            .as_ref()
            .map_or(String::new(), |s| s.game.name.clone());
        match self.screen {
            Screen::Library => {
                let body = self.library_view();
                app_frame(cx, "Inkboy", Msg::Close, body)
            }
            Screen::Paused => {
                let body = self.paused_view();
                app_frame(cx, &name, Msg::Leave, body)
            }
            Screen::Slots(save) => {
                let body = self.slots_view(save, cx.hour24());
                app_frame(cx, if save { "Save" } else { "Load" }, Msg::Back, body)
            }
            Screen::Restart => app_frame(cx, "Start over?", Msg::Back, self.restart_view(&name)),
            Screen::Settings => app_frame(cx, "Settings", Msg::Back, self.settings_view()),
            Screen::Help => app_frame(cx, "How it works", Msg::Back, self.help_view()),
        }
    }

    fn game_row(&mut self, g: &Game) -> El<Msg> {
        let meta = self.meta(&g.key);
        let played = if meta.last_played == 0 {
            "not played yet".to_string()
        } else {
            format!("played {}", play_time(meta.seconds))
        };
        let thumb: El<Msg> = match self.shot(&g.key) {
            Some(img) => sized(Some(80), Some(72), image(img).el()).el(),
            // An empty frame where the picture will be once it has been played.
            None => sized(Some(80), Some(72), image(blank()).el()).el(),
        };
        list_row(g.name.clone())
            .subtitle(format!("{} \u{b7} {played}", g.kind()))
            .leading(thumb)
            .trailing(Trailing::Chevron)
            .on_tap(Msg::Open(g.key.clone()))
            .el()
    }

    fn library_view(&mut self) -> El<Msg> {
        let last = self.last();
        let mut col = column(vec![]);
        if let Some(n) = &self.notice {
            col = col.push(notice(n)).fixed(S as u32, spacer_el());
        }
        if let Some(g) = &last {
            let meta = self.meta(&g.key);
            let pic: El<Msg> = match self.shot(&g.key) {
                Some(img) => sized(Some(320), Some(288), image(img).el()).el(),
                None => sized(Some(320), Some(288), spacer_el()).el(),
            };
            let side = column(vec![
                label("Go on where you stopped", CAPTION).lines(1).el(),
                label(g.name.clone(), HEADLINE).lines(3).el(),
                label(
                    format!("{} \u{b7} played {}", g.kind(), play_time(meta.seconds)),
                    CAPTION,
                )
                .lines(2)
                .el(),
            ])
            .gap(S)
            .spacer()
            .push(primary("Continue", Msg::Open(g.key.clone())).el());
            let card = row(vec![])
                .fixed(320, pic)
                .flex(1, side.el())
                .gap(L)
                .padding(Insets::xy(MARGIN, M));
            col = col
                .fixed(
                    288 + 2 * M as u32,
                    tappable(card.el(), Msg::Open(g.key.clone())).el(),
                )
                .push(divider().inset(MARGIN).el());
        }
        if self.own_games() == 0 {
            col = col
                .fixed(M as u32, spacer_el())
                .push(pad(label("Put your games on the reader", HEADLINE).lines(2).el()))
                .fixed(S as u32, spacer_el())
                .push(para("Inkboy plays Game Boy and Game Boy Color games from files you own, ending in .gb or .gbc. It comes without any."))
                .fixed(S as u32, spacer_el())
                .push(para("Connect the reader to a computer and copy the files into its books folder, in any folder you like. Then tap \u{201c}Look again\u{201d}."))
                .fixed(S as u32, spacer_el())
                .push(para("Until then, the practice room below lets you try the buttons."))
                .fixed(M as u32, spacer_el())
                .push(divider().inset(MARGIN).el());
        }
        let per = per_page(last.is_some());
        let (range, pages) = page_range(self.games.len(), per, self.page);
        let shown: Vec<Game> = self.games[range].to_vec();
        for g in &shown {
            let r = self.game_row(g);
            col = col.push(r);
        }
        col = col.spacer();
        if pages > 1 {
            let p = self.page.min(pages - 1);
            col = col.push(pad(pager(
                p,
                pages,
                Msg::Page(p.saturating_sub(1)),
                Msg::Page(p + 1),
            )
            .el()));
        }
        let foot = row(vec![])
            .flex(1, secondary("How it works", Msg::Help).el())
            .flex(1, secondary("Settings", Msg::Settings).el())
            .flex(1, secondary("Look again", Msg::Rescan).el())
            .gap(M);
        col.fixed(M as u32, spacer_el())
            .push(pad(foot.el()))
            .padding(Insets::new(S, 0, L, 0))
            .el()
    }

    fn paused_view(&mut self) -> El<Msg> {
        let Some(s) = self.session.as_ref() else {
            return pad(label("No game is open.", BODY).center().el());
        };
        let speed = self.settings.speed;
        let mut col = column(vec![]);
        if let Some(n) = s.note.as_ref().or(self.notice.as_ref()) {
            col = col.push(notice(n)).fixed(S as u32, spacer_el());
        }
        let pic = sized(Some(400), Some(360), image(picture(s.shot())).el());
        col.push(center(pic.el()).el())
            .fixed(L as u32, spacer_el())
            .push(pad(primary("Resume", Msg::Resume).el()))
            .fixed(M as u32, spacer_el())
            .push(pad(row(vec![]).flex(1, secondary("Save", Msg::Slots(true)).el()).flex(1, secondary("Load", Msg::Slots(false)).el()).gap(M).el()))
            .fixed(M as u32, spacer_el())
            .push(list_row("Fast forward").subtitle(format!("Runs the game at {speed} times its speed, to get through slow parts.")).trailing(Trailing::Toggle(s.fast)).on_tap(Msg::ToggleFast).el())
            .push(list_row("Start over").subtitle("Switches the game off and on again.").trailing(Trailing::Chevron).on_tap(Msg::AskRestart).el())
            .push(list_row("Settings").trailing(Trailing::Chevron).on_tap(Msg::Settings).el())
            .push(list_row("Back to the games").trailing(Trailing::Chevron).on_tap(Msg::Leave).el())
            .spacer()
            .push(pad(label("Your place is kept by itself whenever you leave the game, close Inkboy or let the reader sleep.", CAPTION).center().lines(2).el()))
            .padding(Insets::new(S, 0, L, 0))
            .el()
    }

    fn slots_view(&mut self, save: bool, h24: bool) -> El<Msg> {
        let Some(s) = self.session.as_ref() else {
            return pad(label("No game is open.", BODY).center().el());
        };
        let intro = if save {
            "Keep this moment in a slot, to come back to it whenever you like. Saving replaces what the slot holds."
        } else {
            "Go back to a moment you kept. The game goes on from there at once."
        };
        let mut col = column(vec![]);
        if let Some(n) = &self.notice {
            col = col.push(notice(n)).fixed(S as u32, spacer_el());
        }
        col = col.push(para(intro)).fixed(M as u32, spacer_el());
        for n in 0..SLOTS {
            let at = s.meta.slots[n];
            let thumb: El<Msg> = match s.slot_shot(n).filter(|_| at.is_some()) {
                Some(grey) => sized(Some(160), Some(144), image(picture(grey)).el()).el(),
                None => sized(Some(160), Some(144), image(blank()).el()).el(),
            };
            let text = match at {
                Some(t) => format!("Saved {}", when(t, self.utc_offset, h24)),
                None => "Empty".into(),
            };
            let mut r = list_row(format!("Slot {}", n + 1))
                .title_style(TITLE)
                .subtitle(text)
                .leading(thumb);
            if save || at.is_some() {
                r = r.trailing(Trailing::Chevron).on_tap(Msg::Slot(n));
            }
            col = col.push(r.el());
        }
        col.spacer()
            .push(pad(secondary("Back", Msg::Back).el()))
            .padding(Insets::new(S, 0, L, 0))
            .el()
    }

    fn restart_view(&self, name: &str) -> El<Msg> {
        column(vec![
            para(&format!("{name} will start from the beginning, as if switched off and on again.")),
            para("What you saved inside the game itself stays, and so do your three slots. Only the moment you are at now is given up."),
        ])
        .gap(M)
        .fixed(L as u32, spacer_el())
        .push(pad(primary("Start over", Msg::Restart).el()))
        .push(pad(secondary("Keep playing", Msg::Back).el()))
        .padding(Insets::new(M, 0, L, 0))
        .el()
    }

    fn settings_view(&self) -> El<Msg> {
        let set = &self.settings;
        let choice = |title: &str, sub: &str, seg: El<Msg>| -> El<Msg> {
            column(vec![
                label(title, BODY).lines(1).el(),
                label(sub, CAPTION).lines(3).el(),
                seg,
            ])
            .gap(S)
            .padding(Insets::xy(MARGIN, M))
            .el()
        };
        let pic = segmented(
            vec!["Quick".into(), "Four greys".into()],
            (set.picture == Picture::Greys) as usize,
            Msg::Picture,
        )
        .el();
        let speed_at = SPEEDS.iter().position(|s| *s == set.speed).unwrap_or(1);
        let speed = segmented(
            SPEEDS.iter().map(|s| format!("\u{d7}{s}")).collect(),
            speed_at,
            Msg::Speed,
        )
        .el();
        column(vec![
            choice(
                "Picture while things move",
                "Quick draws in black and white dots and keeps up best. Four greys is clearer and slower. Either way the picture turns to clean greys as soon as it stands still.",
                pic,
            ),
            divider().inset(MARGIN).el(),
            choice("Fast forward", "How much faster the game runs while \u{201c}Fast\u{201d} is on.", speed),
            divider().inset(MARGIN).el(),
            list_row("Page keys press A and B").subtitle("Forward is A, back is B: handy for long talks.").trailing(Trailing::Toggle(set.page_keys)).on_tap(Msg::PageKeys).el(),
        ])
        .padding(Insets::new(S, 0, L, 0))
        .el()
    }

    fn help_view(&self) -> El<Msg> {
        column(vec![
            heading("Your games"),
            para("Copy game files you own (.gb and .gbc) into the reader\u{2019}s books folder from a computer, then tap \u{201c}Look again\u{201d} in the list. A save file (.sav) lying next to a game is picked up the first time you play it."),
            heading("Playing"),
            para("The buttons are below the picture. Keep a finger on a direction to keep walking; slide it to turn. Two fingers press two buttons."),
            para("Tap the picture, or \u{201c}Menu\u{201d}, to stop. The page keys press A and B. A USB keyboard works too: arrows, X for A, Z for B, Enter for Start, Backspace for Select."),
            heading("The screen"),
            para("An e-ink panel shows a few pictures a second, not sixty. While things move the picture is drawn roughly; when it stands still it turns sharp. Games played in turns suit it best, games of quick reflexes least."),
            para("\u{201c}Fast\u{201d} runs the game several times quicker, for long walks and slow talks. There is no sound: the reader has no speaker."),
            heading("Saving"),
            para("You never have to. Your place is kept when you leave, and you go on from it. Saving inside the game works as it always did, and three slots in the menu keep moments to come back to."),
        ])
        .gap(S)
        .padding(Insets::new(S, 0, L, 0))
        .el()
    }
}
