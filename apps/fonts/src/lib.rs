//! Core of the Fonts app: catalogue, signed refresh, verified downloads, atomic installs.
//! No UI here; `app.rs` / `main.rs` build on this API.

pub mod catalog;
pub mod app;
pub mod download;
pub mod fontcheck;
pub mod install;
pub mod job;
pub mod net;
pub mod refresh;
pub mod sample;

#[cfg(test)]
mod testutil;

/// Human size like "12.3 MB" (same rules as LocalSend).
pub fn fmt_size(n: u64) -> String {
    const K: f64 = 1024.0;
    let f = n as f64;
    if f < K {
        format!("{n} B")
    } else if f < K * K {
        format!("{:.0} KB", f / K)
    } else if f < K * K * K {
        format!("{:.1} MB", f / (K * K))
    } else {
        format!("{:.2} GB", f / (K * K * K))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes() {
        assert_eq!(super::fmt_size(12), "12 B");
        assert_eq!(super::fmt_size(2048), "2 KB");
        assert_eq!(super::fmt_size(5 * 1024 * 1024 + 300_000), "5.3 MB");
    }
}
