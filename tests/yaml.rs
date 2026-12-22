//! YAML is read as PyYAML read it: `tests/golden/yaml_cases.json` holds what PyYAML answered.

use featuresmith::yaml::{self, Value};
use serde_json::{Value as Json, json};

fn typed(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Bool(b) => json!(b),
        Value::Int(n) => json!({"int": n.to_string()}),
        Value::Float(f) => json!({"float": float_repr(*f)}),
        Value::String(s) => json!(s),
        Value::List(items) => items.iter().map(typed).collect(),
        Value::Map(pairs) => {
            json!({"map": pairs.iter().map(|(k, v)| json!([typed(k), typed(v)])).collect::<Vec<_>>()})
        }
        Value::Other(name) => json!({"other": name}),
    }
}

/// Python's `repr` of a float.
fn float_repr(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if f != 0.0 && (f.abs() >= 1e16 || f.abs() < 1e-4) {
        let text = format!("{f:e}");
        let (mantissa, exponent) = text.split_once('e').expect("exponent");
        let exponent: i32 = exponent.parse().expect("exponent");
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exponent.abs());
    }
    let text = f.to_string();
    if text.contains('.') {
        text
    } else {
        format!("{text}.0")
    }
}

#[test]
fn reads_like_pyyaml() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/yaml_cases.json");
    let cases: Vec<Json> =
        serde_json::from_str(&std::fs::read_to_string(file).expect("cases")).expect("JSON");
    let mut wrong = Vec::new();
    for case in &cases {
        let text = case["yaml"].as_str().expect("yaml");
        match (yaml::load(text), case.get("value")) {
            (Ok(value), Some(expected)) if typed(&value) == *expected => {}
            (Err(_), None) => {}
            (got, expected) => wrong.push(format!(
                "{text:?}: PyYAML {}, got {:?}",
                expected.map_or("error".to_string(), Json::to_string),
                got.map(|v| typed(&v).to_string())
            )),
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} differ:\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
}

#[test]
fn writes_scalars_that_read_back_as_the_same_text() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/yaml_cases.json");
    let cases: Vec<Json> =
        serde_json::from_str(&std::fs::read_to_string(file).expect("cases")).expect("JSON");
    let mut texts: Vec<String> = [
        "",
        " x ",
        "a: b",
        "- a",
        "#x",
        "'",
        "\"",
        "null",
        "yes",
        "1_000",
        "0x1F",
        "12:30",
        "2026-01-01",
        "Zoë \"Q\" 🚀 \\ %",
        "line\nbreak",
        "tab\there",
        "[a]",
        "{b}",
        "*a",
        "&a",
        "!t",
        "@x",
        "`x`",
        "a #b",
        "trailing:",
        "é: ü",
        "\u{85}",
        "\u{2028}",
        "\u{7f}",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    texts.extend(
        cases
            .iter()
            .filter_map(|c| c["yaml"].as_str().map(str::to_string)),
    );
    for text in texts {
        let written = format!("key: {}\n", yaml::quote(&text));
        let read = yaml::load(&written).unwrap_or_else(|e| panic!("{written:?}: {e}"));
        assert_eq!(
            read.get("key").and_then(Value::as_str),
            Some(text.as_str()),
            "{written:?}"
        );
    }
}
