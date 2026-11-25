## Result
The web UI has Docs: the markdown git sees in the project, as a tree with a filter, with relative links, images, headings and `<a id>` fragments that work, ticket ids as chips, folder pages, and a read-only page for any other git-visible file. It refreshes by itself and is in ⌘K. `[docs] exclude` in `.ticket/config.toml` hides from the tree.

- Core: `crates/ticket/src/docs.rs`. `list`, and `read`, the one answer to "may this path be read"; no store, no lock. TCK-2gjd and TCK-pk5y build on it.
- Routes: `crates/ticket/src/server/docs.rs` (`…/docs`, `…/docs/file`, `…/docs/raw`); git and the file reads run without the project mutex. The byte headers are the asset route's own code, shared.
- SPA: `routes/ProjectDocs.svelte`, `components/projectDocs/`, `lib/docLinks.ts`, `lib/projectDocs*.ts`. The renderer's new parts are behind `RenderDocumentOptions.page`; ticket texts never set it.
- SPEC 0.9.77. No CLI, markdown format or schema change.

## Decisions
### Phone layout for Docs below 960 px
As the spec proposed; not in the mockup, so please look at it. Undo cost: low (one width in `routes/ProjectDocs.svelte`). Source: spec, proposed by the agent

### A document with over 8,000 table cells is shown as source
One 638 KB table froze the page for about 7 s twice: the table parser's time grows with the square of the cells. The largest document here has about 400. Chose a limit over lowering 1 MiB for every document. Undo cost: low. Source: my call

### The 1 MiB limit stays
Measured in Chromium: SPEC.md 130 ms, 638 KB of mixed prose 213 to 278 ms, 1 MiB 327 to 366 ms. Undo cost: low. Source: spec, to check while building

### No link menu on ticket chips in documents
The mockup draws a ▾, but the menu links the ticket the text is on, and a document is no ticket. Undo cost: low. Source: my call

### A path in another case, and a visible symlink to ignored files
Git on a case-insensitive disk lists `Docs/a.md` for `docs/a.md` and misses that it ignores it, so the real spelling must be listed as well. A symlinked document is listed only if its target may be read. Undo cost: low. Source: my call

### Folders start folded
Opened ones are remembered; the open page's own folders always show. Undo cost: low. Source: my call

### Folder pages list subfolders too
Else a folder with only folders in it is an empty page. Undo cost: low. Source: my call

### Excluded documents are hidden from ⌘K and folder pages too
A folder that holds only excluded documents lists them when opened from a link. Undo cost: low. Source: my call

### Documents come before the ticket rows in ⌘K
As the mockup; the ticket rows then get the heading Tickets. Six documents at most. Undo cost: low. Source: mockup

### Reference links and footnotes render in documents
Common in project markdown; ticket texts still show them as before. Undo cost: low. Source: my call

### Small ones
Front matter shows without its `---` lines. A fragment that matches nothing is tried in lower case. ↗ only on http(s) and `//` links. Breadcrumb parts without a folder page are plain text. Source: my call

## Left out
- Documents dense in headings and list items: 638 KB of 6,400 headings and 13,000 items takes about 1.5 s. Not realistic, not guarded.
- Seen, not changed: in ticket texts the source positions of wrapped list and quote lines, padded inline code, and multi-line code inside a list or quote are off. Fixed for documents only, since ticket texts must render as today.
- Seen, not changed: `lib/steady.ts` treats an initial undefined as "nothing yet", so `.value` is null then.

## Checked
- `just check`: 1,330 SPA tests, 1,702 Rust tests. `cargo test --features embeddings`: 1,756. `just e2e`: 356 passed, 4 skipped (the release-only ones). `just e2e-release`: 9 passed, 1 skipped (CI only); `docs.spec.ts` against the release binary passes too.
- Every row of the spec's path rule has a test; the refusals compare equal.
- All 741 markdown files of this repo render with every source character mapped (a one-off sweep; a smaller one is a test).
- `remark-frontmatter`: initial JS 234.1 → 245.1 KB gzip for the whole ticket (budget 300).
- Light, dark, phone, folded sidebar and ⌘K looked at against the mockup. The Vite dev server answers `/TCK/docs/*.md`.
- Not covered: Safari and Firefox, a real phone, Windows paths.
