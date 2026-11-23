
## As built (2026-11-24)

- SPEC 0.9.47; no Rust, CLI, schema, `LOG_VERSION` or `MD_FMT_VERSION` change. `lib/markdown/embeds.ts` (the pass), `lib/textInsert.ts` (caret, paste, drop), `AssetPicker.svelte`, `AssetViewerHost.svelte` (question page and inboxes). Initial JS 213 KB gzip.
- Inserts use `execCommand("insertText")` so Cmd+Z works; a placeholder swapped while its textarea is unfocused is not undoable.
- Saving or sending a text that still has an upload placeholder asks once. A draft closed meanwhile: the asset just stays attached. A failed upload puts back what its placeholder replaced.
- A former name two live assets share is left out of the embeds: it renders as a plain link or image.
- A mermaid file that does not render falls back to its card.
- A click on an asset image now opens the viewer instead of the lightbox.
- Answers and clarify notes are still shown as plain text, so a reference inserted there reads as markdown source.
- Not covered: paste and drop were tested with synthetic events in Chromium only. A chip can wrap to the next line away from its link.
