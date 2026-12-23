//! Whether a subagent is worth resuming: its transcript, and the slot registry.

mod support;

use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use featuresmith::context::{Decision, Settings, evaluate, window_tokens};
use featuresmith::paths::Paths;
use featuresmith::registry::{self, SlotDecision, SlotRef, evaluate_slot, register};
use serde_json::{Value, json};
use support::{Sandbox, write};

const AGENT: &str = "ae0b86dc60ef81e6f";

fn now() -> DateTime<Utc> {
    "2026-10-19T12:00:00Z".parse().expect("time")
}

/// One model request `minutes_ago` before `at`.
fn request(
    at: DateTime<Utc>,
    minutes_ago: f64,
    cached: u64,
    ttl: Option<&str>,
    model: Option<&str>,
) -> Value {
    let mut creation = json!({"ephemeral_1h_input_tokens": 0, "ephemeral_5m_input_tokens": 0});
    if let Some(ttl) = ttl {
        creation[format!("ephemeral_{ttl}_input_tokens")] = json!(500);
    }
    let time = at - Duration::milliseconds((minutes_ago * 60_000.0) as i64);
    let mut record = json!({
        "type": "assistant",
        "timestamp": time.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "message": {"usage": {
            "input_tokens": 2,
            "cache_read_input_tokens": cached,
            "cache_creation_input_tokens": if ttl.is_some() { 500 } else { 0 },
            "cache_creation": creation,
            "output_tokens": 98,
        }},
    });
    if let Some(model) = model {
        record["message"]["model"] = json!(model);
    }
    record
}

fn transcript(root: &Path, agent: &str, records: &[Value], tail: &str) {
    let body: String = records.iter().map(|r| format!("{r}\n")).collect();
    write(
        &root.join(format!("-work/session-1/subagents/agent-{agent}.jsonl")),
        &(body + tail),
    );
}

struct World {
    projects: PathBuf,
    paths: Paths,
    _sandbox: Sandbox,
}

fn world(name: &str) -> World {
    let sandbox = Sandbox::new(name);
    World {
        projects: sandbox.root.join("transcripts"),
        paths: Paths::for_project(&sandbox.project),
        _sandbox: sandbox,
    }
}

impl World {
    fn settings(&self, window: Option<u64>) -> Settings<'_> {
        Settings {
            projects_root: &self.projects,
            window_tokens: window,
        }
    }

    fn evaluate(&self, window: Option<u64>) -> Decision {
        evaluate(AGENT, &self.settings(window), now()).expect("decision")
    }
}

const MILLION: Option<u64> = Some(1_000_000);

fn spawn(reason: &'static str) -> Decision {
    Decision::Spawn { reason }
}

fn resume(used_percent: u32, cache_minutes: i64) -> Decision {
    Decision::Resume {
        used_percent,
        cache_minutes,
    }
}

#[test]
fn a_warm_cache_resumes_until_the_safety_margin() {
    let it = world("context-cache");
    let one = |minutes, ttl| {
        transcript(
            &it.projects,
            AGENT,
            &[request(now(), minutes, 200_000, ttl, None)],
            "",
        );
        it.evaluate(MILLION)
    };
    // Half a record at the end of an active transcript is skipped.
    transcript(
        &it.projects,
        AGENT,
        &[
            request(now(), 90.0, 200_000, Some("1h"), None),
            request(now(), 20.0, 200_000, Some("1h"), None),
        ],
        "{\"type\":\"assistant\"",
    );
    assert_eq!(it.evaluate(MILLION), resume(20, 40));
    assert_eq!(one(56.0, Some("1h")), spawn("cache_expired"));
    assert_eq!(one(2.0, Some("5m")), resume(20, 3));
    assert_eq!(one(4.5, Some("5m")), spawn("cache_expired"));
    assert_eq!(one(10.0, None), spawn("cache_expired"));
    // A request that only reads keeps the last written lifetime.
    transcript(
        &it.projects,
        AGENT,
        &[
            request(now(), 50.0, 200_000, Some("1h"), None),
            request(now(), 30.0, 200_000, None, None),
        ],
        "",
    );
    assert!(matches!(
        it.evaluate(MILLION),
        Decision::Resume {
            cache_minutes: 30,
            ..
        }
    ));
}

#[test]
fn a_full_or_compacted_context_is_not_resumed() {
    let it = world("context-full");
    let fresh = || request(now(), 1.0, 749_400, Some("1h"), None);
    transcript(&it.projects, AGENT, &[fresh()], "");
    assert_eq!(it.evaluate(MILLION), spawn("context_full"));
    transcript(
        &it.projects,
        AGENT,
        &[
            fresh(),
            json!({"type": "system", "subtype": "compact_boundary"}),
            fresh(),
        ],
        "",
    );
    assert_eq!(it.evaluate(MILLION), spawn("compacted"));
}

#[test]
fn missing_transcripts_and_strange_ids_are_errors() {
    let it = world("context-errors");
    let error = |agent: &str| {
        evaluate(agent, &it.settings(MILLION), now())
            .expect_err("error")
            .to_string()
    };
    assert!(error(AGENT).contains("No Claude Code transcript found"));
    assert!(error("019f4a00-0000-7000-8000-000000000003").contains("No Claude Code transcript"));
    for agent in ["../x", "a*", "", "a/b"] {
        assert!(error(agent).contains("Agent tool"), "{agent}");
    }
    transcript(&it.projects, AGENT, &[json!({"type": "user"})], "");
    assert!(error(AGENT).contains("No context usage"));
}

#[test]
fn the_window_is_200k_unless_configured_or_shown_to_be_larger() {
    assert_eq!(
        window_tokens(None, Some("claude-sonnet-5-5"), 150_000),
        200_000
    );
    assert_eq!(window_tokens(None, None, 0), 200_000);
    assert_eq!(
        window_tokens(None, Some("claude-opus-5-5[1m]"), 10),
        1_000_000
    );
    assert_eq!(
        window_tokens(None, Some("claude-sonnet-5-5"), 400_000),
        1_000_000
    );
    assert_eq!(
        window_tokens(Some(500_000), Some("claude-opus-5-5[1m]"), 10),
        500_000
    );

    let it = world("context-window");
    let sonnet = Some("claude-sonnet-5-5");
    transcript(
        &it.projects,
        AGENT,
        &[request(now(), 1.0, 100_000, Some("1h"), sonnet)],
        "",
    );
    assert!(matches!(
        it.evaluate(None),
        Decision::Resume {
            used_percent: 50,
            ..
        }
    ));
    transcript(
        &it.projects,
        AGENT,
        &[request(now(), 1.0, 160_000, Some("1h"), sonnet)],
        "",
    );
    assert_eq!(it.evaluate(None), spawn("context_full"));
    // A transcript that already passed 200k must be on the large window.
    transcript(
        &it.projects,
        AGENT,
        &[request(now(), 1.0, 300_000, Some("1h"), None)],
        "",
    );
    assert!(matches!(
        it.evaluate(None),
        Decision::Resume {
            used_percent: 30,
            ..
        }
    ));
}

const SLOT: SlotRef<'static> = SlotRef {
    orchestrator: "build",
    workflow_id: "wi",
    task_id: "T-1",
    role: "plan_reviewer",
};

impl World {
    /// Register `agent` with a transcript of the given fill, `minutes` ago.
    fn agent(&self, agent: &str, nickname: Option<&str>, cached: u64, minutes: f64) {
        register(&self.paths, SLOT, agent, nickname).expect("register");
        transcript(
            &self.projects,
            agent,
            &[request(Utc::now(), minutes, cached, Some("1h"), None)],
            "",
        );
    }

    fn slot(&self, nickname: Option<&str>) -> SlotDecision {
        evaluate_slot(&self.paths, &self.settings(MILLION), SLOT, nickname).expect("slot")
    }

    /// `(agent, nickname, state)` of every row.
    fn rows(&self) -> Vec<(String, String, String)> {
        let db = rusqlite::Connection::open(self.paths.registry_path()).expect("open");
        let mut statement = db
            .prepare("SELECT agent_id, nickname, state FROM subagent_slots ORDER BY id")
            .expect("query");
        statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .expect("rows")
            .collect::<rusqlite::Result<_>>()
            .expect("rows")
    }
}

fn owner(agent: &str, nickname: Option<&str>) -> SlotDecision {
    SlotDecision::Resume {
        agent_id: agent.to_string(),
        cache_minutes: 49,
        nickname: nickname.map(str::to_string),
    }
}

const EMPTY: SlotDecision = SlotDecision::Spawn { reason: None };

#[test]
fn a_registered_agent_is_reused_and_a_new_one_supersedes_it() {
    let it = world("registry-reuse");
    assert_eq!(it.slot(None), EMPTY);
    it.agent("first", None, 110_000, 10.5);
    assert_eq!(it.slot(None), owner("first", None));
    it.agent("first", None, 110_000, 10.5);
    assert_eq!(it.rows().len(), 1, "registering again changes nothing");
    it.agent("second", None, 110_000, 10.5);
    assert_eq!(it.slot(None), owner("second", None));
    let states: Vec<String> = it.rows().into_iter().map(|r| r.2).collect();
    assert_eq!(states, ["superseded", "current"]);
    // Hyphens and underscores, and any case, name the same slot.
    let hyphen = SlotRef {
        role: "Plan-Reviewer",
        orchestrator: " BUILD ",
        ..SLOT
    };
    let found = evaluate_slot(&it.paths, &it.settings(MILLION), hyphen, None).expect("slot");
    assert_eq!(found, owner("second", None));
}

#[test]
fn without_a_nickname_the_newest_reusable_one_wins_and_the_rest_are_superseded() {
    let it = world("registry-nicknames");
    it.agent("dead", Some("Old"), 110_000, 70.0);
    it.agent("good", Some("Ann"), 110_000, 10.5);
    it.agent("heavy", Some("Bo"), 620_000, 10.5);
    assert_eq!(
        it.slot(Some("Bo")),
        owner("heavy", Some("Bo")),
        "by name, 62% is fine"
    );
    assert_eq!(it.slot(Some("Ann")), owner("good", Some("Ann")));
    assert_eq!(it.slot(Some("Zed")), EMPTY);
    assert_eq!(
        it.slot(Some("Old")),
        SlotDecision::Spawn {
            reason: Some("cache_expired")
        }
    );
    // Without a name, more than 30% used is not worth it.
    assert_eq!(it.slot(None), owner("good", Some("Ann")));
    let state = |agent: &str| it.rows().into_iter().find(|r| r.0 == agent).expect("row").2;
    assert_eq!(
        [state("dead"), state("good"), state("heavy")],
        ["superseded", "current", "superseded"]
    );
}

#[test]
fn an_agent_without_a_usable_transcript_means_spawn() {
    let it = world("registry-no-session");
    register(&it.paths, SLOT, "ghost", None).expect("register");
    assert_eq!(it.slot(None), EMPTY);
    assert_eq!(it.rows()[0].2, "superseded");
}

#[test]
fn slot_fields_are_validated() {
    let it = world("registry-invalid");
    let error = |slot: SlotRef<'_>, agent: &str| {
        register(&it.paths, slot, agent, None)
            .expect_err("refused")
            .to_string()
    };
    assert!(
        error(
            SlotRef {
                orchestrator: "boss",
                ..SLOT
            },
            "a"
        )
        .contains("orchestrator")
    );
    assert!(
        error(
            SlotRef {
                role: "Plan Reviewer",
                ..SLOT
            },
            "a"
        )
        .contains("role")
    );
    assert!(
        error(
            SlotRef {
                task_id: "no way",
                ..SLOT
            },
            "a"
        )
        .contains("task_id")
    );
    assert!(error(SLOT, "not an id").contains("Agent tool"));
    assert_eq!(registry::normalize_role(" Spec-Writer "), "spec_writer");
}
