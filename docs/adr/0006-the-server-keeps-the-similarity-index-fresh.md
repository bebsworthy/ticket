# ADR 0006: The server keeps the similarity index fresh

- **Status:** accepted (TCK-1qaa). Amends ADR 0002 §3: the index is no longer refreshed by
  `ticket index build` alone. The model pin and the storage of ADR 0002 stay.
- **Date:** 2026-11-24
- **Ticket:** TCK-1qaa

## 1. Context

ADR 0002 made the index a cache that commands report on and never refresh (GATE-3 also keeps
it out of the ticket rows, the mirror and the change feed). In practice nobody ran
`ticket index build`: two projects had an index, every row of it was months stale, and the
model itself was lost with a move to another home directory. The similar panel fell back to
title matches and did not say so.

A typed query needs the model at request time too, so a server that answers one has it loaded.

## 2. Decision

1. **Writes and commands stay as they are.** No CLI command embeds or downloads, other than
   `ticket index build`.
2. **`ticket serve` indexes in the background**, in builds with the `embeddings` feature, for
   every project it reaches, once the model is on disk. That includes a project that never had
   an index: the server creates the two tables, as `index build` does.
3. **The server downloads the model only when asked**: `POST /api/projects/{CODE}/index`, the
   button in the palette and in the similar panel. It is behind the `Host`/`Origin` check.
   Queries and background work take the model as they find it and verify it against its pins.
4. **GATE-3 holds for the server's writes.** Only `embeddings` and `embeddings_state` change;
   no revision, mirror file, git state or project event does. The project watchers tell an
   index-only commit by fingerprint (`IndexPrint` in `server/events.rs`) and announce nothing.
   The cross-project feed compares less and sends its `project` frame, once per batch.
5. **It stays out of the way.**
   - A project is indexed after 2 s without writes, or 30 s after the first of them.
   - No transaction is open while a text is embedded. Sixteen tickets are written at a time,
     and a ticket that moved meanwhile is skipped and done again.
   - After each chunk it rests four times as long as the chunk took (100 ms at most), and a
     query goes first.
   - One thread, one project at a time. Shutdown waits for the chunk being embedded, 1 s at
     most, and for nothing else.
   - A project that is not at this build's schema, or that cannot be read, is skipped and
     never migrated. A failure is retried after 60 s.
   - It and a concurrent `ticket index build` write the same rows from the same input, so
     whichever comes last changes nothing.
6. **`TICKET_AUTO_INDEX=off`** turns the background work off. The button still builds. Any
   other value is an error when the server starts.

## 3. Consequences

- A world without the model in `TICKET_EMBED_MODELS_DIR` (tests, e2e, `just dev`) does no
  indexing at all.
- The loaded model stays in memory. Measured on an M-series Mac, release build, 265 tickets
  and 2943 chunks: 14 MB resident before, 120–155 MB after; the first query 65 ms (with the
  load), later ones 4–5 ms.
- ONNX Runtime uses every core and fastembed has no setting for fewer. The rests bring a first
  full build from about 800 % to about 330 % CPU, for 58 s instead of 23 s. Afterwards a write
  costs its own chunks, and unchanged texts reuse their stored vectors.

## 4. Rejected

| Alternative | Why |
|---|---|
| Embed inside the write | slows every write, loads the model in the CLI, and a failing model would fail the write |
| Download when the server first needs the model | a 23 MB fetch nobody asked for; the only network use stays an explicit action |
| A cron job or `ticket hook` | one more thing to remember, per machine |
| A second process at low priority | a lifecycle to own for a cache that takes seconds |
| `ort` as a direct dependency, for a thread cap | a new dependency pinned to fastembed's exact release candidate |
