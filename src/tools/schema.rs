//! Check tool arguments against the tool's input schema, with the messages the first version gave.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::pyfmt;

struct Failure {
    field: String,
    message: String,
    kind: &'static str,
    input: Value,
}

fn short_repr(value: &Value) -> String {
    let repr = pyfmt::repr(value);
    let length = repr.chars().count();
    if length <= 50 {
        return repr;
    }
    let head: String = repr.chars().take(25).collect();
    let tail: String = repr.chars().skip(length - 24).collect();
    format!("{head}...{tail}")
}

static INTEGER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[+-]?\d+(?:_\d+)*(?:\.0*)?$").expect("built-in pattern"));

type Outcome = Result<Value, (&'static str, String)>;

/// An integer, accepting what the first version accepted: `"5"`, `5.0`, `true`.
fn integer(value: &Value) -> Outcome {
    let not_integer = || ("int_type", "Input should be a valid integer".to_string());
    match value {
        Value::Bool(flag) => Ok(json!(i64::from(*flag))),
        Value::Number(number) if number.is_i64() || number.is_u64() => {
            Ok(json!(number.as_i64().unwrap_or(i64::MAX)))
        }
        Value::Number(number) => match number.as_f64() {
            Some(float) if float.fract() == 0.0 => Ok(json!(float as i64)),
            Some(_) => Err((
                "int_from_float",
                "Input should be a valid integer, got a number with a fractional part".to_string(),
            )),
            None => Err(not_integer()),
        },
        Value::String(text) => {
            let text = pyfmt::strip(text);
            let digits = text.split('.').next().unwrap_or_default().replace('_', "");
            match digits.parse::<i64>() {
                Ok(number) if INTEGER.is_match(text) => Ok(json!(number)),
                _ => Err((
                    "int_parsing",
                    "Input should be a valid integer, unable to parse string as an integer"
                        .to_string(),
                )),
            }
        }
        _ => Err(not_integer()),
    }
}

/// `'a', 'b' or 'c'`.
fn choices(values: &[Value]) -> String {
    let mut names: Vec<String> = values.iter().map(pyfmt::repr).collect();
    match names.pop() {
        Some(last) if !names.is_empty() => format!("{} or {last}", names.join(", ")),
        Some(last) => last,
        None => String::new(),
    }
}

fn check(value: &Value, schema: &Value) -> Outcome {
    if let Some(branches) = schema["anyOf"].as_array() {
        // The only union used is "something, or null".
        if value.is_null() {
            return Ok(Value::Null);
        }
        let branch = branches
            .iter()
            .find(|b| b["type"] != "null")
            .unwrap_or(&Value::Null);
        return check(value, branch);
    }
    let allowed = schema["enum"]
        .as_array()
        .cloned()
        .or_else(|| schema.get("const").map(|c| vec![c.clone()]));
    if let Some(allowed) = allowed {
        return if allowed.contains(value) {
            Ok(value.clone())
        } else {
            Err((
                "literal_error",
                format!("Input should be {}", choices(&allowed)),
            ))
        };
    }
    match schema["type"].as_str() {
        Some("integer") => {
            let number = integer(value)?;
            let n = number.as_i64().unwrap_or_default();
            if let Some(minimum) = schema["minimum"].as_i64()
                && n < minimum
            {
                return Err((
                    "greater_than_equal",
                    format!("Input should be greater than or equal to {minimum}"),
                ));
            }
            if let Some(maximum) = schema["maximum"].as_i64()
                && n > maximum
            {
                return Err((
                    "less_than_equal",
                    format!("Input should be less than or equal to {maximum}"),
                ));
            }
            Ok(number)
        }
        Some("string") => {
            let Some(text) = value.as_str() else {
                return Err(("string_type", "Input should be a valid string".to_string()));
            };
            let length = text.chars().count() as u64;
            let plural = |n: u64| if n == 1 { "" } else { "s" };
            if let Some(minimum) = schema["minLength"].as_u64()
                && length < minimum
            {
                return Err((
                    "string_too_short",
                    format!(
                        "String should have at least {minimum} character{}",
                        plural(minimum)
                    ),
                ));
            }
            if let Some(maximum) = schema["maxLength"].as_u64()
                && length > maximum
            {
                return Err((
                    "string_too_long",
                    format!(
                        "String should have at most {maximum} character{}",
                        plural(maximum)
                    ),
                ));
            }
            if let Some(pattern) = schema["pattern"].as_str()
                && !Regex::new(pattern).is_ok_and(|regex| regex.is_match(text))
            {
                return Err((
                    "string_pattern_mismatch",
                    format!("String should match pattern '{pattern}'"),
                ));
            }
            Ok(value.clone())
        }
        _ => Ok(value.clone()),
    }
}

/// The arguments with defaults filled in and values converted, or the error text for the caller.
pub fn validate(
    tool: &str,
    schema: &Value,
    arguments: &Map<String, Value>,
) -> Result<Map<String, Value>, String> {
    let empty = Map::new();
    let properties = schema["properties"].as_object().unwrap_or(&empty);
    let required = schema["required"].as_array();
    let mut values = Map::new();
    let mut failures = Vec::new();
    for (name, property) in properties {
        match arguments.get(name) {
            Some(value) => match check(value, property) {
                Ok(value) => {
                    values.insert(name.clone(), value);
                }
                Err((kind, message)) => failures.push(Failure {
                    field: name.clone(),
                    message,
                    kind,
                    input: value.clone(),
                }),
            },
            None if required.is_some_and(|r| r.iter().any(|n| n == name)) => {
                failures.push(Failure {
                    field: name.clone(),
                    message: "Missing required argument".to_string(),
                    kind: "missing_argument",
                    input: Value::Object(arguments.clone()),
                });
            }
            None => {
                values.insert(name.clone(), property["default"].clone());
            }
        }
    }
    for (name, value) in arguments {
        if !properties.contains_key(name) {
            failures.push(Failure {
                field: name.clone(),
                message: "Unexpected keyword argument".to_string(),
                kind: "unexpected_keyword_argument",
                input: value.clone(),
            });
        }
    }
    if failures.is_empty() {
        return Ok(values);
    }
    let count = failures.len();
    let plural = if count == 1 { "" } else { "s" };
    let mut text = format!("{count} validation error{plural} for call[{tool}]");
    for failure in failures {
        text.push_str(&format!(
            "\n{}\n  {} [type={}, input_value={}, input_type={}]",
            failure.field,
            failure.message,
            failure.kind,
            short_repr(&failure.input),
            pyfmt::type_name(&failure.input),
        ));
    }
    Err(text)
}
