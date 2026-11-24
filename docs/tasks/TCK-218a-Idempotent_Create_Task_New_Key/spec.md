# Idempotent create: `task new --key <K>`

An agent that retries a timed-out `task new` must not create a second ticket.

## Contract

- `ticket task new <title> --key <K>`: in this project, when a ticket was already created with key `K`, nothing is created. The existing ticket is returned as it is. Exit 0.
- **Validation** (before anything is read or written, exit 1): 1 to 200 characters, no control characters (so one line), no leading or trailing whitespace. Opaque, compared byte for byte (case counts).
- **A hit is decided on the key alone.** The call's title, status, theme, release and parent are not applied and not checked against the project (a theme or parent that has gone since does not fail a retry). Syntax is still checked (`--status` must be a status, the API title non-empty). Never an update. No advice, parent message or change event. A title that differs from the ticket's is named in the note: it is either a rename since, or a key used twice by mistake.
- **Output, create:** unchanged. With `--key`, `--json` adds `key` and `created: true`; without it the JSON is byte-identical to before.
- **Output, hit:** id on line 1, blank line, `nothing created: <ID> already has key "<K>"; this call's title and options were not applied` (plus ` (title given: "<T>")` when it differs), blank line, the ticket. `--json`: `created: false`, the existing `id` and `ticket`.
- `task <ID> --json` (and the API detail) carries `key` (string|null). Markdown show does not.
- **Soft-deleted ticket:** still holds its key. A hit returns it (a retry does not undo a human's delete) and the note ends ` — it is deleted (restore: ticket task <ID> restore)`.
- **Purged ticket:** the key goes with it; the next `--key K` creates.
- **Where:** database only, new table `ticket_keys(key PRIMARY KEY, ticket UNIQUE)`, schema 23, no backfill. Not in the mirror: the case is a retry on the same machine, and a key in the front matter would be a storage contract change plus a merge case (two clones, one key). Limit: keys are per database. Agent worktrees that share the main checkout's database share keys; another clone, a `TICKET_WORKTREE=local` worktree and a rebuilt database do not see them. Keys never expire.
- **Races:** the lookup and the insert are in the one `BEGIN IMMEDIATE` create transaction (and the CLI/API hold the mirror lock), so concurrent creates with one key give one ticket; the others get the hit.
- **A refused create records no key** (same transaction).
- **Crash between DB commit and mirror write:** the retry finds the key and regenerates that ticket's mirror, through the normal guard, so it also heals the window. Like any mutation of that ticket, a mirror conflict on it is a warning and exit 2.
- **API:** `POST /api/projects/{CODE}/tasks` takes `key` (string or null), create-only like `parent`; HTTP 200 on a hit. PATCH does not know it.

## Tests

Store (hit, race over two handles, refused create, purge, soft delete, validation), CLI (output, JSON, differing fields, gone theme/parent, concurrent processes), crash row (DB commit vs mirror), API, migration matrix, help golden.
