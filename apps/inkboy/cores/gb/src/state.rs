//! Reading and writing a saved state: plain little-endian fields, one after the other.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateError {
    /// Not a state of this app, or of a newer version.
    Format,
    /// A state of another game.
    OtherGame,
    /// Cut short or with values that cannot be.
    Damaged,
}

impl StateError {
    pub fn text(&self) -> &'static str {
        match self {
            StateError::Format => "This save was made by another version and cannot be loaded.",
            StateError::OtherGame => "This save belongs to another game.",
            StateError::Damaged => "This save is damaged and cannot be loaded.",
        }
    }
}

/// The ways a state has been laid out. The version number in a state says which, except
/// that versions 0.3 to 0.5 of the app all wrote 2 while the layout changed under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Version 0.2: less about where in a line the picture was, no sound chip timing.
    First,
    /// Versions 0.3 and 0.4: no console model in the head, the sound chip's old timing,
    /// no dot-by-dot drawing circuit and no speed switch pause.
    Early,
    /// Version 0.5 on.
    Current,
}

#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    pub fn bool(&mut self, v: bool) {
        self.0.push(u8::from(v));
    }
    pub fn u16(&mut self, v: u16) {
        self.0.extend(v.to_le_bytes());
    }
    pub fn u32(&mut self, v: u32) {
        self.0.extend(v.to_le_bytes());
    }
    pub fn u64(&mut self, v: u64) {
        self.0.extend(v.to_le_bytes());
    }
    /// Bytes of a length both sides know.
    pub fn bytes(&mut self, v: &[u8]) {
        self.0.extend_from_slice(v);
    }
}

pub struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Reader<'a> {
        Reader { data, at: 0 }
    }
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], StateError> {
        let end = self
            .at
            .checked_add(n)
            .filter(|e| *e <= self.data.len())
            .ok_or(StateError::Damaged)?;
        let s = &self.data[self.at..end];
        self.at = end;
        Ok(s)
    }
    pub fn u8(&mut self) -> Result<u8, StateError> {
        Ok(self.take(1)?[0])
    }
    pub fn bool(&mut self) -> Result<bool, StateError> {
        Ok(self.u8()? != 0)
    }
    pub fn u16(&mut self) -> Result<u16, StateError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    pub fn u32(&mut self) -> Result<u32, StateError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub fn u64(&mut self) -> Result<u64, StateError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    /// Fill `out` (a length both sides know).
    pub fn bytes(&mut self, out: &mut [u8]) -> Result<(), StateError> {
        out.copy_from_slice(self.take(out.len())?);
        Ok(())
    }
    pub fn done(&self) -> bool {
        self.at == self.data.len()
    }
}
