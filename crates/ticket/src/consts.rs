//! Cross-cutting version constants.
//!
//! Single definition point: later tickets import from here and never
//! re-declare these values (they appear in `ticket version`, the storage
//! config, and co-change with the golden files).

/// Storage schema version of `.ticket/` (SPEC §5.1): the `version` field in
/// `config.toml` and the SQLite migration level. `0` while no schema exists
/// — the first schema (v1) lands in TCK-0002; migrations are append-only.
pub const STORAGE_SCHEMA_VERSION: u32 = 0;

/// Version of the CLI's markdown output contract (SPEC §6): agents may parse
/// markdown output, so its shape must not churn between releases; bumping
/// this constant signals a breaking change to the contract. `0` until the
/// contract is formalized in TCK-0009 (golden files co-change with it).
pub const MD_FMT_VERSION: u32 = 0;
