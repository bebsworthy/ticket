# ADR 0001: Anchored-comment editor

- **Status:** proposed (blocks TCK-0026; TCK-0023 consumes the framework half)
- **Date:** 2026-08-24 (spike run 2026-08-25)
- **Ticket:** TCK-0022 — desk evaluation of 5 candidates, 2 prototypes, this
  decision. Timebox respected: 2 prototypes only, no product-code changes.

## 1. Context & requirement checklist

SPEC §7 (anchored comments) and §4.2 define the anchor contract: a text
selection on the **rendered** markdown maps back to a source span
`{from: "L3-C1", to: "L6-C270", src_text}` where L-C is **char-based**
(Rust `char`, not bytes, not UTF-16 units) on the **canonicalized** document
(`hashes::canonicalize_document`: CRLF/CR → LF, leading BOM stripped, exactly
one trailing newline). `to` is an exclusive cursor; `src_text` is extracted
from the document, not trusted from the client. Drifted comments render with
no highlight and an inline notice.

Requirements (from the ticket, each scored 0–5 below):

1. **Markdown source of truth** — no lossy internal model; code fences,
   tables, frontmatter-free bodies round-trip. Anything requiring
   "serialize the AST back" fails this.
2. **Rendered selection → source offsets**, deterministically (or enough
   structure to derive them).
3. **Overlay/highlight arbitrary spans** (comment markers, drifted state).
4. **React or Svelte binding** — this ADR decides the editor + framework PAIR.
5. **Offline/npm-buildable** (no CDN runtime), permissive license, sane bundle.

The killer gotcha (journal): browser/remark offsets are UTF-16 code units;
CLI anchors count chars. Both prototypes were cross-checked byte-for-byte
against the real Rust extraction over surrogate pairs (astral emoji), ZWJ
sequences, regional-indicator flags, combining marks and CJK.

## 2. Candidate matrix

Scores are per-requirement, 0–5. Req 2 is the make-or-break; req 1 is the
disqualifier for serialize-back editors.

| Candidate | 1 source-of-truth | 2 selection→src | 3 overlay | 4 binding | 5 offline/lic/bundle | Total /25 | Verdict |
|---|---|---|---|---|---|---|---|
| **CodeMirror 6 + custom remark-position preview** | 5 | 5 | 4 | 5 | 5 | **24** | **finalist → prototype** |
| **Milkdown** (ProseMirror + remark) | 3 | 4 | 4 | 4 | 4 | **19** | **finalist → prototype** |
| Tiptap (ProseMirror) | 1 | 2 | 5 | 5 | 3 | 16 | desk-out |
| BlockNote (Tiptap) | 2 | 1 | 3 | 5 | 2 | 13 | desk-out |
| Vditor | 4 | 1 | 2 | 2 | 3 | 12 | desk-out |

API evidence (desk, links checked 2026-08-25):

- **Tiptap** — markdown is an interchange format, not the stored model: the
  official release note frames it as "Parse Markdown into Tiptap's JSON format
  and serialize rich text back to Markdown" around a `MarkdownManager`
  ([tiptap.dev blog](https://tiptap.dev/blog/release-notes/introducing-bidirectional-markdown-support-in-tiptap),
  [@tiptap/markdown on npm](https://npmjs.com/package/@tiptap/markdown)).
  Selection rides ProseMirror's `posAtDOM(node, offset, bias) → number`
  ([prosemirror.net/docs/ref/#view.ProseMirror.posAtDOM](https://prosemirror.net/docs/ref/#view.ProseMirror.posAtDOM)),
  but those positions index the PM document (chars + node tokens), **not**
  source offsets; converting them needs exactly the custom deterministic
  converter this candidate lacks, and every edit re-serializes (fails req 1
  for the editing path). MIT core.
- **BlockNote** — the API is block-level: custom inline content + cursor /
  content manipulation operate on blocks and inline-content objects, with no
  char-offset source-position API
  ([custom inline content](https://www.blocknotejs.org/docs/features/custom-schemas/custom-inline-content),
  [cursor & selections](https://www.blocknotejs.org/docs/reference/editor/cursor-selections)).
  Granularity kills req 2 (char ranges). Core is **MPL-2.0**
  ([LICENSE.txt](https://github.com/TypeCellOS/BlockNote/blob/main/LICENSE.txt)) —
  file-level weak copyleft, not permissive; XL features are commercial.
  Two disqualifiers.
- **Vditor** — `getSelection(): string` returns only the selected string;
  `getCursorPosition(): {top, left}` returns **pixel** coordinates
  ([README methods table](https://github.com/Vanessa219/vditor)); its own
  comment API (`getCommentIds(): {id, top}[]`) is also pixel-based. No
  deterministic source-offset path (string search is ambiguous on repeats).
  MIT, still maintained (push 2026-08-19), but req 2 fails.
- **Milkdown** — markdown-first ProseMirror; the transformer layer is the
  ProseMirror ↔ remark boundary
  ([milkdown.dev/docs/api/transformer](https://milkdown.dev/docs/api/transformer),
  [utils/$remark](https://milkdown.dev/docs/api/utils)). remark populates
  `position` (line/column/offset) at parse time, so a deterministic converter
  is *possible* — but none ships with it, and the imported position note in
  the ticket spec ("resolve the ProseMirror text position back to the exact
  remark AST node path … without triggering a state serialization loop")
  needed verification. Prototyped: **true, with caveats** (below). MIT,
  active (push 2026-08-25). Official React and Vue bindings; **no
  `@milkdown/svelte` on npm** (checked 2026-08-25; the React/Vue packages
  exist at 7.22.1).
- **CodeMirror 6 + custom preview** — the source editor trivially anchors
  (CM6 positions are source offsets); the rendered pane reverse-maps via
  remark position info end-to-end. The "custom mapping work" is the anchor
  engine both finalists end up needing anyway; no serialization ever.
  MIT everywhere (`codemirror` 6.0.2, `unified` 11, `remark-parse` 11,
  `remark-gfm` 4 — versions/licenses read from the npm registry).

## 3. Prototypes (evidence)

Both finalists were built as single-page spikes over the **same fixture**
(assembled from this project's own specs: a §4.1-shaped table, a hashes.rs
code fence, the §4.2-style long line, escapes/entities, CJK, astral emoji,
a ZWJ family, a flag, combining marks, a blockquote, nested lists, hard
breaks) and cross-checked against the **real Rust extraction** — the built
`ticket` binary driving `comment add --src-text` (mismatch warns; extraction
wins) on a temp project holding the canonicalized fixture.

### 3.1 `spike/cm-remark/` — CodeMirror 6 + remark-position preview (Svelte 5)

- Stack: Svelte 5.56.9, Vite 7.3.6, `codemirror` 6.0.2 (+ markdown lang),
  `unified` 11 + `remark-parse` 11 + `remark-gfm` 4, jsdom 30 (tests).
- Core (`src/lib/`): `anchor.mjs` — the JS twin of `canonicalize_document`,
  `DocMap`/`anchor_at`/`extract_anchor_text` (mirrors `comments.rs`
  line/char geometry), UTF-16↔char unit maps, the escape/entity aligner,
  `RenderContext.selectionToAnchor`, `applyHighlight`, `applyDriftNotice`;
  `leaves.mjs` — mdast leaf extraction with exact source spans (fence/inline-
  code interiors computed and verified); `render.mjs` — position-tracking
  renderer (every DOM text node is a registered leaf; no untracked text).
- Headless (`node --test test/run.mjs`): **11/11 pass** — canonicalizer
  cases, leaf verbatim audit, per-leaf selection extraction, multibyte
  (astral = 1 char cursor, ZWJ family = 5 chars, combining = 5 chars), code
  fence interior, table cells, element-boundary snapping, single- and
  multi-leaf overlays, drift notice, collapsed selection.
- Cross-check (`node test/crosscheck.mjs`): **60/60 checks pass, 0 failed** —
  4 canonicalizer-parity cases vs CLI storage + 15 golden anchors + 40 fuzz
  (seed `0xc0ffee`) incl. `escape sequence span`, `entity &amp;`, `surrogate
  pair`, `ZWJ family`, `flag`, `combining mark`, `CJK run`, `long line full`,
  `emoji inside rust code comment`, `table cell`, `cross-block` + negative
  control (wrong `--src-text` warns) + drift lifecycle (`drifted=true` after
  a genuinely different doc; a pure append re-anchors by design, verified).
- Build: `vite build` green — **761,082 B raw / 255,150 B gzip** JS +
  1,546 B CSS (full CM6 `basicSetup`, unsplit, untrimmed).

### 3.2 `spike/milkdown/` — Milkdown via @milkdown/react (React 19)

- Stack: React 19.2.8, `@milkdown/kit` + `@milkdown/react` + `@milkdown/
  theme-nord` 7.22.1 (commonmark + gfm presets), same anchor core, plus
  `bridge.mjs` — the deterministic PM↔source converter.
- The bridge (this is the spec note's "resolve the ProseMirror position back
  to the remark node path", made concrete): remark merges soft-broken lines
  into one mdast text node while Milkdown splits them at break nodes, so a
  node-for-node zip cannot work; the bridge flattens both sides to rendered
  character streams (soft-break newlines dropped symmetrically), walks them
  char-by-char with **equality verification**, and links every verified char:
  mdast leaf + char index ↔ stream ↔ PM text node + position. Source offsets
  still come from the aligner. Result on the fixture: 1,379 linked chars,
  **0 problems**; any inequality is reported, never silent.
- Headless (`node --test test/run.mjs`): **4/4 pass** — the real milkdown
  editor (core + presets, jsdom realm) mounts; selections over its rendered
  DOM go through the **real `view.posAtDOM`** and map multibyte selections
  exactly; overlay + drift notice render.
- Cross-check (`node test/crosscheck.mjs`): **59/59 byte-equal, 0 failed**
  (same protocol; 4 canon + 14 golden + 40 fuzz seed `0xC0FFEE` + negative
  control + drift).
- **Errata (post-review, Run 2)**: the cross-check protocol derives both
  sides' `src_text` from the same emitted anchors, so it is blind to
  selection-END fidelity at text-node boundaries — the bridge drops the
  final char when a selection ends exactly at a text-node end
  (`posToSrcU16(pos, +1)` returns the last char's offset, never
  one-past-it; visible in Run 1's own logs: heading full line `L1-C52`
  vs cm-remark's correct `L1-C53`). Req-2 rescored 4→3 would not change
  the ranking. Any future Milkdown adoption must keep a selection-fidelity
  assertion (selection↔text equality) in CI — cm-remark's `run.mjs`
  test 3 is the model.
- Caveats found: the imported position note is *achievable but not shipped*
  — the converter is custom, and it is only valid for the loaded revision;
  after any edit the source offsets drift and the bridge must be rebuilt (or
  incrementally maintained — real work, unprototyped). The React binding is
  UI sugar over the same core (headless tests drive core directly; the
  browser demo exercises the binding). Demo-grade DOM-wrap overlay fights
  ProseMirror's mutation observer (applied reverse-order with fresh lookups;
  the production path is a Decoration plugin).
- Build: `vite build` green — **647,381 B raw / 199,964 B gzip** JS +
  16,476 B CSS.

### 3.3 How to run (browser demo — not exercised headlessly)

```sh
source ~/.nvm/nvm.sh && nvm use default --silent   # node v24.19.0
cd spike/cm-remark   # or spike/milkdown
npm install && npm run dev                          # http://localhost:5173
# select text in the rendered pane → {from,to,src_text} prints below;
# buttons demo the overlay highlight and the drifted rendering.
# headless:  npm test          (mapping invariants, jsdom)
#            npm run crosscheck (byte-equal vs the Rust CLI; needs
#            target/debug/ticket, uses a temp project, restores the registry)
```

## 4. Decision

**Adopt the PAIR: CodeMirror 6 (source editing) + custom remark-position
preview (anchor engine), with Svelte 5 as the UI framework.** Fallback pair:
the same editor core on React 19 (the anchor core is framework-agnostic; a
port is mechanical) — switch only if TCK-0023 findings force it. Second
fallback (anchor granularity, not editor): block-level anchoring, §5.

Why this pair:

- **Requirement 1 is architectural, not cosmetic.** Ticket documents are
  byte-canonicalized, hashed, and mirrored; the DB, hash input and mirror
  file hold the same bytes (TCK-0005). A WYSIWYG whose save path serializes
  an internal AST back to markdown (Tiptap explicitly; Milkdown on every
  edit-and-save) can rewrite bytes the user never intended to change —
  hash churn, anchor churn, and mirror-drift conflicts (the M1 trap). The
  CM6+preview path never writes anything but the user's own keystrokes on
  the source.
- **The anchor engine is needed regardless and is now proven.** Any choice
  must map rendered selections to source spans; `spike/cm-remark/src/lib/`
  is that engine, cross-checked byte-for-byte against the Rust extraction.
  Adopting Milkdown would mean shipping the same engine *plus* the PM↔source
  bridge *plus* incremental position tracking *plus* a decoration plugin —
  more machinery for a less literal reading of SPEC §7's "markdown editing
  with live preview".
- **Svelte over React** for the SPA foundation (TCK-0023): the deciding
  integration surface is the Rust-served embedded SPA (smaller runtime:
  Svelte compiles away ~10 KB gz vs React's ~45 KB gz; measured spike
  bundles are comparable only because cm-remark ships full CM6 `basicSetup`
  untrimmed); first-class fit for the kanban/SSE/event-driven UI with no
  virtual-DOM overhead; and the editor decision removes the one pro-React
  argument (Milkdown has an official React binding but **no** Svelte
  package — we are not adopting Milkdown). React remains the fallback pair.
- Milkdown stays a **viable second** (59/59 byte-equal through the real
  `posAtDOM`): if a future requirement demands WYSIWYG editing, the bridge
  in `spike/milkdown/src/lib/bridge.mjs` is the starting point, and the
  position-note claim in the ticket spec is confirmed achievable.

### Integration sketch for TCK-0026 (and TCK-0023)

- Port `spike/cm-remark/src/lib/{anchor,leaves,render}.mjs` into the SPA
  source as the anchor engine; port `test/crosscheck.mjs` as a CI test
  against the built `ticket` binary (it already proves: canonicalizer
  parity, byte-equal `{from,to,src_text}`, mismatch-warning surfacing,
  drift flag). This is the TCK-0013-semantics contract, executable.
- Comment view: fetch desc/spec via the TCK-0020 JSON API → canonicalize
  defensively (storage is already canonical) → render with the tracking
  renderer → on `selectionchange`, `selectionToAnchor(range)` → POST the
  comment; the API's `--src-text`-equivalent cross-check stays server-side
  (extraction wins; UI surfaces the warning payload).
- Overlays: for each listed comment with `drifted=false`, `applyHighlight`
  over the rendered doc (rebuild after each render — the API is pure);
  `drifted=true` → `applyDriftNotice` only (no highlight), driven by the
  flag the harness exercised in the drift-lifecycle row.
- SSE (TCK-0021) doc-change events → re-render + re-map (fresh leaves);
  re-anchoring itself stays server-side (TCK-0014).
- Editing (TCK-0023): CM6 source pane + live preview (same renderer); save
  sends the raw source; the server canonicalizes, hashes, and runs the
  re-anchor engine — the browser never rewrites markdown implicitly.

## 5. Fallback (designed now, not improvised): block-level anchoring

If char-exact mapping proves too fragile in production (exotic markdown,
renderer regressions), degrade **anchor granularity** — not the editor:

- `from`/`to` become the start/end cursors of the enclosing **block**
  (paragraph, heading, list item, table cell, or fenced code block); the
  block table comes free from the same leaves map (`leaf.block` is already
  tracked per leaf in the renderer).
- `src_text` = the block's full source text (including its markdown
  syntax — extraction semantics unchanged). Exact/fuzzy re-anchoring gets
  *stronger* (longer, block-granular quotes; `src_text` remains the human's
  reference quote per TCK-0014).
- CLI storage is untouched: still char-based L-C ranges (block cursors are
  valid ranges); old char-exact comments stay as they are. Only new comments
  round up.
- UI: highlight the whole block element + a comment-count badge; when a
  selection cannot be mapped char-exactly, offer "comment on this block".
- Trigger criteria (either): a cross-check failure on a real spec document,
  or overlay/selection exceptions above a set threshold in one release.
  The ADR-level criterion from the ticket spec ("if no candidate passes
  requirement 2 within the box") did **not** trigger — both finalists
  passed byte-equal.

## 6. Risks & mitigations

- **remark/micromark upgrade churn** (position semantics are the
  foundation): pin versions; the byte-equal cross-check harness runs in CI
  on every bump — it fails loudly on any position drift. Positions have
  been stable across unified 6→11, but the harness removes the trust.
- **UTF-16 vs char mapping edge cases**: pinned by fixtures (astral, ZWJ,
  flags, combining, CJK) asserted byte-equal against Rust; any new
  multibyte doc shape goes into the fixture. Combining marks and ZWJ count
  as separate chars on BOTH sides (Rust `char` = JS code point) — verified,
  not assumed.
- **CommonMark-only parse** (found in the spike): without `remark-gfm`,
  tables silently parse as paragraphs and leaf mapping degrades. Fixture
  tests assert table-cell mapping; the renderer reports leaf-consumption
  mismatches as warnings the UI can surface.
- **Raw HTML / images are unmappable** (mdast `html` nodes render as raw
  text with spans; image alt has no rendered text): selections inside them
  clamp to leaf bounds; documented in `leaves.mjs`.
- **ProseMirror schema drift vs raw markdown**: avoided by decision — no PM
  in the anchor path; recorded because it drove the Tiptap/Milkdown scores.
- **Bundle size**: 255 KB gz includes the full CM6 `basicSetup` (search,
  autocomplete, …). Trim to needed extensions and code-split the editor
  route; the anchor engine itself is ~0 dependency beyond remark.
- **Browser-only gaps** (honesty): headless evidence covers synthetic DOM
  Ranges in jsdom + the real Rust CLI; it does NOT cover real mouse
  selection UX, IME composition, or the `@milkdown/react` mount path
  (headless tests drive milkdown core directly). TCK-0026 must include a
  manual browser pass; demo instructions in §3.3.
- **Editing invalidates positions** (Milkdown-only): documented; the
  adopted design sidesteps it — in the comment view the doc is read-only,
  and the edit path anchors on the source text itself.

## 7. Bundle & license notes

- All adopted deps MIT (verified from the npm registry, not assumption):
  `codemirror` 6.0.2, `@codemirror/lang-markdown`, `unified` 11.0.5,
  `remark-parse` 11.0.0, `remark-gfm` 4.0.1, `svelte` 5.56.9, `vite` 7.3.6
  (build-time), `jsdom` 30.0.1 (test-only).
- Offline/npm-buildable: both spikes install from the registry and `vite
  build` with zero CDN runtime references; built bundles served fine via
  `vite preview` (curl-checked, HTTP 200).
- Measured: cm-remark 761,082 B raw / 255,150 B gz (JS) + 1.5 KB CSS;
  milkdown 647,381 B raw / 199,964 B gz (JS) + 16,476 B CSS.
- Rejected on license: BlockNote (MPL-2.0 core, commercial XL tier) — not
  permissive, per the ticket constraint.

## 8. Evidence index

| Claim | Artifact |
|---|---|
| 60/60 checks pass (cm-remark) | `spike/cm-remark/test/crosscheck.mjs` run log in §3.1 (re-run: `npm run crosscheck`) |
| 59/59 byte-equal (milkdown, real `posAtDOM`) | `spike/milkdown/test/crosscheck.mjs` |
| JS canonicalizer ≡ Rust storage | both crosscheck harnesses, `canon:*` rows |
| Multibyte char-count semantics | `test/run.mjs` in both spikes (astral/ZWJ/combining/flag/CJK cases) |
| Overlay + drifted rendering | `applyHighlight`/`applyDriftNotice` tests + browser demo §3.3 |
| PM↔source bridge viability (spec note) | `spike/milkdown/src/lib/bridge.mjs` + `test/run.mjs` (1,379 chars, 0 problems) |
| Bundle sizes / builds | `dist/` in both spikes; §7 |
| Candidate API evidence | links in §2 |
| No `@milkdown/svelte` | npm registry check 2026-08-25 (React/Vue exist at 7.22.1) |
