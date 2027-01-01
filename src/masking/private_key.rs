//! Private key blocks (PEM, and the PGP `PRIVATE KEY BLOCK` armor).
//!
//! A scanner rather than one regex, for the two cases a regex cannot handle: a
//! block cut before its END line, and an END line that belongs to another block.

use lazy_regex::regex;

/// Longest text before `-----BEGIN` still taken for the prefix of the line.
const PREFIX_MAX: usize = 256;

/// What [`scan`] found.
pub(crate) struct Scan {
    pub text: String,
    pub redacted: bool,
    /// Set when the text ends inside a block, so more of its key can follow.
    pub open: Option<OpenKey>,
}

/// A block whose END line has not been seen.
#[derive(Debug)]
pub(crate) struct OpenKey {
    label: String,
    prefix: String,
}

impl OpenKey {
    /// Whether `line` still belongs to the key.
    pub fn is_body(&self, line: &str) -> bool {
        is_key_line(without_end(line), &self.prefix)
    }

    /// Whether `line` is the END of this block.
    pub fn is_ended_by(&self, line: &str) -> bool {
        markers(line)
            .last()
            .is_some_and(|m| !m.begins && m.label == self.label)
    }
}

struct Marker<'a> {
    start: usize,
    end: usize,
    begins: bool,
    label: &'a str,
}

/// The BEGIN and END lines: any type words (digits allowed, none at all for
/// PKCS#8), and the PGP `PRIVATE KEY BLOCK` armor.
fn markers(text: &str) -> impl Iterator<Item = Marker<'_>> {
    regex!(r"-----(BEGIN|END) ([A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?)-----")
        .captures_iter(text)
        .filter_map(|c| {
            let (all, label) = (c.get(0)?, c.get(2)?);
            Some(Marker {
                start: all.start(),
                end: all.end(),
                begins: &c[1] == "BEGIN",
                label: label.as_str(),
            })
        })
}

/// Whether the last BEGIN or END in `line` leaves a block open. `None` without any.
pub(crate) fn leaves_open(line: &str) -> Option<bool> {
    markers(line).last().map(|m| m.begins)
}

/// Replace every private key block of `text` with `[PRIVATE_KEY]`.
///
/// A block ends at the END line with the label of its BEGIN line. Without one
/// before the next BEGIN or END line, or before the end of the text, the lines that
/// look like a key are replaced with `cut` and the rest stays.
pub(crate) fn scan(text: &str, cut: &str) -> Scan {
    let mut out = String::new();
    let mut open = None;
    let (mut copied, mut seen, mut line_start) = (0, 0, 0);
    let mut marks = markers(text).peekable();
    while let Some(m) = marks.next() {
        if let Some(newline) = text[seen..m.start].rfind('\n') {
            line_start = seen + newline + 1;
        }
        seen = m.end;
        if !m.begins {
            continue;
        }
        let next = marks.peek();
        if let Some(end) = next.filter(|n| !n.begins && n.label == m.label) {
            out.push_str(&text[copied..m.start]);
            out.push_str("[PRIVATE_KEY]");
            copied = end.end;
            continue;
        }
        let before = &text[line_start..m.start];
        let prefix = if before.len() > PREFIX_MAX {
            String::new()
        } else {
            shape(before)
        };
        let body = &text[m.end..next.map_or(text.len(), |n| n.start)];
        let (len, to_the_end) = key_length(body, &prefix, next.is_some());
        if len > 0 {
            out.push_str(&text[copied..m.start]);
            out.push_str(cut);
            copied = m.end + len;
        }
        if to_the_end && next.is_none() {
            open = Some(OpenKey {
                label: m.label.to_string(),
                prefix,
            });
        }
    }
    out.push_str(&text[copied..]);
    Scan {
        redacted: copied > 0,
        text: out,
        open,
    }
}

/// How much of `text`, which follows a BEGIN line, is the key, and whether nothing
/// else follows it. Lines can also be separated by a literal `\n`, as in JSON.
/// `marker_follows`: the last line is only what precedes the next BEGIN or END.
fn key_length(text: &str, prefix: &str, marker_follows: bool) -> (usize, bool) {
    let mut breaks = regex!(r"(?:\\+r)?\\+n|\r?\n").find_iter(text);
    let first = breaks.next();
    let line = &text[..first.map_or(text.len(), |b| b.start())];
    // A key on the same line, as in a variable that lost its line breaks.
    let mut len = regex!(r"^(?:[ \t]*[A-Za-z0-9+/]{16,}={0,2})+")
        .find(line)
        .map_or(0, |m| m.end());
    // Words, and not only what closes the line or ends a color
    if regex!(r"[A-Za-z]{2}").is_match(&line[len..]) {
        return (len, false);
    }
    let mut at = first;
    while let Some(line_break) = at {
        at = breaks.next();
        if at.is_none() && marker_follows {
            break;
        }
        let start = line_break.end();
        let line = without_end(&text[start..at.map_or(text.len(), |b| b.start())]);
        let escaped = line_break.as_str().starts_with('\\');
        let prefix = if escaped { "" } else { prefix };
        let blank_after_key = line.is_empty() && len > 0 && !escaped && at.is_some();
        let has_text = line.contains(|c: char| c.is_alphanumeric());
        if is_key_line(line, prefix) {
            len = start + line.len();
        } else if blank_after_key || (has_text && (len > 0 || !is_header(line, prefix))) {
            return (len, false);
        }
    }
    (len, true)
}

/// A line of base64 after the same prefix as the BEGIN line (none, a line number, a
/// timestamp, a diff sign), or as much of it as a full line has: 64 characters in
/// PEM, 70 in OpenSSH.
fn is_key_line(line: &str, prefix: &str) -> bool {
    let before = line.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || "+/=".contains(c));
    let base64 = line.len() - before.len();
    (base64 > 0 && shape(before) == prefix) || regex!(r"[A-Za-z0-9+/]{60}").is_match(line)
}

/// A header between BEGIN and the key, as in an encrypted PEM key or a PGP block.
fn is_header(line: &str, prefix: &str) -> bool {
    regex!(r"(?:Proc-Type|DEK-Info|Version|Comment|Charset|Hash|MessageID|Subject):")
        .find(line)
        .is_some_and(|m| shape(&line[..m.start()]) == prefix)
}

/// Without the spacing, and what closes the line in source code or JSON.
fn without_end(line: &str) -> &str {
    line.trim_end_matches(|c: char| c.is_whitespace() || "\"',".contains(c))
}

/// What the prefixes of neighbouring lines have in common: numbers and spacing
/// change, and `grep` writes `file-2-` around the match `file:1:`. A `+` is dropped
/// since it can also be the first character of the key.
fn shape(prefix: &str) -> String {
    let mut shape = String::new();
    for c in prefix.chars().filter(|c| !c.is_whitespace() && *c != '+') {
        match c {
            '-' => shape.push(':'),
            '0'..='9' if shape.ends_with('0') => {}
            '0'..='9' => shape.push('0'),
            c => shape.push(c),
        }
    }
    shape
}
