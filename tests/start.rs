//! Bare `featuresmith`: setup, the one question, bringing rendered files up to date, starting.

mod support;

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Output, Stdio};

use serde_json::{Value, json};
use support::{PROGRAM, Sandbox, executable, finish, text, write};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn project(name: &str, folder: &str) -> Sandbox {
    let sandbox = Sandbox::with_project(name, folder);
    sandbox.git_init(&sandbox.project);
    sandbox
}

fn featuresmith(sandbox: &Sandbox, args: &[&str]) -> Output {
    finish(
        sandbox
            .command(PROGRAM)
            .args(args)
            .current_dir(&sandbox.project),
        "",
    )
}

fn config(sandbox: &Sandbox) -> PathBuf {
    sandbox.project.join(".featuresmith/config.yml")
}

fn starts(sandbox: &Sandbox) -> usize {
    fs::read_to_string(sandbox.root.join("fake/counter"))
        .map_or(0, |n| n.trim().parse().expect("counter"))
}

/// A project that `featuresmith --yes` has set up and started once.
fn set_up(name: &str) -> Sandbox {
    let sandbox = project(name, "project");
    let done = featuresmith(&sandbox, &["--yes"]);
    assert!(
        done.status.success(),
        "{}{}",
        text(&done.stdout),
        text(&done.stderr)
    );
    sandbox
}

#[test]
fn the_first_run_sets_up_and_starts_claude_in_the_lead_folder() {
    let sandbox = project("start-first", "my project");
    let done = featuresmith(&sandbox, &["--yes", "--", "--model", "a b"]);
    let out = text(&done.stdout);
    assert!(done.status.success(), "{out}{}", text(&done.stderr));
    for expected in [
        "Settings for this project:",
        "name              my project",
        "[  ok] render --check",
        "Starting the agent.",
    ] {
        assert!(out.contains(expected), "{expected:?} not in {out}");
    }
    let seen = fs::read_to_string(sandbox.root.join("fake/invocation-0")).expect("claude ran");
    // Only our own MCP servers, whatever `.mcp.json` the repository has.
    assert!(seen.starts_with("arg: --mcp-config\n"), "{seen}");
    assert!(
        seen.contains("/lead/.mcp.json\n\narg: --strict-mcp-config\n\narg: --setting-sources\n\narg: user,project\n\narg: --model\n\narg: a b\n"),
        "{seen}"
    );
    assert!(
        seen.contains("/my project/.featuresmith/agents/lead\n"),
        "{seen}"
    );
    assert!(config(&sandbox).is_file());
    assert!(sandbox.project.join(".featuresmith/.gitignore").is_file());
    assert!(!sandbox.project.join(".featuresmith/start").exists());
    let trusted = fs::read_to_string(sandbox.root.join("claude/.claude.json")).expect("trust");
    assert!(trusted.contains("my project"));

    // The next run goes straight to claude, also from a folder below the project.
    let sub = sandbox.project.join("src/deep");
    fs::create_dir_all(&sub).expect("folder");
    let again = finish(sandbox.command(PROGRAM).current_dir(&sub), "");
    assert!(again.status.success());
    assert_eq!(
        (text(&again.stdout), text(&again.stderr)),
        (String::new(), String::new())
    );
    assert_eq!(starts(&sandbox), 2);
}

#[test]
fn setup_stops_with_a_clear_message_when_it_cannot_go_on() {
    let sandbox = project("start-stops", "project");
    let fails = |output: Output, message: &str| {
        assert_eq!(output.status.code(), Some(1), "{}", text(&output.stdout));
        assert!(
            text(&output.stderr).contains(message),
            "{}",
            text(&output.stderr)
        );
        assert!(!sandbox.project.join(".featuresmith").exists());
        assert!(!sandbox.root.join("claude/.claude.json").exists());
    };
    fails(featuresmith(&sandbox, &[]), "pass `--yes`");
    fails(featuresmith(&sandbox, &["setup"]), "this is not a terminal");
    let plain = sandbox.root.join("plain");
    fs::create_dir_all(&plain).expect("folder");
    fails(
        finish(
            sandbox.command(PROGRAM).arg("--yes").current_dir(&plain),
            "",
        ),
        "not a git repository",
    );
    fs::remove_file(sandbox.root.join("bin/claude")).expect("remove");
    fails(
        featuresmith(&sandbox, &["--yes"]),
        "Claude Code (`claude`) is not on PATH",
    );
}

fn stamp(sandbox: &Sandbox) -> PathBuf {
    sandbox.project.join(".featuresmith/agents/version.json")
}

fn set_stamp(sandbox: &Sandbox, version: &str, program: &str) {
    write(
        &stamp(sandbox),
        &json!({"version": version, "program": program}).to_string(),
    );
}

fn read_stamp(sandbox: &Sandbox) -> Value {
    serde_json::from_str(&fs::read_to_string(stamp(sandbox)).expect("stamp")).expect("JSON")
}

#[test]
fn files_from_an_older_version_are_rendered_again_before_the_start() {
    let sandbox = set_up("start-rerender");
    let lead = sandbox.project.join(".featuresmith/agents/lead/CLAUDE.md");
    let state = sandbox
        .project
        .join(".featuresmith/state/lead/sessions/a.json");
    write(
        &state,
        r#"{"session_id": "a", "status": "running", "pid": 999999999}"#,
    );
    let kept = (
        fs::read(config(&sandbox)).expect("config"),
        fs::read(&state).expect("state"),
    );
    let line = |from: &str| {
        format!("featuresmith: updated the agent files from {from} to version {VERSION}.\n")
    };

    write(&lead, "old text");
    set_stamp(&sandbox, "0.3.9", PROGRAM);
    write(&sandbox.project.join(".featuresmith/start"), "#!/bin/sh\n");
    let done = featuresmith(&sandbox, &[]);
    assert_eq!(text(&done.stderr), line("version 0.3.9"));
    assert_ne!(fs::read_to_string(&lead).expect("lead"), "old text");
    assert_eq!(read_stamp(&sandbox)["version"], VERSION);
    assert!(!sandbox.project.join(".featuresmith/start").exists());
    assert_eq!(
        kept,
        (
            fs::read(config(&sandbox)).expect("config"),
            fs::read(&state).expect("state")
        )
    );

    set_stamp(&sandbox, VERSION, "/nowhere/featuresmith");
    let gone = featuresmith(&sandbox, &[]);
    assert_eq!(
        text(&gone.stderr),
        line("a program that is gone (/nowhere/featuresmith)")
    );

    fs::remove_file(stamp(&sandbox)).expect("remove");
    let unknown = featuresmith(&sandbox, &[]);
    assert_eq!(text(&unknown.stderr), line("an earlier version"));

    // Neither the same version nor a newer one is touched.
    for version in [VERSION, "99.0.0"] {
        set_stamp(&sandbox, version, PROGRAM);
        write(&lead, "old text");
        let done = featuresmith(&sandbox, &[]);
        assert_eq!(text(&done.stderr), "");
        assert_eq!(fs::read_to_string(&lead).expect("lead"), "old text");
    }
    assert_eq!(starts(&sandbox), 6);
}

#[test]
fn nothing_is_rendered_while_a_session_runs() {
    let sandbox = set_up("start-running");
    write(
        &sandbox
            .project
            .join(".featuresmith/state/lead/sessions/a.json"),
        &json!({"session_id": "a", "status": "running", "pid": std::process::id()}).to_string(),
    );
    set_stamp(&sandbox, "0.0.1", PROGRAM);
    let done = featuresmith(&sandbox, &[]);
    assert!(done.status.success());
    assert!(
        text(&done.stderr)
            .contains("a spec or build session is running; starting without updating")
    );
    assert_eq!(read_stamp(&sandbox)["version"], "0.0.1");
    assert_eq!(starts(&sandbox), 2);
}

#[test]
fn a_failed_render_keeps_the_old_files_while_their_program_exists() {
    let sandbox = set_up("start-failed-render");
    let blocked = sandbox.project.join(".featuresmith/agents/spec/CLAUDE.md");
    fs::remove_file(&blocked).expect("remove");
    fs::create_dir(&blocked).expect("folder");

    set_stamp(&sandbox, "0.0.1", PROGRAM);
    let done = featuresmith(&sandbox, &[]);
    assert!(done.status.success(), "{}", text(&done.stderr));
    assert!(
        text(&done.stderr).contains("starting with the old ones"),
        "{}",
        text(&done.stderr)
    );
    assert_eq!(starts(&sandbox), 2);

    set_stamp(&sandbox, "0.0.1", "/nowhere/featuresmith");
    let done = featuresmith(&sandbox, &[]);
    assert_eq!(done.status.code(), Some(1));
    assert!(text(&done.stderr).contains("could not update the agent files"));
    assert_eq!(starts(&sandbox), 2);
}

/// Run the program on a pseudo-terminal and type `input`. Returns the exit code and the screen.
fn on_a_terminal(
    sandbox: &Sandbox,
    args: &[&str],
    editor: Option<&str>,
    input: &str,
) -> (i32, String) {
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).expect("pty");
    grantpt(&master).expect("grantpt");
    unlockpt(&master).expect("unlockpt");
    let name = ptsname(&master, Vec::new()).expect("ptsname");
    let slave = File::options()
        .read(true)
        .write(true)
        .open(name.to_str().expect("path"))
        .expect("slave");
    let mut command = sandbox.command(PROGRAM);
    command
        .args(args)
        .current_dir(&sandbox.project)
        .stdin(Stdio::from(slave.try_clone().expect("clone")))
        .stdout(Stdio::from(slave.try_clone().expect("clone")))
        .stderr(Stdio::from(slave));
    if let Some(editor) = editor {
        command.env("EDITOR", editor);
    }
    let mut child = command.spawn().expect("start");
    drop(command); // closes this side's copies of the terminal
    let mut master = File::from(master);
    let mut screen = master.try_clone().expect("clone");
    let reader = std::thread::spawn(move || {
        let mut seen = Vec::new();
        let mut part = [0; 4096];
        while let Ok(read @ 1..) = screen.read(&mut part) {
            seen.extend_from_slice(&part[..read]);
        }
        String::from_utf8_lossy(&seen).replace("\r\n", "\n")
    });
    master.write_all(input.as_bytes()).expect("type");
    let started = std::time::Instant::now();
    while child.try_wait().expect("child").is_none() && started.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let stuck = child.try_wait().expect("child").is_none();
    if stuck {
        let _ = child.kill();
    }
    let code = child.wait().expect("child").code().unwrap_or(-1);
    let seen = reader.join().expect("reader");
    assert!(!stuck, "still waiting: {seen}");
    (code, seen)
}

/// A repository whose stage is clear, so there is exactly one question.
fn deployed(name: &str) -> Sandbox {
    let sandbox = project(name, "project");
    write(&sandbox.project.join("CHANGELOG.md"), "# 1.0.0\n");
    let tag = |args: &[&str]| {
        let done = sandbox
            .command("git")
            .arg("-C")
            .arg(&sandbox.project)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.test"])
            .args(args)
            .status()
            .expect("git");
        assert!(done.success());
    };
    tag(&["commit", "-q", "--allow-empty", "-m", "first"]);
    tag(&["tag", "v1.0.0"]);
    sandbox
}

#[test]
fn enter_accepts_the_settings_after_the_trust_change_is_explained() {
    let sandbox = deployed("ask-yes");
    let (code, screen) = on_a_terminal(&sandbox, &["setup"], None, "maybe\n\n");
    assert_eq!(code, 0, "{screen}");
    for expected in [
        "also marks this repository as a trusted folder",
        ".claude.json",
        "Use these settings? [Y/n/edit]",
        "Answer y, n or edit.",
        "Start the agent with `featuresmith`",
    ] {
        assert!(screen.contains(expected), "{expected:?} not in {screen}");
    }
    assert!(!screen.contains("Stage?"), "{screen}");
    assert!(config(&sandbox).is_file());
    assert!(sandbox.root.join("claude/.claude.json").is_file());
    assert_eq!(starts(&sandbox), 0, "setup does not start the agent");
}

#[test]
fn a_worktree_names_its_main_checkout_before_trusting_it() {
    let mut sandbox = deployed("ask-worktree");
    let main = sandbox.project.clone();
    let linked = sandbox.root.join("linked");
    let done = sandbox
        .command("git")
        .arg("-C")
        .arg(&main)
        .args(["worktree", "add", "-q", "--detach"])
        .arg(&linked)
        .status()
        .expect("git");
    assert!(done.success());
    sandbox.project = linked;
    let (_, screen) = on_a_terminal(&sandbox, &["setup"], None, "n\n");
    let expected = format!("It trusts this folder too: {}", main.display());
    assert!(screen.contains(&expected), "{screen}");
    assert!(screen.contains("none (`edit` can name some"), "{screen}");
}

#[test]
fn no_changes_nothing() {
    let sandbox = deployed("ask-no");
    let (code, screen) = on_a_terminal(&sandbox, &[], None, "n\n");
    assert_eq!(code, 1, "{screen}");
    assert!(screen.contains("Nothing was changed."));
    assert!(!sandbox.project.join(".featuresmith").exists());
    assert!(!sandbox.root.join("claude/.claude.json").exists());
    assert_eq!(starts(&sandbox), 0);
}

#[test]
fn edit_without_an_editor_writes_the_file_and_names_it() {
    let sandbox = deployed("ask-edit-path");
    let (code, screen) = on_a_terminal(&sandbox, &[], None, "edit\n");
    assert_eq!(code, 0, "{screen}");
    assert!(
        screen.contains(&format!("Edit {} and then run", config(&sandbox).display())),
        "{screen}"
    );
    assert!(config(&sandbox).is_file());
    assert!(!sandbox.project.join(".featuresmith/agents").exists());
    assert!(!sandbox.root.join("claude/.claude.json").exists());
}

#[test]
fn edit_opens_the_editor_and_auto_trust_false_is_honoured() {
    let sandbox = deployed("ask-edit");
    let editor = sandbox.root.join("bin/editor");
    executable(
        &editor,
        "#!/bin/sh\nsed 's/^auto_trust: true /auto_trust: false/' \"$1\" > \"$1.new\"\nmv \"$1.new\" \"$1\"\n",
    );
    let (code, screen) = on_a_terminal(&sandbox, &["setup"], Some("editor"), "e\ny\n");
    assert_eq!(code, 0, "{screen}");
    assert!(screen.contains("auto_trust is false, so"), "{screen}");
    assert!(!sandbox.root.join("claude/.claude.json").exists());
    assert!(
        sandbox
            .project
            .join(".featuresmith/agents/lead/CLAUDE.md")
            .is_file()
    );
}

#[test]
fn the_stage_is_asked_only_when_it_cannot_be_detected() {
    // A release tag and a README that says otherwise: neither answer is clear.
    let sandbox = deployed("ask-stage");
    write(
        &sandbox.project.join("README.md"),
        "This project is not released yet.\n",
    );
    let (code, screen) = on_a_terminal(&sandbox, &["setup"], None, "later\npre\ny\n");
    assert_eq!(code, 0, "{screen}");
    assert!(
        screen.contains("Stage? [production/pre_production]"),
        "{screen}"
    );
    assert!(
        screen.contains("Answer production or pre_production."),
        "{screen}"
    );
    let written = fs::read_to_string(config(&sandbox)).expect("config");
    assert!(written.contains("stage: pre_production"), "{written}");
}

#[test]
fn an_existing_config_is_shown_and_kept() {
    let sandbox = project("ask-existing", "project");
    write(
        &config(&sandbox),
        "project_name: Mine\ntools: {playwright: false}\n",
    );
    let done = featuresmith(&sandbox, &["--yes"]);
    assert!(done.status.success(), "{}", text(&done.stderr));
    assert!(text(&done.stdout).contains("(from the existing config)"));
    assert_eq!(
        fs::read_to_string(config(&sandbox)).expect("config"),
        "project_name: Mine\ntools: {playwright: false}\n"
    );
    assert_eq!(starts(&sandbox), 1);
}

#[test]
fn a_missing_git_identity_is_named_with_the_commands() {
    let sandbox = project("no-identity", "project");
    let done = featuresmith(&sandbox, &["--yes"]);
    let out = text(&done.stdout);
    for expected in [
        "[warn] git identity: not set",
        "git config --global user.name",
        "git config --global user.email",
    ] {
        assert!(out.contains(expected), "{expected:?} not in {out}");
    }

    write(
        &sandbox.root.join("home/.gitconfig"),
        "[user]\n\tname = Ada\n\temail = ada@example.test\n",
    );
    let out = text(&featuresmith(&sandbox, &["doctor"]).stdout);
    assert!(!out.contains("git identity"), "{out}");
}

#[test]
fn setup_does_not_write_the_identity_into_the_committed_config() {
    let sandbox = project("identity-private", "project");
    write(
        &sandbox.root.join("home/.gitconfig"),
        "[user]\n\tname = Ada\n\temail = ada@example.test\n",
    );
    assert!(featuresmith(&sandbox, &["--yes"]).status.success());
    let written = fs::read_to_string(config(&sandbox)).expect("config");
    assert!(
        !written.contains("Ada") && !written.contains("ada@"),
        "{written}"
    );
    assert!(written.contains("commit_name: null"), "{written}");
}

#[test]
fn the_question_says_that_sessions_run_without_permission_prompts() {
    let sandbox = deployed("ask-warning");
    let (_, screen) = on_a_terminal(&sandbox, &["setup"], None, "n\n");
    for expected in [
        "permission prompts switched off",
        "deny rules",
        "no sandbox",
        "code you trust",
    ] {
        assert!(screen.contains(expected), "{expected:?} not in {screen}");
    }
}

#[test]
fn no_after_edit_says_what_was_written() {
    let sandbox = deployed("ask-edit-no");
    let editor = sandbox.root.join("bin/editor");
    executable(&editor, "#!/bin/sh\nexit 0\n");
    let (code, screen) = on_a_terminal(&sandbox, &["setup"], Some("editor"), "e\nn\n");
    assert_eq!(code, 1, "{screen}");
    let expected = format!("{} was written; nothing else", config(&sandbox).display());
    assert!(screen.contains(&expected), "{screen}");
    assert!(!screen.contains("Nothing was changed."), "{screen}");
}
