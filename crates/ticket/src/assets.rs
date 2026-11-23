//! `ticket task <ID> asset …` command implementations (TCK-0086, SPEC §5.3):
//! `add` (path or `-` for stdin, with `--name`/`--caption`), `list`, `get`
//! (bytes to a file — never a terminal), and `remove` (soft delete + mirror
//! file removal).
//!
//! **File-first ordering is this module's contract** (SPEC §5.3): `add`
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
//! Every mutation runs the pre-write [`mirror::import_pass`] first (the
//! single-op rule all mutating commands follow) — which, since the
//! reconcile lives inside that pass, also imports any hand-replaced asset
//! bytes before the command acts on them.

use std::io::Read;

use serde_json::json;

use crate::cli::CliContext;
use crate::consts::{ASSET_FILENAME_MAX_BYTES, ASSET_MAX_BYTES};
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::hashes::file_hash;
use crate::mirror;
use crate::project::resolution::ResolvedProject;
use crate::render;
use crate::server::events;
use crate::store::NewAsset;

/// The mirror-directory segment assets live under, inside a ticket's
/// directory. The name is part of the mirror layout contract (SPEC §5.3)
/// and of the in-document reference form (`assets/<file>`).
pub const ASSET_DIR: &str = "assets";

/// The asset row a filename belongs to, live first (TCK-payc): a removed
/// asset owns its filename only when no live asset holds it. Among
/// tombstones, the most recently deleted wins (ties: the later row — `rows`
/// come in creation order). The
/// resolution lookups (`--keep-file`, `--keep-db`, the picker) pair a
/// conflicted path to its row through here.
pub fn live_first_by_name<'a>(
    rows: &'a [crate::model::Asset],
    filename: &str,
) -> Option<&'a crate::model::Asset> {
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
        None => std::path::Path::new(path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "attachment.bin".to_string()),
    };
    let mut resolved = crate::project::resolution::resolve(ctx)?;
    if path == "-" {
        add_with(&mut resolved, id, std::io::stdin(), &raw_name, caption)
    } else {
        // The source path resolves against the CALLER's CWD, not the
        // project root — `asset add ../shot.png` means the caller's file.
        let file = std::fs::File::open(path).map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot open asset source {path}: {err}"),
            )
        })?;
        add_with(&mut resolved, id, file, &raw_name, caption)
    }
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
    // The cap rides the read: oversized input fails after ASSET_MAX_BYTES+1
    // bytes instead of buffering without bound (the API inherits its cap
    // from MAX_BODY — parity by construction).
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
    let filename = sanitize_asset_filename(raw_name).ok_or_else(|| {
        TicketError::new(
            ErrorKind::Invalid,
            format!(
                "--name {raw_name:?} sanitizes to nothing (basename only, no control \
                 characters, no leading dots) — pass a usable --name"
            ),
        )
    })?;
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
        "asset {} · {} · {} · {} · {} · sha {}\n  → {rel_path}\n  reference: {reference}",
        asset.id,
        asset.filename,
        asset.kind,
        asset.mime,
        human_size(asset.size),
        &asset.sha256[..8.min(asset.sha256.len())],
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
    let mirror = mirror::locate_ticket(resolved, id)?;
    let Some(rel_dir) = mirror.rel_dir else {
        return Err(missing_file_error(id, &asset));
    };
    let rel_path = format!("{rel_dir}/{ASSET_DIR}/{}", asset.filename);
    let bytes = std::fs::read(resolved.root.join(&rel_path)).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            missing_file_error(id, &asset)
        } else {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot read the asset file {rel_path}: {err}"),
            )
        }
    })?;
    if file_hash(&bytes) != asset.sha256 {
        return Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "asset file {rel_path} does not match its recorded sha256 — run `ticket sync` \
                 to reconcile before reading it"
            ),
        ));
    }
    let dest = std::path::Path::new(out);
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
            &asset.sha256[..8],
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
    let mirror = mirror::locate_ticket(resolved, id)?;
    if let Some(rel_dir) = &mirror.rel_dir {
        let rel_path = format!("{rel_dir}/{ASSET_DIR}/{}", asset.filename);
        let abs = resolved.root.join(&rel_path);
        match std::fs::remove_file(&abs) {
            Ok(()) => {
                resolved.store.mirror_delete_path(&rel_path)?;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                // Already gone (hand-deleted earlier): the tombstone is the
                // truth; the reconcile drops the stale mirror_state row.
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
    let reports = [pre_report, mirror::regenerate_assets(resolved, id)?];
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
pub fn asset_reference(asset: &crate::model::Asset) -> String {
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
    let encoded = encode_reference_filename(filename);
    let spellings: &[&str] = if encoded == filename {
        &[filename]
    } else {
        &[filename, encoded.as_str()]
    };
    spellings.iter().any(|spelling| {
        let needle = format!("{ASSET_DIR}/{spelling}");
        doc.match_indices(&needle)
            .any(|(at, _)| match doc[at + needle.len()..].chars().next() {
                None => true,
                Some(next) => matches!(next, ')' | '>' | '#' | '?') || next.is_whitespace(),
            })
    })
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
/// a fabricated file (SPEC §5.3: the sync engine never invents bytes).
fn missing_file_error(id: &str, asset: &crate::model::Asset) -> TicketError {
    TicketError::new(
        ErrorKind::Conflict,
        format!(
            "asset file {} is missing (row {} records sha {}) — restore it from git history \
             (`git checkout -- <path>`) or run `ticket task {id} asset remove {}`",
            asset.filename,
            asset.id,
            &asset.sha256[..8],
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

// --- caption (API PATCH; a future CLI twin shares this core) --------------------

/// Set one asset's caption. The same envelope shape as the other asset
/// mutations: the updated entity prints, asset + task events announce.
pub fn set_caption_with(
    resolved: &mut ResolvedProject,
    id: &str,
    asset_id: &str,
    caption: Option<String>,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    // TCK-0136: the cross-process mirror lock, held for the whole batch.
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-5yyv: the event records its actor (`by`).
    resolved.stamp_actor()?;
    let pre_report = mirror::import_pass(resolved, id)?;
    let asset = resolved
        .store
        .set_asset_caption(id, asset_id, caption.as_deref())?;
    let reports = [pre_report, mirror::regenerate_assets(resolved, id)?];
    let refreshed = crate::task::require(resolved, id)?;
    events::emit(resolved, events::Change::task("updated", &refreshed));
    events::emit(resolved, events::Change::asset("updated", &asset.id, id));
    Ok(Output::new(
        format!(
            "asset {} caption: {}",
            asset.id,
            asset.caption.as_deref().unwrap_or("(none)")
        ),
        json!({ "asset": asset }),
    )
    .with_warnings(crate::task::drift_warnings(&reports))
    .with_notes(crate::task::import_notes(&reports)))
}
