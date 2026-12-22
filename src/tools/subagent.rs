//! The slot registry and context check, which every agent gets.

use std::sync::Arc;

use chrono::Utc;
use serde_json::{Map, Value, json};

use super::{Answer, Args, Failure, Project};
use crate::context::{self, Decision};
use crate::registry::{self, SlotDecision, SlotRef};

pub fn call(project: &Arc<Project>, name: &str, args: &Args) -> Answer {
    let projects_root = project.config.projects_root();
    let settings = context::Settings {
        projects_root: &projects_root,
        window_tokens: project.config.context_window_tokens,
    };
    let slot = SlotRef {
        orchestrator: args.str("orchestrator"),
        workflow_id: args.str("workflow_id"),
        task_id: args.str("task_id"),
        role: args.str("role"),
    };
    match name {
        "register_subagent" => {
            registry::register(
                &project.paths,
                slot,
                args.str("agent_id"),
                args.opt_str("nickname"),
            )
            .map_err(Failure::Raised)?;
            Ok(json!({"registered": true}))
        }
        "check_subagent_slot" => {
            let decision =
                registry::evaluate_slot(&project.paths, &settings, slot, args.opt_str("nickname"))
                    .map_err(Failure::Raised)?;
            Ok(match decision {
                SlotDecision::Spawn { reason: None } => json!({"recommendation": "spawn_new"}),
                SlotDecision::Spawn {
                    reason: Some(reason),
                } => {
                    json!({"recommendation": "spawn_new", "reason": reason})
                }
                SlotDecision::Resume {
                    agent_id,
                    cache_minutes,
                    nickname,
                } => {
                    let mut map = Map::new();
                    map.insert("agent_id".into(), Value::from(agent_id));
                    map.insert(
                        "cache_expires_in_minutes".into(),
                        Value::from(cache_minutes),
                    );
                    map.insert("recommendation".into(), Value::from("resume"));
                    if let Some(nickname) = nickname {
                        map.insert("nickname".into(), Value::from(nickname));
                    }
                    Value::Object(map)
                }
            })
        }
        _ => {
            let decision = context::evaluate(args.str("agent_id"), &settings, Utc::now())
                .map_err(Failure::Raised)?;
            let recommendation = match decision {
                Decision::Spawn { .. } => "spawn_new",
                Decision::Resume { .. } => "resume",
            };
            Ok(json!({"recommendation": recommendation}))
        }
    }
}
