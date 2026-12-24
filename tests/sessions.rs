//! Sessions as processes, and several programs writing the same files at once.

mod support;

use std::path::PathBuf;

use serde_json::{Value, json};
use support::{PROGRAM, Sandbox, Server, Sessions, answer, finish, text, wait_until, write};

fn rendered(name: &str) -> Sandbox {
    let sandbox = Sandbox::configured(name, "");
    let done = finish(
        sandbox
            .command(support::PROGRAM)
            .args(["render", "--project"])
            .arg(&sandbox.project),
        "",
    );
    assert!(done.status.success(), "{}", text(&done.stderr));
    sandbox
}

fn start(server: &mut Server, prompt: &str) -> Value {
    answer(&server.call(
        "start_session",
        json!({"agent": "spec", "prompt": prompt, "label": "x"}),
    ))
}

fn record_path(sandbox: &Sandbox, id: &str) -> PathBuf {
    sandbox
        .project
        .join(format!(".featuresmith/state/lead/sessions/{id}.json"))
}

fn record(sandbox: &Sandbox, id: &str) -> Value {
    let text = std::fs::read_to_string(record_path(sandbox, id)).expect("record");
    serde_json::from_str(&text).expect("record is JSON")
}

#[cfg(target_os = "linux")]
fn session_and_group(pid: u64) -> (u64, u64) {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).expect("stat");
    let fields: Vec<&str> = stat
        .rsplit_once(')')
        .expect("stat")
        .1
        .split_whitespace()
        .collect();
    (
        fields[3].parse().expect("session"),
        fields[2].parse().expect("group"),
    )
}

#[test]
fn a_session_is_its_own_detached_process_with_the_expected_arguments() {
    let sandbox = rendered("sessions-detached");
    write(&sandbox.root.join("fake/0.sleep"), "30\n");
    let mut server = sandbox.server("lead");
    let mut guard = Sessions {
        server: &mut server,
        ids: Vec::new(),
    };
    let started = start(guard.server, "-do the thing");
    let id = started["session_id"].as_str().expect("id").to_string();
    guard.ids.push(id.clone());
    let pid = started["pid"].as_u64().expect("pid");
    assert_eq!(started["status"], "running");

    #[cfg(target_os = "linux")]
    assert_eq!(session_and_group(pid), (pid, pid));

    let invocation = sandbox.root.join("fake/invocation-0");
    wait_until("the fake claude", || {
        std::fs::read_to_string(&invocation).is_ok_and(|t| t.contains("stdin:"))
    });
    let seen = std::fs::read_to_string(invocation).expect("invocation");
    for expected in [
        "arg: -p\n",
        "arg: \n-do the thing\n",
        // Without these, a `.mcp.json` in the repository starts its programs.
        "arg: --strict-mcp-config\n\narg: --mcp-config\n",
        "/.featuresmith/agents/spec/.mcp.json\n",
        // Nor may its `.claude/settings.local.json` bring hooks.
        "arg: --setting-sources\n\narg: user,project\n",
        "arg: --output-format\n",
        "arg: stream-json\n",
        "arg: --verbose\n",
        "arg: --permission-mode\n",
        "arg: --permission-mode\n\narg: auto\n",
        "arg: --session-id\n",
        &format!("arg: {id}\n"),
        "/.featuresmith/agents/spec\n",
        "bg_ceiling: 0\n",
        "stdin: \n",
    ] {
        assert!(seen.contains(expected), "{expected:?} not in {seen:?}");
    }
    assert_eq!(record(&sandbox, &id)["pid"].as_u64(), Some(pid));

    // Another process sees the session running.
    let listed = answer(&sandbox.server("lead").call("list_sessions", json!({})));
    assert_eq!(listed["sessions"][0]["status"], "running");

    let refused = answer(&guard.server.call(
        "resume_session",
        json!({"session_id": id, "message": "more"}),
    ));
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|e| e.contains("still running")),
        "{refused}"
    );
}

#[test]
fn a_terminal_with_another_language_and_time_zone_sees_the_session_running() {
    let sandbox = rendered("sessions-elsewhere");
    write(&sandbox.root.join("fake/0.sleep"), "30\n");
    let mut server = sandbox.server("lead");
    let mut guard = Sessions {
        server: &mut server,
        ids: Vec::new(),
    };
    let id = start(guard.server, "go")["session_id"].clone();
    guard.ids.push(id.as_str().expect("id").to_string());
    let mut status = sandbox.command(PROGRAM);
    status
        .args(["status", "--project"])
        .arg(&sandbox.project)
        .env("TZ", "Asia/Dhaka")
        .env("LC_ALL", "de_DE.UTF-8");
    let seen = text(&finish(&mut status, "").stdout);
    assert!(seen.starts_with("running "), "{seen}");
}

#[test]
fn a_recycled_pid_is_never_signalled() {
    let sandbox = rendered("sessions-recycled");
    write(&sandbox.root.join("fake/0.sleep"), "30\n");
    let mut server = sandbox.server("lead");
    let started = start(&mut server, "go");
    let id = started["session_id"].as_str().expect("id").to_string();
    let pid = started["pid"].as_u64().expect("pid");

    // The same PID with another start time is some other process.
    let mut changed = record(&sandbox, &id);
    let ticks = changed["pid_start_ticks"].as_u64().expect("ticks");
    changed["pid_start_ticks"] = json!(1);
    write(&record_path(&sandbox, &id), &changed.to_string());
    let refused = answer(&server.call("pause_session", json!({"session_id": id})));
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|e| e.contains("not running")),
        "{refused}"
    );
    let pid32 = u32::try_from(pid).expect("pid");
    assert!(
        featuresmith::process::alive(Some(pid32), Some(ticks)),
        "it was signalled"
    );

    // With its real identity back it can be paused, and only then does it stop.
    let mut restored = record(&sandbox, &id);
    restored["status"] = json!("running");
    restored["pid_start_ticks"] = json!(ticks);
    write(&record_path(&sandbox, &id), &restored.to_string());
    let paused = answer(&server.call("pause_session", json!({"session_id": id})));
    assert_eq!(paused["status"], "paused", "{paused}");
    wait_until("the process to stop", || {
        !featuresmith::process::alive(Some(pid32), Some(ticks))
    });
}

#[test]
fn an_agent_folder_that_is_missing_names_render() {
    let sandbox = Sandbox::configured("sessions-missing-root", "");
    let mut server = sandbox.server("lead");
    let refused = start(&mut server, "go");
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|e| e.contains("featuresmith render")),
        "{refused}"
    );
    assert!(!sandbox.root.join("fake/invocation-0").exists());
}

/// Run `work` once in each of `count` threads, all starting together.
fn together(count: usize, work: impl Fn(usize) + Sync) {
    let barrier = std::sync::Barrier::new(count);
    std::thread::scope(|scope| {
        for n in 0..count {
            let (barrier, work) = (&barrier, &work);
            scope.spawn(move || {
                barrier.wait();
                work(n);
            });
        }
    });
}

#[test]
fn processes_appending_to_one_chat_lose_nothing() {
    let sandbox = Sandbox::configured("concurrent-chat", "");
    let created = answer(&sandbox.server("build").call(
        "create_build_workitem",
        json!({"workitem_id": "shared", "title": "Shared", "scope_body": "Scope"}),
    ));
    assert_eq!(created["ok"], true, "{created}");
    together(4, |worker| {
        let mut server = sandbox.server("build");
        for n in 0..10 {
            let done = answer(&server.call(
                "append_build_chat",
                json!({"workitem_id": "shared", "author": format!("w{worker}"),
                       "message": format!("message {worker}-{n}")}),
            ));
            assert_eq!(done["ok"], true, "{done}");
        }
    });
    let mut server = sandbox.server("build");
    let count = answer(&server.call("count_build_chats", json!({"workitem_id": "shared"})));
    assert_eq!(count["count"], 40);
    let chat = std::fs::read_to_string(
        sandbox
            .project
            .join(".featuresmith/state/build/workitems/shared/chat.md"),
    )
    .expect("chat");
    for worker in 0..4 {
        for n in 0..10 {
            assert!(chat.contains(&format!("message {worker}-{n}\n")));
        }
    }
}

#[test]
fn processes_registering_at_once_share_one_database() {
    let sandbox = Sandbox::configured("concurrent-registry", "");
    together(6, |worker| {
        let mut server = sandbox.server("build");
        for n in 0..5 {
            let done = answer(&server.call(
                "register_subagent",
                json!({"orchestrator": "build", "workflow_id": "w", "task_id": format!("T{n}"),
                       "role": "planner", "agent_id": format!("agent{worker}x{n}")}),
            ));
            assert_eq!(done["registered"], true, "{done}");
        }
    });
    let db =
        rusqlite::Connection::open(sandbox.project.join(".featuresmith/state/registry.sqlite3"))
            .expect("open");
    let count = |sql: &str| {
        db.query_row(sql, [], |row| row.get::<_, i64>(0))
            .expect("count")
    };
    assert_eq!(count("SELECT count(*) FROM subagent_slots"), 30);
    // One owner per slot, however the writers interleaved.
    assert_eq!(
        count("SELECT count(*) FROM subagent_slots WHERE state = 'current'"),
        5
    );
}

#[test]
fn processes_starting_sessions_at_once_each_get_a_record() {
    let sandbox = rendered("concurrent-sessions");
    together(4, |_| {
        let mut server = sandbox.server("lead");
        let started = start(&mut server, "go");
        assert!(started["session_id"].is_string(), "{started}");
    });
    let listed = answer(&sandbox.server("lead").call("list_sessions", json!({})));
    assert_eq!(
        listed["sessions"].as_array().map(Vec::len),
        Some(4),
        "{listed}"
    );
}

#[test]
fn processes_trusting_different_folders_keep_each_others_entries() {
    let sandbox = Sandbox::new("concurrent-trust");
    let projects: Vec<PathBuf> = (0..4).map(|n| sandbox.root.join(format!("p{n}"))).collect();
    for project in &projects {
        std::fs::create_dir_all(project).expect("project");
        sandbox.git_init(project);
        write(
            &project.join(".featuresmith/config.yml"),
            "project_name: P\n",
        );
    }
    write(
        &sandbox.root.join("claude/.claude.json"),
        "{\"theme\": \"dark\"}",
    );
    together(4, |n| {
        let done = finish(
            sandbox
                .command(support::PROGRAM)
                .args(["trust", "--project"])
                .arg(&projects[n]),
            "",
        );
        // A writer that keeps losing says so instead of pretending.
        assert!(
            done.status.success() || text(&done.stderr).contains("kept overwriting"),
            "{}",
            text(&done.stderr)
        );
    });
    let after = std::fs::read_to_string(sandbox.root.join("claude/.claude.json")).expect("file");
    let after: Value = serde_json::from_str(&after).expect("the file stays valid JSON");
    assert_eq!(after["theme"], "dark");
}

#[test]
fn a_server_ends_cleanly_when_its_client_goes_away() {
    let sandbox = Sandbox::configured("serve-close", "");
    let start = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","#,
        r#""capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        "\n",
    );
    for input in [start, ""] {
        let done = finish(
            sandbox
                .command(support::PROGRAM)
                .args(["serve", "--agent", "lead", "--project"])
                .arg(&sandbox.project),
            input,
        );
        let error = text(&done.stderr);
        assert_eq!((done.status.code(), error.as_str()), (Some(0), ""));
    }
}

/// Processes running in `folder`.
#[cfg(target_os = "linux")]
fn running_in(folder: &std::path::Path) -> Vec<u32> {
    std::fs::read_dir("/proc")
        .expect("proc")
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|pid| std::fs::read_link(format!("/proc/{pid}/cwd")).is_ok_and(|cwd| cwd == folder))
        .collect()
}

#[cfg(target_os = "linux")]
#[test]
fn a_session_that_cannot_be_recorded_is_stopped() {
    use std::os::unix::fs::PermissionsExt;

    let sandbox = rendered("sessions-unrecorded");
    let mut server = sandbox.server("lead");
    let started = start(&mut server, "first");
    let id = started["session_id"].as_str().expect("id").to_string();
    wait_until("the first turn to end", || {
        let result = answer(&server.call("read_session_result", json!({"session_id": id})));
        result["status"] != "running"
    });

    let root = record_path(&sandbox, &id);
    let root = root.parent().expect("sessions folder");
    let mode = |mode| std::fs::set_permissions(root, std::fs::Permissions::from_mode(mode));
    mode(0o555).expect("read-only");
    write(&sandbox.root.join("fake/1.sleep"), "30\n");
    let resumed = server.call("resume_session", json!({"session_id": id, "message": "on"}));
    mode(0o755).expect("writable again");

    let folder = sandbox.project.join(".featuresmith/agents/spec");
    // The kill is immediate; give the system a moment to take the process away.
    std::thread::sleep(std::time::Duration::from_millis(300));
    let left = running_in(&folder);
    for pid in &left {
        let pid = i32::try_from(*pid)
            .ok()
            .and_then(rustix::process::Pid::from_raw);
        let _ = rustix::process::kill_process(pid.expect("pid"), rustix::process::Signal::KILL);
    }
    assert!(left.is_empty(), "still running: {left:?}");
    assert!(
        resumed.to_string().contains("so it was stopped"),
        "{resumed}"
    );
}

#[test]
fn a_result_with_half_a_character_is_still_a_result() {
    let sandbox = rendered("sessions-surrogate");
    write(
        &sandbox.root.join("fake/0.jsonl"),
        concat!(
            r#"{"type":"result","subtype":"success","is_error":false,"#,
            r###""result":"## Turn Status\nStatus: done\nSummary: cut \ud83d"}"###,
            "\n"
        ),
    );
    let mut server = sandbox.server("lead");
    let started = start(&mut server, "go");
    let id = started["session_id"].as_str().expect("id").to_string();
    let mut result = Value::Null;
    wait_until("the turn to end", || {
        result = answer(&server.call("read_session_result", json!({"session_id": id})));
        result["status"] != "running"
    });
    assert_eq!(result["status"], "idle", "{result}");
    assert_eq!(result["turn_status"]["status"], "done", "{result}");
}

#[test]
fn a_session_that_did_not_get_auto_mode_says_what_to_do() {
    let sandbox = rendered("sessions-no-auto");
    write(
        &sandbox.root.join("fake/0.jsonl"),
        "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"__SID__\",\"permissionMode\":\"default\"}\n\
         {\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"Denied.\"}\n",
    );
    let mut server = sandbox.server("lead");
    let id = start(&mut server, "go")["session_id"].clone();
    let mut listed = Value::Null;
    wait_until("the turn to end", || {
        listed = answer(&server.call("read_session_result", json!({"session_id": id})));
        listed["status"] == "failed"
    });
    let text = listed.to_string();
    assert!(text.contains("did not allow auto mode"), "{text}");
}

#[test]
fn bypass_is_passed_on_and_is_a_risk_to_accept() {
    let sandbox = Sandbox::configured("sessions-bypass", "permissions: bypass\n");
    let config = featuresmith::config::load(&sandbox.project).expect("config");
    let risks = featuresmith::guard::risks(&config);
    assert!(
        risks
            .iter()
            .any(|risk| risk.starts_with("permissions: bypass")),
        "{risks:?}"
    );
    assert!(
        sandbox
            .run(&[
                "render",
                "--project",
                &sandbox.project.display().to_string()
            ])
            .status
            .success()
    );
    let mut server = sandbox.server("lead");
    start(&mut server, "go");
    let invocation = sandbox.root.join("fake/invocation-0");
    wait_until("the fake claude", || {
        std::fs::read_to_string(&invocation).is_ok_and(|t| t.contains("arg: bypassPermissions\n"))
    });
}
