//! The screens.

use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::{app_frame, Ctx, Icon};

use super::widgets::{
    boxed, dice_view, lead, mana_cost, player_panel, rules_text, turned, Symbols, DICE_H,
};
use super::{Load, Msg, MtgApp, Open, Phase, Screen, Tab, SEG_IMAGE, SEG_RULINGS, SEG_TEXT};
use crate::collection::grouped;
use crate::dice::{Kind, SIDES};
use crate::game::{LETHAL_COMMANDER, LETHAL_POISON, START_LIVES};
use crate::glossary;
use crate::scryfall::{self, Card};

const CREDIT: &str =
    "Card data and images: Scryfall. Not affiliated with Scryfall or Wizards of the Coast.";
const FAN: &str = "Unofficial Fan Content permitted under the Fan Content Policy. Not approved or endorsed by Wizards. Portions of the materials used are property of Wizards of the Coast. \u{a9} Wizards of the Coast LLC.";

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

/// A button `h` px tall with an icon or a text.
fn step_button(text: &str, icon: Option<Icon>, m: Msg) -> El<Msg> {
    let b = secondary(text, m);
    sized(
        Some(92),
        Some(BUTTON_H),
        match icon {
            Some(i) => b.icon(i).el(),
            None => b.el(),
        },
    )
    .el()
}

/// Title and note on the left; minus, the value, plus on the right.
fn stepper(
    title: String,
    note: String,
    value: String,
    strong: bool,
    minus: Msg,
    plus: Msg,
) -> El<Msg> {
    let mut text = column(vec![label(title, TITLE).lines(1).el()]).gap(2);
    if !note.is_empty() {
        text = text.push(label(note, CAPTION).lines(1).el());
    }
    let value = label(
        value,
        if strong {
            HEADLINE.weight(800)
        } else {
            HEADLINE
        },
    )
    .center()
    .lines(1);
    row(vec![])
        .flex(1, text.el())
        .push(step_button("", Some(Icon::Minus), minus))
        .fixed(104, value.el())
        .push(step_button("", Some(Icon::Plus), plus))
        .gap(S)
        .cross(Cross::Center)
        .el()
}

/// "{2}{W/U}" as plain text for a list row: "2 W/U".
fn plain_cost(cost: &str) -> String {
    cost.split(" // ")
        .map(|c| scryfall::symbols(c).join(" "))
        .filter(|c| !c.is_empty())
        .collect::<Vec<_>>()
        .join(" // ")
}

fn card_row(c: &Card, pics: &Symbols, m: Msg) -> El<Msg> {
    let cost = c.cost();
    let row = list_row(c.name()).subtitle(c.type_line()).on_tap(m);
    if cost.contains(" // ") || cost.is_empty() {
        let plain = plain_cost(&cost);
        return if plain.is_empty() {
            row.trailing(Trailing::Chevron).el()
        } else {
            row.trailing(Trailing::Text(plain)).el()
        };
    }
    row.trailing(Trailing::El(mana_cost(&cost, pics).size(30).el()))
        .el()
}

impl MtgApp {
    pub(super) fn main_view(&mut self, cx: &Ctx) -> El<Msg> {
        match self.screen {
            Screen::Player(i) if i < self.game.players.len() => {
                let body = self.player_view(i);
                app_frame(cx, &format!("Player {}", i + 1), Msg::Back, body)
            }
            Screen::Log => {
                let body = self.log_view();
                app_frame(cx, "This game", Msg::Back, body)
            }
            Screen::Import => {
                let body = self.import_view();
                app_frame(cx, "Import from ManaBox", Msg::Back, body)
            }
            Screen::Setup => {
                let body = self.setup_view();
                app_frame(cx, "New game", Msg::Back, body)
            }
            Screen::Card if self.open.is_some() => {
                let body = self.card_view();
                let name = self
                    .open
                    .as_ref()
                    .map_or(String::new(), |o| o.card.name().to_string());
                app_frame(cx, &name, Msg::Back, body)
            }
            _ => {
                let typing = self.typing();
                let body = match self.tab {
                    Tab::Life => self.table_view(),
                    Tab::Dice => self.dice_view(),
                    Tab::Cards => self.cards_view(cx),
                    Tab::Collection => self.collection_view(cx),
                    Tab::Keywords => self.glossary_view(cx),
                };
                let mut col = column(vec![]).flex(1, body);
                if !typing {
                    let tabs = vec![
                        (Icon::Hero("heart"), "Life".to_string()),
                        (Icon::Hero("cube"), "Dice".to_string()),
                        (Icon::Search, "Cards".to_string()),
                        (Icon::Series, "Collection".to_string()),
                        (Icon::Dictionary, "Keywords".to_string()),
                    ];
                    col = col.fixed(TABBAR_H, tab_bar(tabs, self.tab as usize, Msg::Tab).el());
                }
                app_frame(cx, "MTG", Msg::Close, col.el())
            }
        }
    }

    // ---------------------------------------------------------------- life

    /// Seats clockwise from the top left: 1 and 2 on the far side, 3 and 4 on the near side.
    fn table_view(&self) -> El<Msg> {
        let g = &self.game;
        let n = g.players.len();
        let seat = |i: usize, far: bool| -> El<Msg> {
            player_panel(g, i, far && g.facing, self.delta(i)).el()
        };
        let (far, near): (Vec<usize>, Vec<usize>) = match n {
            2 => (vec![0], vec![1]),
            3 => (vec![0, 1], vec![2]),
            _ => (vec![0, 1], vec![3, 2]),
        };
        let side = |seats: &[usize], is_far: bool| -> El<Msg> {
            let mut r = row(vec![]).gap(S);
            for &i in seats {
                r = r.flex(1, seat(i, is_far));
            }
            r.el()
        };
        let undo = if self.can_undo() {
            quiet("Undo", Msg::Undo)
                .icon(Icon::Hero("arrow-uturn-left"))
                .el()
        } else {
            label("Tap \u{2212} or +  \u{b7}  hold for 5", CAPTION)
                .center()
                .lines(1)
                .el()
        };
        let strip = row(vec![])
            .gap(S)
            .cross(Cross::Center)
            .flex(1, undo)
            .flex(1, quiet("Log", Msg::Log).icon(Icon::List).el())
            .flex(1, quiet("New game", Msg::Setup).icon(Icon::Refresh).el());
        let table = column(vec![])
            .gap(S)
            .flex(1, side(&far, true))
            .fixed(BUTTON_H, strip.el())
            .flex(1, side(&near, false))
            .el();
        // Sideways, the table's top is the screen's left edge.
        padding(
            Insets::new(0, S, S, S),
            if g.landscape {
                turned(table).el()
            } else {
                table
            },
        )
        .el()
    }

    fn player_view(&self, i: usize) -> El<Msg> {
        let g = &self.game;
        let p = &g.players[i];
        let state = match g.out(i) {
            Some(why) => format!("Out: {}", why.to_lowercase()),
            None => "Life".into(),
        };
        let mut jumps = row(vec![]).gap(S);
        for d in [-10, -5, -1, 1, 5, 10] {
            let text = if d < 0 {
                format!("\u{2212}{}", -d)
            } else {
                format!("+{d}")
            };
            jumps = jumps.flex(
                1,
                sized(
                    None,
                    Some(BUTTON_H + 8),
                    secondary(text, Msg::Life(i, d)).el(),
                )
                .el(),
            );
        }
        let mut col = column(vec![])
            .gap(M)
            .padding(Insets::new(0, MARGIN, M, MARGIN))
            .push(label(p.life.to_string(), DISPLAY.weight(700)).center().lines(1).el())
            .push(label(state, CAPTION).center().lines(1).el())
            .push(jumps.el())
            .push(divider().el())
            .push(stepper("Poison".into(), format!("{LETHAL_POISON} is lethal"), p.poison.to_string(), p.poison >= LETHAL_POISON, Msg::Poison(i, -1), Msg::Poison(i, 1)))
            .push(stepper("Commander casts".into(), format!("Tax: {} more mana", p.casts * 2), p.casts.to_string(), false, Msg::Casts(i, -1), Msg::Casts(i, 1)))
            .push(divider().el())
            .push(label(format!("Commander damage taken ({LETHAL_COMMANDER} from one commander is lethal; life moves with it)"), CAPTION).lines(2).el());
        for from in (0..g.players.len()).filter(|f| *f != i) {
            let v = p.cmd[from];
            col = col.push(stepper(
                format!("From Player {}", from + 1),
                String::new(),
                v.to_string(),
                v >= LETHAL_COMMANDER,
                Msg::Commander(i, from, -1),
                Msg::Commander(i, from, 1),
            ));
        }
        col = col.spacer();
        if self.can_undo() {
            col = col.push(
                quiet("Undo", Msg::Undo)
                    .icon(Icon::Hero("arrow-uturn-left"))
                    .el(),
            );
        }
        col.el()
    }

    fn setup_view(&self) -> El<Msg> {
        let players = segmented(
            vec!["2".into(), "3".into(), "4".into()],
            self.setup_players.saturating_sub(2),
            Msg::SetPlayers,
        );
        let at = START_LIVES
            .iter()
            .position(|l| *l == self.setup_start)
            .unwrap_or(0);
        let lives = segmented(
            START_LIVES.iter().map(|l| l.to_string()).collect(),
            at,
            Msg::SetStart,
        );
        let facing = list_row("Far side upside down")
            .subtitle("For players sitting across the table")
            .trailing(Trailing::Toggle(self.game.facing))
            .on_tap(Msg::ToggleFacing)
            .no_divider();
        let how = "On the table: tap the left half of a player to take 1 life and the right half to give 1; hold for 5. \
                   Tap the strip under the life total for poison, commander damage and commander tax. Undo takes back the last change, also a new game; Log lists everything that happened.";
        column(vec![])
            .gap(M)
            .padding(Insets::new(S, 0, M, 0))
            .push(pad(label("Players", LABEL).el()))
            .push(pad(players.el()))
            .push(pad(label("Starting life", LABEL).el()))
            .push(pad(lives.el()))
            .push(
                list_row("Table sideways")
                    .subtitle("For the device lying on its long side")
                    .trailing(Trailing::Toggle(self.game.landscape))
                    .on_tap(Msg::ToggleLandscape)
                    .no_divider()
                    .el(),
            )
            .push(facing.el())
            .push(pad(primary("Start new game", Msg::NewGame).el()))
            .push(pad(label(how, CAPTION).el()))
            .el()
    }

    // ---------------------------------------------------------------- dice

    fn dice_view(&self) -> El<Msg> {
        let big = |text: &str, k: Kind| -> El<Msg> {
            sized(None, Some(92), secondary(text, Msg::Roll(k)).el()).el()
        };
        let die = |sides: u8, count: u8| Kind::Dice { sides, count };
        let result = match &self.roll {
            Some(r) => format!("{}: {}", r.name(), r.text()),
            None => "Dice and coin".into(),
        };
        let count = if self.rolls > 0 {
            format!("Roll {}", self.rolls)
        } else {
            String::new()
        };
        let earlier = if self.history.is_empty() {
            String::new()
        } else {
            format!(
                "Earlier: {}",
                self.history
                    .iter()
                    .map(|r| format!("{} {}", r.name(), r.text()))
                    .collect::<Vec<_>>()
                    .join("  \u{b7}  ")
            )
        };
        let n = self.game.players.len() as u8;
        let k = self.dice;
        let several = row(vec![])
            .gap(S)
            .cross(Cross::Center)
            .flex(1, label("Roll several: how many dice", LABEL).lines(2).el())
            .push(step_button("", Some(Icon::Minus), Msg::DiceCount(-1)))
            .fixed(64, label(k.to_string(), HEADLINE).center().lines(1).el())
            .push(step_button("", Some(Icon::Plus), Msg::DiceCount(1)));
        let mut any = row(vec![]).gap(S);
        for sides in SIDES {
            any = any.flex(
                1,
                sized(
                    None,
                    Some(BUTTON_H),
                    secondary(format!("{k}d{sides}"), Msg::Roll(die(sides, k))).el(),
                )
                .el(),
            );
        }
        column(vec![])
            .gap(M)
            .padding(Insets::new(S, MARGIN, M, MARGIN))
            .fixed(DICE_H, dice_view(self.roll.clone()).el())
            .push(label(result, HEADLINE).center().lines(2).el())
            .push(label(count, CAPTION).center().lines(1).el())
            .spacer()
            .push(label(earlier, CAPTION).center().lines(2).el())
            .push(
                row(vec![])
                    .gap(M)
                    .flex(1, big("d6", die(6, 1)))
                    .flex(1, big("2d6", die(6, 2)))
                    .flex(1, big("d20", die(20, 1)))
                    .flex(1, big("Coin", Kind::Coin))
                    .el(),
            )
            .push(divider().el())
            .push(several.el())
            .push(any.el())
            .push(
                quiet(
                    format!("Who goes first? (1 of {n})"),
                    Msg::Roll(Kind::Player(n)),
                )
                .icon(Icon::Hero("user-group"))
                .el(),
            )
            .el()
    }

    // ---------------------------------------------------------------- log, glossary

    fn log_view(&self) -> El<Msg> {
        if self.game.log.is_empty() {
            return notice("Nothing has happened in this game yet. Every change of life, poison, commander damage and tax is listed here, newest first.", vec![]);
        }
        let rows = self.game.log.iter().rev().map(|e| {
            list_row(e.text())
                .trailing(Trailing::Text(format!("Player {}", e.player + 1)))
                .el()
        });
        paged(self.page, Msg::PagePrev, Msg::PageNext)
            .report(self.sink.clone())
            .items(rows)
            .el()
    }

    fn glossary_view(&self, cx: &Ctx) -> El<Msg> {
        let mut field = text_field(&self.word, "Search keywords")
            .focused(self.word_open)
            .on_tap_at(Msg::WordFocus);
        if self.word_open {
            field = field.cursor(self.word_cursor);
        } else if !self.word.is_empty() {
            field = field.trailing_icon(Icon::Close, Msg::WordClear);
        }
        // Reached from a card: only that card's keywords, until the user searches or asks for all.
        let of_card = self.card_words.as_ref().filter(|w| !w.1.is_empty());
        let hits = of_card.map_or_else(|| glossary::search(&self.word), |w| w.1.clone());
        let mut col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, 0, 0))
            .fixed(FIELD_H, pad(field.el()));
        if let Some((name, words)) = &self.card_words {
            let note = if words.is_empty() {
                format!("{name} has no keywords. Here are all of them.")
            } else {
                format!("Keywords on {name}")
            };
            let mut head = row(vec![])
                .gap(M)
                .cross(Cross::Center)
                .flex(1, label(note, LABEL.color(INK_2)).lines(2).el());
            if !words.is_empty() {
                head = head.push(quiet("Show all", Msg::WordClear).el());
            }
            col = col.push(pad(head.el()));
        } else if !self.word.trim().is_empty() {
            let n = hits.len();
            let note = match n {
                0 => format!(
                    "No keyword matches \u{201c}{}\u{201d}. Try fewer letters.",
                    self.word.trim()
                ),
                1 => "1 keyword matches".to_string(),
                _ => format!("{n} keywords match"),
            };
            col = col.push(pad(label(note, CAPTION).lines(2).el()));
        }
        let items = hits.iter().map(|(k, text)| keyword(k, text));
        col = col.flex(
            1,
            paged(self.page, Msg::PagePrev, Msg::PageNext)
                .report(self.sink.clone())
                .gap(L)
                .padding(Insets::new(S, MARGIN, 0, MARGIN))
                .items(items)
                .el(),
        );
        if self.word_open && !cx.has_keyboard() {
            col = col.push(
                keyboard(self.kb, Msg::Key)
                    .cursor_keys(true)
                    .enter_label("Done")
                    .el(),
            );
        }
        col.el()
    }

    // ---------------------------------------------------------------- cards

    fn cards_view(&mut self, cx: &Ctx) -> El<Msg> {
        let mut field = text_field(&self.query, "Card name")
            .focused(self.kb_open)
            .on_tap_at(Msg::Focus);
        if self.kb_open {
            field = field.cursor(self.cursor);
        } else if !self.query.is_empty() {
            field = field.trailing_icon(Icon::Close, Msg::ClearSearch);
        }
        let mut col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, 0, 0))
            .fixed(FIELD_H, pad(field.el()));
        if self.kb_open {
            col = col.push(pad(label("Part of a name is enough. Scryfall\u{2019}s search words work too: t:dragon c:r, o:\u{201c}draw a card\u{201d}.", CAPTION).center().lines(2).el())).spacer();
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
        let list = || paged(self.page, Msg::PagePrev, Msg::PageNext).report(self.sink.clone());
        let body: El<Msg> = match &self.phase {
            Phase::Idle if self.recent.is_empty() => notice(
                "Look up any Magic card: rules text, rulings, legality, prices and the card image.",
                vec![primary("Type a card name", Msg::Focus(0)).icon(Icon::Search).el(), label(CREDIT, CAPTION).center().el()],
            ),
            Phase::Idle => {
                let head = pad(label("Recent", LABEL.color(INK_2)).el());
                let rows = self.recent.iter().enumerate().map(|(i, c)| card_row(c, &self.symbols, Msg::OpenRecent(i)));
                column(vec![]).gap(S).push(head).flex(1, list().items(rows).el()).el()
            }
            Phase::Searching => notice("Searching Scryfall\u{2026}", vec![]),
            Phase::Results if self.found.cards.is_empty() => notice(
                format!("No card matches \u{201c}{}\u{201d}. Check the spelling, or type less of the name.", self.searched),
                vec![primary("Search again", Msg::Focus(self.query.chars().count())).el()],
            ),
            Phase::Results => {
                let (shown, total) = (self.found.cards.len(), self.found.total);
                let count = match (total, shown < total) {
                    (1, _) => "1 card".to_string(),
                    (_, true) => format!("{total} cards, the first {shown} listed. Type more of the name to narrow it down."),
                    _ => format!("{total} cards"),
                };
                let rows = self.found.cards.iter().enumerate().map(|(i, c)| card_row(c, &self.symbols, Msg::OpenResult(i)));
                column(vec![]).gap(S).push(pad(label(count, CAPTION).lines(2).el())).flex(1, list().items(rows).el()).el()
            }
            Phase::Failed(why) => {
                let mut buttons = vec![primary("Try again", Msg::Retry).el()];
                if cx.wifi_connected() == Some(false) {
                    buttons.push(secondary("Turn on Wi-Fi", Msg::WifiOn).icon(Icon::Wifi).el());
                }
                notice(why.clone(), buttons)
            }
        };
        col.flex(1, body).el()
    }

    // ---------------------------------------------------------------- collection

    fn collection_view(&mut self, cx: &Ctx) -> El<Msg> {
        let owned = self.owned.clone();
        if owned.is_empty() {
            let how = "Keep your collection on the reader. In ManaBox, open your collection (or a binder or list), choose Export and save it as a CSV file. \
                       Send the file to the reader with the LocalSend app or over USB; it can be in any folder.";
            let mut col = vec![primary("Import from ManaBox", Msg::Import)
                .icon(Icon::Download)
                .el()];
            if let Some(n) = &self.import_note {
                col.push(label(n.clone(), CAPTION).center().el());
            }
            return notice(how, col);
        }
        let mut field = text_field(&self.filter, "Filter by name or set")
            .focused(self.filter_open)
            .on_tap_at(Msg::FilterFocus);
        if self.filter_open {
            field = field.cursor(self.filter_cursor);
        } else if !self.filter.is_empty() {
            field = field.trailing_icon(Icon::Close, Msg::FilterClear);
        }
        let shown = self.shown();
        let summary = if self.is_fetching() {
            "Getting the card\u{2026}".to_string()
        } else if let Some(n) = self.owned_note.as_ref().or(self.import_note.as_ref()) {
            n.clone()
        } else if !self.filter.trim().is_empty() {
            let copies: u64 = shown
                .iter()
                .map(|i| owned.entries[*i as usize].qty as u64)
                .sum();
            format!(
                "{} of {} printings match ({} cards)",
                grouped(shown.len() as u64),
                grouped(owned.entries.len() as u64),
                grouped(copies)
            )
        } else {
            format!(
                "{} cards  \u{b7}  {} different  \u{b7}  {}",
                grouped(owned.total()),
                grouped(owned.different() as u64),
                owned.source
            )
        };
        let rows = {
            let (owned, shown) = (owned.clone(), shown.clone());
            paged(self.page, Msg::PagePrev, Msg::PageNext)
                .report(self.sink.clone())
                .uniform(shown.len(), ROW_H, move |_, n| {
                    let i = shown[n] as usize;
                    let e = &owned.entries[i];
                    list_row(e.name.clone())
                        .subtitle(e.details())
                        .trailing(Trailing::Text(format!("\u{d7}{}", e.qty)))
                        .on_tap(Msg::OpenOwned(i))
                        .el()
                })
        };
        let mut col = column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, 0, 0))
            .fixed(FIELD_H, pad(field.el()))
            .push(pad(label(summary, CAPTION).lines(2).el()));
        if self.filter_open {
            col = col.flex(1, rows.el());
            if !cx.has_keyboard() {
                col = col.push(
                    keyboard(self.kb, Msg::Key)
                        .cursor_keys(true)
                        .enter_label("Done")
                        .el(),
                );
            }
            return col.el();
        }
        col.flex(1, rows.el())
            .push(pad(quiet("Import again", Msg::Import)
                .icon(Icon::Download)
                .el()))
            .el()
    }

    fn import_view(&self) -> El<Msg> {
        let note = self.import_note.clone();
        if self.exports().is_empty() {
            let how = "No ManaBox export was found on the reader. In ManaBox, open your collection (or a binder or list), choose Export and save it as a CSV file. \
                       Send it with the LocalSend app or copy it over USB, into any folder, then look again.";
            return notice(
                how,
                vec![primary("Look again", Msg::Import).icon(Icon::Refresh).el()],
            );
        }
        let head = match note {
            Some(n) => n,
            None if self.owned.is_empty() => "Tap the export to import.".to_string(),
            None => {
                "Tap the export to import. It replaces the collection on the reader.".to_string()
            }
        };
        let rows = self.exports().iter().enumerate().map(|(i, ex)| {
            let name = ex
                .path
                .file_name()
                .map_or(String::new(), |n| n.to_string_lossy().to_string());
            let folder = ex
                .path
                .parent()
                .map_or(String::new(), |p| p.to_string_lossy().to_string());
            let size = if ex.size >= 1 << 20 {
                format!("{:.1} MB", ex.size as f64 / (1 << 20) as f64)
            } else {
                format!("{} KB", ex.size.div_ceil(1024))
            };
            list_row(name)
                .subtitle(format!("{folder}  \u{b7}  {size}"))
                .trailing(Trailing::Chevron)
                .on_tap(Msg::ImportFile(i))
                .el()
        });
        column(vec![])
            .gap(S)
            .padding(Insets::new(S, 0, 0, 0))
            .push(pad(label(head, BODY).el()))
            .flex(
                1,
                paged(self.page, Msg::PagePrev, Msg::PageNext)
                    .report(self.sink.clone())
                    .items(rows)
                    .el(),
            )
            .el()
    }

    fn card_view(&mut self) -> El<Msg> {
        let Some(o) = self.open.as_ref() else {
            return spacer_el();
        };
        let segs = segmented(
            vec![
                "Card".into(),
                "Picture".into(),
                "Rulings".into(),
                "Legality & price".into(),
            ],
            o.seg,
            Msg::Seg,
        );
        let list = || {
            paged(self.page, Msg::PagePrev, Msg::PageNext)
                .report(self.sink.clone())
                .gap(M)
                .padding(Insets::new(S, MARGIN, 0, MARGIN))
        };
        let body: El<Msg> = match o.seg {
            SEG_TEXT => list().items(text_items(o, &self.symbols)).el(),
            SEG_IMAGE => image_part(o),
            SEG_RULINGS => match &o.rulings {
                Load::Ready(r) if r.is_empty() => {
                    notice("There are no rulings for this card.", vec![])
                }
                Load::Ready(r) => list()
                    .gap(L)
                    .items(r.iter().map(|r| {
                        let head = format!(
                            "{}  \u{b7}  {}",
                            r.published_at,
                            scryfall::ruling_source(&r.source)
                        );
                        column(vec![
                            label(head, CAPTION).lines(1).el(),
                            label(r.comment.clone(), BODY).el(),
                        ])
                        .gap(XS)
                        .el()
                    }))
                    .el(),
                Load::Failed(why) => notice(
                    why.clone(),
                    vec![primary("Try again", Msg::Seg(SEG_RULINGS)).el()],
                ),
                _ => notice("Getting the rulings\u{2026}", vec![]),
            },
            _ => paged(self.page, Msg::PagePrev, Msg::PageNext)
                .report(self.sink.clone())
                .items(info_items(&o.card))
                .el(),
        };
        column(vec![])
            .gap(S)
            .push(pad(segs.el()))
            .flex(1, body)
            .el()
    }
}

fn image_part(o: &Open) -> El<Msg> {
    match &o.image {
        Load::Ready(img) => {
            let pic = tappable(
                image(img.clone()).radius(24.0).outline(false).el(),
                Msg::Seg(SEG_TEXT),
            );
            let mut col = column(vec![])
                .gap(S)
                .padding(Insets::new(S, MARGIN, M, MARGIN))
                .flex(1, center(pic.el()).el());
            if o.card.images().len() > 1 {
                col = col.push(
                    secondary("Turn over", Msg::TurnOver)
                        .icon(Icon::Rotate)
                        .el(),
                );
            }
            col.el()
        }
        Load::Failed(why) => notice(
            why.clone(),
            vec![primary("Try again", Msg::Seg(SEG_IMAGE)).el()],
        ),
        _ => notice("Getting the picture\u{2026}", vec![]),
    }
}

/// A small rounded tag; `strong` is white on black.
fn chip(text: String, strong: bool) -> El<Msg> {
    let st = if strong {
        CAPTION.color(PAPER).weight(600)
    } else {
        CAPTION.color(INK_3)
    };
    let b = boxed(label(text, st).center().lines(1).el(), Insets::xy(M, S)).radius(20.0);
    if strong {
        b.fill(INK).el()
    } else {
        b.stroke(1.5, LINE).el()
    }
}

/// The band a face starts with, like the top of a card: name left, mana cost right.
fn name_band(name: &str, cost: &str, pics: &Symbols) -> El<Msg> {
    let cost = (!scryfall::symbols(cost).is_empty()).then(|| mana_cost(cost, pics).size(42).el());
    boxed(lead(name, HEADLINE, cost).el(), Insets::xy(L, M))
        .fill(FILL)
        .stroke(2.0, INK)
        .el()
}

/// Type line with the power/toughness or loyalty box at its right.
fn type_band(type_line: String, stats: String) -> El<Msg> {
    let stats = (!stats.is_empty()).then(|| {
        boxed(
            label(stats, TITLE.weight(700)).lines(1).el(),
            Insets::xy(M, S),
        )
        .stroke(2.0, INK)
        .el()
    });
    lead(type_line, TITLE, stats).el()
}

/// The picture (tap for full size) beside the printing, price and where the card is legal.
fn hero(o: &Open) -> El<Msg> {
    let card = &o.card;
    let (w, h) = (252u32, 351u32);
    let pic: El<Msg> = match &o.image {
        Load::Ready(img) => image(img.clone()).radius(12.0).outline(false).el(),
        Load::Failed(_) => boxed(
            center(icon(Icon::Hero("photo")).size(64).grey(LINE).el()).el(),
            Insets::all(0),
        )
        .stroke(2.0, LINE)
        .el(),
        _ => boxed(
            center(label("Getting the picture\u{2026}", CAPTION).center().el()).el(),
            Insets::all(M),
        )
        .stroke(2.0, LINE)
        .el(),
    };
    let pic = column(vec![])
        .gap(XS)
        .fixed(
            h,
            tappable(sized(Some(w), Some(h), pic).el(), Msg::Seg(SEG_IMAGE)).el(),
        )
        .push(
            label("Tap to enlarge", CAPTION.color(INK_3))
                .center()
                .lines(1)
                .el(),
        );
    let mut facts = column(vec![]).gap(S);
    let rarity = scryfall::capitalised(&card.rarity);
    if !card.set_name.is_empty() {
        facts = facts.push(label(card.set_name.clone(), TITLE).lines(2).el());
    }
    let mut line = vec![rarity];
    if !card.collector_number.is_empty() {
        line.push(format!("#{}", card.collector_number));
    }
    if card.released_at.len() >= 4 {
        line.push(card.released_at[..4].to_string());
    }
    line.retain(|s| !s.is_empty());
    facts = facts.push(label(line.join("  \u{b7}  "), CAPTION).lines(1).el());
    if !card.artist.is_empty() {
        facts = facts.push(
            label(format!("Illustrated by {}", card.artist), CAPTION)
                .lines(2)
                .el(),
        );
    }
    if !card.prices.usd.is_empty() {
        facts = facts.push(
            label(format!("${}", card.prices.usd), HEADLINE)
                .lines(1)
                .el(),
        );
    }
    match o.owned {
        (0, _) => {}
        (n, 0) => {
            facts = facts.push(
                label(format!("You own {n}"), LABEL.weight(700))
                    .lines(1)
                    .el(),
            )
        }
        (n, f) => {
            facts = facts.push(
                label(format!("You own {n} ({f} foil)"), LABEL.weight(700))
                    .lines(1)
                    .el(),
            )
        }
    }
    let tags: Vec<El<Msg>> = scryfall::FORMATS
        .iter()
        .take(6)
        .filter_map(|(key, name)| {
            let l = card.legalities.get(*key)?;
            Some(match l.as_str() {
                "legal" => chip(name.to_string(), true),
                "banned" => chip(format!("{name}: banned"), false),
                "restricted" => chip(format!("{name}: restricted"), true),
                _ => chip(name.to_string(), false),
            })
        })
        .collect();
    facts = facts.spacer();
    if !tags.is_empty() {
        facts = facts
            .push(
                label("Formats (black: legal)", CAPTION.color(INK_3))
                    .lines(1)
                    .el(),
            )
            .push(grid(2, S, S, tags).el());
    }
    sized(
        None,
        Some(h + 30),
        row(vec![])
            .gap(L)
            .fixed(w, pic.el())
            .flex(1, facts.el())
            .el(),
    )
    .el()
}

/// The card page: every face as a card-like block (name band, type, rules text with symbols),
/// with the picture and the printing beside the first.
fn text_items(o: &Open, pics: &Symbols) -> Vec<El<Msg>> {
    let card = &o.card;
    let mut v: Vec<El<Msg>> = Vec::new();
    let faces = card.faces();
    let single = faces.len() == 1;
    for (i, f) in faces.iter().enumerate() {
        let name = if f.name.is_empty() {
            card.name()
        } else {
            &f.name
        };
        let cost = if f.mana_cost.is_empty() && single {
            card.cost()
        } else {
            f.mana_cost.clone()
        };
        v.push(name_band(name, &cost, pics));
        if i == 0 {
            v.push(hero(o));
            v.push(divider().el());
        }
        let type_line = if f.type_line.is_empty() && single {
            card.type_line()
        } else {
            f.type_line.clone()
        };
        v.push(type_band(type_line, f.stats()));
        for para in f.oracle_text.split('\n').filter(|p| !p.trim().is_empty()) {
            v.push(rules_text(para, BODY_SERIF, pics).el());
        }
        if !f.flavor_text.is_empty() {
            v.push(label(f.flavor_text.clone(), BODY_SERIF.italic().color(INK_2)).el());
        }
    }
    // What the card's keywords mean, so nobody has to look them up.
    let text: String = faces
        .iter()
        .map(|f| f.oracle_text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let words = glossary::find(&text, &card.keywords);
    if !words.is_empty() {
        v.push(divider().el());
        v.push(label("What the keywords mean", LABEL.color(INK_2)).el());
        v.extend(words.iter().map(|(k, t)| keyword(k, t)));
    }
    v.push(
        row(vec![])
            .gap(M)
            .flex(1, secondary("Rulings", Msg::Seg(SEG_RULINGS)).el())
            .flex(
                1,
                secondary("Keywords", Msg::Glossary)
                    .icon(Icon::Dictionary)
                    .el(),
            )
            .el(),
    );
    v
}

/// A keyword and what it means.
fn keyword(name: &str, text: &str) -> El<Msg> {
    column(vec![
        label(name, TITLE).lines(1).el(),
        label(text, BODY).el(),
    ])
    .gap(XS)
    .el()
}

/// Legality per format, then prices and printing details.
fn info_items(card: &Card) -> Vec<El<Msg>> {
    let fact = |k: &str, val: String| -> El<Msg> { list_row(k).trailing(Trailing::Text(val)).el() };
    let mut v: Vec<El<Msg>> = Vec::new();
    for (key, name) in scryfall::FORMATS {
        if let Some(l) = card.legalities.get(key) {
            v.push(fact(name, scryfall::legality_text(l).into()));
        }
    }
    let p = &card.prices;
    for (k, val, unit) in [
        ("Price", &p.usd, "$"),
        ("Price, foil", &p.usd_foil, "$"),
        ("Price, Europe", &p.eur, "\u{20ac}"),
    ] {
        if !val.is_empty() {
            v.push(fact(k, format!("{unit}{val}")));
        }
    }
    for (k, val) in [
        (
            "Set",
            format!("{} ({})", card.set_name, card.set.to_uppercase()),
        ),
        ("Released", card.released_at.clone()),
        ("Rarity", scryfall::capitalised(&card.rarity)),
        ("Artist", card.artist.clone()),
    ] {
        if !val.is_empty() && val != " ()" {
            v.push(fact(k, val));
        }
    }
    if let Some(r) = card.edhrec_rank {
        v.push(fact("EDHREC rank", r.to_string()));
    }
    if card.reserved {
        v.push(fact("Reserved List", "Yes".into()));
    }
    v.push(
        padding(
            Insets::xy(MARGIN, M),
            label(
                format!("{CREDIT} Prices are a daily snapshot.\n{FAN}"),
                CAPTION,
            )
            .el(),
        )
        .el(),
    );
    v
}
