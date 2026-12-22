//! The MCP tools of each agent.

mod build;
mod lead;
mod schema;
mod session;
mod spec;
mod subagent;

use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::config::Config;
use crate::error::{Error, Result};
use crate::paths::Paths;
use crate::workflow::{self, Selection, Store};
use crate::{bail, fsx, secrets};

fn schema_text(agent: &str) -> &'static str {
    match agent {
        "lead" => include_str!("schemas/lead.json"),
        "spec" => include_str!("schemas/spec.json"),
        _ => include_str!("schemas/build.json"),
    }
}

/// The tools one agent is offered, in order, with their schemas.
pub fn list(agent: &str) -> Vec<Value> {
    serde_json::from_str(schema_text(agent)).unwrap_or_default()
}

/// Arguments that passed the schema.
pub struct Args(Map<String, Value>);

impl Args {
    pub fn str(&self, name: &str) -> &str {
        self.0.get(name).and_then(Value::as_str).unwrap_or_default()
    }

    pub fn opt_str(&self, name: &str) -> Option<&str> {
        self.0.get(name).and_then(Value::as_str)
    }

    pub fn int(&self, name: &str) -> i64 {
        self.opt_int(name).unwrap_or_default()
    }

    pub fn opt_int(&self, name: &str) -> Option<i64> {
        self.0.get(name).and_then(Value::as_i64)
    }

    pub fn selection(&self) -> Result<Selection> {
        Selection::new(
            self.int("count"),
            self.opt_int("start"),
            self.opt_int("end"),
        )
    }
}

/// How a tool ends when it does not answer.
pub enum Failure {
    /// Answered as `{"ok": false, "error": ...}`.
    Refused(Error),
    /// An MCP tool error.
    Raised(Error),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Failure::Refused(error)
    }
}

pub type Answer = std::result::Result<Value, Failure>;

/// `{"ok": true, ...fields}` in the given order.
pub fn ok(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Answer {
    let mut map = Map::new();
    map.insert("ok".to_string(), Value::Bool(true));
    map.extend(fields.into_iter().map(|(k, v)| (k.to_string(), v)));
    Ok(Value::Object(map))
}

pub fn path(path: &std::path::Path) -> Value {
    Value::from(path.display().to_string())
}

/// What every tool of one server works with.
pub struct Project {
    pub paths: Paths,
    pub config: Config,
}

impl Project {
    pub fn new(config: Config) -> Self {
        Self {
            paths: config.paths(),
            config,
        }
    }

    pub fn design_authority(&self) -> bool {
        self.config
            .doc_exists(self.config.design_authority.as_deref())
    }

    pub fn handoff_lock(&self) -> Result<fsx::FileLock> {
        fsx::lock(&self.paths.handoffs_root().join(".chat.lock"))
    }

    fn handoff_chat(&self) -> Result<std::path::PathBuf> {
        let path = self.paths.handoff_chat();
        let root = self.paths.handoffs_root();
        if !fsx::resolve(&path).starts_with(fsx::resolve(&root)) {
            bail!("Invalid handoff chat path");
        }
        if fsx::is_symlink(&path) && path.exists() {
            bail!("Handoff chat must not be a symlink");
        }
        fsx::create_dir_all(&root)?;
        if !path.exists() {
            let header =
                "# Cross-Agent Handoffs\n\nReadable lead, spec and build handoff thread.\n\n---\n";
            fsx::atomic_write(&path, header.as_bytes())?;
        }
        if !path.is_file() {
            bail!("Handoff chat path is not a file");
        }
        Ok(path)
    }

    /// Append to the handoff thread all agents share.
    pub fn append_handoff(&self, author: &str, message: &str) -> Result<std::path::PathBuf> {
        workflow::validate_author(author)?;
        workflow::validate_message(message)?;
        secrets::guard(message, "message", "handoff chat")?;
        let _lock = self.handoff_lock()?;
        let path = self.handoff_chat()?;
        workflow::append_chat_unlocked(&path, author, message, "handoff chat")?;
        Ok(path)
    }

    fn handoff_messages(&self) -> Result<(std::path::PathBuf, Vec<workflow::Message>)> {
        let _lock = self.handoff_lock()?;
        let path = self.handoff_chat()?;
        let text = workflow::read_required(&path, "handoff chat")?;
        Ok((path, workflow::parse_chat(&text)))
    }

    /// The handoff to another agent: the flow's own chat first, then the shared thread.
    pub fn append_shared(&self, author: &str, message: &str) -> Result<std::path::PathBuf> {
        self.append_handoff(author, message)
            .map_err(|e| Error::new(format!("Failed to append cross-agent handoff: {e}")))
    }

    pub fn store(
        &self,
        label: &'static str,
        id_label: &'static str,
        root: std::path::PathBuf,
    ) -> Store {
        Store {
            label,
            id_label,
            root,
        }
    }
}

fn handoff_tool(project: &Project, name: &str, args: &Args) -> Answer {
    match name {
        "append_handoff" => {
            let file = project.append_handoff(args.str("author"), args.str("message"))?;
            ok([("chat_file", path(&file))])
        }
        "count_handoffs" => {
            let (file, messages) = project.handoff_messages()?;
            ok([("chat_file", path(&file)), ("count", json!(messages.len()))])
        }
        _ => {
            let selection = args.selection()?;
            let (file, messages) = project.handoff_messages()?;
            let mut fields = vec![("chat_file", path(&file))];
            fields.extend(selection.describe(&messages));
            ok(fields)
        }
    }
}

fn dispatch(project: &Arc<Project>, agent: &str, name: &str, args: &Args) -> Answer {
    match name {
        "register_subagent" | "check_subagent_slot" | "check_subagent_context" => {
            subagent::call(project, name, args)
        }
        "append_handoff" | "count_handoffs" | "read_handoffs" => handoff_tool(project, name, args),
        "start_session"
        | "resume_session"
        | "list_sessions"
        | "read_session_result"
        | "set_session_priority"
        | "pause_session" => session::call(project, name, args),
        _ => match agent {
            "lead" => lead::call(project, name, args),
            "spec" => spec::call(project, name, args),
            _ => build::call(project, name, args),
        },
    }
}

/// What the caller receives.
pub struct Reply {
    pub text: String,
    pub structured: Option<Value>,
    pub is_error: bool,
}

fn error_reply(text: String) -> Reply {
    Reply {
        text,
        structured: None,
        is_error: true,
    }
}

/// Run one tool call.
pub fn call(
    project: &Arc<Project>,
    agent: &str,
    name: &str,
    arguments: &Map<String, Value>,
) -> Reply {
    let tools = list(agent);
    let Some(tool) = tools.iter().find(|tool| tool["name"] == name) else {
        return error_reply(format!("Unknown tool: '{name}'"));
    };
    let args = match schema::validate(name, &tool["inputSchema"], arguments) {
        Ok(values) => Args(values),
        Err(text) => return error_reply(text),
    };
    let value = match dispatch(project, agent, name, &args) {
        Ok(value) => value,
        Err(Failure::Refused(error)) => json!({"ok": false, "error": error.to_string()}),
        Err(Failure::Raised(error)) => {
            return error_reply(format!("Error calling tool '{name}': {error}"));
        }
    };
    Reply {
        text: value.to_string(),
        structured: Some(value),
        is_error: false,
    }
}
