"""Runs before ``.featuresmith/start`` opens claude: re-render when the installed plugin moved on.

``featuresmith render`` copies this file to ``.featuresmith/start.py``. It runs from there, so it
must use the standard library only: the plugin folder it was rendered from may be gone.

A plugin installed from a marketplace lives in ``plugins/cache/``, one folder per version; the
installed one is asked from ``claude plugin list --json``. A plugin used from a local folder is
compared with that folder's own ``plugin.json``. Exit 0 means "start claude".
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

UPDATE_HINT = "run `claude` in the project and then /featuresmith:update (reinstall the plugin first if it is gone)"


def say(text: str) -> None:
    print(f"featuresmith: {text}", file=sys.stderr, flush=True)


def version_of(root: Path) -> str | None:
    try:
        return json.loads((root / ".claude-plugin" / "plugin.json").read_text(encoding="utf-8")).get("version")
    except (OSError, ValueError, AttributeError):
        return None


def is_usable(root: Path) -> bool:
    return (root / "server" / "pyproject.toml").is_file() and (root / "templates").is_dir()


def cache_marketplace(root: Path) -> str | None:
    """The marketplace name when ``root`` is ``.../plugins/cache/<marketplace>/<plugin>/<version>``."""
    parts = root.parts
    if len(parts) >= 5 and parts[-5:-3] == ("plugins", "cache"):
        return parts[-3]
    return None


def installed_root(claude: str, project: Path, marketplace: str | None) -> Path | None:
    """The folder Claude Code loads the installed plugin from, or None if it cannot tell."""
    try:
        result = subprocess.run(
            [claude, "plugin", "list", "--json"], capture_output=True, text=True, timeout=30, cwd=project
        )
        entries = [e for e in json.loads(result.stdout) if str(e.get("id", "")).startswith("featuresmith@")]
    except (OSError, subprocess.SubprocessError, ValueError, AttributeError, TypeError):
        return None
    same = [e for e in entries if e.get("id") == f"featuresmith@{marketplace}"]
    entries = same or entries
    # an install for this project wins over the user-wide one; installs for other projects do not count
    mine = [e for e in entries if e.get("projectPath") and Path(e["projectPath"]).resolve() == project]
    for entry in mine or [e for e in entries if not e.get("projectPath")]:
        folder = entry.get("readFromFolder") or entry.get("installPath")
        if folder and is_usable(Path(folder)):
            return Path(folder)
    return None


def main(argv: list[str]) -> int:
    rendered, version, project, claude, uv = argv
    old, project_dir = Path(rendered), Path(project).resolve()
    present = is_usable(old)
    marketplace = cache_marketplace(old)
    if present and marketplace is None:
        new: Path | None = old  # a local checkout: never swap it for an installed copy
    else:
        new = installed_root(claude, project_dir, marketplace)
    if new is None:
        if present:
            return 0
        say(f"the plugin version this project was set up with is gone ({old}); {UPDATE_HINT}.")
        return 1
    new_version = version_of(new)
    if present and new == old and new_version == version:
        return 0

    command = [uv, "run", "--quiet", "--project", str(new / "server"), "featuresmith", "render"]
    command += ["--if-idle", "--project", str(project_dir), "--plugin-root", str(new)]
    result = subprocess.run(command, capture_output=True, text=True)
    if result.returncode == 0:
        if new_version == version:
            say(f"updated this project to the plugin now loaded from {new}.")
        else:
            say(f"updated this project from plugin {version} to {new_version}.")
        return 0
    if result.returncode == 3:
        say(
            f"plugin {new_version} is installed, but a spec or build session is running; "
            f"starting without updating (project is on {version})."
        )
        return 0
    reason = (result.stderr.strip() or result.stdout.strip() or "unknown error").splitlines()[-1]
    say(f"could not update this project to plugin {new_version}: {reason}")
    if present:
        return 0
    say(f"its old version is gone; {UPDATE_HINT}.")
    return 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
