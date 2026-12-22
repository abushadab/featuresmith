//! YAML read as the first version read it (PyYAML's `safe_load`, YAML 1.1), and safe quoting for writing.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use saphyr_parser::{Event, Parser, ScalarStyle, Tag};

use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    List(Vec<Value>),
    Map(Vec<(Value, Value)>),
    /// A type the program has no use for: a date or a timestamp.
    Other(&'static str),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_map(&self) -> Option<&[(Value, Value)]> {
        match self {
            Value::Map(pairs) => Some(pairs),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_map()?
            .iter()
            .find(|(k, _)| k.as_str() == Some(key))
            .map(|(_, v)| v)
    }
}

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("built-in pattern")
}

static INT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^(?:[-+]?0b[0-1_]+|[-+]?0[0-7_]+|[-+]?(?:0|[1-9][0-9_]*)|[-+]?0x[0-9a-fA-F_]+|[-+]?[1-9][0-9_]*(?::[0-5]?[0-9])+)$",
    )
});
static FLOAT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^(?:[-+]?(?:[0-9][0-9_]*)\.[0-9_]*(?:[eE][-+][0-9]+)?|\.[0-9][0-9_]*(?:[eE][-+][0-9]+)?|[-+]?[0-9][0-9_]*(?::[0-5]?[0-9])+\.[0-9_]*|[-+]?\.(?:inf|Inf|INF)|\.(?:nan|NaN|NAN))$",
    )
});
static TIMESTAMP: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^(?:\d{4}-\d\d-\d\d|\d{4}-\d\d?-\d\d?(?:[Tt]|[ \t]+)\d\d?:\d\d:\d\d(?:\.\d*)?(?:[ \t]*(?:Z|[-+]\d\d?(?::\d\d)?))?)$",
    )
});
static SURROGATES: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\\u([dD][89abAB][0-9a-fA-F]{2})\\u([dD][c-fC-F][0-9a-fA-F]{2})"));

fn parse_int(text: &str) -> Option<i64> {
    let digits = text.replace('_', "");
    let (sign, digits) = match digits.as_bytes().first() {
        Some(b'-') => (-1, &digits[1..]),
        Some(b'+') => (1, &digits[1..]),
        _ => (1, &digits[..]),
    };
    let value = if let Some(binary) = digits.strip_prefix("0b") {
        i64::from_str_radix(binary, 2).ok()?
    } else if let Some(hex) = digits.strip_prefix("0x") {
        i64::from_str_radix(hex, 16).ok()?
    } else if digits.len() > 1 && digits.starts_with('0') && !digits.contains(':') {
        i64::from_str_radix(&digits[1..], 8).ok()?
    } else {
        let mut total: i64 = 0;
        for part in digits.split(':') {
            total = total.checked_mul(60)?.checked_add(part.parse().ok()?)?;
        }
        total
    };
    Some(sign * value)
}

fn parse_float(text: &str) -> Option<f64> {
    let digits = text.replace('_', "").to_ascii_lowercase();
    let (sign, digits) = match digits.as_bytes().first() {
        Some(b'-') => (-1.0, &digits[1..]),
        Some(b'+') => (1.0, &digits[1..]),
        _ => (1.0, &digits[..]),
    };
    let value = match digits {
        ".inf" => f64::INFINITY,
        ".nan" => f64::NAN,
        _ => {
            let mut total = 0.0;
            for part in digits.split(':') {
                total = total * 60.0 + part.parse::<f64>().ok()?;
            }
            total
        }
    };
    Some(sign * value)
}

/// What an unquoted, untagged scalar means.
fn resolve_plain(text: &str) -> Result<Value> {
    Ok(match text {
        "" | "~" | "null" | "Null" | "NULL" => Value::Null,
        "yes" | "Yes" | "YES" | "true" | "True" | "TRUE" | "on" | "On" | "ON" => Value::Bool(true),
        "no" | "No" | "NO" | "false" | "False" | "FALSE" | "off" | "Off" | "OFF" => {
            Value::Bool(false)
        }
        "=" => {
            return Err(Error::new(
                "could not determine a constructor for the value '='",
            ));
        }
        _ if INT.is_match(text) => match parse_int(text) {
            Some(value) => Value::Int(value),
            None => Value::Other("int"),
        },
        _ if FLOAT.is_match(text) => match parse_float(text) {
            Some(value) => Value::Float(value),
            None => Value::Other("float"),
        },
        _ if TIMESTAMP.is_match(text) => {
            Value::Other(if text.len() > 10 { "datetime" } else { "date" })
        }
        _ => Value::String(text.to_string()),
    })
}

fn scalar(text: &str, style: ScalarStyle, tag: Option<&Tag>) -> Result<Value> {
    let Some(tag) = tag else {
        return if style == ScalarStyle::Plain {
            resolve_plain(text)
        } else {
            Ok(Value::String(text.to_string()))
        };
    };
    let bad = || {
        Error::new(format!(
            "invalid value for the tag {}{}",
            tag.handle, tag.suffix
        ))
    };
    if !tag.is_yaml_core_schema() {
        if tag.handle.is_empty() && tag.suffix == "!" {
            return Ok(Value::String(text.to_string()));
        }
        return Err(bad());
    }
    match tag.suffix.as_str() {
        "str" => Ok(Value::String(text.to_string())),
        "int" => parse_int(text).map(Value::Int).ok_or_else(bad),
        "float" => parse_float(text).map(Value::Float).ok_or_else(bad),
        "null" => Ok(Value::Null),
        "bool" => resolve_plain(text)
            .ok()
            .filter(|v| v.as_bool().is_some())
            .ok_or_else(bad),
        _ => Err(bad()),
    }
}

/// Python's `==` for keys: `1`, `1.0` and `true` are the same key.
fn same_key(a: &Value, b: &Value) -> bool {
    let number = |v: &Value| match v {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Int(n) => Some(*n as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    };
    match (number(a), number(b)) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

/// Dictionary insert: a repeated key keeps its first position and takes the last value.
fn insert(pairs: &mut Vec<(Value, Value)>, key: Value, value: Value) {
    match pairs.iter_mut().find(|(k, _)| same_key(k, &key)) {
        Some(slot) => slot.1 = value,
        None => pairs.push((key, value)),
    }
}

enum Open {
    List(Vec<Value>, usize),
    Map {
        items: Vec<(Value, bool)>,
        anchor: usize,
    },
}

fn build_map(items: Vec<(Value, bool)>) -> Result<Value> {
    let mut own = Vec::new();
    let mut merged: Vec<(Value, Value)> = Vec::new();
    let mut iter = items.into_iter();
    while let (Some((key, is_merge)), Some((value, _))) = (iter.next(), iter.next()) {
        if is_merge {
            let sources = match value {
                Value::List(list) => list.into_iter().rev().collect(),
                other => vec![other],
            };
            for source in sources {
                let Value::Map(pairs) = source else {
                    return Err(Error::new("expected a mapping for merging"));
                };
                for (k, v) in pairs {
                    insert(&mut merged, k, v);
                }
            }
        } else if matches!(key, Value::List(_) | Value::Map(_)) {
            return Err(Error::new("found unhashable key"));
        } else {
            own.push((key, value));
        }
    }
    for (key, value) in own {
        insert(&mut merged, key, value);
    }
    Ok(Value::Map(merged))
}

fn tab_error() -> Error {
    Error::new("found character '\\t' that cannot start any token")
}

/// PyYAML takes no tab between tokens or as indentation.
fn tab_before(chars: &[char], at: usize) -> bool {
    chars[..at.min(chars.len())]
        .iter()
        .rev()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .any(|c| *c == '\t')
}

/// A block scalar that the input ends in has no line break of its own.
fn trim_at_end_of_input(value: &mut Value, chars: &[char]) {
    let Value::String(text) = value else {
        return;
    };
    if chars.last() == Some(&'\n') || !text.ends_with('\n') {
        return;
    }
    let last: Vec<char> = text
        .split_whitespace()
        .last()
        .unwrap_or_default()
        .chars()
        .collect();
    if !last.is_empty() && chars.ends_with(&last) {
        text.pop();
    }
}

fn parse(text: &str) -> Result<Value> {
    let mut stack: Vec<Open> = Vec::new();
    let mut anchors: HashMap<usize, Value> = HashMap::new();
    let mut documents = 0;
    let mut root = Value::Null;
    let chars: Vec<char> = text.chars().collect();
    for event in Parser::new_from_str(text) {
        let (event, span) = event.map_err(|e| Error::new(e.to_string()))?;
        if matches!(
            event,
            Event::Scalar(..) | Event::SequenceStart(..) | Event::MappingStart(..)
        ) && tab_before(&chars, span.start.index())
        {
            return Err(tab_error());
        }
        let (value, anchor, is_merge) = match event {
            Event::DocumentStart(_) => {
                documents += 1;
                if documents > 1 {
                    return Err(Error::new("expected a single document in the stream"));
                }
                continue;
            }
            Event::SequenceStart(anchor, _) => {
                stack.push(Open::List(Vec::new(), anchor));
                continue;
            }
            Event::MappingStart(anchor, _) => {
                stack.push(Open::Map {
                    items: Vec::new(),
                    anchor,
                });
                continue;
            }
            Event::SequenceEnd => match stack.pop() {
                Some(Open::List(items, anchor)) => (Value::List(items), anchor, false),
                _ => return Err(Error::new("unbalanced sequence")),
            },
            Event::MappingEnd => match stack.pop() {
                Some(Open::Map { items, anchor }) => (build_map(items)?, anchor, false),
                _ => return Err(Error::new("unbalanced mapping")),
            },
            Event::Alias(anchor) => {
                let value = anchors
                    .get(&anchor)
                    .ok_or_else(|| Error::new("found undefined alias"))?;
                (value.clone(), 0, false)
            }
            Event::Scalar(text, style, anchor, tag) => {
                let is_merge = style == ScalarStyle::Plain && tag.is_none() && text == "<<";
                let in_key_place = matches!(
                    stack.last(),
                    Some(Open::Map { items, .. }) if items.len() % 2 == 0
                );
                if is_merge && !in_key_place {
                    return Err(Error::new(
                        "could not determine a constructor for the value '<<'",
                    ));
                }
                if style == ScalarStyle::Plain && text.contains('\t') {
                    return Err(tab_error());
                }
                let mut value = scalar(&text, style, tag.as_deref())?;
                if matches!(style, ScalarStyle::Literal | ScalarStyle::Folded) {
                    trim_at_end_of_input(&mut value, chars.as_slice());
                }
                (value, anchor, is_merge)
            }
            _ => continue,
        };
        if anchor > 0 {
            anchors.insert(anchor, value.clone());
        }
        match stack.last_mut() {
            Some(Open::List(items, _)) => items.push(value),
            Some(Open::Map { items, .. }) => {
                let is_key = items.len() % 2 == 0;
                items.push((value, is_key && is_merge));
            }
            None => root = value,
        }
    }
    Ok(root)
}

/// Read one YAML document.
pub fn load(text: &str) -> Result<Value> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let first = parse(text);
    if first.is_ok() || !SURROGATES.is_match(text) {
        return first;
    }
    // `"\ud83d\ude00"`, as JSON writes a character outside the basic plane.
    let joined = SURROGATES.replace_all(text, |caps: &regex::Captures<'_>| {
        let high = u32::from_str_radix(&caps[1], 16).unwrap_or(0xd800);
        let low = u32::from_str_radix(&caps[2], 16).unwrap_or(0xdc00);
        format!(
            "\\U{:08x}",
            0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00)
        )
    });
    parse(&joined)
}

/// `text` as a YAML scalar that reads back as the same string: plain when that is unambiguous.
pub fn quote(text: &str) -> String {
    let plain = text
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '/' || c == '.')
        && !text.ends_with(' ')
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || " ._-/@+()".contains(c))
        && load(text).is_ok_and(|value| value.as_str() == Some(text));
    if plain {
        return text.to_string();
    }
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}') => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
