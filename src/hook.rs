//! PostToolUse hook on the Agent tool: register each workflow subagent in the slot registry.
//!
//! It takes the agent ID from `tool_response.agentId`, the role from `tool_input.subagent_type`, the
//! workflow and Task ID from the launch prompt, and an optional `Nickname:` line. Exit 0 means
//! registered or not a workflow role; exit 2 means registration failed, and the agent sees why.

use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::error::{Error, Result};
use crate::paths::Paths;
use crate::registry::{self, SlotRef, normalize_role};
use crate::{bail, pyfmt};

/// `subagent_type` -> registry role, per orchestrator.
pub fn default_roles(agent: &str) -> &'static [(&'static str, &'static str)] {
    match agent {
        "build" => &[
            ("planner", "planner"),
            ("plan_reviewer", "plan_reviewer"),
            ("implementation_engineer", "implementation_engineer"),
            ("implementation_reviewer", "implementation_reviewer"),
            ("independent_final_validator", "independent_final_validator"),
            ("investigator", "investigator"),
        ],
        "spec" => &[
            ("scout", "scout"),
            ("researcher", "researcher"),
            ("general_advisor", "advisor"),
            ("reconciliation_advisor", "advisor"),
            ("assignment_engineer", "assignment_engineer"),
            ("assignment_reviewer", "assignment_reviewer"),
            ("spec_writer", "spec_writer"),
            ("spec_reviewer", "spec_reviewer"),
        ],
        _ => &[],
    }
}

/// The default table, extended by the roles file the renderer wrote from the manifest.
fn role_for(agent: &str, paths: &Paths, subagent_type: &str) -> Option<String> {
    let wanted = normalize_role(subagent_type);
    let extra = std::fs::read_to_string(paths.agent_root(agent).join("roles.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let from_file = extra
        .as_ref()
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(key, _)| normalize_role(key) == wanted)
        .filter_map(|(_, value)| value.as_str().map(normalize_role))
        .next_back();
    from_file.or_else(|| {
        let found = default_roles(agent).iter().find(|(key, _)| *key == wanted);
        found.map(|(_, role)| role.to_string())
    })
}

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("built-in pattern")
}

static WORKFLOW_LINE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?im)^\s*(?:workitem_id|specflow_id|specflow id|intent_id|intent id)\s*:\s*`?([A-Za-z0-9][A-Za-z0-9._-]*)`?\s*$",
    )
});
static TASK_LINE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?im)^\s*task id\s*:\s*`?([A-Za-z0-9][A-Za-z0-9._-]*)`?\s*$"));
static NICKNAME_LINE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?im)^\s*nickname\s*:\s*(.+?)\s*$"));
// Launches that carry only an assignment path.
static ASSIGNMENT_PATH: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?:specflows|workitems|intents)/([A-Za-z0-9][A-Za-z0-9._-]*)/assignments/([A-Za-z0-9][A-Za-z0-9._-]*)/",
    )
});

/// `(workflow, task, nickname)` from a launch prompt.
fn parse_slot(prompt: &str) -> Result<(String, String, Option<String>)> {
    let first = |regex: &Regex| regex.captures(prompt).map(|c| c[1].to_string());
    let ids = match (first(&WORKFLOW_LINE), first(&TASK_LINE)) {
        (Some(workflow), Some(task)) => Some((workflow, task)),
        _ => ASSIGNMENT_PATH
            .captures(prompt)
            .map(|c| (c[1].to_string(), c[2].to_string())),
    };
    let Some((workflow, task)) = ids else {
        bail!(
            "the launch prompt has no workitem/specflow/intent ID and Task ID lines, and no assignment path"
        );
    };
    Ok((workflow, task, first(&NICKNAME_LINE)))
}

/// Register the subagent in `event`, unless it is not a workflow role.
fn register_from_event(agent: &str, project_dir: &Path, event: &Value) -> Result<()> {
    if event["tool_name"] != "Agent" {
        return Ok(());
    }
    let paths = Paths::for_project(project_dir);
    let input = &event["tool_input"];
    let subagent_type = input["subagent_type"].as_str().unwrap_or_default();
    if subagent_type.is_empty() {
        return Ok(());
    }
    let Some(role) = role_for(agent, &paths, subagent_type) else {
        return Ok(());
    };
    let agent_id = event["tool_response"]["agentId"]
        .as_str()
        .unwrap_or_default();
    if agent_id.is_empty() {
        bail!("the Agent tool result carried no agentId.");
    }
    let prompt = input["prompt"].as_str().unwrap_or_default();
    let (workflow_id, task_id, nickname) =
        parse_slot(prompt).map_err(|e| Error::new(format!("{e}.")))?;
    let slot = SlotRef {
        orchestrator: agent,
        workflow_id: &workflow_id,
        task_id: &task_id,
        role: &role,
    };
    registry::register(&paths, slot, agent_id, nickname.as_deref())
        .map_err(|e| Error::new(format!("ValueError: {e}.")))
}

/// The usual mistake, input that is no JSON at all, is worded as before; others as the parser does.
fn json_error(text: &str, error: &serde_json::Error) -> String {
    let starts_a_value = text.starts_with(['{', '[', '"', '-'])
        || text.starts_with(|c: char| c.is_ascii_digit())
        || ["true", "false", "null"]
            .iter()
            .any(|word| text.starts_with(word));
    if starts_a_value {
        error.to_string()
    } else {
        "Expecting value: line 1 column 1 (char 0)".to_string()
    }
}

/// The hook: returns the exit code and, on failure, the message for stderr.
pub fn run(agent: &str, project_dir: &Path, mut stdin: impl Read) -> (i32, Option<String>) {
    let mut text = String::new();
    let outcome = stdin
        .read_to_string(&mut text)
        .map_err(|e| Error::new(format!("the hook input cannot be read ({e}).")))
        .and_then(|_| {
            let text = pyfmt::strip(&text);
            serde_json::from_str::<Value>(text).map_err(|e| {
                let why = json_error(text, &e);
                Error::new(format!("the hook input is not valid JSON ({why})."))
            })
        })
        .and_then(|event| {
            if !event.is_object() {
                bail!("the hook input is not a JSON object.");
            }
            register_from_event(agent, project_dir, &event)
        });
    match outcome {
        Ok(()) => (0, None),
        Err(error) => (
            2,
            Some(format!(
                "Automatic subagent registration failed: {error} Call `register_subagent` yourself for this agent."
            )),
        ),
    }
}
