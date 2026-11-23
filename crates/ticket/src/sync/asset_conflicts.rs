//! `--keep-file` / `--keep-db` on an asset file (TCK-0086, TCK-8n07, SPEC
//! §5.2.1). The path names the file; what the two flags mean depends on why
//! it is a conflict:
//!
//! | | `--keep-file` | `--keep-db` |
//! |---|---|---|
//! | C1: a live asset's file is missing | accept the deletion | refused |
//! | C2: a removed asset's file holds other bytes | restore the asset with them | archive and delete the file |
//! | C3: two live assets on one name | the file's asset keeps it, the others are removed | the others are renamed |
//! | C4: conflict markers in a text asset | import as it is | refused |
//! | a git-lfs pointer | refused | refused (C2: archive and delete) |
//!
//! [`plan`] reads and validates everything a side needs; only then does
//! [`keep_file`] / [`keep_db`] write (SPEC §10: a failing command writes
//! nothing). [`check`] is the plan alone.

use crate::asset_log::{self, Event, FoldState, Op};
use crate::assets::{dedupe_asset_filename, live_first_by_name, ASSET_DIR};
use crate::clock::now_utc;
use crate::error::{ErrorKind, TicketError};
use crate::hashes::sha8;
use crate::mirror::assets::{self, AssetFile, Guard};
use crate::mirror::duplicates::shell_word;
use crate::mirror::eventlog::{self, LogState};
use crate::mirror::import::{AssetRenamed, ImportNote};
use crate::mirror::{self, locate_ticket};
use crate::model::{Asset, Ticket};
use crate::project::resolution::ResolvedProject;
use crate::server::events;

use super::resolve::{archive_asset, KeptDbNote, Resolution};

/// What one side of one conflict does.
enum Fix {
    /// C1: the deletion is meant.
    AcceptDeletion(Asset),
    /// C2: the removed asset comes back with the file's bytes.
    Restore(Asset, AssetFile),
    /// C2: the file goes to lost+found.
    Discard(AssetFile),
    /// C4: the file's bytes, as they are, into this asset (`None`: a new
    /// one).
    Import(Option<Asset>, AssetFile),
    /// C3: the events that leave the name to one asset.
    Share(Share),
}

/// The settlement of a shared name.
struct Share {
    events: Vec<Event>,
    /// Assets the name is taken from by removing them.
    removed: Vec<String>,
    /// Assets that get another name.
    renamed: Vec<AssetRenamed>,
    /// Where the removed assets' bytes are.
    notes: Vec<String>,
}

/// The ticket and directory an asset path is in.
struct Site {
    id: String,
    ticket: Ticket,
    rel_dir: String,
}

/// Would [`keep_file`] / [`keep_db`] accept this path? Writes nothing.
pub(super) fn check(
    resolved: &ResolvedProject,
    path: &str,
    id: &str,
    name: &str,
    side: Resolution,
) -> Result<(), TicketError> {
    plan(resolved, path, id, name, side).map(|_| ())
}

/// The file side wins.
pub(super) fn keep_file(
    resolved: &ResolvedProject,
    path: &str,
    id: &str,
    name: &str,
) -> Result<ImportNote, TicketError> {
    let (site, fix) = plan(resolved, path, id, name, Resolution::KeepFile)?;
    let store = &resolved.store;
    let id = &site.id;
    let emit = |kind: &'static str, asset: &str| {
        events::emit(resolved, events::Change::asset(kind, asset, id));
    };
    match fix {
        Fix::AcceptDeletion(asset) => {
            store.remove_asset(id, &asset.id)?;
            store.mirror_delete_path(path)?;
            mirror::regenerate_assets(resolved, id)?;
            emit_updated(resolved, id)?;
            emit("deleted", &asset.id);
            Ok(assets::note(path.to_string(), &["removed"]))
        }
        Fix::Restore(asset, file) => {
            store.restore_asset_with_bytes(id, &asset.id, file.mime, file.size, &file.sha256)?;
            land(resolved, &site, &file)?;
            emit("restored", &asset.id);
            Ok(assets::note(path.to_string(), &["restored"]))
        }
        Fix::Import(asset, file) => {
            store.reconcile_asset(
                id,
                asset.as_ref().map(|asset| asset.id.as_str()),
                &file.name,
                file.mime,
                file.size,
                &file.sha256,
            )?;
            land(resolved, &site, &file)?;
            let fields: &[&str] = if asset.is_some() { &["bytes"] } else { &[] };
            Ok(assets::note(path.to_string(), fields))
        }
        Fix::Share(share) => {
            settle(resolved, &site, &share)?;
            Ok(ImportNote {
                notes: share.notes,
                ..assets::note(path.to_string(), &["assets"])
            })
        }
        Fix::Discard(_) => Err(not_a_conflict(path)),
    }
}

/// The database side wins.
pub(super) fn keep_db(
    resolved: &ResolvedProject,
    path: &str,
    id: &str,
    name: &str,
) -> Result<KeptDbNote, TicketError> {
    let (site, fix) = plan(resolved, path, id, name, Resolution::KeepDb)?;
    let mut note = KeptDbNote {
        path: path.to_string(),
        archived_to: None,
        renamed: Vec::new(),
    };
    match fix {
        Fix::Discard(file) => {
            let abs = resolved.root.join(path);
            let io = |doing: &str, err: std::io::Error| {
                TicketError::new(
                    ErrorKind::Io,
                    format!("cannot {doing} the asset file {path}: {err}"),
                )
            };
            let bytes = std::fs::read(&abs).map_err(|err| io("read", err))?;
            let archived = archive_asset(resolved, &site.id, &file.name, &bytes)?;
            if let Err(err) = std::fs::remove_file(&abs) {
                let _ = std::fs::remove_file(resolved.root.join(&archived));
                return Err(io("delete", err));
            }
            resolved.store.mirror_delete_path(path)?;
            note.archived_to = Some(archived);
        }
        Fix::Share(share) => {
            settle(resolved, &site, &share)?;
            note.renamed = share.renamed;
        }
        Fix::AcceptDeletion(_) | Fix::Restore(..) | Fix::Import(..) => {
            return Err(not_a_conflict(path))
        }
    }
    Ok(note)
}

/// The picker's two sides of an asset conflict: the bytes have no text
/// diff, so their hashes.
pub(super) fn diff(resolved: &ResolvedProject, path: &str, id: &str, name: &str) -> String {
    let rows = resolved.store.list_assets(id, true).unwrap_or_default();
    let row = live_first_by_name(&rows, name);
    let file = std::fs::read(resolved.root.join(path))
        .ok()
        .map(|bytes| crate::hashes::file_hash(&bytes));
    match (row, file) {
        (Some(row), Some(sha256)) => format!(
            "(asset — no text diff; file sha {} vs row sha {})",
            sha8(&sha256),
            sha8(&row.sha256),
        ),
        (Some(row), None) => format!(
            "(asset — no file; row sha {}; keep [f]ile accepts the deletion)",
            sha8(&row.sha256),
        ),
        (None, _) => "(asset — no text diff; the file side is not registered)".to_string(),
    }
}

/// Everything `side` needs, read and validated.
fn plan(
    resolved: &ResolvedProject,
    path: &str,
    id: &str,
    name: &str,
    side: Resolution,
) -> Result<(Site, Fix), TicketError> {
    // TCK-5yyv: the events record who settled it.
    resolved.stamp_actor()?;
    let ticket = resolved.store.get_ticket(id)?.ok_or_else(|| {
        TicketError::new(
            ErrorKind::NotFound,
            format!("ticket {id} not found — cannot resolve {path}"),
        )
    })?;
    mirror::ensure_unique_dir(resolved, id)?;
    let mirror = locate_ticket(resolved, id)?;
    let rel_dir = match &mirror.rel_dir {
        Some(dir) if path == format!("{dir}/{ASSET_DIR}/{name}") => dir.clone(),
        _ => return Err(not_a_conflict(path)),
    };
    let require_live_ticket = || match ticket.deleted_at {
        None => Ok(()),
        Some(_) => Err(refuse(format!(
            "ticket {id} is deleted — restore it before resolving its asset conflicts"
        ))),
    };
    let assets_rel = format!("{rel_dir}/{ASSET_DIR}");
    let rows = resolved.store.list_assets(id, true)?;
    let live = rows
        .iter()
        .find(|row| row.filename == name && row.deleted_at.is_none());
    let expected = live.map(|row| row.sha256.as_str());
    let file = assets::read_file(resolved, &assets_rel, name, expected)?;

    let fix = match eventlog::classify::<Op>(resolved, &mirror, id)? {
        LogState::Conflict(reason) => {
            return Err(refuse(format!(
                "{rel_dir}/{} cannot be read ({reason}) — resolve it before {path}",
                asset_log::ASSET_LOG
            )))
        }
        LogState::Ahead => {
            require_live_ticket()?;
            let merged = assets::merged_log(resolved, id, &rel_dir)?;
            let shared = assets::settle_names(resolved, &ticket, &rel_dir, &merged)?;
            if !shared.conflicts.iter().any(|record| record.path == path) {
                return Err(not_a_conflict(path));
            }
            let share = ShareInput {
                resolved,
                assets_rel: &assets_rel,
                path,
                name,
                file: file.as_ref(),
                merged: &merged,
            };
            Fix::Share(match side {
                Resolution::KeepFile => share.remove_others()?,
                Resolution::KeepDb => share.rename_others()?,
            })
        }
        _ => match side {
            Resolution::KeepFile => {
                require_live_ticket()?;
                file_fix(resolved, path, id, name, &rows, live, file)?
            }
            Resolution::KeepDb => db_fix(path, id, &rows, name, live, file)?,
        },
    };
    let site = Site {
        id: id.to_string(),
        ticket,
        rel_dir,
    };
    Ok((site, fix))
}

/// The file side of everything but a shared name.
fn file_fix(
    resolved: &ResolvedProject,
    path: &str,
    id: &str,
    name: &str,
    rows: &[Asset],
    live: Option<&Asset>,
    file: Option<AssetFile>,
) -> Result<Fix, TicketError> {
    let Some(file) = file else {
        let asset = live.ok_or_else(|| not_a_conflict(path))?;
        return Ok(Fix::AcceptDeletion(asset.clone()));
    };
    if file.guard == Some(Guard::LfsPointer) {
        return Err(refuse(format!(
            "{path}: {}",
            Guard::LfsPointer.reason(path)
        )));
    }
    if let Some(asset) = live {
        return Ok(Fix::Import(Some(asset.clone()), file));
    }
    // The removed asset these bytes were, else the one removed last (ties:
    // the later row).
    let state = resolved.store.asset_fold(id)?;
    let removed = rows
        .iter()
        .filter(|row| row.filename == name)
        .max_by_key(|row| {
            let had = state
                .asset(&row.id)
                .is_some_and(|asset| asset.had(&file.sha256));
            (had, row.deleted_at.clone())
        });
    Ok(match removed {
        Some(asset) => Fix::Restore(asset.clone(), file),
        None => Fix::Import(None, file),
    })
}

/// The database side of everything but a shared name.
fn db_fix(
    path: &str,
    id: &str,
    rows: &[Asset],
    name: &str,
    live: Option<&Asset>,
    file: Option<AssetFile>,
) -> Result<Fix, TicketError> {
    let word = shell_word(path);
    // TCK-payc: the path is the live asset's when one holds the name. Its
    // bytes are in git or nowhere; the engine never fabricates them.
    if let Some(asset) = live {
        let way_out = match file {
            None => format!(
                "its missing-file conflict resolves by restoring the file (git checkout -- \
                 {word}; git log --all -- {word} finds it) or running `ticket task {id} asset \
                 remove {}`",
                asset.id
            ),
            Some(AssetFile {
                guard: Some(Guard::LfsPointer),
                ..
            }) => format!("{path} is {}", Guard::LfsPointer.reason(path)),
            Some(_) => format!(
                "its bytes are in git: take one side (git checkout --ours -- {word}, or \
                 --theirs), or import the file with ticket sync --keep-file"
            ),
        };
        return Err(refuse(format!(
            "asset {} of {id} is live — {way_out}",
            asset.id
        )));
    }
    let file = file.ok_or_else(|| not_a_conflict(path))?;
    if rows.iter().any(|row| row.filename == name) {
        return Ok(Fix::Discard(file));
    }
    Err(refuse(format!(
        "{path} is not registered as an asset, so the database has nothing to keep — {}",
        match file.guard {
            Some(guard) => guard.reason(path),
            None => "delete the file, or import it with ticket sync".to_string(),
        }
    )))
}

/// A name two live assets share, and what is on disk for it.
struct ShareInput<'a> {
    resolved: &'a ResolvedProject,
    assets_rel: &'a str,
    path: &'a str,
    name: &'a str,
    file: Option<&'a AssetFile>,
    merged: &'a [Event],
}

impl ShareInput<'_> {
    /// `--keep-file`: the name and the bytes stay with the file's asset, the
    /// others are removed.
    fn remove_others(&self) -> Result<Share, TicketError> {
        let word = shell_word(self.path);
        let Some(file) = self.file else {
            return Err(refuse(format!(
                "{} is missing — restore one side (git checkout --ours -- {word}, or --theirs), \
                 or give each asset its own name with ticket sync --keep-db",
                self.path
            )));
        };
        if let Some(guard) = file.guard {
            return Err(refuse(format!(
                "{}: {}",
                self.path,
                guard.reason(self.path)
            )));
        }
        let state = self.state()?;
        let keeper = state
            .name_keeper(self.name, Some(&file.sha256))
            .ok_or_else(|| not_a_conflict(self.path))?;
        let by = self.resolved.store.actor();
        let mut stamps = self.stamps();
        let mut share = Share {
            events: Vec::new(),
            removed: Vec::new(),
            renamed: Vec::new(),
            notes: Vec::new(),
        };
        if keeper.sha256 != file.sha256 {
            let op = Op::Replace {
                sha256: file.sha256.clone(),
                size: file.size,
                base: keeper.sha256.clone(),
            };
            let event = assets::next_event(&mut stamps, &keeper.id, by.clone(), op);
            share.events.push(event);
        }
        for asset in state.live().filter(|asset| asset.file == self.name) {
            if asset.id == keeper.id {
                continue;
            }
            let event = assets::next_event(&mut stamps, &asset.id, by.clone(), Op::Remove);
            share.events.push(event);
            share.removed.push(asset.id.clone());
            share.notes.push(format!(
                "asset {} removed: {} keeps the name {} — the removed bytes are sha {} (git log \
                 --all -- {word} finds them)",
                asset.id,
                keeper.id,
                self.name,
                sha8(&asset.sha256),
            ));
        }
        Ok(share)
    }

    /// `--keep-db`: every asset stays; all but the file's get a free name.
    fn rename_others(&self) -> Result<Share, TicketError> {
        let state = self.state()?;
        let keeper = state
            .name_keeper(self.name, self.file.map(|file| file.sha256.as_str()))
            .ok_or_else(|| not_a_conflict(self.path))?;
        let mut taken: Vec<String> = state.live().map(|asset| asset.file.clone()).collect();
        let mut on_disk: Vec<AssetFile> = Vec::new();
        for name in assets::list_asset_files(self.resolved, self.assets_rel)? {
            on_disk.extend(assets::read_file(
                self.resolved,
                self.assets_rel,
                &name,
                None,
            )?);
        }
        let by = self.resolved.store.actor();
        let mut stamps = self.stamps();
        let mut share = Share {
            events: Vec::new(),
            removed: Vec::new(),
            renamed: Vec::new(),
            notes: Vec::new(),
        };
        for asset in state.live().filter(|asset| asset.file == self.name) {
            if asset.id == keeper.id {
                continue;
            }
            // A file that holds the asset's own bytes is no obstacle.
            let mut unavailable = taken.clone();
            unavailable.extend(
                on_disk
                    .iter()
                    .filter(|file| !asset.had(&file.sha256))
                    .map(|file| file.name.clone()),
            );
            let to = dedupe_asset_filename(self.name.to_string(), &unavailable);
            let event = assets::rename_event(&mut stamps, asset, &to, by.clone());
            share.events.push(event);
            share.renamed.push(AssetRenamed {
                from: self.name.to_string(),
                to: to.clone(),
                asset: asset.id.clone(),
            });
            taken.push(to);
        }
        Ok(share)
    }

    fn state(&self) -> Result<FoldState, TicketError> {
        asset_log::fold(self.merged).map_err(refuse)
    }

    fn stamps(&self) -> Vec<(String, i64)> {
        self.merged
            .iter()
            .map(|event| (event.at.clone(), event.n))
            .collect()
    }
}

/// Land a shared name's settlement: its events join the log file, whose
/// events the database then takes in — unless another name of the ticket is
/// still shared; the file waits for that one.
fn settle(resolved: &ResolvedProject, site: &Site, share: &Share) -> Result<(), TicketError> {
    let id = &site.id;
    eventlog::append::<Op>(resolved, &site.rel_dir, &share.events)?;
    let report = mirror::regenerate_assets(resolved, id)?;
    if !report.conflicts.is_empty() {
        return Ok(());
    }
    emit_updated(resolved, id)?;
    let removed = share.removed.iter().map(|asset| ("deleted", asset));
    let renamed = share.renamed.iter().map(|to| ("updated", &to.asset));
    for (kind, asset) in removed.chain(renamed) {
        events::emit(resolved, events::Change::asset(kind, asset, id));
    }
    Ok(())
}

/// Record the file the database just took in, and write its event out.
fn land(resolved: &ResolvedProject, site: &Site, file: &AssetFile) -> Result<(), TicketError> {
    resolved.store.mirror_record(
        &file.rel_path,
        &file.sha256,
        &now_utc(),
        &site.ticket.revision,
    )?;
    mirror::regenerate_assets(resolved, &site.id)?;
    Ok(())
}

fn emit_updated(resolved: &ResolvedProject, id: &str) -> Result<(), TicketError> {
    let ticket = crate::task::require(resolved, id)?;
    events::emit(resolved, events::Change::task("updated", &ticket));
    Ok(())
}

fn refuse(message: String) -> TicketError {
    TicketError::new(ErrorKind::Conflict, message)
}

fn not_a_conflict(path: &str) -> TicketError {
    TicketError::new(
        ErrorKind::NotFound,
        format!("{path} is not an asset conflict — run ticket sync"),
    )
}
