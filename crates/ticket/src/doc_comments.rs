//! Comments on project documents (TCK-2gjd, SPEC §4.8): the file of the log
//! ([`crate::doc_comment_log`]), the cores, and `ticket doc comment`.
//!
//! - **The log is the only store**: `<task_dir>/_docs/comments.jsonl` of the
//!   checkout that has the database (the main one, for a linked worktree).
//!   A read folds it, takes no lock and writes nothing. A write takes the
//!   mirror lock, checks the operation against the log, appends one line,
//!   and replaces the file atomically.
//! - **Where a comment is** is worked out on every read ([`Places::locate`])
//!   from its quote and the position it was put at, in the document as it is
//!   in the caller's checkout. Every path of the log goes through
//!   [`docs::read`]: the log is a committed file anyone can edit, and must
//!   not be a way to read what git ignores or what is outside the project.
//! - Reading documents runs git, so [`Places`] and [`Document`] need no
//!   store: a server copies them under a project's mutex and reads without
//!   it. The mutations read no document.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::cli::CliContext;
use crate::clock::now_utc;
use crate::comments::{extract_anchor_text, validate_anchor, validate_order, Anchor, SearchDoc};
use crate::consts::DOCS_DIR;
use crate::discussion;
use crate::doc_comment_log::{
    fold, is_document_path, parse_log, DocComment, Event, Op, DOC_COMMENT_LOG,
};
use crate::docs::{self, DocFile, DOC_TEXT_MAX_BYTES};
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::eventlog::{next_stamp, own_lines, sort_dedupe};
use crate::hashes::{canonicalize_document, file_hash};
use crate::mirror::{self, ConflictRecord};
use crate::project::resolution::{resolve, ResolvedProject};
use crate::render;
use crate::status_notes::{is_note_text, MAX_REASON_CHARS};

/// Where the documents and the log of a project are.
#[derive(Debug, Clone)]
pub struct Places {
    /// The root of the documents: the caller's checkout.
    root: PathBuf,
    /// The task dir of that checkout.
    task_dir: PathBuf,
    log: PathBuf,
    /// `docs/tasks/_docs/comments.jsonl`.
    log_rel: String,
}

impl Places {
    /// The documents are those of the linked worktree the caller is in, if
    /// it is in one; the log is the project's.
    pub fn of(resolved: &ResolvedProject) -> Result<Places, TicketError> {
        let rel_task = mirror::relative_task_dir(resolved)?;
        let log_rel = log_rel(resolved)?;
        let real = |path: PathBuf| path.canonicalize().unwrap_or(path);
        let (root, task_dir) = match &resolved.via_worktree {
            Some(worktree) => {
                let root = real(worktree.clone());
                let task_dir = real(root.join(rel_task));
                (root, task_dir)
            }
            None => (real(resolved.root.clone()), real(resolved.task_dir.clone())),
        };
        Ok(Places {
            root,
            task_dir,
            log: resolved.root.join(&log_rel),
            log_rel,
        })
    }

    /// All comments of the project, oldest first.
    pub fn comments(&self) -> Result<Vec<DocComment>, TicketError> {
        Ok(self.read_log()?.comments)
    }

    /// The log's events, oldest first, and the comments they make.
    pub fn activity(&self) -> Result<(Vec<Event>, Vec<DocComment>), TicketError> {
        let log = self.read_log()?;
        Ok((sort_dedupe(log.events), log.comments))
    }

    fn read_log(&self) -> Result<Log, TicketError> {
        let bytes = match std::fs::read(&self.log) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(err) => {
                return Err(TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read {}: {err}", self.log.display()),
                ))
            }
        };
        let parsed = parse_log(&bytes).map_err(|reason| self.unreadable(&reason))?;
        let comments = fold(&parsed.events).map_err(|reason| self.unreadable(&reason))?;
        let (lines, _) = own_lines(&parsed, &bytes);
        Ok(Log {
            lines,
            events: parsed.events,
            comments,
        })
    }

    fn unreadable(&self, reason: &str) -> TicketError {
        TicketError::new(
            ErrorKind::Conflict,
            format!("{}: {reason} — {LOG_FIX}", self.log_rel),
        )
        .with_details(json!({ "path": self.log_rel, "reason": reason }))
    }

    /// Where each of `comments` is in its document now, same order.
    pub fn locate(&self, comments: Vec<DocComment>) -> Vec<Located> {
        let mut documents: HashMap<String, Option<SearchDoc>> = HashMap::new();
        comments
            .into_iter()
            .map(|comment| {
                let document = documents.entry(comment.path.clone()).or_insert_with(|| {
                    let file = docs::read(&self.root, &self.task_dir, &comment.path).ok()?;
                    Some(search_doc(&file))
                });
                Located::of(comment, document.as_ref())
            })
            .collect()
    }

    /// The comments on `file` that are not removed, located in what was
    /// read of it, by position. Runs no git.
    pub fn on_file(&self, file: &DocFile) -> Result<Vec<Located>, TicketError> {
        let mut comments = self.comments()?;
        comments.retain(|one| one.path == file.path && one.deleted_at.is_none());
        if comments.is_empty() {
            return Ok(Vec::new());
        }
        let document = search_doc(file);
        let mut located: Vec<Located> = comments
            .into_iter()
            .map(|comment| Located::of(comment, Some(&document)))
            .collect();
        located.sort_by_key(Located::span);
        Ok(located)
    }

    /// The log's file.
    pub fn log(&self) -> &Path {
        &self.log
    }

    /// The document at `path`, to comment on.
    pub fn document(&self, path: &str) -> Result<Document, TicketError> {
        let invalid = |why: &str| {
            Err(TicketError::new(
                ErrorKind::Invalid,
                format!("cannot comment on {path}: {why}"),
            ))
        };
        let file = docs::read(&self.root, &self.task_dir, path)?;
        if !docs::is_markdown(path) || !is_document_path(path) {
            return invalid("it is not a markdown document");
        }
        if file.bytes.len() > DOC_TEXT_MAX_BYTES {
            return invalid("it is too large (over 1 MiB)");
        }
        let Ok(text) = String::from_utf8(file.bytes) else {
            return invalid("it is not UTF-8 text");
        };
        let hash = file_hash(text.as_bytes());
        let text = canonicalize_document(&text);
        if text.is_empty() {
            return invalid("it is empty");
        }
        Ok(Document {
            path: file.path,
            hash,
            text,
        })
    }
}

fn search_doc(file: &DocFile) -> SearchDoc {
    SearchDoc::new(&String::from_utf8_lossy(&file.bytes))
}

/// What to do about a log that cannot be read: there is no database side.
pub(crate) const LOG_FIX: &str =
    "nothing else has these comments: restore a good copy of the file from git, or upgrade ticket";

/// The log's path, relative to the project root.
fn log_rel(resolved: &ResolvedProject) -> Result<String, TicketError> {
    let rel_task = mirror::relative_task_dir(resolved)?;
    let base = match rel_task.is_empty() {
        true => String::new(),
        false => format!("{rel_task}/"),
    };
    Ok(format!("{base}{DOCS_DIR}/{DOC_COMMENT_LOG}"))
}

/// A read log.
struct Log {
    /// The file without the lines a clean rewrite drops.
    lines: Vec<u8>,
    events: Vec<Event>,
    comments: Vec<DocComment>,
}

/// A document one can comment on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    path: String,
    /// Of the file's bytes.
    hash: String,
    /// The canonical text: what positions are in.
    text: String,
}

impl Document {
    /// Is this still the text with the hash `selected`, in which a span was
    /// selected? Positions in another text are somewhere else in this one.
    pub fn require_hash(&self, selected: &str) -> Result<(), TicketError> {
        if self.hash == selected {
            return Ok(());
        }
        Err(docs::changed(
            &self.path,
            &self.hash,
            "the text was selected — select it again",
        ))
    }
}

/// A comment and where it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    pub comment: DocComment,
    pub place: Place,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    At(Anchor, Anchor),
    /// The document has nothing like the quote any more.
    Drifted,
    /// No file that may be read is at the path.
    FileMissing,
}

impl Located {
    /// `comment` in its document; `None` for one that may not be read.
    fn of(comment: DocComment, document: Option<&SearchDoc>) -> Located {
        let place = match document {
            None => Place::FileMissing,
            Some(document) => {
                match document.find_recorded(&comment.src, comment.from, comment.to) {
                    Some(found) => Place::At(found.from, found.to),
                    None => Place::Drifted,
                }
            }
        };
        Located { comment, place }
    }

    /// Where the comment is; where it was put, when that is not known.
    pub fn span(&self) -> (Anchor, Anchor) {
        match self.place {
            Place::At(from, to) => (from, to),
            Place::Drifted | Place::FileMissing => (self.comment.from, self.comment.to),
        }
    }

    /// The JSON row (SPEC §4.8).
    pub fn json(&self) -> Value {
        let comment = &self.comment;
        let (from, to) = self.span();
        let mut row = json!({
            "id": comment.id,
            "path": comment.path,
            "date": comment.date,
            "from": from.to_string(),
            "to": to.to_string(),
            "src_text": comment.src,
            "text": comment.text,
            "status": status(comment),
            "drifted": self.place == Place::Drifted,
            "file_missing": self.place == Place::FileMissing,
        });
        let mut set = |key: &str, value: &Option<String>| {
            if let Some(value) = value {
                row[key] = json!(value);
            }
        };
        set("actor", &comment.actor);
        if let Some(closed) = &comment.closed {
            set("closed_at", &Some(closed.at.clone()));
            set("closed_by", &closed.by);
            set("note", &closed.note);
        }
        set("deleted_at", &comment.deleted_at);
        row
    }
}

fn status(comment: &DocComment) -> &'static str {
    match comment.closed {
        None => "open",
        Some(_) => "closed",
    }
}

// --- mutations ------------------------------------------------------------------------

/// Comment on the span `from`..`to` of `document`.
pub fn add_with(
    resolved: &ResolvedProject,
    document: &Document,
    from: &str,
    to: &str,
    text: &str,
) -> Result<DocComment, TicketError> {
    let from = Anchor::parse(from)?;
    let to = Anchor::parse(to)?;
    validate_anchor("from", "document", &document.text, from)?;
    validate_anchor("to", "document", &document.text, to)?;
    validate_order("document", from, to)?;
    let src = extract_anchor_text(&document.text, from, to);
    if src.is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "nothing is selected: a comment on a document is on a piece of its text",
        ));
    }
    let op = Op::Add {
        path: document.path.clone(),
        from,
        to,
        src,
        text: comment_text(text)?,
    };
    write(resolved, |log| Ok((draw_id(resolved, log)?, op)))
}

/// Rewrite a comment's text.
pub fn edit_with(
    resolved: &ResolvedProject,
    cid: &str,
    text: &str,
) -> Result<DocComment, TicketError> {
    let text = comment_text(text)?;
    write(resolved, |log| {
        Ok((log.existing(cid)?.id.clone(), Op::Edit { text }))
    })
}

/// Close a comment, with an optional one-line note.
pub fn close_with(
    resolved: &ResolvedProject,
    cid: &str,
    note: Option<&str>,
) -> Result<DocComment, TicketError> {
    let note = note.map(close_note).transpose()?;
    write(resolved, |log| {
        let comment = log.existing(cid)?;
        if comment.closed.is_some() {
            return Err(already(&comment.id, "closed"));
        }
        Ok((comment.id.clone(), Op::Close { note }))
    })
}

/// Reopen a closed comment.
pub fn reopen_with(resolved: &ResolvedProject, cid: &str) -> Result<DocComment, TicketError> {
    write(resolved, |log| {
        let comment = log.existing(cid)?;
        if comment.closed.is_none() {
            return Err(already(&comment.id, "open"));
        }
        Ok((comment.id.clone(), Op::Reopen))
    })
}

/// Remove a comment, for good.
pub fn remove_with(resolved: &ResolvedProject, cid: &str) -> Result<DocComment, TicketError> {
    write(resolved, |log| {
        Ok((log.existing(cid)?.id.clone(), Op::Remove))
    })
}

impl Log {
    /// The comment `cid`, which is not removed.
    fn existing(&self, cid: &str) -> Result<&DocComment, TicketError> {
        let id = discussion::canonical_id(cid);
        self.comments
            .iter()
            .find(|comment| comment.id == id && comment.deleted_at.is_none())
            .ok_or_else(|| {
                TicketError::new(
                    ErrorKind::NotFound,
                    format!(
                        "no comment {id} on a document — `ticket doc comment list --status all` \
                         lists them"
                    ),
                )
                .with_details(json!({ "id": id }))
            })
    }
}

fn already(id: &str, status: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!("comment {id} is already {status}"),
    )
}

/// Append the event `plan` makes of the log; the comment after it.
fn write(
    resolved: &ResolvedProject,
    plan: impl FnOnce(&Log) -> Result<(String, Op), TicketError>,
) -> Result<DocComment, TicketError> {
    let _lock = mirror::lock::acquire(resolved)?;
    let by = resolved.actor()?;
    let mut log = Places::of(resolved)?.read_log()?;
    let (id, op) = plan(&log)?;
    let stamps: Vec<(String, i64)> = log
        .events
        .iter()
        .map(|event| (event.at.clone(), event.n))
        .collect();
    let (at, n) = next_stamp(&stamps, "", &now_utc());
    let event = Event::new(&at, n, &id, by, op);
    log.lines.extend_from_slice(event.line().as_bytes());
    log.events.push(event);
    let after = fold(&log.events)
        .map_err(|reason| TicketError::new(ErrorKind::Conflict, reason))?
        .into_iter()
        .find(|comment| comment.id == id)
        .ok_or_else(|| {
            TicketError::new(ErrorKind::Storage, format!("comment {id} was not recorded"))
        })?;

    let rel = log_rel(resolved)?;
    let folder = rel
        .strip_suffix(&format!("/{DOC_COMMENT_LOG}"))
        .unwrap_or(DOCS_DIR);
    let absolute = resolved.root.join(folder);
    std::fs::create_dir_all(&absolute).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot create {}: {err}", absolute.display()),
        )
    })?;
    mirror::write_mirror_file_unrecorded(resolved, folder, DOC_COMMENT_LOG, &log.lines)?;
    Ok(after)
}

/// A random id that the log does not have yet.
fn draw_id(resolved: &ResolvedProject, log: &Log) -> Result<String, TicketError> {
    let mut len = discussion::id_len(log.comments.len() as u64);
    for attempt in 1..=64 {
        let suffix = crate::ids::draw_suffix(resolved.store.draw_discussion_bits()?, len);
        let id = format!("c-{suffix}");
        // Any event counts: a remove may have come before its add.
        if crate::ids::is_hash_suffix(&suffix) && !log.events.iter().any(|event| event.id == id) {
            return Ok(id);
        }
        if attempt % 8 == 0 {
            len += 1;
        }
    }
    Err(TicketError::new(
        ErrorKind::Conflict,
        "could not find a free comment id; retry",
    ))
}

fn comment_text(text: &str) -> Result<String, TicketError> {
    if text.trim().is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "the comment is empty — write what it is about",
        ));
    }
    Ok(text.trim_end_matches(['\n', '\r']).to_string())
}

fn close_note(raw: &str) -> Result<String, TicketError> {
    let note = raw.trim();
    let invalid = |message: String| Err(TicketError::new(ErrorKind::Invalid, message));
    if note.is_empty() {
        return invalid("the note is empty — leave it out, or say what was done".to_string());
    }
    if !is_note_text(note) {
        return invalid(
            "a note is one line of plain text (no line breaks or control characters)".to_string(),
        );
    }
    let count = note.chars().count();
    if count > MAX_REASON_CHARS {
        return invalid(format!(
            "the note is {count} characters long — at most {MAX_REASON_CHARS}"
        ));
    }
    Ok(note.to_string())
}

// --- the list -------------------------------------------------------------------------

/// Which comments [`list_at`] shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Open,
    Closed,
    All,
}

impl Status {
    pub fn parse(word: &str) -> Result<Status, TicketError> {
        match word {
            "open" => Ok(Status::Open),
            "closed" => Ok(Status::Closed),
            "all" => Ok(Status::All),
            other => Err(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "invalid status {other:?}: must be one of open|closed|all (open is the default)"
                ),
            )
            .with_details(json!({ "status": other, "valid": ["open", "closed", "all"] }))),
        }
    }

    fn shows(self, comment: &DocComment) -> bool {
        match self {
            Status::Open => comment.closed.is_none(),
            Status::Closed => comment.closed.is_some(),
            Status::All => true,
        }
    }
}

/// The comments of all documents, or of the one at `path`, located, by path
/// and position. `removed` adds the removed ones.
pub fn list_at(
    places: &Places,
    path: Option<&str>,
    status: Status,
    removed: bool,
) -> Result<Vec<Located>, TicketError> {
    let mut comments = places.comments()?;
    if let Some(path) = path {
        comments.retain(|comment| comment.path == path);
        // A document that is gone keeps its comments; anything else that is
        // not a document is a typo.
        if comments.is_empty() {
            docs::read(&places.root, &places.task_dir, path)?;
        }
    }
    comments.retain(|comment| status.shows(comment) && (removed || comment.deleted_at.is_none()));
    let mut located = places.locate(comments);
    // Stable: comments on one place stay oldest first.
    located.sort_by_cached_key(|one| (one.comment.path.clone(), one.span()));
    Ok(located)
}

/// How many open comments each document has, by path. Reads no document.
pub fn open_counts(places: &Places) -> Result<BTreeMap<String, usize>, TicketError> {
    let mut counts = BTreeMap::new();
    for comment in places
        .comments()?
        .iter()
        .filter(|comment| comment.is_open())
    {
        *counts.entry(comment.path.clone()).or_insert(0) += 1;
    }
    Ok(counts)
}

// --- sync -----------------------------------------------------------------------------

/// The log for `ticket sync`: its conflict when it cannot be read.
pub(crate) fn audit(resolved: &ResolvedProject) -> Result<Option<ConflictRecord>, TicketError> {
    let places = Places::of(resolved)?;
    let err = match places.read_log() {
        Ok(_) => return Ok(None),
        Err(err) if err.kind == ErrorKind::Conflict => err,
        Err(err) => return Err(err),
    };
    let bytes = std::fs::read(&places.log).unwrap_or_default();
    Ok(Some(ConflictRecord {
        path: places.log_rel,
        file_hash: file_hash(&bytes),
        db_rev: String::new(),
        reason: err.details["reason"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        duplicate: None,
        regressed: None,
    }))
}

/// Is this the log's path? `ticket sync` can keep neither side of it.
pub(crate) fn is_log_path(path: &str) -> bool {
    path.strip_suffix(DOC_COMMENT_LOG)
        .and_then(|folder| folder.strip_suffix('/'))
        .is_some_and(|folder| folder == DOCS_DIR || folder.ends_with(&format!("/{DOCS_DIR}")))
}

// --- CLI ------------------------------------------------------------------------------

/// `ticket doc comment list [<path>] [--status] [--all]` (env wrapper).
pub fn cmd_list(
    path: Option<&str>,
    status: &str,
    all: bool,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let status = Status::parse(status)?;
    let resolved = resolve(ctx)?;
    list_with(&resolved, path, status, all)
}

/// `ticket doc comment close <cid> [--note]` (env wrapper).
pub fn cmd_close(cid: &str, note: Option<&str>, ctx: &CliContext) -> Result<Output, TicketError> {
    let resolved = resolve(ctx)?;
    changed(&resolved, close_with(&resolved, cid, note)?, "closed")
}

/// `ticket doc comment reopen <cid>` (env wrapper).
pub fn cmd_reopen(cid: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let resolved = resolve(ctx)?;
    changed(&resolved, reopen_with(&resolved, cid)?, "reopened")
}

/// [`cmd_list`] over a resolved project.
pub fn list_with(
    resolved: &ResolvedProject,
    path: Option<&str>,
    status: Status,
    all: bool,
) -> Result<Output, TicketError> {
    let path = path.map(|path| path.strip_prefix("./").unwrap_or(path));
    let rows = list_at(&Places::of(resolved)?, path, status, all)?;
    Ok(Output::new(
        render::doc_comment_list(&rows, path, status),
        rows_json(&rows),
    ))
}

/// A list of comments as JSON.
pub fn rows_json(rows: &[Located]) -> Value {
    json!({
        "rows": rows.iter().map(Located::json).collect::<Vec<_>>(),
        "total": rows.len(),
        "shown": rows.len(),
    })
}

/// The one line of a mutation, and the row.
fn changed(
    resolved: &ResolvedProject,
    comment: DocComment,
    verb: &str,
) -> Result<Output, TicketError> {
    let mut located = Places::of(resolved)?.locate(vec![comment]);
    let Some(row) = located.pop() else {
        return Err(TicketError::new(ErrorKind::Storage, "no comment"));
    };
    let (from, to) = row.span();
    Ok(Output::new(
        format!(
            "{} {verb} ({} @{from}→{to})",
            row.comment.id, row.comment.path
        ),
        row.json(),
    ))
}
