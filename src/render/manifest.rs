//! `templates/agents/<agent>/manifest.yml`.

use crate::bail;
use crate::error::{Error, Result};
use crate::templates::Templates;
use crate::yaml::{self, Value};

const KEYS: [&str; 10] = [
    "agent",
    "main",
    "guidance_dir",
    "style_doc",
    "roles",
    "required_shared",
    "pointers",
    "shared_guidance",
    "settings",
    "conditional_guidance",
];
const POINTER_KEYS: [&str; 3] = ["project_instructions", "runtime_guide", "product_doc"];

pub struct Role {
    /// The subagent name, which is also the hook's `subagent_type`.
    pub name: String,
    pub parts: String,
    pub frontmatter: String,
}

pub struct SharedGuide {
    pub source: String,
    pub dest: String,
    pub flag: Option<String>,
}

pub struct Manifest {
    pub agent: String,
    pub main: String,
    pub guidance_dir: String,
    pub roles: Vec<Role>,
    required_shared: Vec<(String, Vec<String>)>,
    /// `None` as the scope means every prompt.
    pointers: Vec<(String, Option<Vec<String>>)>,
    pub shared_guidance: Vec<SharedGuide>,
    /// `(path below the agent directory, flag)`.
    pub conditional_guidance: Vec<(String, String)>,
    pub settings: Option<String>,
}

impl Manifest {
    pub fn required_shared(&self, parts_dir: &str) -> &[String] {
        self.required_shared
            .iter()
            .find(|(name, _)| name == parts_dir)
            .map_or(&[], |(_, parts)| parts)
    }

    /// Whether the prompt `target` gets the pointer section `key`.
    pub fn points(&self, key: &str, target: &str) -> bool {
        self.pointers
            .iter()
            .find(|(name, _)| name == key)
            .is_some_and(|(_, scope)| {
                scope
                    .as_ref()
                    .is_none_or(|names| names.iter().any(|n| n == target))
            })
    }
}

/// A missing, `null` or empty value counts as absent.
fn present<'a>(data: &'a Value, key: &str) -> Option<&'a Value> {
    data.get(key).filter(|value| match value {
        Value::Null | Value::Bool(false) | Value::Int(0) => false,
        Value::String(text) => !text.is_empty(),
        Value::List(items) => !items.is_empty(),
        Value::Map(pairs) => !pairs.is_empty(),
        _ => true,
    })
}

pub fn load(
    templates: &Templates,
    agent_dir: &str,
    agent: &str,
    flags: &[(&str, bool)],
) -> Result<Manifest> {
    let file = format!("{agent_dir}/manifest.yml");
    let path = templates.describe(&file);
    let Some(text) = templates.read_text(&file) else {
        bail!("Missing {path} (see DESIGN.md for the manifest schema)");
    };
    let data = yaml::load(&text).map_err(|e| Error::new(format!("{path}: invalid YAML: {e}")))?;
    let data = match data {
        Value::Null => Value::Map(Vec::new()),
        other => other,
    };
    let Some(pairs) = data.as_map() else {
        bail!("{path}: must be a mapping");
    };
    let mut unknown: Vec<String> = pairs
        .iter()
        .filter_map(|(k, _)| k.as_str())
        .filter(|k| !KEYS.contains(k))
        .map(str::to_string)
        .collect();
    unknown.sort();
    if !unknown.is_empty() {
        bail!("{path}: unknown keys: {}", unknown.join(", "));
    }
    if data.get("agent").is_some_and(|v| v.as_str() != Some(agent)) {
        bail!("{path}: `agent` must be `{agent}`");
    }

    let name_list = |value: &Value, what: &str| -> Result<Vec<String>> {
        value
            .as_list()
            .and_then(|items| {
                items
                    .iter()
                    .map(|item| item.as_str().filter(|s| !s.is_empty()).map(str::to_string))
                    .collect()
            })
            .ok_or_else(|| Error::new(format!("{path}: {what} must be a list of names")))
    };
    let entries = |key: &str, fields: &[&str]| -> Result<Vec<Vec<String>>> {
        let items = match present(&data, key) {
            None => &[][..],
            Some(value) => value
                .as_list()
                .filter(|items| items.iter().all(|item| item.as_map().is_some()))
                .ok_or_else(|| Error::new(format!("{path}: {key} must be a list of mappings")))?,
        };
        items
            .iter()
            .map(|item| {
                fields
                    .iter()
                    .map(|field| {
                        item.get(field)
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .ok_or_else(|| {
                                Error::new(format!(
                                    "{path}: every {key} entry needs a `{field}` string"
                                ))
                            })
                    })
                    .collect()
            })
            .collect()
    };
    let check_flag = |flag: &str, place: &str| -> Result<String> {
        let name = flag.trim_start_matches('!');
        if !flags.iter().any(|(known, _)| *known == name) {
            bail!("{path}: {place} names an unknown flag `{flag}`");
        }
        Ok(flag.to_string())
    };

    let roles: Vec<Role> = entries("roles", &["name", "parts", "frontmatter"])?
        .into_iter()
        .map(|mut fields| Role {
            frontmatter: fields.pop().unwrap_or_default(),
            parts: fields.pop().unwrap_or_default(),
            name: fields.pop().unwrap_or_default(),
        })
        .collect();
    let mut names: Vec<&str> = roles.iter().map(|r| r.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    if names.len() != roles.len() {
        bail!("{path}: duplicate role names");
    }

    let mut required_shared = Vec::new();
    for (key, value) in present(&data, "required_shared")
        .and_then(Value::as_map)
        .unwrap_or_default()
    {
        let key = key.as_str().unwrap_or_default().to_string();
        let parts = name_list(value, &format!("required_shared.{key}"))?;
        required_shared.push((key, parts));
    }

    let mut pointers = Vec::new();
    if let Some(raw) = present(&data, "pointers") {
        let Some(raw) = raw.as_map() else {
            bail!("{path}: pointers must be a mapping");
        };
        for (key, value) in raw {
            let key = key.as_str().unwrap_or_default();
            if !POINTER_KEYS.contains(&key) {
                bail!(
                    "{path}: pointers.{key} is not one of {}",
                    POINTER_KEYS.join(", ")
                );
            }
            let scope = match value.as_str() {
                Some("all" | "*") => None,
                _ => Some(name_list(value, &format!("pointers.{key}"))?),
            };
            pointers.push((key.to_string(), scope));
        }
    }

    let mut shared_guidance = Vec::new();
    let raw_guides = data
        .get("shared_guidance")
        .and_then(Value::as_list)
        .unwrap_or_default();
    for (index, mut fields) in entries("shared_guidance", &["source", "dest"])?
        .into_iter()
        .enumerate()
    {
        let flag = match raw_guides.get(index).and_then(|item| item.get("flag")) {
            None | Some(Value::Null) => None,
            Some(value) => Some(check_flag(
                value.as_str().unwrap_or_default(),
                "shared_guidance",
            )?),
        };
        shared_guidance.push(SharedGuide {
            dest: fields.pop().unwrap_or_default(),
            source: fields.pop().unwrap_or_default(),
            flag,
        });
    }
    let mut conditional_guidance = Vec::new();
    for mut fields in entries("conditional_guidance", &["path", "flag"])? {
        let flag = check_flag(&fields.pop().unwrap_or_default(), "conditional_guidance")?;
        conditional_guidance.push((fields.pop().unwrap_or_default(), flag));
    }
    let settings = match data.get("settings") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => bail!("{path}: settings must be a path string"),
    };
    let text_or = |key: &str, default: &str| {
        present(&data, key)
            .and_then(Value::as_str)
            .unwrap_or(default)
            .to_string()
    };

    Ok(Manifest {
        agent: agent.to_string(),
        main: text_or("main", agent),
        guidance_dir: text_or("guidance_dir", "guidance"),
        roles,
        required_shared,
        pointers,
        shared_guidance,
        conditional_guidance,
        settings,
    })
}
