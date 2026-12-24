//! Live check of the network path (real HTTPS to Open-Meteo, certificates verified), without
//! the UI: `cargo run -p rosie-weather --example fetch -- "Bergen"`. Searches the name, takes
//! the first result, fetches its forecast through the same Worker the app uses, prints a
//! summary. Also builds for the device (run it over SSH to test TLS and the clock there).

use rosie_weather::net::{Done, Job, Worker};
use rosie_weather::{time, units, wmo};
use std::time::{Duration, Instant};

fn wait(w: &Worker) -> Done {
    let start = Instant::now();
    loop {
        if let Some(d) = w.poll().into_iter().next() {
            return d;
        }
        if start.elapsed() > Duration::from_secs(60) {
            eprintln!("no answer in 60 s");
            std::process::exit(2);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn main() {
    let q = std::env::args().nth(1).unwrap_or_else(|| "Bergen".into());
    // `--url <https url>`: one raw GET through the app's transport (e.g. a badssl.com host to
    // see that bad certificates are refused).
    if q == "--url" {
        use rosie_weather::net::{Transport, UreqTransport};
        let url = std::env::args().nth(2).unwrap_or_default();
        match UreqTransport::new().get(&url, 1 << 20) {
            Ok(b) => println!("ok, {} bytes", b.len()),
            Err(e) => println!("refused: {e:?} -> {}", e.message()),
        }
        return;
    }
    let w = Worker::system();
    let t = Instant::now();
    w.request(Job::Search(q.clone()));
    let place = match wait(&w) {
        Done::Search(_, Ok(v)) if !v.is_empty() => {
            for p in v.iter().take(5) {
                println!(
                    "found: {} ({}) {:.4},{:.4} {}",
                    p.name, p.region, p.lat, p.lon, p.timezone
                );
            }
            v[0].clone()
        }
        Done::Search(_, Ok(_)) => {
            println!("nothing found for {q:?}");
            return;
        }
        Done::Search(_, Err(e)) => {
            println!("search failed: {}", e.message());
            std::process::exit(1);
        }
        Done::Forecast(..) => unreachable!(),
    };
    println!("search took {} ms", t.elapsed().as_millis());
    let t = Instant::now();
    w.request(Job::Forecast(place));
    match wait(&w) {
        Done::Forecast(p, Ok(f)) => {
            println!("forecast took {} ms", t.elapsed().as_millis());
            let c = &f.current;
            println!(
                "{}: {} ({}), {} {}, feels {}, wind {} {}, humidity {}%, at {} {}",
                p.name,
                units::fmt_temp_unit(c.temp_c, Default::default()),
                f.timezone,
                wmo::text(c.code),
                if c.is_day { "day" } else { "night" },
                units::fmt_temp(c.feels_c, Default::default()),
                units::fmt_wind(c.wind_kmh, Default::default()),
                units::compass(c.wind_dir_deg),
                c.humidity,
                time::fmt_time(c.time, true),
                f.tz_abbr,
            );
            println!(
                "hourly {} entries, daily {} days",
                f.hourly.len(),
                f.daily.len()
            );
            for d in &f.daily {
                println!(
                    "  {}  {:>4} .. {:>4}  {}",
                    time::fmt_date(d.date),
                    units::fmt_temp(d.tmin_c, Default::default()),
                    units::fmt_temp(d.tmax_c, Default::default()),
                    wmo::text(d.code)
                );
            }
        }
        Done::Forecast(_, Err(e)) => {
            println!("forecast failed: {}", e.message());
            std::process::exit(1);
        }
        Done::Search(..) => unreachable!(),
    }
}
