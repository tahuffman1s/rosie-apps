//! The cartridge's save: battery RAM, flash or a serial EEPROM, found by the name of the
//! save library the game has in it.

use crate::snap::Snap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    None,
    Sram,
    Flash64,
    Flash128,
    Eeprom,
}

/// What the game's save library says it uses.
pub fn detect(rom: &[u8]) -> Kind {
    const NAMES: [(&[u8], Kind); 6] = [
        (b"EEPROM_V", Kind::Eeprom),
        (b"SRAM_V", Kind::Sram),
        (b"SRAM_F_V", Kind::Sram),
        (b"FLASH_V", Kind::Flash64),
        (b"FLASH512_V", Kind::Flash64),
        (b"FLASH1M_V", Kind::Flash128),
    ];
    // The names start a word: look at every fourth byte.
    for at in (0..rom.len()).step_by(4) {
        let c = rom[at];
        if c != b'E' && c != b'S' && c != b'F' {
            continue;
        }
        for (name, kind) in NAMES {
            if rom[at..].starts_with(name) {
                return kind;
            }
        }
    }
    Kind::None
}

pub struct Save {
    pub kind: Kind,
    pub data: Vec<u8>,
    pub dirty: bool,
    // Flash.
    step: u8,
    id_mode: bool,
    erase: bool,
    write: bool,
    bank_next: bool,
    bank: usize,
    // EEPROM.
    addr_bits: u8,
    cmd: Vec<u8>,
    /// Reading out: the block and how far.
    read_at: Option<(usize, usize)>,
}

impl Save {
    pub fn new(kind: Kind, old: Option<&[u8]>) -> Save {
        let size = match kind {
            Kind::None => 0,
            Kind::Sram => 0x8000,
            Kind::Flash64 => 0x10000,
            Kind::Flash128 => 0x20000,
            Kind::Eeprom => match old.map(|o| o.len()) {
                Some(512) => 512,
                _ => 0x2000,
            },
        };
        let mut data = vec![0xFF; size];
        if let Some(old) = old {
            let n = old.len().min(size);
            data[..n].copy_from_slice(&old[..n]);
        }
        let addr_bits = match (kind, old.map(|o| o.len())) {
            (Kind::Eeprom, Some(512)) => 6,
            (Kind::Eeprom, Some(_)) => 14,
            _ => 0,
        };
        Save {
            kind,
            data,
            dirty: false,
            step: 0,
            id_mode: false,
            erase: false,
            write: false,
            bank_next: false,
            bank: 0,
            addr_bits,
            cmd: Vec::new(),
            read_at: None,
        }
    }

    pub fn is_eeprom(&self) -> bool {
        self.kind == Kind::Eeprom
    }

    /// Whether `addr` reaches the EEPROM: all of 0x0D000000 for a game of 16 MB or less, else
    /// its last 256 bytes.
    #[inline]
    pub fn eeprom_at(&self, addr: u32, rom_len: usize) -> bool {
        self.kind == Kind::Eeprom
            && addr < 0x0E00_0000
            && if rom_len > 0x0100_0000 {
                addr >= 0x0DFF_FF00
            } else {
                addr >= 0x0D00_0000
            }
    }

    pub fn read8(&mut self, addr: u32) -> u8 {
        let a = addr as usize;
        match self.kind {
            Kind::Sram => self.data[a & 0x7FFF],
            Kind::Flash64 | Kind::Flash128 => {
                if self.id_mode && a < 2 {
                    let id: [u8; 2] = if self.kind == Kind::Flash128 {
                        [0x62, 0x13]
                    } else {
                        [0x32, 0x1B]
                    };
                    return id[a];
                }
                self.data[(self.bank * 0x10000 + a) & (self.data.len() - 1)]
            }
            _ => 0xFF,
        }
    }

    pub fn write8(&mut self, addr: u32, v: u8) {
        let a = addr as usize;
        match self.kind {
            Kind::Sram => {
                self.data[a & 0x7FFF] = v;
                self.dirty = true;
            }
            Kind::Flash64 | Kind::Flash128 => self.flash_write(a, v),
            _ => {}
        }
    }

    fn flash_write(&mut self, a: usize, v: u8) {
        if self.write {
            self.write = false;
            let at = (self.bank * 0x10000 + a) & (self.data.len() - 1);
            self.data[at] = v;
            self.dirty = true;
            return;
        }
        if self.bank_next && a == 0 {
            self.bank_next = false;
            if self.kind == Kind::Flash128 {
                self.bank = (v & 1) as usize;
            }
            return;
        }
        match (self.step, a, v) {
            (_, 0x5555, 0xAA) => self.step = 1,
            (1, 0x2AAA, 0x55) => self.step = 2,
            (2, 0x5555, cmd) => {
                self.step = 0;
                match cmd {
                    0x90 => self.id_mode = true,
                    0xF0 => self.id_mode = false,
                    0x80 => self.erase = true,
                    0x10 if self.erase => {
                        self.data.fill(0xFF);
                        self.erase = false;
                        self.dirty = true;
                    }
                    0xA0 => self.write = true,
                    0xB0 => self.bank_next = true,
                    _ => {}
                }
            }
            (2, _, 0x30) if self.erase => {
                let at = (self.bank * 0x10000 + (a & 0xF000)) & (self.data.len() - 1);
                self.data[at..at + 0x1000].fill(0xFF);
                self.erase = false;
                self.step = 0;
                self.dirty = true;
            }
            _ => self.step = 0,
        }
    }

    /// DMA is about to move `count` halfwords to the EEPROM: a read asks with 9 or 17, a
    /// write with 73 or 81, which says how long its addresses are.
    pub fn eeprom_dma(&mut self, count: u32) {
        if self.addr_bits != 0 {
            return;
        }
        self.addr_bits = match count {
            9 | 73 => 6,
            _ => 14,
        };
        if self.addr_bits == 6 {
            self.data.truncate(512);
        }
    }

    pub fn eeprom_write(&mut self, v: u16) {
        if self.addr_bits == 0 {
            self.addr_bits = 14;
        }
        self.cmd.push((v & 1) as u8);
        if self.cmd.len() < 2 {
            return;
        }
        let ab = self.addr_bits as usize;
        let read = self.cmd[1] == 1;
        let need = if read { 2 + ab + 1 } else { 2 + ab + 64 + 1 };
        if self.cmd[0] != 1 {
            self.cmd.clear();
            return;
        }
        if self.cmd.len() < need {
            return;
        }
        let addr = self.cmd[2..2 + ab]
            .iter()
            .fold(0usize, |a, b| (a << 1) | *b as usize)
            & 0x3FF;
        let at = (addr * 8) % self.data.len();
        if read {
            self.read_at = Some((at, 0));
        } else {
            for i in 0..8 {
                let byte = self.cmd[2 + ab + i * 8..2 + ab + i * 8 + 8]
                    .iter()
                    .fold(0u8, |a, b| (a << 1) | *b);
                self.data[at + i] = byte;
            }
            self.dirty = true;
        }
        self.cmd.clear();
    }

    pub fn eeprom_read(&mut self) -> u16 {
        match self.read_at {
            Some((at, pos)) => {
                let bit = if pos < 4 {
                    0
                } else {
                    let p = pos - 4;
                    (self.data[at + p / 8] >> (7 - p % 8)) & 1
                };
                self.read_at = if pos + 1 >= 68 {
                    None
                } else {
                    Some((at, pos + 1))
                };
                bit as u16
            }
            None => 1,
        }
    }

    pub fn snap(&mut self, s: &mut Snap) {
        s.vec(&mut self.data);
        s.u8(&mut self.step);
        s.bool(&mut self.id_mode);
        s.bool(&mut self.erase);
        s.bool(&mut self.write);
        s.bool(&mut self.bank_next);
        s.usize(&mut self.bank);
        s.u8(&mut self.addr_bits);
        s.vec(&mut self.cmd);
        let (mut on, (mut at, mut pos)) = (self.read_at.is_some(), self.read_at.unwrap_or((0, 0)));
        s.bool(&mut on);
        s.usize(&mut at);
        s.usize(&mut pos);
        self.read_at = on.then_some((at, pos));
    }
}
