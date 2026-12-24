//! An achievement's condition, as RetroAchievements writes it (its `MemAddr`), and when it
//! comes true: the rules of rcheevos (github.com/RetroAchievements/rcheevos), tested once
//! after every picture of the game.
//!
//! A condition is groups of tests apart by `S` (the core, then alternatives, one of which
//! must hold with the core), each of tests apart by `_`: `[flag:]operand [op operand][(hits)]`.
//! Operands are memory (`0xH1234` a byte, `0x 1234` two, `0xX1234` four, `0xM1234` a bit,
//! ... with `d` before for the value a picture ago, `p` for the one before it last changed,
//! `b` for BCD, `~` turned over) or numbers (`12`, `h1A`, `v-2`). The flags are PauseIf,
//! ResetIf, AddSource, SubSource, AddHits, SubHits, AndNext, OrNext, Measured, MeasuredIf,
//! AddAddress, Trigger, Remember and ResetNextIf; floating point is not done, and an
//! achievement that has it is left out.
//!
//! An achievement does not come true in the picture it is switched on in if its condition
//! holds then: it waits for it to be false first, as rcheevos does, so one is not given for
//! a moment that was already past when the game started.

/// Memory as RetroAchievements numbers it, a byte at a time.
pub trait Memory {
    fn peek(&self, addr: u32) -> u8;
}

impl<F: Fn(u32) -> u8> Memory for F {
    fn peek(&self, addr: u32) -> u8 {
        self(addr)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Size {
    Bit(u8),
    Low,
    High,
    BitCount,
    /// Bytes, little end first.
    Le(u8),
    /// Bytes, big end first.
    Be(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Value,
    Delta,
    Prior,
    Bcd,
    Invert,
}

#[derive(Clone, Debug, PartialEq)]
enum Operand {
    Const(i64),
    Mem {
        size: Size,
        kind: Kind,
        addr: u32,
        last: Option<i64>,
        prior: i64,
    },
    Recall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Mul,
    Div,
    And,
    Xor,
    Mod,
    Add,
    Sub,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flag {
    Standard,
    PauseIf,
    ResetIf,
    AddSource,
    SubSource,
    AddHits,
    SubHits,
    AndNext,
    OrNext,
    Measured,
    MeasuredIf,
    AddAddress,
    Trigger,
    Remember,
    ResetNextIf,
}

impl Flag {
    /// Changes what the next test reads, rather than testing.
    fn modifies(self) -> bool {
        matches!(
            self,
            Flag::AddSource | Flag::SubSource | Flag::AddAddress | Flag::Remember
        )
    }
    /// Leads into the next test.
    fn chains(self) -> bool {
        self.modifies()
            || matches!(
                self,
                Flag::AddHits | Flag::SubHits | Flag::AndNext | Flag::OrNext | Flag::ResetNextIf
            )
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Cond {
    flag: Flag,
    left: Operand,
    op: Op,
    right: Operand,
    need: u32,
    hits: u32,
    /// Part of a chain that ends in a PauseIf: tested first.
    pause: bool,
    /// Its test, this picture.
    now: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
struct Group {
    conds: Vec<Cond>,
}

/// Where an achievement is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Its condition held when it was switched on: it waits for it not to.
    Waiting,
    Active,
    Triggered,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trigger {
    groups: Vec<Group>,
    pub state: State,
    recall: i64,
}

fn parse_operand(s: &mut &str) -> Option<Operand> {
    let t = *s;
    let digits = |t: &str, radix: u32| -> Option<(i64, usize)> {
        let n = t.chars().take_while(|c| c.is_digit(radix)).count();
        (n > 0).then(|| (i64::from_str_radix(&t[..n], radix).ok().unwrap_or(0), n))
    };
    if let Some(rest) = t.strip_prefix("{recall}") {
        *s = rest;
        return Some(Operand::Recall);
    }
    let first = t.chars().next()?;
    // Numbers.
    match first {
        'h' | 'H' => {
            let (v, n) = digits(&t[1..], 16)?;
            *s = &t[1 + n..];
            return Some(Operand::Const(v.min(0xFFFF_FFFF)));
        }
        'v' | 'V' | '+' | '-' => {
            let mut r = if matches!(first, 'v' | 'V') {
                &t[1..]
            } else {
                t
            };
            let neg = r.starts_with('-');
            r = r.trim_start_matches(['+', '-']);
            let (v, n) = digits(r, 10)?;
            *s = &r[n..];
            return Some(Operand::Const(if neg { -v } else { v }));
        }
        '1'..='9' => {
            let (v, n) = digits(t, 10)?;
            *s = &t[n..];
            return Some(Operand::Const(v.min(0xFFFF_FFFF)));
        }
        '0' if !t[1..].starts_with(['x', 'X']) => {
            let (v, n) = digits(t, 10)?;
            *s = &t[n..];
            return Some(Operand::Const(v));
        }
        // Floating point: not done.
        'f' | 'F' => return None,
        _ => {}
    }
    // Memory.
    let (kind, rest) = match first {
        'd' | 'D' => (Kind::Delta, &t[1..]),
        'p' | 'P' => (Kind::Prior, &t[1..]),
        'b' | 'B' => (Kind::Bcd, &t[1..]),
        '~' => (Kind::Invert, &t[1..]),
        _ => (Kind::Value, t),
    };
    let rest = rest
        .strip_prefix("0x")
        .or_else(|| rest.strip_prefix("0X"))?;
    let c = rest.chars().next()?;
    let (size, rest) = match c.to_ascii_lowercase() {
        'h' => (Size::Le(1), &rest[1..]),
        ' ' => (Size::Le(2), &rest[1..]),
        'x' => (Size::Le(4), &rest[1..]),
        'w' => (Size::Le(3), &rest[1..]),
        'i' => (Size::Be(2), &rest[1..]),
        'j' => (Size::Be(3), &rest[1..]),
        'g' => (Size::Be(4), &rest[1..]),
        'l' => (Size::Low, &rest[1..]),
        'u' => (Size::High, &rest[1..]),
        'k' => (Size::BitCount, &rest[1..]),
        'm'..='t' => (Size::Bit(c.to_ascii_lowercase() as u8 - b'm'), &rest[1..]),
        c if c.is_ascii_hexdigit() => (Size::Le(2), rest),
        _ => return None,
    };
    let (addr, n) = digits(rest, 16)?;
    *s = &rest[n..];
    Some(Operand::Mem {
        size,
        kind,
        addr: addr as u32,
        last: None,
        prior: 0,
    })
}

fn parse_op(s: &mut &str) -> Op {
    let ops = [
        ("==", Op::Eq),
        ("!=", Op::Ne),
        ("<=", Op::Le),
        (">=", Op::Ge),
        ("=", Op::Eq),
        ("<", Op::Lt),
        (">", Op::Gt),
        ("*", Op::Mul),
        ("/", Op::Div),
        ("&", Op::And),
        ("^", Op::Xor),
        ("%", Op::Mod),
        ("+", Op::Add),
        ("-", Op::Sub),
    ];
    for (text, op) in ops {
        if let Some(rest) = s.strip_prefix(text) {
            *s = rest;
            return op;
        }
    }
    Op::None
}

fn parse_cond(text: &str) -> Option<Cond> {
    let mut s = text;
    let flag = match s.as_bytes() {
        [c, b':', ..] => {
            s = &s[2..];
            match c.to_ascii_uppercase() {
                b'P' => Flag::PauseIf,
                b'R' => Flag::ResetIf,
                b'A' => Flag::AddSource,
                b'B' => Flag::SubSource,
                b'C' => Flag::AddHits,
                b'D' => Flag::SubHits,
                b'N' => Flag::AndNext,
                b'O' => Flag::OrNext,
                b'M' | b'G' => Flag::Measured,
                b'Q' => Flag::MeasuredIf,
                b'I' => Flag::AddAddress,
                b'T' => Flag::Trigger,
                b'K' => Flag::Remember,
                b'Z' => Flag::ResetNextIf,
                _ => return None,
            }
        }
        _ => Flag::Standard,
    };
    let left = parse_operand(&mut s)?;
    let mut op = parse_op(&mut s);
    let compares = matches!(op, Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge);
    let right = if op == Op::None {
        if !flag.modifies() && flag != Flag::Measured {
            return None;
        }
        Operand::Const(if flag.modifies() { 0 } else { 1 })
    } else {
        let r = parse_operand(&mut s)?;
        if flag.modifies() && compares {
            // An old test left on a modifier: only its left side counts.
            op = Op::None;
            Operand::Const(0)
        } else {
            r
        }
    };
    let mut need = 0;
    if let Some(rest) = s.strip_prefix('(').or_else(|| s.strip_prefix('.')) {
        let n = rest.chars().take_while(|c| c.is_ascii_digit()).count();
        need = rest[..n].parse().ok()?;
        s = &rest[n + 1..];
    }
    if !s.is_empty() {
        return None;
    }
    if op == Op::None {
        need = 0;
    }
    Some(Cond {
        flag,
        left,
        op,
        right,
        need,
        hits: 0,
        pause: false,
        now: false,
    })
}

impl Trigger {
    /// A condition as RetroAchievements writes it; `None` for one it cannot do.
    pub fn parse(text: &str) -> Option<Trigger> {
        let mut groups = Vec::new();
        // The core may be empty ("S..." starts with alternatives).
        for (i, part) in text.split(['S', 's']).enumerate() {
            let mut g = Group::default();
            if !part.is_empty() {
                for c in part.split('_') {
                    g.conds.push(parse_cond(c)?);
                }
            } else if i > 0 {
                return None;
            }
            // A chain belongs to the test it leads into: one ending in a PauseIf is paused.
            let mut end = Flag::Standard;
            for c in g.conds.iter_mut().rev() {
                if !c.flag.chains() {
                    end = c.flag;
                }
                c.pause = end == Flag::PauseIf;
            }
            groups.push(g);
        }
        Some(Trigger {
            groups,
            state: State::Waiting,
            recall: 0,
        })
    }

    /// After a picture: whether it has just come true (once).
    pub fn test(&mut self, m: &dyn Memory) -> bool {
        if self.state == State::Triggered {
            return false;
        }
        let mut core = true;
        let mut any_alt = false;
        let mut reset = false;
        let alts = self.groups.len() > 1;
        for (i, g) in self.groups.iter_mut().enumerate() {
            // Each group remembers on its own.
            self.recall = 0;
            read(g, m, &mut self.recall);
            let (ok, was_reset) = g.test();
            reset |= was_reset;
            if i == 0 {
                core = ok;
            } else {
                any_alt |= ok;
            }
        }
        let mut now = core && (!alts || any_alt);
        if reset {
            for g in &mut self.groups {
                for c in &mut g.conds {
                    c.hits = 0;
                }
            }
            now = false;
        }
        match self.state {
            State::Waiting if now => {
                for g in &mut self.groups {
                    for c in &mut g.conds {
                        c.hits = 0;
                    }
                }
                false
            }
            State::Waiting => {
                self.state = State::Active;
                false
            }
            _ if now => {
                self.state = State::Triggered;
                true
            }
            _ => false,
        }
    }
}

fn bcd(v: i64) -> i64 {
    let mut out = 0;
    let mut scale = 1;
    let mut v = v as u64;
    while v > 0 {
        out += (v & 0xF) as i64 * scale;
        scale *= 10;
        v >>= 4;
    }
    out
}

fn mem_value(m: &dyn Memory, size: Size, addr: u32) -> i64 {
    let byte = |a: u32| m.peek(a) as i64;
    match size {
        Size::Bit(b) => byte(addr) >> b & 1,
        Size::Low => byte(addr) & 0xF,
        Size::High => byte(addr) >> 4,
        Size::BitCount => (byte(addr) as u8).count_ones() as i64,
        Size::Le(n) => (0..n as u32).fold(0, |v, i| v | byte(addr.wrapping_add(i)) << (8 * i)),
        Size::Be(n) => (0..n as u32).fold(0, |v, i| v << 8 | byte(addr.wrapping_add(i))),
    }
}

fn size_mask(size: Size) -> i64 {
    match size {
        Size::Bit(_) => 1,
        Size::Low | Size::High => 0xF,
        Size::BitCount => 0xF,
        Size::Le(n) | Size::Be(n) => (1i64 << (8 * n as i64)) - 1,
    }
}

/// An operand's value now, `offset` added to a memory address; its last values move on.
fn value(o: &mut Operand, m: &dyn Memory, offset: u32, recall: i64) -> i64 {
    match o {
        Operand::Const(v) => *v,
        Operand::Recall => recall,
        Operand::Mem {
            size,
            kind,
            addr,
            last,
            prior,
        } => {
            let now = mem_value(m, *size, addr.wrapping_add(offset));
            // A picture ago, before the first: 0, as rcheevos.
            let was = last.unwrap_or(0);
            if now != was {
                *prior = was;
            }
            *last = Some(now);
            match kind {
                Kind::Value => now,
                Kind::Delta => was,
                Kind::Prior => *prior,
                Kind::Bcd => bcd(now),
                Kind::Invert => !now & size_mask(*size),
            }
        }
    }
}

/// Values are unsigned 32-bit numbers, and sums wrap round, as in rcheevos.
const U32: i64 = 0xFFFF_FFFF;

fn arith(op: Op, a: i64, b: i64) -> i64 {
    let (a, b) = (a & U32, b & U32);
    let v = match op {
        Op::Mul => a.wrapping_mul(b),
        Op::Div => a.checked_div(b).unwrap_or(0),
        Op::Mod => a.checked_rem(b).unwrap_or(0),
        Op::And => a & b,
        Op::Xor => a ^ b,
        Op::Add => a.wrapping_add(b),
        Op::Sub => a.wrapping_sub(b),
        _ => a,
    };
    v & U32
}

fn compare(op: Op, a: i64, b: i64) -> bool {
    let (a, b) = (a & U32, b & U32);
    match op {
        Op::Eq => a == b,
        Op::Ne => a != b,
        Op::Lt => a < b,
        Op::Le => a <= b,
        Op::Gt => a > b,
        Op::Ge => a >= b,
        // A Measured without a test holds.
        _ => true,
    }
}

/// Every test of a group read from memory, in order (so each memory's last values move on
/// once a picture), modifiers carried into the test after them.
fn read(g: &mut Group, m: &dyn Memory, recall: &mut i64) {
    let mut acc = 0i64;
    let mut offset = 0u32;
    for c in &mut g.conds {
        let left = value(&mut c.left, m, offset, *recall);
        let right = value(&mut c.right, m, offset, *recall);
        match c.flag {
            Flag::AddSource => acc = acc.wrapping_add(arith(c.op, left, right)) & U32,
            Flag::SubSource => acc = acc.wrapping_sub(arith(c.op, left, right)) & U32,
            Flag::AddAddress => {
                offset = arith(c.op, left, right).wrapping_add(acc) as u32;
                acc = 0;
                continue;
            }
            Flag::Remember => {
                *recall = acc.wrapping_add(arith(c.op, left, right)) & U32;
                acc = 0;
            }
            _ => {
                c.now = compare(c.op, acc.wrapping_add(left), right);
                acc = 0;
            }
        }
        offset = 0;
    }
}

impl Group {
    /// The rules of the hits: whether the group holds now, and whether a ResetIf held.
    fn test(&mut self) -> (bool, bool) {
        // PauseIfs first: a paused group changes nothing.
        if self.conds.iter().any(|c| c.pause) {
            let (_, paused, _) = self.pass(true);
            if paused {
                return (false, false);
            }
        }
        let (ok, _, reset) = self.pass(false);
        (ok, reset)
    }

    /// One pass over the tests of the pause chains (`pause`) or the others.
    fn pass(&mut self, pause: bool) -> (bool, bool, bool) {
        let (mut ok, mut paused, mut reset) = (true, false, false);
        let (mut and_next, mut or_next, mut reset_next) = (true, false, false);
        let mut add_hits: i64 = 0;
        for c in &mut self.conds {
            if c.pause != pause || c.flag.modifies() {
                continue;
            }
            // The hits, as rc_condset_evaluate_condition_no_add_hits.
            let mut valid = c.now;
            if reset_next {
                c.hits = 0;
                valid = false;
            } else {
                valid = (valid && and_next) || or_next;
                if valid {
                    if c.need == 0 {
                        c.hits = c.hits.saturating_add(1);
                    } else if c.hits < c.need {
                        c.hits += 1;
                        valid = c.hits == c.need;
                    }
                } else if c.hits > 0 {
                    valid = c.hits == c.need;
                }
            }
            and_next = true;
            or_next = false;
            match c.flag {
                Flag::AddHits => {
                    add_hits += c.hits as i64;
                    reset_next = false;
                    continue;
                }
                Flag::SubHits => {
                    add_hits -= c.hits as i64;
                    reset_next = false;
                    continue;
                }
                Flag::ResetNextIf => {
                    reset_next = valid;
                    continue;
                }
                Flag::AndNext => {
                    and_next = valid;
                    continue;
                }
                Flag::OrNext => {
                    or_next = valid;
                    continue;
                }
                _ => {}
            }
            if add_hits != 0 && c.need != 0 {
                valid = (c.hits as i64 + add_hits).max(0) >= c.need as i64;
            }
            add_hits = 0;
            reset_next = false;
            match c.flag {
                Flag::PauseIf => {
                    if valid {
                        paused = true;
                        break;
                    } else if c.need == 0 {
                        c.hits = 0;
                    }
                }
                Flag::ResetIf => {
                    if valid {
                        reset = true;
                        ok = false;
                    }
                }
                _ => ok &= valid,
            }
        }
        (ok, paused, reset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Ram(RefCell<Vec<u8>>);
    impl Memory for Ram {
        fn peek(&self, addr: u32) -> u8 {
            self.0.borrow().get(addr as usize).copied().unwrap_or(0)
        }
    }
    impl Ram {
        fn set(&self, addr: usize, v: u8) {
            self.0.borrow_mut()[addr] = v;
        }
    }
    fn ram() -> Ram {
        Ram(RefCell::new(vec![0; 0x100]))
    }

    #[test]
    fn conditions_are_read() {
        assert!(Trigger::parse("0xH0010=5_0x 0020>d0x 0020_A:0xH0001*2_0xH0002=8.10.").is_some());
        assert!(Trigger::parse("R:0xM0001=1_P:0xX0004!=h10S0xH0002=1(3)S0xH0003=1").is_some());
        assert!(Trigger::parse("ff1234=1").is_none());
        assert!(Trigger::parse("0xH0010").is_none());
        let t = Trigger::parse("I:0xH0001_0xH0002=3").unwrap();
        assert_eq!(t.groups[0].conds.len(), 2);
    }

    #[test]
    fn an_achievement_waits_for_its_condition_to_be_false_first() {
        let m = ram();
        m.set(0x10, 5);
        let mut t = Trigger::parse("0xH0010=5").unwrap();
        assert!(!t.test(&m));
        assert!(!t.test(&m));
        m.set(0x10, 4);
        assert!(!t.test(&m));
        assert_eq!(t.state, State::Active);
        m.set(0x10, 5);
        assert!(t.test(&m));
        assert!(!t.test(&m), "once only");
    }

    #[test]
    fn hits_deltas_and_resets() {
        let m = ram();
        // Coins go up three times, without dying (ResetIf).
        let mut t = Trigger::parse("0xH0001>d0xH0001(3)_R:0xH0002=1").unwrap();
        t.test(&m);
        for n in 1..=2 {
            m.set(1, n);
            assert!(!t.test(&m));
        }
        m.set(2, 1);
        assert!(!t.test(&m), "a death resets the hits");
        m.set(2, 0);
        for n in 3..=4 {
            m.set(1, n);
            assert!(!t.test(&m));
        }
        m.set(1, 5);
        assert!(t.test(&m));
    }

    #[test]
    fn pauses_alternatives_sources_and_addresses() {
        let m = ram();
        // Held five pictures while not paused.
        let mut t = Trigger::parse("0xH0001=1(5)_P:0xH0002=1").unwrap();
        t.test(&m);
        m.set(1, 1);
        m.set(2, 1);
        for _ in 0..10 {
            assert!(!t.test(&m));
        }
        m.set(2, 0);
        let fired: Vec<bool> = (0..5).map(|_| t.test(&m)).collect();
        assert_eq!(fired, [false, false, false, false, true]);

        // The core and one of two alternatives.
        let mut t = Trigger::parse("0xH0003=1S0xH0004=1S0xH0005=1").unwrap();
        t.test(&m);
        m.set(3, 1);
        assert!(!t.test(&m));
        m.set(5, 1);
        assert!(t.test(&m));

        // Two bytes added up; a pointer followed.
        let mut t = Trigger::parse("A:0xH0010_0xH0011=10").unwrap();
        t.test(&m);
        m.set(0x10, 4);
        m.set(0x11, 6);
        assert!(t.test(&m));
        let mut t = Trigger::parse("I:0xH0020_0xH0000=7").unwrap();
        t.test(&m);
        m.set(0x20, 0x30);
        m.set(0x30, 7);
        assert!(t.test(&m));
    }

    #[test]
    fn and_next_add_hits_and_values() {
        let m = ram();
        let mut t = Trigger::parse("N:0xH0001=1_0xH0002=1").unwrap();
        t.test(&m);
        m.set(2, 1);
        assert!(!t.test(&m));
        m.set(1, 1);
        assert!(t.test(&m));
        // Two counted together to four.
        let mut t = Trigger::parse("C:0xH0003=1_0xH0004=1(4)").unwrap();
        t.test(&m);
        m.set(3, 1);
        m.set(4, 1);
        assert!(!t.test(&m));
        assert!(t.test(&m));
        // BCD and bits.
        m.set(0x40, 0x42);
        let mut t = Trigger::parse("b0xH0040=42_0xN0040=1_0xL0040=2").unwrap();
        m.set(0x41, 1);
        assert!(!t.test(&m));
        assert_eq!(t.state, State::Waiting);
        let mut t = Trigger::parse("b0xH0040=42_0xN0040=1_0xL0040=2_0xH0041=0").unwrap();
        t.test(&m);
        m.set(0x41, 0);
        assert!(t.test(&m));
    }

    /// rcheevos' own tests of conditions, turned into steps (with INKBOY_RC_TESTS=<their
    /// JSON>): memory set, tested, hits looked at.
    #[test]
    fn rcheevos_tests_agree() {
        let Ok(path) = std::env::var("INKBOY_RC_TESTS") else {
            return;
        };
        let tests: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let (mut pass, mut fail, mut cannot) = (0, 0, 0);
        for t in tests.as_array().unwrap() {
            let name = t["name"].as_str().unwrap();
            let condset = t["kind"] == "condset";
            let m = Ram(RefCell::new(
                t["ram"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_u64().unwrap() as u8)
                    .collect(),
            ));
            let mut trig: Option<Trigger> = None;
            let mut bad = None;
            'steps: for (i, step) in t["steps"].as_array().unwrap().iter().enumerate() {
                let s = step.as_array().unwrap();
                match s[0].as_str().unwrap() {
                    "set" => {
                        let at = s[1].as_u64().unwrap() as usize;
                        if at < m.0.borrow().len() {
                            m.set(at, s[2].as_u64().unwrap() as u8);
                        }
                    }
                    "parse" => {
                        let text = s[1].as_str().unwrap();
                        trig = if condset {
                            // One group: its tests only (no S).
                            Trigger::parse(text).filter(|t| t.groups.len() == 1)
                        } else {
                            Trigger::parse(text)
                        };
                        if trig.is_none() {
                            cannot += 1;
                            bad = Some(String::new());
                            break 'steps;
                        }
                    }
                    "state" => {
                        if let Some(t) = trig.as_mut() {
                            t.state = match s[1].as_str().unwrap() {
                                "WAITING" => State::Waiting,
                                "TRIGGERED" => State::Triggered,
                                _ => State::Active,
                            };
                        }
                    }
                    "raw" => {
                        let t = trig.as_mut().unwrap();
                        let want = s[1].as_str().unwrap();
                        let fired = t.test(&m);
                        let ok = match want {
                            "TRIGGERED" => fired,
                            "WAITING" => !fired && t.state == State::Waiting,
                            _ => !fired,
                        };
                        if !ok {
                            bad = Some(format!(
                                "step {i}: want {want}, fired {fired}, state {:?}",
                                t.state
                            ));
                            break 'steps;
                        }
                    }
                    "eval" => {
                        let t = trig.as_mut().unwrap();
                        let want = s[1].as_u64().unwrap() == 1;
                        let got = if condset {
                            let g = &mut t.groups[0];
                            t.recall = 0;
                            read(g, &m, &mut t.recall);
                            let (ok, reset) = g.test();
                            if reset {
                                g.conds.iter_mut().for_each(|c| c.hits = 0);
                            }
                            ok
                        } else {
                            t.state = State::Active;
                            t.test(&m)
                        };
                        if got != want {
                            bad = Some(format!("step {i}: eval {got}, want {want}"));
                            break 'steps;
                        }
                    }
                    "hits" => {
                        let t = trig.as_ref().unwrap();
                        let (g, c, n) = (
                            s[1].as_u64().unwrap() as usize,
                            s[2].as_u64().unwrap() as usize,
                            s[3].as_u64().unwrap() as u32,
                        );
                        let got = t.groups.get(g).and_then(|g| g.conds.get(c)).map(|c| c.hits);
                        if got != Some(n) {
                            bad = Some(format!("step {i}: hits[{g}][{c}] {got:?}, want {n}"));
                            break 'steps;
                        }
                    }
                    _ => unreachable!(),
                }
            }
            match bad {
                None => pass += 1,
                Some(why) if why.is_empty() => {}
                Some(why) => {
                    fail += 1;
                    eprintln!("{name}: {why}");
                }
            }
        }
        eprintln!("rcheevos tests: {pass} agree, {fail} differ, {cannot} not done");
    }
}
