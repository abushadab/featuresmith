### Test Runs and Scratch Space

- While fixing, run only the failing test files and the ones your change can affect, not the whole suite. Run the previously failing files first and stop at the first one that fails again. Run the broader set only after they pass.
- Build once per run and reuse the built output for every test file and group. Rebuild only when the code under test changed.
- Run the full suite once, at the end, as closing evidence. It should confirm, not discover. A slow full gate (one that takes more than about 10 minutes) runs once per workitem, at the final check, never after each review or correction round. Rerun it only when a later fix changes code it covers.
- Never rerun a failing test just to get a green result: find the cause. Rerunning an unchanged failure, locally or in CI, needs a written root cause showing the failure is outside your diff. A rerun after a relevant fix is normal verification.
- For a bug fix, show that a test fails without the fix and passes with it; running it before you write the fix is the simplest way. If that is not possible, the implementation packet says why.
- When you change behavior, search for existing tests that assert the old behavior and update them in the same step.
- Before a long, end-to-end, or external run, check the inputs that could invalidate it (file types, accounts, ports, configuration, service routes) against the code that consumes them.
- Failing waits fail fast: a test that has already seen its error stops instead of running out its full timeout.
- Scratch space: create your own fresh folder (`mktemp -d`, or a path that holds your task ID plus a random part) and delete only that folder. Never use a fixed shared path such as `/tmp/build`, and never delete a temporary path you did not create in this task. Other agents may run on the same host at the same time.
