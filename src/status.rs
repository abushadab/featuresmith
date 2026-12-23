//! `featuresmith status`: one short line per spec and build session, for a person.
//!
//! It only reads. It takes no lock, rewrites no record and signals no process, so what a finished
//! turn means is worked out here and kept in memory.

use std::cmp::Reverse;
use std::time::{Duration, SystemTime};

use crate::config::Config;
use crate::context::parse_timestamp;
use crate::sessions::{Record, Store};
use crate::{pyfmt, stall, usage};

const DONE_SHOWN: usize = 5;
const LABEL_CHARS: usize = 60;
const REASON_CHARS: usize = 80;

enum State {
    Running,
    Waiting,
    Stuck(String),
    Paused(Option<String>),
    Done,
}

impl State {
    fn name(&self) -> &'static str {
        match self {
            State::Running => "running",
            State::Waiting => "waiting for an answer",
            State::Stuck(_) => "stuck",
            State::Paused(_) => "paused",
            State::Done => "done",
        }
    }

    fn note(&self, now: SystemTime) -> Option<String> {
        match self {
            State::Stuck(reason) => Some(clean(reason, REASON_CHARS)),
            State::Paused(resume) => resume.as_deref().map(|text| {
                let time = parse_timestamp(text);
                if time.is_some_and(|time| SystemTime::from(time) <= now) {
                    return "can be resumed now".to_string();
                }
                let time =
                    time.map_or_else(|| text.to_string(), |time| usage::local_time(Some(time)));
                format!("resumes {}", clean(&time, REASON_CHARS))
            }),
            _ => None,
        }
    }
}

/// Text from a record or an agent, made safe for one terminal line and cut to `limit` characters.
fn clean(text: &str, limit: usize) -> String {
    // Line breaks and terminal controls, and the marks that reorder the text around them.
    let unsafe_in_a_line = |c: char| {
        pyfmt::is_space(c)
            || c.is_control()
            || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let words: Vec<&str> = text
        .split(unsafe_in_a_line)
        .filter(|word| !word.is_empty())
        .collect();
    let line = words.join(" ");
    if line.chars().count() <= limit {
        return line;
    }
    let cut: String = line.chars().take(limit - 3).collect();
    format!("{}...", cut.trim_end())
}

/// What the log of a turn that is over says.
fn ended(store: &Store, record: &Record) -> State {
    let turn = store.final_turn(record);
    if let Some(error) = turn.error {
        return State::Stuck(error);
    }
    let reason = match turn.status.and_then(|s| s.status) {
        Some("needs_decision") => return State::Waiting,
        Some("done" | "handed_off") => return State::Done,
        Some("blocked") => "the turn ended blocked",
        Some("in_progress") => "the turn ended unfinished",
        _ => "no readable Turn Status",
    };
    State::Stuck(reason.to_string())
}

/// `limit` is how long a live session may be quiet; zero means for ever.
fn state(
    store: &Store,
    record: &Record,
    activity: Option<SystemTime>,
    now: SystemTime,
    limit: Duration,
) -> State {
    match record.status() {
        "paused" => {
            let resume = record.text("resume_after");
            State::Paused((!resume.is_empty()).then(|| resume.to_string()))
        }
        "failed" => {
            let error = record.text("error");
            State::Stuck(if error.is_empty() {
                "the turn failed".to_string()
            } else {
                error.to_string()
            })
        }
        "running" if record.alive() => {
            match activity.and_then(|at| stall::quiet_for(Some(at), at, now, limit)) {
                Some(quiet) => {
                    State::Stuck(format!("no activity for {} min", quiet.as_secs() / 60))
                }
                None => State::Running,
            }
        }
        _ => ended(store, record),
    }
}

fn ago(activity: Option<SystemTime>, now: SystemTime) -> String {
    let Some(activity) = activity else {
        return "unknown".to_string();
    };
    let seconds = now.duration_since(activity).unwrap_or_default().as_secs();
    match seconds {
        0..60 => "just now".to_string(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..172_800 => format!("{} h ago", seconds / 3600),
        _ => format!("{} d ago", seconds / 86_400),
    }
}

/// The lines to print: every session that is not done, then the newest done ones.
pub fn lines(config: &Config, now: SystemTime) -> Vec<String> {
    let store = Store::new(config);
    let projects_root = config.projects_root();
    let limit = Duration::from_secs(config.stall_minutes.saturating_mul(60));
    let mut sessions: Vec<(Option<SystemTime>, Record)> = store
        .snapshot()
        .into_iter()
        .map(|record| (stall::last_activity(&record, &projects_root), record))
        .collect();
    if sessions.is_empty() {
        return vec!["no sessions".to_string()];
    }
    // Newest activity first; a session with none to measure from comes last.
    sessions.sort_by_key(|(activity, record)| Reverse((*activity, record.int("created_ns"))));

    let (mut open, mut done) = (Vec::new(), Vec::new());
    for (activity, record) in &sessions {
        let state = state(&store, record, *activity, now, limit);
        let mut line = format!(
            "{:<21}  {:<5}  {:<10}  {}",
            state.name(),
            clean(record.text("agent"), 5),
            ago(*activity, now),
            clean(record.text("label"), LABEL_CHARS),
        );
        if let Some(note) = state.note(now) {
            line.push_str(&format!(" ({note})"));
        }
        match state {
            State::Done => done.push(line),
            _ => open.push(line),
        }
    }
    let hidden = done.len().saturating_sub(DONE_SHOWN);
    done.truncate(DONE_SHOWN);
    open.append(&mut done);
    if hidden > 0 {
        let plural = if hidden == 1 { "" } else { "s" };
        open.push(format!("{hidden} older done session{plural} not shown"));
    }
    open
}
