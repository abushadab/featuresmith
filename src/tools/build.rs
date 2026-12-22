//! The build agent's workitem, assignment and handoff tools.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use super::{Answer, Args, Failure, Project, ok, path};
use crate::error::{Error, Result};
use crate::workflow::{self, Store};
use crate::{bail, fsx, pyfmt, secrets};

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("built-in pattern")
}

static FINAL_COMMIT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?m)^\*\*Final accepted implementation commit:\*\*\s+`([0-9a-fA-F]{40})`\s*$")
});
static PLAN_FILE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[A-Za-z0-9][A-Za-z0-9._-]*\.md$"));
static SHA: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[0-9a-fA-F]{40}$"));
static PLAN_FIELD: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^\s*(?:\*\*)?Plan Output Path:(?:\*\*)?[ \t]*(.*)$"));
static PLANNER_TYPE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^Type:[ \t]*planner_assignment[ \t]*$"));
static POINTER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^Assignment:[ \t]*`?([^`\n]+)`?[ \t]*$"));

const CLAIM_HEADING: &str = "## Completion Claim Map";
const CLAIM_HEADER: &str = "| Requirement | Verdict | Evidence | Evidence type | Commit | Notes |";
const CLAIM_SEPARATOR: &str = "|---|---|---|---|---|---|";
const CLOSED: [&str; 3] = ["deferred", "met", "preserved"];
const OPEN: [&str; 5] = ["missing", "stale", "failed", "unclear", "unsupported"];
const SUBJECT: &str = "Build workitem files";

struct Build<'a> {
    project: &'a Project,
    store: Store,
}

fn required(fields: &[(&str, &str)]) -> Result<()> {
    for (field, value) in fields {
        workflow::validate_message(value)?;
        secrets::guard(value, field, SUBJECT)?;
    }
    Ok(())
}

fn optional(fields: &[(&str, &str)]) -> Result<()> {
    for (field, value) in fields {
        if !pyfmt::strip(value).is_empty() {
            required(&[(field, value)])?;
        }
    }
    Ok(())
}

fn or_none(value: &str) -> &str {
    match pyfmt::strip(value) {
        "" => "None specified.",
        text => text,
    }
}

/// One assignment file and the chat pointer to it.
struct Assignment<'a> {
    filename: String,
    kind: &'a str,
    markdown: String,
    pointer: String,
    check_pointer: bool,
}

impl Build<'_> {
    fn output_error(&self, id: &str, reason: &str) -> Error {
        let dir = self.store.root.join(id);
        let example = dir
            .join("plans")
            .join("initial-plan.md")
            .display()
            .to_string();
        Error::new(format!(
            "Planner assignment output path is invalid: {reason}. \
             Supply plan_output_path='{example}' when creating the assignment. \
             For an existing assignment, set exactly one 'Plan Output Path: {example}' \
             field in that file, preserving its other contents. The destination must be \
             a Markdown file inside this workitem's plans directory; it need not exist yet. \
             Then publish the planner_assignment pointer with Action: create_plan and \
             launch initial planning with workitem_id, Task ID and Task Name only. \
             Do not use Revision Round unless revising an existing reviewed plan."
        ))
    }

    /// The canonical absolute plan path, or an error that says how to correct it.
    fn plan_path(&self, id: &str, value: &str) -> Result<String> {
        const MISSING: &str = "the path is missing or is not a workitem-local plan file";
        let value = pyfmt::strip(value);
        if value.is_empty() {
            return Err(self.output_error(id, MISSING));
        }
        let plans = self.store.dir(id)?.join("plans");
        // Older callers passed paths relative to the build state directory.
        let candidate = workflow::abs_ref(value, &self.project.paths.build_root())
            .map_err(|_| self.output_error(id, MISSING))?;
        if candidate.parent() != Some(plans.as_path())
            || !PLAN_FILE.is_match(&fsx::file_name(&candidate))
        {
            return Err(self.output_error(id, MISSING));
        }
        if fsx::is_symlink(&plans)
            || fsx::is_symlink(&candidate)
            || fsx::resolve(&candidate).parent() != Some(fsx::resolve(&plans).as_path())
            || (plans.exists() && !plans.is_dir())
            || (candidate.exists() && !candidate.is_file())
        {
            return Err(self.output_error(
                id,
                "the destination is not a regular workitem-local plan path",
            ));
        }
        Ok(candidate.display().to_string())
    }

    fn check_assignment_output(&self, id: &str, assignment: &str) -> Result<()> {
        let fields: Vec<&str> = PLAN_FIELD
            .captures_iter(assignment)
            .filter_map(|c| c.get(1).map(|m| m.as_str()))
            .collect();
        match fields.as_slice() {
            // Assignments written before plan_output_path existed.
            [] => Ok(()),
            [field] => {
                self.plan_path(id, pyfmt::strip(field).trim_matches('`'))?;
                Ok(())
            }
            _ => Err(self.output_error(
                id,
                "the assignment must contain exactly one Plan Output Path field",
            )),
        }
    }

    fn check_pointer(&self, id: &str, message: &str) -> Result<()> {
        if !PLANNER_TYPE.is_match(message) {
            return Ok(());
        }
        let fields: Vec<&str> = POINTER
            .captures_iter(message)
            .filter_map(|c| c.get(1).map(|m| m.as_str()))
            .collect();
        let workitem = self.store.dir(id)?;
        let not_linked = "the pointer must link to this workitem's planner assignment";
        let [field] = fields.as_slice() else {
            return Err(self.output_error(id, not_linked));
        };
        let assignments = workitem.join("assignments");
        let reference = workflow::abs_ref(field, &self.project.paths.build_root())
            .map_err(|_| self.output_error(id, not_linked))?;
        let relative = reference
            .strip_prefix(&assignments)
            .map_err(|_| self.output_error(id, not_linked))?;
        let parts: Vec<String> = relative
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let task = match parts.as_slice() {
            [task, name] if workflow::is_task_id(task) && name == "planner-assignment.md" => task,
            _ => return Err(self.output_error(id, "the assignment pointer path is malformed")),
        };
        let dir = self.store.child_dir(&workitem, &["assignments", task])?;
        let assignment = self
            .store
            .read(&dir.join("planner-assignment.md"))
            .map_err(|e| {
                self.output_error(id, &format!("the linked assignment cannot be read ({e})"))
            })?;
        self.check_assignment_output(id, &assignment)
    }

    /// Write the assignment and its pointer under the workitem lock.
    fn write(&self, id: &str, task_id: &str, assignment: &Assignment<'_>) -> Answer {
        let workitem = self.store.dir(id)?;
        let file = {
            let _lock = self.store.lock(id)?;
            self.store.require_files(&workitem)?;
            let dir = self.store.child_dir(&workitem, &["assignments", task_id])?;
            fsx::create_dir_all(&dir)?;
            let file = dir.join(&assignment.filename);
            let kind = assignment.kind;
            if fsx::is_symlink(&file) && file.exists() {
                return Err(Error::new(format!(
                    "Build {kind} assignment file must not be a symlink"
                ))
                .into());
            }
            if file.exists() {
                return Err(Error::new(format!(
                    "Build {kind} assignment already exists: {task_id}"
                ))
                .into());
            }
            fsx::atomic_write(&file, assignment.markdown.as_bytes())?;
            let message = format!("{}\nAssignment: `{}`", assignment.pointer, file.display());
            if assignment.check_pointer {
                self.check_pointer(id, &message)?;
            }
            self.store
                .append(&self.store.file(&workitem, "chat.md")?, "Build", &message)?;
            file
        };
        ok([
            ("workitem_id", json!(id)),
            ("task_id", json!(task_id)),
            ("assignment_file", path(&file)),
            ("chat_file", path(&workitem.join("chat.md"))),
        ])
    }

    fn planner(&self, args: &Args) -> Answer {
        let (id, task_id) = (args.str("workitem_id"), args.str("task_id"));
        let (task_name, mode, source) =
            (args.str("task_name"), args.str("mode"), args.str("source"));
        let (goal, scope) = (args.str("goal"), args.str("scope"));
        let (non_goals, validation) = (args.str("non_goals"), args.str("validation"));
        self.store.validate_id(id)?;
        workflow::validate_task_id(task_id)?;
        let plan = self.plan_path(id, args.str("plan_output_path"))?;
        required(&[
            ("task_name", task_name),
            ("source", source),
            ("goal", goal),
            ("scope", scope),
        ])?;
        optional(&[("non_goals", non_goals), ("validation", validation)])?;
        let name = pyfmt::strip(task_name);
        let markdown = format!(
            "# Planner Assignment\n\n**Workitem ID:** {id}\n**Task ID:** {task_id}\n**Task Name:** {name}\n**Mode:** {mode}\n**Plan Output Path:** `{plan}`\n**Source:** {}\n\n## Goal\n\n{}\n\n## Scope\n\n{}\n\n## Non-Goals\n\n{}\n\n## Validation\n\n{}\n",
            pyfmt::strip(source),
            pyfmt::strip(goal),
            pyfmt::strip(scope),
            or_none(non_goals),
            or_none(validation),
        );
        self.write(id, task_id, &Assignment {
            filename: "planner-assignment.md".into(),
            kind: "planner",
            markdown,
            pointer: format!("Type: planner_assignment\nTask ID: {task_id}\nTask Name: {name}\nAction: create_plan"),
            check_pointer: true,
        })
    }

    fn engineer(&self, args: &Args) -> Answer {
        let (id, task_id) = (args.str("workitem_id"), args.str("task_id"));
        let (task_name, source, inputs) = (
            args.str("task_name"),
            args.str("source"),
            args.str("inputs"),
        );
        let (goal, scope, validation) =
            (args.str("goal"), args.str("scope"), args.str("validation"));
        let non_goals = args.str("non_goals");
        let round = args.int("round");
        self.store.validate_id(id)?;
        workflow::validate_task_id(task_id)?;
        check_round(round)?;
        required(&[
            ("task_name", task_name),
            ("source", source),
            ("inputs", inputs),
            ("goal", goal),
            ("scope", scope),
            ("validation", validation),
        ])?;
        optional(&[("non_goals", non_goals)])?;
        let name = pyfmt::strip(task_name);
        let markdown = format!(
            "# Implementation Engineer Assignment\n\n**Workitem ID:** {id}\n**Task ID:** {task_id}\n**Task Name:** {name}\n**Source:** {}\n**Round:** {round}\n\n## Inputs\n\n{}\n\n## Goal\n\n{}\n\n## Scope and Allowed Changes\n\n{}\n\n## Non-Goals\n\n{}\n\n## Validation, Affected Reruns, and Review Ownership\n\n{}\n",
            pyfmt::strip(source),
            or_none(inputs),
            pyfmt::strip(goal),
            pyfmt::strip(scope),
            or_none(non_goals),
            or_none(validation),
        );
        let written = self.write(id, task_id, &Assignment {
            filename: format!("implementation-engineer-assignment-r{round}.md"),
            kind: "Implementation Engineer",
            markdown,
            pointer: format!("Type: implementation_engineer_assignment\nTask ID: {task_id}\nTask Name: {name}\nAction: implement_and_validate"),
            check_pointer: false,
        });
        with_round(written, round)
    }

    fn investigator(&self, args: &Args) -> Answer {
        let (id, task_id) = (args.str("workitem_id"), args.str("task_id"));
        let (task_name, source) = (args.str("task_name"), args.str("source"));
        let (symptom, context, scope) =
            (args.str("symptom"), args.str("context"), args.str("scope"));
        let (non_goals, diagnostics) = (args.str("non_goals"), args.str("diagnostics"));
        let round = args.int("round");
        self.store.validate_id(id)?;
        workflow::validate_task_id(task_id)?;
        check_round(round)?;
        required(&[
            ("task_name", task_name),
            ("source", source),
            ("symptom", symptom),
            ("context", context),
            ("scope", scope),
        ])?;
        optional(&[("non_goals", non_goals), ("diagnostics", diagnostics)])?;
        let name = pyfmt::strip(task_name);
        let markdown = format!(
            "# Investigator Assignment\n\n**Workitem ID:** {id}\n**Task ID:** {task_id}\n**Task Name:** {name}\n**Source:** {}\n**Round:** {round}\n\n## Symptom\n\n{}\n\n## Context\n\n{}\n\n## Scope\n\n{}\n\n## Non-Goals\n\n{}\n\n## Diagnostics\n\n{}\n",
            pyfmt::strip(source),
            pyfmt::strip(symptom),
            pyfmt::strip(context),
            pyfmt::strip(scope),
            or_none(non_goals),
            or_none(diagnostics),
        );
        let written = self.write(id, task_id, &Assignment {
            filename: format!("investigator-assignment-r{round}.md"),
            kind: "investigator",
            markdown,
            pointer: format!("Type: investigator_assignment\nTask ID: {task_id}\nTask Name: {name}\nAction: investigate"),
            check_pointer: false,
        });
        with_round(written, round)
    }

    fn handoff(&self, args: &Args) -> Answer {
        let (id, task_id) = (args.str("workitem_id"), args.str("task_id"));
        let summary_argument = args.str("implementation_summary_path");
        let (spec, task_name) = (args.str("source_spec_path"), args.str("task_name"));
        self.store.validate_id(id)?;
        workflow::validate_task_id(task_id)?;
        let mut status = pyfmt::strip(args.str("status")).to_lowercase();
        if status == "complete" {
            status = "completed".to_string();
        }
        if status != "completed" {
            return Err(Error::new("status must be 'completed'").into());
        }
        required(&[
            ("implementation_summary_path", summary_argument),
            ("source_spec_path", spec),
            ("task_name", task_name),
        ])?;
        let workitem = self.store.dir(id)?;
        let (spec, task_name) = (pyfmt::strip(spec), pyfmt::strip(task_name));
        let summary = {
            let _lock = self.store.lock(id)?;
            self.store.require_files(&workitem)?;
            let summary = self
                .check_summary(&workitem, id, summary_argument)?
                .display()
                .to_string();
            let chat = format!(
                "Implementation complete: `{summary}`\nStatus: `{status}`\nSource spec: `{spec}`\nSuggested spec task:\n- Task ID: {task_id}\n- Task Name: {task_name}\n- Source: {summary}"
            );
            self.store
                .append(&self.store.file(&workitem, "chat.md")?, "Build", &chat)?;
            summary
        };
        let shared = format!(
            "Hi spec agent, I completed implementation for this single spec. Please produce the next spec if the master spec has remaining work.\n\nImplementation summary: `{summary}`\nSource spec: `{spec}`\nBuild workitem: `{}`\nSuggested spec task:\n- Task ID: {task_id}\n- Task Name: {task_name}",
            workitem.join("chat.md").display()
        );
        let handoff_file = self.project.append_shared("Build", &shared)?;
        ok([
            ("workitem_id", json!(id)),
            ("task_id", json!(task_id)),
            ("status", json!(status)),
            ("chat_file", path(&workitem.join("chat.md"))),
            ("handoff_chat_file", path(&handoff_file)),
        ])
    }

    fn check_summary(&self, workitem: &Path, id: &str, argument: &str) -> Result<PathBuf> {
        let expected = workitem.join("summaries").join("implementation-summary.md");
        // Only the canonical absolute spelling, or the older state-relative one, compared as written.
        let relative = format!("workitems/{id}/summaries/implementation-summary.md");
        let given = pyfmt::strip(argument);
        if given != expected.display().to_string() && given != relative {
            bail!(
                "implementation_summary_path must be exactly '{}' for workitem '{id}'",
                expected.display()
            );
        }
        let summary = self
            .store
            .child_dir(workitem, &["summaries"])?
            .join("implementation-summary.md");
        if fsx::is_symlink(&summary) {
            bail!("Build implementation summary must not be a symlink");
        }
        if !summary.exists() {
            bail!(
                "Missing Build implementation summary: {}",
                expected.display()
            );
        }
        if !summary.is_file() {
            bail!("Build implementation summary must be a regular file");
        }
        check_claims(&fsx::read_text(&summary).map_err(|e| fsx::os_error(&e, &summary))?)?;
        Ok(expected)
    }
}

fn check_round(round: i64) -> Result<()> {
    if round < 1 {
        bail!("round must be >= 1");
    }
    Ok(())
}

/// "Already exists" errors of numbered assignments name the round.
fn with_round(answer: Answer, round: i64) -> Answer {
    match answer {
        Err(Failure::Refused(e)) if e.to_string().contains(" assignment already exists: ") => {
            Err(Error::new(format!("{e} round {round}")).into())
        }
        other => other,
    }
}

/// The cells of a table row; `\|` is a literal bar.
fn cells(line: &str) -> Result<Vec<String>> {
    let stripped = pyfmt::strip(line);
    let Some(inner) = stripped.strip_prefix('|').and_then(|s| s.strip_suffix('|')) else {
        bail!("Completion claim-map rows must be Markdown table rows");
    };
    let mut cells = vec![String::new()];
    let mut previous = None;
    for c in inner.chars() {
        if c == '|' && previous != Some('\\') {
            cells.push(String::new());
        } else if let Some(cell) = cells.last_mut() {
            cell.push(c);
        }
        previous = Some(c);
    }
    Ok(cells
        .iter()
        .map(|c| pyfmt::strip(&c.replace("\\|", "|")).to_string())
        .collect())
}

fn check_claims(summary: &str) -> Result<()> {
    if FINAL_COMMIT.captures_iter(summary).count() != 1 {
        bail!(
            "Build implementation summary must name exactly one final accepted implementation commit as a 40-character SHA"
        );
    }
    let lines = pyfmt::splitlines(summary);
    let stripped: Vec<&str> = lines.iter().map(|l| pyfmt::strip(l)).collect();
    let Some(heading) = stripped.iter().position(|l| *l == CLAIM_HEADING) else {
        bail!("Build implementation summary must contain '{CLAIM_HEADING}'");
    };
    let header = stripped
        .iter()
        .skip(heading + 1)
        .position(|l| *l == CLAIM_HEADER);
    let Some(header) = header.map(|at| heading + 1 + at) else {
        bail!(
            "Build implementation summary must contain the exact six-column completion claim-map header"
        );
    };
    if stripped.get(header + 1) != Some(&CLAIM_SEPARATOR) {
        bail!("Build implementation summary must contain the six-column claim-map separator");
    }
    let mut rows = Vec::new();
    for line in lines.iter().skip(header + 2) {
        if !pyfmt::strip(line).starts_with('|') {
            break;
        }
        let row = cells(line)?;
        if row.len() != 6 {
            bail!("Each completion claim-map row must have exactly six columns");
        }
        rows.push(row);
    }
    if rows.is_empty() {
        bail!("Build implementation summary must contain at least one claim row");
    }
    for row in rows {
        for (column, name) in [(0, "requirement"), (2, "evidence"), (3, "evidence type")] {
            if row[column].is_empty() {
                bail!("Completion claim-map {name} must not be empty");
            }
        }
        if !SHA.is_match(pyfmt::strip(&row[4]).trim_matches('`')) {
            bail!("Completion claim-map commit must be a 40-character SHA");
        }
        let verdict = pyfmt::strip(&row[1]).trim_matches('`').to_lowercase();
        if OPEN.contains(&verdict.as_str()) {
            bail!("Build implementation summary contains open claim verdict: {verdict}");
        }
        if !CLOSED.contains(&verdict.as_str()) {
            bail!(
                "Build implementation summary has invalid final verdict '{verdict}'; expected one of: {}",
                CLOSED.join(", ")
            );
        }
    }
    Ok(())
}

pub fn call(project: &Arc<Project>, name: &str, args: &Args) -> Answer {
    let build = Build {
        project,
        store: project.store(
            "Build workitem",
            "workitem_id",
            project.paths.workitems_root(),
        ),
    };
    let store = &build.store;
    let id = args.str("workitem_id");
    match name {
        "create_build_workitem" => {
            let (title, scope_body) = (args.str("title"), args.str("scope_body"));
            store.validate_id(id)?;
            required(&[("title", title), ("scope_body", scope_body)])?;
            let header = workflow::chat_header(
                "Workitem ID",
                id,
                pyfmt::strip(title),
                scope_body,
                &project.config.project_name,
                &project.paths.project_dir,
            );
            let dir = store.create(id, &[("chat.md", header)], &[])?;
            let (files, _) = workflow::listing(&dir)?;
            ok([
                ("workitem_id", json!(id)),
                ("workitem_dir", path(&dir)),
                ("created_files", json!(files)),
            ])
        }
        "create_build_planner_assignment" => build.planner(args),
        "create_build_implementation_engineer_assignment" => build.engineer(args),
        "create_build_investigator_assignment" => build.investigator(args),
        "handoff_build_to_spec" => build.handoff(args),
        "count_build_chats" => {
            let dir = store.dir(id)?;
            store.require_files(&dir)?;
            let messages = store.read_chat(&dir, "chat.md")?;
            ok([
                ("workitem_id", json!(id)),
                ("workitem_dir", path(&dir)),
                ("count", json!(messages.len())),
            ])
        }
        "read_build_chats" => {
            let selection = args.selection()?;
            let dir = store.dir(id)?;
            store.require_files(&dir)?;
            let messages = store.read_chat(&dir, "chat.md")?;
            let selected: Vec<Value> = selection
                .pick(&messages)
                .iter()
                .map(|m| json!({"index": m.index, "author": m.author, "content": m.content}))
                .collect();
            Ok(json!({"messages": selected}))
        }
        "append_build_chat" => {
            let (author, message) = (args.str("author"), args.str("message"));
            workflow::validate_author(author)?;
            workflow::validate_message(message)?;
            secrets::guard(message, "message", SUBJECT)?;
            let dir = store.dir(id)?;
            let _lock = store.lock(id)?;
            store.require_files(&dir)?;
            build.check_pointer(id, message)?;
            store.append(&store.file(&dir, "chat.md")?, author, message)?;
            ok([
                ("workitem_id", json!(id)),
                ("chat_file", path(&dir.join("chat.md"))),
            ])
        }
        other => Err(Error::new(format!("no such tool: {other}")).into()),
    }
}
