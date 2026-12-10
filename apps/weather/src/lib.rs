//! Weather for Rosie. Core (UI-free, unit-tested): `model`, `api` (Open-Meteo URLs and
//! parsing), `wmo` (weather codes), `units`, `time`, `cache`, `settings`, `net` (HTTPS
//! transport and the background worker). Drawing: `icons`. UI: `ui`.

pub mod model;
pub mod icons;
pub mod api;
pub mod cache;
pub mod net;
pub mod settings;
pub mod time;
pub mod units;
pub mod ui;
pub mod wmo;
