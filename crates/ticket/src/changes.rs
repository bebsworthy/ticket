//! `ticket changes` (TCK-sscm, SPEC §6): what happened to the project's
//! tickets since a point, and the web UI's "Since your last visit" panel.
//!
//! **One model.** A [`Baseline`] is what was known at the point: each
//! ticket's title, status and tombstone, its status entries and its
//! discussion events. [`diff`] compares it with the tickets as they are now.
//! A point only decides where the baseline comes from:
//!
//! - a **git ref**: the mirror files at that commit ([`at_ref`]). What the
//!   committed mirror did not hold is new, whatever its timestamp.
//! - a **date**: what is stamped before it ([`at_date`]). Nothing records
//!   when a title changed or a ticket was restored, so a date shows neither.
//! - **last**: the baseline saved by the reader's latest mark
//!   (`store/changes.rs`). A baseline rather than a time, so an older change
//!   that comes with a later pull is new, and so is one made in the second
//!   of the mark.
//!
//! `ticket changes` ends with the open comments on documents (TCK-2gjd):
//! what there is now, not a difference.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{DateTime, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::cli::CliContext;
use crate::clock::{now_utc, TS_FORMAT};
use crate::discussion::DISCUSSION_LOG;
use crate::doc_comments::{self, Places};
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::mirror::{self, git, import, purged};
use crate::model::{StatusEntry, TicketStatus};
use crate::project::resolution::{resolve, ResolvedProject};
use crate::render;
use crate::server::events;
use crate::status_notes::{self, StatusNote};
use crate::store::{CommentFilter, EventNow, QuestionFilter, TicketNow};

/// The web panel's reader; a CLI reader is [`cli_reader`].
const WEB_READER: &str = "web";

/// How much of a question, an answer or a comment a line shows.
const PREVIEW_WIDTH: usize = 80;

/// What was known of one ticket.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    /// `None` = not known (a date, an unreadable file).
    #[serde(rename = "t", default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    /// Empty = not known.
    #[serde(rename = "s", default)]
    status: String,
    #[serde(rename = "d", default, skip_serializing_if = "std::ops::Not::not")]
    deleted: bool,
    /// The status entries, `<status>@<time>`.
    #[serde(rename = "h", default)]
    entries: BTreeSet<String>,
    /// The discussion events' eids.
    #[serde(rename = "e", default, skip_serializing_if = "BTreeSet::is_empty")]
    events: BTreeSet<String>,
    /// Entries stamped before this are known too.
    #[serde(skip)]
    entries_before: Option<String>,
    /// Events stamped before this are known too.
    #[serde(skip)]
    events_before: Option<String>,
}

impl Known {
    fn has_entry(&self, entry: &StatusEntry) -> bool {
        self.entries.contains(&entry_key(entry)) || is_before(&entry.at, &self.entries_before)
    }

    fn has_event(&self, event: &EventNow) -> bool {
        self.events.contains(&event.eid) || is_before(&event.at, &self.events_before)
    }
}

fn is_before(at: &str, limit: &Option<String>) -> bool {
    limit.as_deref().is_some_and(|limit| at < limit)
}

/// An entry without its actor, which an import may add later.
fn entry_key(entry: &StatusEntry) -> String {
    StatusEntry::new(&entry.status, &entry.at).token()
}

/// What was known of the project, by ticket id.
type Baseline = BTreeMap<String, Known>;

/// Everything there is now, as a later baseline.
fn baseline_of(now: &[TicketNow]) -> Baseline {
    now.iter()
        .map(|ticket| {
            let known = Known {
                title: Some(ticket.title.clone()),
                status: ticket.status.clone(),
                deleted: ticket.deleted_at.is_some(),
                entries: ticket.history.iter().map(entry_key).collect(),
                events: ticket.events.iter().map(|e| e.eid.clone()).collect(),
                ..Known::default()
            };
            (ticket.id.clone(), known)
        })
        .collect()
}

fn state_json(baseline: &Baseline) -> Result<String, TicketError> {
    serde_json::to_string(baseline).map_err(|err| {
        TicketError::new(
            ErrorKind::Storage,
            format!("cannot write the change mark: {err}"),
        )
    })
}

// --- the changes ------------------------------------------------------------------

/// A ticket that appeared.
#[derive(Debug, Serialize)]
struct Created {
    id: String,
    title: String,
    /// The status it has now.
    status: String,
    at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    by: Option<String>,
}

/// One status entry since the point.
#[derive(Debug, Serialize)]
struct Step {
    status: String,
    at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    by: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    reasons: Vec<String>,
}

/// A ticket whose status changed.
#[derive(Debug, Serialize)]
struct Moved {
    id: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<String>,
    to: String,
    /// The latest step's.
    at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    by: Option<String>,
    steps: Vec<Step>,
}

#[derive(Debug, Serialize)]
struct Retitled {
    id: String,
    from: String,
    to: String,
    #[serde(skip)]
    order: String,
}

/// A ticket that went away (`purged`: for good) or came back.
#[derive(Debug, Serialize)]
struct Gone {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    at: Option<String>,
    purged: bool,
}

#[derive(Debug, Serialize)]
struct Restored {
    id: String,
    title: String,
    status: String,
    #[serde(skip)]
    order: String,
}

#[derive(Debug, Serialize)]
struct QuestionChange {
    id: String,
    ticket: String,
    title: String,
    question: String,
    status: String,
    /// The free answer and the approved options; `answered` rows only.
    #[serde(skip_serializing_if = "Option::is_none")]
    answer: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    approved: Vec<String>,
    at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    by: Option<String>,
}

#[derive(Debug, Serialize)]
struct CommentChange {
    id: String,
    ticket: String,
    title: String,
    text: String,
    at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    by: Option<String>,
}

#[derive(Debug, Default, Serialize)]
struct Changes {
    created: Vec<Created>,
    closed: Vec<Moved>,
    moved: Vec<Moved>,
    /// `None` = the baseline cannot tell (a date).
    retitled: Option<Vec<Retitled>>,
    deleted: Vec<Gone>,
    restored: Vec<Restored>,
    questions: Vec<QuestionChange>,
    answered: Vec<QuestionChange>,
    comments: Vec<CommentChange>,
}

impl Changes {
    fn total(&self) -> usize {
        self.created.len()
            + self.closed.len()
            + self.moved.len()
            + self.retitled.as_ref().map_or(0, Vec::len)
            + self.deleted.len()
            + self.restored.len()
            + self.questions.len()
            + self.answered.len()
            + self.comments.len()
    }

    /// Newest first in every group, by id within one second.
    fn sort(&mut self) {
        macro_rules! newest_first {
            ($rows:expr, $key:ident) => {
                $rows.sort_by(|a, b| (&b.$key, &a.id).cmp(&(&a.$key, &b.id)))
            };
        }
        newest_first!(self.created, at);
        newest_first!(self.closed, at);
        newest_first!(self.moved, at);
        if let Some(retitled) = &mut self.retitled {
            newest_first!(retitled, order);
        }
        newest_first!(self.deleted, at);
        newest_first!(self.restored, order);
        newest_first!(self.questions, at);
        newest_first!(self.answered, at);
        newest_first!(self.comments, at);
    }
}

fn ids(now: &[TicketNow]) -> HashSet<&str> {
    now.iter().map(|ticket| ticket.id.as_str()).collect()
}

/// What differs between `base` and `now`. `purges` are the purges that
/// propagated (id → time): what dates a ticket that is in `base` but gone.
fn diff(
    resolved: &ResolvedProject,
    base: &Baseline,
    now: &[TicketNow],
    purges: &HashMap<String, String>,
) -> Result<Changes, TicketError> {
    let notes = resolved.store.status_note_events()?;
    let mut out = Changes {
        retitled: Some(Vec::new()),
        ..Changes::default()
    };
    for ticket in now {
        let known = base.get(&ticket.id);
        match (known, &ticket.deleted_at) {
            // Came and went, or was gone already.
            (None, Some(_)) => continue,
            (Some(known), Some(at)) => {
                if !known.deleted {
                    out.deleted.push(Gone {
                        id: ticket.id.clone(),
                        title: Some(ticket.title.clone()),
                        at: Some(at.clone()),
                        purged: false,
                    });
                }
                continue;
            }
            (None, None) => out.created.push(Created {
                id: ticket.id.clone(),
                title: ticket.title.clone(),
                status: ticket.status.clone(),
                at: ticket.created_at.clone(),
                by: ticket.history.first().and_then(|entry| entry.actor.clone()),
            }),
            (Some(known), None) if known.deleted => out.restored.push(Restored {
                id: ticket.id.clone(),
                title: ticket.title.clone(),
                status: ticket.status.clone(),
                order: ticket.modified_at.clone(),
            }),
            (Some(_), None) => {}
        }
        if let (Some(title), Some(retitled)) = (
            known.and_then(|known| known.title.as_ref()),
            &mut out.retitled,
        ) {
            if *title != ticket.title {
                retitled.push(Retitled {
                    id: ticket.id.clone(),
                    from: title.clone(),
                    to: ticket.title.clone(),
                    order: ticket.modified_at.clone(),
                });
            }
        }
        let notes = notes.get(&ticket.id).map_or(&[][..], Vec::as_slice);
        if let Some(moved) = moved(ticket, known, &status_notes::join(notes, &ticket.history)) {
            if TicketStatus::parse(&moved.to).is_some_and(TicketStatus::is_closed) {
                out.closed.push(moved);
            } else {
                out.moved.push(moved);
            }
        }
        discussion_changes(resolved, ticket, known, &mut out)?;
    }
    let here = ids(now);
    for (id, known) in base {
        if known.deleted || here.contains(id.as_str()) {
            continue;
        }
        out.deleted.push(Gone {
            id: id.clone(),
            title: known.title.clone(),
            at: purges.get(id).cloned(),
            purged: true,
        });
    }
    Ok(out)
}

/// The ticket's status entries that are new, as one move. A created ticket's
/// first entry is its creation.
fn moved(ticket: &TicketNow, known: Option<&Known>, notes: &[StatusNote]) -> Option<Moved> {
    let is_new = |entry: &StatusEntry| known.is_none_or(|known| !known.has_entry(entry));
    let mut steps: Vec<Step> = Vec::new();
    let mut before: Option<&StatusEntry> = None;
    for (index, entry) in ticket.history.iter().enumerate() {
        if !is_new(entry) || (known.is_none() && index == 0) {
            if steps.is_empty() {
                before = Some(entry);
            }
            continue;
        }
        steps.push(Step {
            status: entry.status.clone(),
            at: entry.at.clone(),
            by: entry.actor.clone(),
            reasons: notes
                .iter()
                .filter(|note| note.status == entry.status && note.since == entry.at)
                .map(|note| note.text.clone())
                .collect(),
        });
    }
    let last = steps.last()?;
    let (at, by) = (last.at.clone(), last.by.clone());
    let from = known
        .map(|known| known.status.clone())
        .filter(|status| !status.is_empty())
        .or_else(|| before.map(|entry| entry.status.clone()));
    Some(Moved {
        id: ticket.id.clone(),
        title: ticket.title.clone(),
        from,
        to: ticket.status.clone(),
        at,
        by,
        steps,
    })
}

/// The new questions, answers and comments of one ticket. The rows are the
/// discussion as it is now: a removed comment, or an answer that was taken
/// back, is not a change.
fn discussion_changes(
    resolved: &ResolvedProject,
    ticket: &TicketNow,
    known: Option<&Known>,
    out: &mut Changes,
) -> Result<(), TicketError> {
    let new: Vec<&EventNow> = ticket
        .events
        .iter()
        .filter(|event| known.is_none_or(|known| !known.has_event(event)))
        .collect();
    let of = |op: &str| -> HashMap<&str, &EventNow> {
        new.iter()
            .filter(|event| event.op == op)
            .map(|event| (event.entity.as_str(), *event))
            .collect()
    };
    let (asked, commented) = (of("question.add"), of("comment.add"));
    let mut answered = of("question.answer");
    for (qid, event) in of("question.approve") {
        match answered.get(qid) {
            Some(other) if other.at >= event.at => {}
            _ => {
                answered.insert(qid, event);
            }
        }
    }
    if !asked.is_empty() || !answered.is_empty() {
        for view in resolved
            .store
            .list_questions(&ticket.id, &QuestionFilter::default())?
        {
            let question = &view.question;
            let row = |event: &EventNow, by: &Option<String>| QuestionChange {
                id: question.id.clone(),
                ticket: ticket.id.clone(),
                title: ticket.title.clone(),
                question: question.question.clone(),
                status: question.status.clone(),
                answer: None,
                approved: Vec::new(),
                at: event.at.clone(),
                by: by.clone(),
            };
            if let Some(event) = asked.get(question.id.as_str()) {
                out.questions.push(row(event, &question.asked_by));
            }
            if let Some(event) = answered
                .get(question.id.as_str())
                .filter(|_| question.status != "open")
            {
                out.answered.push(QuestionChange {
                    answer: question.answer_text.clone(),
                    approved: view
                        .suggestions
                        .iter()
                        .filter(|suggestion| suggestion.approved)
                        .map(|suggestion| suggestion.text.clone())
                        .collect(),
                    ..row(event, &question.answered_by)
                });
            }
        }
    }
    if !commented.is_empty() {
        for comment in resolved
            .store
            .list_comments(&ticket.id, &CommentFilter::default())?
        {
            if let Some(event) = commented.get(comment.id.as_str()) {
                out.comments.push(CommentChange {
                    id: comment.id,
                    ticket: ticket.id.clone(),
                    title: ticket.title.clone(),
                    text: comment.text,
                    at: event.at.clone(),
                    by: comment.actor,
                });
            }
        }
    }
    Ok(())
}

// --- the points -------------------------------------------------------------------

/// What `--since` names.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Point {
    Last,
    /// Canonical UTC.
    Date(String),
    Ref(String),
}

/// `last`, a UTC date or time, else a git ref.
fn parse_point(raw: &str) -> Result<Point, TicketError> {
    let raw = raw.trim();
    if raw == "last" {
        return Ok(Point::Last);
    }
    let bytes = raw.as_bytes();
    let date_shaped = bytes.len() >= 10
        && bytes[..10].iter().enumerate().all(|(index, byte)| {
            if matches!(index, 4 | 7) {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
        && matches!(bytes.get(10), None | Some(b'T'));
    if date_shaped {
        let midnight = |date: NaiveDate| date.and_hms_opt(0, 0, 0);
        let parsed = NaiveDate::parse_from_str(raw, "%Y-%m-%d")
            .ok()
            .and_then(midnight)
            .or_else(|| NaiveDateTime::parse_from_str(raw, TS_FORMAT).ok())
            .or_else(|| NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%MZ").ok());
        return match parsed {
            Some(time) => Ok(Point::Date(time.format(TS_FORMAT).to_string())),
            None => Err(bad_point(raw, "is not a date")),
        };
    }
    // git would read a leading `-` as an option.
    if raw.is_empty() || raw.starts_with('-') || raw.contains(char::is_control) {
        return Err(bad_point(raw, "is not a point"));
    }
    Ok(Point::Ref(raw.to_string()))
}

fn bad_point(raw: &str, problem: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "--since {raw:?} {problem} — give `last`, a UTC date (2026-11-24 or \
             2026-11-24T09:30:00Z) or a git commit (HEAD~3, a branch, a tag, a hash)"
        ),
    )
}

/// What is stamped before `since`.
fn at_date(now: &[TicketNow], since: &str) -> Baseline {
    now.iter()
        .filter(|ticket| ticket.created_at.as_str() < since)
        .map(|ticket| {
            let status = ticket
                .history
                .iter()
                .rfind(|entry| entry.at.as_str() < since)
                .map(|entry| entry.status.clone())
                .unwrap_or_default();
            let known = Known {
                status,
                deleted: ticket.deleted_at.as_deref().is_some_and(|at| at < since),
                entries_before: Some(since.to_string()),
                events_before: Some(since.to_string()),
                ..Known::default()
            };
            (ticket.id.clone(), known)
        })
        .collect()
}

/// One commit.
struct Commit {
    sha: String,
    /// Its committer time, canonical UTC.
    at: String,
}

fn find_commit(resolved: &ResolvedProject, raw: &str) -> Result<Commit, TicketError> {
    // `HEAD` is the HEAD of the checkout the command runs in.
    let cwd = resolved.via_worktree.as_deref().unwrap_or(&resolved.root);
    if !git::run_plain(cwd, ["rev-parse", "--git-dir"])?.success() {
        return Err(bad_point(
            raw,
            &format!(
                "is not a date, and {} is not in a git repository",
                cwd.display()
            ),
        ));
    }
    let found = git::run_plain(
        cwd,
        [
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{raw}^{{commit}}"),
        ],
    )?;
    let sha = found.stdout.trim().to_string();
    // (`^HEAD` verifies too, as `^<hash>`.)
    let is_hash = !sha.is_empty() && sha.bytes().all(|byte| byte.is_ascii_hexdigit());
    if !found.success() || !is_hash {
        return Err(bad_point(
            raw,
            "is not a date or a commit of this repository",
        ));
    }
    let shown = git::run_plain(cwd, ["log", "-1", "--format=%ct", &sha])?;
    let at = shown
        .stdout
        .trim()
        .parse::<i64>()
        .ok()
        .and_then(|secs| DateTime::from_timestamp(secs, 0))
        .map(|time| time.format(TS_FORMAT).to_string())
        .ok_or_else(|| {
            TicketError::new(
                ErrorKind::Io,
                format!(
                    "cannot read the time of commit {sha}: {}",
                    shown.stderr.trim()
                ),
            )
        })?;
    Ok(Commit { sha, at })
}

/// What the mirror held at `commit`.
fn at_ref(
    resolved: &ResolvedProject,
    commit: &Commit,
    now: &[TicketNow],
) -> Result<Baseline, TicketError> {
    let rel_task = mirror::relative_task_dir(resolved)?;
    let listed = git::run_plain(
        &resolved.root,
        [
            "ls-tree",
            "-r",
            "-z",
            &commit.sha,
            "--",
            &format!("{rel_task}/"),
        ],
    )?;
    if !listed.success() {
        return Err(TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot list commit {}: {}",
                commit.sha,
                listed.stderr.trim()
            ),
        ));
    }
    // `<mode> blob <oid>\t<task dir>/<ID>-<slug>/<file>`
    let mut files: Vec<(String, String, String)> = Vec::new();
    for line in listed.stdout.split('\0') {
        let Some((meta, path)) = line.split_once('\t') else {
            continue;
        };
        let Some((dir, file)) = path
            .strip_prefix(rel_task.as_str())
            .and_then(|rest| rest.strip_prefix('/'))
            .and_then(|rest| rest.split_once('/'))
        else {
            continue;
        };
        let wanted = matches!(
            file,
            "ticket.md" | "history.log" | DISCUSSION_LOG | crate::consts::QUESTIONS_MD
        );
        if let (true, Some(id), Some(oid)) = (
            wanted,
            mirror::dir_ticket_id(dir, &resolved.shortcode),
            meta.rsplit(' ').next(),
        ) {
            files.push((id.to_string(), file.to_string(), oid.to_string()));
        }
    }
    if files.is_empty() && now.iter().any(|ticket| ticket.created_at < commit.at) {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "commit {} has no tickets under {rel_task}/, though some are older than it \
                 — is the mirror committed? Give a date instead: --since {}",
                short(&commit.sha),
                commit.at
            ),
        ));
    }
    let oids: Vec<String> = files.iter().map(|(_, _, oid)| oid.clone()).collect();
    let blobs = git::read_blobs(&resolved.root, &oids)?;

    let mut by_ticket: BTreeMap<String, HashMap<String, Vec<u8>>> = BTreeMap::new();
    for ((id, file, _), bytes) in files.into_iter().zip(blobs) {
        by_ticket.entry(id).or_default().insert(file, bytes);
    }
    by_ticket
        .into_iter()
        .map(|(id, files)| {
            // A ref from before the ids were hashes.
            Ok((
                resolved.store.resolve_ticket_id(&id)?,
                known_at(&files, &commit.at),
            ))
        })
        .collect()
}

/// One ticket's files at a commit made at `commit_at`. Older layouts leave
/// out the history or the discussion log: what those files would say is then
/// judged by the commit's time.
fn known_at(files: &HashMap<String, Vec<u8>>, commit_at: &str) -> Known {
    let text = |file: &str| files.get(file).map(|bytes| String::from_utf8_lossy(bytes));
    let parsed = files
        .get("ticket.md")
        .and_then(|bytes| import::parse_ticket_md_any(bytes).ok());
    let mut entries: BTreeSet<String> = text("history.log")
        .iter()
        .flat_map(|log| log.lines())
        .chain(
            parsed
                .iter()
                .flat_map(|md| md.history_block.iter().map(String::as_str)),
        )
        .filter_map(StatusEntry::parse_token)
        .map(|entry| entry_key(&entry))
        .collect();
    if let (true, Some(md)) = (entries.is_empty(), &parsed) {
        if let Some(at) = &md.status_changed {
            entries.insert(StatusEntry::new(&md.status, at).token());
        }
    }
    let events: BTreeSet<String> = text(DISCUSSION_LOG)
        .iter()
        .flat_map(|log| log.lines())
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|event| event["eid"].as_str().map(str::to_string))
        .collect();
    // `questions.md` is committed only in layouts that may have no log.
    let no_log =
        !files.contains_key(DISCUSSION_LOG) && files.contains_key(crate::consts::QUESTIONS_MD);
    Known {
        entries_before: entries.is_empty().then(|| commit_at.to_string()),
        events_before: no_log.then(|| commit_at.to_string()),
        title: parsed.as_ref().map(|md| md.title.clone()),
        status: parsed
            .as_ref()
            .map(|md| md.status.clone())
            .unwrap_or_default(),
        deleted: parsed.is_some_and(|md| md.deleted.is_some()),
        entries,
        events,
    }
}

// --- the commands -----------------------------------------------------------------

/// `ticket changes` (env wrapper).
pub fn cmd_changes(since: &str, mark: bool, ctx: &CliContext) -> Result<Output, TicketError> {
    let point = parse_point(since)?;
    let resolved = resolve(ctx)?;
    changes_at(&resolved, since.trim(), &point, mark)
}

/// [`cmd_changes`] on an open project.
pub fn changes_with(
    resolved: &ResolvedProject,
    since: &str,
    mark: bool,
) -> Result<Output, TicketError> {
    changes_at(resolved, since.trim(), &parse_point(since)?, mark)
}

/// The mark's key of a command run by `actor`. Never [`WEB_READER`].
fn cli_reader(actor: Option<&str>) -> String {
    format!("actor:{}", actor.unwrap_or_default())
}

fn changes_at(
    resolved: &ResolvedProject,
    value: &str,
    point: &Point,
    mark: bool,
) -> Result<Output, TicketError> {
    let actor = if mark || *point == Point::Last {
        resolved.actor()?
    } else {
        None
    };
    let reader = cli_reader(actor.as_deref());
    let who = actor.as_deref().unwrap_or("an unknown actor");
    let now = resolved.store.tickets_now()?;
    let purges = purged::purged_ids(resolved)?;

    let mut since = Map::new();
    let (kind, label, changes) = match point {
        Point::Ref(_) => {
            let commit = find_commit(resolved, value)?;
            since.insert("commit".into(), json!(commit.sha));
            since.insert("at".into(), json!(commit.at));
            let base = at_ref(resolved, &commit, &now)?;
            let label = format!(
                "{value} ({} · {})",
                short(&commit.sha),
                render::header_datetime(&commit.at)
            );
            ("ref", label, Some(diff(resolved, &base, &now, &purges)?))
        }
        Point::Date(at) => {
            since.insert("at".into(), json!(at));
            let mut changes = diff(resolved, &at_date(&now, at), &now, &purges)?;
            changes.retitled = None;
            // The baseline is made of what is still here.
            let here = ids(&now);
            changes.deleted.extend(
                purges
                    .iter()
                    .filter(|(id, stamp)| *stamp >= at && !here.contains(id.as_str()))
                    .map(|(id, stamp)| Gone {
                        id: id.clone(),
                        title: None,
                        at: Some(stamp.clone()),
                        purged: true,
                    }),
            );
            ("date", render::header_datetime(at), Some(changes))
        }
        Point::Last => match resolved.store.change_mark(&reader)? {
            Some(mark) => {
                since.insert("at".into(), json!(mark.at));
                let changes = diff(resolved, &read_mark(&mark.state)?, &now, &purges)?;
                let label = format!(
                    "the mark of {} for {who}",
                    render::header_datetime(&mark.at)
                );
                ("last", label, Some(changes))
            }
            None => ("last", String::new(), None),
        },
    };
    since.insert("kind".into(), json!(kind));
    since.insert("value".into(), json!(value));
    let mut markdown = match &changes {
        Some(_) => format!("# Changes since {label}"),
        None if mark => format!("changes: no earlier mark for {who}"),
        None => format!("changes: no mark yet for {who} — `ticket changes --mark` sets one"),
    };
    let known = changes.is_some();
    let mut changes = changes.unwrap_or(Changes {
        retitled: Some(Vec::new()),
        ..Changes::default()
    });
    changes.sort();
    if known {
        markdown.push_str(&markdown_body(&changes));
    }
    let mut data = changes_json(&changes, Value::Object(since))?;
    // TCK-2gjd: what is open on documents now, whatever the point — nothing
    // else tells an agent of it.
    let mut notes = Vec::new();
    let mut on_documents = BTreeMap::new();
    match Places::of(resolved).and_then(|places| doc_comments::open_counts(&places)) {
        Ok(counts) => on_documents = counts,
        Err(err) => notes.push(format!("comments on documents: {}", err.message)),
    }
    markdown.push_str(&doc_comments_section(&on_documents));
    let rows = on_documents.iter();
    let rows = rows.map(|(path, open)| json!({ "path": path, "open": open }));
    data.insert("doc_comments".into(), rows.collect());
    if mark {
        let at = now_utc();
        resolved
            .store
            .set_change_mark(&reader, &at, &state_json(&baseline_of(&now))?)?;
        events::emit(resolved, events::Change::changes());
        markdown.push_str(&format!(
            "\n\nmarked {} for {who}",
            render::header_datetime(&at)
        ));
        data.insert("marked".into(), json!(at));
    }
    Ok(Output::new(markdown, Value::Object(data)).with_notes(notes))
}

/// The end of `ticket changes`: the documents with open comments. Not a
/// change since the point, so no part of the count.
fn doc_comments_section(open: &BTreeMap<String, usize>) -> String {
    if open.is_empty() {
        return String::new();
    }
    let total: usize = open.values().sum();
    let mut out = format!("\n\n## Open comments on documents ({total})\n");
    for (path, count) in open {
        out.push_str(&format!("\n- {path} · {count}"));
    }
    out.push_str("\n\nread them: `ticket doc comment list`");
    out
}

fn read_mark(state: &str) -> Result<Baseline, TicketError> {
    serde_json::from_str(state).map_err(|err| {
        TicketError::new(
            ErrorKind::Storage,
            format!("the saved change mark is unreadable: {err}"),
        )
    })
}

fn short(sha: &str) -> &str {
    sha.get(..8).unwrap_or(sha)
}

// --- the web panel ----------------------------------------------------------------

/// `GET /api/projects/{code}/changes`: the changes since the human last
/// marked them as seen in the web UI. The first call starts the record: what
/// happened before it is not a change. `token` names the state shown;
/// `actor` is whose own changes the panel leaves out.
pub fn panel_with(resolved: &ResolvedProject) -> Result<Output, TicketError> {
    let now = resolved.store.tickets_now()?;
    let state = state_json(&baseline_of(&now))?;
    let mark = match resolved.store.change_mark(WEB_READER)? {
        Some(mark) => mark,
        None => {
            resolved
                .store
                .start_change_mark(WEB_READER, &now_utc(), &state)?;
            resolved
                .store
                .change_mark(WEB_READER)?
                .ok_or_else(|| TicketError::new(ErrorKind::Storage, "the change mark vanished"))?
        }
    };
    let purges = purged::purged_ids(resolved)?;
    let mut changes = diff(resolved, &read_mark(&mark.state)?, &now, &purges)?;
    changes.sort();
    let mut data = changes_json(&changes, json!({ "kind": "last", "at": mark.at }))?;
    data.insert("token".into(), json!(token_of(&state)));
    // An invalid `TICKET_ACTOR` fails writes, not this.
    if let Ok(Some(actor)) = resolved.actor() {
        data.insert("actor".into(), json!(actor));
    }
    Ok(Output::new(
        format!("changes: {}\n", changes.total()),
        Value::Object(data),
    ))
}

/// `POST /api/projects/{code}/changes/seen`: what the panel showed is seen.
/// `token` is the panel's: when the state is no longer the one it showed,
/// nothing moves (Conflict).
pub fn seen_with(resolved: &ResolvedProject, token: &str) -> Result<Output, TicketError> {
    let state = state_json(&baseline_of(&resolved.store.tickets_now()?))?;
    let current = token_of(&state);
    if current != token {
        return Err(TicketError::new(
            ErrorKind::Conflict,
            "something changed since this list was read — read it again",
        )
        .with_details(json!({ "token": current })));
    }
    let at = now_utc();
    resolved.store.set_change_mark(WEB_READER, &at, &state)?;
    events::emit(resolved, events::Change::changes());
    Ok(Output::new(
        format!("marked {}\n", render::header_datetime(&at)),
        json!({ "marked": at }),
    ))
}

fn token_of(state: &str) -> String {
    let mut hash = crate::hashes::file_hash(state.as_bytes());
    hash.truncate(16);
    hash
}

// --- rendering --------------------------------------------------------------------

fn changes_json(changes: &Changes, since: Value) -> Result<Map<String, Value>, TicketError> {
    let value = serde_json::to_value(changes).map_err(|err| {
        TicketError::new(
            ErrorKind::Storage,
            format!("cannot list the changes: {err}"),
        )
    })?;
    let Value::Object(mut data) = value else {
        return Ok(Map::new());
    };
    data.insert("since".into(), since);
    data.insert("total".into(), json!(changes.total()));
    Ok(data)
}

/// The groups that have rows, or `nothing changed`.
fn markdown_body(changes: &Changes) -> String {
    if changes.total() == 0 {
        return "\n\nnothing changed".to_string();
    }
    let mut out = String::new();
    let mut group = |heading: &str, lines: Vec<String>| {
        if !lines.is_empty() {
            out.push_str(&format!("\n\n## {heading} ({})\n\n", lines.len()));
            out.push_str(&lines.join("\n"));
        }
    };
    group(
        "Created",
        changes
            .created
            .iter()
            .map(|row| {
                format!(
                    "- {} · {} · {}{}",
                    row.id,
                    row.status,
                    row.title,
                    stamp(&row.at, &row.by)
                )
            })
            .collect(),
    );
    group("Closed", changes.closed.iter().map(moved_line).collect());
    group("Moved", changes.moved.iter().map(moved_line).collect());
    group(
        "Retitled",
        changes
            .retitled
            .iter()
            .flatten()
            .map(|row| format!("- {} · {} → {}", row.id, row.from, row.to))
            .collect(),
    );
    group(
        "Deleted",
        changes
            .deleted
            .iter()
            .map(|row| {
                let mut line = format!("- {}", row.id);
                if row.purged {
                    line.push_str(" · purged");
                }
                if let Some(title) = &row.title {
                    line.push_str(&format!(" · {title}"));
                }
                if let Some(at) = &row.at {
                    line.push_str(&stamp(at, &None));
                }
                line
            })
            .collect(),
    );
    group(
        "Restored",
        changes
            .restored
            .iter()
            .map(|row| format!("- {} · {} · {}", row.id, row.status, row.title))
            .collect(),
    );
    group(
        "New questions",
        changes
            .questions
            .iter()
            .map(|row| {
                format!(
                    "- {} · {} · {} · {}{}",
                    row.ticket,
                    row.id,
                    row.status,
                    render::preview_at(&row.question, PREVIEW_WIDTH),
                    stamp(&row.at, &row.by)
                )
            })
            .collect(),
    );
    group(
        "Answered questions",
        changes
            .answered
            .iter()
            .map(|row| {
                let answer = row
                    .approved
                    .iter()
                    .map(String::as_str)
                    .chain(row.answer.as_deref())
                    .collect::<Vec<_>>()
                    .join("; ");
                format!(
                    "- {} · {} · {}{}\n  - answer: {}",
                    row.ticket,
                    row.id,
                    render::preview_at(&row.question, PREVIEW_WIDTH),
                    stamp(&row.at, &row.by),
                    render::preview_at(&answer, PREVIEW_WIDTH)
                )
            })
            .collect(),
    );
    group(
        "New comments",
        changes
            .comments
            .iter()
            .map(|row| {
                format!(
                    "- {} · {} · {}{}",
                    row.ticket,
                    row.id,
                    render::preview_at(&row.text, PREVIEW_WIDTH),
                    stamp(&row.at, &row.by)
                )
            })
            .collect(),
    );
    out
}

/// `- <ID> · todo → doing → done · <title> (<time> · by <actor>)` and its
/// reasons.
fn moved_line(row: &Moved) -> String {
    let mut path: Vec<&str> = row
        .from
        .iter()
        .map(String::as_str)
        .chain(row.steps.iter().map(|step| step.status.as_str()))
        .collect();
    // An entry that was merged in from before the current one.
    if path.last() != Some(&row.to.as_str()) {
        path.push(&row.to);
    }
    let mut line = format!(
        "- {} · {} · {}{}",
        row.id,
        path.join(" → "),
        row.title,
        stamp(&row.at, &row.by)
    );
    for reason in row.steps.iter().flat_map(|step| &step.reasons) {
        line.push_str(&format!("\n  - reason: {reason}"));
    }
    line
}

/// ` (<YYYY-MM-DD HH:MM> · by <actor>)`.
fn stamp(at: &str, by: &Option<String>) -> String {
    format!(
        " ({}{})",
        render::header_datetime(at),
        render::by_segment(by.as_deref())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_is_last_a_date_or_a_ref() {
        let date = |at: &str| Point::Date(at.to_string());
        for (raw, want) in [
            ("last", Point::Last),
            (" last ", Point::Last),
            ("2026-11-24", date("2026-11-24T00:00:00Z")),
            ("2026-11-24T09:30Z", date("2026-11-24T09:30:00Z")),
            ("2026-11-24T09:30:05Z", date("2026-11-24T09:30:05Z")),
            ("HEAD~3", Point::Ref("HEAD~3".into())),
            ("2026-11-24-rc", Point::Ref("2026-11-24-rc".into())),
            ("refs/heads/last", Point::Ref("refs/heads/last".into())),
        ] {
            assert_eq!(parse_point(raw).expect(raw), want, "{raw}");
        }
        for raw in [
            "",
            "2026-13-01",
            "2026-11-24T25:00Z",
            "2026-11-24T09:30:00+02:00",
            "--all",
            "a\nb",
        ] {
            let err = parse_point(raw).expect_err(raw);
            assert_eq!(err.kind, ErrorKind::Invalid, "{raw}");
            assert!(err.message.contains("give `last`"), "{}", err.message);
        }
    }

    #[test]
    fn a_saved_baseline_reads_back() {
        let known = Known {
            title: Some("T".into()),
            status: "todo".into(),
            deleted: true,
            entries: BTreeSet::from(["todo@2026-11-24T09:00:00Z".into()]),
            events: BTreeSet::from(["0123456789abcdef".into()]),
            ..Known::default()
        };
        let base = Baseline::from([("TST-k3v9".to_string(), known)]);
        let state = state_json(&base).expect("json");
        assert_eq!(read_mark(&state).expect("baseline"), base);
    }

    #[test]
    fn an_old_layout_is_judged_by_the_time_of_its_commit() {
        let files = HashMap::from([
            (
                "ticket.md".to_string(),
                b"---\nid: TST-0001\ntitle: Old\nstatus: todo\n---\n\n# Description\n".to_vec(),
            ),
            ("questions.md".to_string(), Vec::new()),
        ]);
        let known = known_at(&files, "2026-11-24T09:00:00Z");
        assert_eq!(known.title.as_deref(), Some("Old"));
        let entry = |at: &str| StatusEntry::new("todo", at);
        assert!(known.has_entry(&entry("2026-11-24T08:59:59Z")));
        assert!(!known.has_entry(&entry("2026-11-24T09:00:00Z")));
        assert_eq!(known.events_before.as_deref(), Some("2026-11-24T09:00:00Z"));
    }
}
