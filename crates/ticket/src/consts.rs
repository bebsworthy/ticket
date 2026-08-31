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
/// it); migrations are append-only, so this only ever grows.
pub const STORAGE_SCHEMA_VERSION: u32 = 5;

/// Name of the per-project Ticket directory under the project root
/// (SPEC §5.1). Project resolution (TCK-0003) walks up looking for it;
/// the storage layer creates it on open.
pub const TICKET_DIR_NAME: &str = ".ticket";

/// File name of the embedded SQLite database inside [`TICKET_DIR_NAME`]
/// (SPEC §5.1). WAL sidecar files (`-wal`, `-shm`) land next to it.
pub const TICKET_DB_FILE: &str = "ticket.db";
