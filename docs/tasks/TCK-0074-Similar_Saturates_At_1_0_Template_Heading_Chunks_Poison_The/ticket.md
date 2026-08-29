---
id: TCK-0074
title: 'Similar saturates at 1.0 — template-heading chunks poison the index'
status: done
theme: search
release:
priority: none
created: 2026-08-29T04:52:21Z
modified: 2026-08-29T05:57:30Z
closed: 2026-08-29T05:57:30Z
revision: 6dd90968293d5855
blocks: []
related: []
---

# Description

`ticket similar TCK-0056` returns ten rows all scoring 1.0000001 (f32 cosine at the
ceiling): TCK-0041, TCK-0048-0055, TCK-0057. The detail panel's top-5 shows the same
cohort for nearly any target — matching is broad to the point of uselessness. Root cause
found by read-only inspection of the dogfood index (2026-08-29):

- `chunk_document` splits docs on ATX headings first, then paragraphs on blank lines —
  so a heading followed by a blank line becomes its OWN chunk. The house ticket template
  (`## Goal` / `## Tests` / `## Scope` / `## Acceptance` ...) therefore plants identical
  chunk text across dozens of tickets: `## Acceptance` x32 tickets, `## Scope` x31,
  `## Tests` x23, `## Goal` x16, `## Acceptance criteria` x11, `## Fix` x7, `## Design` x6.
- identical text -> byte-identical 384-dim vectors -> mutual cosine 1.0+eps. The
  max-over-chunk-pairs aggregation ties every template-sharer at the ceiling, and the
  id-ascending tie-break then picks the cohort by ticket NUMBER, not meaning.
- the embedding model itself is healthy: TCK-0062 (filed without template headings)
  returns semantically right neighbors at 0.50-0.58 (briefing, ready-queue, priming).
  The engine needs de-boilerplating, not a redesign.

Aggravator: index staleness keys on `(embedded_revision, model_sha)` only
(`embed::commands::index_build_with` stale filter) — a chunker-rule change re-embeds
NOTHING for unchanged tickets, so the fix must fold a chunk-rule version into the
stored embed identity (or every existing index keeps its poisoned rows until `--force`).

Recommended fix shape: glue each heading to its section's first paragraph (the heading
prefixes the body chunk), drop heading-only sections; bump the embed identity with a
chunk-rule version; re-calibrate a panel score floor after the re-index (single-domain
bge-small scores cluster ~0.4-0.6, so a floor keeps weak rows out of the top-k).

Landing notes: chunk rules are spec-exact (TCK-0029) — SPEC chunking text + CHANGELOG
ride the diff; chunk-count assertions move; the dogfood index needs one
`ticket index build` after landing.
