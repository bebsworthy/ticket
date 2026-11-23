//! Asset reconcile (TCK-0086, SPEC §5.3): the sync engine's half of the
//! file-authoritative asset design. The bytes live only in the mirror file
//! (`<dir>/assets/<name>`); this pass converges the metadata rows with
//! what is on disk, exactly once per ticket per sync/mutation pass:
//!
//! - **clean** (file hash == row `sha256`) → record `mirror_state` if the
//!   row is missing or stale (the crash-window heal — the bytes landed,
//!   the record never did), and refresh the row's mime when detection now
//!   disagrees with it (TCK-4wqq's type refresh — a note, no bump);
//! - **byte drift** (file present, hash differs) → **the file wins**:
//!   re-import sha/size/mime as the live asset's next version (filename and
//!   caption are kept — the edits touch disjoint fields) and re-record. A single byte
//!   copy cannot half-change, so there is no "both sides changed" here;
//! - **missing** (live row, no file) → a CONFLICT, never a fabrication:
//!   `--repair` cannot invent bytes, and git history is the recovery path;
//!   the record's reason carries the two concrete ways out;
//! - **tombstoned row whose filename a live row holds** → skipped: the
//!   file is the live asset's (TCK-payc — pairing is by name, live first);
//! - **tombstoned row with a file still on disk** → the removal's crash
//!   window when the bytes match the recorded hash (finish the removal —
//!   the regenerate direction), a genuine existential CONFLICT otherwise:
//!   the file was hand-replaced after the removal, or the removal came from
//!   another clone and this one kept the file (`--keep-file` re-registers
//!   the bytes, `--keep-db` archives and stays removed);
//! - **orphans** (disk files with no row at all) → ADOPTED under the
//!   content-derived id: detect, hash, register. This is what heals `asset
//!   add`'s file-before-row crash window, and the fallback for files whose
//!   `assets.jsonl` another tool (or an older ticket) never wrote — the log
//!   replays first, so a fresh clone's files already have their rows. Not
//!   while the log holds events this clone could not replay: those files
//!   may be theirs.
//!
//! What the pass registered is appended to `assets.jsonl` at its end
//! (TCK-5yyv).
//!
//! Reconcile writes are bookkeeping, not user mutations: rows created or
//! imported here never bump the ticket's `modified_at` (the mirror files
//! did not change because of the ticket), keeping the pass churn-free.

use std::collections::HashSet;

use crate::asset_log;
use crate::assets::{detect_mime, ASSET_DIR};
use crate::error::{ErrorKind, TicketError};
use crate::hashes::file_hash;
use crate::mirror::import::{ConflictRecord, ImportNote};
use crate::mirror::{eventlog, locate_ticket_in, DirIndex, RegenReport};
use crate::project::resolution::ResolvedProject;

/// Reconcile one ticket's assets with its mirror directory. A ticket with
/// no directory on disk is a clean no-op (the directory-level audit/repair
/// owns that case; there is nothing to reconcile against). The single-op
/// form (mutation pre-write passes); the sync engine uses
/// [`reconcile_one`] over batched reads — the TCK-0031 lesson, again:
/// per-ticket store queries over 10k tickets are the minutes trap.
/// Callers guarantee the id is not duplicated across directories
/// (TCK-0103): [`super::import_pass`] returns before reaching here, and
/// adoption never runs for a duplicated id.
pub fn reconcile_ticket(resolved: &ResolvedProject, id: &str) -> Result<RegenReport, TicketError> {
    reconcile_ticket_in(resolved, id, None)
}

/// [`reconcile_ticket`] inside an adoption pass (TCK-stcf): the ticket's
/// directory is located through the pass's [`DirIndex`] (no task-dir
/// listing per adopted ticket).
pub(crate) fn reconcile_ticket_in(
    resolved: &ResolvedProject,
    id: &str,
    index: Option<&DirIndex>,
) -> Result<RegenReport, TicketError> {
    let _lock = super::lock::acquire(resolved)?;
    let mirror = locate_ticket_in(resolved, id, index)?;
    let ticket = match resolved.store.get_ticket(id)? {
        Some(ticket) => ticket,
        None => return Ok(RegenReport::default()),
    };
    let rows = resolved.store.list_assets(id, true)?;
    reconcile_one(resolved, &ticket, &mirror, &rows)
}

/// The batched reconcile of ONE ticket from preloaded inputs — the sync
/// engine calls this per ticket with the shared `locate_tickets` map and
/// one whole-table asset read, so a clean pass performs ZERO per-ticket
/// store queries (discrepancy writes fire only when the world actually
/// moved).
pub fn reconcile_one(
    resolved: &ResolvedProject,
    ticket: &crate::model::Ticket,
    mirror: &super::TicketMirror,
    rows: &[crate::model::Asset],
) -> Result<RegenReport, TicketError> {
    let mut report = RegenReport::default();
    let id = &ticket.id;
    let Some(rel_dir) = &mirror.rel_dir else {
        return Ok(report);
    };
    let assets_rel = format!("{rel_dir}/{ASSET_DIR}");

    // TCK-payc: files pair to assets by name, live first. A removed asset
    // claims its filename only when no live asset holds it — otherwise the
    // path (and its recorded hash) is the live file's, and finishing the
    // removal would delete live bytes.
    let live_names: HashSet<&str> = rows
        .iter()
        .filter(|row| row.deleted_at.is_none())
        .map(|row| row.filename.as_str())
        .collect();
    let mut claimed: HashSet<String> = HashSet::new();
    for row in rows {
        if row.deleted_at.is_some() && live_names.contains(row.filename.as_str()) {
            continue;
        }
        let rel_path = format!("{assets_rel}/{}", row.filename);
        let abs = resolved.root.join(&rel_path);
        let bytes = std::fs::read(&abs);
        claimed.insert(row.filename.clone());
        match (row.deleted_at.is_some(), bytes) {
            // Live row, file present: clean (ensure the state row) or byte
            // drift (the file wins).
            (false, Ok(bytes)) => {
                let hash = file_hash(&bytes);
                if hash == row.sha256 {
                    ensure_state_recorded(
                        resolved,
                        &mirror.states,
                        &rel_path,
                        &hash,
                        &ticket.revision,
                    )?;
                    // TCK-4wqq type refresh: a clean row whose stored mime
                    // the detector now disagrees with (written before it
                    // knew the type) heals — bookkeeping, nothing bumps.
                    let mime = detect_mime(&row.filename, &bytes);
                    if mime != row.mime {
                        resolved.store.refresh_asset_mime(&row.id, mime)?;
                        report
                            .notes
                            .push(format!("asset {} type: {} → {mime}", row.id, row.mime));
                    }
                } else {
                    let mime = detect_mime(&row.filename, &bytes);
                    resolved.store.reconcile_asset(
                        id,
                        Some(&row.id),
                        &row.filename,
                        mime,
                        bytes.len() as i64,
                        &hash,
                    )?;
                    ensure_state_recorded(
                        resolved,
                        &mirror.states,
                        &rel_path,
                        &hash,
                        &ticket.revision,
                    )?;
                    report.imported.push(ImportNote {
                        path: rel_path,
                        fields: vec!["bytes".to_string()],
                        desc_lines: None,
                        spec_lines: None,
                        reanchored: 0,
                        reanchor_fuzzy: 0,
                        reanchor_drifted: 0,
                        ..ImportNote::default()
                    });
                }
            }
            // Live row, file missing: attention — never fabricated. The
            // recorded hash we still hold names exactly what git can
            // restore; `asset remove` is the way to mean it.
            (false, Err(err)) if err.kind() == std::io::ErrorKind::NotFound => {
                report.conflicts.push(ConflictRecord {
                    path: rel_path.clone(),
                    file_hash: row.sha256.clone(),
                    db_rev: ticket.revision.clone(),
                    reason: format!(
                        "asset file is missing (row {} records it) — restore from git history \
                         (git checkout -- {}) or run `ticket task {id} asset remove {}`",
                        row.id, rel_path, row.id
                    ),
                    duplicate: None,
                    regressed: None,
                });
            }
            // Tombstoned row, file still on disk: the removal's crash
            // window when untouched — finish it; a genuine existential
            // conflict when the file was replaced after the removal.
            (true, Ok(bytes)) => {
                let hash = file_hash(&bytes);
                let recorded = recorded_hash_for(&mirror.states, &rel_path);
                if recorded == hash {
                    std::fs::remove_file(&abs).map_err(|err| {
                        TicketError::new(
                            ErrorKind::Io,
                            format!("cannot delete the removed asset file {rel_path}: {err}"),
                        )
                    })?;
                    resolved.store.mirror_delete_path(&rel_path)?;
                } else {
                    report.conflicts.push(ConflictRecord {
                        path: rel_path.clone(),
                        file_hash: hash,
                        db_rev: ticket.revision.clone(),
                        reason: "asset was removed but its file is still on disk with bytes \
                                 this clone did not remove — resolve with ticket sync --keep-file (re-register \
                                 the new bytes) or --keep-db (keep it removed; the file is \
                                 archived)"
                            .to_string(),
                        duplicate: None,
                        regressed: None,
                    });
                }
            }
            // Tombstoned row, file gone: drop the stale state row, done.
            (true, Err(err)) if err.kind() == std::io::ErrorKind::NotFound => {
                resolved.store.mirror_delete_path(&rel_path)?;
            }
            (false, Err(err)) | (true, Err(err)) => {
                return Err(TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read the asset file {rel_path}: {err}"),
                ));
            }
        }
    }

    // Orphans: on-disk asset files with no row at all (hand drops, and
    // `asset add`'s file-before-row crash window). Strays (dotfiles, temp
    // artifacts) are not assets.
    let orphans: Vec<String> = list_asset_files(resolved, &assets_rel)?
        .into_iter()
        .filter(|name| !claimed.contains(name) && asset_log::is_safe_name(name))
        .collect();
    let log_usable = (report.imported.is_empty() && orphans.is_empty())
        || !eventlog::classify::<asset_log::Op>(resolved, mirror, id)?.needs_import();
    for name in orphans {
        if !log_usable {
            break; // its record is the log's conflict, reported by the import
        }
        let rel_path = format!("{assets_rel}/{name}");
        let bytes = std::fs::read(resolved.root.join(&rel_path)).map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot read the asset file {rel_path}: {err}"),
            )
        })?;
        let hash = file_hash(&bytes);
        let mime = detect_mime(&name, &bytes);
        resolved
            .store
            .reconcile_asset(id, None, &name, mime, bytes.len() as i64, &hash)?;
        ensure_state_recorded(resolved, &mirror.states, &rel_path, &hash, &ticket.revision)?;
        report.imported.push(ImportNote {
            path: rel_path,
            fields: Vec::new(),
            desc_lines: None,
            spec_lines: None,
            reanchored: 0,
            reanchor_fuzzy: 0,
            reanchor_drifted: 0,
            ..ImportNote::default()
        });
    }
    // TCK-5yyv: what this pass registered travels in the log. A log the
    // import could not read keeps its bytes (and its own record).
    if log_usable && !report.imported.is_empty() {
        report
            .written
            .extend(eventlog::write::<asset_log::Op>(resolved, rel_dir, ticket)?);
    }
    Ok(report)
}

/// Record the mirror_state row for an asset file unless a matching row
/// (same path, same hash) already exists — the crash-window heal and the
/// post-adoption registration. `mirror_record` is an upsert, so a stale
/// row (hash of older bytes) is refreshed, not duplicated.
fn ensure_state_recorded(
    resolved: &ResolvedProject,
    states: &[crate::model::MirrorState],
    rel_path: &str,
    hash: &str,
    ticket_revision: &str,
) -> Result<(), TicketError> {
    let recorded = states
        .iter()
        .any(|state| state.path == rel_path && state.hash == hash);
    if !recorded {
        resolved
            .store
            .mirror_record(rel_path, hash, &crate::clock::now_utc(), ticket_revision)?;
    }
    Ok(())
}

/// The recorded hash of one exact asset path (the pre-reconcile snapshot),
/// or empty when the path was never recorded.
fn recorded_hash_for(states: &[crate::model::MirrorState], rel_path: &str) -> String {
    states
        .iter()
        .find(|state| state.path == rel_path)
        .map(|state| state.hash.clone())
        .unwrap_or_default()
}

/// Asset file names directly under a ticket's `assets/` directory, sorted,
/// skipping the non-asset strays (dotfiles and temp artifacts).
fn list_asset_files(
    resolved: &ResolvedProject,
    assets_rel: &str,
) -> Result<Vec<String>, TicketError> {
    let dir = resolved.root.join(assets_rel);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(TicketError::new(
                ErrorKind::Io,
                format!("cannot list the assets directory {}: {err}", dir.display()),
            ))
        }
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.') && !name.starts_with(".tmp"))
        .collect();
    names.sort();
    Ok(names)
}
