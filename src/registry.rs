//! The subagent slot registry: which agent owns a workflow slot.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use chrono::Utc;
use regex::Regex;
use rusqlite::{Connection, params};

use crate::context::{self, Decision};
use crate::error::{Error, Result};
use crate::paths::Paths;
use crate::{bail, fsx, pyfmt};

pub const ORCHESTRATORS: [&str; 3] = ["build", "lead", "spec"];
const SCHEMA_VERSION: i64 = 1;
const BUSY_TIMEOUT: Duration = Duration::from_secs(10);
/// A new workflow owner only reuses subagents at or below this much context.
const SLOT_REUSE_PERCENT: u32 = 30;

static SLOT_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,120}$").expect("built-in pattern"));
static ROLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9_]{0,80}$").expect("built-in pattern"));

/// One spelling per role: lowercase, with hyphens written as underscores.
pub fn normalize_role(role: &str) -> String {
    pyfmt::strip(role).to_lowercase().replace('-', "_")
}

#[derive(Debug)]
struct Slot {
    orchestrator: String,
    workflow_id: String,
    task_id: String,
    role: String,
}

/// The identity of a slot as a caller gives it.
#[derive(Clone, Copy)]
pub struct SlotRef<'a> {
    pub orchestrator: &'a str,
    pub workflow_id: &'a str,
    pub task_id: &'a str,
    pub role: &'a str,
}

fn validate(slot: SlotRef<'_>) -> Result<Slot> {
    let orchestrator = pyfmt::strip(slot.orchestrator).to_lowercase();
    if !ORCHESTRATORS.contains(&orchestrator.as_str()) {
        bail!("orchestrator must be one of: {}", ORCHESTRATORS.join(", "));
    }
    let workflow_id = pyfmt::strip(slot.workflow_id).to_string();
    let task_id = pyfmt::strip(slot.task_id).to_string();
    let role = normalize_role(slot.role);
    if !SLOT_ID.is_match(&workflow_id) {
        bail!("workflow_id must contain only letters, numbers, dots, underscores, or hyphens");
    }
    if !SLOT_ID.is_match(&task_id) {
        bail!("task_id must contain only letters, numbers, dots, underscores, or hyphens");
    }
    if !ROLE.is_match(&role) {
        bail!("role must be a slug using letters, numbers, underscores, or hyphens");
    }
    Ok(Slot {
        orchestrator,
        workflow_id,
        task_id,
        role,
    })
}

fn validate_nickname(nickname: Option<&str>) -> Result<String> {
    let normalized = pyfmt::strip(nickname.unwrap_or_default());
    if normalized.chars().count() > 100 {
        bail!("nickname must be at most 100 characters");
    }
    if normalized.chars().any(|c| (c as u32) < 32) {
        bail!("nickname must not contain control characters");
    }
    Ok(normalized.to_string())
}

fn database(error: rusqlite::Error) -> Error {
    Error::new(error.to_string())
}

fn is_busy(error: &rusqlite::Error) -> bool {
    error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)
}

fn create_schema(connection: &Connection) -> rusqlite::Result<()> {
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
    connection.execute_batch(
        "PRAGMA journal_mode = WAL;
        BEGIN IMMEDIATE;
        CREATE TABLE IF NOT EXISTS subagent_slots (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            orchestrator TEXT NOT NULL,
            workflow_id TEXT NOT NULL,
            task_id TEXT NOT NULL,
            role TEXT NOT NULL,
            agent_id TEXT NOT NULL,
            nickname TEXT NOT NULL DEFAULT '',
            state TEXT NOT NULL CHECK (state IN ('current', 'superseded')),
            registered_at TEXT NOT NULL,
            superseded_at TEXT
        );
        CREATE UNIQUE INDEX IF NOT EXISTS subagent_slots_current_unique
        ON subagent_slots (orchestrator, workflow_id, task_id, role, nickname)
        WHERE state = 'current';
        CREATE UNIQUE INDEX IF NOT EXISTS subagent_slots_agent_unique
        ON subagent_slots (
            orchestrator, workflow_id, task_id, role, nickname, agent_id
        );
        PRAGMA user_version = 1;
        COMMIT;",
    )
}

fn connect(paths: &Paths) -> Result<Connection> {
    let path = paths.registry_path();
    if let Some(parent) = path.parent() {
        fsx::create_dir_all(parent)?;
    }
    let connection = Connection::open(&path).map_err(database)?;
    connection.busy_timeout(BUSY_TIMEOUT).map_err(database)?;
    // Switching to WAL does not wait on the busy handler, and another process may be doing it.
    let started = Instant::now();
    loop {
        match create_schema(&connection) {
            Err(error) if is_busy(&error) && started.elapsed() < BUSY_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(20));
                // A transaction that failed half way is still open.
                if !connection.is_autocommit() {
                    connection.execute_batch("ROLLBACK").map_err(database)?;
                }
            }
            done => break done.map_err(database)?,
        }
    }
    Ok(connection)
}

/// Make an agent the current owner of a slot.
pub fn register(
    paths: &Paths,
    slot: SlotRef<'_>,
    agent_id: &str,
    nickname: Option<&str>,
) -> Result<()> {
    let slot = validate(slot)?;
    let agent_id = context::normalize_agent_id(agent_id)?;
    let nickname = validate_nickname(nickname)?;
    let now = pyfmt::now_iso();
    let mut connection = connect(paths)?;
    // IMMEDIATE takes the write lock first, so a concurrent writer waits instead of failing.
    let transaction = connection
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(database)?;
    transaction
        .execute(
            "UPDATE subagent_slots SET state = 'superseded', superseded_at = ?1
             WHERE orchestrator = ?2 AND workflow_id = ?3 AND task_id = ?4 AND role = ?5
               AND nickname = ?6 AND state = 'current' AND agent_id <> ?7",
            params![
                now,
                slot.orchestrator,
                slot.workflow_id,
                slot.task_id,
                slot.role,
                nickname,
                agent_id
            ],
        )
        .map_err(database)?;
    let revived = transaction
        .execute(
            "UPDATE subagent_slots SET state = 'current', superseded_at = NULL
             WHERE orchestrator = ?1 AND workflow_id = ?2 AND task_id = ?3 AND role = ?4
               AND nickname = ?5 AND agent_id = ?6",
            params![
                slot.orchestrator,
                slot.workflow_id,
                slot.task_id,
                slot.role,
                nickname,
                agent_id
            ],
        )
        .map_err(database)?;
    if revived == 0 {
        transaction
            .execute(
                "INSERT INTO subagent_slots (
                    orchestrator, workflow_id, task_id, role, agent_id,
                    nickname, state, registered_at, superseded_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'current', ?7, NULL)",
                params![
                    slot.orchestrator,
                    slot.workflow_id,
                    slot.task_id,
                    slot.role,
                    agent_id,
                    nickname,
                    now
                ],
            )
            .map_err(database)?;
    }
    transaction.commit().map_err(database)
}

/// Current owners of a slot, newest first: `(row, agent, nickname)`.
fn current(
    connection: &Connection,
    slot: &Slot,
    nickname: Option<&str>,
) -> Result<Vec<(i64, String, String)>> {
    let mut statement = connection
        .prepare(
            "SELECT id, agent_id, nickname FROM subagent_slots
             WHERE orchestrator = ?1 AND workflow_id = ?2 AND task_id = ?3 AND role = ?4
               AND (?5 IS NULL OR nickname = ?5) AND state = 'current'
             ORDER BY julianday(registered_at) DESC, id DESC",
        )
        .map_err(database)?;
    let rows = statement
        .query_map(
            params![
                slot.orchestrator,
                slot.workflow_id,
                slot.task_id,
                slot.role,
                nickname
            ],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(database)?;
    rows.collect::<rusqlite::Result<_>>().map_err(database)
}

/// What to do about a slot.
#[derive(Debug, PartialEq)]
pub enum SlotDecision {
    Spawn {
        reason: Option<&'static str>,
    },
    Resume {
        agent_id: String,
        cache_minutes: i64,
        nickname: Option<String>,
    },
}

/// Whether to resume the current owner of a slot. Without a nickname every current owner is checked,
/// and the dead and the full ones are superseded.
pub fn evaluate_slot(
    paths: &Paths,
    settings: &context::Settings<'_>,
    slot: SlotRef<'_>,
    nickname: Option<&str>,
) -> Result<SlotDecision> {
    let slot = validate(slot)?;
    let wanted = nickname.map(|n| validate_nickname(Some(n))).transpose()?;
    let connection = connect(paths)?;
    let owners = current(&connection, &slot, wanted.as_deref())?;
    let spawn = SlotDecision::Spawn { reason: None };
    let resume = |agent_id: &str, cache_minutes: i64, nickname: &str| SlotDecision::Resume {
        agent_id: agent_id.to_string(),
        cache_minutes,
        nickname: (!nickname.is_empty()).then(|| nickname.to_string()),
    };
    let check = |agent_id: &str| context::evaluate(agent_id, settings, Utc::now()).ok();

    if wanted.is_some() {
        let Some((_, agent_id, nickname)) = owners.first() else {
            return Ok(spawn);
        };
        return Ok(match check(agent_id) {
            Some(Decision::Resume { cache_minutes, .. }) => {
                resume(agent_id, cache_minutes, nickname)
            }
            Some(Decision::Spawn { reason }) => SlotDecision::Spawn {
                reason: Some(reason),
            },
            None => spawn,
        });
    }

    let mut chosen = None;
    let mut stale = Vec::new();
    for (row, agent_id, nickname) in &owners {
        match check(agent_id) {
            Some(Decision::Resume {
                used_percent,
                cache_minutes,
            }) if used_percent <= SLOT_REUSE_PERCENT => {
                chosen.get_or_insert_with(|| resume(agent_id, cache_minutes, nickname));
            }
            _ => stale.push(*row),
        }
    }
    let now = pyfmt::now_iso();
    for row in stale {
        connection
            .execute(
                "UPDATE subagent_slots SET state = 'superseded', superseded_at = ?1
                 WHERE state = 'current' AND id = ?2",
                params![now, row],
            )
            .map_err(database)?;
    }
    Ok(chosen.unwrap_or(spawn))
}
