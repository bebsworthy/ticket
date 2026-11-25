//! `ticket task …` command implementations (TCK-0004/0006/0007): `new`,
//! show (bare `task <ID>`), `update` (stdin JSON merge-patch), `move`,
//! `edit` (TTY-gated `$EDITOR`), `delete` (soft / `--purge` behind typed
//! confirmation), `restore`, the content commands `desc`/`spec`/`report`
//! `[get] / set / append / patch` (markdown bodies over stdin — SPEC §6), and the
//! link commands `link add|remove <kind> <OTHER-ID>` + `links` (SPEC §4.4).
//! `ticket list` (TCK-0009) lives here too: it is ticket-domain query
//! logic over the same [`ResolvedProject`] surface.
//!
//! Every handler exists as a `cmd_*` wrapper resolving the real process
//! environment and a `*_with` core with everything injected (the form tests
//! drive). Markdown follows the frozen output contract from
//! `ticket::render` (TCK-0009, golden-pinned); every ticket-field mutation
//! prints the updated ticket plus `changed: field: old -> new` lines,
//! while content writes and link mutations print their one-line summary
//! ONLY (the TCK-0006 carve-out, extended to links by TCK-0007 — links
//! never touch the ticket row, so there is no updated entity to print).
//! Every mutation also regenerates the ticket's mirror (TCK-0010) through
//! the pre-write guard (TCK-0011/0017): a hand-edited `ticket.md`,
//! `spec.md` or `report.md` whose database side has not moved is IMPORTED first (the `imported: …`
//! line rides stderr / `data.notes`, exit-neutral); anything the guard
//! cannot import is a conflict whose warning rides the output's
//! needs-attention channel (stderr in markdown mode, `data.warnings` in
//! JSON, exit 2), and the committed DB write is never rolled back.

pub mod history;
pub mod order;
pub mod parent;
pub mod patch;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::cli::CliContext;
use crate::envelope::{Advice, Output};
use crate::error::{ErrorKind, TicketError};
use crate::hashes::canonicalize_document;
use crate::mirror;
use crate::model::{Ticket, TicketStatus};
use crate::project::resolution::{resolve, ResolvedProject};
use crate::read_id;
use crate::render;
use crate::server::events;
use crate::status_notes::{self, StatusNote};
use crate::store::{
    self, invalid_link_kind, invalid_status, BoardPosition, ClaimMode, ClaimRequest, ContentTarget,
    DeletedFilter, LinkEntries, LinkEntry, LinkKind, ListedTicket, NewDocuments, NewTicket,
    TicketFilter, TicketOrder, TicketPatch,
};
use crate::templates::{self, Template};

/// The `update` whitelist (merge-patch surface; content fields are owned by
/// the desc/spec commands, TCK-0006; `position` is the board-order surface,
/// TCK-0080; `assignee` the holder, TCK-0137).
const PATCH_FIELDS: [&str; 6] = [
    "title", "status", "theme", "release", "position", "assignee",
];

/// TCK-0137: the patch preconditions — accepted keys that are not fields.
const PATCH_PRECONDITIONS: [&str; 1] = ["expect_revision"];

/// TCK-s19b: the patch key of the status change's reason (`--reason` on the
/// CLI) — not a field either.
const PATCH_REASON: &str = "reason";

/// The status of a ticket created without one (TCK-ma7j, SPEC §6): todo
/// means ready to implement, which a new ticket is not yet.
pub const NEW_STATUS: TicketStatus = TicketStatus::Backlog;

// --- new -----------------------------------------------------------------------

/// Fold regeneration reports into the output's needs-attention channel:
/// one [`mirror::conflict_warning`] per file the pre-write guard could
/// not import, in order, deduplicated (link ops regenerate two endpoints,
/// purge every survivor — the command reports the union). The DB mutation
/// is already committed in every case; these warnings only say the *file*
/// side needs a human (exit 2, resolution in TCK-0018). Shared with the
/// questions module (TCK-0015's questions-only seam).
pub(crate) fn drift_warnings(reports: &[mirror::RegenReport]) -> Vec<String> {
    // Dedup by (ticket id, file name), keeping the LAST record: the same
    // file can conflict twice in one command — the pre-op import pass
    // records it, and the post-op regeneration re-records it (possibly
    // under a renamed directory, which is the path worth reporting).
    let mut ordered: Vec<&mirror::ConflictRecord> = Vec::new();
    for record in reports.iter().flat_map(|report| report.conflicts.iter()) {
        match ordered
            .iter()
            .position(|other| conflict_key(other) == conflict_key(record))
        {
            Some(index) => ordered[index] = record,
            None => ordered.push(record),
        }
    }
    // TCK-0134: report-level lines (the git pause) first, once each.
    let mut lines: Vec<String> = Vec::new();
    for warning in reports.iter().flat_map(|report| report.warnings.iter()) {
        if !lines.contains(warning) {
            lines.push(warning.clone());
        }
    }
    lines.extend(ordered.into_iter().map(mirror::conflict_warning));
    lines
}

/// `<task dir>/<ID>-<slug>/<file>` → `(<ID>, <file>)`: the stable identity
/// of one conflicted mirror file across directory renames.
fn conflict_key(record: &mirror::ConflictRecord) -> (String, &str) {
    crate::sync::resolve::conflict_place(&record.path)
        .unwrap_or_else(|| (String::new(), record.path.as_str()))
}

/// Fold regeneration reports into the output's notes channel (TCK-0017):
/// one `imported: …` line per hand edit the guard imported — exit-neutral
/// (an import is a success), stderr in markdown mode, `data.notes` in JSON
/// mode.
pub(crate) fn import_notes(reports: &[mirror::RegenReport]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    reports
        .iter()
        .flat_map(|report| {
            report
                .imported
                .iter()
                .map(|note| note.markdown_line())
                // TCK-0131: informational replay notes ride the same channel.
                .chain(report.notes.iter().cloned())
        })
        .filter(|line| seen.insert(line.clone()))
        .collect()
}

/// What `task new` and `POST …/tasks` create a ticket from.
#[derive(Debug, Clone, Default)]
pub struct NewTask<'a> {
    pub title: &'a str,
    /// Without one: the template's, else [`NEW_STATUS`].
    pub status: Option<TicketStatus>,
    /// `Some(None)` is given too: no theme, whatever the template says.
    pub theme: Option<Option<&'a str>>,
    /// As `theme`.
    pub release: Option<Option<u32>>,
    pub parent: Option<&'a str>,
    /// TCK-218a: a key that already names a ticket creates nothing and
    /// returns that ticket ([`key_hit`]).
    pub key: Option<&'a str>,
    /// TCK-e97g: the name of the template to start from ([`templates`]). A
    /// field given here wins over it.
    pub template: Option<&'a str>,
}

/// `task new <title> [--status] [--theme] [--release] [--parent] [--key]
/// [--template]` (env wrapper).
pub fn cmd_new(new: &NewTask, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    create_with(&mut resolved, new)
}

/// Create a ticket and print `TCK-0043` alone on stdout line 1 (agents grep
/// it), followed by the full ticket render.
pub fn new_with(
    resolved: &mut ResolvedProject,
    title: &str,
    status: TicketStatus,
    theme: Option<&str>,
    release: Option<u32>,
) -> Result<Output, TicketError> {
    new_with_parent(resolved, title, status, theme, release, None)
}

/// [`new_with`] plus TCK-0116's `--parent`: the parent is pre-checked
/// (exists, live, this project — a new ticket cannot close a cycle), then
/// the ticket and its parent edge commit in ONE transaction (a refused
/// parent creates nothing); the parent-status rule runs as for any
/// child-side change (`data.parent_hint`, advisories).
pub fn new_with_parent(
    resolved: &mut ResolvedProject,
    title: &str,
    status: TicketStatus,
    theme: Option<&str>,
    release: Option<u32>,
    parent: Option<&str>,
) -> Result<Output, TicketError> {
    create_with(
        resolved,
        &NewTask {
            title,
            status: Some(status),
            theme: Some(theme),
            release: Some(release),
            parent,
            ..NewTask::default()
        },
    )
}

/// [`new_with_parent`] plus the key and the template of `new`. The
/// template's documents are in the creating transaction.
pub fn create_with(resolved: &mut ResolvedProject, new: &NewTask) -> Result<Output, TicketError> {
    let NewTask {
        title, parent, key, ..
    } = *new;
    if let Some(key) = key {
        store::validate_key(key)?;
    }
    // TCK-0136: the whole import → write → regenerate batch runs under the
    // cross-process mirror lock (taken before any SQLite write).
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0137: the creation entry records the creator.
    resolved.stamp_actor()?;
    // TCK-218a: a known key answers before the template and the parent are
    // looked at (the create transaction decides again, for a writer outside
    // the lock).
    let known = match key {
        Some(key) => resolved.store.ticket_for_key(key)?,
        None => None,
    };
    let template = match new.template {
        Some(name) if known.is_none() => templates::find(resolved, name)?,
        _ => Template::default(),
    };
    // TCK-0134: the mutation pre-flight (git moved the mirror? new
    // directories pulled?) — `task new` skips the per-ticket import pass.
    let pre = mirror::checkout::preflight(resolved)?;
    if let (Some(id), Some(key)) = (known, key) {
        return key_hit(resolved, &id, key, title, pre);
    }
    // TCK-0128: `--parent` accepts a legacy id (resolved through its alias).
    let parent = match parent {
        Some(parent) => Some(resolved.store.resolve_ticket_id(parent)?),
        None => None,
    };
    let parent = parent.as_deref();
    // The parent's own mirror never names its children (SPEC §5.2), so
    // only the new child's files are written.
    let before = match parent {
        Some(parent_id) => {
            resolved
                .store
                .parent_check_new(&resolved.shortcode, parent_id)?;
            parent::snapshot(resolved, &[Some(parent_id.to_string())])?
        }
        None => Vec::new(),
    };
    let input = NewTicket {
        title: title.to_string(),
        status: new.status.or(template.status).unwrap_or(NEW_STATUS),
        theme: match new.theme {
            Some(theme) => theme.map(str::to_string),
            None => template.theme,
        },
        release: new.release.unwrap_or(template.release).map(i64::from),
    };
    let documents = NewDocuments {
        description: template.description,
        spec: template.spec.unwrap_or_default(),
    };
    // TCK-0102/TCK-0128: a new ticket never adopts an existing directory —
    // a drawn id whose `<ID>-*` directory exists is rejected in-transaction
    // and redrawn (the random id needs no number floor).
    let (ticket, created) = {
        let project: &ResolvedProject = resolved;
        project.store.create_ticket_keyed(
            &project.shortcode,
            input,
            documents,
            &|id| mirror::ensure_no_owned_dir(project, id),
            parent,
            key,
        )?
    };
    if let (false, Some(key)) = (created, key) {
        return key_hit(resolved, &ticket.id, key, title, pre);
    }
    events::emit(resolved, events::Change::task("created", &ticket));
    let mut hints = Vec::new();
    if let Some(parent_id) = parent {
        // The edge committed with the ticket (one transaction).
        events::emit(resolved, events::Change::link(&ticket.id));
        events::emit(resolved, events::Change::link(parent_id));
        hints = parent::child_hints(resolved, &ticket.id, parent::ChildEvent::Created, &before)?;
        parent::offer_reason(&mut hints, &say_why(&ticket));
    }
    let mut report = pre;
    report.merge(&mirror::regenerate_ticket(resolved, &ticket.id)?);
    let links = resolved.store.ticket_link_entries(&ticket.id)?;
    let counts = resolved.store.ticket_counts(&ticket.id)?;
    let mut data = json!({ "id": ticket.id, "ticket": ticket });
    if let Some(key) = key {
        data["key"] = json!(key);
        data["created"] = json!(true);
    }
    // A brand-new ticket cannot have comments — no query needed (the render
    // signature takes them so every caller shares one contract).
    let out = Output::new(
        format!(
            "{}\n\n{}",
            ticket.id,
            render::ticket_show(&ticket, &links, &counts, &[], &[], &[])
        ),
        data,
    )
    .with_warnings(drift_warnings(std::slice::from_ref(&report)))
    .with_notes(import_notes(&[report]))
    .with_advice(status_advice(resolved, None, &ticket, false)?);
    Ok(parent::attach(out, hints))
}

/// `task new --key` on a key that already names ticket `id` (TCK-218a):
/// nothing is created and the call's other values are not applied. The
/// mirror is regenerated (through the guard): the first run may have died
/// between its commit and the mirror write.
fn key_hit(
    resolved: &ResolvedProject,
    id: &str,
    key: &str,
    title: &str,
    mut report: mirror::RegenReport,
) -> Result<Output, TicketError> {
    report.merge(&mirror::regenerate_ticket(resolved, id)?);
    let ticket = require(resolved, id)?;
    let links = resolved.store.ticket_link_entries(id)?;
    let counts = resolved.store.ticket_counts(id)?;
    let comments = resolved.store.ticket_comments_for_show(id)?;
    let assets = resolved.store.list_assets(id, false)?;
    let notes = resolved.store.status_notes(&ticket)?;
    let mut note = format!(
        "nothing created: {id} already has key \"{key}\"; this call's title and options were \
         not applied"
    );
    if ticket.title != title {
        note.push_str(&format!(" (title given: \"{title}\")"));
    }
    if ticket.deleted_at.is_some() {
        note.push_str(&format!(
            " — it is deleted (restore: ticket task {id} restore)"
        ));
    }
    Ok(Output::new(
        format!(
            "{id}\n\n{note}\n\n{}",
            render::ticket_show(&ticket, &links, &counts, &comments, &assets, &notes)
        ),
        json!({ "id": ticket.id, "ticket": ticket, "key": key, "created": false }),
    )
    .with_warnings(drift_warnings(std::slice::from_ref(&report)))
    .with_notes(import_notes(&[report])))
}

/// The advice on the status `new` just entered (`old` is `None` on a
/// creation): `todo_without_spec` (TCK-ma7j), `open_blockers` (TCK-8aa8).
/// Nothing when the status did not change. Unless the change was `reasoned`
/// (TCK-s19b), each message ends with the command that adds a reason.
fn status_advice(
    resolved: &ResolvedProject,
    old: Option<&Ticket>,
    new: &Ticket,
    reasoned: bool,
) -> Result<Vec<Advice>, TicketError> {
    if old.is_some_and(|old| old.status == new.status) {
        return Ok(Vec::new());
    }
    if new.status == TicketStatus::Doing.as_str() {
        return open_blockers(resolved, new, reasoned);
    }
    let mut advice = Vec::new();
    if new.todo_without_spec() {
        let id = &new.id;
        advice.push(todo_without_spec(
            id,
            format!(
                "{id} is in todo without a spec — todo means ready to implement.\n  \
                 Write it now:   ticket task {id} spec set <<'EOF' … EOF\n  \
                 Or park it:     ticket task {id} move backlog{}",
                or_say_why(new, reasoned)
            ),
        ));
    }
    Ok(advice)
}

/// The advice on a ticket that just started (TCK-8aa8): its open blockers,
/// by the one readiness rule (its blocking questions are not part of it).
fn open_blockers(
    resolved: &ResolvedProject,
    ticket: &Ticket,
    reasoned: bool,
) -> Result<Vec<Advice>, TicketError> {
    let id = &ticket.id;
    let reasons = resolved.store.not_ready_for(id)?;
    let blockers = reasons.blockers();
    let Some(first) = blockers.first() else {
        return Ok(Vec::new());
    };
    let count = blockers.len();
    Ok(vec![Advice {
        kind: "open_blockers",
        message: format!(
            "{id} has {count} open blocker{}: {}.\n  \
             Look first:     ticket task {first}{}",
            if count == 1 { "" } else { "s" },
            reasons.blocker_list(),
            or_say_why(ticket, reasoned)
        ),
        data: json!({ "id": id, "blockers": reasons.blocked_json() }),
    }])
}

/// The command that says why `ticket` is in its status (TCK-s19b).
fn say_why(ticket: &Ticket) -> String {
    format!(
        "ticket task {} move {} --reason \"…\"",
        ticket.id, ticket.status
    )
}

/// [`say_why`] as an advice message's last line; nothing when a reason was
/// given.
fn or_say_why(ticket: &Ticket, reasoned: bool) -> String {
    if reasoned {
        String::new()
    } else {
        format!("\n  Or say why:     {}", say_why(ticket))
    }
}

/// `next`'s advice on the ticket it hands out (TCK-ma7j): a todo ticket
/// without a spec stays in the queue, flagged.
pub(crate) fn picked_advice(id: &str, no_spec: bool) -> Vec<Advice> {
    if !no_spec {
        return Vec::new();
    }
    vec![todo_without_spec(
        id,
        format!(
            "{id} has no spec — write it before you implement it.\n  \
             Write it now:   ticket task {id} spec set <<'EOF' … EOF"
        ),
    )]
}

fn todo_without_spec(id: &str, message: String) -> Advice {
    Advice {
        kind: "todo_without_spec",
        message,
        data: json!({ "id": id }),
    }
}

/// `out` with the hint on a ticket that just became `done` without a report
/// (TCK-3ejs): stderr only, so the API and `--json` never carry it.
fn with_report_hint(out: Output, old: &Ticket, new: &Ticket) -> Output {
    let done = TicketStatus::Done.as_str();
    if new.status != done || old.status == done || !new.report.is_empty() {
        return out;
    }
    let id = &new.id;
    out.with_hint(format!(
        "{id} is done without a report: ticket task {id} report template"
    ))
}

/// The parent-status rule after a status-bearing write of `id`: message 1
/// for its own children when IT closed, then the child-side rule for its
/// parent (`before` = the pre-write snapshot). Nothing when the status did
/// not change.
fn status_hints(
    resolved: &ResolvedProject,
    old: &Ticket,
    new: &Ticket,
    before: &parent::Snapshot,
    reasoned: bool,
) -> Result<Vec<parent::ParentHint>, TicketError> {
    let mut hints = Vec::new();
    if old.status == new.status {
        return Ok(hints);
    }
    if let Some(hint) = parent::parent_close_hint(resolved, &new.id, &old.status, &new.status)? {
        hints.push(hint);
    }
    hints.extend(parent::child_hints(
        resolved,
        &new.id,
        parent::ChildEvent::Moved,
        before,
    )?);
    if !reasoned {
        parent::offer_reason(&mut hints, &say_why(new));
    }
    Ok(hints)
}

/// The pre-write snapshot of `id`'s current parent (empty without one).
fn parent_snapshot(resolved: &ResolvedProject, id: &str) -> Result<parent::Snapshot, TicketError> {
    let current = parent::parent_of(resolved, id)?;
    parent::snapshot(resolved, &[current])
}

// --- show ----------------------------------------------------------------------

/// Bare `task <ID>` (env wrapper).
pub fn cmd_show(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    read_id::read(id, ctx, show_with)
}

/// Metadata + description + links + open comment/question counts + the
/// comment sections (TCK-0013). Deleted tickets show normally, under a
/// `DELETED` banner. `--json` carries the full comments array (SPEC §4.2
/// view, `from`/`to` spellings, read-time `drifted`).
pub fn show_with(resolved: &mut ResolvedProject, id: &str) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let ticket = require(resolved, id)?;
    let links = resolved.store.ticket_link_entries(id)?;
    let counts = resolved.store.ticket_counts(id)?;
    let comments = resolved.store.ticket_comments_for_show(id)?;
    let assets = resolved.store.list_assets(id, false)?;
    let notes = resolved.store.status_notes(&ticket)?;
    let banner = if ticket.deleted_at.is_some() {
        format!("{}\n\n", render::deleted_banner(&ticket))
    } else {
        String::new()
    };
    Ok(Output::new(
        format!(
            "{banner}{}",
            render::ticket_show(&ticket, &links, &counts, &comments, &assets, &notes)
        ),
        with_status_notes(
            json!({
                "ticket": ticket,
                "assets": assets,
                "links": links_json(&links),
                // TCK-0116: the parent chip and the children list, resolved
                // (titles + statuses inline — the SPA renders them directly).
                "parent": links.parent.as_ref().map(child_json),
                "children": links.children.iter().map(child_json).collect::<Vec<_>>(),
                "open_comments": counts.open_comments,
                "open_questions": counts.open_questions,
                "open_question_ids": counts.open_question_ids,
                "open_comment_ids": counts.open_comment_ids,
                // TCK-218a: the key it was created with (`task new --key`).
                "key": resolved.store.key_of_ticket(id)?,
                "comments": comments
                    .iter()
                    .map(|comment| crate::comments::comment_json(comment, &ticket))
                    .collect::<Vec<_>>(),
                "deleted": ticket.deleted_at.is_some(),
            }),
            &notes,
        ),
    ))
}

/// A payload with its `status_notes` (TCK-s19b), the key only when there
/// are any.
fn with_status_notes(mut data: Value, notes: &[StatusNote]) -> Value {
    if !notes.is_empty() {
        data["status_notes"] = json!(notes);
    }
    data
}

// --- update / move -------------------------------------------------------------

/// `task <ID> update` (env wrapper): merge JSON patch from stdin.
pub fn cmd_update(id: &str, reason: Option<&str>, ctx: &CliContext) -> Result<Output, TicketError> {
    let patch_input = read_stdin()?;
    let mut resolved = resolve(ctx)?;
    update_reasoned_with(&mut resolved, id, patch_input.as_bytes(), reason)
        .map_err(|err| read_id::suggest(err, &resolved, &position_targets(&patch_input)))
}

/// The ticket a patch's `position` names, read for an error about it.
fn position_targets(patch: &str) -> Vec<String> {
    let patch: Value = serde_json::from_str(patch).unwrap_or_default();
    ["after", "before"]
        .iter()
        .filter_map(|key| patch["position"][key].as_str())
        .map(str::to_string)
        .collect()
}

/// Read stdin fully (the update patch — SPEC §6: bulky payloads travel via
/// stdin so shell quoting never fights the payload).
fn read_stdin() -> Result<String, TicketError> {
    let mut buf = String::new();
    std::io::stdin().read_to_string(&mut buf).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot read the patch from stdin: {err}"),
        )
    })?;
    Ok(buf)
}

/// Apply a merge-patch (`{title,status,theme,release,position,assignee}`;
/// `null` clears the optional fields) in one transaction; prints the
/// updated ticket plus `changed:` lines. TCK-0137: an `expect_revision`
/// key makes it a checked write (a Conflict when the ticket moved since);
/// without one it is last-write-wins (SPEC §10). A status change records
/// the actor; a `reason` key notes why (TCK-s19b).
pub fn update_with(
    resolved: &mut ResolvedProject,
    id: &str,
    stdin: impl Read,
) -> Result<Output, TicketError> {
    update_reasoned_with(resolved, id, stdin, None)
}

/// [`update_with`] plus the CLI's `--reason`, which is the patch's `reason`
/// key spelled as a flag.
fn update_reasoned_with(
    resolved: &mut ResolvedProject,
    id: &str,
    mut stdin: impl Read,
    reason: Option<&str>,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let mut raw = String::new();
    stdin
        .read_to_string(&mut raw)
        .map_err(|err| TicketError::new(ErrorKind::Io, format!("cannot read the patch: {err}")))?;
    let mut patch = parse_patch(&raw)?;
    if let Some(reason) = reason {
        if patch.reason.is_some() {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                "the reason was given twice — use --reason or the patch's \"reason\" key",
            ));
        }
        patch.reason = Some(status_notes::reason(reason)?);
    }
    if patch.reason.is_some() && patch.status.is_none() {
        return Err(store::reason_without_status());
    }
    // TCK-0128: a position target may be a legacy id.
    match &mut patch.position {
        Some(BoardPosition::After(target)) | Some(BoardPosition::Before(target)) => {
            *target = resolved.store.resolve_ticket_id(target)?;
        }
        _ => {}
    }
    // TCK-0136: the whole import → write → regenerate batch runs under the
    // cross-process mirror lock (taken before any SQLite write).
    let _lock = mirror::lock::acquire(resolved)?;
    resolved.stamp_actor()?;
    // TCK-0017 single-op path: import drifted files BEFORE the patch
    // commits (the import decision needs the pre-mutation revision).
    let mut report = mirror::import_pass(resolved, id)?;
    hold_mirror_lock_test_hook();
    let before = parent_snapshot(resolved, id)?;
    let (old, new, rekeyed) = resolved.store.update_ticket_rekeyed(id, &patch)?;
    if old != new {
        events::emit(resolved, events::Change::task("updated", &new));
    }
    report.merge(&mirror::regenerate_ticket(resolved, id)?);
    // TCK-0133: an exhausted rank gap re-keyed neighbours — their
    // `ticket.md` `rank:` lines follow.
    for other in &rekeyed {
        report.merge(&mirror::regenerate_ticket(resolved, other)?);
    }
    let reasoned = patch.reason.is_some();
    let hints = status_hints(resolved, &old, &new, &before, reasoned)?;
    let advice = status_advice(resolved, Some(&old), &new, reasoned)?;
    mutation_output(resolved, &old, &new).map(|out| {
        let out = out
            .with_warnings(drift_warnings(std::slice::from_ref(&report)))
            .with_notes(import_notes(&[report]))
            .with_advice(advice);
        parent::attach(with_report_hint(out, &old, &new), hints)
    })
}

/// `task <ID> move <status>` (env wrapper) = `update {"status": …}`.
pub fn cmd_move(
    id: &str,
    status: &str,
    top: bool,
    bottom: bool,
    reason: Option<&str>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let status = parse_status_arg(status)?;
    let position = if top {
        Some(BoardPosition::Top)
    } else if bottom {
        Some(BoardPosition::Bottom)
    } else {
        None
    };
    let mut resolved = resolve(ctx)?;
    move_reasoned_with(&mut resolved, id, status, position, reason)
}

/// Move with the status already parsed (same output shape as `update`).
pub fn move_with(
    resolved: &mut ResolvedProject,
    id: &str,
    status: TicketStatus,
) -> Result<Output, TicketError> {
    move_positioned_with(resolved, id, status, None)
}

/// [`move_with`] plus an optional board position (TCK-0122: `move <status>
/// --top|--bottom`). With the current status it reorders within the
/// column; a position on a Closed status is refused (no column order).
pub fn move_positioned_with(
    resolved: &mut ResolvedProject,
    id: &str,
    status: TicketStatus,
    position: Option<BoardPosition>,
) -> Result<Output, TicketError> {
    move_reasoned_with(resolved, id, status, position, None)
}

/// [`move_positioned_with`] plus a reason note (TCK-s19b: `move <status>
/// --reason`). With the current status it goes on the current entry.
pub fn move_reasoned_with(
    resolved: &mut ResolvedProject,
    id: &str,
    status: TicketStatus,
    position: Option<BoardPosition>,
    reason: Option<&str>,
) -> Result<Output, TicketError> {
    let reason = reason.map(status_notes::reason).transpose()?;
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let patch = TicketPatch {
        status: Some(status),
        position,
        reason,
        ..TicketPatch::default()
    };
    // TCK-0136: the whole import → write → regenerate batch runs under the
    // cross-process mirror lock (taken before any SQLite write).
    let _lock = mirror::lock::acquire(resolved)?;
    resolved.stamp_actor()?;
    let mut report = mirror::import_pass(resolved, id)?;
    let before = parent_snapshot(resolved, id)?;
    let (old, new, rekeyed) = resolved.store.update_ticket_rekeyed(id, &patch)?;
    if old != new {
        events::emit(resolved, events::Change::task("updated", &new));
    }
    report.merge(&mirror::regenerate_ticket(resolved, id)?);
    // TCK-0133: an exhausted rank gap re-keyed neighbours — their
    // `ticket.md` `rank:` lines follow.
    for other in &rekeyed {
        report.merge(&mirror::regenerate_ticket(resolved, other)?);
    }
    let reasoned = patch.reason.is_some();
    let hints = status_hints(resolved, &old, &new, &before, reasoned)?;
    let advice = status_advice(resolved, Some(&old), &new, reasoned)?;
    mutation_output(resolved, &old, &new).map(|out| {
        let out = out
            .with_warnings(drift_warnings(std::slice::from_ref(&report)))
            .with_notes(import_notes(&[report]))
            .with_advice(advice);
        parent::attach(with_report_hint(out, &old, &new), hints)
    })
}

// --- claim / unclaim (TCK-0137) -------------------------------------------------

/// `task <ID> claim` (env wrapper).
pub fn cmd_claim(
    id: &str,
    reason: Option<&str>,
    ttl: Option<&str>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    claim_with(&mut resolved, id, reason, ttl)
}

/// Claim a ticket for the current actor: assignee + `doing` in one guarded
/// UPDATE (`Store::claim_ticket` — strict: a ticket already held, by
/// anyone, is a Conflict, exit 1; a closed ticket is Invalid). Needs an
/// actor identity (`TICKET_ACTOR` or git `user.name`). Prints the updated
/// ticket plus `changed:` lines, like `move`; `reason` is its note, `ttl`
/// its lease (TCK-6whs).
pub fn claim_with(
    resolved: &mut ResolvedProject,
    id: &str,
    reason: Option<&str>,
    ttl: Option<&str>,
) -> Result<Output, TicketError> {
    let reason = reason.map(status_notes::reason).transpose()?;
    claim_by(resolved, id, reason.as_deref(), ttl, ClaimMode::Unassigned)
}

/// `task <ID> reclaim` (env wrapper).
pub fn cmd_reclaim(id: &str, ttl: Option<&str>, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    reclaim_with(&mut resolved, id, ttl)
}

/// Take over a claim whose lease expired (TCK-6whs), for the current actor.
/// Anything else is a Conflict (exit 1): an unassigned ticket is `claim`'s.
/// The output is `claim`'s.
pub fn reclaim_with(
    resolved: &mut ResolvedProject,
    id: &str,
    ttl: Option<&str>,
) -> Result<Output, TicketError> {
    claim_by(resolved, id, None, ttl, ClaimMode::Expired)
}

/// [`claim_as`] for the current actor and the `--ttl` text.
fn claim_by(
    resolved: &mut ResolvedProject,
    id: &str,
    reason: Option<&str>,
    ttl: Option<&str>,
    mode: ClaimMode,
) -> Result<Output, TicketError> {
    let ttl = crate::lease::asked_ttl(ttl)?;
    let id = resolved.store.resolve_ticket_id(id)?;
    let actor = crate::actor::require(resolved)?;
    let ttl = crate::lease::claim_ttl(resolved, &actor, ttl)?;
    claim_as(
        resolved,
        &id,
        &ClaimRequest {
            reason,
            ttl,
            ..ClaimRequest::new(&actor, mode)
        },
    )
}

/// One claim of a resolved id (`next --claim` retries it).
pub(crate) fn claim_as(
    resolved: &mut ResolvedProject,
    id: &str,
    request: &ClaimRequest<'_>,
) -> Result<Output, TicketError> {
    // TCK-0136: the whole import → write → regenerate batch runs under the
    // cross-process mirror lock (taken before any SQLite write).
    let _lock = mirror::lock::acquire(resolved)?;
    resolved.store.set_actor(Some(request.actor.to_string()));
    let mut report = mirror::import_pass(resolved, id)?;
    let before = parent_snapshot(resolved, id)?;
    let (old, new, rekeyed) = resolved.store.claim(id, request)?;
    events::emit(resolved, events::Change::task("updated", &new));
    report.merge(&mirror::regenerate_ticket(resolved, id)?);
    for other in &rekeyed {
        report.merge(&mirror::regenerate_ticket(resolved, other)?);
    }
    let reasoned = request.reason.is_some();
    let hints = status_hints(resolved, &old, &new, &before, reasoned)?;
    // A claim starts the ticket whatever its status was; `next --claim`
    // has just refused an open blocker.
    let advice = if request.mode == ClaimMode::Ready {
        Vec::new()
    } else {
        open_blockers(resolved, &new, reasoned)?
    };
    let taken_over = old.assignee.as_ref().zip(old.lease.as_ref());
    let taken_over = taken_over.map(|(holder, lease)| {
        format!(
            "{id} taken over from {holder}, whose lease expired at {} — its work may be half done",
            lease.expires_at
        )
    });
    mutation_output(resolved, &old, &new).map(|out| {
        let mut notes = import_notes(std::slice::from_ref(&report));
        notes.extend(taken_over);
        let out = out
            .with_warnings(drift_warnings(std::slice::from_ref(&report)))
            .with_notes(notes)
            .with_advice(advice);
        parent::attach(out, hints)
    })
}

/// `task <ID> heartbeat` (env wrapper).
pub fn cmd_heartbeat(id: &str, ttl: Option<&str>, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    heartbeat_with(&mut resolved, id, ttl)
}

/// Renew the lease of a ticket the current actor holds
/// ([`store::Store::heartbeat`]). Database only: no mirror lock, no import
/// pass, no file (TCK-6whs), like the streams' writes.
pub fn heartbeat_with(
    resolved: &mut ResolvedProject,
    id: &str,
    ttl: Option<&str>,
) -> Result<Output, TicketError> {
    let ttl = crate::lease::asked_ttl(ttl)?;
    let id = resolved.store.resolve_ticket_id(id)?;
    let actor = crate::actor::require(resolved)?;
    let ticket = resolved.store.heartbeat(&id, &actor, ttl)?;
    events::emit(resolved, events::Change::task("updated", &ticket));
    let until = ticket.lease.as_ref().map(|lease| lease.expires_at.as_str());
    Ok(Output::new(
        format!("heartbeat · {id} · lease until {}", until.unwrap_or("-")),
        json!({
            "id": id,
            "assignee": ticket.assignee,
            "claimed_at": ticket.claimed_at,
            "lease": ticket.lease,
        }),
    ))
}

/// `task <ID> unclaim` (env wrapper).
pub fn cmd_unclaim(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    unclaim_with(&mut resolved, id)
}

/// Release the current actor's claim (compare-and-set on the assignee;
/// the status is untouched — `move todo` puts it back). An unassigned
/// ticket is a no-op (exit 0, nothing changes); a ticket someone else
/// holds is a Conflict (exit 1).
pub fn unclaim_with(resolved: &mut ResolvedProject, id: &str) -> Result<Output, TicketError> {
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let actor = crate::actor::require(resolved)?;
    let _lock = mirror::lock::acquire(resolved)?;
    resolved.store.set_actor(Some(actor.clone()));
    let mut report = mirror::import_pass(resolved, id)?;
    let current = require(resolved, id)?;
    let unchanged = |resolved: &mut ResolvedProject, ticket: &Ticket, report| {
        mutation_output(resolved, ticket, ticket).map(|out| {
            out.with_warnings(drift_warnings(std::slice::from_ref(&report)))
                .with_notes(import_notes(&[report]))
        })
    };
    if current.assignee.is_none() {
        return unchanged(resolved, &current, report);
    }
    let (old, new) = match resolved.store.unclaim_ticket(id, &actor) {
        Ok(pair) => pair,
        Err(err) if err.kind == ErrorKind::Conflict => {
            // Released by someone else meanwhile: the end state holds.
            let now = require(resolved, id)?;
            if now.assignee.is_none() {
                return unchanged(resolved, &now, report);
            }
            return Err(err);
        }
        Err(err) => return Err(err),
    };
    events::emit(resolved, events::Change::task("updated", &new));
    report.merge(&mirror::regenerate_ticket(resolved, id)?);
    mutation_output(resolved, &old, &new).map(|out| {
        out.with_warnings(drift_warnings(std::slice::from_ref(&report)))
            .with_notes(import_notes(&[report]))
    })
}

/// Test-only hook (TCK-0136, the `TICKET_TEST_POISON_*` pattern): with
/// `TICKET_TEST_HOLD_MIRROR_LOCK_MS=<n>` set, `update` sleeps `n` ms while
/// holding the mirror lock, right after its import pass — the spawned
/// lock tests park a holder there. `TICKET_TEST_HOLD_MIRROR_LOCK_PARKED=<path>`
/// names a file to create first (TCK-7msp): the holder lines of the lock
/// file appear earlier, while the actor lookup's git child may still be
/// between fork and exec.
fn hold_mirror_lock_test_hook() {
    if let Some(ms) = std::env::var("TICKET_TEST_HOLD_MIRROR_LOCK_MS")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
    {
        if let Some(parked) = std::env::var_os("TICKET_TEST_HOLD_MIRROR_LOCK_PARKED") {
            let _ = std::fs::write(parked, "");
        }
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

// --- edit ----------------------------------------------------------------------

/// `task <ID> edit` (env wrapper).
pub fn cmd_edit(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let editor = std::env::var("EDITOR")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let mut resolved = resolve(ctx)?;
    edit_with(&mut resolved, id, crate::tty::stdin_is_tty(), editor)
}

/// TTY-gated `$EDITOR` on a temp file seeded with the current description.
/// Non-TTY → exit 2 ("needs attention", SPEC §8) with a hint at `desc set`.
pub fn edit_with(
    resolved: &mut ResolvedProject,
    id: &str,
    stdin_tty: bool,
    editor: Option<String>,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    if !stdin_tty {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "edit needs an interactive terminal for $EDITOR — non-interactive callers: \
                 `ticket task {id} desc set` reads the new description from stdin"
            ),
        )
        .needs_attention());
    }
    let editor = editor.ok_or_else(|| {
        TicketError::new(
            ErrorKind::Invalid,
            format!(
                "EDITOR is not set — set $EDITOR, or use `ticket task {id} desc set` \
                 (description from stdin)"
            ),
        )
    })?;
    // TCK-0136: the mirror lock covers the import and, separately, the
    // write + regeneration — it is RELEASED while `$EDITOR` runs (an
    // interactive session must not block other processes for minutes).
    let mut lock = mirror::lock::acquire(resolved)?;
    // TCK-0017 single-op path: import drifted files BEFORE seeding the
    // editor buffer (the human edits the imported description, not the
    // stale one) — and the unchanged branch below still reports it.
    let mut report = mirror::import_pass(resolved, id)?;
    let old = require(resolved, id)?;

    let path = edit_temp_path(id);
    if let Err(err) = std::fs::write(&path, &old.description) {
        return Err(TicketError::new(
            ErrorKind::Io,
            format!("cannot write the edit buffer {}: {err}", path.display()),
        ));
    }
    let result = lock.released(resolved, || {
        run_editor(&editor, &path).and_then(|()| {
            std::fs::read_to_string(&path).map_err(|err| {
                TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read the edit buffer {}: {err}", path.display()),
                )
            })
        })
    });
    let _ = std::fs::remove_file(&path);
    let new_description = result??;

    if new_description == old.description {
        let out = mutation_output(resolved, &old, &old)?;
        return Ok(Output::new(
            format!("{}\n\ndescription unchanged", out.markdown),
            out.data,
        )
        .with_warnings(drift_warnings(std::slice::from_ref(&report)))
        .with_notes(import_notes(std::slice::from_ref(&report))));
    }
    // Other processes may have written while the editor ran: absorb any
    // hand edit that landed meanwhile before this write commits (the
    // edit itself is last-write-wins, like `desc set`).
    let again = mirror::import_pass(resolved, id)?;
    report.imported.extend(again.imported);
    // The edit rides the same store path as `desc set` (TCK-0006), so the
    // description's comments re-anchor inside its transaction too (TCK-0014)
    // — the full-render output below then shows their fresh anchors.
    let write = resolved
        .store
        .set_ticket_description(id, &new_description)?;
    if write.old != write.new {
        events::emit(resolved, events::Change::task("updated", &write.new));
    }
    let post = mirror::regenerate_ticket(resolved, id)?;
    // The post-op pass owns the final report; only the pre-pass's imports
    // (and the editor's own notes) ride along.
    report.conflicts = post.conflicts;
    report.written = post.written;
    mutation_output(resolved, &write.old, &write.new).map(|out| {
        out.with_warnings(drift_warnings(std::slice::from_ref(&report)))
            .with_notes(import_notes(&[report]))
    })
}

/// Invoke `$EDITOR` (which may carry arguments, e.g. `code -w`) on `file`
/// via `sh -c "$EDITOR \"$@\""`; non-zero exit → the description is
/// unchanged and the error says so. Unit-tested with a fake `$EDITOR`
/// script (journal: TTY path verified at the function level).
pub fn run_editor(editor: &str, file: &Path) -> Result<(), TicketError> {
    let status = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("{editor} \"$@\""))
        .arg("ticket-edit")
        .arg(file)
        .status()
        .map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot launch $EDITOR ({editor:?}): {err}"),
            )
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(TicketError::new(
            ErrorKind::Io,
            format!("$EDITOR ({editor}) exited with {status} — description unchanged"),
        ))
    }
}

/// A unique-enough temp buffer path for one edit session.
fn edit_temp_path(id: &str) -> PathBuf {
    let safe_id: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    std::env::temp_dir().join(format!("ticket-{safe_id}-{nanos}.md"))
}

// --- content: desc / spec (TCK-0006) --------------------------------------------

/// Which content operation `desc`/`spec` runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentOp {
    Get,
    Set,
    Append,
    Patch,
}

impl ContentOp {
    /// The command spelling (`get` | `set` | `append` | `patch`).
    pub fn as_str(self) -> &'static str {
        match self {
            ContentOp::Get => "get",
            ContentOp::Set => "set",
            ContentOp::Append => "append",
            ContentOp::Patch => "patch",
        }
    }
}

/// `task <ID> desc|spec|report [get|set|append|patch] [--allow-empty]` (env
/// wrapper). Stdin is read for the writes only — `get` never touches it.
pub fn cmd_content(
    id: &str,
    target: ContentTarget,
    op: ContentOp,
    allow_empty: bool,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    if op == ContentOp::Get {
        return read_id::read(id, ctx, |resolved, id| {
            content_with(resolved, id, target, op, std::io::empty(), allow_empty)
        });
    }
    let raw = read_stdin_bytes()?;
    let mut resolved = resolve(ctx)?;
    content_with(&mut resolved, id, target, op, raw.as_slice(), allow_empty)
}

/// `task <ID> report template` (TCK-z7vr; read-only env wrapper).
pub fn cmd_report_template(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    read_id::read(id, ctx, |resolved, id| report_template_with(resolved, id))
}

/// The `report template` core (TCK-z7vr), the twin of
/// [`crate::questions::template_with`]: the canonical id, then the
/// ready-to-paste `report set` heredoc raw. No lock, no import pass, no
/// write. `--json` carries `{ticket, template}`, the template being the
/// heredoc body.
pub fn report_template_with(resolved: &ResolvedProject, id: &str) -> Result<Output, TicketError> {
    let id = resolved.store.resolve_ticket_id(id)?;
    let ticket = require(resolved, &id)?;
    Ok(Output::raw(
        render::report_template(&ticket.id),
        json!({
            "ticket": ticket.id,
            "template": render::REPORT_TEMPLATE_BODY,
        }),
    ))
}

/// The shared content core (TCK-0006 spec: one path, desc/spec differ only
/// in target). Get prints the stored canonical bytes verbatim (a raw
/// channel — no banner, works on deleted tickets); set/append/patch read
/// `input` to EOF, canonicalize, and write through
/// [`Store::rewrite_ticket_content`]
/// (hashes + revision + monotonic `modified_at` recompute there, and —
/// TCK-0014 — the target document's comments re-anchor inside the same
/// transaction), then hit the mirror seam and print the one-line summary,
/// extended with the re-anchor counts when the target has comments.
pub fn content_with(
    resolved: &mut ResolvedProject,
    id: &str,
    target: ContentTarget,
    op: ContentOp,
    input: impl Read,
    allow_empty: bool,
) -> Result<Output, TicketError> {
    content_expecting_with(resolved, id, target, op, input, allow_empty, None)
}

/// [`content_with`] plus TCK-0137's stale-write check (the API's content
/// PUT; the CLI `desc|spec set` has no flag for it): with
/// `expect_revision`, a write onto a ticket whose revision moved is a
/// Conflict and nothing is written. `Get` ignores it; its JSON carries the
/// current `revision` (additive) so a writer can send it back.
pub fn content_expecting_with(
    resolved: &mut ResolvedProject,
    id: &str,
    target: ContentTarget,
    op: ContentOp,
    mut input: impl Read,
    allow_empty: bool,
    expect_revision: Option<&str>,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    match op {
        ContentOp::Get => {
            let ticket = require(resolved, id)?;
            let content = target.document(&ticket).to_string();
            let hash = target.hash(&ticket).to_string();
            Ok(Output::raw(
                content.clone(),
                json!({
                    "target": target.as_str(),
                    "hash": hash,
                    "content": content,
                    "revision": ticket.revision,
                }),
            ))
        }
        ContentOp::Set | ContentOp::Append | ContentOp::Patch => {
            let mut raw = Vec::new();
            input.read_to_end(&mut raw).map_err(|err| {
                TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read the document from stdin: {err}"),
                )
            })?;
            let text = String::from_utf8(raw)
                .map_err(|err| utf8_input_error(target, op, &err.utf8_error()))?;
            let addition = canonicalize_document(&text);
            let patch = if op == ContentOp::Patch {
                // Refuses empty input itself (there is no edit in it).
                Some(patch::parse(&addition)?)
            } else {
                // The empty-input guard: input that canonicalizes to ""
                // (empty or whitespace-only) is almost certainly a piping
                // mistake — the same stance `update` takes for an empty
                // patch.
                if addition.is_empty() && !allow_empty {
                    return Err(empty_input_error(id, target, op));
                }
                None
            };
            // TCK-0017 single-op path: import drifted files BEFORE the
            // content write commits (the import decision needs the
            // pre-mutation revision — and an append joins onto the
            // imported document, not the stale one).
            // TCK-0136: the cross-process mirror lock, held for the whole batch.
            let _lock = mirror::lock::acquire(resolved)?;
            let pre_report = mirror::import_pass(resolved, id)?;
            let write = if let Some(patch) = patch {
                resolved
                    .store
                    .rewrite_ticket_content(id, target, expect_revision, |doc| {
                        let next = patch.apply(doc, target)?;
                        if canonicalize_document(&next).is_empty() && !allow_empty {
                            return Err(emptied_error(id, target));
                        }
                        Ok(next)
                    })?
            } else if op == ContentOp::Set {
                resolved.store.set_ticket_content_expecting(
                    id,
                    target,
                    &addition,
                    expect_revision,
                )?
            } else {
                let current = require(resolved, id)?;
                let existing = canonicalize_document(target.document(&current));
                // Exactly one blank line between blocks: the canonical
                // existing doc already ends in one `\n`, so a single added
                // `\n` separates; the store re-canonicalizes the join
                // (appending an empty block folds back to a no-op). Append
                // on an empty document is a plain set.
                let joined = if existing.is_empty() {
                    addition
                } else {
                    format!("{existing}\n{addition}")
                };
                resolved
                    .store
                    .set_ticket_content_expecting(id, target, &joined, expect_revision)?
            };
            let (old, new, reanchor) = (write.old, write.new, write.reanchor);
            if old != new {
                events::emit(resolved, events::Change::task("updated", &new));
            }
            let mut report = mirror::regenerate_ticket(resolved, id)?;
            report.imported.extend(pre_report.imported);
            // (TCK-0014 moved re-anchoring INTO the store transaction above —
            // the old post-commit seam call is gone; the report rides the
            // write result.)
            let summary = render::content_summary(target, &old, &new, &reanchor);
            let mut data = json!({
                "target": target.as_str(),
                "op": op.as_str(),
                "old_lines": render::canonical_line_count(target.document(&old)),
                "new_lines": render::canonical_line_count(target.document(&new)),
                "old_hash": target.hash(&old),
                "new_hash": target.hash(&new),
                "old_revision": old.revision,
                "new_revision": new.revision,
            });
            // The re-anchor counts ride the envelope only when the run
            // examined comments (zero-comment writes keep the exact
            // TCK-0006 JSON shape, like the markdown line).
            if reanchor.considered > 0 {
                data["reanchor"] = json!({
                    "considered": reanchor.considered,
                    "reanchored": reanchor.reanchored(),
                    "fuzzy": reanchor.fuzzy,
                    "drifted": reanchor.drifted,
                });
            }
            let mut out = Output::new(summary, data)
                .with_warnings(drift_warnings(std::slice::from_ref(&report)))
                .with_notes(import_notes(&[report]));
            // TCK-5kha: a document that talks about a mockup on a ticket
            // with nothing attached gets one stderr nudge (never the exit
            // code, never the JSON). The asset query runs only on a word hit.
            let doc = target.document(&new);
            if artifact_word(doc).is_some() {
                let live_assets = resolved.store.list_assets(id, false)?.len();
                if let Some(hint) = content_artifact_hint(&new.id, target, doc, live_assets) {
                    out = out.with_hint(hint);
                }
            }
            Ok(out)
        }
    }
}

/// The words that make a content write ask about an attached artifact
/// (TCK-5kha). "schema" is left out on purpose: here it mostly means the
/// storage schema.
const ARTIFACT_WORDS: [&str; 4] = ["mockup", "wireframe", "diagram", "screenshot"];

/// The first artifact word in `doc` (`\b(mockups?|wireframes?|diagrams?|
/// screenshots?)\b`, case-insensitive), as its singular base word.
fn artifact_word(doc: &str) -> Option<&'static str> {
    // ASCII folding keeps byte offsets (the words are ASCII).
    let lower = doc.to_ascii_lowercase();
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let mut best: Option<(usize, &'static str)> = None;
    for word in ARTIFACT_WORDS {
        let hit = lower.match_indices(word).find(|(at, _)| {
            let before_ok = lower[..*at]
                .chars()
                .next_back()
                .is_none_or(|ch| !is_word(ch));
            let mut rest = lower[at + word.len()..].chars();
            let after = match rest.next() {
                Some('s') => rest.next(),
                other => other,
            };
            before_ok && after.is_none_or(|ch| !is_word(ch))
        });
        if let Some((at, _)) = hit {
            if best.is_none_or(|(best_at, _)| at < best_at) {
                best = Some((at, word));
            }
        }
    }
    best.map(|(_, word)| word)
}

/// The content-write artifact hint (TCK-5kha): `Some` when `doc` names a
/// mockup/wireframe/diagram/screenshot, the ticket has no live assets, and
/// the document neither references an asset (`assets/`) nor carries a
/// mermaid fence (an inline diagram already is the artifact).
pub fn content_artifact_hint(
    id: &str,
    target: ContentTarget,
    doc: &str,
    live_assets: usize,
) -> Option<String> {
    if live_assets > 0 || doc.contains("assets/") {
        return None;
    }
    let mermaid = doc.lines().any(|line| {
        let line = line.trim_start();
        line.strip_prefix("```")
            .or_else(|| line.strip_prefix("~~~"))
            .is_some_and(|info| {
                info.trim_start_matches(['`', '~'])
                    .trim()
                    .starts_with("mermaid")
            })
    });
    if mermaid {
        return None;
    }
    let word = artifact_word(doc)?;
    let document = target.doc_name();
    Some(format!(
        "the {document} mentions a {word} but {id} has no assets — attach the agreed artifact: ticket task {id} asset add <file> --caption \"<what was agreed, when>\""
    ))
}

/// Raw stdin bytes for a content write (read to EOF; markdown may
/// be any valid UTF-8, validated after reading).
fn read_stdin_bytes() -> Result<Vec<u8>, TicketError> {
    let mut buf = Vec::new();
    std::io::stdin().read_to_end(&mut buf).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot read the document from stdin: {err}"),
        )
    })?;
    Ok(buf)
}

/// Empty stdin (or input that canonicalizes to empty) without
/// `--allow-empty`: Invalid, with the hint (TCK-0006 spec).
fn empty_input_error(id: &str, target: ContentTarget, op: ContentOp) -> TicketError {
    let deliberate = if op == ContentOp::Set {
        "store the empty document deliberately"
    } else {
        "append nothing (a no-op)"
    };
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "empty input on stdin for {} {} — pipe the markdown over stdin \
             (e.g. `ticket task {id} {} {} < doc.md`), or pass --allow-empty to {}",
            target.as_str(),
            op.as_str(),
            target.as_str(),
            op.as_str(),
            deliberate,
        ),
    )
}

/// A patch that deletes the whole document without `--allow-empty`:
/// Invalid, the empty-document guard of `set` (TCK-0acv).
fn emptied_error(id: &str, target: ContentTarget) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "the patch leaves the {} of {id} empty — pass --allow-empty to clear it deliberately",
            target.doc_name(),
        ),
    )
}

/// Non-UTF-8 stdin: Invalid, naming the encoding and the first invalid byte
/// offset (TCK-0006 spec — markdown bodies are text; binary input is a user
/// mistake).
fn utf8_input_error(
    target: ContentTarget,
    op: ContentOp,
    err: &std::str::Utf8Error,
) -> TicketError {
    let offset = err.valid_up_to();
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "{} {} input is not valid UTF-8 (first invalid byte at offset {offset}) — \
             markdown bodies are text; check what you piped",
            target.as_str(),
            op.as_str(),
        ),
    )
    .with_details(json!({
        "target": target.as_str(),
        "op": op.as_str(),
        "utf8_error_offset": offset,
    }))
}

// --- delete / restore ----------------------------------------------------------

/// `task <ID> delete [--purge] [--yes-purge]` (env wrapper).
pub fn cmd_delete(
    id: &str,
    purge: bool,
    yes_purge: bool,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let stdin_tty = crate::tty::stdin_is_tty();
    let mut resolved = resolve(ctx)?;
    delete_with(
        &mut resolved,
        id,
        purge,
        yes_purge,
        stdin_tty,
        &mut read_line_stdin,
    )
}

/// Soft delete prints the tombstone summary (id, title, dates); `--purge`
/// requires typed confirmation `purge <ID>` exactly (`--yes-purge` skips it
/// for scripts; non-TTY without it never prompts — SPEC §8 prompt policy).
pub fn delete_with(
    resolved: &mut ResolvedProject,
    id: &str,
    purge: bool,
    yes_purge: bool,
    stdin_tty: bool,
    read_line: &mut dyn FnMut() -> std::io::Result<String>,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    if purge {
        // TCK-0103: purge removes every `<ID>-*` directory — with two
        // directories carrying the id that would destroy another ticket.
        mirror::ensure_unique_dir(resolved, id)?;
        if !yes_purge {
            if !stdin_tty {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "--purge requires typed confirmation on a terminal — pass \
                         --yes-purge to skip it in scripts (`purge {id}` is what a TTY \
                         would ask for)"
                    ),
                ));
            }
            eprint!(
                "purging is permanent (comments, questions and links go with it)\n\
                 type `purge {id}` to confirm: "
            );
            let _ = std::io::stderr().flush();
            let line = read_line().map_err(|err| {
                TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read the confirmation from stdin: {err}"),
                )
            })?;
            if !purge_confirmation_matches(&line, id) {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "confirmation did not match — type exactly `purge {id}`; purge aborted"
                    ),
                ));
            }
        }
        // TCK-0136: lock AFTER the confirmation prompt — never hold the
        // mirror lock across a human prompt.
        let _lock = mirror::lock::acquire(resolved)?;
        let before = parent::snapshot(
            resolved,
            std::slice::from_ref(&resolved.store.ticket_links(id)?.parent),
        )?;
        let Purged { report, regen } = purge_core(resolved, id)?;
        // TCK-0132: the purge propagates to other clones through the
        // union-merged `_purged.log` (never surfacing there as `missing`).
        mirror::purged::append(resolved, mirror::purged::PurgeKind::Purge, id)?;
        let hints = parent::child_hints(resolved, id, parent::ChildEvent::Deleted, &before)?;
        let out = Output::new(
            format!(
                "purged {} (removed {} comments, {} questions, {} suggestions, {} links)",
                report.id, report.comments, report.questions, report.suggestions, report.links
            ),
            json!({
                "purged": report.id,
                "removed": {
                    "comments": report.comments,
                    "questions": report.questions,
                    "suggestions": report.suggestions,
                    "links": report.links,
                },
            }),
        )
        .with_warnings(drift_warnings(std::slice::from_ref(&regen)))
        .with_notes(import_notes(&[regen]));
        return Ok(parent::attach(out, hints));
    }

    // TCK-0136: the cross-process mirror lock, held for the whole batch.
    let _lock = mirror::lock::acquire(resolved)?;
    let before = require(resolved, id)?;
    let pre = mirror::import_pass(resolved, id)?;
    let family_before = parent_snapshot(resolved, id)?;
    let ticket = resolved.store.soft_delete_ticket(id)?;
    events::emit(resolved, events::Change::task("deleted", &ticket));
    let mut report = mirror::regenerate_ticket(resolved, id)?;
    report.imported.extend(pre.imported);
    let changed = render::changed_entries(&before, &ticket);
    debug_assert!(
        !changed.is_empty(),
        "a soft delete always changes deleted_at"
    );
    let hints = parent::child_hints(resolved, id, parent::ChildEvent::Deleted, &family_before)?;
    let out = Output::new(
        format!(
            "{}\n\n{}",
            render::tombstone(&ticket),
            render::changed_markdown(&changed)
        ),
        json!({ "ticket": ticket, "changed": changed }),
    )
    .with_warnings(drift_warnings(std::slice::from_ref(&report)))
    .with_notes(import_notes(&[report]));
    Ok(parent::attach(out, hints))
}

/// What [`purge_core`] removed and regenerated.
pub(crate) struct Purged {
    pub report: crate::store::PurgeReport,
    pub regen: mirror::RegenReport,
}

/// The shared purge core (TCK-0132: `task <ID> delete --purge` and the
/// sync pass that propagates another clone's purge): the store cascade,
/// the directory removal, and every survivor's regeneration. The caller
/// holds the mirror lock.
pub(crate) fn purge_core(resolved: &ResolvedProject, id: &str) -> Result<Purged, TicketError> {
    // Capture the linked endpoints BEFORE the store cascade deletes the
    // edges: those survivors' frontmatter still names the purged id, and
    // the purge must leave no mirror reference to a nonexistent ticket
    // (the link ops regenerate both endpoints; purge owes the same).
    let linked = resolved.store.ticket_links(id)?;
    // Import the survivors' drifted files FIRST (the link-op rule):
    // their hand edits are judged against the pre-purge world.
    let mut pre = mirror::RegenReport::default();
    for survivor in linked
        .blocks
        .iter()
        .chain(&linked.blocked_by)
        .chain(&linked.related)
        .chain(linked.parent.iter())
        .chain(&linked.children)
    {
        pre.merge(&mirror::import_pass(resolved, survivor)?);
    }
    let report = resolved.store.purge_ticket(id)?;
    events::emit(resolved, events::Change::task_purged(id));
    mirror::purge_ticket(resolved, id)?;
    let mut survivors: Vec<String> = linked
        .blocks
        .iter()
        .chain(&linked.blocked_by)
        .chain(&linked.related)
        // TCK-0116: the children's `parent:` frontmatter names the
        // purged id; the parent's derived children view changed.
        .chain(linked.parent.iter())
        .chain(&linked.children)
        .cloned()
        .collect();
    survivors.sort();
    survivors.dedup();
    let mut regen = mirror::RegenReport::default();
    for survivor in &survivors {
        if resolved.store.get_ticket(survivor)?.is_some() {
            regen.merge(&mirror::regenerate_ticket(resolved, survivor)?);
        }
    }
    regen.imported.splice(0..0, pre.imported);
    regen.notes.splice(0..0, pre.notes);
    // The purge's cascade removed the survivors' link edges — their
    // derived views changed, so they get link events too.
    for survivor in &survivors {
        events::emit(resolved, events::Change::link(survivor));
    }
    Ok(Purged { report, regen })
}

/// Confirmation must equal `purge <ID>` exactly (a trailing newline/CR from
/// the readline is tolerated; nothing else is).
pub fn purge_confirmation_matches(input: &str, id: &str) -> bool {
    input.trim_end_matches(['\r', '\n']) == format!("purge {id}")
}

/// One line from real stdin (the purge confirmation path).
fn read_line_stdin() -> std::io::Result<String> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line)
}

/// `task <ID> restore` (env wrapper).
pub fn cmd_restore(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    restore_with(&mut resolved, id)
}

/// Clear the tombstone; errors when the ticket is not deleted (idempotent
/// error semantics). Restore returns the ticket to its exact prior state —
/// delete/restore never touch other columns.
pub fn restore_with(resolved: &mut ResolvedProject, id: &str) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    // TCK-0136: the cross-process mirror lock, held for the whole batch.
    let _lock = mirror::lock::acquire(resolved)?;
    let before = require(resolved, id)?;
    let pre = mirror::import_pass(resolved, id)?;
    let family_before = parent_snapshot(resolved, id)?;
    let ticket = resolved.store.restore_ticket(id)?;
    events::emit(resolved, events::Change::task("restored", &ticket));
    let mut report = mirror::regenerate_ticket(resolved, id)?;
    report.imported.extend(pre.imported);
    let hints = parent::child_hints(resolved, id, parent::ChildEvent::Restored, &family_before)?;
    mutation_output(resolved, &before, &ticket).map(|out| {
        let out = out
            .with_warnings(drift_warnings(std::slice::from_ref(&report)))
            .with_notes(import_notes(&[report]));
        parent::attach(out, hints)
    })
}

// --- links (TCK-0007) ------------------------------------------------------------

/// Which link operation `link …` runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkAction {
    Add,
    Remove,
}

impl LinkAction {
    /// The command spelling (`add` | `remove`).
    pub fn as_str(self) -> &'static str {
        match self {
            LinkAction::Add => "add",
            LinkAction::Remove => "remove",
        }
    }

    /// The markdown summary verb (`link added: …`).
    pub fn verb(self) -> &'static str {
        match self {
            LinkAction::Add => "added",
            LinkAction::Remove => "removed",
        }
    }
}

/// `task <ID> link add|remove <kind> <OTHER-ID>` (env wrapper).
pub fn cmd_link(
    id: &str,
    action: LinkAction,
    kind: &str,
    other: &str,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let kind = LinkKind::parse(kind).ok_or_else(|| invalid_link_kind(kind))?;
    let mut resolved = resolve(ctx)?;
    link_with(&mut resolved, id, action, kind, other)
}

/// The shared link mutation core. One deterministic summary line naming the
/// **stored** edge (`link added: TCK-0001 blocks TCK-0002` — so the two
/// sugar spellings of one edge print identical output), plus the spec-exact
/// cycle warning when the add closed a `blocks` cycle:
/// `⚠ blocks cycle detected: TCK-0001 → TCK-0004 → TCK-0001`. JSON wraps
/// `{action, from, kind, to, cycle?, warning?}` — `from`/`to`/`kind` are
/// the stored edge (`kind` is never `blocked-by`: that spelling is derived
/// sugar), and `cycle`/`warning` appear only when a cycle was detected
/// (`warning` is the markdown warning line verbatim, TCK-0028's banner
/// contract). Link ops never touch the ticket row (TCK-0005 invariance),
/// so there is no updated ticket to print — the summary line is the whole
/// output.
pub fn link_with(
    resolved: &mut ResolvedProject,
    id: &str,
    action: LinkAction,
    kind: LinkKind,
    other: &str,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let other = &resolved.store.resolve_ticket_id(other)?;
    let other: &str = other;
    require(resolved, id)?;
    // TCK-0136: the cross-process mirror lock, held for the whole batch.
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0017 single-op path: import BOTH endpoints' drifted files first
    // (the import decision needs the pre-mutation revision — and a link
    // edge changes both endpoints' future mirror frontmatter anyway).
    let mut regen = mirror::import_pass(resolved, id)?;
    regen.merge(&mirror::import_pass(resolved, other)?);
    // TCK-0116: a parent edge change is a child-side change for both the
    // old parent (a replace or remove) and the new one.
    let family_before = if kind == LinkKind::Parent {
        let current = parent::parent_of(resolved, id)?;
        parent::snapshot(resolved, &[current, Some(other.to_string())])?
    } else {
        Vec::new()
    };
    let change = match action {
        LinkAction::Add => resolved.store.link_add(id, kind, other)?,
        LinkAction::Remove => resolved.store.link_remove(id, kind, other)?,
    };
    // Both endpoints' derived views changed (the stored edge is one row,
    // `blocked_by` is derived on read) — one link event per endpoint.
    events::emit(resolved, events::Change::link(&change.from));
    if change.to != change.from {
        events::emit(resolved, events::Change::link(&change.to));
    }
    // A replaced parent lost a child: its derived view changed too.
    if let Some(old) = &change.replaced {
        events::emit(resolved, events::Change::link(old));
    }
    let hints = if kind == LinkKind::Parent {
        parent::child_hints(resolved, id, parent::ChildEvent::Link, &family_before)?
    } else {
        Vec::new()
    };
    // Regenerate the seam for each side and fold BOTH reports: a conflict
    // on either endpoint's file warns and exits 2 (the DB edge itself
    // stays committed).
    let pre_imports = std::mem::take(&mut regen.imported);
    regen = mirror::RegenReport::default();
    regen.merge(&mirror::regenerate_ticket(resolved, &change.from)?);
    regen.merge(&mirror::regenerate_ticket(resolved, &change.to)?);
    regen.imported = pre_imports;

    let mut markdown = format!(
        "link {}: {} {} {}",
        action.verb(),
        change.from,
        change.kind.as_str(),
        change.to
    );
    let mut data = json!({
        "action": action.as_str(),
        "from": change.from,
        "kind": change.kind.as_str(),
        "to": change.to,
    });
    if let Some(old) = &change.replaced {
        markdown.push_str(&format!("\nreplaced parent {old}"));
        data["replaced"] = json!(old);
    }
    if let Some(cycle) = &change.cycle {
        let warning = format!("⚠ blocks cycle detected: {}", cycle.join(" → "));
        markdown.push('\n');
        markdown.push_str(&warning);
        data["cycle"] = json!(cycle);
        // The warning line verbatim (TCK-0028's API contract addition): the
        // SPA renders this byte-for-byte in its amber banner instead of
        // re-deriving the CLI formatting — one source for the exact text.
        data["warning"] = json!(warning);
    }
    let out = Output::new(markdown, data)
        .with_warnings(drift_warnings(std::slice::from_ref(&regen)))
        .with_notes(import_notes(&[regen]));
    Ok(parent::attach(out, hints))
}

/// `task <ID> links` (env wrapper).
pub fn cmd_links(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    read_id::read(id, ctx, links_with)
}

/// The `links` view: the spec-exact markdown (`# TCK-0010 · links` plus the
/// three aligned `blocks:`/`blocked-by:`/`related:` lines, titles inline),
/// or three arrays of `{id, title}` under `--json` (full titles — JSON is
/// the machine channel; truncation is a markdown-display concern only).
pub fn links_with(resolved: &mut ResolvedProject, id: &str) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let ticket = require(resolved, id)?;
    let entries = resolved.store.ticket_link_entries(id)?;
    let list = |items: &[LinkEntry]| {
        json!(items
            .iter()
            .map(|entry| json!({ "id": entry.id, "title": entry.title }))
            .collect::<Vec<_>>())
    };
    let (done, total) = entries.children_done();
    Ok(Output::new(
        render::links_view(&ticket.id, &entries),
        json!({
            "id": ticket.id,
            "blocks": list(&entries.blocks),
            "blocked_by": list(&entries.blocked_by),
            "related": list(&entries.related),
            "parent": entries.parent.as_ref().map(child_json),
            "children": entries.children.iter().map(child_json).collect::<Vec<_>>(),
            "children_done": done,
            "children_total": total,
        }),
    ))
}

/// The transitive blocked-by chain (TCK-0028's `GET /api/tasks/{id}/chain`,
/// no CLI command): the store's first-found DFS path over `blocked-by`
/// edges. JSON `{id, chain}` where `chain` is the blocker ids from the
/// direct blocker to the terminal root (empty when unblocked); the
/// markdown line mirrors the SPA's rendering (`blocked by A ← B ← C`,
/// "not blocked" when empty) so `--json` consumers and humans read the
/// same shape.
pub fn chain_with(resolved: &mut ResolvedProject, id: &str) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let ticket = require(resolved, id)?;
    let chain = resolved.store.ticket_blocked_chain(id)?;
    let markdown = if chain.is_empty() {
        format!("{} is not blocked by anything", ticket.id)
    } else {
        format!("blocked by {}", chain.join(" ← "))
    };
    Ok(Output::new(
        markdown,
        json!({ "id": ticket.id, "chain": chain }),
    ))
}

// --- list (TCK-0009) ------------------------------------------------------------

/// The `ticket list` flag surface (parsed values, before status-word
/// resolution). Defaults live in [`list_with`], not clap, so the command
/// core (and its tests) see one uniform shape.
#[derive(Debug, Clone, Default)]
pub struct ListQuery {
    /// `--status` words (repeatable): a status name or a group word
    /// `open`/`closed`; repeated uses intersect (AND).
    pub statuses: Vec<String>,
    /// `--theme` slugs (repeatable, OR within the flag, AND with the rest).
    pub themes: Vec<String>,
    /// `--release N` (exact match).
    pub release: Option<u32>,
    /// `--open` (explicit open group — the default scope).
    pub open: bool,
    /// `--closed` (explicit closed group).
    pub closed: bool,
    /// `--all`: disable BOTH defaults (the open-status scope and the
    /// tombstone exclusion). Composes with explicit filters.
    pub all: bool,
    /// `--limit N` (default 50, 0 = unlimited).
    pub limit: Option<usize>,
    /// TCK-0092, API-only (no CLI flag; the CLI's `--sort num` is plain
    /// `num` ASC in every scope):
    /// when the resolved status set is Closed-only, order most recently
    /// closed first (the board's closed-column order) so the limit window
    /// keeps the newest closes instead of the oldest. Open or mixed scopes
    /// keep `num` order.
    pub recent_closed_first: bool,
    /// TCK-0122: board order — `ticket list`'s default (`--sort board`):
    /// open lanes doing → todo → backlog → idea, each by rank, then
    /// done/canceled most recently closed first. Takes precedence over
    /// `recent_closed_first`. The API leaves it off (`num` order; the SPA
    /// orders client-side).
    pub board_order: bool,
    /// TCK-0116 `--parent <ID>` / `?parent=`: direct children of this
    /// ticket only (composes with every other filter; the id must exist).
    pub parent: Option<String>,
    /// TCK-p3gf, API-only (no CLI flag; `ticket ready` lists a column):
    /// only tickets that can start now (§4.4 *Readiness*).
    pub ready: bool,
    /// TCK-yj16, API-only: only the tickets of this query.
    pub query: Option<String>,
}

/// `ticket list …` (env wrapper).
pub fn cmd_list(query: &ListQuery, ctx: &CliContext) -> Result<Output, TicketError> {
    let Some(parent) = &query.parent else {
        return list_with(&resolve(ctx)?, query);
    };
    read_id::read(parent, ctx, |resolved, id| {
        let parent = Some(id.to_string());
        list_with(
            resolved,
            &ListQuery {
                parent,
                ..query.clone()
            },
        )
    })
}

/// The `ticket list` core: filter (default scope = open statuses AND
/// non-deleted; `--all` disables both), order: board order for the CLI
/// ([`ListQuery::board_order`], TCK-0122), else `num` ASC (or, for the
/// API's closed-only scopes, `closed_at` DESC —
/// [`ListQuery::recent_closed_first`]),
/// `--limit` (default 50, 0 = unlimited), truncation hint when the limit
/// cut rows.
/// The table shape is the frozen markdown contract
/// ([`render::list_table`]); `--json` carries full [`Ticket`] rows plus
/// the board-badge counts ([`list_row_json`], TCK-0097).
pub fn list_with(resolved: &ResolvedProject, query: &ListQuery) -> Result<Output, TicketError> {
    let status_set = resolve_status_set(query)?;
    // TCK-0128: `--parent` accepts a legacy id (resolved through its alias).
    let parent = match &query.parent {
        Some(parent) => {
            let parent = resolved.store.resolve_ticket_id(parent)?;
            require(resolved, &parent)?;
            Some(parent)
        }
        None => None,
    };
    let ids = match &query.query {
        Some(text) => Some(crate::query::matching(resolved, text)?),
        None => None,
    };
    let limit = query.limit.unwrap_or(render::LIST_DEFAULT_LIMIT);

    // An explicit-but-empty status intersection (e.g. `--status todo
    // --closed`) matches nothing; the store's empty `statuses` vec means
    // "no filter", so short-circuit instead of querying.
    if matches!(&status_set, Some(set) if set.is_empty()) {
        return Ok(Output::new(
            render::list_table(&[], 0),
            json!({
                "rows": Vec::<Ticket>::new(),
                "total": 0,
                "shown": 0,
                "truncated": false,
                "limit": limit,
            }),
        ));
    }
    let (rows, total) = {
        let mut filter = TicketFilter {
            themes: query.themes.clone(),
            release: query.release.map(i64::from),
            parent,
            ready: query.ready,
            ids,
            deleted: if query.all {
                DeletedFilter::Include
            } else {
                DeletedFilter::Exclude
            },
            ..TicketFilter::default()
        };
        if let Some(set) = &status_set {
            filter.statuses = set.clone();
            let closed_only = set
                .iter()
                .all(|status| TicketStatus::parse(status).is_some_and(|status| status.is_closed()));
            if query.recent_closed_first && closed_only {
                filter.order = TicketOrder::ClosedRecent;
            }
        }
        if query.board_order {
            filter.order = TicketOrder::Board;
        }
        filter.limit = (limit != 0).then_some(limit);
        let rows = resolved.store.list_tickets_with_counts(&filter)?;
        // The total behind the hint: same filters, no limit.
        filter.limit = None;
        let total = resolved.store.count_tickets(&filter)?;
        (rows, total)
    };

    Ok(Output::new(
        render::list_table(&rows, total),
        json!({
            "rows": rows.iter().map(list_row_json).collect::<Vec<_>>(),
            "total": total,
            "shown": rows.len(),
            "truncated": rows.len() < total,
            "limit": limit,
        }),
    ))
}

/// One list row on the wire (TCK-0097): the full [`Ticket`] object plus
/// three ADDITIVE counts — `open_questions`, `total_blockers`, and
/// `open_blockers` (blockers still in an Open status, tombstones
/// excluded) — so the board renders every card's badges from its group's
/// list fetch instead of a per-card `task show`. The CLI's `--json` and
/// the API share this shape (one core).
pub(crate) fn list_row_json(row: &ListedTicket) -> Value {
    let mut value = json!(&row.ticket);
    if let Value::Object(map) = &mut value {
        map.insert("open_questions".into(), json!(row.open_questions));
        map.insert("total_blockers".into(), json!(row.total_blockers));
        map.insert("open_blockers".into(), json!(row.open_blockers));
        // TCK-0116: the parent chip, the progress line, the mismatch badge.
        map.insert("parent".into(), json!(row.parent));
        map.insert("children_open".into(), json!(row.children_open));
        map.insert("children_total".into(), json!(row.children_total));
        map.insert("suggested_status".into(), json!(row.suggested_status));
        // TCK-0122: 1-based position in the board column (null when closed
        // or deleted) — the list table's `#`.
        map.insert("board_position".into(), json!(row.board_position));
    }
    value
}

/// Resolve the `--status`/`--open`/`--closed` surface into the concrete
/// status set, in canonical SPEC §4.1 order. Group words expand (`open` =
/// the four Open statuses, `closed` = done|canceled); repeated `--status`
/// uses and flag groups intersect (AND semantics, per the TCK-0009 spec).
/// Nothing explicit → the default open-group scope, unless `--all` asked
/// for all six (which is the same as no status clause).
fn resolve_status_set(query: &ListQuery) -> Result<Option<Vec<String>>, TicketError> {
    let group = |closed: bool| {
        TicketStatus::ALL
            .iter()
            .filter(|status| status.is_closed() == closed)
            .map(|status| status.as_str().to_string())
            .collect::<Vec<String>>()
    };
    let mut sets: Vec<Vec<String>> = Vec::new();
    if query.open {
        sets.push(group(false));
    }
    if query.closed {
        sets.push(group(true));
    }
    for word in &query.statuses {
        let set = match word.as_str() {
            "open" => group(false),
            "closed" => group(true),
            name => vec![TicketStatus::parse(name)
                .ok_or_else(|| invalid_list_status(name))?
                .as_str()
                .to_string()],
        };
        sets.push(set);
    }
    if sets.is_empty() {
        return Ok(Some(if query.all {
            TicketStatus::ALL
                .iter()
                .map(|status| status.as_str().to_string())
                .collect()
        } else {
            group(false)
        }));
    }
    // Intersect (AND), keeping the first set's canonical order.
    let mut result = sets.remove(0);
    for set in &sets {
        result.retain(|status| set.contains(status));
    }
    Ok(Some(result))
}

/// The list-specific invalid-status error: `--status` accepts the six
/// status names plus the group words `open`/`closed` (deterministic text,
/// pinned by the filter-matrix test).
fn invalid_list_status(word: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "invalid status {word:?}: must be one of {}, or one of the group words open|closed",
            TicketStatus::NAMES
        ),
    )
    .with_details(json!({
        "status": word,
        "valid": TicketStatus::NAMES,
        "groups": ["open", "closed"],
    }))
}

/// Fetch a ticket or produce the NotFound error. Public for the other
/// read surfaces that address a ticket by id (`similar`, TCK-0030) so
/// the 404 envelope stays byte-identical everywhere.
pub fn require(resolved: &ResolvedProject, id: &str) -> Result<Ticket, TicketError> {
    resolved
        .store
        .get_ticket(id)?
        .ok_or_else(|| not_found(resolved, id))
}

/// [`require`] plus the live rule: a soft-deleted target answers with
/// the SAME NotFound envelope (deleted tickets are not subjects of
/// similarity — their chunks may still sit in the index until the next
/// build, but the query-time live filter keeps them out, and the
/// target itself must exist live).
pub fn require_live(resolved: &ResolvedProject, id: &str) -> Result<Ticket, TicketError> {
    match require(resolved, id) {
        Ok(ticket) if ticket.deleted_at.is_none() => Ok(ticket),
        // Deleted = same envelope as unknown (it is gone from every
        // live surface; `task <ID> restore` is the recovery path).
        _ => Err(not_found(resolved, id)),
    }
}

/// The shared NotFound error for an addressed ticket.
fn not_found(resolved: &ResolvedProject, id: &str) -> TicketError {
    TicketError::new(
        ErrorKind::NotFound,
        format!(
            "ticket {id} not found in project {} — check the id, or run `ticket list`",
            resolved.shortcode
        ),
    )
}

/// Parse a `--status` / `move` argument (fails fast, before resolution).
pub fn parse_status_arg(status: &str) -> Result<TicketStatus, TicketError> {
    TicketStatus::parse(status).ok_or_else(|| invalid_status(status))
}

/// Parse the PATCH `position` field (TCK-0080): `"top"`, `"bottom"`, or
/// `{"after": "<ID>"}` / `{"before": "<ID>"}`.
pub fn parse_position(value: &Value) -> Result<BoardPosition, TicketError> {
    let invalid = |reason: &str| {
        TicketError::new(
            ErrorKind::Invalid,
            format!(
                "invalid position {value}: {reason} — expected \"top\", \"bottom\", \
                 {{\"after\": \"<ID>\"}} or {{\"before\": \"<ID>\"}}"
            ),
        )
    };
    if let Some(word) = value.as_str() {
        return match word {
            "top" => Ok(BoardPosition::Top),
            "bottom" => Ok(BoardPosition::Bottom),
            other => Err(invalid(&format!("unknown word {other:?}"))),
        };
    }
    let map = value
        .as_object()
        .ok_or_else(|| invalid("not a word or object"))?;
    let (key, target) = match (map.len(), map.iter().next()) {
        (1, Some(entry)) => entry,
        _ => return Err(invalid("the object must name exactly one key")),
    };
    let id = target
        .as_str()
        .ok_or_else(|| invalid("the id must be a string"))?;
    if id.trim().is_empty() {
        return Err(invalid("the id must be a non-empty string"));
    }
    match key.as_str() {
        "after" => Ok(BoardPosition::After(id.to_string())),
        "before" => Ok(BoardPosition::Before(id.to_string())),
        other => Err(invalid(&format!("unknown key {other:?}"))),
    }
}

/// The shared mutation output: full ticket render (comment sections
/// included — mutations print the updated entity, and comments ride along)
/// + `changed:` lines (markdown), ticket + bare changed entries (JSON).
fn mutation_output(
    resolved: &mut ResolvedProject,
    old: &Ticket,
    new: &Ticket,
) -> Result<Output, TicketError> {
    let links = resolved.store.ticket_link_entries(&new.id)?;
    let counts = resolved.store.ticket_counts(&new.id)?;
    let comments = resolved.store.ticket_comments_for_show(&new.id)?;
    let assets = resolved.store.list_assets(&new.id, false)?;
    let notes = resolved.store.status_notes(new)?;
    let changed = render::changed_entries(old, new);
    let markdown = if changed.is_empty() {
        render::ticket_show(new, &links, &counts, &comments, &assets, &notes)
    } else {
        format!(
            "{}\n\n{}",
            render::ticket_show(new, &links, &counts, &comments, &assets, &notes),
            render::changed_markdown(&changed)
        )
    };
    Ok(Output::new(
        markdown,
        with_status_notes(json!({ "ticket": new, "changed": changed }), &notes),
    ))
}

fn links_json(links: &LinkEntries) -> Value {
    let ids = |items: &[LinkEntry]| {
        json!(items
            .iter()
            .map(|entry| entry.id.clone())
            .collect::<Vec<_>>())
    };
    json!({
        "blocks": ids(&links.blocks),
        "blocked_by": ids(&links.blocked_by),
        "related": ids(&links.related),
        "parent": links.parent.as_ref().map(|parent| parent.id.clone()),
        "children": links
            .children
            .iter()
            .map(|child| child.id.clone())
            .collect::<Vec<_>>(),
    })
}

/// One `{id, title, status}` parent/child object (TCK-0116 wire shape).
fn child_json(entry: &crate::store::ChildEntry) -> Value {
    json!({ "id": entry.id, "title": entry.title, "status": entry.status })
}

/// Parse and validate the stdin merge-patch (TCK-0004 spec "update"):
/// non-object JSON, unknown keys, wrong types, and empty stdin are all
/// `Invalid`; `null` clears the optional fields (theme, release).
pub fn parse_patch(raw: &str) -> Result<TicketPatch, TicketError> {
    if raw.trim().is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "empty patch on stdin — pass a JSON object over \
             {title,status,theme,release,position,assignee} (null clears the optional fields); refusing \
             to treat it as a no-op to catch piping mistakes",
        ));
    }
    let value: Value = serde_json::from_str(raw.trim()).map_err(|err| {
        TicketError::new(
            ErrorKind::Invalid,
            format!("patch is not valid JSON: {err}"),
        )
    })?;
    let map: &Map<String, Value> =
        match value.as_object() {
            Some(map) => map,
            None => return Err(TicketError::new(
                ErrorKind::Invalid,
                "patch must be a JSON object over {title,status,theme,release,position,assignee}",
            )),
        };

    let unknown: Vec<&str> = map
        .keys()
        .filter(|key| {
            !PATCH_FIELDS.contains(&key.as_str())
                && !PATCH_PRECONDITIONS.contains(&key.as_str())
                && *key != PATCH_REASON
        })
        .map(String::as_str)
        .collect();
    if !unknown.is_empty() {
        // TCK-0124: name the accepted fields, and point the board-order
        // guesses (`card_rank` is visible in every `--json` ticket) at the
        // ordering surfaces.
        let order_hint = if unknown.iter().any(|key| {
            matches!(
                *key,
                "card_rank" | "rank" | "order" | "priority" | "board_position"
            )
        }) {
            " Board order is set with `position` (\"top\" | \"bottom\" | \
             {\"after\"|\"before\": \"<ID>\"}) or `ticket order <status> set`."
        } else {
            ""
        };
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "unknown field(s): {}; content fields belong to desc/spec commands \
                 (`ticket task <ID> desc set` / `spec set`); accepted fields: {} (plus the \
                 precondition {} and the status change's {PATCH_REASON}).{order_hint}",
                unknown.join(", "),
                PATCH_FIELDS.join(", "),
                PATCH_PRECONDITIONS.join(", ")
            ),
        )
        .with_details(json!({
            "unknown": unknown,
            "accepted": PATCH_FIELDS,
            "preconditions": PATCH_PRECONDITIONS,
        })));
    }

    let mut patch = TicketPatch::default();
    if let Some(value) = map.get("title") {
        patch.title = Some(expect_string(value, "title")?);
    }
    if let Some(value) = map.get("status") {
        let status = expect_string(value, "status")?;
        patch.status = Some(TicketStatus::parse(&status).ok_or_else(|| invalid_status(&status))?);
    }
    if let Some(value) = map.get("theme") {
        patch.theme = match value {
            Value::Null => Some(None), // JSON null clears the field
            Value::String(slug) => Some(Some(slug.clone())),
            other => {
                return Err(type_error(other, "theme", "a theme slug string or null"));
            }
        };
    }
    if let Some(value) = map.get("release") {
        patch.release = match value {
            Value::Null => Some(None), // JSON null clears the field
            Value::Number(number) => match number.as_i64() {
                Some(release) => Some(Some(release)),
                None => {
                    return Err(TicketError::new(
                        ErrorKind::Invalid,
                        "release must be an integer or null (no floating point)",
                    ));
                }
            },
            other => {
                return Err(type_error(other, "release", "an integer or null"));
            }
        };
    }
    if let Some(value) = map.get("position") {
        // TCK-0080: the board-order surface — "top"/"bottom" or
        // {"after"|"before": "<ID>"}. Like theme/release there is an
        // explicit-only shape; there is no null form (omit the key to
        // keep the current position).
        if value == &Value::Null {
            return Err(TicketError::new(
                ErrorKind::Invalid,
                "position cannot be null — omit the key to keep the current position",
            ));
        }
        patch.position = Some(parse_position(value)?);
    }
    if let Some(value) = map.get("assignee") {
        // TCK-0137: a plain set (no claim semantics — `claim`/`unclaim` are
        // the guarded verbs); null clears.
        patch.assignee = match value {
            Value::Null => Some(None),
            Value::String(name) => {
                let name = name.trim().to_string();
                crate::actor::validate("assignee", &name)?;
                Some(Some(name))
            }
            other => return Err(type_error(other, "assignee", "a name string or null")),
        };
    }
    if let Some(value) = map.get("expect_revision") {
        // TCK-0137: the stale-write precondition (a Conflict when the
        // stored revision differs; nothing is written).
        patch.expect_revision = Some(match value {
            Value::String(revision) => revision.clone(),
            other => return Err(type_error(other, "expect_revision", "a revision string")),
        });
    }
    if let Some(value) = map.get(PATCH_REASON) {
        patch.reason = Some(status_notes::reason(&expect_string(value, PATCH_REASON)?)?);
    }
    Ok(patch)
}

/// A required-string field: null and non-strings are `Invalid` (title and
/// status cannot be cleared, only changed or omitted).
fn expect_string(value: &Value, field: &str) -> Result<String, TicketError> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Null => Err(TicketError::new(
            ErrorKind::Invalid,
            format!("{field} cannot be null — omit the key to keep the current value"),
        )),
        other => Err(type_error(other, field, "a string")),
    }
}

fn type_error(value: &Value, field: &str, expected: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!("field {field:?} must be {expected}, got {}", kind_of(value)),
    )
    .with_details(json!({ "field": field, "got": kind_of(value), "expected": expected }))
}

fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "an integer",
        Value::Number(_) => "a float",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

#[cfg(test)]
mod tests {
    //! TCK-r5p0: every branch of [`parse_position`].
    use super::*;
    use crate::store::BoardPosition;

    #[test]
    fn parse_position_matrix() {
        let ok = [
            (json!("top"), BoardPosition::Top),
            (json!("bottom"), BoardPosition::Bottom),
            (
                json!({"after": "TCK-k3v9"}),
                BoardPosition::After("TCK-k3v9".into()),
            ),
            (
                json!({"before": "TCK-k3v9"}),
                BoardPosition::Before("TCK-k3v9".into()),
            ),
        ];
        for (value, expected) in ok {
            assert_eq!(parse_position(&value).unwrap(), expected, "{value}");
        }
        let bad = [
            (json!("middle"), "unknown word \"middle\""),
            (json!("Top"), "unknown word \"Top\""),
            (json!(3), "not a word or object"),
            (json!(null), "not a word or object"),
            (json!(["top"]), "not a word or object"),
            (json!({}), "exactly one key"),
            (json!({"after": "A-1", "before": "B-2"}), "exactly one key"),
            (json!({"after": 7}), "the id must be a string"),
            (json!({"after": "  "}), "non-empty string"),
            (json!({"beside": "TCK-k3v9"}), "unknown key \"beside\""),
        ];
        for (value, reason) in bad {
            let err = parse_position(&value).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Invalid, "{value}");
            assert!(err.message.contains(reason), "{value}: {}", err.message);
            assert!(err.message.contains("expected \"top\""), "{}", err.message);
        }
    }
}
