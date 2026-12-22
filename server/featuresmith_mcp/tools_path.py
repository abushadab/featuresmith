"""Find helper executables even when PATH is minimal (apps launched from the Dock or a desktop)."""

from __future__ import annotations

import os
import shutil
from pathlib import Path

# Where the official installers put uv and Claude Code, checked when PATH does not have them.
_FALLBACK_DIRS = ("~/.local/bin", "~/.cargo/bin", "/opt/homebrew/bin", "/usr/local/bin")


def resolve_executable(name: str) -> str:
    """An absolute path for ``name`` when one can be found, else ``name`` unchanged."""
    if os.sep in name:
        return name
    found = shutil.which(name)
    if found:
        return found
    for folder in _FALLBACK_DIRS:
        candidate = Path(folder).expanduser() / name
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return str(candidate)
    return name
