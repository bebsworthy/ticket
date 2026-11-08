//! The database projects onto markdown here, and — since TCK-0017 — the
//! narrow reverse flow lives in [`import`]: every regeneration runs a
//! **pre-write guard** (SPEC §5.2.1 steps 1–3) that classifies each mirror
//! file's current bytes against the hashes recorded in `mirror_state`:
//!
//! - **clean** (bytes match a recorded hash) → rewrite normally. This check
//!   runs first on purpose: it is what heals the crash window, because
//!   `mirror_state.ticket_revision` commits in the same transaction as the
//!   DB mutation, *before* the file write lands — after a crash in between
//!   the file still matches the recorded hash and the ordinary regenerate
//!   wins.
//! - **hand-edited `ticket.md`/`spec.md`** → the [`import`] decision: when
//!   the DB has not changed since the file was generated the edit is
//!   parsed and applied (auto-import, reported as `imported: …`); otherwise
//!   it is a **conflict** recorded for TCK-0018 and the file is never
//!   touched.
//! - **unparsable/invalid, hand-edited `questions.md` (Q-034: never
//!   imported), or deleted-with-recorded-hash** → **conflict** — the file
//!   is preserved byte-for-byte and the command exits 2.
//!
//! Drift remains *stateless*: no new table — the verdict recomputes from
//! disk bytes vs the recorded hashes on every pass; the in-flight
//! [`RegenReport`] (now carrying imports and conflict records) is the only
//! record, and `ticket sync` prints the batch view.
//!
//! ## Format contract
//!
//! `ticket.md` follows SPEC §5.2's example byte-for-byte: fixed field
//! order `id, title, status, theme, release, created, modified, closed,
//! status_changed, revision, blocks, related, parent` (plus `deleted:` when
//! tombstoned; `parent:` since TCK-0116, bare when none), flow-style
//! lists (`blocks: [TCK-0031]`, exactly the example's style), `closed:`
//! rendered bare when null, and the body `blank line ·
//! # Description · blank line · canonical description bytes` — with one
//! TCK-0040 exception: an EMPTY description ends the file at the
//! `# Description` heading plus the single terminating newline, because the
//! separator blank line alone would read as a blank line at EOF and fail
//! `git diff --check` (the import path strips at most one newline after
//! the heading, so both shapes round-trip to ""). TCK-0041 inserted
//! `priority` after `release`; TCK-0080 removed it again — regeneration
//! drops the line on each file's next write, and the importer tolerates
//! and drops the line in pre-removal files (never a conflict). The
//! per-column board order projects to the project-level `_board.md`
//! (see [`board`]). `blocked-by` is never
//! written (derived on read, SPEC §4.4). `spec.md` is the stored spec
//! bytes verbatim; `questions.md` is a generated read-only view (Q-034)
//! that renders the real per-question sections since TCK-0015 — a
//! ticket with NO questions keeps the exact pre-TCK-0015 placeholder
//! bytes (`# Questions` + `_None._`), so every existing mirror hash and
//! audit stays valid. Comments never appear in the mirror (SPEC §5.2).
//!
//! ## Rename semantics
//!
//! A rename triggers only when the new title's slug differs from the
//! current directory's slug part. Sequence: move the directory (`git mv`
//! when `<root>/.git` exists — file or directory, worktrees — else
//! `fs::rename`; any git failure falls back to the plain rename with a
//! stderr warning), drop the `mirror_state` rows under the old prefix,
//! then render and write the three files into the new path. A target
//! occupied by a foreign directory (slug collision from different titles)
//! takes a `-2`, `-3`, … suffix. A missing old directory (hand-deleted)
//! is not an error: the new directory is created and a warning printed.
//! Under a conflict the rename still happens (the guard protects file
//! *content*; the directory name is bookkeeping — journal decision), the
//! conflicted file simply moves along un-overwritten and its record is
//! reported under the final path.
//!
//! ## Duplicate ids (TCK-0103)
//!
//! Two or more `<ID>-*` directories for one id (independent allocation on
//! two branches, merged by git) are never resolved by picking one: every
//! regeneration scans for them first and, when found, writes, renames and
//! records nothing — each directory comes back as a conflict record (the
//! mutation's exit-2 warning). See [`duplicates`] for the manual fix.

pub mod assets;
pub mod board;
pub mod duplicates;
pub mod import;

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::Builder as TempFileBuilder;

use crate::clock::now_utc;
use crate::error::{ErrorKind, TicketError};
use crate::hashes::file_hash;
use crate::model::{MirrorState, Ticket};
use crate::project::resolution::ResolvedProject;
use crate::render;
use crate::store::{QuestionFilter, QuestionView};

pub use board::{board_rel_path, parse_board_md, render_board_md, BOARD_FILE, BOARD_HEADER};
pub use duplicates::{duplicate_ids, duplicate_of, ensure_unique_dir, DuplicateId};
pub use import::{conflict_warning, AdoptionNote, ConflictRecord, ImportNote};

/// Line 1 of every generated `questions.md` (spec-exact, Q-034).
pub const QUESTIONS_HEADER: &str = "<!-- generated by ticket; edits are not imported -->";

/// The three files of one ticket's mirror directory, in logical order —
/// the unit the drift guard, the sync audit and repair all iterate.
pub const MIRROR_FILES: [&str; 3] = ["ticket.md", "spec.md", "questions.md"];

// --- guard report (TCK-0011 → TCK-0017) --------------------------------------------

/// What one regeneration pass did: which mirror files were written, which
/// hand edits were **imported** (files→DB, TCK-0017 — the DB absorbed the
/// edit and this pass landed the canonical bytes), and which files
/// **conflicted** (not imported, preserved byte-for-byte; TCK-0018 owns
/// resolution). The DB mutation that triggered the pass is already
/// committed in every case — the report only describes the file side.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RegenReport {
    /// Files written this pass (project-root-relative paths).
    pub written: Vec<String>,
    /// Hand edits imported this pass (one [`ImportNote`] per file).
    pub imported: Vec<ImportNote>,
    /// Un-importable drift (one [`ConflictRecord`] per file).
    pub conflicts: Vec<ConflictRecord>,
}

impl RegenReport {
    /// Nothing needs attention (imports are successes, not warnings).
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty()
    }

    /// Fold another pass into this one (link ops regenerate two endpoints;
    /// purge regenerates every survivor — the command reports the union).
    pub fn merge(&mut self, other: &RegenReport) {
        self.written.extend(other.written.iter().cloned());
        self.imported.extend(other.imported.iter().cloned());
        self.conflicts.extend(other.conflicts.iter().cloned());
    }
}

/// One ticket's mirror location and recorded state — the shared read
/// surface of the drift guard and the `ticket sync` audit (TCK-0011).
#[derive(Debug, Clone)]
pub struct TicketMirror {
    /// The task dir relative to the project root, forward-slashed.
    pub rel_task: String,
    /// The ticket's directory on disk (relative form), if one exists —
    /// `mirror_state` rows first, then a filesystem `<ID>-*` scan.
    pub rel_dir: Option<String>,
    /// Every `mirror_state` row of this ticket (any directory).
    pub states: Vec<MirrorState>,
}

/// Locate one ticket's mirror directory and state rows, silently (no
/// discovery warnings — the audit classifies; regeneration prints its own
/// richer warnings during its discovery). Read-side only when the id may
/// be duplicated: every writer guards with [`duplicates`] first
/// (TCK-0103) — this locator alone never decides between two directories
/// carrying one id.
pub fn locate_ticket(resolved: &ResolvedProject, id: &str) -> Result<TicketMirror, TicketError> {
    let rel_task = relative_task_dir(resolved)?;
    let owned_prefix = format!("{rel_task}/{id}-");
    let states = resolved.store.mirror_states_with_prefix(&owned_prefix)?;
    let rel_dir = state_dir_of(&states)
        .filter(|dir| resolved.root.join(dir).is_dir())
        .map(|dir| dir.to_string_lossy().into_owned());
    let rel_dir = match rel_dir {
        Some(dir) => Some(dir),
        None => scan_owned_dirs(resolved, &rel_task, id)?
            .into_iter()
            .next()
            .map(|name| format!("{rel_task}/{name}")),
    };
    Ok(TicketMirror {
        rel_task,
        rel_dir,
        states,
    })
}

/// [`locate_ticket`] for every id at once — the batch-callers' form
/// (`ticket sync`'s audit/import/repair passes). ONE whole-table read of
/// `mirror_state` (path-ordered, grouped by owning directory) replaces
/// one prefix scan per ticket, which made those passes O(tickets ×
/// rows): the TCK-0031 perf fixture (10k tickets, 30k rows) put that
/// quadratic in the minutes. Per-ticket semantics are byte-identical to
/// [`locate_ticket`] (same prefix match on the directory name, same
/// path ordering, same disk-existence check and filesystem-scan
/// fallback).
pub fn locate_tickets(
    resolved: &ResolvedProject,
    ids: &[String],
) -> Result<HashMap<String, TicketMirror>, TicketError> {
    let rel_task = relative_task_dir(resolved)?;
    let task_prefix = format!("{rel_task}/");
    // Group by each row's TICKET directory — the first component under
    // the task dir, NOT the file's parent: asset rows
    // (`<dir>/assets/<name>`) must land in their owner's group or the
    // batch path (audit, sync reconcile) would never see them.
    let mut by_dir: HashMap<String, Vec<MirrorState>> = HashMap::new();
    for state in resolved.store.mirror_states()? {
        if let Some(rest) = state.path.strip_prefix(&task_prefix) {
            if let Some(top) = rest.split('/').next() {
                by_dir
                    .entry(format!("{task_prefix}{top}"))
                    .or_default()
                    .push(state);
            }
        }
    }
    let mut located = HashMap::with_capacity(ids.len());
    for id in ids {
        let owned = format!("{id}-");
        let mut states: Vec<MirrorState> = by_dir
            .iter()
            .filter(|(dir, _)| {
                dir.starts_with(&task_prefix) && dir[task_prefix.len()..].starts_with(&owned)
            })
            .flat_map(|(_, rows)| rows.iter().cloned())
            .collect();
        states.sort_by(|a, b| a.path.cmp(&b.path));
        let rel_dir = state_dir_of(&states)
            .filter(|dir| resolved.root.join(dir).is_dir())
            .map(|dir| dir.to_string_lossy().into_owned());
        let rel_dir = match rel_dir {
            Some(dir) => Some(dir),
            None => scan_owned_dirs(resolved, &rel_task, id)?
                .into_iter()
                .next()
                .map(|name| format!("{rel_task}/{name}")),
        };
        located.insert(
            id.clone(),
            TicketMirror {
                rel_task: rel_task.clone(),
                rel_dir,
                states,
            },
        );
    }
    Ok(located)
}

/// The per-file verdict of comparing disk bytes against the recorded
/// hashes — the classification the pre-write guard and the sync audit run
/// (hand-edit → drifted; delete a mirror file → drifted; delete the whole
/// dir → missing at ticket level). Since TCK-0017 the guard resolves a
/// drifted `ticket.md`/`spec.md` into an import or a conflict
/// (see [`import`]); `Drifted` remains the audit's honest file-level
/// classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAudit {
    /// Present and byte-identical to what ticket last generated.
    Clean,
    /// Hand-edited (hash mismatch), present but never generated, or
    /// deleted while a recorded hash exists — never overwritten without
    /// an import decision.
    Drifted,
    /// Absent with no recorded hash (first write, or the write window of
    /// a crash) — safe to (re)create.
    Missing,
}

impl FileAudit {
    /// The `ticket sync` state spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            FileAudit::Clean => "clean",
            FileAudit::Drifted => "drifted",
            FileAudit::Missing => "missing",
        }
    }
}

/// Classify one mirror file of a located ticket. The comparison is
/// **content-based across the ticket's own rows**: the file is clean when
/// its bytes match any hash ticket recorded for that file *name* (not just
/// the same path) — a hand-renamed or crash-stranded directory whose files
/// are still our generated bytes therefore self-heals (the pinned
/// TCK-0010 recovery semantics), while a hand-edited file matches no row
/// and stays drifted forever until a human resolves it.
pub fn classify_mirror_file(
    resolved: &ResolvedProject,
    mirror: &TicketMirror,
    name: &str,
) -> Result<FileAudit, TicketError> {
    classify_mirror_file_at(&resolved.root, mirror, name)
}

/// [`classify_mirror_file`] taking the project root directly — the
/// thread-parallel batch callers (the sync audit) share only `&Path`,
/// never the non-`Sync` [`ResolvedProject`].
pub fn classify_mirror_file_at(
    root: &Path,
    mirror: &TicketMirror,
    name: &str,
) -> Result<FileAudit, TicketError> {
    let suffix = format!("/{name}");
    let recorded: Vec<&str> = mirror
        .states
        .iter()
        .filter(|state| state.path.ends_with(&suffix))
        .map(|state| state.hash.as_str())
        .collect();
    let Some(rel_dir) = &mirror.rel_dir else {
        // No directory on disk at all — the ticket-level audit reports
        // "missing" (repair recreates the whole directory; writing a
        // missing file can never destroy a hand edit, SPEC §5.2.1).
        return Ok(FileAudit::Missing);
    };
    let abs = root.join(format!("{rel_dir}/{name}"));
    match std::fs::read(&abs) {
        Ok(bytes) => {
            let hash = file_hash(&bytes);
            if recorded.contains(&hash.as_str()) {
                Ok(FileAudit::Clean)
            } else {
                // Present but not what we generated (hand edit, or a file
                // we never wrote) — refuse to overwrite.
                Ok(FileAudit::Drifted)
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if recorded.is_empty() {
                Ok(FileAudit::Missing)
            } else {
                // Deleted externally while we still hold its hash.
                Ok(FileAudit::Drifted)
            }
        }
        Err(err) => Err(TicketError::new(
            ErrorKind::Io,
            format!("cannot read the mirror file {}: {err}", abs.display()),
        )),
    }
}

/// Maximum slug length in characters; truncation happens at a word
/// boundary (the `<ID>-` prefix is extra, so directory names run longer).
const SLUG_MAX: usize = 60;

/// Deterministic fallback when a title contains no slug words at all
/// (e.g. `"!!!"` is a valid one-line title): `TCK-0001-Untitled`.
const SLUG_FALLBACK: &str = "Untitled";

// --- slug -----------------------------------------------------------------------

/// The directory-name slug of a title (TCK-0010 spec): words are runs of
/// ASCII alphanumerics (every other run of characters is a separator),
/// each word's first letter uppercased, the rest of each word untouched
/// (`Ticket CRUD IDs` → `Ticket_CRUD_IDs`), joined with `_`. Output is
/// `[A-Za-z0-9_]` only, truncated to [`SLUG_MAX`] at a word boundary.
/// Deterministic for any title.
pub fn slug_for(title: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            current.push(ch);
        } else if !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    if words.is_empty() {
        return SLUG_FALLBACK.to_string();
    }
    let slug = words
        .iter()
        .map(|word| {
            // First letter uppercased, remainder untouched (words are
            // ASCII by construction, so this is a no-op for the rest).
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(), // unreachable: words are non-empty
            }
        })
        .collect::<Vec<_>>()
        .join("_");
    truncate_slug(&slug)
}

/// Enforce [`SLUG_MAX`] at a word boundary: cut before the last `_` within
/// the limit; a single word longer than the limit is cut hard (there is no
/// boundary to respect).
fn truncate_slug(slug: &str) -> String {
    if slug.len() <= SLUG_MAX {
        return slug.to_string();
    }
    // Slug bytes are pure ASCII (see `slug_for`), so slicing is char-safe.
    let prefix = &slug[..SLUG_MAX];
    match prefix.rfind('_') {
        // A leading `_` cannot occur (slugs start with a word character);
        // Some(0) would slice to an empty slug, so treat it as no boundary.
        Some(0) | None => prefix.to_string(),
        Some(boundary) => prefix[..boundary].to_string(),
    }
}

// --- renderers -------------------------------------------------------------------

/// Render `ticket.md` (SPEC §5.2's example is byte-authoritative: field
/// order, flow-style lists, bare `closed:` when null, blank-line
/// structure). `blocks`/`related` are the ticket's stored link ids —
/// `blocked-by` is derived and never written. The description is the
/// canonical stored bytes (TCK-0005: database, hash input and mirror
/// file hold the same bytes).
pub fn render_ticket_md(ticket: &Ticket, blocks: &[String], related: &[String]) -> String {
    render_ticket_md_with_parent(ticket, blocks, related, None)
}

/// [`render_ticket_md`] from the ticket's [`TicketLinks`] — the render
/// every generation path uses (TCK-0116 adds the stored `parent:`).
pub fn render_ticket_md_links(ticket: &Ticket, links: &crate::store::TicketLinks) -> String {
    render_ticket_md_with_parent(
        ticket,
        &links.blocks,
        &links.related,
        links.parent.as_deref(),
    )
}

/// The full `ticket.md` render: TCK-0116's `parent:` line follows
/// `related:` — `parent: <ID>`, or a bare `parent:` when the ticket has
/// none (the `closed:` null convention). Children are derived and never
/// written to the parent's file.
pub fn render_ticket_md_with_parent(
    ticket: &Ticket,
    blocks: &[String],
    related: &[String],
    parent: Option<&str>,
) -> String {
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("id: {}\n", yaml_scalar(&ticket.id)));
    out.push_str(&format!("title: {}\n", yaml_scalar(&ticket.title)));
    out.push_str(&format!("status: {}\n", yaml_scalar(&ticket.status)));
    out.push_str(&optional_text("theme", &ticket.theme));
    out.push_str(&match ticket.release {
        Some(release) => format!("release: {release}\n"),
        None => "release:\n".to_string(),
    });
    // The `priority:` line that TCK-0041 inserted here is gone (TCK-0080
    // removed the field): regeneration drops the line on each file's next
    // write, and the importer tolerates-and-drops it in pre-existing
    // files — never a conflict.
    out.push_str(&format!("created: {}\n", yaml_scalar(&ticket.created_at)));
    out.push_str(&format!("modified: {}\n", yaml_scalar(&ticket.modified_at)));
    out.push_str(&optional_text("closed", &ticket.closed_at));
    // TCK-0108: when the ticket entered its current status — mirrored so
    // the time-in-status survives git round-trips (q-000028).
    out.push_str(&format!(
        "status_changed: {}\n",
        yaml_scalar(&ticket.status_changed_at)
    ));
    // TCK-0118: every status the ticket entered, oldest first — a block
    // list (one entry per line: an appended move diffs as one added line).
    // Omitted while empty (a legacy ticket with nothing recorded), so
    // pre-TCK-0118 files stay byte-identical until their next move.
    if !ticket.status_history.is_empty() {
        out.push_str("history:\n");
        for entry in &ticket.status_history {
            // `status@timestamp` is a plain scalar (`@` is an indicator
            // only as a first character); anything odd a hand-edited
            // database could hold falls back to the quoting renderer.
            let token = entry.token();
            if structural_plain(&entry.status) && structural_plain(&entry.at) {
                out.push_str(&format!("- {token}\n"));
            } else {
                out.push_str(&format!("- {}\n", yaml_scalar(&token)));
            }
        }
    }
    out.push_str(&format!("revision: {}\n", yaml_scalar(&ticket.revision)));
    out.push_str(&flow_list("blocks", blocks));
    out.push_str(&flow_list("related", related));
    out.push_str(&optional_text("parent", &parent.map(str::to_string)));
    // Tombstone marker, present only when soft-deleted (soft delete keeps
    // the directory; SPEC §5.2/TCK-0010 spec "Edge cases"). Appended after
    // the fixed example sequence so live tickets' frontmatter is
    // byte-identical to the example.
    if let Some(deleted) = &ticket.deleted_at {
        out.push_str(&format!("deleted: {}\n", yaml_scalar(deleted)));
    }
    // TCK-0040: the separator blank line only ever precedes content — an
    // empty description must not leave it behind as a trailing blank line
    // at EOF (`git diff --check`: "new blank line at EOF"). A non-empty
    // description is canonical (exactly one trailing LF, hashes.rs), so the
    // body form below already ends the file on a single terminator.
    if ticket.description.is_empty() {
        out.push_str("---\n\n# Description\n");
    } else {
        out.push_str("---\n\n# Description\n\n");
        out.push_str(&ticket.description);
    }
    out
}

/// Render `spec.md`: the stored spec bytes verbatim (what `spec get`
/// returns is what is on disk — no frontmatter, no heading injection).
pub fn render_spec_md(ticket: &Ticket) -> String {
    ticket.spec.clone()
}

/// Render `questions.md` (generated read-only view, Q-034; real since
/// TCK-0015): the spec-exact header comment, `# Questions · <ID>`, then
/// one [`render::question_block`] per open question (id-ascending) and
/// per answered question, and the resolved ones collapsed to a list of
/// ids at the bottom (the spec's order open → answered → resolved). A
/// ticket with NO questions keeps the exact pre-TCK-0015 placeholder
/// bytes — a plain `# Questions` heading with `_None._` — so existing
/// mirrors stay byte-stable and drift-free until a question exists.
pub fn render_questions_md(id: &str, questions: &[QuestionView]) -> String {
    if questions.is_empty() {
        return format!("{QUESTIONS_HEADER}\n\n# Questions\n\n_None._\n");
    }
    let mut out = format!("{QUESTIONS_HEADER}\n\n# Questions · {id}\n");
    // The spec's order: every open question (id-ascending), then every
    // answered one, then the resolved ids collapsed at the bottom.
    let open: Vec<&QuestionView> = questions
        .iter()
        .filter(|view| view.question.status == "open")
        .collect();
    let answered: Vec<&QuestionView> = questions
        .iter()
        .filter(|view| view.question.status == "answered")
        .collect();
    let resolved: Vec<&QuestionView> = questions
        .iter()
        .filter(|view| view.question.status == "resolved")
        .collect();
    for view in open.iter().chain(&answered) {
        out.push('\n');
        out.push_str(&render::question_block(view));
        out.push('\n');
    }
    if !resolved.is_empty() {
        out.push_str("\n## Resolved\n\n");
        for view in resolved {
            out.push_str(&format!("- {}\n", view.question.id));
        }
    }
    out
}

/// `field: value` for an optional string; `None` renders the bare field
/// (the example's `closed:` null rendering — never `null`).
fn optional_text(field: &str, value: &Option<String>) -> String {
    match value {
        Some(text) => format!("{field}: {}\n", yaml_scalar(text)),
        None => format!("{field}:\n"),
    }
}

/// A flow-style list line, exactly the example's style:
/// `blocks: [TCK-0031]` / `related: []`.
fn flow_list(field: &str, ids: &[String]) -> String {
    let inner = ids
        .iter()
        .map(|id| yaml_scalar(id))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{field}: [{inner}]\n")
}

/// YAML-safe scalar rendering: plain when unambiguous, single-quoted
/// otherwise (`'` doubled). Plain values are exactly the SPEC §5.2
/// example's rendering; quoting fires for any value a YAML parser could
/// not round-trip as the same plain STRING — a `": "` interior or trailing
/// `:` (mapping/value indicators), indicator characters, leading/trailing
/// or absent characters, and values that would resolve to a non-string
/// scalar type (numbers, booleans, null — see [`plain_safe`]).
fn yaml_scalar(value: &str) -> String {
    if plain_safe(value) {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "''"))
    }
}

/// May `value` be written as a YAML plain scalar? Two gates, both
/// conservative — when unsure the answer is "no", because a quoted scalar
/// always parses back as the exact same string while a wrongly-plain one
/// breaks the SPEC §5.2.1 import surface (TCK-0017 reads every field as a
/// string):
///
/// 1. *Structure* — ASCII alphanumerics plus ` _-./()+`, starting and ending
///    with an alphanumeric, and a `:` only when a non-space safe character
///    follows it. A `": "` anywhere (or a trailing `:`) would make the line
///    read as a nested mapping value (`title: Fix: bug` is invalid YAML, a
///    plain `123` stays a number) — so those quote.
/// 2. *Type* — the value must not resolve to a non-string YAML scalar;
///    see [`typed_scalar`] for the shape list.
///
/// Canonical timestamps (`2026-08-24T10:00:00Z`, the byte-authoritative
/// SPEC §5.2 example renders them plain) pass both gates: no `": "`, and
/// the `T`/`Z` break every numeric shape.
fn plain_safe(value: &str) -> bool {
    structural_plain(value) && !typed_scalar(value)
}

/// The structural gate: conservative ASCII plain-scalar bytes (must start
/// and end alphanumeric) with `:` allowed only before a non-space safe
/// byte — `07:30:15Z` stays plain, `Fix: bug` and a trailing `:` quote.
fn structural_plain(value: &str) -> bool {
    let bytes = value.as_bytes();
    let continues_plain = |byte: u8| {
        byte.is_ascii_alphanumeric()
            || matches!(byte, b' ' | b'_' | b'-' | b'.' | b'/' | b'(' | b')' | b'+')
    };
    matches!(bytes.first(), Some(&first) if first.is_ascii_alphanumeric())
        && matches!(bytes.last(), Some(&last) if last.is_ascii_alphanumeric())
        && bytes.iter().enumerate().all(|(index, &byte)| {
            if byte == b':' {
                // A colon must be followed by more (non-space) plain-scalar
                // content — `: ` (or a trailing `:`) starts a mapping/value
                // and is ambiguous in plain form.
                matches!(bytes.get(index + 1), Some(&next) if continues_plain(next) && next != b' ')
            } else {
                continues_plain(byte)
            }
        })
}

/// The type gate: would a YAML parser resolve `value` to a non-string
/// scalar? Conservative across schema generations — YAML 1.1 (ruby psych)
/// and the 1.2-ish core (serde_yaml) disagree on several words (`on`/`yes`/
/// `y` are booleans and `12:34`/`1_000` are numbers only in 1.1), so this
/// answers for the union. A false positive merely quotes a string that
/// looked typed (harmless); a false negative would corrupt the import
/// surface.
fn typed_scalar(value: &str) -> bool {
    let word = |candidates: &[&str]| {
        candidates
            .iter()
            .any(|candidate| value.eq_ignore_ascii_case(candidate))
    };
    // Null: `null` (any case), `~`, and the empty scalar.
    value.is_empty()
        || value == "~"
        || word(&["null"])
        // Booleans: 1.2 core true/false plus the 1.1 family on/off/yes/no
        // and the single letters y/n.
        || word(&["true", "false", "on", "off", "yes", "no", "y", "n"])
        // Numbers: every int/float spelling 1.1/1.2 resolve.
        || number_like(value)
}

/// Does `value` have the shape of a YAML integer or float? Decimal digits
/// (with YAML 1.1 `_` separators), `0x`/`0o`/`0b` radix prefixes, legacy
/// leading-zero octal (`0755`), decimal points and exponents (`1.5`,
/// `1e5`, `1.5E-3`), and `:`-separated digit groups (1.1 sexagesimal,
/// `07:30`). Byte-precise on purpose: a stray letter, a second dot, or a
/// sign in the middle disqualifies the shape (such values are strings).
fn number_like(value: &str) -> bool {
    let body = value.strip_prefix(['+', '-']).unwrap_or(value);
    let bytes = body.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if bytes[0] == b'0' && bytes.len() > 1 {
        let digits = &bytes[2..];
        match bytes[1] {
            // Radix-prefixed integers (YAML 1.1): 0x1A, 0o755, 0b1010.
            b'x' | b'X' => return grouped_digits(digits, |b| b.is_ascii_hexdigit()),
            b'o' | b'O' => return grouped_digits(digits, |b| (b'0'..=b'7').contains(&b)),
            b'b' | b'B' => return grouped_digits(digits, |b| matches!(b, b'0' | b'1')),
            _ => {}
        }
    }
    decimal_shape(bytes)
}

/// Digits of one radix with single `_` separators between them, at least
/// one digit, never starting/ending on (or doubling) a separator: `1_000`
/// yes; `_1`, `1_`, `1__0` no (those are strings in every schema).
fn grouped_digits(bytes: &[u8], is_digit: impl Fn(u8) -> bool) -> bool {
    !bytes.is_empty()
        && bytes.iter().all(|b| is_digit(*b) || *b == b'_')
        && bytes[0] != b'_'
        && bytes.last() != Some(&b'_')
        && !bytes.windows(2).any(|pair| pair == b"__")
}

/// Decimal int/float/sexagesimal shape scan: `123`, `1.5`, `1e5`, `1.5E-3`,
/// `1_000`, `0755`, `07:30`, `12:34.5` — at most one dot, at most one
/// exponent (with an optional sign and a mandatory digit run), colons only
/// between digit runs. Must contain and end on a digit.
fn decimal_shape(bytes: &[u8]) -> bool {
    let mut saw_digit = false;
    let mut after_digit = false; // a `_`/`.`/`:` must sit between two digits
    let mut dots = 0;
    let mut exponent = false;
    let mut colons = 0;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        match byte {
            b'0'..=b'9' => {
                saw_digit = true;
                after_digit = true;
            }
            b'_' if after_digit => after_digit = false,
            b'.' if dots == 0 && !exponent => {
                dots += 1;
                after_digit = false;
            }
            b':' if after_digit && !exponent => {
                colons += 1;
                after_digit = false;
            }
            b'e' | b'E' if saw_digit && !exponent && colons == 0 => {
                exponent = true;
                // Optional sign, then a mandatory digit run (`1e`, `1ex`
                // are strings, not floats).
                let mut next = index + 1;
                if matches!(bytes.get(next), Some(b'+') | Some(b'-')) {
                    next += 1;
                }
                if !matches!(bytes.get(next), Some(byte) if byte.is_ascii_digit()) {
                    return false;
                }
                index = next; // resume after the exponent's first digit
                after_digit = true;
            }
            _ => return false,
        }
        index += 1;
    }
    saw_digit && after_digit
}

// --- regeneration ----------------------------------------------------------------

/// Regenerate the mirror files of one ticket after any DB mutation
/// (called from every mutation helper of TCK-0004/0006/0007, after the
/// transaction commits). Scope is exactly this ticket's three files.
///
/// **Pre-write guard (TCK-0011/0017, SPEC §5.2.1 steps 1–3):** each file
/// is classified at its CURRENT location (before any rename moves it) via
/// [`classify_mirror_file`] — the hash-equal check runs first, which is
/// what heals the crash window. A hand-edited `ticket.md`/`spec.md` goes
/// through the [`import`] decision *before this pass renders*: when the DB
/// has not changed since the file was generated, the edit is parsed and
/// applied through the normal mutation helpers, the ticket is re-read,
/// and the renders below land the canonical bytes (the import note rides
/// the report). Everything else — both sides changed, unparsable or
/// invalid files, `questions.md` edits (Q-034), deleted-with-recorded-hash
/// files — is a conflict: the write is skipped, the file keeps its exact
/// bytes, the record rides the report so the command can warn and exit 2.
/// The DB change is already committed and is never rolled back: the guard
/// protects the file side only. A missing file with no recorded hash is
/// written normally (first write, crash window, or a recreated directory).
/// Under a conflict the directory rename (title change) still happens —
/// the guard protects file content, the directory name is bookkeeping;
/// the conflicted file moves along un-written and its record is reported
/// under its final path.
pub fn regenerate_ticket(resolved: &ResolvedProject, id: &str) -> Result<RegenReport, TicketError> {
    regenerate_ticket_impl(resolved, id, true)
}

/// The single-op import pass (TCK-0017 wiring, SPEC §5.2.1 step 2): run at
/// the START of a mutating command, before the command's own DB write.
/// Why up front: the import decision compares `mirror_state`'s recorded
/// `ticket_revision` against the ticket's CURRENT revision — after the
/// command's mutation commits, that comparison could only ever answer
/// "both sides changed". Importing first absorbs the hand edit while the
/// DB is still the one the file was generated from; the command then
/// proceeds and its own regeneration lands after (usually rewriting the
/// very bytes this pass just canonicalized).
///
/// Cheap no-op when nothing importable is drifted: the pass classifies
/// first and only regenerates when a PRESENT `ticket.md`/`spec.md` is
/// hand-edited (a `questions.md` edit or a deleted file is a conflict the
/// command's own post-op regeneration reports — this pass has nothing to
/// import). Returns the report for the command's notes/warnings channels.
pub fn import_pass(resolved: &ResolvedProject, id: &str) -> Result<RegenReport, TicketError> {
    let mut report = RegenReport::default();
    // TCK-0103: two directories carrying this id are two tickets the
    // engine cannot tell apart — import from neither, reconcile neither's
    // assets; the duplicate records ride the command's conflict channel.
    if let Some(duplicate) = duplicates::duplicate_of(resolved, id)? {
        let db_rev = resolved
            .store
            .get_ticket(id)?
            .map(|ticket| ticket.revision)
            .unwrap_or_default();
        report.conflicts = duplicate.records(resolved, &db_rev);
        report.merge(&board::board_pass(resolved)?);
        return Ok(report);
    }
    let mirror = locate_ticket(resolved, id)?;
    if let Some(rel_dir) = &mirror.rel_dir {
        let importable = ["ticket.md", "spec.md"].iter().any(|name| {
            classify_mirror_file(resolved, &mirror, name)
                .is_ok_and(|state| state == FileAudit::Drifted)
                && resolved.root.join(format!("{rel_dir}/{name}")).exists()
        });
        if importable {
            report.merge(&regenerate_ticket_impl(resolved, id, true)?);
            // TCK-0086: the early return still owes the asset reconcile —
            // hand edits and asset drift can coexist on one ticket.
            report.merge(&assets::reconcile_ticket(resolved, id)?);
            // The embedded board arm of that pass has already resolved the
            // board file — nothing left to do for it here.
            return Ok(report);
        }
    }
    // TCK-0086: the asset reconcile — adopt orphan files, import byte
    // drift, finish removal crash windows, and raise missing-file
    // conflicts. Bookkeeping writes only (no `modified_at` bumps).
    report.merge(&assets::reconcile_ticket(resolved, id)?);
    // The board half (TCK-0080): the project-level order file drifts and
    // imports independently of any one ticket's files.
    report.merge(&board::board_pass(resolved)?);
    Ok(report)
}

/// The adoption seam (TCK-0017): regenerate with the guard's import arm
/// and skip logic disabled — for a just-adopted directory there are no
/// recorded hashes to classify against, and overwriting the hand bytes
/// with the render of the just-adopted content IS the expected one-time
/// canonicalization. Only [`crate::mirror::import::adopt_dir`] calls this.
pub(crate) fn regenerate_ticket_forced(
    resolved: &ResolvedProject,
    id: &str,
) -> Result<RegenReport, TicketError> {
    regenerate_ticket_impl(resolved, id, false)
}

/// The conflict-resolution landing seam (TCK-0018): regenerate exactly ONE
/// mirror file with the pre-write guard bypassed **for that file** — the
/// `--keep-db`/picker "keep db" decision IS the explicit human choice the
/// guard exists to demand, so the write goes through the ordinary atomic
/// path (temp file + persist + `mirror_state` row, poison hook included).
/// Sibling files of the same ticket are never touched: a full forced
/// regeneration would clobber their still-unresolved conflicts without
/// archiving them. No directory rename happens here either — the ordinary
/// regeneration on the next mutation performs it. Returns the written
/// project-root-relative path.
pub fn regenerate_file_forced(
    resolved: &ResolvedProject,
    id: &str,
    name: &str,
) -> Result<String, TicketError> {
    let ticket = resolved
        .store
        .get_ticket(id)?
        .ok_or_else(|| not_found(resolved, id))?;
    duplicates::ensure_unique_dir(resolved, id)?;
    let mirror = locate_ticket(resolved, id)?;
    let Some(rel_dir) = mirror.rel_dir.clone() else {
        return Err(TicketError::new(
            ErrorKind::NotFound,
            format!("ticket {id} has no mirror directory on disk — cannot regenerate its {name}"),
        ));
    };
    let content = match name {
        "ticket.md" => {
            let links = resolved.store.ticket_links(id)?;
            render_ticket_md_links(&ticket, &links)
        }
        "spec.md" => render_spec_md(&ticket),
        "questions.md" => render_questions_md(&ticket.id, &questions_for_render(resolved, id)?),
        other => {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                format!("{other} is not a mirror file"),
            ))
        }
    };
    write_mirror_file(
        resolved,
        &rel_dir,
        name,
        content.as_bytes(),
        &ticket.revision,
        &now_utc(),
    )?;
    Ok(format!("{rel_dir}/{name}"))
}

fn regenerate_ticket_impl(
    resolved: &ResolvedProject,
    id: &str,
    guard: bool,
) -> Result<RegenReport, TicketError> {
    let mut ticket = resolved.store.get_ticket(id)?.ok_or_else(|| {
        TicketError::new(
            ErrorKind::NotFound,
            format!(
                "ticket {id} not found in project {} — cannot regenerate its mirror files",
                resolved.shortcode
            ),
        )
    })?;
    let mut links = resolved.store.ticket_links(id)?;
    let questions = questions_for_render(resolved, id)?;
    let rel_task = relative_task_dir(resolved)?;
    let mut generated_at = now_utc();

    // Where the ticket's files live today: mirror_state rows first (the
    // authoritative record of what we generated), then a filesystem scan
    // (adopting hand-era directories the dogfood cutover starts from).
    //
    // TCK-0103: the scan always runs — a second `<ID>-*` directory must
    // be seen even when mirror_state names a perfectly good first one.
    // Two or more directories carrying this id are two tickets: nothing
    // is renamed, written or recorded; each directory is reported as a
    // conflict (the mutation's exit-2 channel) until a human moves one to
    // a free id. Forced mode (adoption) refuses the same way.
    let found = scan_owned_dirs(resolved, &rel_task, id)?;
    if let Some(duplicate) = duplicates::from_owned_dirs(resolved, &rel_task, id, found.clone())? {
        return Ok(RegenReport {
            conflicts: duplicate.records(resolved, &ticket.revision),
            ..RegenReport::default()
        });
    }
    let owned_prefix = format!("{rel_task}/{id}-");
    let states = resolved.store.mirror_states_with_prefix(&owned_prefix)?;
    let mut current = state_dir_of(&states).filter(|dir| resolved.root.join(dir).is_dir());
    if current.is_none() {
        let registered = || {
            states
                .first()
                .map(|state| dir_name_of(&state.path).to_string())
                .unwrap_or_else(|| "?".to_string())
        };
        // No duplicate here (returned above), but bare `<ID>-*` directories
        // (no ticket.md) may sit beside the ticket's own: the one holding a
        // ticket.md is the ticket's; a lone directory is it regardless;
        // several bare ones are nobody's — none is picked, the desired
        // directory is created fresh beside them.
        let with_md: Vec<&String> = found
            .iter()
            .filter(|name| duplicates::has_ticket_md(resolved, &format!("{rel_task}/{name}")))
            .collect();
        let only = match (with_md.as_slice(), found.as_slice()) {
            ([one], _) => Some(*one),
            ([], [one]) => Some(one),
            _ => None,
        };
        if let Some(only) = only {
            // Registered under a directory that does not exist while the
            // ticket's real directory IS on disk: stale bookkeeping (the
            // crash-artifact class), not a missing mirror — warn about the
            // rows, not the directory.
            if !states.is_empty() {
                eprintln!(
                    "warning: stale mirror_state rows for {id} (registered under {}, which \
                     does not exist) — the ticket's directory {only} was found on disk; \
                     regenerating there",
                    registered()
                );
            }
            current = Some(PathBuf::from(format!("{rel_task}/{only}")));
        } else if !states.is_empty() {
            // Registered but nowhere on disk: the directory is truly gone.
            eprintln!(
                "warning: mirror directory for {id} is gone ({} registered in mirror_state) — \
                 regenerating it",
                registered()
            );
        }
    }

    // The guard's import arm (TCK-0017): a drifted, PRESENT ticket.md or
    // spec.md is imported when the DB has not moved since generation —
    // the DB absorbs the edit here, before any rendering, so the renders
    // below land the canonical bytes in the same pass. questions.md never
    // imports (Q-034); deleted-with-recorded-hash files never resurrect;
    // both become conflicts. Every conflict also blocks that file's write.
    // Forced mode (adoption) skips the whole arm: everything is writable.
    // `base_revision` freezes the pre-pass revision: an import bumps it,
    // and a SIBLING file drifted in the same hand-edit session must still
    // see "DB untouched" (only the pass's own imports moved it).
    let mut report = RegenReport::default();
    let mut blocked: Vec<&'static str> = Vec::new();
    if let (true, Some(current_dir)) = (guard, &current) {
        let current_rel = current_dir.to_string_lossy().into_owned();
        let base_revision = ticket.revision.clone();
        let mirror = TicketMirror {
            rel_task: rel_task.clone(),
            rel_dir: Some(current_rel.clone()),
            states: states.clone(),
        };
        for name in MIRROR_FILES {
            if classify_mirror_file(resolved, &mirror, name)? != FileAudit::Drifted {
                continue;
            }
            let rel_path = format!("{current_rel}/{name}");
            let abs = resolved.root.join(&rel_path);
            if !abs.exists() {
                // Deleted externally while we still hold its hash — the
                // named conflict case TCK-0018 owns (never resurrect).
                report.conflicts.push(ConflictRecord {
                    path: rel_path,
                    file_hash: import::recorded_hash(&mirror, name),
                    db_rev: ticket.revision.clone(),
                    reason: "deleted while its generated hash is recorded — never resurrected; \
                             --keep-db regenerates it"
                        .to_string(),
                    duplicate: None,
                });
                blocked.push(name);
                continue;
            }
            if name == "questions.md" {
                let bytes = std::fs::read(&abs).map_err(|err| {
                    TicketError::new(
                        ErrorKind::Io,
                        format!("cannot read the mirror file {rel_path}: {err}"),
                    )
                })?;
                report.conflicts.push(ConflictRecord {
                    path: rel_path,
                    file_hash: file_hash(&bytes),
                    db_rev: ticket.revision.clone(),
                    reason: "questions.md is a generated read-only view — edits are never \
                             imported (Q-034)"
                        .to_string(),
                    duplicate: None,
                });
                blocked.push(name);
                continue;
            }
            match import::import_drifted_file(
                resolved,
                &ticket,
                &states,
                &current_rel,
                name,
                &base_revision,
            )? {
                import::ImportOutcome::Imported(note) => {
                    report.imported.push(note);
                    // The DB absorbed the edit: re-read for the renders.
                    ticket = resolved
                        .store
                        .get_ticket(id)?
                        .ok_or_else(|| not_found(resolved, id))?;
                    links = resolved.store.ticket_links(id)?;
                    generated_at = now_utc();
                }
                import::ImportOutcome::Conflict(record) => {
                    report.conflicts.push(record);
                    blocked.push(name);
                }
            }
        }
    }

    // TCK-0080: resolve board-file drift BEFORE the renders — a board
    // import bumps `modified_at` (never the revision) on the reordered
    // tickets, and every render below must reflect the post-import state.
    let board_changed = board::resolve_board_drift(resolved, &mut report)?;
    if !board_changed.is_empty() {
        ticket = resolved
            .store
            .get_ticket(id)?
            .ok_or_else(|| not_found(resolved, id))?;
        links = resolved.store.ticket_links(id)?;
        generated_at = now_utc();
    }

    // Desired directory name; rename only when the slug changed. When the
    // target is occupied by a foreign directory (slug collision from
    // different titles), disambiguate with -2, -3, … The one occupant that
    // never counts is the ticket's OWN current directory: on
    // case-insensitive filesystems (macOS) a case-only slug change — the
    // adoption canonicalization's bread and butter, `fifth_thing` →
    // `Fifth_Thing` — makes the target path "exist" as the current dir
    // itself, and the plain rename below performs the case rename happily.
    let desired_name = format!("{id}-{}", slug_for(&ticket.title));
    let current_name = current
        .as_ref()
        .and_then(|dir| dir.file_name())
        .map(|name| name.to_string_lossy().into_owned());
    let current_abs = current.as_ref().map(|dir| resolved.root.join(dir));
    let mut target_name = desired_name.clone();
    if current_name.as_deref() != Some(desired_name.as_str()) {
        let task_abs = resolved.root.join(&rel_task);
        let mut n = 1;
        while task_abs.join(&target_name).exists() {
            let candidate = task_abs.join(&target_name);
            let is_own_directory = !candidate.is_file()
                && current_abs.as_ref().is_some_and(|cur| {
                    std::fs::canonicalize(&candidate).ok() == std::fs::canonicalize(cur).ok()
                });
            if is_own_directory {
                break;
            }
            n += 1;
            target_name = format!("{desired_name}-{n}");
        }
    }
    let target_rel = PathBuf::from(format!("{rel_task}/{target_name}"));

    // Move the directory first, then write the renders into their final
    // paths (writing before the move would make the move fail: neither
    // `git mv` nor `fs::rename` can move onto an existing directory).
    // The rename happens even under a conflict (journal decision: the
    // guard protects file content, the directory name is bookkeeping).
    if let Some(current_dir) = &current {
        if current_dir != &target_rel {
            rename_dir(resolved, current_dir, &target_rel)?;
            // The report paths follow their files to the final location.
            let (from, to) = (
                current_dir.to_string_lossy().into_owned(),
                target_rel.to_string_lossy().into_owned(),
            );
            let remap = |path: &mut String| {
                if let Some(rest) = path.strip_prefix(&format!("{from}/")) {
                    *path = format!("{to}/{rest}");
                }
            };
            for note in &mut report.imported {
                remap(&mut note.path);
            }
            for record in &mut report.conflicts {
                remap(&mut record.path);
            }
        }
    }

    // Drop state rows that no longer describe the target directory — the
    // renamed-away prefix, a hand-deleted directory, or leftovers a crash
    // stranded between the move and the write. The fresh writes below
    // re-record the target's rows; a conflicted file keeps NO row (its
    // next classification stays Drifted: present, never generated there).
    // TCK-0086: the renamed directory's own rows move FIRST (the rename
    // carried `assets/` children the re-renders below never re-record) —
    // dropping them would misclassify every asset file as drifted.
    let target_dir = target_rel.to_string_lossy().into_owned();
    if let Some(current_dir) = &current {
        let current_str = current_dir.to_string_lossy().into_owned();
        if current_str != target_dir {
            resolved
                .store
                .mirror_rename_prefix(&current_str, &target_dir)?;
        }
    }
    // The row's TICKET directory — the FIRST component under the task dir,
    // not the file's parent (asset rows sit at `<dir>/assets/<name>`, and
    // the parent-of-file form would classify every asset row's directory
    // as foreign and sweep it — the TCK-0086 parity-catch bug).
    let top_dir_of = |path: &str| -> String {
        match path.strip_prefix(&format!("{rel_task}/")) {
            Some(rest) => match rest.split('/').next() {
                Some(top) => format!("{rel_task}/{top}"),
                None => path.to_string(),
            },
            None => path.to_string(),
        }
    };
    let mut stale_dirs: Vec<String> = states
        .iter()
        .map(|state| top_dir_of(&state.path))
        .filter(|dir| dir != &target_dir)
        .collect();
    stale_dirs.sort_unstable();
    stale_dirs.dedup();
    for dir in &stale_dirs {
        resolved.store.mirror_delete_prefix(&format!("{dir}/"))?;
    }

    // First render (or recreation after a hand-delete): mkdir -p.
    let target_abs = resolved.root.join(&target_rel);
    std::fs::create_dir_all(&target_abs).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot create the mirror directory {}: {err}",
                target_abs.display()
            ),
        )
    })?;

    let rel_dir = target_dir;
    let files: [(&'static str, String); 3] = [
        ("ticket.md", render_ticket_md_links(&ticket, &links)),
        ("spec.md", render_spec_md(&ticket)),
        ("questions.md", render_questions_md(&ticket.id, &questions)),
    ];
    for (name, content) in &files {
        let rel_path = format!("{rel_dir}/{name}");
        // The guard's skip arm: a conflicted file keeps its bytes (the
        // conflict record already names it). An imported file is writable
        // — the whole point is that this render converges it.
        if blocked.contains(name) {
            continue;
        }
        write_mirror_file(
            resolved,
            &rel_dir,
            name,
            content.as_bytes(),
            &ticket.revision,
            &generated_at,
        )?;
        report.written.push(rel_path);
    }
    // The board import's other touched tickets: their `modified:` line
    // moved with the renumber, so their mirrors render here (the board
    // file is already canonical, making these passes cheap).
    for changed in &board_changed {
        if changed == id {
            continue;
        }
        let sub = regenerate_ticket(resolved, changed)?;
        report.merge(&sub);
    }
    Ok(report)
}

/// The shared "ticket vanished mid-operation" error.
fn not_found(resolved: &ResolvedProject, id: &str) -> TicketError {
    TicketError::new(
        ErrorKind::NotFound,
        format!(
            "ticket {id} not found in project {} — cannot regenerate its mirror files",
            resolved.shortcode
        ),
    )
}

/// The ticket's questions (with suggestions), id-ascending — the render
/// input of every `questions.md` writer here.
fn questions_for_render(
    resolved: &ResolvedProject,
    id: &str,
) -> Result<Vec<QuestionView>, TicketError> {
    resolved
        .store
        .list_questions(id, &QuestionFilter::default())
}

/// Regenerate ONLY `questions.md` of one ticket — the TCK-0015 question
/// mutation seam ("same post-commit hook family as TCK-0010, questions.md
/// only"): the command layer calls this after every question op's DB
/// transaction commits. It rides the established write path with the full
/// pre-write guard, whose questions.md arm is conflict-only (Q-034: the
/// file is a generated read-only view and is never imported): a
/// `questions.md` whose current bytes do not match the recorded hash
/// (hand edit, or externally deleted while recorded) is NOT overwritten —
/// a [`ConflictRecord`] lands in [`RegenReport::conflicts`], the command
/// warns and exits 2, and the DB change stays committed. Overwriting the
/// placeholder (or any prior generated view) with the first real render
/// is an ordinary ticket-written change, not drift: `write_mirror_file`
/// records the new hash in the same write, exactly as the journal's
/// pointer requires.
///
/// A ticket whose whole mirror directory does not exist is left alone (a
/// clean no-op report): question ops never create directories — the next
/// full [`regenerate_ticket`] recreates the mirror wholesale.
pub fn regenerate_questions(
    resolved: &ResolvedProject,
    id: &str,
) -> Result<RegenReport, TicketError> {
    let ticket = resolved.store.get_ticket(id)?.ok_or_else(|| {
        TicketError::new(
            ErrorKind::NotFound,
            format!(
                "ticket {id} not found in project {} — cannot regenerate its questions.md",
                resolved.shortcode
            ),
        )
    })?;
    // TCK-0103: never pick between two directories carrying this id.
    if let Some(duplicate) = duplicates::duplicate_of(resolved, id)? {
        return Ok(RegenReport {
            conflicts: duplicate.records(resolved, &ticket.revision),
            ..RegenReport::default()
        });
    }
    let mirror = locate_ticket(resolved, id)?;
    let Some(rel_dir) = &mirror.rel_dir else {
        return Ok(RegenReport::default());
    };
    let rel_path = format!("{rel_dir}/questions.md");
    if classify_mirror_file(resolved, &mirror, "questions.md")? == FileAudit::Drifted {
        let abs = resolved.root.join(&rel_path);
        let (file_hash_now, reason) = if abs.exists() {
            let bytes = std::fs::read(&abs).map_err(|err| {
                TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read the mirror file {rel_path}: {err}"),
                )
            })?;
            (
                file_hash(&bytes),
                "questions.md is a generated read-only view — edits are never imported (Q-034)"
                    .to_string(),
            )
        } else {
            (
                import::recorded_hash(&mirror, "questions.md"),
                "deleted while its generated hash is recorded — never resurrected; --keep-db \
                 regenerates it"
                    .to_string(),
            )
        };
        return Ok(RegenReport {
            written: Vec::new(),
            imported: Vec::new(),
            conflicts: vec![ConflictRecord {
                path: rel_path,
                file_hash: file_hash_now,
                db_rev: ticket.revision.clone(),
                reason,
                duplicate: None,
            }],
        });
    }
    let questions = questions_for_render(resolved, id)?;
    write_mirror_file(
        resolved,
        rel_dir,
        "questions.md",
        render_questions_md(&ticket.id, &questions).as_bytes(),
        &ticket.revision,
        &now_utc(),
    )?;
    Ok(RegenReport {
        written: vec![rel_path],
        imported: Vec::new(),
        conflicts: Vec::new(),
    })
}

/// Repair the repairable half of an audit (TCK-0011 `ticket sync
/// --repair`): create ONLY files that are absent with no recorded hash —
/// writing a missing file cannot destroy a hand edit (SPEC §5.2.1).
/// Present files are never touched (a drifted file keeps its bytes; a
/// clean file needs nothing), and a file deleted while its hash is
/// recorded is drift (M2's import decides, never M1). Returns the paths
/// created, in [`MIRROR_FILES`] order. A ticket whose whole directory is
/// gone is repaired by the caller via [`regenerate_ticket`] (full
/// recreation; the guard has nothing to protect there).
pub fn repair_missing_files(
    resolved: &ResolvedProject,
    id: &str,
    mirror: &TicketMirror,
) -> Result<Vec<String>, TicketError> {
    let ticket = resolved.store.get_ticket(id)?.ok_or_else(|| {
        TicketError::new(
            ErrorKind::NotFound,
            format!(
                "ticket {id} not found in project {} — cannot repair its mirror files",
                resolved.shortcode
            ),
        )
    })?;
    let Some(rel_dir) = &mirror.rel_dir else {
        return Ok(Vec::new()); // whole-directory case: caller regenerates
    };
    let links = resolved.store.ticket_links(id)?;
    let questions = questions_for_render(resolved, id)?;
    let generated_at = now_utc();
    let mut created = Vec::new();
    for name in MIRROR_FILES {
        if classify_mirror_file(resolved, mirror, name)? != FileAudit::Missing {
            continue;
        }
        let content = match name {
            "ticket.md" => render_ticket_md_links(&ticket, &links),
            "spec.md" => render_spec_md(&ticket),
            _ => render_questions_md(&ticket.id, &questions),
        };
        write_mirror_file(
            resolved,
            rel_dir,
            name,
            content.as_bytes(),
            &ticket.revision,
            &generated_at,
        )?;
        created.push(format!("{rel_dir}/{name}"));
    }
    Ok(created)
}

/// Remove the mirror directory of one ticket and its `mirror_state` rows —
/// the purge-only seam (soft delete keeps the mirror). The caller order
/// (TCK-0004) runs the row deletion commit first, so a missing directory
/// or missing rows just means there is nothing to clean.
pub fn purge_ticket(resolved: &ResolvedProject, id: &str) -> Result<(), TicketError> {
    let rel_task = relative_task_dir(resolved)?;
    let owned_prefix = format!("{rel_task}/{id}-");
    let stale = resolved.store.mirror_states_with_prefix(&owned_prefix)?;
    let mut dirs: Vec<PathBuf> = state_dir_of(&stale)
        .into_iter()
        .filter(|dir| resolved.root.join(dir).is_dir())
        .collect();
    for name in scan_owned_dirs(resolved, &rel_task, id)? {
        let dir = PathBuf::from(format!("{rel_task}/{name}"));
        if !dirs.contains(&dir) && resolved.root.join(&dir).is_dir() {
            dirs.push(dir);
        }
    }
    for dir in &dirs {
        let abs = resolved.root.join(dir);
        std::fs::remove_dir_all(&abs).map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!(
                    "cannot remove the mirror directory {}: {err}",
                    abs.display()
                ),
            )
        })?;
    }
    resolved.store.mirror_delete_prefix(&owned_prefix)?;
    // TCK-0080: the purged id leaves the board — refresh the order file
    // (its clean-but-stale arm re-renders; a hand edit still guards).
    let mut report = RegenReport::default();
    board::resolve_board_drift(resolved, &mut report)?;
    Ok(())
}

/// The directory of a `mirror_state` row set: the parent directories of
/// the registered files (normally exactly one; `min` keeps discovery
/// deterministic if stale rows ever name two).
fn state_dir_of(states: &[MirrorState]) -> Option<PathBuf> {
    states
        .iter()
        .map(|state| PathBuf::from(dir_name_of(&state.path).to_string()))
        .min()
}

/// `docs/tasks/TCK-0001-Slug/ticket.md` → `docs/tasks/TCK-0001-Slug`.
fn dir_name_of(path: &str) -> &str {
    path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("")
}

/// Directory names under the task dir that start with `<id>-`, sorted —
/// the filesystem half of current-directory discovery (also where
/// hand-era directories enter the rename-on-next-write cutover).
fn scan_owned_dirs(
    resolved: &ResolvedProject,
    rel_task: &str,
    id: &str,
) -> Result<Vec<String>, TicketError> {
    let task_abs = resolved.root.join(rel_task);
    let prefix = format!("{id}-");
    let mut names: Vec<String> = Vec::new();
    match std::fs::read_dir(&task_abs) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with(&prefix) && entry.path().is_dir() {
                    names.push(name);
                }
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(TicketError::new(
                ErrorKind::Io,
                format!(
                    "cannot list the task directory {}: {err}",
                    task_abs.display()
                ),
            ));
        }
    }
    names.sort();
    Ok(names)
}

// --- fresh-DB safety (TCK-0102) ----------------------------------------------------

/// `KITE-0004-Some_Slug` → `Some(4)` for shortcode `KITE`: the ticket
/// number a task-dir entry name claims — `<SHORTCODE>-<digits>-…`, the
/// exact shape [`scan_owned_dirs`] matches as `<ID>-` (any digit width,
/// so ids at/above 10000 count too). Anything else is `None`.
pub fn dir_ticket_number(name: &str, shortcode: &str) -> Option<i64> {
    let rest = name.strip_prefix(shortcode)?.strip_prefix('-')?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || rest.as_bytes().get(digits) != Some(&b'-') {
        return None;
    }
    rest[..digits].parse().ok()
}

/// The highest ticket number any `<SHORTCODE>-<NNNN>-*` directory in the
/// task dir carries (0 when none, or when the task dir does not exist
/// yet) — the allocation floor of `task new` (TCK-0102). One readdir; the
/// `is_dir` stat runs only for names that would raise the maximum.
pub fn highest_dir_number(resolved: &ResolvedProject) -> Result<i64, TicketError> {
    let mut highest = 0;
    match std::fs::read_dir(&resolved.task_dir) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(num) = dir_ticket_number(&name.to_string_lossy(), &resolved.shortcode)
                else {
                    continue;
                };
                if num > highest && entry.path().is_dir() {
                    highest = num;
                }
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(TicketError::new(
                ErrorKind::Io,
                format!(
                    "cannot list the task directory {}: {err}",
                    resolved.task_dir.display()
                ),
            ));
        }
    }
    Ok(highest)
}

/// The creation-time guard (TCK-0102): a brand-new ticket must never
/// adopt an existing `<ID>-*` directory — the regeneration's
/// filesystem-scan fallback would claim it and rename it to the new
/// title's slug, hijacking a committed ticket. Conflict when one exists.
pub fn ensure_no_owned_dir(resolved: &ResolvedProject, id: &str) -> Result<(), TicketError> {
    let rel_task = relative_task_dir(resolved)?;
    let found = scan_owned_dirs(resolved, &rel_task, id)?;
    match found.first() {
        None => Ok(()),
        Some(name) => Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "cannot create {id}: the directory {rel_task}/{name} already exists but is not \
                 in the database — run `ticket sync` to adopt it, then retry"
            ),
        )
        .with_details(serde_json::json!({ "id": id, "dir": format!("{rel_task}/{name}") }))),
    }
}

/// Move a mirror directory: `git mv` when `<root>/.git` exists (file or
/// directory — worktrees use a file), so git records a rename instead of
/// delete+add. The spec sketches `git mv -q`, but stock git (Apple Git
/// 2.50 verified here) has no `-q` switch — plain `git mv` is already
/// silent unless `-v` (deviation logged in the journal). Any git failure
/// (untracked source, missing binary, …) falls back to `fs::rename` with
/// a warning on stderr.
fn rename_dir(
    resolved: &ResolvedProject,
    old_rel: &Path,
    new_rel: &Path,
) -> Result<(), TicketError> {
    let root = &resolved.root;
    if root.join(".git").exists() {
        let attempted = Command::new("git")
            .current_dir(root)
            .arg("mv")
            .arg(old_rel)
            .arg(new_rel)
            .output();
        let failed = match &attempted {
            Ok(output) if output.status.success() => None,
            Ok(output) => Some(format!(
                "exit {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )),
            Err(err) => Some(format!("cannot launch git: {err}")),
        };
        if let Some(reason) = failed {
            eprintln!(
                "warning: git mv {} {} failed in {} ({reason}) — falling back to a plain \
                 rename; git will record this as delete+add until you commit",
                old_rel.display(),
                new_rel.display(),
                root.display()
            );
            std::fs::rename(root.join(old_rel), root.join(new_rel))?;
            return Ok(());
        }
    } else {
        std::fs::rename(root.join(old_rel), root.join(new_rel))?;
    }
    Ok(())
}

/// Atomically write one mirror file and record its state row: a
/// `NamedTempFile` **in the target directory** (same filesystem) is
/// written, then `persist()`ed over the destination — readers observe
/// old-or-new bytes, never a partial file (SPEC §5.2). The
/// `mirror_state` row (full 64-hex [`file_hash`]) is upserted only after
/// the file has landed. `pub(crate)`: the board-order file (TCK-0080)
/// writes through the same path with its own name.
pub(crate) fn write_mirror_file(
    resolved: &ResolvedProject,
    rel_dir: &str,
    name: &str,
    bytes: &[u8],
    ticket_revision: &str,
    generated_at: &str,
) -> Result<(), TicketError> {
    let abs_dir = resolved.root.join(rel_dir);
    // 0644 (matching ordinary file conventions; NamedTempFile alone would
    // create 0600, which surprises git and other readers of the mirror).
    let mut builder = TempFileBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o644));
    }
    let mut temp = builder.tempfile_in(&abs_dir).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot create a temp file in {}: {err}", abs_dir.display()),
        )
    })?;
    // Test-only crash hook (TCK-0010 spec "Crash simulation"): with
    // `TICKET_TEST_POISON_MIRROR=<file>` the write for that file drops a
    // half-written temp file and aborts the process — the exact
    // DB-committed/mirror-not-written window the TCK-0011 guard and audit
    // face. The abandoned `.tmp` file is the only artifact (the sync
    // audit reports stray temp files informationally; M1 never removes
    // them — cleanup may land with TCK-0018); the destination keeps its
    // previous whole bytes, so the next write self-heals.
    if std::env::var("TICKET_TEST_POISON_MIRROR").as_deref() == Ok(name) {
        let _ = temp.write_all(&bytes[..bytes.len() / 2]);
        std::process::abort();
    }
    temp.write_all(bytes).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot write the temp file for {rel_dir}/{name}: {err}"),
        )
    })?;
    let destination = abs_dir.join(name);
    temp.persist(&destination).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot move the temp file onto {}: {err}",
                destination.display()
            ),
        )
    })?;
    // Test-only crash hook #2 (TCK-0031 kill-point matrix): with
    // `TICKET_TEST_POISON_MIRROR_STATE=<file>` the process aborts AFTER
    // the atomic rename but BEFORE the `mirror_state` upsert — the file
    // is newer than its record (spec row: "mirror write ↔ mirror_state
    // update"), the exact window the audit's drift classification faces.
    if std::env::var("TICKET_TEST_POISON_MIRROR_STATE").as_deref() == Ok(name) {
        std::process::abort();
    }
    let rel_path = format!("{rel_dir}/{name}");
    resolved
        .store
        .mirror_record(&rel_path, &file_hash(bytes), generated_at, ticket_revision)?;
    // TCK-0116: remember the `parent:` value this ticket.md carries, so a
    // later hand edit is diffed against what was GENERATED, never against
    // a DB-side parent change the file has not caught up with.
    if name == "ticket.md" {
        let dir = rel_dir.rsplit('/').next().unwrap_or(rel_dir);
        if let Some(id) = crate::sync::ticket_dir_id(dir) {
            let parent = import::generated_parent_line(bytes);
            resolved
                .store
                .mirror_parent_record(&id, parent.as_deref())?;
        }
    }
    Ok(())
}

/// The task dir relative to the project root (`docs/tasks`), forward-slash
/// joined — the form `mirror_state.path` stores. Public since TCK-0011:
/// the sync audit lays out its report paths the same way.
pub fn relative_task_dir(resolved: &ResolvedProject) -> Result<String, TicketError> {
    resolved
        .task_dir
        .strip_prefix(&resolved.root)
        .map(|rel| {
            rel.iter()
                .map(|component| component.to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        })
        .map_err(|_| {
            TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "task directory {} is not inside the project root {} — cannot lay out \
                     mirror paths",
                    resolved.task_dir.display(),
                    resolved.root.display()
                ),
            )
        })
}
