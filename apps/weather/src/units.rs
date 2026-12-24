//! Display units and number formatting. The model is metric; conversion happens only here.

use serde::{Deserialize, Serialize};

/// Temperature unit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TempUnit {
    #[default]
    C,
    F,
}

/// Wind speed unit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindUnit {
    #[default]
    Kmh,
    Mph,
    Ms,
    Kn,
}

/// Precipitation unit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrecipUnit {
    #[default]
    Mm,
    In,
}

/// 12/24-hour clock preference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClockPref {
    #[default]
    System,
    H12,
    H24,
}

impl TempUnit {
    pub fn label(self) -> &'static str {
        match self {
            TempUnit::C => "Celsius",
            TempUnit::F => "Fahrenheit",
        }
    }
    /// The next value when cycling in settings.
    pub fn next(self) -> TempUnit {
        match self {
            TempUnit::C => TempUnit::F,
            TempUnit::F => TempUnit::C,
        }
    }
}

impl WindUnit {
    pub fn label(self) -> &'static str {
        match self {
            WindUnit::Kmh => "km/h",
            WindUnit::Mph => "mph",
            WindUnit::Ms => "m/s",
            WindUnit::Kn => "knots",
        }
    }
    pub fn next(self) -> WindUnit {
        match self {
            WindUnit::Kmh => WindUnit::Mph,
            WindUnit::Mph => WindUnit::Ms,
            WindUnit::Ms => WindUnit::Kn,
            WindUnit::Kn => WindUnit::Kmh,
        }
    }
}

impl PrecipUnit {
    pub fn label(self) -> &'static str {
        match self {
            PrecipUnit::Mm => "Millimetres",
            PrecipUnit::In => "Inches",
        }
    }
    pub fn next(self) -> PrecipUnit {
        match self {
            PrecipUnit::Mm => PrecipUnit::In,
            PrecipUnit::In => PrecipUnit::Mm,
        }
    }
}

impl ClockPref {
    pub fn label(self) -> &'static str {
        match self {
            ClockPref::System => "System",
            ClockPref::H12 => "12-hour",
            ClockPref::H24 => "24-hour",
        }
    }
    pub fn next(self) -> ClockPref {
        match self {
            ClockPref::System => ClockPref::H12,
            ClockPref::H12 => ClockPref::H24,
            ClockPref::H24 => ClockPref::System,
        }
    }
}

/// Whether to show a 24-hour clock, given the preference and what the system uses.
pub fn resolve_h24(pref: ClockPref, system_h24: bool) -> bool {
    match pref {
        ClockPref::System => system_h24,
        ClockPref::H12 => false,
        ClockPref::H24 => true,
    }
}

/// °C to °F.
pub fn c_to_f(c: f32) -> f32 {
    c * 9.0 / 5.0 + 32.0
}

/// A temperature in the unit, as a number.
pub fn temp_value(c: f32, unit: TempUnit) -> f32 {
    match unit {
        TempUnit::C => c,
        TempUnit::F => c_to_f(c),
    }
}

/// A rounded integer; never "-0".
fn round_int(v: f32) -> i32 {
    v.round() as i32
}

/// "21°" (rounded to whole degrees).
pub fn fmt_temp(c: f32, unit: TempUnit) -> String {
    format!("{}°", round_int(temp_value(c, unit)))
}

/// "21 °C" / "70 °F".
pub fn fmt_temp_unit(c: f32, unit: TempUnit) -> String {
    let u = match unit {
        TempUnit::C => "°C",
        TempUnit::F => "°F",
    };
    format!("{} {u}", round_int(temp_value(c, unit)))
}

/// Wind speed from km/h in the unit, as a number.
pub fn wind_value(kmh: f32, unit: WindUnit) -> f32 {
    match unit {
        WindUnit::Kmh => kmh,
        WindUnit::Mph => kmh / 1.609_344,
        WindUnit::Ms => kmh / 3.6,
        WindUnit::Kn => kmh / 1.852,
    }
}

/// "25 km/h", "16 mph", "7 m/s", "14 kn".
pub fn fmt_wind(kmh: f32, unit: WindUnit) -> String {
    let u = match unit {
        WindUnit::Kmh => "km/h",
        WindUnit::Mph => "mph",
        WindUnit::Ms => "m/s",
        WindUnit::Kn => "kn",
    };
    format!("{} {u}", round_int(wind_value(kmh, unit)))
}

/// Precipitation from mm in the unit, as a number.
pub fn precip_value(mm: f32, unit: PrecipUnit) -> f32 {
    match unit {
        PrecipUnit::Mm => mm,
        PrecipUnit::In => mm / 25.4,
    }
}

/// "0.4 mm" / "0.02 in"; "0 mm" / "0 in" below 0.05 mm.
pub fn fmt_precip(mm: f32, unit: PrecipUnit) -> String {
    let u = match unit {
        PrecipUnit::Mm => "mm",
        PrecipUnit::In => "in",
    };
    if mm < 0.05 {
        return format!("0 {u}");
    }
    match unit {
        PrecipUnit::Mm => format!("{mm:.1} {u}"),
        PrecipUnit::In => format!("{:.2} {u}", precip_value(mm, unit)),
    }
}

/// The 16-point compass name of a direction in degrees ("NNW"). The wind comes FROM it.
pub fn compass(deg: u16) -> &'static str {
    const P: [&str; 16] = [
        "N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW",
        "NW", "NNW",
    ];
    let d = f32::from(deg % 360);
    P[((d / 22.5 + 0.5) as usize) % 16]
}
