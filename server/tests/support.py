"""Shared test setup: a temporary Featuresmith project with configured settings."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from featuresmith_mcp import settings as settings_module
from featuresmith_mcp.paths import Paths
from featuresmith_mcp.settings import Settings


class ProjectTestCase(unittest.TestCase):
    """Configures process settings for a throwaway project directory."""

    design_authority = False
    context_window_tokens: int | None = None
    claude_executable = "claude"

    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name).resolve()
        self.project = self.root / "project"
        self.project.mkdir()
        self.paths = Paths.for_project(self.project)
        self.projects_root = self.root / "claude-projects"
        self.settings = Settings(
            paths=self.paths,
            project_name="Example",
            repo_root=self.project,
            design_authority=self.design_authority,
            claude_projects_root=self.projects_root,
            context_window_tokens=self.context_window_tokens,
            claude_executable=self.claude_executable,
        )
        settings_module.configure(self.settings)
        self.addCleanup(self.tmp.cleanup)
        self.addCleanup(settings_module.configure, None)

    def build(self, relative: str) -> str:
        """Absolute path of a build state file written as `workitems/...`."""
        return str(self.paths.build_root / relative)

    def spec(self, relative: str) -> str:
        """Absolute path of a spec state file written as `specflows/...`."""
        return str(self.paths.spec_root / relative)

    def lead(self, relative: str) -> str:
        """Absolute path of a lead state file written as `intents/...`."""
        return str(self.paths.lead_root / relative)
