//! `ticket sync` — the mirror convergence engine (TCK-0011 audit +
//! TCK-0017 import/adoption + TCK-0018 conflict resolution, SPEC §5.2.1 +
//! §6). One run:
//!
//! 1. (optional, `--reindex`) rebuilds the FTS index — a pure database
//!    write, never blocked by mirror state;
//! 2. (optional, `--repair`) creates ONLY missing files/directories —
//!    writing a missing file cannot destroy a hand edit (SPEC §5.2.1);
//!    conflicts are resolved only through [`resolve`];
//! 3. **imports**: walks every ticket in scope; a hand-edited
//!    `ticket.md`/`spec.md`/`report.md`/`history.log` (the log imports together with
//!    `ticket.md`, TCK-0130) whose database side has not moved since
//!    generation is imported through the normal mutation helpers (the
//!    guard inside [`mirror::regenerate_ticket`] does the work — the same
//!    single-op path any mutating command takes);
//! 4. **adopts**: a task-dir entry shaped `<ID>-slug` with a `ticket.md`,
//!    no ticket row and no `mirror_state` rows becomes a ticket
//!    (the plan §8 cutover path — works when the whole backlog is
//!    hand-authored; see [`mirror::import`]);
//!    then **catches up the layout** (TCK-0129): a fully clean ticket
//!    whose `ticket.md` predates the current mirror layout (retired
//!    `modified:`/`revision:`/`priority:` lines, or the dense pre-group
//!    frontmatter; TCK-0130: a `history:` block, or a `history.log` that
//!    is absent or behind the database's history) is regenerated once —
//!    guard on, so clean bytes can
//!    never lose a hand edit — and counted as `reformatted`; the
//!    read-only audit reports the pending count as `outdated` (TCK-0133:
//!    also a clean `ticket.md` whose `rank:` line is missing or trails
//!    the database — `import::rank_outdated`); then the one-time
//!    retirement of the TCK-0080 `_board.md` (`mirror::board`);
//! 5. **resolves** (TCK-0018, [`resolve`]): conflicts are recomputed on
//!    demand (never a stored queue) and settled in the journal's cascade —
//!    `--keep-file <path>` force-imports the file side, `--keep-db <path>`
//!    archives the hand edit to `.ticket/lost+found/` and regenerates,
//!    then the TTY picker (diff + prompt) for whatever remains
//!    interactive, and the report's resolve-command listing for the rest;
//! 6. audits what remains — per-file **clean / drifted / missing**
//!    classification, **conflict** records for every un-importable drift
//!    (both sides changed, unparsable/invalid, `questions.md` edits
//!    (Q-034), deleted-with-recorded-hash), and **extra** directories
//!    whose id matches no ticket row at all.
//!
//! **Duplicate ids** (TCK-0103): two or more `<ID>-*` directories carrying
//! one id (two branches allocated it independently; git merged both) are
//! a conflict — one record per directory, one count per id, with or
//! without a ticket row. Neither directory is classified, imported,
//! adopted, repaired or reconciled while it stands; `--keep-file` /
//! `--keep-db` aimed at one refuse (two tickets, not a file-vs-DB
//! conflict) and the picker skips them. The listing prints the manual
//! fix instead: move the directory to the next free id and set its
//! frontmatter `id:` — the next run adopts it.
//!
//! Exit codes: `0` when the world is consistent (imports, adoptions and
//! resolutions are successes) · `2` while conflicts/missing/extra remain ·
//! `1` operational error (a failed resolution, an unknown path). The
//! report travels the success envelope (`ok:true` under `--json`) — exit
//! code 2 is the attention signal (the same mechanism as mutation
//! conflict warnings).
//!
//! Scope: non-deleted tickets by default, tombstoned ones with `--all`
//! (their directories are retained by design, SPEC §5.2, so they are
//! never "extra" — extra means the id matches no ticket row at all).
//! User files and non-matching directory names under the task dir are
//! ignored and never touched.

mod asset_conflicts;
pub mod resolve;

use std::collections::HashMap;
use std::path::Path;

use serde_json::{json, Value};

use crate::asset_log::ASSET_LOG;
use crate::cli::CliContext;
use crate::consts::FAILED_COMMAND_KEEPS_PENDING_IMPORTS;
use crate::doc_comments;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::hashes::file_hash;
use crate::mirror::eventlog::{self, LogState};
use crate::mirror::import::{
    decide_drifted_file, AdoptionNote, ConflictRecord, DriftDecision, ImportNote, UnitDecision,
};
use crate::mirror::{self, locate_ticket, slug_for, FileAudit, MIRROR_FILES};
use crate::model::Ticket;
use crate::project::resolution::{resolve_quiet, ResolvedProject};
use crate::server::events;
use crate::store::{DeletedFilter, TicketFilter};
use crate::tty;

pub use resolve::{KeptDbNote, Resolution};

/// `ticket sync [--all] [--repair] [--reindex] [--keep-file PATH]
/// [--keep-db PATH]` (env wrapper). The resolution flags name conflicted
/// files by exact path or `<ID>:<file>`/`<ID>:*` glob and compose in
/// one run (each names its side per path); with neither flag given, a
/// terminal session gets the TTY picker per remaining conflict and a
/// non-interactive run gets the report listing with the two
/// copy-pasteable commands (exit 2).
pub fn cmd_sync(
    keep_file: Option<&str>,
    keep_db: Option<&str>,
    all: bool,
    repair: bool,
    reindex: bool,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    // No bootstrap hint here: sync is the command it points at (TCK-0102).
    let resolved = resolve_quiet(ctx)?;
    // The picker engages only for an interactive human: `--json` output
    // must stay parseable (prompts never interleave with the envelope),
    // and both stdin and stdout must be terminals (an answer has to be
    // typeable). Everything else takes the listing path.
    let interactive = !ctx.json && tty::stdin_is_tty() && tty::stdout_is_tty();
    sync_full(
        &resolved,
        keep_file,
        keep_db,
        all,
        repair,
        reindex,
        interactive,
    )
}

/// One ticket's audit verdict.
#[derive(Debug, Clone)]
struct TicketAudit {
    ticket: Ticket,
    /// `docs/tasks/TCK-0042-Slug` — the directory the audit looked at (the
    /// on-disk directory, or the expected one when it is gone).
    rel_dir: String,
    /// The directory does not exist on disk at all.
    dir_gone: bool,
    /// Ticket-level state: `clean` (all files clean), `conflict` (≥1 file
    /// drifted and not imported), `missing` (directory gone, or a
    /// repairable gap: a file absent with no recorded hash).
    state: &'static str,
    /// Per-file verdicts in [`MIRROR_FILES`] order: (path, state).
    files: Vec<(String, FileAudit)>,
    /// Asset-row verdicts (TCK-0086): one per live or tombstoned asset
    /// whose FILE side needs attention (byte drift, or a tombstone whose
    /// file was replaced). A missing asset file counts as Drifted here —
    /// the attention comes from the conflict record the reconcile raises,
    /// never from a repairable gap.
    assets: Vec<(String, FileAudit)>,
    /// TCK-0103: two or more directories carry this ticket's id — state
    /// is `conflict`, `files`/`assets` are empty (no directory is
    /// classified, imported, repaired or reconciled while it stands), and
    /// the records come from [`Audit::duplicates`].
    duplicate: bool,
    /// TCK-0129: the ticket's `ticket.md` is CLEAN but predates the current
    /// mirror layout (retired keys or the dense frontmatter —
    /// [`mirror::import::frontmatter_outdated`]); the mutating sync
    /// regenerates it once, the read-only audit counts it.
    outdated: bool,
    /// TCK-0131/5yyv: each event log's verdict against the database's event
    /// set, in [`mirror::EVENT_LOGS`] order (also listed in `files` unless
    /// `Absent`).
    logs: [LogState; 2],
    /// TCK-h33c: `questions.md` is absent from a present directory — normal
    /// (the view is local and git-ignored: a fresh clone, a worktree, a
    /// pull of the untrack commit). Not listed, never attention; the
    /// mutating sync writes it quietly.
    view_absent: bool,
}

/// The full audit result over one project.
#[derive(Debug, Clone, Default)]
struct Audit {
    tickets: Vec<TicketAudit>,
    /// Task-dir-relative paths of directories whose id matches no ticket.
    extra: Vec<String>,
    /// Stray `.tmp*` files inside directories under the task dir (crash
    /// artifacts) — reported informationally only; never removed.
    strays: Vec<String>,
    /// Informational (spec-silent, TCK-0011 forward note): files whose
    /// bytes match a recorded hash but no matching row carries the
    /// CURRENT ticket revision — the healed crash window. Not attention;
    /// the next ordinary write refreshes them.
    stale: usize,
    /// TCK-0103: ids carried by two or more task-dir directories — one
    /// conflict each (whether or not the id has a ticket row); their
    /// directories are never extra, adopted, imported or repaired.
    duplicates: Vec<mirror::DuplicateId>,
}

impl Audit {
    /// TCK-0129: clean tickets whose `ticket.md` predates the current
    /// mirror layout (informational, never attention).
    fn outdated(&self) -> usize {
        self.tickets.iter().filter(|t| t.outdated).count()
    }
}

impl Audit {
    /// (missing tickets, extra dirs, clean tickets). The rest are in
    /// conflict; what the report counts as conflicts are its records
    /// ([`conflict_count`]).
    fn counts(&self) -> (usize, usize, usize) {
        let in_state = |state| self.tickets.iter().filter(|t| t.state == state).count();
        (in_state("missing"), self.extra.len(), in_state("clean"))
    }
}

/// The lib-level entry the TCK-0011/0017 tests drive: audit-only in the
/// original sense (no resolution flags, no picker). See [`sync_full`].
pub fn sync_with(
    resolved: &ResolvedProject,
    all: bool,
    repair: bool,
    reindex: bool,
) -> Result<Output, TicketError> {
    sync_full(resolved, None, None, all, repair, reindex, false)
}

/// The READ-ONLY audit core (TCK-0020 `GET /api/sync`): classify the
/// world exactly like [`sync_full`] would, but never import, adopt,
/// repair, reindex or resolve anything — a GET has no side effects. A
/// present drifted importable file runs the SAME import decision
/// the mutating pass would (through the shared read-only
/// [`mirror::import::decide_drifted_file`]): a would-be conflict reports
/// the exact record `ticket sync` reports on the same world, and a
/// would-be import surfaces as a conflict record pointing at the POST
/// surface (or `ticket sync`) instead of importing.
pub fn audit_with(resolved: &ResolvedProject, all: bool) -> Result<Output, TicketError> {
    let audit = run_audit(resolved, all)?;
    let mut conflicts = preview_conflicts(resolved, &audit)?.records;
    conflicts.extend(doc_comments::audit(resolved)?);
    let conflicts = report_conflicts(&audit, conflicts);
    build_report(
        resolved,
        &audit,
        conflicts,
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        false,
        None,
        false,
        0,
        None,
        &[],
    )
}

/// What [`preview_conflicts`] found.
struct Preview {
    /// The records a mutating pass would report, plus one "not imported
    /// yet" record per pending import — unsorted, in the mutating pass's
    /// category order (duplicates, themes, tickets, purges).
    records: Vec<ConflictRecord>,
    /// TCK-5cra: nothing is pending — no import, adoption, purge, theme or
    /// asset change — so the mutating pass would report exactly `records`.
    settled: bool,
}

/// The read-only conflict preview over `audit` (see [`audit_with`]).
fn preview_conflicts(resolved: &ResolvedProject, audit: &Audit) -> Result<Preview, TicketError> {
    let ids: Vec<String> = audit.tickets.iter().map(|e| e.ticket.id.clone()).collect();
    let located = mirror::locate_tickets(resolved, &ids)?;
    let mut conflicts: Vec<ConflictRecord> = duplicate_records(resolved, audit)?;
    // TCK-0132: the theme registry mirror previews too.
    let (theme_records, themes_pending) = mirror::themes::preview(resolved)?;
    conflicts.extend(theme_records);
    let mut settled = !themes_pending && audit.extra.is_empty();
    let mut assets_by_ticket = assets_by_ticket(resolved)?;
    for entry in &audit.tickets {
        if entry.duplicate {
            continue; // TCK-0103: reported above, never classified
        }
        let mirror = match located.get(&entry.ticket.id) {
            Some(mirror) => mirror.clone(),
            None => locate_ticket(resolved, &entry.ticket.id)?, // unreachable; no-panic path
        };
        let Some(dir) = &mirror.rel_dir else {
            continue; // whole directory gone: audit/repair territory
        };
        // The verdicts run_audit already computed (MIRROR_FILES order) —
        // re-classifying would re-read and re-hash every file a second
        // time (the TCK-0031 perf fixture made that doubling visible).
        let verdicts = file_verdicts(entry);
        // The static set first — `questions.md` edits and
        // deleted-with-recorded-hash files, the same records the mutating
        // pass's walk reports (a present drifted importable file never
        // comes out of it; the decision below owns those).
        conflicts.extend(mirror::import::static_conflicts(
            &resolved.root,
            &mirror,
            &entry.ticket,
            verdicts,
        )?);
        // TCK-0130: ticket.md + history.log preview as one unit.
        let present_drift = |index: usize| {
            verdicts[index] == FileAudit::Drifted
                && resolved
                    .root
                    .join(format!("{dir}/{}", MIRROR_FILES[index]))
                    .exists()
        };
        if present_drift(0) || present_drift(3) {
            let unit = mirror::load_ticket_unit(resolved, &entry.ticket, dir)?;
            let view = unit.view(dir);
            // TCK-0134: the earlier generations of the drifted files only
            // (an indexed lookup — a clean audit pays nothing).
            let priors = mirror::import::UnitPriors::load(resolved, &entry.ticket, &view)?;
            match mirror::import::decide_ticket_unit(
                &entry.ticket,
                &mirror.states,
                &view,
                &entry.ticket.revision,
                &priors,
            )? {
                UnitDecision::Conflict(records) => conflicts.extend(records),
                UnitDecision::Import(_) => {
                    for index in [0, 3] {
                        if !present_drift(index) {
                            continue;
                        }
                        let rel_path = format!("{dir}/{}", MIRROR_FILES[index]);
                        let bytes =
                            std::fs::read(resolved.root.join(&rel_path)).map_err(|err| {
                                TicketError::new(
                                    ErrorKind::Io,
                                    format!("cannot read the mirror file {rel_path}: {err}"),
                                )
                            })?;
                        conflicts.push(not_imported_yet(rel_path, &bytes, &entry.ticket));
                        settled = false;
                    }
                }
            }
        }
        // TCK-0131: the event logs preview as the mutating pass would treat
        // them — new events are pending (POST/sync replays them), an
        // unreadable log is its conflict.
        for (name, log) in mirror::EVENT_LOGS.iter().zip(&entry.logs) {
            let log_path = format!("{dir}/{name}");
            match log {
                LogState::Ahead => {
                    // TCK-8n07: events a shared name keeps out are its
                    // conflict already.
                    let shared = match *name == ASSET_LOG {
                        true => mirror::assets::preview_names(resolved, &entry.ticket, dir)?,
                        false => Vec::new(),
                    };
                    if shared.is_empty() {
                        let bytes =
                            std::fs::read(resolved.root.join(&log_path)).unwrap_or_default();
                        conflicts.push(not_imported_yet(log_path, &bytes, &entry.ticket));
                        settled = false;
                    }
                    conflicts.extend(shared);
                }
                LogState::Conflict(reason) => {
                    let bytes = std::fs::read(resolved.root.join(&log_path)).unwrap_or_default();
                    conflicts.push(ConflictRecord {
                        path: log_path,
                        file_hash: file_hash(&bytes),
                        db_rev: entry.ticket.revision.clone(),
                        reason: reason.clone(),
                        duplicate: None,
                        regressed: None,
                    });
                }
                _ => {}
            }
        }
        // TCK-8n07: the asset files preview as the reconcile would treat
        // them — read again only when something is off.
        let rows = assets_by_ticket
            .remove(&entry.ticket.id)
            .unwrap_or_default();
        if entry
            .assets
            .iter()
            .any(|(_, verdict)| *verdict != FileAudit::Clean)
            || mirror::assets::listing_differs(resolved, dir, &rows)?
        {
            let plan = mirror::assets::plan(resolved, &entry.ticket, &mirror, &rows)?;
            settled &= !plan.changes();
            for (path, file_hash) in plan.pending() {
                conflicts.push(ConflictRecord {
                    file_hash,
                    ..not_imported_yet(path, &[], &entry.ticket)
                });
            }
            conflicts.extend(plan.conflicts);
        }
        for (name, _) in mirror::DOCUMENT_FILES {
            let drifted = MIRROR_FILES
                .iter()
                .position(|file| *file == name)
                .is_some_and(present_drift);
            if !drifted {
                continue;
            }
            let rel_path = format!("{dir}/{name}");
            let bytes = std::fs::read(resolved.root.join(&rel_path)).map_err(|err| {
                TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read the mirror file {rel_path}: {err}"),
                )
            })?;
            // base_revision is the ticket's CURRENT revision: the audit is
            // a single-shot pass, so nothing can have moved since its start.
            let prior = mirror::import::prior_generations(resolved, &entry.ticket, name)?;
            match decide_drifted_file(
                &entry.ticket,
                &mirror.states,
                dir,
                name,
                &bytes,
                &entry.ticket.revision,
                &prior,
            )? {
                DriftDecision::Conflict(record) => conflicts.push(record),
                DriftDecision::ImportDocument(..) => {
                    conflicts.push(not_imported_yet(rel_path, &bytes, &entry.ticket));
                    settled = false;
                }
            }
        }
    }
    // TCK-0132: pending purges preview too.
    for (id, at) in pending_purges(resolved)? {
        settled = false;
        let path = match locate_ticket(resolved, &id)?.rel_dir {
            Some(dir) => format!("{dir}/ticket.md"),
            None => format!("{}/{id}", mirror::relative_task_dir(resolved)?),
        };
        conflicts.push(ConflictRecord {
            path,
            file_hash: String::new(),
            db_rev: String::new(),
            reason: format!(
                "purged on {at} by another clone — a mutating pass (ticket sync, or POST \
                 /api/sync) purges it here"
            ),
            duplicate: None,
            regressed: None,
        });
    }
    Ok(Preview {
        records: conflicts,
        settled,
    })
}

/// The resolution flags named against `conflicts` (TCK-0018):
/// `(--keep-file paths, --keep-db paths)`. TCK-0103: a duplicate-id
/// directory is not a file-vs-DB conflict — neither side can "win";
/// refused with the manual fix up front. TCK-0128: the `<ID>:` form
/// accepts a legacy id (resolved through its alias) in any case. A path
/// named by both flags is refused (each flag names its side per path —
/// one path cannot win both), and so is a path that cannot keep its side.
fn resolve_keep_flags(
    resolved: &ResolvedProject,
    keep_file: Option<&str>,
    keep_db: Option<&str>,
    audit: &Audit,
    conflicts: &[ConflictRecord],
) -> Result<(Vec<String>, Vec<String>), TicketError> {
    let keep_file = keep_file
        .map(|spec| resolve_keep_spec(resolved, spec))
        .transpose()?;
    let keep_db = keep_db
        .map(|spec| resolve_keep_spec(resolved, spec))
        .transpose()?;
    let keep_file = keep_file.as_deref();
    let keep_db = keep_db.as_deref();
    for (flag, spec) in [("--keep-file", keep_file), ("--keep-db", keep_db)] {
        if let Some(spec) = spec {
            resolve::refuse_duplicate_spec(flag, spec, &audit.duplicates)?;
            if doc_comments::is_log_path(spec) {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!("{flag} {spec}: {}", doc_comments::LOG_FIX),
                ));
            }
        }
    }
    let mut keep_file_paths: Vec<String> = Vec::new();
    let mut keep_db_paths: Vec<String> = Vec::new();
    if let Some(spec) = keep_file {
        keep_file_paths = resolve::resolve_conflict_paths(spec, conflicts)?;
    }
    if let Some(spec) = keep_db {
        keep_db_paths = resolve::resolve_conflict_paths(spec, conflicts)?;
    }
    if keep_file_paths
        .iter()
        .any(|path| keep_db_paths.contains(path))
    {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "the same conflicted path is named by both --keep-file and --keep-db — each flag \
             names its side per path, so one path cannot keep both",
        )
        .with_details(json!({
            "paths": keep_file_paths.iter().filter(|p| keep_db_paths.contains(p)).collect::<Vec<_>>(),
        })));
    }
    for path in &keep_file_paths {
        resolve::check(resolved, path, Resolution::KeepFile)?;
    }
    for path in &keep_db_paths {
        resolve::check(resolved, path, Resolution::KeepDb)?;
    }
    Ok((keep_file_paths, keep_db_paths))
}

/// TCK-5cra: a failing `ticket sync --keep-file/--keep-db` writes
/// nothing. Before any phase writes (reindex, repair, imports, the theme
/// export, the catch-up regeneration), the flags are resolved against the
/// read-only preview — when the world is settled, the mutating pass would
/// report exactly the preview's records, so a refusal here is the one the
/// authoritative resolution after the imports would give. While an import
/// is pending it may change the conflict set: the full run decides
/// ([`FAILED_COMMAND_KEEPS_PENDING_IMPORTS`]). Returns the audit it ran
/// (the run's first audit — nothing has written since), `None` without
/// flags.
fn precheck_keep_flags(
    resolved: &ResolvedProject,
    keep_file: Option<&str>,
    keep_db: Option<&str>,
) -> Result<Option<Audit>, TicketError> {
    if keep_file.is_none() && keep_db.is_none() {
        return Ok(None);
    }
    let audit = run_audit(resolved, true)?;
    let preview = preview_conflicts(resolved, &audit)?;
    if !FAILED_COMMAND_KEEPS_PENDING_IMPORTS || preview.settled {
        resolve_keep_flags(resolved, keep_file, keep_db, &audit, &preview.records)?;
    }
    Ok(Some(audit))
}

/// The full `ticket sync` engine (see the module docs for the phase
/// order). With `reindex`, the full-text index is rebuilt first
/// (TCK-0016 logged semantics): the rebuild is a pure database write in
/// one transaction, so it runs unconditionally — mirror drift can never
/// block it, and the report/exit code below still reflect the audit alone.
///
/// Phase order (SPEC §5.2.1 + the journal pointer): audit → repair
/// missing (`--repair`) → import/adopt drifted → resolve conflicts →
/// report + exit. The resolution cascade is flags first (`--keep-file`
/// then `--keep-db`), then the TTY picker (when `interactive`), then the
/// report's resolve-command listing for whatever still remains — the
/// listing is part of the report below, not a separate phase. Every
/// resolution recomputes the audit so the counts reflect the
/// post-resolution world.
pub fn sync_full(
    resolved: &ResolvedProject,
    keep_file: Option<&str>,
    keep_db: Option<&str>,
    all: bool,
    repair: bool,
    reindex: bool,
    interactive: bool,
) -> Result<Output, TicketError> {
    // TCK-0136: the whole run (flags included) holds the cross-process
    // mirror lock; the TTY picker releases it around each human prompt.
    let mut lock = mirror::lock::acquire(resolved)?;
    // TCK-0134: sync IS the deliberate import — the git pause never holds
    // it, and the mutation pre-flight does not run inside it.
    let _deliberate = mirror::checkout::deliberate();
    let prechecked = precheck_keep_flags(resolved, keep_file, keep_db)?;
    let reindexed = if reindex {
        Some(resolved.store.rebuild_fts()?)
    } else {
        None
    };

    // Spec §5.2.1 phase order: audit → repair missing → import drifted →
    // resolve conflicts → report. Repair runs first (writing a missing
    // file can never destroy a hand edit, SPEC §5.2.1), then the
    // TCK-0017 phase (imports + adoptions) over the repaired world; the
    // phase's conflict records ride `conflicts`.
    let mut imported: Vec<ImportNote> = Vec::new();
    let mut adopted: Vec<AdoptionNote> = Vec::new();
    // TCK-0132: the import scope always includes tombstones (a pulled
    // restore or link edit of a tombstoned ticket must be seen); `--all`
    // governs only the report scope ([`report_scope`]).
    // The pre-check's audit when it ran (the reindex touches only FTS).
    let mut audit = match prechecked {
        Some(audit) => audit,
        None => run_audit(resolved, true)?,
    };
    let mut repaired: Vec<String> = Vec::new();
    if repair {
        repaired = run_repair(resolved, &report_scope(&audit, all))?;
        audit = run_audit(resolved, true)?;
    }
    // TCK-0131: informational lines (a replayed resolve the fold ignored).
    let mut notes: Vec<String> = Vec::new();
    // TCK-0132: ids another clone purged, propagated by this run.
    let mut purged: Vec<PurgedNote> = Vec::new();
    let (mut conflicts, mut imports_changed) = run_imports_and_adoptions(
        resolved,
        &audit,
        &mut imported,
        &mut adopted,
        &mut notes,
        &mut purged,
    )?;
    // TCK-0129: the catch-up regeneration — clean files in an older mirror
    // layout are rewritten once (guard on: clean bytes cannot lose a hand
    // edit), so one sync per project yields one reviewable format commit.
    let mut reformatted = 0usize;
    for entry in audit.tickets.iter().filter(|entry| entry.outdated) {
        let report = mirror::regenerate_ticket(resolved, &entry.ticket.id)?;
        if !report.written.is_empty() || !report.imported.is_empty() {
            reformatted += 1;
            imports_changed = true;
        }
        imported.extend(report.imported);
        conflicts.extend(report.conflicts);
        notes.extend(report.notes);
    }
    // TCK-0133: the one-time retirement of the TCK-0080 `_board.md` (the
    // order now lives in each ticket.md `rank:` line): a clean file is
    // deleted, a drifted one kept with a warning. Never a conflict.
    let retired_board = mirror::board::retire_board_file(resolved)?;
    // The post-import re-audit is needed only when the import phase
    // actually changed the world (imports, adoptions, regeneration
    // writes) — a clean sync keeps the audit it already paid for
    // (TCK-0031 perf: the unconditional re-read doubled the audit cost).
    if imports_changed {
        audit = run_audit(resolved, true)?;
    }

    // TCK-0018 phase: flags → picker. Each side names its paths against
    // the CURRENT conflict set; a path named by both flags is refused
    // (each flag names its side per path — one path cannot win both).
    let mut kept_db: Vec<KeptDbNote> = Vec::new();
    let mut kept_file_paths: Vec<String> = Vec::new();
    let (keep_file_paths, keep_db_paths) =
        resolve_keep_flags(resolved, keep_file, keep_db, &audit, &conflicts)?;
    let mut resolved_any = false;
    for path in &keep_file_paths {
        let mut note = resolve::apply_keep_file(resolved, path)?;
        notes.append(&mut note.notes);
        imported.push(note);
        kept_file_paths.push(path.clone());
        resolved_any = true;
    }
    for path in &keep_db_paths {
        kept_db.push(resolve::apply_keep_db(resolved, path)?);
        resolved_any = true;
    }
    if resolved_any {
        (audit, conflicts) = recompute_after_resolution(
            resolved,
            &mut imported,
            &mut adopted,
            &mut notes,
            &mut purged,
        )?;
    }

    // The TTY picker over whatever the flags left (interactive runs only;
    // `cmd_sync` gates on terminals and !--json). Skip leaves the conflict
    // for the listing below.
    if interactive {
        for record in conflicts.clone() {
            if record.duplicate.is_some() {
                continue; // TCK-0103: manual move only — the listing says how
            }
            // Never hold the lock across a human prompt; whatever another
            // process wrote meanwhile is re-checked after reacquiring.
            let before = resolve::conflict_snapshot(resolved, &record.path);
            let choice = lock.released(resolved, || resolve::pick_one(resolved, &record))??;
            if let Some(choice) = choice {
                if resolve::conflict_snapshot(resolved, &record.path) != before {
                    eprintln!(
                        "note: {} changed while the picker was open — skipped; run `ticket \
                         sync` again to see it",
                        record.path
                    );
                    continue;
                }
                match choice {
                    resolve::Resolution::KeepFile => {
                        let mut note = resolve::apply_keep_file(resolved, &record.path)?;
                        notes.append(&mut note.notes);
                        imported.push(note);
                        kept_file_paths.push(record.path.clone());
                    }
                    resolve::Resolution::KeepDb => {
                        kept_db.push(resolve::apply_keep_db(resolved, &record.path)?);
                    }
                }
                resolved_any = true;
            }
        }
        if resolved_any {
            (audit, conflicts) = recompute_after_resolution(
                resolved,
                &mut imported,
                &mut adopted,
                &mut notes,
                &mut purged,
            )?;
        }
    }

    // TCK-0134: the deliberate import ran — the current git fingerprint
    // and task dir are reconciled (whatever conflicts remain are explicit
    // records now) and the pause lifts.
    if let Some(pause) = mirror::checkout::record_reconciled(resolved)? {
        notes.push(format!(
            "git HEAD moved since the last `ticket sync` ({}: {} → {}) — this sync imported \
             deliberately; auto-import resumes",
            pause.class,
            crate::project::git_state::short_sha(&pause.from),
            crate::project::git_state::short_sha(&pause.to)
        ));
    }

    // The run's summary event (TCK-0021): imports and adoptions above
    // went through the store helpers directly, so their rows surface as
    // watcher synthetics; this event announces the pass itself.
    let audit = report_scope(&audit, all);
    // TCK-2gjd: a log no import reads, so no phase above can settle it.
    conflicts.extend(doc_comments::audit(resolved)?);
    let conflicts = report_conflicts(&audit, conflicts);
    let (missing_count, extra_count, _clean) = audit.counts();
    events::emit(
        resolved,
        events::Change::sync(conflict_count(&conflicts), missing_count, extra_count),
    );

    build_report(
        resolved,
        &audit,
        conflicts,
        &purged,
        &imported,
        &adopted,
        &kept_db,
        &kept_file_paths,
        &repaired,
        repair,
        reindexed,
        resolved_any,
        reformatted,
        retired_board.as_ref(),
        &notes,
    )
}

/// Build the one report shape shared by [`sync_full`] and [`audit_with`]
/// (TCK-0020): the same markdown block, the same JSON payload, the same
/// needs-attention rule — inputs a run did not exercise arrive empty, so
/// their sections simply do not appear.
#[allow(clippy::too_many_arguments)]
fn build_report(
    resolved: &ResolvedProject,
    audit: &Audit,
    conflicts: Vec<ConflictRecord>,
    purged: &[PurgedNote],
    imported: &[ImportNote],
    adopted: &[AdoptionNote],
    kept_db: &[KeptDbNote],
    kept_file_paths: &[String],
    repaired: &[String],
    repair: bool,
    reindexed: Option<usize>,
    resolved_any: bool,
    reformatted: usize,
    retired_board: Option<&mirror::BoardRetirement>,
    notes: &[String],
) -> Result<Output, TicketError> {
    let (missing, extra, clean) = audit.counts();
    let conflict_count = conflict_count(&conflicts);

    // Markdown report — the TCK-0011 block shape, grown by the import,
    // adoption and keep-db lines, the per-conflict resolve commands
    // (TCK-0018's non-TTY listing) and the informational stale count:
    //   sync audit · TCK
    //     imported: 1  docs/tasks/TCK-0042-…/ticket.md · title changed · desc 3→5 lines
    //     renamed:  1  docs/tasks/TCK-0042-…/assets/a.png → b.png
    //     adopted:  1  docs/tasks/TCK-0009-Hand_Authored/ticket.md
    //     kept db:  1  docs/tasks/TCK-0042-…/ticket.md · hand edit archived to .ticket/lost+found/…
    //     conflict: 1  docs/tasks/TCK-0042-…/ticket.md · both sides changed …
    //         resolve: ticket sync --keep-file docs/tasks/TCK-0042-…/ticket.md
    //               or ticket sync --keep-db  TCK-0042:ticket.md
    //     missing:  1  docs/tasks/TCK-0005-…
    //     conflicts: 1 · missing: 1 · extra: 1 · clean: 41
    let mut lines = vec![format!("sync audit · {}", resolved.shortcode)];
    let (renamed, imports): (Vec<&ImportNote>, Vec<&ImportNote>) =
        imported.iter().partition(|note| note.renamed.is_some());
    for (index, note) in imports.iter().enumerate() {
        lines.push(format!("  imported: {}  {}", index + 1, note.line_body()));
    }
    for (index, note) in renamed.iter().enumerate() {
        lines.push(format!("  renamed:  {}  {}", index + 1, note.line_body()));
    }
    for (index, note) in adopted.iter().enumerate() {
        lines.push(format!("  adopted:  {}  {}", index + 1, note.path));
    }
    for (index, note) in purged.iter().enumerate() {
        lines.push(crate::render::sync_purged_line(
            index + 1,
            &note.id,
            &note.at,
        ));
    }
    for (index, note) in kept_db.iter().enumerate() {
        lines.push(format!("  kept db:  {}  {}", index + 1, note.line_body()));
    }
    for (index, record) in conflicts.iter().enumerate() {
        lines.push(format!(
            "  conflict: {}  {} · {}",
            index + 1,
            record.path,
            record.reason
        ));
        match &record.duplicate {
            Some(duplicate) => lines.extend(duplicate.resolve_lines(&record.path)),
            None if doc_comments::is_log_path(&record.path) => {
                lines.push(format!("      resolve: {}", doc_comments::LOG_FIX));
            }
            None => lines.extend(resolve::resolve_lines(&record.path)),
        }
    }
    let mut index = 0usize;
    for ticket in &audit.tickets {
        if ticket.state != "missing" {
            continue;
        }
        if ticket.dir_gone {
            // Whole directory gone: name the directory, not three files.
            index += 1;
            lines.push(format!("  missing:  {index}  {}", ticket.rel_dir));
        } else {
            // Directory present with absent-without-row files: name them.
            for (path, state) in &ticket.files {
                if *state == FileAudit::Missing {
                    index += 1;
                    lines.push(format!("  missing:  {index}  {path}"));
                }
            }
        }
    }
    index = 0;
    for dir in &audit.extra {
        index += 1;
        lines.push(format!("  extra:    {index}  {dir}"));
    }
    lines.push(format!(
        "  conflicts: {conflict_count} · missing: {missing} · extra: {extra} · clean: {clean}"
    ));
    if audit.stale > 0 {
        lines.push(format!(
            "  stale:    {} files match recorded bytes that predate the current database \
             revision (informational; the next write refreshes them)",
            audit.stale
        ));
    }
    // TCK-0129: the layout catch-up — what the read-only audit sees
    // pending, and what a mutating sync just rewrote.
    let outdated = audit.outdated();
    if outdated > 0 {
        lines.push(format!(
            "  outdated: {outdated} tickets with mirror files in an older layout or behind the \
             database (informational; ticket sync rewrites them)"
        ));
    }
    if reformatted > 0 {
        lines.push(format!(
            "  reformatted: {reformatted} tickets' mirror files rewritten to the current layout"
        ));
    }
    // TCK-0133: the retired `_board.md` — removed (commit the deletion),
    // or kept because it carries edits that will never import.
    match retired_board {
        Some(mirror::BoardRetirement::Deleted(path)) => lines.push(format!(
            "  retired:  {path} deleted (board order lives in each ticket.md rank: line — \
             commit the deletion)"
        )),
        Some(mirror::BoardRetirement::Kept(path)) => lines.push(format!(
            "  retired:  {path} is no longer read and has unimported edits — delete it"
        )),
        None => {}
    }
    if !repaired.is_empty() {
        lines.push(format!(
            "  repaired: {} (missing files/directories created)",
            repaired.len()
        ));
    }
    if let Some(tickets) = reindexed {
        lines.push(format!("  reindexed: {tickets} tickets (fts rebuilt)"));
    }
    for stray in &audit.strays {
        lines.push(format!(
            "  stray:    {stray} (temp file from an interrupted run; not removed)"
        ));
    }
    // TCK-0131: notes are informational (never attention, exit unchanged).
    for note in notes {
        lines.push(format!("  note:     {note}"));
    }

    // JSON payload: the TCK-0011 shape plus the TCK-0017 arrays and the
    // TCK-0018 resolution surfaces (per-conflict suggested commands —
    // machine-actionable, byte-identical to the markdown listing — and
    // the resolutions that happened this run).
    let tickets_json: Vec<Value> = audit
        .tickets
        .iter()
        .map(|t| {
            json!({
                "id": t.ticket.id,
                "state": t.state,
                "files": t.files.iter().map(|(path, state)| json!({
                    "path": path,
                    "state": state.as_str(),
                })).collect::<Vec<_>>(),
                "assets": t.assets.iter().map(|(path, state)| json!({
                    "path": path,
                    "state": state.as_str(),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut data = json!({
        "tickets": tickets_json,
        "imports": imported.iter().map(|note| note.json()).collect::<Vec<_>>(),
        "adoptions": adopted.iter().map(|note| json!({
            "path": note.path,
            "id": note.id,
        })).collect::<Vec<_>>(),
        "conflicts": conflicts
            .iter()
            .map(conflict_json)
            .collect::<Vec<_>>(),
        "extra": audit.extra,
        "counts": {
            "conflicts": conflict_count,
            "missing": missing,
            "extra": extra,
            "clean": clean,
        },
        "stray_temp_files": audit.strays,
    });
    if !purged.is_empty() {
        data["purged"] = json!(purged
            .iter()
            .map(|note| json!({ "id": note.id, "at": note.at }))
            .collect::<Vec<_>>());
    }
    if resolved_any {
        data["resolutions"] = json!({
            "kept_file": kept_file_paths,
            "kept_db": kept_db.iter().map(|note| note.json()).collect::<Vec<_>>(),
        });
    }
    if audit.stale > 0 {
        data["stale"] = json!(audit.stale);
    }
    if outdated > 0 {
        data["outdated"] = json!(outdated);
    }
    if reformatted > 0 {
        data["reformatted"] = json!(reformatted);
    }
    match retired_board {
        Some(mirror::BoardRetirement::Deleted(path)) => {
            data["retired_board"] = json!({ "path": path, "deleted": true });
        }
        Some(mirror::BoardRetirement::Kept(path)) => {
            data["retired_board"] = json!({ "path": path, "deleted": false });
        }
        None => {}
    }
    if repair {
        data["repaired"] = json!(repaired);
    }
    if let Some(tickets) = reindexed {
        data["reindexed"] = json!(tickets);
    }
    if !notes.is_empty() {
        data["notes"] = json!(notes);
    }
    let out = Output::new(lines.join("\n"), data);
    Ok(if conflict_count + missing + extra > 0 {
        out.needs_attention()
    } else {
        out
    })
}

/// A conflict record's `--json` object with the TCK-0018 suggested
/// commands (identical strings to the markdown listing — agents relay
/// them verbatim).
fn conflict_json(record: &ConflictRecord) -> Value {
    let mut value = record.json();
    if let Some(duplicate) = &record.duplicate {
        // TCK-0103: the manual move to a free id (no keep-file/keep-db).
        value["commands"] = duplicate.commands_json(&record.path);
        return value;
    }
    if doc_comments::is_log_path(&record.path) {
        return value; // TCK-2gjd: the file is all there is, neither flag helps
    }
    let (keep_file, keep_db) = resolve::suggested_commands(&record.path);
    value["commands"] = json!({
        "keep_file": keep_file,
        "keep_db": keep_db,
    });
    value
}

/// Post-resolution recompute: a fresh import/adoption pass (a no-op for
/// imports — everything importable went in the first pass — but it
/// regenerates the conflict records for whatever still stands) followed
/// by a fresh audit. Any defensive second-pass imports still ride the
/// report rather than vanishing.
fn recompute_after_resolution(
    resolved: &ResolvedProject,
    imported: &mut Vec<ImportNote>,
    adopted: &mut Vec<AdoptionNote>,
    notes: &mut Vec<String>,
    purged: &mut Vec<PurgedNote>,
) -> Result<(Audit, Vec<ConflictRecord>), TicketError> {
    let audit = run_audit(resolved, true)?;
    let (conflicts, _) =
        run_imports_and_adoptions(resolved, &audit, imported, adopted, notes, purged)?;
    Ok((run_audit(resolved, true)?, conflicts))
}

/// One id another clone purged that this run purged here too (TCK-0132,
/// the report's `purged:` line).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurgedNote {
    pub id: String,
    /// The purge's `_purged.log` timestamp.
    pub at: String,
}

/// The report scope (TCK-0132): imports always run over tombstones too;
/// without `--all` the report keeps showing live tickets only — plus any
/// tombstone that needs a human (a conflict), so attention is never
/// hidden.
fn report_scope(audit: &Audit, all: bool) -> Audit {
    let mut scoped = audit.clone();
    if !all {
        scoped
            .tickets
            .retain(|entry| entry.ticket.deleted_at.is_none() || entry.state == "conflict");
    }
    scoped
}

/// The conflicts the report lists, by path: the import phase's records, and
/// one for every drifted file of an in-scope ticket that has none (defensive
/// — e.g. drift introduced after the phase), so the report never
/// under-reports.
fn report_conflicts(audit: &Audit, mut conflicts: Vec<ConflictRecord>) -> Vec<ConflictRecord> {
    for ticket in &audit.tickets {
        // A log whose events a shared asset name keeps out is that name's
        // conflict (TCK-8n07); no asset of the ticket is looked at meanwhile.
        let log_held = ticket.logs[1].needs_import();
        let log_path = format!("{}/{ASSET_LOG}", ticket.rel_dir);
        let shared_name = conflicts.iter().any(|record| {
            log_held
                && record
                    .path
                    .starts_with(&format!("{}/assets/", ticket.rel_dir))
        });
        let assets = ticket.assets.iter().filter(|_| !log_held);
        for (path, state) in ticket.files.iter().chain(assets) {
            if *state != FileAudit::Drifted
                || conflicts.iter().any(|record| &record.path == path)
                || (shared_name && *path == log_path)
            {
                continue;
            }
            conflicts.push(ConflictRecord {
                path: path.clone(),
                file_hash: String::new(),
                db_rev: ticket.ticket.revision.clone(),
                reason: "file changed on disk with no matching import attempt in this pass"
                    .to_string(),
                duplicate: None,
                regressed: None,
            });
        }
    }
    conflicts.sort_by(|a, b| a.path.cmp(&b.path));
    // TCK-0103: a duplicate directory's record can arrive twice (the
    // audit's own set plus a regeneration of the same id).
    conflicts.dedup_by(|a, b| a.duplicate.is_some() && b.duplicate.is_some() && a.path == b.path);
    conflicts
}

/// The conflict count of a report: its records (TCK-8n07). An id two
/// directories carry is one conflict, listed once per directory (TCK-0103).
fn conflict_count(conflicts: &[ConflictRecord]) -> usize {
    let duplicates: std::collections::HashSet<&str> = conflicts
        .iter()
        .filter_map(|record| record.duplicate.as_ref())
        .map(|duplicate| duplicate.id.as_str())
        .collect();
    let records = conflicts.iter().filter(|r| r.duplicate.is_none());
    records.count() + duplicates.len()
}

/// Purged ids (latest `_purged.log` entry a purge) that still have a row
/// here, sorted — the purge pass's work list.
fn pending_purges(resolved: &ResolvedProject) -> Result<Vec<(String, String)>, TicketError> {
    let mut out = Vec::new();
    for (raw, at) in mirror::purged::purged_ids(resolved)? {
        let id = resolved.store.resolve_ticket_id(&raw)?;
        if resolved.store.get_ticket(&id)?.is_some() {
            out.push((id, at));
        }
    }
    out.sort();
    Ok(out)
}

/// The purge-propagation pass (TCK-0132, first in every import pass):
/// each id another clone purged that still has a row here is purged
/// through the shared core — unless its directory still holds files (local
/// work the pull did not delete: a modify/delete merge, an uncommitted
/// file), which is a conflict on each such file (`--keep-db` purges,
/// `--keep-file` restores). Returns the ids handled (purged or held), so
/// the ticket pass skips them.
fn run_purge_pass(
    resolved: &ResolvedProject,
    imported: &mut Vec<ImportNote>,
    notes: &mut Vec<String>,
    purged: &mut Vec<PurgedNote>,
    conflicts: &mut Vec<ConflictRecord>,
) -> Result<(std::collections::HashSet<String>, bool), TicketError> {
    let mut handled = std::collections::HashSet::new();
    let mut changed = false;
    for (id, at) in pending_purges(resolved)? {
        handled.insert(id.clone());
        let located = locate_ticket(resolved, &id)?;
        let mut held = Vec::new();
        if let Some(rel_dir) = &located.rel_dir {
            let db_rev = resolved
                .store
                .get_ticket(&id)?
                .map(|ticket| ticket.revision)
                .unwrap_or_default();
            let names = MIRROR_FILES.iter().copied().chain(mirror::EVENT_LOGS);
            for name in names {
                if name == mirror::QUESTIONS_MD {
                    // TCK-h33c: the local, git-ignored view is not local
                    // work — the purge removes it with the directory.
                    continue;
                }
                let rel_path = format!("{rel_dir}/{name}");
                if let Ok(bytes) = std::fs::read(resolved.root.join(&rel_path)) {
                    held.push(ConflictRecord {
                        path: rel_path,
                        file_hash: file_hash(&bytes),
                        db_rev: db_rev.clone(),
                        reason: mirror::import::purged_reason(&at),
                        duplicate: None,
                        regressed: None,
                    });
                } else if !mirror::is_event_log(name)
                    && mirror::classify_mirror_file(resolved, &located, name)? == FileAudit::Drifted
                {
                    held.push(ConflictRecord {
                        path: rel_path,
                        file_hash: mirror::import::recorded_hash(&located, name),
                        db_rev: db_rev.clone(),
                        reason: mirror::import::purged_reason(&at),
                        duplicate: None,
                        regressed: None,
                    });
                }
            }
        }
        if held
            .iter()
            .any(|record| resolved.root.join(&record.path).exists())
        {
            conflicts.extend(held);
            continue;
        }
        let crate::task::Purged { regen, .. } = crate::task::purge_core(resolved, &id)?;
        imported.extend(regen.imported);
        notes.extend(regen.notes);
        conflicts.extend(regen.conflicts);
        purged.push(PurgedNote { id, at });
        changed = true;
    }
    Ok((handled, changed))
}

/// Every asset, removed ones included, by ticket: one whole-table read.
fn assets_by_ticket(
    resolved: &ResolvedProject,
) -> Result<HashMap<String, Vec<crate::model::Asset>>, TicketError> {
    let mut out: HashMap<String, Vec<crate::model::Asset>> = HashMap::new();
    for asset in resolved.store.list_all_assets_including_deleted()? {
        out.entry(asset.ticket.clone()).or_default().push(asset);
    }
    Ok(out)
}

/// The TCK-0017 phase: import drifted importable files (through the
/// guard inside full regeneration — the same path a single mutation
/// takes), and adopt no-row hand-authored directories. Tickets whose only
/// drift cannot import (a `questions.md` edit, deleted-with-recorded-hash
/// files) get their static conflict records without a regeneration pass.
fn run_imports_and_adoptions(
    resolved: &ResolvedProject,
    audit: &Audit,
    imported: &mut Vec<ImportNote>,
    adopted: &mut Vec<AdoptionNote>,
    notes: &mut Vec<String>,
    purged: &mut Vec<PurgedNote>,
) -> Result<(Vec<ConflictRecord>, bool), TicketError> {
    let mut conflicts: Vec<ConflictRecord> = duplicate_records(resolved, audit)?;
    // TCK-0132 pass order: purge log → theme adds/updates → tickets
    // (imports, then adoptions) → theme removals.
    let (handled, mut changed) = run_purge_pass(resolved, imported, notes, purged, &mut conflicts)?;
    let themes = mirror::themes::pass(resolved, mirror::themes::Phase::AddsUpdates)?;
    changed |= themes.changed();
    imported.extend(themes.imported);
    conflicts.extend(themes.conflicts);
    let ids: Vec<String> = audit.tickets.iter().map(|e| e.ticket.id.clone()).collect();
    let located = mirror::locate_tickets(resolved, &ids)?;
    // TCK-0086: ONE whole-table asset read for the whole pass, grouped by
    // ticket — the reconcile below consumes its rows from here (the
    // per-ticket query form was the 105s-on-the-10k-fixture regression the
    // perf gate caught; TCK-0031's lesson, re-learned).
    let assets_by_ticket = assets_by_ticket(resolved)?;
    for entry in &audit.tickets {
        if entry.duplicate {
            continue; // TCK-0103: neither directory imports or reconciles
        }
        if handled.contains(&entry.ticket.id) {
            continue; // TCK-0132: purged by the log (or held as a conflict)
        }
        let mirror = match located.get(&entry.ticket.id) {
            Some(mirror) => mirror.clone(),
            None => locate_ticket(resolved, &entry.ticket.id)?, // unreachable; no-panic path
        };
        let Some(rel_dir) = &mirror.rel_dir else {
            continue; // whole directory gone: audit/repair territory
        };
        // The audit's own verdicts (MIRROR_FILES order) — no re-reading.
        let verdicts = file_verdicts(entry);
        let importable_drift = MIRROR_FILES
            .iter()
            .enumerate()
            .filter(|(_, name)| **name != "questions.md")
            .any(|(index, name)| {
                verdicts[index] == FileAudit::Drifted
                    && resolved.root.join(format!("{rel_dir}/{name}")).exists()
            })
            // TCK-0131/5yyv: pulled events replay through the same
            // regeneration (after the documents); a broken log reports
            // its conflict from there.
            || entry.logs.iter().any(LogState::needs_import);
        if importable_drift {
            let report = mirror::regenerate_ticket(resolved, &entry.ticket.id)?;
            changed |= !report.imported.is_empty() || !report.written.is_empty();
            imported.extend(report.imported);
            conflicts.extend(report.conflicts);
            notes.extend(report.notes);
            // TCK-5yyv: a replay moved the rows (and a pulled title the
            // directory) — the preloaded reconcile inputs are stale.
            let asset_report = mirror::assets::reconcile_ticket(resolved, &entry.ticket.id)?;
            changed |= !asset_report.imported.is_empty() || !asset_report.written.is_empty();
            imported.extend(asset_report.imported);
            conflicts.extend(asset_report.conflicts);
            notes.extend(asset_report.notes);
        } else {
            if entry.view_absent {
                // TCK-h33c: the local view is regenerated quietly (no
                // report line — absent is normal, never `missing`).
                let report = mirror::regenerate_questions(resolved, &entry.ticket.id)?;
                changed |= !report.written.is_empty();
                conflicts.extend(report.conflicts);
            }
            // TCK-0131: a union merge of already-shared events — the same
            // set in new bytes: record them, quietly (no rewrite).
            let [discussion, assets] = &entry.logs;
            if *discussion == LogState::CleanUnrecorded {
                eventlog::write::<crate::discussion::Op>(resolved, rel_dir, &entry.ticket)?;
            }
            if *assets == LogState::CleanUnrecorded {
                eventlog::write::<crate::asset_log::Op>(resolved, rel_dir, &entry.ticket)?;
            }
            conflicts.extend(mirror::import::static_conflicts(
                &resolved.root,
                &mirror,
                &entry.ticket,
                verdicts,
            )?);
            // TCK-0086: the asset reconcile runs for every in-scope ticket —
            // orphans adopt, byte drift imports, removal windows finish, and
            // missing/existential cases raise their conflict records. All
            // inputs are preloaded (batched reads above).
            let empty = Vec::new();
            let rows = assets_by_ticket.get(&entry.ticket.id).unwrap_or(&empty);
            let asset_report =
                mirror::assets::reconcile_one(resolved, &entry.ticket, &mirror, rows)?;
            changed |= !asset_report.imported.is_empty() || !asset_report.written.is_empty();
            imported.extend(asset_report.imported);
            conflicts.extend(asset_report.conflicts);
            // TCK-4wqq: the type refresh reports on the notes channel.
            notes.extend(asset_report.notes);
        }
    }

    // Adoption scan over the extra directories (id matches no ticket row):
    // one with a ticket.md and no mirror_state rows is adopted; anything
    // else stays extra (reported by the audit), and a failed adoption
    // adds its conflict record on top.
    let names: Vec<String> = audit
        .extra
        .iter()
        .filter_map(|dir| dir.rsplit_once('/').map(|(_, name)| name.to_string()))
        .collect();
    let adoptions = adopt_new_dirs(resolved, &names)?;
    changed |= adoptions.changed;
    adopted.extend(adoptions.adopted);
    conflicts.extend(adoptions.conflicts);
    // TCK-0132: theme removals last — a pull that retargets tickets and
    // deletes their theme lands in this one pass.
    let removals = mirror::themes::pass(resolved, mirror::themes::Phase::Removals)?;
    changed |= removals.changed();
    imported.extend(removals.imported);
    conflicts.extend(removals.conflicts);
    Ok((conflicts, changed))
}

/// What [`adopt_new_dirs`] did.
#[derive(Debug, Default)]
pub(crate) struct Adoptions {
    pub adopted: Vec<AdoptionNote>,
    pub conflicts: Vec<ConflictRecord>,
    /// Anything was adopted (the world changed).
    pub changed: bool,
}

/// Adopt the task-dir directories `names` (TCK-0017; extracted by
/// TCK-0134 so the mutation pre-flight adopts a pull's new directories
/// with exactly the sync rules): each adoption-shaped one (`<ID>-slug`
/// with a `ticket.md`) with no `mirror_state` rows is adopted; anything
/// else is skipped (it stays extra). Parent and link edges land once
/// every directory of the batch exists (a child may sort before its
/// parent).
pub(crate) fn adopt_new_dirs(
    resolved: &ResolvedProject,
    names: &[String],
) -> Result<Adoptions, TicketError> {
    let rel_task = mirror::relative_task_dir(resolved)?;
    let mut out = Adoptions::default();
    let mut pending_parents: Vec<(AdoptionNote, mirror::import::PendingLinks)> = Vec::new();
    // TCK-stcf: one task-dir listing and one `_purged.log` read for the
    // whole batch (built at the first candidate — an ordinary mutation's
    // pre-flight with nothing to adopt pays nothing). The caller holds
    // the mirror lock, so the listing stays valid but for the pass's own
    // renames and creations, which the regeneration records into it.
    let _lock = mirror::lock::acquire(resolved)?;
    let mut pass: Option<mirror::import::AdoptionPass> = None;
    for name in names {
        let Some(id) = ticket_dir_id(name) else {
            continue;
        };
        if !resolved.task_dir.join(name).join("ticket.md").is_file() {
            continue; // not adoption-shaped; stays extra
        }
        if !resolved
            .store
            .mirror_states_with_prefix(&format!("{rel_task}/{id}-"))?
            .is_empty()
        {
            continue; // recorded state exists; stays extra
        }
        let pass = match &mut pass {
            Some(pass) => pass,
            None => pass.insert(mirror::import::AdoptionPass::new(resolved, &rel_task)?),
        };
        match mirror::import::adopt_dir(resolved, &rel_task, name, &id, pass)? {
            mirror::import::AdoptOutcome::Adopted(note, records) => {
                out.changed = true;
                out.adopted.push(note);
                out.conflicts.extend(records);
            }
            mirror::import::AdoptOutcome::AdoptedPending(note, pending) => {
                out.changed = true;
                pending_parents.push((note, pending));
            }
            mirror::import::AdoptOutcome::Conflict(record) => out.conflicts.push(record),
        }
    }
    // TCK-0116/TCK-0132: parent and link edges once every directory of
    // the run exists (a child may sort before its parent).
    for (note, pending) in pending_parents {
        // Pending entries exist only after an adoption, so the pass does.
        let pass = match &mut pass {
            Some(pass) => pass,
            None => pass.insert(mirror::import::AdoptionPass::new(resolved, &rel_task)?),
        };
        out.conflicts.extend(mirror::import::finish_adoption(
            resolved, &note, &pending, pass,
        )?);
        out.adopted.push(note);
    }
    Ok(out)
}

/// The audit pass itself: classify every ticket in scope, then detect
/// extra directories and stray temp files in one walk of the task dir.
fn run_audit(resolved: &ResolvedProject, all: bool) -> Result<Audit, TicketError> {
    let scope = TicketFilter {
        deleted: if all {
            DeletedFilter::Include
        } else {
            DeletedFilter::Exclude
        },
        ..TicketFilter::default()
    };
    let mut audit = Audit {
        // TCK-0103: one readdir finds every id two directories share.
        duplicates: mirror::duplicate_ids(resolved)?,
        ..Audit::default()
    };
    let duplicated: std::collections::HashSet<String> =
        audit.duplicates.iter().map(|dup| dup.id.clone()).collect();
    let tickets = resolved.store.list_tickets(&scope)?;
    let ids: Vec<String> = tickets.iter().map(|ticket| ticket.id.clone()).collect();
    // TCK-0086: one whole-table asset read, grouped by ticket — the
    // per-ticket asset verdicts ride the same parallel workers (the rows
    // travel with the pair; the worker stays store-free).
    let mut assets_by_ticket: HashMap<String, Vec<crate::model::Asset>> = HashMap::new();
    for asset in resolved.store.list_all_assets()? {
        assets_by_ticket
            .entry(asset.ticket.clone())
            .or_default()
            .push(asset);
    }
    // One whole-table mirror_state read for the whole audit (the
    // per-ticket prefix scan was O(tickets x rows) — the TCK-0031 perf
    // fixture put 10k tickets x 30k rows in the minutes).
    let located = mirror::locate_tickets(resolved, &ids)?;
    // The classification is file-I/O bound — one read + one sha256 per
    // mirror file — and tickets are independent, so the reads fan out
    // across cores (TCK-0031 perf: 30k sequential double reads was ~9 s
    // on the 10k fixture; each file is now read ONCE, serving both the
    // verdict and the stale count). Errors propagate in ticket order.
    // Pair every ticket with its prelocated mirror BEFORE threading (an
    // id locate_tickets somehow missed falls back to the real single
    // locator here, on the main thread, where the store is reachable).
    // TCK-0131/5yyv: one read of every ticket's eid set, per log.
    let mut discussion_eids = resolved.store.discussion_eids_all()?;
    let mut asset_eids = resolved.store.asset_eids_all()?;
    let mut pairs: Vec<(
        Ticket,
        crate::mirror::TicketMirror,
        Vec<crate::model::Asset>,
        LogEids,
    )> = Vec::with_capacity(tickets.len());
    for ticket in tickets {
        let mirror = match located.get(&ticket.id) {
            Some(mirror) => mirror.clone(),
            None => locate_ticket(resolved, &ticket.id)?, // unreachable by construction
        };
        let assets = assets_by_ticket.remove(&ticket.id).unwrap_or_default();
        let eids = [
            discussion_eids.remove(&ticket.id).unwrap_or_default(),
            asset_eids.remove(&ticket.id).unwrap_or_default(),
        ];
        pairs.push((ticket, mirror, assets, eids));
    }
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 8);
    let chunk_size = pairs.len().div_ceil(workers).max(1);
    let root = resolved.root.clone();
    let results: Vec<Result<(TicketAudit, usize), TicketError>> = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for chunk in pairs.chunks(chunk_size) {
            let root = &root;
            let duplicated = &duplicated;
            handles.push(scope.spawn(move || {
                chunk
                    .iter()
                    .map(|(ticket, mirror, assets, eids)| {
                        if duplicated.contains(&ticket.id) {
                            Ok((duplicate_ticket_audit(mirror, ticket), 0))
                        } else {
                            audit_one_ticket(root, mirror, ticket, assets, eids)
                        }
                    })
                    .collect::<Vec<_>>()
            }));
        }
        let mut out = Vec::new();
        for handle in handles {
            // A worker panic is a bug: re-raise it on this thread unchanged.
            out.extend(
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            );
        }
        out
    });
    for result in results {
        let (entry, stale) = result?;
        audit.stale += stale;
        audit.tickets.push(entry);
    }
    // One walk of the task dir: extra detection + stray temp files.
    // Extras are directories matching the `<ID>-slug` shape whose id
    // matches NO ticket row — tombstones included (their directories are
    // retained by design and audited only under --all, never "extra").
    let rel_task = mirror::relative_task_dir(resolved)?;
    let known_ids: Vec<String> = resolved
        .store
        .list_tickets(&TicketFilter {
            deleted: DeletedFilter::Include,
            ..TicketFilter::default()
        })?
        .into_iter()
        .map(|ticket| ticket.id)
        .collect();
    for dir in subdirectories(&resolved.task_dir)? {
        if let Some(id) = ticket_dir_id(&dir) {
            let rel_dir = format!("{rel_task}/{dir}");
            // A duplicate-id directory is a conflict, never extra (and so
            // never adopted — the adoption scan walks the extras).
            let duplicate = audit
                .duplicates
                .iter()
                .any(|dup| dup.dirs.contains(&rel_dir));
            if !known_ids.contains(&id) && !duplicate {
                audit.extra.push(rel_dir);
            }
        }
        let abs_dir = resolved.task_dir.join(&dir);
        for file in subdirectory_files(&abs_dir)? {
            if file.starts_with(".tmp") {
                audit.strays.push(format!("{rel_task}/{dir}/{file}"));
            }
        }
    }
    Ok(audit)
}

/// A ticket's known eids per event log, [`mirror::EVENT_LOGS`] order.
type LogEids = [std::collections::HashSet<String>; 2];

/// Every event log's verdict, [`mirror::EVENT_LOGS`] order.
fn classify_logs(
    bytes: [Option<&[u8]>; 2],
    mirror: &crate::mirror::TicketMirror,
    eids: &LogEids,
) -> [LogState; 2] {
    use crate::{asset_log, discussion};
    [
        eventlog::classify_bytes::<discussion::Op>(
            bytes[0],
            &eventlog::recorded_hashes::<discussion::Op>(mirror),
            Some(&eids[0]),
        ),
        eventlog::classify_bytes::<asset_log::Op>(
            bytes[1],
            &eventlog::recorded_hashes::<asset_log::Op>(mirror),
            Some(&eids[1]),
        ),
    ]
}

/// The audit entry of a ticket whose id two or more directories carry
/// (TCK-0103): `conflict`, nothing classified — reading either
/// directory's files as "the" mirror would be the silent pick.
fn duplicate_ticket_audit(mirror: &crate::mirror::TicketMirror, ticket: &Ticket) -> TicketAudit {
    TicketAudit {
        ticket: ticket.clone(),
        rel_dir: mirror
            .rel_dir
            .clone()
            .unwrap_or_else(|| format!("{}/{}", mirror.rel_task, expected_dir_name(ticket))),
        dir_gone: false,
        state: "conflict",
        files: Vec::new(),
        assets: Vec::new(),
        duplicate: true,
        outdated: false,
        logs: [LogState::Absent, LogState::Absent],
        view_absent: false,
    }
}

/// The read-only audit's record for a hand edit the mutating pass would
/// import (TCK-0020): it points at the POST surface instead of importing.
fn not_imported_yet(path: String, bytes: &[u8], ticket: &Ticket) -> ConflictRecord {
    ConflictRecord {
        path,
        file_hash: file_hash(bytes),
        db_rev: ticket.revision.clone(),
        reason: "hand edit not imported yet — a mutating pass (ticket sync, or POST \
                 /api/projects/{CODE}/sync) imports it"
            .to_string(),
        duplicate: None,
        regressed: None,
    }
}

/// One ticket's per-file verdicts in [`MIRROR_FILES`] order, looked up by
/// name (TCK-0130: `history.log`, and since TCK-z7vr `report.md`, is listed only
/// when the ticket has or had one — an unlisted file reads as `Missing`, which no import, static
/// conflict or repair path acts on).
fn file_verdicts(entry: &TicketAudit) -> [FileAudit; MIRROR_FILES.len()] {
    MIRROR_FILES.map(|name| {
        let suffix = format!("/{name}");
        entry
            .files
            .iter()
            .find(|(path, _)| path.ends_with(&suffix))
            .map(|(_, verdict)| *verdict)
            .unwrap_or(FileAudit::Missing)
    })
}

/// The conflict records of every duplicated id (TCK-0103): one per
/// directory, `db_rev` from the id's ticket row when there is one.
fn duplicate_records(
    resolved: &ResolvedProject,
    audit: &Audit,
) -> Result<Vec<ConflictRecord>, TicketError> {
    let mut records = Vec::new();
    for duplicate in &audit.duplicates {
        let db_rev = match audit.tickets.iter().find(|t| t.ticket.id == duplicate.id) {
            Some(entry) => entry.ticket.revision.clone(),
            None => resolved
                .store
                .get_ticket(&duplicate.id)?
                .map(|ticket| ticket.revision)
                .unwrap_or_default(),
        };
        records.extend(duplicate.records(resolved, &db_rev));
    }
    Ok(records)
}

/// The informational `stale` count (TCK-0011 forward note, spec-silent):
/// how many of the ticket's present mirror files carry bytes that match a
/// recorded hash while NO matching row carries the CURRENT revision — the
/// healed crash window (the DB moved, the file write never landed, the
/// bytes still equal an older generation). Clean by classification, never
/// attention; the next ordinary write refreshes the rows.
/// One ticket's audit entry + stale-file count, from ONE read per mirror
/// file (the parallel worker body — pure given `root`, the prelocated
/// [`mirror::TicketMirror`] set, and the ticket row; never the non-`Sync`
/// store). Verdict semantics are [`classify_mirror_file_at`]'s; the stale
/// count is the old `stale_file_count`'s (bytes match a recorded hash
/// whose revision predates the current one — the crash-window heal case).
fn audit_one_ticket(
    root: &Path,
    mirror: &crate::mirror::TicketMirror,
    ticket: &Ticket,
    assets: &[crate::model::Asset],
    eids: &LogEids,
) -> Result<(TicketAudit, usize), TicketError> {
    let dir_gone = mirror.rel_dir.is_none();
    // The directory the audit reports: the on-disk one, or (gone) the
    // registered prefix, or the name regeneration would create.
    let rel_dir = match (&mirror.rel_dir, mirror.states.first()) {
        (Some(dir), _) => dir.clone(),
        (None, Some(state)) => state
            .path
            .rsplit_once('/')
            .map(|(dir, _)| dir.to_string())
            .unwrap_or_else(|| mirror.rel_task.clone()),
        (None, None) => format!("{}/{}", mirror.rel_task, expected_dir_name(ticket)),
    };
    let mut files: Vec<(String, FileAudit)> = Vec::with_capacity(MIRROR_FILES.len());
    let mut asset_verdicts: Vec<(String, FileAudit)> = Vec::new();
    let mut stale = 0usize;
    let mut any_drifted = false;
    let mut any_missing = false;
    let mut outdated = false;
    let mut view_absent = false;
    if dir_gone {
        // classify_mirror_file's contract: no directory on disk at all —
        // every file is Missing (repair recreates the whole directory;
        // reading paths under the expected name would misclassify the
        // recorded rows as deleted-with-hash drift).
        for name in MIRROR_FILES {
            // TCK-0130: an empty history has no log to miss.
            if name == mirror::HISTORY_LOG && !mirror::history_log_expected(ticket) {
                continue;
            }
            // TCK-z7vr: nor has an empty report a file.
            if name == mirror::REPORT_MD && ticket.report.is_empty() {
                continue;
            }
            files.push((format!("{rel_dir}/{name}"), FileAudit::Missing));
        }
        let logs = classify_logs([None, None], mirror, eids);
        for (name, log) in mirror::EVENT_LOGS.iter().zip(&logs) {
            if *log != LogState::Absent {
                files.push((format!("{rel_dir}/{name}"), FileAudit::Missing));
            }
        }
        return Ok((
            TicketAudit {
                files,
                assets: Vec::new(),
                state: "missing",
                ticket: ticket.clone(),
                rel_dir,
                dir_gone,
                duplicate: false,
                outdated: false,
                logs,
                view_absent: false,
            },
            stale,
        ));
    }
    for name in MIRROR_FILES {
        let rel_path = format!("{rel_dir}/{name}");
        let recorded: Vec<&str> = mirror
            .states
            .iter()
            .filter(|state| mirror::is_ticket_file(&state.path, name))
            .map(|state| state.hash.as_str())
            .collect();
        let verdict = match std::fs::read(root.join(&rel_path)) {
            Ok(bytes) => {
                let hash = crate::hashes::file_hash(&bytes);
                if recorded.contains(&hash.as_str()) {
                    let matching: Vec<&crate::model::MirrorState> = mirror
                        .states
                        .iter()
                        .filter(|state| {
                            mirror::is_ticket_file(&state.path, name) && state.hash == hash
                        })
                        .collect();
                    if !matching.is_empty()
                        && matching
                            .iter()
                            .all(|state| state.ticket_revision != ticket.revision)
                    {
                        stale += 1;
                    }
                    // TCK-0129: a clean ticket.md in an older layout —
                    // the same bytes, no second read.
                    if name == "ticket.md"
                        && (mirror::import::frontmatter_outdated(&bytes)
                            || mirror::import::rank_outdated(&bytes, ticket))
                    {
                        outdated = true;
                    }
                    // TCK-0130: a clean log behind the database's history
                    // (the crash window between the ticket.md and the log
                    // writes) — the catch-up rewrites it, so a commit
                    // never keeps carrying the mismatch.
                    if name == mirror::HISTORY_LOG
                        && bytes != mirror::render_history_log(ticket).as_bytes()
                    {
                        outdated = true;
                    }
                    FileAudit::Clean
                } else {
                    any_drifted = true;
                    FileAudit::Drifted
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if recorded.is_empty() && name == mirror::HISTORY_LOG {
                    // TCK-0130: no log yet. Normal for an empty history
                    // (nothing listed); otherwise the catch-up writes it —
                    // the upgrade of a clean `history:` block file, or the
                    // crash window of a first log write — never attention
                    // (writing an absent file cannot destroy a hand edit).
                    if !mirror::history_log_expected(ticket) {
                        continue;
                    }
                    outdated = true;
                    FileAudit::Missing
                } else if recorded.is_empty() && name == mirror::REPORT_MD {
                    // TCK-z7vr: the same for the report — no file without
                    // one, and the catch-up writes the first file a crash
                    // kept back.
                    if ticket.report.is_empty() {
                        continue;
                    }
                    outdated = true;
                    FileAudit::Missing
                } else if name == mirror::QUESTIONS_MD {
                    // TCK-h33c: the local, git-ignored view — absent is
                    // normal (recorded row or not); the mutating sync
                    // writes it quietly. Not listed, never attention.
                    view_absent = true;
                    continue;
                } else if recorded.is_empty() {
                    any_missing = true;
                    FileAudit::Missing
                } else {
                    any_drifted = true;
                    FileAudit::Drifted
                }
            }
            Err(err) => {
                return Err(TicketError::new(
                    crate::error::ErrorKind::Io,
                    format!("cannot read the mirror file {rel_path}: {err}"),
                ));
            }
        };
        files.push((rel_path, verdict));
    }
    // TCK-0131: the event logs, judged by their event SETS (never by the
    // revision guard): equal sets are clean in any line order; an absent
    // or behind log is the quiet catch-up (never attention); new events
    // are importable drift; an unreadable log is a conflict.
    let mut log_bytes: [Option<Vec<u8>>; 2] = [None, None];
    for (name, slot) in mirror::EVENT_LOGS.iter().zip(&mut log_bytes) {
        let log_path = format!("{rel_dir}/{name}");
        *slot = match std::fs::read(root.join(&log_path)) {
            Ok(bytes) => Some(bytes),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => {
                return Err(TicketError::new(
                    crate::error::ErrorKind::Io,
                    format!("cannot read the mirror file {log_path}: {err}"),
                ));
            }
        };
    }
    let logs = classify_logs(
        [log_bytes[0].as_deref(), log_bytes[1].as_deref()],
        mirror,
        eids,
    );
    for ((name, bytes), log) in mirror::EVENT_LOGS.iter().zip(&log_bytes).zip(&logs) {
        if *log == LogState::Absent {
            continue;
        }
        let verdict = log.file_audit(bytes.is_some());
        any_drifted |= verdict == FileAudit::Drifted;
        outdated |= *log == LogState::Behind;
        files.push((format!("{rel_dir}/{name}"), verdict));
    }
    // TCK-0086: the asset rows audit alongside the three files. Byte drift
    // (or a missing file) on a live row is attention; a tombstoned row
    // whose file was REPLACED is attention (an untouched tombstone file is
    // the removal crash window — it finishes cleanly, never attention).
    for asset in assets {
        let rel_path = format!("{}/assets/{}", rel_dir, asset.filename);
        let verdict = match std::fs::read(root.join(&rel_path)) {
            Ok(bytes) => {
                if file_hash(&bytes) == asset.sha256 {
                    FileAudit::Clean
                } else {
                    any_drifted = true;
                    FileAudit::Drifted
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if asset.deleted_at.is_none() {
                    any_drifted = true;
                    FileAudit::Drifted
                } else {
                    FileAudit::Clean
                }
            }
            Err(err) => {
                return Err(TicketError::new(
                    crate::error::ErrorKind::Io,
                    format!("cannot read the asset file {rel_path}: {err}"),
                ));
            }
        };
        asset_verdicts.push((rel_path, verdict));
    }
    let state = if any_drifted {
        "conflict"
    } else if dir_gone || any_missing {
        "missing"
    } else {
        "clean"
    };
    Ok((
        TicketAudit {
            files,
            assets: asset_verdicts,
            state,
            ticket: ticket.clone(),
            rel_dir,
            dir_gone,
            duplicate: false,
            // Only a fully clean ticket is regenerated by the catch-up; a
            // drifted sibling sends it through the import pass instead.
            outdated: outdated && state == "clean",
            logs,
            view_absent,
        },
        stale,
    ))
}

/// Directory names directly under `dir`, sorted. A missing `dir` (task
/// dir not yet created) is simply empty; other I/O failures propagate.
fn subdirectories(dir: &Path) -> Result<Vec<String>, TicketError> {
    list_names(dir, |entry| entry.path().is_dir())
}

/// File names directly under `dir`, sorted (missing dir → empty).
fn subdirectory_files(dir: &Path) -> Result<Vec<String>, TicketError> {
    list_names(dir, |entry| entry.path().is_file())
}

fn list_names(
    dir: &Path,
    keep: impl Fn(&std::fs::DirEntry) -> bool,
) -> Result<Vec<String>, TicketError> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(TicketError::new(
                ErrorKind::Io,
                format!("cannot list the directory {}: {err}", dir.display()),
            ));
        }
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| keep(entry))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    Ok(names)
}

/// The expected directory name for a ticket with no rows and no directory
/// (what regeneration would create). Public for the brief renderer's
/// mirror line (TCK-0064), which must reuse this `<ID>-<slug>` logic
/// rather than re-derive it.
pub fn expected_dir_name(ticket: &Ticket) -> String {
    format!("{}-{}", ticket.id, slug_for(&ticket.title))
}

/// Extract the ticket id of a `<ID>-slug` directory name, or `None` when
/// the name does not match the extra-detection shape (TCK-0128): a
/// shortcode-shaped prefix `[A-Z][A-Z0-9-]*`, then a hash suffix
/// (`-k3v9`, lowercase Crockford with a letter — the first such segment
/// ends the id) or a legacy suffix (`-0042`, 4+ digits — the longest
/// matching prefix wins, the historical greedy rule), then `-` and the
/// slug ([`crate::ids::dir_id_any`]). Anything else — user files like
/// `README.md`, random directories — returns `None` and is ignored, never
/// touched. Shortcode-agnostic on purpose (other projects' ids are
/// reported as extra too). Public for the shape-matrix test.
pub fn ticket_dir_id(name: &str) -> Option<String> {
    crate::ids::dir_id_any(name).map(str::to_string)
}

/// A `--keep-file`/`--keep-db` spec with its `<ID>:` part resolved
/// (TCK-0128: a legacy id names its migrated ticket). Path specs pass
/// through unchanged.
fn resolve_keep_spec(resolved: &ResolvedProject, spec: &str) -> Result<String, TicketError> {
    match spec.split_once(':') {
        Some((id, rest)) if !id.contains('/') => {
            Ok(format!("{}:{rest}", resolved.store.resolve_ticket_id(id)?))
        }
        _ => Ok(spec.to_string()),
    }
}

/// The bootstrap hint (TCK-0102, keyed on the TCK-gchx marker): a
/// database never reconciled with its task dir (`.ticket/ticket.db` is
/// gitignored — every git worktree and fresh clone starts without one)
/// while the task dir holds adoption-shaped directories
/// (`<SHORTCODE>-<id>-<slug>` with a `ticket.md`, either id shape) whose
/// tickets the database does not know. Those tickets are invisible —
/// and every mutation refuses — until `ticket sync` adopts them. Keyed on
/// the `bootstrap.adopted` marker, not on the row count: one ticket
/// created before the marker existed no longer silences it. Cheap: one
/// `mirror_meta` read once bootstrapped; the readdir runs only while the
/// marker is unset. Never writes. `None` = nothing to say. The CLI's
/// [`crate::project::resolution::resolve`] prints it on stderr.
pub fn adoption_hint(resolved: &ResolvedProject) -> Result<Option<String>, TicketError> {
    let mirror::checkout::BootstrapState::Unadopted(count) =
        mirror::checkout::bootstrap_state(resolved)?
    else {
        return Ok(None);
    };
    let pronoun = if count == 1 { "it" } else { "them" };
    Ok(Some(format!(
        "warning: {} — run `ticket sync` to adopt {pronoun}",
        mirror::checkout::unadopted_phrase(resolved, count)
    )))
}

/// The repair pass (TCK-0011 `--repair`): create ONLY what is missing —
/// whole directories via full regeneration (nothing on disk to destroy),
/// single absent-without-row files via [`mirror::repair_missing_files`].
/// Conflicted files are never touched; extra directories are never
/// touched. Returns the paths created.
fn run_repair(resolved: &ResolvedProject, audit: &Audit) -> Result<Vec<String>, TicketError> {
    let mut created = Vec::new();
    let repairable: Vec<&TicketAudit> = audit
        .tickets
        .iter()
        .filter(|entry| entry.state == "missing")
        .collect();
    if repairable.is_empty() {
        return Ok(created);
    }
    let ids: Vec<String> = repairable
        .iter()
        .map(|entry| entry.ticket.id.clone())
        .collect();
    let located = mirror::locate_tickets(resolved, &ids)?;
    for entry in repairable {
        let Some(mirror) = located.get(&entry.ticket.id) else {
            continue; // unreachable; nothing repairable without a location
        };
        if entry.dir_gone {
            let report = mirror::regenerate_ticket(resolved, &entry.ticket.id)?;
            created.extend(report.written);
        } else {
            created.extend(mirror::repair_missing_files(
                resolved,
                &entry.ticket.id,
                mirror,
            )?);
        }
    }
    Ok(created)
}

#[cfg(test)]
mod tests {
    //! TCK-r5p0: the store-free report helpers.
    use super::*;
    use crate::mirror::DuplicateId;
    use crate::model::TicketStatus;
    use crate::store::{NewTicket, Store};

    fn tickets(n: usize) -> (tempfile::TempDir, Vec<Ticket>) {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path()).unwrap().with_id_seed(7);
        let tickets = (0..n)
            .map(|i| {
                store
                    .create_ticket(
                        "TCK",
                        NewTicket {
                            title: format!("T{i}"),
                            status: TicketStatus::Todo,
                            theme: None,
                            release: None,
                        },
                    )
                    .unwrap()
            })
            .collect();
        (tmp, tickets)
    }

    fn entry(ticket: &Ticket, state: &'static str, files: &[(&str, FileAudit)]) -> TicketAudit {
        let rel_dir = format!("docs/tasks/{}-Slug", ticket.id);
        TicketAudit {
            ticket: ticket.clone(),
            files: files
                .iter()
                .map(|(name, verdict)| (format!("{rel_dir}/{name}"), *verdict))
                .collect(),
            rel_dir,
            dir_gone: false,
            state,
            assets: Vec::new(),
            duplicate: false,
            outdated: false,
            logs: [LogState::Absent, LogState::Absent],
            view_absent: false,
        }
    }

    fn tombstone(mut ticket: Ticket) -> Ticket {
        ticket.deleted_at = Some("2026-11-01T00:00:00Z".into());
        ticket
    }

    fn record(path: &str) -> ConflictRecord {
        ConflictRecord {
            path: path.into(),
            file_hash: String::new(),
            db_rev: String::new(),
            reason: "r".into(),
            duplicate: None,
            regressed: None,
        }
    }

    fn dir_of(ticket: &Ticket) -> String {
        format!("docs/tasks/{}-Slug", ticket.id)
    }

    #[test]
    fn file_verdicts_follow_mirror_files_order_and_default_missing() {
        let (_tmp, t) = tickets(1);
        // Listed out of order, history.log unlisted (a legacy ticket).
        let listed = entry(
            &t[0],
            "conflict",
            &[
                ("questions.md", FileAudit::Clean),
                ("spec.md", FileAudit::Drifted),
                ("ticket.md", FileAudit::Clean),
            ],
        );
        assert_eq!(
            file_verdicts(&listed),
            [
                FileAudit::Clean,
                FileAudit::Drifted,
                FileAudit::Clean,
                FileAudit::Missing,
                FileAudit::Missing
            ]
        );
        let bare = entry(&t[0], "missing", &[]);
        assert_eq!(file_verdicts(&bare), [FileAudit::Missing; 5]);
        // Matched by `/<name>` suffix: a longer name ending the same way
        // does not count.
        let lookalike = entry(&t[0], "clean", &[("not-spec.md", FileAudit::Drifted)]);
        assert_eq!(file_verdicts(&lookalike)[1], FileAudit::Missing);
    }

    #[test]
    fn report_scope_hides_quiet_tombstones_unless_all() {
        let (_tmp, t) = tickets(3);
        let audit = Audit {
            tickets: vec![
                entry(&t[0], "clean", &[]),
                entry(&tombstone(t[1].clone()), "clean", &[]),
                entry(&tombstone(t[2].clone()), "conflict", &[]),
            ],
            ..Audit::default()
        };
        let ids = |audit: &Audit| -> Vec<String> {
            audit.tickets.iter().map(|e| e.ticket.id.clone()).collect()
        };
        assert_eq!(
            ids(&report_scope(&audit, false)),
            vec![t[0].id.clone(), t[2].id.clone()],
            "a tombstone stays only while it needs a human"
        );
        assert_eq!(ids(&report_scope(&audit, true)), ids(&audit));
    }

    #[test]
    fn every_record_counts_and_a_duplicated_id_once() {
        let (_tmp, t) = tickets(2);
        let file = |ticket: &Ticket, name: &str| format!("{}/{name}", dir_of(ticket));
        let duplicate = DuplicateId {
            id: t[1].id.clone(),
            dirs: Vec::new(),
            registered: None,
            next_free_id: String::new(),
        };
        let twin = |dir: &str| ConflictRecord {
            duplicate: Some(duplicate.clone()),
            ..record(dir)
        };
        let cases: Vec<(&str, Vec<ConflictRecord>, usize)> = vec![
            ("none", vec![], 0),
            (
                "one ticket's records",
                vec![
                    record(&file(&t[0], "spec.md")),
                    record(&file(&t[0], "assets/a.png")),
                    record(&file(&t[0], "assets/b.png")),
                ],
                3,
            ),
            (
                "an id-less path",
                vec![record("docs/tasks/_themes/a.md")],
                1,
            ),
            (
                "one duplicated id, two directories",
                vec![twin("docs/tasks/X-a"), twin("docs/tasks/X-b")],
                1,
            ),
        ];
        for (name, conflicts, expected) in cases {
            assert_eq!(conflict_count(&conflicts), expected, "{name}");
        }
    }

    /// A drifted file without a record gets one — but not the asset log
    /// while the record is the name it shares, nor the files it holds back.
    #[test]
    fn every_drifted_file_has_a_record() {
        let (_tmp, t) = tickets(1);
        let path = |name: &str| format!("{}/{name}", dir_of(&t[0]));
        let mut drifted = entry(
            &t[0],
            "conflict",
            &[
                ("spec.md", FileAudit::Drifted),
                (ASSET_LOG, FileAudit::Drifted),
            ],
        );
        drifted.assets = vec![(path("assets/a.png"), FileAudit::Drifted)];
        drifted.logs[1] = LogState::Ahead;
        let paths = |ticket: &TicketAudit, conflicts: Vec<ConflictRecord>| -> Vec<String> {
            let audit = Audit {
                tickets: vec![ticket.clone()],
                ..Audit::default()
            };
            report_conflicts(&audit, conflicts)
                .into_iter()
                .map(|record| record.path)
                .collect()
        };
        assert_eq!(
            paths(&drifted, vec![record(&path("assets/b.png"))]),
            [path("assets/b.png"), path("spec.md")]
        );
        assert_eq!(
            paths(&drifted, vec![]),
            [path(ASSET_LOG), path("spec.md")],
            "nothing else speaks for the log"
        );
        drifted.logs[1] = LogState::Clean;
        drifted.files.pop();
        assert_eq!(
            paths(&drifted, vec![]),
            [path("assets/a.png"), path("spec.md")]
        );
    }
}
