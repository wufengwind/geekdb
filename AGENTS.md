# Team instructions

Read DEVELOPMENT_PLAN.md, spec/PRODUCT_REQUIREMENTS_V1.md and spec/ (including spec/v1/) before coding. Implement the assigned scope with straightforward Rust and reuse existing contracts. Preserve unrelated changes.

The product requirements R01–R16 in spec/PRODUCT_REQUIREMENTS_V1.md are frozen: never delete, renumber, mark inapplicable, or weaken them, and never reduce scope (JOIN, persistent indexes, concurrent sessions, etc.) into TODOs. Do not shrink test inputs, lower thresholds, drop assertions, or disguise failures as passes.

Commit only your own task changes on the current task branch. Never merge or update main yourself. Never push to GitHub. The integration controller owns integration; the orchestrator (编排器) owns release and product-acceptance marking.

Run the task's targeted verification. Do not claim checks you did not run. Do not weaken assertions or ignore errors to make checks pass. Review and QA findings must include a concrete trigger and expected behavior.

Do not read credentials or files outside the repository/worktree. Do not add API keys, original CSVs, environment files, runtime databases or agent logs to Git.

Keep the final response short: commit SHA, changed behavior, verification command and result, remaining limitations.
