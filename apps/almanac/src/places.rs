//! Places to choose from, by name. A town within some fifty kilometres does as well: the sun
//! rises a minute later for every quarter of a degree further west.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub name: &'static str,
    /// Degrees north and degrees east.
    pub lat: f64,
    pub lon: f64,
}

impl Place {
    pub fn at(&self) -> (f64, f64) {
        (self.lat, self.lon)
    }
}

pub fn find(name: &str) -> Option<&'static Place> {
    PLACES.iter().find(|p| p.name == name)
}

const fn p(name: &'static str, lat: f64, lon: f64) -> Place {
    Place { name, lat, lon }
}

#[rustfmt::skip]
pub const PLACES: &[Place] = &[
    p("Accra", 5.56, -0.20),
    p("Addis Ababa", 9.03, 38.74),
    p("Adelaide", -34.93, 138.60),
    p("Algiers", 36.75, 3.06),
    p("Amsterdam", 52.37, 4.90),
    p("Anchorage", 61.22, -149.90),
    p("Ankara", 39.93, 32.86),
    p("Athens", 37.98, 23.73),
    p("Atlanta", 33.75, -84.39),
    p("Auckland", -36.85, 174.76),
    p("Baghdad", 33.31, 44.37),
    p("Bangkok", 13.76, 100.50),
    p("Barcelona", 41.39, 2.17),
    p("Beijing", 39.90, 116.40),
    p("Belgrade", 44.79, 20.45),
    p("Bengaluru", 12.97, 77.59),
    p("Berlin", 52.52, 13.41),
    p("Bogotá", 4.71, -74.07),
    p("Boston", 42.36, -71.06),
    p("Brisbane", -27.47, 153.03),
    p("Brussels", 50.85, 4.35),
    p("Bucharest", 44.43, 26.10),
    p("Budapest", 47.50, 19.04),
    p("Buenos Aires", -34.60, -58.38),
    p("Cairo", 30.04, 31.24),
    p("Calgary", 51.05, -114.07),
    p("Cape Town", -33.92, 18.42),
    p("Caracas", 10.48, -66.90),
    p("Casablanca", 33.57, -7.59),
    p("Chicago", 41.88, -87.63),
    p("Copenhagen", 55.68, 12.57),
    p("Dakar", 14.72, -17.47),
    p("Dallas", 32.78, -96.80),
    p("Delhi", 28.61, 77.21),
    p("Denver", 39.74, -104.99),
    p("Detroit", 42.33, -83.05),
    p("Dhaka", 23.81, 90.41),
    p("Dubai", 25.20, 55.27),
    p("Dublin", 53.35, -6.26),
    p("Edinburgh", 55.95, -3.19),
    p("Frankfurt", 50.11, 8.68),
    p("Geneva", 46.20, 6.14),
    p("Halifax", 44.65, -63.58),
    p("Hamburg", 53.55, 9.99),
    p("Hanoi", 21.03, 105.85),
    p("Havana", 23.11, -82.37),
    p("Helsinki", 60.17, 24.94),
    p("Hong Kong", 22.32, 114.17),
    p("Honolulu", 21.31, -157.86),
    p("Houston", 29.76, -95.37),
    p("Istanbul", 41.01, 28.98),
    p("Jakarta", -6.21, 106.85),
    p("Jerusalem", 31.77, 35.21),
    p("Johannesburg", -26.20, 28.05),
    p("Kansas City", 39.10, -94.58),
    p("Karachi", 24.86, 67.00),
    p("Kathmandu", 27.72, 85.32),
    p("Kinshasa", -4.44, 15.27),
    p("Kolkata", 22.57, 88.36),
    p("Kuala Lumpur", 3.14, 101.69),
    p("Kyiv", 50.45, 30.52),
    p("Lagos", 6.52, 3.38),
    p("Lima", -12.05, -77.04),
    p("Lisbon", 38.72, -9.14),
    p("London", 51.51, -0.13),
    p("Los Angeles", 34.05, -118.24),
    p("Madrid", 40.42, -3.70),
    p("Manila", 14.60, 120.98),
    p("Melbourne", -37.81, 144.96),
    p("Mexico City", 19.43, -99.13),
    p("Miami", 25.76, -80.19),
    p("Milan", 45.46, 9.19),
    p("Minneapolis", 44.98, -93.27),
    p("Montevideo", -34.90, -56.16),
    p("Montreal", 45.50, -73.57),
    p("Moscow", 55.76, 37.62),
    p("Mumbai", 19.08, 72.88),
    p("Munich", 48.14, 11.58),
    p("Nairobi", -1.29, 36.82),
    p("New Orleans", 29.95, -90.07),
    p("New York", 40.71, -74.01),
    p("Osaka", 34.69, 135.50),
    p("Oslo", 59.91, 10.75),
    p("Ottawa", 45.42, -75.70),
    p("Paris", 48.86, 2.35),
    p("Perth", -31.95, 115.86),
    p("Philadelphia", 39.95, -75.17),
    p("Phoenix", 33.45, -112.07),
    p("Portland", 45.52, -122.68),
    p("Prague", 50.08, 14.44),
    p("Quito", -0.18, -78.47),
    p("Reykjavik", 64.15, -21.94),
    p("Riga", 56.95, 24.11),
    p("Rio de Janeiro", -22.91, -43.17),
    p("Riyadh", 24.71, 46.68),
    p("Rome", 41.90, 12.50),
    p("Salt Lake City", 40.76, -111.89),
    p("San Diego", 32.72, -117.16),
    p("San Francisco", 37.77, -122.42),
    p("Santiago", -33.45, -70.67),
    p("São Paulo", -23.55, -46.63),
    p("Seattle", 47.61, -122.33),
    p("Seoul", 37.57, 126.98),
    p("Shanghai", 31.23, 121.47),
    p("Singapore", 1.35, 103.82),
    p("Sofia", 42.70, 23.32),
    p("St. Louis", 38.63, -90.20),
    p("Stockholm", 59.33, 18.07),
    p("Sydney", -33.87, 151.21),
    p("Taipei", 25.03, 121.57),
    p("Tallinn", 59.44, 24.75),
    p("Tehran", 35.69, 51.39),
    p("Tokyo", 35.68, 139.69),
    p("Toronto", 43.65, -79.38),
    p("Tromsø", 69.65, 18.96),
    p("Tunis", 36.81, 10.18),
    p("Vancouver", 49.28, -123.12),
    p("Vienna", 48.21, 16.37),
    p("Vilnius", 54.69, 25.28),
    p("Warsaw", 52.23, 21.01),
    p("Washington", 38.91, -77.04),
    p("Wellington", -41.29, 174.78),
    p("Winnipeg", 49.90, -97.14),
    p("Zagreb", 45.81, 15.98),
    p("Zurich", 47.38, 8.54),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_order_once_each_and_on_the_globe() {
        let plain = |p: &Place| {
            p.name
                .replace('ã', "a")
                .replace('á', "a")
                .replace('ø', "o")
                .to_lowercase()
        };
        for w in PLACES.windows(2) {
            assert!(plain(&w[0]) < plain(&w[1]), "{} {}", w[0].name, w[1].name);
        }
        assert!(PLACES
            .iter()
            .all(|p| p.lat.abs() < 80.0 && p.lon.abs() <= 180.0));
        assert_eq!(find("Oslo").map(Place::at), Some((59.91, 10.75)));
    }
}
