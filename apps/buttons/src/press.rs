//! Raw key events to logical key + press kind + mapped action (the "press a key to
//! test" model, also usable as the real input resolver).

use crate::keymap::*;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawKey {
    pub code: u16,
    pub down: bool,
    pub time_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Press {
        key: LogicalKey,
        kind: PressKind,
        action: Action,
        time_ms: u64,
    },
    /// A code that maps to no logical key.
    Unknown { code: u16, time_ms: u64 },
}

#[derive(Clone, Copy, Debug, Default)]
struct KeyState {
    down_at: Option<u64>,
    long_fired: bool,
    second: bool,
    pending_short: Option<u64>,
}

fn make_press(
    map: &Keymap,
    ctx: Context,
    key: LogicalKey,
    kind: PressKind,
    time_ms: u64,
) -> Output {
    Output::Press {
        key,
        kind,
        action: map.action(ctx, key, kind),
        time_ms,
    }
}

/// Feed events with `feed`, and call `tick` with the current time while waiting (the
/// next deadline is `next_deadline`) so long presses fire while held and short presses
/// of double-bound keys are released after the window.
pub struct Resolver {
    map: Keymap,
    ctx: Context,
    state: HashMap<LogicalKey, KeyState>,
}

impl Resolver {
    pub fn new(map: Keymap, ctx: Context) -> Self {
        Resolver {
            map,
            ctx,
            state: HashMap::new(),
        }
    }

    pub fn keymap(&self) -> &Keymap {
        &self.map
    }

    pub fn set_keymap(&mut self, map: Keymap) {
        self.map = map;
    }

    pub fn set_context(&mut self, ctx: Context) {
        self.ctx = ctx;
    }

    fn press(&self, key: LogicalKey, kind: PressKind, time_ms: u64) -> Output {
        make_press(&self.map, self.ctx, key, kind, time_ms)
    }

    pub fn feed(&mut self, ev: RawKey) -> Vec<Output> {
        let Some(key) = LogicalKey::from_code(ev.code) else {
            return if ev.down {
                vec![Output::Unknown {
                    code: ev.code,
                    time_ms: ev.time_ms,
                }]
            } else {
                vec![]
            };
        };
        let mut out = self.tick(ev.time_ms);
        let dbl = self.map.double_bound(self.ctx, key);
        let window = self.map.double_press_ms as u64;
        let long_ms = self.map.long_press_ms as u64;
        let (map, ctx) = (&self.map, self.ctx);
        let st = self.state.entry(key).or_default();
        if ev.down {
            if st.down_at.is_some() {
                return out; // auto-repeat or duplicate down
            }
            st.down_at = Some(ev.time_ms);
            st.long_fired = false;
            st.second = dbl
                && st
                    .pending_short
                    .is_some_and(|t| ev.time_ms.saturating_sub(t) <= window);
            if st.second {
                st.pending_short = None;
            }
        } else if let Some(t0) = st.down_at.take() {
            let held = ev.time_ms.saturating_sub(t0);
            if st.long_fired {
                // already reported
            } else if st.second {
                st.second = false;
                out.push(make_press(map, ctx, key, PressKind::Double, ev.time_ms));
            } else if held >= long_ms {
                out.push(make_press(map, ctx, key, PressKind::Long, ev.time_ms));
            } else if dbl {
                st.pending_short = Some(ev.time_ms);
            } else {
                out.push(make_press(map, ctx, key, PressKind::Short, ev.time_ms));
            }
            st.second = false;
        }
        out
    }

    /// Emit presses that became due at `now`.
    pub fn tick(&mut self, now: u64) -> Vec<Output> {
        let long_ms = self.map.long_press_ms as u64;
        let window = self.map.double_press_ms as u64;
        let mut due: Vec<(u64, LogicalKey, PressKind)> = Vec::new();
        for (&key, st) in self.state.iter_mut() {
            if let Some(t0) = st.down_at {
                if !st.long_fired && !st.second && now.saturating_sub(t0) >= long_ms {
                    st.long_fired = true;
                    due.push((t0 + long_ms, key, PressKind::Long));
                }
            }
            if let Some(t) = st.pending_short {
                if st.down_at.is_none() && now.saturating_sub(t) > window {
                    st.pending_short = None;
                    due.push((t + window, key, PressKind::Short));
                }
            }
        }
        due.sort_by_key(|d| (d.0, d.1));
        due.into_iter()
            .map(|(t, k, kind)| self.press(k, kind, t))
            .collect()
    }

    /// Earliest time at which `tick` will produce something, if any.
    pub fn next_deadline(&self) -> Option<u64> {
        let long_ms = self.map.long_press_ms as u64;
        let window = self.map.double_press_ms as u64;
        self.state
            .values()
            .flat_map(|st| {
                let a = st
                    .down_at
                    .filter(|_| !st.long_fired && !st.second)
                    .map(|t| t + long_ms);
                let b = st
                    .pending_short
                    .filter(|_| st.down_at.is_none())
                    .map(|t| t + window + 1);
                [a, b]
            })
            .flatten()
            .min()
    }
}

/// One line of the test view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestLine {
    pub title: String,
    pub detail: String,
}

/// "Press a key to test" model: shows the last result and a short history.
pub struct TestView {
    res: Resolver,
    last: Option<Output>,
    history: Vec<Output>,
    raw: Option<RawKey>,
    count: usize,
}

const HISTORY: usize = 8;

impl TestView {
    pub fn new(map: Keymap, ctx: Context) -> Self {
        TestView {
            res: Resolver::new(map, ctx),
            last: None,
            history: Vec::new(),
            raw: None,
            count: 0,
        }
    }

    pub fn resolver_mut(&mut self) -> &mut Resolver {
        &mut self.res
    }

    pub fn feed(&mut self, ev: RawKey) {
        self.raw = Some(ev);
        let outs = self.res.feed(ev);
        self.record(outs);
    }

    pub fn tick(&mut self, now: u64) {
        let outs = self.res.tick(now);
        self.record(outs);
    }

    pub fn next_deadline(&self) -> Option<u64> {
        self.res.next_deadline()
    }

    fn record(&mut self, outs: Vec<Output>) {
        for o in outs {
            self.count += 1;
            self.last = Some(o);
            self.history.push(o);
            if self.history.len() > HISTORY {
                self.history.remove(0);
            }
        }
    }

    /// Total results recorded; changes whenever the view needs a redraw.
    pub fn count(&self) -> usize {
        self.count
    }

    pub fn last(&self) -> Option<Output> {
        self.last
    }

    pub fn history(&self) -> &[Output] {
        &self.history
    }

    /// Raw code of the most recent event, for diagnosing unmapped keys.
    pub fn last_raw(&self) -> Option<RawKey> {
        self.raw
    }

    pub fn describe(o: &Output) -> TestLine {
        match *o {
            Output::Press {
                key, kind, action, ..
            } => TestLine {
                title: format!("{} ({} press)", key.name(), kind.name()),
                detail: if action == Action::None {
                    "does nothing".to_string()
                } else {
                    format!("does: {}", action.label())
                },
            },
            Output::Unknown { code, .. } => TestLine {
                title: format!("unknown key, code {code}"),
                detail: "not mapped to a button".to_string(),
            },
        }
    }

    pub fn headline(&self) -> TestLine {
        match &self.last {
            Some(o) => Self::describe(o),
            None => TestLine {
                title: "Press a key".into(),
                detail: String::new(),
            },
        }
    }
}
