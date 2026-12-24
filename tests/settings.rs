//! Config values, and the small formats agents rely on.

mod support;

use std::path::Path;

use featuresmith::config::{self, Config};
use featuresmith::paths::GITIGNORE_TEXT;
use featuresmith::{exec, secrets, turn, yaml};
use serde_json::{Value, json};
use support::{PROGRAM, Sandbox, answer, executable, finish, text, write};

fn parse(yaml_text: &str) -> Result<Config, String> {
    let data = yaml::load(yaml_text).map_err(|e| e.to_string())?;
    config::parse(&data, Path::new("/work/x")).map_err(|e| e.to_string())
}

#[test]
fn defaults_follow_the_design() {
    let config = parse("project_name: Example").expect("config");
    assert_eq!(config.project_name, "Example");
    assert_eq!(config.repo_root, Path::new("/work/x"));
    assert_eq!(config.stage, "pre_production");
    assert_eq!(
        (
            config.branch_prefix.as_str(),
            config.work_branch_prefix.as_str()
        ),
        ("build/", "work/")
    );
    assert!(config.commit_specs && config.auto_trust);
    assert_eq!(config.playwright, "auto");
    assert_eq!((config.usage_threshold, config.stall_minutes), (75, 30));
    assert_eq!(config.autonomy, "technical");
    assert_eq!(config.context_window_tokens, None);
    assert_eq!(config.claude_executable, "claude");
    assert_eq!(
        config.projects_root().file_name().and_then(|n| n.to_str()),
        Some("projects")
    );
    assert!(config.unknown_keys.is_empty());
    let configured = parse(
        "project_name: X\nclaude_executable: /opt/claude\ncontext_window_tokens: 500000\n\
         claude_projects_root: /somewhere/projects\nlead: {stall_minutes: 0}\nsurprise: 1",
    )
    .expect("config");
    assert_eq!(configured.claude_executable, "/opt/claude");
    assert_eq!(configured.context_window_tokens, Some(500_000));
    assert_eq!(configured.projects_root(), Path::new("/somewhere/projects"));
    assert_eq!(configured.stall_minutes, 0);
    assert_eq!(configured.unknown_keys, ["surprise"]);
}

#[test]
fn invalid_values_are_rejected() {
    assert!(parse("{}").expect_err("no name").contains("project_name"));
    assert!(parse("[x]").expect_err("a list").contains("mapping"));
    for (line, message) in [
        ("stage: beta", "stage"),
        ("tools: {playwright: sometimes}", "playwright"),
        ("permissions: none", "permissions"),
        ("lead: {autonomy: full}", "autonomy"),
        ("lead: {usage_threshold: 0}", "usage_threshold"),
        ("lead: {stall_minutes: -1}", "stall_minutes"),
        ("lead: {stall_minutes: soon}", "stall_minutes"),
        ("project_instructions: AGENTS.md", "project_instructions"),
        ("git: {branch_prefix: ''}", "branch_prefix"),
        ("context_window_tokens: 5", "context_window_tokens"),
        ("models: {planner: ''}", "models"),
        ("claude_executable: ''", "claude_executable"),
    ] {
        let error = parse(&format!("project_name: X\n{line}")).expect_err(line);
        assert!(error.contains(message), "{line}: {error}");
    }
}

#[test]
fn documents_resolve_against_the_repository_and_flags_follow_what_exists() {
    let sandbox = Sandbox::new("config-docs");
    write(&sandbox.project.join("code/PRODUCT.md"), "p");
    write(
        &sandbox.project.join(".featuresmith/config.yml"),
        "project_name: X\nrepo_root: code\nproduct_doc: PRODUCT.md\nruntime_guide: MISSING.md\n\
         design_authority: https://example.test/design\nreference_products: [A, B]\n\
         git: {commit_name: N}\ntools: {playwright: false}\n",
    );
    let config = config::load(&sandbox.project).expect("config");
    assert_eq!(config.repo_root, sandbox.project.join("code"));
    let flag = |name: &str| config.flags().iter().any(|(n, v)| *n == name && *v);
    assert!(flag("product_doc") && flag("design_authority") && flag("reference_products"));
    assert!(!flag("runtime_guide") && !flag("git_identity") && !flag("playwright"));
    let product = sandbox
        .project
        .join("code/PRODUCT.md")
        .display()
        .to_string();
    assert_eq!(config.value("product_doc"), Ok(product));
    assert_eq!(
        config.value("design_authority"),
        Ok("https://example.test/design".into())
    );
    assert_eq!(config.value("reference_products"), Ok("A, B".into()));
    assert!(config.value("runtime_guide.nope").is_err());
    assert!(config.value("git.commit_email").is_err());
    let both =
        parse("project_name: X\ngit: {commit_name: N, commit_email: e@x.test}").expect("config");
    assert!(both.flags().contains(&("git_identity", true)));
    let missing = config::load(Path::new("/nowhere")).expect_err("no config");
    assert!(
        missing.to_string().contains("featuresmith setup"),
        "{missing}"
    );
}

#[test]
fn the_gitignore_keeps_specs_and_plans() {
    for line in [
        "agents/",
        "**/settings.local.json",
        "state/**",
        "!state/spec/specflows/*/specs/**",
        "!state/build/workitems/*/plans/**",
    ] {
        assert!(GITIGNORE_TEXT.contains(line), "{line}");
    }
}

#[test]
fn claude_is_found_in_the_usual_folder_when_path_lacks_it() {
    assert_eq!(exec::resolve_executable("/opt/x/claude"), "/opt/x/claude");
    assert_eq!(
        exec::resolve_executable("no-such-tool-xyz"),
        "no-such-tool-xyz"
    );
    let sandbox = Sandbox::new("exec-fallback");
    sandbox.git_init(&sandbox.project);
    std::fs::create_dir_all(sandbox.root.join("real")).expect("folder");
    std::fs::rename(
        sandbox.root.join("bin/claude"),
        sandbox.root.join("real/claude"),
    )
    .expect("move");
    executable(
        &sandbox.root.join("home/.local/bin/claude"),
        &format!(
            "#!/bin/sh\nexec {}/real/claude \"$@\"\n",
            sandbox.root.display()
        ),
    );
    let done = finish(
        sandbox
            .command(PROGRAM)
            .arg("--yes")
            .current_dir(&sandbox.project),
        "",
    );
    assert!(
        done.status.success(),
        "{}{}",
        text(&done.stdout),
        text(&done.stderr)
    );
    assert!(sandbox.root.join("fake/invocation-0").is_file());
}

#[test]
fn a_fenced_turn_status_and_decision_are_read() {
    let message = "Done.\n\n```text\n## Decision needed\nQ1: Which?\nOptions: a, b\nRecommendation: a\n\
                   Kind: technical\n```\n\n```text\n## Turn Status\nStatus: needs_decision\n\
                   Summary: Waiting.\nArtifacts: /tmp/a.md\n```\n";
    let status = turn::parse_turn_status(message).expect("status");
    assert_eq!(status.status, Some("needs_decision"));
    assert_eq!(status.artifacts, ["/tmp/a.md"]);
    let decisions = turn::parse_decisions(message);
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].kind, "technical");
}

#[test]
fn raw_secrets_are_recognised_and_stand_ins_are_not() {
    for secret in [
        "Bearer abcdefghijklmnop",
        "sk-abcdefghijklmnopqrst",
        "ghp_abcdefghijklmnopqrstuvwx",
        "AKIAABCDEFGHIJKLMNOP",
        "password=hunter22",
        r#"{"token": "abc123"}"#,
        "postgres://user:pw@host/db",
        "-----BEGIN RSA PRIVATE KEY-----",
    ] {
        assert!(secrets::contains_secret(secret), "{secret}");
    }
    for fine in [
        "password=<redacted>",
        "token: placeholder text",
        "see the sk- prefix",
        "plain words",
    ] {
        assert!(!secrets::contains_secret(fine), "{fine}");
    }
}

#[test]
fn servers_name_the_project_and_return_paths_inside_it_with_local_times() {
    let sandbox = Sandbox::configured("formats-paths", "");
    let mut build = sandbox.server("build");
    assert!(
        build.initialized["instructions"]
            .as_str()
            .is_some_and(|i| i.contains("Example"))
    );
    let mut spec = sandbox.server("spec");
    let mut lead = sandbox.server("lead");
    let results = [
        answer(&build.call("create_build_workitem", json!({"workitem_id": "wi-1", "title": "T", "scope_body": "Scope."}))),
        answer(&build.call(
            "create_build_planner_assignment",
            json!({"workitem_id": "wi-1", "task_id": "P1", "task_name": "Plan", "mode": "simple", "source": "src",
                   "goal": "goal", "scope": "scope", "plan_output_path": "workitems/wi-1/plans/p.md"}),
        )),
        answer(&spec.call("create_specflow", json!({"specflow_id": "sf-1", "title": "T", "scope_body": "Scope."}))),
        answer(&spec.call(
            "create_scout_assignment",
            json!({"specflow_id": "sf-1", "task_id": "S1", "task_name": "Scout", "source": "src",
                   "lens": "lens", "goal": "goal", "scope": "scope"}),
        )),
        answer(&lead.call("create_lead_intent", json!({"intent_id": "in-1", "title": "T", "scope_body": "Scope."}))),
    ];
    let mut paths = 0;
    for result in &results {
        assert_eq!(result["ok"], true, "{result}");
        for (key, value) in result.as_object().expect("object") {
            if let Value::String(path) = value
                && (key.ends_with("_file") || key.ends_with("_dir"))
            {
                paths += 1;
                assert!(
                    Path::new(path).starts_with(&sandbox.project),
                    "{key}: {path}"
                );
            }
        }
    }
    assert!(paths >= 8, "{paths}");
    let scout = &results[3];
    let read =
        |key: &str| std::fs::read_to_string(scout[key].as_str().expect("path")).expect("read");
    let line = format!(
        "**Scout Packet Path:** `{}`",
        scout["scout_packet_file"].as_str().expect("path")
    );
    assert!(read("assignment_file").contains(&line));
    let line = format!(
        "Assignment: `{}`",
        scout["assignment_file"].as_str().expect("path")
    );
    assert!(read("assignment_log_file").contains(&line));
    let header = regex::Regex::new(r"\*\*Build - \d{4}-\d\d-\d\dT\d\d:\d\d:\d\d[+-]\d\d:\d\d\*\*")
        .expect("pattern");
    let chat = sandbox
        .project
        .join(".featuresmith/state/build/workitems/wi-1/chat.md");
    assert!(header.is_match(&std::fs::read_to_string(chat).expect("chat")));
}

#[test]
fn turn_status_and_decision_blocks_are_parsed() {
    let done = "Finished.\n\n## Turn Status\nStatus: done\nSummary: Wrote it.\nArtifacts: /p/spec.md\n/p/r1.md\n";
    let status = turn::parse_turn_status(done).expect("status");
    assert_eq!(
        (status.status, status.summary.as_str()),
        (Some("done"), "Wrote it.")
    );
    assert_eq!(status.artifacts, ["/p/spec.md", "/p/r1.md"]);
    assert!(turn::parse_decisions(done).is_empty());
    let bullets =
        "## Turn Status\nStatus: blocked\nSummary: x\nArtifacts:\n- /a/b.md\n- `/c/d.md`\n";
    assert_eq!(
        turn::parse_turn_status(bullets).expect("status").artifacts,
        ["/a/b.md", "/c/d.md"]
    );
    let twice = format!("## Turn Status\nStatus: in_progress\nSummary: old\n\nmore\n\n{done}");
    assert_eq!(
        turn::parse_turn_status(&twice).expect("status").status,
        Some("done")
    );
    assert!(turn::parse_turn_status("no block here").is_none());
    let bad =
        turn::parse_turn_status("## Turn Status\nStatus: finished\nSummary: x\n").expect("status");
    assert_eq!((bad.status, bad.raw_status.as_str()), (None, "finished"));

    let asked = format!(
        "## Decision needed\nQ1: Include archived rows?\nOptions: A) all B) active\nRecommendation: B, rarely wanted\n\
         Kind: product\n\nQ2: Keep the library?\nOptions: A) yes B) no\nRecommendation: A\nKind: safety\n\n{done}"
    );
    let decisions = turn::parse_decisions(&asked);
    let ids: Vec<&str> = decisions.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, ["Q1", "Q2"]);
    assert_eq!(decisions[0].question, "Include archived rows?");
    assert_eq!(decisions[0].options, "A) all B) active");
    assert_eq!(decisions[0].recommendation, "B, rarely wanted");
    assert_eq!(
        (decisions[0].kind.as_str(), decisions[1].kind.as_str()),
        ("product", "safety")
    );
    assert_eq!(
        turn::parse_turn_status(&asked).expect("status").status,
        Some("done")
    );
}

#[test]
fn the_last_result_of_a_turn_decides_it() {
    let sandbox = Sandbox::new("turn-results");
    let log = sandbox.root.join("turn.jsonl");
    let judge = |events: &[Value]| {
        let lines: String = events.iter().map(|e| format!("{e}\n")).collect();
        write(&log, &lines);
        turn::summarize_stream(&log, "s")
    };
    let init = json!({"type": "system", "subtype": "init", "session_id": "s"});
    let good = json!({"type": "result", "subtype": "success", "is_error": false, "result": "fine"});
    let bad = json!({"type": "result", "subtype": "error_max_turns", "result": ""});
    assert!(judge(&[init.clone(), good.clone()]).completed);
    let failed = judge(&[init.clone(), good.clone(), bad]);
    assert!(!failed.completed && failed.error.contains("error_max_turns"));
    let shaped = json!({"type": "result", "subtype": "success", "structured_output": {"a": 1}});
    assert_eq!(judge(&[init.clone(), shaped]).final_message, r#"{"a":1}"#);
    assert!(
        judge(std::slice::from_ref(&init))
            .error
            .contains("no result")
    );
    let other = json!({"type": "system", "subtype": "init", "session_id": "t"});
    assert!(judge(&[other, good]).error.contains("expected s"));
}
