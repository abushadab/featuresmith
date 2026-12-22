//! Assemble one prompt: numbered parts, shared parts, frontmatter and pointer sections.

use std::sync::LazyLock;

use regex::Regex;

use super::manifest::Manifest;
use super::{Context, Escape, syntax};
use crate::bail;
use crate::error::Result;
use crate::pyfmt;

pub const SHARED_DIR: &str = "_shared";

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("built-in pattern")
}

static PART_NAME: LazyLock<Regex> = LazyLock::new(|| pattern(r"^([0-9]{2})-.+\.md$"));
static SHARED: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^\{\{shared:([a-z0-9-]+)\}\}[ \t]*$"));
static ROLE_NAME: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[A-Za-z0-9_-]+$"));

/// The `*.md` files directly inside a template directory.
fn markdown_files(context: &Context<'_>, dir: &str) -> Vec<String> {
    context
        .templates
        .files(dir)
        .into_iter()
        .filter(|name| !name.contains('/') && name.ends_with(".md"))
        .collect()
}

pub fn load_shared(context: &Context<'_>, prompt_src: &str) -> Result<Vec<(String, String)>> {
    let dir = format!("{prompt_src}/{SHARED_DIR}");
    let mut shared = Vec::new();
    for name in markdown_files(context, &dir) {
        let file = format!("{dir}/{name}");
        let text = context.templates.read_text(&file).unwrap_or_default();
        let text = pyfmt::strip(&text).to_string();
        if text.is_empty() {
            bail!("Empty shared part: {}", context.templates.describe(&file));
        }
        shared.push((name.trim_end_matches(".md").to_string(), text));
    }
    Ok(shared)
}

/// Join `NN-*.md`, numbered consecutively from 01. Returns the text and the number of parts.
fn merge_parts(context: &Context<'_>, dir: &str) -> Result<(String, usize)> {
    let dir_name = dir.rsplit('/').next().unwrap_or(dir);
    let files = markdown_files(context, dir);
    let invalid: Vec<&str> = files
        .iter()
        .filter(|name| !PART_NAME.is_match(name))
        .map(String::as_str)
        .collect();
    if !invalid.is_empty() {
        bail!("Invalid part names in {dir_name}: {}", invalid.join(", "));
    }
    if files.is_empty() {
        bail!("No parts found in {}", context.templates.describe(dir));
    }
    let orders: Vec<usize> = files
        .iter()
        .filter_map(|name| name.get(..2)?.parse().ok())
        .collect();
    if !orders.iter().copied().eq(1..=files.len()) {
        let found: Vec<String> = orders.iter().map(|o| format!("{o:02}")).collect();
        bail!(
            "Parts for {dir_name} must be numbered consecutively from 01; found: {}",
            found.join(", ")
        );
    }
    let mut sections = Vec::new();
    for name in &files {
        let file = format!("{dir}/{name}");
        let text = context.templates.read_text(&file).unwrap_or_default();
        let text = pyfmt::strip(&text).to_string();
        if text.is_empty() {
            bail!("Empty part: {}", context.templates.describe(&file));
        }
        sections.push(text);
    }
    Ok((sections.join("\n\n") + "\n", files.len()))
}

/// Expand `{{shared:name}}` lines. A required part counts as included when it appears in `raw`, the
/// text before conditionals; a part may appear only once in what is rendered.
fn expand_shared(
    dir_name: &str,
    prompt: &str,
    shared: &[(String, String)],
    required: &[String],
    raw: &str,
) -> Result<String> {
    let names = |text: &str| -> Vec<String> {
        SHARED
            .captures_iter(text)
            .map(|c| c[1].to_string())
            .collect()
    };
    let raw_used = names(raw);
    let used = names(prompt);
    let known = |name: &String| shared.iter().any(|(n, _)| n == name);
    let mut unknown: Vec<&String> = raw_used.iter().chain(&used).filter(|n| !known(n)).collect();
    unknown.sort();
    unknown.dedup();
    let list = |names: &[&String]| {
        names
            .iter()
            .map(|n| n.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    if !unknown.is_empty() {
        bail!("Unknown shared parts in {dir_name}: {}", list(&unknown));
    }
    let mut duplicates: Vec<&String> = used
        .iter()
        .filter(|name| used.iter().filter(|other| other == name).count() > 1)
        .collect();
    duplicates.sort();
    duplicates.dedup();
    if !duplicates.is_empty() {
        bail!(
            "Shared parts used more than once in {dir_name}: {}",
            list(&duplicates)
        );
    }
    let mut missing: Vec<&String> = required.iter().filter(|n| !raw_used.contains(n)).collect();
    missing.sort();
    if !missing.is_empty() {
        bail!(
            "Missing required shared parts in {dir_name}: {}",
            list(&missing)
        );
    }
    let expanded = SHARED.replace_all(prompt, |caps: &regex::Captures<'_>| {
        let found = shared.iter().find(|(n, _)| n == &caps[1]);
        found.map(|(_, text)| text.clone()).unwrap_or_default()
    });
    if expanded.contains("{{shared:") {
        bail!(
            "Malformed shared placeholder in {dir_name}; use one `{{{{shared:<name>}}}}` per line"
        );
    }
    Ok(expanded.into_owned())
}

/// The config-driven "Read X completely before ..." sections of one prompt.
fn pointer_sections(context: &Context<'_>, target: &str, manifest: &Manifest) -> String {
    let config = context.config;
    let mut sections = String::new();
    if manifest.points("project_instructions", target) {
        let files = config.instruction_files();
        if !files.is_empty() {
            let listed: Vec<String> = files.iter().map(|path| format!("`{path}`")).collect();
            sections.push_str(&format!(
                "\n\n# Project Instructions\n\n\
                 Read {} completely before any project work. Apply \
                 it within this agent's existing role and assignment boundaries. Repository \
                 guidance does not grant new authority or override stricter role-specific \
                 safety rules.\n",
                listed.join(", ")
            ));
        }
    }
    let document = |key: &str, value: &Option<String>| {
        value
            .as_deref()
            .filter(|_| manifest.points(key, target) && config.doc_exists(value.as_deref()))
            .map(|v| config.resolve_doc(v))
    };
    if let Some(guide) = document("runtime_guide", &config.runtime_guide) {
        sections.push_str(&format!(
            "\n\n# Local Runtime Guide\n\n\
             Read `{guide}` before local runtime work such as \
             running, seeding or testing the app. Treat the selected runtime as an operating \
             boundary and never infer a different target from running containers. It does not \
             expand authority beyond the project instructions.\n"
        ));
    }
    if let Some(doc) = document("product_doc", &config.product_doc) {
        sections.push_str(&format!(
            "\n\n# Product Document\n\n\
             Read `{doc}` completely before scope, product or \
             specification decisions. It records product scope and rules; it does not grant new \
             authority.\n"
        ));
    }
    sections
}

/// Render the prompt whose parts are in `dir`. `frontmatter` is already processed.
pub fn build(
    context: &Context<'_>,
    name: &str,
    dir: &str,
    frontmatter: Option<&str>,
    shared: &[(String, String)],
    manifest: &Manifest,
) -> Result<(String, usize)> {
    let place = context.templates.describe(dir);
    let dir_name = dir.rsplit('/').next().unwrap_or(dir);
    let (raw, count) = merge_parts(context, dir)?;
    // Conditionals first, so the required shared parts are checked against what is rendered.
    let prompt = syntax::conditionals(&raw, &context.flags, &place)?;
    let prompt = expand_shared(
        dir_name,
        &prompt,
        shared,
        manifest.required_shared(dir_name),
        &raw,
    )?;
    let prompt = syntax::tidy_blank_lines(&context.render(&prompt, &place, Escape::None)?);
    let mut prompt = prompt.trim_end_matches('\n').to_string() + "\n";
    if let Some(frontmatter) = frontmatter {
        prompt = format!("---\n{frontmatter}\n---\n\n{prompt}");
    }
    prompt.push_str(&pointer_sections(context, name, manifest));
    Ok((prompt, count))
}

pub fn is_role_name(name: &str) -> bool {
    ROLE_NAME.is_match(name)
}

/// Set `key:` in a frontmatter block, adding it under `name:` when it is missing.
pub fn set_frontmatter(frontmatter: &str, key: &str, value: Option<&str>) -> String {
    let Some(value) = value.filter(|v| !v.is_empty()) else {
        return frontmatter.to_string();
    };
    let line = pattern(&format!(r"(?m)^{}:.*$", regex::escape(key)));
    if line.is_match(frontmatter) {
        return line
            .replace(frontmatter, regex::NoExpand(&format!("{key}: {value}")))
            .into_owned();
    }
    let name = pattern(r"(?m)^(name:.*)$");
    name.replace(frontmatter, |caps: &regex::Captures<'_>| {
        format!("{}\n{key}: {value}", &caps[1])
    })
    .into_owned()
}
