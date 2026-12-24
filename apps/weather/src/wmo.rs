//! WMO weather interpretation codes as Open-Meteo reports them.

use crate::icons::Glyph;

/// A described weather code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wmo {
    /// "Light drizzle", or "Unknown (NN)" for a code not in the table.
    pub text: String,
    pub known: bool,
}

/// The description of a code from the Open-Meteo table, if it has one.
pub fn name(code: u8) -> Option<&'static str> {
    Some(match code {
        0 => "Clear",
        1 => "Mainly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 => "Fog",
        48 => "Depositing rime fog",
        51 => "Light drizzle",
        53 => "Drizzle",
        55 => "Dense drizzle",
        56 => "Light freezing drizzle",
        57 => "Dense freezing drizzle",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        66 => "Light freezing rain",
        67 => "Heavy freezing rain",
        71 => "Light snow",
        73 => "Snow",
        75 => "Heavy snow",
        77 => "Snow grains",
        80 => "Light rain showers",
        81 => "Rain showers",
        82 => "Violent rain showers",
        85 => "Light snow showers",
        86 => "Heavy snow showers",
        95 => "Thunderstorm",
        96 => "Thunderstorm with hail",
        99 => "Thunderstorm with heavy hail",
        _ => return None,
    })
}

/// Describe a code; unknown codes read "Unknown (NN)".
pub fn describe(code: u8) -> Wmo {
    match name(code) {
        Some(t) => Wmo {
            text: t.into(),
            known: true,
        },
        None => Wmo {
            text: format!("Unknown ({code})"),
            known: false,
        },
    }
}

/// The text for a code.
pub fn text(code: u8) -> String {
    describe(code).text
}

/// The icon for a code, day or night variant where one exists.
pub fn glyph(code: u8, is_day: bool) -> Glyph {
    match code {
        0 | 1 if is_day => Glyph::ClearDay,
        0 | 1 => Glyph::ClearNight,
        2 if is_day => Glyph::PartlyCloudyDay,
        2 => Glyph::PartlyCloudyNight,
        3 => Glyph::Cloudy,
        45 | 48 => Glyph::Fog,
        51 | 53 | 55 => Glyph::Drizzle,
        56 | 57 | 66 | 67 => Glyph::FreezingRain,
        61 | 63 | 80 | 81 => Glyph::Rain,
        65 | 82 => Glyph::HeavyRain,
        71 | 73 | 75 | 77 | 85 | 86 => Glyph::Snow,
        95 | 96 | 99 => Glyph::Thunder,
        _ => Glyph::Unknown,
    }
}
