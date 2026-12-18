//! The sound chip, as far as a program can tell without hearing it. Nothing is played (the
//! reader has no speaker), but programs read these registers: whether a channel is still
//! sounding, what the wave channel is reading from its table, and on the colour model the
//! very level each channel puts out. So the four channels are kept exactly, in steps of the
//! chip's own 2 MHz clock.
//!
//! The chip is only brought up to date when something looks at it or changes it (a register
//! access, a step of the sequencer); in between a channel is a countdown, and catching up
//! is a division, not a loop. A game that just plays music pays next to nothing.
//!
//! The behaviour modelled is that of the last Game Boy Color chip (CPU CGB E) and, where a
//! program could tell the difference without the level registers, of the first Game Boy.

use super::state::{Reader, StateError, Writer};

/// What a register reads back besides what was written (the write-only bits).
const MASK: [u8; 0x17] = [
    0x80, 0x3F, 0x00, 0xFF, 0xBF, 0xFF, 0x3F, 0x00, 0xFF, 0xBF, 0x7F, 0xFF, 0x9F, 0xFF, 0xBF, 0xFF,
    0xFF, 0x00, 0x00, 0xBF, 0x00, 0x00, 0x70,
];

const NR10: usize = 0x00;
const NR12: usize = 0x02;
const NR22: usize = 0x07;
const NR30: usize = 0x0A;
const NR42: usize = 0x11;
const NR43: usize = 0x12;
const NR44: usize = 0x13;
const NR52: usize = 0x16;
const WAVE: usize = 0x20;

const LEN_MAX: [u16; 4] = [64, 64, 256, 64];

const DUTY: [u8; 4] = [0b1000_0000, 0b1000_0001, 0b1110_0001, 0b0111_1110];

/// The first step of the sequencer after power-on is dropped.
const SKIP: u8 = 2;
/// It was dropped; the next step does not advance the count.
const SKIPPED: u8 = 1;

/// The clock of a volume envelope: raised half a sequencer step before it acts, and
/// stuck once the volume has reached the end of its way.
#[derive(Clone, Copy, Default)]
struct Envelope {
    volume: u8,
    countdown: u8,
    clock: bool,
    locked: bool,
    should_lock: bool,
}

impl Envelope {
    fn set_clock(&mut self, value: bool, up: bool) {
        if self.clock == value {
            return;
        }
        self.clock = value;
        if value {
            self.should_lock = (self.volume == 0xF && up) || (self.volume == 0 && !up);
        } else {
            self.locked |= self.should_lock;
        }
    }

    /// A step of the envelope; `nrx2` is the channel's volume register.
    fn tick(&mut self, nrx2: u8) -> bool {
        self.set_clock(false, false);
        if self.locked || nrx2 & 7 == 0 {
            return false;
        }
        if nrx2 & 8 != 0 {
            self.volume = self.volume.wrapping_add(1);
        } else {
            self.volume = self.volume.wrapping_sub(1);
        }
        true
    }

    /// Writing the volume register of a sounding channel does not set the volume, but it
    /// does disturb it ("zombie mode").
    fn rewrite(&mut self, value: u8, old: u8) {
        if self.clock {
            self.countdown = value & 7;
        }
        let mut tick = value & 7 != 0 && old & 7 == 0 && !self.locked;
        if value & 0xF == 8 && old & 0xF == 8 && !self.locked {
            tick = true;
        }
        if (value ^ old) & 8 != 0 {
            if value & 8 != 0 {
                if old & 7 == 0 && !self.locked {
                    self.volume ^= 0xF;
                } else {
                    self.volume = 0xEu8.wrapping_sub(self.volume) & 0xF;
                }
                tick = false;
            } else {
                self.volume = 0x10u8.wrapping_sub(self.volume) & 0xF;
            }
        }
        if tick {
            if value & 8 != 0 {
                self.volume = self.volume.wrapping_add(1) & 0xF;
            } else {
                self.volume = self.volume.wrapping_sub(1) & 0xF;
            }
        } else if value & 7 == 0 && self.clock {
            self.set_clock(false, false);
        }
    }

    fn save(&self, w: &mut Writer) {
        w.u8(self.volume);
        w.u8(self.countdown
            | u8::from(self.clock) << 4
            | u8::from(self.locked) << 5
            | u8::from(self.should_lock) << 6);
    }

    fn load(&mut self, r: &mut Reader) -> Result<(), StateError> {
        self.volume = r.u8()?;
        let bits = r.u8()?;
        self.countdown = bits & 7;
        self.clock = bits & 0x10 != 0;
        self.locked = bits & 0x20 != 0;
        self.should_lock = bits & 0x40 != 0;
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
struct Square {
    env: Envelope,
    /// The eleven bits of the frequency registers.
    freq: u16,
    /// Ticks until the next step along the duty pattern, less one.
    countdown: u32,
    /// What is left of the wait after a start, inside `countdown`.
    delay: u32,
    /// Where in the duty pattern the channel stands.
    index: u8,
    /// Started, but nothing has come out yet.
    suppressed: bool,
    /// It has stepped since it was started.
    did_tick: bool,
    /// It stepped in the very tick the chip was last brought up to.
    just_reloaded: bool,
}

#[derive(Clone, Copy, Default)]
struct Wave {
    freq: u16,
    countdown: u32,
    /// Which of the 32 samples is playing.
    index: u8,
    /// The table byte it was taken from.
    byte: u8,
    shift: u8,
    /// The table was read in the very tick the chip was last brought up to: the only
    /// moment the first model lets the program reach it while the channel plays.
    just_read: bool,
}

#[derive(Clone, Copy, Default)]
struct Noise {
    env: Envelope,
    lfsr: u16,
    narrow: bool,
    /// Ticks until the divider's counter steps.
    countdown: u32,
    /// The 14-bit counter one bit of which clocks the shift register.
    counter: u16,
    /// Ticks since power-on: where the 1 MHz and 512 kHz clocks stand.
    alignment: u32,
    lfsr_out: bool,
    did_step: bool,
    reloaded: bool,
    /// The counter runs (the channel was started with its output switched on).
    counting: bool,
    /// The counter runs, heard or not, since the channel was first started.
    background: bool,
    started_silent: bool,
    stepped_narrow: bool,
    bit7_before: bool,
    /// The first model starts the channel a little late off the slower clock.
    delayed_start: u32,
}

pub struct Apu {
    cgb: bool,
    double: bool,
    /// FF10 to FF3F as written; the last sixteen are the wave table.
    reg: [u8; 0x30],
    on: bool,
    ch_on: [bool; 4],
    /// The level each channel last put out.
    sample: [u8; 4],
    len: [u16; 4],
    len_on: [bool; 4],
    /// Steps of the 512 Hz sequencer so far.
    seq: u8,
    skip: u8,
    /// Which half of the 1 MHz clock the square channels run on.
    lf_div: bool,
    /// At double speed the envelopes act a cycle after the sequencer's step.
    env_pending: bool,
    late: bool,
    sq: [Square; 2],
    wave: Wave,
    noise: Noise,
    /// The sweep's own period counter, counting up to 7.
    sweep_countdown: u8,
    /// 1 MHz ticks until the sweep's sum is ready, and until that count starts.
    sweep_calc: u8,
    sweep_reload: u8,
    sweep_addend: u16,
    sweep_shadow: u16,
    sweep_done_addend: u16,
    sweep_unshifted: bool,
    sweep_instant: bool,
    /// Ticks after a start in which the sweep still holds the old frequency.
    restart_hold: u32,
}

impl Apu {
    /// The chip as the boot program leaves it, its `chime` just fading (the Super Game
    /// Boy plays none).
    pub fn new(cgb: bool, chime: bool) -> Apu {
        let mut reg = [0; 0x30];
        reg[0x01] = 0x80;
        reg[NR12] = 0xF3;
        reg[0x14] = 0x77;
        reg[0x15] = 0xF3;
        let mut apu = Apu {
            cgb,
            double: false,
            reg,
            on: true,
            ch_on: [chime, false, false, false],
            sample: [0; 4],
            len: [0; 4],
            len_on: [false; 4],
            seq: 0,
            skip: 0,
            lf_div: true,
            env_pending: false,
            late: false,
            sq: [Square::default(); 2],
            wave: Wave::default(),
            noise: Noise::default(),
            sweep_countdown: 0,
            sweep_calc: 0,
            sweep_reload: 0,
            sweep_addend: 0,
            sweep_shadow: 0,
            sweep_done_addend: 0,
            sweep_unshifted: false,
            sweep_instant: false,
            restart_hold: 0,
        };
        apu.power_on_reset(false);
        apu.ch_on[0] = chime;
        apu
    }

    /// Everything but the registers and the lengths, as power-on leaves it.
    fn power_on_reset(&mut self, skip_first: bool) {
        self.ch_on = [false; 4];
        self.sample = [0; 4];
        self.len_on = [false; 4];
        self.seq = u8::from(skip_first);
        self.skip = if skip_first { SKIP } else { 0 };
        self.lf_div = true;
        self.env_pending = false;
        self.late = false;
        self.sq = [Square {
            countdown: 0xFFFF,
            ..Square::default()
        }; 2];
        self.wave = Wave {
            shift: 4,
            ..Wave::default()
        };
        self.noise = Noise::default();
        self.sweep_countdown = 0;
        self.sweep_calc = 0;
        self.sweep_reload = 0;
        self.sweep_addend = 0;
        self.sweep_shadow = 0;
        self.sweep_done_addend = 0;
        self.sweep_unshifted = false;
        self.sweep_instant = false;
        self.restart_hold = 0;
    }

    /// The processor changed speed.
    pub fn set_double(&mut self, double: bool) {
        if double && !self.double && self.on {
            self.late = !self.late;
        }
        self.double = double;
    }

    /// At double speed the sequencer takes its steps a cycle late: every other time
    /// that speed is entered with the chip on, until the chip is switched off.
    pub fn late(&self) -> bool {
        self.late
    }

    /// The envelopes wait for [`Apu::delayed_envelope`], a cycle from now.
    pub fn env_pending(&self) -> bool {
        self.env_pending
    }

    // ---- time ----

    /// The sweep is counting single ticks: time must pass a cycle at a time.
    fn delicate(&self) -> bool {
        self.sweep_reload != 0
            || self.restart_hold != 0
            || (self.sweep_calc != 0 && (self.reg[NR10] & 7 != 0 || self.sweep_unshifted))
    }

    /// Bring the chip up to date: `ticks` of its 2 MHz clock have passed (two a machine
    /// cycle, one at double speed).
    pub fn run(&mut self, mut ticks: u32) {
        if !self.on {
            return;
        }
        let cycle = if self.double { 1 } else { 2 };
        while ticks > 0 {
            let mut n = if self.delicate() {
                ticks.min(cycle)
            } else {
                ticks
            };
            let start = self.noise.delayed_start;
            if start != 0 {
                n = n.min(start);
                self.noise.delayed_start -= n;
            }
            self.step(n);
            if start == n {
                self.start_noise();
                self.length_switch(3, self.reg[NR44] | 0x80);
            }
            ticks -= n;
        }
    }

    fn step(&mut self, ticks: u32) {
        self.lf_div ^= ticks & 1 != 0;
        self.noise.alignment = self.noise.alignment.wrapping_add(ticks);

        // The sweep's adder works off the 1 MHz clock.
        if self.sweep_reload != 0 || self.sweep_calc != 0 || self.sweep_instant {
            let mut slow = ticks / 2 + u32::from(ticks & 1 != 0 && !self.lf_div);
            if self.sweep_reload as u32 > slow {
                self.sweep_reload -= slow as u8;
                slow = 0;
            } else {
                if self.sweep_reload != 0 && self.sweep_calc == 0 && self.sweep_instant {
                    self.sweep_done();
                }
                self.sweep_instant = false;
                slow -= self.sweep_reload as u32;
                self.sweep_reload = 0;
            }
            if self.sweep_calc != 0 && (self.reg[NR10] & 7 != 0 || self.sweep_unshifted) {
                if self.sweep_calc as u32 > slow {
                    self.sweep_calc -= slow as u8;
                } else {
                    self.sweep_calc = 0;
                    self.sweep_done();
                }
            }
        }
        self.restart_hold = self.restart_hold.saturating_sub(ticks);

        for i in 0..2 {
            if !self.ch_on[i] {
                continue;
            }
            let s = &mut self.sq[i];
            s.delay = s.delay.saturating_sub(ticks);
            if ticks <= s.countdown {
                s.countdown -= ticks;
                s.just_reloaded = false;
                continue;
            }
            let period = u32::from(s.freq ^ 0x7FF) * 2 + 2;
            let left = ticks - s.countdown - 1;
            s.index = ((s.index as u32 + 1 + left / period) & 7) as u8;
            let left = left % period;
            s.countdown = period - 1 - left;
            s.suppressed = false;
            s.did_tick = true;
            s.just_reloaded = left == 0;
            self.square_out(i);
        }

        self.wave.just_read = false;
        if self.ch_on[2] {
            let w = &mut self.wave;
            if ticks > w.countdown {
                let period = u32::from(w.freq ^ 0x7FF) + 1;
                let left = ticks - w.countdown - 1;
                w.index = ((w.index as u32 + 1 + left / period) & 0x1F) as u8;
                let left = left % period;
                w.countdown = period - 1 - left;
                w.byte = self.reg[WAVE + (w.index as usize >> 1)];
                w.just_read = left == 0;
                self.wave_out();
            } else {
                w.countdown -= ticks;
            }
        }

        if self.noise.counting || self.noise.background {
            let n = &mut self.noise;
            let nr43 = self.reg[NR43];
            let divisor = match u32::from(nr43 & 7) << 2 {
                0 => 2,
                d => d,
            };
            if n.countdown == 0 {
                n.countdown = divisor;
            }
            if ticks >= n.countdown {
                let left = ticks - n.countdown;
                let steps = 1 + left / divisor;
                let left = left % divisor;
                n.countdown = divisor - left;
                n.reloaded = left == 0;
                n.did_step = true;
                // The shift register moves each time the chosen bit of the counter rises.
                let bit = nr43 >> 4;
                let from = n.counter as u32;
                n.counter = ((from + steps) & 0x3FFF) as u16;
                if bit < 14 && self.ch_on[3] {
                    let (half, whole) = (1u32 << bit, 2u32 << bit);
                    let rises = (from + steps + half) / whole - (from + half) / whole;
                    self.clock_lfsr(rises);
                }
            } else {
                n.countdown -= ticks;
                n.reloaded = false;
            }
        }
    }

    fn square_out(&mut self, i: usize) {
        let s = &self.sq[i];
        if s.suppressed {
            return;
        }
        let duty = DUTY[(self.reg[i * 5 + 1] >> 6) as usize];
        self.sample[i] = if duty >> s.index & 1 != 0 {
            s.env.volume
        } else {
            0
        };
    }

    fn wave_out(&mut self) {
        let w = &self.wave;
        let nibble = if w.index & 1 != 0 {
            w.byte & 0xF
        } else {
            w.byte >> 4
        };
        self.sample[2] = nibble >> w.shift;
    }

    fn noise_out(&mut self) {
        let n = &mut self.noise;
        n.lfsr_out = n.lfsr & 1 != 0;
        if self.ch_on[3] {
            self.sample[3] = if n.lfsr_out { n.env.volume } else { 0 };
        }
    }

    fn step_lfsr(&mut self) {
        self.clock_lfsr(1);
    }

    /// The shift register moves on `steps` places.
    fn clock_lfsr(&mut self, steps: u32) {
        if steps == 0 {
            return;
        }
        let n = &mut self.noise;
        let high = if n.narrow { 0x4040 } else { 0x4000 };
        let (mut lfsr, mut before) = (n.lfsr, n.lfsr);
        for _ in 0..steps {
            before = lfsr;
            let feedback = (lfsr ^ lfsr >> 1 ^ 1) & 1 != 0;
            lfsr >>= 1;
            if feedback {
                lfsr |= high;
            } else {
                // Not idle: the register may have been switched between its two widths.
                lfsr &= !high;
            }
        }
        n.lfsr = lfsr;
        n.bit7_before = before & 0x80 != 0;
        n.stepped_narrow = n.narrow;
        self.noise_out();
    }

    // ---- the sequencer ----

    /// The divider bit that drives the sequencer fell: a step, 512 times a second.
    /// `div_write` says it fell because the program reset the divider.
    pub fn div_fall(&mut self, div_write: bool) {
        if !self.on {
            return;
        }
        if self.skip == SKIP {
            self.skip = SKIPPED;
            return;
        }
        if self.skip == SKIPPED {
            self.skip = 0;
        } else {
            self.seq = self.seq.wrapping_add(1);
        }
        if self.seq & 7 == 7 {
            let [one, two] = &mut self.sq;
            for env in [&mut one.env, &mut two.env, &mut self.noise.env] {
                if !env.clock {
                    env.countdown = env.countdown.wrapping_sub(1) & 7;
                }
            }
        }
        if self.double && self.cgb {
            self.env_pending = true;
        } else {
            self.tick_envelopes();
        }
        if self.seq & 1 == 1 {
            for c in 0..4 {
                if self.len_on[c] && self.len[c] > 0 {
                    self.len[c] -= 1;
                    if self.len[c] == 0 {
                        self.ch_on[c] = false;
                    }
                }
            }
        }
        if self.seq & 3 == 3 {
            self.sweep_countdown = (self.sweep_countdown + 1) & 7;
            self.sweep_trigger(div_write);
        }
    }

    /// The same bit rose: the envelopes whose time has come get their clock raised, to
    /// act when it falls.
    pub fn div_rise(&mut self) {
        if !self.on {
            return;
        }
        for (c, vol) in [(0, NR12), (1, NR22), (3, NR42)] {
            let nrx2 = self.reg[vol];
            let env = if c == 3 {
                &mut self.noise.env
            } else {
                &mut self.sq[c].env
            };
            if self.ch_on[c] && env.countdown == 0 {
                env.countdown = nrx2 & 7;
                env.set_clock(nrx2 & 7 != 0, nrx2 & 8 != 0);
            }
        }
    }

    /// The envelope step put off by [`Apu::env_pending`].
    pub fn delayed_envelope(&mut self) {
        self.env_pending = false;
        if self.on {
            self.tick_envelopes();
        }
    }

    fn tick_envelopes(&mut self) {
        for (i, vol) in [NR12, NR22].into_iter().enumerate() {
            if self.sq[i].env.clock && self.sq[i].env.tick(self.reg[vol]) && self.ch_on[i] {
                self.square_out(i);
            }
        }
        if self.noise.env.clock && self.noise.env.tick(self.reg[NR42]) && self.ch_on[3] {
            self.sample[3] = if self.noise.lfsr & 1 != 0 {
                self.noise.env.volume
            } else {
                0
            };
        }
    }

    // ---- the sweep ----

    /// The adder has its sum: past the top of the range, the channel falls silent.
    fn sweep_done(&mut self) {
        if self.restart_hold == 0 {
            self.sweep_shadow = self.sq[0].freq;
        }
        let down = self.reg[NR10] & 8 != 0;
        if down {
            self.sweep_addend ^= 0x7FF;
        }
        if self.sweep_shadow + self.sweep_addend > 0x7FF && !down {
            self.ch_on[0] = false;
        }
        self.sweep_done_addend = self.sweep_addend;
    }

    /// The sweep's period has run out: take the new frequency and start the next sum.
    fn sweep_trigger(&mut self, div_write: bool) {
        let nr10 = self.reg[NR10];
        if nr10 & 0x70 == 0 || self.sweep_countdown != 7 {
            return;
        }
        if nr10 & 7 != 0 {
            self.sq[0].freq =
                (self.sweep_addend + self.sweep_shadow + u16::from(nr10 & 8 != 0)) & 0x7FF;
        }
        if self.restart_hold == 0 {
            self.sweep_addend = self.sq[0].freq >> (nr10 & 7);
        }
        self.sweep_calc = nr10 & 7;
        self.sweep_reload = if !self.double && div_write {
            1
        } else {
            1 + u8::from(self.lf_div)
        };
        self.sweep_unshifted = nr10 & 7 == 0;
        self.sweep_countdown = (nr10 >> 4 & 7) ^ 7;
        if self.sweep_calc == 0 {
            self.sweep_instant = true;
        }
    }

    /// A write to the sweep register while the adder is at work upsets its count.
    fn nr10_glitch(&mut self, v: u8) {
        if self.cgb {
            if self.sweep_reload == 2 {
                self.sweep_calc = v & 7;
                if self.sweep_calc == 0 {
                    self.sweep_reload = 0;
                }
            }
            if v & 7 != 0 && self.reg[NR10] & 7 == 0 && !self.lf_div && self.sweep_calc > 1 {
                self.sweep_calc -= 1;
            }
        } else if self.sweep_reload <= u8::from(self.lf_div) && self.sweep_calc != 0 {
            // The first model: an unshifted sum is hurried along.
            if self.reg[NR10] & 7 == 0 && self.lf_div {
                self.sweep_calc -= 1;
                if self.sweep_calc <= 1 {
                    self.sweep_calc = 0;
                    self.sweep_done();
                }
            }
        }
    }

    // ---- registers ----

    pub fn read(&self, addr: u16) -> u8 {
        let i = addr as usize - 0xFF10;
        match i {
            NR52 => {
                let status = (0..4).fold(0, |s, c| s | u8::from(self.ch_on[c]) << c);
                u8::from(self.on) << 7 | 0x70 | status
            }
            0x00..=0x15 => self.reg[i] | MASK[i],
            // While the channel plays, the table answers with the byte being played, and
            // on the first model only in the moment the channel reads it too.
            0x20..=0x2F if !self.ch_on[2] => self.reg[i],
            0x20..=0x2F if self.cgb || self.wave.just_read => {
                self.reg[WAVE + (self.wave.index as usize >> 1)]
            }
            _ => 0xFF,
        }
    }

    /// FF76 and FF77 of the colour model: the level of each channel, two to a byte.
    pub fn pcm(&self, addr: u16) -> u8 {
        let level = |c: usize| if self.ch_on[c] { self.sample[c] } else { 0 };
        if addr == 0xFF76 {
            level(1) << 4 | level(0)
        } else {
            level(3) << 4 | level(2)
        }
    }

    /// `seq_bit` is the state of the divider bit that drives the sequencer.
    pub fn write(&mut self, addr: u16, v: u8, seq_bit: bool) {
        let mut i = addr as usize - 0xFF10;
        if i >= WAVE {
            if self.ch_on[2] {
                if !self.cgb && !self.wave.just_read {
                    return;
                }
                i = WAVE + (self.wave.index as usize >> 1);
            }
            self.reg[i] = v;
            return;
        }
        if i > NR52 {
            return;
        }
        if i == NR52 {
            let on = v & 0x80 != 0;
            if on && !self.on {
                // Whether the first step is dropped hangs on where the divider stands.
                self.power_on_reset(seq_bit);
            } else if !on && self.on {
                self.power_on_reset(false);
                self.reg[..NR52].fill(0);
                if self.cgb {
                    self.len = [0; 4];
                }
            }
            self.on = on;
            self.reg[NR52] = v;
            return;
        }
        if !self.on {
            // Switched off, the first model still takes lengths.
            if !self.cgb {
                match i {
                    0x01 | 0x06 | 0x10 => self.len[i / 5] = 64 - (v as u16 & 63),
                    0x0B => self.len[2] = 256 - v as u16,
                    _ => {}
                }
            }
            return;
        }
        match i {
            NR10 => {
                if self.sweep_calc != 0 || self.sweep_reload != 0 {
                    self.nr10_glitch(v);
                }
                // Leaving the downward sweep after a sum was made silences the channel.
                let was_down = !self.cgb || self.reg[NR10] & 8 != 0;
                self.reg[NR10] = v;
                if self.sweep_shadow + self.sweep_done_addend + u16::from(was_down) > 0x7FF
                    && v & 8 == 0
                {
                    self.ch_on[0] = false;
                }
                self.sweep_trigger(false);
            }
            0x01 | 0x06 | 0x10 => self.len[i / 5] = 64 - (v as u16 & 63),
            0x0B => self.len[2] = 256 - v as u16,
            NR12 | NR22 => {
                let c = i / 5;
                if v & 0xF8 == 0 {
                    self.ch_on[c] = false;
                } else if self.ch_on[c] {
                    self.sq[c].env.rewrite(v, self.reg[i]);
                    self.reg[i] = v;
                    self.square_out(c);
                }
            }
            0x03 | 0x08 => {
                let s = &mut self.sq[i / 5];
                s.freq = s.freq & 0x700 | v as u16;
                if s.just_reloaded {
                    s.countdown = u32::from(s.freq ^ 0x7FF) * 2 + 1;
                }
            }
            0x04 | 0x09 => self.square_control(i / 5, v),
            NR30 => {
                if v & 0x80 == 0 {
                    self.ch_on[2] = false;
                }
            }
            0x0C => {
                self.wave.shift = [4, 0, 1, 2][(v >> 5 & 3) as usize];
                if self.ch_on[2] {
                    self.wave_out();
                }
            }
            0x0D => self.wave.freq = self.wave.freq & 0x700 | v as u16,
            0x0E => self.wave_control(v),
            NR42 => {
                if v & 0xF8 == 0 {
                    let n = &mut self.noise;
                    if self.ch_on[3] && self.reg[NR43] & 7 != 0 {
                        if n.countdown <= 2 {
                            n.counter = (n.counter + 1) & 0x3FFF;
                        }
                        n.background = false;
                    }
                    if !self.cgb {
                        n.background = false;
                    }
                    n.counting = false;
                    self.ch_on[3] = false;
                } else if self.ch_on[3] {
                    self.noise.env.rewrite(v, self.reg[NR42]);
                    self.sample[3] = if self.noise.lfsr_out {
                        self.noise.env.volume
                    } else {
                        0
                    };
                }
            }
            NR43 => {
                let n = &mut self.noise;
                if n.reloaded {
                    // Written as the divider reloads: it takes the new period at once.
                    let divisor = u32::from(v & 7) << 2;
                    n.countdown = if divisor == 0 {
                        2
                    } else {
                        divisor + [2, 1, 0, 3][(n.alignment & 3) as usize]
                    };
                }
                self.nr43_write(v);
            }
            NR44 => {
                self.reg[NR44] = v;
                if v & 0x80 != 0 {
                    self.noise.env.locked = false;
                    self.noise.env.clock = false;
                    if !self.cgb && self.noise.alignment & 3 != 0 {
                        self.noise.delayed_start = 6;
                    } else {
                        self.start_noise();
                    }
                }
                self.length_switch(3, v);
            }
            _ => {}
        }
        self.reg[i] = v;
    }

    /// Switching the length counter on in the half of its period that has had its clock
    /// gives it one more.
    fn length_switch(&mut self, c: usize, v: u8) {
        if v & 0x40 != 0 && !self.len_on[c] && self.seq & 1 == 1 && self.len[c] > 0 {
            self.len[c] -= 1;
            if self.len[c] == 0 {
                if v & 0x80 != 0 {
                    self.len[c] = LEN_MAX[c] - 1;
                } else {
                    self.ch_on[c] = false;
                }
            }
        }
        self.len_on[c] = v & 0x40 != 0;
    }

    /// A start reloads a length counter that has run out, and takes its switch off for
    /// the moment (so [`Apu::length_switch`] sees it go on).
    fn length_reload(&mut self, c: usize) {
        if self.len[c] == 0 {
            self.len[c] = LEN_MAX[c];
            self.len_on[c] = false;
        }
    }

    /// A write to the control register of a square channel.
    fn square_control(&mut self, c: usize, v: u8) {
        let was_on = self.ch_on[c];
        let lf = u32::from(self.lf_div);
        let nrx2 = self.reg[[NR12, NR22][c]];
        let s = &mut self.sq[c];
        if v & 0x80 == 0 && was_on && self.reg[c * 5 + 4] & 7 == 7 && v & 7 != 7 {
            // The top of the frequency dropping just after a step takes the step back.
            if s.did_tick && s.countdown >> 1 == u32::from(s.freq ^ 0x7FF) {
                s.index = s.index.wrapping_sub(1) & 7;
                s.suppressed = false;
            }
        }
        let old_freq = s.freq;
        s.freq = s.freq & 0xFF | (v as u16 & 7) << 8;
        if s.just_reloaded {
            s.countdown = u32::from(s.freq ^ 0x7FF) * 2 + 1;
        }
        if v & 0x80 != 0 {
            s.env.locked = false;
            s.env.clock = false;
            s.did_tick = false;
            let mut unsuppress = false;
            // A start can push the duty pattern on by one, depending on how far the
            // frequency counter had come.
            let far = |back: i32| ((s.countdown as i32 - back - s.delay as i32) / 2) & 0x400 == 0;
            if !was_on {
                if v & 4 == 0 && far(0) {
                    s.index = (s.index + 1) & 7;
                    unsuppress = true;
                }
                s.delay = 6 - lf;
            } else {
                let mut extra = 0;
                if !s.just_reloaded && v & 4 == 0 && far(1) {
                    s.index = (s.index + 1) & 7;
                    s.suppressed = false;
                } else if s.freq == 0x7FF && old_freq != 0x7FF && s.suppressed {
                    extra = 2;
                }
                // Already sounding, it comes in two ticks sooner.
                s.delay = 4 - lf + extra;
            }
            s.countdown = u32::from(s.freq ^ 0x7FF) * 2 + s.delay;
            s.env.volume = nrx2 >> 4;
            s.env.countdown = nrx2 & 7;
            if was_on {
                // The new volume is heard at once, on the sound already playing.
                self.square_out(c);
            } else if nrx2 & 0xF8 != 0 {
                self.ch_on[c] = true;
                self.sample[c] = 0;
                self.sq[c].suppressed = !unsuppress;
            }
            self.length_reload(c);
            if c == 0 {
                self.sweep_instant = false;
                self.sweep_shadow = 0;
                self.sweep_done_addend = 0;
                let shift = self.reg[NR10] & 7;
                if shift != 0 {
                    // With a shift set, the overflow check is also made on a start.
                    self.sweep_calc = shift;
                    self.sweep_reload = 2 + u8::from(!was_on) + u8::from(!self.cgb && !self.lf_div);
                    self.sweep_unshifted = false;
                    self.sweep_addend = self.sq[0].freq >> shift;
                } else {
                    self.sweep_addend = 0;
                }
                self.restart_hold = 2 - lf + if self.cgb { 2 } else { 0 };
                self.sweep_countdown = (self.reg[NR10] >> 4 & 7) ^ 7;
            }
        }
        self.length_switch(c, v);
    }

    /// A write to the control register of the wave channel.
    fn wave_control(&mut self, v: u8) {
        self.wave.freq = self.wave.freq & 0xFF | (v as u16 & 7) << 8;
        if v & 0x80 != 0 {
            let about_to_read = self.ch_on[2] && self.wave.countdown == 0;
            if !self.cgb && about_to_read {
                // On the first model a restart just as the channel reads its table
                // garbles the table's start.
                let at = (self.wave.index as usize + 1) >> 1 & 0xF;
                if at < 4 {
                    self.reg[WAVE] = self.reg[WAVE + at];
                } else {
                    let block = WAVE + (at & !3);
                    self.reg.copy_within(block..block + 4, WAVE);
                }
            }
            self.wave.index = 0;
            if about_to_read {
                self.wave.byte = self.reg[WAVE];
            }
            if self.reg[NR30] & 0x80 != 0 {
                self.ch_on[2] = true;
                // Not the new sample yet: the old byte is heard until the first step.
                self.sample[2] = (self.wave.byte >> 4) >> self.wave.shift;
            }
            self.wave.countdown = u32::from(self.wave.freq ^ 0x7FF) + 3;
            self.length_reload(2);
        }
        self.length_switch(2, v);
    }

    /// The noise channel starts (on the first model, perhaps a moment after the write).
    fn start_noise(&mut self) {
        self.noise.lfsr = 0;
        if self.cgb {
            self.prepare_noise();
        }
        let nr42 = self.reg[NR42];
        let n = &mut self.noise;
        n.env.volume = nr42 >> 4;
        n.env.countdown = nr42 & 7;
        n.lfsr_out = false;
        n.did_step = n.alignment & 3 == 2;
        if nr42 & 0xF8 != 0 {
            self.ch_on[3] = true;
            self.sample[3] = 0;
        }
        self.length_reload(3);
    }

    /// How long the noise channel's divider takes to its first step after a start hangs
    /// on where the slower clocks stand and on what the channel was doing before.
    fn prepare_noise(&mut self) {
        let active = self.ch_on[3];
        let nr43 = self.reg[NR43];
        let n = &mut self.noise;
        n.counting = self.reg[NR42] & 0xF8 != 0;
        let was_started_silent = n.started_silent;
        n.started_silent = !n.counting;
        let mut divisor = i32::from(nr43 & 7);
        let was_background = n.background;
        n.background = true;
        let mut instant_step = false;
        let mut early = false;
        let align = n.alignment & 3;

        if divisor > 1 && n.countdown == 1 {
            n.counter = (n.counter + 1) & 0x3FFF;
        } else if n.countdown == 2 && align == 0 && active {
            if divisor == 0 {
                divisor = 8;
            } else if divisor == 1 {
                early = !n.did_step;
                let mask = 1u32 << (nr43 >> 4);
                let old = n.counter as u32 & mask != 0;
                n.counter = (n.counter + 1) & 0x3FFF;
                instant_step = !old && n.counter as u32 & mask != 0;
            }
        }
        let mut countdown = if divisor == 0 { 6 } else { divisor * 4 + 6 };
        if align & 1 != 0 {
            if divisor == 0 {
                countdown += if was_background { -1 } else { 1 };
            } else if align & 2 != 0 {
                countdown += if divisor == 1 && !active { 1 } else { -3 };
            } else {
                countdown -= 1;
                if divisor == 1 && active {
                    countdown -= 4;
                }
            }
        } else if divisor != 0 {
            if align & 2 != 0 {
                countdown -= 2;
            } else if divisor > 1 || (active && nr43 & 0xF0 == 0) {
                countdown -= 4;
            }
        }
        // The counter that ran on in the background leaves its mark too.
        if divisor > 1 {
            if !n.counting && align == 0 {
                countdown += 4;
            }
        } else if was_background && !active && align == 0 {
            if divisor == 0 {
                if was_started_silent {
                    countdown += 28;
                }
            } else {
                countdown -= 4;
            }
        }
        if early {
            countdown -= 4;
        }
        n.countdown = countdown.max(0) as u32;
        n.lfsr = if divisor == 0 && active && align == 3 {
            0x55
        } else {
            0
        };
        if instant_step {
            self.step_lfsr();
        }
    }

    /// Changing which bit of the counter clocks the shift register passes through an
    /// in-between choice, and the clock line can glitch on the way.
    fn nr43_write(&mut self, new: u8) {
        let old = self.reg[NR43];
        let was_narrow = self.noise.narrow;
        self.noise.narrow = new & 8 != 0;
        self.reg[NR43] = new;
        if !self.cgb || old & 0xF0 == new & 0xF0 {
            return;
        }
        let counter = self.noise.counter as u32;
        let bit = |v: u8| counter >> (v >> 4) & 1 != 0;
        let between = old & 0x7F | new & 0x80;
        let (old_bit, glitch_bit, new_bit) = (bit(old), bit(between), bit(new));
        if old_bit != new_bit {
            if new_bit {
                self.step_lfsr();
            }
            return;
        }
        if new_bit == glitch_bit {
            return;
        }
        let (t1, t2) = (old >> 4 & 7, new >> 4 & 7);
        if new_bit {
            // High, briefly low, high again.
            if new & 0x80 == 0 {
                self.step_lfsr();
            } else if (t1 ^ 7) + t2 > 7 || (t1 ^ 7) & t2 != 0 {
                let n = &mut self.noise;
                n.lfsr = n.lfsr & !0x80 | n.lfsr >> 1 & 0x80;
                let mut and_mask = None;
                if (t1 == 0 || t1 == 4) && t2 == 3 {
                    and_mask = Some(0x545);
                } else if t1 == 2 && t2 == 3 {
                    let mut mask = 0x555;
                    if n.lfsr & 0xC == 0xC {
                        mask |= 8;
                    }
                    if n.lfsr & 0xC00 == 0xC00 {
                        mask |= 0x800;
                    }
                    and_mask = Some(mask);
                }
                if let Some(mask) = and_mask {
                    n.lfsr &= n.lfsr >> 1 | mask;
                    self.noise_out();
                }
                let n = &mut self.noise;
                if !n.narrow && was_narrow && n.stepped_narrow {
                    n.lfsr = n.lfsr & !0x40 | u16::from(n.bit7_before) << 6;
                }
                n.lfsr |= if n.narrow { 0x4040 } else { 0x4000 };
                n.stepped_narrow = n.narrow;
            }
            return;
        }
        // Low, briefly high, low again: a step, often a spoiled one.
        const GLITCH: [[u8; 6]; 6] = [
            [0, 0, 4, 2, 2, 2],
            [0, 0, 2, 4, 2, 2],
            [1, 2, 0, 1, 5, 3],
            [0, 0, 0, 0, 2, 2],
            [0, 2, 2, 2, 0, 0],
            [6, 0, 2, 2, 0, 0],
        ];
        let glitch = if new & 0x80 != 0 && t1 < 6 && t2 < 6 {
            GLITCH[t1 as usize][t2 as usize]
        } else {
            0
        };
        let before = self.noise.lfsr;
        let narrow = self.noise.narrow;
        match glitch {
            1 | 6 => {
                self.step_lfsr();
                let n = &mut self.noise;
                if glitch == 6 {
                    if (narrow && n.lfsr & 0x71 == 0x20) || n.lfsr & 0x71 == 0x61 {
                        n.lfsr &= !0x20;
                    }
                    if n.lfsr & 0x7001 == 0x2000 || n.lfsr & 0x7001 == 0x6001 {
                        n.lfsr &= !0x2000;
                    }
                }
                if n.lfsr & 3 == 2 {
                    n.lfsr &= !2;
                }
            }
            2 => {
                self.step_lfsr();
                self.noise.lfsr &= before | 1;
            }
            4 => {
                self.step_lfsr();
                self.noise.lfsr &= before | if narrow { !0x2022 } else { !0x2002 };
            }
            3 | 5 => {
                let n = &mut self.noise;
                if glitch == 5 {
                    if n.lfsr & 3 == 2 {
                        n.lfsr &= if narrow { !0x4040 } else { !0x4000 };
                    }
                    if n.lfsr & 0x19 == 8 {
                        n.lfsr &= !8;
                    }
                }
                n.lfsr = n.lfsr & !1 | n.lfsr >> 1 & 1;
                n.stepped_narrow = narrow;
                self.noise_out();
            }
            _ => self.step_lfsr(),
        }
    }

    // ---- saved states ----

    pub fn save(&self, w: &mut Writer) {
        w.bytes(&self.reg);
        w.bytes(&self.sample);
        for l in self.len {
            w.u16(l);
        }
        w.u8((0..4).fold(0, |s, c| {
            s | u8::from(self.ch_on[c]) << c | u8::from(self.len_on[c]) << (c + 4)
        }));
        w.u8(self.seq);
        w.u8(self.skip
            | u8::from(self.on) << 2
            | u8::from(self.lf_div) << 3
            | u8::from(self.env_pending) << 4
            | u8::from(self.sweep_unshifted) << 5
            | u8::from(self.sweep_instant) << 6
            | u8::from(self.late) << 7);
        for s in &self.sq {
            s.env.save(w);
            w.u16(s.freq);
            w.u32(s.countdown);
            w.u32(s.delay);
            w.u8(s.index
                | u8::from(s.suppressed) << 4
                | u8::from(s.did_tick) << 5
                | u8::from(s.just_reloaded) << 6);
        }
        w.u16(self.wave.freq);
        w.u32(self.wave.countdown);
        w.u8(self.wave.index | u8::from(self.wave.just_read) << 7);
        w.u8(self.wave.byte);
        w.u8(self.wave.shift);
        let n = &self.noise;
        n.env.save(w);
        w.u16(n.lfsr);
        w.u16(n.counter);
        w.u32(n.countdown);
        w.u32(n.alignment);
        w.u32(n.delayed_start);
        w.u16(
            u16::from(n.narrow)
                | u16::from(n.lfsr_out) << 1
                | u16::from(n.did_step) << 2
                | u16::from(n.reloaded) << 3
                | u16::from(n.counting) << 4
                | u16::from(n.background) << 5
                | u16::from(n.started_silent) << 6
                | u16::from(n.stepped_narrow) << 7
                | u16::from(n.bit7_before) << 8,
        );
        w.u8(self.sweep_countdown);
        w.u8(self.sweep_calc);
        w.u8(self.sweep_reload);
        w.u16(self.sweep_addend);
        w.u16(self.sweep_shadow);
        w.u16(self.sweep_done_addend);
        w.u32(self.restart_hold);
    }

    pub fn load(&mut self, r: &mut Reader) -> Result<(), StateError> {
        r.bytes(&mut self.reg)?;
        r.bytes(&mut self.sample)?;
        for (len, max) in self.len.iter_mut().zip(LEN_MAX) {
            *len = r.u16()?.min(max);
        }
        let bits = r.u8()?;
        for c in 0..4 {
            self.ch_on[c] = bits >> c & 1 != 0;
            self.len_on[c] = bits >> (c + 4) & 1 != 0;
        }
        self.seq = r.u8()?;
        let bits = r.u8()?;
        self.skip = (bits & 3).min(SKIP);
        self.on = bits & 4 != 0;
        self.lf_div = bits & 8 != 0;
        self.env_pending = bits & 0x10 != 0;
        self.sweep_unshifted = bits & 0x20 != 0;
        self.sweep_instant = bits & 0x40 != 0;
        self.late = bits & 0x80 != 0;
        // No count is ever longer than this; a damaged state must not stall the chip.
        const LONGEST: u32 = 0x2000;
        for s in &mut self.sq {
            s.env.load(r)?;
            s.freq = r.u16()? & 0x7FF;
            s.countdown = r.u32()?.min(0xFFFF);
            s.delay = r.u32()?.min(LONGEST);
            let bits = r.u8()?;
            s.index = bits & 7;
            s.suppressed = bits & 0x10 != 0;
            s.did_tick = bits & 0x20 != 0;
            s.just_reloaded = bits & 0x40 != 0;
        }
        self.wave.freq = r.u16()? & 0x7FF;
        self.wave.countdown = r.u32()?.min(LONGEST);
        let bits = r.u8()?;
        self.wave.index = bits & 0x1F;
        self.wave.just_read = bits & 0x80 != 0;
        self.wave.byte = r.u8()?;
        self.wave.shift = r.u8()?.min(4);
        let n = &mut self.noise;
        n.env.load(r)?;
        n.lfsr = r.u16()? & 0x7FFF;
        n.counter = r.u16()? & 0x3FFF;
        n.countdown = r.u32()?.min(LONGEST);
        n.alignment = r.u32()?;
        n.delayed_start = r.u32()?.min(6);
        let bits = r.u16()?;
        n.narrow = bits & 1 != 0;
        n.lfsr_out = bits & 2 != 0;
        n.did_step = bits & 4 != 0;
        n.reloaded = bits & 8 != 0;
        n.counting = bits & 0x10 != 0;
        n.background = bits & 0x20 != 0;
        n.started_silent = bits & 0x40 != 0;
        n.stepped_narrow = bits & 0x80 != 0;
        n.bit7_before = bits & 0x100 != 0;
        self.sweep_countdown = r.u8()? & 7;
        self.sweep_calc = r.u8()? & 7;
        self.sweep_reload = r.u8()?.min(3);
        self.sweep_addend = r.u16()? & 0x7FF;
        self.sweep_shadow = r.u16()? & 0x7FF;
        self.sweep_done_addend = r.u16()? & 0x7FF;
        self.restart_hold = r.u32()?.min(4);
        Ok(())
    }

    /// From a state saved before this chip was modelled: the registers as they were
    /// written, every channel silent.
    pub fn load_registers(&mut self, r: &mut Reader) -> Result<(), StateError> {
        r.bytes(&mut self.reg)?;
        self.registers_only()
    }

    /// From a state saved by versions 0.3 and 0.4, which kept the chip's timing another
    /// way: the registers, with the chip on or off as it was, every channel silent.
    pub fn load_early(&mut self, r: &mut Reader) -> Result<(), StateError> {
        r.bytes(&mut self.reg)?;
        // Four lengths, the sweep's shadow frequency, its timer and the sequencer step.
        r.take(4 * 2 + 2 + 1 + 1)?;
        let on = r.u8()? & 0x10 != 0;
        // Those versions kept the switch apart and never wrote this register.
        self.reg[NR52] = if on { 0x80 } else { 0 };
        self.registers_only()
    }

    fn registers_only(&mut self) -> Result<(), StateError> {
        self.on = self.reg[NR52] & 0x80 != 0;
        self.power_on_reset(false);
        self.len = [0; 4];
        self.noise.narrow = self.reg[NR43] & 8 != 0;
        Ok(())
    }
}
