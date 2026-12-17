//! The screens around the game: the list of games, the menu of a game that is paused, the
//! save slots, the settings and the help. All of it in the square dots of `kit`.

use rosie_app::rosie_platform::LocalTime;
use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::ui::app_status_bar;
use rosie_app::Ctx;

use super::kit::*;
use super::{picture, InkApp, Msg, Screen};
use crate::pixel;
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
    pad(ptext(s, 2).lines(8).el())
}

fn heading(s: &str) -> El<Msg> {
    pad(ptext(format!("\u{25b6} {}", s.to_uppercase()), 3)
        .bold()
        .lines(1)
        .el())
}

/// "12 DECEMBER, 14:05" at the reader's own time.
fn when(unix: i64, offset: i32, h24: bool) -> String {
    const MONTHS: [&str; 12] = [
        "JANUARY",
        "FEBRUARY",
        "MARCH",
        "APRIL",
        "MAY",
        "JUNE",
        "JULY",
        "AUGUST",
        "SEPTEMBER",
        "OCTOBER",
        "NOVEMBER",
        "DECEMBER",
    ];
    let t = LocalTime::from_unix(unix, offset);
    format!(
        "{} {}, {}",
        t.day,
        MONTHS[(t.month as usize).clamp(1, 12) - 1],
        t.clock_text(h24).to_uppercase()
    )
}

/// Something to tell, in a box with a mark.
fn notice(s: &str) -> El<Msg> {
    let line = row(vec![])
        .fixed(36, sprite(&pixel::ALERT, 4).el())
        .flex(1, ptext(s, 2).lines(3).el())
        .gap(M)
        .cross(Cross::Center);
    pad(panel(line.el()).el())
}

/// A game grows a level with every half hour it is played.
pub(super) fn level(seconds: u64) -> u64 {
    (1 + seconds / 1800).min(99)
}

fn kind(g: &Game) -> &'static str {
    match (&g.path, g.color) {
        (None, _) => "BUILT IN",
        (_, true) => "GB COLOR",
        (_, false) => "GAME BOY",
    }
}

fn played(seconds: u64) -> String {
    format!(
        "LV {} \u{b7} {}",
        level(seconds),
        play_time(seconds).to_uppercase()
    )
}

/// Said under the list, a different one on every page.
const TIPS: [&str; 6] = [
    "TIP: games played in turns look best on paper.",
    "TIP: tap the picture to pause. Your place is always kept.",
    "TIP: FAST gets you through long walks and slow talks.",
    "TIP: the page keys press A and B.",
    "TIP: three files in the pause menu keep moments for later.",
    "TIP: two fingers press two buttons.",
];

/// The whole screen: Rosie's strip, the banner, and the screen itself.
fn screen(cx: &Ctx, title: &str, side: String, close: Msg, body: El<Msg>) -> El<Msg> {
    column(vec![])
        .fixed(STATUS_H, app_status_bar(cx).el())
        .fixed(BANNER, banner(title, side, close).el())
        .flex(1, body)
        .el()
}

impl InkApp {
    pub(super) fn main_view(&mut self, cx: &Ctx) -> El<Msg> {
        let name = self
            .session
            .as_ref()
            .map_or(String::new(), |s| s.game.name.clone());
        let none = String::new;
        match self.screen {
            Screen::Library => {
                let own = self.own_games();
                let side = match own {
                    0 => none(),
                    1 => "1 GAME".into(),
                    n => format!("{n} GAMES"),
                };
                let body = self.library_view();
                screen(cx, "INKBOY", side, Msg::Close, body)
            }
            Screen::Paused => {
                let body = self.paused_view();
                screen(cx, "PAUSE", none(), Msg::Leave, body)
            }
            Screen::Slots(save) => {
                let body = self.slots_view(save, cx.hour24());
                let title = if save { "SAVE" } else { "LOAD" };
                screen(cx, title, none(), Msg::Back, body)
            }
            Screen::Restart => {
                let body = self.restart_view(&name);
                screen(cx, "START OVER?", none(), Msg::Back, body)
            }
            Screen::Settings => screen(cx, "OPTIONS", none(), Msg::Back, self.settings_view()),
            Screen::Help => screen(cx, "HOW TO PLAY", none(), Msg::Back, self.help_view()),
        }
    }

    fn game_row(&mut self, g: &Game) -> El<Msg> {
        let meta = self.meta(&g.key);
        let mut r = prow(g.name.clone())
            .thumb(self.shot(&g.key), "?", 80, 72)
            .trail(Trail::Arrow)
            .on_tap(Msg::Open(g.key.clone()));
        r = if meta.last_played == 0 {
            r.tag("NEW").sub(kind(g))
        } else {
            r.sub(format!("{} \u{b7} {}", kind(g), played(meta.seconds)))
        };
        r.el()
    }

    fn library_view(&mut self) -> El<Msg> {
        let last = self.last();
        let mut col = column(vec![]);
        if let Some(n) = &self.notice {
            col = col.push(notice(n)).fixed(S as u32, spacer_el());
        }
        if let Some(g) = &last {
            let meta = self.meta(&g.key);
            let side = column(vec![
                ptext("CONTINUE?", 2).grey(INK_2).lines(1).el(),
                ptext(g.name.clone(), 3).bold().lines(3).el(),
                ptext(kind(g), 2).grey(INK_2).lines(1).el(),
                ptext(played(meta.seconds), 2).grey(INK_2).lines(1).el(),
            ])
            .gap(M)
            .spacer()
            .push(
                pbutton("\u{25b6} CONTINUE", Msg::Open(g.key.clone()))
                    .primary()
                    .el(),
            );
            let card = row(vec![])
                .fixed(320, shot(self.shot(&g.key), "?").el())
                .flex(1, side.el())
                .gap(L);
            let card = sized(None, Some(288), card.el());
            col = col
                .push(pad(tappable(
                    panel(card.el()).el(),
                    Msg::Open(g.key.clone()),
                )
                .el()))
                .fixed(S as u32, spacer_el());
        }
        if self.own_games() == 0 {
            let words = column(vec![
                ptext("INSERT GAME", 4).bold().lines(1).el(),
                ptext("Inkboy plays Game Boy and Game Boy Color games from files you own, ending in .gb or .gbc. It comes without any.", 2).lines(6).el(),
            ])
            .gap(M);
            let top = row(vec![])
                .fixed(96, sprite(&pixel::CART, 8).el())
                .flex(1, words.el())
                .gap(L);
            let all = column(vec![
                top.el(),
                ptext("Connect the reader to a computer and copy the files into its books folder, in any folder you like. Then tap LOOK AGAIN.", 2).lines(6).el(),
                ptext("Until then, the practice room below lets you try the buttons.", 2).lines(3).el(),
            ])
            .gap(M);
            col = col
                .push(pad(panel(all.el()).el()))
                .fixed(S as u32, spacer_el());
        }
        let per = per_page(last.is_some());
        let (range, pages) = page_range(self.games.len(), per, self.page);
        let shown: Vec<Game> = self.games[range].to_vec();
        for g in &shown {
            let r = self.game_row(g);
            col = col.push(r);
        }
        col = col.spacer();
        let p = self.page.min(pages - 1);
        if pages > 1 {
            col = col.push(pad(ppager(
                p,
                pages,
                Msg::Page(p.saturating_sub(1)),
                Msg::Page(p + 1),
            )
            .el()));
        }
        let tip = TIPS[(p + self.games.len()) % TIPS.len()];
        let foot = row(vec![])
            .flex(1, pbutton("HOW TO PLAY", Msg::Help).el())
            .flex(1, pbutton("OPTIONS", Msg::Settings).el())
            .flex(1, pbutton("LOOK AGAIN", Msg::Rescan).el())
            .gap(M);
        col.fixed(S as u32, spacer_el())
            .push(pad(ptext(tip, 2).grey(INK_2).centre().lines(2).el()))
            .fixed(M as u32, spacer_el())
            .push(pad(foot.el()))
            .padding(Insets::new(S, 0, L, 0))
            .el()
    }

    fn paused_view(&mut self) -> El<Msg> {
        let Some(s) = self.session.as_ref() else {
            return pad(ptext("No game is open.", 2).centre().el());
        };
        let speed = self.settings.speed;
        let mut col = column(vec![]);
        if let Some(n) = s.note.as_ref().or(self.notice.as_ref()) {
            col = col.push(notice(n)).fixed(S as u32, spacer_el());
        }
        let pic = sized(
            Some(400),
            Some(360),
            shot(Some(picture(s.shot())), "?").el(),
        );
        let buttons = row(vec![])
            .flex(1, pbutton("SAVE", Msg::Slots(true)).el())
            .flex(1, pbutton("LOAD", Msg::Slots(false)).el())
            .gap(M);
        col.push(center(pic.el()).el())
            .fixed(M as u32, spacer_el())
            .push(pad(ptext(s.game.name.clone(), 3).bold().centre().lines(1).el()))
            .fixed(M as u32, spacer_el())
            .push(pad(pbutton("\u{25b6} RESUME", Msg::Resume).primary().el()))
            .fixed(M as u32, spacer_el())
            .push(pad(buttons.el()))
            .fixed(S as u32, spacer_el())
            .push(
                prow("FAST FORWARD")
                    .sub(format!("\u{d7}{speed} speed, to get through the slow parts."))
                    .trail(Trail::Switch(s.fast))
                    .on_tap(Msg::ToggleFast)
                    .el(),
            )
            .push(
                prow("START OVER")
                    .sub("Switches the game off and on again.")
                    .trail(Trail::Arrow)
                    .on_tap(Msg::AskRestart)
                    .el(),
            )
            .push(prow("OPTIONS").trail(Trail::Arrow).on_tap(Msg::Settings).el())
            .push(prow("BACK TO THE GAMES").trail(Trail::Arrow).on_tap(Msg::Leave).el())
            .spacer()
            .push(pad(ptext("Your place is kept by itself whenever you leave the game, close Inkboy or let the reader sleep.", 2).grey(INK_2).centre().lines(2).el()))
            .padding(Insets::new(S, 0, L, 0))
            .el()
    }

    fn slots_view(&mut self, save: bool, h24: bool) -> El<Msg> {
        let Some(s) = self.session.as_ref() else {
            return pad(ptext("No game is open.", 2).centre().el());
        };
        let intro = if save {
            "Keep this moment in a file, to come back to it whenever you like. Saving replaces what the file holds."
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
            let img = s.slot_shot(n).filter(|_| at.is_some()).map(picture);
            let text = match at {
                Some(t) => format!("SAVED {}", when(t, self.utc_offset, h24)),
                None => "NOTHING HERE YET".into(),
            };
            let mut r = prow(format!("FILE {}", n + 1))
                .sub(text)
                .thumb(img, "EMPTY", 160, 144);
            if save || at.is_some() {
                r = r.trail(Trail::Arrow).on_tap(Msg::Slot(n));
            }
            col = col.push(r.el());
        }
        col.spacer()
            .push(pad(pbutton("BACK", Msg::Back).el()))
            .padding(Insets::new(S, 0, L, 0))
            .el()
    }

    fn restart_view(&self, name: &str) -> El<Msg> {
        let words = column(vec![
            ptext(format!("{name} will start from the beginning, as if switched off and on again."), 2).lines(6).el(),
            ptext("What you saved inside the game itself stays, and so do your three files. Only the moment you are at now is given up.", 2).lines(6).el(),
        ])
        .gap(M);
        let talk = row(vec![])
            .fixed(72, sprite(&pixel::HERO, 6).el())
            .flex(1, words.el())
            .gap(L);
        column(vec![pad(panel(talk.el()).el())])
            .fixed(L as u32, spacer_el())
            .push(pad(pbutton("START OVER", Msg::Restart).primary().el()))
            .fixed(M as u32, spacer_el())
            .push(pad(pbutton("KEEP PLAYING", Msg::Back).el()))
            .padding(Insets::new(M, 0, L, 0))
            .el()
    }

    fn settings_view(&self) -> El<Msg> {
        let set = &self.settings;
        let choice = |title: &str, sub: &str, seg: El<Msg>| -> El<Msg> {
            column(vec![
                ptext(title, 3).bold().lines(1).el(),
                ptext(sub, 2).grey(INK_2).lines(4).el(),
                seg,
            ])
            .gap(M)
            .padding(Insets::xy(MARGIN, M))
            .el()
        };
        let pic = pchoice(
            vec!["QUICK".into(), "FOUR GREYS".into()],
            (set.picture == Picture::Greys) as usize,
            Msg::Picture,
        )
        .el();
        let speed_at = SPEEDS.iter().position(|s| *s == set.speed).unwrap_or(1);
        let speed = pchoice(
            SPEEDS.iter().map(|s| format!("\u{d7}{s}")).collect(),
            speed_at,
            Msg::Speed,
        )
        .el();
        column(vec![
            choice(
                "PICTURE WHILE THINGS MOVE",
                "Quick draws in black and white dots and keeps up best. Four greys is clearer and slower. Either way the picture turns to clean greys as soon as it stands still.",
                pic,
            ),
            choice("FAST FORWARD", "How much faster the game runs while FAST is on.", speed),
            prow("PAGE KEYS PRESS A AND B")
                .sub("Forward is A, back is B: handy for long talks.")
                .trail(Trail::Switch(set.page_keys))
                .on_tap(Msg::PageKeys)
                .el(),
        ])
        .padding(Insets::new(S, 0, L, 0))
        .el()
    }

    fn help_view(&self) -> El<Msg> {
        column(vec![
            heading("Your games"),
            para("Copy game files you own (.gb and .gbc) into the reader's books folder from a computer, then tap LOOK AGAIN in the list. A save file (.sav) lying next to a game is picked up the first time you play it."),
            heading("Playing"),
            para("The buttons are below the picture. Keep a finger on a direction to keep walking; slide it to turn. Two fingers press two buttons."),
            para("Tap the picture, or MENU, to pause. The page keys press A and B. A USB keyboard works too: arrows, X for A, Z for B, Enter for Start, Backspace for Select."),
            heading("The screen"),
            para("An e-ink panel shows a few pictures a second, not sixty. While things move the picture is drawn roughly; when it stands still it turns sharp. Games played in turns suit it best, games of quick reflexes least."),
            para("FAST runs the game several times quicker, for long walks and slow talks. There is no sound: the reader has no speaker."),
            heading("Saving"),
            para("You never have to. Your place is kept when you leave, and you go on from it. Saving inside the game works as it always did, and three files in the pause menu keep moments to come back to."),
            heading("Levels"),
            para("A game gains a level for every half hour you play it. It means nothing. It is nice anyway."),
        ])
        .gap(M)
        .spacer()
        .push(pad(panel(
            row(vec![])
                .fixed(72, sprite(&pixel::HERO, 6).el())
                .flex(1, ptext("HAVE FUN!", 4).bold().lines(1).el())
                .gap(L)
                .cross(Cross::Center)
                .el(),
        )
        .el()))
        .padding(Insets::new(S, 0, L, 0))
        .el()
    }
}
