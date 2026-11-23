//! The conflict-resolution half of `ticket sync` (TCK-0018, SPEC §5.2.1
//! steps 2c/3–4, Q-003): Ticket never decides alone when both sides
//! changed, so every resolution here is an explicit human choice relayed
//! through the flags or the TTY picker.
//!
//! - **Path forms** (both flags): the exact project-root-relative path, or
//!   `<ID>:<basename>` / `<ID>:*` globs resolved against the CURRENT
//!   conflict set (recomputed on demand — there is no stored queue).
//!   Anything else is an error listing the candidates.
//! - **`--keep-file`** = the TCK-0017 import with the DB-unchanged guard
//!   removed: parse → validate → apply through the normal mutation helpers
//!   (hashes, revision, FTS and comment re-anchoring all run), then land
//!   the canonical bytes for that one file. A parse/validation failure is
//!   a hard error with nothing applied (transactional per file).
//! - **`--keep-db`** = guarded discard: the hand-edited bytes are archived
//!   to `.ticket/lost+found/<id>-<stem>-<timestamp>.md` BEFORE the
//!   canonical render overwrites the file (the ordering is
//!   acceptance-critical), and lost+found is never pruned by anything.
//!   The deleted-with-recorded-hash conflict resolves here by regenerating
//!   the file (nothing to archive).
//! - **TTY picker**: per remaining conflict, the warning line plus a
//!   unified diff (file side vs the canonical regenerate side, via
//!   `similar`), paged through `less -R` when long, and the
//!   `keep [f]ile · keep [d]b · [s]kip` prompt (`dialoguer`).
//! - **Non-TTY**: after the flagged conflicts are processed, the report
//!   lists every remaining conflict with the two copy-pasteable commands
//!   (byte-pinned shapes, [`suggested_commands`]) and the run exits 2.

use std::io::Write as _;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

use crate::clock::now_utc;
use crate::error::{ErrorKind, TicketError};
use crate::mirror::import::{ConflictRecord, ImportNote};
use crate::mirror::{self, locate_ticket, MIRROR_FILES};
use crate::project::resolution::ResolvedProject;
use crate::server::events;
use crate::store::QuestionFilter;
use crate::sync::ticket_dir_id;
use crate::tty;

/// The picker's prompt line (spec-exact).
pub const PROMPT: &str = "keep [f]ile · keep [d]b · [s]kip";

/// Diffs longer than this many lines go through the pager.
const PAGE_AT_LINES: usize = 40;

/// One picker decision for a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// The file side wins (force-import).
    KeepFile,
    /// The database side wins (archive + regenerate).
    KeepDb,
}

// --- report notes -------------------------------------------------------------------

/// One `--keep-db` resolution (the report/JSON unit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptDbNote {
    /// The regenerated file (project-root-relative).
    pub path: String,
    /// Where the discarded hand edit was archived (`.ticket/lost+found/…`),
    /// or `None` when the file was deleted with its hash recorded — there
    /// were no bytes to preserve, only a file to bring back.
    pub archived_to: Option<String>,
}

impl KeptDbNote {
    /// The segment after the `kept db: <n>` label.
    pub fn line_body(&self) -> String {
        match &self.archived_to {
            Some(archive) => format!("{} · hand edit archived to {archive}", self.path),
            None => format!(
                "{} · file was deleted with its hash recorded — regenerated from the database",
                self.path
            ),
        }
    }

    /// The `--json` object of this note.
    pub fn json(&self) -> Value {
        json!({
            "path": self.path,
            "archived_to": self.archived_to,
        })
    }
}

// --- path forms ---------------------------------------------------------------------

/// The basename of a `/`-separated relative path.
fn basename(path: &str) -> &str {
    path.rsplit_once('/').map(|(_, name)| name).unwrap_or(path)
}

/// The ticket id a conflicted path belongs to (`docs/tasks/<ID>-slug/ticket.md`
/// → `<ID>`), via the same greedy directory-name shape the audit uses.
pub fn conflict_ticket_id(path: &str) -> Option<String> {
    let dir = path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or(path);
    let dir_name = dir.rsplit_once('/').map(|(_, name)| name).unwrap_or(dir);
    ticket_dir_id(dir_name)
}

/// Resolve one `--keep-file`/`--keep-db` argument against the current
/// conflict set. Forms: exact relative path, `<ID>:<basename>`, `<ID>:*`
/// (every current conflict of that ticket). An empty or non-matching spec
/// is an error listing the candidates. Returns the matched conflict paths
/// in conflict-set order.
pub fn resolve_conflict_paths(
    spec: &str,
    conflicts: &[ConflictRecord],
) -> Result<Vec<String>, TicketError> {
    let candidates: Vec<&str> = conflicts.iter().map(|c| c.path.as_str()).collect();
    let unknown = || {
        let listing = if candidates.is_empty() {
            "none — the project has no unresolved conflicts".to_string()
        } else {
            candidates.join(" · ")
        };
        Err(TicketError::new(
            ErrorKind::NotFound,
            format!("no current conflict matches '{spec}' — candidates: {listing}"),
        )
        .with_details(json!({ "spec": spec, "candidates": candidates })))
    };
    if let Some((id, rest)) = spec.split_once(':') {
        let of_ticket =
            |record: &ConflictRecord| conflict_ticket_id(&record.path).as_deref() == Some(id);
        let matched: Vec<String> = conflicts
            .iter()
            .filter(|record| of_ticket(record) && (rest == "*" || basename(&record.path) == rest))
            .map(|record| record.path.clone())
            .collect();
        if matched.is_empty() {
            return unknown();
        }
        Ok(matched)
    } else if conflicts.iter().any(|record| record.path == spec) {
        Ok(vec![spec.to_string()])
    } else {
        unknown()
    }
}

/// Refuse a `--keep-file`/`--keep-db` argument that names a duplicate-id
/// directory (TCK-0103) — the directory itself, any path inside it, or an
/// `<ID>:…` form of a duplicated id. Two directories sharing an id are two
/// tickets, not a file side and a DB side: neither flag can settle it, so
/// the error carries the manual fix instead of doing something half-right.
pub fn refuse_duplicate_spec(
    flag: &str,
    spec: &str,
    duplicates: &[mirror::DuplicateId],
) -> Result<(), TicketError> {
    let path = spec.trim_end_matches('/');
    for duplicate in duplicates {
        let named_dir = duplicate
            .dirs
            .iter()
            .find(|dir| path == dir.as_str() || path.starts_with(&format!("{dir}/")));
        let named_id = spec
            .split_once(':')
            .is_some_and(|(id, _)| id == duplicate.id);
        if named_dir.is_none() && !named_id {
            continue;
        }
        return Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "{flag} {spec}: {} is carried by {} directories ({}) — that is two tickets, not a \
                 file/database conflict, so {flag} cannot settle it; {}",
                duplicate.id,
                duplicate.dirs.len(),
                duplicate.dirs.join(", "),
                duplicate.hint()
            ),
        )
        .with_details(duplicate.json()));
    }
    Ok(())
}

/// The two copy-pasteable resolution commands for one conflicted path —
/// the byte-pinned non-TTY listing and `--json` suggestion strings
/// (machine-actionable; the skill relays them verbatim). The keep-file
/// side names the exact path; the keep-db side uses the short
/// `<ID>:<basename>` form; the two spaces after `--keep-db` align the
/// argument columns exactly as SPEC §5.2.1 renders them.
pub fn suggested_commands(path: &str) -> (String, String) {
    let keep_db_spec = match conflict_ticket_id(path) {
        Some(id) => format!("{id}:{}", basename(path)),
        None => path.to_string(),
    };
    (
        format!("ticket sync --keep-file {path}"),
        format!("ticket sync --keep-db  {keep_db_spec}"),
    )
}

/// The report lines attaching the two commands to one conflict entry.
pub fn resolve_lines(path: &str) -> [String; 2] {
    let (keep_file, keep_db) = suggested_commands(path);
    [
        format!("      resolve: {keep_file}"),
        format!("            or {keep_db}"),
    ]
}

// --- asset paths (TCK-0086) ---------------------------------------------------------

/// The `(ticket id, filename)` an asset conflict path names
/// (`docs/tasks/<ID>-slug/assets/<file>`), or `None` for every other path.
fn asset_file_of(path: &str) -> Option<(String, String)> {
    let (dir, filename) = path.rsplit_once('/')?;
    let ticket_dir = dir.strip_suffix(&format!("/{}", crate::assets::ASSET_DIR))?;
    let dir_name = ticket_dir
        .rsplit_once('/')
        .map(|(_, name)| name)
        .unwrap_or(ticket_dir);
    let id = crate::sync::ticket_dir_id(dir_name)?;
    Some((id, filename.to_string()))
}

/// Archive one discarded asset file — or the bytes a replace overwrites
/// (TCK-33rh) — to
/// `.ticket/lost+found/<id>-<filename>-<timestamp>.<ext>` — the text-file
/// archive's binary sibling: the original filename (extension included)
/// is preserved verbatim, the same-name re-archive takes `-2`, `-3`, …,
/// and lost+found is never pruned. Returns the archive path.
pub(crate) fn archive_asset(
    resolved: &ResolvedProject,
    id: &str,
    filename: &str,
    bytes: &[u8],
) -> Result<String, TicketError> {
    let dir = resolved.root.join(".ticket").join("lost+found");
    std::fs::create_dir_all(&dir).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot create the lost+found directory {}: {err}",
                dir.display()
            ),
        )
    })?;
    let stamp = now_utc();
    let mut name = format!("{id}-{filename}-{stamp}");
    let mut n = 1;
    while dir.join(&name).exists() {
        n += 1;
        name = format!("{id}-{filename}-{stamp}-{n}");
    }
    let abs = dir.join(&name);
    std::fs::write(&abs, bytes).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot archive the asset to {}: {err}", abs.display()),
        )
    })?;
    Ok(format!(".ticket/lost+found/{name}"))
}

// --- --keep-file --------------------------------------------------------------------

/// Force-import one conflicted file (the file side wins): the TCK-0017
/// import without the DB-unchanged guard, then the canonical bytes land
/// for that file only. The deleted-file conflict and `questions.md` (never
/// imported, Q-034) are hard errors pointing at `--keep-db`. Parse or
/// validation failures propagate before anything is applied.
pub fn apply_keep_file(resolved: &ResolvedProject, path: &str) -> Result<ImportNote, TicketError> {
    // TCK-0132: a theme file's file side — parsed and applied (an absent
    // file removes the theme).
    if let Some(slug) = mirror::themes::slug_of_path(resolved, path) {
        return mirror::themes::force_import(resolved, &slug);
    }
    // TCK-0132: a ticket another clone purged — the file side restores it.
    if let Some(id) = purged_conflict_id(resolved, path)? {
        return keep_file_purged(resolved, &id, path);
    }
    // TCK-0086: an asset conflict's keep-file side re-registers the file's
    // current bytes — restoring a tombstoned row, or re-importing into a
    // live one. The bytes on disk are the surviving truth; there is
    // nothing to parse.
    if let Some((id, filename)) = asset_file_of(path) {
        let bytes = std::fs::read(resolved.root.join(path)).map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot read the asset file {path}: {err}"),
            )
        })?;
        let sha256 = crate::hashes::file_hash(&bytes);
        let mime = crate::assets::detect_mime(&filename, &bytes);
        let ticket = resolved.store.get_ticket(&id)?.ok_or_else(|| {
            TicketError::new(
                ErrorKind::NotFound,
                format!("ticket {id} not found — cannot keep the file side of {path}"),
            )
        })?;
        if ticket.deleted_at.is_some() {
            return Err(TicketError::new(
                ErrorKind::Conflict,
                format!("ticket {id} is deleted — restore it before resolving its asset conflicts"),
            ));
        }
        let rows = resolved.store.list_assets(&id, true)?;
        let row = crate::assets::live_first_by_name(&rows, &filename);
        // TCK-5yyv: the restore event records who kept the file.
        resolved.stamp_actor()?;
        let fields = match row {
            // Existential conflict resolved: the tombstone lifts and the
            // replacement bytes import.
            Some(row) if row.deleted_at.is_some() => {
                resolved.store.restore_asset_with_bytes(
                    &id,
                    &row.id,
                    mime,
                    bytes.len() as i64,
                    &sha256,
                )?;
                vec!["restored".to_string()]
            }
            Some(row) => {
                resolved.store.reconcile_asset(
                    &id,
                    Some(&row.id),
                    &row.filename,
                    mime,
                    bytes.len() as i64,
                    &sha256,
                )?;
                vec!["bytes".to_string()]
            }
            // No row at all: the orphan-adoption case (normally auto-imported
            // by the reconcile; --keep-file still means the file wins).
            None => {
                resolved.store.reconcile_asset(
                    &id,
                    None,
                    &filename,
                    mime,
                    bytes.len() as i64,
                    &sha256,
                )?;
                Vec::new()
            }
        };
        let ticket = resolved.store.get_ticket(&id)?;
        let revision = ticket.map(|t| t.revision).unwrap_or_default();
        resolved
            .store
            .mirror_record(path, &sha256, &now_utc(), &revision)?;
        mirror::regenerate_assets(resolved, &id)?;
        if let Some(row) = row.filter(|row| row.deleted_at.is_some()) {
            events::emit(resolved, events::Change::asset("restored", &row.id, &id));
        }
        return Ok(ImportNote {
            path: path.to_string(),
            fields,
            desc_lines: None,
            spec_lines: None,
            reanchored: 0,
            reanchor_fuzzy: 0,
            reanchor_drifted: 0,
            ..ImportNote::default()
        });
    }
    let name = basename(path);
    let invalid_path = || {
        TicketError::new(
            ErrorKind::Invalid,
            format!("{path} is not a mirror file path of a known ticket"),
        )
    };
    let id = conflict_ticket_id(path).ok_or_else(invalid_path)?;
    if !MIRROR_FILES.contains(&name) && !mirror::is_event_log(name) {
        return Err(invalid_path());
    }
    if mirror::is_event_log(name) {
        // TCK-0131: the file side of a log is its events — replayed once
        // the file parses again (a still-broken file is a hard error), then
        // the database's own events are appended.
        let ticket = resolved.store.get_ticket(&id)?.ok_or_else(invalid_path)?;
        mirror::ensure_unique_dir(resolved, &id)?;
        let Some(rel_dir) = locate_ticket(resolved, &id)?.rel_dir else {
            return Err(TicketError::new(
                ErrorKind::NotFound,
                format!(
                    "ticket {id} has no mirror directory on disk — cannot import {name} from it"
                ),
            ));
        };
        return mirror::eventlog::force_import_named(resolved, &ticket, &rel_dir, name);
    }
    if !resolved.root.join(path).exists() {
        return Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "{path} is deleted (its generated hash is recorded) — there is nothing to \
                 import; regenerate it with ticket sync --keep-db {id}:{name}"
            ),
        ));
    }
    let ticket = resolved.store.get_ticket(&id)?.ok_or_else(invalid_path)?;
    // TCK-0103: never import from one of two directories sharing the id.
    mirror::ensure_unique_dir(resolved, &id)?;
    let Some(rel_dir) = locate_ticket(resolved, &id)?.rel_dir else {
        return Err(TicketError::new(
            ErrorKind::NotFound,
            format!("ticket {id} has no mirror directory on disk — cannot import {name} from it"),
        ));
    };
    let mut note = mirror::import::force_import_file(resolved, &ticket, &rel_dir, name)?;
    // TCK-0132: the other endpoints of imported `related` changes.
    for other in std::mem::take(&mut note.touched) {
        if other != id && resolved.store.get_ticket(&other)?.is_some() {
            mirror::regenerate_ticket(resolved, &other)?;
        }
    }
    // Land the canonical bytes for THIS file (never a full forced
    // regeneration — unresolved sibling conflicts must keep their bytes).
    let written = mirror::regenerate_file_forced(resolved, &id, name)?;
    // TCK-0130: ticket.md and history.log import as one unit, so the
    // sibling's hand edit was just absorbed too — land its canonical
    // bytes as well. A sibling deleted while its hash is recorded is its
    // own conflict and is left alone (never resurrected by a keep-file).
    if let Some(sibling) = match name {
        "ticket.md" => Some(mirror::HISTORY_LOG),
        mirror::HISTORY_LOG => Some("ticket.md"),
        _ => None,
    } {
        let present = resolved.root.join(&rel_dir).join(sibling).exists();
        let recorded = !resolved
            .store
            .mirror_states_with_prefix(&format!("{rel_dir}/{sibling}"))?
            .is_empty();
        if present || !recorded {
            mirror::regenerate_file_forced(resolved, &id, sibling)?;
        }
    }
    Ok(ImportNote {
        path: written,
        ..note
    })
}

// --- --keep-db ----------------------------------------------------------------------

/// Discard one conflicted hand edit (the database side wins): archive the
/// current bytes to lost+found BEFORE overwriting, then regenerate that
/// file's canonical render. A deleted-with-recorded-hash conflict resolves
/// here by regenerating (nothing to archive).
pub fn apply_keep_db(resolved: &ResolvedProject, path: &str) -> Result<KeptDbNote, TicketError> {
    // TCK-0132: a theme file's database side — archived, then rewritten
    // from the registry (or removed when the registry has no such theme).
    if let Some(slug) = mirror::themes::slug_of_path(resolved, path) {
        let (path, archived_to) = mirror::themes::keep_db(resolved, &slug)?;
        return Ok(KeptDbNote { path, archived_to });
    }
    // TCK-0132: a ticket another clone purged — the database side is the
    // purge: local files are archived first, then the ticket goes here too.
    if let Some(id) = purged_conflict_id(resolved, path)? {
        return keep_db_purged(resolved, &id, path);
    }
    // TCK-0086: an asset conflict's keep-db side keeps the tombstone —
    // the replacement bytes are archived (never pruned, never silent) and
    // the file goes, finishing the removal the human just confirmed.
    if let Some((id, filename)) = asset_file_of(path) {
        // TCK-payc: the path's row is the live one when any live asset
        // holds the name. Checked before anything is archived or deleted
        // (SPEC §10: a failing command writes nothing).
        let rows = resolved.store.list_assets(&id, true)?;
        if let Some(row) = crate::assets::live_first_by_name(&rows, &filename) {
            if row.deleted_at.is_none() {
                // A live row cannot be honored by keep-db (the bytes are
                // gone and the engine never fabricates) — its file is
                // restored or the asset removed instead.
                return Err(TicketError::new(
                    ErrorKind::Conflict,
                    format!(
                        "asset {} of {id} is live — its missing-file conflict resolves by \
                         restoring the file or running `ticket task {id} asset remove {}`",
                        row.id, row.id
                    ),
                ));
            }
        }
        let archived = if resolved.root.join(path).is_file() {
            let bytes = std::fs::read(resolved.root.join(path)).map_err(|err| {
                TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read the asset file {path}: {err}"),
                )
            })?;
            Some(archive_asset(resolved, &id, &filename, &bytes)?)
        } else {
            None
        };
        std::fs::remove_file(resolved.root.join(path)).ok();
        resolved.store.mirror_delete_path(path)?;
        return Ok(KeptDbNote {
            path: path.to_string(),
            archived_to: archived,
        });
    }
    let name = basename(path);
    let invalid_path = || {
        TicketError::new(
            ErrorKind::Invalid,
            format!("{path} is not a mirror file path of a known ticket"),
        )
    };
    let id = conflict_ticket_id(path).ok_or_else(invalid_path)?;
    if !MIRROR_FILES.contains(&name) && !mirror::is_event_log(name) {
        return Err(invalid_path());
    }
    let archived = if resolved.root.join(path).is_file() {
        let bytes = std::fs::read(resolved.root.join(path)).map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot read the mirror file {path}: {err}"),
            )
        })?;
        Some(archive_hand_edit(resolved, &id, path, &bytes)?)
    } else {
        None
    };
    // Ordering is the contract: the archive call above has already landed
    // on disk before the canonical render overwrites the file below.
    let written = mirror::regenerate_file_forced(resolved, &id, name)?;
    Ok(KeptDbNote {
        path: written,
        archived_to: archived,
    })
}

// --- purged tickets (TCK-0132) ------------------------------------------------------

/// The ticket id of a conflicted path when that id's latest `_purged.log`
/// entry is a purge (the purge-propagation and stale-adoption conflicts).
fn purged_conflict_id(
    resolved: &ResolvedProject,
    path: &str,
) -> Result<Option<String>, TicketError> {
    let Some(id) = conflict_ticket_id(path) else {
        return Ok(None);
    };
    let id = resolved.store.resolve_ticket_id(&id)?;
    Ok(mirror::purged::purged_ids(resolved)?
        .contains_key(&id)
        .then_some(id))
}

/// `--keep-file` on a purged ticket: append a `restore` line (the restore
/// propagates like the purge did), then bring the ticket back from its
/// files — a row still here lands every file (drifted ones force-imported
/// first), a directory without a row is adopted.
fn keep_file_purged(
    resolved: &ResolvedProject,
    id: &str,
    path: &str,
) -> Result<ImportNote, TicketError> {
    mirror::purged::append(resolved, mirror::purged::PurgeKind::Restore, id)?;
    let note = ImportNote {
        path: path.to_string(),
        fields: vec!["restored".to_string()],
        ..ImportNote::default()
    };
    if let Some(ticket) = resolved.store.get_ticket(id)? {
        mirror::ensure_unique_dir(resolved, id)?;
        let located = locate_ticket(resolved, id)?;
        if let Some(rel_dir) = &located.rel_dir {
            for name in ["ticket.md", "spec.md"] {
                let present = resolved.root.join(rel_dir).join(name).exists();
                if present
                    && mirror::classify_mirror_file(resolved, &located, name)?
                        == mirror::FileAudit::Drifted
                {
                    let ticket = resolved.store.get_ticket(id)?.unwrap_or(ticket.clone());
                    mirror::import::force_import_file(resolved, &ticket, rel_dir, name)?;
                }
            }
        }
        mirror::regenerate_ticket_forced(resolved, id)?;
        return Ok(note);
    }
    let rel_task = mirror::relative_task_dir(resolved)?;
    let dir_name = path
        .strip_prefix(&format!("{rel_task}/"))
        .and_then(|rest| rest.split('/').next())
        .ok_or_else(|| {
            TicketError::new(
                ErrorKind::Invalid,
                format!("{path} is not inside the task directory"),
            )
        })?
        .to_string();
    let mut pass = mirror::import::AdoptionPass::new(resolved, &rel_task)?;
    match mirror::import::adopt_dir(resolved, &rel_task, &dir_name, id, &mut pass)? {
        mirror::import::AdoptOutcome::Adopted(_, _) => Ok(note),
        mirror::import::AdoptOutcome::AdoptedPending(adopted, pending) => {
            mirror::import::finish_adoption(resolved, &adopted, &pending, &mut pass)?;
            Ok(note)
        }
        mirror::import::AdoptOutcome::Conflict(record) => Err(TicketError::new(
            ErrorKind::Invalid,
            format!("{} cannot be restored: {}", record.path, record.reason),
        )),
    }
}

/// `--keep-db` on a purged ticket: archive every file its directory still
/// holds to lost+found (never a silent loss), then purge it here too (a
/// row through the shared purge core; a bare directory is removed).
fn keep_db_purged(
    resolved: &ResolvedProject,
    id: &str,
    path: &str,
) -> Result<KeptDbNote, TicketError> {
    let mut archived_to = None;
    if let Some(rel_dir) = locate_ticket(resolved, id)?.rel_dir {
        let names = MIRROR_FILES.iter().copied().chain(mirror::EVENT_LOGS);
        for name in names {
            let rel_path = format!("{rel_dir}/{name}");
            if let Ok(bytes) = std::fs::read(resolved.root.join(&rel_path)) {
                let archive = archive_hand_edit(resolved, id, &rel_path, &bytes)?;
                archived_to.get_or_insert(archive);
            }
        }
    }
    if resolved.store.get_ticket(id)?.is_some() {
        crate::task::purge_core(resolved, id)?;
    } else {
        mirror::purge_ticket(resolved, id)?;
    }
    Ok(KeptDbNote {
        path: path.to_string(),
        archived_to,
    })
}

/// Archive one discarded hand edit to
/// `.ticket/lost+found/<id>-<stem>-<timestamp>.md` (the stem drops the
/// `.md` — the archive's own suffix supplies it; the timestamp is the one
/// clock helper's `now_utc()`). A same-second re-archive of the same file
/// takes a `-2`, `-3`, … suffix rather than overwriting — lost+found is
/// never pruned and never loses bytes. Returns the project-root-relative
/// archive path.
pub(crate) fn archive_hand_edit(
    resolved: &ResolvedProject,
    id: &str,
    rel_path: &str,
    bytes: &[u8],
) -> Result<String, TicketError> {
    let dir = resolved.root.join(".ticket").join("lost+found");
    std::fs::create_dir_all(&dir).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot create the lost+found directory {}: {err}",
                dir.display()
            ),
        )
    })?;
    let stem = basename(rel_path)
        .strip_suffix(".md")
        .unwrap_or_else(|| basename(rel_path));
    let stamp = now_utc();
    let mut name = format!("{id}-{stem}-{stamp}.md");
    let mut n = 1;
    while dir.join(&name).exists() {
        n += 1;
        name = format!("{id}-{stem}-{stamp}-{n}.md");
    }
    let abs = dir.join(&name);
    std::fs::write(&abs, bytes).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot archive the hand edit to {}: {err}", abs.display()),
        )
    })?;
    Ok(format!(".ticket/lost+found/{name}"))
}

// --- TTY picker ---------------------------------------------------------------------

/// The file-vs-database unified diff for one conflict (the picker's
/// display): the hand-edited bytes against the canonical regenerate side,
/// `--- file (hand edit)` / `+++ regenerate (database)` headers, 3 lines
/// of context. A deleted file shows the note instead (there are no file
/// bytes to diff). Rendering failures degrade to a note, never an error —
/// the picker must still offer the choice.
pub fn conflict_diff(resolved: &ResolvedProject, record: &ConflictRecord) -> String {
    // TCK-0086: binary assets have no text diff — name the two sides'
    // hashes so the picker still shows what differs.
    if let Some((id, filename)) = asset_file_of(&record.path) {
        let rows = resolved.store.list_assets(&id, true).unwrap_or_default();
        let row = crate::assets::live_first_by_name(&rows, &filename);
        return match row {
            Some(row) => format!(
                "(binary asset — no text diff; file sha {} vs row sha {})",
                &record.file_hash[..record.file_hash.len().min(8)],
                &row.sha256[..row.sha256.len().min(8)],
            ),
            None => "(binary asset — no text diff; the file side is not registered)".to_string(),
        };
    }
    // TCK-0132: a theme file against the registry row's render.
    let theme_side = mirror::themes::slug_of_path(resolved, &record.path)
        .map(|slug| mirror::themes::database_side(resolved, &slug));
    if let Some(database_side) = theme_side {
        let file_side = std::fs::read(resolved.root.join(&record.path))
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default();
        let diff = similar::TextDiff::from_lines(file_side.as_str(), database_side.as_str());
        return format!(
            "{}",
            diff.unified_diff()
                .context_radius(3)
                .header("file (hand edit)", "regenerate (database)")
        );
    }
    let Some(id) = conflict_ticket_id(&record.path) else {
        return format!("(cannot render a diff for {})", record.path);
    };
    let name = basename(&record.path);
    let Ok(Some(ticket)) = resolved.store.get_ticket(&id) else {
        return format!("(ticket {id} is gone — cannot render a diff)");
    };
    let database_side = match name {
        "ticket.md" => match resolved.store.ticket_links(&id) {
            Ok(links) => mirror::render_ticket_md_links(&ticket, &links),
            Err(_) => return format!("(cannot render the database side of {})", record.path),
        },
        "spec.md" => mirror::render_spec_md(&ticket),
        mirror::HISTORY_LOG => mirror::render_history_log(&ticket),
        log if mirror::is_event_log(log) => {
            match mirror::eventlog::render_named(&resolved.store, &id, log) {
                Ok(rendered) => rendered,
                Err(_) => return format!("(cannot render the database side of {})", record.path),
            }
        }
        "questions.md" => match resolved
            .store
            .list_questions(&id, &QuestionFilter::default())
        {
            Ok(questions) => mirror::render_questions_md(&ticket.id, &questions),
            Err(_) => return format!("(cannot render the database side of {})", record.path),
        },
        _ => return format!("(cannot render a diff for {})", record.path),
    };
    match std::fs::read(resolved.root.join(&record.path)) {
        Ok(bytes) => {
            let file_side = String::from_utf8_lossy(&bytes);
            let diff = similar::TextDiff::from_lines(file_side.as_ref(), database_side.as_ref());
            format!(
                "{}",
                diff.unified_diff()
                    .context_radius(3)
                    .header("file (hand edit)", "regenerate (database)")
            )
        }
        Err(_) => "(file deleted on disk — the database side regenerates it; --keep-file has \
                   nothing to import)"
            .to_string(),
    }
}

/// ANSI coloring for one diff line (only ever applied on a TTY; `less -R`
/// renders the escapes, the terminal renders them directly).
fn colorize_line(line: &str) -> String {
    if line.starts_with("---") || line.starts_with("+++") {
        format!("\x1b[1m{line}\x1b[0m")
    } else if line.starts_with('-') {
        format!("\x1b[31m{line}\x1b[0m")
    } else if line.starts_with('+') {
        format!("\x1b[32m{line}\x1b[0m")
    } else {
        line.to_string()
    }
}

/// Show one picker diff: printed when it fits, through `less -R` when it
/// is long (the only pager tried — a spawn failure falls back to printing
/// plain; the prompt continues either way).
pub fn show_diff(diff: &str) {
    let write_plain = |diff: &str| {
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        let _ = writeln!(out, "{diff}");
        let _ = out.flush();
    };
    if diff.lines().count() <= PAGE_AT_LINES {
        write_plain(diff);
        return;
    }
    let mut child = match Command::new("less").arg("-R").stdin(Stdio::piped()).spawn() {
        Ok(child) => child,
        Err(_) => {
            write_plain(diff);
            return;
        }
    };
    if let Some(stdin) = child.stdin.as_mut() {
        let _ = stdin.write_all(diff.as_bytes());
        let _ = stdin.flush();
    }
    drop(child.stdin.take()); // close so `less` exits after the last page
    let _ = child.wait();
}

/// What a conflicted path looks like on disk right now — its bytes'
/// hash, or `None` when absent (TCK-0136): the picker compares the
/// snapshot taken before a prompt with one taken after reacquiring the
/// mirror lock, and skips a path another process changed meanwhile.
pub fn conflict_snapshot(resolved: &ResolvedProject, path: &str) -> Option<String> {
    std::fs::read(resolved.root.join(path))
        .ok()
        .map(|bytes| crate::hashes::file_hash(&bytes))
}

/// One full picker round for a conflict: the warning line, the (colored,
/// possibly paged) diff, and the `keep [f]ile · keep [d]b · [s]kip`
/// prompt. Returns the decision, or `None` for skip. An unreadable answer
/// (stdin closed mid-prompt) is an operational error. Only called when
/// both stdin and stdout are terminals and the output is not `--json`
/// (the envelope must stay parseable).
pub fn pick_one(
    resolved: &ResolvedProject,
    record: &ConflictRecord,
) -> Result<Option<Resolution>, TicketError> {
    let diff = conflict_diff(resolved, record);
    let display = if tty::stdout_is_tty() {
        diff.lines()
            .map(colorize_line)
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        diff
    };
    println!("⚠ conflict: {} ({})", record.path, record.reason);
    println!();
    show_diff(&display);
    println!();
    let answer: String = dialoguer::Input::new()
        .with_prompt(PROMPT)
        .validate_with(
            |value: &String| match value.trim().to_ascii_lowercase().as_str() {
                "f" | "d" | "s" => Ok(()),
                _ => Err("answer f, d or s".to_string()),
            },
        )
        .interact_text()
        .map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot read the conflict picker answer: {err}"),
            )
        })?;
    Ok(match answer.trim().to_ascii_lowercase().as_str() {
        "f" => Some(Resolution::KeepFile),
        "d" => Some(Resolution::KeepDb),
        _ => None,
    })
}
