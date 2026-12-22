"""``.featuresmith/start`` re-renders when the installed plugin changed (start_resolver.py)."""

import json
import os
import shutil
import subprocess
from pathlib import Path

import pytest
from fake_claude import FakeClaude

from featuresmith_mcp import start_resolver
from featuresmith_mcp.render import render_project

PLUGIN = Path(__file__).resolve().parents[2]


def copy_plugin(target: Path, version: str) -> Path:
    for name in ("templates", ".claude-plugin"):
        shutil.copytree(PLUGIN / name, target / name)
    skip = shutil.ignore_patterns(".venv", "__pycache__", "tests", ".pytest_cache", ".ruff_cache")
    shutil.copytree(PLUGIN / "server", target / "server", ignore=skip)
    set_version(target, version)
    return target.resolve()


def set_version(root: Path, version: str) -> None:
    manifest = root / ".claude-plugin" / "plugin.json"
    data = json.loads(manifest.read_text())
    manifest.write_text(json.dumps({**data, "version": version}))


class Setup:
    """A project, a fake claude for the session, and a `claude` wrapper answering `plugin list`."""

    def __init__(self, root: Path) -> None:
        self.root = root.resolve()
        self.project = self.root / "my project"
        (self.project / ".featuresmith").mkdir(parents=True)
        subprocess.run(["git", "init", "-q", str(self.project)], check=True)
        self.fake = FakeClaude(self.root / "fake", self.root / "transcripts")
        self.listing = self.root / "plugins.json"
        self.listed_log = self.root / "listed.log"
        self.install([])
        self.claude = self.root / "claude"
        self.claude.write_text(
            "#!/bin/sh\n"
            f'[ "$1" = plugin ] && {{ echo x >> "{self.listed_log}"; exec cat "{self.listing}"; }}\n'
            f'exec "{self.fake.executable}" "$@"\n'
        )
        self.claude.chmod(0o755)
        (self.project / ".featuresmith" / "config.yml").write_text(
            f"project_name: P\ntools: {{playwright: false}}\nclaude_executable: '{self.claude}'\n"
        )

    def cache(self, version: str, marketplace: str = "market") -> Path:
        return copy_plugin(self.root / "plugins" / "cache" / marketplace / "featuresmith" / version, version)

    def install(self, entries: list) -> None:
        self.listing.write_text(json.dumps(entries))

    def start(self) -> subprocess.CompletedProcess:
        env = {**os.environ, "CLAUDE_PLUGIN_ROOT": ""}
        return subprocess.run(
            [".featuresmith/start"],
            cwd=self.project,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            env=env,
        )

    def mcp(self) -> str:
        return (self.project / ".featuresmith" / "agents" / "spec" / ".mcp.json").read_text()

    def listed(self) -> bool:
        return self.listed_log.exists()


def entry(root: Path, **extra) -> dict:
    return {"id": "featuresmith@market", "installPath": str(root), **extra}


@pytest.fixture
def setup(tmp_path):
    return Setup(tmp_path)


def test_an_unchanged_local_checkout_starts_without_asking_claude(setup):
    checkout = copy_plugin(setup.root / "checkout", "1.0.0")
    render_project(setup.project, plugin_root=checkout)
    result = setup.start()
    assert (result.returncode, result.stderr) == (0, "")
    assert not setup.listed()
    assert len(setup.fake.invocations()) == 1


def test_a_local_checkout_with_a_new_version_is_rendered_again(setup):
    checkout = copy_plugin(setup.root / "checkout", "1.0.0")
    render_project(setup.project, plugin_root=checkout)
    set_version(checkout, "1.1.0")
    result = setup.start()
    assert result.returncode == 0
    assert "updated this project from plugin 1.0.0 to 1.1.0" in result.stderr
    assert setup.start().stderr == ""  # the rendered version is now the installed one
    assert not setup.listed()


@pytest.mark.parametrize("old_is_deleted", [False, True])
def test_an_updated_install_is_rendered_and_state_and_config_are_left_alone(setup, old_is_deleted):
    old, new = setup.cache("1.0.0"), setup.cache("1.1.0")
    render_project(setup.project, plugin_root=old)
    featuresmith = setup.project / ".featuresmith"
    record = featuresmith / "state" / "lead" / "sessions" / "a.json"
    record.parent.mkdir(parents=True)
    record.write_text('{"status": "running", "pid": 999999999}')  # its process is gone
    kept = record.read_text(), (featuresmith / "config.yml").read_text()
    setup.install([entry(new)])
    if old_is_deleted:
        shutil.rmtree(old)

    result = setup.start()

    assert result.returncode == 0, result.stderr
    assert result.stderr.strip() == "featuresmith: updated this project from plugin 1.0.0 to 1.1.0."
    assert str(new / "server") in setup.mcp() and str(old) not in setup.mcp()
    assert str(new) in (featuresmith / "start").read_text()
    assert (record.read_text(), (featuresmith / "config.yml").read_text()) == kept
    assert len(setup.fake.invocations()) == 1


def test_a_running_session_stops_the_render_but_not_the_start(setup):
    old, new = setup.cache("1.0.0"), setup.cache("1.1.0")
    render_project(setup.project, plugin_root=old)
    record = setup.project / ".featuresmith" / "state" / "lead" / "sessions" / "a.json"
    record.parent.mkdir(parents=True)
    record.write_text(json.dumps({"status": "running", "pid": os.getpid()}))
    before = setup.mcp()
    setup.install([entry(new)])

    result = setup.start()

    assert result.returncode == 0
    assert "a spec or build session is running; starting without updating" in result.stderr
    assert setup.mcp() == before
    assert len(setup.fake.invocations()) == 1


def test_a_gone_version_with_no_install_stops_and_names_the_update_command(setup):
    old = setup.cache("1.0.0")
    render_project(setup.project, plugin_root=old)
    shutil.rmtree(old)
    result = setup.start()
    assert result.returncode == 1
    assert "/featuresmith:update" in result.stderr
    assert setup.fake.invocations() == []


def test_a_failed_render_keeps_the_old_version_while_it_exists(setup):
    old, new = setup.cache("1.0.0"), setup.cache("1.1.0")
    render_project(setup.project, plugin_root=old)
    config = setup.project / ".featuresmith" / "config.yml"
    config.write_text(config.read_text() + "stage: nonsense\n")
    setup.install([entry(new)])
    result = setup.start()
    assert result.returncode == 0
    assert "could not update this project to plugin 1.1.0" in result.stderr
    assert len(setup.fake.invocations()) == 1


def test_the_install_for_this_project_wins_and_a_local_folder_is_followed(setup):
    user, mine, other, folder = (setup.cache(v) for v in ("1.1.0", "1.2.0", "1.3.0", "1.4.0"))
    listing = [
        entry(other, scope="project", projectPath=str(setup.root / "elsewhere")),
        entry(user, scope="user"),
        entry(mine, scope="local", projectPath=str(setup.project)),
    ]
    setup.install(listing)
    assert start_resolver.installed_root(str(setup.claude), setup.project, "market") == mine
    setup.install(listing[:2])
    assert start_resolver.installed_root(str(setup.claude), setup.project, "market") == user
    # a local marketplace loads in place: Claude Code names that folder
    setup.install([entry(user, readFromFolder=str(folder))])
    assert start_resolver.installed_root(str(setup.claude), setup.project, "market") == folder
