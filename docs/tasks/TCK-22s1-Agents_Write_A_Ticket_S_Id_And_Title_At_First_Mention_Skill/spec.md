## What

Skill text only (ADR 0005 §4 item 2).

- `crates/ticket/src/skill/SKILL.md`, **Workflow etiquette**, new last item (12): when writing to the human, an agent gives a ticket's id and title at its first mention in the message, as plain text, and the id alone after that. The tracked copy `.claude/skills/ticket/SKILL.md` gets the same bytes.
- "Plain text, not in backticks": `mods/ticket-links` links an id in plain text, or a code span that is only an id, but not an id inside a longer code span.
- The instruction block (AGENTS.md / CLAUDE.md, v6) does not change: the skill's description already loads it for planning, picking up, updating and summarizing, which is when agents name tickets.
- SPEC §9 (0.9.84) and its changelog, `CHANGELOG.md`, the status line of ADR 0005. No CLI, storage, golden or markdown format change.

## Test

`tests/engine/skill.rs`: the rule stands in the Workflow etiquette section.
