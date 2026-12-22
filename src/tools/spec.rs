//! The spec agent's specflow, assignment and handoff tools.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use regex::Regex;
use serde_json::{Value, json};

use super::{Answer, Args, Project, ok, path};
use crate::error::{Error, Result};
use crate::workflow::{self, Store};
use crate::{bail, fsx, pyfmt};

const REVIEW_LENSES: [&str; 5] = [
    "design_conformance",
    "general",
    "overengineering",
    "product",
    "risk",
];
const SPECFLOW_DIRS: [&str; 7] = [
    "assignments",
    "scout",
    "research",
    "advice",
    "specs",
    "reviews",
    "handoffs",
];
const RECORD_AUTHOR: &str = "Assignment Record";

fn or_none(value: &str) -> &str {
    match pyfmt::strip(value) {
        "" => "None specified.",
        text => text,
    }
}

fn required(args: &Args, fields: &[&str]) -> Result<()> {
    fields
        .iter()
        .try_for_each(|field| workflow::validate_message(args.str(field)))
}

fn optional(args: &Args, fields: &[&str]) -> Result<()> {
    for field in fields {
        let value = args.str(field);
        if !pyfmt::strip(value).is_empty() {
            workflow::validate_message(value)?;
        }
    }
    Ok(())
}

/// `**Field:** value` in an assignment file.
fn field(markdown: &str, name: &str) -> String {
    let pattern = format!(r"(?m)^\*\*{}:\*\*\s*(.+?)\s*$", regex::escape(name));
    Regex::new(&pattern)
        .ok()
        .and_then(|regex| regex.captures(markdown))
        .map(|c| pyfmt::strip(&c[1]).trim_matches('`').to_string())
        .unwrap_or_default()
}

fn log_header(id: &str) -> String {
    format!(
        "# Assignment Log\n\n**Specflow ID:** {id}\n\nThis log records assignment creation and assignment-review provenance only. It does not create product authority or replace the specflow chat.\n\n---\n"
    )
}

/// What the spec tools work with for one call.
struct Spec<'a> {
    project: &'a Project,
    store: Store,
}

/// The values every assignment starts with.
struct Task<'a> {
    specflow_id: &'a str,
    task_id: &'a str,
    name: &'a str,
    round: i64,
}

impl Spec<'_> {
    fn ensure_log(&self, dir: &Path, id: &str) -> Result<PathBuf> {
        let file = self.store.file(dir, "assignment-log.md")?;
        if !file.exists() {
            fsx::atomic_write(&file, log_header(id).as_bytes())?;
        } else if !file.is_file() {
            bail!("Specflow assignment-log.md path is not a file");
        }
        Ok(file)
    }

    /// Write one assignment and record its pointer in the assignment log. `markdown` gets the
    /// assignment directory and runs under the lock.
    fn write(
        &self,
        task: &Task<'_>,
        kind: &str,
        pointer: &str,
        markdown: impl FnOnce(&Path) -> Result<String>,
    ) -> Result<(PathBuf, PathBuf)> {
        let specflow = self.store.dir(task.specflow_id)?;
        let _lock = self.store.lock(task.specflow_id)?;
        self.store.require_files(&specflow)?;
        if kind == "advisor" {
            let advice = self.store.child_dir(&specflow, &["advice"])?;
            if !advice.is_dir() {
                fs::create_dir(&advice).map_err(|e| fsx::os_error(&e, &advice))?;
            }
        }
        let dir = self
            .store
            .child_dir(&specflow, &["assignments", task.task_id])?;
        fsx::create_dir_all(&dir)?;
        let file = dir.join(format!("{kind}-assignment-r{}.md", task.round));
        if fsx::is_symlink(&file) && file.exists() {
            bail!("Spec agent {kind} assignment file must not be a symlink");
        }
        if file.exists() {
            bail!(
                "Spec agent {kind} assignment already exists: {} round {}",
                task.task_id,
                task.round
            );
        }
        fsx::atomic_write(&file, markdown(&dir)?.as_bytes())?;
        let message = format!("{pointer}\nAssignment: `{}`", file.display());
        let log = self.ensure_log(&specflow, task.specflow_id)?;
        self.store.append(&log, RECORD_AUTHOR, &message)?;
        Ok((file, specflow))
    }

    fn result(
        &self,
        task: &Task<'_>,
        file: &Path,
        specflow: &Path,
        output: (&'static str, String),
    ) -> Answer {
        ok([
            ("specflow_id", json!(task.specflow_id)),
            ("task_id", json!(task.task_id)),
            ("assignment_file", path(file)),
            (output.0, Value::from(output.1)),
            ("chat_file", path(&specflow.join("chat.md"))),
            (
                "assignment_log_file",
                path(&specflow.join("assignment-log.md")),
            ),
        ])
    }

    /// The task of an assignment call, after its ID and round checks.
    fn task<'a>(&self, args: &'a Args) -> Result<Task<'a>> {
        let task = Task {
            specflow_id: args.str("specflow_id"),
            task_id: args.str("task_id"),
            name: pyfmt::strip(args.str("task_name")),
            round: args.int("round"),
        };
        self.store.validate_id(task.specflow_id)?;
        workflow::validate_task_id(task.task_id)?;
        Ok(task)
    }

    fn output(&self, task: &Task<'_>, folder: &str, suffix: &str) -> Result<String> {
        let name = format!("{}-{suffix}-r{}.md", task.task_id, task.round);
        Ok(self
            .store
            .dir(task.specflow_id)?
            .join(folder)
            .join(name)
            .display()
            .to_string())
    }

    fn scout(&self, args: &Args) -> Answer {
        let task = self.task(args)?;
        check_round(task.round)?;
        required(args, &["task_name", "source", "lens", "goal", "scope"])?;
        optional(args, &["non_goals", "source_permissions"])?;
        let packet = self.output(&task, "scout", "scout")?;
        let markdown = format!(
            "# Scout Assignment\n\n**Specflow ID:** {}\n**Task ID:** {}\n**Task Name:** {}\n**Source:** {}\n**Lens:** {}\n**Round:** {}\n**Scout Packet Path:** `{packet}`\n\n## Goal\n\n{}\n\n## Scope\n\n{}\n\n## Non-Goals\n\n{}\n\n## Source Permissions\n\n{}\n",
            task.specflow_id,
            task.task_id,
            task.name,
            pyfmt::strip(args.str("source")),
            pyfmt::strip(args.str("lens")),
            task.round,
            pyfmt::strip(args.str("goal")),
            pyfmt::strip(args.str("scope")),
            or_none(args.str("non_goals")),
            or_none(args.str("source_permissions")),
        );
        let pointer = format!(
            "Type: scout_assignment\nTask ID: {}\nTask Name: {}\nAction: scout",
            task.task_id, task.name
        );
        let (file, dir) = self.write(&task, "scout", &pointer, |_| Ok(markdown))?;
        self.result(&task, &file, &dir, ("scout_packet_file", packet))
    }

    fn research(&self, args: &Args) -> Answer {
        let task = self.task(args)?;
        check_round(task.round)?;
        required(
            args,
            &[
                "task_name",
                "source",
                "inputs",
                "routing_decision",
                "research_questions",
                "stopping_condition",
                "scope",
            ],
        )?;
        optional(args, &["non_goals", "source_permissions"])?;
        let packet = self.output(&task, "research", "research")?;
        let markdown = format!(
            "# Research Assignment\n\n**Specflow ID:** {}\n**Task ID:** {}\n**Task Name:** {}\n**Source:** {}\n**Round:** {}\n**Research Packet Path:** `{packet}`\n\n## Inputs\n\n{}\n\n## Routing Decision\n\n{}\n\n## Research Questions\n\n{}\n\n## Stopping Condition\n\n{}\n\n## Scope\n\n{}\n\n## Non-Goals\n\n{}\n\n## Source Permissions\n\n{}\n",
            task.specflow_id,
            task.task_id,
            task.name,
            pyfmt::strip(args.str("source")),
            task.round,
            or_none(args.str("inputs")),
            pyfmt::strip(args.str("routing_decision")),
            pyfmt::strip(args.str("research_questions")),
            pyfmt::strip(args.str("stopping_condition")),
            pyfmt::strip(args.str("scope")),
            or_none(args.str("non_goals")),
            or_none(args.str("source_permissions")),
        );
        let pointer = format!(
            "Type: research_assignment\nTask ID: {}\nTask Name: {}\nAction: research",
            task.task_id, task.name
        );
        let (file, dir) = self.write(&task, "research", &pointer, |_| Ok(markdown))?;
        self.result(&task, &file, &dir, ("research_packet_file", packet))
    }

    fn advisor(&self, args: &Args) -> Answer {
        let task = self.task(args)?;
        let (mode, lens) = (args.str("mode"), args.str("primary_lens"));
        let reconciling = mode == "reconciliation";
        if reconciling && lens != "cross_lens_reconciliation" {
            return Err(Error::new(
                "reconciliation mode requires primary_lens='cross_lens_reconciliation'",
            )
            .into());
        }
        if !reconciling && lens == "cross_lens_reconciliation" {
            return Err(Error::new(
                "independent_decision mode requires a non-reconciliation primary lens",
            )
            .into());
        }
        check_round(task.round)?;
        required(
            args,
            &[
                "task_name",
                "mode",
                "decision_question",
                "approved_outcome",
                "user_approved_constraints",
                "options_visible",
                "claims_requiring_verification",
                "changed_boundaries_requiring_closure",
                "primary_lens",
                "focus",
                "inputs",
                "source",
                "scope",
            ],
        )?;
        optional(args, &["non_goals", "source_permissions"])?;
        let packet = self.output(&task, "advice", "advice")?;
        let section = |name: &str| pyfmt::strip(args.str(name));
        let markdown = format!(
            "# Advisor Assignment\n\n**Specflow ID:** {}\n**Task ID:** {}\n**Task Name:** {}\n**Mode:** {mode}\n**Primary Lens:** {lens}\n**Source:** {}\n**Round:** {}\n**Advice Packet Path:** `{packet}`\n\n## Decision Question\n\n{}\n\n## Approved Outcome\n\n{}\n\n## User-Approved Constraints\n\n{}\n\n## Options Currently Visible\n\n{}\n\n## Claims Requiring Verification\n\n{}\n\n## Changed Boundaries Requiring Closure\n\n{}\n\n## Primary-Lens Focus\n\n{}\n\n## Inputs\n\n{}\n\n## Scope\n\n{}\n\n## Non-Goals\n\n{}\n\n## Source Permissions\n\n{}\n",
            task.specflow_id,
            task.task_id,
            task.name,
            section("source"),
            task.round,
            section("decision_question"),
            section("approved_outcome"),
            section("user_approved_constraints"),
            section("options_visible"),
            section("claims_requiring_verification"),
            section("changed_boundaries_requiring_closure"),
            section("focus"),
            or_none(args.str("inputs")),
            section("scope"),
            or_none(args.str("non_goals")),
            or_none(args.str("source_permissions")),
        );
        let action = if reconciling {
            "reconcile_advice"
        } else {
            "advise_decision"
        };
        let pointer = format!(
            "Type: advisor_assignment\nTask ID: {}\nTask Name: {}\nAction: {action}\nMode: `{mode}`\nPrimary Lens: `{lens}`",
            task.task_id, task.name
        );
        let (file, dir) = self.write(&task, "advisor", &pointer, |_| Ok(markdown))?;
        self.result(&task, &file, &dir, ("advice_packet_file", packet))
    }

    /// Round 1 names the spec after the task; later rounds keep the previous assignment's path.
    fn spec_path(&self, task: &Task<'_>, mode: &str, assignment_dir: &Path) -> Result<String> {
        let specs = self.store.dir(task.specflow_id)?.join("specs");
        if task.round == 1 {
            return Ok(specs
                .join(format!("{}-{mode}-spec.md", task.task_id))
                .display()
                .to_string());
        }
        let previous =
            assignment_dir.join(format!("spec-writer-assignment-r{}.md", task.round - 1));
        let previous = self.store.read(&previous)?;
        if field(&previous, "Specflow ID") != task.specflow_id {
            bail!("Previous spec-writer assignment Specflow ID mismatch");
        }
        if field(&previous, "Task ID") != task.task_id {
            bail!("Previous spec-writer assignment Task ID mismatch");
        }
        if field(&previous, "Mode") != mode {
            bail!("Spec mode cannot change between revision rounds");
        }
        let stored = field(&previous, "Spec Output Path");
        let state = specs.ancestors().nth(3).unwrap_or(&specs);
        let spec = (!stored.is_empty())
            .then(|| workflow::abs_ref(&stored, state))
            .transpose()?;
        match spec {
            Some(spec) if spec.parent() == Some(specs.as_path()) => Ok(spec.display().to_string()),
            _ => bail!("Previous Spec Output Path is invalid"),
        }
    }

    fn writer(&self, args: &Args) -> Answer {
        let task = self.task(args)?;
        let mode = args.str("mode");
        check_round(task.round)?;
        required(args, &["task_name", "source", "inputs", "goal", "scope"])?;
        optional(args, &["non_goals", "acceptance", "validation"])?;
        let pointer = format!(
            "Type: spec_writer_assignment\nTask ID: {}\nTask Name: {}\nAction: write_spec\nMode: `{mode}`",
            task.task_id, task.name
        );
        let mut spec_file = String::new();
        let (file, dir) = self.write(&task, "spec-writer", &pointer, |assignment_dir| {
            spec_file = self.spec_path(&task, mode, assignment_dir)?;
            Ok(format!(
                "# Spec Writer Assignment\n\n**Specflow ID:** {}\n**Task ID:** {}\n**Task Name:** {}\n**Mode:** {mode}\n**Source:** {}\n**Round:** {}\n**Spec Output Path:** `{spec_file}`\n\n## Inputs\n\n{}\n\n## Goal\n\n{}\n\n## Scope\n\n{}\n\n## Non-Goals\n\n{}\n\n## Acceptance\n\n{}\n\n## Validation\n\n{}\n",
                task.specflow_id,
                task.task_id,
                task.name,
                pyfmt::strip(args.str("source")),
                task.round,
                or_none(args.str("inputs")),
                pyfmt::strip(args.str("goal")),
                pyfmt::strip(args.str("scope")),
                or_none(args.str("non_goals")),
                or_none(args.str("acceptance")),
                or_none(args.str("validation")),
            ))
        })?;
        self.result(&task, &file, &dir, ("spec_file", spec_file))
    }

    fn reviewer(&self, args: &Args) -> Answer {
        let task = self.task(args)?;
        check_round(task.round)?;
        required(
            args,
            &["task_name", "target", "lens", "focus", "inputs", "source"],
        )?;
        let lens = pyfmt::strip(args.str("lens"));
        let designed = self.project.design_authority();
        let allowed: Vec<&str> = REVIEW_LENSES
            .into_iter()
            .filter(|l| designed || *l != "design_conformance")
            .collect();
        if !allowed.contains(&lens) {
            let hint = if lens == "design_conformance" {
                " (design_conformance needs `design_authority` in the project config)"
            } else {
                ""
            };
            return Err(
                Error::new(format!("lens must be one of: {}{hint}", allowed.join(", "))).into(),
            );
        }
        let review = self.output(&task, "reviews", "spec-review")?;
        let markdown = format!(
            "# Spec Reviewer Assignment\n\n**Specflow ID:** {}\n**Task ID:** {}\n**Task Name:** {}\n**Target:** {}\n**Lens:** {lens}\n**Source:** {}\n**Round:** {}\n**Review Packet Path:** `{review}`\n\n## Focus\n\n{}\n\n## Inputs\n\n{}\n",
            task.specflow_id,
            task.task_id,
            task.name,
            pyfmt::strip(args.str("target")),
            pyfmt::strip(args.str("source")),
            task.round,
            pyfmt::strip(args.str("focus")),
            or_none(args.str("inputs")),
        );
        let pointer = format!(
            "Type: spec_reviewer_assignment\nTask ID: {}\nTask Name: {}\nAction: review_spec",
            task.task_id, task.name
        );
        let (file, dir) = self.write(&task, "spec-reviewer", &pointer, |_| Ok(markdown))?;
        self.result(&task, &file, &dir, ("review_file", review))
    }

    fn latest_round(dir: &Path, kind: &str) -> Result<i64> {
        let name = Regex::new(&format!(r"^{kind}-assignment-r([0-9]+)\.md$"))
            .map_err(|e| Error::new(e.to_string()))?;
        let mut latest = None;
        for entry in fs::read_dir(dir)
            .map_err(|e| fsx::os_error(&e, dir))?
            .flatten()
        {
            if fsx::is_symlink(&entry.path()) {
                bail!("Spec agent {kind} assignment file must not be a symlink");
            }
            let found = name
                .captures(&entry.file_name().to_string_lossy())
                .and_then(|c| c[1].parse::<i64>().ok());
            latest = latest.max(found);
        }
        latest.ok_or_else(|| {
            Error::new(format!(
                "No {kind} assignment found for task: {}",
                fsx::file_name(dir)
            ))
        })
    }

    /// Look up one assignment; round 0 is the latest.
    fn get(&self, args: &Args, kind: &str, output_key: &'static str, output_field: &str) -> Answer {
        let (id, task_id, round) = (
            args.str("specflow_id"),
            args.str("task_id"),
            args.int("round"),
        );
        self.store.validate_id(id)?;
        workflow::validate_task_id(task_id)?;
        if round < 0 {
            return Err(Error::new("round must be >= 0; use 0 for latest").into());
        }
        let specflow = self.store.dir(id)?;
        self.store.require_files(&specflow)?;
        let dir = self.store.child_dir(&specflow, &["assignments", task_id])?;
        if !dir.is_dir() {
            return Err(Error::new(format!("Assignment task does not exist: {task_id}")).into());
        }
        let selected = match round {
            0 => Self::latest_round(&dir, kind)?,
            round => round,
        };
        let file = dir.join(format!("{kind}-assignment-r{selected}.md"));
        let markdown = self.store.read(&file)?;
        let file_id = match field(&markdown, "Specflow ID") {
            id if id.is_empty() => field(&markdown, "Workitem ID"),
            id => id,
        };
        let file_task = field(&markdown, "Task ID");
        if file_id != id {
            return Err(Error::new(format!(
                "Spec agent {kind} assignment Specflow ID mismatch: {}",
                pyfmt::repr(&Value::from(file_id))
            ))
            .into());
        }
        if file_task != task_id {
            return Err(Error::new(format!(
                "Spec agent {kind} assignment Task ID mismatch: {}",
                pyfmt::repr(&Value::from(file_task))
            ))
            .into());
        }
        let output = match field(&markdown, output_field) {
            value if value.is_empty() => value,
            value => {
                let state = specflow.ancestors().nth(2).unwrap_or(&specflow);
                workflow::abs_ref(&value, state)?.display().to_string()
            }
        };
        ok([
            ("specflow_id", json!(id)),
            ("task_id", json!(task_id)),
            ("task_name", json!(field(&markdown, "Task Name"))),
            ("round", json!(selected)),
            ("assignment_file", path(&file)),
            (output_key, json!(output)),
            ("assignment_markdown", json!(markdown)),
        ])
    }

    fn handoff(&self, args: &Args) -> Answer {
        let (id, task_id) = (args.str("specflow_id"), args.str("task_id"));
        let status = args.str("status");
        self.store.validate_id(id)?;
        workflow::validate_task_id(task_id)?;
        required(args, &["single_spec_path", "task_name"])?;
        optional(args, &["master_spec_path", "supporting_files"])?;
        let specflow = self.store.dir(id)?;
        let spec = pyfmt::strip(args.str("single_spec_path"));
        let task_name = pyfmt::strip(args.str("task_name"));
        let master = match pyfmt::strip(args.str("master_spec_path")) {
            "" => String::new(),
            master => format!("\nMaster spec: `{master}`"),
        };
        let supporting = match pyfmt::strip(args.str("supporting_files")) {
            "" => String::new(),
            files => format!("\nSupporting files:\n{files}"),
        };
        let chat = format!(
            "Single spec ready: `{spec}`\n{master}\nStatus: `{status}`\nSuggested build task:\n- Task ID: {task_id}\n- Task Name: {task_name}\n- Source: {spec}{supporting}"
        );
        let shared = format!(
            "Hey build agent, here is the reviewed single spec. Please execute your implementation flow.\n\nSingle spec: `{spec}`{master}\nSpecflow: `{}`\nSuggested build task:\n- Task ID: {task_id}\n- Task Name: {task_name}{supporting}",
            specflow.join("chat.md").display()
        );
        {
            let _lock = self.store.lock(id)?;
            self.store.require_files(&specflow)?;
            self.store
                .append(&self.store.file(&specflow, "chat.md")?, "Spec", &chat)?;
        }
        let handoff_file = self.project.append_shared("Spec", &shared)?;
        ok([
            ("specflow_id", json!(id)),
            ("task_id", json!(task_id)),
            ("status", json!(status)),
            ("chat_file", path(&specflow.join("chat.md"))),
            ("handoff_chat_file", path(&handoff_file)),
        ])
    }

    /// The count and read tools of the chat and the assignment log.
    fn chats(&self, name: &str, args: &Args) -> Answer {
        let id = args.str("specflow_id");
        let selection = (name != "count_chats")
            .then(|| args.selection())
            .transpose()?;
        let dir = self.store.dir(id)?;
        self.store.require_files(&dir)?;
        let mut fields = vec![("specflow_id", json!(id)), ("specflow_dir", path(&dir))];
        let messages = if name == "read_assignment_log" {
            let log = self.store.file(&dir, "assignment-log.md")?;
            let exists = log.exists();
            fields.push(("assignment_log_file", path(&log)));
            fields.push(("exists", json!(exists)));
            if exists {
                workflow::parse_chat(&self.store.read(&log)?)
            } else {
                Vec::new()
            }
        } else {
            self.store.read_chat(&dir, "chat.md")?
        };
        match selection {
            Some(selection) => fields.extend(selection.describe(&messages)),
            None => fields.push(("count", json!(messages.len()))),
        }
        ok(fields)
    }

    fn append(&self, name: &str, args: &Args) -> Answer {
        let id = args.str("specflow_id");
        let (author, message) = (args.str("author"), args.str("message"));
        workflow::validate_author(author)?;
        workflow::validate_message(message)?;
        let dir = self.store.dir(id)?;
        let _lock = self.store.lock(id)?;
        self.store.require_files(&dir)?;
        if name == "append_chat" {
            self.store
                .append(&self.store.file(&dir, "chat.md")?, author, message)?;
            ok([
                ("specflow_id", json!(id)),
                ("chat_file", path(&dir.join("chat.md"))),
            ])
        } else {
            let log = self.ensure_log(&dir, id)?;
            self.store.append(&log, author, message)?;
            ok([
                ("specflow_id", json!(id)),
                ("assignment_log_file", path(&log)),
            ])
        }
    }

    fn create(&self, args: &Args) -> Answer {
        let id = args.str("specflow_id");
        self.store.validate_id(id)?;
        required(args, &["title", "scope_body"])?;
        let header = workflow::chat_header(
            "Specflow ID",
            id,
            pyfmt::strip(args.str("title")),
            args.str("scope_body"),
            &self.project.config.project_name,
            &self.project.paths.project_dir,
        );
        let files = [("chat.md", header), ("assignment-log.md", log_header(id))];
        let dir = self.store.create(id, &files, &SPECFLOW_DIRS)?;
        let (files, dirs) = workflow::listing(&dir)?;
        ok([
            ("specflow_id", json!(id)),
            ("specflow_dir", path(&dir)),
            ("created_files", json!(files)),
            ("created_dirs", json!(dirs)),
        ])
    }
}

fn check_round(round: i64) -> Result<()> {
    if round < 1 {
        bail!("round must be >= 1");
    }
    Ok(())
}

pub fn call(project: &Arc<Project>, name: &str, args: &Args) -> Answer {
    let spec = Spec {
        project,
        store: project.store("Specflow", "specflow_id", project.paths.specflows_root()),
    };
    match name {
        "create_specflow" => spec.create(args),
        "create_scout_assignment" => spec.scout(args),
        "create_research_assignment" => spec.research(args),
        "create_advisor_assignment" => spec.advisor(args),
        "create_spec_writer_assignment" => spec.writer(args),
        "create_spec_reviewer_assignment" => spec.reviewer(args),
        "get_scout_assignment" => spec.get(args, "scout", "scout_packet_file", "Scout Packet Path"),
        "get_research_assignment" => spec.get(
            args,
            "research",
            "research_packet_file",
            "Research Packet Path",
        ),
        "get_advisor_assignment" => {
            spec.get(args, "advisor", "advice_packet_file", "Advice Packet Path")
        }
        "get_spec_writer_assignment" => {
            spec.get(args, "spec-writer", "spec_file", "Spec Output Path")
        }
        "get_spec_reviewer_assignment" => {
            spec.get(args, "spec-reviewer", "review_file", "Review Packet Path")
        }
        "handoff_to_build" => spec.handoff(args),
        "count_chats" | "read_chats" | "read_assignment_log" => spec.chats(name, args),
        "append_chat" | "append_assignment_log" => spec.append(name, args),
        other => Err(Error::new(format!("no such tool: {other}")).into()),
    }
}
