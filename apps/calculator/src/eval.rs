//! Reads an expression as the keys write it and works it out.
//!
//! The expression uses the signs on the keys: `+ − × ÷ ^`, `( )`, the postfix `!` (factorial),
//! `²` (square), `⁻¹` (reciprocal) and `%`, `√`, the functions `sin cos tan sin⁻¹ cos⁻¹ tan⁻¹
//! ln log`, the constants `π`, `e` and `Ans` (the last answer), and numbers like `12.5` or
//! `1.5E-7`. The ASCII `- * /` are taken too. Parentheses left open at the end are closed.
//!
//! Precedence, lowest first: `+ −`; `× ÷`; multiplication without a sign (`2π`, `3(4+1)`,
//! `2sin(30)`, so `1÷2π` is `1÷(2π)`); a leading minus; `^` (right to left, so `2^3^2` is
//! 2^9, and `−2^2` is −4); the postfix signs. `a + b%` and `a − b%` add or take away b per cent *of a*, as on a desk
//! calculator; anywhere else `b%` is b/100.

use crate::format::DIGITS;
use std::f64::consts::{E, PI};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub enum Angle {
    #[default]
    Deg,
    Rad,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalcError {
    /// Not a whole expression (a sign with nothing after it, a stray parenthesis, ...).
    Syntax,
    DivZero,
    /// No real answer: the root of a negative number, the logarithm of 0, tan 90°, ...
    Domain,
    /// Past what can be counted (about 1.8 × 10^308).
    Overflow,
}

impl CalcError {
    pub fn text(self) -> &'static str {
        match self {
            CalcError::Syntax => "The expression is not finished",
            CalcError::DivZero => "Cannot divide by zero",
            CalcError::Domain => "No real answer",
            CalcError::Overflow => "Too large to work out",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Func {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Ln,
    Log,
    Sqrt,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Open,
    Close,
    Fact,
    Square,
    Recip,
    Percent,
    Func(Func),
}

/// Names in the order they are tried (the longer of two that start alike first).
const NAMES: [(&str, Func); 9] = [
    ("sin⁻¹", Func::Asin),
    ("cos⁻¹", Func::Acos),
    ("tan⁻¹", Func::Atan),
    ("sin", Func::Sin),
    ("cos", Func::Cos),
    ("tan", Func::Tan),
    ("ln", Func::Ln),
    ("log", Func::Log),
    ("√", Func::Sqrt),
];

fn tokens(s: &str, ans: f64) -> Result<Vec<Tok>, CalcError> {
    let mut out = Vec::new();
    let mut rest = s;
    let mut depth = 0i32;
    'outer: while let Some(c) = rest.chars().next() {
        if c.is_whitespace() {
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if c.is_ascii_digit() || c == '.' {
            let (n, len) = number(rest)?;
            out.push(Tok::Num(n));
            rest = &rest[len..];
            continue;
        }
        for (name, f) in NAMES {
            if let Some(r) = rest.strip_prefix(name) {
                out.push(Tok::Func(f));
                rest = r;
                continue 'outer;
            }
        }
        if let Some(r) = rest.strip_prefix("Ans") {
            out.push(Tok::Num(ans));
            rest = r;
            continue;
        }
        if let Some(r) = rest.strip_prefix("⁻¹") {
            out.push(Tok::Recip);
            rest = r;
            continue;
        }
        let t = match c {
            '+' => Tok::Add,
            '−' | '-' => Tok::Sub,
            '×' | '*' => Tok::Mul,
            '÷' | '/' => Tok::Div,
            '^' => Tok::Pow,
            '(' => {
                depth += 1;
                Tok::Open
            }
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return Err(CalcError::Syntax);
                }
                Tok::Close
            }
            '!' => Tok::Fact,
            '²' => Tok::Square,
            '%' => Tok::Percent,
            'π' => Tok::Num(PI),
            'e' => Tok::Num(E),
            _ => return Err(CalcError::Syntax),
        };
        out.push(t);
        rest = &rest[c.len_utf8()..];
    }
    out.extend(std::iter::repeat_n(Tok::Close, depth.max(0) as usize));
    Ok(out)
}

/// A number at the start of `s` (`12`, `.5`, `3.`, `1.5E-7`), and how many bytes it took.
fn number(s: &str) -> Result<(f64, usize), CalcError> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut dot = false;
    while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
        if b[i] == b'.' {
            if dot {
                return Err(CalcError::Syntax);
            }
            dot = true;
        }
        i += 1;
    }
    if s[..i] == *"." {
        return Err(CalcError::Syntax);
    }
    let mut text = s[..i].to_string();
    if i < b.len() && b[i] == b'E' {
        let mut j = i + 1;
        let mut exp = String::from("e");
        if let Some(c) = s[j..].chars().next() {
            if c == '−' || c == '-' || c == '+' {
                if c != '+' {
                    exp.push('-');
                }
                j += c.len_utf8();
            }
        }
        let start = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j == start {
            return Err(CalcError::Syntax);
        }
        exp.push_str(&s[start..j]);
        text.push_str(&exp);
        i = j;
    }
    text.parse::<f64>()
        .map(|n| (n, i))
        .map_err(|_| CalcError::Syntax)
}

/// A value and whether it is a bare percentage (`5%`), for `a + 5%`.
#[derive(Clone, Copy)]
struct Val {
    v: f64,
    pct: bool,
}

fn val(v: f64) -> Val {
    Val { v, pct: false }
}

struct Parser {
    toks: Vec<Tok>,
    at: usize,
    angle: Angle,
}

impl Parser {
    fn peek(&self) -> Option<Tok> {
        self.toks.get(self.at).copied()
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.peek();
        self.at += 1;
        t
    }

    fn expr(&mut self) -> Result<f64, CalcError> {
        let mut acc = self.term()?.v;
        let mut sum = Sum::new(acc);
        loop {
            let add = match self.peek() {
                Some(Tok::Add) => true,
                Some(Tok::Sub) => false,
                _ => return Ok(acc),
            };
            self.at += 1;
            let rhs = self.term()?;
            let r = if rhs.pct { acc * rhs.v } else { rhs.v };
            acc = sum.clean(check(if add { acc + r } else { acc - r })?, r);
        }
    }

    fn term(&mut self) -> Result<Val, CalcError> {
        let mut acc = self.side_by_side()?;
        loop {
            match self.peek() {
                Some(Tok::Mul) => {
                    self.at += 1;
                    acc = val(check(acc.v * self.side_by_side()?.v)?);
                }
                Some(Tok::Div) => {
                    self.at += 1;
                    let d = self.side_by_side()?.v;
                    if d == 0.0 {
                        return Err(CalcError::DivZero);
                    }
                    acc = val(check(acc.v / d)?);
                }
                _ => return Ok(acc),
            }
        }
    }

    /// Values side by side are multiplied, before × and ÷: 2π, 3(4), 2sin(30), (1)(2), and
    /// 1÷2π is 1÷(2π).
    fn side_by_side(&mut self) -> Result<Val, CalcError> {
        let mut acc = self.unary()?;
        while let Some(Tok::Num(_) | Tok::Open | Tok::Func(_)) = self.peek() {
            acc = val(check(acc.v * self.power()?.v)?);
        }
        Ok(acc)
    }

    fn unary(&mut self) -> Result<Val, CalcError> {
        match self.peek() {
            Some(Tok::Sub) => {
                self.at += 1;
                let v = self.unary()?;
                Ok(Val {
                    v: -v.v,
                    pct: v.pct,
                })
            }
            Some(Tok::Add) => {
                self.at += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Result<Val, CalcError> {
        let base = self.postfix()?;
        if self.peek() != Some(Tok::Pow) {
            return Ok(base);
        }
        self.at += 1;
        let exp = self.unary()?.v;
        pow(base.v, exp).map(val)
    }

    fn postfix(&mut self) -> Result<Val, CalcError> {
        let mut v = val(self.primary()?);
        loop {
            v = match self.peek() {
                Some(Tok::Fact) => val(factorial(v.v)?),
                Some(Tok::Square) => val(pow(v.v, 2.0)?),
                Some(Tok::Recip) => {
                    if v.v == 0.0 {
                        return Err(CalcError::DivZero);
                    }
                    val(1.0 / v.v)
                }
                Some(Tok::Percent) => Val {
                    v: v.v / 100.0,
                    pct: true,
                },
                _ => return Ok(v),
            };
            self.at += 1;
        }
    }

    fn primary(&mut self) -> Result<f64, CalcError> {
        match self.next() {
            Some(Tok::Num(n)) => Ok(n),
            Some(Tok::Open) => {
                let v = self.expr()?;
                match self.next() {
                    Some(Tok::Close) => Ok(v),
                    _ => Err(CalcError::Syntax),
                }
            }
            Some(Tok::Func(f)) => {
                // The keys write a function with its parenthesis, and what follows the group
                // is applied to the function's value: sin(30)² is (sin 30)². Without one
                // the argument binds like a power: √4×2 is (√4)×2, √2^2 is √(2^2).
                let x = match self.peek() {
                    Some(Tok::Open) => self.primary()?,
                    Some(Tok::Sub | Tok::Add) => self.unary()?.v,
                    _ => self.power()?.v,
                };
                apply(f, x, self.angle)
            }
            _ => Err(CalcError::Syntax),
        }
    }
}

/// How far a value may be from a number and still be that number, as a part of its size: a few
/// roundings of a double.
const DUST: f64 = 4.0 * f64::EPSILON;

/// The decimals of `v` when it is a number of at most [`DIGITS`] digits, give or take the dust
/// of binary fractions: 2 for 0.25, 0 for 1200, none for 1÷3. Whole numbers a double counts one
/// by one are exact however long they are.
fn places(v: f64) -> Option<usize> {
    if v.fract() == 0.0 && v.abs() <= 2.0 / f64::EPSILON {
        return Some(0);
    }
    let sci = format!("{:.*e}", DIGITS - 1, v);
    if (sci.parse::<f64>().ok()? - v).abs() > DUST * v.abs() {
        return None;
    }
    let (mant, exp) = sci.split_once('e')?;
    let digits = mant
        .trim_start_matches('-')
        .trim_end_matches('0')
        .trim_end_matches('.')
        .replace('.', "")
        .len() as i32;
    Some((digits - 1 - exp.parse::<i32>().ok()?).max(0) as usize)
}

/// What a sum is made of so far. Taking away numbers of about the same size leaves the dust of
/// their binary fractions in front, where rounding for the screen no longer hides it:
/// 0.1+0.2−0.3 would be 5.55 × 10^-17.
struct Sum {
    /// The most decimals among the numbers, while all of them are short decimals.
    places: Option<usize>,
    /// The size of the largest of them.
    largest: f64,
}

impl Sum {
    fn new(first: f64) -> Sum {
        Sum {
            places: places(first),
            largest: first.abs(),
        }
    }

    /// `v`, the sum with `term` just added or taken away, without the dust.
    fn clean(&mut self, v: f64, term: f64) -> f64 {
        self.places = self.places.zip(places(term)).map(|(a, b)| a.max(b));
        self.largest = self.largest.max(term.abs());
        match self.places {
            // Decimals add up to a decimal with no more places than they have.
            Some(n) => format!("{v:.n$}").parse().unwrap_or(v),
            None if v.abs() <= DUST * self.largest => 0.0,
            None => v,
        }
    }
}

fn check(v: f64) -> Result<f64, CalcError> {
    if v.is_nan() {
        Err(CalcError::Domain)
    } else if v.is_infinite() {
        Err(CalcError::Overflow)
    } else {
        Ok(v)
    }
}

fn pow(b: f64, e: f64) -> Result<f64, CalcError> {
    if b == 0.0 && e < 0.0 {
        return Err(CalcError::DivZero);
    }
    if b < 0.0 && e.fract() != 0.0 {
        // An odd root of a negative number is real: (−8)^(1/3) = −2.
        let inv = 1.0 / e;
        if (inv - inv.round()).abs() < 1e-9 && inv.round() as i64 % 2 != 0 {
            return check(-(-b).powf(e));
        }
        return Err(CalcError::Domain);
    }
    check(b.powf(e))
}

fn factorial(x: f64) -> Result<f64, CalcError> {
    if x < 0.0 || x.fract() != 0.0 {
        return Err(CalcError::Domain);
    }
    if x > 170.0 {
        return Err(CalcError::Overflow);
    }
    Ok((1..=x as u32).fold(1.0, |a, k| a * k as f64))
}

/// Values this close to 0 after a trigonometric function are 0 (sin π is 1.2 × 10^-16 in
/// floating point).
const TINY: f64 = 1e-15;

fn snap(v: f64) -> f64 {
    if v.abs() < TINY {
        0.0
    } else {
        v
    }
}

fn apply(f: Func, x: f64, angle: Angle) -> Result<f64, CalcError> {
    let to_rad = |x: f64| match angle {
        Angle::Deg => x.rem_euclid(360.0).to_radians(),
        Angle::Rad => x,
    };
    let from_rad = |r: f64| match angle {
        Angle::Deg => r.to_degrees(),
        Angle::Rad => r,
    };
    // Whole multiples of 90° are exact.
    let quarter = (angle == Angle::Deg && x.rem_euclid(90.0) == 0.0)
        .then(|| (x.rem_euclid(360.0) / 90.0) as u8);
    let v = match f {
        Func::Sin => match quarter {
            Some(q) => [0.0, 1.0, 0.0, -1.0][q as usize],
            None => snap(to_rad(x).sin()),
        },
        Func::Cos => match quarter {
            Some(q) => [1.0, 0.0, -1.0, 0.0][q as usize],
            None => snap(to_rad(x).cos()),
        },
        Func::Tan => match quarter {
            Some(1 | 3) => return Err(CalcError::Domain),
            Some(_) => 0.0,
            None => {
                let r = to_rad(x);
                if r.cos().abs() < TINY {
                    return Err(CalcError::Domain);
                }
                snap(r.tan())
            }
        },
        Func::Asin | Func::Acos if !(-1.0..=1.0).contains(&x) => return Err(CalcError::Domain),
        Func::Asin => from_rad(x.asin()),
        Func::Acos => from_rad(x.acos()),
        Func::Atan => from_rad(x.atan()),
        Func::Ln | Func::Log if x <= 0.0 => return Err(CalcError::Domain),
        Func::Ln => x.ln(),
        Func::Log => x.log10(),
        Func::Sqrt if x < 0.0 => return Err(CalcError::Domain),
        Func::Sqrt => x.sqrt(),
    };
    check(v)
}

/// Works out `s`, with `ans` for `Ans` and trigonometry in `angle`.
pub fn eval(s: &str, ans: f64, angle: Angle) -> Result<f64, CalcError> {
    let toks = tokens(s, ans)?;
    if toks.is_empty() {
        return Err(CalcError::Syntax);
    }
    let mut p = Parser { toks, at: 0, angle };
    let v = p.expr()?;
    if p.at != p.toks.len() {
        return Err(CalcError::Syntax);
    }
    // −0 shows as 0.
    Ok(if v == 0.0 { 0.0 } else { v })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(s: &str) -> Result<f64, CalcError> {
        eval(s, 0.0, Angle::Deg)
    }

    fn close(s: &str, want: f64) {
        let v = ev(s).unwrap_or_else(|e| panic!("{s}: {e:?}"));
        assert!(
            (v - want).abs() <= 1e-12 * want.abs().max(1.0),
            "{s} = {v}, want {want}"
        );
    }

    #[test]
    fn arithmetic_with_precedence() {
        close("1+2×3", 7.0);
        close("(1+2)×3", 9.0);
        close("10−4−3", 3.0);
        close("100÷10÷5", 2.0);
        close("2^3^2", 512.0);
        close("−2^2", -4.0);
        close("(−2)^2", 4.0);
        close("2^−1", 0.5);
        close("3×−2", -6.0);
        close("−−3", 3.0);
        close("1.5E3+1", 1501.0);
        close("2E−3", 0.002);
        close(".5+3.", 3.5);
        close("7-2*3/4", 5.5);
    }

    #[test]
    fn sums_leave_no_dust() {
        for (s, want) in [
            ("0.1+0.2−0.3", 0.0),
            ("1.1−1−0.1", 0.0),
            ("sin(30)−0.5", 0.0),
            ("√(2)²−2", 0.0),
            ("1−1÷3−2÷3", 0.0),
            ("1234567.89−1234567", 0.89),
            ("100000.1−100000", 0.1),
            ("(0.1+0.2)×10", 3.0),
            ("(0.1+0.2)×10−3", 0.0),
            ("110−100−10%", 9.0),
        ] {
            assert_eq!(ev(s), Ok(want), "{s}");
        }
    }

    #[test]
    fn small_differences_are_kept() {
        for (s, want) in [
            ("1+1E−15−1", 1e-15),
            ("1E−20+2E−20", 3e-20),
            ("1E−300−2E−300", -1e-300),
            ("9007199254740992−9007199254740991", 1.0),
            ("123456789012345−123456789012344", 1.0),
            ("1E300+1", 1e300),
        ] {
            assert_eq!(ev(s), Ok(want), "{s}");
        }
        // Not decimals: worked out as before, to the last bit.
        assert_eq!(ev("1−cos(0.05)"), Ok(1.0 - 0.05f64.to_radians().cos()));
        assert_eq!(ev("π−3.14159265358"), Ok(PI - 3.14159265358));
    }

    #[test]
    fn decimals_of_short_numbers() {
        for (v, want) in [
            (0.0, Some(0)),
            (1200.0, Some(0)),
            (-0.25, Some(2)),
            (0.1 + 0.2, Some(1)),
            (1.5e-7, Some(8)),
            (1.0 / 3.0, None),
            (PI, None),
        ] {
            assert_eq!(places(v), want, "{v}");
        }
    }

    #[test]
    fn multiplication_without_a_sign() {
        close("2π", 2.0 * PI);
        close("3(4+1)", 15.0);
        close("(1+1)(2+2)", 8.0);
        close("2sin(30)", 1.0);
        close("2√(9)", 6.0);
        close("1÷2π", 1.0 / (2.0 * PI));
    }

    #[test]
    fn postfix_signs() {
        close("5!", 120.0);
        close("3!²", 36.0);
        close("3²", 9.0);
        close("−3²", -9.0);
        close("4⁻¹", 0.25);
        close("2^3!", 64.0);
        close("0!", 1.0);
    }

    #[test]
    fn percent_of_what_comes_before() {
        close("200+10%", 220.0);
        close("200−10%", 180.0);
        close("200×10%", 20.0);
        close("50%", 0.5);
        close("(100+50)−20%", 120.0);
    }

    #[test]
    fn functions_and_constants() {
        close("sin(30)", 0.5);
        close("cos(60)", 0.5);
        close("tan(45)", 1.0);
        close("sin⁻¹(1)", 90.0);
        close("cos⁻¹(0)", 90.0);
        close("tan⁻¹(1)", 45.0);
        close("ln(e)", 1.0);
        close("log(1000)", 3.0);
        close("√(16)", 4.0);
        close("√(9)+1", 4.0);
        close("sin(−90)", -1.0);
        close("sin(30)²", 0.25);
        close("√4×2", 4.0);
        close("√(4)!", 2.0);
        close("cos(sin⁻¹(0.5))", 3f64.sqrt() / 2.0);
        close("e^(2)", E * E);
        close("10^(3)", 1000.0);
        close("(−8)^(1÷3)", -2.0);
        assert_eq!(eval("sin(π)", 0.0, Angle::Rad), Ok(0.0));
        assert_eq!(eval("cos(π)", 0.0, Angle::Rad), Ok(-1.0));
        assert_eq!(eval("sin⁻¹(1)", 0.0, Angle::Rad), Ok(PI / 2.0));
    }

    #[test]
    fn whole_quarters_of_a_turn_are_exact() {
        for (s, v) in [
            ("sin(180)", 0.0),
            ("cos(90)", 0.0),
            ("sin(270)", -1.0),
            ("cos(−180)", -1.0),
            ("tan(180)", 0.0),
            ("sin(720)", 0.0),
        ] {
            assert_eq!(ev(s), Ok(v), "{s}");
        }
        assert_eq!(ev("tan(90)"), Err(CalcError::Domain));
        assert_eq!(eval("tan(π÷2)", 0.0, Angle::Rad), Err(CalcError::Domain));
    }

    #[test]
    fn open_parentheses_are_closed_at_the_end() {
        close("sin(30", 0.5);
        close("2×(3+4", 14.0);
        close("√(√(16", 2.0);
    }

    #[test]
    fn the_last_answer() {
        assert_eq!(eval("Ans×2", 21.0, Angle::Deg), Ok(42.0));
        assert_eq!(eval("2Ans", 3.0, Angle::Deg), Ok(6.0));
    }

    #[test]
    fn what_cannot_be_worked_out() {
        assert_eq!(ev("1÷0"), Err(CalcError::DivZero));
        assert_eq!(ev("0⁻¹"), Err(CalcError::DivZero));
        assert_eq!(ev("0^−1"), Err(CalcError::DivZero));
        assert_eq!(ev("√(−1)"), Err(CalcError::Domain));
        assert_eq!(ev("ln(0)"), Err(CalcError::Domain));
        assert_eq!(ev("log(−5)"), Err(CalcError::Domain));
        assert_eq!(ev("sin⁻¹(2)"), Err(CalcError::Domain));
        assert_eq!(ev("2.5!"), Err(CalcError::Domain));
        assert_eq!(ev("(−1)!"), Err(CalcError::Domain));
        assert_eq!(ev("(−4)^(0.5)"), Err(CalcError::Domain));
        assert_eq!(ev("171!"), Err(CalcError::Overflow));
        assert_eq!(ev("10^(400)"), Err(CalcError::Overflow));
        for s in [
            "", "1+", "×2", "()", "1..2", ".", "2)", "1E", "sin", "abc", "+",
        ] {
            assert_eq!(ev(s), Err(CalcError::Syntax), "{s:?}");
        }
    }

    #[test]
    fn minus_zero_is_zero() {
        assert_eq!(ev("−0").map(f64::to_bits), Ok(0f64.to_bits()));
        assert_eq!(ev("0×−1").map(f64::to_bits), Ok(0f64.to_bits()));
    }
}
