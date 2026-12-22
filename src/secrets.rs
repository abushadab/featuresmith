//! Reject text that looks like a raw secret before it is written to workflow files.

use std::sync::LazyLock;

use regex::Regex;

use crate::bail;
use crate::error::Result;

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("built-in pattern")
}

static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{8,}",
        r"\bsk-[A-Za-z0-9_-]{12,}",
        r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}",
        r"\bgithub_pat_[A-Za-z0-9_]{20,}",
        r"\bglpat-[A-Za-z0-9_-]{16,}",
        r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
        r"\bAKIA[0-9A-Z]{16}\b",
        r"\bAIza[0-9A-Za-z_-]{30,}",
        r"\b[sr]k_(?:live|test)_[A-Za-z0-9]{16,}",
        r"\beyJ[A-Za-z0-9_-]{12,}",
        r"(?i)[a-z][a-z0-9+.-]*://[^/\s:@]+:[^/\s@]+@",
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----",
    ]
    .iter()
    .map(|source| pattern(source))
    .collect()
});

// An assignment counts unless its value is one of these stand-ins.
static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)\b(?:password|passwd|token|secret|dsn|database_url|connection_string|api[_-]?key)\s*=\s*",
    )
});
static QUOTED: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r#"(?i)["'](?:password|passwd|token|secret|owner_password)["']\s*:\s*["']"#)
});
static VALUE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\S"));
static QUOTED_VALUE: LazyLock<Regex> = LazyLock::new(|| pattern(r#"^[^"']+["']"#));
static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)^(?:<redacted>|redacted|\*\*\*|<secret>|<token>|<password>)"));

pub fn contains_secret(text: &str) -> bool {
    let real = |key: &Regex, value: &Regex| {
        key.find_iter(text).any(|found| {
            let rest = &text[found.end()..];
            !PLACEHOLDER.is_match(rest) && value.is_match(rest)
        })
    };
    PATTERNS.iter().any(|p| p.is_match(text))
        || real(&ASSIGNMENT, &VALUE)
        || real(&QUOTED, &QUOTED_VALUE)
}

/// `subject` names what is being written, for example `Build workitem files`.
pub fn guard(text: &str, field: &str, subject: &str) -> Result<()> {
    if contains_secret(text) {
        bail!("{field} appears to contain a raw secret; redact it before writing {subject}");
    }
    Ok(())
}
