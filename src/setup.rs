//! `featuresmith setup`: detect the settings, ask one question, render, trust and check.

use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::{self, Config};
use crate::detect::{self, Detected};
use crate::doctor::{self, Status};
use crate::error::{Error, Result};
use crate::paths::Paths;
use crate::render::{self, Options};
use crate::templates::Templates;
use crate::wait::say;
use crate::{bail, exec, fsx, guard, trust, yaml};

const NO_TERMINAL: &str = "Setup asks a question, and this is not a terminal. Run `featuresmith setup` in a \
terminal, or pass `--yes` to accept the detected settings.";

/// Set one top-level or second-level key of the example config, keeping its comment.
fn set_value(lines: &mut Vec<String>, key: &str, value: &str) {
    let prefix = format!("{key}:");
    let Some(at) = lines.iter().position(|line| line.starts_with(&prefix)) else {
        return;
    };
    let indent = key.len() - key.trim_start().len();
    let comment = lines[at]
        .find(" #")
        .map(|c| (c, lines[at][c..].trim_start().to_string()));
    // A list or mapping written below the key goes with it.
    while lines.get(at + 1).is_some_and(|next| {
        next.len() - next.trim_start().len() > indent && next.trim_start().starts_with("- ")
    }) {
        lines.remove(at + 1);
    }
    let mut line = format!("{key}: {value}");
    if let Some((column, comment)) = comment {
        let width = column.max(line.len()) + 1;
        line = format!("{line:<width$}{comment}");
    }
    lines[at] = line;
}

/// The example config with the detected values in it.
pub fn config_text(detected: &Detected, stage: &str) -> Result<String> {
    let example = Templates::Embedded
        .read_text("config.example.yml")
        .ok_or_else(|| Error::new("The built-in config example is missing"))?;
    let mut lines: Vec<String> = example.lines().map(str::to_string).collect();
    let optional =
        |value: &Option<String>| value.as_deref().map_or("null".to_string(), yaml::quote);
    set_value(
        &mut lines,
        "project_name",
        &yaml::quote(&detected.project_name),
    );
    if detected.instructions != ["AGENTS.md", "CLAUDE.md"] {
        let names: Vec<String> = detected
            .instructions
            .iter()
            .map(|n| yaml::quote(n))
            .collect();
        set_value(
            &mut lines,
            "project_instructions",
            &format!("[{}]", names.join(", ")),
        );
    }
    set_value(&mut lines, "product_doc", &optional(&detected.product_doc));
    set_value(
        &mut lines,
        "runtime_guide",
        &optional(&detected.runtime_guide),
    );
    set_value(
        &mut lines,
        "design_authority",
        &optional(&detected.design_authority),
    );
    set_value(&mut lines, "stage", stage);
    Ok(lines.join("\n") + "\n")
}

fn summary(config: &Config) -> Vec<String> {
    let list = |items: &[String]| {
        if items.is_empty() {
            "none".to_string()
        } else {
            items.join(", ")
        }
    };
    let docs: Vec<String> = [
        ("product", &config.product_doc),
        ("runtime", &config.runtime_guide),
        ("design", &config.design_authority),
    ]
    .iter()
    .filter_map(|(name, value)| value.as_ref().map(|v| format!("{name}: {v}")))
    .collect();
    let identity = match (&config.commit_name, &config.commit_email) {
        (Some(name), Some(email)) => format!("{name} <{email}>"),
        _ => "from git config".to_string(),
    };
    vec![
        format!("  name              {}", config.project_name),
        format!("  repo root         {}", config.repo_root.display()),
        format!(
            "  instruction files {}",
            if config.project_instructions.is_empty() {
                "none (`edit` can name some, such as CONTRIBUTING.md)".to_string()
            } else {
                list(&config.project_instructions)
            }
        ),
        format!("  docs              {}", list(&docs)),
        format!("  stage             {}", config.stage),
        format!("  commit identity   {identity}"),
        format!("  mode              {}", config.mode),
    ]
}

/// What the user must know before the first start.
fn permissions_note(config: &Config) -> &'static str {
    if config.permissions == "bypass" {
        "The background sessions run with permission prompts switched off: deny rules \
         and a ban on pushing limit them, but this is no sandbox, so use it only on code you trust."
    } else {
        "The background sessions work without asking you: Claude Code's auto mode checks what they do and \
         blocks what looks dangerous, and they cannot push. This is no sandbox, so use it only on code you trust."
    }
}

/// What the user has not yet accepted on this machine.
fn unaccepted(config: &Config) -> Result<Vec<String>> {
    let accepted = guard::approved(&config.project_dir);
    let mut found = guard::risks(config);
    found.retain(|line| accepted.as_ref().is_none_or(|a| !a.contains(line)));
    if accepted.is_none() && config.paths().agents_dir().is_dir() {
        let check = Options {
            check: true,
            ..Options::default()
        };
        let planned = render::render_project(config, &check)?.planned;
        found.extend(guard::foreign_agent_files(config, &planned));
    }
    Ok(found)
}

fn trust_explanation(config: &Config) -> String {
    let file = trust::claude_json_path().display().to_string();
    if !config.auto_trust {
        return format!(
            "auto_trust is false, so {file} is left alone. Background sessions are blocked until you run \
             `claude` once in this folder and accept the trust dialog."
        );
    }
    // A worktree's main checkout is one of them, and nobody would guess it.
    let others: String = trust::roots(&config.project_dir, Some(&config.repo_root))
        .iter()
        .filter(|root| **root != config.project_dir)
        .map(|root| format!("\nIt trusts this folder too: {}", root.display()))
        .collect();
    format!(
        "Setup also marks this repository as a trusted folder in your Claude settings file\n\
         ({file}), as if you had accepted Claude Code's trust dialog. Without that, the background\n\
         sessions that write and build your feature get none of their permissions and cannot work.\n\
         To say no, answer `edit` and set `auto_trust: false`.{others}"
    )
}

#[derive(PartialEq)]
enum Answer {
    Yes,
    No,
    Edit,
}

fn ask_line(input: &mut impl BufRead, out: &mut impl Write, question: &str) -> Result<String> {
    let _ = write!(out, "{question} ");
    let _ = out.flush();
    let mut line = String::new();
    let read = input
        .read_line(&mut line)
        .map_err(|e| Error::new(e.to_string()))?;
    if read == 0 {
        bail!("No answer (input closed); nothing more was done.");
    }
    Ok(line.trim().to_lowercase())
}

/// With `careful`, Enter alone means no.
fn ask_use(input: &mut impl BufRead, out: &mut impl Write, careful: bool) -> Result<Answer> {
    let choices = if careful { "[y/N/edit]" } else { "[Y/n/edit]" };
    loop {
        match ask_line(input, out, &format!("Use these settings? {choices}"))?.as_str() {
            "" if careful => return Ok(Answer::No),
            "" | "y" | "yes" => return Ok(Answer::Yes),
            "n" | "no" => return Ok(Answer::No),
            "e" | "edit" => return Ok(Answer::Edit),
            _ => say(out, "Answer y, n or edit."),
        }
    }
}

fn ask_stage(input: &mut impl BufRead, out: &mut impl Write) -> Result<&'static str> {
    say(
        out,
        "I cannot tell from the repository whether people already use this project.",
    );
    loop {
        let question = "Stage? [production/pre_production]";
        match ask_line(input, out, question)?.as_str() {
            "production" | "prod" => return Ok("production"),
            "pre_production" | "pre" | "pre-production" => return Ok("pre_production"),
            _ => say(out, "Answer production or pre_production."),
        }
    }
}

/// Open `$EDITOR` on the file. False when there is no editor to open.
fn edit(path: &Path) -> Result<bool> {
    let editor = std::env::var("EDITOR").unwrap_or_default();
    if editor.trim().is_empty() {
        return Ok(false);
    }
    // Through the shell, so `EDITOR="code --wait"` works.
    let status = Command::new("sh")
        .arg("-c")
        .arg(format!("{editor} \"$1\""))
        .arg("sh")
        .arg(path)
        .status()
        .map_err(|e| Error::new(format!("Cannot run $EDITOR: {e}")))?;
    if !status.success() {
        bail!(
            "$EDITOR ended with an error; edit {} and run `featuresmith setup` again.",
            path.display()
        );
    }
    Ok(true)
}

/// The project a command in `cwd` is about: the nearest folder with a config, else the git root.
pub fn find_project(cwd: &Path) -> Result<PathBuf> {
    let cwd = fsx::resolve(cwd);
    if let Some(found) = cwd
        .ancestors()
        .find(|dir| Paths::for_project(dir).config_path().is_file())
    {
        return Ok(found.to_path_buf());
    }
    let inside = Command::new("git")
        .arg("-C")
        .arg(&cwd)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|_| Error::new("git is not on PATH; the agents commit through git."))?;
    if !inside.status.success() {
        bail!(
            "{} is not a git repository. Run `git init` (or go to your project) first.",
            cwd.display()
        );
    }
    Ok(trust::git_root(&cwd))
}

/// How the dialog ended.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Done,
    /// The user declined or has a file to edit first.
    Stopped(i32),
}

/// Settle the config: show it, ask once, and write it. Nothing else is touched.
pub fn agree(
    project: &Path,
    yes: bool,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<std::result::Result<Config, i32>> {
    guard::refuse_committed_files(project)?;
    let path = Paths::for_project(project).config_path();
    let existing = path.is_file();
    let mut text = None;
    let mut config = if existing {
        config::load(project)?
    } else {
        let detected = detect::detect(project);
        let stage = match detected.stage {
            Some(stage) => stage,
            None if yes => {
                say(
                    out,
                    "Stage is not clear from the repository; using production, the careful choice.",
                );
                "production"
            }
            None => ask_stage(input, out)?,
        };
        let generated = config_text(&detected, stage)?;
        let data = yaml::load(&generated)?;
        text = Some(generated);
        config::parse(&data, project)?
    };
    let write = |text: &Option<String>| -> Result<()> {
        match text {
            Some(text) => fsx::atomic_write(&path, text.as_bytes()),
            None => Ok(()),
        }
    };
    let mut wrote = false;
    loop {
        let kept = if existing {
            " (from the existing config)"
        } else {
            ""
        };
        say(out, &format!("Settings for this project{kept}:"));
        for line in summary(&config) {
            say(out, &line);
        }
        say(
            out,
            "Everything else keeps its default; you can change any of it later in .featuresmith/config.yml.",
        );
        say(out, "");
        say(out, &trust_explanation(&config));
        say(out, permissions_note(&config));
        let risky = unaccepted(&config)?;
        if !risky.is_empty() {
            say(
                out,
                "\nThese come with the files in this project. They can run programs or reach outside it:",
            );
            for line in &risky {
                say(out, &format!("  {line}"));
            }
        }
        if yes {
            if !risky.is_empty() {
                bail!(
                    "`--yes` does not accept the settings listed above. Run `featuresmith setup` in a \
                     terminal, or change them in {}.",
                    path.display()
                );
            }
            break;
        }
        match ask_use(input, out, !risky.is_empty())? {
            Answer::Yes => break,
            Answer::No => {
                let done = if wrote {
                    format!(
                        "{} was written; nothing else was changed, rendered or trusted.",
                        path.display()
                    )
                } else {
                    "Nothing was changed.".to_string()
                };
                say(
                    out,
                    &format!("{done} Run `featuresmith setup` when you are ready."),
                );
                return Ok(Err(1));
            }
            Answer::Edit => {
                write(&text)?;
                wrote |= text.is_some();
                text = None;
                if !edit(&path)? {
                    say(
                        out,
                        &format!("Edit {} and then run `featuresmith` again.", path.display()),
                    );
                    return Ok(Err(0));
                }
                config = config::load(project)?;
            }
        }
    }
    write(&text)?;
    guard::approve(&config)?;
    Ok(Ok(config))
}

/// Render, trust and check a project whose config is agreed.
fn apply(config: &Config, out: &mut impl Write) -> Result<i32> {
    let report = render::render_project(config, &Options::default())?;
    say(out, "");
    say(
        out,
        &format!(
            "Rendered the agent files ({} written).",
            report.written.len()
        ),
    );
    if config.auto_trust {
        let roots = trust::roots(&config.project_dir, Some(&config.repo_root));
        match trust::ensure_trusted(&roots) {
            Ok(report) => {
                for line in report.lines() {
                    say(out, &line);
                }
            }
            Err(error) => say(out, &trust::explain_failure(&error, &config.project_dir)),
        }
    }
    let checks = doctor::run(&config.project_dir, None);
    say(out, "");
    for check in &checks {
        say(out, &check.line());
    }
    let failed = checks.iter().filter(|c| c.status == Status::Fail).count();
    if failed > 0 {
        say(
            out,
            &format!("{failed} problem(s). Fix them, then run `featuresmith`."),
        );
        return Ok(1);
    }
    Ok(0)
}

/// The whole setup, for a project found by `find_project`.
pub fn run(
    project: &Path,
    yes: bool,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<Outcome> {
    if exec::which(&exec::resolve_executable("claude")).is_none() {
        bail!(
            "Claude Code (`claude`) is not on PATH. Install it first: https://code.claude.com/docs/en/setup"
        );
    }
    let config = match agree(project, yes, input, out)? {
        Ok(config) => config,
        Err(code) => return Ok(Outcome::Stopped(code)),
    };
    match apply(&config, out)? {
        0 => Ok(Outcome::Done),
        code => Ok(Outcome::Stopped(code)),
    }
}

/// Setup from the command line.
pub fn interactive(project: &Path, yes: bool) -> Result<Outcome> {
    let stdin = std::io::stdin();
    if !yes && !stdin.is_terminal() {
        bail!("{NO_TERMINAL}");
    }
    run(project, yes, &mut stdin.lock(), &mut std::io::stdout())
}
