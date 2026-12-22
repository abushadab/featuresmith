//! Work out a new project's settings from the repository, by the rules of the setup step.

use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;

use crate::fsx;

const INSTRUCTION_FILES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];
/// Only names that leave no doubt about what the file is.
const PRODUCT_DOCS: [&str; 4] = [
    "PRODUCT.md",
    "docs/PRODUCT.md",
    "docs/product.md",
    "docs/product-spec.md",
];
const RUNTIME_GUIDES: [&str; 4] = [
    "DEVELOPMENT.md",
    "docs/development.md",
    "docs/local-development.md",
    "docs/runtime-guide.md",
];
const DESIGN_SPECS: [&str; 3] = [
    "DESIGN_SYSTEM.md",
    "docs/design-system.md",
    "docs/ui-spec.md",
];
const DEPLOY_FILES: [&str; 7] = [
    "fly.toml",
    "render.yaml",
    "vercel.json",
    "netlify.toml",
    "railway.json",
    "Procfile",
    "config/deploy.yml",
];
/// A history shorter than this is a new project.
const NEW_PROJECT_COMMITS: u64 = 20;

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("built-in pattern")
}

static VERSION_TAG: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[vV]?(\d+)\.\d+(\.\d+)?$"));
static RELEASE_HEADING: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^##\s*\[?[vV]?(\d+)\.\d+\.\d+"));
static MANIFEST_VERSION: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"(?m)^\s*"?version"?\s*[:=]\s*"0\.\d+"#));
static UNRELEASED: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)\bnot (yet )?released\b|\bpre-?release\b|\bpre-?alpha\b|\bwork in progress\b|\bnot (yet )?ready for production\b",
    )
});

pub struct Detected {
    pub project_name: String,
    pub instructions: Vec<String>,
    pub product_doc: Option<String>,
    pub runtime_guide: Option<String>,
    pub design_authority: Option<String>,
    /// `None` when the repository does not clearly show one.
    pub stage: Option<&'static str>,
    pub commit_name: Option<String>,
    pub commit_email: Option<String>,
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (output.status.success() && !text.is_empty()).then_some(text)
}

fn text_of(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn stage(root: &Path) -> Option<&'static str> {
    let tags: Vec<u64> = git(root, &["tag", "--list"])
        .unwrap_or_default()
        .lines()
        .filter_map(|tag| VERSION_TAG.captures(tag)?[1].parse().ok())
        .collect();
    let releases: Vec<u64> = RELEASE_HEADING
        .captures_iter(&text_of(&root.join("CHANGELOG.md")))
        .filter_map(|c| c[1].parse().ok())
        .collect();
    let deployed = DEPLOY_FILES.iter().any(|name| root.join(name).is_file())
        || std::fs::read_dir(root.join(".github/workflows"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().contains("deploy"));
    let released = tags.iter().chain(&releases).any(|major| *major >= 1);
    let production = released || deployed;

    let zero_version = !released && (!tags.is_empty() || !releases.is_empty())
        || ["package.json", "Cargo.toml", "pyproject.toml"]
            .iter()
            .any(|name| MANIFEST_VERSION.is_match(&text_of(&root.join(name))));
    let says_unreleased = UNRELEASED.is_match(&text_of(&root.join("README.md")));
    let commits = git(root, &["rev-list", "--count", "HEAD"])
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(0);
    let pre_production =
        says_unreleased || (!released && (zero_version || commits < NEW_PROJECT_COMMITS));

    match (production, pre_production) {
        (true, false) => Some("production"),
        (false, true) => Some("pre_production"),
        _ => None,
    }
}

pub fn detect(root: &Path) -> Detected {
    let existing = |names: &[&str]| {
        names
            .iter()
            .find(|name| root.join(name).is_file())
            .map(|name| name.to_string())
    };
    Detected {
        project_name: fsx::file_name(root),
        instructions: INSTRUCTION_FILES
            .iter()
            .filter(|name| root.join(name).is_file())
            .map(|name| name.to_string())
            .collect(),
        product_doc: existing(&PRODUCT_DOCS),
        runtime_guide: existing(&RUNTIME_GUIDES),
        design_authority: existing(&DESIGN_SPECS),
        stage: stage(root),
        commit_name: git(root, &["config", "user.name"]),
        commit_email: git(root, &["config", "user.email"]),
    }
}
