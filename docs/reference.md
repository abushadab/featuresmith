# Featuresmith reference

Details that are not in the [README](../README.md). Users type `feat`; `featuresmith` is the same command.

## Names

In the config and the folders, the agent you talk to is `lead`. The two kinds of background session are `spec` and `build`.
The background sessions are headless `claude -p` runs that the lead agent starts. They never talk to you directly.

## Install details

- The installer supports Linux and macOS, on x86_64 and arm64. On Windows, use WSL.
- It puts `featuresmith` in `~/.local/bin` and adds a link called `feat`. It needs no `sudo`.
- If you already have another `feat`, that one stays and you type `featuresmith`.
- `npx` is optional. It is only needed for Playwright.

### Checking the download

The installer checks the program against its SHA-256 file.
This protects against a damaged download. It does not protect against a taken-over account: whoever can change the release can change the checksum too.

Release programs also carry a GitHub build attestation. It says which repository and workflow run built the file.
To check it, with the [GitHub CLI](https://cli.github.com):

```bash
gh attestation verify ~/.local/bin/featuresmith --repo abushadab/featuresmith
```

## First run and setup

- The first time, `feat` detects your settings, shows them and asks: use these? `edit` lets you change the config first.
- Saying yes marks the repository as a trusted folder in Claude Code's settings. The background sessions need this.
- "Set up" is remembered per machine. A cloned project that already has a config is shown to you first.
- Some settings run a program, reach outside the project or could break out of a command. Examples: `claude_executable`, `tools.serena_url`, a `repo_root` elsewhere. These are listed, need a `y`, and are asked again when they change.
- For scripts, `feat setup --yes` accepts the detected settings without a terminal. It does not accept the listed settings.
- Arguments after `--` go to `claude`. Example: `feat -- --continue`.
- The agents commit with your git identity. If git has none, setup says how to set it.

## Commands

| Command | What it does |
| --- | --- |
| `feat` | Set up if needed, then start the agent |
| `feat setup [--yes]` | Set the project up, or set it up again from its config |
| `feat status [--project <dir>]` | Show each background session: running, waiting for an answer, stuck (with the reason), paused or done. It only reads |
| `feat render [--check]` | Render the agent files again, after you edit the config |
| `feat doctor` | Check tools, config, trust and rendered files |
| `feat trust` | Mark the project's git roots as trusted |
| `feat usage` | Show your Claude usage windows |
| `feat update` | Install the latest release over this program |
| `feat version [--licenses]` | Version, or the licences of the libraries inside |

The agents themselves run `serve`, `wait`, `watch-usage` and `hook`. You do not need them.

## Config

Settings live in `.featuresmith/config.yml`. After you edit it, run `feat render`.
Every key, with a comment, is in [`templates/config.example.yml`](../templates/config.example.yml).

| Key | Meaning | Default |
| --- | --- | --- |
| `project_name` | Name shown in agent prompts. Required | |
| `repo_root` | The code repository, relative to the project directory | `.` |
| `project_instructions` | Files every role reads first, when they exist | `AGENTS.md`, `CLAUDE.md` |
| `product_doc` | Optional doc: product scope and rules | none |
| `runtime_guide` | Optional doc: how to run, test and seed the app locally | none |
| `design_authority` | Optional path or URL to a UI spec. Setting it turns on the design review lens | none |
| `reference_products` | Product names for behavior research only. Agents never copy their code, text or assets | none |
| `stage` | `pre_production` (no backward-compatibility work) or `production` | `pre_production` |
| `git.branch_prefix` | Prefix of the finished branch per piece of work | `build/` |
| `git.work_branch_prefix` | Prefix of temporary working branches | `work/` |
| `git.commit_name`, `git.commit_email` | Identity for agent commits. Set both, or leave both empty to use your git config | git config |
| `auto_trust` | `true` marks the git root as trusted in `~/.claude.json`. With `false`, you do that yourself in Claude Code's dialog | `true` |
| `permissions` | `auto`: Claude Code's auto mode checks what the background sessions do. `bypass`: no checks | `auto` |
| `commit_specs` | Whether the agents commit specs and plans | `true` |
| `tools.serena`, `tools.serena_url` | Add a Serena MCP server | off |
| `tools.playwright` | `auto`, `true` or `false`. `auto` is on when `npx` exists | `auto` |
| `mode` | `saver` or `deep`, see below | `saver` |
| `models`, `efforts` | Model and effort per role, on top of the mode | none |
| `lead.autonomy` | `technical`: the agent decides technical and process questions; product, safety and data questions go to you. `none`: every decision goes to you | `technical` |
| `lead.usage_threshold` | Percent of the 5-hour usage window at which the usage watcher pauses a session | `75` |
| `lead.stall_minutes` | A background session with no activity this long wakes the agent. `0` is off | `30` |
| `claude_projects_root` | Where Claude Code keeps transcripts | Claude Code's own folder |
| `context_window_tokens` | Context size used for subagents | detected |

Paths in `product_doc`, `runtime_guide`, `design_authority` and `project_instructions` are read against `repo_root`.

### Modes

A mode sets the model and effort for each role.

| Role | `saver` (default) | `deep` |
| --- | --- | --- |
| lead, spec, build, planner, assignment-engineer, assignment-reviewer, spec-writer | Opus medium | Opus medium |
| plan_reviewer, implementation_reviewer, independent_final_validator, investigator, spec-reviewer, general_advisor, reconciliation_advisor | Opus medium | Opus high |
| implementation_engineer, researcher | Sonnet high | Sonnet high |
| scout | Sonnet medium | Sonnet medium |

`saver` saves cost: it never runs Opus at high effort. `deep` is the original setup that the workflow was proven with.
To switch, set `mode` and run `feat render`. Running sessions keep their old setting until they are started again.

## Flows

| Flow | When | Steps |
| --- | --- | --- |
| Light | The change is fully specified: the expected result is clear, there is no open design choice, and one reviewer can check it. A visible change counts when you have said exactly what you want | One engineer subagent, then one reviewer. No spec and no plan. A runtime check only if the reviewer asks |
| Full | A new feature with open choices. Always for security, permissions, data or migrations, and public contracts | Spec, plan, plan review, build, code review, and a runtime check if the reviewer asks |

- The agent picks the flow and tells you why in one line. You can override it.
- If a light change turns out to need the full flow, the build session stops and the agent runs it as full.
- If you choose light although a full-flow condition applies, the build does not stop for it. The code review still happens.

## Where files go

| Place | What |
| --- | --- |
| `~/.local/bin/featuresmith` | The program, with its templates inside |
| `<project>/.featuresmith/config.yml` | Your settings |
| `<project>/.featuresmith/.gitignore` | Written by Featuresmith |
| `<project>/.featuresmith/agents/{lead,spec,build}/` | Rendered prompts, settings and `.mcp.json`. One working folder per agent |
| `<project>/.featuresmith/state/` | Registry, handoff chat, intents, specs, plans, sessions |
| `~/.local/state/featuresmith/` (or in `$XDG_STATE_HOME`) | What you accepted for each project on this machine |
| `~/.claude.json` (or in `$CLAUDE_CONFIG_DIR`) | One trust entry per git root. The first change leaves a backup, `.claude.json.featuresmith-bak` |

## Committed and ignored

Commit these:

- `.featuresmith/config.yml` and `.featuresmith/.gitignore`
- Specs, in `state/spec/specflows/*/specs/`
- Plans, in `state/build/workitems/*/plans/`

Everything else under `.featuresmith/` is ignored. `agents/` is rendered per machine and holds absolute paths. The rest of `state/` is runtime data.
Featuresmith refuses to start in a repository that commits its agent files, other state, or links under `.featuresmith/`.

## Usage watcher

The agent can watch your 5-hour Claude usage window.
When usage reaches `lead.usage_threshold` (default 75 percent), it pauses the lowest-priority running session. It resumes the session after the window resets.

The watcher reads your Claude Code login token to ask Anthropic for the usage numbers.
If no readable token exists, for example with a macOS keychain login, it reports `usage: unavailable` and stays off.

## Optional tools

- **Serena**: set `tools.serena: true` and `tools.serena_url`. This adds a Serena MCP server to the agents.
- **Playwright**: `tools.playwright: auto` turns browser testing on when `npx` is installed. `true` forces it, `false` turns it off.

## Safety in detail

- Spec and build sessions run in Claude Code's [auto mode](https://code.claude.com/docs/en/permission-modes). Nobody is there to click "allow", so a check by Claude Code decides: normal work runs, and what looks dangerous is refused. Deny rules apply on top. This is not a sandbox. Use Featuresmith only on code you trust.
- `permissions: bypass` switches these checks off. Use it only in a container or virtual machine. It is listed at setup and needs your yes.
- The spec and build sessions never push, pull, fetch, open pull requests or change remotes. The rendered settings deny these. They also deny `gh`, force pushes, `git reset --hard`, `git clean` and `git stash`.
- Only the agent you talk to can reach a remote, and only when you ask. It asks before any push, pull request, or deletion of branches or data.
- The agents get only the MCP servers that Featuresmith sets up. Servers in the repository's own `.mcp.json` are not started. Your own MCP servers and connectors are not there either.
- The repository's `.claude/settings.local.json` is not read, so "always allow" choices are not remembered.
- The agents can use agents, skills and commands in the repository's `.claude/`. Those that carry a command of their own (hooks, or a command in the text) are listed at setup and asked again when they change.
- Featuresmith adds no hooks or MCP servers to your own Claude Code settings. Everything is rendered per project. You can inspect it under `.featuresmith/agents/`.

## Updating

```bash
feat update
```

The next `feat` in a project renders its agent files with the new version and says so in one line.
It leaves your config and work history alone. It does not render while a background session is running.

**Coming from the plugin (0.3 and older):** remove it in Claude Code with `/plugin uninstall featuresmith@featuresmith`. Then install as in the README and run `feat` in your project. Config and state carry over.

## Uninstall

```bash
rm ~/.local/bin/featuresmith ~/.local/bin/feat   # leave out feat if it is not ours
rm -r ~/.local/state/featuresmith
```

In each project, remove `.featuresmith/`. That folder also holds your committed specs and plans, so keep `state/` if you want them.
The trust entry in `~/.claude.json` can stay. It only records that you trust the folder.

## Known limitations

- The git deny rules guard against accidental remote or destructive commands. They are not a sandbox. They cover the common spellings, including `git -C`, global options and an absolute path to `git`. A determined agent could still find another route.
- `feat trust` rewrites `~/.claude.json`. If Claude Code writes that file at the same moment, one of the changes can be lost. Trust is written once per project, so run `feat setup` while no other Claude sessions are busy.
- Because of the flags Featuresmith uses, Claude Code cannot switch its display (`/tui`) in a Featuresmith session. Do it once in a normal `claude` session.
