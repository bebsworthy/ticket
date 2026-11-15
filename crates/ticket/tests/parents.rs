//! TCK-0116 parent tickets: the store ops (validation order, cycle refusal
//! with the path, replace semantics, row invariance, purge), the
//! suggested-status rule's four messages through the real cores — and the
//! cases where they must NOT fire (moving the parent itself, a move that
//! leaves the suggestion alone, tombstoned children/parents, imports) —
//! list rows + `--parent`, the show/links/detail JSON, the mirror
//! `parent:` round trip, hand-edit import (bad id → conflict), adoption
//! with the child sorting first, the CLI's stderr/exit contract, and
//! CLI/API parity. Hermetic: tempdir home/registry/project per test.

mod common;

use std::path::PathBuf;

use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};

use ticket::envelope::{json_payload, Output};
use ticket::error::ErrorKind;
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::LinkKind;
use ticket::sync::sync_with;
use ticket::task::{
    delete_with, link_with, links_with, list_with, move_with, new_with, new_with_parent,
    restore_with, show_with, update_with, LinkAction, ListQuery,
};

// --- sandbox -------------------------------------------------------------------------

struct Sandbox {
    _home: TempDir,
    _registry_dir: TempDir,
    _project: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

impl Sandbox {
    fn new() -> Sandbox {
        let home = tempdir().unwrap();
        let registry_dir = tempdir().unwrap();
        let project = tempdir().unwrap();
        let registry_path = registry_dir.path().join("projects.toml");
        let project_path = project.path().to_path_buf();
        let mut registry = Registry::at(&registry_path).unwrap();
        init_with(
            "TCK",
            Some(project_path.to_str().unwrap()),
            None,
            false,
            home.path(),
            &std::env::temp_dir(),
            &mut registry,
        )
        .unwrap();
        Sandbox {
            _home: home,
            _registry_dir: registry_dir,
            _project: project,
            registry_path,
            project_path,
        }
    }

    fn resolved(&self) -> ResolvedProject {
        let registry = Registry::at(&self.registry_path).unwrap();
        resolve_with(None, &self.project_path, &registry).unwrap()
    }
}

fn new(resolved: &mut ResolvedProject, title: &str, status: TicketStatus) -> String {
    new_with(resolved, title, status, None, None).unwrap().data["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn set_parent(resolved: &mut ResolvedProject, child: &str, parent: &str) -> Output {
    link_with(resolved, child, LinkAction::Add, LinkKind::Parent, parent).unwrap()
}

fn mv(resolved: &mut ResolvedProject, id: &str, status: TicketStatus) -> Output {
    move_with(resolved, id, status).unwrap()
}

/// The `--json`/API payload view of an output.
fn payload(out: &Output) -> Value {
    json_payload(out)
}

fn kind_of(out: &Output) -> Option<String> {
    payload(out)["parent_hint"]["kind"]
        .as_str()
        .map(str::to_string)
}

/// Two ids in the order the engine lists children created in the same
/// second: `(created_at, id)` — i.e. by id (TCK-0128 hash ids are random).
fn by_id<'a>(a: &'a str, b: &'a str) -> (&'a str, &'a str) {
    if a < b {
        (a, b)
    } else {
        (b, a)
    }
}

/// A parent P (backlog) with children C1, C2 (backlog) — no message yet.
fn family(resolved: &mut ResolvedProject) -> (String, String, String) {
    let p = new(resolved, "Feature", TicketStatus::Backlog);
    let c1 = new(resolved, "Slice one", TicketStatus::Backlog);
    let c2 = new(resolved, "Slice two", TicketStatus::Backlog);
    set_parent(resolved, &c1, &p);
    set_parent(resolved, &c2, &p);
    (p, c1, c2)
}

// --- store ops -----------------------------------------------------------------------

#[test]
fn cycles_are_refused_with_the_path_and_nesting_is_allowed() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let a = new(&mut resolved, "A", TicketStatus::Todo);
    let b = new(&mut resolved, "B", TicketStatus::Todo);
    let c = new(&mut resolved, "C", TicketStatus::Todo);
    // Nesting: C → B → A.
    resolved.store.parent_set(&b, &a).unwrap();
    resolved.store.parent_set(&c, &b).unwrap();
    let err = resolved.store.parent_set(&a, &c).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message
            .contains(&format!("parent cycle {a} → {c} → {b} → {a}")),
        "{}",
        err.message
    );
    assert_eq!(
        resolved.store.parent_of(&a).unwrap(),
        None,
        "nothing stored"
    );
    // Self-parent, foreign id, unknown id, duplicate.
    assert_eq!(
        resolved.store.parent_set(&a, &a).unwrap_err().kind,
        ErrorKind::Invalid
    );
    assert_eq!(
        resolved
            .store
            .parent_set(&a, "OTHER-0001")
            .unwrap_err()
            .kind,
        ErrorKind::Invalid
    );
    assert_eq!(
        resolved.store.parent_set(&a, "TCK-0099").unwrap_err().kind,
        ErrorKind::NotFound
    );
    assert_eq!(
        resolved.store.parent_set(&b, &a).unwrap_err().kind,
        ErrorKind::Conflict
    );
    // Removing a parent that is not the parent is the shared NotFound.
    assert_eq!(
        resolved.store.parent_clear(&b, &c).unwrap_err().kind,
        ErrorKind::NotFound
    );
}

#[test]
fn setting_a_parent_replaces_the_old_one_and_never_touches_ticket_rows() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let p1 = new(&mut resolved, "First feature", TicketStatus::Todo);
    let p2 = new(&mut resolved, "Second feature", TicketStatus::Todo);
    let c = new(&mut resolved, "Slice", TicketStatus::Todo);
    let rows_before: Vec<_> = [&p1, &p2, &c]
        .iter()
        .map(|id| resolved.store.get_ticket(id).unwrap().unwrap())
        .collect();
    let out = set_parent(&mut resolved, &c, &p1);
    assert_eq!(out.markdown, format!("link added: {c} parent {p1}"));
    let out = set_parent(&mut resolved, &c, &p2);
    assert_eq!(
        out.markdown,
        format!("link added: {c} parent {p2}\nreplaced parent {p1}")
    );
    assert_eq!(out.data["replaced"], json!(p1));
    assert_eq!(out.data["kind"], json!("parent"));
    assert_eq!(out.data["from"], json!(c));
    assert_eq!(out.data["to"], json!(p2));
    assert_eq!(resolved.store.parent_of(&c).unwrap(), Some(p2.clone()));
    assert!(resolved.store.children_of(&p1).unwrap().is_empty());
    let rows_after: Vec<_> = [&p1, &p2, &c]
        .iter()
        .map(|id| resolved.store.get_ticket(id).unwrap().unwrap())
        .collect();
    assert_eq!(rows_before, rows_after, "TCK-0005 invariance");
    // Remove.
    let out = link_with(&mut resolved, &c, LinkAction::Remove, LinkKind::Parent, &p2).unwrap();
    assert_eq!(out.markdown, format!("link removed: {c} parent {p2}"));
    assert_eq!(resolved.store.parent_of(&c).unwrap(), None);
}

#[test]
fn purge_removes_the_edge_on_both_sides_and_soft_delete_keeps_it() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let (p, c1, c2) = family(&mut resolved);
    delete_with(&mut resolved, &c1, false, false, false, &mut || {
        Ok(String::new())
    })
    .unwrap();
    assert_eq!(resolved.store.parent_of(&c1).unwrap(), Some(p.clone()));
    // Tombstoned children leave the derived views and counts.
    let show = show_with(&mut resolved, &p).unwrap();
    assert_eq!(show.data["children"].as_array().unwrap().len(), 1);
    delete_with(&mut resolved, &p, true, true, false, &mut || {
        Ok(String::new())
    })
    .unwrap();
    assert_eq!(resolved.store.parent_of(&c1).unwrap(), None);
    assert_eq!(resolved.store.parent_of(&c2).unwrap(), None);
    // The survivor's mirror no longer names the purged id.
    let text = ticket_md(&resolved, &c2);
    assert!(text.contains("\nparent:\n"), "{text}");
}

// --- the status rule -------------------------------------------------------------------

#[test]
fn child_moves_suggest_the_most_advanced_open_status_in_both_directions() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let (p, c1, c2) = family(&mut resolved);
    // child 1 → doing: suggest doing.
    let out = mv(&mut resolved, &c1, TicketStatus::Doing);
    assert_eq!(
        out.advisories,
        vec![format!(
            "note: {c1} moved to doing — its parent {p} is in backlog. Move it to match: \
             ticket task {p} move doing"
        )]
    );
    let data = payload(&out);
    let (a, b) = by_id(&c1, &c2);
    let open_children = [a, b];
    assert_eq!(
        data["parent_hint"],
        json!({
            "parent": p, "parent_status": "backlog", "suggested_status": "doing",
            "kind": "match", "open_children": open_children,
        })
    );
    assert_eq!(data["warnings"][0], json!(out.advisories[0]));
    assert!(!out.needs_attention_code(), "exit code stays 0");
    // Moving the parent itself prints nothing (open → open).
    let out = mv(&mut resolved, &p, TicketStatus::Doing);
    assert!(out.advisories.is_empty());
    assert!(payload(&out).get("parent_hint").is_none());
    // child 1 done, child 2 still backlog → the parent goes back down.
    let out = mv(&mut resolved, &c1, TicketStatus::Done);
    assert_eq!(kind_of(&out).as_deref(), Some("match"));
    assert_eq!(payload(&out)["parent_hint"]["suggested_status"], "backlog");
    assert!(out.advisories[0].contains(&format!(
        "{c1} moved to done — its parent {p} is in doing, and its most advanced open child is \
         now backlog"
    )));
    // A move that does not change the suggestion is quiet (c2 backlog → backlog
    // is no move; c2 → idea changes it, so check a no-change via update).
    let out = update_with(
        &mut resolved,
        &c2,
        r#"{"title":"Slice two, renamed"}"#.as_bytes(),
    )
    .unwrap();
    assert!(out.advisories.is_empty());
    // child 2 → idea: suggest idea.
    mv(&mut resolved, &p, TicketStatus::Backlog);
    let out = mv(&mut resolved, &c2, TicketStatus::Idea);
    assert_eq!(payload(&out)["parent_hint"]["suggested_status"], "idea");
    // child 3 created as doing → suggest doing.
    mv(&mut resolved, &p, TicketStatus::Idea);
    let out = new_with_parent(
        &mut resolved,
        "Slice three",
        TicketStatus::Doing,
        None,
        None,
        Some(&p),
    )
    .unwrap();
    let c3 = out.data["id"].as_str().unwrap().to_string();
    assert_eq!(
        out.advisories,
        vec![format!(
            "note: {c3} created as doing — its parent {p} is in idea. Move it to match: \
             ticket task {p} move doing"
        )]
    );
    assert_eq!(resolved.store.parent_of(&c3).unwrap(), Some(p.clone()));
}

#[test]
fn a_move_that_keeps_the_suggestion_is_quiet() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let (p, c1, c2) = family(&mut resolved);
    mv(&mut resolved, &c1, TicketStatus::Doing); // suggestion → doing
    mv(&mut resolved, &p, TicketStatus::Doing); // parent matches
                                                // c2 backlog → todo: the suggestion stays doing.
    let out = mv(&mut resolved, &c2, TicketStatus::Todo);
    assert!(out.advisories.is_empty(), "{:?}", out.advisories);
    // The PATCH-shaped update path runs the same rule.
    let out = update_with(&mut resolved, &c2, r#"{"status":"doing"}"#.as_bytes()).unwrap();
    assert!(out.advisories.is_empty());
}

#[test]
fn closing_the_last_open_child_suggests_done_or_canceled() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let (p, c1, c2) = family(&mut resolved);
    mv(&mut resolved, &c1, TicketStatus::Done);
    let out = mv(&mut resolved, &c2, TicketStatus::Done);
    assert_eq!(
        out.advisories,
        vec![format!(
            "note: {c2} closed — {p} has no open children left (2/2 closed). Close it if the \
             feature is complete: ticket task {p} move done"
        )]
    );
    assert_eq!(kind_of(&out).as_deref(), Some("close"));

    // Every child canceled → suggest canceled.
    let p2 = new(&mut resolved, "Feature 2", TicketStatus::Todo);
    let k = new(&mut resolved, "Only slice", TicketStatus::Todo);
    set_parent(&mut resolved, &k, &p2);
    let out = mv(&mut resolved, &k, TicketStatus::Canceled);
    assert_eq!(payload(&out)["parent_hint"]["suggested_status"], "canceled");
    assert!(out.advisories[0].ends_with(&format!("ticket task {p2} move canceled")));
    // A canceled → done shift re-suggests the close (the suggestion changed
    // and the parent is still open).
    let out = mv(&mut resolved, &k, TicketStatus::Done);
    assert_eq!(payload(&out)["parent_hint"]["suggested_status"], "done");
    assert!(out.advisories[0].ends_with(&format!("ticket task {p2} move done")));
}

/// Review finding 4: an open parent whose only child is canceled gets the
/// close note again when a done child is linked (canceled → done).
#[test]
fn linking_a_done_child_under_an_all_canceled_open_parent_re_suggests() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let p = new(&mut resolved, "Feature", TicketStatus::Doing);
    let canceled = new(&mut resolved, "Dropped", TicketStatus::Canceled);
    let done = new(&mut resolved, "Shipped", TicketStatus::Done);
    let out = set_parent(&mut resolved, &canceled, &p);
    assert_eq!(payload(&out)["parent_hint"]["suggested_status"], "canceled");
    let out = set_parent(&mut resolved, &done, &p);
    assert_eq!(
        out.advisories,
        vec![format!(
            "note: {done} linked as a done child — {p} has no open children left (2/2 \
             closed). Close it if the feature is complete: ticket task {p} move done"
        )]
    );
    // A CLOSED parent stays quiet on the same shift (message 2 is for open
    // parents; message 4 only for a child that opens).
    mv(&mut resolved, &p, TicketStatus::Canceled);
    let out = mv(&mut resolved, &done, TicketStatus::Canceled);
    assert!(out.advisories.is_empty(), "{:?}", out.advisories);
}

#[test]
fn closing_a_parent_with_open_children_warns_with_the_fix_commands() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let (p, c1, c2) = family(&mut resolved);
    let (c1, c2) = by_id(&c1, &c2);
    let out = mv(&mut resolved, &p, TicketStatus::Done);
    let expected = format!(
        "warning: {p} closed with 2 open children: {c1}, {c2}.\n  \
         Reopen it if the feature is incomplete: ticket task {p} move backlog\n  \
         Or make a child a plain relation:       ticket task {c1} link remove parent {p}\n\
         {pad}ticket task {c1} link add related {p}",
        pad = " ".repeat(42)
    );
    assert_eq!(out.advisories, vec![expected]);
    assert_eq!(kind_of(&out).as_deref(), Some("open_children"));
    assert!(!out.needs_attention_code());
    // Closed → closed again with open children: not a "moved to closed".
    let out = mv(&mut resolved, &p, TicketStatus::Done);
    assert!(out.advisories.is_empty());
}

#[test]
fn reopening_a_child_under_a_closed_parent_warns() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let (p, c1, c2) = family(&mut resolved);
    mv(&mut resolved, &c1, TicketStatus::Done);
    mv(&mut resolved, &c2, TicketStatus::Done);
    mv(&mut resolved, &p, TicketStatus::Done); // no open children: quiet
    let out = mv(&mut resolved, &c1, TicketStatus::Todo);
    assert_eq!(
        out.advisories,
        vec![format!(
            "warning: {c1} is open but its parent {p} is done. Reopen it: ticket task {p} move todo"
        )]
    );
    assert_eq!(kind_of(&out).as_deref(), Some("reopen"));
    // Linking an open ticket under the closed parent warns too.
    let c3 = new(&mut resolved, "Late slice", TicketStatus::Doing);
    let out = set_parent(&mut resolved, &c3, &p);
    assert_eq!(kind_of(&out).as_deref(), Some("reopen"));
    // An already-open child moving under the closed parent is quiet.
    let out = mv(&mut resolved, &c1, TicketStatus::Backlog);
    assert!(out.advisories.is_empty(), "{:?}", out.advisories);
}

#[test]
fn tombstoned_children_do_not_count_and_delete_restore_fire() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let (p, c1, c2) = family(&mut resolved);
    mv(&mut resolved, &c1, TicketStatus::Done);
    // Deleting the last open child leaves no open children.
    let out = delete_with(&mut resolved, &c2, false, false, false, &mut || {
        Ok(String::new())
    })
    .unwrap();
    assert_eq!(
        out.advisories,
        vec![format!(
            "note: {c2} deleted — {p} has no open children left (1/1 closed). Close it if the \
             feature is complete: ticket task {p} move done"
        )]
    );
    let row = list_row(&resolved, &p);
    assert_eq!(row["children_total"], 1);
    assert_eq!(row["children_open"], 0);
    assert_eq!(row["suggested_status"], "done");
    // Restoring it brings the open child back: backlog == the parent's status.
    let out = restore_with(&mut resolved, &c2).unwrap();
    assert!(
        out.advisories.is_empty(),
        "suggestion back to backlog = parent"
    );
    mv(&mut resolved, &c2, TicketStatus::Doing);
    mv(&mut resolved, &p, TicketStatus::Doing);
    delete_with(&mut resolved, &c2, false, false, false, &mut || {
        Ok(String::new())
    })
    .unwrap();
    mv(&mut resolved, &p, TicketStatus::Backlog);
    let out = restore_with(&mut resolved, &c2).unwrap();
    assert!(out.advisories[0].starts_with(&format!("note: {c2} restored as doing")));
    // A tombstoned parent never messages.
    delete_with(&mut resolved, &p, false, false, false, &mut || {
        Ok(String::new())
    })
    .unwrap();
    let out = mv(&mut resolved, &c2, TicketStatus::Done);
    assert!(out.advisories.is_empty());
}

#[test]
fn replace_and_unlink_evaluate_the_old_parent() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let p1 = new(&mut resolved, "Old feature", TicketStatus::Doing);
    let p2 = new(&mut resolved, "New feature", TicketStatus::Doing);
    let done = new(&mut resolved, "Done slice", TicketStatus::Done);
    let c = new(&mut resolved, "Moving slice", TicketStatus::Doing);
    set_parent(&mut resolved, &done, &p1);
    set_parent(&mut resolved, &c, &p1);
    // Moving c to p2: p1 is left with only a done child → close note;
    // p2's suggestion (none → doing) matches p2 → quiet.
    let out = set_parent(&mut resolved, &c, &p2);
    assert_eq!(out.advisories.len(), 1, "{:?}", out.advisories);
    assert_eq!(
        out.advisories[0],
        format!(
            "note: {c} unlinked — {p1} has no open children left (1/1 closed). Close it if the \
             feature is complete: ticket task {p1} move done"
        )
    );
    assert_eq!(payload(&out)["parent_hints"].as_array().unwrap().len(), 1);
}

// --- list rows, views ---------------------------------------------------------------------

fn list_row(resolved: &ResolvedProject, id: &str) -> Value {
    let out = list_with(
        resolved,
        &ListQuery {
            all: true,
            ..ListQuery::default()
        },
    )
    .unwrap();
    out.data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(id))
        .cloned()
        .unwrap_or_else(|| panic!("row {id}"))
}

#[test]
fn list_rows_carry_the_parent_fields_and_filter_by_parent() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let (p, c1, c2) = family(&mut resolved);
    mv(&mut resolved, &c1, TicketStatus::Doing);
    mv(&mut resolved, &c2, TicketStatus::Done);
    let other = new(&mut resolved, "Unrelated", TicketStatus::Todo);
    let row = list_row(&resolved, &p);
    assert_eq!(row["parent"], Value::Null);
    assert_eq!(row["children_open"], 1);
    assert_eq!(row["children_total"], 2);
    assert_eq!(row["suggested_status"], "doing");
    let row = list_row(&resolved, &c1);
    assert_eq!(row["parent"], json!(p));
    assert_eq!(row["children_total"], 0);
    assert_eq!(row["suggested_status"], Value::Null);
    let row = list_row(&resolved, &other);
    assert_eq!(row["parent"], Value::Null);

    // --parent: direct children only, composing with the default open scope.
    let ids = |query: ListQuery| -> Vec<String> {
        list_with(&resolved, &query).unwrap().data["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(
        ids(ListQuery {
            parent: Some(p.clone()),
            ..ListQuery::default()
        }),
        vec![c1.clone()]
    );
    assert_eq!(
        ids(ListQuery {
            parent: Some(p.clone()),
            all: true,
            ..ListQuery::default()
        }),
        {
            let (a, b) = by_id(&c1, &c2);
            vec![a.to_string(), b.to_string()]
        }
    );
    let err = list_with(
        &resolved,
        &ListQuery {
            parent: Some("TCK-zzzz".into()),
            ..ListQuery::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    // The markdown Rel column counts the parent/child edges.
    let table = list_with(&resolved, &ListQuery::default())
        .unwrap()
        .markdown;
    assert!(
        table.contains(&format!("| {p} | backlog | Feature | - | 2 |")),
        "{table}"
    );
}

#[test]
fn show_and_links_views_carry_parent_and_children() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let (p, c1, c2) = family(&mut resolved);
    mv(&mut resolved, &c2, TicketStatus::Canceled);
    let show = show_with(&mut resolved, &p).unwrap();
    let (a, b) = by_id(&c1, &c2);
    assert!(show
        .markdown
        .contains(&format!("\nchildren: {a}, {b} (1/2 done)\n")));
    assert_eq!(show.data["parent"], Value::Null);
    let one = json!({"id": c1, "title": "Slice one", "status": "backlog"});
    let two = json!({"id": c2, "title": "Slice two", "status": "canceled"});
    let children = if c1 < c2 {
        json!([one, two])
    } else {
        json!([two, one])
    };
    assert_eq!(show.data["children"], children);
    assert_eq!(show.data["links"]["children"], json!([a, b]));
    let show = show_with(&mut resolved, &c1).unwrap();
    assert!(show
        .markdown
        .contains(&format!("\nparent: {p} (Feature)\n")));
    assert_eq!(
        show.data["parent"],
        json!({"id": p, "title": "Feature", "status": "backlog"})
    );
    assert_eq!(show.data["links"]["parent"], json!(p));
    let links = links_with(&mut resolved, &c1).unwrap();
    assert!(links.markdown.ends_with(&format!(
        "parent:      {p} (Feature) [backlog]\nchildren:    -"
    )));
    // A brief's parent spec is capped.
    ticket::task::content_with(
        &mut resolved,
        &p,
        ticket::store::ContentTarget::Spec,
        ticket::task::ContentOp::Set,
        "x".repeat(5000).as_bytes(),
        false,
    )
    .unwrap();
    let brief = ticket::brief::brief_with(&mut resolved, &c1)
        .unwrap()
        .markdown;
    assert!(brief.contains("\n\n… (truncated)\n"), "{brief}");
    assert!(!brief.contains(&"x".repeat(4001)));
    assert!(brief.contains(&format!("- {c2} · Slice two · canceled")));
}

// --- mirror ------------------------------------------------------------------------------

fn owned_dir(resolved: &ResolvedProject, id: &str) -> PathBuf {
    let prefix = format!("{id}-");
    let entry = std::fs::read_dir(&resolved.task_dir)
        .unwrap()
        .flatten()
        .find(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
        .unwrap_or_else(|| panic!("dir for {id}"));
    entry.path()
}

fn ticket_md(resolved: &ResolvedProject, id: &str) -> String {
    std::fs::read_to_string(owned_dir(resolved, id).join("ticket.md")).unwrap()
}

fn edit_parent_line(resolved: &ResolvedProject, id: &str, line: &str) {
    let path = owned_dir(resolved, id).join("ticket.md");
    let text = std::fs::read_to_string(&path).unwrap();
    let start = text.find("\nparent:").expect("parent line") + 1;
    let end = start + text[start..].find('\n').unwrap();
    std::fs::write(&path, format!("{}{line}{}", &text[..start], &text[end..])).unwrap();
}

#[test]
fn mirror_round_trips_the_parent_line_and_imports_hand_edits() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let p = new(&mut resolved, "Feature", TicketStatus::Todo);
    let q = new(&mut resolved, "Other feature", TicketStatus::Todo);
    let c = new(&mut resolved, "Slice", TicketStatus::Todo);
    assert!(ticket_md(&resolved, &c).contains("related: []\n\nparent:\n\nrank: "));
    set_parent(&mut resolved, &c, &p);
    assert!(ticket_md(&resolved, &c).contains(&format!("related: []\n\nparent: {p}\n\nrank: ")));
    // The parent's file never names its children.
    assert!(ticket_md(&resolved, &p).contains("\nparent:\n"));
    // A clean sync converges (round trip).
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(resolved.store.parent_of(&c).unwrap(), Some(p.clone()));

    // Hand edit: replace the parent.
    edit_parent_line(&resolved, &c, &format!("parent: {q}"));
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(out.data["imports"][0]["fields"], json!(["parent"]));
    assert_eq!(resolved.store.parent_of(&c).unwrap(), Some(q.clone()));
    // Hand edit: clear it. TCK-0134: the cleared file is byte-identical
    // to the generation before `set_parent` — an earlier generation of
    // ours, so it is REGRESSED (never auto-imported); `--keep-file` is the
    // deliberate rollback.
    edit_parent_line(&resolved, &c, "parent:");
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    assert_eq!(
        out.data["conflicts"][0]["regressed"]["rule"], "generation",
        "{}",
        out.markdown
    );
    assert_eq!(resolved.store.parent_of(&c).unwrap(), Some(q.clone()));
    let spec = format!("{c}:ticket.md");
    let out =
        ticket::sync::sync_full(&resolved, Some(&spec), None, false, false, false, false).unwrap();
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(resolved.store.parent_of(&c).unwrap(), None);

    // A bad id is a conflict — the file keeps its bytes, nothing applies.
    edit_parent_line(&resolved, &c, "parent: TCK-0999");
    let before = ticket_md(&resolved, &c);
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    assert!(
        out.markdown.contains("parent: TCK-0999 cannot be imported"),
        "{}",
        out.markdown
    );
    assert_eq!(ticket_md(&resolved, &c), before, "file preserved");
    assert_eq!(resolved.store.parent_of(&c).unwrap(), None);
    // A cycle through the file is refused the same way.
    edit_parent_line(&resolved, &c, "parent:");
    sync_with(&resolved, false, false, false).unwrap();
    resolved.store.parent_set(&p, &c).unwrap();
    regenerate(&resolved, &p);
    edit_parent_line(&resolved, &c, &format!("parent: {p}"));
    // (TCK-0134: plus a title edit, so the bytes are not the earlier
    // generation that carried `parent: {p}` — that would be regressed.)
    let path = resolved
        .root
        .join(
            ticket::mirror::locate_ticket(&resolved, &c)
                .unwrap()
                .rel_dir
                .unwrap(),
        )
        .join("ticket.md");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        &path,
        text.replace("title: Slice\n", "title: Slice again\n"),
    )
    .unwrap();
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    assert!(out.markdown.contains("parent cycle"), "{}", out.markdown);
}

fn regenerate(resolved: &ResolvedProject, id: &str) {
    ticket::mirror::regenerate_ticket(resolved, id).unwrap();
}

#[test]
fn adoption_applies_parents_after_every_directory_adopted() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    // Child TCK-0001 sorts BEFORE its parent TCK-0002.
    let c = new(&mut resolved, "Slice", TicketStatus::Doing);
    let p = new(&mut resolved, "Feature", TicketStatus::Todo);
    let orphan = new(&mut resolved, "Bad parent", TicketStatus::Todo);
    set_parent(&mut resolved, &c, &p);
    let mut text = ticket_md(&resolved, &orphan);
    text = text.replace("\nparent:\n", "\nparent: TCK-0999\n");
    std::fs::write(owned_dir(&resolved, &orphan).join("ticket.md"), &text).unwrap();
    drop(resolved);
    // A fresh database over the populated task dir (the fresh-clone case).
    std::fs::remove_file(sb.project_path.join(".ticket/ticket.db")).unwrap();
    for sidecar in ["ticket.db-wal", "ticket.db-shm"] {
        let _ = std::fs::remove_file(sb.project_path.join(".ticket").join(sidecar));
    }
    let resolved = sb.resolved();
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(resolved.store.parent_of(&c).unwrap(), Some(p.clone()));
    assert!(ticket_md(&resolved, &c).contains(&format!("\nparent: {p}\n")));
    // The bad id: a conflict on the adopted ticket.md ONLY (review finding
    // 2: its spec.md/questions.md land like a clean adoption), which keeps
    // its bytes — on this sync and every later one.
    let only_ticket_md = |out: &Output| {
        assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
        let path = out.data["conflicts"][0]["path"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(path.ends_with("/ticket.md"), "{path}");
        assert!(path.contains(&orphan), "{path}");
    };
    only_ticket_md(&out);
    assert!(out.markdown.contains("parent: TCK-0999 cannot be imported"));
    assert_eq!(ticket_md(&resolved, &orphan), text);
    assert_eq!(resolved.store.parent_of(&orphan).unwrap(), None);
    let again = sync_with(&resolved, false, false, false).unwrap();
    only_ticket_md(&again);
    assert_eq!(ticket_md(&resolved, &orphan), text);
    // Fixing the id in the file and keeping the file resolves it.
    let fixed = text.replace("parent: TCK-0999", &format!("parent: {p}"));
    let path = owned_dir(&resolved, &orphan).join("ticket.md");
    std::fs::write(&path, fixed).unwrap();
    let rel = path
        .strip_prefix(&resolved.root)
        .unwrap()
        .to_string_lossy()
        .to_string();
    ticket::sync::sync_full(&resolved, Some(&rel), None, false, false, false, false).unwrap();
    assert_eq!(resolved.store.parent_of(&orphan).unwrap(), Some(p.clone()));
    let clean = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(clean.data["counts"]["conflicts"], 0, "{}", clean.markdown);
}

/// Review finding 2, cycle flavor: two adopted files naming each other.
#[test]
fn adoption_with_a_parent_cycle_conflicts_on_one_ticket_md_only() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let a = new(&mut resolved, "A", TicketStatus::Todo);
    let b = new(&mut resolved, "B", TicketStatus::Todo);
    for (id, parent) in [(&a, &b), (&b, &a)] {
        let path = owned_dir(&resolved, id).join("ticket.md");
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\nparent:\n", &format!("\nparent: {parent}\n"));
        std::fs::write(path, text).unwrap();
    }
    drop(resolved);
    std::fs::remove_file(sb.project_path.join(".ticket/ticket.db")).unwrap();
    for sidecar in ["ticket.db-wal", "ticket.db-shm"] {
        let _ = std::fs::remove_file(sb.project_path.join(".ticket").join(sidecar));
    }
    let resolved = sb.resolved();
    // Directories adopt in name (= id) order: the second one conflicts.
    let (first, second) = by_id(&a, &b);
    let (first, second) = (first.to_string(), second.to_string());
    let second_title = if second == b { "B" } else { "A" };
    for round in 0..2 {
        let out = sync_with(&resolved, false, false, false).unwrap();
        assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
        let path = out.data["conflicts"][0]["path"].as_str().unwrap();
        assert!(
            path.ends_with(&format!("{second}-{second_title}/ticket.md")),
            "{path}"
        );
        if round == 0 {
            assert!(out.markdown.contains("parent cycle"), "{}", out.markdown);
        }
    }
    assert_eq!(
        resolved.store.parent_of(&first).unwrap(),
        Some(second.clone())
    );
    assert_eq!(resolved.store.parent_of(&second).unwrap(), None);
}

// --- DB-side parent changes vs hand edits (review finding 1) ------------------------------

/// The reproduced bug: a child's title hand edit, then a purge of its
/// parent — exit-0 world, the title imported, the line converged.
#[test]
fn purging_the_parent_of_a_hand_edited_child_imports_the_edit() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let p = new(&mut resolved, "PP", TicketStatus::Todo);
    let c = new_with_parent(
        &mut resolved,
        "CC",
        TicketStatus::Todo,
        None,
        None,
        Some(&p),
    )
    .unwrap()
    .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    let path = owned_dir(&resolved, &c).join("ticket.md");
    let text = std::fs::read_to_string(&path)
        .unwrap()
        .replace("title: CC", "title: CC edited");
    std::fs::write(&path, text).unwrap();
    let out = delete_with(&mut resolved, &p, true, true, false, &mut || {
        Ok(String::new())
    })
    .unwrap();
    assert!(!out.needs_attention_code(), "{:?}", out.warnings);
    assert_eq!(
        resolved.store.get_ticket(&c).unwrap().unwrap().title,
        "CC edited"
    );
    assert!(ticket_md(&resolved, &c).contains("\nparent:\n"));
    let clean = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(clean.data["counts"]["conflicts"], 0, "{}", clean.markdown);
}

/// The importer's baseline is the GENERATED `parent:` value: a DB-side
/// parent change the file has not caught up with (store ops with no
/// regeneration — the shape of any crash window or out-of-band writer)
/// never reads as a hand edit of the line.
#[test]
fn db_side_parent_changes_never_read_as_hand_edits() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let p1 = new(&mut resolved, "First", TicketStatus::Todo);
    let p2 = new(&mut resolved, "Second", TicketStatus::Todo);
    let c = new(&mut resolved, "Slice", TicketStatus::Todo);
    set_parent(&mut resolved, &c, &p1);
    let hand_edit_title = |resolved: &ResolvedProject, title: &str| {
        let path = owned_dir(resolved, &c).join("ticket.md");
        let text = std::fs::read_to_string(&path).unwrap();
        let start = text.find("\ntitle: ").unwrap() + 1;
        let end = start + text[start..].find('\n').unwrap();
        std::fs::write(
            &path,
            format!("{}title: {title}{}", &text[..start], &text[end..]),
        )
        .unwrap();
    };
    // Replace in the DB only; the file still says p1.
    resolved.store.parent_set(&c, &p2).unwrap();
    hand_edit_title(&resolved, "Slice v2");
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(out.data["imports"][0]["fields"], json!(["title"]));
    assert_eq!(resolved.store.parent_of(&c).unwrap(), Some(p2.clone()));
    assert!(ticket_md(&resolved, &c).contains(&format!("\nparent: {p2}\n")));
    // Remove in the DB only.
    resolved.store.parent_clear(&c, &p2).unwrap();
    hand_edit_title(&resolved, "Slice v3");
    sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(resolved.store.parent_of(&c).unwrap(), None);
    // Soft delete of the parent keeps the edge; a later unrelated hand edit
    // of the child (its file still names the tombstoned parent) imports.
    set_parent(&mut resolved, &c, &p1);
    delete_with(&mut resolved, &p1, false, false, false, &mut || {
        Ok(String::new())
    })
    .unwrap();
    hand_edit_title(&resolved, "Slice v4");
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(resolved.store.parent_of(&c).unwrap(), Some(p1.clone()));
    // A real hand edit of the line still applies over that baseline.
    restore_with(&mut resolved, &p1).unwrap();
    edit_parent_line(&resolved, &c, &format!("parent: {p2}"));
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(out.data["imports"][0]["fields"], json!(["parent"]));
    assert_eq!(resolved.store.parent_of(&c).unwrap(), Some(p2));
}

/// Review finding 3: the create and its parent edge are one transaction —
/// a parent refused inside it leaves no ticket behind.
#[test]
fn create_with_parent_is_atomic() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let p = new(&mut resolved, "Feature", TicketStatus::Todo);
    delete_with(&mut resolved, &p, false, false, false, &mut || {
        Ok(String::new())
    })
    .unwrap();
    let input = ticket::store::NewTicket {
        title: "Slice".into(),
        status: TicketStatus::Todo,
        theme: None,
        release: None,
    };
    let err = resolved
        .store
        .create_ticket_with_parent("TCK", input, &|_| Ok(()), Some(&p))
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid, "{}", err.message);
    assert!(resolved.store.get_ticket("TCK-0002").unwrap().is_none());
    let err = new_with_parent(
        &mut resolved,
        "Slice",
        TicketStatus::Todo,
        None,
        None,
        Some(&p),
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    let all = list_with(
        &resolved,
        &ListQuery {
            all: true,
            ..ListQuery::default()
        },
    )
    .unwrap();
    assert_eq!(all.data["total"], 1, "only the parent exists");
}

// --- CLI + API ------------------------------------------------------------------------------

#[test]
fn cli_prints_messages_on_stderr_with_exit_0_and_json_warnings() {
    let project = common::api::cli_project("TCK");
    let ids = common::ids::Ids::new();
    let run = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|arg| ids.real(arg)).collect();
        let out = common::api::run_cli(&project.registry_file, &project.root, &args, None);
        if args.get(1).map(String::as_str) == Some("new") && out.status.success() {
            ids.learn_output(&String::from_utf8_lossy(&out.stdout));
        }
        out
    };
    run(&["task", "new", "Feature", "--status", "backlog"]);
    let out = run(&[
        "task", "new", "--parent", "TCK-0001", "Slice", "--status", "doing",
    ]);
    assert_eq!(out.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&ids.real(
            "note: TCK-0002 created as doing — its parent TCK-0001 is in backlog. Move it to \
             match: ticket task TCK-0001 move doing\n"
        )),
        "{stderr}"
    );
    let out = run(&["--json", "task", "TCK-0001", "move", "done"]);
    assert_eq!(out.status.code(), Some(0));
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["data"]["parent_hint"]["kind"], "open_children");
    assert!(body["data"]["warnings"][0]
        .as_str()
        .unwrap()
        .starts_with(&ids.real("warning: TCK-0001 closed with 1 open child: TCK-0002.")));
    assert!(out.stderr.is_empty(), "json mode keeps stderr quiet");
    let out = run(&["list", "--parent", "TCK-0001"]);
    assert!(
        String::from_utf8_lossy(&out.stdout).contains(&ids.real("| TCK-0002 | doing | Slice |"))
    );
    // Bad parent on create: nothing is created.
    let out = run(&["task", "new", "--parent", "TCK-zzzz", "Orphan"]);
    assert_eq!(out.status.code(), Some(1));
    let out = run(&["--json", "list", "--all"]);
    let body: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(body["data"]["total"], 2);
}

/// Sort every `open_children` array in place (twin id orders differ).
fn sort_id_lists(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if key == "open_children" {
                    if let Value::Array(items) = child {
                        items.sort_by_key(|item| item.to_string());
                    }
                }
                sort_id_lists(child);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(sort_id_lists),
        _ => {}
    }
}

/// TCK-0128: the twins allocate different random ids, so the parity
/// comparison maps each side's ids back to placeholders before comparing
/// (dumps and mirror trees; `_board.md`'s hash embeds the ids).
fn assert_twins_equal(
    cli_root: &std::path::Path,
    cli_ids: &common::ids::Ids,
    api_root: &std::path::Path,
    api_ids: &common::ids::Ids,
) {
    use common::api::{dump_db, dump_mirror_tree};
    let mask_board = |dump: String| -> String {
        dump.lines()
            .map(|line| {
                if line.contains("_board.md") {
                    match line.find("hash=") {
                        Some(start) => {
                            let end = line[start..]
                                .find(" |")
                                .map_or(line.len(), |offset| start + offset);
                            format!("{}hash=<HASH>{}", &line[..start], &line[end..])
                        }
                        None => line.to_string(),
                    }
                } else {
                    line.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(
        mask_board(cli_ids.fake(&dump_db(cli_root))),
        mask_board(api_ids.fake(&dump_db(api_root))),
        "sqlite dumps differ (modulo timestamps and ids)"
    );
    let tree = |root: &std::path::Path, ids: &common::ids::Ids| -> Vec<String> {
        let dump = ids.fake(&dump_mirror_tree(&root.join("docs/tasks")));
        let mut sections: Vec<String> = dump.split("== ").map(str::to_string).collect();
        sections.sort();
        sections
    };
    assert_eq!(
        tree(cli_root, cli_ids),
        tree(api_root, api_ids),
        "mirror trees differ (modulo timestamps and ids)"
    );
}

#[test]
fn cli_and_api_parity_for_parent_ops() {
    use common::api::{api_server, cli_project, request, run_cli};
    let cli = cli_project("TCK");
    let server = api_server("TCK");
    let port = server.port;
    let cli_ids = common::ids::Ids::new();
    let api_ids = common::ids::Ids::new();
    let cli_json = |args: &[&str], stdin: Option<&str>| -> Value {
        let mut full = vec!["--json".to_string()];
        full.extend(args.iter().map(|arg| cli_ids.real(arg)));
        let out = run_cli(&cli.registry_file, &cli.root, &full, stdin);
        let body: Value = serde_json::from_slice(&out.stdout).unwrap();
        if args.get(1) == Some(&"new") && body["ok"] == json!(true) {
            cli_ids.learn(body["data"]["id"].as_str().unwrap());
        }
        body
    };
    let api = |method: &str, path: &str, body: Option<&str>| -> Value {
        let path = api_ids.real(path);
        let body = body.map(|body| api_ids.real(body));
        let reply = request(port, method, &path, &[], body.as_deref());
        assert_eq!(reply.status, 200, "{method} {path}: {}", reply.body_str());
        let value = reply.json();
        if method == "POST" && path == "/api/projects/TCK/tasks" {
            api_ids.learn(value["data"]["id"].as_str().unwrap());
        }
        value
    };
    // Same scenario, both sides; compare the advisory channels.
    let pairs: Vec<(Value, Value)> = vec![
        (
            cli_json(&["task", "new", "Feature", "--status", "backlog"], None),
            api(
                "POST",
                "/api/projects/TCK/tasks",
                Some(r#"{"title":"Feature","status":"backlog"}"#),
            ),
        ),
        (
            cli_json(&["task", "new", "Slice", "--parent", "TCK-0001"], None),
            api(
                "POST",
                "/api/projects/TCK/tasks",
                Some(r#"{"title":"Slice","parent":"TCK-0001"}"#),
            ),
        ),
        (
            cli_json(&["task", "new", "Second"], None),
            api(
                "POST",
                "/api/projects/TCK/tasks",
                Some(r#"{"title":"Second","parent":null}"#),
            ),
        ),
        (
            cli_json(
                &["task", "TCK-0003", "link", "add", "parent", "TCK-0001"],
                None,
            ),
            api(
                "POST",
                "/api/projects/TCK/tasks/TCK-0003/links",
                Some(r#"{"kind":"parent","other":"TCK-0001"}"#),
            ),
        ),
        (
            cli_json(
                &["task", "TCK-0002", "update"],
                Some(r#"{"status":"doing"}"#),
            ),
            api(
                "PATCH",
                "/api/projects/TCK/tasks/TCK-0002",
                Some(r#"{"status":"doing"}"#),
            ),
        ),
        (
            cli_json(&["task", "TCK-0001", "move", "done"], None),
            api(
                "PATCH",
                "/api/projects/TCK/tasks/TCK-0001",
                Some(r#"{"status":"done"}"#),
            ),
        ),
        (
            cli_json(
                &["task", "TCK-0003", "link", "remove", "parent", "TCK-0001"],
                None,
            ),
            api(
                "DELETE",
                "/api/projects/TCK/tasks/TCK-0003/links",
                Some(r#"{"kind":"parent","other":"TCK-0001"}"#),
            ),
        ),
    ];
    for (index, (cli_body, api_body)) in pairs.iter().enumerate() {
        assert_eq!(cli_body["ok"], json!(true), "step {index}: {cli_body}");
        for key in [
            "parent_hint",
            "parent_hints",
            "warnings",
            "replaced",
            "kind",
        ] {
            // Id lists (open_children) follow each twin's own hash
            // order: compare them as sets.
            // The children (TCK-0002/0003) are listed in each twin's own
            // hash order inside the warning prose: name them alike there.
            let normalize = |ids: &common::ids::Ids, value: &Value| -> Value {
                let mut text = ids.fake(&value.to_string());
                if key == "warnings" {
                    text = text
                        .replace("TCK-0002", "TCK-CHILD")
                        .replace("TCK-0003", "TCK-CHILD");
                }
                let mut value: Value = serde_json::from_str(&text).unwrap();
                sort_id_lists(&mut value);
                value
            };
            assert_eq!(
                normalize(&cli_ids, &cli_body["data"][key]),
                normalize(&api_ids, &api_body["data"][key]),
                "step {index} {key}"
            );
        }
    }
    assert_eq!(pairs[4].1["data"]["parent_hint"]["kind"], "match");
    assert_eq!(pairs[5].1["data"]["parent_hint"]["kind"], "open_children");
    // Read surfaces.
    let rows = api(
        "GET",
        "/api/projects/TCK/tasks?parent=TCK-0001&status=open",
        None,
    );
    assert_eq!(rows["data"]["rows"][0]["id"], json!(api_ids.id("TCK-0002")));
    assert_eq!(
        rows["data"]["rows"][0]["parent"],
        json!(api_ids.id("TCK-0001"))
    );
    assert_eq!(rows["data"]["total"], 1);
    let detail = api("GET", "/api/projects/TCK/tasks/TCK-0001", None);
    assert_eq!(
        detail["data"]["children"],
        json!([{"id": api_ids.id("TCK-0002"), "title": "Slice", "status": "doing"}])
    );
    let detail = api("GET", "/api/projects/TCK/tasks/TCK-0002", None);
    assert_eq!(
        detail["data"]["parent"],
        json!({"id": api_ids.id("TCK-0001"), "title": "Feature", "status": "done"})
    );
    let reply = request(
        port,
        "GET",
        "/api/projects/TCK/tasks?parent=TCK-zzzz",
        &[],
        None,
    );
    assert_eq!(reply.status, 404);
    let reply = request(
        port,
        "POST",
        "/api/projects/TCK/tasks",
        &[],
        Some(r#"{"title":"Bad","parent":7}"#),
    );
    assert_eq!(reply.status, 422);
    assert_twins_equal(&cli.root, &cli_ids, &server.root, &api_ids);
}
