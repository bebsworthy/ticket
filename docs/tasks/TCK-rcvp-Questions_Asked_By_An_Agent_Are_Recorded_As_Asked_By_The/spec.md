## Landed (2026-11-23)
- As specced, on `CLAUDECODE=1` (the approved marker). Claude Code's docs now say its **IDE extensions set it in their integrated terminals too**, so a human typing `ticket` there is recorded as the agent. `CLAUDE_CODE_CHILD_SESSION=1` (Claude Code 2.1.172 and later) is set only for what Claude Code itself runs. Switching is one line in `AGENT_MARKERS` plus the tests; not done, because the approved option names `CLAUDECODE`.
- Also labelled: the assignee (board card, ticket page, plan) and stream claims, and who resolved a question.
- Comments show no author in the web UI, so there was nothing to label there.

- **Decided (Boyd in chat, 2026-11-23): keep `CLAUDECODE`.** Their own terminal sets neither variable, and it also covers older Claude Code versions.
