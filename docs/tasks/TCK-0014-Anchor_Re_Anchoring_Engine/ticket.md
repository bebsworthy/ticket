---
id: TCK-0014
title: Anchor re-anchoring engine
status: done
theme: comments-questions
release: 2
created: 2026-08-24T18:00:00Z
modified: 2026-08-25T06:45:00Z
closed: 2026-08-25T06:45:00Z
status_changed: 2026-08-25T06:45:00Z
history:
- backlog@2026-08-24T18:00:00Z
- done@2026-08-25T06:45:00Z
revision: dca0841e289aec8a
blocks: []
related: [TCK-0005]
parent:
---

# Description

Keeping comments attached as documents evolve (SPEC §4.2): when a desc/spec
write lands (the TCK-0006 path), every comment anchored to that document is
re-anchored by exact match of `src_text` in the new content, then fuzzy match,
else marked `drifted`. Line/char positions are recomputed as hints for the next
cycle. The write output reports re-anchored vs drifted counts.

## Scope

- `reanchor(doc_old, doc_new, comments) -> ReanchorReport` — pure function, no I/O.
- Exact phase: `src_text` occurrences, nearest to the previous position wins.
- Fuzzy phase: same-line-count window similarity (normalized Levenshtein ≥ 0.8).
- Updates `from/to`; `drifted` handling incl. un-drift when text reappears;
  report line integrated into TCK-0006's mutation summary.

## Acceptance

- Text inserted before an anchored span: same text, shifted range, not drifted.
- Mildly edited span (whitespace/typo): fuzzy catches it; heavily rewritten or
  deleted span: `drifted=true`, comment still readable and re-anchorable later.
- Duplicate occurrences resolve deterministically (nearest to old position).
- Re-anchoring runs inside the content-write transaction; report line
  `comments: 3 re-anchored (1 fuzzy), 1 drifted` appears in `desc/spec set`.
