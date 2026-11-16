//! `discussion.jsonl` on disk (TCK-0131, SPEC §5.2/§5.2.1): the per-ticket
//! event log the comment and question ops append to, union-merged by git
//! (`merge=union`, init's `.gitattributes` block).
//!
//! The log is a **grow-only set**, so its file policy is set-based, not
//! the hash/revision guard the other mirror files use:
//!
//! - a file whose event set equals the database's is **clean** whatever its
//!   line order (a union merge reorders) — its hash is recorded, it is not
//!   rewritten;
//! - file events the database lacks are **replayed** ([`import`], the
//!   import pass and `ticket sync` — after `ticket.md`/`spec.md`, so a
//!   comment anchored to a pulled document lands exactly);
//! - database events the file lacks are **appended** to its existing bytes
//!   in fold order (temp file + rename) — local writes append exactly one
//!   line, and a replayed event is never re-emitted;
//! - an absent file is fine while the ticket has no events; with events it
//!   is (re)written — a deletion cannot remove events;
//! - unparseable bytes, a bad eid, a newer format or an id collision make
//!   the file a **conflict**, preserved byte for byte: `--keep-db` archives
//!   it and rewrites it from the database, `--keep-file` replays it once
//!   fixed. Conflict-marker lines (a merge without the attribute) are
//!   skipped, keeping both sides, and the file is rewritten without them.
//!
//! Discussion drift never makes `ticket.md` conflict, and vice versa.

use std::collections::HashSet;

use crate::clock::now_utc;
use crate::discussion::{parse_log, Event, ParsedLog, DISCUSSION_LOG};
use crate::error::{ErrorKind, TicketError};
use crate::hashes::file_hash;
use crate::model::Ticket;
use crate::project::resolution::ResolvedProject;

use super::{ConflictRecord, ImportNote, RegenReport, TicketMirror};

/// The log's verdict against the database's event set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogState {
    /// No file and no events: nothing expected.
    Absent,
    /// The file's event set equals the database's (and its bytes are
    /// recorded, or need no rewrite).
    Clean,
    /// Equal sets, but bytes the engine never recorded (a union merge of
    /// already-shared events): clean — the mutating sync records the hash.
    CleanUnrecorded,
    /// The database holds events the file lacks (or the file is absent):
    /// the quiet catch-up appends/writes them.
    Behind,
    /// The file holds events the database lacks: the import replays them.
    Ahead,
    /// Not readable as a log (the reason).
    Conflict(String),
}

impl LogState {
    /// The file-level audit spelling: `Ahead`/`Conflict` are drift, an
    /// absent `Behind` file is missing, everything else is clean.
    pub fn file_audit(&self, present: bool) -> super::FileAudit {
        match self {
            LogState::Ahead | LogState::Conflict(_) => super::FileAudit::Drifted,
            LogState::Behind if !present => super::FileAudit::Missing,
            _ => super::FileAudit::Clean,
        }
    }
}

/// Classify the log's bytes (`None` = absent) against the ticket's recorded
/// hashes for the file and the database's eid set — pure, store-free (the
/// sync audit's parallel workers call it). Fast path: recorded bytes with
/// as many lines as the database has events are clean without a parse
/// (recorded bytes only ever hold database events).
pub fn classify_bytes(
    bytes: Option<&[u8]>,
    recorded: &[&str],
    db_eids: Option<&HashSet<String>>,
) -> LogState {
    let db_count = db_eids.map_or(0, HashSet::len);
    let Some(bytes) = bytes else {
        return if db_count == 0 {
            LogState::Absent
        } else {
            LogState::Behind
        };
    };
    let hash = file_hash(bytes);
    let is_recorded = recorded.contains(&hash.as_str());
    if is_recorded && bytecount_lines(bytes) == db_count {
        return LogState::Clean;
    }
    let parsed = match parse_log(bytes) {
        Ok(parsed) => parsed,
        Err(reason) => return LogState::Conflict(reason),
    };
    let empty = HashSet::new();
    let db = db_eids.unwrap_or(&empty);
    let file = parsed.eids();
    if file.iter().any(|eid| !db.contains(*eid)) {
        return LogState::Ahead;
    }
    if db.len() > file.len() || parsed.noncanonical {
        return LogState::Behind;
    }
    if is_recorded {
        LogState::Clean
    } else {
        LogState::CleanUnrecorded
    }
}

fn bytecount_lines(bytes: &[u8]) -> usize {
    bytes.iter().filter(|b| **b == b'\n').count()
}

/// The recorded hashes of the log among a located ticket's rows.
pub fn recorded_hashes(mirror: &TicketMirror) -> Vec<&str> {
    let suffix = format!("/{DISCUSSION_LOG}");
    mirror
        .states
        .iter()
        .filter(|state| state.path.ends_with(&suffix))
        .map(|state| state.hash.as_str())
        .collect()
}

/// Classify one ticket's log in place (reads the file and the ticket's
/// eids).
pub fn classify(
    resolved: &ResolvedProject,
    mirror: &TicketMirror,
    id: &str,
) -> Result<LogState, TicketError> {
    let Some(rel_dir) = &mirror.rel_dir else {
        return Ok(LogState::Absent);
    };
    let bytes = read(resolved, rel_dir)?;
    let eids: HashSet<String> = resolved
        .store
        .discussion_events(id)?
        .into_iter()
        .map(|event| event.eid)
        .collect();
    Ok(classify_bytes(
        bytes.as_deref(),
        &recorded_hashes(mirror),
        Some(&eids),
    ))
}

/// The whole log rendered from events (fold order, one line each).
pub fn render_log(events: &[Event]) -> String {
    events.iter().map(Event::line).collect()
}

/// The file's bytes, `None` when absent.
pub(crate) fn read(
    resolved: &ResolvedProject,
    rel_dir: &str,
) -> Result<Option<Vec<u8>>, TicketError> {
    let abs = resolved.root.join(format!("{rel_dir}/{DISCUSSION_LOG}"));
    match std::fs::read(&abs) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(TicketError::new(
            ErrorKind::Io,
            format!("cannot read the mirror file {}: {err}", abs.display()),
        )),
    }
}

/// What [`import`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LogImport {
    /// Nothing to replay (absent, or no new events).
    Nothing,
    /// Events replayed: the import note and the stale-resolve notes.
    Imported(ImportNote, Vec<String>),
    /// Not importable — the file is preserved and must not be written.
    Conflict(ConflictRecord),
}

/// Replay the file's events the database lacks (the import pass / sync
/// arm). Conflicts (unparseable, collision) write nothing.
pub(crate) fn import(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    rel_dir: &str,
) -> Result<LogImport, TicketError> {
    let Some(bytes) = read(resolved, rel_dir)? else {
        return Ok(LogImport::Nothing);
    };
    let rel_path = format!("{rel_dir}/{DISCUSSION_LOG}");
    let record = |reason: String| ConflictRecord {
        path: rel_path.clone(),
        file_hash: file_hash(&bytes),
        db_rev: ticket.revision.clone(),
        reason,
        duplicate: None,
        regressed: None,
    };
    let parsed = match parse_log(&bytes) {
        Ok(parsed) => parsed,
        Err(reason) => return Ok(LogImport::Conflict(record(reason))),
    };
    match replay(resolved, ticket, &rel_path, &parsed)? {
        Ok(Some(imported)) => Ok(LogImport::Imported(imported.0, imported.1)),
        Ok(None) => Ok(LogImport::Nothing),
        Err(reason) => Ok(LogImport::Conflict(record(reason))),
    }
}

/// Replay a parsed file: `Ok(Ok(None))` when nothing was new, a reason in
/// the inner `Err` for a fold conflict.
#[allow(clippy::type_complexity)]
fn replay(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    rel_path: &str,
    parsed: &ParsedLog,
) -> Result<Result<Option<(ImportNote, Vec<String>)>, String>, TicketError> {
    let known: HashSet<String> = resolved
        .store
        .discussion_events(&ticket.id)?
        .into_iter()
        .map(|event| event.eid)
        .collect();
    if parsed.events.iter().all(|event| known.contains(&event.eid)) {
        return Ok(Ok(None));
    }
    let report = match resolved.store.replay_discussion(&ticket.id, &parsed.events) {
        Ok(report) => report,
        Err(err) if err.kind == ErrorKind::Conflict => return Ok(Err(err.message)),
        Err(err) => return Err(err),
    };
    if report.inserted == 0 {
        return Ok(Ok(None));
    }
    let notes: Vec<String> = report
        .stale_resolves
        .iter()
        .map(|(qid, eid)| {
            format!(
                "{} {qid}: a resolve from another clone (event {eid}) was ignored — it \
                 predates a decision it never saw, so the question stays answered; re-resolve \
                 it once acted on",
                ticket.id
            )
        })
        .chain(report.stale_edits.iter().map(|(qid, _)| {
            format!(
                "{} {qid}: an edit from another clone was ignored — the question was already \
                 resolved",
                ticket.id
            )
        }))
        .collect();
    let note = ImportNote {
        path: rel_path.to_string(),
        fields: vec![format!(
            "discussion (+{} event{})",
            report.inserted,
            if report.inserted == 1 { "" } else { "s" }
        )],
        desc_lines: None,
        spec_lines: None,
        reanchored: 0,
        reanchor_fuzzy: 0,
        reanchor_drifted: 0,
        ..ImportNote::default()
    };
    Ok(Ok(Some((note, notes))))
}

/// `--keep-file` for the log: parse (a hard error while it is still
/// broken), replay, then land the appended bytes. Returns the note.
pub(crate) fn force_import(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    rel_dir: &str,
) -> Result<ImportNote, TicketError> {
    let rel_path = format!("{rel_dir}/{DISCUSSION_LOG}");
    let hard = |message: String| {
        TicketError::new(ErrorKind::Invalid, message).with_details(serde_json::json!({
            "path": rel_path,
            "applied": false,
        }))
    };
    let Some(bytes) = read(resolved, rel_dir)? else {
        return Err(TicketError::new(
            ErrorKind::Conflict,
            format!("{rel_path} is absent — there is nothing to import"),
        ));
    };
    let parsed = parse_log(&bytes).map_err(hard)?;
    let note = match replay(resolved, ticket, &rel_path, &parsed)? {
        Ok(Some((note, _))) => note,
        Ok(None) => ImportNote {
            path: rel_path.clone(),
            fields: vec!["discussion".to_string()],
            desc_lines: None,
            spec_lines: None,
            reanchored: 0,
            reanchor_fuzzy: 0,
            reanchor_drifted: 0,
            ..ImportNote::default()
        },
        Err(reason) => return Err(hard(reason)),
    };
    let ticket = resolved
        .store
        .get_ticket(&ticket.id)?
        .unwrap_or_else(|| ticket.clone());
    write(resolved, rel_dir, &ticket)?;
    Ok(note)
}

/// Bring the file up to the database (the post-write half): absent →
/// written whole when there are events; present → the database events it
/// lacks are appended in fold order (a file with marker or blank lines is
/// rewritten from its own events first). The hash is recorded only when
/// the file then holds exactly the database's set. Returns the written
/// path, `None` when the bytes were left alone. The caller has already
/// ruled out a conflict (see [`write_checked`]).
pub(crate) fn write(
    resolved: &ResolvedProject,
    rel_dir: &str,
    ticket: &Ticket,
) -> Result<Option<String>, TicketError> {
    write_impl(resolved, rel_dir, ticket, true)
}

/// [`write`] with the hash record optional: the comment/question ops'
/// post-commit append (`record = false`) writes no database row after the
/// op's commit, so the SSE watcher never sees a bookkeeping-only commit it
/// cannot attribute (an unattributed `gap`). The recorded hash is only the
/// audit's fast path — an unrecorded clean log parses as clean, and the
/// next mutating `ticket sync` records it quietly.
fn write_impl(
    resolved: &ResolvedProject,
    rel_dir: &str,
    ticket: &Ticket,
    record_hash: bool,
) -> Result<Option<String>, TicketError> {
    let rel_path = format!("{rel_dir}/{DISCUSSION_LOG}");
    let db_events = resolved.store.discussion_events(&ticket.id)?;
    let existing = read(resolved, rel_dir)?;
    let (bytes, file_eids): (Vec<u8>, HashSet<String>) = match existing {
        None => {
            if db_events.is_empty() {
                resolved.store.mirror_delete_path(&rel_path)?;
                return Ok(None);
            }
            let text = super::discussion::render_log(&db_events);
            let eids = db_events.iter().map(|e| e.eid.clone()).collect();
            (text.into_bytes(), eids)
        }
        Some(bytes) => {
            let parsed = parse_log(&bytes).map_err(|reason| {
                TicketError::new(ErrorKind::Conflict, format!("{rel_path}: {reason}"))
            })?;
            let mut seen: HashSet<String> = HashSet::new();
            let mut out: Vec<u8> = if parsed.noncanonical {
                // Drop markers/blank lines/CRs and duplicate lines: the
                // file's own events, first occurrence order.
                let mut out = Vec::new();
                for event in &parsed.events {
                    if seen.insert(event.eid.clone()) {
                        out.extend_from_slice(event.line().as_bytes());
                    }
                }
                out
            } else {
                seen = parsed.events.iter().map(|e| e.eid.clone()).collect();
                bytes.clone()
            };
            let missing: Vec<&Event> = db_events
                .iter()
                .filter(|e| !seen.contains(&e.eid))
                .collect();
            if !parsed.noncanonical && missing.is_empty() {
                // Nothing to write; record clean bytes once.
                let db_eids: HashSet<String> = db_events.iter().map(|e| e.eid.clone()).collect();
                if record_hash && seen == db_eids && !is_recorded(resolved, &rel_path, &bytes)? {
                    record(resolved, &rel_path, &bytes, ticket)?;
                }
                return Ok(None);
            }
            for event in missing {
                out.extend_from_slice(event.line().as_bytes());
                seen.insert(event.eid.clone());
            }
            (out, seen)
        }
    };
    super::write_mirror_file_unrecorded(resolved, rel_dir, DISCUSSION_LOG, &bytes)?;
    let db_eids: HashSet<String> = db_events.iter().map(|e| e.eid.clone()).collect();
    if record_hash && file_eids == db_eids {
        record(resolved, &rel_path, &bytes, ticket)?;
    }
    Ok(Some(rel_path))
}

/// Are these exact bytes already the recorded generation of `rel_path`?
fn is_recorded(
    resolved: &ResolvedProject,
    rel_path: &str,
    bytes: &[u8],
) -> Result<bool, TicketError> {
    let hash = file_hash(bytes);
    Ok(resolved
        .store
        .mirror_states_with_prefix(rel_path)?
        .iter()
        .any(|state| state.path == rel_path && state.hash == hash))
}

/// Record the log's bytes as generated (clean).
fn record(
    resolved: &ResolvedProject,
    rel_path: &str,
    bytes: &[u8],
    ticket: &Ticket,
) -> Result<(), TicketError> {
    resolved
        .store
        .mirror_record(rel_path, &file_hash(bytes), &now_utc(), &ticket.revision)
}

/// [`write`] behind the parse check: a present file that is not a log is a
/// conflict record (nothing written). The comment/question ops' post-commit
/// append — it records no hash (see [`write_impl`]).
pub(crate) fn write_checked(
    resolved: &ResolvedProject,
    rel_dir: &str,
    ticket: &Ticket,
) -> Result<RegenReport, TicketError> {
    let mut report = RegenReport::default();
    if let Some(bytes) = read(resolved, rel_dir)? {
        if let Err(reason) = parse_log(&bytes) {
            report.conflicts.push(ConflictRecord {
                path: format!("{rel_dir}/{DISCUSSION_LOG}"),
                file_hash: file_hash(&bytes),
                db_rev: ticket.revision.clone(),
                reason,
                duplicate: None,
                regressed: None,
            });
            return Ok(report);
        }
    }
    if let Some(path) = write_impl(resolved, rel_dir, ticket, false)? {
        report.written.push(path);
    }
    Ok(report)
}

/// The `--keep-db` landing: the whole log rendered from the database
/// (removed when there are no events).
pub(crate) fn write_forced(
    resolved: &ResolvedProject,
    rel_dir: &str,
    ticket: &Ticket,
) -> Result<String, TicketError> {
    let rel_path = format!("{rel_dir}/{DISCUSSION_LOG}");
    let events = resolved.store.discussion_events(&ticket.id)?;
    if events.is_empty() {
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
    let bytes = render_log(&events).into_bytes();
    super::write_mirror_file_unrecorded(resolved, rel_dir, DISCUSSION_LOG, &bytes)?;
    record(resolved, &rel_path, &bytes, ticket)?;
    Ok(rel_path)
}
