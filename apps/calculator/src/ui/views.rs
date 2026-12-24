//! The screens.

use rosie_app::rosie_ui::theme::*;
use rosie_app::rosie_ui::widget::*;
use rosie_app::ui::app_status_bar;
use rosie_app::{app_frame, Ctx, Icon};

use super::widgets::{display, key, keypad, line, Kind, PadKey};
use super::{CalcApp, Msg, Screen, PER_PAGE};
use crate::calc::{Key, Op};
use crate::eval::Angle;
use crate::format;

fn pad(el: El<Msg>) -> El<Msg> {
    padding(Insets::xy(MARGIN, 0), el).el()
}

fn k(label: &'static str, kind: Kind, key: Key) -> PadKey<Msg> {
    super::widgets::key(label, kind, Msg::Key(key))
}

fn digit(d: char) -> PadKey<Msg> {
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    k(
        DIGITS[d as usize - '0' as usize],
        Kind::Digit,
        Key::Digit(d),
    )
}

fn op(label: &'static str, o: Op) -> PadKey<Msg> {
    k(label, Kind::Op, Key::Op(o))
}

fn backspace() -> PadKey<Msg> {
    key("⌫", Kind::Edit, Msg::Key(Key::Back))
        .icon(Icon::Hero("backspace"))
        .on_long(Msg::Key(Key::Clear))
}

fn func(label: &'static str, f: &'static str) -> PadKey<Msg> {
    k(label, Kind::Func, Key::Func(f))
}

/// 4 by 5: the four operations, per cent, the sign.
fn basic_keys() -> Vec<PadKey<Msg>> {
    vec![
        k("C", Kind::Edit, Key::Clear),
        backspace(),
        k("%", Kind::Op, Key::Postfix("%")),
        op("÷", Op::Div),
        digit('7'),
        digit('8'),
        digit('9'),
        op("×", Op::Mul),
        digit('4'),
        digit('5'),
        digit('6'),
        op("−", Op::Sub),
        digit('1'),
        digit('2'),
        digit('3'),
        op("+", Op::Add),
        k("±", Kind::Digit, Key::Negate),
        digit('0'),
        k(".", Kind::Digit, Key::Point),
        k("=", Kind::Equals, Key::Equals),
    ]
}

/// 5 by 8: functions, powers and roots, parentheses and constants above the digits.
fn scientific_keys() -> Vec<PadKey<Msg>> {
    vec![
        func("sin", "sin("),
        func("cos", "cos("),
        func("tan", "tan("),
        func("ln", "ln("),
        func("log", "log("),
        func("sin⁻¹", "sin⁻¹("),
        func("cos⁻¹", "cos⁻¹("),
        func("tan⁻¹", "tan⁻¹("),
        func("eˣ", "e^("),
        func("10ˣ", "10^("),
        k("x²", Kind::Func, Key::Postfix("²")),
        func("√x", "√("),
        k("xʸ", Kind::Func, Key::Op(Op::Pow)),
        k("x!", Kind::Func, Key::Postfix("!")),
        k("1/x", Kind::Func, Key::Postfix("⁻¹")),
        k("(", Kind::Func, Key::Open),
        k(")", Kind::Func, Key::Close),
        k("π", Kind::Func, Key::Const("π")),
        k("e", Kind::Func, Key::Const("e")),
        k("Ans", Kind::Func, Key::Const("Ans")),
        digit('7'),
        digit('8'),
        digit('9'),
        k("C", Kind::Edit, Key::Clear),
        backspace(),
        digit('4'),
        digit('5'),
        digit('6'),
        op("×", Op::Mul),
        op("÷", Op::Div),
        digit('1'),
        digit('2'),
        digit('3'),
        op("+", Op::Add),
        op("−", Op::Sub),
        k("±", Kind::Digit, Key::Negate),
        digit('0'),
        k(".", Kind::Digit, Key::Point),
        k("%", Kind::Op, Key::Postfix("%")),
        k("=", Kind::Equals, Key::Equals),
    ]
}

impl CalcApp {
    pub(super) fn main_view(&mut self, cx: &Ctx) -> El<Msg> {
        match self.screen {
            Screen::Calc => self.calc_view(cx),
            Screen::History => app_frame(cx, "History", Msg::Back, self.history_view()),
            Screen::ConfirmClear => {
                app_frame(cx, "Clear the history", Msg::Back, self.confirm_view())
            }
        }
    }

    /// The two lines of the display.
    fn display_lines(&self) -> (super::widgets::Line, super::widgets::Line) {
        let c = &self.save.calc;
        if c.done {
            return (
                line(format!("{} =", c.text()), 36.0, 24.0, 400, INK_2),
                line(format::shown(c.ans), 88.0, 40.0, 600, INK),
            );
        }
        let expr = if c.pieces.is_empty() {
            "0".to_string()
        } else {
            c.text()
        };
        let lower = match (c.error, c.preview()) {
            (Some(e), _) => line(e.text(), 32.0, 24.0, 600, INK),
            (None, Some(v)) => line(format!("= {}", format::shown(v)), 44.0, 28.0, 400, INK_2),
            (None, None) => line("", 44.0, 28.0, 400, INK_2),
        };
        (line(expr, 68.0, 30.0, 500, INK), lower)
    }

    fn calc_view(&self, cx: &Ctx) -> El<Msg> {
        let sci = self.save.scientific;
        let header = row(vec![])
            .push(icon_button(Icon::Close, Msg::Close).el())
            .flex(1, label("Calculator", TITLE).lines(1).el())
            .push(icon_button(Icon::Hero("clock"), Msg::History).el())
            .gap(S)
            .padding(Insets::new(0, MARGIN - S, 0, MARGIN - S))
            .cross(Cross::Center);
        let mut modes = row(vec![])
            .fixed(
                400,
                segmented(
                    vec!["Basic".into(), "Scientific".into()],
                    usize::from(sci),
                    Msg::Keys,
                )
                .el(),
            )
            .spacer();
        if sci {
            let a = usize::from(self.save.calc.angle == Angle::Rad);
            modes = modes.fixed(
                220,
                segmented(vec!["Deg".into(), "Rad".into()], a, Msg::Angle).el(),
            );
        }
        let modes = modes.cross(Cross::Center).padding(Insets::xy(MARGIN, 0));
        let (upper, lower) = self.display_lines();
        let keys = if sci {
            keypad(5, scientific_keys())
        } else {
            keypad(4, basic_keys())
        };
        column(vec![])
            .fixed(STATUS_H, app_status_bar(cx).el())
            .fixed(72, header.el())
            .fixed(72, modes.el())
            .fixed(if sci { 230 } else { 330 }, display(upper, lower).el())
            .flex(
                1,
                padding(Insets::new(M, MARGIN, L, MARGIN), keys.el()).el(),
            )
            .el()
    }

    fn history_view(&self) -> El<Msg> {
        let h = &self.save.calc.history;
        if h.is_empty() {
            return column(vec![pad(label(
                "Nothing worked out yet. Each answer you get with = is kept here.",
                BODY,
            )
            .center()
            .el())])
            .padding(Insets::new(XXL, 0, 0, 0))
            .el();
        }
        let (range, pages) = page_range(h.len(), PER_PAGE, self.page);
        let mut col = column(vec![pad(label(
            "Tap a calculation to put its answer into the calculator.",
            CAPTION,
        )
        .el())])
        .gap(0);
        col = col.push(sized(None, Some(S as u32), spacer_el()).el());
        for i in range {
            let e = &h[i];
            col = col.push(
                list_row(e.expr.clone())
                    .subtitle(format!("= {}", format::shown(e.value)))
                    .on_tap(Msg::Use(i))
                    .el(),
            );
        }
        col = col.spacer();
        if pages > 1 {
            col = col.push(pad(
                pager(self.page, pages, Msg::PrevPage, Msg::NextPage).el()
            ));
        }
        col.push(pad(row(vec![])
            .spacer()
            .push(secondary("Clear history", Msg::ClearHistory).el())
            .el()))
            .gap(S)
            .padding(Insets::new(S, 0, L, 0))
            .el()
    }

    fn confirm_view(&self) -> El<Msg> {
        let n = self.save.calc.history.len();
        let what = if n == 1 {
            "The calculation".to_string()
        } else {
            format!("All {n} calculations")
        };
        column(vec![
            pad(label(
                format!("{what} in the history will be taken away. The last answer (Ans) is kept."),
                BODY,
            )
            .el()),
            pad(row(vec![])
                .spacer()
                .push(secondary("Cancel", Msg::Back).el())
                .push(primary("Clear", Msg::ConfirmClear).el())
                .gap(M)
                .el()),
        ])
        .gap(XL)
        .padding(Insets::new(XL, 0, 0, 0))
        .el()
    }
}
