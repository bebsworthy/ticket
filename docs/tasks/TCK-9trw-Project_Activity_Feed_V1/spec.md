## Goal

Persisted project activity feed v1 — answer "what changed while I was away" (today SSE is fire-and-forget: an in-memory 1000-entry ring, lazily created, seq numbers only; the mirror is a snapshot, not a history).

## Design

**Storage** — new append-only `activity` table, schema migration v5 (`store/activity.rs`; append-only rule, `STORAGE_SCHEMA_VERSION` bump in consts.rs; no backfill — starts empty):

```sql
CREATE TABLE activity (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  at TEXT NOT NULL,
  type TEXT NOT NULL CHECK (type IN ('task','comment','question','theme','link','sync')),
  kind TEXT NOT NULL,
  id TEXT NOT NULL DEFAULT '',
  ticket TEXT,
  summary TEXT,
  actor TEXT            -- reserved for TCK-1znc; NULL in v1
);
CREATE INDEX idx_activity_ticket ON activity(ticket);
```
AUTOINCREMENT over a counters row (counters would surface in list_counters and risk golden/parity surprises).

**Appends** — inside the existing BEGIN IMMEDIATE … finish_tx transactions at all 21 store write methods (8 ticket incl. adopt, 4 comment, 4 question, 3 theme, 2 link). Store-level (not core-level) for atomicity and coverage (adopt_ticket has no emit site today). Kind vocabulary mirrors the SSE contract exactly. `update_ticket` writes one `updated` row with a short diff summary ("status todo→doing") by diffing columns — makes the feed renderable without refetches.

**API** — `GET /api/activity?limit=&cursor=&type=&ticket=` (project-scoped via X-Ticket-Project; SPA-only endpoint precedent: /api/badges). Keyset pagination on seq (`WHERE seq < ? ORDER BY seq DESC LIMIT ?`, default 100 cap 500). Payload mirrors the SSE Change shape + seq/at. SSE stream untouched; the Activity view subscribes and invalidates `/api/activity` on any event + on gap.

**SPA** — new route `/:code/activity` + nav entry, modeled on the Questions inbox (rows, useQuery+projectKey, ageOf times, type tabs). No actor in v1 (column reserved). Unread dot: client-side localStorage or deferred.

**SPEC** — §5.1 table list + append-only/retention sentence; §7 Activity view bullet. No CLI change, no golden churn. Mechanical co-changes: `ticket project --json` schema bumps to 5 (tests assert it); parity twins must produce identical activity rows (exclude `at` from the byte-compare if it flakes).

## Test plan

Store: one test per mutation family (exactly one row, right kind/summary), rollback atomicity, seq monotonicity, adopt/purge logged. API: pagination walk, filters, unknown-param 422, project scoping, sse.rs suite green. SPA: routes.test.ts + activity rendering + feed invalidation edge; e2e create→move→comment shows 3 rows newest-first.

## Risks (defaults)

Write amplification (one indexed INSERT per mutation) → accept, validate on the RELEASE perf leg. Retention → ship unbounded, lazy FIFO prune (~10k) as follow-up (rowids never reused, cursors stable).

## Sizing

L, full-stack; commit series: schema+store / API / SPA view / docs.
