//! Load and check `<project>/.featuresmith/config.yml` (DESIGN section 3).

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::paths::Paths;
use crate::yaml::Value;
use crate::{bail, exec, fsx, pyfmt, yaml};

const KNOWN_KEYS: [&str; 20] = [
    "project_name",
    "repo_root",
    "project_instructions",
    "product_doc",
    "runtime_guide",
    "design_authority",
    "reference_products",
    "stage",
    "git",
    "commit_specs",
    "auto_trust",
    "permissions",
    "tools",
    "models",
    "mode",
    "efforts",
    "lead",
    "claude_projects_root",
    "context_window_tokens",
    "claude_executable",
];
const EFFORT_LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

#[derive(Debug, Clone)]
pub struct Config {
    pub project_dir: PathBuf,
    pub project_name: String,
    pub repo_root: PathBuf,
    pub project_instructions: Vec<String>,
    pub product_doc: Option<String>,
    pub runtime_guide: Option<String>,
    pub design_authority: Option<String>,
    pub reference_products: Vec<String>,
    pub stage: String,
    pub branch_prefix: String,
    pub work_branch_prefix: String,
    pub commit_name: Option<String>,
    pub commit_email: Option<String>,
    pub commit_specs: bool,
    pub auto_trust: bool,
    /// How the spec and build sessions are checked: `auto` or `bypass`.
    pub permissions: String,
    pub serena: bool,
    pub serena_url: Option<String>,
    /// `auto`, `true` or `false`.
    pub playwright: String,
    pub models: Vec<(String, String)>,
    pub mode: String,
    pub efforts: Vec<(String, String)>,
    pub autonomy: String,
    pub usage_threshold: u32,
    /// Minutes without activity after which `wait` reports a running session; 0 is off.
    pub stall_minutes: u64,
    pub claude_projects_root: Option<PathBuf>,
    pub context_window_tokens: Option<u64>,
    pub claude_executable: String,
    pub unknown_keys: Vec<String>,
}

fn opt_str(map: &Value, key: &str) -> Result<Option<String>> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if !pyfmt::strip(text).is_empty() => {
            Ok(Some(pyfmt::strip(text).to_string()))
        }
        Some(_) => bail!("{key} must be a non-empty string or null"),
    }
}

fn str_list(data: &Value, key: &str, default: &[&str]) -> Result<Vec<String>> {
    let value = match data.get(key) {
        None => return Ok(default.iter().map(|s| s.to_string()).collect()),
        Some(Value::Null) => return Ok(Vec::new()),
        Some(value) => value,
    };
    let items = value.as_list().and_then(|items| {
        items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(pyfmt::strip)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
            .collect::<Option<Vec<_>>>()
    });
    items.ok_or_else(|| Error::new(format!("{key} must be a list of non-empty strings")))
}

fn mapping(data: &Value, key: &str) -> Result<Value> {
    match data.get(key) {
        None | Some(Value::Null) => Ok(Value::Map(Vec::new())),
        Some(map @ Value::Map(_)) => Ok(map.clone()),
        Some(_) => bail!("{key} must be a mapping"),
    }
}

fn boolean(map: &Value, key: &str, default: bool, message: &str) -> Result<bool> {
    match map.get(key) {
        None => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => bail!("{message}"),
    }
}

fn choice(
    map: &Value,
    key: &str,
    default: &str,
    allowed: &[&str],
    message: &str,
) -> Result<String> {
    let value = match map.get(key) {
        None => default,
        Some(value) => value.as_str().unwrap_or_default(),
    };
    if !allowed.contains(&value) {
        bail!("{message}");
    }
    Ok(value.to_string())
}

fn prefix(git: &Value, key: &str, default: &str) -> Result<String> {
    match git.get(key) {
        None => Ok(default.to_string()),
        Some(Value::String(text)) if !text.is_empty() => Ok(text.clone()),
        Some(_) => bail!("git.{key} must be a non-empty string"),
    }
}

fn role_map(
    data: &Value,
    key: &str,
    allowed: Option<&[&str]>,
    message: &str,
) -> Result<Vec<(String, String)>> {
    mapping(data, key)?
        .as_map()
        .unwrap_or_default()
        .iter()
        .map(|(k, v)| {
            let value = v.as_str().filter(|v| match allowed {
                Some(levels) => levels.contains(v),
                None => !v.is_empty(),
            });
            match (k.as_str(), value) {
                (Some(k), Some(v)) => Ok((k.to_string(), v.to_string())),
                _ => Err(Error::new(message)),
            }
        })
        .collect()
}

/// How an unknown key is named in the doctor's report.
fn key_name(key: &Value) -> String {
    match key {
        Value::String(text) => text.clone(),
        Value::Int(n) => n.to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        other => format!("{other:?}"),
    }
}

pub fn parse(data: &Value, project_dir: &Path) -> Result<Config> {
    let Some(pairs) = data.as_map() else {
        bail!("config.yml must contain a mapping at the top level");
    };
    let project_dir = Paths::for_project(project_dir).project_dir;

    let name = data
        .get("project_name")
        .and_then(Value::as_str)
        .map(pyfmt::strip)
        .filter(|name| !name.is_empty());
    let Some(name) = name else {
        bail!("project_name is required (a non-empty string)");
    };

    let repo_root = match data.get("repo_root") {
        None => ".",
        Some(value) => value
            .as_str()
            .filter(|s| !pyfmt::strip(s).is_empty())
            .ok_or_else(|| Error::new("repo_root must be a path string"))?,
    };
    let repo_root = fsx::expand_user(repo_root);
    let repo_root = fsx::resolve(&project_dir.join(repo_root));

    let stage = choice(
        data,
        "stage",
        "pre_production",
        &["pre_production", "production"],
        "stage must be one of: pre_production, production",
    )?;

    let git = mapping(data, "git")?;
    let branch_prefix = prefix(&git, "branch_prefix", "build/")?;
    let work_branch_prefix = prefix(&git, "work_branch_prefix", "work/")?;
    let commit_name = opt_str(&git, "commit_name")?;
    let commit_email = opt_str(&git, "commit_email")?;

    let tools = mapping(data, "tools")?;
    let playwright = match tools.get("playwright") {
        Some(Value::Bool(value)) => value.to_string(),
        _ => choice(
            &tools,
            "playwright",
            "auto",
            &["auto", "true", "false"],
            "tools.playwright must be auto, true or false",
        )?,
    };
    let serena = boolean(
        &tools,
        "serena",
        false,
        "tools.serena must be true or false",
    )?;
    let serena_url = opt_str(&tools, "serena_url")?;

    let lead = mapping(data, "lead")?;
    let autonomy = choice(
        &lead,
        "autonomy",
        "technical",
        &["technical", "none"],
        "lead.autonomy must be technical or none",
    )?;
    let usage_threshold = match lead.get("usage_threshold") {
        None => 75,
        Some(Value::Int(n)) if (1..=100).contains(n) => *n as u32,
        Some(_) => bail!("lead.usage_threshold must be an integer from 1 to 100"),
    };
    let stall_minutes = match lead.get("stall_minutes") {
        None => 30,
        Some(Value::Int(n)) if *n >= 0 => *n as u64,
        Some(_) => bail!("lead.stall_minutes must be a whole number of minutes, 0 or more"),
    };

    let models = role_map(
        data,
        "models",
        None,
        "models must map role names to model names",
    )?;
    let mode = choice(
        data,
        "mode",
        "saver",
        &["saver", "deep"],
        "mode must be saver or deep",
    )?;
    let efforts = role_map(
        data,
        "efforts",
        Some(&EFFORT_LEVELS),
        "efforts must map role names to low, medium, high, xhigh or max",
    )?;

    let commit_specs = boolean(
        data,
        "commit_specs",
        true,
        "commit_specs must be true or false",
    )?;
    let auto_trust = boolean(data, "auto_trust", true, "auto_trust must be true or false")?;

    let permissions = match data.get("permissions") {
        None | Some(Value::Null) => "auto".to_string(),
        Some(Value::String(text)) if ["auto", "bypass"].contains(&text.as_str()) => text.clone(),
        Some(_) => bail!("permissions must be auto or bypass"),
    };

    let context_window_tokens = match data.get("context_window_tokens") {
        None | Some(Value::Null) => None,
        Some(Value::Int(n)) if *n >= 1000 => Some(*n as u64),
        Some(_) => bail!("context_window_tokens must be an integer of at least 1000, or null"),
    };
    let claude_projects_root = match data.get("claude_projects_root") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => (!text.is_empty()).then(|| fsx::expand_user(text)),
        Some(_) => bail!("claude_projects_root must be a path string or null"),
    };
    let claude_executable = match data.get("claude_executable") {
        None | Some(Value::Null) => "claude".to_string(),
        Some(Value::String(text)) if !pyfmt::strip(text).is_empty() => {
            pyfmt::strip(text).to_string()
        }
        Some(_) => bail!("claude_executable must be a non-empty string or null"),
    };

    let project_instructions = str_list(data, "project_instructions", &["AGENTS.md", "CLAUDE.md"])?;
    let product_doc = opt_str(data, "product_doc")?;
    let runtime_guide = opt_str(data, "runtime_guide")?;
    let design_authority = opt_str(data, "design_authority")?;
    let reference_products = str_list(data, "reference_products", &[])?;

    let mut unknown_keys: Vec<String> = pairs
        .iter()
        .filter(|(k, _)| !k.as_str().is_some_and(|k| KNOWN_KEYS.contains(&k)))
        .map(|(k, _)| key_name(k))
        .collect();
    unknown_keys.sort();

    Ok(Config {
        project_dir,
        project_name: name.to_string(),
        repo_root,
        project_instructions,
        product_doc,
        runtime_guide,
        design_authority,
        reference_products,
        stage,
        branch_prefix,
        work_branch_prefix,
        commit_name,
        commit_email,
        commit_specs,
        auto_trust,
        permissions,
        serena,
        serena_url,
        playwright,
        models,
        mode,
        efforts,
        autonomy,
        usage_threshold,
        stall_minutes,
        claude_projects_root,
        context_window_tokens,
        claude_executable,
        unknown_keys,
    })
}

pub fn load(project_dir: &Path) -> Result<Config> {
    let project = Paths::for_project(project_dir);
    let path = project.config_path();
    if !path.is_file() {
        bail!(
            "No Featuresmith config at {}. Run `featuresmith setup` first.",
            path.display()
        );
    }
    let data = fsx::read_text(&path)
        .map_err(|e| Error::new(e.to_string()))
        .and_then(|text| yaml::load(&text))
        .map_err(|e| Error::new(format!("Cannot read {}: {e}", path.display())))?;
    let data = match data {
        Value::Null => Value::Map(Vec::new()),
        other => other,
    };
    parse(&data, &project.project_dir).map_err(|e| Error::new(format!("{}: {e}", path.display())))
}

impl Config {
    pub fn paths(&self) -> Paths {
        Paths {
            project_dir: self.project_dir.clone(),
        }
    }

    /// The absolute path (or the untouched URL) of a configured document.
    pub fn resolve_doc(&self, value: &str) -> String {
        if value.contains("://") {
            return value.to_string();
        }
        fsx::normalize(&self.repo_root.join(fsx::expand_user(value)))
            .display()
            .to_string()
    }

    /// The configured project instruction files that exist.
    pub fn instruction_files(&self) -> Vec<String> {
        self.project_instructions
            .iter()
            .map(|name| self.resolve_doc(name))
            .filter(|path| Path::new(path).is_file())
            .collect()
    }

    pub fn doc_exists(&self, value: Option<&str>) -> bool {
        value.is_some_and(|value| {
            let resolved = self.resolve_doc(value);
            resolved.contains("://") || Path::new(&resolved).exists()
        })
    }

    pub fn playwright_enabled(&self) -> bool {
        match self.playwright.as_str() {
            "true" => true,
            "false" => false,
            _ => exec::which("npx").is_some(),
        }
    }

    pub fn flags(&self) -> Vec<(&'static str, bool)> {
        vec![
            ("serena", self.serena),
            ("playwright", self.playwright_enabled()),
            ("product_doc", self.doc_exists(self.product_doc.as_deref())),
            (
                "runtime_guide",
                self.doc_exists(self.runtime_guide.as_deref()),
            ),
            (
                "design_authority",
                self.doc_exists(self.design_authority.as_deref()),
            ),
            ("reference_products", !self.reference_products.is_empty()),
            ("pre_production", self.stage == "pre_production"),
            ("commit_specs", self.commit_specs),
            (
                "git_identity",
                self.commit_name.is_some() && self.commit_email.is_some(),
            ),
        ]
    }

    /// The text for `{{config:key}}`. `Err` holds why the key cannot be used.
    pub fn value(&self, key: &str) -> std::result::Result<String, String> {
        let unset = || format!("{key} (not set; guard it with a flag)");
        let set = |value: &Option<String>| value.clone().ok_or_else(unset);
        let doc = |value: &Option<String>| {
            value
                .as_deref()
                .map(|v| self.resolve_doc(v))
                .ok_or_else(unset)
        };
        let joined = |pairs: &[(String, String)], name: &str| {
            let found = pairs.iter().find(|(k, _)| k == name);
            found.map(|(_, v)| v.clone()).ok_or_else(|| key.to_string())
        };
        let mapping = || Err(format!("{key} (a mapping; name one of its keys)"));
        Ok(match key {
            "project_name" => self.project_name.clone(),
            "repo_root" => self.repo_root.display().to_string(),
            "project_instructions" => self.instruction_files().join(", "),
            "product_doc" => doc(&self.product_doc)?,
            "runtime_guide" => doc(&self.runtime_guide)?,
            "design_authority" => doc(&self.design_authority)?,
            "reference_products" => self.reference_products.join(", "),
            "stage" => self.stage.clone(),
            "commit_specs" => self.commit_specs.to_string(),
            "mode" => self.mode.clone(),
            "git.branch_prefix" => self.branch_prefix.clone(),
            "git.work_branch_prefix" => self.work_branch_prefix.clone(),
            "git.commit_name" => set(&self.commit_name)?,
            "git.commit_email" => set(&self.commit_email)?,
            "tools.serena" => self.serena.to_string(),
            "tools.serena_url" => set(&self.serena_url)?,
            "tools.playwright" => self.playwright.clone(),
            "lead.autonomy" => self.autonomy.clone(),
            "lead.usage_threshold" => self.usage_threshold.to_string(),
            "lead.stall_minutes" => self.stall_minutes.to_string(),
            "git" | "tools" | "lead" | "models" | "efforts" => return mapping(),
            _ => match key.split_once('.') {
                Some(("models", role)) => joined(&self.models, role)?,
                Some(("efforts", role)) => joined(&self.efforts, role)?,
                _ => return Err(key.to_string()),
            },
        })
    }

    /// Where Claude Code keeps transcripts.
    pub fn projects_root(&self) -> PathBuf {
        self.claude_projects_root
            .clone()
            .unwrap_or_else(|| claude_config_dir().join("projects"))
    }
}

/// `$CLAUDE_CONFIG_DIR`, else `~/.claude`.
pub fn claude_config_dir() -> PathBuf {
    match std::env::var("CLAUDE_CONFIG_DIR") {
        Ok(base) if !base.is_empty() => fsx::expand_user(&base),
        _ => fsx::home_dir().join(".claude"),
    }
}
