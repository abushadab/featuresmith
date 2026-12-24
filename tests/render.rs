//! The renderer: conditionals and values, a small template tree (`tests/fixtures/`), and the shipped
//! templates.

mod support;

use std::path::{Path, PathBuf};

use featuresmith::config;
use featuresmith::render::{self, Context, Escape, Options, Report, syntax};
use featuresmith::templates::Templates;
use serde_json::{Value, json};
use support::{Sandbox, finish, text, write};

const FLAGS: [&str; 9] = [
    "serena",
    "playwright",
    "product_doc",
    "runtime_guide",
    "design_authority",
    "reference_products",
    "pre_production",
    "commit_specs",
    "git_identity",
];

fn conditionals(text: &str, on: &[&str]) -> Result<String, String> {
    let flags: Vec<(&str, bool)> = FLAGS.iter().map(|f| (*f, on.contains(f))).collect();
    syntax::conditionals(text, &flags, "test").map_err(|e| e.to_string())
}

#[test]
fn conditional_blocks() {
    let lines = "a\n{{if:serena}}\nb\n{{else}}\nc\n{{/if}}\nd\n";
    assert_eq!(conditionals(lines, &["serena"]), Ok("a\nb\nd\n".into()));
    assert_eq!(conditionals(lines, &[]), Ok("a\nc\nd\n".into()));
    let inline = "tools: A{{if:serena}}, B{{if:playwright}}, C{{else}}, D{{/if}}{{/if}}\n";
    assert_eq!(
        conditionals(inline, &["serena", "playwright"]),
        Ok("tools: A, B, C\n".into())
    );
    assert_eq!(
        conditionals(inline, &["serena"]),
        Ok("tools: A, B, D\n".into())
    );
    assert_eq!(conditionals(inline, &[]), Ok("tools: A\n".into()));
    let nested = "{{if:serena}}\nx\n{{if:playwright}}\ny\n{{/if}}\nz\n{{/if}}\n";
    assert_eq!(
        conditionals(nested, &["serena", "playwright"]),
        Ok("x\ny\nz\n".into())
    );
    assert_eq!(conditionals(nested, &["serena"]), Ok("x\nz\n".into()));
    assert_eq!(conditionals(nested, &["playwright"]), Ok(String::new()));
    assert_eq!(
        conditionals("{{if:!serena}}no{{/if}}", &[]),
        Ok("no".into())
    );
    assert_eq!(
        conditionals("{{if:!serena}}no{{/if}}", &["serena"]),
        Ok(String::new())
    );
    for (text, message) in [
        ("{{if:nope}}x{{/if}}", "unknown flag"),
        ("{{if:serena}}x", "never closed"),
        ("x{{/if}}", "without a matching"),
        ("{{else}}", "without a matching"),
        ("{{if:serena}}{{else}}{{else}}{{/if}}", "without a matching"),
    ] {
        let error = conditionals(text, &[]).expect_err(text);
        assert!(error.contains(message), "{text}: {error}");
    }
    assert_eq!(
        syntax::tidy_blank_lines("a\n\n\n\nb\n```\nx\n\n\ny\n```\nc\n"),
        "a\n\nb\n```\nx\n\n\ny\n```\nc\n"
    );
}

/// A project with the fixture templates beside it, so a test can change them.
struct Fixture {
    sandbox: Sandbox,
    templates: PathBuf,
    out: PathBuf,
}

const CONFIG: &str = "project_name: Example\nproduct_doc: PRODUCT.md\nruntime_guide: RUNTIME.md\n\
    design_authority: DESIGN.md\nmodels: {planner: sonnet}\n\
    tools: {serena: true, serena_url: 'http://127.0.0.1:1/mcp', playwright: true}\n";

fn copy(from: &Path, to: &Path) {
    for file in featuresmith::fsx::walk(from) {
        let source = from.join(&file);
        if source.is_file() {
            std::fs::create_dir_all(to.join(&file).parent().expect("parent")).expect("folder");
            std::fs::copy(source, to.join(&file)).expect("copy");
        }
    }
}

fn fixture(name: &str) -> Fixture {
    let sandbox = Sandbox::new(name);
    let templates = sandbox.root.join("templates");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/templates"),
        &templates,
    );
    for doc in ["AGENTS.md", "PRODUCT.md", "RUNTIME.md", "DESIGN.md"] {
        write(&sandbox.project.join(doc), &format!("# {doc}\n"));
    }
    let out = sandbox.project.join(".featuresmith/agents/build");
    let fixture = Fixture {
        sandbox,
        templates,
        out,
    };
    fixture.config(CONFIG);
    fixture
}

impl Fixture {
    fn config(&self, text: &str) {
        write(&self.sandbox.project.join(".featuresmith/config.yml"), text);
    }

    fn run(&self, check: bool, agents: &[String]) -> Result<Report, String> {
        let options = Options {
            templates: Some(&self.templates),
            agents,
            check,
        };
        render::render_directory(&self.sandbox.project, &options).map_err(|e| e.to_string())
    }

    fn render(&self) -> Report {
        self.run(false, &[]).expect("render")
    }

    fn error(&self, message: &str) {
        let error = self.run(false, &[]).err().expect("an error");
        let pattern = regex::Regex::new(message).expect("pattern");
        assert!(pattern.is_match(&error), "{message:?}: {error}");
    }

    fn output(&self, name: &str) -> String {
        std::fs::read_to_string(self.out.join(name)).expect(name)
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_str(&self.output(name)).expect("JSON")
    }

    fn template(&self, name: &str) -> (PathBuf, String) {
        let path = self.templates.join("agents/build").join(name);
        let text = std::fs::read_to_string(&path).expect("template");
        (path, text)
    }
}

#[test]
fn prompts_subagents_guidance_settings_and_mcp_are_rendered() {
    let it = fixture("render-all");
    assert!(!it.render().written.is_empty());
    let project = it.sandbox.project.display().to_string();
    let main = it.output("CLAUDE.md");
    for expected in [
        "# Build agent for Example".to_string(),
        format!("`{project}/.featuresmith/state`"),
        "Pre-production: no compatibility work.".into(),
        "Write plainly for Example.".into(),
        "Branch prefix: build/".into(),
        "# Project Instructions".into(),
        format!("{project}/AGENTS.md"),
        "# Local Runtime Guide".into(),
    ] {
        assert!(main.contains(&expected), "{expected}");
    }
    assert!(!main.contains("Production: keep") && !main.contains("# Product Document"));

    let planner = it.output(".claude/agents/planner.md");
    assert!(planner.starts_with("---\nname: planner\n"));
    assert!(planner.contains("model: sonnet\n") && !planner.contains("model: opus"));
    assert!(planner.contains("tools: Read, Bash, mcp__serena__find_symbol, mcp__playwright\n"));
    assert!(planner.contains("mcpServers:\n  - playwright\n"));
    assert!(planner.contains("Use Serena first.") && !planner.contains("Use grep for lookups."));
    assert!(planner.contains("# Product Document"));
    let front =
        featuresmith::yaml::load(planner.split("---\n").nth(1).expect("front")).expect("yaml");
    assert!(front.get("name").is_some());

    let advisor = it.output(".claude/agents/general_advisor.md");
    assert!(
        advisor.contains("Write plainly for Example.")
            && !advisor.contains("# Project Instructions")
    );

    assert!(it.output("guidance/rules.md").contains("chat at"));
    assert!(
        it.output("guidance/design.md")
            .contains(&format!("{project}/DESIGN.md"))
    );
    assert_eq!(
        it.output("guidance/data.bin"),
        "binary-ish {{not rendered}}"
    );
    assert_eq!(
        it.output("guidance/testing/guide.md"),
        "Shared guide for Example.\n"
    );
    assert!(it.out.join("guidance/testing/browser.md").is_file());

    let program = featuresmith::exec::current_program().display().to_string();
    let settings = it.json(".claude/settings.json");
    assert_eq!(
        settings["permissions"]["additionalDirectories"],
        json!([project])
    );
    assert_eq!(
        settings["hooks"]["PostToolUse"][0]["hooks"][0]["command"],
        format!("{program} hook register-subagent --agent build --project {project}")
    );
    let mcp = it.json(".mcp.json");
    assert_eq!(mcp["mcpServers"]["featuresmith"]["command"], program);
    assert_eq!(
        mcp["mcpServers"]["featuresmith"]["args"],
        json!(["serve", "--agent", "build", "--project", project])
    );
    assert_eq!(
        mcp["mcpServers"]["serena"],
        json!({"type": "http", "url": "http://127.0.0.1:1/mcp"})
    );
    // Only roles the hook does not know by itself are written for it.
    assert_eq!(
        it.json("roles.json"),
        json!({"general_advisor": "general_advisor"})
    );
    let ignore = std::fs::read_to_string(it.sandbox.project.join(".featuresmith/.gitignore"));
    assert!(
        ignore
            .expect("gitignore")
            .starts_with("# Managed by `featu")
    );

    // Style notes are never rendered.
    for file in featuresmith::fsx::walk(&it.sandbox.project.join(".featuresmith")) {
        let path = it.sandbox.project.join(".featuresmith").join(file);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(!text.contains("{{if:...}}"), "{}", path.display());
    }
}

#[test]
fn optional_pieces_and_extra_directories_follow_the_config() {
    let it = fixture("render-flags");
    it.config("project_name: Example\nstage: production\ntools: {playwright: false}\n");
    it.render();
    let main = it.output("CLAUDE.md");
    assert!(
        main.contains("Production: keep compatibility.") && !main.contains("# Local Runtime Guide")
    );
    let planner = it.output(".claude/agents/planner.md");
    assert!(planner.contains("tools: Read, Bash\n") && planner.contains("model: opus"));
    assert!(!planner.contains("mcpServers") && planner.contains("Use grep for lookups."));
    assert!(!planner.contains("Use Serena first."));
    assert!(!it.out.join("guidance/design.md").exists());
    assert!(!it.out.join("guidance/testing/browser.md").exists());
    let servers = it.json(".mcp.json")["mcpServers"].clone();
    assert_eq!(servers.as_object().map(|s| s.len()), Some(1));

    std::fs::create_dir_all(it.sandbox.project.join("code")).expect("folder");
    it.config("project_name: X\nrepo_root: code\n");
    it.render();
    let settings = it.json(".claude/settings.json");
    let project = it.sandbox.project.display().to_string();
    assert_eq!(
        settings["permissions"]["additionalDirectories"],
        json!([project, format!("{project}/code")])
    );
}

#[test]
fn check_reports_without_writing_and_stale_outputs_are_removed() {
    let it = fixture("render-check");
    assert!(!it.run(true, &[]).expect("check").is_current());
    assert!(!it.out.join("CLAUDE.md").exists());
    it.render();
    assert!(it.run(true, &[]).expect("check").is_current());
    assert!(it.render().is_current(), "a second render changes nothing");

    write(&it.out.join("CLAUDE.md"), "edited");
    let report = it.run(true, &[]).expect("check");
    assert_eq!(report.stale, [it.out.join("CLAUDE.md")]);
    assert_eq!(it.output("CLAUDE.md"), "edited");
    it.render();

    let leftover = it.out.join(".claude/agents/old-role.md");
    write(&leftover, "gone soon");
    write(&it.out.join(".claude/settings.local.json"), "{}");
    assert!(!it.run(true, &[]).expect("check").is_current());
    assert_eq!(it.render().removed, [leftover]);
    assert!(
        it.out.join(".claude/settings.local.json").exists(),
        "the user's own file stays"
    );
}

#[test]
fn template_mistakes_are_reported() {
    let it = fixture("render-mistakes");
    let (shared, text) = it.template("prompt-src/build/02-shared.md");
    write(&shared, "nothing shared here\n");
    it.error("Missing required shared parts in build: writing");
    write(&shared, &text);

    let (planner, text) = it.template("prompt-src/planner/01-role.md");
    write(&planner, &format!("{text}\n{{{{shared:writing}}}}\n"));
    it.error("more than once");
    write(&planner, &format!("{text}\n{{{{shared:nothing}}}}\n"));
    it.error("Unknown shared parts");
    write(&planner, &text);
    let extra = planner.with_file_name("03-extra.md");
    write(&extra, "x\n");
    it.error("numbered consecutively");
    std::fs::remove_file(extra).expect("remove");

    let (front, text) = it.template("prompt-src/planner/frontmatter.yml");
    write(&front, &text.replace("name: planner", "name: other"));
    it.error("declares `name: other`");
    write(&front, &text);

    let (manifest, text) = it.template("manifest.yml");
    write(&manifest, &format!("{text}surprise: 1\n"));
    it.error("unknown keys: surprise");
    write(
        &manifest,
        &text.replace("flag: playwright", "flag: nonsense"),
    );
    it.error("unknown flag");
    std::fs::remove_file(manifest).expect("remove");
    it.error("Missing .*manifest.yml");
}

#[test]
fn other_roles_serena_and_a_missing_config() {
    let it = fixture("render-roles");
    let (manifest, text) = it.template("manifest.yml");
    write(&manifest, &text.replace("name: planner", "name: Planner-X"));
    let (front, text) = it.template("prompt-src/planner/frontmatter.yml");
    write(&front, &text.replace("name: planner", "name: Planner-X"));
    it.render();
    assert_eq!(
        it.json("roles.json"),
        json!({"general_advisor": "general_advisor", "planner_x": "planner_x"})
    );
    let spec = it
        .run(false, &["spec".to_string()])
        .err()
        .expect("no spec templates");
    assert!(spec.contains("No templates for: spec"), "{spec}");
    it.run(false, &["build".to_string()]).expect("build only");
    it.config("project_name: X\ntools: {serena: true}\n");
    it.error("serena_url");
    std::fs::remove_file(it.sandbox.project.join(".featuresmith/config.yml")).expect("remove");
    it.error("featuresmith setup");
}

#[test]
fn values_and_paths_are_filled_in_and_unknown_ones_are_errors() {
    let it = fixture("render-values");
    it.config("project_name: Example\nreference_products: [A, B]\nproduct_doc: PRODUCT.md\n");
    let config = config::load(&it.sandbox.project).expect("config");
    let templates = Templates::Embedded;
    let context = Context {
        config: &config,
        templates: &templates,
        flags: config.flags(),
        program: "/opt/featuresmith".into(),
    };
    let render = |text: &str| {
        context
            .render(text, "t", Escape::None)
            .map_err(|e| e.to_string())
    };
    let filled = render(
        "{{config:project_name}}|{{config:reference_products}}|{{config:product_doc}}|\
         {{path:project_dir}}|{{path:featuresmith_cmd}}|{{path:handoff_chat}}|\
         {{path:agent_root:build}}|{{path:guidance:spec}}|{{path:specflows_root}}",
    )
    .expect("render");
    let project = it.sandbox.project.display().to_string();
    let parts: Vec<&str> = filled.split('|').collect();
    assert_eq!(parts[..2], ["Example", "A, B"]);
    assert_eq!(parts[2], format!("{project}/PRODUCT.md"));
    assert_eq!(parts[3..5], [project.as_str(), "/opt/featuresmith"]);
    assert!(parts[5].ends_with(".featuresmith/state/handoffs/chat.md"));
    assert!(parts[6].ends_with(".featuresmith/agents/build"));
    assert!(parts[7].ends_with(".featuresmith/agents/spec/guidance"));
    assert!(parts[8].ends_with(".featuresmith/state/spec/specflows"));
    for text in [
        "{{config:nope}}",
        "{{path:nope}}",
        "{{path:plugin_root}}",
        "{{path:agent_root:zed}}",
        "{{config:runtime_guide}}",
        "{{config:git.commit_email}}",
        "{{config:git}}",
    ] {
        let error = render(text).expect_err(text);
        assert!(error.contains("unknown or unset"), "{text}: {error}");
    }
    for text in ["{{config:}}", "{{shared:x}} inline"] {
        let error = render(text).expect_err(text);
        assert!(error.contains("unresolved or malformed"), "{text}: {error}");
    }
}

#[test]
fn the_gitignore_keeps_specs_and_plans_in_git() {
    let it = fixture("render-gitignore");
    it.sandbox.git_init(&it.sandbox.project);
    it.render();
    let state = it.sandbox.project.join(".featuresmith/state");
    let ignored = |path: &Path| {
        it.sandbox
            .command("git")
            .arg("-C")
            .arg(&it.sandbox.project)
            .args(["check-ignore", "-q"])
            .arg(path)
            .status()
            .expect("git")
            .success()
    };
    for (name, expected) in [
        ("spec/specflows/sf/specs/a-single-spec.md", false),
        ("spec/specflows/sf/chat.md", true),
        (
            "spec/specflows/sf/assignments/T/scout-assignment-r1.md",
            true,
        ),
        ("build/workitems/wi/plans/plan.md", false),
        ("build/workitems/wi/chat.md", true),
        ("registry.sqlite3", true),
        ("handoffs/chat.md", true),
    ] {
        write(&state.join(name), "x");
        assert_eq!(ignored(&state.join(name)), expected, "{name}");
    }
    write(&it.out.join(".claude/settings.local.json"), "{}");
    for name in [
        "CLAUDE.md",
        ".claude/settings.json",
        ".claude/settings.local.json",
    ] {
        assert!(ignored(&it.out.join(name)), "{name}");
    }
    assert!(!ignored(
        &it.sandbox.project.join(".featuresmith/config.yml")
    ));
}

/// Words of the project this began in; written in pieces so that this file stays free of them.
fn forbidden() -> [String; 6] {
    [
        ["Atte", "stara"],
        ["Pro", "bo"],
        ["KI-", "Quadrat"],
        ["gh", "ki"],
        ["ai2", ".at"],
        ["/home", "/abu"],
    ]
    .map(|parts| parts.concat())
}

fn files(dir: &Path) -> Vec<PathBuf> {
    featuresmith::fsx::walk(dir)
        .into_iter()
        .map(|f| dir.join(f))
        .filter(|f| f.is_file())
        .collect()
}

fn frontmatter_modes(sandbox: &Sandbox, extra: &str) -> impl Fn(&str, &str) -> String {
    write(
        &sandbox.project.join(".featuresmith/config.yml"),
        &format!("project_name: P\ntools: {{playwright: false}}\n{extra}"),
    );
    render::render_directory(&sandbox.project, &Options::default()).expect("render");
    let agents = sandbox.project.join(".featuresmith/agents");
    move |file: &str, key: &str| {
        let text = std::fs::read_to_string(agents.join(file)).expect(file);
        if file.ends_with(".json") {
            let value: Value = serde_json::from_str(&text).expect("JSON");
            return value[key].as_str().unwrap_or_default().to_string();
        }
        let line = text
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{key}: ")));
        line.unwrap_or_default().to_string()
    }
}

#[test]
fn modes_choose_models_and_efforts_and_overrides_win() {
    let sandbox = Sandbox::new("render-modes");
    let deep = frontmatter_modes(&sandbox, "mode: deep\n");
    assert_eq!(
        deep("build/.claude/agents/plan_reviewer.md", "effort"),
        "high"
    );
    assert_eq!(
        deep("build/.claude/agents/implementation_engineer.md", "model"),
        "sonnet"
    );
    for agent in ["lead", "spec", "build"] {
        let settings = format!("{agent}/.claude/settings.json");
        assert_eq!(
            (deep(&settings, "model"), deep(&settings, "effortLevel")),
            ("opus".into(), "medium".into())
        );
    }
    let saver = frontmatter_modes(
        &sandbox,
        "models: {scout: haiku}\nefforts: {planner: low}\n",
    );
    for agent in ["spec", "build"] {
        let folder = format!("{agent}/.claude/agents");
        for file in files(&sandbox.project.join(".featuresmith/agents").join(&folder)) {
            let name = format!("{folder}/{}", featuresmith::fsx::file_name(&file));
            assert!(
                saver(&name, "model") != "opus" || saver(&name, "effort") != "high",
                "{name}"
            );
        }
    }
    assert_eq!(
        saver(
            "build/.claude/agents/independent_final_validator.md",
            "model"
        ),
        "opus"
    );
    assert_eq!(
        saver("spec/.claude/agents/reconciliation_advisor.md", "effort"),
        "medium"
    );
    assert_eq!(saver("spec/.claude/agents/scout.md", "model"), "haiku");
    assert_eq!(saver("build/.claude/agents/planner.md", "effort"), "low");
}

#[test]
fn the_shipped_templates_name_only_tools_that_exist_and_no_outside_words() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut known = Vec::new();
    for agent in ["lead", "spec", "build"] {
        let text = std::fs::read_to_string(root.join(format!("src/tools/schemas/{agent}.json")));
        let tools: Value = serde_json::from_str(&text.expect("schema")).expect("JSON");
        let list = tools
            .as_array()
            .or_else(|| tools["tools"].as_array())
            .expect("tools");
        known.extend(
            list.iter()
                .filter_map(|t| t["name"].as_str().map(str::to_string)),
        );
    }
    let used = regex::Regex::new(r"mcp__featuresmith__([a-z_]+)").expect("pattern");
    for file in files(&root.join("templates")) {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        for found in used.captures_iter(&text) {
            assert!(
                known.iter().any(|k| k == &found[1]),
                "{}: {}",
                file.display(),
                &found[1]
            );
        }
        for word in forbidden() {
            assert!(!text.contains(&word), "{}: {word}", file.display());
        }
    }
}

#[test]
fn the_shipped_templates_render_cleanly_with_everything_on_and_off() {
    let on = "project_name: Demo\nrepo_root: repo\nproduct_doc: PRODUCT.md\nruntime_guide: RUNTIME.md\n\
        design_authority: DESIGN.md\nreference_products: [Alpha, Beta]\n\
        git: {commit_name: Dev, commit_email: dev@example.test}\n\
        tools: {serena: true, serena_url: 'http://127.0.0.1:9000/mcp', playwright: true}\n";
    let off = "project_name: Demo\nstage: production\ncommit_specs: false\n\
        project_instructions: []\ntools: {playwright: false}\n";
    for (name, text, docs) in [("render-on", on, true), ("render-off", off, false)] {
        let sandbox = Sandbox::new(name);
        std::fs::create_dir_all(sandbox.project.join("repo")).expect("folder");
        if docs {
            for doc in ["AGENTS.md", "PRODUCT.md", "RUNTIME.md", "DESIGN.md"] {
                write(&sandbox.project.join("repo").join(doc), "# doc\n");
            }
        }
        write(&sandbox.project.join(".featuresmith/config.yml"), text);
        render::render_directory(&sandbox.project, &Options::default()).expect("render");
        let outputs = files(&sandbox.project.join(".featuresmith"));
        assert!(outputs.len() > 20);
        // The paths of the test program and the temp folder may hold a forbidden word.
        let program = featuresmith::exec::current_program().display().to_string();
        let project = sandbox.project.display().to_string();
        for file in &outputs {
            let text = std::fs::read_to_string(file).expect("read");
            let text = text
                .replace(&program, "<program>")
                .replace(&project, "<project>");
            let at = file.display();
            assert!(!text.contains("{{"), "{at}");
            assert!(!text.contains("\n\n\n\n"), "{at}");
            for word in forbidden() {
                assert!(!text.contains(&word), "{at}: {word}");
            }
            if file.extension().is_some_and(|e| e == "json") {
                serde_json::from_str::<Value>(&text).expect("JSON");
            }
            if file.parent().is_some_and(|p| p.ends_with("agents")) && text.starts_with("---\n") {
                let front = text.split("---\n").nth(1).expect("front");
                featuresmith::yaml::load(front).expect("frontmatter");
            }
        }
        let names: Vec<String> = outputs
            .iter()
            .map(|f| featuresmith::fsx::file_name(f))
            .collect();
        assert_eq!(
            names.iter().any(|n| n == "design-conformance-lens.md"),
            docs
        );
        assert!(!docs || names.iter().any(|n| n == "browser-guide.md"));
        let build = sandbox.project.join(".featuresmith/agents/build");
        let planner =
            std::fs::read_to_string(build.join(".claude/agents/planner.md")).expect("planner");
        assert_eq!(planner.contains("mcp__serena__"), docs);
    }
}

#[test]
fn a_folder_name_cannot_run_anything_through_the_hook() {
    let sandbox = Sandbox::with_project("hook-quoting", "a$(touch pwned)`touch pwned2`\"b'c\\d");
    sandbox.git_init(&sandbox.project);
    sandbox.write_config("");
    let done = finish(
        sandbox
            .command(support::PROGRAM)
            .args(["render", "--project"])
            .arg(&sandbox.project),
        "",
    );
    assert!(done.status.success(), "{}", text(&done.stderr));
    let settings = std::fs::read_to_string(
        sandbox
            .project
            .join(".featuresmith/agents/spec/.claude/settings.json"),
    )
    .expect("settings");
    let settings: serde_json::Value = serde_json::from_str(&settings).expect("JSON");
    let command = settings["hooks"]["PostToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .expect("command");
    let ran = finish(sandbox.command("sh").args(["-c", command]), "{}");
    assert!(ran.status.success(), "{command}: {}", text(&ran.stderr));
    for file in ["pwned", "pwned2"] {
        assert!(!sandbox.root.join(file).exists(), "{command}");
    }
}

/// Strict mode ignores servers defined in frontmatter, so every server a subagent names must be in
/// the `.mcp.json` of its session. Browser testing was silently off without this.
#[test]
fn every_server_a_subagent_names_is_in_the_mcp_config() {
    let sandbox = Sandbox::configured("render-servers", "");
    write(
        &sandbox.project.join(".featuresmith/config.yml"),
        "project_name: P\ntools: {serena: true, serena_url: 'http://127.0.0.1:1/mcp', playwright: true}\n",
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
    let mut browsers = 0;
    for agent in ["spec", "build"] {
        let root = sandbox.project.join(".featuresmith/agents").join(agent);
        let mcp = std::fs::read_to_string(root.join(".mcp.json")).expect("mcp");
        let mcp: serde_json::Value = serde_json::from_str(&mcp).expect("JSON");
        for file in std::fs::read_dir(root.join(".claude/agents")).expect("agents") {
            let text = std::fs::read_to_string(file.expect("file").path()).expect("agent");
            let head = text.split("\n---").next().expect("frontmatter");
            let Some((_, servers)) = head.split_once("\nmcpServers:\n") else {
                continue;
            };
            for line in servers.lines().take_while(|line| line.starts_with(' ')) {
                let name = line
                    .strip_prefix("  - ")
                    .unwrap_or_else(|| panic!("defined inline: {line}"));
                assert!(
                    mcp["mcpServers"].get(name).is_some(),
                    "{agent} lacks {name}"
                );
                browsers += usize::from(name == "playwright");
            }
        }
    }
    assert!(browsers > 0);
}
