# Light and Full Flow

Every piece of work runs in one of two flows. The lead agent picks it, writes `Flow: light — <reason>` or `Flow: full — <reason>` in the brief, and tells the user in one line. The user can always override it.

| Flow | When | Steps |
| --- | --- | --- |
| `light` | The change is fully specified: the expected result is clear, there is no open design choice, and one reviewer can check it. A user-visible change counts when the user has already said exactly what they want. | One Implementation Engineer assignment from the brief, then one Implementation Reviewer. No spec, planner, or plan review. A validator only when the reviewer publishes `challenge_required`. |
| `full` | A new feature with open choices, and always a change to security, permissions, data or migrations, or a public contract. | Spec, plan, plan review, implementation, implementation review, and a validator when the reviewer asks. |

In the light flow:

- The assignment records the implementation-review decision and runtime candidates from `independent-evidence-gates.md`. The decision is `required` for every change with a behavior effect.
- A tiny change with no behavior effect, such as a typo or a comment, needs a reviewer only when that guide requires one.
- If a full-flow condition turns out to apply, the build agent stops and does not carry on: it ends with `Status: blocked` and a summary that starts `Needs the full flow:` with the condition. The lead agent then runs it as full.

When the user chooses `light` although a full-flow condition applies, the brief says so and the build agent does not stop for that condition. The implementation review still happens.
