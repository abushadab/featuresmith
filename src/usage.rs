//! Claude Code usage limits (DESIGN section 10).
//!
//! The OAuth token is read from `<claude config dir>/.credentials.json` and used only for one GET to
//! the usage endpoint. It is never printed, logged or stored.

use std::time::Duration;

use chrono::{DateTime, FixedOffset, Local};
use serde_json::Value;

use crate::config::claude_config_dir;
use crate::context::parse_timestamp;
use crate::http::{self, Failure};
use crate::pyfmt;

const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const BETA_HEADER: &str = "oauth-2025-04-20";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

pub enum UsageError {
    /// No OAuth token can be read on this machine.
    Unavailable,
    /// The endpoint could not be reached or answered with something unusable.
    Failed(String),
}

pub struct Window {
    utilization: f64,
    pub resets_at: Option<DateTime<FixedOffset>>,
}

impl Window {
    pub fn percent(&self) -> i64 {
        self.utilization.round_ties_even() as i64
    }
}

pub struct Usage {
    pub five_hour: Window,
    pub seven_day: Option<Window>,
}

fn read_token() -> Option<String> {
    let path = claude_config_dir().join(".credentials.json");
    let data: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let token = pyfmt::strip(data["claudeAiOauth"]["accessToken"].as_str()?);
    (!token.is_empty()).then(|| token.to_string())
}

pub fn token_available() -> bool {
    read_token().is_some()
}

fn window(raw: &Value) -> Option<Window> {
    Some(Window {
        utilization: raw.get("utilization")?.as_f64()?,
        resets_at: raw["resets_at"].as_str().and_then(parse_timestamp),
    })
}

/// Ask the endpoint once. `url` replaces it in tests.
pub fn fetch(url: Option<&str>) -> Result<Usage, UsageError> {
    let token = read_token().ok_or(UsageError::Unavailable)?;
    let authorization = format!("Bearer {token}");
    let headers = [
        ("Authorization", authorization.as_str()),
        ("anthropic-beta", BETA_HEADER),
        ("Accept", "application/json"),
    ];
    let failed = |text: String| UsageError::Failed(text);
    let body =
        http::get(url.unwrap_or(USAGE_URL), &headers, REQUEST_TIMEOUT, 1 << 20).map_err(|e| {
            match e {
                Failure::Status(code) => {
                    let hint = if matches!(code, 401 | 403) {
                        " (the token was rejected; run `claude` once to refresh it)"
                    } else {
                        ""
                    };
                    failed(format!("usage endpoint answered HTTP {code}{hint}"))
                }
                // The library's message can quote a header value; never let the token through.
                Failure::Other(text) => failed(format!(
                    "usage endpoint unreachable: {}",
                    text.replace(&token, "<redacted>")
                )),
            }
        })?;
    let payload: Value = serde_json::from_slice(&body)
        .map_err(|e| failed(format!("usage endpoint unreachable: {e}")))?;
    if !payload.is_object() {
        return Err(failed(
            "the usage endpoint did not return a JSON object".into(),
        ));
    }
    // `null` means that no 5-hour window is open: nothing is used.
    let unused = || Window {
        utilization: 0.0,
        resets_at: None,
    };
    let five_hour = match payload.get("five_hour") {
        Some(Value::Null) => Some(unused()),
        raw => raw.and_then(window),
    };
    let Some(five_hour) = five_hour else {
        return Err(failed(
            "the usage response has no five_hour utilization".into(),
        ));
    };
    Ok(Usage {
        five_hour,
        seven_day: window(&payload["seven_day"]),
    })
}

pub fn local_time(moment: Option<DateTime<FixedOffset>>) -> String {
    match moment {
        Some(moment) => moment
            .with_timezone(&Local)
            .format("%Y-%m-%dT%H:%M%:z")
            .to_string(),
        None => "unknown".to_string(),
    }
}

pub fn describe(usage: &Usage) -> Vec<String> {
    let line = |name: &str, window: &Window| {
        let resets = match window.resets_at {
            None if window.percent() == 0 => "no window open".to_string(),
            moment => format!("resets {}", local_time(moment)),
        };
        format!("{name}: {}% used, {resets}", window.percent())
    };
    let mut lines = vec![line("5-hour", &usage.five_hour)];
    lines.extend(usage.seven_day.iter().map(|w| line("7-day", w)));
    lines
}
