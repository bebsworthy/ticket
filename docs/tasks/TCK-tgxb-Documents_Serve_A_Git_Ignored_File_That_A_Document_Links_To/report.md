## Result

A git-ignored file is served when the document the request comes from (`?from=`) links to it: images show, links open its file page, Download works. Nothing else that git ignores is served, and the refusal is the same 404. SPEC 0.9.87 §7 states the accepted risk (q-pfew4p4).

- `doc_links.rs` (new, `pulldown-cmark`): what counts as a link, pinned to the web UI by `spa/tests/fixtures/doc-links.json`.
- `docs.rs`: `read_from` (the exception), `ignored_links`.
- Such a file is read only: no rendering, comments, editing or listing, markdown too.

## Decisions made on the way

- `[x](main.rs:12)` without a folder does not count: the page shows no link there (the renderer drops it), so the plan's exception for it had no effect.
- `resolveDocImage` refuses a scheme or `//`, as links do.
- Doubtful constructs do not count, on the safe side: `[^x](…)`, a shortcut reference followed by `[`, a link glued to a written-out URL.
- Accepted: a few rare forms count although the page shows no link (an indented or HTML line right under a table, a definition right under an empty task item). It widens what is a link, not who can write one; CONVENTIONS lists them.
- A file that appears after the document was loaded needs the document loaded again.

## Cost

A 625 KB document with 800 links to ignored files: 59 to 97 ms, against 12 to 18 ms with external links only. A small one: about 25 ms.

## Checked

`just check`, the embeddings leg, `just e2e` (393), the perf leg (13; `perf_adopt_all` missed its ceiling once under load and the unchanged code did as well). 4,362 real markdown files: the Rust side and the web UI agree on all of them.

Not done here: `research-review/.gitignore`, which is not in this commit.
