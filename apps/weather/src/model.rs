//! The forecast as the app keeps it: plain data, metric units (°C, km/h, mm), local wall-clock
//! times of the place (from the API's `timezone`, never the device's). Serialised as-is to the
//! cache (`cache.rs`), so changing a field means bumping `CACHE_VERSION`.

use serde::{Deserialize, Serialize};

/// Bump when the serialised shape of [`Forecast`] changes; older cache files are ignored.
pub const CACHE_VERSION: u32 = 1;

/// A wall-clock time at the place (no zone attached: it is the place's local time).
/// Ordered chronologically (field order matters for the derive).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LocalDateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

/// A calendar date at the place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LocalDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

/// A saved or searched place. `lat`/`lon` identify it (the cache key); `timezone` is the IANA
/// name the geocoder gave (informational; the forecast's own `timezone` is what times use).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// GeoNames id from the geocoder, 0 when unknown.
    #[serde(default)]
    pub id: i64,
    pub name: String,
    /// "Hordaland, Norway": first admin area and country, whichever exist.
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub country_code: String,
    pub lat: f64,
    pub lon: f64,
    #[serde(default)]
    pub timezone: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Current {
    pub time: LocalDateTime,
    pub temp_c: f32,
    pub feels_c: f32,
    /// 0..=100
    pub humidity: u8,
    /// Precipitation in the last interval (mm).
    pub precip_mm: f32,
    /// WMO weather interpretation code (0..=99).
    pub code: u8,
    pub is_day: bool,
    pub wind_kmh: f32,
    /// Direction the wind comes FROM, degrees (0 = north).
    pub wind_dir_deg: u16,
    pub gust_kmh: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hour {
    pub time: LocalDateTime,
    pub temp_c: f32,
    /// 0..=100; None where the model has none.
    pub precip_prob: Option<u8>,
    pub precip_mm: f32,
    pub code: u8,
    pub is_day: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Day {
    pub date: LocalDate,
    pub code: u8,
    pub tmax_c: f32,
    pub tmin_c: f32,
    pub precip_mm: f32,
    pub precip_prob: Option<u8>,
    /// None in polar night / midnight sun.
    pub sunrise: Option<LocalDateTime>,
    pub sunset: Option<LocalDateTime>,
    pub wind_max_kmh: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Forecast {
    pub version: u32,
    pub place: Place,
    /// Device unix time when the response arrived (the age shown is now - this).
    pub fetched_unix: i64,
    /// The place's offset from UTC now, from the API (`utc_offset_seconds`).
    pub utc_offset_s: i32,
    /// IANA name from the API (`timezone`), e.g. "Europe/Oslo".
    pub timezone: String,
    /// e.g. "GMT+1", "CET", "MST".
    pub tz_abbr: String,
    pub current: Current,
    /// Hourly from the current hour on (the API sends 48).
    pub hourly: Vec<Hour>,
    /// Daily from today (the place's today) on (10).
    pub daily: Vec<Day>,
}
