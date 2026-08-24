//! Cross-cutting constants: version numbers and `.ticket/` layout names.
//!
//! Single definition point: later tickets import from here and never
//! re-declare these values (they appear in `ticket version`, the storage
//! config, and co-change with the golden files).

/// Storage schema version of `.ticket/` (SPEC §5.1): the `version` field in
/// `config.toml` and the SQLite migration level. `1` since TCK-0002 (schema
/// v1); migrations are append-only, so this only ever grows.
pub const STORAGE_SCHEMA_VERSION: u32 = 1;

/// Name of the per-project Ticket directory under the project root
/// (SPEC §5.1). Project resolution (TCK-0003) walks up looking for it;
/// the storage layer creates it on open.
pub const TICKET_DIR_NAME: &str = ".ticket";

/// File name of the embedded SQLite database inside [`TICKET_DIR_NAME`]
/// (SPEC §5.1). WAL sidecar files (`-wal`, `-shm`) land next to it.
pub const TICKET_DB_FILE: &str = "ticket.db";

/// Version of the CLI's markdown output contract (SPEC §6): agents may parse
/// markdown output, so its shape must not churn between releases; bumping
/// this constant signals a breaking change to the contract. `0` until the
/// contract is formalized in TCK-0009 (golden files co-change with it).
pub const MD_FMT_VERSION: u32 = 0;
