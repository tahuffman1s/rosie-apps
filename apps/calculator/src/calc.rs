//! What the keys do to the expression. The expression is kept as the pieces the keys wrote
//! (`7`, `.`, `sin(`, `×`, `Ans`), so ⌫ takes back one key, `sin(` included.

use serde::{Deserialize, Serialize};

use crate::eval::{eval, Angle, CalcError};
use crate::format;

/// The longest expression taken, in characters.
pub const MAX_LEN: usize = 160;
/// Calculations kept in the history.
pub const HISTORY: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

impl Op {
    pub fn sign(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "−",
            Op::Mul => "×",
            Op::Div => "÷",
            Op::Pow => "^",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Digit(char),
    Point,
    Op(Op),
    Open,
    Close,
    /// A function with its opening parenthesis: `sin(`, `√(`, `10^(`.
    Func(&'static str),
    /// `π`, `e`, `Ans`.
    Const(&'static str),
    /// `!`, `²`, `⁻¹`, `%`.
    Postfix(&'static str),
    /// Changes the sign of the number (or group) last written.
    Negate,
    Back,
    Clear,
    Equals,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub expr: String,
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Calc {
    pub pieces: Vec<String>,
    /// The last answer (`Ans`).
    pub ans: f64,
    /// `=` was pressed: the answer is on screen, and the next key starts again or goes on
    /// from it.
    pub done: bool,
    pub angle: Angle,
    /// Newest first.
    pub history: Vec<Entry>,
    /// Why `=` gave nothing.
    #[serde(skip)]
    pub error: Option<CalcError>,
}

impl Default for Calc {
    fn default() -> Self {
        Calc {
            pieces: vec![],
            ans: 0.0,
            done: false,
            angle: Angle::Deg,
            history: vec![],
            error: None,
        }
    }
}

fn is_op(p: &str) -> bool {
    matches!(p, "+" | "−" | "×" | "÷" | "^")
}

fn opens(p: &str) -> bool {
    p.ends_with('(')
}

fn is_postfix(p: &str) -> bool {
    matches!(p, "!" | "²" | "⁻¹" | "%")
}

fn is_const(p: &str) -> bool {
    matches!(p, "π" | "e" | "Ans")
}

/// A digit, a point, or a whole number put in from the history (`1.5E−7`).
fn is_number(p: &str) -> bool {
    !p.is_empty()
        && p.chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || c == '.')
        && p.chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == 'E' || c == '−')
}

/// Whether a piece ends something that has a value (a number, a constant, a group, a postfix
/// sign): what a postfix sign, `)` or `=` can follow.
fn ends_operand(p: &str) -> bool {
    is_number(p) || is_const(p) || p == ")" || is_postfix(p)
}

impl Calc {
    pub fn text(&self) -> String {
        self.pieces.concat()
    }

    fn last(&self) -> Option<&str> {
        self.pieces.last().map(String::as_str)
    }

    fn push(&mut self, p: &str) -> bool {
        if self.text().chars().count() + p.chars().count() > MAX_LEN {
            return false;
        }
        self.pieces.push(p.to_string());
        true
    }

    /// Start a new expression in place of the answer on screen.
    fn fresh(&mut self) {
        if self.done {
            self.pieces.clear();
            self.done = false;
        }
    }

    /// Go on from the answer on screen (`Ans`), for a key that needs something before it.
    fn go_on(&mut self) {
        if self.done {
            self.pieces = vec!["Ans".into()];
            self.done = false;
        }
    }

    /// Parentheses open and not yet closed.
    fn open_count(&self) -> i32 {
        self.pieces
            .iter()
            .map(|p| {
                if opens(p) {
                    1
                } else if p == ")" {
                    -1
                } else {
                    0
                }
            })
            .sum()
    }

    /// The pieces of the number being typed.
    fn current_number(&self) -> String {
        let n = self
            .pieces
            .iter()
            .rev()
            .take_while(|p| is_number(p))
            .count();
        self.pieces[self.pieces.len() - n..].concat()
    }

    /// Where the last operand starts: the number, constant or group (with its function) at the
    /// end, before any postfix signs.
    fn operand_start(&self) -> Option<usize> {
        let mut i = self.pieces.len();
        while i > 0 && is_postfix(&self.pieces[i - 1]) {
            i -= 1;
        }
        let last = self.pieces.get(i.checked_sub(1)?)?;
        if last == ")" {
            let mut depth = 0;
            for j in (0..i).rev() {
                let p = &self.pieces[j];
                if p == ")" {
                    depth += 1;
                } else if opens(p) {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j);
                    }
                }
            }
            None
        } else if is_number(last) {
            Some(
                i - self.pieces[..i]
                    .iter()
                    .rev()
                    .take_while(|p| is_number(p))
                    .count(),
            )
        } else if is_const(last) {
            Some(i - 1)
        } else {
            None
        }
    }

    /// Whether the minus at `i` is a sign (not a subtraction).
    fn is_sign(&self, i: usize) -> bool {
        i == 0 || is_op(&self.pieces[i - 1]) || opens(&self.pieces[i - 1])
    }

    /// Press a key. False when nothing changed.
    pub fn press(&mut self, key: Key) -> bool {
        let had_error = self.error.take().is_some();
        had_error | self.apply(key)
    }

    fn apply(&mut self, key: Key) -> bool {
        match key {
            Key::Digit(d) => {
                self.fresh();
                // A number with a power of ten (put in from the history) is whole.
                if self.current_number().contains('E') {
                    return false;
                }
                // 007 is 7.
                if self.current_number() == "0" {
                    self.pieces.pop();
                }
                self.push(&d.to_string())
            }
            Key::Point => {
                self.fresh();
                let n = self.current_number();
                if n.contains('.') || n.contains('E') {
                    return false;
                }
                if n.is_empty() && !self.push("0") {
                    return false;
                }
                self.push(".")
            }
            Key::Op(op) => self.op(op),
            Key::Open => {
                self.fresh();
                self.push("(")
            }
            Key::Func(f) => {
                self.fresh();
                // 2 then 10^( must not read as 210^(.
                if f.starts_with(|c: char| c.is_ascii_digit())
                    && self.last().is_some_and(is_number)
                    && !self.push("×")
                {
                    return false;
                }
                self.push(f)
            }
            Key::Close => {
                if self.done || self.open_count() <= 0 || !self.last().is_some_and(ends_operand) {
                    return false;
                }
                self.push(")")
            }
            Key::Const(c) => {
                self.fresh();
                self.push(c)
            }
            Key::Postfix(p) => {
                self.go_on();
                if self.pieces.is_empty() && !self.history.is_empty() {
                    self.pieces.push("Ans".into());
                }
                if !self.last().is_some_and(ends_operand) {
                    return false;
                }
                self.push(p)
            }
            Key::Negate => {
                self.go_on();
                self.negate()
            }
            Key::Back => {
                if self.done {
                    // The expression comes back to be changed.
                    self.done = false;
                    return true;
                }
                self.pieces.pop().is_some()
            }
            Key::Clear => {
                let changed = !self.pieces.is_empty() || self.done;
                self.pieces.clear();
                self.done = false;
                changed
            }
            Key::Equals => self.equals(),
        }
    }

    fn op(&mut self, op: Op) -> bool {
        self.go_on();
        let sign = op.sign();
        match self.last() {
            None => {
                if op == Op::Sub {
                    return self.push(sign);
                }
                let start = if self.history.is_empty() { "0" } else { "Ans" };
                self.push(start) && self.push(sign)
            }
            Some(l) if opens(l) => op == Op::Sub && self.push(sign),
            Some(l) if is_op(l) => {
                // A minus after ×, ÷ or ^ is the sign of what follows: 3×−2.
                if op == Op::Sub && matches!(l, "×" | "÷" | "^") {
                    return self.push(sign);
                }
                // Otherwise the new sign takes the place of the last (and of a sign before it).
                while self.last().is_some_and(is_op) {
                    self.pieces.pop();
                }
                match self.last() {
                    None => op == Op::Sub && self.push(sign),
                    Some(l) if opens(l) => op == Op::Sub && self.push(sign),
                    _ => self.push(sign),
                }
            }
            Some(_) => self.push(sign),
        }
    }

    fn negate(&mut self) -> bool {
        let Some(s) = self.operand_start() else {
            // Nothing to change the sign of yet: a sign for what comes.
            let n = self.pieces.len();
            if self.last() == Some("−") && self.is_sign(n - 1) {
                self.pieces.pop();
                return true;
            }
            return self.push("−");
        };
        match s.checked_sub(1).map(|i| self.pieces[i].as_str()) {
            Some("−") if self.is_sign(s - 1) => {
                self.pieces.remove(s - 1);
            }
            Some("−") => self.pieces[s - 1] = "+".into(),
            Some("+") => self.pieces[s - 1] = "−".into(),
            prev => {
                // Side by side (π2 is π×2): the sign needs the × written out, or it would
                // read as a subtraction.
                let times = prev.is_some_and(ends_operand);
                if self.text().chars().count() + 1 + usize::from(times) > MAX_LEN {
                    return false;
                }
                self.pieces.insert(s, "−".into());
                if times {
                    self.pieces.insert(s, "×".into());
                }
            }
        }
        true
    }

    fn equals(&mut self) -> bool {
        if self.done || self.pieces.is_empty() {
            return false;
        }
        let text = self.text();
        match eval(&text, self.ans, self.angle) {
            Ok(v) => {
                self.ans = v;
                self.history.insert(
                    0,
                    Entry {
                        expr: text,
                        value: v,
                    },
                );
                self.history.truncate(HISTORY);
                self.done = true;
            }
            Err(e) => self.error = Some(e),
        }
        true
    }

    /// The value of the expression as typed, when it is more than a number: shown under it.
    pub fn preview(&self) -> Option<f64> {
        if self.done || self.pieces.iter().all(|p| is_number(p)) {
            return None;
        }
        eval(&self.text(), self.ans, self.angle).ok()
    }

    /// Put a number in (a result from the history): it starts the expression again unless the
    /// expression ends in a sign or a parenthesis waiting for it.
    pub fn insert(&mut self, v: f64) {
        if self.done || self.last().is_none_or(ends_operand) {
            self.pieces.clear();
            self.done = false;
        }
        self.error = None;
        let text = format::plain(v);
        let (sign, digits) = match text.strip_prefix('−') {
            Some(d) => (true, d.to_string()),
            None => (false, text),
        };
        if sign {
            self.push("−");
        }
        self.push(&digits);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(c: &mut Calc, s: &str) {
        for ch in s.chars() {
            let k = match ch {
                '0'..='9' => Key::Digit(ch),
                '.' => Key::Point,
                '+' => Key::Op(Op::Add),
                '-' => Key::Op(Op::Sub),
                '*' => Key::Op(Op::Mul),
                '/' => Key::Op(Op::Div),
                '^' => Key::Op(Op::Pow),
                '(' => Key::Open,
                ')' => Key::Close,
                '!' => Key::Postfix("!"),
                '%' => Key::Postfix("%"),
                'n' => Key::Negate,
                'b' => Key::Back,
                'c' => Key::Clear,
                's' => Key::Func("sin("),
                'p' => Key::Const("π"),
                '=' => Key::Equals,
                _ => panic!("{ch}"),
            };
            c.press(k);
        }
    }

    fn typed(s: &str) -> Calc {
        let mut c = Calc::default();
        keys(&mut c, s);
        c
    }

    #[test]
    fn typing_and_equals() {
        let c = typed("12+3*4=");
        assert!(c.done);
        assert_eq!(c.ans, 24.0);
        assert_eq!(
            c.history,
            [Entry {
                expr: "12+3×4".into(),
                value: 24.0
            }]
        );
        assert_eq!(typed("12+3*4").preview(), Some(24.0));
        assert_eq!(typed("12").preview(), None, "a number alone has no preview");
        assert_eq!(
            typed("s30").preview().map(format::plain).as_deref(),
            Some("0.5"),
            "the open parenthesis counts as closed"
        );
    }

    #[test]
    fn after_equals_a_number_starts_again_and_a_sign_goes_on() {
        let mut c = typed("6*7=");
        keys(&mut c, "2");
        assert_eq!((c.text(), c.done), ("2".into(), false));
        let mut c = typed("6*7=");
        keys(&mut c, "+1=");
        assert_eq!((c.history[0].expr.as_str(), c.ans), ("Ans+1", 43.0));
        let mut c = typed("2+3=");
        keys(&mut c, "%");
        assert_eq!(c.text(), "Ans%");
        let mut c = typed("2+3=");
        keys(&mut c, "n");
        assert_eq!(c.text(), "−Ans");
        let mut c = typed("2+3=");
        keys(&mut c, "b");
        assert_eq!(
            (c.text(), c.done),
            ("2+3".into(), false),
            "⌫ brings the expression back to change"
        );
        keys(&mut c, "b");
        assert_eq!(c.text(), "2+");
    }

    #[test]
    fn signs_replace_each_other() {
        assert_eq!(typed("5+*").text(), "5×");
        assert_eq!(typed("5*-").text(), "5×−");
        assert_eq!(typed("5*-+").text(), "5+");
        assert_eq!(typed("5--").text(), "5−");
        assert_eq!(typed("-").text(), "−");
        assert_eq!(typed("*").text(), "0×");
        assert_eq!(typed("1=c*").text(), "Ans×");
        assert_eq!(typed("(*").text(), "(");
        assert_eq!(typed("(-").text(), "(−");
        assert_eq!(typed("2^-").text(), "2^−");
    }

    #[test]
    fn numbers_take_one_point_and_no_leading_zeros() {
        assert_eq!(typed("1.2.3").text(), "1.23");
        assert_eq!(typed(".5").text(), "0.5");
        assert_eq!(typed("007").text(), "7");
        assert_eq!(typed("0.07").text(), "0.07");
        assert_eq!(typed("1+.").text(), "1+0.");
    }

    #[test]
    fn parentheses_close_only_what_is_open() {
        assert_eq!(typed("2)").text(), "2");
        assert_eq!(typed("(2+)").text(), "(2+");
        assert_eq!(typed("(2+3))").text(), "(2+3)");
        assert_eq!(typed("s30)").text(), "sin(30)");
    }

    #[test]
    fn negate_changes_the_last_number() {
        assert_eq!(typed("5n").text(), "−5");
        assert_eq!(typed("5nn").text(), "5");
        assert_eq!(typed("3*5n").text(), "3×−5");
        assert_eq!(typed("3-5n").text(), "3+5");
        assert_eq!(typed("3+5n").text(), "3−5");
        assert_eq!(typed("3-5nn").text(), "3−5");
        assert_eq!(typed("2*(1+2)n").text(), "2×−(1+2)");
        assert_eq!(typed("s30)n").text(), "−sin(30)");
        assert_eq!(typed("5!n").text(), "−5!");
        assert_eq!(typed("p2n").text(), "π×−2");
        assert_eq!(typed("3*n").text(), "3×−");
        assert_eq!(typed("3*nn").text(), "3×");
        assert_eq!(typed("n").text(), "−");
        let mut c = typed("3*5n=");
        assert_eq!(c.ans, -15.0);
        keys(&mut c, "c");
        assert!(c.pieces.is_empty());
    }

    #[test]
    fn a_function_that_starts_with_digits_is_not_glued_to_a_number() {
        let mut c = typed("2");
        c.press(Key::Func("10^("));
        keys(&mut c, "3=");
        assert_eq!((c.history[0].expr.as_str(), c.ans), ("2×10^(3", 2000.0));
    }

    #[test]
    fn back_takes_back_one_key() {
        assert_eq!(typed("s30b").text(), "sin(3");
        assert_eq!(typed("sbb").text(), "");
        assert!(!Calc::default().press(Key::Back));
    }

    #[test]
    fn postfix_needs_something_before_it() {
        assert_eq!(typed("!").text(), "");
        assert_eq!(typed("5+!").text(), "5+");
        assert_eq!(typed("5!").text(), "5!");
        assert_eq!(
            typed("1=c%").text(),
            "Ans%",
            "with a history, Ans comes first"
        );
    }

    #[test]
    fn an_error_is_shown_until_the_next_key() {
        let mut c = typed("1/0=");
        assert_eq!(
            (c.error, c.done, c.history.len()),
            (Some(CalcError::DivZero), false, 0)
        );
        assert!(
            c.press(Key::Close),
            "the key clears the error even when it adds nothing"
        );
        assert_eq!(c.error, None);
        let c = typed("1+=");
        assert_eq!(c.error, Some(CalcError::Syntax));
    }

    #[test]
    fn the_history_is_newest_first_and_kept_short() {
        let mut c = Calc::default();
        for _ in 0..HISTORY + 5 {
            keys(&mut c, "1+1=");
        }
        assert_eq!(c.history.len(), HISTORY);
        keys(&mut c, "c3=");
        assert_eq!(c.history[0].value, 3.0);
    }

    #[test]
    fn a_result_put_back_in() {
        let mut c = typed("2+");
        c.insert(-1.5);
        assert_eq!(c.text(), "2+−1.5");
        let mut c = typed("7");
        c.insert(1e20);
        assert_eq!(c.text(), "1E20");
        keys(&mut c, "5");
        assert_eq!(c.text(), "1E20", "no digits after a power of ten");
        keys(&mut c, "*2=");
        assert_eq!(c.ans, 2e20);
        let mut c = typed("1=");
        c.insert(4.0);
        assert_eq!((c.text(), c.done), ("4".into(), false));
    }

    #[test]
    fn long_expressions_stop_growing() {
        let mut c = Calc::default();
        for _ in 0..MAX_LEN + 20 {
            c.press(Key::Digit('9'));
        }
        assert_eq!(c.text().len(), MAX_LEN);
    }
}
