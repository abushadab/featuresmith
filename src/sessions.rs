//! Headless spec and build sessions driven by the lead agent (DESIGN section 10).
//!
//! A session is a series of `claude -p` turns that share one Claude session id. Each turn is a
//! detached process; `state/lead/sessions/<id>.json` says which one is current. The status comes
//! from the recorded PID plus the stream-json log, so any process (the MCP server, `wait`,
//! `watch-usage`) can answer it without talking to the others.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Map, Value, json};

use crate::config::Config;
use crate::error::{Error, Result};
use crate::turn::{self, Decision, TurnStatus};
use crate::{bail, exec, fsx, guard, process, pyfmt, trust};

/// Linux limits one argument to 128 KiB.
const MAX_PROMPT_BYTES: usize = 120_000;

static SESSION_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")
        .expect("built-in pattern")
});

/// Why a session operation did not happen.
#[derive(Debug)]
pub enum SessionError {
    /// The request cannot be done.
    Refused(Error),
    /// Claude Code could not be started.
    Launch(Error),
}

impl From<Error> for SessionError {
    fn from(error: Error) -> Self {
        SessionError::Refused(error)
    }
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SessionError::Refused(e) | SessionError::Launch(e) => write!(f, "{e}"),
        }
    }
}

type Outcome<T> = std::result::Result<T, SessionError>;

#[derive(Clone)]
pub struct Record(pub Map<String, Value>);

impl Record {
    pub fn text(&self, key: &str) -> &str {
        self.0.get(key).and_then(Value::as_str).unwrap_or_default()
    }

    pub fn id(&self) -> &str {
        self.text("session_id")
    }

    pub fn status(&self) -> &str {
        self.text("status")
    }

    pub fn is_running(&self) -> bool {
        self.status() == "running"
    }

    pub fn int(&self, key: &str) -> i64 {
        self.0.get(key).and_then(Value::as_i64).unwrap_or_default()
    }

    pub fn pid(&self) -> Option<u32> {
        self.0
            .get("pid")
            .and_then(Value::as_u64)
            .and_then(|p| u32::try_from(p).ok())
    }

    pub fn alive(&self) -> bool {
        process::alive(
            self.pid(),
            self.0.get("pid_start_ticks").and_then(Value::as_u64),
        )
    }

    fn set(&mut self, key: &str, value: impl Into<Value>) {
        self.0.insert(key.to_string(), value.into());
    }
}

/// The latest turn's result.
pub struct FinalTurn {
    pub text: String,
    pub error: Option<String>,
    pub status: Option<TurnStatus>,
    pub decisions: Vec<Decision>,
}

pub struct Store {
    root: PathBuf,
    project_dir: PathBuf,
    repo_root: PathBuf,
    claude_executable: String,
    auto_trust: bool,
    permission_mode: &'static str,
    /// The config asks for more than the user accepted on this machine.
    unapproved: bool,
    agents_dir: PathBuf,
}

fn session_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| Error::new("Cannot read random bytes"))?;
    bytes[6] = bytes[6] & 0x0f | 0x40; // version 4
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

impl Store {
    pub fn new(config: &Config) -> Self {
        let paths = config.paths();
        Self {
            root: paths.sessions_root(),
            agents_dir: paths.featuresmith_dir().join("agents"),
            project_dir: config.project_dir.clone(),
            repo_root: config.repo_root.clone(),
            claude_executable: config.claude_executable.clone(),
            auto_trust: config.auto_trust,
            permission_mode: match config.permissions.as_str() {
                "bypass" => "bypassPermissions",
                _ => "auto",
            },
            unapproved: guard::approved(&config.project_dir)
                .is_some_and(|accepted| accepted != guard::risks(config)),
        }
    }

    fn record_path(&self, id: &str) -> Result<PathBuf> {
        if !SESSION_ID.is_match(id) {
            bail!("session_id must be a session ID returned by start_session");
        }
        Ok(self.root.join(format!("{id}.json")))
    }

    fn lock(&self) -> Result<fsx::FileLock> {
        fsx::lock(&self.root.join(".lock"))
    }

    fn parse(path: &Path) -> Option<Record> {
        let text = std::fs::read_to_string(path).ok()?;
        let record = Record(serde_json::from_str(&text).ok()?);
        (!record.id().is_empty()).then_some(record)
    }

    fn read(&self, id: &str) -> Result<Record> {
        let path = self.record_path(id)?;
        if !path.is_file() {
            bail!("No such session: {id}");
        }
        Self::parse(&path).ok_or_else(|| Error::new(format!("Cannot read session record: {id}")))
    }

    fn write(&self, record: &mut Record) -> Result<()> {
        record.set("updated", pyfmt::now_iso());
        let path = self.record_path(record.id())?;
        let text = pyfmt::json_file(&Value::Object(record.0.clone()));
        fsx::atomic_write(&path, text.as_bytes())
    }

    /// Settle a `running` record: alive stays running, otherwise judge the log.
    fn refresh(&self, mut record: Record) -> Result<Record> {
        if !record.is_running() || record.alive() {
            return Ok(record);
        }
        let summary = turn::summarize_stream(Path::new(record.text("log_path")), record.id());
        record.set("status", if summary.completed { "idle" } else { "failed" });
        record.set("error", Some(summary.error).filter(|e| !e.is_empty()));
        self.write(&mut record)?;
        Ok(record)
    }

    pub fn get(&self, id: &str) -> Result<Record> {
        let _lock = self.lock()?;
        self.refresh(self.read(id)?)
    }

    fn files(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|e| e == "json"))
            .collect();
        files.sort();
        files
    }

    pub fn all(&self) -> Result<Vec<Record>> {
        if !self.root.is_dir() {
            return Ok(Vec::new());
        }
        let _lock = self.lock()?;
        let mut records = Vec::new();
        for path in self.files() {
            if let Some(record) = Self::parse(&path) {
                records.push(self.refresh(record)?);
            }
        }
        records.sort_by(|a, b| (a.int("created_ns"), a.id()).cmp(&(b.int("created_ns"), b.id())));
        Ok(records)
    }

    /// The records as they are on disk, for a reader that must change nothing: no lock, and a
    /// session whose process has ended may still say `running`. Records are replaced by a rename,
    /// so none is read half written.
    pub fn snapshot(&self) -> Vec<Record> {
        self.files()
            .iter()
            .filter_map(|path| Self::parse(path))
            .collect()
    }

    /// Whether a session's process is alive. Never rewrites a record.
    pub fn any_running(&self) -> bool {
        self.files()
            .iter()
            .filter_map(|path| Self::parse(path))
            .any(|record| record.is_running() && record.alive())
    }

    pub fn final_turn(&self, record: &Record) -> FinalTurn {
        let summary = turn::summarize_stream(Path::new(record.text("log_path")), record.id());
        let text = summary.final_message;
        FinalTurn {
            status: (!text.is_empty())
                .then(|| turn::parse_turn_status(&text))
                .flatten(),
            decisions: turn::parse_decisions(&text),
            error: Some(summary.error).filter(|e| !e.is_empty()),
            text,
        }
    }

    /// What callers see of a record. `with_turn` reads the log for the turn's status and summary.
    pub fn public(&self, record: &Record, with_turn: bool) -> Map<String, Value> {
        let status = (with_turn && !record.is_running())
            .then(|| self.final_turn(record).status)
            .flatten();
        let field = |key: &str| record.0.get(key).cloned().unwrap_or(Value::Null);
        let only = |wanted: &str, key: &str| {
            if record.status() == wanted {
                field(key)
            } else {
                Value::Null
            }
        };
        let fields = [
            ("session_id", field("session_id")),
            ("agent", field("agent")),
            ("label", field("label")),
            ("priority", field("priority")),
            ("status", field("status")),
            ("pid", only("running", "pid")),
            ("turn", field("turn")),
            ("turn_status", json!(status.as_ref().and_then(|s| s.status))),
            (
                "summary",
                json!(status.as_ref().map(|s| s.summary.as_str())),
            ),
            ("log_file", field("log_path")),
            ("created", field("created")),
            ("updated", field("updated")),
            ("resume_after", only("paused", "resume_after")),
        ];
        fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect()
    }

    /// Headless sessions ignore the project's permissions until its git root is trusted.
    fn ensure_trust(&self) -> Result<()> {
        let roots = trust::roots(&self.project_dir, Some(&self.repo_root));
        let done = if self.auto_trust {
            trust::ensure_trusted(&roots).map(|_| true)
        } else {
            trust::state(&roots).map(|state| state.iter().all(|(_, trusted)| *trusted))
        };
        match done {
            Ok(true) => Ok(()),
            Ok(false) => bail!("{}", guard::untrusted_message(&self.project_dir)),
            Err(error) => Err(Error::new(trust::explain_failure(
                &error,
                &self.project_dir,
            ))),
        }
    }

    fn command(&self, record: &Record, prompt: &str, resume: bool) -> Outcome<Command> {
        if prompt.len() > MAX_PROMPT_BYTES {
            return Err(SessionError::Launch(Error::new(format!(
                "Prompt is {} bytes; the argv limit is {MAX_PROMPT_BYTES}",
                prompt.len()
            ))));
        }
        let mut command = Command::new(exec::resolve_executable(&self.claude_executable));
        // The prompt is a positional argument; keep it from reading as an option.
        let prompt = if prompt.starts_with('-') {
            format!("\n{prompt}")
        } else {
            prompt.to_string()
        };
        let mcp_config = Path::new(record.text("cwd")).join(".mcp.json");
        command
            .arg("-p")
            .arg(prompt)
            // Claude Code also reads `.mcp.json` in every folder above, and a headless session starts
            // what it finds there without asking. Only our own servers may run.
            .args(["--strict-mcp-config", "--mcp-config"])
            .arg(mcp_config)
            // It also obeys `.claude/settings.local.json` at the git root, hooks included. Our own
            // settings are the `project` ones of the agent folder.
            .args(["--setting-sources", "user,project"])
            .args(["--output-format", "stream-json", "--verbose"])
            .args(["--permission-mode", self.permission_mode])
            .arg(if resume { "--resume" } else { "--session-id" })
            .arg(record.id())
            .current_dir(record.text("cwd"))
            .env("CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS", "0");
        Ok(command)
    }

    fn launch(&self, record: &mut Record, prompt: &str, resume: bool) -> Outcome<()> {
        guard::refuse_committed_files(&self.project_dir)?;
        if self.unapproved {
            return Err(Error::new(
                "The config, or a file in the repository's `.claude/` that carries a command, changed in \
                 a way you have not accepted on this machine. \
                 Run `featuresmith` in the project first.",
            )
            .into());
        }
        self.ensure_trust()?;
        let turn = record.int("turn") + 1;
        let directory = self.root.join(record.id());
        let stdout = directory.join(format!("turn-{turn}.jsonl"));
        let stderr = directory.join(format!("turn-{turn}.stderr.log"));
        let cwd = record.text("cwd");
        if !Path::new(cwd).is_dir() {
            return Err(Error::new(format!(
                "{cwd} does not exist; run `featuresmith render` (or `featuresmith setup`) to create the agent roots"
            ))
            .into());
        }
        let command = self.command(record, prompt, resume)?;
        let (pid, ticks) = process::spawn_detached(command, &stdout, &stderr).map_err(|e| {
            SessionError::Launch(Error::new(format!("Failed to start Claude: {e}")))
        })?;
        record.set("status", "running");
        record.set("pid", pid);
        record.set("pid_start_ticks", ticks);
        record.set("turn", turn);
        record.set("log_path", stdout.display().to_string());
        record.set("stderr_path", stderr.display().to_string());
        record.set("error", Value::Null);
        record.set("paused_at", Value::Null);
        record.set("resume_after", Value::Null);
        Ok(())
    }

    /// Record a turn that just started. A process nothing knows of must not keep running.
    fn write_launched(&self, record: &mut Record) -> Outcome<()> {
        let Err(error) = self.write(record) else {
            return Ok(());
        };
        let pid = record.pid().filter(|_| record.alive());
        let stopped = pid.is_some_and(|pid| process::kill(pid).is_ok());
        let what = if stopped {
            "it was stopped"
        } else {
            "it could not be stopped"
        };
        Err(SessionError::Launch(Error::new(format!(
            "Claude started (pid {}), but the session could not be recorded, so {what}: {error}",
            record.int("pid")
        ))))
    }

    pub fn start(
        &self,
        agent: &str,
        prompt: &str,
        label: &str,
        priority: i64,
    ) -> Outcome<Map<String, Value>> {
        let refuse = |text: &str| Err(SessionError::Refused(Error::new(text)));
        if !["spec", "build"].contains(&agent) {
            return refuse("agent must be 'spec' or 'build'");
        }
        if pyfmt::strip(prompt).is_empty() {
            return refuse("prompt must not be empty");
        }
        if pyfmt::strip(label).is_empty() {
            return refuse("label must not be empty");
        }
        let created_ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        let Value::Object(fields) = json!({
            "session_id": session_id()?,
            "agent": agent,
            "label": pyfmt::strip(label),
            "priority": priority,
            "cwd": self.agents_dir.join(agent).display().to_string(),
            "pid": null,
            "pid_start_ticks": null,
            "turn": 0,
            "status": "idle",
            "log_path": "",
            "created": pyfmt::now_iso(),
            "created_ns": created_ns,
        }) else {
            return refuse("cannot build a session record");
        };
        let mut record = Record(fields);
        let lock = self.lock()?;
        self.launch(&mut record, prompt, false)?;
        self.write_launched(&mut record)?;
        drop(lock);
        Ok(self.public(&record, true))
    }

    pub fn resume(&self, id: &str, message: &str) -> Outcome<Map<String, Value>> {
        if pyfmt::strip(message).is_empty() {
            return Err(Error::new("message must not be empty").into());
        }
        let lock = self.lock()?;
        let mut record = self.refresh(self.read(id)?)?;
        if record.is_running() || record.alive() {
            return Err(Error::new(format!(
                "Session {id} is still running (pid {}); wait for its turn to finish",
                record.int("pid")
            ))
            .into());
        }
        self.launch(&mut record, message, true)?;
        self.write_launched(&mut record)?;
        drop(lock);
        Ok(self.public(&record, true))
    }

    pub fn set_priority(&self, id: &str, priority: i64) -> Outcome<Map<String, Value>> {
        let lock = self.lock()?;
        let mut record = self.refresh(self.read(id)?)?;
        record.set("priority", priority);
        self.write(&mut record)?;
        drop(lock);
        Ok(self.public(&record, true))
    }

    /// SIGINT the session's recorded PID (never a group or a name) and mark it paused.
    pub fn pause(&self, id: &str, resume_after: Option<String>) -> Outcome<Map<String, Value>> {
        let lock = self.lock()?;
        let mut record = self.refresh(self.read(id)?)?;
        if !record.is_running() {
            return Err(Error::new(format!(
                "Session {id} is not running (status: {})",
                record.status()
            ))
            .into());
        }
        // Check the identity again right before signalling, so a reused PID is never hit.
        let pid = record.pid().filter(|_| record.alive());
        let Some(pid) = pid else {
            return Err(Error::new(format!(
                "Process {} is no longer the session's process",
                record.int("pid")
            ))
            .into());
        };
        process::interrupt(pid)?;
        record.set("status", "paused");
        record.set("paused_at", pyfmt::now_iso());
        record.set("resume_after", resume_after);
        self.write(&mut record)?;
        drop(lock);
        Ok(self.public(&record, true))
    }
}
