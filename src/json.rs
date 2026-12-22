//! JSON written by other programs. A lone surrogate escape such as `\ud83d` (half of a character, as
//! left by cutting text) is valid to Python and Claude Code, and an error to `serde_json`.

use serde_json::Value;

/// Surrounds the four digits of a kept surrogate; a private-use character nobody writes.
const MARK: char = '\u{f8ff}';
const TAG: &str = "fs-surrogate:";

fn hex(text: &[u8]) -> Option<u32> {
    let digits = std::str::from_utf8(text.get(..4)?).ok()?;
    u32::from_str_radix(digits, 16).ok()
}

/// Replace each lone surrogate escape with `with(its four digits)`.
fn replace_lone(text: &str, with: impl Fn(&str) -> String) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let (mut copied, mut at) = (0, 0);
    while at < bytes.len() {
        if bytes[at] != b'\\' {
            at += 1;
            continue;
        }
        if bytes.get(at + 1) != Some(&b'u') {
            at += 2; // `\\` and friends: the next byte is not an escape of its own
            continue;
        }
        let code = hex(&bytes[at + 2..]);
        let pair = |code: u32| {
            (0xd800..0xdc00).contains(&code)
                && bytes.get(at + 6..at + 8) == Some(b"\\u")
                && hex(&bytes[at + 8..]).is_some_and(|low| (0xdc00..0xe000).contains(&low))
        };
        match code {
            Some(code) if pair(code) => at += 12,
            Some(0xd800..0xe000) => {
                out.push_str(&text[copied..at]);
                out.push_str(&with(&text[at + 2..at + 6]));
                at += 6;
                copied = at;
            }
            _ => at += 2,
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// Parse, reading a lone surrogate as U+FFFD. For text that is only read.
pub fn parse(text: &str) -> serde_json::Result<Value> {
    serde_json::from_str(text)
        .or_else(|_| serde_json::from_str(&replace_lone(text, |_| "\\ufffd".to_string())))
}

/// Parse so that [`restore`] can write the lone surrogates back as they were.
pub fn parse_keeping(text: &str) -> serde_json::Result<Value> {
    serde_json::from_str(&replace_lone(text, |digits| {
        format!("{MARK}{TAG}{digits}{MARK}")
    }))
}

/// Turn what `parse_keeping` read, now serialised again, back into the original escapes.
pub fn restore(written: &str) -> String {
    let start = format!("{MARK}{TAG}");
    let mut parts = written.split(&start);
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        match part.split_once(MARK) {
            Some((digits, rest)) => {
                out.push_str("\\u");
                out.push_str(digits);
                out.push_str(rest);
            }
            None => {
                out.push_str(&start);
                out.push_str(part);
            }
        }
    }
    out
}
