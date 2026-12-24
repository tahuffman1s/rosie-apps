//! Minimal Markdown line classification for display styling.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Blank,
    Paragraph,
    /// `#`..`######`
    Heading(u8),
    /// `-`, `*`, `+` or `1.` items; `indent` counts leading columns.
    ListItem {
        ordered: bool,
        indent: usize,
    },
    Quote,
    /// The ``` or ~~~ delimiter line itself.
    CodeFence,
    /// A line inside a fenced block.
    CodeBlock,
}

fn fence_marker(line: &str) -> Option<char> {
    let t = line.trim_start();
    if t.starts_with("```") {
        Some('`')
    } else if t.starts_with("~~~") {
        Some('~')
    } else {
        None
    }
}

/// Classify one line. `in_fence` is the fence char currently open, if any; returns the
/// kind and the new fence state.
pub fn classify_line(line: &str, in_fence: Option<char>) -> (LineKind, Option<char>) {
    if let Some(open) = in_fence {
        if fence_marker(line) == Some(open) {
            return (LineKind::CodeFence, None);
        }
        return (LineKind::CodeBlock, in_fence);
    }
    if let Some(m) = fence_marker(line) {
        return (LineKind::CodeFence, Some(m));
    }
    let t = line.trim_start();
    if t.is_empty() {
        return (LineKind::Blank, None);
    }
    let indent = line
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum();
    let hashes = t.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && indent < 4 {
        let rest = &t[hashes..];
        if rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t') {
            return (LineKind::Heading(hashes as u8), None);
        }
    }
    if t.starts_with('>') {
        return (LineKind::Quote, None);
    }
    for b in ["- ", "* ", "+ "] {
        if t.starts_with(b) {
            return (
                LineKind::ListItem {
                    ordered: false,
                    indent,
                },
                None,
            );
        }
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits <= 9 {
        let rest = &t[digits..];
        if rest.starts_with(". ") || rest.starts_with(") ") {
            return (
                LineKind::ListItem {
                    ordered: true,
                    indent,
                },
                None,
            );
        }
    }
    (LineKind::Paragraph, None)
}

/// Classify every logical line of `text` (split on '\n').
pub fn classify_document(text: &str) -> Vec<LineKind> {
    let mut fence = None;
    text.split('\n')
        .map(|l| {
            let (k, f) = classify_line(l, fence);
            fence = f;
            k
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        let doc = "# T\n\n## Sub\ntext\n- a\n  * b\n1. x\n> q\n```rust\n# not heading\n```\n#nospace\n####### seven";
        let k = classify_document(doc);
        assert_eq!(k[0], LineKind::Heading(1));
        assert_eq!(k[1], LineKind::Blank);
        assert_eq!(k[2], LineKind::Heading(2));
        assert_eq!(k[3], LineKind::Paragraph);
        assert_eq!(
            k[4],
            LineKind::ListItem {
                ordered: false,
                indent: 0
            }
        );
        assert_eq!(
            k[5],
            LineKind::ListItem {
                ordered: false,
                indent: 2
            }
        );
        assert_eq!(
            k[6],
            LineKind::ListItem {
                ordered: true,
                indent: 0
            }
        );
        assert_eq!(k[7], LineKind::Quote);
        assert_eq!(k[8], LineKind::CodeFence);
        assert_eq!(k[9], LineKind::CodeBlock);
        assert_eq!(k[10], LineKind::CodeFence);
        assert_eq!(k[11], LineKind::Paragraph);
        assert_eq!(k[12], LineKind::Paragraph);
    }

    #[test]
    fn mismatched_fence_stays_open() {
        let k = classify_document("```\n~~~\n```\nafter");
        assert_eq!(
            k,
            vec![
                LineKind::CodeFence,
                LineKind::CodeBlock,
                LineKind::CodeFence,
                LineKind::Paragraph
            ]
        );
    }

    #[test]
    fn bare_hash_is_heading() {
        assert_eq!(classify_line("#", None).0, LineKind::Heading(1));
    }
}
