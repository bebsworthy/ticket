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


## Build journal (fix, 2026-08-27)

Root cause: `render_ticket_md` (mirror/mod.rs) emitted
`---\n\n# Description\n\n` + the canonical description bytes — with an
empty description (canonical form `""`, hashes.rs
`canonicalize_document`) the separator blank line became a trailing
blank at EOF. Fix: the separator only ever precedes content; an empty
description ends the file at `# Description` plus the single
terminating newline.

Scope walk of the other two files: `spec.md` is the stored bytes
verbatim — an empty spec is the 0-byte file (no lines; a lone `\n`
would itself be a blank line at EOF), so no change. `questions.md`'s
per-question blocks never end on `\n`, so the loop's trailing newline
is already the single terminator — verified by test, no change.

Forced decisions:

- Values-only churn, no format bump: no schema, hash or revision change
  (the trailing byte is renderer shape, not stored content); affected
  mirrors heal on their next regeneration — the TCK-0041 self-heal
  pattern. In-repo rollout used no-op `priority none` writes (the store
  no-ops a same-value patch while the command layer still regenerates):
  TCK-0033..0038 and TCK-0045 healed; `git diff --cached --check` now
  exits clean and `ticket sync` audits 45/45 clean.
- Backward compatibility pinned by test: a pre-fix `ticket.md` (trailing
  blank) imports without conflict — `description_of` strips at most one
  newline after the heading, so both shapes parse to the same stored
  description, and the pass converges the file to the corrected bytes.
- User-authored trailing whitespace inside stored spec content
  (TCK-0016 spec L41, TCK-0025 spec L3) is left untouched: spec.md holds
  the stored bytes verbatim (TCK-0005), so stripping it is a content
  decision for a human, not a renderer fix.

Verification: new `mirror_eof.rs` integration suite (4 tests — empty and
populated description/spec, placeholder/open/answered/resolved
questions, legacy-form round-trip) running the `git diff --check`
equivalent over the written files; the mirror.rs empty-optionals golden
re-pinned; full cargo suite green, clippy zero warnings. SPA untouched
(dist unchanged); installed via `cargo install --path` (the justfile
`install` recipe's spa-rebuild guard matters only when dist is stale).
