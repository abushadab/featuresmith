"""Fixed on-disk layout of a Featuresmith project (DESIGN section 2).

Every location is derived from the project directory, so the MCP server, the
hook and the renderer always agree without environment variables.
"""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

AGENT_NAMES = ("lead", "spec", "build")


@dataclass(frozen=True)
class Paths:
    project_dir: Path

    @classmethod
    def for_project(cls, project_dir: str | Path) -> Paths:
        return cls(Path(project_dir).expanduser().resolve())

    @property
    def featuresmith_dir(self) -> Path:
        return self.project_dir / ".featuresmith"

    @property
    def config_path(self) -> Path:
        return self.featuresmith_dir / "config.yml"

    @property
    def start_script(self) -> Path:
        return self.featuresmith_dir / "start"

    @property
    def agents_dir(self) -> Path:
        return self.featuresmith_dir / "agents"

    def agent_root(self, agent: str) -> Path:
        return self.agents_dir / agent

    def guidance_dir(self, agent: str) -> Path:
        return self.agent_root(agent) / "guidance"

    @property
    def state_dir(self) -> Path:
        return self.featuresmith_dir / "state"

    @property
    def registry_path(self) -> Path:
        return self.state_dir / "registry.sqlite3"

    @property
    def handoffs_root(self) -> Path:
        return self.state_dir / "handoffs"

    @property
    def handoff_chat(self) -> Path:
        return self.handoffs_root / "chat.md"

    @property
    def lead_root(self) -> Path:
        return self.state_dir / "lead"

    @property
    def intents_root(self) -> Path:
        return self.lead_root / "intents"

    @property
    def sessions_root(self) -> Path:
        return self.lead_root / "sessions"

    @property
    def spec_root(self) -> Path:
        return self.state_dir / "spec"

    @property
    def specflows_root(self) -> Path:
        return self.spec_root / "specflows"

    @property
    def build_root(self) -> Path:
        return self.state_dir / "build"

    @property
    def workitems_root(self) -> Path:
        return self.build_root / "workitems"

    def named(self, name: str) -> Path:
        """Resolve a ``{{path:name}}`` template name, without the agent argument."""
        table = {
            "project_dir": self.project_dir,
            "featuresmith_dir": self.featuresmith_dir,
            "state_dir": self.state_dir,
            "specflows_root": self.specflows_root,
            "workitems_root": self.workitems_root,
            "intents_root": self.intents_root,
            "handoff_chat": self.handoff_chat,
        }
        if name not in table:
            raise KeyError(name)
        return table[name]


GITIGNORE_TEXT = """\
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
"""
