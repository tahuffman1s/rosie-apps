//! Numbers as the calculator shows them: 12 significant digits, the digits of the whole part in
//! groups of three on the screen, and powers of ten (`1.5 × 10²⁰`, `1.5E20` in an expression)
//! for numbers too large or too small to read otherwise.

/// Significant digits shown. A double holds 15 to 17; 12 hides the dust of binary fractions
/// (0.1 + 0.2 is 0.3).
pub const DIGITS: usize = 12;

/// `v` to 12 significant digits, without groups: text the parser reads back.
pub fn plain(v: f64) -> String {
    if v == 0.0 || !v.is_finite() {
        return "0".into();
    }
    // Round to the digits kept first: the decision to use a power of ten is made on the
    // rounded number (999999999999.9 becomes 1E12).
    let sci = format!("{:.*e}", DIGITS - 1, v);
    let (mant, exp) = sci.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    if !(-6..12).contains(&exp) {
        let m = trim(mant);
        return format!("{m}E{exp}").replace('-', "−");
    }
    let r: f64 = sci.parse().unwrap();
    let decimals = (DIGITS as i32 - 1 - exp).max(0) as usize;
    trim(&format!("{r:.decimals$}")).replace('-', "−")
}

/// Trailing zeros of the decimals, and a point left alone, taken away.
fn trim(s: &str) -> String {
    if !s.contains('.') {
        return s.to_string();
    }
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// `v` for the screen: as [`plain`], with the whole part grouped by threes (`1,234,567.5`) and
/// a power of ten written out (`1.5 × 10²⁰`).
pub fn shown(v: f64) -> String {
    let p = plain(v);
    if let Some((m, e)) = p.split_once('E') {
        const SUP: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
        let exp: String = e
            .chars()
            .map(|c| {
                if c == '−' {
                    '⁻'
                } else {
                    SUP[c as usize - '0' as usize]
                }
            })
            .collect();
        return format!("{m} × 10{exp}");
    }
    let (sign, digits) = match p.strip_prefix('−') {
        Some(d) => ("−", d),
        None => ("", p.as_str()),
    };
    let (int, frac) = match digits.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (digits, None),
    };
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    match frac {
        Some(f) => format!("{sign}{grouped}.{f}"),
        None => format!("{sign}{grouped}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_numbers() {
        assert_eq!(plain(0.0), "0");
        assert_eq!(plain(-0.0), "0");
        assert_eq!(plain(42.0), "42");
        assert_eq!(plain(-42.5), "−42.5");
        assert_eq!(plain(0.1 + 0.2), "0.3");
        assert_eq!(plain(1.0 / 3.0), "0.333333333333");
        assert_eq!(plain(2.0 / 3.0), "0.666666666667");
        assert_eq!(plain(std::f64::consts::PI), "3.14159265359");
        assert_eq!(plain(123456789012.0), "123456789012");
        assert_eq!(plain(0.000001), "0.000001");
        assert_eq!(plain(1e-7), "1E−7");
        assert_eq!(plain(1.5e20), "1.5E20");
        assert_eq!(plain(-2.5e-9), "−2.5E−9");
        assert_eq!(plain(999999999999.9), "1E12");
        assert_eq!(plain(1e12), "1E12");
        assert_eq!(plain(6.02214076e23), "6.02214076E23");
    }

    #[test]
    fn plain_text_reads_back() {
        use crate::eval::{eval, Angle};
        for v in [1.0 / 3.0, -2.5e-9, 1.5e20, 12345.678, -0.001] {
            let back = eval(&plain(v), 0.0, Angle::Deg).unwrap();
            assert!(
                (back - v).abs() <= 1e-11 * v.abs(),
                "{v} -> {} -> {back}",
                plain(v)
            );
        }
    }

    #[test]
    fn shown_with_groups() {
        assert_eq!(shown(1234567.5), "1,234,567.5");
        assert_eq!(shown(-1000.0), "−1,000");
        assert_eq!(shown(999.0), "999");
        assert_eq!(shown(0.25), "0.25");
        assert_eq!(shown(123456789012.0), "123,456,789,012");
        assert_eq!(shown(1.5e20), "1.5 × 10²⁰");
        assert_eq!(shown(-2.5e-9), "−2.5 × 10⁻⁹");
    }
}
