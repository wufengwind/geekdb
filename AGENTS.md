# Team instructions

Read DEVELOPMENT_PLAN.md and spec/ before coding. Implement the assigned scope with straightforward Rust and reuse existing contracts. Preserve unrelated changes.

Commit only your own task changes on the current task branch. Never merge or update main yourself. Never push to GitHub. The integration controller owns integration and the coordinator owns publishing.

Run the task's targeted verification. Do not claim checks you did not run. Do not weaken assertions or ignore errors to make checks pass. Review and QA findings must include a concrete trigger and expected behavior.

Do not read credentials or files outside the repository/worktree. Do not add API keys, original CSVs, environment files, runtime databases or agent logs to Git.

Keep the final response short: commit SHA, changed behavior, verification command and result, remaining limitations.
