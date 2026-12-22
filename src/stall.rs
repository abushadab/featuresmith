//! A running session that shows no activity: neither its log nor any transcript of it (subagents
//! included) has changed for a while.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::fsx;
use crate::sessions::Record;

fn modified(path: &Path) -> Option<SystemTime> {
    path.metadata().ok()?.modified().ok()
}

/// `<projects_root>/*/<session>.jsonl` and everything below `<projects_root>/*/<session>/`.
fn transcripts(projects_root: &Path, session_id: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for project in std::fs::read_dir(projects_root)
        .into_iter()
        .flatten()
        .flatten()
    {
        let project = project.path();
        found.push(project.join(format!("{session_id}.jsonl")));
        let folder = project.join(session_id);
        found.extend(fsx::walk(&folder).into_iter().map(|path| folder.join(path)));
    }
    found
}

/// The newest sign of life of a session.
pub fn last_activity(record: &Record, projects_root: &Path) -> Option<SystemTime> {
    ["log_path", "stderr_path"]
        .iter()
        .map(|key| record.text(key))
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .chain(transcripts(projects_root, record.id()))
        .filter_map(|path| modified(&path))
        .max()
}

/// How long the session has been quiet, if that reaches `limit`. Time before `since` (when the
/// caller started to watch) does not count, so waiting again gives a full period.
pub fn quiet_for(
    activity: Option<SystemTime>,
    since: SystemTime,
    now: SystemTime,
    limit: Duration,
) -> Option<Duration> {
    let last = activity.map_or(since, |a| a.max(since));
    let quiet = now.duration_since(last).unwrap_or_default();
    (!limit.is_zero() && quiet >= limit).then_some(quiet)
}
