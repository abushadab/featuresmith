//! What a finished turn says: the stream-json log and the final message's blocks.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use crate::{json, pyfmt};

pub const TURN_STATUSES: [&str; 5] = [
    "done",
    "needs_decision",
    "blocked",
    "handed_off",
    "in_progress",
];

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("built-in pattern")
}

static FIELD: LazyLock<Regex> = LazyLock::new(|| pattern(r"^([A-Za-z][A-Za-z ]*?):[ \t]*(.*)$"));
static QUESTION: LazyLock<Regex> = LazyLock::new(|| pattern(r"^Q(\d+):[ \t]*(.*)$"));
static BULLET: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[-*]\s*"));

pub struct TurnStatus {
    pub status: Option<&'static str>,
    pub raw_status: String,
    pub summary: String,
    pub artifacts: Vec<String>,
}

impl TurnStatus {
    pub fn to_json(&self) -> Value {
        json!({
            "status": self.status,
            "raw_status": self.raw_status,
            "summary": self.summary,
            "artifacts": self.artifacts,
        })
    }
}

pub struct Decision {
    pub id: String,
    pub question: String,
    pub options: String,
    pub recommendation: String,
    pub kind: String,
}

impl Decision {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "question": self.question,
            "options": self.options,
            "recommendation": self.recommendation,
            "kind": self.kind,
        })
    }
}

/// Bodies of every `## <heading>` section, each running to the next `## ` heading.
fn heading_blocks(text: &str, heading: &str) -> Vec<String> {
    let lines = pyfmt::splitlines(text);
    let wanted = format!("## {heading}").to_lowercase();
    lines
        .iter()
        .enumerate()
        .filter(|(_, line)| pyfmt::strip(line).to_lowercase() == wanted)
        .map(|(at, _)| {
            let body: Vec<&str> = lines[at + 1..]
                .iter()
                .copied()
                .take_while(|line| !line.starts_with("## "))
                .collect();
            body.join("\n")
        })
        .collect()
}

/// Group `Key: value` lines (and their continuation lines) by key.
fn fields(block: &str, keys: &[&str]) -> Vec<(String, Vec<String>)> {
    let mut found: Vec<(String, Vec<String>)> = Vec::new();
    let mut current: Option<usize> = None;
    for line in pyfmt::splitlines(block) {
        let stripped = pyfmt::strip(line);
        if stripped.starts_with("```") || stripped.starts_with("~~~") {
            current = None; // agents sometimes fence the block
            continue;
        }
        let field = FIELD
            .captures(line)
            .filter(|c| keys.contains(&c[1].to_lowercase().as_str()));
        if let Some(captures) = field {
            let key = captures[1].to_lowercase();
            let at = found
                .iter()
                .position(|(k, _)| *k == key)
                .unwrap_or_else(|| {
                    found.push((key, Vec::new()));
                    found.len() - 1
                });
            current = Some(at);
            let value = pyfmt::strip(&captures[2]);
            if !value.is_empty() {
                found[at].1.push(value.to_string());
            }
        } else if stripped.is_empty() {
            current = None;
        } else if let Some(at) = current {
            found[at].1.push(stripped.to_string());
        }
    }
    found
}

fn joined(found: &[(String, Vec<String>)], key: &str) -> String {
    found
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, values)| values.join(" "))
        .unwrap_or_default()
}

fn unquote(text: &str) -> &str {
    pyfmt::strip(text).trim_matches('`')
}

/// The last `## Turn Status` block of a final message.
pub fn parse_turn_status(text: &str) -> Option<TurnStatus> {
    let block = heading_blocks(text, "Turn Status").pop()?;
    let found = fields(&block, &["status", "summary", "artifacts"]);
    let status = unquote(&joined(&found, "status")).to_lowercase();
    let artifacts = found
        .iter()
        .find(|(k, _)| k == "artifacts")
        .map(|(_, values)| values.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|item| unquote(&BULLET.replace(item, "")).to_string())
        .filter(|item| !item.is_empty() && item.to_lowercase() != "none")
        .collect();
    Some(TurnStatus {
        status: TURN_STATUSES.into_iter().find(|s| *s == status),
        raw_status: status,
        summary: pyfmt::strip(&joined(&found, "summary")).to_string(),
        artifacts,
    })
}

/// Questions from the last `## Decision needed` block (Q1, Q2, ... with their fields).
pub fn parse_decisions(text: &str) -> Vec<Decision> {
    let Some(block) = heading_blocks(text, "Decision needed").pop() else {
        return Vec::new();
    };
    let mut questions: Vec<(String, Vec<String>)> = Vec::new();
    for line in pyfmt::splitlines(&block) {
        if let Some(c) = QUESTION.captures(line) {
            questions.push((format!("Q{}", &c[1]), vec![pyfmt::strip(&c[2]).to_string()]));
        } else if let Some((_, lines)) = questions.last_mut() {
            lines.push(line.to_string());
        }
    }
    questions
        .into_iter()
        .map(|(id, lines)| {
            let body = lines.join("\n");
            let (first, rest) = body.split_once("\nOptions:").unwrap_or((&body, ""));
            let rest = if rest.is_empty() {
                String::new()
            } else {
                format!("Options:{rest}")
            };
            let found = fields(&rest, &["options", "recommendation", "kind"]);
            Decision {
                id,
                question: pyfmt::strip(first).to_string(),
                options: joined(&found, "options"),
                recommendation: joined(&found, "recommendation"),
                kind: pyfmt::strip(&joined(&found, "kind")).to_lowercase(),
            }
        })
        .collect()
}

/// The outcome of a finished stream-json log.
pub struct StreamSummary {
    pub completed: bool,
    pub final_message: String,
    pub error: String,
}

fn failed(error: impl Into<String>, final_message: String) -> StreamSummary {
    StreamSummary {
        completed: false,
        final_message,
        error: error.into(),
    }
}

/// One process can emit several `result` events (a background subagent finishing after the first
/// one), so the last one wins.
pub fn summarize_stream(path: &Path, expected_session_id: &str) -> StreamSummary {
    if !path.is_file() {
        return failed("Claude produced no output", String::new());
    }
    let text = match std::fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(error) => return failed(format!("Cannot read Claude output: {error}"), String::new()),
    };
    let mut init_session: Option<String> = None;
    let mut last_result: Option<Value> = None;
    let mut unchecked_mode = false;
    for line in pyfmt::splitlines(&text) {
        let Ok(event) = json::parse(line) else {
            continue;
        };
        if event["type"] == "system" && event["subtype"] == "init" && init_session.is_none() {
            init_session = event["session_id"].as_str().map(str::to_string);
            // No session is started in this mode. Claude falls back to it when auto mode is not
            // available, and then refuses whatever would need a click.
            unchecked_mode = event["permissionMode"] == "default";
        } else if event["type"] == "result" {
            last_result = Some(event);
        }
    }
    if let Some(init) = &init_session
        && init != expected_session_id
    {
        return failed(
            format!("Claude used session {init}; expected {expected_session_id}"),
            String::new(),
        );
    }
    if unchecked_mode {
        return failed(
            "Claude Code did not allow auto mode, so it refused the work. Update Claude Code (`claude \
             update`) and check that no settings file has `disableAutoMode`. Without auto mode, only \
             `permissions: bypass` in .featuresmith/config.yml works, which switches the safety checks off",
            String::new(),
        );
    }
    let Some(result) = last_result else {
        return failed("Claude emitted no result event", String::new());
    };
    let text = result["result"].as_str().unwrap_or_default();
    let structured = &result["structured_output"];
    let final_message = if structured.is_null() {
        pyfmt::strip(text).to_string()
    } else {
        structured.to_string()
    };
    let subtype = result["subtype"].as_str().unwrap_or_default();
    if result["is_error"] == true || subtype.starts_with("error") {
        let detail = [pyfmt::strip(text), subtype, "Claude reported an error"]
            .into_iter()
            .find(|d| !d.is_empty())
            .unwrap_or_default();
        return failed(format!("Claude turn failed: {detail}"), final_message);
    }
    StreamSummary {
        completed: true,
        final_message,
        error: String::new(),
    }
}
