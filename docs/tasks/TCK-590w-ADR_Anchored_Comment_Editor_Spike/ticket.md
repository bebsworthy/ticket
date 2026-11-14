---
id: TCK-590w
was: TCK-0022

title: 'ADR: anchored-comment editor spike'

status: done
closed: 2026-08-25T21:08:11Z
status_changed: 2026-08-25T21:08:11Z

theme: web-ui

release: 3

created: 2026-08-24T18:00:00Z

blocks: [TCK-6pdx]

related: []

parent:

rank:
---

# Description

The R&D pass Q-025 mandated before building commented-on-rendered-markdown:
evaluate existing markdown editors for the anchor requirement — a text selection
on the **rendered** view must map back to a source line/char span + `src_text`
(SPEC §4.2) — and decide build-vs-adopt. Deliverable: `docs/adr/0001-anchored-
comment-editor.md` with the decision, evidence, and risks. Timeboxed: 3 days.

## Scope

- Requirement checklist (below); candidate matrix: Tiptap, Milkdown, BlockNote,
  Vditor, CodeMirror 6 + custom preview.
- Minimal prototypes (2 finalists): render SPEC.md-like fixture, select text,
  produce `{from: L3-C1, to: L6-C270, src_text}` via the candidate's API.
- ADR: decision, integration plan, fallback plan, bundle-size/license notes.

## Acceptance

- ADR merged with: matrix scored, working selection→anchor demo of the choice
  (repo-linked or embedded recording), risks + mitigations, explicit fallback.
- Anchor output validated against the same position semantics as the CLI
  (char-based, canonical newline space) — cross-checked with TCK-w04v tests.

## Requirement checklist

1. Markdown source of truth (no lossy internal model); round-trips code fences,
   tables, frontmatter-free bodies.
2. Selection on rendered output maps to source offsets (or enough structure to
   derive them deterministically).
3. Overlay/highlight arbitrary spans (comment markers, drifted state).
4. React or Svelte binding (TCK-nzvb's framework decision lands with this ADR —
   they constrain each other; ADR recommends the pair).
5. Offline/npm-buildable (no CDN runtime), permissive license, sane bundle.
