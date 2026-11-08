---
id: TCK-0009
title: Markdown output contract and list
status: done
theme: cli
release: 1
created: 2026-08-24T18:00:00Z
modified: 2026-08-24T22:43:20Z
closed: 2026-08-24T22:43:20Z
status_changed: 2026-08-24T22:43:20Z
history:
- todo@2026-08-24T18:00:00Z
- done@2026-08-24T22:43:20Z
revision: db874d7feef46cda
blocks: [TCK-0019]
related: [TCK-0020]
parent:
---

# Description

The agent-facing markdown contract (SPEC §6, ratified as a versioned format via
Q-020): `task show`, `ticket list` with filters, and the shared rendering rules —
stable section order, always-visible ID, token-lean. This ticket also defines the
format-version constant and the golden-file test regime that keeps the contract
from churning between releases.

## Scope

- Renderers: `show` (full ticket), `list` (table + filters), shared partials
  (status line, links line, counts line).
- `ticket list [--status …] [--theme …] [--release N] [--open|--closed] [--all]
  [--limit N]` with sensible defaults and stable ordering.
- `MD_FMT_VERSION` constant surfaced in `ticket version --json`.
- Golden-file test suite pinning every rendered shape.

## Acceptance

- Rendered output of the same state is byte-identical across runs and platforms.
- List defaults: open tickets, id-ascending, limit 50, hint line when truncated.
- Status filter accepts groups (`--open`, `--closed`) and individual values,
  repeatable, combinable with theme/release.
- Contract changes require bumping `MD_FMT_VERSION` (test enforces co-bump).
