# Featuresmith

**One agent that takes a feature from idea to tested code.**

You tell it what you want. It asks what it needs to know, writes the spec, and runs its own team of
subagents to plan, build, review and test. You get a finished branch to look at.

The agent that writes the code never approves it. The agents never push on their own: you decide what
goes out.

Featuresmith is a Claude Code plugin that adds this to any git repository.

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
you <-> agent --intent--> spec --reviewed spec--> build --validated work--> branch for you to review
          ^                 |                       |
          +--- questions ---+-----------------------+
```

The agent answers routine questions from the background sessions and brings product, safety and data
decisions to you. Those sessions are headless `claude -p` runs that it starts. They never talk to you
directly and never push.

In the config and the folders, the agent you talk to is `lead`, and the two kinds of session are `spec`
and `build`.

## Install

You need [Claude Code](https://code.claude.com/docs/en/overview), `git`, and
[`uv`](https://docs.astral.sh/uv/getting-started/installation/), on Linux or macOS (Windows: use WSL).
`npx` is optional, for Playwright.

1. Inside Claude Code, add the plugin:

   ```text
   /plugin marketplace add abushadab/featuresmith
   /plugin install featuresmith@featuresmith
   ```

2. Start Claude Code in your project (a git repository) and set it up:

   ```text
   /featuresmith:init
   ```

   It detects your settings, shows them, and asks you to confirm them once. That includes marking the
   repository as a trusted folder, which the background sessions need. Run `/reload-plugins` first if the
   command is not found.

3. In a terminal, in the project root, start the agent:

   ```bash
   .featuresmith/start
   ```

4. Ask for something, for example:

   > Add a `--json` flag to the `status` command. It prints the same fields as the table.

After a plugin update, `.featuresmith/start` updates the project's agent files by itself. It leaves your
config and work history alone, and does not update while a background session is running.

## Daily use

`.featuresmith/start` starts `claude` in the agent's folder, where its
settings and `.mcp.json` are; extra arguments go to `claude`. Unless you say no, `/featuresmith:init` marks the project's git root as a trusted workspace
(`featuresmith trust`) so the headless sessions the agent starts keep the rendered permissions; there is no dialog to accept. With `auto_trust: false` in the config, nothing touches `~/.claude.json` and you accept Claude Code's trust dialog yourself.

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

After editing the config, run `/featuresmith:update`.

### Modes

| Role | `saver` (default) | `deep` |
| --- | --- | --- |
| lead, spec, build, planner, assignment-engineer, assignment-reviewer, spec-writer | Opus medium | Opus medium |
| plan_reviewer, implementation_reviewer, independent_final_validator, investigator, spec-reviewer, general_advisor, reconciliation_advisor | Opus medium | Opus high |
| implementation_engineer, researcher | Sonnet high | Sonnet high |
| scout | Sonnet medium | Sonnet medium |

`saver` never runs Opus at high effort; `deep` is the original setup that the workflow was proven with. Switch by setting `mode` and running `/featuresmith:update`; running sessions keep their old setting until they are started again.

## Folder layout

```text
<project>/.featuresmith/
  config.yml                  your settings
  .gitignore                  written by Featuresmith
  start                       starts the agent (rendered)
  agents/{lead,spec,build}/   rendered prompts, settings and .mcp.json; one working folder per agent
  state/                      registry, handoff chat, intents, specflows (specs/), workitems (plans/)
```

## Committed and ignored

Commit `.featuresmith/config.yml` and `.featuresmith/.gitignore`. Also committed are specs
(`state/spec/specflows/*/specs/`) and plans (`state/build/workitems/*/plans/`). Everything else is ignored:
`agents/` and `start` are rendered per machine (they hold absolute paths), and the rest of `state/` is runtime data.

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

- The spec and build sessions never push, pull, fetch, open pull requests or change remotes. The rendered
  settings deny these, along with `gh`, force pushes, `git reset --hard`, `git clean` and `git stash`.
- Only the agent you talk to can reach a remote, and only when you ask. It asks before any push, pull
  request, or deletion of branches or data.
- Featuresmith writes no plugin-level hooks or MCP servers. Everything is rendered per project and can be
  inspected under `.featuresmith/agents/`.

## Updating

```text
/plugin marketplace update featuresmith
/plugin update featuresmith@featuresmith
```

The next `.featuresmith/start` re-renders the project with the new version and says so in one line. Run
`/featuresmith:update` after you edit the config; it re-renders and runs the health check. Neither touches
`state/`.

## Known limitations

- The git deny rules are a guardrail against accidental remote or destructive commands, not a sandbox. They cover the common spellings (including `git -C`, global options and an absolute path to `git`), but a determined agent could still find another route.
- `featuresmith trust` rewrites `~/.claude.json`. If Claude Code writes that file at the same moment, the concurrent change can be lost. Trust is written once per project, so run `/featuresmith:init` while no other Claude sessions are busy.

## Development

```bash
cd server && uv run --extra test pytest -q                                  # tests
uv run --quiet --project ./server featuresmith render --project <dir> --plugin-root "$PWD" --check   # is the render current?
uv run --quiet --project ./server featuresmith doctor --project <dir>
claude plugin validate .
```

See [`DESIGN.md`](DESIGN.md) for the contract and [`server/README.md`](server/README.md) for the
template syntax and tools.

## License

MIT. See [LICENSE](LICENSE).
