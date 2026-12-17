//! The sound chip, as far as a program can tell without hearing it. Nothing is played (the
//! reader has no speaker), but games read these registers: whether a channel is still
//! sounding, how its length counter ran out, whether the frequency sweep ran off the end.
//! All of that is kept in step here.

use super::state::{Reader, StateError, Writer};

/// What a register reads back besides what was written (the write-only bits).
const MASK: [u8; 0x17] = [
    0x80, 0x3F, 0x00, 0xFF, 0xBF, 0xFF, 0x3F, 0x00, 0xFF, 0xBF, 0x7F, 0xFF, 0x9F, 0xFF, 0xBF, 0xFF,
    0xFF, 0x00, 0x00, 0xBF, 0x00, 0x00, 0x70,
];

/// The registers of each channel, as offsets from FF10: length, volume (or the wave
/// channel's switch) and control.
const LEN_REG: [usize; 4] = [0x01, 0x06, 0x0B, 0x10];
const DAC_REG: [usize; 4] = [0x02, 0x07, 0x0A, 0x11];
const CTL_REG: [usize; 4] = [0x04, 0x09, 0x0E, 0x13];
const LEN_MAX: [u16; 4] = [64, 64, 256, 64];

pub struct Apu {
    cgb: bool,
    /// FF10 to FF3F as written; the last sixteen are the wave table.
    reg: [u8; 0x30],
    on: bool,
    /// The next of the eight steps of the 512 Hz sequencer.
    step: u8,
    ch_on: [bool; 4],
    len: [u16; 4],
    shadow: u16,
    sweep_timer: u8,
    sweep_on: bool,
    /// A downward sweep was worked out since the channel was started.
    negated: bool,
}

impl Apu {
    /// The chip as the boot program leaves it, its `chime` just fading (the Super Game
    /// Boy plays none).
    pub fn new(cgb: bool, chime: bool) -> Apu {
        let mut reg = [0; 0x30];
        reg[0x01] = 0x80;
        reg[0x02] = 0xF3;
        reg[0x14] = 0x77;
        reg[0x15] = 0xF3;
        Apu {
            cgb,
            reg,
            on: true,
            step: 0,
            ch_on: [chime, false, false, false],
            len: [0; 4],
            shadow: 0,
            sweep_timer: 0,
            sweep_on: false,
            negated: false,
        }
    }

    pub fn read(&self, addr: u16) -> u8 {
        let i = addr as usize - 0xFF10;
        match i {
            0x16 => {
                let status = (0..4).fold(0, |s, c| s | u8::from(self.ch_on[c]) << c);
                u8::from(self.on) << 7 | 0x70 | status
            }
            0x00..=0x15 => self.reg[i] | MASK[i],
            0x20..=0x2F => self.reg[i],
            _ => 0xFF,
        }
    }

    fn dac(&self, c: usize) -> bool {
        if c == 2 {
            self.reg[DAC_REG[c]] & 0x80 != 0
        } else {
            self.reg[DAC_REG[c]] & 0xF8 != 0
        }
    }

    fn set_len(&mut self, c: usize, v: u8) {
        self.len[c] = if c == 2 {
            256 - v as u16
        } else {
            64 - (v as u16 & 63)
        };
    }

    pub fn write(&mut self, addr: u16, v: u8) {
        let i = addr as usize - 0xFF10;
        if i >= 0x20 {
            self.reg[i] = v;
            return;
        }
        if i == 0x16 {
            let on = v & 0x80 != 0;
            if self.on && !on {
                self.reg[..0x16].fill(0);
                self.ch_on = [false; 4];
                if self.cgb {
                    self.len = [0; 4];
                }
            } else if !self.on && on {
                self.step = 0;
                self.sweep_on = false;
                self.negated = false;
            }
            self.on = on;
            return;
        }
        if i > 0x16 {
            return;
        }
        let channel = |table: &[usize; 4]| table.iter().position(|r| *r == i);
        if !self.on {
            // Switched off, the first model still takes lengths.
            if let (false, Some(c)) = (self.cgb, channel(&LEN_REG)) {
                self.set_len(c, v);
            }
            return;
        }
        let old = self.reg[i];
        self.reg[i] = v;
        if i == 0 && self.negated && v & 8 == 0 {
            // Leaving the downward sweep after it was used silences the channel.
            self.ch_on[0] = false;
        }
        if let Some(c) = channel(&LEN_REG) {
            self.set_len(c, v);
        }
        if let Some(c) = channel(&DAC_REG) {
            if !self.dac(c) {
                self.ch_on[c] = false;
            }
        }
        if let Some(c) = channel(&CTL_REG) {
            self.control(c, old, v);
        }
    }

    /// A write to a channel's control register: the length switch and the start bit.
    fn control(&mut self, c: usize, old: u8, v: u8) {
        // In the half of the length period that has had its clock, switching the
        // counter on gives it one more.
        let clocked = self.step & 1 == 1;
        let len_on = v & 0x40 != 0;
        if old & 0x40 == 0 && len_on && clocked && self.len[c] > 0 {
            self.len[c] -= 1;
            if self.len[c] == 0 && v & 0x80 == 0 {
                self.ch_on[c] = false;
            }
        }
        if v & 0x80 == 0 {
            return;
        }
        if self.len[c] == 0 {
            self.len[c] = LEN_MAX[c] - u16::from(len_on && clocked);
        }
        self.ch_on[c] = self.dac(c);
        if c == 0 {
            self.shadow = self.reg[3] as u16 | (v as u16 & 7) << 8;
            let (period, shift) = (self.reg[0] >> 4 & 7, self.reg[0] & 7);
            self.sweep_timer = if period == 0 { 8 } else { period };
            self.sweep_on = period != 0 || shift != 0;
            self.negated = false;
            if shift != 0 && self.sweep_target() > 2047 {
                self.ch_on[0] = false;
            }
        }
    }

    /// Where the sweep would take the first channel's frequency next.
    fn sweep_target(&mut self) -> u16 {
        let delta = self.shadow >> (self.reg[0] & 7);
        if self.reg[0] & 8 != 0 {
            self.negated = true;
            self.shadow.wrapping_sub(delta)
        } else {
            self.shadow + delta
        }
    }

    /// One step of the sequencer, 512 times a second off the main divider.
    pub fn sequence(&mut self) {
        if !self.on {
            return;
        }
        if self.step & 1 == 0 {
            for (c, ctl) in CTL_REG.into_iter().enumerate() {
                if self.reg[ctl] & 0x40 != 0 && self.len[c] > 0 {
                    self.len[c] -= 1;
                    if self.len[c] == 0 {
                        self.ch_on[c] = false;
                    }
                }
            }
        }
        if self.step & 3 == 2 {
            self.sweep();
        }
        self.step = (self.step + 1) & 7;
    }

    fn sweep(&mut self) {
        self.sweep_timer = self.sweep_timer.saturating_sub(1);
        if self.sweep_timer != 0 {
            return;
        }
        let (period, shift) = (self.reg[0] >> 4 & 7, self.reg[0] & 7);
        self.sweep_timer = if period == 0 { 8 } else { period };
        if !self.sweep_on || period == 0 {
            return;
        }
        let to = self.sweep_target();
        if to > 2047 {
            self.ch_on[0] = false;
        } else if shift != 0 {
            self.shadow = to;
            self.reg[3] = to as u8;
            self.reg[4] = self.reg[4] & 0xF8 | (to >> 8) as u8;
            if self.sweep_target() > 2047 {
                self.ch_on[0] = false;
            }
        }
    }

    pub fn save(&self, w: &mut Writer) {
        w.bytes(&self.reg);
        for l in self.len {
            w.u16(l);
        }
        w.u16(self.shadow);
        w.u8(self.sweep_timer);
        w.u8(self.step);
        w.u8((0..4).fold(0, |s, c| s | u8::from(self.ch_on[c]) << c)
            | u8::from(self.on) << 4
            | u8::from(self.sweep_on) << 5
            | u8::from(self.negated) << 6);
    }

    pub fn load(&mut self, r: &mut Reader) -> Result<(), StateError> {
        r.bytes(&mut self.reg)?;
        for (len, max) in self.len.iter_mut().zip(LEN_MAX) {
            *len = r.u16()?.min(max);
        }
        self.shadow = r.u16()? & 0x7FF;
        self.sweep_timer = r.u8()?.min(8);
        self.step = r.u8()? & 7;
        let bits = r.u8()?;
        for c in 0..4 {
            self.ch_on[c] = bits >> c & 1 != 0;
        }
        self.on = bits & 0x10 != 0;
        self.sweep_on = bits & 0x20 != 0;
        self.negated = bits & 0x40 != 0;
        Ok(())
    }

    /// From a state saved before this chip was modelled: the registers as they were
    /// written, every channel silent.
    pub fn load_registers(&mut self, r: &mut Reader) -> Result<(), StateError> {
        r.bytes(&mut self.reg)?;
        self.on = self.reg[0x16] & 0x80 != 0;
        self.reg[0x16] = 0;
        self.ch_on = [false; 4];
        self.len = [0; 4];
        self.sweep_on = false;
        self.negated = false;
        Ok(())
    }
}
