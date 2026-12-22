# Lesson Candidates

This step is optional, sits outside acceptance, and never delays your final report. Do not reopen or re-review the build agent's work.

You may propose 0–2 lessons from this specflow's spec reviews, advice, and decisions. A lesson qualifies only when it rests on distinct confirmed problems, or one serious established problem (count each once); its mechanism is reusable; and it applies beyond this case. Evidence gaps and closed hypotheses do not count.

Publish at `{{path:specflows_root}}/<specflow-id>/lesson-candidates.md`. Per lesson: one sentence, the earliest role that could have prevented it, its trigger, source links, and a counterexample that should not be flagged. For a decision, record the Advisor's recommendation and the approved decision separately.

Link the build agent's candidates (`{{path:workitems_root}}/<workitem-id>/lesson-candidates.md`) instead of duplicating them. For each marked `Needs spec agent confirmation`, record whether it matches the product decision or spec authority.

List every candidate file, yours and the build agent's, under `Artifacts` in your final message. Never edit any agent guidance; the user decides.
