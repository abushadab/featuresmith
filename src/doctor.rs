//! `featuresmith doctor`: check the machine, the config and the rendered files.

use std::path::Path;
use std::process::Command;

use crate::config::{self, Config, claude_config_dir};
use crate::paths::{AGENT_NAMES, Paths};
use crate::render::{self, Options};
use crate::{exec, pyfmt, trust, usage};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    Warn,
    Fail,
}

pub struct Check {
    pub status: Status,
    name: String,
    detail: String,
}

impl Check {
    pub fn line(&self) -> String {
        let status = match self.status {
            Status::Ok => "ok",
            Status::Warn => "warn",
            Status::Fail => "FAIL",
        };
        let detail = if self.detail.is_empty() {
            String::new()
        } else {
            format!(": {}", self.detail)
        };
        format!("[{status:>4}] {}{detail}", self.name)
    }
}

fn check(status: Status, name: impl Into<String>, detail: impl Into<String>) -> Check {
    Check {
        status,
        name: name.into(),
        detail: detail.into(),
    }
}

fn tool(name: &str, required: bool, why: &str) -> Check {
    match exec::which(name) {
        Some(found) => check(Status::Ok, name, found.display().to_string()),
        None => {
            let status = if required { Status::Fail } else { Status::Warn };
            check(status, name, format!("not on PATH ({why})"))
        }
    }
}

fn claude() -> Check {
    // Also where the official installer puts it, as the sessions look for it.
    let Some(found) = exec::which(&exec::resolve_executable("claude")) else {
        return check(
            Status::Fail,
            "claude",
            "not on PATH (Featuresmith runs its spec and build sessions through it)",
        );
    };
    let version = match Command::new(&found).arg("--version").output() {
        Ok(output) => {
            let text = if output.stdout.is_empty() {
                output.stderr
            } else {
                output.stdout
            };
            let text = String::from_utf8_lossy(&text);
            text.trim().lines().next().unwrap_or_default().to_string()
        }
        Err(_) => "version check failed".to_string(),
    };
    let detail = format!("{} {version}", found.display());
    check(Status::Ok, "claude", pyfmt::strip(&detail))
}

fn workspace_trust(config: &Config) -> Check {
    const NAME: &str = "workspace trust";
    let roots = trust::roots(&config.project_dir, Some(&config.repo_root));
    let state = match trust::state(&roots) {
        Ok(state) => state,
        Err(error) => return check(Status::Fail, NAME, error.to_string()),
    };
    let join = |paths: Vec<String>| paths.join(", ");
    let missing: Vec<String> = state
        .iter()
        .filter(|(_, trusted)| !trusted)
        .map(|(root, _)| root.display().to_string())
        .collect();
    if missing.is_empty() {
        let roots = join(roots.iter().map(|r| r.display().to_string()).collect());
        return check(Status::Ok, NAME, format!("trusted: {roots}"));
    }
    let project = config.project_dir.display();
    let advice = if config.auto_trust {
        format!(
            "run `featuresmith trust --project {project}` (sessions the agent starts do it automatically)"
        )
    } else {
        format!("auto_trust is false: run `claude` once in {project} and accept the trust dialog")
    };
    check(
        Status::Warn,
        NAME,
        format!(
            "not trusted in {}: {}; {advice}",
            trust::claude_json_path().display(),
            join(missing)
        ),
    )
}

fn usage_token() -> Check {
    let file = claude_config_dir().join(".credentials.json");
    let file = file.display();
    if usage::token_available() {
        return check(
            Status::Ok,
            "usage token",
            format!("`featuresmith usage` can read the OAuth token in {file}"),
        );
    }
    check(
        Status::Warn,
        "usage token",
        format!(
            "no OAuth token readable in {file} (for example a keychain login); \
             `featuresmith usage` prints `usage: unavailable` and the usage watcher stays off"
        ),
    )
}

fn git_repo(path: &Path) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// The agents commit; without an identity git refuses.
fn git_identity(config: &Config) -> Option<Check> {
    if config.commit_name.is_some() && config.commit_email.is_some() {
        return None;
    }
    let set = |key: &str| {
        Command::new("git")
            .arg("-C")
            .arg(&config.repo_root)
            .args(["config", key])
            .output()
            .is_ok_and(|out| out.status.success() && !out.stdout.trim_ascii().is_empty())
    };
    (!set("user.name") || !set("user.email")).then(|| {
        check(
            Status::Warn,
            "git identity",
            "not set, so the agents cannot commit; run `git config --global user.name \"Your Name\"` \
             and `git config --global user.email \"you@example.com\"`",
        )
    })
}

fn config_checks(config: &Config, checks: &mut Vec<Check>) {
    checks.push(check(
        Status::Ok,
        "config",
        config.paths().config_path().display().to_string(),
    ));
    if !config.unknown_keys.is_empty() {
        let keys = config.unknown_keys.join(", ");
        checks.push(check(
            Status::Warn,
            "config keys",
            format!("unknown keys ignored: {keys}"),
        ));
    }
    let root = config.repo_root.display();
    checks.push(if !config.repo_root.is_dir() {
        check(Status::Fail, "repo_root", format!("{root} does not exist"))
    } else if git_repo(&config.repo_root) {
        check(Status::Ok, "repo_root", format!("{root} (git repository)"))
    } else {
        check(
            Status::Warn,
            "repo_root",
            format!("{root} is not inside a git repository"),
        )
    });
    if !config.project_instructions.is_empty() && config.instruction_files().is_empty() {
        checks.push(check(
            Status::Warn,
            "project_instructions",
            "none of the configured files exist",
        ));
    }
    for (key, value) in [
        ("product_doc", &config.product_doc),
        ("runtime_guide", &config.runtime_guide),
        ("design_authority", &config.design_authority),
    ] {
        if let Some(value) = value
            && !config.doc_exists(Some(value))
        {
            let resolved = config.resolve_doc(value);
            checks.push(check(
                Status::Warn,
                key,
                format!("{resolved} does not exist"),
            ));
        }
    }
    if config.serena && config.serena_url.is_none() {
        checks.push(check(
            Status::Fail,
            "tools.serena",
            "enabled but tools.serena_url is not set",
        ));
    }
    if config.playwright == "true" && exec::which("npx").is_none() {
        checks.push(check(
            Status::Fail,
            "tools.playwright",
            "enabled but npx is not on PATH",
        ));
    }
}

fn rendered_checks(config: &Config, templates: Option<&Path>, checks: &mut Vec<Check>) {
    let paths = config.paths();
    let present: Vec<&str> = AGENT_NAMES
        .into_iter()
        .filter(|a| paths.agent_root(a).is_dir())
        .collect();
    if present.is_empty() {
        checks.push(check(
            Status::Warn,
            "rendered files",
            "none yet; run `featuresmith render` (`featuresmith setup` does this)",
        ));
        return;
    }
    for agent in present {
        let root = paths.agent_root(agent);
        let missing: Vec<&str> = ["CLAUDE.md", ".claude/settings.json", ".mcp.json"]
            .into_iter()
            .filter(|file| !root.join(file).is_file())
            .collect();
        let name = format!("rendered {agent}");
        checks.push(if missing.is_empty() {
            check(Status::Ok, name, root.display().to_string())
        } else {
            check(
                Status::Fail,
                name,
                format!("missing {}", missing.join(", ")),
            )
        });
    }
    let options = Options {
        templates,
        check: true,
        ..Options::default()
    };
    checks.push(match render::render_project(config, &options) {
        Err(error) => check(Status::Fail, "render --check", error.to_string()),
        Ok(report) if report.is_current() => check(
            Status::Ok,
            "render --check",
            "rendered files match the templates",
        ),
        Ok(report) => check(
            Status::Warn,
            "render --check",
            format!(
                "{} file(s) stale; run `featuresmith render`",
                report.stale.len()
            ),
        ),
    });
    if !paths.featuresmith_dir().join(".gitignore").is_file() {
        checks.push(check(
            Status::Warn,
            ".featuresmith/.gitignore",
            "missing; run `featuresmith render`",
        ));
    }
}

pub fn run(project_dir: &Path, templates: Option<&Path>) -> Vec<Check> {
    let mut checks = vec![
        check(
            Status::Ok,
            "featuresmith",
            format!("{} {}", render::VERSION, exec::current_program().display()),
        ),
        claude(),
        tool("git", true, "the agents commit through git"),
        tool(
            "npx",
            false,
            "Playwright browser testing is skipped without it",
        ),
    ];
    let config = match config::load(project_dir) {
        Ok(config) => config,
        Err(error) => {
            checks.push(check(Status::Fail, "config", error.to_string()));
            return checks;
        }
    };
    config_checks(&config, &mut checks);
    checks.extend(git_identity(&config));
    checks.push(workspace_trust(&config));
    checks.push(usage_token());
    rendered_checks(&config, templates, &mut checks);
    let state = Paths::for_project(&config.project_dir).state_dir();
    let exists = state.is_dir() || state.parent().is_some_and(Path::is_dir);
    checks.push(if exists {
        check(Status::Ok, "state dir", state.display().to_string())
    } else {
        check(
            Status::Warn,
            "state dir",
            format!("{} not created yet", state.display()),
        )
    });
    checks
}
