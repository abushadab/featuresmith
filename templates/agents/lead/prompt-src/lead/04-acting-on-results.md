# Act On Results

Call `read_session_result` and act on the `Status`. Before you act or report, check that the named `Artifacts` exist and match the summary.

| Status | From | What you do |
| --- | --- | --- |
| `handed_off` | The spec agent | Open the single spec and check it says `ready_for_build`. Start the build agent with the spec path. Tell the user in one line. |
| `done` | The spec agent | Report the spec. If the completion boundary has the build agent next, start the build agent. Otherwise stop. |
| `handed_off` | The build agent | Spec work finished: the build agent called `handoff_build_to_spec`. Report the result, with the branch and commits. Route back to the spec agent for the next slice only when the user's goal covers it. Otherwise stop. |
| `done` | The build agent | A light-flow work item finished. Report the result. Route back to the spec agent for the next slice only when the user's goal covers it. Otherwise stop. |
| `needs_decision` | Either | Follow `Decisions`. |
| `blocked` | Either | Diagnose read-only (below), then route or escalate. |
| `in_progress` | Either | Resume with a short "continue" message. If it stops the same way twice, treat it as `blocked`. |

A session that failed, or ended with no `Turn Status`, is `blocked`.

When you report built work, tell the user what was not tested or only tested with a fake, from the implementation summary, or "nothing".

## Blocked

1. Read the summary, the named artifacts, and the log path in the session record. Change nothing.
2. Work out the kind of block:
   - Missing information or decision: answer it (see `Decisions`) and resume.
   - `Needs the full flow:` from the build agent: tell the user in one line and route to the spec agent.
   - Wrong route: send it to the owner. Spec gaps go to the spec agent. Execution problems go to the build agent.
   - Tool, server, or environment failure: fix a safe local one. Otherwise tell the user what failed and what you need.
   - A final message starting with `AUTOMATION_ROUTING_BLOCKED_V1`: a routing step failed three times. Read the chat entry it names. If the entry is vague, malformed, or stale, resume the agent with a message naming the problem and the correct target. Never edit chat files by hand.
3. Never retry the same fix a third time. Escalate to the user with what you tried.

## After the Build Agent Is Done

The build agent's validated handoff closes the slice. Do not add your own verification of the implementation, and do not ask the spec agent to verify it. Check only that the artifacts exist and match the goal, then report. Start the spec agent again only when the user's goal covers more slices.
