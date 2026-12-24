//! A forgiving tokenizer for XML and HTML: tags, text, CDATA. Catalogs in the wild are often not
//! well-formed and web pages never are, so nothing here fails: bad markup becomes text.
//!
//! Tag and attribute names are lowercased (ASCII); a namespace prefix stays (`content:encoded`).

/// One piece of markup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    /// `<name a="b">`; `empty` for `<name/>`.
    Open {
        name: String,
        attrs: Vec<(String, String)>,
        empty: bool,
    },
    /// `</name>`
    Close { name: String },
    /// Character data with entities decoded.
    Text(String),
    /// The inside of `<![CDATA[ ]]>`, as written.
    CData(String),
}

/// Iterator over the tokens of a document.
pub struct Tokens<'a> {
    s: &'a str,
    pos: usize,
    html: bool,
}

/// Tokenize as XML (catalogs, OpenSearch descriptions).
pub fn xml(s: &str) -> Tokens<'_> {
    Tokens {
        s,
        pos: 0,
        html: false,
    }
}

/// Tokenize as HTML: the contents of `<script>` and `<style>` are dropped.
pub fn html(s: &str) -> Tokens<'_> {
    Tokens {
        s,
        pos: 0,
        html: true,
    }
}

fn is_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn is_name_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':') || b >= 0x80
}

/// Byte offset of `needle` in `hay` at or after `from`, ASCII case-insensitive.
fn find_ci(hay: &str, from: usize, needle: &str) -> Option<usize> {
    let (h, n) = (hay.as_bytes(), needle.as_bytes());
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    (from..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n))
}

impl<'a> Tokens<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.pos..]
    }

    /// Parse the tag starting at `self.pos` (which is at '<'). None if it is not a tag.
    fn tag(&mut self) -> Option<Token> {
        let b = self.s.as_bytes();
        let mut i = self.pos + 1;
        let close = b.get(i) == Some(&b'/');
        if close {
            i += 1;
        }
        if !b.get(i).copied().is_some_and(is_name_start) {
            return None;
        }
        let start = i;
        while i < b.len() && is_name_char(b[i]) {
            i += 1;
        }
        let name = self.s[start..i].to_ascii_lowercase();
        let mut attrs = Vec::new();
        let mut empty = false;
        loop {
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            match b.get(i) {
                None => {
                    // Unterminated tag at the end of the document: take what there is.
                    break;
                }
                Some(b'>') => {
                    i += 1;
                    break;
                }
                Some(b'/') => {
                    empty = true;
                    i += 1;
                    continue;
                }
                Some(_) => {}
            }
            // An attribute name: everything up to whitespace, '=', '/' or '>'.
            let a0 = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/')
            {
                i += 1;
            }
            if i == a0 {
                i += 1; // a stray '=': skip it
                continue;
            }
            let an = self.s[a0..i].to_ascii_lowercase();
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let mut val = String::new();
            if b.get(i) == Some(&b'=') {
                i += 1;
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                match b.get(i) {
                    Some(&q) if q == b'"' || q == b'\'' => {
                        i += 1;
                        let v0 = i;
                        while i < b.len() && b[i] != q {
                            i += 1;
                        }
                        val = decode_entities(&self.s[v0..i]);
                        i = (i + 1).min(b.len());
                    }
                    _ => {
                        let v0 = i;
                        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                            i += 1;
                        }
                        val = decode_entities(&self.s[v0..i]);
                    }
                }
            }
            empty = false;
            attrs.push((an, val));
        }
        self.pos = i;
        if close {
            return Some(Token::Close { name });
        }
        if self.html && (name == "script" || name == "style") && !empty {
            // Raw text: skip to the matching close tag.
            let end = format!("</{name}");
            match find_ci(self.s, self.pos, &end) {
                Some(e) => {
                    self.pos = self.s[e..].find('>').map_or(self.s.len(), |g| e + g + 1);
                }
                None => self.pos = self.s.len(),
            }
            return Some(Token::Open {
                name,
                attrs,
                empty: true,
            });
        }
        Some(Token::Open { name, attrs, empty })
    }
}

impl Iterator for Tokens<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Token> {
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return None;
            }
            if !rest.starts_with('<') {
                let end = rest.find('<').unwrap_or(rest.len());
                self.pos += end;
                return Some(Token::Text(decode_entities(&rest[..end])));
            }
            if let Some(body) = rest.strip_prefix("<![CDATA[") {
                let end = body.find("]]>");
                let text = &body[..end.unwrap_or(body.len())];
                self.pos += 9 + text.len() + if end.is_some() { 3 } else { 0 };
                return Some(Token::CData(text.to_string()));
            }
            if let Some(comment) = rest.strip_prefix("<!--") {
                self.pos += comment.find("-->").map_or(rest.len(), |e| e + 7);
                continue;
            }
            if rest.starts_with("<?") {
                self.pos += rest.find("?>").map_or(rest.len(), |e| e + 2);
                continue;
            }
            if rest.starts_with("<!") {
                // DOCTYPE and friends (an internal subset in [ ] may hold '>').
                let b = rest.as_bytes();
                let (mut i, mut depth) = (2, 0i32);
                while i < b.len() {
                    match b[i] {
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        b'>' if depth <= 0 => break,
                        _ => {}
                    }
                    i += 1;
                }
                self.pos += (i + 1).min(rest.len());
                continue;
            }
            if let Some(t) = self.tag() {
                return Some(t);
            }
            // A lone '<': text up to the next one.
            let end = rest[1..].find('<').map_or(rest.len(), |e| e + 1);
            self.pos += end;
            return Some(Token::Text(decode_entities(&rest[..end])));
        }
    }
}

/// The value of attribute `name` (lowercase) in a tag's attributes.
pub fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

/// Named character references beyond the five of XML: Latin-1, punctuation and common symbols.
const ENTITIES: &[(&str, char)] = &[
    ("nbsp", '\u{a0}'),
    ("iexcl", '¡'),
    ("cent", '¢'),
    ("pound", '£'),
    ("curren", '¤'),
    ("yen", '¥'),
    ("brvbar", '¦'),
    ("sect", '§'),
    ("uml", '¨'),
    ("copy", '©'),
    ("ordf", 'ª'),
    ("laquo", '«'),
    ("not", '¬'),
    ("shy", '\u{ad}'),
    ("reg", '®'),
    ("macr", '¯'),
    ("deg", '°'),
    ("plusmn", '±'),
    ("sup2", '²'),
    ("sup3", '³'),
    ("acute", '´'),
    ("micro", 'µ'),
    ("para", '¶'),
    ("middot", '·'),
    ("cedil", '¸'),
    ("sup1", '¹'),
    ("ordm", 'º'),
    ("raquo", '»'),
    ("frac14", '¼'),
    ("frac12", '½'),
    ("frac34", '¾'),
    ("iquest", '¿'),
    ("Agrave", 'À'),
    ("Aacute", 'Á'),
    ("Acirc", 'Â'),
    ("Atilde", 'Ã'),
    ("Auml", 'Ä'),
    ("Aring", 'Å'),
    ("AElig", 'Æ'),
    ("Ccedil", 'Ç'),
    ("Egrave", 'È'),
    ("Eacute", 'É'),
    ("Ecirc", 'Ê'),
    ("Euml", 'Ë'),
    ("Igrave", 'Ì'),
    ("Iacute", 'Í'),
    ("Icirc", 'Î'),
    ("Iuml", 'Ï'),
    ("ETH", 'Ð'),
    ("Ntilde", 'Ñ'),
    ("Ograve", 'Ò'),
    ("Oacute", 'Ó'),
    ("Ocirc", 'Ô'),
    ("Otilde", 'Õ'),
    ("Ouml", 'Ö'),
    ("times", '×'),
    ("Oslash", 'Ø'),
    ("Ugrave", 'Ù'),
    ("Uacute", 'Ú'),
    ("Ucirc", 'Û'),
    ("Uuml", 'Ü'),
    ("Yacute", 'Ý'),
    ("THORN", 'Þ'),
    ("szlig", 'ß'),
    ("agrave", 'à'),
    ("aacute", 'á'),
    ("acirc", 'â'),
    ("atilde", 'ã'),
    ("auml", 'ä'),
    ("aring", 'å'),
    ("aelig", 'æ'),
    ("ccedil", 'ç'),
    ("egrave", 'è'),
    ("eacute", 'é'),
    ("ecirc", 'ê'),
    ("euml", 'ë'),
    ("igrave", 'ì'),
    ("iacute", 'í'),
    ("icirc", 'î'),
    ("iuml", 'ï'),
    ("eth", 'ð'),
    ("ntilde", 'ñ'),
    ("ograve", 'ò'),
    ("oacute", 'ó'),
    ("ocirc", 'ô'),
    ("otilde", 'õ'),
    ("ouml", 'ö'),
    ("divide", '÷'),
    ("oslash", 'ø'),
    ("ugrave", 'ù'),
    ("uacute", 'ú'),
    ("ucirc", 'û'),
    ("uuml", 'ü'),
    ("yacute", 'ý'),
    ("thorn", 'þ'),
    ("yuml", 'ÿ'),
    ("OElig", 'Œ'),
    ("oelig", 'œ'),
    ("Scaron", 'Š'),
    ("scaron", 'š'),
    ("Yuml", 'Ÿ'),
    ("fnof", 'ƒ'),
    ("circ", 'ˆ'),
    ("tilde", '˜'),
    ("ensp", '\u{2002}'),
    ("emsp", '\u{2003}'),
    ("thinsp", '\u{2009}'),
    ("zwnj", '\u{200c}'),
    ("zwj", '\u{200d}'),
    ("ndash", '–'),
    ("mdash", '—'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("sbquo", '‚'),
    ("ldquo", '“'),
    ("rdquo", '”'),
    ("bdquo", '„'),
    ("dagger", '†'),
    ("Dagger", '‡'),
    ("bull", '•'),
    ("hellip", '…'),
    ("permil", '‰'),
    ("prime", '′'),
    ("Prime", '″'),
    ("lsaquo", '‹'),
    ("rsaquo", '›'),
    ("oline", '‾'),
    ("frasl", '⁄'),
    ("euro", '€'),
    ("trade", '™'),
    ("larr", '←'),
    ("uarr", '↑'),
    ("rarr", '→'),
    ("darr", '↓'),
    ("harr", '↔'),
    ("rArr", '⇒'),
    ("minus", '−'),
    ("lowast", '∗'),
    ("radic", '√'),
    ("infin", '∞'),
    ("asymp", '≈'),
    ("ne", '≠'),
    ("equiv", '≡'),
    ("le", '≤'),
    ("ge", '≥'),
    ("alpha", 'α'),
    ("beta", 'β'),
    ("gamma", 'γ'),
    ("delta", 'δ'),
    ("epsilon", 'ε'),
    ("lambda", 'λ'),
    ("mu", 'μ'),
    ("pi", 'π'),
    ("sigma", 'σ'),
    ("tau", 'τ'),
    ("phi", 'φ'),
    ("omega", 'ω'),
    ("Delta", 'Δ'),
    ("Sigma", 'Σ'),
    ("Omega", 'Ω'),
    ("hearts", '♥'),
    ("check", '✓'),
];

/// Decode `&amp;`, `&#38;`, `&#x26;` and the named references of [`ENTITIES`]. Anything else
/// (an unknown name, a bare `&`) is kept as written.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let semi = rest.as_bytes().iter().take(12).position(|&b| b == b';');
        let decoded = semi.and_then(|e| {
            let name = &rest[1..e];
            let c = if let Some(num) = name.strip_prefix('#') {
                let v = match num.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok()?,
                    None => num.parse().ok()?,
                };
                // Windows-1252 code points written as C1 numeric references.
                let v = match v {
                    0x80..=0x9f => crate::text::cp1252(v as u8) as u32,
                    0 => 0xfffd,
                    v => v,
                };
                char::from_u32(v)?
            } else {
                match name {
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" => '\'',
                    _ => ENTITIES.iter().find(|(n, _)| *n == name)?.1,
                }
            };
            Some((c, e + 1))
        });
        match decoded {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Escape text for HTML or XML content and attribute values.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// An element of a parsed XML document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Child>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Child {
    Node(Node),
    Text(String),
}

impl Node {
    pub fn attr(&self, name: &str) -> Option<&str> {
        attr(&self.attrs, name)
    }

    /// Child elements.
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().filter_map(|c| match c {
            Child::Node(n) => Some(n),
            Child::Text(_) => None,
        })
    }

    /// The first child element called `name`.
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.nodes().find(|n| n.name == name)
    }

    /// All child elements called `name`.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.nodes().filter(move |n| n.name == name)
    }

    /// The text inside this element and its descendants, trimmed.
    pub fn text(&self) -> String {
        let mut s = String::new();
        self.push_text(&mut s);
        s.trim().to_string()
    }

    fn push_text(&self, out: &mut String) {
        for c in &self.children {
            match c {
                Child::Text(t) => out.push_str(t),
                Child::Node(n) => n.push_text(out),
            }
        }
    }

    /// The trimmed text of the first child called `name`; None when absent or empty.
    pub fn child_text(&self, name: &str) -> Option<String> {
        self.all(name).map(Node::text).find(|t| !t.is_empty())
    }

    /// The children written back as markup (for XHTML content inside a feed).
    pub fn inner_markup(&self) -> String {
        let mut s = String::new();
        for c in &self.children {
            write_child(c, &mut s);
        }
        s
    }
}

fn write_child(c: &Child, out: &mut String) {
    match c {
        Child::Text(t) => out.push_str(&escape(t)),
        Child::Node(n) => {
            // Drop a namespace prefix: `<xhtml:p>` is `<p>` to an HTML reader.
            let name = n.name.rsplit(':').next().unwrap_or(&n.name);
            out.push('<');
            out.push_str(name);
            for (k, v) in &n.attrs {
                if k.starts_with("xmlns") {
                    continue;
                }
                out.push(' ');
                out.push_str(k);
                out.push_str("=\"");
                out.push_str(&escape(v));
                out.push('"');
            }
            out.push('>');
            for c in &n.children {
                write_child(c, out);
            }
            out.push_str("</");
            out.push_str(name);
            out.push('>');
        }
    }
}

/// Deepest nesting kept; deeper elements are flattened into their ancestor.
const MAX_DEPTH: usize = 64;

/// Parse an XML document into a tree. Returns the root element, or None when there is none.
/// A close tag that matches no open element is ignored; elements left open are closed at the end.
pub fn parse_xml(s: &str) -> Option<Node> {
    let mut stack: Vec<Node> = vec![Node::default()];
    for t in xml(s) {
        match t {
            Token::Open { name, attrs, empty } => {
                let n = Node {
                    name,
                    attrs,
                    children: Vec::new(),
                };
                if empty || stack.len() > MAX_DEPTH {
                    if let Some(top) = stack.last_mut() {
                        top.children.push(Child::Node(n));
                    }
                } else {
                    stack.push(n);
                }
            }
            Token::Close { name } => {
                if let Some(at) = stack
                    .iter()
                    .rposition(|n| n.name == name)
                    .filter(|&at| at > 0)
                {
                    while stack.len() > at {
                        let done = stack.pop()?;
                        stack.last_mut()?.children.push(Child::Node(done));
                    }
                }
            }
            Token::Text(t) | Token::CData(t) => {
                if let Some(top) = stack.last_mut() {
                    top.children.push(Child::Text(t));
                }
            }
        }
    }
    while stack.len() > 1 {
        let done = stack.pop()?;
        stack.last_mut()?.children.push(Child::Node(done));
    }
    let doc = stack.pop()?;
    doc.children.into_iter().find_map(|c| match c {
        Child::Node(n) => Some(n),
        Child::Text(_) => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(name: &str, attrs: &[(&str, &str)], empty: bool) -> Token {
        Token::Open {
            name: name.into(),
            attrs: attrs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            empty,
        }
    }

    #[test]
    fn tags_attributes_and_text() {
        let t: Vec<Token> =
            xml("<a href='x&amp;y' B=\"1\" c=d e>Hi &lt;there&gt;</a><br/>").collect();
        assert_eq!(
            t,
            vec![
                open(
                    "a",
                    &[("href", "x&y"), ("b", "1"), ("c", "d"), ("e", "")],
                    false
                ),
                Token::Text("Hi <there>".into()),
                Token::Close { name: "a".into() },
                open("br", &[], true),
            ]
        );
    }

    #[test]
    fn cdata_comments_and_declarations_are_handled() {
        let t: Vec<Token> = xml("<?xml version=\"1.0\"?><!DOCTYPE x [ <!ENTITY a \"b>\"> ]><!-- no --><t><![CDATA[<b>&amp;</b>]]></t>").collect();
        assert_eq!(
            t,
            vec![
                open("t", &[], false),
                Token::CData("<b>&amp;</b>".into()),
                Token::Close { name: "t".into() }
            ]
        );
    }

    #[test]
    fn html_drops_script_and_style_bodies() {
        let t: Vec<Token> =
            html("<p>a</p><script>if (a < b) { x = '</p>'; }</SCRIPT><style>p > a {}</style>b")
                .collect();
        let texts: Vec<&Token> = t.iter().filter(|t| matches!(t, Token::Text(_))).collect();
        assert_eq!(
            texts,
            vec![&Token::Text("a".into()), &Token::Text("b".into())]
        );
    }

    #[test]
    fn broken_markup_becomes_text() {
        let t: Vec<Token> = xml("1 < 2 & 3 <").collect();
        let s: String = t
            .iter()
            .map(|t| {
                if let Token::Text(s) = t {
                    s.as_str()
                } else {
                    ""
                }
            })
            .collect();
        assert_eq!(s, "1 < 2 & 3 <");
        // An unterminated tag and unterminated CDATA do not loop or panic.
        assert_eq!(xml("<a href=\"x").count(), 1);
        assert_eq!(
            xml("<![CDATA[abc").collect::<Vec<_>>(),
            vec![Token::CData("abc".into())]
        );
        assert_eq!(xml("<!-- never closed").count(), 0);
    }

    #[test]
    fn entities() {
        assert_eq!(
            decode_entities("a &amp; b &#8212; c &#x2014; d &mdash; e &nbsp;f"),
            "a & b — c — d — e \u{a0}f"
        );
        assert_eq!(
            decode_entities("&unknown; &#xZZ; & &"),
            "&unknown; &#xZZ; & &"
        );
        assert_eq!(decode_entities("&#146;&#0;"), "\u{2019}\u{fffd}");
        assert_eq!(
            escape("<a href=\"x\">&</a>"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&lt;/a&gt;"
        );
    }

    #[test]
    fn tree_tolerates_bad_nesting() {
        let root = parse_xml("<r><a>1<b>2</a><c>3</c></x></r>").unwrap();
        assert_eq!(root.name, "r");
        assert_eq!(root.child("a").unwrap().text(), "12");
        assert_eq!(root.child_text("c").as_deref(), Some("3"));
        assert_eq!(
            parse_xml("<r><a>open"),
            Some(parse_xml("<r><a>open</a></r>").unwrap())
        );
        assert!(parse_xml("just text").is_none());
    }

    #[test]
    fn inner_markup_round_trips_xhtml() {
        let root = parse_xml("<content><div xmlns=\"http://www.w3.org/1999/xhtml\"><xhtml:p class=\"a\">x &amp; y</xhtml:p></div></content>").unwrap();
        assert_eq!(
            root.inner_markup(),
            "<div><p class=\"a\">x &amp; y</p></div>"
        );
    }

    #[test]
    fn deep_nesting_is_bounded() {
        let s = "<a>".repeat(5000);
        assert!(parse_xml(&s).is_some());
    }
}
