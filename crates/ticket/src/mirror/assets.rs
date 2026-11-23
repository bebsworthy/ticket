//! Asset reconcile (TCK-0086, reworked by TCK-8n07; SPEC §5.2.1): the sync
//! engine's half of the file-authoritative asset design. The bytes live only
//! in the mirror file (`<dir>/assets/<name>`); this pass converges the rows
//! with what is on disk, once per ticket per sync/mutation pass, after
//! `assets.jsonl` replayed. [`plan`] reads, [`reconcile_one`] applies:
//!
//! 1. **Pairing** is by name, live assets first (TCK-payc). A removed asset
//!    claims a file only when no live asset holds its name.
//! 2. **Clean** (file hash == row `sha256`): record `mirror_state` if the
//!    row is missing or stale (the crash-window heal), and refresh the
//!    row's mime when detection now disagrees with it (TCK-4wqq).
//! 3. **Byte drift**: **the file wins**. Its bytes become the asset's next
//!    version; filename and caption are kept (the edits touch disjoint
//!    fields, and a single byte copy cannot half-change).
//! 4. **Renames**: a file no asset holds is a live asset whose own file is
//!    gone when its sha256 is in that asset's version history and the pair
//!    is the only one for both ([`asset_log::pair_renames`]). Id, caption
//!    and references survive a hand `mv` — and the crash window of `asset
//!    update --name`.
//! 5. **Orphans** that remain are adopted under the content-derived id:
//!    hand-dropped files, `asset add`'s file-before-row crash window, files
//!    whose `assets.jsonl` another tool never wrote.
//! 6. **Missing** (live asset, no file, no remove event) is a CONFLICT,
//!    never a fabrication: git history has the bytes, or `--keep-file`
//!    accepts the deletion.
//! 7. A **removed asset's file** still on disk is the removal's crash window
//!    when it has the recorded hash (the removal is finished), a CONFLICT
//!    otherwise.
//!
//! **Guards** ([`guard`]): a git-lfs pointer and a text file with conflict
//! markers stand for bytes git has not settled. They are a conflict, never
//! imported, adopted or paired.
//!
//! **While the log holds events this clone could not replay** the files may
//! be theirs, so nothing here acts: the log's own conflict (or that of the
//! name two live assets share, [`settle_names`]) is the record.
//!
//! What the pass registered is appended to `assets.jsonl` at its end
//! (TCK-5yyv). Reconcile writes are bookkeeping, not user mutations: they
//! never bump the ticket's `modified_at` (the mirror files did not change
//! because of the ticket), and their events carry no actor.

use std::collections::{BTreeSet, HashSet};

use crate::asset_log::{self, Event, FoldAsset, FoldState, Op};
use crate::assets::{detect_mime, is_own_spelling, ASSET_DIR};
use crate::error::{ErrorKind, TicketError};
use crate::hashes::{file_hash, sha8};
use crate::mirror::duplicates::shell_word;
use crate::mirror::import::{AssetRenamed, ConflictRecord, ImportNote};
use crate::mirror::{eventlog, locate_ticket_in, DirIndex, RegenReport, TicketMirror};
use crate::model::{Asset, AssetKind, MirrorState, Ticket};
use crate::project::resolution::ResolvedProject;
use crate::store::{AssetRename, NewBytes};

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
/// store queries (discrepancy reads and writes fire only when the world
/// actually moved).
pub fn reconcile_one(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    mirror: &TicketMirror,
    rows: &[Asset],
) -> Result<RegenReport, TicketError> {
    let mut report = RegenReport::default();
    let Some(rel_dir) = &mirror.rel_dir else {
        return Ok(report);
    };
    let plan = plan(resolved, ticket, mirror, rows)?;
    for step in plan.steps {
        apply(resolved, ticket, mirror, step, &mut report)?;
    }
    report.conflicts.extend(plan.conflicts);
    // TCK-5yyv: what this pass registered travels in the log.
    if !report.imported.is_empty() {
        report
            .written
            .extend(eventlog::write::<Op>(resolved, rel_dir, ticket)?);
    }
    Ok(report)
}

/// What the reconcile would do with one ticket's asset files.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    steps: Vec<Step>,
    /// What only a human can settle, one record per file.
    pub(crate) conflicts: Vec<ConflictRecord>,
}

impl Plan {
    /// The files whose import is pending, as `(path, sha256)`: a live
    /// asset's path, with the bytes the pass would give it.
    pub(crate) fn pending(&self) -> Vec<(String, String)> {
        self.steps
            .iter()
            .filter_map(|step| match step {
                Step::Drift { file, .. } => Some((file.rel_path.clone(), file.sha256.clone())),
                Step::Rename { old_path, file, .. } => {
                    Some((old_path.clone(), file.sha256.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// The pass would change more than bookkeeping.
    pub(crate) fn changes(&self) -> bool {
        self.steps
            .iter()
            .any(|step| !matches!(step, Step::Clean { .. } | Step::Forget(_)))
    }
}

/// One thing the reconcile does.
#[derive(Debug)]
enum Step {
    /// The file holds the asset's bytes.
    Clean { asset: Asset, file: AssetFile },
    /// The file holds other bytes: the asset's next version.
    Drift { asset: Asset, file: AssetFile },
    /// The asset's file is gone and `file` is it.
    Rename {
        asset: Asset,
        old_path: String,
        file: AssetFile,
    },
    /// No asset's file.
    Adopt(AssetFile),
    /// A removed asset's untouched file.
    FinishRemoval(String),
    /// A removed asset's file is gone, its recorded hash is not.
    Forget(String),
}

/// One file of an `assets/` directory, read.
#[derive(Debug, Clone)]
pub(crate) struct AssetFile {
    pub(crate) name: String,
    pub(crate) rel_path: String,
    pub(crate) sha256: String,
    pub(crate) size: i64,
    pub(crate) mime: &'static str,
    pub(crate) guard: Option<Guard>,
}

impl AssetFile {
    pub(crate) fn bytes(&self) -> NewBytes<'_> {
        NewBytes {
            mime: self.mime,
            size: self.size,
            sha256: &self.sha256,
            path: &self.rel_path,
        }
    }
}

/// Read the file `name` of `assets_rel`; `None` when there is none. Bytes
/// that are the asset's own (`expected`) need no guard.
pub(crate) fn read_file(
    resolved: &ResolvedProject,
    assets_rel: &str,
    name: &str,
    expected: Option<&str>,
) -> Result<Option<AssetFile>, TicketError> {
    let rel_path = format!("{assets_rel}/{name}");
    let bytes = match std::fs::read(resolved.root.join(&rel_path)) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(TicketError::new(
                ErrorKind::Io,
                format!("cannot read the asset file {rel_path}: {err}"),
            ))
        }
    };
    let mime = detect_mime(name, &bytes);
    let sha256 = file_hash(&bytes);
    let guard = match expected {
        Some(expected) if expected == sha256 => None,
        _ => guard(mime, &bytes),
    };
    Ok(Some(AssetFile {
        name: name.to_string(),
        rel_path,
        sha256,
        size: bytes.len() as i64,
        mime,
        guard,
    }))
}

/// Bytes that stand for an asset's bytes instead of being them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Guard {
    /// A git-lfs pointer file: the bytes were not downloaded.
    LfsPointer,
    /// A text file git left conflict markers in.
    Markers,
}

impl Guard {
    /// The conflict's reason for the file at `path`.
    pub(crate) fn reason(self, path: &str) -> String {
        match self {
            Guard::LfsPointer => "a git-lfs pointer, not the asset's bytes — run git lfs pull \
                                  (neither --keep-file nor --keep-db applies)"
                .to_string(),
            Guard::Markers => format!(
                "git conflict markers in a text asset — take one side (git checkout --ours -- \
                 {path}, or --theirs) or edit it; ticket sync --keep-file imports it as it is",
                path = shell_word(path)
            ),
        }
    }
}

/// The longest file that is read as a git-lfs pointer (the format's limit).
const LFS_POINTER_MAX: usize = 1024;
const LFS_POINTER_START: &[u8] = b"version https://git-lfs.github.com/spec/v1";

fn guard(mime: &str, bytes: &[u8]) -> Option<Guard> {
    if bytes.len() < LFS_POINTER_MAX && bytes.starts_with(LFS_POINTER_START) {
        return Some(Guard::LfsPointer);
    }
    if !AssetKind::from_mime(mime).is_text() {
        return None;
    }
    let mut lines = bytes.split(|byte| *byte == b'\n');
    (lines.any(|line| line.starts_with(b"<<<<<<< "))
        && lines.any(|line| line.starts_with(b">>>>>>> ")))
    .then_some(Guard::Markers)
}

/// Read one ticket's asset files against its rows (see the module docs for
/// the order). Writes nothing — the read-only audit previews with it.
pub(crate) fn plan(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    mirror: &TicketMirror,
    rows: &[Asset],
) -> Result<Plan, TicketError> {
    let mut plan = Plan::default();
    let Some(rel_dir) = &mirror.rel_dir else {
        return Ok(plan);
    };
    let assets_rel = format!("{rel_dir}/{ASSET_DIR}");
    let path_of = |name: &str| format!("{assets_rel}/{name}");
    let conflict = |path: String, file_hash: &str, reason: String| ConflictRecord {
        path,
        file_hash: file_hash.to_string(),
        db_rev: ticket.revision.clone(),
        reason,
        duplicate: None,
        regressed: None,
    };
    let listing = list_asset_files(resolved, &assets_rel)?;

    // Live assets first.
    let live: Vec<&Asset> = rows.iter().filter(|row| row.deleted_at.is_none()).collect();
    let live_names: HashSet<&str> = live.iter().map(|row| row.filename.as_str()).collect();
    let mut present: Vec<(&Asset, AssetFile)> = Vec::new();
    // With the file: the directory spells its name in another case.
    let mut gone: Vec<(&Asset, Option<AssetFile>)> = Vec::new();
    for row in live {
        match read_file(resolved, &assets_rel, &row.filename, Some(&row.sha256))? {
            Some(file) if listing.contains(&row.filename) => present.push((row, file)),
            file => gone.push((row, file)),
        }
    }

    // A removed asset claims its name only when no live asset holds it —
    // otherwise the path (and its recorded hash) is the live file's, and
    // finishing the removal would delete live bytes.
    let removed_names: BTreeSet<&str> = rows
        .iter()
        .filter(|row| row.deleted_at.is_some())
        .map(|row| row.filename.as_str())
        .filter(|name| !live_names.contains(name))
        .collect();
    let mut steps: Vec<Step> = Vec::new();
    for name in &removed_names {
        let path = path_of(name);
        let recorded = recorded_hash_for(&mirror.states, &path);
        match read_file(resolved, &assets_rel, name, None)? {
            None if recorded.is_empty() => {}
            None => steps.push(Step::Forget(path)),
            Some(file) if file.sha256 == recorded => steps.push(Step::FinishRemoval(path)),
            Some(file) => plan.conflicts.push(conflict(
                path.clone(),
                &file.sha256,
                match file.guard {
                    Some(Guard::LfsPointer) => Guard::LfsPointer.reason(&path),
                    _ => "asset was removed but its file is still on disk with bytes this clone \
                          did not remove — resolve with ticket sync --keep-file (re-register \
                          the new bytes) or --keep-db (keep it removed; the file is archived)"
                        .to_string(),
                },
            )),
        }
    }

    let mut files: Vec<AssetFile> = Vec::new();
    for name in &listing {
        if live_names.contains(name.as_str())
            || removed_names.contains(name.as_str())
            || !asset_log::is_safe_name(name)
        {
            continue;
        }
        if let Some(file) = read_file(resolved, &assets_rel, name, None)? {
            match file.guard {
                Some(guard) => plan.conflicts.push(conflict(
                    file.rel_path.clone(),
                    &file.sha256,
                    guard.reason(&file.rel_path),
                )),
                None => files.push(file),
            }
        }
    }

    let mut renames: Vec<Step> = Vec::new();
    let mut missing: Vec<ConflictRecord> = Vec::new();
    if !gone.is_empty() {
        let state = resolved.store.asset_fold(&ticket.id)?;
        let unheld: Vec<(String, String)> = files
            .iter()
            .map(|file| (file.name.clone(), file.sha256.clone()))
            .collect();
        let gone_assets: Vec<&FoldAsset> = gone
            .iter()
            .filter_map(|(row, _)| state.asset(&row.id))
            .collect();
        let pairs = asset_log::pair_renames(&unheld, &gone_assets);
        for (row, spelled) in gone {
            let old_path = path_of(&row.filename);
            let paired = pairs
                .iter()
                .find(|(_, id)| *id == row.id)
                .and_then(|(name, _)| take(&mut files, |file| file.name == *name));
            if let Some(file) = paired {
                renames.push(Step::Rename {
                    asset: row.clone(),
                    old_path,
                    file,
                });
            } else if let Some(file) = spelled {
                // The one file under both spellings is this asset's.
                let own = resolved.root.join(&old_path);
                take(&mut files, |file| {
                    is_own_spelling(&resolved.root.join(&file.rel_path), &own)
                });
                present.push((row, file));
            } else {
                missing.push(conflict(
                    old_path.clone(),
                    &row.sha256,
                    missing_reason(&ticket.id, row, state.asset(&row.id), &unheld, &path_of),
                ));
            }
        }
    }
    plan.conflicts.extend(missing);

    for (row, file) in present {
        let asset = row.clone();
        if file.sha256 == row.sha256 {
            plan.steps.push(Step::Clean { asset, file });
        } else if let Some(guard) = file.guard {
            plan.conflicts.push(conflict(
                file.rel_path.clone(),
                &file.sha256,
                guard.reason(&file.rel_path),
            ));
        } else {
            steps.push(Step::Drift { asset, file });
        }
    }
    steps.extend(renames);
    steps.extend(files.into_iter().map(Step::Adopt));

    // Only a discrepancy asks whether the log is readable: the clean pass
    // reads nothing more.
    if (!steps.is_empty() || !plan.conflicts.is_empty())
        && eventlog::classify::<Op>(resolved, mirror, &ticket.id)?.needs_import()
    {
        plan.conflicts.clear();
        return Ok(plan);
    }
    plan.steps.extend(steps);
    Ok(plan)
}

/// Are the files of a ticket's `assets/` other than its live assets' — is
/// there something besides their bytes for [`plan`] to look at? Reads names,
/// hashes nothing.
pub(crate) fn listing_differs(
    resolved: &ResolvedProject,
    rel_dir: &str,
    rows: &[Asset],
) -> Result<bool, TicketError> {
    let listing = list_asset_files(resolved, &format!("{rel_dir}/{ASSET_DIR}"))?;
    let live: BTreeSet<&str> = rows
        .iter()
        .filter(|row| row.deleted_at.is_none())
        .map(|row| row.filename.as_str())
        .collect();
    Ok(live != listing.iter().map(String::as_str).collect())
}

/// Remove and return the first element `pick` names.
fn take<T>(items: &mut Vec<T>, pick: impl Fn(&T) -> bool) -> Option<T> {
    let index = items.iter().position(pick)?;
    Some(items.remove(index))
}

/// Why a live asset's missing file is a conflict, and the ways out: git has
/// the bytes, under this name or the one they were stored with; or the
/// deletion is meant.
fn missing_reason(
    ticket: &str,
    row: &Asset,
    asset: Option<&FoldAsset>,
    unheld: &[(String, String)],
    path_of: &dyn Fn(&str) -> String,
) -> String {
    let path = shell_word(&path_of(&row.filename));
    let stored_as = asset
        .and_then(|asset| asset.versions.last())
        .map(|version| version.name.as_str())
        .filter(|name| *name != row.filename)
        .map(|name| format!(" {}", shell_word(&path_of(name))))
        .unwrap_or_default();
    let candidates: Vec<&str> = unheld
        .iter()
        .filter(|(_, sha)| asset.is_some_and(|asset| asset.had(sha)))
        .map(|(name, _)| name.as_str())
        .collect();
    let ambiguous = if candidates.is_empty() {
        String::new()
    } else {
        format!(
            "; it may be {}, which is not the only match — give that file its name back to keep \
             the asset",
            candidates.join(" or ")
        )
    };
    format!(
        "asset file is missing (row {id} records it, sha {sha}) — restore it from git (git \
         checkout -- {path}; git log --all -- {path}{stored_as} finds its bytes), or accept the \
         deletion with ticket sync --keep-file or `ticket task {ticket} asset remove \
         {id}`{ambiguous}",
        id = row.id,
        sha = sha8(&row.sha256),
    )
}

/// Do one step of the plan.
fn apply(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    mirror: &TicketMirror,
    step: Step,
    report: &mut RegenReport,
) -> Result<(), TicketError> {
    let store = &resolved.store;
    match step {
        Step::Clean { asset, file } => {
            ensure_state_recorded(resolved, &mirror.states, &file, &ticket.revision)?;
            // TCK-4wqq type refresh: a clean row whose stored mime the
            // detector now disagrees with (written before it knew the type)
            // heals — bookkeeping, nothing bumps.
            if file.mime != asset.mime {
                store.refresh_asset_mime(&asset.id, file.mime)?;
                report.notes.push(format!(
                    "asset {} type: {} → {}",
                    asset.id, asset.mime, file.mime
                ));
            }
        }
        Step::Drift { asset, file } => {
            store.reconcile_asset(
                &ticket.id,
                Some(&asset.id),
                &asset.filename,
                file.mime,
                file.size,
                &file.sha256,
            )?;
            ensure_state_recorded(resolved, &mirror.states, &file, &ticket.revision)?;
            report.imported.push(note(file.rel_path, &["bytes"]));
        }
        Step::Rename {
            asset,
            old_path,
            file,
        } => {
            store.reconcile_rename(
                &ticket.id,
                &asset.id,
                &AssetRename {
                    filename: &file.name,
                    mime: file.mime,
                    old_path: &old_path,
                    new_path: &file.rel_path,
                },
                &file.bytes(),
            )?;
            report.imported.push(renamed_note(
                old_path,
                &asset.id,
                &asset.filename,
                &file.name,
            ));
        }
        Step::Adopt(file) => {
            store.reconcile_asset(
                &ticket.id,
                None,
                &file.name,
                file.mime,
                file.size,
                &file.sha256,
            )?;
            ensure_state_recorded(resolved, &mirror.states, &file, &ticket.revision)?;
            report.imported.push(note(file.rel_path, &[]));
        }
        Step::FinishRemoval(path) => {
            std::fs::remove_file(resolved.root.join(&path)).map_err(|err| {
                TicketError::new(
                    ErrorKind::Io,
                    format!("cannot delete the removed asset file {path}: {err}"),
                )
            })?;
            store.mirror_delete_path(&path)?;
        }
        Step::Forget(path) => {
            store.mirror_delete_path(&path)?;
        }
    }
    Ok(())
}

/// The import note of one asset file.
pub(crate) fn note(path: String, fields: &[&str]) -> ImportNote {
    ImportNote {
        path,
        fields: fields.iter().map(|field| field.to_string()).collect(),
        ..ImportNote::default()
    }
}

/// The import note of a detected rename; `path` is the old file's.
fn renamed_note(path: String, asset: &str, from: &str, to: &str) -> ImportNote {
    ImportNote {
        renamed: Some(Box::new(AssetRenamed {
            from: from.to_string(),
            to: to.to_string(),
            asset: asset.to_string(),
        })),
        ..note(path, &["renamed"])
    }
}

// --- two live assets on one name (TCK-8n07) -------------------------------------------

/// What a merged event set makes of the names two live assets share.
#[derive(Debug, Default)]
pub(crate) struct SharedNames {
    /// Renames the files on disk prove: the set with these has no shared
    /// name (when `conflicts` is empty).
    pub(crate) events: Vec<Event>,
    /// One note per rename.
    pub(crate) notes: Vec<ImportNote>,
    /// One record per name that stays shared, on the file's path.
    pub(crate) conflicts: Vec<ConflictRecord>,
}

/// The events of the database and of a log file, as one set.
pub(crate) fn merged_events(
    resolved: &ResolvedProject,
    ticket: &str,
    file: &[Event],
) -> Result<Vec<Event>, TicketError> {
    let mut events = resolved.store.asset_events(ticket)?;
    events.extend(file.iter().cloned());
    Ok(crate::eventlog::sort_dedupe(events))
}

/// [`merged_events`] with the ticket's log file. One that cannot be read is
/// [`ErrorKind::Conflict`].
pub(crate) fn merged_log(
    resolved: &ResolvedProject,
    ticket: &str,
    rel_dir: &str,
) -> Result<Vec<Event>, TicketError> {
    let bytes = eventlog::read::<Op>(resolved, rel_dir)?.unwrap_or_default();
    let parsed = asset_log::parse_log(&bytes)
        .map_err(|reason| TicketError::new(ErrorKind::Conflict, reason))?;
    merged_events(resolved, ticket, &parsed.events)
}

/// Settle the names two live assets share after two branches' logs came
/// together, as far as the files prove it: when the file is one holder's and
/// every other holder's bytes are in a file no asset holds (both sides of an
/// add/add were kept), those are renames. Every other shared name is a
/// conflict. An id collision in `merged` is [`ErrorKind::Conflict`].
pub(crate) fn settle_names(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    rel_dir: &str,
    merged: &[Event],
) -> Result<SharedNames, TicketError> {
    let mut out = SharedNames::default();
    let state =
        asset_log::fold(merged).map_err(|reason| TicketError::new(ErrorKind::Conflict, reason))?;
    let shared = state.name_conflicts();
    if shared.is_empty() {
        return Ok(out);
    }
    let assets_rel = format!("{rel_dir}/{ASSET_DIR}");
    let claimed: HashSet<&str> = state
        .assets
        .iter()
        .map(|asset| asset.file.as_str())
        .collect();
    let listing = list_asset_files(resolved, &assets_rel)?;
    let mut unheld: Vec<(String, String)> = Vec::new();
    for name in &listing {
        if claimed.contains(name.as_str()) || !asset_log::is_safe_name(name) {
            continue;
        }
        if let Some(file) = read_file(resolved, &assets_rel, name, None)? {
            if file.guard.is_none() {
                unheld.push((file.name, file.sha256));
            }
        }
    }
    let mut shared_files = Vec::new();
    for (name, ids) in &shared {
        shared_files.push((name, ids, read_file(resolved, &assets_rel, name, None)?));
    }
    // Every asset that could be one of those files: the shared names' other
    // holders, and the live assets whose own file is gone.
    let others = |name: &str, file: &Option<AssetFile>| -> Vec<&FoldAsset> {
        let keeper = state.name_keeper(name, file.as_ref().map(|file| file.sha256.as_str()));
        state
            .live()
            .filter(|asset| asset.file == name && keeper.is_none_or(|keep| keep.id != asset.id))
            .collect()
    };
    let is_shared = |name: &str| shared.iter().any(|(file, _)| file == name);
    let gone: Vec<&FoldAsset> = state
        .live()
        .filter(|asset| !is_shared(&asset.file) && !listing.contains(&asset.file))
        .chain(
            shared_files
                .iter()
                .flat_map(|(name, _, file)| others(name, file)),
        )
        .collect();
    let pairs = asset_log::pair_renames(&unheld, &gone);

    let mut stamps: Vec<(String, i64)> = merged
        .iter()
        .map(|event| (event.at.clone(), event.n))
        .collect();
    for (name, ids, file) in &shared_files {
        let path = format!("{assets_rel}/{name}");
        let owned = file.as_ref().is_some_and(|file| {
            let holders = |asset: &&FoldAsset| asset.file == **name && asset.had(&file.sha256);
            state.live().filter(holders).count() == 1
        });
        let paired: Option<Vec<(&FoldAsset, &str)>> = others(name, file)
            .into_iter()
            .map(|asset| {
                let (file, _) = pairs.iter().find(|(_, id)| *id == asset.id)?;
                Some((asset, file.as_str()))
            })
            .collect();
        match paired.filter(|_| owned) {
            Some(paired) => {
                for (asset, to) in paired {
                    let event = rename_event(&mut stamps, asset, to, None);
                    out.events.push(event);
                    out.notes
                        .push(renamed_note(path.clone(), &asset.id, name, to));
                }
            }
            None => out.conflicts.push(ConflictRecord {
                reason: shared_reason(&state, ids, &path, file.as_ref()),
                file_hash: file.as_ref().map(|f| f.sha256.clone()).unwrap_or_default(),
                path,
                db_rev: ticket.revision.clone(),
                duplicate: None,
                regressed: None,
            }),
        }
    }
    Ok(out)
}

/// The conflicts [`settle_names`] would leave of the events the log file
/// has and the database lacks (none when the file or the set cannot be read:
/// the log's own conflict).
pub(crate) fn preview_names(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    rel_dir: &str,
) -> Result<Vec<ConflictRecord>, TicketError> {
    let shared = merged_log(resolved, &ticket.id, rel_dir)
        .and_then(|merged| settle_names(resolved, ticket, rel_dir, &merged));
    match shared {
        Ok(shared) => Ok(shared.conflicts),
        Err(err) if err.kind == ErrorKind::Conflict => Ok(Vec::new()),
        Err(err) => Err(err),
    }
}

/// The next event on `asset`, stamped after everything in `stamps` (which
/// it joins).
pub(crate) fn next_event(
    stamps: &mut Vec<(String, i64)>,
    asset: &str,
    by: Option<String>,
    op: Op,
) -> Event {
    let (at, n) = asset_log::next_stamp(stamps, "", &crate::clock::now_utc());
    stamps.push((at.clone(), n));
    Event::new(&at, n, asset, by, op)
}

/// [`next_event`] for a rename to `to`.
pub(crate) fn rename_event(
    stamps: &mut Vec<(String, i64)>,
    asset: &FoldAsset,
    to: &str,
    by: Option<String>,
) -> Event {
    let op = Op::Rename {
        file: to.to_string(),
        from: asset.file.clone(),
    };
    next_event(stamps, &asset.id, by, op)
}

fn shared_reason(
    state: &FoldState,
    ids: &[String],
    path: &str,
    file: Option<&AssetFile>,
) -> String {
    let holders: Vec<String> = ids
        .iter()
        .filter_map(|id| state.asset(id))
        .map(|asset| format!("{} (sha {})", asset.id, sha8(&asset.sha256)))
        .collect();
    let head = format!(
        "two live assets hold this name after a merge: {}",
        holders.join(" and ")
    );
    let word = shell_word(path);
    let Some(file) = file else {
        return format!(
            "{head}; its file is missing — restore one side (git checkout --ours -- {word}, or \
             --theirs), or give each its own name with ticket sync --keep-db"
        );
    };
    if let Some(guard) = file.guard {
        return format!("{head}; their file is {}", guard.reason(path));
    }
    let keeper = state.name_keeper(&file.name, Some(&file.sha256));
    let keeper_id = keeper.map(|asset| asset.id.as_str()).unwrap_or_default();
    let dir = path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or(path);
    format!(
        "{head}; the file (sha {}) is {} — ticket sync --keep-file removes the others, --keep-db \
         renames them; to keep both, put the other bytes beside it (git show <rev>:{word} > \
         {}/<name>) and sync again",
        sha8(&file.sha256),
        if keeper.is_some_and(|asset| asset.had(&file.sha256)) {
            format!("{keeper_id}'s")
        } else {
            format!("neither's and goes to {keeper_id}, changed last")
        },
        shell_word(dir),
    )
}

/// Record the mirror_state row for an asset file unless a matching row
/// (same path, same hash) already exists — the crash-window heal and the
/// post-adoption registration. `mirror_record` is an upsert, so a stale
/// row (hash of older bytes) is refreshed, not duplicated.
fn ensure_state_recorded(
    resolved: &ResolvedProject,
    states: &[MirrorState],
    file: &AssetFile,
    ticket_revision: &str,
) -> Result<(), TicketError> {
    let recorded = states
        .iter()
        .any(|state| state.path == file.rel_path && state.hash == file.sha256);
    if !recorded {
        resolved.store.mirror_record(
            &file.rel_path,
            &file.sha256,
            &crate::clock::now_utc(),
            ticket_revision,
        )?;
    }
    Ok(())
}

/// The recorded hash of one exact asset path (the pre-reconcile snapshot),
/// or empty when the path was never recorded.
fn recorded_hash_for(states: &[MirrorState], rel_path: &str) -> String {
    states
        .iter()
        .find(|state| state.path == rel_path)
        .map(|state| state.hash.clone())
        .unwrap_or_default()
}

/// Asset file names directly under a ticket's `assets/` directory, sorted,
/// skipping the non-asset strays (dotfiles and temp artifacts).
pub(crate) fn list_asset_files(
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
