# Plan

Which files: git-visible markdown minus an exclude list (q-settjk2, approved 2026-11-25).

## Measured (2026-11-24, 7 local projects, git subprocess time included)

| Project | git-visible files | markdown | list markdown | check one path |
|---|---|---|---|---|
| ticket | 1,802 | 171 | 15 ms | 9 ms |
| agentfarm | 6,708 | 147 | 30 ms | 9 ms |
| legalcraft | 3,306 | 77 | 24 ms | 9 ms |
| brawler | 2,729 | 175 | 22 ms | 11 ms |

Task dir excluded. Relative links in them: about 5,000 point to a git-visible file, 295 into the task dir, 129 to a directory, 70 to an ignored file, 420 to nothing (354 of those in one project). Fragments: about 1,270 match a GitHub heading slug and **1,093 match an `<a id>`/`<a name>`** (all in legalcraft, which also has 103 `<br>` and 98 `<img>`). 4 match nothing. Largest document: 638 KB.

Counts come from a regex script, not a parser: good for proportions.

## 1. Which files (core: new `crates/ticket/src/docs.rs`)

No CLI here, but TCK-2gjd will use the same core, so it does not live in `server/`.

- **List:** `git ls-files -co --exclude-standard -z -- ':(icase)*.md' ':(icase)*.markdown'` in the project root, through `mirror::git::run_plain` (no lock: it only reads). Then drop the task dir, `.ticket/`, entries that are not a regular file on disk (deleted but tracked, submodules, nested repositories), duplicates (a merge conflict lists each stage) and names that are not UTF-8.
- **A subdirectory project** works as is: git lists below its cwd, with paths relative to it.
- **Exclude list:** a new optional `[docs]` table in `.ticket/config.toml`, `exclude = ["crates/ticket", "fuzz/seeds"]`. Each entry is a git glob pathspec, passed as `:(exclude,glob)<entry>`; a folder name covers what is below it. Read from disk on each list (`read_config`), so no restart is needed. It **hides from the tree only**: an excluded document still opens from a link. It is not access control. A pattern git refuses is an error that names the entry.
- **Without git** (no work tree, no git binary): `available: false` with the reason, and the page says so. No plain walk: it would show ignored files.
- **Worktrees:** the served root is the main checkout. An agent's uncommitted work in a worktree is not shown.
- `title`: the first `# ` heading in the first 8 KiB, outside front matter and fences; else null.

## 2. May this path be read? (same module)

One function, used by every read, and by TCK-pk5y later:

1. Refuse an empty path, an absolute one, NUL, `\`, and any `.`, `..` or empty segment.
2. Refuse the task dir, `.ticket/` and any `.git` segment.
3. Canonicalize; the result must be inside the canonical root and a regular file. If it differs from the asked path (a symlink), apply 2 and 4 to the target too: a tracked link must not open an ignored file.
4. Git must list **exactly** that path: `git --literal-pathspecs ls-files -co --exclude-standard -z -- <path>`, compared byte for byte (a directory prefix or another case does not count).
5. At most 16 MiB (as assets).

Every refusal of 1 to 4 is the same 404, so the answer does not tell whether an ignored file exists.

**What this widens:** with `allowed_hosts` (TCK-vrm8), whoever reaches the server can read every git-visible file, not only tickets. A tracked `.env` is git-visible. Say both in SPEC §7 "Request boundary" and next to `allowed_hosts` in the docs.

## 3. Routes (`server/docs.rs`, mounted in `project_router`)

Read-only. The path travels as `?path=`, percent-encoded. The project mutex is held only to copy `root` and `task_dir`: git and the file reads must not block the board.

- `GET …/docs` → `{available, reason?, task_dir, files: [{path, title, size, stamp, excluded}]}`, sorted by path. `stamp` is opaque (mtime in ns and size). Excluded documents are included with `excluded: true`, so that the SPA can resolve links to them.
- `GET …/docs/file?path=` → `{path, title, kind, mime, size, stamp, hash, content?}`. `kind` comes from `assets::detect_mime` + `AssetKind::from_mime`; `hash` is `hashes::file_hash` of the bytes (TCK-pk5y needs it); `content` only for UTF-8 markdown up to 1 MiB.
- `GET …/docs/raw?path=` (`&download=1`, `&remote=1`) → the bytes, with the headers of `asset_response_headers` and the ETag of the asset route. Share that code, do not copy it.

**`static_handler` (`server/mod.rs`)** answers 404 to an unknown path with an extension, so a reload of `/TCK/docs/docs/SPEC.md` would break. Serve the index for `/<segment>/docs/…` whatever the extension. The Vite dev server must do the same: check it.

## 4. Links (`spa/src/lib/docLinks.ts`, pure, unit-tested)

`resolveDocLink(docPath, href, index)`; `index` is the list above. Percent-decode the path, split off `?` and `#`, resolve against the document's folder (a leading `/` means the project root), then:

| Target | Result |
|---|---|
| Has a scheme, or starts with `//` | As today: new tab, `safeUrl` |
| `#x` alone | Scroll in the page |
| A document of the index | `/<CODE>/docs/<path>#x`, in the app |
| `<task_dir>/<CODE>-<suffix>-…/…` | The ticket page |
| Elsewhere in the task dir | Marked broken |
| Folder that holds documents | Folder page (§6) |
| Ends in `.md`/`.markdown`, not in the index | Marked broken (text stays, title says "not found") |
| Above the root | Marked broken ("outside the project") |
| Anything else | The file page. `path:12`, `path:12-20` and `#L12` drop the line |

A non-markdown file is not checked in advance: its page says "not found" when the server refuses it. Links are real `<a href>`s: a plain click routes (`isPlainClick`), ⌘-click opens a tab. An image resolves the same way to `docs/raw`; one that fails to load shows its alt text. Remote images keep their click-to-load.

## 5. Renderer (`lib/markdown/render.ts`)

All opt-in through `RenderDocumentOptions`, so ticket texts render as today.

- A broken link is grey, with a dashed red underline and a ⚠, so it shows without hover; the title says why. An external link gets a ↗. The two signs are CSS, not text, so they add no leaf.
- `resolveLink(href)` and `resolveImage(src)` hooks; the option sits beside `assetUrls`.
- **Heading ids**, GitHub style: lower case, punctuation dropped, spaces to `-`, duplicates `-1`, `-2`. Ids get a prefix in the DOM (`doc-…`) so that no document can name an element of the app; the fragment lookup adds it.
- **`<a id="x">` / `<a name="x">`** in raw HTML become scroll targets. The raw HTML itself still shows as text: no markup from a file enters the DOM. An HTML comment and a bare anchor tag show nothing but **stay tracked leaves** (hidden by CSS), because the anchors of TCK-qg4r need every source character mapped.
- `<br>` becomes a line break, with its source kept as a hidden tracked leaf. `<img>`, `<details>` and the rest stay source; a follow-up if it hurts.
- **Front matter:** `remark-frontmatter` (new dependency, YAML only); the node renders as a tracked code block. Today `---` gives a rule and a heading.
- `extractLeaves` knows the new nodes; the existing leaf tests must still find no untracked text.

## 6. Pages

As in the [agreed mockup](assets/docs-pages.html).

- Routes `/:code/docs` and `/:code/docs/<path>`; `Section` gains `docs`, the palette "Go to docs". One `pageKey` per project for all of them, so the tree keeps its scroll and folds.
- Name the code `projectDocs…`: `lib/documents.ts` already means a ticket's description, spec and report.
- **Sidebar** (`Sidebar.svelte`): "Docs" under a new heading "Project", after the Tickets group; Questions, the ticket views and Themes keep their places. Folded, the heading is hidden as "Tickets" is, and a rule above the Docs icon sets it apart. The phone row says "Docs".
- **Wide:** a 272 px tree as a second column beside the sidebar, on Docs pages only; the document in the middle. **Phone:** `/docs` is the tree, a document has a link back to it.
- **Below a 960 px window, use the phone layout for Docs.** Proposed by the agent, not shown in the mockup: at 769 px the folded sidebar and the tree would leave 445 px. Report it as a decision.
- Tree: folders and file names, folded state kept per viewer in `localStorage`; folders holding only excluded files do not show. A filter box over path and title; while it has text, the tree is a flat list of matches, title first, path below.
- Above every page: the path, each part a link to its folder page.
- **Folder page:** its `README.md` or `index.md` if any, then its documents, title first and file name below. Wide, `/docs` is the folder page of the project root, so `README.md` comes first.
- Document: `MarkdownView` with `refs`, so ticket ids become chips. A ticket opened from here goes back here (`Origin`). Above 1 MiB, or not UTF-8: the file page.
- File page: "Read-only file, not in the tree", a Download button and the asset viewer. `AssetViewer` takes a ticket id and an `AssetRow` today; make it take what it needs (name, kind, size, url).
- Palette: a section "Documents", matching path and title, only when the query is not empty.
- **Refresh:** the list is fetched again every 5 s while a Docs page is mounted and the tab visible, and on focus. When the open document's `stamp` changed, its content is fetched again, scroll kept. SSE does not cover these files, and the hub does not learn about them.
- A missing document (deleted, renamed) keeps the tree and says "not found".

## 7. Docs

SPEC: §1 (documents beside tickets; files on disk are the authority), §5.1 (`[docs]`), §7 (routes, pages, request boundary), version and CHANGELOG. ARCHITECTURE: module map, and the rule next to invariant 1. No CLI, markdown format or storage change: `MD_FMT_VERSION` and the schema stay.

## Out of scope

Editing, comments, full-text search, an outline (TCK-tcvx), links from ticket texts into documents, scrolling to a source line.

# Tests

- **Engine (`docs.rs`)**: ignored, untracked, deleted, submodule, conflicted, non-UTF-8; subdirectory project; exclude hides but still opens; no git.
- **Path rule**: `..`, absolute, encoded `..`, `.git/config`, `.ticket/config.toml`, task dir, ignored `.env`, other case, symlink to outside and to an ignored file (both 404), symlink to a visible file (opens), directory, over 16 MiB. The refusals are identical.
- **Server**: the three routes; headers equal to the asset route's; a slow git does not hold up another request to the project; `/X/docs/a.md` serves the index and `/x.js` is still 404; a foreign `Host` is refused.
- **Unit**: `docLinks` table; slugs against GitHub's results (unicode, punctuation, duplicates); every source character still mapped with front matter, comments, anchors and `<br>`.
- **e2e**: open, follow a relative link, a fragment and an HTML anchor, Back; reload on a `.md` URL; a link into the task dir; a broken link; an edit on disk appears; the sidebar entry open, folded and in the phone panel; phone.
- `just check`, `just e2e`, `just e2e-release` (the embedded fallback changed), bundle budget.

# To check while building

- A 638 KB document: time to render. If the page blocks for more than 1 s, lower the 1 MiB limit and report it.
- Bundle size of `remark-frontmatter`.
