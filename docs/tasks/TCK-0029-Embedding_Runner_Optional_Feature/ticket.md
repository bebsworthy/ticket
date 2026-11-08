---
id: TCK-0029
title: 'Embedding runner (optional feature)'
status: done
theme: search
release: 4
created: 2026-08-24T18:00:00Z
modified: 2026-08-26T19:19:11Z
closed: 2026-08-26T19:19:11Z
status_changed: 2026-08-26T19:19:11Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-26T19:19:11Z
revision: b0573634fc604230
blocks: [TCK-0030]
related: []
parent:
---

# Description

The optional local-embedding infrastructure behind `ticket similar` (SPEC §2.1,
Q-021): a cargo feature `embeddings`, a downloadable model cached under
`~/.cache/ticket/models/`, chunking + embedding of ticket text, vector storage
in SQLite, and an index builder (`ticket index build|status`) with dirty-flag
incremental updates. Disabled by default; nothing in M1–M3 depends on it.

## Scope

- Feature-gated crate wiring (fastembed or `ort` + tokenizers — evaluate at
  implementation; criterion: build reliability on macOS/Linux arm64+x64).
- Model download UX: first `ticket index build` fetches (~30 MB) with progress
  and clear provenance (model name, license, sha256 pinned).
- Chunking: title + description + spec split on headings/paragraphs; per-chunk
  rows `{ticket, chunk_idx, text, vector}`; incremental via content-hash skip.
- `ticket index build [--force]` / `status` (counts, staleness, model info).

## Acceptance

- Default build (no feature) has zero new deps and all tests pass.
- With feature: build on a 100-ticket fixture embeds in reasonable time
  (<30 s cold on a laptop), re-run is incremental (only changed chunks), status
  reports staleness correctly.
- Offline reruns work (model cached); download failure = actionable error.
- Deleting the model dir → status says so; build re-fetches.
