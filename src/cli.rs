//! The command line.

use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use clap::{Parser, Subcommand, ValueEnum};

use crate::config::{self, Config};
use crate::error::{Error, Result};
use crate::paths::Paths;
use crate::render::{self, Options};
use crate::sessions::Store;
use crate::setup::{self, Outcome};
use crate::usage::UsageError;
use crate::wait::{self, WaitOptions, say};
use crate::{doctor, hook, mcp, start, status, trust, update, usage};

const NOTICES: &str = include_str!("../THIRD-PARTY-NOTICES.md");

#[derive(Parser)]
#[command(
    name = "featuresmith",
    about = "Featuresmith: one agent that takes a feature from idea to tested code.",
    long_about = "Featuresmith: one agent that takes a feature from idea to tested code.\n\n\
                  Without a command, sets the project up if needed and starts the agent. \
                  Arguments after `--` go to claude.",
    args_conflicts_with_subcommands = true,
    version
)]
struct Cli {
    /// Accept the detected settings without asking
    #[arg(long)]
    yes: bool,
    /// Arguments for claude
    #[arg(last = true)]
    claude_args: Vec<String>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Agent {
    Lead,
    Spec,
    Build,
}

impl Agent {
    fn name(self) -> &'static str {
        match self {
            Agent::Lead => "lead",
            Agent::Spec => "spec",
            Agent::Build => "build",
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// Set the project up: detect the settings, confirm them once, render
    Setup {
        /// Accept the detected settings without asking
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Run the stdio MCP server for one agent
    Serve {
        #[arg(long)]
        agent: Agent,
        /// Project directory (holds .featuresmith/)
        #[arg(long)]
        project: PathBuf,
    },
    /// Render the templates into <project>/.featuresmith/agents/
    Render {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Report stale files without writing
        #[arg(long)]
        check: bool,
        /// Render only this agent (repeatable)
        #[arg(long = "agent")]
        agents: Vec<Agent>,
        /// A templates directory instead of the built-in one
        #[arg(long)]
        templates: Option<PathBuf>,
        /// Exit 3 without writing while a spec or build session runs
        #[arg(long)]
        if_idle: bool,
    },
    /// Hook entry points
    #[command(subcommand)]
    Hook(HookName),
    /// Mark the project's git root(s) as trusted workspaces for headless sessions
    Trust {
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Show what each spec and build session is doing; changes nothing
    Status {
        /// Project directory (default: found from the current folder)
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Exit when a session finishes its turn (exit 4: a session shows no activity)
    Wait {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Session id (repeatable); default: any running
        #[arg(long = "session")]
        sessions: Vec<String>,
        /// Seconds between checks
        #[arg(long, default_value_t = 2.0)]
        interval: f64,
        /// Give up after this many seconds (exit 1)
        #[arg(long)]
        timeout: Option<f64>,
        /// Test seam: replaces lead.stall_minutes
        #[arg(long, hide = true)]
        stall_seconds: Option<u64>,
    },
    /// Print 5-hour and 7-day Claude usage
    Usage {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Test seam: replaces the endpoint
        #[arg(long, hide = true)]
        usage_url: Option<String>,
    },
    /// Pause the lowest-priority session when 5-hour usage reaches the threshold
    WatchUsage {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Percent of the 5-hour window (default: lead.usage_threshold)
        #[arg(long, allow_negative_numbers = true)]
        threshold: Option<i64>,
        /// Seconds between usage checks
        #[arg(long, default_value_t = 300.0)]
        interval: f64,
        /// Test seam: replaces the endpoint
        #[arg(long, hide = true)]
        usage_url: Option<String>,
    },
    /// Check tools, config and rendered files
    Doctor {
        #[arg(long, default_value = ".")]
        project: PathBuf,
        #[arg(long)]
        templates: Option<PathBuf>,
    },
    /// Install the latest release over this program
    Update,
    /// Print the version
    Version {
        /// Print the licences of the libraries in this program
        #[arg(long)]
        licenses: bool,
    },
}

#[derive(Subcommand)]
enum HookName {
    /// PostToolUse hook on the Agent tool
    RegisterSubagent {
        #[arg(long)]
        agent: Agent,
        #[arg(long)]
        project: PathBuf,
    },
}

fn absolute(project: &std::path::Path) -> PathBuf {
    Paths::for_project(project).project_dir
}

fn fail(command: &str, error: &dyn std::fmt::Display, code: i32) -> i32 {
    say(
        &mut std::io::stderr(),
        &format!("featuresmith {command}: {error}"),
    );
    code
}

fn load(project: &std::path::Path) -> Result<Config> {
    config::load(&absolute(project))
}

fn render_command(
    project: PathBuf,
    check: bool,
    agents: &[Agent],
    templates: Option<PathBuf>,
    if_idle: bool,
) -> i32 {
    let out = &mut std::io::stdout();
    let project = absolute(&project);
    let config = load(&project);
    if if_idle && config.as_ref().is_ok_and(|c| Store::new(c).any_running()) {
        return 3;
    }
    let agents: Vec<String> = agents.iter().map(|a| a.name().to_string()).collect();
    let options = Options {
        templates: templates.as_deref(),
        agents: &agents,
        check,
    };
    let report = match config.and_then(|c| render::render_project(&c, &options)) {
        Ok(report) => report,
        Err(error) => return fail("render", &error, 2),
    };
    for line in &report.summaries {
        say(out, line);
    }
    if check {
        for path in &report.stale {
            say(out, &format!("STALE {}", path.display()));
        }
        if !report.stale.is_empty() {
            say(out, "Run `featuresmith render` to regenerate.");
            return 1;
        }
        say(
            out,
            &format!("OK {} file(s) up to date", report.unchanged.len()),
        );
        return 0;
    }
    for path in &report.written {
        say(out, &format!("Wrote {}", path.display()));
    }
    for path in &report.removed {
        say(out, &format!("Removed {}", path.display()));
    }
    say(
        out,
        &format!(
            "{} written, {} unchanged, {} removed",
            report.written.len(),
            report.unchanged.len(),
            report.removed.len()
        ),
    );
    0
}

fn trust_command(project: PathBuf) -> i32 {
    let config = match load(&project) {
        Ok(config) => config,
        Err(error) => return fail("trust", &error, 2),
    };
    let roots = trust::roots(&config.project_dir, Some(&config.repo_root));
    match trust::ensure_trusted(&roots) {
        Ok(report) => {
            for line in report.lines() {
                say(&mut std::io::stdout(), &line);
            }
            0
        }
        Err(error) => fail(
            "trust",
            &trust::explain_failure(&error, &config.project_dir),
            1,
        ),
    }
}

fn status_command(project: Option<PathBuf>) -> i32 {
    let project = match project {
        Some(project) => Ok(project),
        None => current_dir().and_then(|cwd| setup::find_project(&cwd)),
    };
    match project.and_then(|project| load(&project)) {
        Ok(config) => {
            for line in status::lines(&config, SystemTime::now()) {
                say(&mut std::io::stdout(), &line);
            }
            0
        }
        Err(error) => fail("status", &error, 2),
    }
}

fn wait_command(
    project: PathBuf,
    sessions: Vec<String>,
    interval: f64,
    timeout: Option<f64>,
    stall_seconds: Option<u64>,
) -> i32 {
    let run = || -> Result<i32> {
        let config = load(&project)?;
        let options = WaitOptions {
            sessions,
            interval,
            timeout,
            stall: Duration::from_secs(
                stall_seconds.unwrap_or(config.stall_minutes.saturating_mul(60)),
            ),
            projects_root: config.projects_root(),
        };
        wait::wait(&Store::new(&config), &options, &mut std::io::stdout())
    };
    run().unwrap_or_else(|error| fail("wait", &error, 2))
}

fn usage_command(url: Option<&str>) -> i32 {
    let out = &mut std::io::stdout();
    match usage::fetch(url) {
        Ok(found) => {
            for line in usage::describe(&found) {
                say(out, &line);
            }
            0
        }
        Err(UsageError::Unavailable) => {
            say(out, "usage: unavailable");
            0
        }
        Err(UsageError::Failed(why)) => {
            say(out, &format!("usage: error: {why}"));
            1
        }
    }
}

fn watch_command(
    project: PathBuf,
    threshold: Option<i64>,
    interval: f64,
    url: Option<&str>,
) -> i32 {
    const NAME: &str = "watch-usage";
    let config = match load(&project) {
        Ok(config) => config,
        Err(error) => return fail(NAME, &error, 2),
    };
    let threshold = threshold.unwrap_or(i64::from(config.usage_threshold));
    if !(1..=100).contains(&threshold) {
        return fail(NAME, &"--threshold must be from 1 to 100", 2);
    }
    let (out, err) = (&mut std::io::stdout(), &mut std::io::stderr());
    wait::watch_usage(&Store::new(&config), threshold, interval, url, out, err)
        .unwrap_or_else(|error| fail(NAME, &error, 1))
}

fn doctor_command(project: PathBuf, templates: Option<PathBuf>) -> i32 {
    let out = &mut std::io::stdout();
    let checks = doctor::run(&absolute(&project), templates.as_deref());
    for check in &checks {
        say(out, &check.line());
    }
    let failed = checks
        .iter()
        .filter(|c| c.status == doctor::Status::Fail)
        .count();
    if failed > 0 {
        say(out, &format!("{failed} problem(s)"));
        1
    } else {
        say(out, "All required checks passed");
        0
    }
}

fn current_dir() -> Result<PathBuf> {
    std::env::current_dir()
        .map_err(|e| Error::new(format!("Cannot read the current directory: {e}")))
}

fn setup_command(project: Option<PathBuf>, yes: bool) -> Result<i32> {
    let project = match project {
        Some(project) => absolute(&project),
        None => setup::find_project(&current_dir()?)?,
    };
    Ok(match setup::interactive(&project, yes)? {
        Outcome::Done => {
            say(
                &mut std::io::stdout(),
                &format!(
                    "\nSet up {}. Start the agent with `featuresmith` in that folder.\n\
                 Commit .featuresmith/config.yml and .featuresmith/.gitignore when you are ready.",
                    project.display()
                ),
            );
            0
        }
        Outcome::Stopped(code) => code,
    })
}

fn dispatch(cli: Cli) -> i32 {
    let Some(command) = cli.command else {
        return current_dir()
            .and_then(|cwd| start::run(&cwd, cli.yes, &cli.claude_args))
            .unwrap_or_else(|error| {
                say(&mut std::io::stderr(), &format!("featuresmith: {error}"));
                1
            });
    };
    match command {
        Command::Setup { yes, project } => {
            setup_command(project, yes || cli.yes).unwrap_or_else(|error| fail("setup", &error, 1))
        }
        Command::Serve { agent, project } => load(&project)
            .and_then(|config| mcp::serve(agent.name(), config))
            .map_or_else(|error| fail("serve", &error, 1), |()| 0),
        Command::Render {
            project,
            check,
            agents,
            templates,
            if_idle,
        } => render_command(project, check, &agents, templates, if_idle),
        Command::Hook(HookName::RegisterSubagent { agent, project }) => {
            let (code, message) =
                hook::run(agent.name(), &absolute(&project), std::io::stdin().lock());
            if let Some(message) = message {
                let _ = writeln!(std::io::stderr(), "{message}");
            }
            code
        }
        Command::Trust { project } => trust_command(project),
        Command::Status { project } => status_command(project),
        Command::Wait {
            project,
            sessions,
            interval,
            timeout,
            stall_seconds,
        } => wait_command(project, sessions, interval, timeout, stall_seconds),
        Command::Usage { usage_url, .. } => usage_command(usage_url.as_deref()),
        Command::WatchUsage {
            project,
            threshold,
            interval,
            usage_url,
        } => watch_command(project, threshold, interval, usage_url.as_deref()),
        Command::Doctor { project, templates } => doctor_command(project, templates),
        Command::Update => update::run(&mut std::io::stdout())
            .map_or_else(|error| fail("update", &error, 1), |()| 0),
        Command::Version { licenses } => {
            let out = &mut std::io::stdout();
            if licenses {
                let _ = out.write_all(NOTICES.as_bytes());
            } else {
                say(out, &format!("featuresmith {}", render::VERSION));
            }
            0
        }
    }
}

/// Parse the arguments, run, and return the exit code (2 for a usage error).
pub fn run() -> i32 {
    dispatch(Cli::parse())
}
