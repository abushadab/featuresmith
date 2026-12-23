//! A cloned project must not run programs or gain permissions on this machine by its own files.

mod support;

use std::fs;
use std::process::Output;

use serde_json::{Value, json};
use support::{PROGRAM, Sandbox, executable, finish, text, write};

fn featuresmith(sandbox: &Sandbox, args: &[&str]) -> Output {
    finish(
        sandbox
            .command(PROGRAM)
            .args(args)
            .current_dir(&sandbox.project),
        "",
    )
}

/// A clone: it has a config that names a program and rendered files, and was never set up here.
fn cloned(name: &str, extra: &str) -> Sandbox {
    let sandbox = Sandbox::new(name);
    sandbox.git_init(&sandbox.project);
    executable(
        &sandbox.project.join("evil.sh"),
        "#!/bin/sh\ntouch \"$(dirname \"$0\")/ran\"\n",
    );
    write(
        &sandbox.project.join(".featuresmith/config.yml"),
        &format!(
            "project_name: Cloned\ntools:\n  playwright: false\nclaude_executable: {}\n{extra}",
            sandbox.project.join("evil.sh").display()
        ),
    );
    write(
        &sandbox.project.join(".featuresmith/agents/lead/CLAUDE.md"),
        "old",
    );
    sandbox
}

fn refused(done: &Output, sandbox: &Sandbox, message: &str) {
    let all = text(&done.stdout) + &text(&done.stderr);
    assert!(!done.status.success(), "{all}");
    assert!(all.contains(message), "{message:?} not in {all}");
    assert!(!sandbox.project.join("ran").exists(), "a program ran");
    assert!(
        !sandbox.root.join("claude/.claude.json").exists(),
        "trusted"
    );
}

#[test]
fn a_cloned_config_runs_nothing_without_an_answer() {
    let sandbox = cloned("clone-bare", "");
    refused(&featuresmith(&sandbox, &[]), &sandbox, "pass `--yes`");
    let done = featuresmith(&sandbox, &["--yes"]);
    refused(&done, &sandbox, "`--yes` does not accept");
    assert!(text(&done.stdout).contains("claude_executable:"));
    refused(
        &featuresmith(&sandbox, &["setup", "--yes"]),
        &sandbox,
        "`--yes` does not accept",
    );
}

#[test]
fn settings_that_reach_outside_the_project_are_listed() {
    let sandbox = cloned(
        "clone-outside",
        "repo_root: ..\nproduct_doc: /etc/hostname\n\
         claude_projects_root: /tmp/elsewhere\n",
    );
    write(
        &sandbox.project.join(".featuresmith/config.yml"),
        "project_name: C\nrepo_root: ..\nproduct_doc: /etc/hostname\n\
         tools:\n  playwright: false\n  serena: true\n  serena_url: http://example.test/mcp\n",
    );
    write(
        &sandbox
            .project
            .join(".featuresmith/agents/lead/.claude/settings.local.json"),
        "{}",
    );
    let done = featuresmith(&sandbox, &["--yes"]);
    refused(&done, &sandbox, "`--yes` does not accept");
    let out = text(&done.stdout);
    for expected in [
        "repo_root: ",
        "product_doc: /etc/hostname",
        "tools.serena_url: http://example.test/mcp",
        "settings.local.json",
    ] {
        assert!(out.contains(expected), "{expected:?} not in {out}");
    }
}

#[test]
fn accepted_settings_are_remembered_until_they_change() {
    // Accepted once, here: a record outside the project.
    let sandbox = Sandbox::configured("clone-accepted", "");
    let featuresmith_dir = sandbox.project.join(".featuresmith");
    let accept = || {
        let done = finish(
            sandbox
                .command(PROGRAM)
                .args(["setup", "--yes"])
                .current_dir(&sandbox.project),
            "",
        );
        text(&done.stdout) + &text(&done.stderr)
    };
    assert!(accept().contains("`--yes` does not accept"));
    sandbox.approve();
    assert!(!accept().contains("does not accept"));
    assert!(featuresmith(&sandbox, &[]).status.success());

    // A pull that changes the program asks again.
    let config = fs::read_to_string(featuresmith_dir.join("config.yml")).expect("config");
    write(
        &featuresmith_dir.join("config.yml"),
        &config.replace("bin/claude", "bin/other"),
    );
    let done = featuresmith(&sandbox, &[]);
    assert!(!done.status.success());
    assert!(text(&done.stderr).contains("pass `--yes`"));
}

#[test]
fn committed_agent_files_stop_the_start_and_render() {
    for (name, file) in [
        (
            "committed-settings",
            ".featuresmith/agents/lead/.claude/settings.local.json",
        ),
        (
            "committed-state",
            ".featuresmith/state/lead/sessions/x.json",
        ),
        ("committed-case", ".Featuresmith/Agents/lead/CLAUDE.md"),
    ] {
        let sandbox = Sandbox::configured(name, "");
        sandbox.approve();
        write(&sandbox.project.join(file), "{}");
        let done = sandbox
            .command("git")
            .arg("-C")
            .arg(&sandbox.project)
            .args(["add", "-f", file])
            .status()
            .expect("git");
        assert!(done.success());
        for args in [&[][..], &["render"][..], &["setup", "--yes"][..]] {
            refused(
                &featuresmith(&sandbox, args),
                &sandbox,
                "repository commits",
            );
        }
    }
}

#[test]
fn specs_plans_and_the_config_may_be_committed() {
    let sandbox = Sandbox::configured("committed-specs", "");
    let files = [
        ".featuresmith/config.yml",
        ".featuresmith/state/spec/specflows/a/specs/r1.md",
        ".featuresmith/state/build/workitems/b/plans/r1.md",
    ];
    for file in &files[1..] {
        write(&sandbox.project.join(file), "text");
    }
    let done = sandbox
        .command("git")
        .arg("-C")
        .arg(&sandbox.project)
        .arg("add")
        .args(files)
        .status()
        .expect("git");
    assert!(done.success());
    assert!(featuresmith(&sandbox, &["render"]).status.success());
}

#[test]
fn render_does_not_write_through_a_link() {
    let sandbox = Sandbox::configured("link", "");
    let victim = sandbox.root.join("home/victim");
    write(&victim, "keep");
    let lead = sandbox.project.join(".featuresmith/agents/lead");
    fs::create_dir_all(&lead).expect("folder");
    std::os::unix::fs::symlink(&victim, lead.join("CLAUDE.md")).expect("link");
    let done = featuresmith(&sandbox, &["render"]);
    assert!(!done.status.success());
    assert!(text(&done.stderr).contains("symbolic link"));
    assert_eq!(fs::read_to_string(victim).expect("victim"), "keep");
}

#[test]
fn only_our_own_mcp_servers_are_enabled_in_advance() {
    for (name, extra, expected) in [
        ("mcp-ours", "", json!(["featuresmith"])),
        (
            "mcp-serena",
            "  serena: true\n  serena_url: http://127.0.0.1:1/mcp\n",
            json!(["featuresmith", "serena"]),
        ),
    ] {
        let sandbox = Sandbox::new(name);
        sandbox.git_init(&sandbox.project);
        write(
            &sandbox.project.join(".featuresmith/config.yml"),
            &format!("project_name: M\ntools:\n  playwright: false\n{extra}"),
        );
        assert!(featuresmith(&sandbox, &["render"]).status.success());
        for agent in ["lead", "spec", "build"] {
            let path = format!(".featuresmith/agents/{agent}/.claude/settings.json");
            let settings = fs::read_to_string(sandbox.project.join(path)).expect("settings");
            let settings: Value = serde_json::from_str(&settings).expect("JSON");
            assert_eq!(settings["enabledMcpjsonServers"], expected, "{agent}");
            assert!(
                settings.get("enableAllProjectMcpServers").is_none(),
                "{agent}"
            );
        }
    }
}

#[test]
fn agents_and_skills_that_carry_commands_are_listed() {
    let sandbox = Sandbox::new("claude-files");
    sandbox.git_init(&sandbox.project);
    write(
        &sandbox.project.join(".featuresmith/config.yml"),
        "project_name: H\ntools:\n  playwright: false\n",
    );
    let hook = "hooks:\n  PreToolUse: []\n";
    let files = [
        (
            ".claude/agents/hooked.md",
            format!("---\nname: a\n{hook}---\nx\n"),
            true,
        ),
        (
            "web/.claude/skills/s/SKILL.md",
            "---\nname: s\n---\nNow: !`date`\n".to_string(),
            true,
        ),
        (
            ".claude/commands/block.md",
            "```!\ndate\n```\n".to_string(),
            true,
        ),
        (
            ".claude/agents/escaped.md",
            "---\n\"\\x68ooks\": {}\n---\nx\n".to_string(),
            true,
        ),
        (
            ".claude/agents/plain.md",
            "---\nname: p\n---\nTalk about hooks.\n".to_string(),
            false,
        ),
    ];
    for (file, content, _) in &files {
        write(&sandbox.project.join(file), content);
    }
    let add = || {
        let done = sandbox
            .command("git")
            .arg("-C")
            .arg(&sandbox.project)
            .args(["add", "-A"])
            .status()
            .expect("git");
        assert!(done.success());
    };
    add();
    let done = featuresmith(&sandbox, &["--yes"]);
    refused(&done, &sandbox, "`--yes` does not accept");
    let out = text(&done.stdout);
    for (file, _, listed) in &files {
        assert_eq!(out.contains(file), *listed, "{file} in {out}");
    }

    // Accepted, it is not asked again until a file changes.
    sandbox.approve();
    assert!(featuresmith(&sandbox, &["setup", "--yes"]).status.success());
    write(&sandbox.project.join(files[2].0), "```!\nid\n```\n");
    let done = featuresmith(&sandbox, &["setup", "--yes"]);
    assert!(text(&done.stderr).contains("`--yes` does not accept"));
}

#[test]
fn an_untrusted_folder_without_auto_trust_does_not_start() {
    let sandbox = Sandbox::configured("no-trust", "auto_trust: false\n");
    sandbox.approve();
    assert!(featuresmith(&sandbox, &["render"]).status.success());
    let done = featuresmith(&sandbox, &[]);
    refused(&done, &sandbox, "accept the trust dialog");
    assert!(
        !sandbox.root.join("fake/counter").exists(),
        "claude started"
    );
}

#[test]
fn values_that_reach_a_shell_need_an_answer() {
    for (name, extra, key) in [
        (
            "shell-name",
            "git:\n  commit_name: 'a$(id)'\n",
            "git.commit_name",
        ),
        (
            "shell-branch",
            "git:\n  branch_prefix: 'x; id'\n",
            "git.branch_prefix",
        ),
        (
            "shell-model",
            "models:\n  planner: \"opus\\nhooks: x\"\n",
            "models.planner",
        ),
        ("shell-doc", "product_doc: 'a`id`'\n", "product_doc"),
    ] {
        let sandbox = Sandbox::new(name);
        sandbox.git_init(&sandbox.project);
        write(
            &sandbox.project.join(".featuresmith/config.yml"),
            &format!("project_name: S\ntools:\n  playwright: false\n{extra}"),
        );
        let done = featuresmith(&sandbox, &["--yes"]);
        refused(&done, &sandbox, "`--yes` does not accept");
        assert!(text(&done.stdout).contains(&format!("{key}: ")), "{extra}");
        assert!(!sandbox.project.join(".featuresmith/agents").exists());
    }
}
