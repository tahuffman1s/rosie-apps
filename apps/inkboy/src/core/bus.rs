//! Everything the processor talks to: memory, the cartridge, timers, buttons and the
//! picture. Each access is one machine cycle, and the rest of the machine moves with it.

use super::cart::Cart;
use super::ppu::Ppu;
use super::state::{Reader, StateError, Writer};

/// What a sound register reads back besides what was written (the write-only bits).
const SOUND_MASK: [u8; 0x17] = [
    0x80, 0x3F, 0x00, 0xFF, 0xBF, 0xFF, 0x3F, 0x00, 0xFF, 0xBF, 0x7F, 0xFF, 0x9F, 0xFF, 0xBF, 0xFF,
    0xFF, 0x00, 0x00, 0xBF, 0x00, 0x00, 0x70,
];

pub struct Bus {
    pub cart: Cart,
    pub ppu: Ppu,
    pub cgb: bool,
    wram: Vec<u8>,
    wram_bank: usize,
    hram: [u8; 0x7F],
    pub ie: u8,
    pub iflag: u8,
    div: u16,
    tima: u8,
    tma: u8,
    tac: u8,
    tima_reload: bool,
    p1: u8,
    /// Held buttons: right, left, up, down, A, B, select, start from bit 0.
    buttons: u8,
    sb: u8,
    sc: u8,
    serial_left: u32,
    /// What the program sent down the link cable, when someone is listening (tests).
    pub serial_out: Option<Vec<u8>>,
    sound: [u8; 0x30],
    key1: bool,
    pub double: bool,
    hdma: [u8; 4],
    hdma_len: u8,
    hdma_on: bool,
    dma: u8,
    misc: [u8; 4],
}

impl Bus {
    pub fn new(cart: Cart) -> Bus {
        let cgb = cart.cgb;
        Bus {
            cart,
            ppu: Ppu::new(cgb),
            cgb,
            wram: vec![0; 0x8000],
            wram_bank: 1,
            hram: [0; 0x7F],
            ie: 0,
            iflag: 0x01,
            div: 0xAB00,
            tima: 0,
            tma: 0,
            tac: 0,
            tima_reload: false,
            p1: 0x30,
            buttons: 0,
            sb: 0,
            sc: 0,
            serial_left: 0,
            serial_out: None,
            sound: [0; 0x30],
            key1: false,
            double: false,
            hdma: [0xFF; 4],
            hdma_len: 0x7F,
            hdma_on: false,
            dma: 0xFF,
            misc: [0; 4],
        }
    }

    pub fn set_buttons(&mut self, held: u8) {
        if held & !self.buttons != 0 {
            self.iflag |= 0x10;
        }
        self.buttons = held;
    }

    fn timer_bit(&self) -> u16 {
        [1 << 9, 1 << 3, 1 << 5, 1 << 7][self.tac as usize & 3]
    }

    fn inc_tima(&mut self) {
        let (v, over) = self.tima.overflowing_add(1);
        self.tima = v;
        self.tima_reload = over;
    }

    /// One machine cycle passes.
    #[inline]
    pub fn tick(&mut self) {
        if self.tima_reload {
            self.tima_reload = false;
            self.tima = self.tma;
            self.iflag |= 4;
        }
        let old = self.div;
        self.div = old.wrapping_add(4);
        if self.tac & 4 != 0 && old & !self.div & self.timer_bit() != 0 {
            self.inc_tima();
        }
        if self.serial_left > 0 {
            self.serial_left -= 1;
            if self.serial_left == 0 {
                // Nobody on the other end of the cable: all ones come back.
                self.sb = 0xFF;
                self.sc &= 0x7F;
                self.iflag |= 8;
            }
        }
        let dots = if self.double { 2 } else { 4 };
        if self.ppu.tick(dots, &mut self.iflag) && self.hdma_on {
            self.hdma_block();
        }
    }

    /// STOP: carries out a speed switch the program has armed.
    pub fn stop(&mut self) {
        if self.cgb && self.key1 {
            self.key1 = false;
            self.double = !self.double;
            self.div = 0;
        }
    }

    #[inline]
    pub fn rd(&mut self, addr: u16) -> u8 {
        self.tick();
        self.peek(addr)
    }

    #[inline]
    pub fn wr(&mut self, addr: u16, v: u8) {
        self.tick();
        self.poke(addr, v);
    }

    fn wram_at(&self, addr: u16) -> usize {
        let a = addr as usize & 0x1FFF;
        if a < 0x1000 {
            a
        } else {
            self.wram_bank * 0x1000 + (a - 0x1000)
        }
    }

    /// Read without time passing.
    pub fn peek(&self, addr: u16) -> u8 {
        match addr >> 12 {
            0x0..=0x3 => self.cart.rom[self.cart.off0 + addr as usize],
            0x4..=0x7 => self.cart.rom[self.cart.off1 + (addr as usize - 0x4000)],
            0x8 | 0x9 => self.ppu.vram[self.ppu.vbk as usize * 0x2000 + (addr as usize & 0x1FFF)],
            0xA | 0xB => self.cart.ram_read(addr),
            0xC..=0xE => self.wram[self.wram_at(addr)],
            _ => match addr {
                0xF000..=0xFDFF => self.wram[self.wram_at(addr)],
                0xFE00..=0xFE9F => self.ppu.oam[addr as usize - 0xFE00],
                0xFEA0..=0xFEFF => 0xFF,
                0xFF80..=0xFFFE => self.hram[addr as usize - 0xFF80],
                0xFFFF => self.ie,
                _ => self.io_read(addr),
            },
        }
    }

    fn poke(&mut self, addr: u16, v: u8) {
        match addr >> 12 {
            0x0..=0x7 => self.cart.control(addr, v),
            0x8 | 0x9 => {
                self.ppu.vram[self.ppu.vbk as usize * 0x2000 + (addr as usize & 0x1FFF)] = v
            }
            0xA | 0xB => self.cart.ram_write(addr, v),
            0xC..=0xE => {
                let at = self.wram_at(addr);
                self.wram[at] = v;
            }
            _ => match addr {
                0xF000..=0xFDFF => {
                    let at = self.wram_at(addr);
                    self.wram[at] = v;
                }
                0xFE00..=0xFE9F => self.ppu.oam[addr as usize - 0xFE00] = v,
                0xFEA0..=0xFEFF => {}
                0xFF80..=0xFFFE => self.hram[addr as usize - 0xFF80] = v,
                0xFFFF => self.ie = v,
                _ => self.io_write(addr, v),
            },
        }
    }

    fn io_read(&self, addr: u16) -> u8 {
        match addr {
            0xFF00 => {
                let mut low = 0;
                if self.p1 & 0x10 == 0 {
                    low |= self.buttons & 0xF;
                }
                if self.p1 & 0x20 == 0 {
                    low |= self.buttons >> 4;
                }
                0xC0 | self.p1 | !low & 0xF
            }
            0xFF01 => self.sb,
            0xFF02 => self.sc | if self.cgb { 0x7C } else { 0x7E },
            0xFF04 => (self.div >> 8) as u8,
            0xFF05 => self.tima,
            0xFF06 => self.tma,
            0xFF07 => self.tac | 0xF8,
            0xFF0F => self.iflag | 0xE0,
            0xFF10..=0xFF26 => {
                self.sound[addr as usize - 0xFF10] | SOUND_MASK[addr as usize - 0xFF10]
            }
            0xFF30..=0xFF3F => self.sound[addr as usize - 0xFF10],
            0xFF46 => self.dma,
            0xFF40..=0xFF4B => self.ppu.read(addr),
            _ if !self.cgb => 0xFF,
            0xFF4D => u8::from(self.double) << 7 | u8::from(self.key1) | 0x7E,
            0xFF51..=0xFF54 => 0xFF,
            0xFF55 => u8::from(!self.hdma_on) << 7 | self.hdma_len,
            0xFF56 => 0x3E,
            0xFF70 => self.wram_bank as u8 | 0xF8,
            0xFF72..=0xFF74 => self.misc[addr as usize - 0xFF72],
            0xFF75 => self.misc[3] | 0x8F,
            0xFF76 | 0xFF77 => 0,
            _ => self.ppu.read(addr),
        }
    }

    fn io_write(&mut self, addr: u16, v: u8) {
        match addr {
            0xFF00 => self.p1 = v & 0x30,
            0xFF01 => self.sb = v,
            0xFF02 => {
                self.sc = v & 0x83;
                if v & 0x81 == 0x81 {
                    if let Some(out) = &mut self.serial_out {
                        out.push(self.sb);
                    }
                    self.serial_left = 1024;
                }
            }
            0xFF04 => {
                if self.tac & 4 != 0 && self.div & self.timer_bit() != 0 {
                    self.inc_tima();
                }
                self.div = 0;
            }
            0xFF05 => {
                self.tima = v;
                self.tima_reload = false;
            }
            0xFF06 => self.tma = v,
            0xFF07 => {
                let was = self.tac & 4 != 0 && self.div & self.timer_bit() != 0;
                self.tac = v & 7;
                let is = self.tac & 4 != 0 && self.div & self.timer_bit() != 0;
                if was && !is {
                    self.inc_tima();
                }
            }
            0xFF0F => self.iflag = v & 0x1F,
            0xFF10..=0xFF3F => self.sound[addr as usize - 0xFF10] = v,
            0xFF46 => {
                self.dma = v;
                let from = (if v >= 0xE0 { v - 0x20 } else { v } as u16) << 8;
                for i in 0..0xA0 {
                    self.ppu.oam[i] = self.peek(from + i as u16);
                }
            }
            0xFF40..=0xFF4B => self.ppu.write(addr, v, &mut self.iflag),
            _ if !self.cgb => {}
            0xFF4D => self.key1 = v & 1 != 0,
            0xFF51..=0xFF54 => self.hdma[addr as usize - 0xFF51] = v,
            0xFF55 => {
                if self.hdma_on && v & 0x80 == 0 {
                    self.hdma_on = false;
                    return;
                }
                self.hdma_len = v & 0x7F;
                if v & 0x80 == 0 {
                    while self.hdma_len != 0x7F {
                        self.hdma_block();
                    }
                    self.hdma_block();
                    self.hdma_on = false;
                    self.hdma_len = 0x7F;
                } else {
                    self.hdma_on = true;
                    if !self.ppu.lcd_on() || self.ppu.mode() == 0 {
                        self.hdma_block();
                    }
                }
            }
            0xFF70 => self.wram_bank = (v as usize & 7).max(1),
            0xFF72..=0xFF75 => self.misc[addr as usize - 0xFF72] = v,
            _ => self.ppu.write(addr, v, &mut self.iflag),
        }
    }

    /// Copy sixteen bytes into video memory and move the copy's addresses on.
    fn hdma_block(&mut self) {
        let src = u16::from_be_bytes([self.hdma[0], self.hdma[1]]) & 0xFFF0;
        let dst = u16::from_be_bytes([self.hdma[2], self.hdma[3]]) & 0x1FF0;
        let bank = self.ppu.vbk as usize * 0x2000;
        for i in 0..16 {
            let v = self.peek(src.wrapping_add(i));
            self.ppu.vram[bank + ((dst + i) as usize & 0x1FFF)] = v;
        }
        [self.hdma[0], self.hdma[1]] = src.wrapping_add(16).to_be_bytes();
        [self.hdma[2], self.hdma[3]] = (dst + 16).to_be_bytes();
        if self.hdma_len == 0 {
            self.hdma_len = 0x7F;
            self.hdma_on = false;
        } else {
            self.hdma_len = self.hdma_len.wrapping_sub(1) & 0x7F;
        }
    }

    pub fn save(&mut self, w: &mut Writer) {
        self.cart.save(w);
        self.ppu.save(w);
        w.bytes(&self.wram);
        w.bytes(&self.hram);
        w.bytes(&self.sound);
        w.bytes(&self.hdma);
        w.bytes(&self.misc);
        for v in [
            self.wram_bank as u8,
            self.ie,
            self.iflag,
            self.tima,
            self.tma,
            self.tac,
            self.p1,
            self.sb,
            self.sc,
        ] {
            w.u8(v);
        }
        w.u8(self.hdma_len);
        w.u8(self.dma);
        w.u16(self.div);
        w.u32(self.serial_left);
        w.u8(u8::from(self.tima_reload)
            | u8::from(self.key1) << 1
            | u8::from(self.double) << 2
            | u8::from(self.hdma_on) << 3);
    }

    pub fn load(&mut self, r: &mut Reader) -> Result<(), StateError> {
        self.cart.load(r)?;
        self.ppu.load(r)?;
        r.bytes(&mut self.wram)?;
        r.bytes(&mut self.hram)?;
        r.bytes(&mut self.sound)?;
        r.bytes(&mut self.hdma)?;
        r.bytes(&mut self.misc)?;
        self.wram_bank = (r.u8()? as usize & 7).max(1);
        self.ie = r.u8()?;
        self.iflag = r.u8()? & 0x1F;
        self.tima = r.u8()?;
        self.tma = r.u8()?;
        self.tac = r.u8()? & 7;
        self.p1 = r.u8()? & 0x30;
        self.sb = r.u8()?;
        self.sc = r.u8()? & 0x83;
        self.hdma_len = r.u8()? & 0x7F;
        self.dma = r.u8()?;
        self.div = r.u16()?;
        self.serial_left = r.u32()?.min(1024);
        let bits = r.u8()?;
        self.tima_reload = bits & 1 != 0;
        self.key1 = bits & 2 != 0;
        self.double = bits & 4 != 0 && self.cgb;
        self.hdma_on = bits & 8 != 0 && self.cgb;
        Ok(())
    }
}
