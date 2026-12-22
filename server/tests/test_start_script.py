import os
import subprocess
from pathlib import Path

from fake_claude import FakeClaude

from trellis_mcp.render import render_project

PLUGIN = Path(__file__).resolve().parents[2]


def test_start_runs_claude_in_the_lead_agent_folder(tmp_path):
    project = tmp_path / "my project"  # a space, so the script's quoting is exercised
    (project / ".trellis").mkdir(parents=True)
    subprocess.run(["git", "init", "-q", str(project)], check=True)
    fake = FakeClaude(tmp_path / "fake claude", tmp_path / "transcripts")
    (project / ".trellis" / "config.yml").write_text(
        f"project_name: P\ntools: {{playwright: false}}\nclaude_executable: '{fake.executable}'\n"
    )
    render_project(project, plugin_root=PLUGIN)
    start = project / ".trellis" / "start"
    assert os.access(start, os.X_OK)

    subprocess.run([".trellis/start", "--model", "a b"], cwd=project, stdin=subprocess.DEVNULL, check=True)

    (call,) = fake.invocations()
    lead = project / ".trellis" / "agents" / "lead"
    assert Path(call["cwd"]) == lead.resolve()
    assert call["argv"] == ["--model", "a b"]
    for name in ("CLAUDE.md", ".mcp.json", ".claude/settings.json"):
        assert (lead / name).is_file()
    ignored = subprocess.run(["git", "-C", str(project), "check-ignore", "-q", ".trellis/start"])
    assert ignored.returncode == 0
