//! Low-level RFC 5545 content lines: unfolding, folding, escaping, component tree.

use crate::error::{Error, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prop {
    /// Upper-cased property name.
    pub name: String,
    /// Parameters in file order; names upper-cased, values in wire form (quotes and
    /// RFC 6868 escapes untouched, so they round-trip exactly; use `param()` to read).
    pub params: Vec<(String, String)>,
    /// Raw value (still escaped if it is a TEXT value).
    pub value: String,
}

impl Prop {
    pub fn new(name: &str, value: impl Into<String>) -> Prop {
        Prop {
            name: name.to_ascii_uppercase(),
            params: vec![],
            value: value.into(),
        }
    }
    /// Add a parameter from its plain value: RFC 6868 caret escapes are applied and
    /// the value is quoted when it contains `:`, `;` or `,`.
    pub fn with_param(mut self, k: &str, v: &str) -> Prop {
        self.params.push((k.to_ascii_uppercase(), encode_param(v)));
        self
    }
    /// Decoded value of the first parameter called `k` (quotes removed, caret
    /// escapes resolved).
    pub fn param(&self, k: &str) -> Option<String> {
        self.params
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(k))
            .map(|(_, v)| decode_param(v))
    }
}

/// Plain parameter value -> wire form (RFC 6868 carets, quoted when needed).
pub fn encode_param(v: &str) -> String {
    let mut s = String::with_capacity(v.len() + 2);
    for ch in v.chars() {
        match ch {
            '^' => s.push_str("^^"),
            '\n' => s.push_str("^n"),
            '\r' => {}
            '"' => s.push_str("^'"),
            c => s.push(c),
        }
    }
    if s.contains([':', ';', ',']) {
        format!("\"{s}\"")
    } else {
        s
    }
}

/// Wire form of a parameter value -> plain value. A single quoted string loses its
/// quotes; a quoted list (`"a","b"`) keeps them. `^n`, `^^` and `^'` are resolved.
pub fn decode_param(raw: &str) -> String {
    let inner = match raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        Some(i) if !i.contains('"') => i,
        _ => raw,
    };
    let mut o = String::with_capacity(inner.len());
    let mut it = inner.chars().peekable();
    while let Some(c) = it.next() {
        if c == '^' {
            match it.peek() {
                Some('n') | Some('N') => {
                    o.push('\n');
                    it.next();
                }
                Some('^') => {
                    o.push('^');
                    it.next();
                }
                Some('\'') => {
                    o.push('"');
                    it.next();
                }
                _ => o.push('^'),
            }
        } else {
            o.push(c);
        }
    }
    o
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    pub name: String,
    pub props: Vec<Prop>,
    pub children: Vec<Component>,
}

impl Component {
    pub fn new(name: &str) -> Component {
        Component {
            name: name.to_ascii_uppercase(),
            props: vec![],
            children: vec![],
        }
    }
    pub fn prop(&self, name: &str) -> Option<&Prop> {
        self.props
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }
}

/// Undo line folding (CRLF or LF followed by space/tab) on raw bytes, then decode each
/// logical line. Unfolding first keeps multi-byte characters that a producer split
/// across physical lines intact. A leading BOM is dropped; empty lines are skipped.
pub fn unfold_bytes(data: &[u8]) -> Vec<String> {
    let data = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data);
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for raw in data.split(|b| *b == b'\n') {
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        match line.first() {
            Some(b' ') | Some(b'\t') if !lines.is_empty() => {
                if let Some(last) = lines.last_mut() {
                    last.extend_from_slice(&line[1..]);
                }
            }
            _ => lines.push(line.to_vec()),
        }
    }
    lines
        .into_iter()
        .filter(|l| !l.is_empty())
        .map(|l| match String::from_utf8(l) {
            Ok(s) => s,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        })
        .collect()
}

/// Undo line folding on text; see `unfold_bytes`.
pub fn unfold(text: &str) -> Vec<String> {
    unfold_bytes(text.as_bytes())
}

/// Fold a logical line to at most 75 octets per physical line, never splitting a
/// UTF-8 character. Output ends with CRLF.
pub fn fold_line(line: &str, out: &mut String) {
    let mut width = 0usize;
    let mut limit = 75usize;
    for ch in line.chars() {
        let l = ch.len_utf8();
        if width + l > limit {
            out.push_str("\r\n ");
            width = 1;
            limit = 75;
        }
        out.push(ch);
        width += l;
    }
    out.push_str("\r\n");
}

pub fn parse_prop(line: &str) -> Option<Prop> {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i] != b':' && b[i] != b';' {
        i += 1;
    }
    if i == 0 || i >= b.len() {
        return None;
    }
    let name = line[..i].trim().to_ascii_uppercase();
    let mut params = Vec::new();
    while b[i] == b';' {
        i += 1;
        let ns = i;
        while i < b.len() && b[i] != b'=' && b[i] != b':' && b[i] != b';' {
            i += 1;
        }
        if i >= b.len() {
            return None;
        }
        let pname = line[ns..i].trim().to_ascii_uppercase();
        let mut pval = String::new();
        if b[i] == b'=' {
            i += 1;
            let mut in_q = false;
            let vs = i;
            while i < b.len() && (in_q || (b[i] != b':' && b[i] != b';')) {
                if b[i] == b'"' {
                    in_q = !in_q;
                }
                i += 1;
            }
            if i >= b.len() {
                return None;
            }
            pval = line[vs..i].to_string();
        }
        params.push((pname, pval));
        if i >= b.len() {
            return None;
        }
    }
    // b[i] == ':'
    Some(Prop {
        name,
        params,
        value: line[i + 1..].to_string(),
    })
}

pub fn prop_to_line(p: &Prop) -> String {
    let mut s = p.name.clone();
    for (k, v) in &p.params {
        s.push(';');
        s.push_str(k);
        s.push('=');
        s.push_str(v);
    }
    s.push(':');
    s.push_str(&p.value);
    s
}

/// Parse text into top-level components. Tolerant: unknown lines outside any
/// component are ignored and components left open at EOF are closed.
pub fn parse_components(text: &str) -> Result<Vec<Component>> {
    parse_components_bytes(text.as_bytes())
}

/// Like `parse_components` on raw bytes (unfolds before decoding UTF-8).
pub fn parse_components_bytes(data: &[u8]) -> Result<Vec<Component>> {
    let mut top: Vec<Component> = Vec::new();
    let mut stack: Vec<Component> = Vec::new();
    for line in unfold_bytes(data) {
        let Some(p) = parse_prop(&line) else { continue };
        match p.name.as_str() {
            "BEGIN" => stack.push(Component::new(p.value.trim())),
            "END" => {
                let Some(c) = stack.pop() else { continue };
                if !c.name.eq_ignore_ascii_case(p.value.trim()) {
                    return Err(Error::Parse(format!(
                        "END:{} closes BEGIN:{}",
                        p.value, c.name
                    )));
                }
                match stack.last_mut() {
                    Some(parent) => parent.children.push(c),
                    None => top.push(c),
                }
            }
            _ => {
                if let Some(c) = stack.last_mut() {
                    c.props.push(p);
                }
            }
        }
    }
    while let Some(c) = stack.pop() {
        match stack.last_mut() {
            Some(parent) => parent.children.push(c),
            None => top.push(c),
        }
    }
    Ok(top)
}

pub fn write_component(c: &Component, out: &mut String) {
    fold_line(&format!("BEGIN:{}", c.name), out);
    for p in &c.props {
        fold_line(&prop_to_line(p), out);
    }
    for ch in &c.children {
        write_component(ch, out);
    }
    fold_line(&format!("END:{}", c.name), out);
}

pub fn escape_text(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => o.push_str("\\\\"),
            ';' => o.push_str("\\;"),
            ',' => o.push_str("\\,"),
            '\n' => o.push_str("\\n"),
            '\r' => {}
            c => o.push(c),
        }
    }
    o
}

pub fn unescape_text(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') | Some('N') => o.push('\n'),
                Some(x) => o.push(x),
                None => o.push('\\'),
            }
        } else {
            o.push(c);
        }
    }
    o
}

/// Parse an RFC 5545 DURATION (`[+-]P[nW][nD][T[nH][nM][nS]]`) into seconds.
pub fn parse_duration(s: &str) -> Result<i64> {
    let bad = || Error::Parse(format!("bad DURATION '{s}'"));
    let s = s.trim();
    let (neg, s) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let s = s.strip_prefix(['P', 'p']).ok_or_else(bad)?;
    let mut total = 0i64;
    let mut num = String::new();
    let mut seen = false;
    let mut in_time = false;
    for c in s.chars() {
        match c.to_ascii_uppercase() {
            d if d.is_ascii_digit() => num.push(d),
            'T' => in_time = true,
            u @ ('W' | 'D' | 'H' | 'M' | 'S') => {
                let n: i64 = num.parse().map_err(|_| bad())?;
                num.clear();
                seen = true;
                total += n * match (u, in_time) {
                    ('W', false) => 604800,
                    ('D', false) => 86400,
                    ('H', true) => 3600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return Err(bad()),
                };
            }
            _ => return Err(bad()),
        }
    }
    if !num.is_empty() || !seen {
        return Err(bad());
    }
    Ok(if neg { -total } else { total })
}

pub fn format_duration(secs: i64) -> String {
    let neg = secs < 0;
    let mut s = secs.unsigned_abs();
    let mut o = String::new();
    if neg {
        o.push('-');
    }
    o.push('P');
    let d = s / 86400;
    s %= 86400;
    if d > 0 {
        o.push_str(&format!("{d}D"));
    }
    if s > 0 || d == 0 {
        o.push('T');
        let (h, m, sec) = (s / 3600, s % 3600 / 60, s % 60);
        if h > 0 {
            o.push_str(&format!("{h}H"));
        }
        if m > 0 {
            o.push_str(&format!("{m}M"));
        }
        if sec > 0 || (h == 0 && m == 0) {
            o.push_str(&format!("{sec}S"));
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unfold_crlf_and_lf() {
        let t = "A:1\r\n 2\r\nB:x\n\ty\nC:z\r\n";
        assert_eq!(unfold(t), vec!["A:12", "B:xy", "C:z"]);
    }

    #[test]
    fn fold_respects_utf8_and_len() {
        let line = format!("SUMMARY:{}", "\u{e9}".repeat(100));
        let mut out = String::new();
        fold_line(&line, &mut out);
        for l in out.split("\r\n") {
            assert!(l.len() <= 75, "{}", l.len());
        }
        assert_eq!(unfold(&out)[0], line);
    }

    #[test]
    fn prop_params_and_quotes() {
        let p =
            parse_prop("DTSTART;TZID=\"Europe/Paris;x\";VALUE=DATE-TIME:20260101T100000").unwrap();
        assert_eq!(p.name, "DTSTART");
        assert_eq!(p.param("tzid").as_deref(), Some("Europe/Paris;x"));
        assert_eq!(p.value, "20260101T100000");
        assert_eq!(parse_prop(&prop_to_line(&p)).unwrap(), p);
        let q = parse_prop("ATTENDEE;CN=\"A: B\":mailto:a@b").unwrap();
        assert_eq!(q.value, "mailto:a@b");
        assert!(parse_prop("garbage").is_none());
    }

    #[test]
    fn escape_roundtrip() {
        let s = "a,b;c\\d\nline2";
        assert_eq!(escape_text(s), "a\\,b\\;c\\\\d\\nline2");
        assert_eq!(unescape_text(&escape_text(s)), s);
        assert_eq!(unescape_text("x\\Ny"), "x\ny");
    }

    #[test]
    fn rfc6868_and_quoting_round_trip() {
        let p =
            Prop::new("ATTENDEE", "mailto:a@b").with_param("CN", "Say \"hi\"\nthere ^ ok, then");
        let line = prop_to_line(&p);
        assert_eq!(
            line,
            "ATTENDEE;CN=\"Say ^'hi^'^nthere ^^ ok, then\":mailto:a@b"
        );
        let back = parse_prop(&line).unwrap();
        assert_eq!(back, p);
        assert_eq!(
            back.param("cn").as_deref(),
            Some("Say \"hi\"\nthere ^ ok, then")
        );
        assert_eq!(decode_param("\"a\",\"b\""), "\"a\",\"b\""); // lists keep their quotes
        let e = parse_prop("X-A;P=:v").unwrap();
        assert_eq!(e.param("P").as_deref(), Some(""));
        assert_eq!(parse_prop("X-EMPTY:").unwrap().value, "");
    }

    #[test]
    fn folding_edge_cases() {
        // multi-byte characters at the fold boundary, only 3-4 byte characters
        for ch in ["\u{e9}", "\u{20ac}", "\u{1F389}"] {
            let line = format!("SUMMARY:{}", ch.repeat(60));
            let mut out = String::new();
            fold_line(&line, &mut out);
            for l in out.split("\r\n") {
                assert!(l.len() <= 75);
            }
            assert_eq!(unfold(&out)[0], line);
        }
        // a split inside a character (bytes) is rejoined before decoding
        let mut b = b"X:a".to_vec();
        b.push(0xC3);
        b.extend_from_slice(b"\n ");
        b.push(0xA9);
        assert_eq!(unfold_bytes(&b), vec!["X:a\u{e9}"]);
        assert_eq!(
            unfold_bytes(b"\xEF\xBB\xBFA:1\r\n\r\nB:2"),
            vec!["A:1", "B:2"]
        );
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration("-PT15M").unwrap(), -900);
        assert_eq!(parse_duration("P1DT2H").unwrap(), 93600);
        assert_eq!(parse_duration("P2W").unwrap(), 1209600);
        assert_eq!(parse_duration("PT0S").unwrap(), 0);
        assert!(parse_duration("15M").is_err());
        assert!(parse_duration("P").is_err());
        assert!(parse_duration("PT5D").is_err());
        for s in [-900, 0, 93600, 86400, 3661, -86400] {
            assert_eq!(parse_duration(&format_duration(s)).unwrap(), s);
        }
        assert_eq!(format_duration(-900), "-PT15M");
        assert_eq!(format_duration(86400), "P1D");
    }

    #[test]
    fn component_tree() {
        let t = "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:a\nBEGIN:VALARM\nACTION:DISPLAY\nEND:VALARM\nEND:VEVENT\nEND:VCALENDAR\n";
        let c = parse_components(t).unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].children[0].children[0].name, "VALARM");
        assert!(parse_components("BEGIN:A\nEND:B\n").is_err());
        // unterminated is tolerated
        assert_eq!(
            parse_components("BEGIN:A\nX:1\n").unwrap()[0].props.len(),
            1
        );
    }
}
