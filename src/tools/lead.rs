//! The lead agent's intent tools.

use std::sync::Arc;

use serde_json::json;

use super::{Answer, Args, Project, ok, path};
use crate::error::Result;
use crate::workflow::{self, Store};
use crate::{bail, pyfmt, secrets};

fn store(project: &Project) -> Store {
    project.store("Lead intent", "intent_id", project.paths.intents_root())
}

fn guard(value: &str, field: &str) -> Result<()> {
    workflow::validate_message(value)?;
    secrets::guard(value, field, "Lead intent files")
}

pub fn call(project: &Arc<Project>, name: &str, args: &Args) -> Answer {
    let store = store(project);
    let id = args.str("intent_id");
    match name {
        "create_lead_intent" => {
            let (title, scope_body) = (args.str("title"), args.str("scope_body"));
            store.validate_id(id)?;
            guard(title, "title")?;
            guard(scope_body, "scope_body")?;
            let header = workflow::chat_header(
                "Intent ID",
                id,
                pyfmt::strip(title),
                scope_body,
                &project.config.project_name,
                &project.paths.project_dir,
            );
            let dir = store.create(id, &[("chat.md", header)], &["briefs", "handoffs"])?;
            let (files, dirs) = workflow::listing(&dir)?;
            ok([
                ("intent_id", json!(id)),
                ("intent_dir", path(&dir)),
                ("created_files", json!(files)),
                ("created_dirs", json!(dirs)),
            ])
        }
        "handoff_lead_to_spec" => handoff(project, &store, args),
        "count_lead_chats" => {
            let dir = store.dir(id)?;
            store.require_files(&dir)?;
            let messages = store.read_chat(&dir, "chat.md")?;
            ok([
                ("intent_id", json!(id)),
                ("intent_dir", path(&dir)),
                ("count", json!(messages.len())),
            ])
        }
        "read_lead_chats" => {
            let selection = args.selection()?;
            let dir = store.dir(id)?;
            store.require_files(&dir)?;
            let messages = store.read_chat(&dir, "chat.md")?;
            let mut fields = vec![("intent_id", json!(id)), ("intent_dir", path(&dir))];
            fields.extend(selection.describe(&messages));
            ok(fields)
        }
        "append_lead_chat" => {
            let (author, message) = (args.str("author"), args.str("message"));
            workflow::validate_author(author)?;
            guard(message, "message")?;
            let dir = store.dir(id)?;
            let _lock = store.lock(id)?;
            store.require_files(&dir)?;
            store.append(&store.file(&dir, "chat.md")?, author, message)?;
            ok([
                ("intent_id", json!(id)),
                ("chat_file", path(&dir.join("chat.md"))),
            ])
        }
        other => Err(crate::error::Error::new(format!("no such tool: {other}")).into()),
    }
}

fn handoff(project: &Project, store: &Store, args: &Args) -> Answer {
    let id = args.str("intent_id");
    let task_id = args.str("task_id");
    let task_name = args.str("task_name");
    let brief = args.str("intent_brief_path");
    let supporting = args.str("supporting_files");
    let status = args.str("status");
    store.validate_id(id)?;
    workflow::validate_task_id(task_id)?;
    let check = || -> Result<()> {
        if status != "approved_for_spec" {
            bail!("status must be 'approved_for_spec'");
        }
        guard(brief, "intent_brief_path")?;
        guard(task_name, "task_name")?;
        if !pyfmt::strip(supporting).is_empty() {
            guard(supporting, "supporting_files")?;
        }
        Ok(())
    };
    check()?;
    let dir = store.dir(id)?;
    let supporting = match pyfmt::strip(supporting) {
        "" => String::new(),
        files => format!("\nSupporting files:\n{files}"),
    };
    let (brief, task_name) = (pyfmt::strip(brief), pyfmt::strip(task_name));
    let chat = format!(
        "Intent brief approved: `{brief}`\nStatus: `{status}`\nSuggested spec task:\n- Task ID: {task_id}\n- Task Name: {task_name}\n- Source: {brief}{supporting}"
    );
    let shared = format!(
        "Hey spec agent, here is the approved product intent. Please execute your spec flow.\n\nIntent brief: `{brief}`\nLead intent: `{}`\nSuggested spec task:\n- Task ID: {task_id}\n- Task Name: {task_name}{supporting}",
        dir.join("chat.md").display()
    );
    {
        let _lock = store.lock(id)?;
        store.require_files(&dir)?;
        store.append(&store.file(&dir, "chat.md")?, "Lead", &chat)?;
    }
    let handoff_file = project.append_shared("Lead", &shared)?;
    ok([
        ("intent_id", json!(id)),
        ("task_id", json!(task_id)),
        ("status", json!(status)),
        ("chat_file", path(&dir.join("chat.md"))),
        ("handoff_chat_file", path(&handoff_file)),
    ])
}
