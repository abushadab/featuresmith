---
name: update
description: Re-render Featuresmith agent folders after a plugin update or a config edit, then run the health check. Never touches runtime state.
disable-model-invocation: true
---

# /featuresmith:update

Re-render the Featuresmith agent folders for this project. Run it after `.featuresmith/config.yml` is
edited. (After a plugin update `.featuresmith/start` does this by itself.) The plugin lives at `${CLAUDE_PLUGIN_ROOT}`.

1. Find the project directory and keep it for every command below. The session may be running in
   `.featuresmith/agents/lead`, so never use `$PWD` directly:

   ```bash
   PROJECT="$(git rev-parse --show-toplevel)"
   ```

   If `$PROJECT/.featuresmith/config.yml` is missing, stop and tell the user to run `/featuresmith:init`.
2. Preview what would change (writes nothing; exit 1 means some output is stale):

   ```bash
   uv run --quiet --project "${CLAUDE_PLUGIN_ROOT}/server" featuresmith render --project "$PROJECT" --plugin-root "${CLAUDE_PLUGIN_ROOT}" --check
   ```

   If nothing is stale, say so and still run the health check in step 4.
3. Render:

   ```bash
   uv run --quiet --project "${CLAUDE_PLUGIN_ROOT}/server" featuresmith render --project "$PROJECT" --plugin-root "${CLAUDE_PLUGIN_ROOT}"
   ```

   Exit 2 is a render error. Show the message and help fix the config. Do not hand-edit rendered files:
   they are overwritten on the next render. `settings.local.json` files are never touched.
4. Check:

   ```bash
   uv run --quiet --project "${CLAUDE_PLUGIN_ROOT}/server" featuresmith doctor --project "$PROJECT"
   ```

5. Report the result in a few lines. A running agent session keeps the old prompts until it is restarted
   (`.featuresmith/start` from the project root). The spec and build sessions pick up the new files the next time the agent starts or
   resumes them.

Never read, edit or delete anything under `.featuresmith/state/`. Never push.
