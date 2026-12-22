import os
import stat

from featuresmith_mcp.tools_path import resolve_executable


def test_finds_tool_in_fallback_dir_when_path_is_minimal(tmp_path, monkeypatch):
    home = tmp_path / "home"
    tool = home / ".local" / "bin" / "uv"
    tool.parent.mkdir(parents=True)
    tool.write_text("#!/bin/sh\n")
    tool.chmod(tool.stat().st_mode | stat.S_IXUSR)
    monkeypatch.setenv("HOME", str(home))
    monkeypatch.setenv("PATH", "/usr/bin:/bin")
    assert resolve_executable("uv") == str(tool)


def test_keeps_explicit_paths_and_unknown_names(monkeypatch):
    monkeypatch.setenv("PATH", "/usr/bin:/bin")
    assert resolve_executable("/opt/x/claude") == "/opt/x/claude"
    assert resolve_executable("no-such-tool-xyz") == "no-such-tool-xyz"
