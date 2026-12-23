//! `featuresmith` with no subcommand: set up if needed, bring the rendered files up to date and
//! start the lead agent.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::config::{self, Config};
use crate::error::Result;
use crate::render::{self, Options, VERSION};
use crate::sessions::Store;
use crate::setup::{self, Outcome};
use crate::{bail, exec, fsx, guard};

fn say(text: &str) {
    eprintln!("featuresmith: {text}");
}

fn numbers(version: &str) -> Vec<u64> {
    version
        .split(['-', '+'])
        .next()
        .unwrap_or_default()
        .split('.')
        .map(|n| n.parse().unwrap_or(0))
        .collect()
}

fn stamp(config: &Config) -> Value {
    std::fs::read(config.paths().render_stamp())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn recorded_program_exists(config: &Config) -> bool {
    stamp(config)["program"]
        .as_str()
        .is_some_and(|program| Path::new(program).is_file())
}

/// Why the rendered files must be rendered again, or `None`.
fn outdated(config: &Config) -> Option<String> {
    let stamp = stamp(config);
    let Some(version) = stamp["version"].as_str() else {
        return Some("an earlier version".to_string());
    };
    if numbers(VERSION) > numbers(version) {
        return Some(format!("version {version}"));
    }
    let program = stamp["program"].as_str().unwrap_or_default();
    (!Path::new(program).is_file()).then(|| format!("a program that is gone ({program})"))
}

fn update_rendered(config: &Config) -> Result<()> {
    let Some(from) = outdated(config) else {
        return Ok(());
    };
    if Store::new(config).any_running() {
        say(&format!(
            "the agent files are from {from}, but a spec or build session is running; starting without updating them."
        ));
        return Ok(());
    }
    match render::render_project(config, &Options::default()) {
        Ok(_) => say(&format!(
            "updated the agent files from {from} to version {VERSION}."
        )),
        // The old files still work while the program they call exists.
        Err(error) if recorded_program_exists(config) => say(&format!(
            "could not update the agent files to version {VERSION}; starting with the old ones: {error}"
        )),
        Err(error) => bail!("could not update the agent files: {error}"),
    }
    Ok(())
}

/// Start claude in the lead agent's folder, replacing this process.
fn launch(config: &Config, claude_args: &[String]) -> Result<i32> {
    let folder = config.paths().agent_root("lead");
    let claude = exec::resolve_executable(&config.claude_executable);
    let error = Command::new(&claude)
        // As for the sessions: with permission prompts off in the user's own settings, Claude Code
        // would start the servers of the repository's `.mcp.json` without asking. The flag comes last
        // because `--mcp-config` takes every word up to the next option.
        .arg("--mcp-config")
        .arg(folder.join(".mcp.json"))
        .arg("--strict-mcp-config")
        // Without `local`: that is the repository's `.claude/settings.local.json`, hooks included.
        .args(["--setting-sources", "user,project"])
        .args(claude_args)
        .current_dir(&folder)
        .exec();
    bail!(
        "Cannot start Claude Code: {}",
        fsx::os_error(&error, Path::new(&claude))
    );
}

pub fn run(cwd: &Path, yes: bool, claude_args: &[String]) -> Result<i32> {
    let project = setup::find_project(cwd)?;
    let paths = crate::paths::Paths::for_project(&project);
    guard::refuse_committed_files(&paths.project_dir)?;
    if !set_up(&project)? {
        match setup::interactive(&project, yes)? {
            Outcome::Done => {}
            Outcome::Stopped(code) => return Ok(code),
        }
        println!("\nStarting the agent.");
    }
    let config = config::load(&project)?;
    if !config.auto_trust && !guard::trusted(&config)? {
        bail!("{}", guard::untrusted_message(&config.project_dir));
    }
    update_rendered(&config)?;
    launch(&config, claude_args)
}

/// Set up on this machine: the user accepted these settings here, the agent files are there and the
/// roots are trusted. A config and rendered files alone can come with a clone.
fn set_up(project: &Path) -> Result<bool> {
    let paths = crate::paths::Paths::for_project(project);
    if !paths.config_path().is_file() || !paths.agent_root("lead").join("CLAUDE.md").is_file() {
        return Ok(false);
    }
    let Some(accepted) = guard::approved(project) else {
        return Ok(false);
    };
    let config = config::load(project)?;
    Ok(accepted == guard::risks(&config) && (!config.auto_trust || guard::trusted(&config)?))
}
