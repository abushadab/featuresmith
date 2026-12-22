---
name: init
description: Set up Featuresmith, one agent that takes a feature from idea to tested code, in the current git project. Detects the settings, asks one question, writes .featuresmith/config.yml, renders the agent folders and runs the health check.
disable-model-invocation: true
---

# /featuresmith:init

Set up Featuresmith in the project that Claude Code is running in. Work through the steps in order.
Detect the settings instead of asking for them, and ask the user one question (step 3).
Use the AskUserQuestion tool when it is available, otherwise ask in plain text.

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
- `uv` or `uvx` missing: show the official install command for the user's system and offer to continue
  once it is installed. Do not run it unless the user asks you to.
  - macOS or Linux (including WSL): `curl -LsSf https://astral.sh/uv/install.sh | sh`
    (or `brew install uv` with Homebrew). Other ways: https://docs.astral.sh/uv/getting-started/installation/
  - Native Windows is not supported; use WSL.

  A new `uv` may not be on `PATH` yet; then use `~/.local/bin/uv` or ask the user to restart Claude Code.
- `npx` missing: continue. Playwright stays off in `auto` mode; say so.

Use the git top-level directory as the project directory. If `$PWD` is a subdirectory of it, ask whether
to set up at the top level instead (recommended) and `cd` there for the remaining commands.

## 2. Existing config

If `.featuresmith/config.yml` already exists, show its project name and stage and ask whether to keep it.
Never overwrite it without an explicit yes.

- Keep: skip steps 3 and 4 and go to step 5. (If the user only wants to re-render, `/featuresmith:update` does that.)
- Overwrite: copy the old file to `.featuresmith/config.yml.bak` first, then continue.

## 3. Detect, show, ask once

Detect every setting; do not ask for them one by one:

- `project_name`: the repository or directory name. `repo_root`: `.`.
- `project_instructions`: whichever of `AGENTS.md` and `CLAUDE.md` exist.
- `product_doc`, `runtime_guide`, `design_authority`: a file in the repo that clearly is one, else none.
- `stage`: `production` when the repo shows real use (release tags or a changelog of releases at 1.0 or
  later, production deploy config); `pre_production` when it shows the opposite (a new or 0.x project, a
  README that says it is not released). If neither is clear, this is the one thing to ask separately.
- Git identity: what `git config user.name` and `user.email` show.
- Everything else: the value in `${CLAUDE_PLUGIN_ROOT}/templates/config.example.yml`.

Show a short list of what you detected (name, repo root, instruction files, docs, stage, commit identity,
mode), then this line: "Everything else keeps its default; you can change any of it later in
`.featuresmith/config.yml` and run `/featuresmith:update`." Then explain the trust step in plain words:

> Setup will also mark this repository as a trusted folder in your Claude settings file
> (`~/.claude.json`), as if you had accepted Claude Code's trust dialog. Without that, the background
> sessions that write and build your feature get none of their permissions and cannot work.

Ask one question: **"Use these settings?"** The user can say yes, say what to change (including "do not
trust the folder": set `auto_trust: false`), or ask for the full interview. Only when `stage` could not be
detected, ask for it in the same round.

Full interview, only when the user asks for it: go through every key in `config.example.yml` with its
comment, a few at a time, offering the detected value or default.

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

## 6. Trust the folders

Do this only when the user said yes in step 3 (`auto_trust` is true). If you kept an existing config and
skipped step 3, show the trust explanation from step 3 now and ask first, unless the folder is already
trusted (the doctor output says so). On a "no", set `auto_trust: false` in the config, skip the command,
and say: background sessions are blocked until you run `claude` once in the project folder and accept the
trust dialog, or set `auto_trust: true`.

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
- After a config edit, run `/featuresmith:update`. After a plugin update, `.featuresmith/start` updates the
  project by itself.

Never push, and never touch `.featuresmith/state/`.
