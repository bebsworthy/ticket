## What is built

1. **By meaning in ⌘K.** A query of two words or more (8+ characters) gets a last section after ids, commands, text and "By id": `By meaning`, the closest tickets of the page's project that no other section lists. It is its own flight, started after the text search, and never delays or reorders the rows above it; Enter's first-row and stale-row rules do not change, and rows of an older query never outlive the next landing.
2. **`GET /api/projects/{CODE}/similar?q=&limit=`** — read-only. `{engine, reason, rows, shown, total, stale}`.
   - `engine: "embeddings"`: rows `{id, title, status, score}`, best chunk cosine, a floor, ties by id. `reason: null`.
   - `engine: "fts"`: ranked matches of any of the words, rows `{id, title, status, snippet}`, no score, and why: `not_compiled`, `model_missing`, `index_missing`, `engine_failed`, `busy`.
   - `GET …/tasks/{id}/similar` gains `reason` on its FTS answers (also `ticket_not_indexed`).
3. **`GET …/index`** (engine, model, counts, running job) and **`POST …/index`**: download the pinned model if it is missing and build this project's index, in the background. No other request downloads. A build without the feature answers `available: false` and refuses the POST.
4. **Fallback is visible** in the palette and the similar panel: what is missing and the one button (`Enable similarity` / `Build index` / `Update index` / `Try again`), progress, failure. A build without the engine says so, without a button.
5. **Freshness.** When the model is on disk, `ticket serve` keeps the index of every project it serves (registry + boot) fresh: one background thread, quiet period after the last commit (own or external, seen by `ChangeProbe`), one project at a time, batches of 16 tickets per transaction, no transaction held while embedding, half duty cycle. Unchanged chunks keep their vectors. Old-schema or unreadable projects are skipped, never migrated. `TICKET_AUTO_INDEX=off` turns it off (the button still works).
6. The loaded model stays warm in the server, loaded lazily, off the async runtime; at most two queries hold a slot.

## Invariants

- Writes never embed; `ticket index build`, the CLI tree, help and markdown output do not change. No new dependency.
- Index writes touch only `embeddings`/`embeddings_state`; no revision, mirror or git file moves, and an index write is announced to no open browser (the project feed's watcher knows the index and does not call it an unattributed commit).
- A row is written only if the ticket is still live at the embedded revision, so a concurrent `index build` or edit is never overwritten by older vectors.
- Shutdown never waits for a download or a build.

## Tests

Server: route shapes and reasons in both builds, guard, no download without the POST; feature-on with the fixture model: query ranking, warm reuse, download via a loopback server, sha failure, retry, background build after a CLI write, no `gap` frame, opt-out, old schema skipped, tables only. SPA: section order, dedupe, stale rows, slow flight, notice states. e2e: palette and panel on the default build, mocked engine states.

ADR 0006 records the freshness design.
