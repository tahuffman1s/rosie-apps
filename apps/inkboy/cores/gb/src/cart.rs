//! The game cartridge: its program, its save memory, the bank switching chip and, on some,
//! a clock that keeps running while the game is off.

use super::state::{Reader, StateError, Writer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mbc {
    None,
    Mbc1,
    /// Several games behind one MBC1, wired to pick a game with its upper bits.
    MultiMbc1,
    Mbc2,
    Mbc3,
    Mbc5,
    /// Hudson's chip: an MBC1 without the mode switch and with an infrared port, which
    /// here never sees light.
    Huc1,
}

/// Why a file could not be started as a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// Too short, or its header does not add up: not a game for this console.
    NotAGame,
    /// A real game on a cartridge chip this app does not know (the type byte is given).
    Unsupported(u8),
}

impl LoadError {
    pub fn text(&self) -> String {
        match self {
            LoadError::NotAGame => {
                "This file is not a Game Boy or Game Boy Color game, or it is damaged.".into()
            }
            LoadError::Unsupported(t) => {
                format!("This game uses a special cartridge (type {t:02X}) that Inkboy cannot play yet.")
            }
        }
    }
}

const DAY: u64 = 86_400;
/// Size of the clock block other emulators put after the save memory.
const RTC_TRAILER: usize = 48;

/// The cartridge clock, kept as the moment its count was zero, so it runs on while the app
/// is closed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Rtc {
    /// Seconds (wall clock) at which the count was zero. Meaningful while running.
    base: i64,
    /// The count while it is stopped.
    held: u64,
    halt: bool,
    carry: bool,
    latched: [u8; 5],
    latch_prev: u8,
    /// The wall clock, as last told.
    now: i64,
    /// The count has a starting point: from the save, or set on first being told the time.
    seeded: bool,
}

impl Rtc {
    fn secs(&self) -> u64 {
        if self.halt {
            self.held
        } else {
            (self.now - self.base).max(0) as u64
        }
    }

    fn set_secs(&mut self, s: u64) {
        self.held = s;
        self.base = self.now - s as i64;
    }

    /// Fold a day count past 511 into the carry flag.
    fn settle(&mut self) {
        let s = self.secs();
        if s >= 512 * DAY {
            self.carry = true;
            self.set_secs(s % (512 * DAY));
        }
    }

    fn fields(&mut self) -> [u8; 5] {
        self.settle();
        let s = self.secs();
        let days = s / DAY;
        [
            (s % 60) as u8,
            (s / 60 % 60) as u8,
            (s / 3600 % 24) as u8,
            days as u8,
            ((days >> 8) & 1) as u8 | u8::from(self.halt) << 6 | u8::from(self.carry) << 7,
        ]
    }

    fn write(&mut self, reg: usize, v: u8) {
        let f = self.fields();
        let s = self.secs();
        let days = s / DAY;
        let t = s % DAY;
        let new = match reg {
            0 => s - f[0] as u64 + (v & 63).min(59) as u64,
            1 => s - f[1] as u64 * 60 + (v & 63).min(59) as u64 * 60,
            2 => s - f[2] as u64 * 3600 + (v & 31).min(23) as u64 * 3600,
            3 => (days & 0x100 | v as u64) * DAY + t,
            _ => {
                self.carry = v & 0x80 != 0;
                let halt = v & 0x40 != 0;
                if halt != self.halt {
                    // Freeze or release the count where it stands.
                    self.held = s;
                    self.halt = halt;
                }
                (days & 0xFF | (v as u64 & 1) << 8) * DAY + t
            }
        };
        self.set_secs(new);
    }

    fn latch(&mut self, v: u8) {
        if self.latch_prev == 0 && v == 1 {
            self.latched = self.fields();
        }
        self.latch_prev = v;
    }

    fn trailer(&mut self) -> Vec<u8> {
        let f = self.fields();
        let mut out = Vec::with_capacity(RTC_TRAILER);
        for v in f.iter().chain(self.latched.iter()) {
            out.extend((*v as u32).to_le_bytes());
        }
        out.extend((self.now as u64).to_le_bytes());
        out
    }

    fn read_trailer(&mut self, t: &[u8]) {
        let word = |i: usize| t[i * 4];
        let dh = word(4);
        let days = word(3) as u64 | (dh as u64 & 1) << 8;
        let secs = days * DAY
            + word(2).min(23) as u64 * 3600
            + word(1).min(59) as u64 * 60
            + word(0).min(59) as u64;
        for i in 0..5 {
            self.latched[i] = word(5 + i);
        }
        self.halt = dh & 0x40 != 0;
        self.carry = dh & 0x80 != 0;
        let saved = if t.len() >= 48 {
            u64::from_le_bytes(t[40..48].try_into().unwrap()) as i64
        } else {
            u32::from_le_bytes(t[40..44].try_into().unwrap()) as i64
        };
        self.held = secs;
        self.base = saved - secs as i64;
        self.seeded = true;
    }
}

pub struct Cart {
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub mbc: Mbc,
    pub battery: bool,
    pub has_rtc: bool,
    rumble: bool,
    pub cgb: bool,
    /// A fingerprint of the program, to keep saved states with their game.
    pub id: u64,
    banks: usize,
    ram_on: bool,
    r1: u16,
    r2: u8,
    mode: bool,
    /// Where 0000-3FFF and 4000-7FFF read from in `rom`.
    pub off0: usize,
    pub off1: usize,
    ram_off: usize,
    rtc: Rtc,
    /// Save memory was written since [`Cart::take_dirty`].
    dirty: bool,
}

fn fnv(data: &[u8]) -> u64 {
    // Sampled for big programs: every byte of the header bank, then one in 61.
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |b: u8| {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    data.iter().take(0x4000).for_each(|b| eat(*b));
    data.iter().skip(0x4000).step_by(61).for_each(|b| eat(*b));
    h
}

/// Whether the bytes carry a cartridge header that adds up (what the console itself checks).
pub fn header_ok(rom: &[u8]) -> bool {
    if rom.len() < 0x150 {
        return false;
    }
    let sum = rom[0x134..=0x14C]
        .iter()
        .fold(0u8, |a, b| a.wrapping_sub(*b).wrapping_sub(1));
    sum == rom[0x14D]
}

impl Cart {
    pub fn new(mut rom: Vec<u8>, sav: Option<&[u8]>) -> Result<Cart, LoadError> {
        if !header_ok(&rom) || rom.len() > 8 << 20 {
            return Err(LoadError::NotAGame);
        }
        let kind = rom[0x147];
        let (mbc, has_ram, battery, has_rtc, rumble) = match kind {
            0x00 => (Mbc::None, false, false, false, false),
            0x08 => (Mbc::None, true, false, false, false),
            0x09 => (Mbc::None, true, true, false, false),
            0x01 => (Mbc::Mbc1, false, false, false, false),
            0x02 => (Mbc::Mbc1, true, false, false, false),
            0x03 => (Mbc::Mbc1, true, true, false, false),
            0x05 => (Mbc::Mbc2, true, false, false, false),
            0x06 => (Mbc::Mbc2, true, true, false, false),
            0x0F => (Mbc::Mbc3, false, true, true, false),
            0x10 => (Mbc::Mbc3, true, true, true, false),
            0x11 => (Mbc::Mbc3, false, false, false, false),
            0x12 => (Mbc::Mbc3, true, false, false, false),
            0x13 => (Mbc::Mbc3, true, true, false, false),
            0x19 => (Mbc::Mbc5, false, false, false, false),
            0x1A => (Mbc::Mbc5, true, false, false, false),
            0x1B => (Mbc::Mbc5, true, true, false, false),
            0x1C => (Mbc::Mbc5, false, false, false, true),
            0x1D => (Mbc::Mbc5, true, false, false, true),
            0x1E => (Mbc::Mbc5, true, true, false, true),
            0xFF => (Mbc::Huc1, true, true, false, false),
            t => return Err(LoadError::Unsupported(t)),
        };
        let size = rom.len().next_power_of_two().max(0x8000);
        rom.resize(size, 0xFF);
        // A collection is known by a second game's header, logo and all, at the start
        // of its second quarter megabyte.
        let mbc =
            if mbc == Mbc::Mbc1 && size == 1 << 20 && rom[0x40104..0x40134] == rom[0x104..0x134] {
                Mbc::MultiMbc1
            } else {
                mbc
            };
        let ram_len = match (mbc, has_ram, rom[0x149]) {
            (Mbc::Mbc2, _, _) => 512,
            (_, false, _) => 0,
            (_, _, 1) => 0x800,
            (_, _, 3) => 0x8000,
            (_, _, 4) => 0x20000,
            (_, _, 5) => 0x10000,
            // Size 2, and carts that claim memory without saying how much.
            _ => 0x2000,
        };
        let mut c = Cart {
            id: fnv(&rom),
            cgb: rom[0x143] & 0x80 != 0,
            banks: size / 0x4000,
            rom,
            ram: vec![0xFF; ram_len],
            mbc,
            battery,
            has_rtc,
            rumble,
            ram_on: false,
            r1: 1,
            r2: 0,
            mode: false,
            off0: 0,
            off1: 0x4000,
            ram_off: 0,
            rtc: Rtc::default(),
            dirty: false,
        };
        if let Some(sav) = sav.filter(|_| battery) {
            let n = sav.len().min(ram_len);
            c.ram[..n].copy_from_slice(&sav[..n]);
            let extra = sav.len().saturating_sub(ram_len);
            if has_rtc && (extra == 44 || extra == RTC_TRAILER) {
                c.rtc.read_trailer(&sav[ram_len..]);
            }
        }
        c.remap();
        Ok(c)
    }

    /// The name in the cartridge header (often shortened and upper-case).
    pub fn title(&self) -> String {
        let end = if self.cgb { 0x13F } else { 0x144 };
        self.rom[0x134..end]
            .iter()
            .take_while(|b| **b != 0)
            .map(|b| {
                if b.is_ascii_graphic() || *b == b' ' {
                    *b as char
                } else {
                    ' '
                }
            })
            .collect::<String>()
            .trim()
            .to_string()
    }

    fn remap(&mut self) {
        let bank = |n: usize| (n % self.banks) * 0x4000;
        let ram_banks = (self.ram.len() / 0x2000).max(1);
        match self.mbc {
            Mbc::None => {}
            Mbc::Mbc1 => {
                let hi = (self.r2 as usize & 3) << 5;
                let lo = (self.r1 as usize & 0x1F).max(1);
                self.off1 = bank(hi | lo);
                self.off0 = if self.mode { bank(hi) } else { 0 };
                self.ram_off = if self.mode {
                    (self.r2 as usize & 3) % ram_banks * 0x2000
                } else {
                    0
                };
            }
            Mbc::MultiMbc1 => {
                let hi = (self.r2 as usize & 3) << 4;
                let lo = if self.r1 & 0x1F == 0 {
                    1
                } else {
                    self.r1 as usize & 0xF
                };
                self.off1 = bank(hi | lo);
                self.off0 = if self.mode { bank(hi) } else { 0 };
                self.ram_off = if self.mode {
                    (self.r2 as usize & 3) % ram_banks * 0x2000
                } else {
                    0
                };
            }
            Mbc::Huc1 => {
                self.off1 = bank((self.r1 as usize & 0x3F).max(1));
                self.ram_off = (self.r2 as usize & 3) % ram_banks * 0x2000;
            }
            Mbc::Mbc2 => self.off1 = bank((self.r1 as usize & 0xF).max(1)),
            Mbc::Mbc3 => {
                self.off1 = bank((self.r1 as usize & 0xFF).max(1));
                self.ram_off = (self.r2 as usize & 7) % ram_banks * 0x2000;
            }
            Mbc::Mbc5 => {
                self.off1 = bank(self.r1 as usize & 0x1FF);
                let mask = if self.rumble { 7 } else { 15 };
                self.ram_off = (self.r2 as usize & mask) % ram_banks * 0x2000;
            }
        }
    }

    /// A write to the program area: a command to the bank chip.
    pub fn control(&mut self, addr: u16, v: u8) {
        match (self.mbc, addr >> 13) {
            (Mbc::None, _) => return,
            (Mbc::Mbc2, 0 | 1) => {
                if addr & 0x100 != 0 {
                    self.r1 = v as u16;
                } else {
                    self.ram_on = v & 0xF == 0xA;
                }
            }
            (Mbc::Mbc2, _) => return,
            // On Hudson's chip the same register turns the save memory into the
            // infrared port.
            (Mbc::Huc1, 0) => {
                self.ram_on = true;
                self.mode = v & 0xF == 0xE;
            }
            (_, 0) => self.ram_on = v & 0xF == 0xA,
            (Mbc::Mbc5, 1) => {
                if addr & 0x1000 == 0 {
                    self.r1 = self.r1 & 0x100 | v as u16;
                } else {
                    self.r1 = self.r1 & 0xFF | (v as u16 & 1) << 8;
                }
            }
            (_, 1) => self.r1 = v as u16,
            (_, 2) => self.r2 = v,
            (Mbc::Mbc1 | Mbc::MultiMbc1, _) => self.mode = v & 1 != 0,
            (Mbc::Mbc3, _) => {
                if self.has_rtc {
                    self.rtc.latch(v);
                }
            }
            _ => return,
        }
        self.remap();
    }

    pub fn ram_read(&self, addr: u16) -> u8 {
        if !self.ram_on {
            return 0xFF;
        }
        let a = addr as usize & 0x1FFF;
        match self.mbc {
            Mbc::Mbc2 => self.ram[a & 0x1FF] | 0xF0,
            // The infrared port: nothing is shining on it.
            Mbc::Huc1 if self.mode => 0xC0,
            Mbc::Mbc3 if self.r2 >= 8 => {
                if self.has_rtc && self.r2 <= 0x0C {
                    self.rtc.latched[self.r2 as usize - 8]
                } else {
                    0xFF
                }
            }
            _ => self.ram.get(self.ram_off + a).copied().unwrap_or(0xFF),
        }
    }

    pub fn ram_write(&mut self, addr: u16, v: u8) {
        if !self.ram_on {
            return;
        }
        let a = addr as usize & 0x1FFF;
        match self.mbc {
            Mbc::Mbc2 => {
                self.ram[a & 0x1FF] = v & 0xF;
                self.dirty = true;
            }
            Mbc::Huc1 if self.mode => {}
            Mbc::Mbc3 if self.r2 >= 8 => {
                if self.has_rtc && self.r2 <= 0x0C {
                    self.rtc.write(self.r2 as usize - 8, v);
                    self.dirty = true;
                }
            }
            _ => {
                if let Some(b) = self.ram.get_mut(self.ram_off + a) {
                    if *b != v {
                        *b = v;
                        self.dirty = true;
                    }
                }
            }
        }
    }

    /// The time now (seconds since 1970), and how far the reader's time zone is ahead of
    /// UTC. A clock without a save starts at the time of day there, as a new cartridge's
    /// clock set to the time would; one with a save runs on from it, the time it was closed
    /// counted.
    pub fn set_clock(&mut self, unix: i64, utc_offset: i64) {
        self.rtc.now = unix;
        if !self.rtc.seeded {
            self.rtc.seeded = true;
            self.rtc
                .set_secs((unix + utc_offset).rem_euclid(DAY as i64) as u64);
        }
    }

    /// Whether the game's own save changed since the last call.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// The game's own save, as the file other emulators also read; `None` without a battery.
    pub fn save_file(&mut self) -> Option<Vec<u8>> {
        if !self.battery || (self.ram.is_empty() && !self.has_rtc) {
            return None;
        }
        let mut out = self.ram.clone();
        if self.has_rtc {
            out.extend(self.rtc.trailer());
        }
        Some(out)
    }

    pub fn save(&mut self, w: &mut Writer) {
        w.bytes(&self.ram);
        w.bool(self.ram_on);
        w.u16(self.r1);
        w.u8(self.r2);
        w.bool(self.mode);
        let f = self.rtc.fields();
        w.u64(self.rtc.secs());
        w.u8(f[4]);
        w.bytes(&self.rtc.latched);
        w.u8(self.rtc.latch_prev);
    }

    pub fn load(&mut self, r: &mut Reader) -> Result<(), StateError> {
        r.bytes(&mut self.ram)?;
        self.ram_on = r.bool()?;
        self.r1 = r.u16()?;
        self.r2 = r.u8()?;
        self.mode = r.bool()?;
        let secs = r.u64()? % (512 * DAY);
        let dh = r.u8()?;
        // A running clock keeps real time: a state (the one the game was left at, a save
        // file, the rewind) does not put it back to the moment it was taken, so the time
        // the game was closed is counted, as on a cartridge. A stopped one is as it was.
        let halt = dh & 0x40 != 0;
        let keep = self.rtc.seeded && !halt && !self.rtc.halt;
        self.rtc.halt = halt;
        self.rtc.carry = dh & 0x80 != 0;
        if !keep {
            self.rtc.set_secs(secs);
        }
        r.bytes(&mut self.rtc.latched)?;
        self.rtc.latch_prev = r.u8()?;
        self.dirty = true;
        self.remap();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_runs_while_away_and_folds_days() {
        let mut r = Rtc {
            now: 1_000_000,
            ..Rtc::default()
        };
        r.set_secs(0);
        r.now += 3 * 3600 + 62;
        assert_eq!(r.fields()[..3], [2, 1, 3]);
        r.write(0, 30);
        assert_eq!(r.fields()[..3], [30, 1, 3]);
        // Stop it: time passing changes nothing.
        r.write(4, 0x40);
        r.now += 500;
        assert_eq!(r.fields()[..3], [30, 1, 3]);
        r.write(4, 0x00);
        r.now += 10;
        assert_eq!(r.fields()[0], 40);
        r.now += 512 * DAY as i64;
        assert_eq!(r.fields()[4] & 0x80, 0x80);
        // And it survives the save file.
        let t = r.trailer();
        let mut back = Rtc {
            now: r.now + 60,
            ..Rtc::default()
        };
        back.read_trailer(&t);
        assert_eq!(back.fields()[1], r.fields()[1] + 1);
    }

    /// A cartridge with a clock (MBC3 with its clock, memory and battery).
    fn clock_cart() -> Cart {
        let mut rom = vec![0u8; 0x8000];
        rom[0x147] = 0x10;
        rom[0x149] = 3;
        rom[0x14D] = rom[0x134..=0x14C]
            .iter()
            .fold(0u8, |s, b| s.wrapping_sub(*b).wrapping_sub(1));
        Cart::new(rom, None).unwrap()
    }

    #[test]
    fn a_new_clock_starts_at_the_time_of_day_and_states_do_not_turn_it_back() {
        let mut c = clock_cart();
        assert!(c.has_rtc);
        // 21:07:45 UTC, two hours ahead there.
        let now = 1_734_556_065;
        c.set_clock(now, 2 * 3600);
        assert_eq!(c.rtc.fields()[..4], [45, 7, 23, 0]);
        let mut w = Writer(Vec::new());
        c.save(&mut w);
        // An hour and a day later (the game closed), the state it was left at is loaded.
        c.set_clock(now + DAY as i64 + 3600, 2 * 3600);
        c.load(&mut Reader::new(&w.0)).unwrap();
        assert_eq!(
            c.rtc.fields()[..4],
            [45, 7, 0, 2],
            "the time away is counted"
        );
        // A stopped clock is put back as it was.
        c.rtc.write(4, 0x40);
        let mut w = Writer(Vec::new());
        c.save(&mut w);
        let held = c.rtc.fields();
        c.rtc.write(4, 0x00);
        c.set_clock(now + 5 * DAY as i64, 0);
        c.load(&mut Reader::new(&w.0)).unwrap();
        assert_eq!(c.rtc.fields(), held);
    }
}
