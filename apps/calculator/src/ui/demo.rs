//! Fixed scenes for the screenshots (`CALCULATOR_DEMO=<scene>`, see `sim/`).

use rosie_app::AppEnv;

use super::{CalcApp, Screen};
use crate::calc::{Calc, Key, Op};
use crate::eval::Angle;
use crate::store::Save;

/// Press the keys of `s`: digits, `.`, `+ - * / ^ ( ) ! %`, `n` for ±, `=`, and the functions
/// and constants by their key names in brackets (`[sin]`, `[π]`, `[√]`).
pub fn keys(c: &mut Calc, s: &str) {
    let mut rest = s;
    while let Some(ch) = rest.chars().next() {
        if ch == '[' {
            let end = rest.find(']').unwrap();
            let k = match &rest[1..end] {
                "sin" => Key::Func("sin("),
                "cos" => Key::Func("cos("),
                "tan" => Key::Func("tan("),
                "ln" => Key::Func("ln("),
                "log" => Key::Func("log("),
                "√" => Key::Func("√("),
                "²" => Key::Postfix("²"),
                "π" => Key::Const("π"),
                "e" => Key::Const("e"),
                "Ans" => Key::Const("Ans"),
                other => panic!("no key {other}"),
            };
            c.press(k);
            rest = &rest[end + 1..];
            continue;
        }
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
            '=' => Key::Equals,
            _ => panic!("no key {ch}"),
        };
        c.press(k);
        rest = &rest[ch.len_utf8()..];
    }
}

/// A history of a few days' sums.
fn history(c: &mut Calc) {
    for s in [
        "12.5*4=",
        "1200+15%=",
        "[√]2)=",
        "2^10=",
        "365*24*60=",
        "19.99*3-5=",
        "[sin]30)+[cos]60)=",
        "100/7=",
        "6!=",
        "(3+4)*(5-2)=",
        "1/3=",
        "250-12%=",
    ] {
        keys(c, s);
    }
}

pub fn scene(env: &AppEnv, name: &str) -> CalcApp {
    let mut app = CalcApp::from_env(env);
    app.save = Save::default();
    let c = &mut app.save.calc;
    match name {
        "start" => {}
        "typing" => keys(c, "1250*1.08+49.5"),
        "answer" => {
            history(c);
            keys(c, "1250*1.08+49.5=");
        }
        "percent" => keys(c, "84.50+15%"),
        "error" => keys(c, "7/(2-2)="),
        "long" => keys(c, "123456789*987654321+(1234.5678-8765.4321)/3.14159"),
        "scientific" => {
            app.save.scientific = true;
            keys(c, "2[sin]45)[²]+[√]2");
        }
        "radians" => {
            app.save.scientific = true;
            c.angle = Angle::Rad;
            keys(c, "[e]^2-[ln]10)=");
        }
        "large" => {
            app.save.scientific = true;
            keys(c, "25!=");
        }
        "history" | "history-2" | "confirm" => {
            history(c);
            app.screen = if name == "confirm" {
                Screen::ConfirmClear
            } else {
                Screen::History
            };
            if name == "history-2" {
                app.page = 1;
            }
        }
        "history-empty" => app.screen = Screen::History,
        _ => {}
    }
    app
}
