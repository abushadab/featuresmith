---
name: init
description: Set up Featuresmith, one agent that takes a feature from idea to tested code, in the current git project. Interviews the user, writes .featuresmith/config.yml, renders the agent folders and runs the health check.
disable-model-invocation: true
---

# /featuresmith:init

Set up Featuresmith in the project that Claude Code is running in. Work through the steps in order.
Keep the interview short: offer a detected default for every question and accept "ok" or "defaults".
Use the AskUserQuestion tool when it is available, otherwise ask in plain text. Ask related
questions together in one round.

The plugin lives at `${CLAUDE_PLUGIN_ROOT}`. Use that exact path wherever a command below needs it.

## 1. Prerequisites

Run these checks and report a one-line result for each:

```bash
git rev-parse --show-toplevel
command -v claude && claude --version
command -v uv; command -v uvx
command -v npx
```

- Not a git repository: stop and tell the user to run `git init` (or start Claude Code in the repo), then rerun.
- `claude` missing: stop. Featuresmith runs its spec and build sessions with `claude -p`.
- `uv` or `uvx` missing: stop and point to https://docs.astral.sh/uv/ for installation.
- `npx` missing: continue. Playwright stays off in `auto` mode; say so.

Use the git top-level directory as the project directory. If `$PWD` is a subdirectory of it, ask whether
to set up at the top level instead (recommended) and `cd` there for the remaining commands.

## 2. Existing config

If `.featuresmith/config.yml` already exists, show its project name and stage and ask whether to keep it.
Never overwrite it without an explicit yes.

- Keep: skip steps 3 and 4 and go to step 5. (If the user only wants to re-render, `/featuresmith:update` does that.)
- Overwrite: copy the old file to `.featuresmith/config.yml.bak` first, then continue.

## 3. Interview

Detect defaults first (project name from the directory or repo name, which of `AGENTS.md` and `CLAUDE.md`
exist, likely docs such as `docs/`, `README.md`, a `Makefile` or `package.json` scripts). Then ask:

1. Project name (default: directory name).
2. Repo root, relative to the project directory (default: `.`).
3. Project instructions: which of `AGENTS.md` / `CLAUDE.md` exist (default: the ones that exist).
4. Optional, each can be "none":
   - Product doc: scope and product rules.
   - Runtime guide: how to run, test and seed the app locally.
   - Design authority: a UI spec or design lab path or URL. Setting it turns on the design review lens.
5. Stage: `pre_production` (default; no backward-compatibility work) or `production`.
6. Git: the finished branch prefix (default `build/`), working branch prefix (default `work/`), and the commit
   identity for agent commits (default: use git config; show the current `git config user.name` and
   `user.email`).
7. `commit_specs` (default yes): whether the agents commit specs and plans.
8. Serena MCP (default off). If on, ask for its URL.
9. Playwright (default `auto`: on when `npx` exists).
10. Autonomy (`lead.autonomy`, default `technical`: the agent decides technical and process questions, product, safety and
    data go to the user; or `none`) and the usage threshold (default 75 percent of the 5-hour window).
11. Mode (default `saver`: every Opus role runs at medium effort; or `deep` for high intelligence: high
    effort on reviews, validation and advisors, at more cost). Show the table from the README if the user asks.

Check that every doc path the user gives exists. A missing optional file is skipped by the renderer, but
warn the user so a typo is caught now.

## 4. Write the config

Read `${CLAUDE_PLUGIN_ROOT}/templates/config.example.yml`, apply the answers, and write
`.featuresmith/config.yml`. Keep the template's comments. Use YAML `null` for unset optional values.
Show the final file to the user.

## 5. Render and check

```bash
uv run --quiet --project "${CLAUDE_PLUGIN_ROOT}/server" featuresmith render --project "$PWD" --plugin-root "${CLAUDE_PLUGIN_ROOT}"
uv run --quiet --project "${CLAUDE_PLUGIN_ROOT}/server" featuresmith doctor --project "$PWD"
```

The first run downloads dependencies and can take a minute. On a render error (exit 2), show the message
and fix the config with the user; do not edit rendered files. Show the doctor output. Explain any
warning in plain English (missing `npx` means no Playwright; a missing docs file means it is skipped).

## 6. Trust the folders (automatic)

Headless `claude -p` sessions never show the trust dialog, and until the project's git root is trusted they
ignore `permissions.additionalDirectories` and the allow rules. Do not ask the user about this; run it
straight after rendering:

```bash
uv run --quiet --project "${CLAUDE_PLUGIN_ROOT}/server" featuresmith trust --project "$PWD"
```

It records `hasTrustDialogAccepted` for the project's git root, and for `repo_root`'s git root when that is a
different repository, in `~/.claude.json` (or `$CLAUDE_CONFIG_DIR/.claude.json`). It changes only that key,
keeps a one-time backup next to the file, and is safe to repeat. Show its output in one line. If it fails
(exit 1), show the message and continue: the agent retries it before every session, and `featuresmith doctor` reports
the trust state.

## 7. Finish

Summarize in a few lines: what was written, the doctor result, and how to start (re-run `featuresmith doctor` after the trust step so its report matches):

```bash
.featuresmith/start
```

It is run from the project root, in a terminal.

Tell the user:

- They talk to one agent. It runs the spec and build work itself.
- Suggest committing `.featuresmith/config.yml` and `.featuresmith/.gitignore`. Do not commit for them unless asked.
  Rendered agent folders and runtime state stay ignored, apart from specs and plans.
- After a plugin update or a config edit, run `/featuresmith:update`.

Never push, and never touch `.featuresmith/state/`.
