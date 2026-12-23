//! `wait` with a stuck session, and `usage` / `watch-usage` against a local endpoint.

mod support;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::{Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use support::{Sandbox, Server, answer, finish, text, wait_until, write};

const TOKEN: &str = "sk-ant-oat-TEST-TOKEN-never-printed";

fn rendered(name: &str, extra: &str) -> Sandbox {
    let sandbox = Sandbox::configured(name, extra);
    let done = run(&sandbox, &["render"]);
    assert!(done.status.success(), "{}", text(&done.stderr));
    sandbox
}

fn run(sandbox: &Sandbox, args: &[&str]) -> Output {
    finish(
        sandbox
            .command(support::PROGRAM)
            .args(args)
            .arg("--project")
            .arg(&sandbox.project),
        "",
    )
}

/// Start a session whose fake claude just sleeps.
fn sleeper(sandbox: &Sandbox, server: &mut Server, turn: u32, priority: i64) -> String {
    write(&sandbox.root.join(format!("fake/{turn}.sleep")), "60\n");
    let started = answer(&server.call(
        "start_session",
        json!({"agent": "spec", "prompt": "go", "label": "x", "priority": priority}),
    ));
    // The fake counts turns in the order it runs, so wait for this one to take its number.
    let invocation = sandbox.root.join(format!("fake/invocation-{turn}"));
    wait_until("the fake claude", || {
        std::fs::read_to_string(&invocation).is_ok_and(|t| t.contains("stdin:"))
    });
    started["session_id"].as_str().expect("id").to_string()
}

fn status(server: &mut Server, id: &str) -> String {
    let result = answer(&server.call("read_session_result", json!({"session_id": id})));
    result["status"].as_str().unwrap_or_default().to_string()
}

/// Stop the sleeping fakes this test started.
fn stop(server: &mut Server, ids: &[&str]) {
    for id in ids {
        server.call("pause_session", json!({"session_id": id}));
    }
}

#[test]
fn a_session_without_activity_ends_the_wait_with_its_own_code() {
    let sandbox = rendered("wait-stall", "");
    let mut server = sandbox.server("lead");
    let id = sleeper(&sandbox, &mut server, 0, 50);

    let done = run(
        &sandbox,
        &[
            "wait",
            "--session",
            &id,
            "--interval",
            "0.05",
            "--stall-seconds",
            "1",
            "--timeout",
            "20",
        ],
    );
    let out = text(&done.stdout);
    let now = status(&mut server, &id);
    stop(&mut server, &[&id]);

    assert_eq!(done.status.code(), Some(4), "{out}");
    assert!(
        out.starts_with(&format!("{id} STALLED no activity for 0 minutes, log: ")),
        "{out}"
    );
    assert!(out.trim_end().ends_with("turn-1.jsonl"), "{out}");
    assert_eq!(now, "running", "wait must not stop anything");
}

#[test]
fn activity_in_a_subagent_transcript_counts() {
    let sandbox = rendered("wait-subagent", "");
    let mut server = sandbox.server("lead");
    let id = sleeper(&sandbox, &mut server, 0, 50);
    let transcript = sandbox
        .root
        .join(format!("claude/projects/p/{id}/subagents/agent-1.jsonl"));

    let done = std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            for n in 0..30 {
                write(&transcript, &"{}\n".repeat(n + 1));
                std::thread::sleep(Duration::from_millis(150));
            }
        });
        let done = run(
            &sandbox,
            &[
                "wait",
                "--session",
                &id,
                "--interval",
                "0.05",
                "--stall-seconds",
                "2",
                "--timeout",
                "3.5",
            ],
        );
        writer.join().expect("writer");
        done
    });
    stop(&mut server, &[&id]);
    assert_eq!(
        (done.status.code(), text(&done.stdout).as_str()),
        (Some(1), "timeout\n")
    );
}

#[test]
fn a_stall_limit_of_zero_and_time_before_the_wait_do_not_count() {
    use featuresmith::stall::quiet_for;
    let now = SystemTime::now();
    let at = |seconds| now - Duration::from_secs(seconds);
    let limit = Duration::from_secs(60);
    assert_eq!(quiet_for(Some(at(600)), at(600), now, Duration::ZERO), None);
    assert_eq!(quiet_for(Some(at(600)), at(30), now, limit), None);
    assert_eq!(
        quiet_for(None, at(90), now, limit),
        Some(Duration::from_secs(90))
    );
    assert_eq!(
        quiet_for(Some(at(70)), at(90), now, limit),
        Some(Duration::from_secs(70))
    );
}

#[test]
fn without_names_the_first_session_to_finish_is_reported() {
    let sandbox = rendered("wait-any", "");
    let mut server = sandbox.server("lead");
    let slow = sleeper(&sandbox, &mut server, 0, 50);
    write(&sandbox.root.join("fake/1.sleep"), "1\n");
    let quick = answer(&server.call(
        "start_session",
        json!({"agent": "build", "prompt": "go", "label": "y"}),
    ));
    let quick = quick["session_id"].as_str().expect("id").to_string();
    let done = run(&sandbox, &["wait", "--interval", "0.05", "--timeout", "20"]);
    stop(&mut server, &[&slow]);
    assert_eq!(done.status.code(), Some(0));
    assert!(text(&done.stdout).starts_with(&format!("{quick} Status: none (session ")));
}

/// A usage endpoint answering one scripted `(status, body)` per request; the last one repeats.
struct Endpoint {
    url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Endpoint {
    fn new(replies: Vec<(u16, String)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let url = format!(
            "http://{}/api/oauth/usage",
            listener.local_addr().expect("address")
        );
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requests);
        std::thread::spawn(move || {
            for (n, stream) in listener.incoming().flatten().enumerate() {
                let mut reader = BufReader::new(stream);
                let mut head = String::new();
                while reader.read_line(&mut head).is_ok_and(|read| read > 2) {}
                seen.lock().expect("lock").push(head);
                let (code, body) = &replies[n.min(replies.len() - 1)];
                let _ = write!(
                    reader.get_mut(),
                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Self { url, requests }
    }

    fn count(&self) -> usize {
        self.requests.lock().expect("lock").len()
    }
}

fn usage_body(percent: f64, resets: &str) -> String {
    json!({"five_hour": {"utilization": percent, "resets_at": resets},
           "seven_day": {"utilization": 12, "resets_at": Value::Null}})
    .to_string()
}

fn log_in(sandbox: &Sandbox) {
    write(
        &sandbox.root.join("claude/.credentials.json"),
        &json!({"claudeAiOauth": {"accessToken": TOKEN}}).to_string(),
    );
}

fn no_token(output: &Output) {
    assert!(!text(&output.stdout).contains(TOKEN));
    assert!(!text(&output.stderr).contains(TOKEN));
}

const FUTURE: &str = "2099-01-01T00:00:00Z";

#[test]
fn usage_sends_the_token_once_and_prints_the_windows() {
    let sandbox = Sandbox::configured("usage-request", "");
    log_in(&sandbox);
    let endpoint = Endpoint::new(vec![(200, usage_body(42.4, FUTURE))]);
    let done = run(&sandbox, &["usage", "--usage-url", &endpoint.url]);
    no_token(&done);
    assert_eq!(
        text(&done.stdout),
        "5-hour: 42% used, resets 2099-01-01T00:00+00:00\n7-day: 12% used, resets unknown\n"
    );
    let requests = endpoint.requests.lock().expect("lock");
    assert_eq!(requests.len(), 1);
    let head = requests[0].to_lowercase();
    assert!(head.starts_with("get /api/oauth/usage http/1.1"), "{head}");
    assert!(head.contains(&format!("authorization: bearer {}", TOKEN.to_lowercase())));
    assert!(head.contains("anthropic-beta: oauth-2025-04-20"));
}

#[test]
fn no_open_window_is_nothing_used() {
    let sandbox = Sandbox::configured("usage-none", "");
    log_in(&sandbox);
    let body = r#"{"five_hour": null, "seven_day": {"utilization": 87.0, "resets_at": null}}"#;
    let endpoint = Endpoint::new(vec![(200, body.to_string())]);
    let done = run(&sandbox, &["usage", "--usage-url", &endpoint.url]);
    assert_eq!(done.status.code(), Some(0));
    assert_eq!(
        text(&done.stdout),
        "5-hour: 0% used, no window open\n7-day: 87% used, resets unknown\n"
    );
}

#[test]
fn unusable_answers_and_rejected_tokens_are_reported() {
    let sandbox = Sandbox::configured("usage-errors", "");
    log_in(&sandbox);
    for (code, body, message) in [
        (200, "[]", "did not return a JSON object"),
        (200, "{}", "no five_hour utilization"),
        (
            200,
            r#"{"five_hour": {"utilization": "high"}}"#,
            "no five_hour utilization",
        ),
        (200, "not json", "usage endpoint unreachable"),
        (401, "{}", "HTTP 401 (the token was rejected"),
        (500, "{}", "HTTP 500"),
    ] {
        let endpoint = Endpoint::new(vec![(code, body.to_string())]);
        let done = run(&sandbox, &["usage", "--usage-url", &endpoint.url]);
        no_token(&done);
        let out = text(&done.stdout);
        assert_eq!(done.status.code(), Some(1), "{out}");
        assert!(
            out.starts_with("usage: error: ") && out.contains(message),
            "{out}"
        );
    }
}

fn watch(sandbox: &Sandbox, endpoint: &Endpoint, extra: &[&str]) -> Output {
    let mut args = vec![
        "watch-usage",
        "--interval",
        "0.05",
        "--usage-url",
        &endpoint.url,
    ];
    args.extend(extra);
    let done = run(sandbox, &args);
    no_token(&done);
    done
}

#[test]
fn the_lowest_priority_session_is_paused_and_its_reset_reported() {
    let sandbox = rendered("watch-priority", "lead: {usage_threshold: 80}\n");
    log_in(&sandbox);
    let mut server = sandbox.server("lead");
    let high = sleeper(&sandbox, &mut server, 0, 90);
    let low = sleeper(&sandbox, &mut server, 1, 10);
    // A failed check and one below the threshold keep it polling.
    let endpoint = Endpoint::new(vec![
        (500, "{}".to_string()),
        (200, usage_body(79.0, FUTURE)),
        (200, usage_body(81.0, "2020-01-01T00:00:00Z")),
    ]);
    let done = watch(&sandbox, &endpoint, &[]);
    let states = [status(&mut server, &high), status(&mut server, &low)];
    let again = watch(&sandbox, &endpoint, &[]);
    stop(&mut server, &[&high]);

    assert_eq!(
        text(&done.stdout),
        format!("PAUSED {low} at 81%, resets 2020-01-01T00:00+00:00\n")
    );
    assert!(text(&done.stderr).contains("usage check failed: usage endpoint answered HTTP 500"));
    assert_eq!(states, ["running", "paused"]);
    assert_eq!(text(&again.stdout), "RESET\n");
    assert_eq!(endpoint.count(), 3);
}

#[test]
fn equal_priorities_pause_the_most_recent_and_it_waits_for_the_reset() {
    let sandbox = rendered("watch-ties", "");
    log_in(&sandbox);
    let mut server = sandbox.server("lead");
    let first = sleeper(&sandbox, &mut server, 0, 50);
    let second = sleeper(&sandbox, &mut server, 1, 50);
    let endpoint = Endpoint::new(vec![(200, usage_body(76.0, FUTURE))]);
    let done = watch(&sandbox, &endpoint, &["--threshold", "75"]);
    assert_eq!(
        text(&done.stdout),
        format!("PAUSED {second} at 76%, resets 2099-01-01T00:00+00:00\n")
    );
    stop(&mut server, &[&first]);

    // Only a paused session is left, and its reset is far away: it keeps watching.
    let below = Endpoint::new(vec![(200, usage_body(1.0, FUTURE))]);
    let mut child = sandbox
        .command(support::PROGRAM)
        .args([
            "watch-usage",
            "--interval",
            "0.05",
            "--usage-url",
            &below.url,
            "--project",
        ])
        .arg(&sandbox.project)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("watch");
    wait_until("a check", || below.count() >= 1);
    std::thread::sleep(Duration::from_millis(300));
    let running = child.try_wait().expect("child").is_none();
    child.kill().expect("kill");
    let output = child.wait_with_output().expect("wait");
    assert!(running);
    assert_eq!(text(&output.stdout), "");
}

#[test]
fn it_wakes_for_the_reset_however_long_the_interval_is() {
    let sandbox = rendered("watch-wake", "");
    log_in(&sandbox);
    let mut server = sandbox.server("lead");
    sleeper(&sandbox, &mut server, 0, 50);
    let soon = (chrono::Utc::now() + chrono::Duration::seconds(3)).to_rfc3339();
    let endpoint = Endpoint::new(vec![(200, usage_body(99.0, &soon))]);
    assert!(text(&watch(&sandbox, &endpoint, &[]).stdout).starts_with("PAUSED "));
    let started = std::time::Instant::now();
    let done = run(
        &sandbox,
        &[
            "watch-usage",
            "--interval",
            "300",
            "--usage-url",
            &endpoint.url,
        ],
    );
    assert_eq!(text(&done.stdout), "RESET\n");
    assert!(started.elapsed() < Duration::from_secs(30));
}

#[test]
fn nothing_to_watch_and_no_login_end_at_once() {
    let sandbox = rendered("watch-idle", "");
    let endpoint = Endpoint::new(vec![(200, usage_body(99.0, FUTURE))]);
    let idle = watch(&sandbox, &endpoint, &[]);
    assert_eq!(text(&idle.stdout), "IDLE no running or paused sessions\n");

    let mut server = sandbox.server("lead");
    let id = sleeper(&sandbox, &mut server, 0, 50);
    let unavailable = watch(&sandbox, &endpoint, &[]);
    stop(&mut server, &[&id]);
    // Paused by hand: there is no reset to wait for.
    let after_pause = watch(&sandbox, &endpoint, &[]);
    assert_eq!(text(&unavailable.stdout), "usage: unavailable\n");
    assert_eq!(
        text(&after_pause.stdout),
        "IDLE no running or paused sessions\n"
    );
    assert_eq!(endpoint.count(), 0);
}

#[test]
fn time_the_machine_slept_is_not_a_stall() {
    use rustix::process::{Pid, Signal, kill_process};

    let sandbox = rendered("wait-slept", "");
    let mut server = sandbox.server("lead");
    let id = sleeper(&sandbox, &mut server, 0, 50);
    let mut waiting = sandbox
        .command(support::PROGRAM)
        .args(["wait", "--session", &id, "--interval", "0.1"])
        .args(["--stall-seconds", "8", "--project"])
        .arg(&sandbox.project)
        .stdout(Stdio::null())
        .spawn()
        .expect("wait");
    let pid = i32::try_from(waiting.id()).ok().and_then(Pid::from_raw);
    let pid = pid.expect("pid");

    // Stopped for longer than the limit, as the program is while a laptop sleeps.
    std::thread::sleep(Duration::from_secs(1));
    kill_process(pid, Signal::STOP).expect("stop");
    std::thread::sleep(Duration::from_secs(9));
    kill_process(pid, Signal::CONT).expect("continue");
    std::thread::sleep(Duration::from_secs(2));
    let ended = waiting.try_wait().expect("child");

    let _ = waiting.kill();
    let _ = waiting.wait();
    stop(&mut server, &[&id]);
    assert!(ended.is_none(), "wait ended: {ended:?}");
}
