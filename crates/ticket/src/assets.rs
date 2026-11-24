//! `ticket task <ID> asset …` command implementations (TCK-0086, SPEC §4.6):
//! `add` (path or `-` for stdin, with `--name`/`--caption`), `list`, `get`
//! (bytes to a file — never a terminal), `replace` (new bytes, the next
//! version), `update` (rename, caption), `versions`, and `remove` (soft
//! delete + mirror file removal).
//!
//! **File-first ordering is this module's contract** (SPEC §4.6): `add`
//! writes the mirror file (atomic temp + persist, mirror_state recorded —
//! the ordinary [`mirror::write_mirror_file`] path, poison hooks included)
//! BEFORE the row transaction commits. The two windows this creates both
//! heal: a crash between file and row leaves an orphan the sync reconcile
//! ADOPTS (a row never exists without bytes); a crash after the row commit
//! is an ordinary completed add. `remove` runs the row transaction first
//! and deletes the file after — its window (row tombstoned, file still
//! present, bytes matching the recorded hash) is the regenerate direction
//! the reconcile finishes automatically.
//!
//! `replace` and a rename are file-first too, but their names are taken, so
//! a failure after the file moved puts it back (SPEC §10). Their crash
//! windows: a replace leaves byte drift the reconcile imports; a rename
//! leaves the row's file missing beside an unknown file with its bytes,
//! which the reconcile recognizes as the rename (TCK-8n07). The bytes a
//! replace overwrites go to `.ticket/lost+found/` first: replaced
//! before a commit, they are in no git history.
//!
//! Every mutation runs the pre-write [`mirror::import_pass`] first (the
//! single-op rule all mutating commands follow) — which, since the
//! reconcile lives inside that pass, also imports any hand-replaced asset
//! bytes before the command acts on them.

use std::io::Read;
use std::path::Path;

use serde_json::json;

use crate::cli::CliContext;
use crate::consts::{ASSET_FILENAME_MAX_BYTES, ASSET_MAX_BYTES};
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::hashes::{file_hash, sha8};
use crate::mirror;
use crate::model::Asset;
use crate::project::resolution::ResolvedProject;
use crate::render;
use crate::server::events;
use crate::store::{AssetRename, CommentFilter, NewAsset, NewBytes, QuestionFilter};
use crate::sync::resolve::archive_asset;

/// The mirror-directory segment assets live under, inside a ticket's
/// directory. The name is part of the mirror layout contract (SPEC §4.6)
/// and of the in-document reference form (`assets/<file>`).
pub const ASSET_DIR: &str = "assets";

/// The asset row a filename belongs to, live first (TCK-payc): a removed
/// asset owns its filename only when no live asset holds it. Among
/// tombstones, the most recently deleted wins (ties: the later row — `rows`
/// come in creation order). The
/// resolution lookups (`--keep-file`, `--keep-db`, the picker) pair a
/// conflicted path to its row through here.
pub fn live_first_by_name<'a>(rows: &'a [Asset], filename: &str) -> Option<&'a Asset> {
    let named = || rows.iter().filter(|row| row.filename == filename);
    named().find(|row| row.deleted_at.is_none()).or_else(|| {
        // `max_by` keeps the last of equals.
        named().max_by(|a, b| a.deleted_at.cmp(&b.deleted_at))
    })
}

// --- add -------------------------------------------------------------------------

/// `task <ID> asset add <PATH>|‑ [--name] [--caption]` (env wrapper).
/// `PATH` `-` reads the bytes from stdin.
pub fn cmd_asset_add(
    id: &str,
    path: &str,
    name: Option<&str>,
    caption: Option<&str>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let raw_name = match name {
        Some(name) => name.to_string(),
        None if path == "-" => "attachment.bin".to_string(),
        None => Path::new(path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "attachment.bin".to_string()),
    };
    let mut resolved = crate::project::resolution::resolve(ctx)?;
    let source = open_source(path)?;
    add_with(&mut resolved, id, source, &raw_name, caption)
}

/// The bytes `PATH` names: `-` is stdin. A path resolves against the
/// CALLER's CWD, not the project root — `asset add ../shot.png` means the
/// caller's file.
fn open_source(path: &str) -> Result<Box<dyn Read>, TicketError> {
    if path == "-" {
        return Ok(Box::new(std::io::stdin()));
    }
    let file = std::fs::File::open(path).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot open asset source {path}: {err}"),
        )
    })?;
    Ok(Box::new(file))
}

/// Read an asset's bytes whole. The cap rides the read: oversized input
/// fails after ASSET_MAX_BYTES+1 bytes instead of buffering without bound
/// (the API inherits its cap from MAX_BODY — parity by construction). Empty
/// input is refused.
fn read_capped(input: impl Read) -> Result<Vec<u8>, TicketError> {
    let mut bytes = Vec::new();
    input
        .take(ASSET_MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| {
            TicketError::new(ErrorKind::Io, format!("cannot read the asset bytes: {err}"))
        })?;
    if bytes.len() > ASSET_MAX_BYTES {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "asset exceeds the {} cap ({} bytes read) — downscale or compress it first",
                human_size(ASSET_MAX_BYTES as i64),
                bytes.len()
            ),
        )
        .with_details(json!({
            "max_bytes": ASSET_MAX_BYTES,
            "read_bytes": bytes.len(),
        })));
    }
    if bytes.is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "empty asset input — an empty file is almost certainly a piping mistake; \
             point at a real file (or pipe bytes) instead",
        ));
    }
    Ok(bytes)
}

/// [`sanitize_asset_filename`], or the error that asks for a usable name.
fn usable_name(raw: &str) -> Result<String, TicketError> {
    sanitize_asset_filename(raw).ok_or_else(|| {
        TicketError::new(
            ErrorKind::Invalid,
            format!(
                "--name {raw:?} sanitizes to nothing (basename only, no control \
                 characters, no leading dots) — pass a usable --name"
            ),
        )
    })
}

/// The add core: read (capped) → sanitize → detect → file-first write →
/// row insert. See the module docs for the ordering contract.
pub fn add_with(
    resolved: &mut ResolvedProject,
    id: &str,
    input: impl Read,
    raw_name: &str,
    caption: Option<&str>,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let bytes = read_capped(input)?;
    let filename = usable_name(raw_name)?;
    // TCK-4wqq: the name is a detection input (the extension decides a text
    // asset's kind; it never overrides binary magic). The `-2` dedupe below
    // keeps the extension, so the detected type holds for the final name.
    let mime = detect_mime(&filename, &bytes);

    // TCK-0136: the cross-process mirror lock, held for the whole batch.
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-5yyv: the event records its actor (`by`).
    resolved.stamp_actor()?;
    // TCK-0103: the bytes need ONE directory — never pick between two
    // directories carrying this id.
    mirror::ensure_unique_dir(resolved, id)?;
    // Single-op import pass: hand edits to this ticket's files (including
    // hand-replaced asset bytes) absorb before this command acts.
    let pre_report = mirror::import_pass(resolved, id)?;

    let ticket = crate::task::require(resolved, id)?;
    let mirror_loc = mirror::locate_ticket(resolved, id)?;
    let rel_dir = match &mirror_loc.rel_dir {
        Some(rel_dir) => rel_dir.clone(),
        None => {
            // A live ticket always has a mirror dir in practice; recreate
            // rather than error when a crash or hand-delete took it.
            mirror::regenerate_ticket(resolved, id)?;
            mirror::locate_ticket(resolved, id)?
                .rel_dir
                .ok_or_else(|| {
                    TicketError::new(
                        ErrorKind::Storage,
                        format!("ticket {id} has no mirror directory even after regeneration"),
                    )
                })?
        }
    };

    // Live-name collision → a `-2` suffix BEFORE the extension (the same
    // shape directory-collision disambiguation uses). The (ticket, filename)
    // unique index is the backstop, not the mechanism.
    let filename = {
        let taken: Vec<String> = resolved
            .store
            .list_assets(id, false)?
            .into_iter()
            .map(|asset| asset.filename)
            .collect();
        dedupe_asset_filename(filename, &taken)
    };

    let sha256 = file_hash(&bytes);
    let assets_dir = format!("{rel_dir}/{ASSET_DIR}");
    // File-first: the bytes land (and their mirror_state row records) BEFORE
    // the metadata row exists. A crash here is the orphan the reconcile adopts.
    // The subdir must exist before the persist (the temp lands in the ticket
    // directory; the atomic rename targets `assets/<filename>`).
    let assets_abs = resolved.root.join(&assets_dir);
    std::fs::create_dir_all(&assets_abs).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot create the assets directory {}: {err}",
                assets_abs.display()
            ),
        )
    })?;
    mirror::write_mirror_file(
        resolved,
        &rel_dir,
        &format!("{ASSET_DIR}/{filename}"),
        &bytes,
        &ticket.revision,
        &crate::clock::now_utc(),
    )?;
    // Test-only crash hook (TCK-0086 kill-point window 7): with
    // `TICKET_TEST_POISON_ASSET_ROW=<filename>` the process aborts AFTER the
    // file + its mirror_state row landed but BEFORE the metadata row — the
    // exact orphan the reconcile adopts.
    if std::env::var("TICKET_TEST_POISON_ASSET_ROW").as_deref() == Ok(filename.as_str()) {
        std::process::abort();
    }
    let created = resolved.store.add_asset(
        id,
        NewAsset {
            filename: filename.clone(),
            mime: mime.to_string(),
            size: bytes.len() as i64,
            sha256: sha256.clone(),
            caption: caption.map(str::to_string),
        },
    );
    if let Err(err) = created {
        // The row insert failed after the file landed (unique-index race or
        // storage error). The file stays — the reconcile will adopt or the
        // remove path cleans it; the error is the truthful outcome either way.
        return Err(err);
    }
    let asset = created?;
    let reports = [pre_report, mirror::regenerate_assets(resolved, id)?];
    let refreshed = crate::task::require(resolved, id)?;
    events::emit(resolved, events::Change::task("updated", &refreshed));
    events::emit(resolved, events::Change::asset("created", &asset.id, id));

    let rel_path = format!("{assets_dir}/{filename}");
    let reference = asset.reference.clone();
    let markdown = format!(
        "{}\n  → {rel_path}\n  reference: {reference}",
        summary_line(&asset)
    );
    Ok(Output::new(
        markdown,
        json!({
            "asset": asset,
            "path": rel_path,
            "reference": reference,
        }),
    )
    .with_warnings(crate::task::drift_warnings(&reports))
    .with_notes(crate::task::import_notes(&reports)))
}

/// The first line a command that wrote an asset prints.
fn summary_line(asset: &Asset) -> String {
    format!(
        "asset {} · {} · {} · {} · {} · sha {}",
        asset.id,
        asset.filename,
        asset.kind,
        asset.mime,
        human_size(asset.size),
        sha8(&asset.sha256),
    )
}

// --- replace ---------------------------------------------------------------------

/// `task <ID> asset replace <ASSET> <PATH>|- [--if-sha]` (env wrapper).
pub fn cmd_asset_replace(
    id: &str,
    asset_id: &str,
    path: &str,
    if_sha: Option<&str>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let expected = if_sha.map(sha_prefix).transpose()?;
    let mut resolved = crate::project::resolution::resolve(ctx)?;
    let source = open_source(path)?;
    replace_with(
        &mut resolved,
        id,
        asset_id,
        source,
        expected.as_ref().map(std::slice::from_ref),
    )
}

/// A `--if-sha` value: the first 4 to 64 hex digits of a sha256.
fn sha_prefix(raw: &str) -> Result<String, TicketError> {
    let prefix = raw.to_ascii_lowercase();
    if !(4..=64).contains(&prefix.len()) || !prefix.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!("--if-sha {raw:?} is not a sha256 prefix (4 to 64 hex digits)"),
        ));
    }
    Ok(prefix)
}

/// The replace core: new bytes under the same id and name, as the next
/// version. `expected` (lowercase sha256 prefixes) guards the bytes the
/// caller saw: none of them the current sha256's is a Conflict whose details
/// carry `current_sha256`. The order is archive → file → row; a failure
/// undoes the steps before it. Bytes that are already the current ones
/// change nothing.
pub fn replace_with(
    resolved: &mut ResolvedProject,
    id: &str,
    asset_id: &str,
    input: impl Read,
    expected: Option<&[String]>,
) -> Result<Output, TicketError> {
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let bytes = read_capped(input)?;
    let sha256 = file_hash(&bytes);

    let _lock = mirror::lock::acquire(resolved)?;
    resolved.stamp_actor()?;
    mirror::ensure_unique_dir(resolved, id)?;
    let pre_report = mirror::import_pass(resolved, id)?;
    require_mutable(resolved, id)?;
    let before = resolved.store.get_asset(id, asset_id)?;
    if let Some(prefixes) = expected {
        if !prefixes
            .iter()
            .any(|prefix| before.sha256.starts_with(prefix.as_str()))
        {
            return Err(TicketError::new(
                ErrorKind::Conflict,
                format!(
                    "asset {} changed: its sha256 is now {} — read the current bytes \
                     (`ticket task {id} asset get {} -o <file>`) and retry with their sha",
                    before.id,
                    sha8(&before.sha256),
                    before.id,
                ),
            )
            .with_details(json!({ "current_sha256": before.sha256 })));
        }
    }
    let file = read_asset_file(resolved, id, &before)?;
    let rel_path = &file.rel_path;
    let (asset, archived) = if file.bytes == bytes && before.sha256 == sha256 {
        (before.clone(), None)
    } else {
        land_bytes(resolved, &before, &file, &bytes, &sha256)?
    };
    let reports = [pre_report, mirror::regenerate_assets(resolved, id)?];
    if asset.sha256 != before.sha256 {
        let refreshed = crate::task::require(resolved, id)?;
        events::emit(resolved, events::Change::task("updated", &refreshed));
        events::emit(resolved, events::Change::asset_replaced(&asset));
    }

    let reference = asset.reference.clone();
    let mut markdown = format!(
        "{} · v{}\n  → {rel_path}",
        summary_line(&asset),
        asset.version
    );
    if let Some(copy) = &archived {
        markdown.push_str(&format!(
            "\n  old bytes: sha {} · {} → {copy}",
            sha8(&file_hash(&file.bytes)),
            human_size(file.bytes.len() as i64),
        ));
    } else if asset.sha256 == before.sha256 {
        markdown.push_str("\n  unchanged: these are already the asset's bytes");
    }
    markdown.push_str(&format!("\n  reference: {reference}"));
    Ok(Output::new(
        markdown,
        json!({
            "asset": asset,
            "path": rel_path,
            "previous": {
                "version": before.version,
                "sha256": before.sha256,
                "size": before.size,
            },
            "archived": archived,
            "reference": reference,
        }),
    )
    .with_warnings(crate::task::drift_warnings(&reports))
    .with_notes(crate::task::import_notes(&reports)))
}

/// The write half of [`replace_with`]: the old bytes to lost+found, the new
/// ones to the file, then the row. Returns the copy's path (none when the
/// file already held the new bytes).
fn land_bytes(
    resolved: &ResolvedProject,
    before: &Asset,
    file: &AssetFile,
    bytes: &[u8],
    sha256: &str,
) -> Result<(Asset, Option<String>), TicketError> {
    let (id, filename) = (&before.ticket, &before.filename);
    let write = |bytes: &[u8]| {
        let name = format!("{ASSET_DIR}/{filename}");
        mirror::write_mirror_file_unrecorded(resolved, &file.rel_dir, &name, bytes)
    };
    let archived = (file.bytes != bytes)
        .then(|| archive_asset(resolved, id, filename, &file.bytes))
        .transpose()?;
    let written = match &archived {
        Some(_) => write(bytes),
        None => Ok(()),
    };
    let stored = written.and_then(|()| {
        resolved.store.replace_asset(
            id,
            &before.id,
            &NewBytes {
                mime: detect_mime(filename, bytes),
                size: bytes.len() as i64,
                sha256,
                path: &file.rel_path,
            },
        )
    });
    if let (Err(_), Some(copy)) = (&stored, &archived) {
        // The copy goes only once the file holds the old bytes again.
        let intact = std::fs::read(resolved.root.join(&file.rel_path))
            .is_ok_and(|current| current == file.bytes);
        if intact || write(&file.bytes).is_ok() {
            let _ = std::fs::remove_file(resolved.root.join(copy));
        }
    }
    Ok((stored?, archived))
}

/// The ticket, refused when it is deleted — before a file-first command
/// touches the file.
fn require_mutable(resolved: &ResolvedProject, id: &str) -> Result<(), TicketError> {
    let ticket = crate::task::require(resolved, id)?;
    if ticket.deleted_at.is_some() {
        return Err(crate::store::deleted_mutation_error(id, &ticket));
    }
    Ok(())
}

/// A live asset's mirror file, read whole.
struct AssetFile {
    rel_dir: String,
    rel_path: String,
    bytes: Vec<u8>,
}

/// Read the asset's mirror file; a missing one is [`missing_file_error`].
fn read_asset_file(
    resolved: &ResolvedProject,
    id: &str,
    asset: &Asset,
) -> Result<AssetFile, TicketError> {
    let mirror = mirror::locate_ticket(resolved, id)?;
    let Some(rel_dir) = mirror.rel_dir else {
        return Err(missing_file_error(id, asset));
    };
    let rel_path = format!("{rel_dir}/{ASSET_DIR}/{}", asset.filename);
    let bytes = std::fs::read(resolved.root.join(&rel_path)).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            missing_file_error(id, asset)
        } else {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot read the asset file {rel_path}: {err}"),
            )
        }
    })?;
    Ok(AssetFile {
        rel_dir,
        rel_path,
        bytes,
    })
}

// --- update ----------------------------------------------------------------------

/// `task <ID> asset update <ASSET> [--name] [--caption]` (env wrapper).
pub fn cmd_asset_update(
    id: &str,
    asset_id: &str,
    name: Option<&str>,
    caption: Option<&str>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    if name.is_none() && caption.is_none() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "asset update changes nothing without a flag — pass --name <FILE>, \
             --caption <TEXT> ('' clears it) or both",
        ));
    }
    let mut resolved = crate::project::resolution::resolve(ctx)?;
    update_with(&mut resolved, id, asset_id, caption.map(Some), name)
}

/// The update core — the CLI verb and the API's PATCH. `caption`: `None`
/// leaves it, `Some(None)` or an empty text clears it. `name`: the new
/// filename, sanitized; a name that is taken is a Conflict, never deduped.
/// One operation: an invalid half writes nothing of the other. What is
/// already so changes nothing. The order of a rename is file → row; a
/// failed row puts the file back.
pub fn update_with(
    resolved: &mut ResolvedProject,
    id: &str,
    asset_id: &str,
    caption: Option<Option<&str>>,
    name: Option<&str>,
) -> Result<Output, TicketError> {
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let caption = caption.map(|text| text.filter(|text| !text.is_empty()));
    let name = name.map(usable_name).transpose()?;

    let _lock = mirror::lock::acquire(resolved)?;
    resolved.stamp_actor()?;
    mirror::ensure_unique_dir(resolved, id)?;
    let pre_report = mirror::import_pass(resolved, id)?;
    require_mutable(resolved, id)?;
    let before = resolved.store.get_asset(id, asset_id)?;
    let name = name.filter(|name| *name != before.filename);
    let old_references = match name {
        Some(_) => Some(references(resolved, id, &before.filename)?),
        None => None,
    };
    let asset = match &name {
        Some(name) => rename(resolved, id, &before, caption, name)?,
        None => resolved.store.update_asset(id, &before.id, caption, None)?,
    };
    let reports = [pre_report, mirror::regenerate_assets(resolved, id)?];
    if asset.filename != before.filename || asset.caption != before.caption {
        let refreshed = crate::task::require(resolved, id)?;
        events::emit(resolved, events::Change::task("updated", &refreshed));
        events::emit(resolved, events::Change::asset("updated", &asset.id, id));
    }

    let reference = asset.reference.clone();
    let mut markdown = format!(
        "{}\n  caption: {}",
        summary_line(&asset),
        asset.caption.as_deref().unwrap_or("(none)")
    );
    let mut data = json!({ "asset": asset, "reference": reference });
    if let Some(uses) = old_references {
        markdown.push_str(&format!(
            "\n  renamed: {} → {}\n  {}",
            before.filename,
            asset.filename,
            uses.line(&before.filename),
        ));
        data["renamed_from"] = json!(before.filename);
        data["old_references"] = uses.json();
    }
    markdown.push_str(&format!("\n  reference: {reference}"));
    Ok(Output::new(markdown, data)
        .with_warnings(crate::task::drift_warnings(&reports))
        .with_notes(crate::task::import_notes(&reports)))
}

/// The rename half of [`update_with`]: file first, then the row (caption
/// included) and the file's `mirror_state` path in one transaction.
fn rename(
    resolved: &ResolvedProject,
    id: &str,
    before: &Asset,
    caption: Option<Option<&str>>,
    name: &str,
) -> Result<Asset, TicketError> {
    let holder = resolved
        .store
        .list_assets(id, false)?
        .into_iter()
        .find(|asset| asset.filename == name);
    if let Some(holder) = holder {
        return Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "{name:?} is the name of asset {} on {id} — pick another --name, or rename or \
                 remove that one first",
                holder.id
            ),
        )
        .with_details(json!({ "filename": name, "asset": holder.id })));
    }
    let file = read_asset_file(resolved, id, before)?;
    let new_path = format!("{}/{ASSET_DIR}/{name}", file.rel_dir);
    let old_abs = resolved.root.join(&file.rel_path);
    let new_abs = resolved.root.join(&new_path);
    refuse_taken_path(&old_abs, &new_abs, &new_path)?;
    let moved = |from: &Path, to: &Path| {
        std::fs::rename(from, to).map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot rename the asset file to {}: {err}", to.display()),
            )
        })
    };
    moved(&old_abs, &new_abs)?;
    // Test-only crash hook (TCK-33rh): the file has its new name, the row
    // and the recorded path still the old one.
    if std::env::var("TICKET_TEST_POISON_ASSET_ROW").as_deref() == Ok(name) {
        std::process::abort();
    }
    let stored = resolved.store.update_asset(
        id,
        &before.id,
        caption,
        Some(&AssetRename {
            filename: name,
            mime: detect_mime(name, &file.bytes),
            old_path: &file.rel_path,
            new_path: &new_path,
        }),
    );
    if stored.is_err() {
        let _ = moved(&new_abs, &old_abs);
    }
    stored
}

/// Refuse a rename onto a file that is on disk without being a live asset's
/// (git paused the import, a conflict is open): the rename would overwrite
/// it. On a file system that ignores case, `a.png` IS `a.PNG` — renaming a
/// file to a spelling of its own name is fine.
fn refuse_taken_path(from: &Path, to: &Path, rel_path: &str) -> Result<(), TicketError> {
    let taken = match std::fs::symlink_metadata(to) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => {
            return Err(TicketError::new(
                ErrorKind::Io,
                format!("cannot check {rel_path}: {err}"),
            ))
        }
        Ok(_) => !is_own_spelling(from, to),
    };
    if taken {
        return Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "{rel_path} already exists and belongs to no live asset — run `ticket sync`, \
                 or pick another --name"
            ),
        ));
    }
    Ok(())
}

/// Whether `to` (which exists) is only another spelling of `from`: the same
/// file, and the directory has no entry of its own with that name.
pub(crate) fn is_own_spelling(from: &Path, to: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |path: &Path| {
            std::fs::symlink_metadata(path)
                .ok()
                .map(|meta| (meta.dev(), meta.ino()))
        };
        let entry = to.parent().zip(to.file_name()).is_none_or(|(dir, name)| {
            std::fs::read_dir(dir)
                .is_ok_and(|entries| entries.flatten().any(|entry| entry.file_name() == name))
        });
        !entry && id(from).is_some() && id(from) == id(to)
    }
    #[cfg(not(unix))]
    {
        let _ = (from, to);
        false
    }
}

/// How often the ticket's documents, comments and questions spell
/// `assets/<filename>` — after a rename those references keep resolving, so
/// the count only informs.
fn references(
    resolved: &ResolvedProject,
    id: &str,
    filename: &str,
) -> Result<References, TicketError> {
    let ticket = crate::task::require(resolved, id)?;
    let count = |text: &str| count_references(text, filename);
    let optional = |text: &Option<String>| text.as_deref().map_or(0, count);
    let comments = resolved
        .store
        .list_comments(id, &CommentFilter::default())?
        .iter()
        .map(|comment| count(&comment.text))
        .sum();
    let questions = resolved
        .store
        .list_questions(id, &QuestionFilter::default())?
        .iter()
        .map(|view| {
            let question = &view.question;
            let options: usize = view
                .suggestions
                .iter()
                .map(|option| count(&option.text) + optional(&option.detail))
                .sum();
            count(&question.question)
                + optional(&question.context)
                + optional(&question.answer_text)
                + optional(&question.clarify_note)
                + options
        })
        .sum();
    Ok(References {
        description: count(&ticket.description),
        spec: count(&ticket.spec),
        report: count(&ticket.report),
        comments,
        questions,
    })
}

/// [`references`]' counts.
struct References {
    description: usize,
    spec: usize,
    report: usize,
    comments: usize,
    questions: usize,
}

impl References {
    fn places(&self) -> [(&'static str, usize); 5] {
        [
            ("description", self.description),
            ("spec", self.spec),
            ("report", self.report),
            ("comments", self.comments),
            ("questions", self.questions),
        ]
    }

    fn total(&self) -> usize {
        self.places().iter().map(|(_, count)| count).sum()
    }

    fn line(&self, filename: &str) -> String {
        let places: Vec<String> = self
            .places()
            .iter()
            .filter(|(_, count)| *count > 0)
            .map(|(place, count)| format!("{place} {count}"))
            .collect();
        match self.total() {
            0 => format!("references still spelling {ASSET_DIR}/{filename}: 0"),
            total => format!(
                "references still spelling {ASSET_DIR}/{filename}: {total} ({}) — they keep \
                 resolving",
                places.join(", ")
            ),
        }
    }

    fn json(&self) -> serde_json::Value {
        let mut data: serde_json::Map<String, serde_json::Value> = self
            .places()
            .into_iter()
            .map(|(place, count)| (place.to_string(), json!(count)))
            .collect();
        data.insert("total".into(), json!(self.total()));
        data.into()
    }
}

// --- versions --------------------------------------------------------------------

/// `task <ID> asset versions <ASSET>` (env wrapper).
pub fn cmd_asset_versions(
    id: &str,
    asset_id: &str,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let resolved = crate::project::resolution::resolve(ctx)?;
    versions_with(&resolved, id, asset_id)
}

/// The versions core: every version of a live asset's bytes, newest first.
/// A read, like [`list_with`]: it imports nothing.
pub fn versions_with(
    resolved: &ResolvedProject,
    id: &str,
    asset_id: &str,
) -> Result<Output, TicketError> {
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    crate::task::require(resolved, id)?;
    let (asset, versions) = resolved.store.asset_versions(id, asset_id)?;
    let markdown = format!(
        "versions · {} · {}\n\n{}\n\nOlder bytes are in git history, when they were committed; a replace also keeps a \
         copy in .ticket/lost+found/ on the machine that ran it.",
        asset.id,
        asset.filename,
        render::asset_versions_table(&versions),
    );
    let rows: Vec<serde_json::Value> = versions
        .iter()
        .rev()
        .map(|version| {
            let mut row = json!(version);
            row["sha8"] = json!(sha8(&version.sha256));
            row
        })
        .collect();
    Ok(Output::new(
        markdown,
        json!({ "asset": asset, "versions": rows }),
    ))
}

// --- list ------------------------------------------------------------------------

/// `task <ID> asset list` (env wrapper).
pub fn cmd_asset_list(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let resolved = crate::project::resolution::resolve(ctx)?;
    list_with(&resolved, id)
}

/// The list core: the `asset list` table (id, file, kind, type, size, caption).
pub fn list_with(resolved: &ResolvedProject, id: &str) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    crate::task::require(resolved, id)?;
    let assets = resolved.store.list_assets(id, false)?;
    Ok(Output::new(
        if assets.is_empty() {
            format!("assets · {id}\n\n_None._")
        } else {
            format!("assets · {}\n\n{}", id, render::asset_list_table(&assets))
        },
        json!({ "assets": assets }),
    ))
}

// --- get -------------------------------------------------------------------------

/// `task <ID> asset get <ASSET> -o <file>` (env wrapper).
pub fn cmd_asset_get(
    id: &str,
    asset_id: &str,
    out: Option<&str>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let resolved = crate::project::resolution::resolve(ctx)?;
    get_with(&resolved, id, asset_id, out)
}

/// The get core: resolve the mirror file, VERIFY its bytes against the
/// row's sha256 (a mismatch means the reconcile has not run yet — sync
/// first, never hand out bytes the row does not vouch for), write to `-o`.
/// Binary never reaches a terminal: `-o` is required.
pub fn get_with(
    resolved: &ResolvedProject,
    id: &str,
    asset_id: &str,
    out: Option<&str>,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let Some(out) = out else {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "asset get writes bytes to a file — pass -o <file> (binary is never printed \
             to a terminal)",
        ));
    };
    crate::task::require(resolved, id)?;
    let asset = resolved.store.get_asset(id, asset_id)?;
    mirror::ensure_unique_dir(resolved, id)?; // TCK-0103: no silent pick
    let AssetFile {
        rel_path, bytes, ..
    } = read_asset_file(resolved, id, &asset)?;
    if file_hash(&bytes) != asset.sha256 {
        return Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "asset file {rel_path} does not match its recorded sha256 — run `ticket sync` \
                 to reconcile before reading it"
            ),
        ));
    }
    let dest = Path::new(out);
    std::fs::write(dest, &bytes).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot write {} to {}: {err}",
                asset.filename,
                dest.display()
            ),
        )
    })?;
    Ok(Output::new(
        format!(
            "wrote {} ({}) from asset {} · sha {}",
            dest.display(),
            human_size(asset.size),
            asset.id,
            sha8(&asset.sha256),
        ),
        json!({
            "asset": asset,
            "out": dest.to_string_lossy(),
            "bytes": bytes.len(),
        }),
    ))
}

// --- remove ----------------------------------------------------------------------

/// `task <ID> asset remove <ASSET>` (env wrapper).
pub fn cmd_asset_remove(id: &str, asset_id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = crate::project::resolution::resolve(ctx)?;
    remove_with(&mut resolved, id, asset_id)
}

/// The remove core: tombstone the row first (the transaction commits
/// before any file work), then delete the mirror file, then drop its
/// mirror_state row. The crash window in between is the regenerate
/// direction — the reconcile finishes the removal automatically.
pub fn remove_with(
    resolved: &mut ResolvedProject,
    id: &str,
    asset_id: &str,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    // TCK-0136: the cross-process mirror lock, held for the whole batch.
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-5yyv: the event records its actor (`by`).
    resolved.stamp_actor()?;
    // TCK-0103: refuse before the tombstone — the file to delete lives in
    // one of two directories carrying this id, and neither is picked.
    mirror::ensure_unique_dir(resolved, id)?;
    let pre_report = mirror::import_pass(resolved, id)?;
    let asset = resolved.store.get_asset(id, asset_id)?;
    let removed = resolved.store.remove_asset(id, &asset.id)?;
    let reports = [pre_report, mirror::regenerate_assets(resolved, id)?];
    let mirror = mirror::locate_ticket(resolved, id)?;
    // TCK-8n07: the removal may have settled a name two branches' assets
    // shared, and the file be the other's.
    let holder = live_first_by_name(&resolved.store.list_assets(id, false)?, &asset.filename)
        .map(|other| other.sha256.clone());
    if let Some(rel_dir) = &mirror.rel_dir {
        let rel_path = format!("{rel_dir}/{ASSET_DIR}/{}", asset.filename);
        let abs = resolved.root.join(&rel_path);
        let is_holders =
            holder.is_some_and(|sha256| std::fs::read(&abs).is_ok_and(|b| file_hash(&b) == sha256));
        if !is_holders {
            match std::fs::remove_file(&abs) {
                Ok(()) => {
                    resolved.store.mirror_delete_path(&rel_path)?;
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    // Already gone (hand-deleted earlier): the tombstone is
                    // the truth; the reconcile drops the stale mirror_state
                    // row.
                    resolved.store.mirror_delete_path(&rel_path)?;
                }
                Err(err) => {
                    return Err(TicketError::new(
                        ErrorKind::Io,
                        format!("cannot delete the asset file {rel_path}: {err}"),
                    ))
                }
            }
        }
    }
    let refreshed = crate::task::require(resolved, id)?;
    events::emit(resolved, events::Change::task("updated", &refreshed));
    events::emit(resolved, events::Change::asset("deleted", &removed.id, id));
    Ok(Output::new(
        format!(
            "asset {} removed ({}) — the mirror file is deleted; git history keeps the bytes \
             until you commit (and forever after)",
            removed.id, removed.filename
        ),
        json!({ "asset": removed }),
    )
    .with_warnings(crate::task::drift_warnings(&reports))
    .with_notes(crate::task::import_notes(&reports)))
}

// --- shared helpers ------------------------------------------------------------------

/// Detect an asset's stored mime from its bytes and its filename (TCK-4wqq,
/// SPEC §4.6). Never a client-claimed type header. Precedence: **binary
/// magic > extension > content sniff**:
///
/// 1. png/jpeg/gif/webp/pdf signatures win whatever the name says;
/// 2. bytes that are not text (valid UTF-8 after an optional BOM, no NUL)
///    are `application/octet-stream` — and so is text behind a name that
///    claims a binary format (`.png`/`.jpg`/`.jpeg`/`.gif`/`.webp`/`.pdf`)
///    whose magic failed;
/// 3. text with a known last extension (ASCII case-insensitive) takes that
///    extension's kind;
/// 4. any other text sniffs the first 1 KiB (after the BOM and leading
///    whitespace) for SVG or HTML, else `text/plain`. JSON is never sniffed.
pub fn detect_mime(filename: &str, bytes: &[u8]) -> &'static str {
    if let Some(mime) = magic_mime(bytes) {
        return mime;
    }
    const OTHER: &str = "application/octet-stream";
    let body = bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes);
    if body.contains(&0) || std::str::from_utf8(body).is_err() {
        return OTHER;
    }
    let ext = filename
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "pdf" => OTHER,
        "svg" => "image/svg+xml",
        "html" | "htm" => "text/html",
        "md" | "markdown" => "text/markdown",
        "mmd" | "mermaid" => "text/vnd.mermaid",
        "json" => "application/json",
        "txt" | "text" | "log" | "csv" | "tsv" | "yaml" | "yml" | "toml" | "ini" | "xml"
        | "diff" | "patch" => "text/plain",
        _ => sniff_text(body),
    }
}

const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

/// The binary signatures detection trusts over any name.
fn magic_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.starts_with(b"%PDF-") {
        return Some("application/pdf");
    }
    None
}

/// The content sniff for text with no known extension: the first 1 KiB
/// after leading whitespace (the BOM is already stripped).
fn sniff_text(body: &[u8]) -> &'static str {
    const WINDOW: usize = 1024;
    let start = body
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(body.len());
    let window = &body[start..body.len().min(start + WINDOW)];
    let contains = |needle: &[u8]| window.windows(needle.len()).any(|part| part == needle);
    if window.starts_with(b"<svg") || (window.starts_with(b"<?xml") && contains(b"<svg")) {
        return "image/svg+xml";
    }
    let lower = window.to_ascii_lowercase();
    if lower.starts_with(b"<!doctype html") || lower.starts_with(b"<html") {
        return "text/html";
    }
    "text/plain"
}

/// The in-document markdown reference for an asset (TCK-4wqq, SPEC §4.6) —
/// the one core the CLI, the API's `reference` field and the SPA's copy
/// all read. The label is the caption (the filename when there is none),
/// newlines collapsed to spaces and `\` `[` `]` backslash-escaped. The
/// destination is `assets/<file>` with exactly space `(` `)` `<` `>` `%`
/// `#` `?` percent-encoded (uppercase hex; everything else, non-ASCII
/// included, stays literal). Images and SVG use image syntax
/// (`![label](dest)`), every other kind a link (`[label](dest)`). The
/// shared fixture `spa/tests/fixtures/asset-refs.json` pins the bytes.
pub fn asset_reference(asset: &Asset) -> String {
    let label_source = asset
        .caption
        .as_deref()
        .filter(|caption| !caption.trim().is_empty())
        .unwrap_or(asset.filename.as_str());
    let mut label = String::with_capacity(label_source.len());
    let mut chars = label_source.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                label.push(' ');
            }
            '\n' => label.push(' '),
            '\\' | '[' | ']' => {
                label.push('\\');
                label.push(ch);
            }
            other => label.push(other),
        }
    }
    let dest = format!("{ASSET_DIR}/{}", encode_reference_filename(&asset.filename));
    let bang = if asset.kind.embeds_as_image() {
        "!"
    } else {
        ""
    };
    format!("{bang}[{label}]({dest})")
}

/// The filename as [`asset_reference`] writes it into a destination:
/// exactly space `(` `)` `<` `>` `%` `#` `?` percent-encoded (uppercase
/// hex), everything else literal.
fn encode_reference_filename(filename: &str) -> String {
    let mut encoded = String::with_capacity(filename.len());
    for ch in filename.chars() {
        match ch {
            ' ' => encoded.push_str("%20"),
            '(' => encoded.push_str("%28"),
            ')' => encoded.push_str("%29"),
            '<' => encoded.push_str("%3C"),
            '>' => encoded.push_str("%3E"),
            '%' => encoded.push_str("%25"),
            '#' => encoded.push_str("%23"),
            '?' => encoded.push_str("%3F"),
            other => encoded.push(other),
        }
    }
    encoded
}

/// Does `doc` reference the asset named `filename` (TCK-5kha — the
/// brief's `linked from` marker)? It looks for `assets/<file>` with the
/// file in either spelling — raw, or [`asset_reference`]'s percent-encoded
/// form — followed by `)`, `>`, whitespace, `#`, `?` or the end of the
/// text, so `a.png` never matches `a.png.bak`.
pub fn doc_references_asset(doc: &str, filename: &str) -> bool {
    count_references(doc, filename) > 0
}

/// How many references [`doc_references_asset`] finds.
fn count_references(doc: &str, filename: &str) -> usize {
    let encoded = encode_reference_filename(filename);
    let spellings: &[&str] = if encoded == filename {
        &[filename]
    } else {
        &[filename, encoded.as_str()]
    };
    spellings
        .iter()
        .map(|spelling| {
            let needle = format!("{ASSET_DIR}/{spelling}");
            doc.match_indices(&needle)
                .filter(|(at, _)| match doc[at + needle.len()..].chars().next() {
                    None => true,
                    Some(next) => matches!(next, ')' | '>' | '#' | '?') || next.is_whitespace(),
                })
                .count()
        })
        .sum()
}

/// Sanitize a caller-supplied asset name into a safe mirror filename:
/// basename (both separators), control characters stripped, leading and
/// trailing dots/whitespace trimmed (no dotfiles, no `..` games), then a
/// char-boundary truncate to [`ASSET_FILENAME_MAX_BYTES`]. `None` when
/// nothing survives — the caller turns that into the precise `--name`
/// error.
pub fn sanitize_asset_filename(raw: &str) -> Option<String> {
    let basename = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let cleaned: String = basename
        .chars()
        .filter(|ch| !ch.is_control())
        .collect::<String>()
        .trim()
        .trim_start_matches('.')
        .trim_end_matches('.')
        .trim()
        .to_string();
    if cleaned.is_empty() {
        return None;
    }
    if cleaned.len() <= ASSET_FILENAME_MAX_BYTES {
        return Some(cleaned);
    }
    // Char-boundary truncate, preserving the extension where one survives
    // the cut (best effort — the cap is the contract, the extension is a
    // nicety).
    let mut end = ASSET_FILENAME_MAX_BYTES;
    while !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    Some(cleaned[..end].to_string())
}

/// A `-2` suffix before the extension when `filename` is already a live
/// asset name of the ticket (`shot.png` → `shot-2.png`), counting up.
pub(crate) fn dedupe_asset_filename(filename: String, taken: &[String]) -> String {
    if !taken.iter().any(|name| name == &filename) {
        return filename;
    }
    let (stem, ext) = match filename.rsplit_once('.') {
        // A dot with no stem (`".png"` cannot survive sanitization's dot
        // trim, so a leading-dot match here means a plain dotless name) —
        // keep it whole.
        Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
        _ => (filename.clone(), String::new()),
    };
    for n in 2.. {
        let candidate = format!("{stem}-{n}{ext}");
        if !taken.iter().any(|name| name == &candidate) {
            return candidate;
        }
    }
    unreachable!("the suffix loop always finds a free name")
}

/// The missing-mirror-file error for a live asset row — needs a human, not
/// a fabricated file (SPEC §5.2.1: the sync engine never invents bytes).
fn missing_file_error(id: &str, asset: &Asset) -> TicketError {
    TicketError::new(
        ErrorKind::Conflict,
        format!(
            "asset file {} is missing (row {} records sha {}) — restore it from git history \
             (`git checkout -- <path>`) or run `ticket task {id} asset remove {}`",
            asset.filename,
            asset.id,
            sha8(&asset.sha256),
            asset.id,
        ),
    )
}

/// Human byte size for summary lines: `512 B` · `412.3 KiB` · `3.4 MiB`.
pub fn human_size(bytes: i64) -> String {
    let kib = 1024.0;
    if (bytes as f64) < kib {
        return format!("{bytes} B");
    }
    let mib = kib * 1024.0;
    let (value, unit) = if (bytes as f64) < mib {
        (bytes as f64 / kib, "KiB")
    } else {
        (bytes as f64 / mib, "MiB")
    };
    format!("{value:.1} {unit}")
}
