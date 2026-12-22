//! Cases of the handoff and hook tools that the recorded sequences do not reach.

mod support;

use std::path::Path;

use serde_json::{Value, json};
use support::{PROGRAM, Sandbox, answer, finish, text, write};

const SUMMARY: &str = "# Implementation Summary\n\n\
**Final accepted implementation commit:** `0123456789abcdef0123456789abcdef01234567`\n\n\
## Completion Claim Map\n\n\
| Requirement | Verdict | Evidence | Evidence type | Commit | Notes |\n\
|---|---|---|---|---|---|\n\
| AC-1 | met | `src/x.py` | `repository` | `0123456789abcdef0123456789abcdef01234567` | Static. |\n";

#[test]
fn a_handoff_takes_only_the_canonical_summary_and_a_completed_status() {
    let sandbox = Sandbox::configured("handoff-paths", "");
    let mut server = sandbox.server("build");
    let created = answer(&server.call(
        "create_build_workitem",
        json!({"workitem_id": "owner", "title": "Handoff", "scope_body": "Scope"}),
    ));
    assert_eq!(created["ok"], true, "{created}");
    let build = sandbox
        .project
        .join(".featuresmith/state/build")
        .display()
        .to_string();
    let relative = "workitems/owner/summaries/implementation-summary.md";
    let absolute = format!("{build}/{relative}");
    write(Path::new(&absolute), SUMMARY);
    let mut handoff = |path: &str, status: &str| {
        answer(&server.call(
            "handoff_build_to_spec",
            json!({"workitem_id": "owner", "implementation_summary_path": path,
                   "source_spec_path": "specflows/f/specs/spec.md", "task_id": "NEXT-1",
                   "task_name": "Continue", "status": status}),
        ))
    };
    let refused = |result: &Value, message: &str| {
        assert_eq!(result["ok"], false, "{result}");
        assert!(
            result["error"]
                .as_str()
                .is_some_and(|e| e.contains(message)),
            "{result}"
        );
    };
    for path in [
        format!("{}/{relative}", sandbox.root.display()),
        format!("{build}/workitems/other/summaries/implementation-summary.md"),
        format!("{build}/./{relative}"),
        format!("{build}//{relative}"),
        format!("{build}/workitems/../{relative}"),
    ] {
        refused(&handoff(&path, "completed"), "must be exactly");
    }
    for status in ["", "pending", "done", "incomplete"] {
        refused(&handoff(&absolute, status), "status must be");
    }
    for path in [relative, absolute.as_str()] {
        for status in ["completed", "complete", " Complete ", " COMPLETED "] {
            let done = handoff(path, status);
            assert_eq!(
                (done["ok"].clone(), done["status"].clone()),
                (json!(true), json!("completed")),
                "{done}"
            );
        }
    }
    let count = answer(&server.call("count_handoffs", json!({})));
    assert_eq!(count["count"], 8, "{count}");
    assert_eq!(
        std::fs::read_to_string(&absolute).expect("summary"),
        SUMMARY
    );
}

#[test]
fn a_specflow_without_an_advice_folder_gets_one() {
    let sandbox = Sandbox::configured("handoff-advice", "");
    let mut server = sandbox.server("spec");
    server.call(
        "create_specflow",
        json!({"specflow_id": "old", "title": "T", "scope_body": "Scope."}),
    );
    let advice = sandbox
        .project
        .join(".featuresmith/state/spec/specflows/old/advice");
    std::fs::remove_dir(&advice).expect("remove");
    let assigned = answer(&server.call(
        "create_advisor_assignment",
        json!({"specflow_id": "old", "task_id": "A-1", "task_name": "Advise", "mode": "independent_decision",
               "decision_question": "Which?", "approved_outcome": "Safe.", "user_approved_constraints": "None.",
               "options_visible": "A; B.", "claims_requiring_verification": "None.",
               "changed_boundaries_requiring_closure": "None.", "primary_lens": "security_authority",
               "focus": "Risk.", "inputs": "- x", "source": "Test", "scope": "Advice only."}),
    ));
    assert_eq!(assigned["ok"], true, "{assigned}");
    assert!(advice.is_dir());
}

#[test]
fn the_hook_reads_relative_assignment_paths_and_ignores_others_without_a_database() {
    let sandbox = Sandbox::configured("handoff-hook", "");
    let hook = |subagent: &str, prompt: &str| {
        let event = json!({"tool_name": "Agent", "tool_input": {"subagent_type": subagent, "prompt": prompt},
                           "tool_response": {"agentId": "abc"}});
        finish(
            sandbox
                .command(PROGRAM)
                .args(["hook", "register-subagent", "--agent", "build", "--project"])
                .arg(&sandbox.project),
            &event.to_string(),
        )
    };
    let registry = sandbox.project.join(".featuresmith/state/registry.sqlite3");
    for (subagent, prompt) in [
        ("Explore", "anything"),
        ("scout", "workitem_id: a\nTask ID: b"),
    ] {
        let done = hook(subagent, prompt);
        assert_eq!(
            (done.status.code(), text(&done.stderr)),
            (Some(0), String::new())
        );
    }
    assert!(!registry.exists());
    let done = hook(
        "planner",
        "Read workitems/wi-2/assignments/S3/planner-assignment.md",
    );
    assert!(done.status.success(), "{}", text(&done.stderr));
    let db = rusqlite::Connection::open(registry).expect("open");
    let slot: (String, String) = db
        .query_row("SELECT workflow_id, task_id FROM subagent_slots", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .expect("row");
    assert_eq!(slot, ("wi-2".to_string(), "S3".to_string()));
}
