//! Error type shared by the calendar modules.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// Malformed iCalendar data.
    Parse(String),
    Io(std::io::Error),
    NotFound(String),
    Exists(String),
    Invalid(String),
    Unsupported(&'static str),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Parse(s) => write!(f, "parse error: {s}"),
            Error::Io(e) => write!(f, "i/o error: {e}"),
            Error::NotFound(s) => write!(f, "not found: {s}"),
            Error::Exists(s) => write!(f, "already exists: {s}"),
            Error::Invalid(s) => write!(f, "invalid: {s}"),
            Error::Unsupported(s) => write!(f, "unsupported: {s}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
