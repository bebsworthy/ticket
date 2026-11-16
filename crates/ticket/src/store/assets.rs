//! Asset storage (TCK-0086, SPEC §5.3): metadata CRUD over the schema-v6
//! `assets` table, asset-id allocation, and the byte-import write the sync
//! engine's reconcile uses. All product SQL stays here (CONVENTIONS).
//!
//! **File-authoritative (the module's defining rule):** the bytes live only
//! in the mirror file `<task_dir>/<ID>-<slug>/assets/<filename>`; this
//! layer stores metadata and never touches the filesystem — the command
//! layer (`crate::assets`) owns the file-first write ordering, and the
//! mirror reconcile (`crate::mirror::assets`) owns adoption/import. The
//! `sha256` column is the integrity anchor: it lets every consumer verify
//! bytes against the row without the database holding a copy.
//!
//! **ID allocation** follows the TCK-0002/TCK-0013 pattern (the comment
//! module's journal note): the counter ensure-seed, read-increment via
//! `RETURNING`, and the INSERT run inside ONE `BEGIN IMMEDIATE` — a rolled-
//! back number was never assigned. Ids render `a-%06d`, mirroring the
//! comment/question spellings.
//!
//! **Ticket-row invariance:** like every sibling entity, asset ops touch
//! NOTHING on the ticket row but `modified_at` (strictly monotonic, via the
//! shared [`bump_modified_at`]) — hashes and revision are never recomputed
//! (revision excludes siblings, `hashes.rs`). The ONE deliberate exception
//! is the sync engine's reconcile write (adoption of an orphan file, the
//! byte-drift import): those are bookkeeping that registers what is already
//! on disk, so they leave `modified_at` alone — no mirror churn, no stale
//! bumps for rows the user never wrote.

use rusqlite::{params, Connection, Row};

use crate::error::{ErrorKind, TicketError};
use crate::model::{Asset, AssetKind};

use super::comments::bump_modified_at;
use super::tickets::{deleted_mutation_error, require_ticket};
use super::Store;

/// `a-%06d` — six zero-padded digits (`a-000012`), the comment/question
/// spelling with the asset prefix.
pub fn format_asset_id(num: i64) -> String {
    format!("a-{:0>6}", num)
}

/// Input for [`Store::add_asset`]: everything the caller validated (the
/// command layer sanitizes/detects the type; this layer trusts the shapes the schema
/// enforces).
#[derive(Debug, Clone)]
pub struct NewAsset {
    pub filename: String,
    pub mime: String,
    pub size: i64,
    pub sha256: String,
    pub caption: Option<String>,
}

/// The columns every asset SELECT names (the mapping below fails loudly if
/// the SELECT and the struct drift apart).
const ASSET_COLUMNS: &str = "id, ticket, filename, mime, size, sha256, caption, created_at, \
     deleted_at";

impl Store {
    /// Add an asset row, allocating the id inside the insert transaction.
    /// The caller has ALREADY written the mirror file (file-first ordering —
    /// a crash between its write and this transaction leaves an orphan the
    /// reconcile adopts, never a row without bytes). The (ticket, filename)
    /// unique index backstops the live-name collision the caller pre-checks;
    /// it surfaces as [`ErrorKind::Conflict`].
    pub fn add_asset(&self, ticket_id: &str, input: NewAsset) -> Result<Asset, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            let now = crate::clock::now_utc();
            let id = add_asset_tx(conn, ticket_id, &input, &now)?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now)?;
            // The filename/caption enter the search index in this same
            // transaction (TCK-0016 house rule: every searchable write
            // reindexes through the shared helper).
            super::fts::reindex_ticket_in_tx(conn, ticket_id)?;
            require_asset(conn, ticket_id, &id)
        })();
        self.finish_tx(result)
    }

    /// One ticket's assets, id-ascending. Deleted rows ride along only when
    /// `include_deleted` (the `--all`-style visibility; every default
    /// surface hides them).
    pub fn list_assets(
        &self,
        ticket_id: &str,
        include_deleted: bool,
    ) -> Result<Vec<Asset>, TicketError> {
        let visibility = if include_deleted {
            ""
        } else {
            " AND deleted_at IS NULL"
        };
        let conn = &self.conn;
        let mut stmt = conn.prepare(&format!(
            "SELECT {ASSET_COLUMNS} FROM assets WHERE ticket = ?1{visibility} ORDER BY id"
        ))?;
        let assets = stmt
            .query_map(params![ticket_id], map_asset)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(assets)
    }

    /// Every live asset of the project, (ticket, id)-ordered — the sync
    /// audit's batch read (one query, grouped by the caller).
    pub fn list_all_assets(&self) -> Result<Vec<Asset>, TicketError> {
        let conn = &self.conn;
        let mut stmt = conn.prepare(&format!(
            "SELECT {ASSET_COLUMNS} FROM assets WHERE deleted_at IS NULL ORDER BY ticket, id"
        ))?;
        let assets = stmt
            .query_map((), map_asset)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(assets)
    }

    /// Every asset INCLUDING tombstones — the sync reconcile's batch input
    /// (a tombstoned row with a lingering file is its crash-window case).
    pub fn list_all_assets_including_deleted(&self) -> Result<Vec<Asset>, TicketError> {
        let conn = &self.conn;
        let mut stmt = conn.prepare(&format!(
            "SELECT {ASSET_COLUMNS} FROM assets ORDER BY ticket, id"
        ))?;
        let assets = stmt
            .query_map((), map_asset)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(assets)
    }

    /// Fetch one live asset of a ticket (deleted rows are NotFound — the
    /// house visibility rule).
    pub fn get_asset(&self, ticket_id: &str, asset_id: &str) -> Result<Asset, TicketError> {
        let conn = &self.conn;
        require_asset(conn, ticket_id, asset_id)
    }

    /// `asset remove`: soft delete. Idempotent-error on an already-removed
    /// asset. Bumps the ticket's `modified_at` only, then the filename/
    /// caption leave the search index (reindex drops the row).
    pub fn remove_asset(&self, ticket_id: &str, asset_id: &str) -> Result<Asset, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            // The live-row lookup (a tombstoned row is not a byte
            // drift — the existential conflicts are the caller's).
            require_asset(conn, ticket_id, asset_id)?;
            let now = crate::clock::now_utc();
            conn.execute(
                "UPDATE assets SET deleted_at = ?1 WHERE id = ?2",
                params![now, asset_id],
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now)?;
            super::fts::reindex_ticket_in_tx(conn, ticket_id)?;
            asset_row_including_removed(conn, ticket_id, asset_id)
        })();
        self.finish_tx(result)
    }

    /// The reconcile write (TCK-0086 sync engine): an orphan mirror file is
    /// adopted as a new asset row, or a live row's bytes re-imported after a
    /// hand replacement (the file wins — SPEC §5.3). Both are registrations
    /// of on-disk state, so unlike [`Store::add_asset`] they neither
    /// allocate through the user path's pre-checks nor bump the ticket row:
    /// `modified_at` stays (bookkeeping, not a user mutation), FTS
    /// reindexes. `asset_id = None` adopts (allocating the id); `Some(id)`
    /// re-imports bytes into that row (its filename/caption are kept).
    pub fn reconcile_asset(
        &self,
        ticket_id: &str,
        asset_id: Option<&str>,
        filename: &str,
        mime: &str,
        size: i64,
        sha256: &str,
    ) -> Result<Asset, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            match asset_id {
                None => {
                    conn.execute(
                        "INSERT INTO counters(name, value) VALUES ('asset', 0) \
                         ON CONFLICT DO NOTHING",
                        (),
                    )?;
                    let num: i64 = conn.query_row(
                        "UPDATE counters SET value = value + 1 WHERE name = 'asset' \
                         RETURNING value",
                        (),
                        |row| row.get(0),
                    )?;
                    let id = format_asset_id(num);
                    let exists: bool = conn.query_row(
                        "SELECT EXISTS(SELECT 1 FROM assets WHERE id = ?1)",
                        params![id],
                        |row| row.get(0),
                    )?;
                    if exists {
                        return Err(TicketError::new(
                            ErrorKind::Conflict,
                            format!("asset id {id} already exists — never reuse ids"),
                        ));
                    }
                    conn.execute(
                        "INSERT INTO assets (id, ticket, filename, mime, size, sha256, \
                         caption, created_at, deleted_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, NULL)",
                        params![
                            id,
                            ticket_id,
                            filename,
                            mime,
                            size,
                            sha256,
                            crate::clock::now_utc()
                        ],
                    )?;
                    super::fts::reindex_ticket_in_tx(conn, ticket_id)?;
                    require_asset(conn, ticket_id, &id)
                }
                Some(id) => {
                    // The live-row lookup (a tombstoned row is not a byte
                    // drift — the existential conflicts are the caller's).
                    require_asset(conn, ticket_id, id)?;
                    // filename is taken from the caller too: the on-disk
                    // name is the identity anchor, so a hand RENAME of the
                    // file imports as a rename of the row.
                    conn.execute(
                        "UPDATE assets SET filename = ?1, mime = ?2, size = ?3, sha256 = ?4 \
                         WHERE id = ?5",
                        params![filename, mime, size, sha256, id],
                    )?;
                    super::fts::reindex_ticket_in_tx(conn, ticket_id)?;
                    require_asset(conn, ticket_id, id)
                }
            }
        })();
        self.finish_tx(result)
    }

    /// The reconcile's type refresh (TCK-4wqq): a clean row whose detected
    /// mime differs from the stored one (a row written before detection
    /// knew its type, or by an older detector) takes the detected value.
    /// Bookkeeping — `modified_at` untouched, nothing reindexed (mime is
    /// not in the FTS index).
    pub fn refresh_asset_mime(&self, asset_id: &str, mime: &str) -> Result<(), TicketError> {
        self.conn.execute(
            "UPDATE assets SET mime = ?1 WHERE id = ?2 AND deleted_at IS NULL",
            params![mime, asset_id],
        )?;
        Ok(())
    }

    /// The reconcile's restore arm (`--keep-file` on an existential
    /// conflict): clear a tombstoned row's `deleted_at` and import the
    /// file's current bytes in one transaction (the human said the file
    /// side wins). Bookkeeping — `modified_at` untouched; FTS reindexes.
    pub fn restore_asset_with_bytes(
        &self,
        ticket_id: &str,
        asset_id: &str,
        mime: &str,
        size: i64,
        sha256: &str,
    ) -> Result<Asset, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            require_ticket(conn, ticket_id)?;
            asset_row_including_removed(conn, ticket_id, asset_id)?;
            conn.execute(
                "UPDATE assets SET deleted_at = NULL, mime = ?1, size = ?2, sha256 = ?3 \
                 WHERE id = ?4",
                params![mime, size, sha256, asset_id],
            )?;
            super::fts::reindex_ticket_in_tx(conn, ticket_id)?;
            require_asset(conn, ticket_id, asset_id)
        })();
        self.finish_tx(result)
    }

    /// Update one asset's caption (`--caption` on add is [`NewAsset`]; this
    /// is the later edit). A user mutation: bumps `modified_at`, reindexes.
    pub fn set_asset_caption(
        &self,
        ticket_id: &str,
        asset_id: &str,
        caption: Option<&str>,
    ) -> Result<Asset, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            require_asset(conn, ticket_id, asset_id)?;
            let now = crate::clock::now_utc();
            conn.execute(
                "UPDATE assets SET caption = ?1 WHERE id = ?2",
                params![caption, asset_id],
            )?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now)?;
            super::fts::reindex_ticket_in_tx(conn, ticket_id)?;
            require_asset(conn, ticket_id, asset_id)
        })();
        self.finish_tx(result)
    }
}

/// The row half of [`Store::add_asset`] inside the caller's transaction
/// (TCK-vhsa: `question add` lands its uploaded images and its questions in
/// one transaction): allocate the id and insert the row. The caller checked
/// the ticket is live, and owns the `modified_at` bump and the FTS reindex.
/// Returns the new id.
pub(super) fn add_asset_tx(
    conn: &Connection,
    ticket_id: &str,
    input: &NewAsset,
    now: &str,
) -> Result<String, TicketError> {
    // TCK-0002/TCK-0013 allocation pattern, asset counter.
    conn.execute(
        "INSERT INTO counters(name, value) VALUES ('asset', 0) \
         ON CONFLICT DO NOTHING",
        (),
    )?;
    let num: i64 = conn.query_row(
        "UPDATE counters SET value = value + 1 WHERE name = 'asset' RETURNING value",
        (),
        |row| row.get(0),
    )?;
    let id = format_asset_id(num);
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM assets WHERE id = ?1)",
        params![id],
        |row| row.get(0),
    )?;
    if exists {
        return Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "asset id {id} already exists (the asset counter is behind the data — \
                 never reuse ids; fix the counters table manually)"
            ),
        ));
    }
    conn.execute(
        "INSERT INTO assets (id, ticket, filename, mime, size, sha256, caption, \
         created_at, deleted_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL)",
        params![
            id,
            ticket_id,
            &input.filename,
            &input.mime,
            input.size,
            &input.sha256,
            &input.caption,
            now,
        ],
    )?;
    Ok(id)
}

/// Fetch one live asset scoped to its ticket, mapping absence — including a
/// soft-deleted row, which every surface hides — to NotFound.
pub(super) fn require_asset(
    conn: &Connection,
    ticket_id: &str,
    asset_id: &str,
) -> Result<Asset, TicketError> {
    asset_row_where(conn, ticket_id, asset_id, "AND deleted_at IS NULL")
}

/// Fetch one asset row including a tombstoned one (the remove path's
/// re-read); absence is still NotFound.
fn asset_row_including_removed(
    conn: &Connection,
    ticket_id: &str,
    asset_id: &str,
) -> Result<Asset, TicketError> {
    asset_row_where(conn, ticket_id, asset_id, "")
}

fn asset_row_where(
    conn: &Connection,
    ticket_id: &str,
    asset_id: &str,
    visibility_clause: &str,
) -> Result<Asset, TicketError> {
    conn.query_row(
        &format!(
            "SELECT {ASSET_COLUMNS} FROM assets WHERE ticket = ?1 AND id = ?2 {visibility_clause}"
        ),
        params![ticket_id, asset_id],
        map_asset,
    )
    .map_err(|err| match err {
        rusqlite::Error::QueryReturnedNoRows => TicketError::new(
            ErrorKind::NotFound,
            format!(
                "asset {asset_id} not found on ticket {ticket_id} — run `ticket task \
                 {ticket_id} asset list`"
            ),
        ),
        other => other.into(),
    })
}

/// Map an `assets` row onto [`Asset`] (column names are looked up, so the
/// mapping fails loudly if the SELECT and the struct drift apart).
/// `kind` and `reference` are derived here (TCK-4wqq), so every reader and
/// serializer carries them.
fn map_asset(row: &Row<'_>) -> rusqlite::Result<Asset> {
    let mime: String = row.get("mime")?;
    let mut asset = Asset {
        id: row.get("id")?,
        ticket: row.get("ticket")?,
        filename: row.get("filename")?,
        kind: AssetKind::from_mime(&mime),
        mime,
        size: row.get("size")?,
        sha256: row.get("sha256")?,
        caption: row.get("caption")?,
        reference: String::new(),
        created_at: row.get("created_at")?,
        deleted_at: row.get("deleted_at")?,
    };
    asset.reference = crate::assets::asset_reference(&asset);
    Ok(asset)
}
