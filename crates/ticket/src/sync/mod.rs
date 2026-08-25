//! `ticket sync` — the mirror convergence engine (TCK-0011 audit +
//! TCK-0017 import/adoption, SPEC §5.2.1 + §6). One run:
//!
//! 1. (optional, `--reindex`) rebuilds the FTS index — a pure database
//!    write, never blocked by mirror state;
//! 2. **imports**: walks every ticket in scope; a hand-edited
//!    `ticket.md`/`spec.md` whose database side has not moved since
//!    generation is imported through the normal mutation helpers (the
//!    guard inside [`mirror::regenerate_ticket`] does the work — the same
//!    single-op path any mutating command takes);
//! 3. **adopts**: a task-dir entry shaped `<ID>-slug` with a `ticket.md`,
//!    no ticket row and no `mirror_state` rows becomes a ticket
//!    (the plan §8 cutover path — works when the whole backlog is
//!    hand-authored; see [`mirror::import`]);
//! 4. audits what remains — per-file **clean / drifted / missing**
//!    classification, **conflict** records for every un-importable drift
//!    (both sides changed, unparsable/invalid, `questions.md` edits
//!    (Q-034), deleted-with-recorded-hash), and **extra** directories
//!    whose id matches no ticket row at all;
//! 5. (optional, `--repair`) creates ONLY missing files/directories —
//!    writing a missing file cannot destroy a hand edit (SPEC §5.2.1);
//!    conflicts are never resolved here (`--keep-file`/`--keep-db` land
//!    with TCK-0018).
//!
//! Exit codes: `0` when only imports/adoptions happened (or nothing at
//! all) · `2` while conflicts/missing/extra remain · `1` operational
//! error. The report travels the success envelope (`ok:true` under
//! `--json`) — exit code 2 is the attention signal (the same mechanism as
//! mutation conflict warnings).
//!
//! Scope: non-deleted tickets by default, tombstoned ones with `--all`
//! (their directories are retained by design, SPEC §5.2, so they are
//! never "extra" — extra means the id matches no ticket row at all).
//! User files and non-matching directory names under the task dir are
//! ignored and never touched.

use std::path::Path;

use serde_json::{json, Value};

use crate::cli::CliContext;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::mirror::import::{AdoptionNote, ConflictRecord, ImportNote};
use crate::mirror::{self, classify_mirror_file, locate_ticket, slug_for, FileAudit, MIRROR_FILES};
use crate::model::Ticket;
use crate::project::resolution::{resolve, ResolvedProject};
use crate::store::{DeletedFilter, TicketFilter};

/// `ticket sync [--all] [--repair] [--reindex] [--keep-file PATH]
/// [--keep-db PATH]` (env wrapper). The conflict-resolution flags parse
/// (SPEC §6 pins them) but their behavior is TCK-0018 — passing one is a
/// not-implemented error naming that ticket rather than silently ignoring
/// a resolution request.
pub fn cmd_sync(
    keep_file: Option<&str>,
    keep_db: Option<&str>,
    all: bool,
    repair: bool,
    reindex: bool,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    if keep_file.is_some() || keep_db.is_some() {
        return Err(TicketError::new(
            ErrorKind::NotImplemented,
            "not-implemented: conflict resolution lands in TCK-0018 — sync imports and adopts \
             (`ticket sync`), reports conflicts, and repairs missing files only",
        )
        .with_details(json!({ "ticket": "TCK-0018" })));
    }
    let resolved = resolve(ctx)?;
    sync_with(&resolved, all, repair, reindex)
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
}

impl Audit {
    /// (conflicted tickets, missing tickets, extra dirs, clean tickets).
    fn counts(&self) -> (usize, usize, usize, usize) {
        let conflicts = self
            .tickets
            .iter()
            .filter(|t| t.state == "conflict")
            .count();
        let missing = self.tickets.iter().filter(|t| t.state == "missing").count();
        let clean = self.tickets.len() - conflicts - missing;
        (conflicts, missing, self.extra.len(), clean)
    }
}

/// The import/adopt/aduit engine (see the module docs for the phase
/// order). With `repair`, a repair pass follows and a fresh audit
/// replaces the report (spec: "repaired to clean" exits 0). With
/// `reindex`, the full-text index is rebuilt first (TCK-0016 logged
/// semantics): the rebuild is a pure database write in one transaction,
/// so it runs unconditionally — mirror drift can never block it, and the
/// report/exit code below still reflect the audit alone (`--reindex`
/// with conflicts present rebuilds the index AND exits 2, the established
/// needs-attention contract; composes freely with `--repair`).
pub fn sync_with(
    resolved: &ResolvedProject,
    all: bool,
    repair: bool,
    reindex: bool,
) -> Result<Output, TicketError> {
    let reindexed = if reindex {
        Some(resolved.store.rebuild_fts()?)
    } else {
        None
    };

    // TCK-0017 phase: imports + adoptions, then the audit over the
    // converged state.
    let mut imported: Vec<ImportNote> = Vec::new();
    let mut adopted: Vec<AdoptionNote> = Vec::new();
    let mut conflicts: Vec<ConflictRecord> = Vec::new();
    let mut audit = run_audit(resolved, all)?;
    run_imports_and_adoptions(
        resolved,
        &audit,
        &mut imported,
        &mut adopted,
        &mut conflicts,
    )?;
    audit = run_audit(resolved, all)?;

    let mut repaired: Vec<String> = Vec::new();
    if repair {
        repaired = run_repair(resolved, &audit)?;
        audit = run_audit(resolved, all)?;
    }
    let (conflict_count, missing, extra, clean) = audit.counts();

    // Every drifted file of an in-scope ticket must carry a conflict
    // record from the import phase; heal any gap (defensive — e.g. drift
    // introduced after the phase) so the report never under-reports.
    for ticket in &audit.tickets {
        for (path, state) in &ticket.files {
            if *state != FileAudit::Drifted || conflicts.iter().any(|c| &c.path == path) {
                continue;
            }
            conflicts.push(ConflictRecord {
                path: path.clone(),
                file_hash: String::new(),
                db_rev: ticket.ticket.revision.clone(),
                reason: "file changed on disk with no matching import attempt in this pass"
                    .to_string(),
            });
        }
    }
    conflicts.sort_by(|a, b| a.path.cmp(&b.path));

    // Markdown report — the TCK-0011 block shape, grown by the import and
    // adoption lines and restating drift as conflicts:
    //   sync audit · TCK
    //     imported: 1  docs/tasks/TCK-0042-…/ticket.md · title changed · desc 3→5 lines
    //     adopted:  1  docs/tasks/TCK-0009-Hand_Authored/ticket.md
    //     conflict: 1  docs/tasks/TCK-0042-…/ticket.md · both sides changed …
    //     missing:  1  docs/tasks/TCK-0005-…
    //     conflicts: 1 · missing: 1 · extra: 1 · clean: 41
    let mut lines = vec![format!("sync audit · {}", resolved.shortcode)];
    for (index, note) in imported.iter().enumerate() {
        lines.push(format!("  imported: {}  {}", index + 1, note.line_body()));
    }
    for (index, note) in adopted.iter().enumerate() {
        lines.push(format!("  adopted:  {}  {}", index + 1, note.path));
    }
    for (index, record) in conflicts.iter().enumerate() {
        lines.push(format!(
            "  conflict: {}  {} · {}",
            index + 1,
            record.path,
            record.reason
        ));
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

    // JSON payload: the TCK-0011 shape plus the TCK-0017 arrays an agent
    // needs to act on the run's outcome.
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
        "conflicts": conflicts.iter().map(|record| record.json()).collect::<Vec<_>>(),
        "extra": audit.extra,
        "counts": {
            "conflicts": conflict_count,
            "missing": missing,
            "extra": extra,
            "clean": clean,
        },
        "stray_temp_files": audit.strays,
    });
    if repair {
        data["repaired"] = json!(repaired);
    }
    if let Some(tickets) = reindexed {
        data["reindexed"] = json!(tickets);
    }
    let out = Output::new(lines.join("\n"), data);
    Ok(if conflict_count + missing + extra > 0 {
        out.needs_attention()
    } else {
        out
    })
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
    conflicts: &mut Vec<ConflictRecord>,
) -> Result<(), TicketError> {
    for entry in &audit.tickets {
        let mirror = locate_ticket(resolved, &entry.ticket.id)?;
        let Some(rel_dir) = &mirror.rel_dir else {
            continue; // whole directory gone: audit/repair territory
        };
        let importable_drift = ["ticket.md", "spec.md"].iter().any(|name| {
            classify_mirror_file(resolved, &mirror, name)
                .is_ok_and(|state| state == FileAudit::Drifted)
                && resolved.root.join(format!("{rel_dir}/{name}")).exists()
        });
        if importable_drift {
            let report = mirror::regenerate_ticket(resolved, &entry.ticket.id)?;
            imported.extend(report.imported);
            conflicts.extend(report.conflicts);
        } else {
            conflicts.extend(mirror::import::static_conflicts(
                resolved,
                &mirror,
                &entry.ticket,
            )?);
        }
    }

    // Adoption scan over the extra directories (id matches no ticket row):
    // one with a ticket.md and no mirror_state rows is adopted; anything
    // else stays extra (reported by the audit), and a failed adoption
    // adds its conflict record on top.
    let rel_task = mirror::relative_task_dir(resolved)?;
    for dir in &audit.extra {
        let Some(name) = dir.rsplit_once('/').map(|(_, name)| name.to_string()) else {
            continue;
        };
        let Some(id) = ticket_dir_id(&name) else {
            continue;
        };
        if !resolved.task_dir.join(&name).join("ticket.md").is_file() {
            continue; // not adoption-shaped; stays extra
        }
        if !resolved
            .store
            .mirror_states_with_prefix(&format!("{rel_task}/{id}-"))?
            .is_empty()
        {
            continue; // recorded state exists; stays extra
        }
        match mirror::import::adopt_dir(resolved, &rel_task, &name, &id)? {
            mirror::import::AdoptOutcome::Adopted(note) => adopted.push(note),
            mirror::import::AdoptOutcome::Conflict(record) => conflicts.push(record),
        }
    }
    Ok(())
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
    let mut audit = Audit::default();
    for ticket in resolved.store.list_tickets(&scope)? {
        let mirror = locate_ticket(resolved, &ticket.id)?;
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
            (None, None) => {
                format!("{}/{}", mirror.rel_task, expected_dir_name(&ticket))
            }
        };
        let mut entry = TicketAudit {
            files: MIRROR_FILES
                .iter()
                .map(|name| {
                    let state = classify_mirror_file(resolved, &mirror, name)?;
                    Ok((format!("{rel_dir}/{name}"), state))
                })
                .collect::<Result<Vec<_>, TicketError>>()?,
            state: "clean",
            ticket,
            rel_dir,
            dir_gone,
        };
        entry.state = if entry.files.iter().any(|(_, s)| *s == FileAudit::Drifted) {
            "conflict"
        } else if dir_gone || entry.files.iter().any(|(_, s)| *s == FileAudit::Missing) {
            "missing"
        } else {
            "clean"
        };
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
            if !known_ids.contains(&id) {
                audit.extra.push(format!("{rel_task}/{dir}"));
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
/// (what regeneration would create).
fn expected_dir_name(ticket: &Ticket) -> String {
    format!("{}-{}", ticket.id, slug_for(&ticket.title))
}

/// Extract the ticket id of a `<ID>-slug` directory name, or `None` when
/// the name does not match the extra-detection shape
/// `^[A-Z][A-Z0-9-]*-\d{4}-` (greedy: the longest id prefix wins, exactly
/// like the pattern's `[A-Z0-9-]*` backtracking — which may match empty,
/// so `A-0001-x` is in-shape). Anything else — user files like
/// `README.md`, random directories — returns `None` and is ignored,
/// never touched. Public for the shape-matrix test.
pub fn ticket_dir_id(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_uppercase) {
        return None;
    }
    // Find the LAST `-` followed by exactly four digits and another `-`
    // (digit runs bounded on both sides, so `TCK-001234-X` never matches).
    for i in (0..bytes.len()).rev() {
        if bytes[i] != b'-' || i + 6 > bytes.len() {
            continue;
        }
        let digits = &bytes[i + 1..i + 5];
        if !digits.iter().all(u8::is_ascii_digit) || bytes[i + 5] != b'-' {
            continue;
        }
        // The id must be `[A-Z][A-Z0-9-]*` up to and including `-NNNN`.
        let id = &name[..i + 5];
        if id.as_bytes()[1..]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'-')
        {
            return Some(id.to_string());
        }
    }
    None
}

/// The repair pass (TCK-0011 `--repair`): create ONLY what is missing —
/// whole directories via full regeneration (nothing on disk to destroy),
/// single absent-without-row files via [`mirror::repair_missing_files`].
/// Conflicted files are never touched; extra directories are never
/// touched. Returns the paths created.
fn run_repair(resolved: &ResolvedProject, audit: &Audit) -> Result<Vec<String>, TicketError> {
    let mut created = Vec::new();
    for entry in &audit.tickets {
        if entry.state != "missing" {
            continue;
        }
        if entry.dir_gone {
            let report = mirror::regenerate_ticket(resolved, &entry.ticket.id)?;
            created.extend(report.written);
        } else {
            created.extend(mirror::repair_missing_files(resolved, &entry.ticket.id)?);
        }
    }
    Ok(created)
}
