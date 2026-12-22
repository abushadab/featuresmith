//! Template syntax: conditionals, `{{config:}}` and `{{path:}}` values, blank-line tidying.

use std::sync::LazyLock;

use regex::Regex;

use crate::bail;
use crate::error::{Error, Result};
use crate::pyfmt;

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("built-in pattern")
}

static TAG: LazyLock<Regex> = LazyLock::new(|| pattern(r"\{\{(if:!?[a-z_]+|else|/if)\}\}"));
static VALUE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\{\{(config|path):([A-Za-z0-9_.:-]+)\}\}"));
static LEFTOVER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\{\{(?:shared|config|path|if|else|/if)\b[^}]*\}\}"));

/// The span to delete for a tag: the whole line when the tag is alone on it.
fn standalone_span(text: &str, start: usize, end: usize) -> (usize, usize) {
    let line_start = text[..start].rfind('\n').map_or(0, |at| at + 1);
    let line_end = text[end..].find('\n').map_or(text.len(), |at| end + at + 1);
    let before = &text[line_start..start];
    let after = text[end..line_end].trim_end_matches('\n');
    if pyfmt::strip(before).is_empty() && pyfmt::strip(after).is_empty() {
        (line_start, line_end)
    } else {
        (start, end)
    }
}

struct Frame {
    on: bool,
    condition: bool,
    in_else: bool,
    line: usize,
}

/// Evaluate `{{if:flag}} ... {{else}} ... {{/if}}` blocks. Nesting is allowed, `!flag` negates.
pub fn conditionals(text: &str, flags: &[(&str, bool)], place: &str) -> Result<String> {
    let mut out = String::with_capacity(text.len());
    let mut stack: Vec<Frame> = Vec::new();
    let mut cursor = 0;
    for found in TAG.captures_iter(text) {
        let whole = found.get(0).map_or(0..0, |m| m.range());
        let (mut start, end) = standalone_span(text, whole.start, whole.end);
        if start < cursor {
            start = whole.start; // two tags on one already consumed line
        }
        if stack.iter().all(|frame| frame.on) && start > cursor {
            out.push_str(&text[cursor..start]);
        }
        cursor = end;
        let tag = &found[1];
        if let Some(name) = tag.strip_prefix("if:") {
            let negate = name.starts_with('!');
            let name = name.trim_start_matches('!');
            let Some((_, value)) = flags.iter().find(|(flag, _)| *flag == name) else {
                let mut known: Vec<&str> = flags.iter().map(|(flag, _)| *flag).collect();
                known.sort_unstable();
                bail!(
                    "{place}: unknown flag `{name}` (known: {})",
                    known.join(", ")
                );
            };
            let value = *value != negate;
            stack.push(Frame {
                on: value,
                condition: value,
                in_else: false,
                line: text[..whole.start].matches('\n').count() + 1,
            });
        } else if tag == "else" {
            match stack.last_mut() {
                Some(frame) if !frame.in_else => {
                    frame.in_else = true;
                    frame.on = !frame.condition;
                }
                _ => bail!("{place}: `{{{{else}}}}` without a matching `{{{{if:...}}}}`"),
            }
        } else if stack.pop().is_none() {
            bail!("{place}: `{{{{/if}}}}` without a matching `{{{{if:...}}}}`");
        }
    }
    if let Some(frame) = stack.last() {
        bail!(
            "{place}: `{{{{if:...}}}}` opened on line {} is never closed",
            frame.line
        );
    }
    out.push_str(&text[cursor..]);
    Ok(out)
}

/// Replace `{{config:key}}` and `{{path:name}}` through `value(kind, name)`.
pub fn substitute(
    text: &str,
    place: &str,
    value: impl Fn(&str, &str) -> std::result::Result<String, String>,
) -> Result<String> {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for found in VALUE.captures_iter(text) {
        let whole = found.get(0).map_or(0..0, |m| m.range());
        let (kind, name) = (&found[1], &found[2]);
        let replacement = value(kind, name).map_err(|why| {
            Error::new(format!(
                "{place}: unknown or unset `{{{{{kind}:{name}}}}}` ({why})"
            ))
        })?;
        out.push_str(&text[cursor..whole.start]);
        out.push_str(&replacement);
        cursor = whole.end;
    }
    out.push_str(&text[cursor..]);
    Ok(out)
}

pub fn check_leftovers(text: &str, place: &str) -> Result<()> {
    if let Some(found) = LEFTOVER.find(text) {
        bail!(
            "{place}: unresolved or malformed placeholder `{}`",
            found.as_str()
        );
    }
    Ok(())
}

/// Collapse runs of blank lines to one, except inside fenced code blocks.
pub fn tidy_blank_lines(text: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut in_fence = false;
    let mut blank = false;
    for line in text.split('\n') {
        let start = line.trim_start_matches(pyfmt::is_space);
        if start.starts_with("```") || start.starts_with("~~~") {
            in_fence = !in_fence;
        }
        if !in_fence && pyfmt::strip(line).is_empty() {
            if blank {
                continue;
            }
            blank = true;
        } else {
            blank = false;
        }
        out.push(line);
    }
    out.join("\n")
}
