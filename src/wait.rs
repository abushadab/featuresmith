//! `featuresmith wait` and `featuresmith watch-usage`: block until there is something to do.

use std::io::Write;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, FixedOffset, Utc};

use crate::context::parse_timestamp;
use crate::error::{Error, Result};
use crate::sessions::{Record, Store};
use crate::usage::{self, UsageError};
use crate::{pyfmt, stall};

/// The exit code of `wait` for a session that shows no activity.
pub const STALLED: i32 = 4;

pub fn say(out: &mut impl Write, line: &str) {
    // A closed pipe is the reader's choice, not an error.
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn seconds(value: f64) -> Duration {
    Duration::try_from_secs_f64(value.max(0.0)).unwrap_or(Duration::MAX)
}

fn turn_status_line(store: &Store, record: &Record) -> String {
    match store.final_turn(record).status.and_then(|s| s.status) {
        Some(status) => format!("Status: {status}"),
        None => format!("Status: none (session {})", record.status()),
    }
}

pub struct WaitOptions {
    pub sessions: Vec<String>,
    pub interval: f64,
    pub timeout: Option<f64>,
    /// No activity for this long ends the wait; zero turns that off.
    pub stall: Duration,
    pub projects_root: PathBuf,
}

/// Return when any named session (or, with none named, any session running now) ends its turn or
/// stops showing activity. Nothing is stopped or restarted.
pub fn wait(store: &Store, options: &WaitOptions, out: &mut impl Write) -> Result<i32> {
    let mut watched = options.sessions.clone();
    for id in &watched {
        store.get(id)?; // an unknown id fails fast
    }
    if watched.is_empty() {
        let all = store.all()?;
        watched = all
            .iter()
            .filter(|r| r.is_running())
            .map(|r| r.id().to_string())
            .collect();
        if watched.is_empty() {
            say(out, "no running sessions");
            return Ok(0);
        }
    }
    let started = Instant::now();
    let mut since = SystemTime::now();
    // Looking at the transcripts costs more than looking at a PID, so it is done less often.
    let stall_check = (options.stall / 20).min(Duration::from_secs(30));
    let mut checked = Instant::now();
    // A slept laptop shows as a jump of the wall clock between two turns of the loop.
    let gap = seconds(options.interval)
        .saturating_mul(5)
        .max(Duration::from_secs(5));
    let mut seen = since;
    loop {
        let now = SystemTime::now();
        if now.duration_since(seen).is_ok_and(|passed| passed > gap) {
            since = now;
        }
        seen = now;
        let mut records = Vec::new();
        for id in &watched {
            let record = store.get(id)?;
            if !record.is_running() {
                say(out, &format!("{id} {}", turn_status_line(store, &record)));
                return Ok(0);
            }
            records.push(record);
        }
        if checked.elapsed() >= stall_check && !options.stall.is_zero() {
            checked = Instant::now();
            for record in &records {
                let activity = stall::last_activity(record, &options.projects_root);
                // `now` of this turn, not a new one: the machine can fall asleep in the middle of a
                // turn, and only the next one notices that.
                if let Some(quiet) = stall::quiet_for(activity, since, now, options.stall) {
                    say(
                        out,
                        &format!(
                            "{} STALLED no activity for {} minutes, log: {}",
                            record.id(),
                            quiet.as_secs() / 60,
                            record.text("log_path")
                        ),
                    );
                    return Ok(STALLED);
                }
            }
        }
        if options
            .timeout
            .is_some_and(|t| started.elapsed() >= seconds(t))
        {
            say(out, "timeout");
            return Ok(1);
        }
        sleep(seconds(options.interval));
    }
}

/// The running session to pause first: lowest priority, then the most recently started.
fn lowest_priority_running(store: &Store) -> Result<Option<Record>> {
    let mut running: Vec<Record> = store
        .all()?
        .into_iter()
        .filter(Record::is_running)
        .collect();
    running.sort_by_key(|r| (r.int("priority"), std::cmp::Reverse(r.int("created_ns"))));
    Ok(running.into_iter().next())
}

fn resume_after(record: &Record) -> Option<DateTime<FixedOffset>> {
    (record.status() == "paused")
        .then(|| parse_timestamp(record.text("resume_after")))
        .flatten()
}

/// Poll usage. Pause the lowest-priority session at the threshold, or report RESET. Exits after
/// printing `PAUSED <id> at <pct>%, resets <time>`, `RESET`, `IDLE` or `usage: unavailable`.
pub fn watch_usage(
    store: &Store,
    threshold: i64,
    interval: f64,
    url: Option<&str>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<i32> {
    loop {
        let records = store.all()?;
        let waiting: Vec<DateTime<FixedOffset>> = records.iter().filter_map(resume_after).collect();
        if waiting.iter().any(|resets| *resets <= Utc::now()) {
            say(out, "RESET");
            return Ok(0);
        }
        if !records.iter().any(Record::is_running) && waiting.is_empty() {
            say(out, "IDLE no running or paused sessions");
            return Ok(0);
        }
        let mut delay = interval;
        match usage::fetch(url) {
            Err(UsageError::Unavailable) => {
                say(out, "usage: unavailable");
                return Ok(0);
            }
            Err(UsageError::Failed(why)) => say(err, &format!("usage check failed: {why}")),
            Ok(found) if found.five_hour.percent() >= threshold => {
                if let Some(victim) = lowest_priority_running(store)? {
                    let resets = found.five_hour.resets_at;
                    let until = resets.map(|time| pyfmt::isoformat(&time));
                    match store.pause(victim.id(), until) {
                        Err(e) => say(err, &format!("could not pause {}: {e}", victim.id())),
                        Ok(_) => {
                            say(
                                out,
                                &format!(
                                    "PAUSED {} at {}%, resets {}",
                                    victim.id(),
                                    found.five_hour.percent(),
                                    usage::local_time(resets)
                                ),
                            );
                            return Ok(0);
                        }
                    }
                }
            }
            Ok(_) => {}
        }
        if let Some(soonest) = waiting.iter().min() {
            let left =
                (soonest.with_timezone(&Utc) - Utc::now()).num_milliseconds() as f64 / 1000.0;
            delay = interval.min(left).max(1.0);
        }
        if !delay.is_finite() {
            return Err(Error::new("--interval must be a number of seconds"));
        }
        sleep(seconds(delay));
    }
}
