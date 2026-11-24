//! Asset storage (TCK-0086, SPEC §4.6; event-sourced since TCK-5yyv, schema
//! v22): the `assets` rows, the `asset_events` set they are folded from,
//! the legacy-id aliases and the former names. All product SQL stays here
//! (CONVENTIONS).
//!
//! **File-authoritative (the module's defining rule):** the bytes live only
//! in the mirror file `<task_dir>/<ID>-<slug>/assets/<filename>`; this
//! layer stores metadata and never touches the filesystem — the command
//! layer (`crate::assets`) owns the file-first write ordering, and the
//! mirror reconcile (`crate::mirror::assets`) owns adoption/import. The
//! `sha256` column is the integrity anchor: it lets every consumer verify
//! bytes against the row without the database holding a copy.
//!
//! **Invariant (TCK-5yyv):** for every ticket, the asset rows equal
//! `asset_log::fold(asset_events)` — except `mime`, a local cache detected
//! from the bytes and never logged. Every write appends its event and
//! re-applies the fold in one transaction (so a local write equals a
//! replayed one by construction); a replay ([`Store::replay_assets`])
//! inserts unknown eids and re-applies the fold. Rows are upserted in
//! place — never deleted and reinserted — so the SSE watcher's rowid sweeps
//! see real deltas only.
//!
//! **Ids**: `a-` + a hash suffix. `asset add` draws one at random; an
//! adopted file and a backfilled row derive theirs from `(ticket, filename,
//! sha256)`, so two clones agree. The per-database counter ids before the
//! log (`a-000012`) live on as `asset_aliases`; the `asset` counter row is
//! no longer drawn from.
//!
//! **Backfill**: a row with no `asset.add` event (a pre-v22 database, a
//! raw-SQL fixture) gets the minimal event sequence that folds back to it
//! ([`crate::asset_log::backfill_events`]). The v22 migration runs it for
//! the whole database; every local op and replay runs it for its ticket
//! first.
//!
//! **Ticket-row invariance:** like every sibling entity, asset ops touch
//! NOTHING on the ticket row but `modified_at` (strictly monotonic, via the
//! shared [`bump_modified_at`]) — hashes and revision are never recomputed
//! (revision excludes siblings, `hashes.rs`). The ONE deliberate exception
//! is the sync engine's reconcile write (adoption of an orphan file, the
//! byte-drift import): those are bookkeeping that registers what is already
//! on disk, so they leave `modified_at` alone and their event carries no
//! actor (`by: null`).

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::asset_log::{self, fold, Event, FoldAsset, FoldState, LegacyAsset, Op};
use crate::clock::now_utc;
use crate::error::{ErrorKind, TicketError};
use crate::model::{Asset, AssetKind};

use super::comments::bump_modified_at;
use super::tickets::{deleted_mutation_error, require_ticket};
use super::Store;

/// How many draws an id allocation tries before failing, and how often a
/// reject widens the suffix by one character (the TCK-0128 rule).
const DRAW_ATTEMPTS: usize = 64;
const DRAW_WIDEN_EVERY: usize = 8;

/// Detects the mime of an asset whose bytes the fold introduced (a new row,
/// moved bytes, a new name). The store reads no files; the caller does.
pub type MimeOf<'a> = &'a dyn Fn(&FoldAsset) -> String;

/// What one asset-log replay changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssetReplay {
    /// Events new to the database.
    pub inserted: usize,
    /// Names this replay took from their asset (removed, renamed away) that
    /// no live asset holds.
    pub dropped_names: Vec<String>,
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

/// Input for [`Store::replace_asset`]: the new bytes' metadata and the
/// mirror file that already holds them.
#[derive(Debug, Clone)]
pub struct NewBytes<'a> {
    pub mime: &'a str,
    pub size: i64,
    pub sha256: &'a str,
    pub path: &'a str,
}

/// A rename for [`Store::update_asset`]: the new name, the mime it detects
/// as, and the mirror file's paths before and after.
#[derive(Debug, Clone)]
pub struct AssetRename<'a> {
    pub filename: &'a str,
    pub mime: &'a str,
    pub old_path: &'a str,
    pub new_path: &'a str,
}

/// The columns every asset SELECT names (the mapping below fails loudly if
/// the SELECT and the struct drift apart).
const ASSET_COLUMNS: &str = "id, ticket, filename, mime, size, sha256, caption, version, \
     created_at, COALESCE(updated_at, created_at) AS updated_at, deleted_at";

/// The former names of the row in `assets`, oldest first, as a JSON array.
const FORMER_NAMES: &str = "(SELECT json_group_array(name) FROM (SELECT name FROM asset_names \
     WHERE asset_names.ticket = assets.ticket AND asset_names.asset = assets.id \
     ORDER BY since, name)) AS former_names";

/// [`FORMER_NAMES`] for the whole-project reads, which never need them.
const NO_FORMER_NAMES: &str = "'[]' AS former_names";

impl Store {
    /// Add an asset, drawing its id inside the insert transaction.
    /// The caller has ALREADY written the mirror file (file-first ordering —
    /// a crash between its write and this transaction leaves an orphan the
    /// reconcile adopts, never a row without bytes). A live asset already
    /// holding the name is a [`ErrorKind::Conflict`].
    pub fn add_asset(&self, ticket_id: &str, input: NewAsset) -> Result<Asset, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            let id = self.add_asset_tx(ticket_id, &input)?;
            bump_modified_at(conn, ticket_id, &ticket.modified_at, &now_utc())?;
            require_asset(conn, ticket_id, &id)
        })();
        self.finish_tx(result)
    }

    /// The row half of [`Store::add_asset`] inside the caller's transaction
    /// (TCK-vhsa: `question add` lands its uploaded images and its questions
    /// in one transaction): draw the id, append the `asset.add`, apply it
    /// (the filename/caption enter the search index with it). The caller
    /// checked the ticket is live, and owns the `modified_at` bump. Returns
    /// the new id.
    pub(super) fn add_asset_tx(
        &self,
        ticket_id: &str,
        input: &NewAsset,
    ) -> Result<String, TicketError> {
        let conn = &self.conn;
        backfill_ticket_tx(conn, ticket_id)?;
        let id = draw_id_tx(conn, &|| self.draw_asset_bits())?;
        append_tx(
            conn,
            ticket_id,
            self.actor().as_deref(),
            &id,
            Op::Add {
                file: input.filename.clone(),
                sha256: input.sha256.clone(),
                size: input.size,
                caption: input.caption.clone(),
            },
            &|_| input.mime.clone(),
        )?;
        Ok(id)
    }

    /// One ticket's assets in creation order. Deleted rows ride along only
    /// when `include_deleted` (the `--all`-style visibility; every default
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
            "SELECT {ASSET_COLUMNS}, {FORMER_NAMES} FROM assets \
             WHERE ticket = ?1{visibility} ORDER BY created_at, created_n, id"
        ))?;
        let assets = stmt
            .query_map(params![ticket_id], map_asset)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(assets)
    }

    /// Every live asset of the project, by ticket then creation order — the
    /// sync audit's batch read (one query, grouped by the caller; without
    /// `former_names`).
    pub fn list_all_assets(&self) -> Result<Vec<Asset>, TicketError> {
        self.list_all_assets_where("WHERE deleted_at IS NULL")
    }

    /// Every asset INCLUDING tombstones — the sync reconcile's batch input
    /// (a tombstoned row with a lingering file is its crash-window case).
    pub fn list_all_assets_including_deleted(&self) -> Result<Vec<Asset>, TicketError> {
        self.list_all_assets_where("")
    }

    fn list_all_assets_where(&self, clause: &str) -> Result<Vec<Asset>, TicketError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {ASSET_COLUMNS}, {NO_FORMER_NAMES} FROM assets {clause} \
             ORDER BY ticket, created_at, created_n, id"
        ))?;
        let assets = stmt
            .query_map((), map_asset)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(assets)
    }

    /// Fetch one live asset of a ticket by its id or a legacy one (deleted
    /// rows are NotFound — the house visibility rule).
    pub fn get_asset(&self, ticket_id: &str, asset_id: &str) -> Result<Asset, TicketError> {
        let conn = &self.conn;
        require_asset(conn, ticket_id, asset_id)
    }

    /// `asset remove`: soft delete. Idempotent-error on an already-removed
    /// asset. Bumps the ticket's `modified_at` only; the filename/caption
    /// leave the search index.
    pub fn remove_asset(&self, ticket_id: &str, asset_id: &str) -> Result<Asset, TicketError> {
        self.mutate_asset(ticket_id, asset_id, None, |_| vec![Op::Remove], || Ok(()))
    }

    /// `asset update`: set the caption (`Some(None)` clears it) and/or
    /// rename, in one transaction. The caller has ALREADY renamed the mirror
    /// file; its `mirror_state` row moves here, so the recorded path and the
    /// row's name never disagree. A name another live asset holds is a
    /// [`ErrorKind::Conflict`]. Reindexes.
    pub fn update_asset(
        &self,
        ticket_id: &str,
        asset_id: &str,
        caption: Option<Option<&str>>,
        rename: Option<&AssetRename<'_>>,
    ) -> Result<Asset, TicketError> {
        self.mutate_asset(
            ticket_id,
            asset_id,
            rename.map(|rename| rename.mime),
            |asset| {
                let rename = rename
                    .filter(|rename| rename.filename != asset.filename)
                    .map(|rename| Op::Rename {
                        file: rename.filename.to_string(),
                        from: asset.filename.clone(),
                    });
                let caption = caption
                    .filter(|caption| *caption != asset.caption.as_deref())
                    .map(|caption| Op::Caption {
                        caption: caption.map(str::to_string),
                    });
                rename.into_iter().chain(caption).collect()
            },
            || match rename {
                Some(rename) => self.mirror_move_path(rename.old_path, rename.new_path),
                None => Ok(()),
            },
        )
    }

    /// `asset replace`: the bytes of `input`, already in the mirror file, as
    /// the asset's next version. Records the file's hash in the same
    /// transaction.
    pub fn replace_asset(
        &self,
        ticket_id: &str,
        asset_id: &str,
        input: &NewBytes<'_>,
    ) -> Result<Asset, TicketError> {
        self.mutate_asset(
            ticket_id,
            asset_id,
            Some(input.mime),
            |asset| {
                if asset.sha256 == input.sha256 {
                    return Vec::new();
                }
                vec![Op::Replace {
                    sha256: input.sha256.to_string(),
                    size: input.size,
                    base: asset.sha256.clone(),
                }]
            },
            || {
                let ticket = require_ticket(&self.conn, ticket_id)?;
                self.mirror_record(input.path, input.sha256, &now_utc(), &ticket.revision)
            },
        )
    }

    /// A user's change to one live asset: append the events `ops` makes of
    /// it, do the caller's `mirror_state` bookkeeping, bump the ticket —
    /// one transaction. `mime` is the type detected for the bytes and name
    /// the ops lead to (`None`: they change neither). No ops: the ticket is
    /// not bumped.
    fn mutate_asset(
        &self,
        ticket_id: &str,
        asset_id: &str,
        mime: Option<&str>,
        ops: impl FnOnce(&Asset) -> Vec<Op>,
        record: impl FnOnce() -> Result<(), TicketError>,
    ) -> Result<Asset, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            if ticket.deleted_at.is_some() {
                return Err(deleted_mutation_error(ticket_id, &ticket));
            }
            backfill_ticket_tx(conn, ticket_id)?;
            let asset = require_asset(conn, ticket_id, asset_id)?;
            let mime = mime.unwrap_or(&asset.mime);
            let ops = ops(&asset);
            if !ops.is_empty() {
                bump_modified_at(conn, ticket_id, &ticket.modified_at, &now_utc())?;
            }
            for op in ops {
                append_tx(
                    conn,
                    ticket_id,
                    self.actor().as_deref(),
                    &asset.id,
                    op,
                    &|_| mime.to_string(),
                )?;
            }
            record()?;
            asset_row_including_removed(conn, ticket_id, &asset.id)
        })();
        self.finish_tx(result)
    }

    /// The reconcile write (TCK-0086 sync engine): an orphan mirror file is
    /// adopted as a new asset, or a live asset's bytes re-imported after a
    /// hand replacement (the file wins — SPEC §5.2.1). Both register on-disk
    /// state, so unlike [`Store::add_asset`] they never bump the ticket row
    /// and their event carries no actor. `asset_id = None` adopts under the
    /// derived id ([`asset_log::derive_id`]); `Some(id)` imports the bytes
    /// as that asset's next version (its filename/caption are kept).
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
            backfill_ticket_tx(conn, ticket_id)?;
            let (id, op) = match asset_id {
                None => (
                    asset_log::derive_id(ticket_id, filename, sha256, &|id| {
                        id_taken(conn, id).unwrap_or(true)
                    }),
                    Some(Op::Add {
                        file: filename.to_string(),
                        sha256: sha256.to_string(),
                        size,
                        caption: None,
                    }),
                ),
                Some(id) => {
                    // The live-row lookup (a tombstoned row is not a byte
                    // drift — the existential conflicts are the caller's).
                    let asset = require_asset(conn, ticket_id, id)?;
                    let op = (asset.sha256 != sha256).then(|| Op::Replace {
                        sha256: sha256.to_string(),
                        size,
                        base: asset.sha256.clone(),
                    });
                    (asset.id, op)
                }
            };
            if let Some(op) = op {
                append_tx(conn, ticket_id, None, &id, op, &|_| mime.to_string())?;
            }
            require_asset(conn, ticket_id, &id)
        })();
        self.finish_tx(result)
    }

    /// The reconcile's rename (TCK-8n07): a live asset's file was moved by
    /// hand and the pass found it at `rename.new_path`, holding `bytes`.
    /// The name, the bytes when they are not the head, and the
    /// `mirror_state` row move in one transaction — bookkeeping, like
    /// [`Store::reconcile_asset`]: no actor, no `modified_at` bump.
    pub fn reconcile_rename(
        &self,
        ticket_id: &str,
        asset_id: &str,
        rename: &AssetRename<'_>,
        bytes: &NewBytes<'_>,
    ) -> Result<Asset, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let ticket = require_ticket(conn, ticket_id)?;
            backfill_ticket_tx(conn, ticket_id)?;
            let asset = require_asset(conn, ticket_id, asset_id)?;
            let mut ops = vec![Op::Rename {
                file: rename.filename.to_string(),
                from: asset.filename.clone(),
            }];
            if asset.sha256 != bytes.sha256 {
                ops.push(Op::Replace {
                    sha256: bytes.sha256.to_string(),
                    size: bytes.size,
                    base: asset.sha256.clone(),
                });
            }
            for op in ops {
                append_tx(conn, ticket_id, None, &asset.id, op, &|_| {
                    bytes.mime.to_string()
                })?;
            }
            self.mirror_move_path(rename.old_path, rename.new_path)?;
            self.mirror_record(bytes.path, bytes.sha256, &now_utc(), &ticket.revision)?;
            require_asset(conn, ticket_id, &asset.id)
        })();
        self.finish_tx(result)
    }

    /// The reconcile's type refresh (TCK-4wqq): a clean row whose detected
    /// mime differs from the stored one (a row written before detection
    /// knew its type, or by an older detector) takes the detected value.
    /// Bookkeeping — `modified_at` untouched, nothing reindexed (mime is
    /// not in the FTS index) and nothing logged (it is not in the log).
    pub fn refresh_asset_mime(&self, asset_id: &str, mime: &str) -> Result<(), TicketError> {
        self.conn.execute(
            "UPDATE assets SET mime = ?1 WHERE id = ?2 AND deleted_at IS NULL",
            params![mime, asset_id],
        )?;
        Ok(())
    }

    /// The restore arm (`--keep-file` on an existential conflict): clear a
    /// tombstone and import the file's current bytes in one transaction (the
    /// human said the file side wins — the event carries them). The ticket's
    /// `modified_at` stays; FTS reindexes.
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
            backfill_ticket_tx(conn, ticket_id)?;
            let asset = asset_row_including_removed(conn, ticket_id, asset_id)?;
            append_tx(
                conn,
                ticket_id,
                self.actor().as_deref(),
                &asset.id,
                Op::Restore {
                    sha256: sha256.to_string(),
                    size,
                },
                &|_| mime.to_string(),
            )?;
            require_asset(conn, ticket_id, &asset.id)
        })();
        self.finish_tx(result)
    }

    /// The live asset a reference to `name` means: the one that has the
    /// name, else the one that dropped it last
    /// ([`FoldState::resolve_name`]).
    pub fn asset_by_name(&self, ticket_id: &str, name: &str) -> Result<Asset, TicketError> {
        let live = self.list_assets(ticket_id, false)?;
        if let Some(asset) = live.into_iter().find(|asset| asset.filename == name) {
            return Ok(asset);
        }
        let state = self.asset_fold(ticket_id)?;
        let asset = state.resolve_name(name).ok_or_else(|| {
            TicketError::new(
                ErrorKind::NotFound,
                format!(
                    "no asset named {name:?} on ticket {ticket_id} — run `ticket task \
                     {ticket_id} asset list`"
                ),
            )
        })?;
        self.get_asset(ticket_id, &asset.id)
    }

    /// One live asset and its versions, oldest first.
    pub fn asset_versions(
        &self,
        ticket_id: &str,
        asset_id: &str,
    ) -> Result<(Asset, Vec<asset_log::Version>), TicketError> {
        let asset = self.get_asset(ticket_id, asset_id)?;
        let state = self.asset_fold(ticket_id)?;
        let versions = state
            .asset(&asset.id)
            .map(|fold| fold.versions.clone())
            .unwrap_or_default();
        Ok((asset, versions))
    }

    // --- the log ---------------------------------------------------------------------

    /// What the ticket's events fold to.
    pub fn asset_fold(&self, ticket: &str) -> Result<FoldState, TicketError> {
        fold(&self.asset_events(ticket)?)
            .map_err(|message| TicketError::new(ErrorKind::Storage, message))
    }

    /// The ticket's asset events in fold order.
    pub fn asset_events(&self, ticket: &str) -> Result<Vec<Event>, TicketError> {
        ticket_events_tx(&self.conn, ticket)
    }

    /// Every ticket's asset eid set in one read (the batched sync audit
    /// input — one query per pass, never one per ticket).
    pub fn asset_eids_all(&self) -> Result<HashMap<String, HashSet<String>>, TicketError> {
        let mut stmt = self.conn.prepare("SELECT ticket, eid FROM asset_events")?;
        let mut out: HashMap<String, HashSet<String>> = HashMap::new();
        let rows = stmt.query_map((), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (ticket, eid) = row?;
            out.entry(ticket).or_default().insert(eid);
        }
        Ok(out)
    }

    /// Insert `events` (any order, duplicates allowed) into the ticket's
    /// log and re-apply the fold — one `BEGIN IMMEDIATE`. Already-known eids
    /// are skipped; when nothing is new, nothing is written. An id added
    /// with two different contents, or two live assets on one name, is a
    /// Conflict and writes nothing.
    pub fn replay_assets(
        &self,
        ticket_id: &str,
        events: &[Event],
        mime_of: MimeOf<'_>,
    ) -> Result<AssetReplay, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            require_ticket(conn, ticket_id)?;
            backfill_ticket_tx(conn, ticket_id)?;
            let known = ticket_events_tx(conn, ticket_id)?;
            let known_eids: HashSet<&str> = known.iter().map(|e| e.eid.as_str()).collect();
            let fresh: Vec<Event> = crate::eventlog::sort_dedupe(
                events
                    .iter()
                    .filter(|event| !known_eids.contains(event.eid.as_str()))
                    .cloned(),
            );
            if fresh.is_empty() {
                return Ok(AssetReplay::default());
            }
            let before = fold(&known).map_err(conflict)?;
            let mut all = known.clone();
            all.extend(fresh.iter().cloned());
            let after = fold(&all).map_err(conflict)?;
            refuse_name_conflicts(ticket_id, &after)?;
            for event in &fresh {
                insert_event_tx(conn, ticket_id, event)?;
            }
            apply_fold_tx(conn, ticket_id, &after, mime_of)?;
            // `modified_at` rises to the newest imported stamp a person or
            // an agent wrote — bookkeeping (no actor) never moves it.
            if let Some(newest) = fresh
                .iter()
                .filter(|event| event.by.is_some())
                .map(|event| event.at.as_str())
                .max()
            {
                conn.execute(
                    "UPDATE tickets SET modified_at = ?1 WHERE id = ?2 AND modified_at < ?1",
                    params![newest, ticket_id],
                )?;
            }
            let live_names = |state: &FoldState| -> BTreeSet<String> {
                state.live().map(|asset| asset.file.clone()).collect()
            };
            Ok(AssetReplay {
                inserted: fresh.len(),
                dropped_names: live_names(&before)
                    .difference(&live_names(&after))
                    .cloned()
                    .collect(),
            })
        })();
        self.finish_tx(result)
    }

    /// Backfill every row that has no `asset.add` event (the v22 migration's
    /// body; tests that seed raw SQL call it to reach the migrated state).
    #[doc(hidden)]
    pub fn backfill_assets(&self) -> Result<(), TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = backfill_v22(conn);
        self.finish_tx(result)
    }

    /// The canonical asset id `raw` names: the row's own id, or the alias
    /// target of a legacy id; else the canonical spelling (the caller's
    /// NotFound names it).
    pub fn resolve_asset_id(&self, raw: &str) -> Result<String, TicketError> {
        resolve_id_tx(&self.conn, raw)
    }
}

fn conflict(message: String) -> TicketError {
    TicketError::new(ErrorKind::Conflict, message)
}

/// Two live assets on one name cannot both be rows (one live name per
/// ticket is a database invariant) and cannot both own the file.
fn refuse_name_conflicts(ticket_id: &str, state: &FoldState) -> Result<(), TicketError> {
    let conflicts = state.name_conflicts();
    let Some((file, ids)) = conflicts.first() else {
        return Ok(());
    };
    Err(conflict(format!(
        "two live assets of {ticket_id} hold the name {file:?} ({})",
        ids.join(", ")
    )))
}

fn resolve_id_tx(conn: &Connection, raw: &str) -> Result<String, TicketError> {
    let id = asset_log::canonical_id(raw);
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM assets WHERE id = ?1)",
        params![id],
        |row| row.get(0),
    )?;
    if exists {
        return Ok(id);
    }
    let target: Option<String> = conn
        .query_row(
            "SELECT id FROM asset_aliases WHERE alias = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(target.unwrap_or(id))
}

/// The ticket's events, fold order. Stored lines are canonical; a line the
/// codec cannot read back is a storage fault.
fn ticket_events_tx(conn: &Connection, ticket: &str) -> Result<Vec<Event>, TicketError> {
    let mut stmt =
        conn.prepare("SELECT line FROM asset_events WHERE ticket = ?1 ORDER BY at, n, eid")?;
    let lines = stmt
        .query_map(params![ticket], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    lines
        .iter()
        .map(|line| {
            asset_log::parse_line(line).map_err(|err| {
                TicketError::new(
                    ErrorKind::Storage,
                    format!("stored asset event of {ticket} is unreadable: {err}"),
                )
            })
        })
        .collect()
}

/// Insert one event (idempotent on `(ticket, eid)`).
fn insert_event_tx(conn: &Connection, ticket: &str, event: &Event) -> Result<(), TicketError> {
    let line = event.line();
    conn.execute(
        "INSERT OR IGNORE INTO asset_events (ticket, eid, entity, at, n, op, line) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            ticket,
            event.eid,
            event.id,
            event.at,
            event.n,
            event.op.name(),
            line.trim_end_matches('\n')
        ],
    )?;
    Ok(())
}

/// Append one local event on asset `id` (stamped by the hybrid clock) and
/// re-apply the fold — inside the caller's transaction, after the caller
/// ran [`backfill_ticket_tx`]. An event the codec would not read back
/// (a filename no file can have) is refused, so nothing unreadable is ever
/// logged; so is one the fold would ignore.
fn append_tx(
    conn: &Connection,
    ticket_id: &str,
    by: Option<&str>,
    id: &str,
    op: Op,
    mime_of: MimeOf<'_>,
) -> Result<(), TicketError> {
    let mut stmt = conn.prepare("SELECT at, n FROM asset_events WHERE ticket = ?1")?;
    let stamps = stmt
        .query_map(params![ticket_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, i64)>>>()?;
    let (at, n) = asset_log::next_stamp(&stamps, "", &now_utc());
    let event = Event::new(&at, n, id, by.map(str::to_string), op);
    asset_log::parse_line(event.line().trim_end_matches('\n')).map_err(|err| {
        TicketError::new(
            ErrorKind::Invalid,
            format!("asset {id} of {ticket_id} cannot be recorded: {err}"),
        )
    })?;
    let mut all = ticket_events_tx(conn, ticket_id)?;
    all.push(event.clone());
    let state = fold(&all).map_err(|message| TicketError::new(ErrorKind::Storage, message))?;
    if state.asset(id).is_none() {
        return Err(TicketError::new(
            ErrorKind::Storage,
            format!("asset {id} of {ticket_id} has no history to append to"),
        ));
    }
    refuse_name_conflicts(ticket_id, &state)?;
    insert_event_tx(conn, ticket_id, &event)?;
    apply_fold_tx(conn, ticket_id, &state, mime_of)
}

/// Draw a fresh `a-<suffix>` id inside the caller's transaction (the
/// TCK-0128 rule): rejected and redrawn when the suffix is all digits or
/// the id is taken; every [`DRAW_WIDEN_EVERY`] rejects add a character.
fn draw_id_tx(
    conn: &Connection,
    draw: &dyn Fn() -> Result<u64, TicketError>,
) -> Result<String, TicketError> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM assets", (), |row| row.get(0))?;
    let mut len = crate::discussion::id_len(count.max(0) as u64);
    let mut rejects = 0usize;
    for _ in 0..DRAW_ATTEMPTS {
        let suffix = crate::ids::draw_suffix(draw()?, len);
        let id = format!("a-{suffix}");
        if crate::ids::is_hash_suffix(&suffix) && !id_taken(conn, &id)? {
            return Ok(id);
        }
        rejects += 1;
        if rejects.is_multiple_of(DRAW_WIDEN_EVERY) {
            len += 1;
        }
    }
    Err(TicketError::new(
        ErrorKind::Conflict,
        format!("could not allocate a free a- id after {DRAW_ATTEMPTS} draws; retry"),
    ))
}

fn id_taken(conn: &Connection, id: &str) -> Result<bool, TicketError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM assets WHERE id = ?1) \
         OR EXISTS(SELECT 1 FROM asset_aliases WHERE alias = ?1 OR id = ?1) \
         OR EXISTS(SELECT 1 FROM asset_events WHERE entity = ?1)",
        params![id],
        |row| row.get(0),
    )?)
}

// --- fold apply ------------------------------------------------------------------------

/// The columns the fold owns, as stored.
struct AssetCache {
    ticket: String,
    filename: String,
    size: i64,
    sha256: String,
    caption: Option<String>,
    created_at: String,
    created_n: i64,
    deleted_at: Option<String>,
    version: i64,
    updated_at: Option<String>,
    updated_by: Option<String>,
}

impl AssetCache {
    fn matches(&self, want: &FoldAsset) -> bool {
        self.filename == want.file
            && self.size == want.size
            && self.sha256 == want.sha256
            && self.caption == want.caption
            && self.created_at == want.created_at
            && self.created_n == want.created_n
            && self.deleted_at == want.deleted_at
            && self.version == want.version
            && self.updated_at.as_deref() == Some(want.updated_at.as_str())
            && self.updated_by == want.updated_by
    }
}

/// Upsert the fold into the ticket's rows. The order keeps the one-live-name
/// index satisfied at every step: tombstones first, then every live row that
/// changes its name steps off the old one, then the rest. Reindexes FTS when
/// any searchable text changed.
fn apply_fold_tx(
    conn: &Connection,
    ticket_id: &str,
    state: &FoldState,
    mime_of: MimeOf<'_>,
) -> Result<(), TicketError> {
    let mut reindex = false;
    let mut pending: Vec<(&FoldAsset, Option<AssetCache>)> = Vec::new();
    for want in &state.assets {
        let cache = asset_cache(conn, &want.id)?;
        if let Some(row) = &cache {
            if row.ticket != ticket_id {
                return Err(conflict(format!(
                    "asset {} belongs to {} — its events cannot also be {ticket_id}'s",
                    want.id, row.ticket
                )));
            }
        }
        if !cache.as_ref().is_some_and(|row| row.matches(want)) {
            pending.push((want, cache));
        }
    }
    pending.sort_by_key(|(want, _)| want.deleted_at.is_none());
    for (want, cache) in &pending {
        if cache.as_ref().is_some_and(|row| row.filename != want.file) {
            // A name no file can have, unique per row.
            conn.execute(
                "UPDATE assets SET filename = '/' || id WHERE id = ?1",
                params![want.id],
            )?;
        }
    }
    for (want, cache) in &pending {
        reindex |= apply_asset(conn, ticket_id, want, cache.as_ref(), mime_of)?;
    }
    for want in &state.assets {
        apply_names(conn, ticket_id, want)?;
    }
    if reindex {
        super::fts::reindex_ticket_in_tx(conn, ticket_id)?;
    }
    Ok(())
}

fn asset_cache(conn: &Connection, id: &str) -> Result<Option<AssetCache>, TicketError> {
    Ok(conn
        .query_row(
            "SELECT ticket, filename, size, sha256, caption, created_at, created_n, deleted_at, \
             version, updated_at, updated_by FROM assets WHERE id = ?1",
            params![id],
            |row| {
                Ok(AssetCache {
                    ticket: row.get(0)?,
                    filename: row.get(1)?,
                    size: row.get(2)?,
                    sha256: row.get(3)?,
                    caption: row.get(4)?,
                    created_at: row.get(5)?,
                    created_n: row.get(6)?,
                    deleted_at: row.get(7)?,
                    version: row.get(8)?,
                    updated_at: row.get(9)?,
                    updated_by: row.get(10)?,
                })
            },
        )
        .optional()?)
}

/// Write one changed asset; `true` when its searchable text changed.
fn apply_asset(
    conn: &Connection,
    ticket_id: &str,
    want: &FoldAsset,
    cache: Option<&AssetCache>,
    mime_of: MimeOf<'_>,
) -> Result<bool, TicketError> {
    let Some(row) = cache else {
        conn.execute(
            "INSERT INTO assets (id, ticket, filename, mime, size, sha256, caption, created_at, \
             created_n, deleted_at, version, updated_at, updated_by) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                want.id,
                ticket_id,
                want.file,
                mime_of(want),
                want.size,
                want.sha256,
                want.caption,
                want.created_at,
                want.created_n,
                want.deleted_at,
                want.version,
                want.updated_at,
                want.updated_by,
            ],
        )?;
        return Ok(want.deleted_at.is_none());
    };
    conn.execute(
        "UPDATE assets SET filename = ?2, size = ?3, sha256 = ?4, caption = ?5, created_at = ?6, \
         created_n = ?7, deleted_at = ?8, version = ?9, updated_at = ?10, updated_by = ?11 \
         WHERE id = ?1",
        params![
            want.id,
            want.file,
            want.size,
            want.sha256,
            want.caption,
            want.created_at,
            want.created_n,
            want.deleted_at,
            want.version,
            want.updated_at,
            want.updated_by,
        ],
    )?;
    if row.sha256 != want.sha256 || row.filename != want.file {
        conn.execute(
            "UPDATE assets SET mime = ?2 WHERE id = ?1",
            params![want.id, mime_of(want)],
        )?;
    }
    Ok(row.filename != want.file
        || row.caption != want.caption
        || row.deleted_at.is_some() != want.deleted_at.is_some())
}

/// Bring the asset's `asset_names` rows to its former names.
fn apply_names(conn: &Connection, ticket_id: &str, want: &FoldAsset) -> Result<(), TicketError> {
    let mut stmt =
        conn.prepare("SELECT name, since FROM asset_names WHERE ticket = ?1 AND asset = ?2")?;
    let stored = stmt
        .query_map(params![ticket_id, want.id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<HashSet<(String, String)>>>()?;
    let wanted: HashSet<(String, String)> = want
        .former
        .iter()
        .map(|former| (former.name.clone(), former.at.clone()))
        .collect();
    for (name, _) in stored.difference(&wanted) {
        conn.execute(
            "DELETE FROM asset_names WHERE ticket = ?1 AND asset = ?2 AND name = ?3",
            params![ticket_id, want.id, name],
        )?;
    }
    for (name, since) in wanted.difference(&stored) {
        conn.execute(
            "INSERT INTO asset_names (ticket, name, asset, since) VALUES (?1, ?2, ?3, ?4)",
            params![ticket_id, name, want.id, since],
        )?;
    }
    Ok(())
}

// --- backfill ----------------------------------------------------------------------------

/// The v22 post-migration hook: backfill every ticket that has rows without
/// an `asset.add` event.
pub(super) fn backfill_v22(conn: &Connection) -> Result<(), TicketError> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT ticket FROM assets a WHERE NOT EXISTS (SELECT 1 FROM asset_events e \
         WHERE e.ticket = a.ticket AND e.entity = a.id AND e.op = 'asset.add') ORDER BY 1",
    )?;
    let tickets = stmt
        .query_map((), |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for ticket in tickets {
        backfill_ticket_tx(conn, &ticket)?;
    }
    Ok(())
}

/// Backfill one ticket's event-less rows (see the module docs): legacy ids
/// are re-keyed to content-derived ids (alias recorded) — the live rows
/// first, so a tombstone of the same file never takes the id two clones
/// agree on — the synthetic events inserted and the fold applied. Cheap when
/// there is nothing to do (one indexed query).
pub(super) fn backfill_ticket_tx(conn: &Connection, ticket: &str) -> Result<(), TicketError> {
    let mut stmt = conn.prepare(
        "SELECT id, filename, sha256, size, caption, created_at, deleted_at FROM assets a \
         WHERE ticket = ?1 AND NOT EXISTS (SELECT 1 FROM asset_events e \
         WHERE e.ticket = a.ticket AND e.entity = a.id AND e.op = 'asset.add') \
         ORDER BY created_at, length(id), id",
    )?;
    let mut rows = stmt
        .query_map(params![ticket], |row| {
            Ok(LegacyAsset {
                id: row.get(0)?,
                filename: row.get(1)?,
                sha256: row.get(2)?,
                size: row.get(3)?,
                caption: row.get(4)?,
                created_at: row.get(5)?,
                deleted_at: row.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if rows.is_empty() {
        return Ok(());
    }
    for live in [true, false] {
        for row in rows
            .iter_mut()
            .filter(|row| row.deleted_at.is_none() == live)
        {
            if !asset_log::is_legacy_id(&row.id) {
                continue;
            }
            let new = asset_log::derive_id(ticket, &row.filename, &row.sha256, &|id| {
                id_taken(conn, id).unwrap_or(true)
            });
            conn.execute(
                "UPDATE assets SET id = ?1 WHERE id = ?2",
                params![new, row.id],
            )?;
            conn.execute(
                "INSERT OR IGNORE INTO asset_aliases (alias, id) VALUES (?1, ?2)",
                params![row.id, new],
            )?;
            row.id = new;
        }
    }
    let mut all = ticket_events_tx(conn, ticket)?;
    let events = asset_log::backfill_events(&rows);
    for event in &events {
        insert_event_tx(conn, ticket, event)?;
    }
    all.extend(events);
    let state = fold(&all).map_err(|message| TicketError::new(ErrorKind::Storage, message))?;
    // Every backfilled row exists with the bytes it has: no mime to detect.
    apply_fold_tx(conn, ticket, &state, &|asset| {
        crate::assets::detect_mime(&asset.file, b"").to_string()
    })
}

/// Fetch one live asset scoped to its ticket (a legacy id resolves through
/// its alias), mapping absence — including a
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
    let id = resolve_id_tx(conn, asset_id)?;
    conn.query_row(
        &format!(
            "SELECT {ASSET_COLUMNS}, {FORMER_NAMES} FROM assets \
             WHERE ticket = ?1 AND id = ?2 {visibility_clause}"
        ),
        params![ticket_id, id],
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
        version: row.get("version")?,
        former_names: former_names(&row.get::<_, String>("former_names")?),
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        deleted_at: row.get("deleted_at")?,
    };
    asset.reference = crate::assets::asset_reference(&asset);
    Ok(asset)
}

fn former_names(json: &str) -> Vec<String> {
    serde_json::from_str(json).unwrap_or_default()
}
