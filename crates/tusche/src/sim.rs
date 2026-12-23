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
//! - **The driver holds only so many updates.** More than [`Profile::max_updates`] on
//!   their way, and the panel is [`Full`].
//!
//! Time is passed in ([`SimPanel::at`]). [`SimPanel::view`] is what an eye would see at
//! a moment.

use std::collections::VecDeque;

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
}

impl Dot {
    fn at(&self, now: u64) -> u8 {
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
            wear: Wear::default(),
        }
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
        self.dots.iter().any(|d| now_ms < d.start + d.takes as u64)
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
        std::mem::take(&mut self.wear)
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
                Mode::Mono => quick + quick / 2,
                Mode::Grey => grey,
                Mode::Flash => grey + grey / 3,
            };
            for y in r.y as usize..r.bottom() as usize {
                for x in r.x as usize..r.right() as usize {
                    let d = &mut self.dots[y * self.w + x];
                    let new = frame.pixels[y * frame.width + x];
                    // The modes of two levels show black or white; the grey ones, the
                    // panel's sixteen greys.
                    let new = match u.mode {
                        Mode::Quick | Mode::Mono => (new >= 128) as u8 * 255,
                        Mode::Grey | Mode::Flash => new / 17 * 17,
                    };
                    if u.mode != Mode::Flash && new == d.asked {
                        continue;
                    }
                    if u.mode == Mode::Quick && d.asked != 0 && d.asked != 255 {
                        // The quickest mode does not drive a dot from a grey.
                        self.wear.blind += 1;
                        continue;
                    }
                    let here = d.at(now);
                    if now < d.start + d.takes as u64 {
                        self.wear.turned_round += 1;
                    }
                    // A quick turn leaves a little of what the dot was; a grey update
                    // takes most of the shadows away, a flash all of them.
                    d.shadow = match u.mode {
                        Mode::Quick | Mode::Mono => (d.shadow
                            + if new > d.asked { -SHADOW } else { SHADOW })
                        .clamp(-SHADOW_MOST, SHADOW_MOST),
                        Mode::Grey => d.shadow / 4,
                        Mode::Flash => 0,
                    };
                    *d = Dot {
                        from: here,
                        to: (new as i16 + d.shadow).clamp(0, 255) as u8,
                        asked: new,
                        start: now,
                        takes,
                        flash: u.mode == Mode::Flash,
                        shadow: d.shadow,
                    };
                    match u.mode {
                        Mode::Quick | Mode::Mono => self.wear.quick_turns += 1,
                        Mode::Grey | Mode::Flash => self.wear.grey_turns += 1,
                    }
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
