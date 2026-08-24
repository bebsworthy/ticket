# Spec — SSE change feed

Reference: SPEC §7 (SSE + fallback), Q-028.

## Event model

```jsonc
// SSE `data:` payloads, one per change
{ "type": "task",     "id": "TCK-0042", "rev": "e0f5aa42", "kind": "updated|created|deleted|restored" }
{ "type": "comment",  "id": "c-000123", "ticket": "TCK-0042", "kind": "…" }
{ "type": "question", "id": "q-000045", "ticket": "TCK-0042", "kind": "answered|resolved|…" }
{ "type": "theme" }  { "type": "link", "ticket": "TCK-0042" }
{ "type": "sync",    "summary": { "conflicts": 1 } }   // after ticket sync runs
```

Payloads carry identity, not content — clients refetch the resource (or rely on
their cache) via normal GETs. Simple, and makes gap-recovery trivial.

## Sources

1. **Same-process writes:** store layer gains `emit(event)` (a `Mutex<Vec<Sender>>`
   / `tokio::sync::broadcast` channel behind a plain-Drop hook). Called inside
   the post-commit section of every mutation helper — CLI and server share it;
   CLI runs without subscribers (channel absent → no-op).
2. **Other-process writes (CLI while server runs):** a per-`Store` watcher task:
   every 250 ms, `PRAGMA data_version` on a dedicated read connection — bump ⇒
   someone else wrote ⇒ reconcile: `SELECT id, revision, modified_at FROM
   tickets WHERE modified_at > last_seen` (+ comments/questions cheap max-id
   sweep) ⇒ emit synthetic events. `data_version` is cheap (no table scan);
   250 ms is well under the ~1 s acceptance bar.

## Endpoint

- `GET /api/events` (`X-Ticket-Project` respected) → `text/event-stream`,
  `Cache-Control: no-cache`, heartbeat comment every 15 s (keeps proxies alive),
  initial `hello` event with current `max(modified_at)` snapshot tag.
- `Last-Event-ID`: server assigns monotonically increasing ids from a counter
  table; on reconnect, client sends last id → server replays from an in-memory
  ring buffer (last 1000) **and** triggers a reconcile sweep (covers gaps older
  than the buffer).
- Backpressure: broadcast channel capacity 256; slow client gets `ev: gap` +
  reconcile nudge instead of unbounded buffering.

## Client fallback (SPA side, lands with TCK-0023 wiring)

`EventSource` failure/close-after-retries → setInterval refetch of the active
view (10 s) + banner "live updates paused". All views already render from
fetch-on-mount, so the fallback is only about freshness, not correctness.

## Tests

- Integration: spawn server, open SSE with a recorder client, run CLI writes
  (subprocess) + API writes; assert event sequence, ordering per ticket,
  heartbeat presence; 100 rapid writes → no loss (client replay+refetch logic
  exercised in the SPA mock).
- Reconnect with `Last-Event-ID` mid-stream (kill connection between events).
- `data_version` poller: no events when idle (CPU ≈ 0), events ≤ ~300 ms after
  external write.
