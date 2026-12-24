//! Render the templates into a project (DESIGN sections 2, 4 and 8).

mod manifest;
pub mod prompt;
pub mod syntax;

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::config::{self, Config};
use crate::error::{Error, Result};
use crate::paths::{AGENT_NAMES, GITIGNORE_TEXT};
use crate::templates::{self, Templates};
use crate::{bail, exec, fsx, guard, hook, pyfmt, registry, yaml};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const TEXT_SUFFIXES: [&str; 5] = [".md", ".txt", ".yml", ".yaml", ".json"];

#[derive(Clone, Copy, PartialEq)]
pub enum Escape {
    None,
    Json,
}

pub struct Context<'a> {
    pub config: &'a Config,
    pub templates: &'a Templates,
    pub flags: Vec<(&'static str, bool)>,
    /// The program rendered files call.
    pub program: PathBuf,
}

/// A path as one shell argument. In double quotes, as before, unless the shell would still read
/// something inside them.
fn shell_argument(text: &str) -> String {
    if text.contains(['"', '$', '`', '\\']) {
        pyfmt::shell_quote(text)
    } else {
        format!("\"{text}\"")
    }
}

impl Context<'_> {
    fn path_value(&self, name: &str) -> std::result::Result<String, String> {
        let paths = self.config.paths();
        let path = match name {
            "repo_root" => self.config.repo_root.clone(),
            "featuresmith_cmd" => {
                return Ok(pyfmt::shell_quote(&self.program.display().to_string()));
            }
            "project_dir" => paths.project_dir.clone(),
            "project_dir_arg" => {
                return Ok(shell_argument(&paths.project_dir.display().to_string()));
            }
            "featuresmith_dir" => paths.featuresmith_dir(),
            "state_dir" => paths.state_dir(),
            "specflows_root" => paths.specflows_root(),
            "workitems_root" => paths.workitems_root(),
            "intents_root" => paths.intents_root(),
            "handoff_chat" => paths.handoff_chat(),
            _ => match name.split_once(':') {
                Some(("agent_root", agent)) if AGENT_NAMES.contains(&agent) => {
                    paths.agent_root(agent)
                }
                Some(("guidance", agent)) if AGENT_NAMES.contains(&agent) => {
                    paths.guidance_dir(agent)
                }
                _ => return Err(name.to_string()),
            },
        };
        Ok(path.display().to_string())
    }

    /// Conditionals, then config and path values, for text without shared parts.
    pub fn render(&self, text: &str, place: &str, escape: Escape) -> Result<String> {
        let text = syntax::conditionals(text, &self.flags, place)?;
        let text = syntax::substitute(&text, place, |kind, name| {
            let value = if kind == "config" {
                self.config.value(name)?
            } else {
                self.path_value(name)?
            };
            Ok(match escape {
                Escape::None => value,
                Escape::Json => pyfmt::json_escape(&value),
            })
        })?;
        syntax::check_leftovers(&text, place)?;
        Ok(text)
    }

    fn flag(&self, flag: &str) -> bool {
        let name = flag.trim_start_matches('!');
        let value = self
            .flags
            .iter()
            .any(|(known, value)| *known == name && *value);
        value != flag.starts_with('!')
    }

    /// Model and effort for an agent or role: the mode's table, then the per-role overrides.
    fn profile(&self, name: &str) -> Result<(Option<String>, Option<String>)> {
        let mut entry = yaml::Value::Null;
        if let Some(text) = self.templates.read_text("modes.yml") {
            let place = self.templates.describe("modes.yml");
            let table = yaml::load(&text).map_err(|e| Error::new(format!("{place}: {e}")))?;
            let mode = &self.config.mode;
            let Some(modes) = table.get(mode).filter(|v| v.as_map().is_some()) else {
                bail!("{place}: no `{mode}` mode");
            };
            entry = modes.get(name).cloned().unwrap_or(yaml::Value::Null);
        }
        let pick = |overrides: &[(String, String)], key: &str| {
            overrides
                .iter()
                .find(|(role, _)| role == name)
                .map(|(_, value)| value.clone())
                .or_else(|| {
                    entry
                        .get(key)
                        .and_then(yaml::Value::as_str)
                        .map(str::to_string)
                })
        };
        Ok((
            pick(&self.config.models, "model"),
            pick(&self.config.efforts, "effort"),
        ))
    }
}

/// Files to write, in order; a repeated path keeps its place.
#[derive(Default)]
struct Plan {
    files: Vec<(PathBuf, Vec<u8>)>,
    owned_dirs: Vec<PathBuf>,
    summaries: Vec<String>,
}

impl Plan {
    fn add(&mut self, path: PathBuf, data: Vec<u8>) {
        match self.files.iter_mut().find(|(p, _)| *p == path) {
            Some(slot) => slot.1 = data,
            None => self.files.push((path, data)),
        }
    }
}

/// A guidance file: text is rendered, anything else is copied.
fn guidance_file(context: &Context<'_>, source: &str, dest: &Path) -> Result<Vec<u8>> {
    let name = fsx::file_name(dest);
    if !TEXT_SUFFIXES
        .iter()
        .any(|suffix| name.len() > suffix.len() && name.ends_with(suffix))
    {
        return Ok(context.templates.read(source).unwrap_or_default());
    }
    let place = context.templates.describe(source);
    let Some(text) = context.templates.read_text(source) else {
        bail!("Cannot read {place}");
    };
    let text = context.render(&text, &place, Escape::None)?;
    Ok(if name.ends_with(".md") {
        syntax::tidy_blank_lines(&text).into_bytes()
    } else {
        text.into_bytes()
    })
}

fn settings_json(context: &Context<'_>, agent: &str, source: &str) -> Result<Vec<u8>> {
    let place = context.templates.describe(source);
    let Some(text) = context.templates.read_text(source) else {
        bail!("Missing settings template: {place}");
    };
    let text = context.render(&text, &place, Escape::Json)?;
    let mut settings: Value = serde_json::from_str(&text)
        .map_err(|e| Error::new(format!("{place}: not valid JSON after rendering: {e}")))?;
    let Some(map) = settings.as_object_mut() else {
        bail!("{place}: must be a JSON object");
    };
    let permissions = map.entry("permissions").or_insert_with(|| json!({}));
    let mut directories = vec![Value::from(
        context.config.project_dir.display().to_string(),
    )];
    if context.config.repo_root != context.config.project_dir {
        directories.push(Value::from(context.config.repo_root.display().to_string()));
    }
    for existing in permissions["additionalDirectories"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if !directories.contains(existing) {
            directories.push(existing.clone());
        }
    }
    permissions["additionalDirectories"] = Value::Array(directories);
    let (model, effort) = context.profile(agent)?;
    if let Some(model) = model {
        settings["model"] = Value::from(model);
    }
    if let Some(effort) = effort {
        settings["effortLevel"] = Value::from(effort);
    }
    Ok(pyfmt::json_file(&settings).into_bytes())
}

fn mcp_json(context: &Context<'_>, agent: &str) -> Result<Vec<u8>> {
    let mut servers = json!({
        "featuresmith": {
            "command": context.program.display().to_string(),
            "args": ["serve", "--agent", agent, "--project", context.config.project_dir.display().to_string()],
        }
    });
    if context.config.serena {
        let Some(url) = &context.config.serena_url else {
            bail!("tools.serena is true but tools.serena_url is not set");
        };
        servers["serena"] = json!({"type": "http", "url": url});
    }
    // Here and not in the subagents' frontmatter: the sessions run with `--strict-mcp-config`, which
    // ignores servers defined there. The subagents name this one. The lead has no use for it.
    if context.flag("playwright") && agent != "lead" {
        servers["playwright"] = json!({
            "type": "stdio",
            "command": "npx",
            "args": ["-y", "@playwright/mcp@0.0.83", "--browser", "chrome", "--headless", "--isolated",
                     "--viewport-size", "1440x900"],
        });
    }
    Ok(pyfmt::json_file(&json!({"mcpServers": servers})).into_bytes())
}

fn plan_agent(context: &Context<'_>, agent: &str, plan: &mut Plan) -> Result<()> {
    let templates = context.templates;
    let agent_dir = format!("agents/{agent}");
    let manifest = manifest::load(templates, &agent_dir, agent, &context.flags)?;
    let paths = context.config.paths();
    let agent_root = paths.agent_root(agent);
    let prompt_src = format!("{agent_dir}/prompt-src");
    if !templates.is_dir(&prompt_src) {
        bail!("Missing {}", templates.describe(&prompt_src));
    }

    // (name, parts directory, output, processed frontmatter)
    let main_dir = format!("{prompt_src}/{}", manifest.main);
    if !templates.is_dir(&main_dir) {
        bail!(
            "{}: missing main parts directory `{}`",
            templates.describe(&prompt_src),
            manifest.main
        );
    }
    let mut targets = vec![(
        manifest.agent.clone(),
        main_dir,
        agent_root.join("CLAUDE.md"),
        None,
    )];
    let mut parts_dirs = vec![manifest.main.clone()];
    for role in &manifest.roles {
        let frontmatter_file = format!("{prompt_src}/{}", role.frontmatter);
        let parts_dir = format!("{prompt_src}/{}", role.parts);
        let place = templates.describe(&frontmatter_file);
        let Some(text) = templates.read_text(&frontmatter_file) else {
            bail!("Role `{}`: missing frontmatter {place}", role.name);
        };
        if !templates.is_dir(&parts_dir) {
            bail!(
                "Role `{}`: missing parts directory {}",
                role.name,
                templates.describe(&parts_dir)
            );
        }
        let text = context.render(&text, &place, Escape::Json)?;
        let text = pyfmt::strip(&text).to_string();
        let data = yaml::load(&text)
            .map_err(|e| Error::new(format!("{place}: frontmatter is not valid YAML: {e}")))?;
        let name = data
            .get("name")
            .and_then(yaml::Value::as_str)
            .filter(|name| prompt::is_role_name(name));
        let Some(name) = name else {
            bail!("{place} must declare `name: <agent>`");
        };
        if name != role.name {
            bail!(
                "{place} declares `name: {name}` but the manifest role is `{}`",
                role.name
            );
        }
        parts_dirs.push(role.parts.clone());
        let (model, effort) = context.profile(name)?;
        let text = prompt::set_frontmatter(&text, "model", model.as_deref());
        let text = prompt::set_frontmatter(&text, "effort", effort.as_deref());
        let output = agent_root
            .join(".claude")
            .join("agents")
            .join(format!("{name}.md"));
        targets.push((name.to_string(), parts_dir, output, Some(text)));
    }

    let actual: Vec<String> = templates
        .subdirs(&prompt_src)
        .into_iter()
        .filter(|name| name != prompt::SHARED_DIR && name != "__pycache__")
        .collect();
    parts_dirs.sort();
    parts_dirs.dedup();
    let missing: Vec<&String> = parts_dirs.iter().filter(|d| !actual.contains(d)).collect();
    let unexpected: Vec<&String> = actual.iter().filter(|d| !parts_dirs.contains(d)).collect();
    if !missing.is_empty() || !unexpected.is_empty() {
        bail!(
            "Invalid prompt-src layout in {} (missing: {missing:?}; directories not named by the manifest: {unexpected:?})",
            templates.describe(&prompt_src)
        );
    }

    let shared = prompt::load_shared(context, &prompt_src)?;
    for (name, dir, output, frontmatter) in targets {
        let (text, parts) = prompt::build(
            context,
            &name,
            &dir,
            frontmatter.as_deref(),
            &shared,
            &manifest,
        )?;
        plan.summaries.push(format!(
            "{agent}/{name}: {parts} parts, {} words",
            pyfmt::word_count(&text)
        ));
        plan.add(output, text.into_bytes());
    }

    let guidance_src = format!("{agent_dir}/{}", manifest.guidance_dir);
    let guidance_out = paths.guidance_dir(agent);
    if templates.is_dir(&guidance_src) {
        let skip: Vec<String> = manifest
            .conditional_guidance
            .iter()
            .filter(|(_, flag)| !context.flag(flag))
            .map(|(path, _)| templates::normalize(&format!("{agent_dir}/{path}")))
            .collect();
        for relative in templates.files(&guidance_src) {
            let source = format!("{guidance_src}/{relative}");
            if skip.contains(&source) {
                continue;
            }
            let dest = guidance_out.join(&relative);
            let data = guidance_file(context, &source, &dest)?;
            plan.add(dest, data);
        }
    }
    for guide in &manifest.shared_guidance {
        if guide
            .flag
            .as_deref()
            .is_some_and(|flag| !context.flag(flag))
        {
            continue;
        }
        let source = templates::normalize(&format!("{agent_dir}/{}", guide.source));
        if templates.read(&source).is_none() {
            bail!("shared_guidance: missing {}", templates.describe(&source));
        }
        let dest = guidance_out.join(&guide.dest);
        let data = guidance_file(context, &source, &dest)?;
        plan.add(dest, data);
    }

    let settings = match &manifest.settings {
        Some(path) => templates::normalize(&format!("{agent_dir}/{path}")),
        None => format!("settings/{agent}.json"),
    };
    plan.add(
        agent_root.join(".claude").join("settings.json"),
        settings_json(context, agent, &settings)?,
    );
    plan.add(agent_root.join(".mcp.json"), mcp_json(context, agent)?);
    // Roles the hook does not already know map to their own slug.
    let mut roles: Vec<String> = manifest
        .roles
        .iter()
        .map(|role| registry::normalize_role(&role.name))
        .filter(|role| {
            !hook::default_roles(agent)
                .iter()
                .any(|(known, _)| known == role)
        })
        .collect();
    roles.sort();
    roles.dedup();
    let roles: serde_json::Map<String, Value> = roles
        .into_iter()
        .map(|role| (role.clone(), Value::from(role)))
        .collect();
    plan.add(
        agent_root.join("roles.json"),
        pyfmt::json_file(&Value::Object(roles)).into_bytes(),
    );

    plan.owned_dirs
        .push(agent_root.join(".claude").join("agents"));
    plan.owned_dirs.push(guidance_out);
    Ok(())
}

fn available_agents(templates: &Templates) -> Result<Vec<String>> {
    if !templates.is_dir("agents") {
        bail!("No agent templates at {}", templates.describe("agents"));
    }
    let found = templates.subdirs("agents");
    let mut ordered: Vec<String> = AGENT_NAMES
        .iter()
        .filter(|a| found.iter().any(|f| f == *a))
        .map(|a| a.to_string())
        .collect();
    ordered.extend(
        found
            .into_iter()
            .filter(|f| !AGENT_NAMES.contains(&f.as_str())),
    );
    Ok(ordered)
}

#[derive(Default)]
pub struct Report {
    pub written: Vec<PathBuf>,
    pub unchanged: Vec<PathBuf>,
    /// In check mode: what a render would change.
    pub stale: Vec<PathBuf>,
    pub removed: Vec<PathBuf>,
    pub summaries: Vec<String>,
    /// Every file a render writes.
    pub planned: Vec<PathBuf>,
}

impl Report {
    pub fn is_current(&self) -> bool {
        self.stale.is_empty() && self.written.is_empty() && self.removed.is_empty()
    }
}

#[derive(Default)]
pub struct Options<'a> {
    /// A templates directory instead of the built-in one.
    pub templates: Option<&'a Path>,
    pub agents: &'a [String],
    pub check: bool,
}

/// The `.featuresmith/start` script of earlier versions, which `featuresmith` replaces.
const OLD_START_FILES: [&str; 2] = ["start", "start.py"];

fn write(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fsx::create_dir_all(parent)?;
    }
    fs::write(path, data).map_err(|e| fsx::os_error(&e, path))
}

pub fn render_project(config: &Config, options: &Options<'_>) -> Result<Report> {
    let templates = match options.templates {
        Some(dir) => {
            let dir = fsx::resolve(&fsx::expand_user(&dir.display().to_string()));
            if !dir.is_dir() {
                bail!("Templates directory not found: {}", dir.display());
            }
            Templates::Dir(dir)
        }
        None => Templates::Embedded,
    };
    let context = Context {
        config,
        templates: &templates,
        flags: config.flags(),
        program: exec::current_program(),
    };

    let available = available_agents(&templates)?;
    let chosen = if options.agents.is_empty() {
        available.clone()
    } else {
        options.agents.to_vec()
    };
    let mut unknown: Vec<&str> = chosen
        .iter()
        .filter(|a| !available.contains(a))
        .map(String::as_str)
        .collect();
    unknown.sort_unstable();
    if !unknown.is_empty() {
        bail!("No templates for: {}", unknown.join(", "));
    }

    let paths = config.paths();
    guard::refuse_committed_files(&config.project_dir)?;
    let mut plan = Plan::default();
    plan.add(
        paths.featuresmith_dir().join(".gitignore"),
        GITIGNORE_TEXT.into(),
    );
    for agent in &chosen {
        plan_agent(&context, agent, &mut plan)?;
    }

    let mut report = Report {
        summaries: std::mem::take(&mut plan.summaries),
        planned: plan.files.iter().map(|(path, _)| path.clone()).collect(),
        ..Report::default()
    };
    // All checked before the first write.
    for path in plan
        .files
        .iter()
        .map(|(path, _)| path)
        .chain(&plan.owned_dirs)
        .chain([&paths.render_stamp()])
    {
        guard::refuse_links(&config.project_dir, path)?;
    }
    for (path, data) in &plan.files {
        let current = path.is_file().then(|| fs::read(path)).transpose();
        let current = current.map_err(|e| fsx::os_error(&e, path))?;
        if current.as_ref() == Some(data) {
            report.unchanged.push(path.clone());
        } else if options.check {
            report.stale.push(path.clone());
        } else {
            write(path, data)?;
            report.written.push(path.clone());
        }
    }

    let mut extra: Vec<PathBuf> = Vec::new();
    if chosen.iter().any(|a| a == "lead") {
        extra.extend(
            OLD_START_FILES
                .iter()
                .map(|name| paths.featuresmith_dir().join(name))
                .filter(|path| path.is_file()),
        );
    }
    for owned in &plan.owned_dirs {
        if !owned.is_dir() {
            continue;
        }
        for relative in fsx::walk(owned) {
            let existing = owned.join(relative);
            if existing.is_file() && !plan.files.iter().any(|(p, _)| *p == existing) {
                extra.push(existing);
            }
        }
    }
    for path in extra {
        if options.check {
            report.stale.push(path);
        } else {
            fs::remove_file(&path).map_err(|e| fsx::os_error(&e, &path))?;
            report.removed.push(path);
        }
    }
    if !options.check {
        for owned in &plan.owned_dirs {
            let mut directories = fsx::walk(owned);
            directories.reverse();
            for directory in directories {
                // Fails, and keeps the directory, unless it is empty.
                let _ = fs::remove_dir(owned.join(directory));
            }
        }
        // A render of some agents only does not make the project current.
        if options.agents.is_empty() {
            let stamp =
                json!({"version": VERSION, "program": context.program.display().to_string()});
            write(&paths.render_stamp(), pyfmt::json_file(&stamp).as_bytes())?;
        }
    }
    Ok(report)
}

/// Load the config and render, as the `render` command does.
pub fn render_directory(project_dir: &Path, options: &Options<'_>) -> Result<Report> {
    render_project(&config::load(project_dir)?, options)
}
