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
/// `status_history` column); migrations are append-only, so this only
/// ever grows.
pub const STORAGE_SCHEMA_VERSION: u32 = 11;

/// Per-file size cap for task assets (TCK-0086, SPEC §5.3): 16 MiB, chosen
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
