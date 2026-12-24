# Where the program differs from the Python version on purpose

The golden files were recorded from the Python version. `tests/golden.rs` compares byte for byte
after replacing times, random IDs, process numbers and absolute paths. Everything else that differs is
listed here. "Recorder" means the replacement was made while recording (`record.py`, removed with the
Python code), so the golden file already holds the new text.

## Because there is one program

| Where | Python | Now | Handled by |
| --- | --- | --- | --- |
| `.mcp.json`, the hook command in `settings.json`, commands in the lead prompt | `uv run --quiet --project <plugin>/server featuresmith` | the path of `featuresmith` | recorder, test |
| `.featuresmith/start`, `start.py` | rendered | gone; `featuresmith` does it. A render removes old ones | recorder |
| `render` and `render --check` output | counts include the two start scripts; lead prompt is 10 words longer | two files and ten words less | recorder |
| `.featuresmith/agents/version.json` | none | the version and program that rendered; not counted as an output | test leaves it out |
| Messages that named `/featuresmith:init` | three of them | name `featuresmith setup` | recorder |
| `doctor` | lines `python`, `uv`, `uvx` | a line `featuresmith` | test drops those lines and the problem count |
| `--plugin-root` | an option | gone | not recorded |
| `templates/config.example.yml`, first line | `/featuresmith:init does this for you` | `featuresmith setup does this for you` | - |

## New behaviour

- `featuresmith` without a command sets the project up, renders again after an update and starts the
  lead agent. `setup` and `update` are new commands.
- `wait` exits with 4 and a `STALLED` line when a running session shows no activity for
  `lead.stall_minutes` (new key, default 30, 0 is off). The lead prompt says what to do then, and the
  example config shows the key. The goldens were recorded with the new prompt text.
- `doctor` also finds `claude` where the official installer puts it (`~/.local/bin` and the other
  folders sessions already looked in), so it does not fail setup when PATH is short.
- If rendering after an update fails, the old agent files are kept as long as the program they call
  exists. A config that cannot be read stops the start.

- The lead speaks as one agent, Featuresmith. The render goldens were changed.
- `install.sh` adds `feat`, a link with a short name.

## Safety

- "Set up" is per machine: the accepted settings are recorded under `~/.local/state/featuresmith`. A
  config that runs a program, reaches outside the project or could break out of a command is listed and
  not accepted by `--yes`. A project set up with 0.3 is asked once.
- Committed agent files, state (other than specs and plans) and links under `.featuresmith/` are refused,
  and render does not write through a link.
- Only the `featuresmith` server (and `serena` when it is on) is enabled in advance, where the settings had
  `enableAllProjectMcpServers`, and the lead and the sessions get `--strict-mcp-config`. A `.mcp.json` of the
  repository started its programs before. The render goldens and the lead transcript were changed.
- They also get `--setting-sources user,project`, which leaves out the repository's
  `.claude/settings.local.json`; its hooks ran before. Committed agents, skills and commands that carry a
  command are listed at setup.
- Spec and build sessions run in auto mode instead of `bypassPermissions` (new key `permissions`).
- Playwright is in the `.mcp.json` of spec and build, and the subagents name it. Strict mode ignores servers
  defined in frontmatter. They share one browser, so the browser guide says to close it before and after use.
- `usage` and `watch-usage` read `five_hour: null` as 0 percent; it was an error.
- With `auto_trust: false`, `featuresmith` does not start the lead in an untrusted folder.
- The hook command quotes the project folder for the shell. Ordinary paths look as before; the
  `odd-names` golden file was changed.
- setup leaves `git.commit_name` and `commit_email` null. setup and `doctor` warn when git has no identity
  (the golden test drops that line).
- `wait` starts the stall period anew after the machine slept.
- A session that cannot be recorded is stopped.
- Lone surrogates in JSON are accepted; `.claude.json` gets them back unchanged, and its numbers too.

## From the libraries

- MCP `initialize`: `serverInfo.version` and `capabilities` differ, and tools carry no `_meta`.
- Validation errors have no `For further information visit https://errors.pydantic.dev/...` line.
- The wording of command line usage errors (the exit code is still 2).
- The reason after `usage endpoint unreachable:`.
- The reason for hook input that starts like JSON but is not. Input that does not start like JSON
  gives the same message as before.
