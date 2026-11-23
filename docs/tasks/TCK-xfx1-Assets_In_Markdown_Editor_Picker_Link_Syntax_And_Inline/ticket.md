---
id: TCK-xfx1

title: 'Assets in markdown — editor picker, link syntax and inline embeds on every surface'

status: done
closed: 2026-11-23T23:53:33Z
status_changed: 2026-11-23T23:53:33Z

theme: web-ui

release:

created: 2026-11-16T18:51:44Z

blocks: []

related: []

parent: TCK-2fpe

rank:

assignee: claude-orchestrator
---

# Description

## From the user (epic TCK-2fpe, 2026-11-14)

> 4. **Linking.** Reference an asset from a description, spec, comment or question with correct syntax (a link for non-images — `asset add` currently always prints image syntax); a picker in the editor; stable references that survive renames.
>
> 5. **Embedding.** Inline display inside description / spec / comments / questions (images, SVG, mermaid, HTML preview cards), not just in the assets panel; local-path images in question markdown upload as assets (TCK-vhsa).

## Decided (2026-11-23)
- **q-1dqx34f:** a link alone on its line embeds; a link inside a sentence stays a link with a kind chip.

## Problem

Getting an asset into a document today takes three steps:
1. Upload it in the sidebar.
2. Press "Copy md" (`AssetsPanel.svelte:72-73`). That always gives `![caption](assets/<file>)`, and so does the CLI (`assets.rs:226-229`).
3. Paste the reference by hand.

Paste-to-attach (`Detail.svelte:168-188`, a window-level `onpaste`) uploads the file but inserts nothing. There is no drop target on any editor, and no picker.

Rendering has gaps too. Only images embed: `render.ts:245-276` rewrites `![…](assets/x)` to the byte route. A link to `assets/x.mmd`, `.html` or `.svg` renders as a plain link (`render.ts:214-243`). And the image syntax that the tools print for non-images renders nothing in the SPA, and a broken image on GitHub.

TCK-vhsa (local-path images in questions) is done. It is not part of this ticket.

## Scope

**In:**
- Kind-aware reference syntax, in the SPA and matching the CLI.
- An asset picker on every markdown editor.
- Paste and drop into an editor that upload the file and insert its reference at the caret.
- Inline embeds on every block markdown surface.
- Viewer hand-off from embeds.

**Out:**
- The reference *form* itself. TCK-33rh keeps `assets/<file>` and makes former names resolve (q-zs4442w).
- The CLI `reference` string. That is TCK-4wqq's "reference by kind", so it must agree with this ticket.
- The viewer itself (TCK-97s7).
- Slash menu and `#` autocomplete (TCK-se8x).
- A question composer: the SPA has none (`questionAdd` in `api/questions.ts:34` has no caller).

## Design

**Reference syntax per kind.** TCK-4wqq defines it (`assets::asset_reference`); this ticket must produce the same bytes. Restated here for reference:
- `image` and `svg` use image syntax: `![<label>](assets/<file>)`. Both render on GitHub.
- Every other kind uses link syntax: `[<label>](assets/<file>)`.
- `<label>` is the caption, or the filename when there is none. It is escaped: `\`, `[` and `]` are backslash-escaped, and newlines become spaces.
- `<file>` is percent-encoded for space, `(`, `)`, `<`, `>`, `%`, `#` and `?`. TCK-4wqq adds the encoding to the Rust side; `render.ts:66` already decodes.
- The server is the single source of the reference. TCK-4wqq puts a computed `reference` on every `AssetRow` and on the upload response, and owns `spa/src/lib/assetRefs.ts` `assetReference(row)` (it returns `row.reference`). TCK-sf0w imports it too.
- This ticket adds one function to that module: `referenceWithLabel(row, label)`, the TS twin of `asset_reference` with a chosen label. It is used only when the picker turns a selection into the label. 4wqq's shared fixture (`spa/tests/fixtures/asset-refs.json`, already pinned by a Rust test in `tests/engine/assets.rs`) pins byte parity: `referenceWithLabel(row, row.caption ?? row.filename)` must equal each row's `reference`.

**Embeds.** These are a post-render pass, following the hg07 pattern. The renderer stays synchronous and tracked.
- `render.ts`: when a link or image rewrites through the asset map, it gets `data-asset="<decoded file>"` and the class `md-asset`. These are attributes only, with no text.
- New `spa/src/lib/markdown/embeds.ts`: `hydrateAssetEmbeds(root, { assets: Map<string, AssetRow>, urls, scheme, signal, onOpen }): Promise<string[]>`. It runs after `hydrateDiagrams` in `MarkdownView.svelte:58` and `CommentableDoc.svelte:117`.
- **Embed rule.** An asset link is *standalone* when it is the only non-whitespace child of its paragraph (or of a list item's paragraph). A standalone link embeds. A link inside a sentence stays a link and gets a kind chip. Image syntax always embeds.

| kind | standalone link / image syntax | in a sentence |
|---|---|---|
| image | `img.md-img` (today) | link + chip |
| svg | `img.md-img`, served inline by 4wqq | link + chip |
| mermaid | fetch ≤ 50,000 chars, then `renderDiagram` (97s7 refactor), shown as an hg07 `figure.md-diagram` after the paragraph | link + chip |
| html | a preview card after the paragraph (kind glyph, file, caption, size, all as CSS `attr()`), whose click opens the viewer | link + chip |
| markdown, json, text, pdf, other | a file card, whose click opens the viewer | link + chip |

- No embed adds a text node. Labels come from `data-*` attributes rendered with CSS `content: attr(…)`, and the accessible name from `aria-label`. That keeps the leaf map and the comment anchors valid, the same invariant as hg07.
- The link text itself stays tracked, so selections and anchored comments over it still work.
- A card is placed *after* the paragraph, so the link stays where it is.
- The HTML card does not hold a live iframe. That keeps pages with many mockups cheap.
- Inline hosts (`MarkdownView inline`: question titles and option titles) show chips only, never cards.
- A click on an asset image or card calls the host's `onOpen(aid)`, which opens TCK-97s7's `AssetViewerDialog` (its props as specified there: `{ticketId, assets, index, assetUrls, scheme, onClose, actions?}`) at that asset. In Detail, `onOpen` is 97s7's `openAsset` (the `?asset=` query). The question page and the inbox (`QuestionsInbox.svelte`, so `/q` too) each mount their own lazy dialog with the same props. On `/q` the rows and URLs are the row's own project's. A click on a non-asset image or a mermaid fence keeps the `Lightbox`.
- A click on an asset **link** (in a sentence, or a standalone link's text) keeps the TCK-nmah behavior (q-a513ak4): it opens the byte route in a new tab, which now previews by kind (4wqq). The chip is decoration only.
- Chips, cards and the picker take their label and glyph from TCK-97s7's `lib/assetKind.ts` (`KIND_META`); this ticket adds no kind helper.
- Hosts take a new `assets?: Map<string, AssetRow>` prop next to `assetUrls`. `assetUrls.ts` gains `assetIndex(assets)` beside `assetUrlMap` (`assetUrls.ts:19`). Like `assetUrlMap` after TCK-33rh, it maps current names first and then the former names (`AssetRow.former_names`) of live assets. The detail view, the question page and the inbox already hold the rows (`Detail.svelte:166`, `QuestionPage.svelte:101-108`, `QuestionsInbox.svelte`, which serves both `/:code/q` and `/q`).

**Picker.**
- New `spa/src/components/AssetPicker.svelte`: a bits-ui `Popover` anchored to an "Asset" button.
  - It shows the ticket's live assets, newest first by `created_at` (asset ids are hash ids after TCK-33rh, so they do not order), each with a kind glyph, the filename and the caption.
  - Typing filters them. ↑/↓ and Enter insert, and Esc closes and returns focus to the textarea.
  - "Upload…" opens a file input. The upload inserts on success.
- Insertion goes through one shared helper, `spa/src/lib/textInsert.ts`: `insertAtCaret(area, text, commit)`.
  - It replaces the selection. When the selection is non-empty and the kind uses a link, the selected text becomes the label.
  - It pads with blank lines when an embed-capable reference lands on its own line.
  - It calls the surface's setter (`EditorPane.setDraft`, `composer.text = …`, `questionDrafts[id] = …`) and then restores the caret.
  - The existing Tab handler (`Detail.svelte:637-652`) moves onto it. TCK-se8x reuses it.
- Mounted on:
  - the description/spec source (`Detail.svelte:1433`, in the edit toolbar);
  - the comment composer and thread edit (`CommentableDoc.svelte:519`, `:600`);
  - the question text box (`DecisionPanel.svelte`, `data-testid="q-box-text"`: the answer, note and clarify modes), which the detail page, the question page, the project inbox and `/q` share.
  - On `/q` (TCK-st5d) the ticket belongs to the row's own project, not the route's: the picker's asset list, the upload and the byte URLs all take that project's code.
- It is hidden when the ticket is deleted (`readonly`).

**Paste and drop into an editor.**
- Each markdown textarea gets `onpaste` and `ondrop` handlers (`textInsert.ts`, `attachAndInsert`). With files on the clipboard or in the drop, the handler calls `preventDefault()` and `stopPropagation()`.
- It inserts a placeholder `[uploading <name>…]()` at the caret, uploads through TCK-sf0w's queue (`spa/src/lib/assetUpload.svelte.ts`: its 16 MiB pre-check, and a progress row in the panel), and replaces the placeholder with the response's `reference`. On failure it removes the placeholder, and the error row stays in the panel.
- Unnamed clipboard files use sf0w's naming (`pasted-<stamp>.<ext>`, the extension from `file.type`).
- TCK-sf0w moves `pasteAttach` into the panel and makes it skip editable targets. This ticket adds an early return on `event.defaultPrevented` there too, so nothing uploads twice. Outside an editor, a paste keeps attaching without inserting.
- Text-only paste is unchanged.

## Contract impact

- SPEC §7:
  - **Markdown rendering**: the asset embed rule and its table.
  - **Asset viewer**: it also opens from asset embeds, on the question page and in the inbox. (The panel's kind-aware Copy md is TCK-4wqq's.)
  - **Ticket editor**: the picker and paste/drop insertion.
  - Bump the SPEC version and add a CHANGELOG line.
- No CLI, golden, `MD_FMT_VERSION`, schema or `LOG_VERSION` change *in this ticket*. The CLI reference change and its golden move belong to TCK-4wqq.
- The mirror is untouched. References are plain markdown and still render on GitHub as an image or a link.

## Order and contract numbers

Done: TCK-payc, TCK-4wqq, TCK-5kha, TCK-97s7. What is left: TCK-rcvp → TCK-5yyv → TCK-33rh, then TCK-8n07 in parallel with TCK-sf0w → TCK-xfx1. TCK-rcvp goes first because log lines are never rewritten, so the new asset log should name agents correctly from its first line.

Every ticket takes **the next free number at merge**, never one written in a spec. On 2026-11-23 they were SPEC 0.9.41, `MD_FMT_VERSION` 18 and `STORAGE_SCHEMA_VERSION` 21. This ticket goes last and moves only the SPEC version.

## Acceptance criteria

1. The picker, paste and drop insert `![…](assets/x.png)` / `![…](assets/x.svg)` for image kinds and `[…](assets/x.ext)` otherwise. The bytes equal the server's `reference`.
2. They work in the description/spec editor, the comment composer, the comment edit and the question answer, on `/q` included (the upload goes to the row's own project). The detail page never uploads a pasted file twice.
3. A standalone `.mmd` link renders a diagram, `.svg` an image, `.html` a preview card and `.json` a file card. This holds on the description, spec, editor preview, comments, question context/options and the question page. In a sentence, each renders a link with a chip.
4. Cards open the viewer at that asset.
5. Comment anchors over an embedded link's text still create, resolve and re-anchor. The vitest leaf map reports no mismatch.
6. Filenames with spaces or parentheses round-trip through insert and render.
7. The initial JS budget holds.
8. A reference spelled with a renamed asset's former name still embeds (TCK-33rh's former names).

## Test plan

- **vitest:**
  - `referenceWithLabel` against the shared fixture table.
  - `assetIndex` maps former names; current names win.
  - `textInsert` (selection-as-label, blank-line padding, caret).
  - `render.ts` `data-asset` marking.
  - `hydrateAssetEmbeds` per kind, the standalone rule, inline-host chips only, no text nodes added, and abort.
  - The `pasteAttach` early return.
- **Rust:** none new. TCK-4wqq's `tests/engine/assets.rs` test already reads the shared fixture.
- **Playwright:** a new `e2e/asset-embeds.spec.ts` (`useProject`):
  - Picker insert, paste and drop (`DataTransfer` via `page.evaluate`).
  - The no-double-upload check with `trackWrites`.
  - Embeds on each surface, and a comment anchored on an embedded link.
  - Mobile.

## Gates

- `just check`.
- `cargo test --features embeddings`.
- `just e2e`.
- One commit: `feat(TCK-xfx1): assets in markdown — picker, kind-aware syntax, inline embeds`.

## Risks and open points

- **The kind names and the server `reference`** come from TCK-4wqq.
- **Live editor preview:** embeds fetch `.mmd` text. Use the hg07 300 ms delay while the preview is dirty, plus a per-URL text cache keyed by the asset's sha256.

> File and line references date from 2026-11-16 unless they say otherwise; find the symbol, not the line.
