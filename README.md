# Featuresmith

**One agent that takes a feature from idea to tested code.**

You tell it what you want. It asks what it needs to know, writes the spec, and runs its own team of
subagents to plan, build, review and test. You get a finished branch to look at.

The agent that writes the code never approves it. The agents never push on their own: you decide what
goes out.

Featuresmith is one program that adds this to any git repository, on top of Claude Code.

## How it works

You talk to one agent in a normal `claude` session. It is an orchestrator: it does not write specs or
product code itself. It hands the work to two kinds of background sessions, and each of those hands the
pieces to subagents:

- **Spec**: scouts the code, researches, gets advice on hard choices, writes the spec and has it reviewed.
- **Build**: plans, has the plan reviewed, investigates, implements and tests. Code review and an
  independent runtime check are done by subagents that did not write the code, when the flow or the risk of
  the change calls for them.

Each change runs in one of two flows. The agent picks one, tells you which and why in one line, and you can
always override it. A light change goes straight to build.

| Flow | For | What happens |
| --- | --- | --- |
| Light | Fully specified changes: the expected result is clear, there is no open design choice, and one reviewer can check it. A visible change counts when you have said exactly what you want. | One engineer subagent builds it and one reviewer checks it. No spec and no plan. A runtime check only if the reviewer asks. |
| Full | New features with open choices, and always security, permissions, data or migrations, and public contracts. | Spec, plan, plan review, build, code review, and a runtime check if the reviewer asks. |

```text
you <-> agent --intent--> spec --reviewed spec--> build --checked work--> branch for you to review
          ^                 |                       |
          +--- questions ---+-----------------------+
```

The agent answers routine questions from the background sessions and brings product, safety and data
decisions to you. Those sessions are headless `claude -p` runs that it starts. They never talk to you
directly and never push.

In the config and the folders, the agent you talk to is `lead`, and the two kinds of session are `spec`
and `build`.

## Install

You need [Claude Code](https://code.claude.com/docs/en/overview) and `git`, on Linux or macOS
(x86_64 or arm64; on Windows use WSL). `npx` is optional, for Playwright.

```bash
curl -fsSL https://raw.githubusercontent.com/abushadab/featuresmith/main/install.sh | sh
```

This puts one program in `~/.local/bin`, checked against its SHA-256 file, and a link to it called `feat`. If you
already have another `feat`, that one stays and you type `featuresmith`. It needs no `sudo`.

The checksum protects against a damaged download, not against a taken-over account: whoever can change
the release can change the checksum too. Release programs also carry a GitHub build attestation, which
says which repository and workflow run built the file. To check it, with the
[GitHub CLI](https://cli.github.com):

```bash
gh attestation verify ~/.local/bin/featuresmith --repo abushadab/featuresmith
```

## Start

In your project, a git repository:

```bash
feat
```

`feat` is the short name of `featuresmith`; both do the same.

The first time, it detects your settings, shows them and asks one question: use these? `edit` lets you
change the config first. Saying yes also marks the repository as a trusted folder in Claude Code's
settings, which the background sessions need. Then it starts the agent. Later runs go straight to the
agent.

**The background sessions run with permission prompts switched off:** deny rules and a ban on pushing
limit them, but this is no sandbox, so use Featuresmith only on code you trust.

"Set up" is remembered per machine. A cloned project that already has a config is shown to you first.
Settings that run a program, reach outside the project or could break out of a command (such as
`claude_executable`, `tools.serena_url` or a `repo_root` elsewhere) are listed, need a `y`, and are
asked again when they change. Ask for something, for example:

> Add a `--json` flag to the `status` command. It prints the same fields as the table.

Arguments after `--` go to `claude`, for example `feat -- --continue`. For scripts,
`feat setup --yes` accepts the detected settings without a terminal, but not the listed ones.
The agents commit with your git identity; if git has none, setup says how to set it.

## Commands

| Command | What it does |
| --- | --- |
| `feat` | Set up if needed, then start the agent |
| `feat setup [--yes]` | Set the project up, or set it up again from its config |
| `feat status [--project <dir>]` | Show what each background session is doing: running, waiting for an answer, stuck (with the reason), paused or done. It only reads, so run it in a second terminal |
| `feat render [--check]` | Render the agent files again, after you edit the config |
| `feat doctor` | Check tools, config, trust and rendered files |
| `feat trust` | Mark the project's git roots as trusted |
| `feat usage` | Show your Claude usage windows |
| `feat update` | Install the latest release over this program |
| `feat version [--licenses]` | Version, or the licences of the libraries inside |

The agents themselves run `serve`, `wait`, `watch-usage` and `hook`.

## Config

Settings live in `.featuresmith/config.yml`. Every key, with a comment, is in
[`templates/config.example.yml`](templates/config.example.yml). The main ones:

| Key | Meaning |
| --- | --- |
| `project_name`, `repo_root` | Name and code repository (relative to the project directory) |
| `project_instructions` | Files every role reads first, such as `AGENTS.md` and `CLAUDE.md` |
| `product_doc`, `runtime_guide`, `design_authority` | Optional docs. A design authority enables the design review lens |
| `stage` | `pre_production` (no backward-compatibility work) or `production` |
| `git.*` | Branch prefixes and the commit identity for agent commits |
| `commit_specs` | Whether specs and plans are committed by the agents |
| `tools.serena`, `tools.playwright` | Optional MCP tools |
| `mode` | `saver` (default, cost saving) or `deep` (high intelligence), see below |
| `models`, `efforts` | Per-role model and effort overrides on top of the mode |
| `lead.autonomy`, `lead.usage_threshold` | What the agent may decide alone, and the usage pause level |
| `lead.stall_minutes` | A background session with no activity this long wakes the agent (default 30, 0 is off) |

After editing the config, run `feat render`.

### Modes

| Role | `saver` (default) | `deep` |
| --- | --- | --- |
| lead, spec, build, planner, assignment-engineer, assignment-reviewer, spec-writer | Opus medium | Opus medium |
| plan_reviewer, implementation_reviewer, independent_final_validator, investigator, spec-reviewer, general_advisor, reconciliation_advisor | Opus medium | Opus high |
| implementation_engineer, researcher | Sonnet high | Sonnet high |
| scout | Sonnet medium | Sonnet medium |

`saver` never runs Opus at high effort; `deep` is the original setup that the workflow was proven with. Switch by setting `mode` and running `feat render`; running sessions keep their old setting until they are started again.

## Where files go

| Place | What |
| --- | --- |
| `~/.local/bin/featuresmith` | The program, with its templates inside |
| `<project>/.featuresmith/config.yml` | Your settings |
| `<project>/.featuresmith/.gitignore` | Written by Featuresmith |
| `<project>/.featuresmith/agents/{lead,spec,build}/` | Rendered prompts, settings and `.mcp.json`; one working folder per agent |
| `<project>/.featuresmith/state/` | Registry, handoff chat, intents, specflows (`specs/`), workitems (`plans/`), sessions |
| `~/.local/state/featuresmith/` (or in `$XDG_STATE_HOME`) | What you accepted for each project on this machine |
| `~/.claude.json` (or in `$CLAUDE_CONFIG_DIR`) | One trust entry per git root; the first change leaves `.claude.json.featuresmith-bak` |

## Committed and ignored

Commit `.featuresmith/config.yml` and `.featuresmith/.gitignore`. Also committed are specs
(`state/spec/specflows/*/specs/`) and plans (`state/build/workitems/*/plans/`). Featuresmith refuses to start in a repository that commits its agent
files, other state, or links under `.featuresmith/`. Everything else is ignored:
`agents/` is rendered per machine (it holds absolute paths), and the rest of `state/` is runtime data.

## Usage watcher

The agent can watch your 5-hour Claude usage window. When usage reaches `lead.usage_threshold` (default 75
percent), the lowest-priority running session is paused; the agent resumes it after the window resets. The
watcher reads your Claude Code login token to ask Anthropic for usage numbers. If no readable token exists
(for example a macOS keychain login), it reports `usage: unavailable` and stays off.

## Optional tools

- **Serena**: set `tools.serena: true` and `tools.serena_url` to add a Serena MCP server to the agents.
- **Playwright**: `tools.playwright: auto` turns browser testing on when `npx` is installed. Use `true` to
  force it or `false` to turn it off.

## Safety defaults

- Spec and build sessions run with permission prompts switched off (`bypassPermissions`). The deny rules
  below limit them; they are not a sandbox. Use Featuresmith on code you trust.
- The spec and build sessions never push, pull, fetch, open pull requests or change remotes. The rendered
  settings deny these, along with `gh`, force pushes, `git reset --hard`, `git clean` and `git stash`.
- Only the agent you talk to can reach a remote, and only when you ask. It asks before any push, pull
  request, or deletion of branches or data.
- The agents get only the MCP servers Featuresmith sets up. Servers in the repository's own `.mcp.json` are
  not started, and your own MCP servers and connectors are not there either.
- Because of the flags for this, Claude Code cannot switch its display (`/tui`) here. Do it once in a normal
  `claude` session.
- The repository's `.claude/settings.local.json` is not read, so "always allow" choices are not remembered.
- Agents, skills and commands in the repository's `.claude/` can be used by the agents. Those that carry a
  command of their own (hooks, or a command in the text) are listed at setup and asked again when they change.
- Featuresmith adds no hooks or MCP servers to your own Claude Code settings. Everything is rendered per project and can be
  inspected under `.featuresmith/agents/`.

## Updating

```bash
feat update
```

The next `featuresmith` in a project renders its agent files with the new version and says so in one line.
It leaves your config and work history alone, and does not render while a background session is running.

**Coming from the plugin (0.3 and older):** remove it in Claude Code with
`/plugin uninstall featuresmith@featuresmith`, install as above and run `featuresmith` in your project.
Config and state carry over.

## Uninstall

```bash
rm ~/.local/bin/featuresmith ~/.local/bin/feat   # leave out feat if it is not ours
rm -r ~/.local/state/featuresmith
```

In each project, remove `.featuresmith/`. That folder also holds your committed specs and plans, so keep
`state/` if you want them. The trust entry in `~/.claude.json` can stay; it only records that you trust
the folder.

## Known limitations

- The git deny rules are a guardrail against accidental remote or destructive commands, not a sandbox. They cover the common spellings (including `git -C`, global options and an absolute path to `git`), but a determined agent could still find another route.
- `featuresmith trust` rewrites `~/.claude.json`. If Claude Code writes that file at the same moment, the concurrent change can be lost. Trust is written once per project, so run `featuresmith setup` while no other Claude sessions are busy.

## Development

See [`CONTRIBUTING.md`](CONTRIBUTING.md) to build and test, and [`DESIGN.md`](DESIGN.md) for the contract,
the template syntax and the tools.

## License

MIT. See [LICENSE](LICENSE).
