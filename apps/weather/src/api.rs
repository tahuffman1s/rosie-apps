//! Open-Meteo: request URLs and response parsing. No I/O here; `net` fetches the bytes.

use serde::Deserialize;

use crate::model::{Current, Day, Forecast, Hour, LocalDate, LocalDateTime, Place, CACHE_VERSION};
use crate::time::{parse_date, parse_datetime};

/// Largest forecast body accepted (bytes).
pub const MAX_BODY: usize = 256 << 10;
/// Largest geocoding body accepted (bytes).
pub const MAX_GEO_BODY: usize = 64 << 10;
/// Most hourly entries kept.
pub const MAX_HOURLY: usize = 48;
/// Most daily entries kept.
pub const MAX_DAILY: usize = 16;
/// Most search results kept.
pub const MAX_RESULTS: usize = 20;

/// Why a response could not be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiError {
    /// The body is larger than allowed.
    TooLarge,
    /// Not JSON, or not the expected shape.
    Parse(String),
    /// Valid JSON whose contents do not add up (mismatched arrays, no days, bad times).
    Malformed(String),
    /// Open-Meteo answered `{"error":true,"reason":...}`.
    Server(String),
}

impl ApiError {
    /// A short text for the user.
    pub fn message(&self) -> String {
        match self {
            ApiError::TooLarge => "Open-Meteo sent more data than expected.".into(),
            ApiError::Parse(_) => "Open-Meteo sent a reply that could not be read.".into(),
            ApiError::Malformed(_) => "Open-Meteo sent a forecast that does not add up.".into(),
            ApiError::Server(r) => format!("Open-Meteo says: {r}"),
        }
    }
}

/// The forecast request for a place (4 decimals of latitude and longitude).
pub fn forecast_url(place: &Place) -> String {
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}\
         &current=temperature_2m,apparent_temperature,relative_humidity_2m,is_day,precipitation,weather_code,wind_speed_10m,wind_direction_10m,wind_gusts_10m\
         &hourly=temperature_2m,precipitation_probability,precipitation,weather_code,is_day\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_sum,precipitation_probability_max,sunrise,sunset,wind_speed_10m_max\
         &timezone=auto&forecast_days=10&forecast_hours=48",
        place.lat, place.lon
    )
}

/// Percent-encode UTF-8 text for a query value (unreserved characters stay).
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The place-search request for a query (trimmed, encoded).
pub fn geocode_url(query: &str) -> String {
    format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=10&language=en&format=json",
        percent_encode(query.trim())
    )
}

#[derive(Deserialize)]
struct ErrBody {
    error: Option<bool>,
    reason: Option<String>,
}

/// The reason from an Open-Meteo `{"error":true,"reason":"..."}` body, if that is what this is.
pub fn parse_api_error(bytes: &[u8]) -> Option<String> {
    if bytes.len() > MAX_BODY {
        return None;
    }
    let b: ErrBody = serde_json::from_slice(bytes).ok()?;
    if b.error != Some(true) {
        return None;
    }
    Some(
        b.reason
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| "unknown error".into()),
    )
}

#[derive(Deserialize)]
struct RawForecast {
    utc_offset_seconds: i32,
    timezone: String,
    #[serde(default)]
    timezone_abbreviation: String,
    current: RawCurrent,
    hourly: RawHourly,
    daily: RawDaily,
}

#[derive(Deserialize)]
struct RawCurrent {
    time: String,
    temperature_2m: Option<f64>,
    apparent_temperature: Option<f64>,
    relative_humidity_2m: Option<f64>,
    is_day: Option<f64>,
    precipitation: Option<f64>,
    weather_code: Option<f64>,
    wind_speed_10m: Option<f64>,
    wind_direction_10m: Option<f64>,
    wind_gusts_10m: Option<f64>,
}

#[derive(Deserialize)]
struct RawHourly {
    time: Vec<String>,
    #[serde(default)]
    temperature_2m: Vec<Option<f64>>,
    #[serde(default)]
    precipitation_probability: Vec<Option<f64>>,
    #[serde(default)]
    precipitation: Vec<Option<f64>>,
    #[serde(default)]
    weather_code: Vec<Option<f64>>,
    #[serde(default)]
    is_day: Vec<Option<f64>>,
}

#[derive(Deserialize)]
struct RawDaily {
    time: Vec<String>,
    #[serde(default)]
    weather_code: Vec<Option<f64>>,
    #[serde(default)]
    temperature_2m_max: Vec<Option<f64>>,
    #[serde(default)]
    temperature_2m_min: Vec<Option<f64>>,
    #[serde(default)]
    precipitation_sum: Vec<Option<f64>>,
    #[serde(default)]
    precipitation_probability_max: Vec<Option<f64>>,
    #[serde(default)]
    sunrise: Vec<Option<String>>,
    #[serde(default)]
    sunset: Vec<Option<String>>,
    #[serde(default)]
    wind_speed_10m_max: Vec<Option<f64>>,
}

/// A finite number as f32, 0 when missing.
fn num(v: Option<f64>) -> f32 {
    v.filter(|x| x.is_finite()).unwrap_or(0.0) as f32
}

/// A percentage 0..=100, None when missing.
fn pct(v: Option<f64>) -> Option<u8> {
    v.filter(|x| x.is_finite())
        .map(|x| x.round().clamp(0.0, 100.0) as u8)
}

/// A WMO code; 255 (unknown) when missing.
fn code(v: Option<f64>) -> u8 {
    v.filter(|x| x.is_finite())
        .map(|x| x.round().clamp(0.0, 255.0) as u8)
        .unwrap_or(255)
}

/// A date-time string that may be missing or unparseable.
fn opt_time(s: &Option<String>) -> Option<LocalDateTime> {
    s.as_deref().and_then(parse_datetime)
}

/// Require an array to have the length of its time axis.
fn check_len<T>(name: &str, v: &[T], n: usize) -> Result<(), ApiError> {
    if v.len() == n {
        Ok(())
    } else {
        Err(ApiError::Malformed(format!(
            "{name} has {} entries, expected {n}",
            v.len()
        )))
    }
}

fn build_current(c: &RawCurrent) -> Result<Current, ApiError> {
    let time =
        parse_datetime(&c.time).ok_or_else(|| ApiError::Malformed("bad current time".into()))?;
    let temp = c
        .temperature_2m
        .filter(|t| t.is_finite())
        .ok_or_else(|| ApiError::Malformed("no current temperature".into()))? as f32;
    Ok(Current {
        time,
        temp_c: temp,
        feels_c: c
            .apparent_temperature
            .filter(|t| t.is_finite())
            .map_or(temp, |t| t as f32),
        humidity: pct(c.relative_humidity_2m).unwrap_or(0),
        precip_mm: num(c.precipitation),
        code: code(c.weather_code),
        is_day: c.is_day.unwrap_or(1.0) >= 0.5,
        wind_kmh: num(c.wind_speed_10m),
        wind_dir_deg: c
            .wind_direction_10m
            .filter(|d| d.is_finite())
            .map_or(0, |d| d.rem_euclid(360.0) as u16),
        gust_kmh: num(c.wind_gusts_10m),
    })
}

/// Hours from the current hour on, without entries lacking a temperature.
fn build_hourly(h: &RawHourly, now: LocalDateTime) -> Result<Vec<Hour>, ApiError> {
    let n = h.time.len();
    check_len("hourly.temperature_2m", &h.temperature_2m, n)?;
    check_len(
        "hourly.precipitation_probability",
        &h.precipitation_probability,
        n,
    )?;
    check_len("hourly.precipitation", &h.precipitation, n)?;
    check_len("hourly.weather_code", &h.weather_code, n)?;
    check_len("hourly.is_day", &h.is_day, n)?;
    let floor = LocalDateTime { minute: 0, ..now };
    let mut out = Vec::new();
    for i in 0..n {
        let time = parse_datetime(&h.time[i])
            .ok_or_else(|| ApiError::Malformed("bad hourly time".into()))?;
        let Some(t) = h.temperature_2m[i].filter(|t| t.is_finite()) else {
            continue;
        };
        if time < floor {
            continue;
        }
        out.push(Hour {
            time,
            temp_c: t as f32,
            precip_prob: pct(h.precipitation_probability[i]),
            precip_mm: num(h.precipitation[i]),
            code: code(h.weather_code[i]),
            is_day: h.is_day[i].unwrap_or(1.0) >= 0.5,
        });
        if out.len() == MAX_HOURLY {
            break;
        }
    }
    Ok(out)
}

/// Days with both a minimum and a maximum.
fn build_daily(d: &RawDaily) -> Result<Vec<Day>, ApiError> {
    let n = d.time.len();
    check_len("daily.weather_code", &d.weather_code, n)?;
    check_len("daily.temperature_2m_max", &d.temperature_2m_max, n)?;
    check_len("daily.temperature_2m_min", &d.temperature_2m_min, n)?;
    check_len("daily.precipitation_sum", &d.precipitation_sum, n)?;
    check_len(
        "daily.precipitation_probability_max",
        &d.precipitation_probability_max,
        n,
    )?;
    check_len("daily.sunrise", &d.sunrise, n)?;
    check_len("daily.sunset", &d.sunset, n)?;
    check_len("daily.wind_speed_10m_max", &d.wind_speed_10m_max, n)?;
    let mut out = Vec::new();
    for i in 0..n {
        let date: LocalDate =
            parse_date(&d.time[i]).ok_or_else(|| ApiError::Malformed("bad daily date".into()))?;
        let (Some(hi), Some(lo)) = (
            d.temperature_2m_max[i].filter(|t| t.is_finite()),
            d.temperature_2m_min[i].filter(|t| t.is_finite()),
        ) else {
            continue;
        };
        out.push(Day {
            date,
            code: code(d.weather_code[i]),
            tmax_c: hi as f32,
            tmin_c: lo as f32,
            precip_mm: num(d.precipitation_sum[i]),
            precip_prob: pct(d.precipitation_probability_max[i]),
            sunrise: opt_time(&d.sunrise[i]),
            sunset: opt_time(&d.sunset[i]),
            wind_max_kmh: num(d.wind_speed_10m_max[i]),
        });
        if out.len() == MAX_DAILY {
            break;
        }
    }
    Ok(out)
}

/// Parse a forecast response for `place`, received at `fetched_unix`.
pub fn parse_forecast(
    bytes: &[u8],
    place: &Place,
    fetched_unix: i64,
) -> Result<Forecast, ApiError> {
    if bytes.len() > MAX_BODY {
        return Err(ApiError::TooLarge);
    }
    let raw: RawForecast = match serde_json::from_slice(bytes) {
        Ok(r) => r,
        Err(e) => {
            return Err(parse_api_error(bytes)
                .map_or_else(|| ApiError::Parse(e.to_string()), ApiError::Server))
        }
    };
    let current = build_current(&raw.current)?;
    let hourly = build_hourly(&raw.hourly, current.time)?;
    let daily = build_daily(&raw.daily)?;
    if daily.is_empty() {
        return Err(ApiError::Malformed("no days in the forecast".into()));
    }
    Ok(Forecast {
        version: CACHE_VERSION,
        place: place.clone(),
        fetched_unix,
        utc_offset_s: raw.utc_offset_seconds,
        timezone: raw.timezone,
        tz_abbr: raw.timezone_abbreviation,
        current,
        hourly,
        daily,
    })
}

#[derive(Deserialize)]
struct GeoResp {
    #[serde(default)]
    results: Vec<GeoItem>,
}

#[derive(Deserialize)]
struct GeoItem {
    id: Option<i64>,
    name: String,
    latitude: f64,
    longitude: f64,
    country_code: Option<String>,
    timezone: Option<String>,
    country: Option<String>,
    admin1: Option<String>,
}

/// "Vestland, Norway": admin area and country, skipping empty or repeated parts.
fn region(admin1: Option<&str>, country: Option<&str>) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for p in [admin1, country].into_iter().flatten().map(str::trim) {
        if !p.is_empty() && !parts.contains(&p) {
            parts.push(p);
        }
    }
    parts.join(", ")
}

fn place_from(g: GeoItem) -> Option<Place> {
    let name = g.name.trim().to_string();
    let valid = g.latitude.abs() <= 90.0 && g.longitude.abs() <= 180.0;
    if name.is_empty() || !valid {
        return None;
    }
    Some(Place {
        id: g.id.unwrap_or(0),
        region: region(g.admin1.as_deref(), g.country.as_deref()),
        country_code: g.country_code.unwrap_or_default(),
        timezone: g.timezone.unwrap_or_default(),
        name,
        lat: g.latitude,
        lon: g.longitude,
    })
}

/// Parse a geocoding response. No `results` key means nothing found (an empty list).
pub fn parse_geocode(bytes: &[u8]) -> Result<Vec<Place>, ApiError> {
    if bytes.len() > MAX_GEO_BODY.max(MAX_BODY) {
        return Err(ApiError::TooLarge);
    }
    let r: GeoResp = match serde_json::from_slice(bytes) {
        Ok(r) => r,
        Err(e) => {
            return Err(parse_api_error(bytes)
                .map_or_else(|| ApiError::Parse(e.to_string()), ApiError::Server))
        }
    };
    Ok(r.results
        .into_iter()
        .filter_map(place_from)
        .take(MAX_RESULTS)
        .collect())
}
