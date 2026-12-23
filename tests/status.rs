//! `featuresmith status`: what a person sees, and that looking changes nothing.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Output, Stdio};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use support::{PROGRAM, Sandbox, answer, finish, text, wait_until, write};

/// A process that stands for a live session; ended when the test ends.
struct Live(Child);

impl Live {
    fn new(sandbox: &Sandbox) -> Self {
        let child = sandbox
            .command("sleep")
            .arg("60")
            .stdin(Stdio::null())
            .spawn()
            .expect("sleep");
        Self(child)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

fn sessions(sandbox: &Sandbox) -> PathBuf {
    sandbox.project.join(".featuresmith/state/lead/sessions")
}

fn log(sandbox: &Sandbox, n: u32) -> PathBuf {
    sessions(sandbox).join(id(n)).join("turn-1.jsonl")
}

/// Set the file's or folder's time to `minutes` (and a few seconds) ago.
fn age(path: &Path, minutes: u64) {
    let when = SystemTime::now() - Duration::from_secs(minutes * 60 + 5);
    fs::File::open(path)
        .expect("open")
        .set_modified(when)
        .expect("set time");
}

/// A record whose process has ended, with `extra` fields put over the usual ones.
fn record(sandbox: &Sandbox, n: u32, label: &str, extra: Value) {
    let mut record = json!({
        "session_id": id(n), "agent": "build", "label": label, "priority": 50, "pid": null,
        "pid_start_ticks": null, "turn": 1, "status": "running",
        "log_path": log(sandbox, n).display().to_string(), "created_ns": n,
    });
    for (key, value) in extra.as_object().expect("fields") {
        record[key] = value.clone();
    }
    write(
        &sessions(sandbox).join(format!("{}.json", id(n))),
        &record.to_string(),
    );
}

fn alive(live: &Live) -> Value {
    let pid = live.0.id();
    json!({"pid": pid, "pid_start_ticks": featuresmith::process::start_ticks(pid)})
}

fn result_log(sandbox: &Sandbox, n: u32, minutes: u64, result: Value) {
    let path = log(sandbox, n);
    let init = json!({"type": "system", "subtype": "init", "session_id": id(n)});
    write(&path, &format!("{init}\n{result}\n"));
    age(&path, minutes);
}

fn turn(sandbox: &Sandbox, n: u32, minutes: u64, message: &str) {
    let result = json!({"type": "result", "subtype": "success", "is_error": false,
                        "result": message});
    result_log(sandbox, n, minutes, result);
}

fn finished(sandbox: &Sandbox, n: u32, minutes: u64, status: &str) {
    turn(
        sandbox,
        n,
        minutes,
        &format!("Text.\n\n## Turn Status\nStatus: {status}\nSummary: s\n"),
    );
}

fn quiet_log(sandbox: &Sandbox, n: u32, minutes: u64) {
    write(&log(sandbox, n), "{}\n");
    age(&log(sandbox, n), minutes);
}

fn run(sandbox: &Sandbox) -> Output {
    finish(
        sandbox
            .command(PROGRAM)
            .args(["status", "--project"])
            .arg(&sandbox.project),
        "",
    )
}

fn shown(sandbox: &Sandbox) -> String {
    let done = run(sandbox);
    assert_eq!(done.status.code(), Some(0), "{}", text(&done.stderr));
    assert_eq!(text(&done.stderr), "");
    text(&done.stdout)
}

fn expected(lines: &[&str]) -> String {
    lines.iter().map(|line| format!("{line}\n")).collect()
}

#[test]
fn every_state_and_reason_has_its_line() {
    let sandbox = Sandbox::configured("status-states", "");
    let live = Live::new(&sandbox);
    let quiet = Live::new(&sandbox);

    record(&sandbox, 1, "busy", alive(&live));
    quiet_log(&sandbox, 1, 2);
    finished(&sandbox, 2, 3, "needs_decision");
    // The same PID with another start time is some other process: this session's has ended.
    record(
        &sandbox,
        2,
        "asks",
        json!({"pid": live.0.id(), "pid_start_ticks": 1}),
    );
    record(&sandbox, 3, "finished", json!({}));
    finished(&sandbox, 3, 4, "done");
    record(
        &sandbox,
        4,
        "passed on",
        json!({"status": "idle", "agent": "spec"}),
    );
    finished(&sandbox, 4, 5, "handed_off");
    record(&sandbox, 5, "walled", json!({"status": "idle"}));
    finished(&sandbox, 5, 6, "blocked");
    record(&sandbox, 6, "half", json!({}));
    finished(&sandbox, 6, 7, "in_progress");
    record(&sandbox, 7, "mute", json!({}));
    turn(&sandbox, 7, 8, "All good.");
    record(&sandbox, 8, "odd", json!({}));
    finished(&sandbox, 8, 9, "finished");
    record(&sandbox, 9, "cut off", json!({}));
    quiet_log(&sandbox, 9, 10);
    record(&sandbox, 10, "errored", json!({}));
    // An error wins over the Turn Status in its text.
    result_log(
        &sandbox,
        10,
        11,
        json!({"type": "result", "subtype": "success", "is_error": true,
               "result": "API Error\n## Turn Status\nStatus: done"}),
    );
    record(
        &sandbox,
        11,
        "settled",
        json!({"status": "failed", "error": "Claude emitted no result event"}),
    );
    quiet_log(&sandbox, 11, 12);
    record(&sandbox, 12, "bare", json!({"status": "failed"}));
    quiet_log(&sandbox, 12, 13);
    record(&sandbox, 13, "silent", alive(&quiet));
    quiet_log(&sandbox, 13, 90);
    record(
        &sandbox,
        14,
        "held",
        json!({"status": "paused", "resume_after": "2099-01-01T02:30:00+02:00"}),
    );
    quiet_log(&sandbox, 14, 180);
    record(
        &sandbox,
        15,
        "stopped",
        json!({"status": "paused", "resume_after": null}),
    );
    quiet_log(&sandbox, 15, 3 * 24 * 60);
    record(&sandbox, 16, "gone", json!({}));

    assert_eq!(
        shown(&sandbox),
        expected(&[
            "running                build  2 min ago   busy",
            "waiting for an answer  build  3 min ago   asks",
            "stuck                  build  6 min ago   walled (the turn ended blocked)",
            "stuck                  build  7 min ago   half (the turn ended unfinished)",
            "stuck                  build  8 min ago   mute (no readable Turn Status)",
            "stuck                  build  9 min ago   odd (no readable Turn Status)",
            "stuck                  build  10 min ago  cut off (Claude emitted no result event)",
            "stuck                  build  11 min ago  errored (Claude turn failed: API Error ## Turn Status Status: done)",
            "stuck                  build  12 min ago  settled (Claude emitted no result event)",
            "stuck                  build  13 min ago  bare (the turn failed)",
            "stuck                  build  1 h ago     silent (no activity for 90 min)",
            "paused                 build  3 h ago     held (resumes 2099-01-01T00:30+00:00)",
            "paused                 build  3 d ago     stopped",
            "stuck                  build  unknown     gone (Claude produced no output)",
            "done                   build  4 min ago   finished",
            "done                   spec   5 min ago   passed on",
        ])
    );
}

#[test]
fn any_sign_of_life_counts_and_zero_turns_the_stall_rule_off() {
    let sandbox = Sandbox::configured("status-stall", "");
    let live = Live::new(&sandbox);
    let stderr = sessions(&sandbox).join(id(2)).join("turn-1.stderr.log");
    let transcript = |n: u32, rest: &str| {
        sandbox
            .root
            .join(format!("claude/projects/p/{}{rest}", id(n)))
    };
    record(&sandbox, 1, "nearly", alive(&live));
    quiet_log(&sandbox, 1, 29);
    let mut with_stderr = alive(&live);
    with_stderr["stderr_path"] = json!(stderr.display().to_string());
    record(&sandbox, 2, "stderr", with_stderr);
    quiet_log(&sandbox, 2, 60);
    write(&stderr, "warning\n");
    age(&stderr, 3);
    for (n, label, path) in [
        (3, "transcript", transcript(3, ".jsonl")),
        (4, "subagent", transcript(4, "/subagents/agent-1.jsonl")),
    ] {
        record(&sandbox, n, label, alive(&live));
        quiet_log(&sandbox, n, 60);
        write(&path, "{}\n");
        age(&path, u64::from(n) + 1);
        if n == 4 {
            // A folder's own time counts too, as it does for `wait`.
            age(path.parent().expect("subagents"), 60);
        }
    }
    record(&sandbox, 5, "limit", alive(&live));
    quiet_log(&sandbox, 5, 30);
    let mut nothing = alive(&live);
    nothing["log_path"] = json!("");
    record(&sandbox, 6, "nothing yet", nothing);

    let rows = [
        "running                build  3 min ago   stderr",
        "running                build  4 min ago   transcript",
        "running                build  5 min ago   subagent",
        "running                build  29 min ago  nearly",
    ];
    let unknown = "running                build  unknown     nothing yet";
    let mut with_limit = rows.to_vec();
    with_limit.push("stuck                  build  30 min ago  limit (no activity for 30 min)");
    with_limit.push(unknown);
    assert_eq!(shown(&sandbox), expected(&with_limit));

    sandbox.write_config("lead: {stall_minutes: 0}\n");
    let mut without = rows.to_vec();
    without.push("running                build  30 min ago  limit");
    without.push(unknown);
    assert_eq!(shown(&sandbox), expected(&without));
}

#[test]
fn without_sessions_it_says_so_and_creates_nothing() {
    let sandbox = Sandbox::configured("status-empty", "");
    assert_eq!(shown(&sandbox), "no sessions\n");
    assert!(!sandbox.project.join(".featuresmith/state").exists());

    fs::create_dir_all(sessions(&sandbox)).expect("folder");
    assert_eq!(shown(&sandbox), "no sessions\n");
    assert_eq!(fs::read_dir(sessions(&sandbox)).expect("folder").count(), 0);
}

#[test]
fn only_the_five_newest_done_sessions_are_shown_after_all_others() {
    let sandbox = Sandbox::configured("status-limit", "");
    // Started in the reverse order of when they finished: the finish decides.
    for n in 1..=5 {
        record(&sandbox, n, &format!("done {n}"), json!({}));
        finished(&sandbox, n, u64::from(n), "done");
    }
    record(&sandbox, 20, "old question", json!({}));
    finished(&sandbox, 20, 500, "needs_decision");
    let mut lines = vec![
        "waiting for an answer  build  8 h ago     old question",
        "done                   build  1 min ago   done 1",
        "done                   build  2 min ago   done 2",
        "done                   build  3 min ago   done 3",
        "done                   build  4 min ago   done 4",
        "done                   build  5 min ago   done 5",
    ];
    assert_eq!(shown(&sandbox), expected(&lines));

    record(&sandbox, 6, "done 6", json!({}));
    finished(&sandbox, 6, 6, "done");
    lines.push("1 older done session not shown");
    assert_eq!(shown(&sandbox), expected(&lines));

    record(&sandbox, 7, "done 7", json!({}));
    finished(&sandbox, 7, 7, "done");
    lines.pop();
    lines.push("2 older done sessions not shown");
    assert_eq!(shown(&sandbox), expected(&lines));
}

#[test]
fn text_from_records_and_agents_stays_on_one_short_safe_line() {
    let sandbox = Sandbox::configured("status-unsafe", "");
    let label = "a\nb\r\nc\u{1b}[31mred\u{7}\td\u{9b}e\u{85}f\u{2028}g\u{2029}h\u{202e}i\u{2066}j\u{200f}k é";
    record(
        &sandbox,
        1,
        label,
        json!({"status": "failed", "error": format!("bad\n\u{1b}]0;title\u{7}{}", "x".repeat(200)),
               "agent": "bu\nild-and-more"}),
    );
    quiet_log(&sandbox, 1, 1);
    record(
        &sandbox,
        2,
        &"é".repeat(100),
        json!({"status": "paused", "resume_after": "soon\n\u{1b}[2J"}),
    );
    quiet_log(&sandbox, 2, 2);

    let out = shown(&sandbox);
    let reason = format!("bad ]0;title {}...", "x".repeat(64));
    assert_eq!(
        out,
        expected(&[
            &format!(
                "stuck                  bu...  1 min ago   a b c [31mred d e f g h i j k é ({reason})"
            ),
            &format!(
                "paused                 build  2 min ago   {}... (resumes soon [2J)",
                "é".repeat(57)
            ),
        ])
    );
}

/// A new folder of this test's own with no project above it; removed when the test ends.
struct Outside(PathBuf);

impl Outside {
    fn new() -> Self {
        let nanos = SystemTime::UNIX_EPOCH.elapsed().expect("clock").as_nanos();
        let name = format!("featuresmith-status-{}-{nanos}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).expect("folder");
        Self(path.canonicalize().expect("path"))
    }
}

impl Drop for Outside {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_project_is_found_from_a_subfolder_and_problems_exit_2() {
    let sandbox = Sandbox::configured("status-find", "");
    let below = sandbox.project.join("a/b");
    fs::create_dir_all(&below).expect("folder");
    let from = |folder: &Path, args: &[&str]| {
        finish(sandbox.command(PROGRAM).args(args).current_dir(folder), "")
    };
    let found = from(&below, &["status"]);
    assert_eq!(
        (found.status.code(), text(&found.stdout).as_str()),
        (Some(0), "no sessions\n")
    );

    // Outside the build folder, which may lie inside a project of its own.
    let outside = Outside::new();
    let plain = outside.0.join("plain");
    let bare = outside.0.join("bare");
    fs::create_dir_all(&plain).expect("folder");
    sandbox.git_init(&bare);
    let missing = sandbox.root.join("missing").display().to_string();
    let refused = |folder: &Path, args: &[&str], why: &str| {
        let done = finish(
            sandbox
                .command(PROGRAM)
                .args(args)
                .current_dir(folder)
                .env("GIT_CEILING_DIRECTORIES", &outside.0),
            "",
        );
        let error = text(&done.stderr);
        assert_eq!(done.status.code(), Some(2), "{error}");
        assert_eq!(text(&done.stdout), "");
        assert!(
            error.starts_with("featuresmith status: ") && error.contains(why),
            "{error}"
        );
    };
    refused(&plain, &["status"], "is not a git repository");
    refused(&bare, &["status"], "No Featuresmith config at");
    refused(
        &below,
        &["status", "--project", &missing],
        "No Featuresmith config at",
    );

    sandbox.write_config("lead: {stall_minutes: -1}\n");
    refused(&below, &["status"], "lead.stall_minutes must be");
}

/// Every file and folder below `root`, with its contents and modification time.
fn everything(root: &Path) -> BTreeMap<PathBuf, (Option<Vec<u8>>, SystemTime)> {
    featuresmith::fsx::walk(root)
        .into_iter()
        .chain([PathBuf::new()])
        .map(|relative| {
            let path = root.join(&relative);
            let meta = path.symlink_metadata().expect("metadata");
            let content = meta.is_file().then(|| fs::read(&path).expect("read"));
            (relative, (content, meta.modified().expect("time")))
        })
        .collect()
}

#[test]
fn looking_changes_nothing_and_signals_nothing() {
    let sandbox = Sandbox::configured("status-read-only", "");
    let mut live = Live::new(&sandbox);
    // Ended turns whose records still say `running`: `list_sessions` would rewrite these.
    record(&sandbox, 1, "unsettled", json!({}));
    finished(&sandbox, 1, 1, "done");
    record(&sandbox, 2, "unsettled failure", json!({}));
    quiet_log(&sandbox, 2, 2);
    record(&sandbox, 3, "silent", alive(&live));
    quiet_log(&sandbox, 3, 90);

    let before = everything(&sandbox.root);
    let out = shown(&sandbox);
    assert_eq!(out.lines().count(), 3, "{out}");
    let after = everything(&sandbox.root);
    assert_eq!(before, after);
    assert!(!sessions(&sandbox).join(".lock").exists());
    assert!(
        live.0.try_wait().expect("child").is_none(),
        "it was signalled"
    );
}

#[test]
fn it_reads_what_a_real_session_leaves_behind() {
    let sandbox = Sandbox::configured("status-real", "");
    let rendered = finish(
        sandbox
            .command(PROGRAM)
            .args(["render", "--project"])
            .arg(&sandbox.project),
        "",
    );
    assert!(rendered.status.success(), "{}", text(&rendered.stderr));
    let result = json!({"type": "result", "subtype": "success", "is_error": false,
        "result": "## Turn Status\nStatus: needs_decision\nSummary: a choice"});
    write(&sandbox.root.join("fake/0.jsonl"), &format!("{result}\n"));
    let mut server = sandbox.server("lead");
    let started = answer(&server.call(
        "start_session",
        json!({"agent": "spec", "prompt": "go", "label": "CSV export"}),
    ));
    let pid = started["pid"].as_u64().and_then(|p| u32::try_from(p).ok());
    wait_until("the turn to end", || {
        !featuresmith::process::alive(pid, None)
    });
    assert_eq!(
        shown(&sandbox),
        "waiting for an answer  spec   just now    CSV export\n"
    );
}
