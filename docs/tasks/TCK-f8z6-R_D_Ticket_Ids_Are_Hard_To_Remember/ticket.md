---
id: TCK-f8z6

title: 'R&D: ticket ids are hard to remember'

status: done
closed: 2026-11-25T00:19:20Z
status_changed: 2026-11-25T00:19:20Z

theme: core

release:

created: 2026-11-14T18:07:13Z

blocks: []

related: [TCK-22s1, TCK-9hkw, TCK-rzaz, TCK-xm9z]

parent:

rank:
---

# Description

**R&D — no solution chosen yet.** Since the hash-id migration (TCK-0128), ids like `TCK-w9zq` are cognitively harder for the human than the old `tck-0099`: harder to hold in working memory, to say out loud, to type from memory, and to recognize at a glance in a list. The hash ids exist for a real reason (merge-safe creation across branches, clones and agents, no coordination), so any answer must keep that property or layer on top of it.

## Questions to answer
- *Why* is `w9zq` harder? Candidate causes: no ordering or magnitude cue (0099 says "old-ish, near 0100"), mixed letters+digits (alternating character classes), no pronounceable shape, no locality (consecutive tickets look unrelated), letters that look alike (`w`/`v`, `9`/`q`).
- Which tasks hurt: recalling an id, typing it, saying it to an agent, scanning a board, spotting "is this the one I just made"?

## Directions to explore (not decisions)
- **Pronounceable encoding** of the same entropy: consonant-vowel syllables (proquint-style, e.g. `TCK-lusab`), or a curated word pair (`TCK-brave-otter`). Same randomness, chunked into units memory handles well.
- **Alphabet tuning**: digits-only or letters-only suffix, drop the look-alike letters, fixed length.
- **A local short handle beside the canonical id**: the per-clone `num` still exists (demoted, local), so show `#99` in the UI/CLI for this checkout while files, links and commits keep the hash id. Risk: the handle differs between clones and worktrees.
- **Title-derived handles**: fuzzy resolution from a slug fragment (`ticket task wizard`), with the palette already doing id/title jump.
- **Recency aliases**: `@last`, `@1` (the last ticket created or touched) for the "the one I just made" case.
- **Display aids**: monospace + chunked rendering, a color or glyph derived from the hash, so recognition doesn't depend on reading.

## Constraints
- Ids are a frozen contract (SPEC §4.1, goldens); legacy aliases must keep resolving. A new encoding needs a migration path like TCK-0128's, or must be a display/alias layer only.
- Must stay collision-safe without coordination (agents creating concurrently on branches).

## Done when
A short write-up (an ADR in `docs/adr/`) that compares the directions against the questions above, ideally with a quick self-test (which form can you recall after 10 minutes?), and a recommendation the user approves, filed as implementation tickets.
