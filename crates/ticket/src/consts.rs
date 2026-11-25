//! Cross-cutting constants: version numbers and `.ticket/` layout names.
//!
//! Single definition point: later tickets import from here and never
//! re-declare these values (they appear in `ticket version`, the storage
//! config, and co-change with the golden files). The markdown-format
//! version is the exception: it lives in `render::MD_FMT_VERSION` next to
//! the contract it versions (moved there by TCK-0009, which froze the
//! contract — the goldens co-change rule is about the renders, so the
//! constant sits with them).

/// Storage schema version of `.ticket/` (SPEC §5.1): the `version` field in
/// `config.toml` and the SQLite migration level. `1` since TCK-0002 (schema
/// v1); `2` since TCK-0016 (FTS5 table + backfill); `4` since TCK-0041 (the
/// tickets `priority` column); `5` since TCK-0080 (the `card_rank` column +
/// index; `priority` is orphaned — append-only rules forbid dropping the
/// column, so it stays at its `none` default and no surface reads or writes
/// it); `6` since TCK-0086 (the `assets` table); `7` since TCK-0106 (the
/// questions `revised_at` column); `8` since TCK-0108 (the tickets
/// `status_changed_at` column + backfill); `9` since TCK-0116 (the
/// `parents` table — one parent per ticket, stored on the child); `10`
/// since TCK-0116 (`mirror_parents`); `11` since TCK-0118 (the tickets
/// `status_history` column); `12` since TCK-0128 (the `ticket_aliases`
/// table + the `(created_at, id)` order index); `13` since TCK-0131 (the
/// `discussion_events` log, `discussion_aliases`, the comment/question
/// creation-order columns + the legacy-id backfill); `14` since TCK-0132
/// (`mirror_lines` + `mirror_themes`, the link/tombstone/theme mirror
/// baselines); `15` since TCK-0134 (`mirror_meta` + `mirror_history`, the
/// recorded git state and the earlier generations of each mirror file);
/// `16` since TCK-0137 (`tickets.assignee`, `comments.actor`, the question
/// actor columns); `17` since TCK-0138 (`plan_streams`,
/// `plan_stream_after`, `plan_items` — the work streams); `18` since
/// TCK-stcf (`fts_rows`, the FTS rowid → ticket map that makes a reindex a
/// rowid delete instead of an index scan); `19` since TCK-97av (the rich
/// question columns: `questions.context`, `recommended_option`,
/// `default_option`, `blocking`, `multiple`, `suggestions.detail`); `20`
/// since TCK-sydn (`questions.edited_at`, `edited_by` — the question edit);
/// `21` since TCK-6cbv (`questions.clarify_at`, `clarify_note`,
/// `clarify_by` — the clarify flag); `22` since TCK-5yyv (the
/// `asset_events` log, `asset_aliases`, `asset_names`, the asset version and
/// update columns + the legacy-id backfill); `23` since TCK-218a
/// (`ticket_keys`, the `task new --key` idempotency keys); `24` since
/// TCK-s19b (the status-note index over `discussion_events`, whose v3 lines
/// an older binary cannot read); `25` since TCK-6whs (`tickets.claimed_at`,
/// `lease_ttl`, `lease_expires_at` — the claim leases); `26` since TCK-sscm
/// (`change_marks`, what a reader of `ticket changes` last saw); `27` since
/// TCK-z7vr (`tickets.report`, `report_hash`, the implementation report);
/// `28` since TCK-5mw7 (`comments.doc`, the comments on a report);
/// migrations are append-only, so
/// this only ever grows.
pub const STORAGE_SCHEMA_VERSION: u32 = 28;

/// Earlier generations kept per `(ticket, mirror file)` in
/// `mirror_history` (TCK-0134): a file whose bytes equal one of them (and
/// none of the current rows) is a REGRESSED file — our own older output
/// put back by a checkout, stash or reset — and never auto-imports.
pub const MIRROR_HISTORY_KEEP: usize = 32;

/// The most drifted tickets plus new ticket directories a mutation's
/// pre-flight imports after git `HEAD` moved (TCK-0134, SPEC §5.2.1):
/// beyond it auto-import pauses and the bulk belongs to an explicit
/// `ticket sync` (the cap also bounds a mutation's latency). A constant,
/// not a knob.
pub const MOVE_AUTO_IMPORT_MAX: usize = 25;

/// TCK-5cra, question q-wtwk15p (decided: yes, exempt): may a
/// failing command keep a pending import of the very theme or conflict it
/// names? `true`: a cheap refusal (`theme rename|delete` of an unknown
/// slug, a `theme add` collision, a `sync --keep-*` spec that matches
/// nothing) answers before the import pass only when no pending import
/// could change the verdict; otherwise the pass runs, its import lands,
/// and the command is judged against the imported state (SPEC §10).
/// `false`: those refusals always judge against the database as it is and
/// write nothing — a theme or conflict that only a pending import would
/// produce then needs a `ticket sync` first. Ticket-side imports (the
/// per-ticket import pass, adoptions) have no pre-check and land either
/// way; rolling them back is the question's other answer, still to design.
pub const FAILED_COMMAND_KEEPS_PENDING_IMPORTS: bool = true;

/// A mirror file whose mtime is more than this past its row's
/// `generated_at` is a check-pass candidate after git `HEAD` moved
/// (TCK-0134): git writes mtime = now, our own writes land within the
/// generation second. Only candidates are read and hashed.
pub const MOVE_MTIME_SLACK_SECS: i64 = 2;

/// The birthday budget of hash ids (TCK-0128, SPEC §4.1): a project about
/// to hold its `n`-th ticket draws suffixes of the smallest length `L ≥ 4`
/// with `n² / (2·22^L) ≤` this value (TCK-xm9z) — L=4 up to 342 tickets, 5
/// up to 1605, 6 up to 7529 ([`crate::ids::suffix_len`]).
pub const ID_BIRTHDAY_BUDGET: f64 = 0.25;

/// Per-file size cap for task assets (TCK-0086, SPEC §4.6): 16 MiB, chosen
/// to equal the server's `MAX_BODY` so the CLI and the API accept exactly
/// the same files (parity by construction). The CLI enforces it while
/// reading (path or stdin); the API inherits it from the body cap.
pub const ASSET_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Sanitized-filename cap for task assets (TCK-0086): bytes of the stored
/// `filename` after basename/control-char stripping, truncated at a char
/// boundary. Long enough for descriptive screenshot names, short enough
/// for table cells and URLs.
pub const ASSET_FILENAME_MAX_BYTES: usize = 80;

/// Name of the per-project Ticket directory under the project root
/// (SPEC §5.1). Project resolution (TCK-0003) walks up looking for it;
/// the storage layer creates it on open.
pub const TICKET_DIR_NAME: &str = ".ticket";

/// File name of the embedded SQLite database inside [`TICKET_DIR_NAME`]
/// (SPEC §5.1). WAL sidecar files (`-wal`, `-shm`) land next to it.
pub const TICKET_DB_FILE: &str = "ticket.db";

/// The cross-process mirror lock (TCK-0136, SPEC §10): an advisory
/// exclusive `flock` on `<root>/.ticket/ticket.db-mirror.lock` serializes
/// every mirror batch (import → DB write → regeneration) and every git
/// subprocess across processes. Named after the database so the usual
/// `.ticket/*.db*` ignore rule for the WAL sidecars covers it; the file is
/// never deleted (unlinking a flock file races a waiter onto a dead inode).
pub const MIRROR_LOCK_FILE: &str = "ticket.db-mirror.lock";

/// How often a CLI process waiting on the mirror lock prints
/// `waiting for mirror lock held by pid N (…)` to stderr (TCK-0136). The
/// CLI waits indefinitely; this is only the notice cadence.
/// `$TICKET_TEST_MIRROR_LOCK_NOTICE_MS` shortens it in tests.
pub const MIRROR_LOCK_NOTICE: std::time::Duration = std::time::Duration::from_secs(5);

/// The longest a server API request waits on the mirror lock before it
/// answers 409 `ok:false` code `conflict` (TCK-0136): a request parked on
/// the flock holds the per-project mutex, so it must not wait forever.
/// `$TICKET_TEST_SERVER_LOCK_WAIT_MS` shortens it in tests.
pub const SERVER_LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// How long `mirror::git::run` retries a git command that failed on
/// index contention (`<gitdir>/index.lock` — a user's own `git commit` or
/// `status` in the checkout, which the mirror lock cannot see) before it
/// fails with a Conflict naming the lock file (TCK-0136).
pub const GIT_INDEX_LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The purge-propagation log inside the task dir (TCK-0132, SPEC §5.2):
/// `purge <ID> <ts>` / `restore <ID> <ts>` lines, `merge=union`.
pub const PURGED_LOG: &str = "_purged.log";

/// The folder of the document comments inside the task dir (TCK-2gjd, SPEC
/// §4.8). No ticket directory: it is not of the shape `<ID>-<slug>`.
pub const DOCS_DIR: &str = "_docs";

/// The folder of the ticket templates inside the task dir (TCK-e97g, SPEC
/// §4.9). No ticket directory either.
pub const TEMPLATES_DIR: &str = "_templates";

/// The generated question view's file name inside each ticket directory
/// (TCK-h33c: local to each clone — git-ignored by the task-dir block
/// `ticket init` maintains, `project::gitignore::ensure_task_dir`).
pub const QUESTIONS_MD: &str = "questions.md";
