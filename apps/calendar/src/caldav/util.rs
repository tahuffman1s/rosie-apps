//! Small helpers shared by the CalDAV modules: UTC time formatting, hashing,
//! percent-encoding and href canonicalisation. No dependency on the iCalendar
//! date code, so the time-zone work elsewhere in the crate cannot break it.

use url::Url;

/// Seconds since the Unix epoch from the system clock (0 if before 1970).
pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Days since 1970-01-01 of a proleptic Gregorian date.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Inverse of [`days_from_civil`]: `(year, month, day)`.
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Unix seconds of a UTC date-time.
pub fn unix_from_civil(y: i64, m: i64, d: i64, hh: i64, mm: i64, ss: i64) -> i64 {
    days_from_civil(y, m, d) * 86400 + hh * 3600 + mm * 60 + ss
}

/// iCalendar UTC form `YYYYMMDDTHHMMSSZ` (CalDAV time-range attributes).
pub fn fmt_utc(t: i64) -> String {
    let days = t.div_euclid(86400);
    let s = t.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        s / 3600,
        (s % 3600) / 60,
        s % 60
    )
}

/// Parse `YYYYMMDD` or `YYYYMMDDTHHMMSS[Z]` as UTC (floating times count as UTC).
pub fn parse_utc(s: &str) -> Option<i64> {
    let b = s.trim().as_bytes();
    let num = |a: usize, n: usize| -> Option<i64> {
        std::str::from_utf8(b.get(a..a + n)?).ok()?.parse().ok()
    };
    let (y, m, d) = (num(0, 4)?, num(4, 2)?, num(6, 2)?);
    let (hh, mm, ss) = if b.len() >= 15 && b[8] == b'T' {
        (num(9, 2)?, num(11, 2)?, num(13, 2)?)
    } else {
        (0, 0, 0)
    };
    Some(unix_from_civil(y, m, d, hh, mm, ss))
}

/// FNV-1a 64-bit, used for stable ids and directory names (not security).
pub fn fnv64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Percent-decode (invalid escapes are kept literally; result is lossy UTF-8).
pub fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

/// Percent-encode a path: unreserved and sub-delims plus `/ : @` stay.
pub fn pct_encode_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/!$&'()*+,;=:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Resolve an `href` (absolute URL, absolute path or relative path) against a base URL.
pub fn resolve(base: &str, href: &str) -> Option<Url> {
    Url::parse(base).ok()?.join(href.trim()).ok()
}

/// Canonical form of an href for use as a key and in requests: the path only,
/// percent-decoded then re-encoded in one fixed way, so `a%40b` and `a@b` match.
pub fn canon_href(base: &str, href: &str) -> String {
    let path = match resolve(base, href) {
        Some(u) => u.path().to_string(),
        None => href.split(['?', '#']).next().unwrap_or("").to_string(),
    };
    pct_encode_path(&pct_decode(&path))
}

/// Like [`canon_href`] but without a trailing slash, for comparing collections.
pub fn href_key(base: &str, href: &str) -> String {
    let c = canon_href(base, href);
    let t = c.trim_end_matches('/');
    if t.is_empty() {
        "/".into()
    } else {
        t.to_string()
    }
}

/// `scheme://host[:port]` of a URL (the "origin" for credential scoping).
pub fn origin(u: &Url) -> String {
    format!(
        "{}://{}:{}",
        u.scheme(),
        u.host_str().unwrap_or(""),
        u.port_or_known_default().unwrap_or(0)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(fmt_utc(0), "19700101T000000Z");
        let t = unix_from_civil(2026, 12, 10, 13, 5, 9);
        assert_eq!(fmt_utc(t), "20261210T130509Z");
        assert_eq!(parse_utc("20261210T130509Z"), Some(t));
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
    }

    #[test]
    fn hrefs() {
        let b = "https://h.example/dav/cal/";
        assert_eq!(canon_href(b, "/dav/cal/a%40b.ics"), "/dav/cal/a@b.ics");
        assert_eq!(canon_href(b, "/dav/cal/a@b.ics"), "/dav/cal/a@b.ics");
        assert_eq!(
            canon_href(b, "https://h.example/dav/cal/x%20y.ics"),
            "/dav/cal/x%20y.ics"
        );
        assert_eq!(canon_href(b, "x.ics"), "/dav/cal/x.ics");
        assert_eq!(href_key(b, "/dav/cal/"), "/dav/cal");
        assert_eq!(pct_decode("100%"), "100%");
        assert_eq!(pct_decode("%zz%41"), "%zzA");
    }
}
