//! The cartridge clock: the Seiko S-3511 that Pokémon Ruby, Sapphire and Emerald (and a few
//! others) carry, reached through the cartridge's four GPIO pins at 0x080000C4.
//!
//! Three registers there: the pins (0xC4), which way each pin goes (0xC6, set: the game
//! drives it), and whether the game may read them back (0xC8, else the cartridge's own
//! bytes show). The clock talks over three pins: SCK (0), SIO (1) and CS (2). With CS high
//! the game clocks bits in and out on SIO, the lowest bit of each byte first: a command
//! byte (0110, then which register, then whether it is read), then that register's bytes.
//! The time is in BCD: year, month, day, day of the week, hour, minute, second.
//!
//! Every game is given the pins: a game without a clock never writes to them, so it reads
//! its own bytes as before.

use crate::snap::Snap;

const SCK: u16 = 1;
const SIO: u16 = 2;
const CS: u16 = 4;

/// The registers: how many bytes each command reads or writes.
const BYTES: [u8; 8] = [0, 0, 7, 0, 1, 0, 3, 0];
const RESET: u8 = 0;
const DATE_TIME: u8 = 2;
const CONTROL: u8 = 4;
const TIME: u8 = 6;

/// The control register's 24-hour bit.
const HOUR24: u8 = 0x40;

pub struct Rtc {
    /// The time of day, as seconds since 1970 in the reader's own time zone.
    pub now: i64,
    pins: u16,
    direction: u16,
    readable: bool,
    /// Where a transfer is: 0 idle, 1 SCK high, 2 CS up too: bits go.
    step: u8,
    bits: u8,
    bits_read: u8,
    command: u8,
    active: bool,
    left: u8,
    control: u8,
    time: [u8; 7],
}

impl Rtc {
    pub fn new() -> Rtc {
        Rtc {
            now: 0,
            pins: 0,
            direction: 0,
            readable: false,
            step: 0,
            bits: 0,
            bits_read: 0,
            command: 0,
            active: false,
            left: 0,
            control: HOUR24,
            time: [0; 7],
        }
    }

    /// Whether the game reads the pins at `addr` (an offset in the cartridge) rather than
    /// the cartridge's bytes.
    #[inline]
    pub fn covers(&self, offset: u32) -> bool {
        self.readable && (0xC4..0xCA).contains(&offset)
    }

    /// The halfword at `offset` (0xC4, 0xC6 or 0xC8).
    pub fn read(&self, offset: u32) -> u16 {
        match offset & !1 {
            0xC4 => self.pins,
            0xC6 => self.direction,
            _ => self.readable as u16,
        }
    }

    /// The game writes a halfword at `offset`.
    pub fn write(&mut self, offset: u32, v: u16) {
        match offset & !1 {
            0xC4 => {
                self.pins = (self.pins & !self.direction) | (v & self.direction & 15);
                self.clocked();
            }
            0xC6 => self.direction = v & 15,
            0xC8 => self.readable = v & 1 != 0,
            _ => {}
        }
    }

    /// The clock drives the pins the game does not.
    fn output(&mut self, pins: u16) {
        self.pins = (self.pins & self.direction) | (pins & !self.direction & 15);
    }

    /// The pins changed: the clock's side of a transfer.
    fn clocked(&mut self) {
        let p = self.pins & (SCK | CS);
        match self.step {
            0 => {
                if p == SCK {
                    self.step = 1;
                }
            }
            1 => {
                if p == SCK | CS {
                    self.step = 2;
                } else if p != SCK {
                    self.step = 0;
                }
            }
            _ => {
                if self.pins & SCK == 0 {
                    // Clock low: a bit from the game on SIO.
                    let bit = ((self.pins & SIO) >> 1) as u8;
                    self.bits = (self.bits & !(1 << self.bits_read)) | bit << self.bits_read;
                } else if self.pins & CS != 0 {
                    if self.command & 0x80 == 0 {
                        self.bits_read += 1;
                        if self.bits_read == 8 {
                            self.byte();
                        }
                    } else {
                        let bit = self.out_bit();
                        self.output(SCK | CS | bit << 1);
                        self.bits_read += 1;
                        if self.bits_read == 8 {
                            self.bits_read = 0;
                            self.left = self.left.saturating_sub(1);
                            if self.left == 0 {
                                self.active = false;
                                self.command = 0;
                            }
                        }
                    }
                } else {
                    // CS dropped: the transfer is over.
                    self.bits_read = 0;
                    self.left = 0;
                    self.active = false;
                    self.command = 0;
                    self.step = (self.pins & SCK) as u8;
                    self.output(SCK);
                }
            }
        }
    }

    /// A whole byte from the game.
    fn byte(&mut self) {
        self.left = self.left.saturating_sub(1);
        if !self.active {
            let c = self.bits;
            if c & 15 == 6 {
                self.command = c;
                let reg = (c >> 4) & 7;
                self.left = BYTES[reg as usize];
                self.active = self.left > 0;
                match reg {
                    RESET => self.control = 0,
                    DATE_TIME | TIME => self.update(),
                    _ => {}
                }
            }
        } else if (self.command >> 4) & 7 == CONTROL {
            self.control = self.bits;
        }
        self.bits = 0;
        self.bits_read = 0;
        if self.left == 0 {
            self.active = false;
            self.command = 0;
        }
    }

    /// The next bit the clock sends.
    fn out_bit(&self) -> u16 {
        if self.left == 0 {
            return 0;
        }
        let byte = match (self.command >> 4) & 7 {
            CONTROL => self.control,
            DATE_TIME | TIME => self.time[(7 - self.left) as usize],
            _ => 0,
        };
        ((byte >> self.bits_read) & 1) as u16
    }

    /// The time registers from the time of day.
    fn update(&mut self) {
        let days = self.now.div_euclid(86_400);
        let secs = self.now.rem_euclid(86_400);
        let (y, m, d) = civil(days);
        let bcd = |v: i64| (((v / 10) << 4) | (v % 10)) as u8;
        let hour = secs / 3600;
        let shown = if self.control & HOUR24 != 0 {
            hour
        } else {
            hour % 12
        };
        self.time = [
            bcd(y.rem_euclid(100)),
            bcd(m),
            bcd(d),
            bcd((days + 4).rem_euclid(7)),
            // The hour alone, no PM flag (as mGBA, which games are known to run on): Emerald
            // takes 0x95 for an hour that cannot be, and its clock for broken.
            bcd(shown),
            bcd(secs / 60 % 60),
            bcd(secs % 60),
        ];
    }

    pub fn snap(&mut self, s: &mut Snap) {
        s.u16(&mut self.pins);
        s.u16(&mut self.direction);
        s.bool(&mut self.readable);
        s.u8(&mut self.step);
        s.u8(&mut self.bits);
        s.u8(&mut self.bits_read);
        s.u8(&mut self.command);
        s.bool(&mut self.active);
        s.u8(&mut self.left);
        s.u8(&mut self.control);
        s.bytes(&mut self.time);
    }
}

/// The date (year, month, day) `days` after 1 January 1970.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game's side: a command byte, then `n` bytes read back.
    fn talk(rtc: &mut Rtc, command: u8, n: usize) -> Vec<u8> {
        rtc.write(0xC8, 1);
        rtc.write(0xC6, 7);
        rtc.write(0xC4, SCK);
        rtc.write(0xC4, SCK | CS);
        // The command goes highest bit first: the clock keeps bits lowest first.
        for i in (0..8).rev() {
            let bit = ((command >> i) & 1) as u16;
            rtc.write(0xC4, CS | bit << 1);
            rtc.write(0xC4, CS | SCK | bit << 1);
        }
        rtc.write(0xC6, SCK | CS);
        let mut out = Vec::new();
        for _ in 0..n {
            let mut b = 0u8;
            for i in 0..8 {
                rtc.write(0xC4, CS);
                rtc.write(0xC4, CS | SCK);
                b |= (((rtc.read(0xC4) & SIO) >> 1) as u8) << i;
            }
            out.push(b);
        }
        rtc.write(0xC6, 7);
        rtc.write(0xC4, SCK);
        out
    }

    #[test]
    fn the_date_and_time_come_back_in_bcd() {
        let mut rtc = Rtc::new();
        // Wednesday 18 December 2024, 21:07:45.
        rtc.now = 1_734_556_065;
        let got = talk(&mut rtc, 0x65, 7);
        assert_eq!(got, [0x24, 0x12, 0x18, 0x03, 0x21, 0x07, 0x45]);
        // The control register: 24 hours.
        assert_eq!(talk(&mut rtc, 0x63, 1), [HOUR24]);
        // The time alone.
        assert_eq!(talk(&mut rtc, 0x67, 3), [0x21, 0x07, 0x45]);
    }

    #[test]
    fn the_cartridge_shows_until_the_game_asks_for_the_pins() {
        let mut rtc = Rtc::new();
        assert!(!rtc.covers(0xC4));
        rtc.write(0xC8, 1);
        assert!(rtc.covers(0xC4) && rtc.covers(0xC8) && !rtc.covers(0xCA));
    }
}
