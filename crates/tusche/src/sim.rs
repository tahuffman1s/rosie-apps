//! A panel made of numbers: what an e-ink screen would show, and when.
//!
//! [`SimPanel`] is a [`Panel`] that models the things that make e-ink hard, well enough
//! to see a program's choices and to measure them without a device:
//!
//! - **A dot takes time to turn.** An update starts its dots towards what they should
//!   be; each gets there after the mode's time ([`Profile::quick_ms`] or
//!   [`Profile::grey_ms`]), and is in between meanwhile. A dot that is asked to turn
//!   again on its way turns round from where it is.
//! - **The quick mode is black and white, and blind to greys.** It drives a dot only
//!   from black or white: a dot that was last shown as a grey stays as it is. That is
//!   why a tile leaves the greys in [`Mode::Mono`].
//! - **Quick turns leave shadows.** A dot turned quick does not come all the way: a
//!   little of what it was stays, more each time, until a grey update takes most of it
//!   away or a flash all of it.
//! - **Some drivers cannot turn a dot round.** With [`SimPanel::without_turning`] a dot
//!   asked to turn again on its way arrives first.
//! - **The driver holds only so many updates.** More than [`Profile::max_updates`] on
//!   their way, and the panel is [`Full`].
//!
//! Time is passed in ([`SimPanel::at`]). [`SimPanel::view`] is what an eye would see at
//! a moment.

#[allow(unused_imports)]
use crate::prelude::*;

use alloc::collections::VecDeque;

use crate::panel::{Frame, Full, Mode, Panel, Profile, Update};

/// How much of a quick turn is left undone, of 255, and the most that builds up.
const SHADOW: i16 = 10;
const SHADOW_MOST: i16 = 60;

#[derive(Clone, Copy, Default)]
struct Dot {
    /// Where it was when it was last started, and where it is going (0 to 255).
    from: u8,
    to: u8,
    /// What it was last asked to be (its shadow apart).
    asked: u8,
    /// When it started (ms) and how long it takes.
    start: u64,
    takes: u16,
    /// A flash: it goes by way of the other end.
    flash: bool,
    /// What quick turns have left undone: it is this much from what it was asked to be,
    /// towards what it was before.
    shadow: i16,
    /// On a panel that cannot turn a dot round: what it was asked to be while on its
    /// way, to be started when it has arrived (what, in which mode, taking how long).
    then: Option<(u8, Mode, u16)>,
}

impl Dot {
    /// Start towards `new` at `now`, in a mode that takes `takes`.
    fn drive(&mut self, new: u8, mode: Mode, takes: u16, now: u64, wear: &mut Wear) {
        if mode != Mode::Flash && new == self.asked {
            return;
        }
        let blind = match mode {
            Mode::Quick => self.asked != 0 && self.asked != 255,
            Mode::Quick4 => self.asked % 85 != 0,
            _ => false,
        };
        if blind {
            // The quick modes do not drive a dot from a grey that is not theirs.
            wear.blind += 1;
            return;
        }
        let here = self.now_at(now);
        if now < self.start + self.takes as u64 {
            wear.turned_round += 1;
        }
        // A quick turn leaves a little of what the dot was; a grey update takes most
        // of the shadows away, a flash all of them.
        let shadow = match mode {
            Mode::Quick | Mode::Quick4 | Mode::Mono => (self.shadow
                + if new > self.asked { -SHADOW } else { SHADOW })
            .clamp(-SHADOW_MOST, SHADOW_MOST),
            Mode::Grey => self.shadow / 4,
            Mode::Flash => 0,
        };
        *self = Dot {
            from: here,
            to: (new as i16 + shadow).clamp(0, 255) as u8,
            asked: new,
            start: now,
            takes,
            flash: mode == Mode::Flash,
            shadow,
            then: None,
        };
        match mode {
            Mode::Quick | Mode::Quick4 | Mode::Mono => wear.quick_turns += 1,
            Mode::Grey | Mode::Flash => wear.grey_turns += 1,
        }
    }

    /// What waited for it to arrive is started, if it has arrived by `now`.
    fn arrive(&mut self, now: u64, wear: &mut Wear) {
        let end = self.start + self.takes as u64;
        if let (Some((new, mode, takes)), true) = (self.then, now >= end) {
            self.then = None;
            self.drive(new, mode, takes, end, wear);
        }
    }

    /// Where it is at `now`, what waits for it to arrive taken into account.
    fn at(&self, now: u64) -> u8 {
        let mut d = *self;
        d.arrive(now, &mut Wear::default());
        d.now_at(now)
    }

    fn now_at(&self, now: u64) -> u8 {
        let t = now.saturating_sub(self.start);
        if self.takes == 0 || t >= self.takes as u64 {
            return self.to;
        }
        let (from, to, k) = (self.from as i64, self.to as i64, t as i64);
        let n = self.takes as i64;
        if self.flash {
            // To the far end first, then back to where it should be.
            let far = if self.to < 128 { 255 } else { 0 };
            return if 2 * k < n {
                (from + (far - from) * 2 * k / n) as u8
            } else {
                (far + (to - far) * (2 * k - n) / n) as u8
            };
        }
        (from + (to - from) * k / n) as u8
    }
}

/// What the panel did since it was made (or the counts were taken).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wear {
    /// Calls taken and refused, and the rectangles in the calls taken.
    pub calls: u64,
    pub refused: u64,
    pub updates: u64,
    /// Dots started on a turn, by kind of mode.
    pub quick_turns: u64,
    pub grey_turns: u64,
    /// Dots a quick update should have turned but could not, because they were greys.
    pub blind: u64,
    /// On a panel that cannot turn a dot round: times a dot was asked to turn on its way
    /// and had to arrive first.
    pub waited: u64,
    /// Dots asked to turn while they were still on their way: turned round before they
    /// had arrived, so that what they were asked to be before was never shown whole.
    pub turned_round: u64,
}

pub struct SimPanel {
    w: usize,
    h: usize,
    profile: Profile,
    now: u64,
    dots: Vec<Dot>,
    /// When each update on its way lands.
    flights: VecDeque<u64>,
    /// Whether a dot on its way can be turned round where it is.
    turns: bool,
    wear: Wear,
}

impl SimPanel {
    /// A panel of `w` by `h` dots, all white and at rest.
    pub fn new(w: usize, h: usize, profile: Profile) -> SimPanel {
        let white = Dot {
            from: 255,
            to: 255,
            asked: 255,
            ..Dot::default()
        };
        SimPanel {
            w,
            h,
            profile,
            now: 0,
            dots: vec![white; w * h],
            flights: VecDeque::new(),
            turns: true,
            wear: Wear::default(),
        }
    }

    /// The same panel with a driver that cannot turn a dot round: a dot that is asked
    /// to turn again on its way arrives first, and then starts for what it was last
    /// asked to be. (Many drivers are so: an update that touches dots on their way
    /// waits for them.)
    pub fn without_turning(mut self) -> SimPanel {
        self.turns = false;
        self
    }

    /// The time, for the calls that follow (ms).
    pub fn at(&mut self, now_ms: u64) -> &mut SimPanel {
        self.now = self.now.max(now_ms);
        self
    }

    pub fn width(&self) -> usize {
        self.w
    }

    pub fn height(&self) -> usize {
        self.h
    }

    /// What is on the panel at `now_ms`: a byte a dot, 0 black to 255 white.
    pub fn view(&self, now_ms: u64) -> Vec<u8> {
        self.dots.iter().map(|d| d.at(now_ms)).collect()
    }

    /// Whether any dot is still on its way at `now_ms`.
    pub fn busy(&self, now_ms: u64) -> bool {
        self.dots
            .iter()
            .any(|d| now_ms < d.start + d.takes as u64 + d.then.map_or(0, |t| t.2 as u64))
    }

    /// How far the panel is from what it was asked to show, once every dot has come to
    /// rest: the sum of its shadows, in dots of full black.
    pub fn shadows(&self) -> u64 {
        self.dots
            .iter()
            .map(|d| d.shadow.unsigned_abs() as u64)
            .sum::<u64>()
            / 255
    }

    /// Updates on their way at the panel's time.
    pub fn in_flight(&mut self) -> usize {
        while self.flights.front().is_some_and(|t| *t <= self.now) {
            self.flights.pop_front();
        }
        self.flights.len()
    }

    pub fn wear(&self) -> Wear {
        self.wear
    }

    pub fn take_wear(&mut self) -> Wear {
        core::mem::take(&mut self.wear)
    }
}

impl Panel for SimPanel {
    fn present(&mut self, frame: &Frame, updates: &[Update]) -> Result<(), Full> {
        if self.in_flight() + updates.len() > self.profile.max_updates {
            self.wear.refused += 1;
            return Err(Full);
        }
        let (now, p) = (self.now, self.profile);
        let (quick, grey) = (p.quick_ms as u16, p.grey_ms as u16);
        for u in updates {
            let r = u.rect.intersect(&crate::Rect::new(
                0,
                0,
                self.w.min(frame.width) as u32,
                self.h.min(frame.height) as u32,
            ));
            let takes = match u.mode {
                Mode::Quick => quick,
                Mode::Quick4 => quick + quick / 4,
                Mode::Mono => quick + quick / 2,
                Mode::Grey => grey,
                Mode::Flash => grey + grey / 3,
            };
            for y in r.y as usize..r.bottom() as usize {
                for x in r.x as usize..r.right() as usize {
                    let d = &mut self.dots[y * self.w + x];
                    d.arrive(now, &mut self.wear);
                    let new = frame.pixels[y * frame.width + x];
                    // The modes of two levels show black or white; the grey ones, the
                    // panel's sixteen greys.
                    let new = match u.mode {
                        Mode::Quick | Mode::Mono => (new >= 128) as u8 * 255,
                        Mode::Quick4 => ((new as u16 + 42) / 85 * 85) as u8,
                        Mode::Grey | Mode::Flash => new / 17 * 17,
                    };
                    if !self.turns && now < d.start + d.takes as u64 {
                        // It cannot be turned round: what is asked of it waits until it
                        // has arrived (the last asked counts).
                        d.then = Some((new, u.mode, takes));
                        self.wear.waited += 1;
                        continue;
                    }
                    d.drive(new, u.mode, takes, now, &mut self.wear);
                }
            }
            self.flights.push_back(now + takes as u64);
        }
        self.flights.make_contiguous().sort_unstable();
        self.wear.calls += 1;
        self.wear.updates += updates.len() as u64;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Canvas, Ink, Rect};

    fn all(mode: Mode) -> [Update; 1] {
        [Update {
            rect: Rect::new(0, 0, 40, 30),
            mode,
        }]
    }

    fn setup() -> (SimPanel, Canvas) {
        let mut c = Canvas::new(40, 30);
        c.fill(Ink::White);
        (SimPanel::new(40, 30, Profile::default()), c)
    }

    #[test]
    fn a_dot_takes_its_time_and_turns_round_on_the_way() {
        let (mut p, mut c) = setup();
        c.rect(Rect::new(0, 0, 10, 10), Ink::Black);
        p.at(0).present(&c.frame(), &all(Mode::Quick)).unwrap();
        assert_eq!(p.view(0)[0], 255);
        let half = p.view(60)[0];
        assert!((100..160).contains(&half), "half way: {half}");
        assert!(p.busy(60) && !p.busy(120));
        assert_eq!(
            p.view(120)[0],
            SHADOW as u8,
            "black, but for a shadow of the white it was"
        );
        assert_eq!(
            p.view(120)[39],
            255,
            "a dot that was not to change was not driven"
        );
        assert_eq!(p.wear().quick_turns, 100);
        // Asked to be white again on the way: it turns round from where it is.
        c.fill(Ink::White);
        p.at(180).present(&c.frame(), &all(Mode::Quick)).unwrap();
        c.rect(Rect::new(0, 0, 10, 10), Ink::Black);
        p.at(200).present(&c.frame(), &all(Mode::Quick)).unwrap();
        let (a, b) = (p.view(200)[0], p.view(230)[0]);
        assert!(a > 20 && b < a, "{a} then {b}");
    }

    #[test]
    fn quick_turns_leave_shadows_that_a_grey_update_lifts_and_a_flash_clears() {
        let (mut p, mut c) = setup();
        for k in 0..6u64 {
            c.fill(if k % 2 == 0 { Ink::Black } else { Ink::White });
            p.at(k * 200)
                .present(&c.frame(), &all(Mode::Quick))
                .unwrap();
        }
        // White again, each dot having been turned to black three times.
        assert!(
            p.view(2000)[0] == 255 && p.shadows() == 0,
            "turns there and back cancel"
        );
        c.fill(Ink::Black);
        p.at(2000).present(&c.frame(), &all(Mode::Quick)).unwrap();
        let rough = p.shadows();
        assert!(rough > 0 && p.view(3000)[0] > 0, "not quite black");
        // A grey mode drives a dot only where it is asked to change; a flash drives all.
        p.at(3000).present(&c.frame(), &all(Mode::Grey)).unwrap();
        assert_eq!(p.shadows(), rough);
        p.at(4000).present(&c.frame(), &all(Mode::Flash)).unwrap();
        let mid = p.view(4000 + 300)[0];
        assert!(mid > 100, "by way of white: {mid}");
        assert_eq!((p.shadows(), p.view(5000)[0]), (0, 0));
    }

    #[test]
    fn the_quick_mode_does_not_drive_a_dot_from_a_grey() {
        let (mut p, mut c) = setup();
        c.fill(Ink::Grey(136));
        p.at(0).present(&c.frame(), &all(Mode::Grey)).unwrap();
        assert_eq!(p.view(1000)[0], 136);
        c.fill(Ink::Black);
        p.at(1000).present(&c.frame(), &all(Mode::Quick)).unwrap();
        assert_eq!(p.view(2000)[0], 136, "left as it was");
        assert_eq!(p.wear().blind, 1200);
        p.at(2000).present(&c.frame(), &all(Mode::Mono)).unwrap();
        assert!(p.view(3000)[0] < 20);
    }

    #[test]
    fn a_panel_that_cannot_turn_a_dot_round_lets_it_arrive_first() {
        let mut c = Canvas::new(40, 30);
        c.fill(Ink::Black);
        let mut p = SimPanel::new(40, 30, Profile::default()).without_turning();
        p.at(0).present(&c.frame(), &all(Mode::Quick)).unwrap();
        // White again a third of the way: it goes on to black first.
        c.fill(Ink::White);
        p.at(40).present(&c.frame(), &all(Mode::Quick)).unwrap();
        assert!(p.view(100)[0] < p.view(40)[0], "still on its way to black");
        assert!(p.view(120)[0] < 20 && p.busy(120));
        assert!(p.view(180)[0] > p.view(120)[0], "then back");
        assert_eq!(p.view(240)[0], 255);
        assert!(!p.busy(240));
        let w = p.wear();
        assert_eq!((w.turned_round, w.waited, w.quick_turns), (0, 1200, 1200));
    }

    #[test]
    fn the_panel_is_full_when_too_much_is_on_its_way() {
        let (mut p, mut c) = setup();
        let many: Vec<Update> = (0..40)
            .map(|k| Update {
                rect: Rect::new(k, 0, 1, 1),
                mode: Mode::Quick,
            })
            .collect();
        c.fill(Ink::Black);
        p.at(0).present(&c.frame(), &many).unwrap();
        assert_eq!(p.present(&c.frame(), &many), Err(Full));
        assert_eq!((p.in_flight(), p.wear().refused), (40, 1));
        assert!(
            p.at(120).present(&c.frame(), &many).is_ok(),
            "they have landed"
        );
    }
}
