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
//! - **hand-edited `ticket.md`/`spec.md`/`report.md`/`history.log`** → the [`import`]
//!   decision (`ticket.md` + `history.log` as ONE unit, TCK-0130): when
//!   the DB has not changed since the file was generated the edit is
//!   parsed and applied (auto-import, reported as `imported: …`); otherwise
//!   it is a **conflict** recorded for TCK-0018 and the file is never
//!   touched.
//! - **unparsable/invalid, hand-edited `questions.md` (Q-034: never
//!   imported), or deleted-with-recorded-hash** (except `questions.md`,
//!   whose absence is always regenerable, TCK-h33c) → **conflict** — the file
//!   is preserved byte-for-byte and the command exits 2.
//!
//! Drift remains *stateless*: no new table — the verdict recomputes from
//! disk bytes vs the recorded hashes on every pass; the in-flight
//! [`RegenReport`] (now carrying imports and conflict records) is the only
//! record, and `ticket sync` prints the batch view. TCK-0134 adds two
//! inputs, never a stored verdict: `mirror_history` (earlier generations —
//! a file equal to one is REGRESSED, never imported or overwritten) and
//! the git pause in `mirror_meta` ([`checkout`]: after a branch switch
//! with drift, the guard holds drifted files as conflicts until `ticket
//! sync`).
//!
//! ## Format contract
//!
//! `ticket.md` follows SPEC §5.2's example byte-for-byte: fixed field
//! order `id, was, title, status, closed, status_changed, theme, release,
//! created, blocks, related, parent, rank` (plus `assignee:` when assigned,
//! TCK-0137, and `deleted:` when tombstoned;
//! `was:` only on a migrated ticket; `parent:` since TCK-0116, bare when
//! none; TCK-0118's `history:` block moved to `history.log` with
//! TCK-0130 — [`render_history_log`], one `status@timestamp` line per
//! entry, written only while the history is non-empty and merged by git's
//! `merge=union`), in blank-line
//! separated groups (TCK-0129: `id, was` · `title` · `status, closed,
//! status_changed` · `theme` · `release` · `created` · `blocks` ·
//! `related` · `parent` · `rank` · `assignee` · `deleted` — independently changing fields merge
//! cleanly under plain git). TCK-0129 dropped the volatile `modified:` and
//! `revision:` lines (database state; the importer tolerates and drops
//! them in old files, and `ticket sync` rewrites clean old-layout files
//! once — [`import::frontmatter_outdated`]). Flow-style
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
//! per-column board order is each ticket's own `rank:` line (TCK-0133,
//! [`rank_line`]); the project-level `_board.md` TCK-0080 generated is
//! retired (see [`board`]). `blocked-by` is never
//! written (derived on read, SPEC §4.4). `spec.md` is the stored spec
//! bytes verbatim, and so is `report.md` (TCK-z7vr) — which a ticket gets
//! with its first report ([`report_expected`]); `questions.md` is a generated read-only view (Q-034)
//! that renders the real per-question sections since TCK-0015 — a
//! ticket with NO questions keeps the exact pre-TCK-0015 placeholder
//! bytes (`# Questions` + `_None._`), so every existing mirror hash and
//! audit stays valid. Comments and questions travel as `discussion.jsonl`
//! (TCK-0131, [`discussion`]): an append-only event log judged by its
//! event SET, not by this guard — it is deliberately not in
//! [`MIRROR_FILES`]. TCK-h33c: `questions.md` is local to each clone
//! (the task-dir `.gitignore` block `ticket init` maintains), so only this
//! clone ever writes it; absent is normal and quietly regenerated, never
//! `missing` or a deleted-file conflict.
//!
//! ## Rename semantics
//!
//! A rename triggers only when the new title's slug differs from the
//! current directory's slug part. Sequence: move the directory (a plain
//! atomic `fs::rename`, git repo or not — TCK-0136 dropped `git mv`, so a
//! rename never touches a git index; git's rename detection pairs the
//! paths at `git add -A`/commit time), drop the `mirror_state` rows under
//! the old prefix,
//! then render and write the files into the new path. A target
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
pub mod checkout;
pub mod duplicates;
pub mod eventlog;
pub mod git;
pub mod import;
pub mod lock;
pub mod merge;
pub mod purged;
pub mod themes;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use tempfile::Builder as TempFileBuilder;

use crate::clock::now_utc;
use crate::error::{ErrorKind, TicketError};
use crate::hashes::file_hash;
use crate::model::{MirrorState, Ticket};
use crate::project::resolution::ResolvedProject;
use crate::render;
use crate::store::{ContentTarget, QuestionFilter, QuestionView};

pub use crate::asset_log::ASSET_LOG;
pub use crate::discussion::DISCUSSION_LOG;
pub use board::{board_rel_path, BoardRetirement, BOARD_FILE};
pub use duplicates::{duplicate_ids, duplicate_of, ensure_unique_dir, DuplicateId};
pub use eventlog::{is_event_log, EVENT_LOGS};
pub use import::{conflict_warning, AdoptionNote, ConflictRecord, ImportNote};

/// Line 1 of every generated `questions.md` (spec-exact, Q-034).
pub const QUESTIONS_HEADER: &str = "<!-- generated by ticket; edits are not imported -->";

pub use crate::consts::QUESTIONS_MD;

/// The per-ticket status history file (TCK-0130): one `status@timestamp`
/// line per entry, merged by git's built-in `merge=union` (the committed
/// `.gitattributes` block, [`crate::project::gitattributes`]).
pub const HISTORY_LOG: &str = "history.log";

/// The implementation report's file (TCK-z7vr).
pub const REPORT_MD: &str = "report.md";

/// The files of one ticket's mirror directory, in logical order — the
/// unit the drift guard, the sync audit and repair all iterate. Since
/// TCK-0130 `history.log` is the fourth and since TCK-z7vr `report.md` the
/// fifth (last, so the earlier ones keep their indices). Both are OPTIONAL
/// per ticket: absent with no recorded hash is normal, never "missing",
/// while the ticket's history ([`history_log_expected`]) or report is empty.
pub const MIRROR_FILES: [&str; 5] = ["ticket.md", "spec.md", QUESTIONS_MD, HISTORY_LOG, REPORT_MD];

/// The mirror files that hold one whole document, each importing on its own.
pub const DOCUMENT_FILES: [(&str, ContentTarget); 2] = [
    ("spec.md", ContentTarget::Spec),
    (REPORT_MD, ContentTarget::Report),
];

/// The document a mirror file holds whole, if it is a [`DOCUMENT_FILES`] one.
pub(crate) fn document_target(name: &str) -> Option<ContentTarget> {
    DOCUMENT_FILES
        .iter()
        .find(|(file, _)| *file == name)
        .map(|(_, target)| *target)
}

/// Is the `mirror_state` row at `path` the ticket's own file `name`? Not an
/// asset that happens to have that name (`…/assets/report.md`).
pub(crate) fn is_ticket_file(path: &str, name: &str) -> bool {
    path.strip_suffix(name)
        .and_then(|dir| dir.strip_suffix('/'))
        .is_some_and(|dir| dir.rsplit('/').next() != Some(crate::assets::ASSET_DIR))
}

/// The mirror files whose generations `mirror_history` remembers
/// (TCK-0134): the importable ones. `questions.md` is a generated view
/// (never imported) and the event logs are judged by their event sets.
pub const REGRESSION_TRACKED: [&str; 4] = ["ticket.md", "spec.md", HISTORY_LOG, REPORT_MD];

/// Is `name` a file this ticket's mirror carries? Everything but
/// `history.log` always; the log only while the history is non-empty
/// (TCK-0130 — a legacy ticket with nothing recorded writes no log, as it
/// wrote no `history:` block before).
pub fn history_log_expected(ticket: &Ticket) -> bool {
    !ticket.status_history.is_empty()
}

/// Does the mirror directory `rel_dir` carry a `report.md` (TCK-z7vr)? With a
/// report, or once it had one: a cleared report leaves an empty file, so a
/// pull of the clearing is a change of the file and not its deletion.
pub(crate) fn report_expected(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    states: &[MirrorState],
    rel_dir: &str,
) -> bool {
    !ticket.report.is_empty()
        || states
            .iter()
            .any(|state| is_ticket_file(&state.path, REPORT_MD))
        || resolved.root.join(rel_dir).join(REPORT_MD).exists()
}

/// One ticket's `ticket.md` + `history.log` import unit as read from disk
/// (TCK-0130, see [`import::TicketUnit`]): each side is the file's bytes
/// when it is a present hand edit, the database side otherwise.
pub(crate) struct UnitBytes {
    ticket_md: Vec<u8>,
    ticket_md_drifted: bool,
    log_drifted: Option<Vec<u8>>,
    log_clean: bool,
}

impl UnitBytes {
    /// The borrowed decision input.
    pub(crate) fn view<'a>(&'a self, rel_dir: &'a str) -> import::TicketUnit<'a> {
        import::TicketUnit {
            rel_dir,
            ticket_md: &self.ticket_md,
            ticket_md_drifted: self.ticket_md_drifted,
            log_drifted: self.log_drifted.as_deref(),
            log_clean: self.log_clean,
        }
    }
}

/// Read one ticket's unit from its mirror directory `rel_dir`: classify
/// both files against the ticket's recorded rows (any directory — the
/// content-based rule of [`classify_mirror_file`]) and take disk bytes for
/// the drifted present ones, the database render for the rest.
pub(crate) fn load_ticket_unit(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    rel_dir: &str,
) -> Result<UnitBytes, TicketError> {
    let rel_task = relative_task_dir(resolved)?;
    let states = resolved
        .store
        .mirror_states_with_prefix(&format!("{rel_task}/{}-", ticket.id))?;
    let mirror = TicketMirror {
        rel_task,
        rel_dir: Some(rel_dir.to_string()),
        states,
    };
    let read = |name: &str| -> Result<Option<Vec<u8>>, TicketError> {
        let abs = resolved.root.join(format!("{rel_dir}/{name}"));
        match std::fs::read(&abs) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(TicketError::new(
                ErrorKind::Io,
                format!("cannot read the mirror file {}: {err}", abs.display()),
            )),
        }
    };
    let md_verdict = classify_mirror_file(resolved, &mirror, "ticket.md")?;
    let log_verdict = classify_mirror_file(resolved, &mirror, HISTORY_LOG)?;
    let md_disk = read("ticket.md")?;
    let log_disk = read(HISTORY_LOG)?;
    let (ticket_md, ticket_md_drifted) = match (md_verdict, md_disk) {
        (FileAudit::Drifted, Some(bytes)) => (bytes, true),
        _ => {
            let links = resolved.store.ticket_links(&ticket.id)?;
            (render_ticket_md_links(ticket, &links).into_bytes(), false)
        }
    };
    let (log_drifted, log_clean) = match (log_verdict, log_disk) {
        (FileAudit::Drifted, Some(bytes)) => (Some(bytes), false),
        (FileAudit::Clean, Some(_)) => (None, true),
        _ => (None, false),
    };
    Ok(UnitBytes {
        ticket_md,
        ticket_md_drifted,
        log_drifted,
        log_clean,
    })
}

/// What the database renders right now for one of `ticket`'s
/// regression-tracked files ([`REGRESSION_TRACKED`]); `None` for another
/// name, or a `history.log` an empty history does not carry (TCK-0134).
pub(crate) fn current_render(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    name: &str,
) -> Result<Option<String>, TicketError> {
    Ok(match name {
        "ticket.md" => {
            let links = resolved.store.ticket_links(&ticket.id)?;
            Some(render_ticket_md_links(ticket, &links))
        }
        "spec.md" => Some(render_spec_md(ticket)),
        REPORT_MD => Some(render_report_md(ticket)),
        HISTORY_LOG if history_log_expected(ticket) => Some(render_history_log(ticket)),
        _ => None,
    })
}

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
    /// Informational lines (TCK-0131: a replayed resolve the fold ignored)
    /// — exit-neutral, the notes channel.
    pub notes: Vec<String>,
    /// Needs-attention lines that are not about one file (TCK-0134: the
    /// git pause) — the conflict channel, exit 2; deduplicated by the
    /// command's warning fold.
    pub warnings: Vec<String>,
}

impl RegenReport {
    /// Nothing needs attention (imports are successes, not warnings).
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty() && self.warnings.is_empty()
    }

    /// Fold another pass into this one (link ops regenerate two endpoints;
    /// purge regenerates every survivor — the command reports the union).
    pub fn merge(&mut self, other: &RegenReport) {
        self.written.extend(other.written.iter().cloned());
        self.imported.extend(other.imported.iter().cloned());
        self.conflicts.extend(other.conflicts.iter().cloned());
        self.notes.extend(other.notes.iter().cloned());
        for warning in &other.warnings {
            if !self.warnings.contains(warning) {
                self.warnings.push(warning.clone());
            }
        }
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
    locate_ticket_in(resolved, id, None)
}

/// [`locate_ticket`] with the filesystem fallback served from a pass's
/// [`DirIndex`] (TCK-stcf) instead of a fresh task-dir listing.
pub(crate) fn locate_ticket_in(
    resolved: &ResolvedProject,
    id: &str,
    index: Option<&DirIndex>,
) -> Result<TicketMirror, TicketError> {
    let rel_task = relative_task_dir(resolved)?;
    let owned_prefix = format!("{rel_task}/{id}-");
    let states = resolved.store.mirror_states_with_prefix(&owned_prefix)?;
    let rel_dir = state_dir_of(&states)
        .filter(|dir| live_dir(&resolved.root, dir))
        .map(|dir| dir.to_string_lossy().into_owned());
    let rel_dir = match rel_dir {
        Some(dir) => Some(dir),
        None => {
            let found = match index {
                Some(index) => index.owned(id),
                None => scan_owned_dirs(resolved, &rel_task, id)?,
            };
            found
                .into_iter()
                .map(|name| format!("{rel_task}/{name}"))
                .find(|dir| live_dir(&resolved.root, Path::new(dir)))
        }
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
/// fallback). TCK-stcf: the groups are keyed by directory NAME in a
/// sorted map, so each id finds its `<ID>-*` groups by one range lookup
/// (was: every id filtered every group, O(tickets × dirs)), and the
/// fallback lists the task dir at most once ([`DirIndex`]) instead of
/// once per miss.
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
    let mut by_dir: BTreeMap<String, Vec<MirrorState>> = BTreeMap::new();
    for state in resolved.store.mirror_states()? {
        if let Some(rest) = state.path.strip_prefix(&task_prefix) {
            if let Some(top) = rest.split('/').next() {
                let top = top.to_string();
                by_dir.entry(top).or_default().push(state);
            }
        }
    }
    let mut index: Option<DirIndex> = None;
    let mut located = HashMap::with_capacity(ids.len());
    for id in ids {
        let owned = format!("{id}-");
        let mut states: Vec<MirrorState> = by_dir
            .range::<str, _>((
                std::ops::Bound::Included(owned.as_str()),
                std::ops::Bound::Unbounded,
            ))
            .take_while(|(name, _)| name.starts_with(&owned))
            .flat_map(|(_, rows)| rows.iter().cloned())
            .collect();
        states.sort_by(|a, b| a.path.cmp(&b.path));
        let rel_dir = state_dir_of(&states)
            .filter(|dir| live_dir(&resolved.root, dir))
            .map(|dir| dir.to_string_lossy().into_owned());
        let rel_dir = match rel_dir {
            Some(dir) => Some(dir),
            None => {
                if index.is_none() {
                    index = Some(DirIndex::build(resolved, &rel_task)?);
                }
                index.as_ref().and_then(|index| {
                    index
                        .owned(id)
                        .into_iter()
                        .map(|name| format!("{rel_task}/{name}"))
                        .find(|dir| live_dir(&resolved.root, Path::new(dir)))
                })
            }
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
/// drifted `ticket.md`, `spec.md` or `report.md` into an import or a conflict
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
    let recorded: Vec<&str> = mirror
        .states
        .iter()
        .filter(|state| is_ticket_file(&state.path, name))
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
            if recorded.is_empty() || name == QUESTIONS_MD {
                // TCK-h33c: the question view is local and git-ignored — a
                // fresh clone, a worktree or a pull of the untrack commit
                // has none, recorded row or not. Absent is always safe to
                // regenerate (it is never imported, so nothing is lost).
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
/// written to the parent's file. A thin wrapper over
/// [`render_ticket_md_fields`] (TCK-0135: the merge driver renders through
/// the same function).
pub fn render_ticket_md_with_parent(
    ticket: &Ticket,
    blocks: &[String],
    related: &[String],
    parent: Option<&str>,
) -> String {
    render_ticket_md_fields(&TicketMdFields::from_ticket(
        ticket, blocks, related, parent,
    ))
}

/// The `ticket.md` FILE view (TCK-0135): exactly the values the file
/// carries — the frontmatter fields plus the canonical description —
/// built from a database row ([`TicketMdFields::from_ticket`]) or from a
/// merged parse (`mirror::merge`). One renderer serves both, so the merge
/// driver's output is byte-identical to a regeneration of the same values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketMdFields {
    pub id: String,
    pub was: Option<String>,
    pub title: String,
    pub status: String,
    pub closed: Option<String>,
    pub status_changed: String,
    pub theme: Option<String>,
    pub release: Option<i64>,
    pub created: String,
    pub blocks: Vec<String>,
    pub related: Vec<String>,
    pub parent: Option<String>,
    /// The `rank:` value (bare when `None`; [`rank_value`]).
    pub rank: Option<i64>,
    /// TCK-0137: the `assignee:` line (omitted when `None`).
    pub assignee: Option<String>,
    pub deleted: Option<String>,
    /// Canonical description bytes (`hashes::canonicalize_document`).
    pub description: String,
}

/// The frontmatter field groups of `ticket.md`, in render order (TCK-0129:
/// one blank line between groups). The merge driver conflicts per group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FieldGroup {
    Identity,
    Title,
    Status,
    Theme,
    Release,
    Created,
    Blocks,
    Related,
    Parent,
    Rank,
    Assignee,
    Deleted,
}

impl FieldGroup {
    /// Every group, in render order.
    pub const ALL: [FieldGroup; 12] = [
        FieldGroup::Identity,
        FieldGroup::Title,
        FieldGroup::Status,
        FieldGroup::Theme,
        FieldGroup::Release,
        FieldGroup::Created,
        FieldGroup::Blocks,
        FieldGroup::Related,
        FieldGroup::Parent,
        FieldGroup::Rank,
        FieldGroup::Assignee,
        FieldGroup::Deleted,
    ];

    /// The group's name in messages (its first key).
    pub fn name(self) -> &'static str {
        match self {
            FieldGroup::Identity => "id/was",
            FieldGroup::Title => "title",
            FieldGroup::Status => "status",
            FieldGroup::Theme => "theme",
            FieldGroup::Release => "release",
            FieldGroup::Created => "created",
            FieldGroup::Blocks => "blocks",
            FieldGroup::Related => "related",
            FieldGroup::Parent => "parent",
            FieldGroup::Rank => "rank",
            FieldGroup::Assignee => "assignee",
            FieldGroup::Deleted => "deleted",
        }
    }
}

impl TicketMdFields {
    /// The file view of a database row and its stored links.
    pub fn from_ticket(
        ticket: &Ticket,
        blocks: &[String],
        related: &[String],
        parent: Option<&str>,
    ) -> TicketMdFields {
        TicketMdFields {
            id: ticket.id.clone(),
            was: ticket.was.clone(),
            title: ticket.title.clone(),
            status: ticket.status.clone(),
            closed: ticket.closed_at.clone(),
            status_changed: ticket.status_changed_at.clone(),
            theme: ticket.theme.clone(),
            release: ticket.release,
            created: ticket.created_at.clone(),
            blocks: blocks.to_vec(),
            related: related.to_vec(),
            parent: parent.map(str::to_string),
            rank: rank_value(ticket),
            assignee: ticket.assignee.clone(),
            deleted: ticket.deleted_at.clone(),
            description: ticket.description.clone(),
        }
    }

    /// One group's rendered lines (each `\n`-terminated); empty when the
    /// group has nothing to write (`deleted` on a live ticket).
    pub fn group(&self, group: FieldGroup) -> String {
        match group {
            // id · was. TCK-0128: the legacy id a migrated ticket carried
            // (`ticket_aliases`) — only when an alias exists; DB-owned and
            // not revision-covered; never changes after the migration.
            FieldGroup::Identity => {
                let mut identity = format!("id: {}\n", yaml_scalar(&self.id));
                if let Some(was) = &self.was {
                    identity.push_str(&format!("was: {}\n", yaml_scalar(was)));
                }
                identity
            }
            FieldGroup::Title => format!("title: {}\n", yaml_scalar(&self.title)),
            // status · closed · status_changed: every status change moves
            // them together. TCK-0108: `status_changed` (when the ticket
            // entered its current status) is mirrored so the
            // time-in-status survives git round-trips (q-000028).
            // TCK-0118's `history:` block moved to `history.log`
            // (TCK-0130, [`render_history_log`]): both clones appending to
            // the block conflicted in git; the log merges with
            // `merge=union`.
            FieldGroup::Status => {
                let mut status = format!("status: {}\n", yaml_scalar(&self.status));
                status.push_str(&optional_text("closed", &self.closed));
                status.push_str(&format!(
                    "status_changed: {}\n",
                    yaml_scalar(&self.status_changed)
                ));
                status
            }
            FieldGroup::Theme => optional_text("theme", &self.theme),
            FieldGroup::Release => match self.release {
                Some(release) => format!("release: {release}\n"),
                None => "release:\n".to_string(),
            },
            // The `priority:` line TCK-0041 added is gone (TCK-0080
            // removed the field); the importer tolerates-and-drops it in
            // old files.
            FieldGroup::Created => format!("created: {}\n", yaml_scalar(&self.created)),
            FieldGroup::Blocks => flow_list("blocks", &self.blocks),
            FieldGroup::Related => flow_list("related", &self.related),
            FieldGroup::Parent => optional_text("parent", &self.parent),
            // TCK-0133: the board rank — its own group, so a drag never
            // shares a hunk with another field (and two clones dragging
            // different cards touch different files).
            FieldGroup::Rank => match self.rank {
                Some(value) => format!("rank: {value}\n"),
                None => "rank:\n".to_string(),
            },
            // TCK-0137: who holds the ticket — its own group (a claim
            // changes the status group AND this one; two clones claiming
            // one ticket conflict here, deliberately). Omitted when
            // unassigned (the `history:` precedent): no existing file
            // changes bytes.
            FieldGroup::Assignee => match &self.assignee {
                Some(assignee) => format!("assignee: {}\n", yaml_scalar(assignee)),
                None => String::new(),
            },
            // Tombstone marker, present only when soft-deleted (soft delete
            // keeps the directory; SPEC §5.2/TCK-0010 spec "Edge cases").
            FieldGroup::Deleted => match &self.deleted {
                Some(deleted) => format!("deleted: {}\n", yaml_scalar(deleted)),
                None => String::new(),
            },
        }
    }
}

/// Render `ticket.md` from its file view (the one `ticket.md` renderer).
pub fn render_ticket_md_fields(fields: &TicketMdFields) -> String {
    let groups: Vec<String> = FieldGroup::ALL
        .iter()
        .map(|group| fields.group(*group))
        .collect();
    assemble_ticket_md(&groups, &fields.description)
}

/// Assemble rendered frontmatter groups and a canonical description into
/// `ticket.md` bytes (shared with the merge driver, whose conflicted
/// groups arrive as marker blocks).
pub(crate) fn assemble_ticket_md(groups: &[String], description: &str) -> String {
    // TCK-0129: the frontmatter is a sequence of field GROUPS separated by
    // one blank line. git merges touching hunks as one conflict, so fields
    // that change independently sit in separate groups (two clones editing
    // `title:` and `status:` merge cleanly with plain git); fields that
    // always move together share one (`status`/`closed`/`status_changed`).
    // An absent optional field contributes nothing, and an empty group is
    // skipped whole (no doubled blank line). New fields (TCK-0133 `rank`,
    // TCK-0137 `assignee`) are one more [`FieldGroup`] in order. The
    // volatile `modified:` and `revision:` lines are gone: both stay
    // database state (`task <ID>` and `--json` still show them), so a
    // write that carries nothing shareable — a comment, a question —
    // leaves the file's bytes alone (a rank drag rewrites the `rank:`
    // group only, TCK-0133).
    let mut out = String::from("---\n");
    let mut first = true;
    for group in groups.iter().filter(|group| !group.is_empty()) {
        if !first {
            out.push('\n');
        }
        out.push_str(group);
        first = false;
    }
    // TCK-0040: the separator blank line only ever precedes content — an
    // empty description must not leave it behind as a trailing blank line
    // at EOF (`git diff --check`: "new blank line at EOF"). A non-empty
    // description is canonical (exactly one trailing LF, hashes.rs), so the
    // body form below already ends the file on a single terminator.
    if description.is_empty() {
        out.push_str("---\n\n# Description\n");
    } else {
        out.push_str("---\n\n# Description\n\n");
        out.push_str(description);
    }
    out
}

/// The `ticket.md` `rank:` line (TCK-0133): the board rank's numeric
/// value (`rank::parse` of the fixed-width key — key `000000131072` is
/// `rank: 131072`; the padded string would need YAML quoting and an
/// integer hand-edits easily). Bare `rank:` when the ticket carries no
/// valid key or sits in a closed status (closed columns carry no order,
/// q-000019). Not revision-covered (`hashes.rs`): every rank write
/// regenerates the file in the same command instead.
pub fn rank_line(ticket: &Ticket) -> String {
    match rank_value(ticket) {
        Some(value) => format!("rank: {value}\n"),
        None => "rank:\n".to_string(),
    }
}

/// The value [`rank_line`] writes: `None` for a missing/invalid key or a
/// closed status.
pub fn rank_value(ticket: &Ticket) -> Option<i64> {
    let open = crate::model::TicketStatus::parse(&ticket.status).is_some_and(|s| !s.is_closed());
    crate::store::rank::parse(ticket.card_rank.as_deref()).filter(|_| open)
}

/// Render `history.log` (TCK-0130): one [`StatusEntry::token`] per line,
/// oldest first, each ending in `\n` — no header, no comments, so git's
/// `merge=union` of two appends is again a valid log. The database holds
/// the folded form ([`crate::model::fold_status_history`]), so the render
/// is the fold's fixed point. Empty for an empty history (the file is
/// then not written — [`history_log_expected`]).
///
/// [`StatusEntry::token`]: crate::model::StatusEntry::token
pub fn render_history_log(ticket: &Ticket) -> String {
    ticket
        .status_history
        .iter()
        .map(|entry| format!("{}\n", entry.token()))
        .collect()
}

/// Render `spec.md`: the stored spec bytes verbatim (what `spec get`
/// returns is what is on disk — no frontmatter, no heading injection).
pub fn render_spec_md(ticket: &Ticket) -> String {
    ticket.spec.clone()
}

/// Render `report.md` (TCK-z7vr): the stored report bytes verbatim.
pub fn render_report_md(ticket: &Ticket) -> String {
    ticket.report.clone()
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
/// otherwise (`'` doubled) — double-quoted with `\uXXXX` escapes when
/// the value holds a control char or a YAML 1.1 line break. Plain values are exactly the SPEC §5.2
/// example's rendering; quoting fires for any value a YAML parser could
/// not round-trip as the same plain STRING — a `": "` interior or trailing
/// `:` (mapping/value indicators), indicator characters, leading/trailing
/// or absent characters, and values that would resolve to a non-string
/// scalar type (numbers, booleans, null — see [`plain_safe`]).
fn yaml_scalar(value: &str) -> String {
    if plain_safe(value) {
        value.to_string()
    } else if value.chars().any(yaml_break_or_control) {
        // TCK-w7ea: a single-quoted scalar FOLDS line breaks, and the YAML
        // 1.1 parser counts U+0085/U+2028/U+2029 as breaks — `' a\u{2028}'`
        // read back with its space eaten. Double quotes with escapes are
        // exact for every char.
        let mut out = String::from("\"");
        for ch in value.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                ch if yaml_break_or_control(ch) => {
                    out.push_str(&format!("\\u{:04X}", u32::from(ch)));
                }
                ch => out.push(ch),
            }
        }
        out.push('"');
        out
    } else {
        format!("'{}'", value.replace('\'', "''"))
    }
}

/// A char a single-quoted YAML scalar cannot carry verbatim: a control
/// character or a YAML 1.1 line break (NEL, LINE/PARAGRAPH SEPARATOR).
fn yaml_break_or_control(ch: char) -> bool {
    ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}')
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
    let _lock = lock::acquire(resolved)?;
    regenerate_ticket_impl(resolved, id, true, None)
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
/// first and only regenerates when a PRESENT `ticket.md`, `spec.md`,
/// `report.md` or `history.log` is hand-edited (a `questions.md` edit or a deleted file is a conflict the
/// command's own post-op regeneration reports — this pass has nothing to
/// import). Returns the report for the command's notes/warnings channels.
pub fn import_pass(resolved: &ResolvedProject, id: &str) -> Result<RegenReport, TicketError> {
    let _lock = lock::acquire(resolved)?;
    // TCK-0134: git moved the mirror under the database (a checkout, a
    // pull)? The pre-flight imports and adopts — or pauses auto-import.
    let mut report = checkout::preflight(resolved)?;
    let paused = checkout::active_pause(resolved)?.is_some();
    // TCK-0103: two directories carrying this id are two tickets the
    // engine cannot tell apart — import from neither, reconcile neither's
    // assets; the duplicate records ride the command's conflict channel.
    if let Some(duplicate) = duplicates::duplicate_of(resolved, id)? {
        let db_rev = resolved
            .store
            .get_ticket(id)?
            .map(|ticket| ticket.revision)
            .unwrap_or_default();
        report
            .conflicts
            .extend(duplicate.records(resolved, &db_rev));
        return Ok(report);
    }
    let mirror = locate_ticket(resolved, id)?;
    if let Some(rel_dir) = &mirror.rel_dir {
        let importable = REGRESSION_TRACKED.iter().any(|name| {
            classify_mirror_file(resolved, &mirror, name)
                .is_ok_and(|state| state == FileAudit::Drifted)
                && resolved.root.join(format!("{rel_dir}/{name}")).exists()
            // TCK-0131/5yyv: pulled discussion and asset events replay before
            // the op acts (a broken log reports its conflict through the same
            // pass).
        }) || eventlog::classify::<crate::discussion::Op>(resolved, &mirror, id)?
            .needs_import()
            || eventlog::classify::<crate::asset_log::Op>(resolved, &mirror, id)?.needs_import();
        if importable {
            // While paused, the guard inside holds the drift as conflicts.
            report.merge(&regenerate_ticket_impl(resolved, id, true, None)?);
            if !paused {
                // TCK-0086: the early return still owes the asset
                // reconcile — hand edits and asset drift can coexist.
                report.merge(&assets::reconcile_ticket(resolved, id)?);
            }
            return Ok(report);
        }
    }
    // TCK-0086: the asset reconcile — adopt orphan files, import byte
    // drift, finish removal crash windows, and raise missing-file
    // conflicts. Bookkeeping writes only (no `modified_at` bumps).
    // TCK-0134: not while the git pause holds auto-import.
    if !paused {
        report.merge(&assets::reconcile_ticket(resolved, id)?);
    }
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
    let _lock = lock::acquire(resolved)?;
    regenerate_ticket_impl(resolved, id, false, None)
}

/// [`regenerate_ticket_forced`] inside an adoption pass (TCK-stcf): the
/// owned-directory scan is served from the pass's [`DirIndex`], which the
/// regeneration keeps current when it renames or creates the ticket's
/// directory.
pub(crate) fn regenerate_ticket_forced_in(
    resolved: &ResolvedProject,
    id: &str,
    index: &mut DirIndex,
) -> Result<RegenReport, TicketError> {
    let _lock = lock::acquire(resolved)?;
    regenerate_ticket_impl(resolved, id, false, Some(index))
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
    let _lock = lock::acquire(resolved)?;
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
        REPORT_MD => render_report_md(&ticket),
        "questions.md" => render_questions_md(&ticket.id, &questions_for_render(resolved, id)?),
        HISTORY_LOG if !history_log_expected(&ticket) => {
            // TCK-0130: an empty history has no log — the database side of
            // a log conflict on a legacy ticket is "no file".
            let rel_path = format!("{rel_dir}/{name}");
            match std::fs::remove_file(resolved.root.join(&rel_path)) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    return Err(TicketError::new(
                        ErrorKind::Io,
                        format!("cannot remove the mirror file {rel_path}: {err}"),
                    ))
                }
            }
            resolved.store.mirror_delete_path(&rel_path)?;
            return Ok(rel_path);
        }
        HISTORY_LOG => render_history_log(&ticket),
        // TCK-0131: the whole log from the database (keep-db's landing).
        log if is_event_log(log) => {
            return eventlog::write_forced_named(resolved, &rel_dir, &ticket, log)
        }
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
    mut index: Option<&mut DirIndex>,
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
    // TCK-stcf: an adoption pass serves the scan from its one listing.
    let found = match index.as_deref() {
        Some(index) => index.owned(id),
        None => scan_owned_dirs(resolved, &rel_task, id)?,
    };
    // TCK-h33c: a directory left holding only our git-ignored view (git
    // moved or deleted every tracked file around it) is not the ticket's
    // directory — it is swept below.
    let (found, husks): (Vec<String>, Vec<String>) = found
        .into_iter()
        .partition(|name| !is_view_husk(&resolved.root.join(&rel_task).join(name)));
    if let Some(duplicate) = duplicates::from_owned_dirs(resolved, &rel_task, id, found.clone())? {
        return Ok(RegenReport {
            conflicts: duplicate.records(resolved, &ticket.revision),
            ..RegenReport::default()
        });
    }
    let owned_prefix = format!("{rel_task}/{id}-");
    let states = resolved.store.mirror_states_with_prefix(&owned_prefix)?;
    let mut current = state_dir_of(&states).filter(|dir| live_dir(&resolved.root, dir));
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

    // The guard's import arm (TCK-0017): a drifted, PRESENT ticket.md,
    // spec.md or report.md is imported when the DB has not moved since generation —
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
    let mut touched: Vec<String> = Vec::new();
    // TCK-0134: the git pause — every guarded regeneration carries its
    // warning, and its import arms hold drift as `paused:` conflicts.
    let pause = if guard {
        checkout::active_pause(resolved)?
    } else {
        None
    };
    let hold_reason = pause.as_ref().map(checkout::Pause::conflict_reason);
    if let Some(pause) = &pause {
        report.warnings.push(pause.warning());
    }
    // The files this pass imported (a held ticket writes only these).
    let mut imported_names: Vec<&'static str> = Vec::new();
    if let (true, Some(current_dir)) = (guard, &current) {
        let current_rel = current_dir.to_string_lossy().into_owned();
        let base_revision = ticket.revision.clone();
        let mirror = TicketMirror {
            rel_task: rel_task.clone(),
            rel_dir: Some(current_rel.clone()),
            states: states.clone(),
        };
        // TCK-0130: `ticket.md` and `history.log` import as ONE unit
        // (either drifted → one decision over both); each document alone.
        let mut unit_drift = false;
        let mut document_drift: Vec<&'static str> = Vec::new();
        for name in MIRROR_FILES {
            if classify_mirror_file(resolved, &mirror, name)? != FileAudit::Drifted {
                continue;
            }
            let rel_path = format!("{current_rel}/{name}");
            let abs = resolved.root.join(&rel_path);
            if !abs.exists() {
                // Deleted externally while we still hold its hash — the
                // named conflict case TCK-0018 owns (never resurrect).
                // TCK-z7vr: while paused it is held like any other drift —
                // a branch from before the ticket's report has no report.md,
                // and that may be all that differs.
                report.conflicts.push(ConflictRecord {
                    path: rel_path,
                    file_hash: import::recorded_hash(&mirror, name),
                    db_rev: ticket.revision.clone(),
                    reason: hold_reason.clone().unwrap_or_else(|| {
                        "deleted while its generated hash is recorded — never resurrected; \
                         --keep-db regenerates it"
                            .to_string()
                    }),
                    duplicate: None,
                    regressed: None,
                });
                blocked.push(name);
                continue;
            }
            match name {
                QUESTIONS_MD => {
                    let bytes = std::fs::read(&abs).map_err(|err| {
                        TicketError::new(
                            ErrorKind::Io,
                            format!("cannot read the mirror file {rel_path}: {err}"),
                        )
                    })?;
                    // TCK-h33c: the view is git-ignored, so no other
                    // clone's render arrives here — present bytes we did
                    // not generate are a local hand edit (Q-034).
                    if let Some(reason) = &hold_reason {
                        report.conflicts.push(ConflictRecord {
                            path: rel_path,
                            file_hash: file_hash(&bytes),
                            db_rev: ticket.revision.clone(),
                            reason: reason.clone(),
                            duplicate: None,
                            regressed: None,
                        });
                        blocked.push(name);
                        continue;
                    }
                    report.conflicts.push(ConflictRecord {
                        path: rel_path,
                        file_hash: file_hash(&bytes),
                        db_rev: ticket.revision.clone(),
                        reason: "questions.md is a generated read-only view — edits are never \
                                 imported (Q-034)"
                            .to_string(),
                        duplicate: None,
                        regressed: None,
                    });
                    blocked.push(name);
                }
                name if document_target(name).is_some() => document_drift.push(name),
                _ => unit_drift = true,
            }
        }
        if unit_drift {
            let unit = load_ticket_unit(resolved, &ticket, &current_rel)?;
            let view = unit.view(&current_rel);
            match import::import_ticket_unit(
                resolved,
                &ticket,
                &states,
                &view,
                &base_revision,
                hold_reason.as_deref(),
            )? {
                import::UnitOutcome::Imported(mut note) => {
                    imported_names.extend(["ticket.md", HISTORY_LOG]);
                    // TCK-0132: a changed `related` edge renders on the other
                    // endpoint too — regenerated after this ticket's writes.
                    touched.append(&mut note.touched);
                    report.notes.append(&mut note.notes);
                    report.imported.push(note);
                    // The DB absorbed the edit: re-read for the renders.
                    ticket = resolved
                        .store
                        .get_ticket(id)?
                        .ok_or_else(|| not_found(resolved, id))?;
                    links = resolved.store.ticket_links(id)?;
                    generated_at = now_utc();
                }
                import::UnitOutcome::Conflict(records) => {
                    for record in records {
                        if record.path.ends_with("/ticket.md") {
                            blocked.push("ticket.md");
                        } else {
                            blocked.push(HISTORY_LOG);
                        }
                        report.conflicts.push(record);
                    }
                }
            }
        }
        for name in document_drift {
            match import::import_drifted_file(
                resolved,
                &ticket,
                &states,
                &current_rel,
                name,
                &base_revision,
                hold_reason.as_deref(),
            )? {
                import::ImportOutcome::Imported(note) => {
                    imported_names.push(name);
                    report.imported.push(note);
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

    // TCK-0131: the event logs replay AFTER the documents (a comment
    // anchored to a pulled document then lands exactly) and BEFORE the
    // renders (questions.md must show replayed questions). Forced mode
    // (adoption) replays too — a fresh clone's discussion and assets arrive
    // here. A log that does not parse (or collides) is a conflict: never
    // written.
    // TCK-0134: a regressed file (or drift the pause holds) keeps its
    // whole ticket as it is — no directory rename, no stale-row cleanup,
    // no log replay or append, no rewrite of any file this pass did
    // not import — so a checkout of an older branch is never dirtied and
    // checking the newer branch back out finds every file clean.
    let hold = report.conflicts.iter().any(ConflictRecord::holds);
    let log_hold = hold || pause.is_some();
    let (mut discussion_blocked, mut assets_blocked) = (log_hold, log_hold);
    if let (false, Some(current_dir)) = (log_hold, &current) {
        let current_rel = current_dir.to_string_lossy().into_owned();
        discussion_blocked =
            import_log::<crate::discussion::Op>(resolved, &mut ticket, &current_rel, &mut report)?;
        assets_blocked =
            import_log::<crate::asset_log::Op>(resolved, &mut ticket, &current_rel, &mut report)?;
    }
    let questions = questions_for_render(resolved, id)?;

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
    let mut target_rel = PathBuf::from(format!("{rel_task}/{target_name}"));
    if let (true, Some(current_dir)) = (hold, &current) {
        target_rel = current_dir.clone();
    }

    // Move the directory first, then write the renders into their final
    // paths (writing before the move would make the move fail:
    // `fs::rename` cannot move onto an existing non-empty directory).
    // The rename happens even under a conflict (journal decision: the
    // guard protects file content, the directory name is bookkeeping).
    if let Some(current_dir) = &current {
        if current_dir != &target_rel {
            rename_dir(resolved, current_dir, &target_rel)?;
            if let Some(index) = index.as_deref_mut() {
                index.remove_path(current_dir);
            }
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
        .filter(|dir| dir != &target_dir && !hold)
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
    // TCK-stcf: the pass's listing follows the rename / creation (only
    // this ticket's own entry moves — every adopted id is distinct).
    if let Some(index) = index.as_deref_mut() {
        index.insert_path(&target_rel);
    }

    let rel_dir = target_dir;
    // TCK-0130: the log lands right after ticket.md (the two move
    // together; the crash window between them leaves a clean-but-stale log
    // the next sync's catch-up rewrites) — and only while the history is
    // non-empty (a legacy ticket writes no log).
    let mut files: Vec<(&'static str, String)> =
        vec![("ticket.md", render_ticket_md_links(&ticket, &links))];
    if history_log_expected(&ticket) {
        files.push((HISTORY_LOG, render_history_log(&ticket)));
    }
    files.push(("spec.md", render_spec_md(&ticket)));
    if report_expected(resolved, &ticket, &states, &rel_dir) {
        files.push((REPORT_MD, render_report_md(&ticket)));
    }
    files.push(("questions.md", render_questions_md(&ticket.id, &questions)));
    // TCK-0130: an empty history carries no log. One still on disk (and
    // not a blocked conflict) is ours to drop — clean bytes we generated
    // before the history was emptied, or a hand edit this pass already
    // folded (to nothing) — so the audit never sees it as stale forever.
    if hold {
        files.retain(|(name, _)| imported_names.contains(name));
    }
    if !history_log_expected(&ticket) && !blocked.contains(&HISTORY_LOG) && !hold {
        let rel_path = format!("{rel_dir}/{HISTORY_LOG}");
        match std::fs::remove_file(resolved.root.join(&rel_path)) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(TicketError::new(
                    ErrorKind::Io,
                    format!("cannot remove the mirror file {rel_path}: {err}"),
                ))
            }
        }
        resolved.store.mirror_delete_path(&rel_path)?;
    }
    for (name, content) in &files {
        let rel_path = format!("{rel_dir}/{name}");
        // The guard's skip arm: a conflicted file keeps its bytes (the
        // conflict record already names it). An imported file is writable
        // — the whole point is that this render converges it.
        if blocked.contains(name) {
            continue;
        }
        // TCK-stcf: an adoption pass (a fresh clone's canonical files)
        // leaves a file that already holds exactly the render untouched —
        // the same bytes on disk either way — and only records it. A
        // fresh-database adopt-all was dominated by rewriting identical
        // files (temp file + rename per file).
        let unchanged = index.is_some()
            && std::fs::read(resolved.root.join(&rel_path))
                .is_ok_and(|disk| disk == content.as_bytes());
        if unchanged {
            record_mirror_file(
                resolved,
                &rel_dir,
                name,
                content.as_bytes(),
                &ticket.revision,
                &generated_at,
            )?;
        } else {
            write_mirror_file(
                resolved,
                &rel_dir,
                name,
                content.as_bytes(),
                &ticket.revision,
                &generated_at,
            )?;
        }
        report.written.push(rel_path);
    }
    // TCK-h33c: sweep the leftover view-only directories (a hand-edited
    // view is archived first — never silently destroyed). Not while the
    // ticket is held: a held ticket keeps everything as it is.
    if !hold {
        for name in &husks {
            let husk_rel = format!("{rel_task}/{name}");
            remove_view_husk(resolved, id, &husk_rel, &states, &mut report)?;
            if let Some(index) = index.as_deref_mut() {
                index.remove_path(Path::new(&husk_rel));
            }
        }
    }
    // TCK-0131: the logs last — the database events one lacks are appended
    // (an absent one written whole); a conflicted log keeps its bytes.
    if !discussion_blocked {
        report
            .written
            .extend(eventlog::write::<crate::discussion::Op>(
                resolved, &rel_dir, &ticket,
            )?);
    }
    if !assets_blocked {
        report
            .written
            .extend(eventlog::write::<crate::asset_log::Op>(
                resolved, &rel_dir, &ticket,
            )?);
    }
    // TCK-0132: the other endpoints of imported `related` changes — guard
    // on (a pulled endpoint imports its own file first; a clean one is
    // regenerated to the new edge set). Converges: a second pass over this
    // ticket finds it clean.
    for other in touched {
        if other != id && resolved.store.get_ticket(&other)?.is_some() {
            report.merge(&regenerate_ticket_impl(
                resolved,
                &other,
                true,
                index.as_deref_mut(),
            )?);
        }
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

/// The ticket's questions (with suggestions), creation order — the render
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
/// present `questions.md` whose current bytes do not match the recorded
/// hash (a local hand edit) is NOT overwritten — a [`ConflictRecord`] lands in [`RegenReport::conflicts`], the command
/// warns and exits 2, and the DB change stays committed. Overwriting the
/// placeholder (or any prior generated view) with the first real render
/// is an ordinary ticket-written change, not drift: `write_mirror_file`
/// records the new hash in the same write, exactly as the journal's
/// pointer requires. TCK-h33c: an absent view (it is git-ignored, so a
/// fresh clone or a pull of the untrack commit has none) is just written.
///
/// A ticket whose whole mirror directory does not exist is left alone (a
/// clean no-op report): question ops never create directories — the next
/// full [`regenerate_ticket`] recreates the mirror wholesale.
pub fn regenerate_questions(
    resolved: &ResolvedProject,
    id: &str,
) -> Result<RegenReport, TicketError> {
    let _lock = lock::acquire(resolved)?;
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
    let rel_path = format!("{rel_dir}/{QUESTIONS_MD}");
    // TCK-h33c: an absent view classifies Missing (it is local, never
    // committed) and is simply written; Drifted is a present local hand
    // edit — Q-034, never overwritten.
    if classify_mirror_file(resolved, &mirror, QUESTIONS_MD)? == FileAudit::Drifted {
        let bytes = std::fs::read(resolved.root.join(&rel_path)).map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot read the mirror file {rel_path}: {err}"),
            )
        })?;
        return Ok(RegenReport {
            conflicts: vec![ConflictRecord {
                path: rel_path,
                file_hash: file_hash(&bytes),
                db_rev: ticket.revision.clone(),
                reason: "questions.md is a generated read-only view — edits are never imported \
                         (Q-034)"
                    .to_string(),
                duplicate: None,
                regressed: None,
            }],
            ..RegenReport::default()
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
        ..RegenReport::default()
    })
}

/// Bring ONE ticket's `discussion.jsonl` up to the database — the
/// comment/question ops' post-commit write (TCK-0131): file events the
/// database lacks are replayed, then the events the file lacks are
/// appended (a new op appends exactly its own line), an absent
/// file is written whole. A file that does not parse is a conflict record
/// (nothing written; the event stays in the database for `--keep-db` or a
/// fixed `--keep-file`). Like [`regenerate_questions`], a ticket without a
/// mirror directory is left alone, and a duplicated id writes nothing.
pub fn regenerate_discussion(
    resolved: &ResolvedProject,
    id: &str,
) -> Result<RegenReport, TicketError> {
    regenerate_log::<crate::discussion::Op>(resolved, id)
}

/// [`regenerate_discussion`] for `assets.jsonl` — the asset ops' post-commit
/// write (TCK-5yyv).
pub fn regenerate_assets(resolved: &ResolvedProject, id: &str) -> Result<RegenReport, TicketError> {
    regenerate_log::<crate::asset_log::Op>(resolved, id)
}

fn regenerate_log<O: eventlog::MirrorLog>(
    resolved: &ResolvedProject,
    id: &str,
) -> Result<RegenReport, TicketError> {
    let _lock = lock::acquire(resolved)?;
    let mut ticket = resolved
        .store
        .get_ticket(id)?
        .ok_or_else(|| not_found(resolved, id))?;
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
    // Replay first (a pulled event the import pass has not seen — a no-op
    // after it ran), then append.
    let mut report = RegenReport::default();
    if !import_log::<O>(resolved, &mut ticket, rel_dir, &mut report)? {
        report.merge(&eventlog::write_checked::<O>(resolved, rel_dir, &ticket)?);
    }
    Ok(report)
}

/// Replay one log's file into the database, re-reading `ticket` when it
/// changed. `true`: the file is a conflict and must not be written.
fn import_log<O: eventlog::MirrorLog>(
    resolved: &ResolvedProject,
    ticket: &mut Ticket,
    rel_dir: &str,
    report: &mut RegenReport,
) -> Result<bool, TicketError> {
    match eventlog::import::<O>(resolved, ticket, rel_dir)? {
        eventlog::LogImport::Nothing => Ok(false),
        eventlog::LogImport::Imported(imported, notes) => {
            report.imported.extend(imported);
            report.notes.extend(notes);
            *ticket = resolved
                .store
                .get_ticket(&ticket.id)?
                .ok_or_else(|| not_found(resolved, &ticket.id))?;
            Ok(false)
        }
        eventlog::LogImport::Conflict(records) => {
            report.conflicts.extend(records);
            Ok(true)
        }
    }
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
    let _lock = lock::acquire(resolved)?;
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
            // TCK-0130: no log for an empty history (nothing is missing).
            HISTORY_LOG if !history_log_expected(&ticket) => continue,
            HISTORY_LOG => render_history_log(&ticket),
            // TCK-z7vr: nor a report.md for an empty report.
            REPORT_MD if ticket.report.is_empty() => continue,
            REPORT_MD => render_report_md(&ticket),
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
    // TCK-0131: an absent log with events in the database is written whole
    // (a deletion cannot remove events); a present one is never touched.
    if eventlog::read::<crate::discussion::Op>(resolved, rel_dir)?.is_none() {
        created.extend(eventlog::write::<crate::discussion::Op>(
            resolved, rel_dir, &ticket,
        )?);
    }
    if eventlog::read::<crate::asset_log::Op>(resolved, rel_dir)?.is_none() {
        created.extend(eventlog::write::<crate::asset_log::Op>(
            resolved, rel_dir, &ticket,
        )?);
    }
    Ok(created)
}

/// Remove the mirror directory of one ticket and its `mirror_state` rows —
/// the purge-only seam (soft delete keeps the mirror). The caller order
/// (TCK-0004) runs the row deletion commit first, so a missing directory
/// or missing rows just means there is nothing to clean.
pub fn purge_ticket(resolved: &ResolvedProject, id: &str) -> Result<(), TicketError> {
    let _lock = lock::acquire(resolved)?;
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
    // TCK-0134: a purged id's earlier generations mean nothing any more.
    resolved.store.mirror_history_delete_ticket(id)?;
    Ok(())
}

/// TCK-h33c: is `abs_dir` a directory left holding nothing but our
/// git-ignored `questions.md`? git moves and deletes only tracked files,
/// so a rename or purge pulled from another clone (or a branch switch)
/// leaves the local view behind in an otherwise vanished directory. Such
/// a husk is not a ticket directory: it never locates, never duplicates
/// an id, and the next regeneration of the ticket sweeps it. The
/// `ticket.md` stat keeps the common case to one syscall.
pub fn is_view_husk(abs_dir: &Path) -> bool {
    if abs_dir.join("ticket.md").exists() {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(abs_dir) else {
        return false;
    };
    let mut view = false;
    for entry in entries.flatten() {
        if entry.file_name() == QUESTIONS_MD {
            view = true;
        } else {
            return false;
        }
    }
    view
}

/// A ticket directory that is really there: present, and not a
/// [view husk](is_view_husk).
fn live_dir(root: &Path, rel_dir: &Path) -> bool {
    let abs = root.join(rel_dir);
    abs.is_dir() && !is_view_husk(&abs)
}

/// Remove one [view husk](is_view_husk) of ticket `id` at `rel_dir`: the
/// view goes (archived to `lost+found` first, with a note, when its bytes
/// match none of the ticket's recorded generations — a hand edit), then
/// the empty directory.
fn remove_view_husk(
    resolved: &ResolvedProject,
    id: &str,
    rel_dir: &str,
    states: &[MirrorState],
    report: &mut RegenReport,
) -> Result<(), TicketError> {
    let rel_path = format!("{rel_dir}/{QUESTIONS_MD}");
    let abs = resolved.root.join(&rel_path);
    let io = |what: &str, path: &Path, err: std::io::Error| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot {what} {}: {err}", path.display()),
        )
    };
    match std::fs::read(&abs) {
        Ok(bytes) => {
            let hash = file_hash(&bytes);
            let suffix = format!("/{QUESTIONS_MD}");
            let ours = states
                .iter()
                .any(|state| state.path.ends_with(&suffix) && state.hash == hash);
            if !ours {
                let archived =
                    crate::sync::resolve::archive_hand_edit(resolved, id, &rel_path, &bytes)?;
                report.notes.push(format!(
                    "{rel_path} was left behind in a directory git moved or deleted — removed \
                     (its unrecognized bytes archived to {archived})"
                ));
            }
            std::fs::remove_file(&abs).map_err(|err| io("remove", &abs, err))?;
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(io("read", &abs, err)),
    }
    let abs_dir = resolved.root.join(rel_dir);
    match std::fs::remove_dir(&abs_dir) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(io("remove the directory", &abs_dir, err)),
    }
    resolved
        .store
        .mirror_delete_prefix(&format!("{rel_dir}/"))?;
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

/// One listing of the task dir's directory names (TCK-stcf), taken under
/// the mirror lock for a whole batch pass (adoption, the `locate_tickets`
/// fallback). [`DirIndex::owned`] answers exactly what [`scan_owned_dirs`]
/// would — the sorted `<ID>-*` directory names — by a range lookup instead
/// of a fresh `read_dir`, which made adopt-all quadratic (ADR 0003). The
/// pass keeps it current for the directories it renames or creates
/// itself.
#[derive(Debug, Default)]
pub(crate) struct DirIndex {
    names: BTreeSet<String>,
}

impl DirIndex {
    /// List the task dir once (a missing task dir is an empty index).
    pub(crate) fn build(resolved: &ResolvedProject, rel_task: &str) -> Result<Self, TicketError> {
        let task_abs = resolved.root.join(rel_task);
        let mut names = BTreeSet::new();
        match std::fs::read_dir(&task_abs) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    // `scan_owned_dirs`' `is_dir` (follows symlinks), with
                    // the dirent type as the cheap common case.
                    let is_dir = match entry.file_type() {
                        Ok(kind) if kind.is_dir() => true,
                        Ok(kind) if kind.is_symlink() => entry.path().is_dir(),
                        Ok(_) => false,
                        Err(_) => entry.path().is_dir(),
                    };
                    if is_dir {
                        names.insert(entry.file_name().to_string_lossy().into_owned());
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
        Ok(DirIndex { names })
    }

    /// The directory names starting with `<id>-`, sorted.
    pub(crate) fn owned(&self, id: &str) -> Vec<String> {
        let prefix = format!("{id}-");
        self.names
            .range::<str, _>((
                std::ops::Bound::Included(prefix.as_str()),
                std::ops::Bound::Unbounded,
            ))
            .take_while(|name| name.starts_with(&prefix))
            .cloned()
            .collect()
    }

    /// Forget the directory at `rel_dir` (project-root relative).
    fn remove_path(&mut self, rel_dir: &Path) {
        if let Some(name) = rel_dir.file_name() {
            self.names.remove(name.to_string_lossy().as_ref());
        }
    }

    /// Record the directory at `rel_dir` (project-root relative).
    fn insert_path(&mut self, rel_dir: &Path) {
        if let Some(name) = rel_dir.file_name() {
            self.names.insert(name.to_string_lossy().into_owned());
        }
    }
}

// --- fresh-DB safety (TCK-0102) ----------------------------------------------------

/// The ticket id a task-dir entry name claims for this project —
/// `<SHORTCODE>-<hash|digits>-…` ([`crate::ids::dir_id`]), the exact
/// shape [`scan_owned_dirs`] matches as `<ID>-`. Anything else is `None`.
pub fn dir_ticket_id<'a>(name: &'a str, shortcode: &str) -> Option<&'a str> {
    crate::ids::dir_id(name, shortcode)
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

/// Move a mirror directory with one atomic `fs::rename` (TCK-0136). No
/// `git mv`, in a git repo or not: concurrent `git mv`s from agent
/// worktrees contended on the main checkout's `index.lock`, and staging
/// renames into a human's index was a surprise. Only the title line of
/// `ticket.md` changes, so git's similarity-based rename detection still
/// records the move as a rename at `git add -A`/commit time.
pub(crate) fn rename_dir(
    resolved: &ResolvedProject,
    old_rel: &Path,
    new_rel: &Path,
) -> Result<(), TicketError> {
    let root = &resolved.root;
    std::fs::rename(root.join(old_rel), root.join(new_rel))?;
    Ok(())
}

/// Atomically write one mirror file and record its state row: a
/// `NamedTempFile` **in the target directory** (same filesystem) is
/// written, then `persist()`ed over the destination — readers observe
/// old-or-new bytes, never a partial file (SPEC §5.2). The
/// `mirror_state` row (full 64-hex [`file_hash`]) is upserted only after
/// the file has landed.
pub(crate) fn write_mirror_file(
    resolved: &ResolvedProject,
    rel_dir: &str,
    name: &str,
    bytes: &[u8],
    ticket_revision: &str,
    generated_at: &str,
) -> Result<(), TicketError> {
    write_mirror_file_unrecorded(resolved, rel_dir, name, bytes)?;
    record_mirror_file(
        resolved,
        rel_dir,
        name,
        bytes,
        ticket_revision,
        generated_at,
    )
}

/// The bookkeeping half of [`write_mirror_file`]: record `bytes` as the
/// generation now at `<rel_dir>/<name>` (the caller guarantees the file
/// holds exactly these bytes).
fn record_mirror_file(
    resolved: &ResolvedProject,
    rel_dir: &str,
    name: &str,
    bytes: &[u8],
    ticket_revision: &str,
    generated_at: &str,
) -> Result<(), TicketError> {
    let rel_path = format!("{rel_dir}/{name}");
    let hash = file_hash(bytes);
    let dir = rel_dir.rsplit('/').next().unwrap_or(rel_dir);
    let owner = dir_ticket_id(dir, &resolved.shortcode);
    // TCK-0116: remember the `parent:` value this ticket.md carries, so a
    // later hand edit is diffed against what was GENERATED, never against
    // a DB-side parent change the file has not caught up with.
    let parent = match (name, owner) {
        ("ticket.md", Some(_)) => import::generated_parent_line(bytes),
        _ => None,
    };
    // TCK-stcf: every row below lands in ONE transaction.
    resolved
        .store
        .mirror_record_generation(&crate::store::GenerationRecord {
            path: &rel_path,
            hash: &hash,
            generated_at,
            ticket_revision,
            // TCK-0134: every generation of an importable file is
            // remembered, so a checkout/stash/reset that puts our OWN
            // older bytes back is told apart from a hand edit (the R1
            // "regressed" rule).
            history: owner
                .filter(|_| REGRESSION_TRACKED.contains(&name))
                .map(|id| (id, name)),
            // TCK-0132: and the `blocks:`/`related:`/`deleted:` lines (link
            // and tombstone ops never move the revision either).
            ticket_md: owner
                .filter(|_| name == "ticket.md")
                .map(|id| (id, parent.as_deref(), import::generated_lines(bytes))),
        })?;
    Ok(())
}

/// The atomic write half of [`write_mirror_file`] without the
/// `mirror_state` row (TCK-0131: `discussion.jsonl` records its hash only
/// when the file holds exactly the database's event set). Both test crash
/// hooks fire here.
pub(crate) fn write_mirror_file_unrecorded(
    resolved: &ResolvedProject,
    rel_dir: &str,
    name: &str,
    bytes: &[u8],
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
