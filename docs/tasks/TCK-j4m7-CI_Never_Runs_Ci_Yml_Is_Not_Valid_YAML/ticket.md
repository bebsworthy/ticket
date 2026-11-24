---
id: TCK-j4m7

title: 'CI never runs: ci.yml is not valid YAML'

status: done
closed: 2026-11-24T03:25:34Z
status_changed: 2026-11-24T03:25:34Z

theme: quality

release:

created: 2026-11-24T03:22:31Z

blocks: []

related: []

parent:

rank:

assignee: claude-orchestrator
---

# Description

Since `25b8b7b` (TCK-n1kg, 2026-11-16) GitHub rejects `.github/workflows/ci.yml` as invalid and starts no job. Line 127, `run: cargo test --test server spa::`, ends in a colon, which YAML reads as a mapping.

Fix: quote the command.

Acceptance: every workflow file parses, and the quoted step runs the `spa::` tests.
