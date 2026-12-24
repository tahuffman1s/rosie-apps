//! Saving and loading every part of the console with one function per part: each part
//! calls [`Snap`] on its fields in the same order whichever way it goes.

pub struct Snap {
    pub data: Vec<u8>,
    pos: usize,
    reading: bool,
    /// The data ran out while reading.
    pub short: bool,
}

impl Snap {
    pub fn writer() -> Snap {
        Snap {
            data: Vec::new(),
            pos: 0,
            reading: false,
            short: false,
        }
    }

    pub fn reader(data: &[u8]) -> Snap {
        Snap {
            data: data.to_vec(),
            pos: 0,
            reading: true,
            short: false,
        }
    }

    pub fn reading(&self) -> bool {
        self.reading
    }

    pub fn bytes(&mut self, b: &mut [u8]) {
        if self.reading {
            match self.data.get(self.pos..self.pos + b.len()) {
                Some(src) => b.copy_from_slice(src),
                None => self.short = true,
            }
            self.pos += b.len();
        } else {
            self.data.extend_from_slice(b);
        }
    }

    /// A field added after a moment was saved: missing from an older one, it keeps its
    /// value, and the moment still loads.
    pub fn later_u32(&mut self, v: &mut u32) {
        if self.reading && self.pos >= self.data.len() {
            return;
        }
        self.u32(v);
    }

    pub fn later_u64(&mut self, v: &mut u64) {
        if self.reading && self.pos >= self.data.len() {
            return;
        }
        self.u64(v);
    }

    pub fn u8(&mut self, v: &mut u8) {
        let mut b = [*v];
        self.bytes(&mut b);
        *v = b[0];
    }

    pub fn bool(&mut self, v: &mut bool) {
        let mut b = *v as u8;
        self.u8(&mut b);
        *v = b != 0;
    }

    pub fn u16(&mut self, v: &mut u16) {
        let mut b = v.to_le_bytes();
        self.bytes(&mut b);
        *v = u16::from_le_bytes(b);
    }

    pub fn u32(&mut self, v: &mut u32) {
        let mut b = v.to_le_bytes();
        self.bytes(&mut b);
        *v = u32::from_le_bytes(b);
    }

    pub fn i32(&mut self, v: &mut i32) {
        let mut b = v.to_le_bytes();
        self.bytes(&mut b);
        *v = i32::from_le_bytes(b);
    }

    pub fn u64(&mut self, v: &mut u64) {
        let mut b = v.to_le_bytes();
        self.bytes(&mut b);
        *v = u64::from_le_bytes(b);
    }

    pub fn usize(&mut self, v: &mut usize) {
        let mut w = *v as u64;
        self.u64(&mut w);
        *v = w as usize;
    }

    pub fn u32s(&mut self, v: &mut [u32]) {
        for x in v {
            self.u32(x);
        }
    }

    /// A buffer whose length can change (a save that grows): its length, then its bytes.
    pub fn vec(&mut self, v: &mut Vec<u8>) {
        let mut n = v.len();
        self.usize(&mut n);
        if self.reading {
            if n > 1 << 26 {
                self.short = true;
                return;
            }
            v.resize(n, 0);
        }
        self.bytes(v);
    }
}
