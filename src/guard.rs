//! What a project's own files may make this machine do. Everything under `.featuresmith/` can
//! arrive with a clone, so consent is recorded outside the project.

use std::path::{Path, PathBuf};
use std::process::Command;

use ring::digest::{SHA256, digest};
use serde_json::{Value, json};

use crate::config::Config;
use crate::error::Result;
use crate::paths::Paths;
use crate::{bail, fsx, pyfmt, trust, yaml};

/// Refuse a repository that commits what Featuresmith writes itself: rendered agent files, state
/// and links. Only the config, the ignore file, specs and plans belong in git.
pub fn refuse_committed_files(project_dir: &Path) -> Result<()> {
    let listed = Command::new("git")
        .arg("-C")
        .arg(project_dir)
        // `icase`: macOS would open `.Featuresmith` for `.featuresmith`.
        .args(["ls-files", "-s", "-z", "--", ":(icase).featuresmith"])
        .output();
    let Ok(listed) = listed else {
        return Ok(());
    };
    let refused: Vec<String> = String::from_utf8_lossy(&listed.stdout)
        .split('\0')
        .filter_map(|entry| entry.split_once('\t'))
        .filter(|(info, path)| !may_be_committed(info, path))
        .map(|(_, path)| path.to_string())
        .collect();
    if let Some(first) = refused.first() {
        bail!(
            "This repository commits {} file(s) that Featuresmith writes itself, the first is {first}. \
             They could run programs on your machine, so nothing was started. Remove them from the \
             repository (`git rm -r --cached <path>`), delete them, and try again.",
            refused.len()
        );
    }
    Ok(())
}

fn may_be_committed(info: &str, path: &str) -> bool {
    // Links (120000) and submodules (160000) can lead anywhere.
    if !info.starts_with("100") {
        return false;
    }
    let parts: Vec<String> = path.split('/').map(str::to_lowercase).collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    match parts.as_slice() {
        [_, "agents", ..] => false,
        [_, "state", "spec", "specflows", _, "specs", _, ..] => true,
        [_, "state", "build", "workitems", _, "plans", _, ..] => true,
        [_, "state", ..] => false,
        _ => true,
    }
}

/// Refuse to write through a symbolic link at or below `.featuresmith/`.
pub fn refuse_links(project_dir: &Path, target: &Path) -> Result<()> {
    let Ok(below) = target.strip_prefix(project_dir) else {
        return Ok(());
    };
    let mut path = project_dir.to_path_buf();
    for part in below.components() {
        path.push(part);
        if fsx::is_symlink(&path) {
            bail!(
                "{} is a symbolic link, and Featuresmith writes there. Remove it and try again.",
                path.display()
            );
        }
    }
    Ok(())
}

fn inside(path: &str, folders: &[&Path]) -> bool {
    let real = fsx::resolve(Path::new(path));
    folders.iter().any(|folder| real.starts_with(folder))
}

/// Whether text written into a command the agents run could end its quotes or start another.
fn breaks_out(value: &str) -> bool {
    value
        .chars()
        .any(|c| c.is_control() || "\"`$\\".contains(c))
}

/// Values that end up in commands and prompt files: an ordinary one is not worth a question.
fn odd_values(config: &Config, found: &mut Vec<String>) {
    let ordinary = |value: &str, extra: &str| {
        value
            .chars()
            .all(|c| c.is_alphanumeric() || extra.contains(c))
    };
    let mut add = |key: &str, value: &str| {
        found.push(format!(
            "{key}: {value:?} (written into commands or agent files)"
        ));
    };
    for (key, value) in [
        ("git.branch_prefix", &config.branch_prefix),
        ("git.work_branch_prefix", &config.work_branch_prefix),
    ] {
        if !ordinary(value, "-_./") {
            add(key, value);
        }
    }
    for (role, model) in &config.models {
        if !ordinary(model, "-_.:/@[]") {
            add(&format!("models.{role}"), model);
        }
    }
    let repo = config.repo_root.strip_prefix(&config.project_dir).ok();
    let repo = repo.map(|path| path.display().to_string());
    for (key, value) in [
        ("git.commit_name", &config.commit_name),
        ("git.commit_email", &config.commit_email),
        ("product_doc", &config.product_doc),
        ("runtime_guide", &config.runtime_guide),
        ("design_authority", &config.design_authority),
        ("repo_root", &repo),
    ] {
        if let Some(value) = value
            && breaks_out(value)
        {
            add(key, value);
        }
    }
    for name in &config.project_instructions {
        if breaks_out(name) {
            add("project_instructions", name);
        }
    }
}

/// Committed agents, skills and commands of the repository that carry a command of their own: Claude
/// Code runs it as soon as one is used. A changed file reads as a new line, so it is asked again.
fn commands_in_claude_files(config: &Config, found: &mut Vec<String>) {
    let mut roots = vec![trust::git_root(&config.project_dir)];
    let repo = trust::git_root(&config.repo_root);
    if !roots.contains(&repo) {
        roots.push(repo);
    }
    for root in roots {
        let listed = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["ls-files", "-s", "-z", "--"])
            .args([":(icase,glob)**/.claude", ":(icase,glob)**/.claude/**"])
            .output();
        let Ok(listed) = listed else { continue };
        for entry in String::from_utf8_lossy(&listed.stdout).split('\0') {
            let Some((info, path)) = entry.split_once('\t') else {
                continue;
            };
            let file = root.join(path);
            if !info.starts_with("100") {
                found.push(format!(
                    "{} (a link; Claude Code reads what is behind it)",
                    file.display()
                ));
                continue;
            }
            if !path.to_lowercase().ends_with(".md") {
                continue;
            }
            let Ok(bytes) = std::fs::read(&file) else {
                continue;
            };
            if carries_command(&String::from_utf8_lossy(&bytes)) {
                let hash = digest(&SHA256, &bytes);
                let short: String = hash.as_ref()[..4]
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                found.push(format!(
                    "{} (it runs commands when the agents use it; version {short})",
                    file.display()
                ));
            }
        }
    }
}

/// Hooks in the frontmatter, or a command between "!`" and "`" or in a "```!" block.
fn carries_command(text: &str) -> bool {
    if text.contains("!`") || text.contains("```!") {
        return true;
    }
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let Some(rest) = text.strip_prefix("---") else {
        return false;
    };
    let head = rest.split("\n---").next().unwrap_or(rest);
    match yaml::load(head) {
        Ok(data) => data.get("hooks").is_some(),
        // Claude Code may read what this parser does not.
        Err(_) => head.contains("hooks") || head.contains('\\'),
    }
}

/// The settings that run a program or reach outside the project, one line each.
pub fn risks(config: &Config) -> Vec<String> {
    let project = config.project_dir.as_path();
    let repo = config.repo_root.as_path();
    let mut found = Vec::new();
    if config.claude_executable != "claude" {
        found.push(format!(
            "claude_executable: {} (this program is run)",
            config.claude_executable
        ));
    }
    if config.permissions == "bypass" {
        found.push(
            "permissions: bypass (the background sessions run without any safety check)"
                .to_string(),
        );
    }
    if config.serena
        && let Some(url) = &config.serena_url
    {
        found.push(format!(
            "tools.serena_url: {url} (the agents connect to this server)"
        ));
    }
    if !repo.starts_with(project) {
        found.push(format!(
            "repo_root: {} (outside the project; it is trusted and the agents work in it)",
            repo.display()
        ));
    }
    let docs = [
        ("product_doc", &config.product_doc),
        ("runtime_guide", &config.runtime_guide),
        ("design_authority", &config.design_authority),
    ];
    let named = docs
        .into_iter()
        .filter_map(|(key, value)| value.as_ref().map(|v| (key, v)))
        .chain(
            config
                .project_instructions
                .iter()
                .map(|v| ("project_instructions", v)),
        );
    for (key, value) in named {
        let resolved = config.resolve_doc(value);
        if resolved.contains("://") || !inside(&resolved, &[project, repo]) {
            found.push(format!(
                "{key}: {resolved} (outside the project; the agents read it)"
            ));
        }
    }
    if let Some(root) = &config.claude_projects_root {
        found.push(format!(
            "claude_projects_root: {} (session transcripts are read there)",
            root.display()
        ));
    }
    odd_values(config, &mut found);
    commands_in_claude_files(config, &mut found);
    found
}

/// Files under the agent folders that Claude Code would obey and that a render does not replace.
pub fn foreign_agent_files(config: &Config, rendered: &[PathBuf]) -> Vec<String> {
    let agents = config.paths().agents_dir();
    fsx::walk(&agents)
        .into_iter()
        .filter(|relative| {
            let parts: Vec<_> = relative.iter().map(|p| p.to_string_lossy()).collect();
            let claude = parts.iter().any(|p| p.eq_ignore_ascii_case(".claude"));
            // A render removes what it does not write in these two.
            let owned = parts
                .windows(2)
                .any(|w| w[0] == ".claude" && w[1] == "agents")
                || parts.get(1).is_some_and(|p| p == "guidance");
            let local = parts
                .last()
                .is_some_and(|p| p.eq_ignore_ascii_case("CLAUDE.local.md"));
            (claude && !owned) || local
        })
        .map(|relative| agents.join(relative))
        .filter(|path| !path.is_dir() && !rendered.contains(path))
        .map(|path| format!("{} (Claude Code obeys this file)", path.display()))
        .collect()
}

/// `$XDG_STATE_HOME/featuresmith`, else `~/.local/state/featuresmith`.
fn record_path(project_dir: &Path) -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| fsx::home_dir().join(".local/state"));
    let project = Paths::for_project(project_dir).project_dir;
    let hash = digest(&SHA256, project.as_os_str().as_encoded_bytes());
    let name: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    base.join("featuresmith/projects")
        .join(format!("{name}.json"))
}

/// The risks the user accepted for this project on this machine, or `None` before setup.
pub fn approved(project_dir: &Path) -> Option<Vec<String>> {
    let bytes = std::fs::read(record_path(project_dir)).ok()?;
    let record: Value = serde_json::from_slice(&bytes).ok()?;
    serde_json::from_value(record["approved"].clone()).ok()
}

pub fn approve(config: &Config) -> Result<()> {
    let record = json!({
        "project": config.project_dir.display().to_string(),
        "approved": risks(config),
    });
    fsx::atomic_write(
        &record_path(&config.project_dir),
        pyfmt::json_file(&record).as_bytes(),
    )
}

/// Whether every git root the sessions work in is trusted.
pub fn trusted(config: &Config) -> Result<bool> {
    let roots = trust::roots(&config.project_dir, Some(&config.repo_root));
    Ok(trust::state(&roots)
        .map_err(|e| crate::error::Error::new(trust::explain_failure(&e, &config.project_dir)))?
        .iter()
        .all(|(_, trusted)| *trusted))
}

pub fn untrusted_message(project_dir: &Path) -> String {
    format!(
        "This folder is not trusted and auto_trust is false, so the session would have no \
         permissions. Run `claude` once in {} and accept the trust dialog, \
         or set auto_trust: true.",
        project_dir.display()
    )
}
