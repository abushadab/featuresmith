//! What `trust` does to Claude Code's settings file.

mod support;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Output;

use serde_json::{Value, json};
use support::{PROGRAM, Sandbox, finish, text, write};

fn trust(sandbox: &Sandbox, project: &Path) -> Output {
    finish(
        sandbox
            .command(PROGRAM)
            .args(["trust", "--project"])
            .arg(project),
        "",
    )
}

fn settings(sandbox: &Sandbox) -> PathBuf {
    sandbox.root.join("claude/.claude.json")
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).expect("read")).expect("JSON")
}

fn key(path: &Path) -> String {
    path.display().to_string()
}

fn original() -> Value {
    json!({"numStartups": 12, "theme": "dark",
           "projects": {"/other": {"hasTrustDialogAccepted": false, "allowedTools": ["Read"]}},
           "oauthAccount": {"emailAddress": "someone@example.test"}})
}

#[test]
fn only_the_trust_key_changes_and_the_original_is_backed_up_once() {
    let sandbox = Sandbox::configured("trust-keys", "");
    let file = settings(&sandbox);
    let mut before = original();
    before["projects"][key(&sandbox.project)] = json!({"allowedTools": ["Bash"], "x": 1});
    write(&file, &before.to_string());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).expect("chmod");

    let done = trust(&sandbox, &sandbox.project);
    assert!(done.status.success(), "{}", text(&done.stderr));
    let mut expected = before.clone();
    expected["projects"][key(&sandbox.project)]["hasTrustDialogAccepted"] = json!(true);
    assert_eq!(read(&file), expected);
    assert_eq!(
        fs::metadata(&file).expect("meta").permissions().mode() & 0o777,
        0o640
    );
    let backup = sandbox.root.join("claude/.claude.json.featuresmith-bak");
    assert_eq!(
        fs::read_to_string(&backup).expect("backup"),
        before.to_string()
    );
    let mut names: Vec<String> = fs::read_dir(sandbox.root.join("claude"))
        .expect("folder")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, [".claude.json", ".claude.json.featuresmith-bak"]);

    // A second run writes nothing at all.
    let modified = fs::metadata(&file).expect("meta").modified().expect("time");
    let again = trust(&sandbox, &sandbox.project);
    assert!(text(&again.stdout).contains("already trusted"));
    assert_eq!(
        fs::metadata(&file).expect("meta").modified().expect("time"),
        modified
    );

    // Another project keeps the first backup.
    let other = sandbox.root.join("other");
    fs::create_dir_all(&other).expect("folder");
    sandbox.git_init(&other);
    write(&other.join(".featuresmith/config.yml"), "project_name: O\n");
    assert!(!text(&trust(&sandbox, &other).stdout).contains("backup"));
    assert_eq!(
        fs::read_to_string(&backup).expect("backup"),
        before.to_string()
    );
}

#[test]
fn a_missing_file_is_created_and_a_symlink_stays_a_link() {
    let sandbox = Sandbox::configured("trust-missing", "");
    let file = settings(&sandbox);
    assert!(trust(&sandbox, &sandbox.project).status.success());
    assert_eq!(
        read(&file),
        json!({"projects": {key(&sandbox.project): {"hasTrustDialogAccepted": true}}})
    );
    assert!(
        !sandbox
            .root
            .join("claude/.claude.json.featuresmith-bak")
            .exists()
    );

    let real = sandbox.root.join("dotfiles/claude.json");
    write(&real, "{}");
    fs::remove_file(&file).expect("remove");
    symlink(&real, &file).expect("link");
    assert!(trust(&sandbox, &sandbox.project).status.success());
    assert!(file.is_symlink());
    assert!(read(&real)["projects"][key(&sandbox.project)].is_object());
}

#[test]
fn without_a_config_folder_the_file_is_in_home() {
    let sandbox = Sandbox::configured("trust-home", "");
    let done = finish(
        sandbox
            .command(PROGRAM)
            .env_remove("CLAUDE_CONFIG_DIR")
            .args(["trust", "--project"])
            .arg(&sandbox.project),
        "",
    );
    assert!(done.status.success(), "{}", text(&done.stderr));
    assert!(sandbox.root.join("home/.claude.json").is_file());
    assert!(!settings(&sandbox).exists());
}

#[test]
fn a_file_that_cannot_be_read_as_expected_is_never_overwritten() {
    let sandbox = Sandbox::configured("trust-invalid", "");
    let file = settings(&sandbox);
    for (content, message) in [
        ("{ not json", "not valid JSON"),
        ("[1]", "JSON object"),
        (r#"{"projects": []}"#, "'projects'"),
    ] {
        write(&file, content);
        let done = trust(&sandbox, &sandbox.project);
        let error = text(&done.stderr);
        assert_eq!(done.status.code(), Some(1), "{error}");
        assert_eq!(text(&done.stdout), "");
        assert!(
            error.contains(message) && error.contains("trust dialog"),
            "{error}"
        );
        assert_eq!(fs::read_to_string(&file).expect("read"), content);
    }
    // The doctor reports a broken file as a problem.
    write(&file, "{ broken");
    let checked = finish(
        sandbox
            .command(PROGRAM)
            .args(["doctor", "--project"])
            .arg(&sandbox.project),
        "",
    );
    assert!(
        text(&checked.stdout).contains("[FAIL] workspace trust: "),
        "{}",
        text(&checked.stdout)
    );
}

#[test]
fn an_unwritable_folder_is_an_error() {
    let sandbox = Sandbox::configured("trust-unwritable", "");
    write(&settings(&sandbox), "{}");
    let folder = sandbox.root.join("claude");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).expect("chmod");
    let root_user = fs::write(folder.join("probe"), "x").is_ok();
    let done = trust(&sandbox, &sandbox.project);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).expect("chmod");
    if !root_user {
        assert_eq!(done.status.code(), Some(1));
        assert!(
            text(&done.stderr).contains("Cannot "),
            "{}",
            text(&done.stderr)
        );
        assert_eq!(fs::read_to_string(settings(&sandbox)).expect("read"), "{}");
    }
}

#[test]
fn git_roots_and_the_main_checkout_of_a_worktree_are_trusted() {
    let sandbox = Sandbox::new("trust-roots");
    let main = sandbox.root.join("main");
    fs::create_dir_all(&main).expect("folder");
    sandbox.git_init(&main);
    let git = |args: &[&str]| {
        let done = sandbox
            .command("git")
            .args(["-C"])
            .arg(&main)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.test"])
            .args(args)
            .output()
            .expect("git");
        assert!(done.status.success(), "{}", text(&done.stderr));
    };
    git(&["commit", "-q", "--allow-empty", "-m", "first"]);
    let tree = sandbox.root.join("tree");
    git(&[
        "worktree",
        "add",
        "-q",
        tree.to_str().expect("path"),
        "-b",
        "side",
    ]);
    write(
        &tree.join("sub/.featuresmith/config.yml"),
        "project_name: T\nrepo_root: ../../main\n",
    );

    assert_eq!(
        featuresmith::trust::roots(&main, None),
        std::slice::from_ref(&main)
    );
    let done = trust(&sandbox, &tree.join("sub"));
    assert!(done.status.success(), "{}", text(&done.stderr));
    let projects = read(&settings(&sandbox))["projects"].clone();
    let mut trusted: Vec<&str> = projects
        .as_object()
        .expect("map")
        .keys()
        .map(String::as_str)
        .collect();
    trusted.sort_unstable();
    assert_eq!(trusted, [key(&main), key(&tree)]);

    // A folder outside any repository is its own root.
    let plain = sandbox.root.join("plain");
    write(&plain.join(".featuresmith/config.yml"), "project_name: P\n");
    let done = trust(&sandbox, &plain);
    assert!(text(&done.stdout).contains(&format!("trusted: {}\n", plain.display())));
}

#[test]
fn with_auto_trust_off_nothing_is_written_and_an_untrusted_folder_is_refused() {
    let sandbox = Sandbox::configured("trust-off", "auto_trust: false\n");
    let done = finish(
        sandbox
            .command(PROGRAM)
            .args(["render", "--project"])
            .arg(&sandbox.project),
        "",
    );
    assert!(done.status.success());
    let start = json!({"agent": "spec", "prompt": "go", "label": "x"});
    let mut server = sandbox.server("lead");
    let refused = support::answer(&server.call("start_session", start.clone()));
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|e| e.contains("auto_trust is false")),
        "{refused}"
    );
    assert!(!settings(&sandbox).exists());
    assert!(!sandbox.root.join("fake/invocation-0").exists());

    let accepted =
        json!({"projects": {key(&sandbox.project): {"hasTrustDialogAccepted": true}}}).to_string();
    write(&settings(&sandbox), &accepted);
    let started = support::answer(&server.call("start_session", start));
    assert!(started["session_id"].is_string(), "{started}");
    assert_eq!(
        fs::read_to_string(settings(&sandbox)).expect("read"),
        accepted
    );
}

#[test]
fn what_was_not_changed_is_written_back_as_it_was() {
    let sandbox = Sandbox::configured("trust-exact", "");
    // Half a character, a whole one, an escaped backslash and floats that need every digit.
    let kept = [
        r#""cut": "a\ud83d""#,
        r#""low": "\udc00b""#,
        r#""text": "\\ud83d""#,
        r#""cost": 122.41669999999999"#,
        r#""rate": 2.2250738585072014e-308"#,
        r#""sum": 0.9999999999999999"#,
        r#""more": 965.8545270110527"#,
    ];
    write(
        &settings(&sandbox),
        &format!("{{{}, \"whole\": \"\\ud83d\\ude80\"}}", kept.join(", ")),
    );
    let done = trust(&sandbox, &sandbox.project);
    assert!(done.status.success(), "{}", text(&done.stderr));
    let written = std::fs::read_to_string(settings(&sandbox)).expect("settings");
    for expected in kept {
        assert!(written.contains(expected), "{expected} not in {written}");
    }
    assert!(written.contains('\u{1f680}') && !written.contains('\u{fffd}'));
}

#[test]
fn a_backup_that_cannot_be_completed_is_not_left_behind() {
    let sandbox = Sandbox::configured("trust-half-backup", "");
    let big = format!("{{\"a\": \"{}\"}}", "x".repeat(20_000));
    write(&settings(&sandbox), &big);
    // No file may grow past a few blocks, so the copy stops part of the way, as on a full disk.
    let done = finish(
        sandbox
            .command("sh")
            .args(["-c", "trap '' XFSZ; ulimit -f 4; exec \"$0\" \"$@\""])
            .arg(support::PROGRAM)
            .args(["trust", "--project"])
            .arg(&sandbox.project),
        "",
    );
    assert!(!done.status.success());
    let names: Vec<String> = std::fs::read_dir(sandbox.root.join("claude"))
        .expect("folder")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, [".claude.json"]);
    assert_eq!(
        std::fs::read_to_string(settings(&sandbox)).expect("settings"),
        big
    );
}
