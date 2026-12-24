# Featuresmith design contract

Featuresmith (formerly called Trellis) is a project-agnostic program on top of Claude Code, written in Rust. It is presented as one agent: the user talks to the lead agent, which orchestrates the rest. Inside, it installs three agents into any repository:

- **The lead agent**: the front agent. The user talks to the lead agent in an interactive `claude` session. The lead agent clarifies intent, launches and resumes the spec agent and the build agent as headless `claude -p` sessions, answers their routine questions, brings product, safety and data decisions to the user, and runs the usage watcher.
- **The spec agent**: the specification orchestrator. Scouting, research, advisors, assignment engineer and reviewer, spec writer and reviewer. Produces build-ready single specs.
- **The build agent**: the execution orchestrator. Planner, plan reviewer, investigator, implementation engineer, implementation reviewer, independent final validator.

The workflow was proven on a real project. **Trim project facts, never roles, gates or format rules.** This document is the contract for anyone changing Featuresmith.

No project-specific names, personal paths, hostnames, ports or time zones belong in this repo; `tests/render.rs` guards this.

## 1. Repository layout

```text
src/                 the program; templates/ is compiled into it (build.rs)
templates/
  config.example.yml  modes.yml
  agents/{lead,spec,build}/   manifest.yml, prompt-src/, guidance/
  shared/             guides several agents get
  settings/           settings.json template per agent
tests/                tests; golden/ holds what version 0.3 (Python) did, compared byte for byte
docs/reference.md     all settings, commands, files and limits; the README stays short
docs/featuresmith.png  the picture in the README
examples/notices.rs   writes THIRD-PARTY-NOTICES.md
install.sh            installs the latest release
.github/workflows/    builds the four release programs on a version tag
```

`featuresmith` has these commands. Exit codes: 0 done, 1 failed or (with `render --check`) stale, 2 usage
or config error.

- `featuresmith [--yes] [-- <claude args>]`: in the project found from the current folder: set up unless this machine accepted the config, the lead is rendered and the roots are trusted; refuse committed agent files, state and links; with `auto_trust: false` stop while untrusted; render again if the program is newer than the rendered files (or the program they call is gone), unless a session runs; then replace itself with `claude --mcp-config <agents/lead/.mcp.json> --strict-mcp-config --setting-sources user,project` in `agents/lead`.
- `setup [--yes] [--project <dir>]`: detect the settings, show them, explain the trust change, ask once, ask for `stage` only when it cannot be detected, then render, trust and run the doctor. Without a terminal it needs `--yes`. Values that run a program, reach outside the project or could break out of a command (`src/guard.rs`) are listed, default the answer to no and are not accepted by `--yes`; the accepted list is kept in `$XDG_STATE_HOME/featuresmith/projects/` (else `~/.local/state`). It leaves `git.commit_name` and `commit_email` null.
- `serve --agent <agent> --project <dir>`: stdio MCP server for that agent's toolset (handoff and registry tools included in each).
- `render --project <dir> [--check] [--agent <a>] [--templates <dir>] [--if-idle]`: renders into `<dir>/.featuresmith/agents/`. `--if-idle` writes nothing and exits 3 while a session runs.
- `hook register-subagent --agent <agent> --project <dir>`: PostToolUse hook (stdin JSON); exit 2 when registration fails.
- `status [--project <dir>]`: one line per spec and build session, for a person; read-only (section 10). Without `--project`, the project is found from the current folder.
- `doctor`, `trust`, `wait`, `usage`, `watch-usage` (section 10), `update`, `version [--licenses]`.

`render` writes the absolute path of the program into `.mcp.json`, the settings hook command and the lead prompt; rendered files are per machine and gitignored.

`update` and `install.sh` take `featuresmith-<arch>-<system>` and its `.sha256` from the latest GitHub release (or from the folder in `FEATURESMITH_INSTALL_FROM`), check it, and put it in place by rename. `install.sh` also links `feat` to it, unless a `feat` exists. Messages of the program say `featuresmith`, which always works.

## 2. Target project layout

```text
<project>/.featuresmith/
  config.yml                        # committed
  .gitignore                        # written by render (see below)
  agents/version.json                # which version and program rendered
  agents/{lead,spec,build}/          # rendered; gitignored; cwd for each agent session
    CLAUDE.md
    .claude/settings.json
    .claude/agents/<role>.md
    .mcp.json
    guidance/...
  state/                            # MCP runtime state; gitignored except specs and plans
    registry.sqlite3
    handoffs/chat.md
    lead/intents/<intent-id>/...
    lead/sessions/                 # launcher records (phase B)
    spec/specflows/<specflow-id>/...   # specs/ committed
    build/workitems/<workitem-id>/...    # plans/ committed
```

`.featuresmith/.gitignore` ignores `agents/` and `state/` except `state/spec/specflows/*/specs/**` and `state/build/workitems/*/plans/**`, plus `**/settings.local.json`.

Every path the MCP server returns, and every path an agent writes into a chat, brief or packet, is **absolute**. Agent-root-relative paths are gone.

## 3. Config (`.featuresmith/config.yml`)

```yaml
project_name: Example             # required
repo_root: .                      # relative to project dir; the code repo
project_instructions: [AGENTS.md, CLAUDE.md]   # every role reads the ones that exist
product_doc: null                 # optional path: product scope and rules
runtime_guide: null               # optional path: how to run, test, seed the app locally
design_authority: null            # optional path/URL: UI spec or design lab (enables design rules + design_conformance lens)
reference_products: []            # optional names; behavior research only, never copy code/text/assets
stage: pre_production             # pre_production | production (pre_production: no backward-compat work)
git:
  branch_prefix: build/             # the build agent's integration branch per workitem
  work_branch_prefix: work/       # engineer working branch
  commit_name: null               # null = use git config
  commit_email: null
permissions: auto                 # auto | bypass; how spec and build sessions are checked
commit_specs: true                # the spec writer commits specs; the planner commits plans
tools:
  serena: false                   # true = Serena MCP at serena_url
  serena_url: null
  playwright: auto                # auto | true | false; auto = enable if npx exists
mode: saver                       # saver (default) | deep; tables in templates/modes.yml
models: {}                        # optional per-role overrides, e.g. {implementation_engineer: sonnet}
efforts: {}                       # optional per-role effort overrides
lead:
  autonomy: technical             # technical (the lead agent decides technical/process; product/safety/data go to user) | none (everything to user)
  usage_threshold: 75             # percent of the 5-hour window; pause lowest-priority session
  stall_minutes: 30               # a session with no activity this long ends `wait`; 0 = off
claude_projects_root: null        # where Claude Code keeps transcripts; null = $CLAUDE_CONFIG_DIR/projects or ~/.claude/projects
context_window_tokens: null       # null = per subagent: 1000000 if its model id says [1m] or its usage already passed 200000, else 200000
claude_executable: null           # null = `claude` on PATH; the lead agent's session launcher runs this (tests point it at a fake)
```

Relative paths in `product_doc`, `runtime_guide`, `design_authority` and `project_instructions` are read against `repo_root`; `repo_root` is read against the project directory. A URL in `design_authority` is kept as written. Unknown top-level keys are reported by `featuresmith doctor` and otherwise ignored.

## 4. Template syntax (renderer)

Numbered parts `NN-*.md` concatenate, `{{shared:name}}` expands `_shared/name.md`, `frontmatter*.yml` gives subagent frontmatter, and the manifest's `required_shared` is checked. Also:

- `{{config:key}}` / `{{config:git.branch_prefix}}`: value from config (paths rendered absolute). Unknown key = render error.
- `{{path:name}}`: computed absolute paths: `project_dir`, `repo_root`, `featuresmith_dir`, `state_dir`, `agent_root:<agent>`, `specflows_root`, `workitems_root`, `intents_root`, `handoff_chat`, `guidance:<agent>`, plus `featuresmith_cmd` (the path of the program, quoted for a shell, for hook commands and the commands the lead agent runs).
- `{{if:flag}} ... {{/if}}` (may span lines or sit inline in one line, nesting allowed, `{{else}}` allowed, `{{if:!flag}}` negates; a tag alone on its line removes the whole line, and runs of blank lines in rendered Markdown collapse to one outside code fences). Flags: `serena`, `playwright`, `product_doc`, `runtime_guide`, `design_authority`, `reference_products`, `pre_production`, `commit_specs`, `git_identity` (true only when both `git.commit_name` and `git.commit_email` are set). A document flag is true only when the document is configured and exists.
- Frontmatter may use flags too (e.g. `mcpServers` names Playwright only `{{if:playwright}}`; the server itself is in `.mcp.json`, as strict mode ignores servers defined in frontmatter).
- Pointer sections ("Read X completely before ...") are emitted from config: `project_instructions` (all roles), `runtime_guide` (the build agent, engineer, reviewer, validator, investigator), `product_doc` (orchestrators and spec roles). Missing optional files are skipped, not errors.

Subagents keep `omitClaudeMd: true`; the project-instructions pointer replaces it.

Order of evaluation for a prompt: conditionals, `{{shared:}}` expansion (required-part check), conditionals
again (inside shared parts), `{{config:}}`/`{{path:}}`, then the pointer sections. Anything that still looks
like `{{...}}` afterwards is an error.

### `templates/agents/<agent>/manifest.yml`

Every agent template directory needs one. Unknown keys are errors.

```yaml
agent: build                      # must equal the directory name
main: build                       # parts directory under prompt-src/ rendered to CLAUDE.md (default: agent)
guidance_dir: guidance          # directory under the agent template copied to .featuresmith/agents/<agent>/guidance/
style_doc: prompt-src/STYLE.md  # for editors only; never rendered

roles:                          # one entry per subagent, rendered to .claude/agents/<name>.md
  - name: planner               # the subagent name; must equal `name:` in the frontmatter file
    parts: planner              # parts directory under prompt-src/ (several roles may share one)
    frontmatter: planner/frontmatter.yml   # relative to prompt-src/

required_shared:                # parts directory -> shared parts it must include through {{shared:name}}
  planner: [writing, lookups]   # counted on the text before conditionals, so both branches of an
                                # {{if}}/{{else}} pair may be listed; only one may survive rendering

pointers:                       # pointer type -> prompts (main agent name or role names) that get the section
  project_instructions: [build, planner]   # "Read <files> completely ..." for the files that exist
  runtime_guide: [build]                   # only when runtime_guide is set and exists
  product_doc: [planner]                 # only when product_doc is set and exists
                                         # a missing type means no prompt gets it; `all` means every prompt

shared_guidance:                # templates/shared guides copied into the rendered guidance directory
  - source: ../../shared/dev-test-guide.md   # relative to this manifest's directory
    dest: testing/dev-test-guide.md          # relative to .featuresmith/agents/<agent>/guidance/
    flag: playwright                         # optional: skipped when the flag is off (`!flag` negates)

conditional_guidance:           # guidance files rendered only when the flag is on
  - path: guidance/spec-reviewer/design-conformance-lens.md   # relative to this manifest's directory
    flag: design_authority

settings: ../../settings/build.json   # settings template (default: templates/settings/<agent>.json)
```

Outputs under `<project>/.featuresmith/agents/<agent>/`: `CLAUDE.md`, `.claude/agents/<name>.md`,
`.claude/settings.json` (from `settings`, with `permissions.additionalDirectories` set to the project
directory and `repo_root` when different), `.mcp.json` (the `featuresmith` server with `--agent`, and Serena when
`tools.serena` is on), `guidance/**` and `roles.json`. `roles.json` holds the manifest roles the hook does
not already know, so the hook registers them under their normalized slug. Role slugs are lowercase with
underscores: `spec-writer` and `spec_writer` are the same role. `render` also writes `.featuresmith/.gitignore`.
Files it no longer produces under `.claude/agents/` and `guidance/` are deleted; `settings.local.json` is never touched.

## 5. Names and renames

The three agents have plain role names: the **lead agent**, the **spec agent** and the **build agent**. Prompts call each one "it". There is no compatibility layer and no migration for the old names.

| Old | New |
| --- | --- |
| Sunny (agent key `sunny`) | lead agent (`lead`) |
| Iris, earlier Theo (`iris`) | spec agent (`spec`) |
| Ben (`ben`) | build agent (`build`) |
| `agents/<old>`, `prompt-src/<old>`, `guidance/<old>`, `settings/<old>.json`, `state/<old>/` | the same paths with `lead`, `spec`, `build` |
| config `sunny.autonomy`, `sunny.usage_threshold`; role keys in `models`, `efforts`, `modes.yml` | `lead.autonomy`, `lead.usage_threshold`; `lead`, `spec`, `build` |
| default `git.branch_prefix` `ben/` | `build/` |
| `create_sunny_intent`, `handoff_sunny_to_iris`, `{append,count,read}_sunny_chat(s)` | `create_lead_intent`, `handoff_lead_to_spec`, `{append,count,read}_lead_chat(s)` |
| `create_ben_workitem`, `create_ben_{planner,implementation_engineer,investigator}_assignment` | `create_build_workitem`, `create_build_{planner,implementation_engineer,investigator}_assignment` |
| `handoff_ben_to_iris`, `{append,count,read}_ben_chat(s)` | `handoff_build_to_spec`, `{append,count,read}_build_chat(s)` |
| `handoff_to_ben` | `handoff_to_build` |
| `create_iris_specflow`, `create_iris_*_assignment`, `get_iris_*_assignment` | `create_specflow`, `create_*_assignment`, `get_*_assignment` |
| `handoff_iris_to_ben`, `count_iris_chats`, `read_iris_chats`, `append_iris_chat`, `read_iris_assignment_log`, `append_iris_assignment_log` | `handoff_spec_to_build`, `count_spec_chats`, `read_spec_chats`, `append_spec_chat`, `read_spec_assignment_log`, `append_spec_assignment_log` |
| status `approved_for_iris`, `ready_for_ben` | `approved_for_spec`, `ready_for_build` |
| chat and handoff authors `Sunny`, `Iris`, `Ben` | `Lead`, `Spec`, `Build` |
| label `Sunny-selected under delegated user authority` | `Lead-selected under delegated user authority` |
| MCP server `aw`, `mcp__aw__*` | `featuresmith`, `mcp__featuresmith__*` |
| lens `mvp_oss_proportionality` | `proportionality` |
| lens `mvp_scope_overengineering` | `overengineering` |
| lens `design_conformance` | unchanged, only valid when `design_authority` is set |
| `/mcp/<agent>` HTTP endpoints | `featuresmith serve --agent <agent>` (stdio) |

`specflow`, `workitem`, `intent`, the `AC-n` tables, single/master spec headings, plan rules, `## Completion Claim Map` (six columns, full 40-char SHA, verdict `met|preserved|deferred`), and every other validator format stay exactly as they are.

Subagent names stay bare (`planner`, `spec-writer`, ...) because they are rendered into each agent's `.claude/agents/`, not shipped as plugin agents.

## 6. Dropped for v1

Parallel lanes and integrator, Ada and `agent_loop*` (mine its routing rules for the lead agent first), the Command Code / external implementation engineer (`implementation_engineer*.py` backends, `engineer_backends/`, `commandcode/`, the six `start/wait/answer/check_context/continue/stop_implementation_engineer` tools, the `implementation-engineer` toolset), the `/engineers` web view, systemd/start scripts, the Azure/test-VM rules, design-lab specifics beyond the generic `design_authority` rules. **Keep** `create_build_implementation_engineer_assignment` (native subagent uses it) and the lead agent's `claude -p` runner. Fold the generic "Proof budget" rule from the lanes guide into planning rules.

## 7. Headless contract (the spec agent and the build agent)

The spec agent and the build agent run as `claude -p` sessions started by the lead agent (`CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS=0`, stdin `/dev/null`, `--output-format stream-json`, resumed with `--resume <session-id>`). They never use AskUserQuestion. Every place a prompt says "ask the user/owner" becomes: stop and put the question in the final message. Every final message ends with:

```text
## Turn Status
Status: done | needs_decision | blocked | handed_off | in_progress
Summary: <one or two sentences>
Artifacts: <absolute paths, one per line, or none>

## Decision needed            (only when Status is needs_decision)
Q1: <question in plain English>
Options: A) ... B) ...
Recommendation: <option + one-line reason>
Kind: technical | product | safety | data
```

The spec agent and the build agent never push, pull, fetch, open PRs or change remotes; rendered settings deny these. The lead agent, the interactive session, asks the user before any remote action.

## 8. Settings defaults (rendered `.claude/settings.json`)

Defaults: `subagentPromptCacheTtl: "1h"`, `disableBundledSkills: true`, the irrelevant-tool deny list, built-in `Agent(...)` denies for the spec and build agents (Explore, Plan, general-purpose, claude-code-guide, statusline-setup, claude), git denies (stash, reset --hard, clean, force push, remote add/set-url/remove/rename/set-head), `attribution: {commit: "", pr: ""}`, `enabledMcpjsonServers` with `featuresmith` (and `serena` when on; never `enableAllProjectMcpServers`, because Claude Code also reads the `.mcp.json` of the folders above), the PostToolUse `Agent` hook → `featuresmith hook register-subagent`. The spec and build agents additionally deny `git push/pull/fetch` and `gh`. `additionalDirectories`: project dir (and repo_root if different). Skill overrides stay as a mechanism, empty by default.

## 9. Work rules for builders

- Write only inside your assigned directories. Read sources freely.
- Commit locally with the repo's configured identity, one commit per coherent step, message describing the change. No push, no remotes.
- Do not add a `Co-Authored-By` or `Signed-off-by` trailer.
- Keep prompts in the existing plain-English style (`STYLE.md` from the source; copy it into templates).

## 10. The lead agent: sessions and usage watcher (phase B)

The lead agent is the interactive session, started with `featuresmith` from the project (it runs `claude` in `.featuresmith/agents/lead`, passing arguments after `--` on). It drives the spec agent and the build agent through these `featuresmith` MCP tools (the lead agent toolset only):

Work runs in a `light` or a `full` flow. `templates/shared/flows.md` is the one definition; it is rendered into the lead and build guidance folders, and the lead states `Flow:` in every brief.

| Tool | Does |
| --- | --- |
| `start_session(agent, prompt, label, priority=50)` | `agent` is `spec` or `build`. Starts `claude -p <prompt> --session-id <uuid> --strict-mcp-config --mcp-config <agent root>/.mcp.json --setting-sources user,project --output-format stream-json --verbose --permission-mode auto` (`bypassPermissions` with `permissions: bypass`) in the background from `{{path:agent_root:<agent>}}`, with `CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS=0` and stdin `/dev/null`. Records `state/lead/sessions/<session_id>.json` (agent, label, priority, pid, status, log path, created). Returns `session_id`. Higher priority = more important. |
| `resume_session(session_id, message)` | `claude -p --resume <session_id> <message>`, same flags. Refuses if the session is still running. |
| `list_sessions()` | Every session: agent, label, priority, status (`running`, `idle`, `paused`, `failed`), pid, last `Turn Status`. |
| `read_session_result(session_id)` | The final result text of the latest turn plus the parsed `## Turn Status` and `## Decision needed` blocks. |
| `set_session_priority(session_id, priority)` | Changes the priority. |
| `pause_session(session_id)` | SIGINT to that exact PID (never a name pattern), status `paused`. Resuming later uses `resume_session`. |

`featuresmith status` is for the user, in a second terminal. It prints a line per session with its state, agent, how long ago it last showed activity (the same signs of life as `wait`) and label:

| State | When |
| --- | --- |
| `running` | the recorded process is alive and has not been quiet for `lead.stall_minutes` |
| `waiting for an answer` | the turn ended with `needs_decision` |
| `stuck (<reason>)` | alive but quiet for `lead.stall_minutes` or longer (0 turns this off; measured from the last activity, as `status` has not been watching); or the turn failed, or ended `blocked`, `in_progress` or without a readable Turn Status |
| `paused` | the record says so; the resume time is shown when the record has one |
| `done` | the turn ended with `done` or `handed_off` |

Sessions that are not done come first, then at most 5 done ones, each group newest activity first, and a last line counts the done ones left out. It exits 0 whatever the states are, and 2 for a missing project or a config error. It changes nothing: no lock, no file, no rewritten record (a turn that ended is judged in memory), no signal. Text from records and agents is kept to one short line without control or text direction characters.

CLI helpers that the lead agent runs through Bash in the background, so the harness wakes the lead agent when they exit:

- `featuresmith wait --project <dir> [--session <id> ...]`: exits when any named (or any running) session finishes its turn. Prints session id and its `Status:` line. It also exits (code 4, `<id> STALLED no activity for N minutes, log: <path>`) when a running session's log and transcripts, subagents included, have not changed for `lead.stall_minutes`; it stops and restarts nothing. The lead agent looks at the log, waits again if a long command explains it, otherwise pauses and resumes the session, and after the second time tells the user.
- `featuresmith usage --project <dir>`: prints the 5-hour and 7-day utilization and reset times. It reads the Claude Code OAuth token from `~/.claude/.credentials.json` (honours `CLAUDE_CONFIG_DIR`) and calls `GET https://api.anthropic.com/api/oauth/usage` with header `anthropic-beta: oauth-2025-04-20`. If no token is readable (for example a macOS keychain login), it prints `usage: unavailable` and exits 0, and the watcher stays off.
- `featuresmith watch-usage --project <dir> [--threshold N] [--interval 300]`: polls the usage endpoint. When 5-hour utilization reaches the threshold (default `lead.usage_threshold`, 75), it pauses the lowest-priority running session (ties: the most recently started), records the reset time on that session, then exits printing `PAUSED <session_id> at <pct>%, resets <time>`. It also exits printing `RESET` once the reset time of a session it paused has passed, `IDLE ...` when no session is running or waiting for a reset, and `usage: unavailable` when no token is readable. A session paused by hand carries no reset time and never triggers `RESET`. The lead agent relaunches it after acting, and resumes paused sessions after the reset.

Sessions are launched detached (a new process session, stdin `/dev/null`, output to `state/lead/sessions/<id>/turn-<n>.jsonl`), so they outlive the MCP server process. Status is derived from the recorded PID (with its start time, so a recycled PID is never signalled) plus the stream-json log: while the PID lives the session is `running`; afterwards the last `result` event decides (`idle` on success, `failed` on an error or no result), and `paused` stays until `resume_session`. The lead agent has no subagents in v1, so its toolset has no `create_lead_*_assignment` tools; it keeps `create_lead_intent`, `handoff_lead_to_spec`, the lead chat tools and the shared handoff tools. `featuresmith doctor` reports whether `featuresmith usage` can read a token.

Workspace trust is automatic unless `auto_trust: false` (the user can say so at setup; then `start_session` refuses an untrusted folder with a clear error instead of setting it): `claude -p` never shows the trust dialog and ignores `permissions.additionalDirectories` and allow rules until the git root is trusted. `featuresmith trust --project <dir>` sets `projects[<abs git root>].hasTrustDialogAccepted` in `~/.claude.json` (or `$CLAUDE_CONFIG_DIR/.claude.json`) for the project's git root and `repo_root`'s when different (one-time `.claude.json.featuresmith-bak`, only that key changed, atomic write, verified, one retry). `featuresmith setup` explains it before its one question and runs it after render; `start_session` and `resume_session` run it before launching and fail with a clear error if trust cannot be set; `featuresmith doctor` reports the state.

Only the lead agent talks to the user. The lead agent relays `needs_decision` questions: it answers `technical` ones itself when `lead.autonomy` is `technical` (recorded as "decided by the lead agent under delegated authority"), and brings `product`, `safety` and `data` ones to the user, in plain English, with options and a recommendation. The lead agent asks the user before any push, PR or other remote action, and before deleting branches or data.

## 11. MCP tools

All tools return absolute paths. Every agent also gets `register_subagent`, `check_subagent_slot`,
`check_subagent_context`.

- **build**: `create_build_workitem`, `create_build_planner_assignment`, `create_build_implementation_engineer_assignment`,
  `create_build_investigator_assignment`, `handoff_build_to_spec`, `append_build_chat`, `count_build_chats`,
  `read_build_chats`, `append_handoff`, `count_handoffs`, `read_handoffs`.
- **lead**: `create_lead_intent`, `handoff_lead_to_spec`, `append_lead_chat`, `count_lead_chats`,
  `read_lead_chats`, `start_session`, `resume_session`, `list_sessions`, `read_session_result`,
  `set_session_priority`, `pause_session`, `append_handoff`, `count_handoffs`, `read_handoffs`.
- **spec**: `create_specflow`, `create_{scout,research,advisor,spec_writer,spec_reviewer}_assignment`,
  `get_{scout,research,advisor,spec_writer,spec_reviewer}_assignment`, `append_chat`, `count_chats`,
  `read_chats`, `append_assignment_log`, `read_assignment_log`, `count_handoffs`, `read_handoffs`, `handoff_to_build`.

Spec review lenses: `general`, `product`, `risk`, `overengineering`, and `design_conformance` (accepted only
when `design_authority` is set). Advisor primary lenses: `security_authority`, `runtime_implementability`,
`proportionality`, `cross_lens_reconciliation`.

Path arguments are absolute. The legacy forms relative to an agent's state directory
(`workitems/<id>/...`, `specflows/<id>/...`) are still accepted where the server validates a path
(`plan_output_path`, `implementation_summary_path`, the planner pointer, a previous spec output path).
Chat timestamps are ISO 8601 with the machine's local offset.
