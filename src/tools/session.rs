//! The lead agent's session tools: start, resume, inspect and pause headless sessions.

use std::sync::Arc;

use serde_json::{Map, Value, json};

use super::{Answer, Args, Failure, Project};
use crate::sessions::{SessionError, Store};

impl From<SessionError> for Failure {
    fn from(error: SessionError) -> Self {
        match error {
            SessionError::Refused(e) => Failure::Refused(e),
            SessionError::Launch(e) => Failure::Raised(e),
        }
    }
}

fn answer(fields: Map<String, Value>) -> Answer {
    let mut map = Map::new();
    map.insert("ok".to_string(), Value::Bool(true));
    map.extend(fields);
    Ok(Value::Object(map))
}

pub fn call(project: &Arc<Project>, name: &str, args: &Args) -> Answer {
    let store = Store::new(&project.config);
    let id = args.str("session_id");
    match name {
        "start_session" => answer(store.start(
            args.str("agent"),
            args.str("prompt"),
            args.str("label"),
            args.int("priority"),
        )?),
        "resume_session" => answer(store.resume(id, args.str("message"))?),
        "set_session_priority" => answer(store.set_priority(id, args.int("priority"))?),
        "pause_session" => answer(store.pause(id, None)?),
        "list_sessions" => {
            let sessions: Vec<Value> = store
                .all()?
                .iter()
                .map(|record| Value::Object(store.public(record, true)))
                .collect();
            Ok(json!({"ok": true, "sessions": sessions}))
        }
        _ => {
            let record = store.get(id)?;
            let mut result = store.public(&record, false);
            if record.is_running() {
                result.insert("final_text".into(), Value::Null);
                result.insert("turn_status".into(), Value::Null);
                result.insert("decisions".into(), json!([]));
                result.insert(
                    "note".into(),
                    json!("The turn is still running; wait for it to finish."),
                );
            } else {
                let turn = store.final_turn(&record);
                result.insert("final_text".into(), json!(turn.text));
                result.insert(
                    "turn_status".into(),
                    turn.status.map_or(Value::Null, |s| s.to_json()),
                );
                result.insert(
                    "decisions".into(),
                    turn.decisions.iter().map(|d| d.to_json()).collect(),
                );
                result.insert("error".into(), json!(turn.error));
            }
            answer(result)
        }
    }
}
