//! Resume-or-spawn decisions from a Claude Code subagent transcript.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use chrono::{DateTime, FixedOffset, NaiveDateTime, Utc};
use regex::Regex;
use serde_json::Value;

use crate::error::{Error, Result};
use crate::{bail, fsx, json, pyfmt};

pub const REUSE_THRESHOLD_PERCENT: u32 = 75;
pub const DEFAULT_WINDOW: u64 = 200_000;
pub const LARGE_WINDOW: u64 = 1_000_000;
/// Treat a cache as expired this long early, so the follow-up request still finds it warm.
const CACHE_REUSE_MARGIN_SECONDS: i64 = 300;
const USAGE_KEYS: [&str; 4] = [
    "input_tokens",
    "cache_read_input_tokens",
    "cache_creation_input_tokens",
    "output_tokens",
];

static AGENT_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$").expect("built-in pattern"));
static LARGE_MODEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[1m\]|(?:^|[^0-9])1m(?:$|[^a-z0-9])").expect("built-in pattern")
});

pub fn normalize_agent_id(agent_id: &str) -> Result<String> {
    let normalized = pyfmt::strip(agent_id);
    if !AGENT_ID.is_match(normalized) {
        bail!("agent_id must be the agent ID returned by the Agent tool");
    }
    Ok(normalized.to_string())
}

/// ISO 8601; a time without an offset is read as UTC.
pub fn parse_timestamp(value: &str) -> Option<DateTime<FixedOffset>> {
    let value = value.replace('Z', "+00:00").replacen(' ', "T", 1);
    if let Ok(parsed) = DateTime::parse_from_rfc3339(&value) {
        return Some(parsed);
    }
    ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M"]
        .iter()
        .find_map(|format| NaiveDateTime::parse_from_str(&value, format).ok())
        .map(|naive| naive.and_utc().fixed_offset())
}

/// Every `<root>/<project>/<session>/subagents/agent-<id>.jsonl`; the newest wins.
fn find_transcript(agent_id: &str, projects_root: &Path) -> Result<PathBuf> {
    let directories = |dir: &Path| -> Vec<PathBuf> {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect()
    };
    let name = format!("agent-{agent_id}.jsonl");
    let newest = directories(projects_root)
        .iter()
        .flat_map(|project| directories(project))
        .map(|session| session.join("subagents").join(&name))
        .filter_map(|path| {
            let modified = path
                .metadata()
                .ok()?
                .modified()
                .unwrap_or(SystemTime::UNIX_EPOCH);
            Some((modified, path))
        })
        .max();
    newest.map(|(_, path)| path).ok_or_else(|| {
        Error::new(format!(
            "No Claude Code transcript found for agent {agent_id}"
        ))
    })
}

fn token_count(usage: &Value, key: &str) -> u64 {
    usage.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn used_tokens(usage: &Value) -> u64 {
    USAGE_KEYS.iter().map(|key| token_count(usage, key)).sum()
}

fn cache_ttl_seconds(usage: &Value) -> Option<i64> {
    let creation = usage.get("cache_creation")?;
    if token_count(creation, "ephemeral_5m_input_tokens") > 0 {
        Some(300)
    } else if token_count(creation, "ephemeral_1h_input_tokens") > 0 {
        Some(3600)
    } else {
        None
    }
}

/// An explicit config value wins. Otherwise a model ID that names the 1M window counts as 1M, and so
/// does a transcript whose usage already passed 200k.
pub fn window_tokens(configured: Option<u64>, model: Option<&str>, peak_used: u64) -> u64 {
    if let Some(configured) = configured.filter(|n| *n > 0) {
        return configured;
    }
    let large_model = model.is_some_and(|m| LARGE_MODEL.is_match(&m.to_lowercase()));
    if large_model || peak_used > DEFAULT_WINDOW {
        LARGE_WINDOW
    } else {
        DEFAULT_WINDOW
    }
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    Spawn {
        reason: &'static str,
    },
    Resume {
        used_percent: u32,
        cache_minutes: i64,
    },
}

pub struct Settings<'a> {
    pub projects_root: &'a Path,
    pub window_tokens: Option<u64>,
}

/// A subagent is reusable only while its prompt cache is warm and its context below the threshold.
pub fn evaluate(agent_id: &str, settings: &Settings<'_>, now: DateTime<Utc>) -> Result<Decision> {
    let agent_id = normalize_agent_id(agent_id)?;
    let path = find_transcript(&agent_id, settings.projects_root)?;
    let file = fs::File::open(&path).map_err(|e| fsx::os_error(&e, &path))?;

    let mut last: Option<(DateTime<Utc>, Value)> = None;
    let mut ttl = None;
    let mut compacted = false;
    let mut model: Option<String> = None;
    let mut peak = 0;
    for line in BufReader::new(file).split(b'\n') {
        let line = line.map_err(|e| fsx::os_error(&e, &path))?;
        // An active transcript may end with half a record.
        let Ok(mut record) = json::parse(&String::from_utf8_lossy(&line)) else {
            continue;
        };
        if record["type"] == "system" && record["subtype"] == "compact_boundary" {
            compacted = true;
        }
        if record["type"] != "assistant" {
            continue;
        }
        let requested = record["timestamp"].as_str().and_then(parse_timestamp);
        let requested = requested.map(|time| time.with_timezone(&Utc));
        let (Some(requested), true) = (requested, record["message"]["usage"].is_object()) else {
            continue;
        };
        if let Some(name) = record["message"]["model"].as_str()
            && name != "<synthetic>"
        {
            model = Some(name.to_string());
        }
        let usage = record["message"]["usage"].take();
        ttl = cache_ttl_seconds(&usage).or(ttl);
        peak = peak.max(used_tokens(&usage));
        last = Some((requested, usage));
    }

    if compacted {
        return Ok(Decision::Spawn {
            reason: "compacted",
        });
    }
    let Some((requested, usage)) = last else {
        bail!("No context usage found for agent {agent_id}");
    };
    let ttl = ttl.unwrap_or(300);
    let margin = CACHE_REUSE_MARGIN_SECONDS.min(ttl / 5);
    let elapsed = (now - requested).num_microseconds().unwrap_or(i64::MAX) as f64 / 1e6;
    let remaining = ttl as f64 - elapsed;
    if remaining <= margin as f64 {
        return Ok(Decision::Spawn {
            reason: "cache_expired",
        });
    }
    let window = window_tokens(settings.window_tokens, model.as_deref(), peak);
    let used = (used_tokens(&usage) as f64 * 100.0 / window as f64 + 0.5).floor();
    let used_percent = used.clamp(0.0, 100.0) as u32;
    if used_percent >= REUSE_THRESHOLD_PERCENT {
        return Ok(Decision::Spawn {
            reason: "context_full",
        });
    }
    Ok(Decision::Resume {
        used_percent,
        cache_minutes: (remaining / 60.0).floor() as i64,
    })
}
