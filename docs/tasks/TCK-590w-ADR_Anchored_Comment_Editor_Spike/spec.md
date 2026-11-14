# Spec — ADR: anchored-comment editor spike

Reference: SPEC §7 (anchored comments, provisional mechanism), Q-025 (R&D pass,
leverage existing editors).

## Candidates to evaluate

| Candidate | Model | Promise for anchors | Known risk |
|---|---|---|---|
| Tiptap (ProseMirror) | rich doc AST | `posAtDOM`/marks map to doc positions; source-map plugins exist | source≠AST unless markdown-sync discipline; size |
| Milkdown (ProseMirror) | markdown-first | built on remark AST — positions closer to source | smaller ecosystem; plugin depth |
| BlockNote (Tiptap) | blocks | block-level only — likely too coarse for char ranges | granularity |
| Vditor | markdown-first | `getSelection` API claims source positions | maintenance activity, style lock-in |
| CodeMirror 6 + preview pane | source editor | trivial source anchors; *rendered* selection must be reverse-mapped via source-map spans | custom mapping work |

Evaluation focus is the **rendered-selection → source-span** mapping; editors
whose selection lives in a transformed AST must demonstrate a deterministic
AST-position ↔ source-offset converter (e.g. remark position info end-to-end).
Anything requiring "serialize the AST back" fails requirement 1 round-trip tests
against our canonicalizer (TCK-s7y9).

Milkdown uses its internal schema mapping to resolve the ProseMirror text position back to the exact remark AST node path. Because remark populates the position object (containing line, column, and absolute offset), you can read the exact source-span coordinates natively without triggering a state serialization loop.

Caveat: If a user edits the document, the original source offsets drift. You must use Milkdown’s incremental update tracking or a position-mapping proxy to update the offsets dynamically without re-serializing the entire tree.

## Prototypes (top 2 after desk evaluation)

Single page each: load `spec.md` fixture (the trickiest sections of this
project's own specs — code fences, tables, unicode, long lines), render, let the
user select, print `{from,to,src_text}`; compare with the same selection done via
the CLI's extraction (TCK-w04v helpers compiled to wasm? no — run the Rust
extraction in the test harness, compare JSON). Exact char offsets on the
**canonicalized** doc (LF endings, single trailing newline) — prototypes must
canonicalize input identically first.

Also prototype the **overlay**: highlight an existing comment's span
(L3-C1→L6-C270) on the rendered doc, and the `drifted` rendering (no highlight,
inline notice).

## ADR skeleton (docs/adr/0001-anchored-comment-editor.md)

1. Context & requirement checklist (from ticket).
2. Matrix with scores + evidence links (prototype repos under `spike/<name>/`).
3. Decision: editor + UI framework pair, with integration sketch for TCK-6pdx.
4. Fallback: if no candidate passes requirement 2 within the box, fallback =
   block-level anchoring (paragraph/heading granularity, `src_text` = block) —
   coarser comments, zero custom source-map risk; CLI char-ranges still stored,
   UI rounds to blocks. This fallback must be *designed* in the ADR, not
   improvised later.
5. Risks: upgrade churn, bundle size, ProseMirror schema drift vs raw markdown.

## Constraints

- Timebox 3 person-days; desk-evaluate all five, prototype at most two.
- Decision is reversible-ish but TCK-6pdx must not start before the ADR merges.
