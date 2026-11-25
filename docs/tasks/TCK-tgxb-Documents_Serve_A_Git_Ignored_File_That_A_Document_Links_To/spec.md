# Plan

Scope is decided (q-pfew4p4): any linked file. Nothing here changes the CLI, the storage or the mirror.

## 1. The rule

Reading gets one exception to rule 4 of the path rule (`docs.rs` module docs). A request may name the document it comes from (`from`). Then a path also passes when **git lists it as an ignored file** and **that document links to it**.

- **`from` must be a document**: it passes today's rule on its own (git-visible, never by this exception), is `.md`/`.markdown`, UTF-8 and at most 1 MiB, that is, one that is rendered. So there are no chains: an ignored document's own links open nothing. What counts is the file on disk now, uncommitted edits included. `[docs] exclude` does not matter.
- **`from` is only looked at when the plain rule refuses.** For a visible path it changes nothing, whatever it is.
- **Ignored, as git says it**: `git --literal-pathspecs ls-files -o -i --exclude-standard -z -- <paths>`, compared byte for byte like today's `LS_FILES` call.
- Rules 1, 2, 3 and 5 hold unchanged. A symlink's target passes the same rule 4: git-visible, or ignored and linked by the same document. So a visible symlink still does not open an ignored file that the document does not link to.
- Everything else stays refused, with the same 404 and the same body (`not_readable`, text unchanged): no `from`, a `from` that is not a document or does not link there, a missing file.
- **Order**, so that nothing is learned about files that are not linked: rules 1 and 2 → git on the asked path → `from` and its links (text only) → git's ignored list → disk.

Not covered, as today: files in a git repository of its own or a submodule. Git names only the folder (tried: `repos/foo/R.md` in an ignored clone lists `repos/foo/`).

### Why `from`, and not an index of all links

With `from` a request reads one document. An index would have to follow every edit of every document. The cost: the URL of an ignored file works only with its `?from=`. A copied link keeps it.

## 2. Links of a document: new `crates/ticket/src/doc_links.rs`

Pure: `linked_paths(doc_path, text) -> BTreeSet<String>`, the project paths that the document's links and images lead to.

- Parser: **`pulldown-cmark` 0.13** (`default-features = false`; MIT, rust-version 1.71). There is no markdown parser in the crate; `questions/images.rs` is a line scanner that knows no reference links. Options on: tables, footnotes, strikethrough, task lists, YAML front matter.
- Counted: inline and reference links and images. Not counted: code spans and fences, raw HTML (the page shows it as text), front matter, definitions that nothing uses.
- Resolution is `spa/src/lib/docLinks.ts` exactly: trim; scheme and `//` are external, except `main.rs:12`; cut `?` and `#`; percent-decode all or nothing; a leading `/` is the root; above the root is none. A link also yields its path without a line suffix (`:12`, `:12-20`). An image does not.
- One fixture pins both sides, as `asset-refs.json` does: `spa/tests/fixtures/doc-links.json`, rows `{doc, source, paths}`. The Rust test runs `linked_paths`; the vitest one renders `source` and collects what its links and images resolve to.

## 3. `docs.rs`

- `open` takes `links: Option<&BTreeSet<String>>`; its `lists(spelling, name)` is "git lists it, or (`links` has `name` and git lists it as ignored)". `locate` and `take` stay.
- `read_from(root, task_dir, path, from: Option<&str>) -> DocFile`: the plain rule first; on its refusal, and with a `from`, the exception. `DocFile` gets `linked_from: Option<String>`, set only when the exception let it through. `read` is `read_from(.., None)`: comments, saving and creating keep using it, so an ignored file cannot be commented on, edited or created.
- `ignored_links(root, task_dir, file: &DocFile) -> Vec<String>`: those of its linked paths that the exception lets through, sorted. Only paths that are regular files outside the reserved places are asked about (a folder as a pathspec lists all below it). Two batches, git-visible and ignored, split so that no argument list exceeds 128 KiB. No such path: no git call. A git failure gives an empty list.

## 4. Wire

- `GET …/docs/file` and `GET …/docs/raw` take an optional `from`. Given twice or not decodable: 422, like `path`.
- `docs/file` of a document: `ignored_links: [path]`, left out when empty. `PUT` and `POST …/docs/file` answer it too.
- `docs/file` of an ignored file: `linked_from`, and for markdown **no `content`, `comments` or `edit_refused`**. The page then shows it as a file, as it does a document over 1 MiB.
- `docs/raw` serves it under the unchanged headers and ETag (sandbox included).

## 5. Web UI

- `DocIndex` stays. `resolveDocLink`, `resolveDocImage`'s caller and `docPage` get the open document's `ignored_links` as a set; the document view, the folder README and the editor preview pass theirs. In the preview that is the saved document's: a link just typed opens after the save.
- A path in that set: image → `docRawUrl(code, path, from)`; link → `docHref(code, path)` + `?from=<document>`, `file: true`. This is tested before "markdown that is not listed is broken", so an ignored markdown file opens and a missing one stays marked. All other URLs stay as they are.
- `routes/ProjectDocs.svelte` reads `from` from the query, passes it to `ProjectDocsFile` and has it in the `{#key}`. The query key, `docFile`, `docRawUrl` and so Download and the viewer carry it.
- The file page's note: "Git ignores this file; <document> links to it", the name a link back.

## 6. Documents

- **SPEC §7**: "What can be read" (the exception, and **the accepted risk**: documents can be edited over the same boundary, so whoever passes it can write a link to an ignored file such as `.env` and read it; with `allowed_hosts` that is everyone the tunnel lets in), "Path rule", "Wire", "Links"; the next SPEC version with its changelog line. README "From a phone" promises that "what git ignores stays unreadable": that sentence must go, and say the exception instead.
- `docs.rs` module docs (rule 4, "a visible link cannot open an ignored file", "never looked up on disk"), the git callers list in `mirror/git.rs`, ARCHITECTURE (module map, the new dependency), CHANGELOG.

## 7. Tests

- **`engine/docs.rs`**: ignored and linked opens (image, text, `.md`, with a space and non-ASCII name, reference link, `/`-rooted, `:12`); not linked, linked only in a code span or fence, linked only from another document, `from` missing / ignored / a folder / not markdown / over 1 MiB / not UTF-8: all the one refusal. Linked but `.git/config`, `.ticket/config.toml`, the task dir, `..`, a symlink to outside: refused. Symlink to an ignored file: refused unless the document links to the target too. Other case: refused. File in a nested repository: refused. Over 16 MiB: 422. `ignored_links`: exact list; a linked folder and a missing file are not in it.
- **`server/api/docs.rs`**: extend `a_refused_path_reads_the_same_whatever_is_there` with `from` variants (same body); `file` and `raw` with `from`; ignored markdown has no `content`, `comments`, `edit_refused`; `PUT` and a comment `POST` on it are 404; no git: 404.
- **vitest**: the shared fixture; `docLinks` (ignored markdown opens, missing one is broken); the file page's note.
- **e2e**: `docsFiles.ts` gets an ignored image and an ignored file. Image shows, link opens, reload and Back work, Download works; the existing `secret.md` link in `guide.md` is git-ignored and linked, so its assertions in `docs.spec.ts` "broken links show before a click" change: it opens now, `gone.md` stays broken, and the "one body for all refusals" part stays as it is (those requests have no `from`).

## Cost, measured here 2026-11-25

`ls-files -o -i` with literal paths: 16 ms for 10, 22 ms for 496 (all of `research-review`'s screenshots), 20 ms for 400 missing. One folder among the paths: 132 ms, hence the file check. So a document with links to other files costs two more git calls on each read (about 30 to 40 ms), and a file served by the exception takes three or so git calls instead of one (the path, `from`, the ignored list). The parse is not measured (largest document here is 638 KB, in another project); check it with that one.

## Decisions I took (debatable first)

1. **An ignored markdown file shows as a file, not as a document**: no rendering, comments or editing. It keeps "reading only" and "no chains" simple. Rendering it is easy to add later.
2. **`from` instead of an index** (§1).
3. **Nested repositories stay closed**, although a link may lead there: git does not list their files as ignored.
4. **A new dependency** rather than a hand-written scanner: what counts as a link decides what can be read.

## Out of scope

Links in ticket texts; ignored files in the tree, the list, the filter or search; a setting to turn it off.

## Definition of done

`just check`, the embeddings leg, `just e2e`; the perf leg as `docs.rs` reads get slower. Then un-ignoring by name in `research-review/.gitignore` can go: back to `/repos/` and `/screenshots/`, and every image of the reports shows.
