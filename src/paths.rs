//! The fixed on-disk layout of a Featuresmith project (DESIGN section 2).

use std::path::{Path, PathBuf};

use crate::fsx;

pub const AGENT_NAMES: [&str; 3] = ["lead", "spec", "build"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub project_dir: PathBuf,
}

impl Paths {
    pub fn for_project(project_dir: &Path) -> Self {
        let text = project_dir.display().to_string();
        Self {
            project_dir: fsx::resolve(&fsx::expand_user(&text)),
        }
    }

    pub fn featuresmith_dir(&self) -> PathBuf {
        self.project_dir.join(".featuresmith")
    }

    pub fn config_path(&self) -> PathBuf {
        self.featuresmith_dir().join("config.yml")
    }

    pub fn agents_dir(&self) -> PathBuf {
        self.featuresmith_dir().join("agents")
    }

    /// Which program version rendered the agent folders.
    pub fn render_stamp(&self) -> PathBuf {
        self.agents_dir().join("version.json")
    }

    pub fn agent_root(&self, agent: &str) -> PathBuf {
        self.agents_dir().join(agent)
    }

    pub fn guidance_dir(&self, agent: &str) -> PathBuf {
        self.agent_root(agent).join("guidance")
    }

    pub fn state_dir(&self) -> PathBuf {
        self.featuresmith_dir().join("state")
    }

    pub fn registry_path(&self) -> PathBuf {
        self.state_dir().join("registry.sqlite3")
    }

    pub fn handoffs_root(&self) -> PathBuf {
        self.state_dir().join("handoffs")
    }

    pub fn handoff_chat(&self) -> PathBuf {
        self.handoffs_root().join("chat.md")
    }

    pub fn lead_root(&self) -> PathBuf {
        self.state_dir().join("lead")
    }

    pub fn intents_root(&self) -> PathBuf {
        self.lead_root().join("intents")
    }

    pub fn sessions_root(&self) -> PathBuf {
        self.lead_root().join("sessions")
    }

    pub fn specflows_root(&self) -> PathBuf {
        self.state_dir().join("spec").join("specflows")
    }

    pub fn build_root(&self) -> PathBuf {
        self.state_dir().join("build")
    }

    pub fn workitems_root(&self) -> PathBuf {
        self.build_root().join("workitems")
    }
}

pub const GITIGNORE_TEXT: &str = "\
# Managed by `featuresmith render`. Rendered prompts and runtime state are
# per-machine; specs and plans are the committed record of the workflow.
agents/
/start
/start.py
**/settings.local.json
state/**
!state/**/
!state/spec/specflows/*/specs/**
!state/build/workitems/*/plans/**
";
