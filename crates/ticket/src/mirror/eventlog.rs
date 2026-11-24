//! The per-ticket event logs on disk (TCK-0131, SPEC §5.2/§5.2.1):
//! `discussion.jsonl`, which the comment and question ops append to, and
//! `assets.jsonl` (TCK-5yyv), which the asset ops and the asset reconcile
//! append to. Git union-merges both (`merge=union`, init's `.gitattributes`
//! block).
//!
//! A log is a **grow-only set**, so its file policy is set-based, not
//! the hash/revision guard the other mirror files use:
//!
//! - a file whose event set equals the database's is **clean** whatever its
//!   line order (a union merge reorders) — its hash is recorded, it is not
//!   rewritten;
//! - file events the database lacks are **replayed** ([`import`], the
//!   import pass and `ticket sync`): `ticket.md`/`spec.md` first (so a
//!   comment anchored to a pulled document lands exactly), then
//!   `discussion.jsonl`, then `assets.jsonl`, then the asset byte reconcile
//!   (so a pulled asset keeps its id instead of being adopted again);
//! - database events the file lacks are **appended** to its existing bytes
//!   in fold order (temp file + rename) — local writes append exactly one
//!   line, and a replayed event is never re-emitted;
//! - an absent file is fine while the ticket has no events; with events it
//!   is (re)written — a deletion cannot remove events;
//! - unparseable bytes, a bad eid, a newer format or a fold conflict make
//!   the file a **conflict**, preserved byte for byte: `--keep-db` archives
//!   it and rewrites it from the database, `--keep-file` replays it once
//!   fixed. Conflict-marker lines (a merge without the attribute) are
//!   skipped, keeping both sides, and the file is rewritten without them.
//!
//! Log drift never makes `ticket.md` (or the other log) conflict, and vice
//! versa.

use std::collections::HashSet;

use crate::asset_log;
use crate::assets::ASSET_DIR;
use crate::clock::now_utc;
use crate::discussion;
use crate::error::{ErrorKind, TicketError};
use crate::eventlog::{parse_log, render_log, Event, LogOp, ParsedLog};
use crate::hashes::file_hash;
use crate::model::Ticket;
use crate::project::resolution::ResolvedProject;
use crate::store::Store;

use super::{ConflictRecord, ImportNote, RegenReport, TicketMirror};

/// Every event log of a ticket directory, replay order.
pub const EVENT_LOGS: [&str; 2] = [discussion::DISCUSSION_LOG, asset_log::ASSET_LOG];

/// Is this basename an event log (judged by its event set, never by the
/// hash/revision guard)?
pub fn is_event_log(name: &str) -> bool {
    EVENT_LOGS.contains(&name)
}

/// What one replay did: how many of the file's events were new, what the
/// replay itself imported, and the notes a human should read.
#[derive(Debug, Default)]
pub struct Replayed {
    pub inserted: usize,
    pub imported: Vec<ImportNote>,
    pub notes: Vec<String>,
    /// What keeps the events out: nothing was written.
    pub conflicts: Vec<ConflictRecord>,
}

/// One log's storage half.
pub trait MirrorLog: LogOp {
    /// What the import note calls it (`discussion (+3 events)`).
    const NOUN: &'static str;

    /// The ticket's events in the database, fold order.
    fn events(store: &Store, ticket: &str) -> Result<Vec<Event<Self>>, TicketError>;

    /// Insert the unknown ones of `events` and re-apply the fold. A fold
    /// conflict writes nothing: [`ErrorKind::Conflict`] is the log's own, a
    /// [`Replayed::conflicts`] record names another file.
    fn replay(
        resolved: &ResolvedProject,
        ticket: &Ticket,
        rel_dir: &str,
        events: &[Event<Self>],
    ) -> Result<Replayed, TicketError>;
}

impl MirrorLog for discussion::Op {
    const NOUN: &'static str = "discussion";

    fn events(store: &Store, ticket: &str) -> Result<Vec<Event<Self>>, TicketError> {
        store.discussion_events(ticket)
    }

    fn replay(
        resolved: &ResolvedProject,
        ticket: &Ticket,
        _rel_dir: &str,
        events: &[Event<Self>],
    ) -> Result<Replayed, TicketError> {
        let report = resolved.store.replay_discussion(&ticket.id, events)?;
        let notes = report
            .stale_resolves
            .iter()
            .map(|(qid, eid)| {
                format!(
                    "{} {qid}: a resolve from another clone (event {eid}) was ignored — it \
                     predates a decision it never saw, so the question stays answered; \
                     re-resolve it once acted on",
                    ticket.id
                )
            })
            .chain(report.stale_edits.iter().map(|(qid, _)| {
                format!(
                    "{} {qid}: an edit from another clone was ignored — the question was \
                     already resolved",
                    ticket.id
                )
            }))
            .collect();
        Ok(Replayed {
            inserted: report.inserted,
            notes,
            ..Replayed::default()
        })
    }
}

impl MirrorLog for asset_log::Op {
    const NOUN: &'static str = "assets";

    fn events(store: &Store, ticket: &str) -> Result<Vec<Event<Self>>, TicketError> {
        store.asset_events(ticket)
    }

    fn replay(
        resolved: &ResolvedProject,
        ticket: &Ticket,
        rel_dir: &str,
        events: &[Event<Self>],
    ) -> Result<Replayed, TicketError> {
        let assets_rel = format!("{rel_dir}/{ASSET_DIR}");
        // TCK-8n07: two live assets on one name — the files on disk settle
        // it, or it is a conflict on the file they share.
        let merged = super::assets::merged_events(resolved, &ticket.id, events)?;
        let shared = super::assets::settle_names(resolved, ticket, rel_dir, &merged)?;
        if !shared.conflicts.is_empty() {
            return Ok(Replayed {
                conflicts: shared.conflicts,
                ..Replayed::default()
            });
        }
        let settled = shared.events.len();
        let events: Vec<Event<Self>> = events.iter().cloned().chain(shared.events).collect();
        // The mime is never logged: it is detected from the bytes the pull
        // brought (an unreadable file is the byte reconcile's to report).
        let mime_of = |asset: &asset_log::FoldAsset| {
            let path = resolved.root.join(format!("{assets_rel}/{}", asset.file));
            let bytes = std::fs::read(path).unwrap_or_default();
            crate::assets::detect_mime(&asset.file, &bytes).to_string()
        };
        let report = resolved
            .store
            .replay_assets(&ticket.id, &events, &mime_of)?;
        // A removal or rename another clone made: git moves its file. One
        // still on disk here was kept on purpose (a modify/delete merge), so
        // drop the recorded hash — the reconcile must ask, not finish the
        // removal.
        for name in &report.dropped_names {
            resolved
                .store
                .mirror_delete_path(&format!("{assets_rel}/{name}"))?;
        }
        Ok(Replayed {
            inserted: report.inserted.saturating_sub(settled),
            imported: shared.notes,
            ..Replayed::default()
        })
    }
}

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
    /// The file holds something the import must replay or report.
    pub fn needs_import(&self) -> bool {
        matches!(self, LogState::Ahead | LogState::Conflict(_))
    }

    /// The file holds exactly the database's events.
    pub fn is_clean(&self) -> bool {
        matches!(self, LogState::Clean | LogState::CleanUnrecorded)
    }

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
pub fn classify_bytes<O: LogOp>(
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
    let parsed = match parse_log::<O>(bytes) {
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
pub fn recorded_hashes<O: LogOp>(mirror: &TicketMirror) -> Vec<&str> {
    let suffix = format!("/{}", O::FILE);
    mirror
        .states
        .iter()
        .filter(|state| state.path.ends_with(&suffix))
        .map(|state| state.hash.as_str())
        .collect()
}

fn eids<O: MirrorLog>(store: &Store, ticket: &str) -> Result<HashSet<String>, TicketError> {
    Ok(O::events(store, ticket)?
        .into_iter()
        .map(|event| event.eid)
        .collect())
}

/// Classify one ticket's log in place (reads the file and the ticket's
/// eids).
pub fn classify<O: MirrorLog>(
    resolved: &ResolvedProject,
    mirror: &TicketMirror,
    id: &str,
) -> Result<LogState, TicketError> {
    let Some(rel_dir) = &mirror.rel_dir else {
        return Ok(LogState::Absent);
    };
    let bytes = read::<O>(resolved, rel_dir)?;
    let eids = eids::<O>(&resolved.store, id)?;
    Ok(classify_bytes::<O>(
        bytes.as_deref(),
        &recorded_hashes::<O>(mirror),
        Some(&eids),
    ))
}

/// The file's bytes, `None` when absent.
pub(crate) fn read<O: LogOp>(
    resolved: &ResolvedProject,
    rel_dir: &str,
) -> Result<Option<Vec<u8>>, TicketError> {
    let abs = resolved.root.join(log_path::<O>(rel_dir));
    match std::fs::read(&abs) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(TicketError::new(
            ErrorKind::Io,
            format!("cannot read the mirror file {}: {err}", abs.display()),
        )),
    }
}

/// The log's path in its ticket directory.
fn log_path<O: LogOp>(rel_dir: &str) -> String {
    format!("{rel_dir}/{}", O::FILE)
}

/// What [`import`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LogImport {
    /// Nothing to replay (absent, or no new events).
    Nothing,
    /// Events replayed: the import notes and the stale-resolve notes.
    Imported(Vec<ImportNote>, Vec<String>),
    /// Not importable — the file is preserved and must not be written.
    Conflict(Vec<ConflictRecord>),
}

/// Replay the file's events the database lacks (the import pass / sync
/// arm). Conflicts (unparseable, collision) write nothing.
pub(crate) fn import<O: MirrorLog>(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    rel_dir: &str,
) -> Result<LogImport, TicketError> {
    let Some(bytes) = read::<O>(resolved, rel_dir)? else {
        return Ok(LogImport::Nothing);
    };
    let rel_path = log_path::<O>(rel_dir);
    let record = |reason: String| ConflictRecord {
        path: rel_path.clone(),
        file_hash: file_hash(&bytes),
        db_rev: ticket.revision.clone(),
        reason,
        duplicate: None,
        regressed: None,
    };
    let parsed = match parse_log::<O>(&bytes) {
        Ok(parsed) => parsed,
        Err(reason) => return Ok(LogImport::Conflict(vec![record(reason)])),
    };
    let known = eids::<O>(&resolved.store, &ticket.id)?;
    if parsed.events.iter().all(|event| known.contains(&event.eid)) {
        return Ok(LogImport::Nothing);
    }
    let report = match O::replay(resolved, ticket, rel_dir, &parsed.events) {
        Ok(report) => report,
        Err(err) if err.kind == ErrorKind::Conflict => {
            return Ok(LogImport::Conflict(vec![record(err.message)]))
        }
        Err(err) => return Err(err),
    };
    if !report.conflicts.is_empty() {
        return Ok(LogImport::Conflict(report.conflicts));
    }
    if report.inserted == 0 {
        return Ok(LogImport::Nothing);
    }
    let mut notes = vec![import_note::<O>(
        rel_dir,
        format!(
            "{} (+{} event{})",
            O::NOUN,
            report.inserted,
            if report.inserted == 1 { "" } else { "s" }
        ),
    )];
    notes.extend(report.imported);
    Ok(LogImport::Imported(notes, report.notes))
}

/// The import note of a log.
fn import_note<O: LogOp>(rel_dir: &str, field: String) -> ImportNote {
    ImportNote {
        path: log_path::<O>(rel_dir),
        fields: vec![field],
        desc_lines: None,
        spec_lines: None,
        report_lines: None,
        reanchored: 0,
        reanchor_fuzzy: 0,
        reanchor_drifted: 0,
        ..ImportNote::default()
    }
}

/// `--keep-file` for the log: parse (a hard error while it is still
/// broken), replay, then land the appended bytes. Returns the note.
pub(crate) fn force_import<O: MirrorLog>(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    rel_dir: &str,
) -> Result<ImportNote, TicketError> {
    let rel_path = log_path::<O>(rel_dir);
    let note = match import::<O>(resolved, ticket, rel_dir)? {
        LogImport::Imported(mut notes, _) => notes.swap_remove(0),
        LogImport::Nothing if read::<O>(resolved, rel_dir)?.is_none() => {
            return Err(TicketError::new(
                ErrorKind::Conflict,
                format!("{rel_path} is absent — there is nothing to import"),
            ));
        }
        LogImport::Nothing => import_note::<O>(rel_dir, O::NOUN.to_string()),
        LogImport::Conflict(records) => {
            let reasons: Vec<&str> = records
                .iter()
                .map(|record| record.reason.as_str())
                .collect();
            return Err(
                TicketError::new(ErrorKind::Invalid, reasons.join("; ")).with_details(
                    serde_json::json!({
                        "path": rel_path,
                        "applied": false,
                    }),
                ),
            );
        }
    };
    let ticket = resolved
        .store
        .get_ticket(&ticket.id)?
        .unwrap_or_else(|| ticket.clone());
    write::<O>(resolved, rel_dir, &ticket)?;
    Ok(note)
}

/// Bring the file up to the database (the post-write half): absent →
/// written whole when there are events; present → the database events it
/// lacks are appended in fold order (a file with marker or blank lines is
/// rewritten from its own events first). The hash is recorded only when
/// the file then holds exactly the database's set. Returns the written
/// path, `None` when the bytes were left alone. The caller has already
/// ruled out a conflict (see [`write_checked`]).
pub(crate) fn write<O: MirrorLog>(
    resolved: &ResolvedProject,
    rel_dir: &str,
    ticket: &Ticket,
) -> Result<Option<String>, TicketError> {
    write_impl::<O>(resolved, rel_dir, ticket, true)
}

/// [`write`] with the hash record optional: the ops'
/// post-commit append (`record = false`) writes no database row after the
/// op's commit, so the SSE watcher never sees a bookkeeping-only commit it
/// cannot attribute (an unattributed `gap`). The recorded hash is only the
/// audit's fast path — an unrecorded clean log parses as clean, and the
/// next mutating `ticket sync` records it quietly.
fn write_impl<O: MirrorLog>(
    resolved: &ResolvedProject,
    rel_dir: &str,
    ticket: &Ticket,
    record_hash: bool,
) -> Result<Option<String>, TicketError> {
    let rel_path = log_path::<O>(rel_dir);
    let db_events = O::events(&resolved.store, &ticket.id)?;
    let existing = read::<O>(resolved, rel_dir)?;
    let (bytes, file_eids): (Vec<u8>, HashSet<String>) = match existing {
        None => {
            if db_events.is_empty() {
                resolved.store.mirror_delete_path(&rel_path)?;
                return Ok(None);
            }
            let text = render_log(&db_events);
            let eids = db_events.iter().map(|e| e.eid.clone()).collect();
            (text.into_bytes(), eids)
        }
        Some(bytes) => {
            let parsed = parse_log::<O>(&bytes).map_err(|reason| {
                TicketError::new(ErrorKind::Conflict, format!("{rel_path}: {reason}"))
            })?;
            let (mut out, mut seen) = own_lines(&parsed, &bytes);
            let missing: Vec<&Event<O>> = db_events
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
    super::write_mirror_file_unrecorded(resolved, rel_dir, O::FILE, &bytes)?;
    let db_eids: HashSet<String> = db_events.iter().map(|e| e.eid.clone()).collect();
    if record_hash && file_eids == db_eids {
        record(resolved, &rel_path, &bytes, ticket)?;
    }
    Ok(Some(rel_path))
}

/// A log file without the lines a clean rewrite drops (markers, blank lines,
/// CRs, duplicates): its own events, first occurrence order — and their eids.
fn own_lines<O: LogOp>(parsed: &ParsedLog<O>, bytes: &[u8]) -> (Vec<u8>, HashSet<String>) {
    if !parsed.noncanonical {
        let seen = parsed.events.iter().map(|e| e.eid.clone()).collect();
        return (bytes.to_vec(), seen);
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for event in &parsed.events {
        if seen.insert(event.eid.clone()) {
            out.extend_from_slice(event.line().as_bytes());
        }
    }
    (out, seen)
}

/// Append `events` to the log file only (TCK-8n07): what settles a conflict
/// between the file's events and the database's is replayed with the file.
pub(crate) fn append<O: LogOp>(
    resolved: &ResolvedProject,
    rel_dir: &str,
    events: &[Event<O>],
) -> Result<(), TicketError> {
    let bytes = read::<O>(resolved, rel_dir)?.unwrap_or_default();
    let parsed = parse_log::<O>(&bytes).map_err(|reason| {
        TicketError::new(
            ErrorKind::Conflict,
            format!("{}: {reason}", log_path::<O>(rel_dir)),
        )
    })?;
    let (mut out, _) = own_lines(&parsed, &bytes);
    out.extend_from_slice(render_log(events).as_bytes());
    super::write_mirror_file_unrecorded(resolved, rel_dir, O::FILE, &out)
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
/// conflict record (nothing written). The ops' post-commit
/// append — it records no hash (see [`write_impl`]).
pub(crate) fn write_checked<O: MirrorLog>(
    resolved: &ResolvedProject,
    rel_dir: &str,
    ticket: &Ticket,
) -> Result<RegenReport, TicketError> {
    let mut report = RegenReport::default();
    if let Some(bytes) = read::<O>(resolved, rel_dir)? {
        if let Err(reason) = parse_log::<O>(&bytes) {
            report.conflicts.push(ConflictRecord {
                path: log_path::<O>(rel_dir),
                file_hash: file_hash(&bytes),
                db_rev: ticket.revision.clone(),
                reason,
                duplicate: None,
                regressed: None,
            });
            return Ok(report);
        }
    }
    if let Some(path) = write_impl::<O>(resolved, rel_dir, ticket, false)? {
        report.written.push(path);
    }
    Ok(report)
}

/// The `--keep-db` landing: the whole log rendered from the database
/// (removed when there are no events).
pub(crate) fn write_forced<O: MirrorLog>(
    resolved: &ResolvedProject,
    rel_dir: &str,
    ticket: &Ticket,
) -> Result<String, TicketError> {
    let rel_path = log_path::<O>(rel_dir);
    let events = O::events(&resolved.store, &ticket.id)?;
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
    super::write_mirror_file_unrecorded(resolved, rel_dir, O::FILE, &bytes)?;
    record(resolved, &rel_path, &bytes, ticket)?;
    Ok(rel_path)
}

/// [`classify_bytes`] for the event log `name` ([`is_event_log`]) against
/// `ticket`'s events.
pub(crate) fn classify_named(
    resolved: &ResolvedProject,
    ticket: &str,
    name: &str,
    bytes: &[u8],
    recorded: &[&str],
) -> Result<LogState, TicketError> {
    fn classify<O: MirrorLog>(
        store: &Store,
        ticket: &str,
        bytes: &[u8],
        recorded: &[&str],
    ) -> Result<LogState, TicketError> {
        let eids = eids::<O>(store, ticket)?;
        Ok(classify_bytes::<O>(Some(bytes), recorded, Some(&eids)))
    }
    let store = &resolved.store;
    if name == asset_log::ASSET_LOG {
        classify::<asset_log::Op>(store, ticket, bytes, recorded)
    } else {
        classify::<discussion::Op>(store, ticket, bytes, recorded)
    }
}

/// [`force_import`] for the event log `name` ([`is_event_log`]).
pub(crate) fn force_import_named(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    rel_dir: &str,
    name: &str,
) -> Result<ImportNote, TicketError> {
    if name == asset_log::ASSET_LOG {
        force_import::<asset_log::Op>(resolved, ticket, rel_dir)
    } else {
        force_import::<discussion::Op>(resolved, ticket, rel_dir)
    }
}

/// [`write_forced`] for the event log `name` ([`is_event_log`]).
pub(crate) fn write_forced_named(
    resolved: &ResolvedProject,
    rel_dir: &str,
    ticket: &Ticket,
    name: &str,
) -> Result<String, TicketError> {
    if name == asset_log::ASSET_LOG {
        write_forced::<asset_log::Op>(resolved, rel_dir, ticket)
    } else {
        write_forced::<discussion::Op>(resolved, rel_dir, ticket)
    }
}

/// The event log `name` rendered from the database.
pub(crate) fn render_named(store: &Store, ticket: &str, name: &str) -> Result<String, TicketError> {
    Ok(if name == asset_log::ASSET_LOG {
        render_log(&store.asset_events(ticket)?)
    } else {
        render_log(&store.discussion_events(ticket)?)
    })
}
