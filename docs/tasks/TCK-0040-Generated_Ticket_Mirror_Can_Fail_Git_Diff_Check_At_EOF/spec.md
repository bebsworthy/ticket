# Reproduction

1. Generate or sync a ticket mirror.
2. Stage the generated markdown.
3. Run `git diff --cached --check`.
4. Observe `new blank line at EOF` for `ticket.md`.

Observed in Brawler at `docs/tasks/BRL-0002-Audit_Bevy_Architecture_And_Code_Quality/ticket.md:16`.

# Acceptance criteria

- Generated and synchronized markdown files contain one terminating newline but no blank line at EOF.
- A regression test runs an equivalent whitespace check against representative ticket, spec, and question mirrors.
- Existing mirrors can be regenerated or synchronized into the corrected form without hand-editing Ticket-owned files.
