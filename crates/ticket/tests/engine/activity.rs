//! TCK-9trw: the project's activity — what each recorded fact gives, the one
//! order, pages, and what is gone.

use crate::common;
use common::{new_ticket, Sandbox};

use std::io::Cursor;

use serde_json::{json, Value};

use ticket::activity::{activity_with, ActivityQuery, ActorFilter, Kind, Position};
use ticket::actor::ActorSource;
use ticket::clock::{advance_for_tests, now_utc};
use ticket::comments::Anchor;
use ticket::doc_comment_log::{Event, Op};
use ticket::error::ErrorKind;
use ticket::model::TicketStatus;
use ticket::project::resolution::ResolvedProject;
use ticket::questions::{add_with as ask, LocalFiles};
use ticket::store::{ContentTarget, QuestionFilter};
use ticket::task::{delete_with, move_reasoned_with, move_with};

const LOG: &str = "docs/tasks/_docs/comments.jsonl";
const AGENT: &str = "agent:claude for Ada";

fn list(resolved: &ResolvedProject, query: &ActivityQuery) -> Value {
    activity_with(resolved, query).expect("activity").data
}

fn rows_of(resolved: &ResolvedProject, query: &ActivityQuery) -> Vec<Value> {
    list(resolved, query)["rows"].as_array().unwrap().clone()
}

fn rows(resolved: &ResolvedProject) -> Vec<Value> {
    rows_of(resolved, &ActivityQuery::default())
}

fn of(kinds: &[Kind]) -> ActivityQuery {
    ActivityQuery {
        kinds: kinds.to_vec(),
        ..ActivityQuery::default()
    }
}

fn by(actor: &str) -> ActivityQuery {
    ActivityQuery {
        actor: Some(ActorFilter::parse(actor).expect("actor")),
        ..ActivityQuery::default()
    }
}

/// The kinds of `rows`, in order.
fn kinds(rows: &[Value]) -> Vec<&str> {
    rows.iter()
        .map(|row| row["kind"].as_str().unwrap())
        .collect()
}

/// Act as `actor` from now on, a second after what was done before.
fn now_as(resolved: &mut ResolvedProject, actor: &str) {
    advance_for_tests(1);
    resolved.actor = ActorSource::Fixed(Some(actor.to_string()));
}

fn question(resolved: &mut ResolvedProject, id: &str, text: &str) -> String {
    let stdin = json!({
        "question": text,
        "multiple": true,
        "suggestions": [{ "text": "This" }, { "text": "That" }],
    })
    .to_string();
    ask(resolved, id, &stdin, LocalFiles::Disabled).expect("ask");
    let found = resolved
        .store
        .list_questions(id, &QuestionFilter::default())
        .unwrap();
    let found = found
        .into_iter()
        .find(|view| view.question.question == text);
    found.expect("the question").question.id
}

fn comment(resolved: &mut ResolvedProject, id: &str, text: &str) -> String {
    ticket::task::content_with(
        resolved,
        id,
        ContentTarget::Desc,
        ticket::task::ContentOp::Set,
        &b"One line.\n"[..],
        false,
    )
    .expect("describe");
    let out = ticket::comments::add_with(resolved, id, "desc", "L1-C1", "L1-C4", None, text)
        .expect("comment add");
    out.data["id"].as_str().expect("cid").to_string()
}

fn asset(resolved: &mut ResolvedProject, id: &str, name: &str) -> String {
    let out = ticket::assets::add_with(resolved, id, Cursor::new(b"one"), name, None).unwrap();
    out.data["asset"]["id"]
        .as_str()
        .or(out.data["id"].as_str())
        .unwrap_or_else(|| panic!("no asset id: {}", out.data))
        .to_string()
}

fn delete(resolved: &mut ResolvedProject, id: &str, purge: bool) {
    let mut no = || Ok(String::new());
    delete_with(resolved, id, purge, purge, false, &mut no).expect("delete");
}

fn set_doc_log(sb: &Sandbox, text: &str) {
    let path = sb.root().join(LOG);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A document's log line. Stamped in 2020: older than all else.
fn doc_line(second: u32, id: &str, by: &str, op: Op) -> String {
    let at = format!("2020-01-01T00:00:{second:02}Z");
    Event::new(&at, 0, id, Some(by.to_string()), op).line()
}

fn doc_add(text: &str) -> Op {
    Op::Add {
        path: "docs/SPEC.md".into(),
        from: Anchor { line: 1, char: 1 },
        to: Anchor { line: 1, char: 5 },
        src: "Spec".into(),
        text: text.into(),
    }
}

fn database(sb: &Sandbox) -> rusqlite::Connection {
    rusqlite::Connection::open(sb.root().join(".ticket/ticket.db")).unwrap()
}

#[test]
fn every_kind_gives_exactly_its_entries() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    now_as(&mut resolved, "Ada");
    let id = new_ticket(&mut resolved, "Talked about");
    now_as(&mut resolved, AGENT);
    let doing = TicketStatus::Doing;
    move_reasoned_with(&mut resolved, &id, doing, None, Some("picked up")).unwrap();
    now_as(&mut resolved, AGENT);
    move_reasoned_with(&mut resolved, &id, doing, None, Some("really")).unwrap();
    let qid = question(&mut resolved, &id, "Which\nway?");
    now_as(&mut resolved, "Ada");
    ticket::questions::approve_with(&mut resolved, &id, &qid, 2).unwrap();
    now_as(&mut resolved, "Ada");
    ticket::questions::answer_with(&mut resolved, &id, &qid, "Because.").unwrap();
    now_as(&mut resolved, AGENT);
    ticket::questions::resolve_with(&mut resolved, &id, &qid).unwrap();
    now_as(&mut resolved, "Ada");
    let cid = comment(&mut resolved, &id, &format!("No.\n{}", "x".repeat(200)));
    now_as(&mut resolved, AGENT);
    ticket::comments::set_status_with(&mut resolved, &id, &cid, false).unwrap();
    now_as(&mut resolved, "Ada");
    let aid = asset(&mut resolved, &id, "plan.txt");
    now_as(&mut resolved, AGENT);
    let new_bytes = Cursor::new(b"two");
    ticket::assets::replace_with(&mut resolved, &id, &aid, new_bytes, None).unwrap();
    set_doc_log(
        &sb,
        &format!(
            "{}{}",
            doc_line(1, "c-7k2m9xq", "Ada", doc_add("Why?")),
            doc_line(
                2,
                "c-7k2m9xq",
                AGENT,
                Op::Close {
                    note: Some("Said.".into())
                }
            ),
        ),
    );

    let mut found = rows(&resolved);
    for row in &mut found {
        let row = row.as_object_mut().unwrap();
        row.remove("at").unwrap();
        // The ticket's are the same on every entry that has one.
        if row["kind"] != "doc-comment" {
            assert_eq!(row.remove("ticket").unwrap(), id);
            assert_eq!(row.remove("title").unwrap(), "Talked about");
        }
    }
    let long = format!("No. {}…", "x".repeat(156));
    let spec = "docs/SPEC.md";
    assert_eq!(
        json!(found),
        json!([
            { "kind": "asset", "actor": AGENT, "entity": aid, "op": "asset.replace", "text": "plan.txt" },
            { "kind": "asset", "actor": "Ada", "entity": aid, "op": "asset.add", "text": "plan.txt" },
            { "kind": "comment-closed", "actor": AGENT, "entity": cid, "op": "comment.close", "text": long },
            { "kind": "comment", "actor": "Ada", "entity": cid, "op": "comment.add", "text": long },
            { "kind": "resolved", "actor": AGENT, "entity": qid, "op": "question.resolve", "text": "Which way?" },
            { "kind": "answered", "actor": "Ada", "entity": qid, "op": "question.answer", "text": "Which way?", "note": "Because." },
            { "kind": "answered", "actor": "Ada", "entity": qid, "op": "question.approve", "text": "Which way?", "note": "That" },
            { "kind": "question", "actor": AGENT, "entity": qid, "op": "question.add", "text": "Which way?" },
            { "kind": "moved", "actor": AGENT, "from": "todo", "to": "doing", "note": "picked up\nreally" },
            { "kind": "created", "actor": "Ada" },
            { "kind": "doc-comment", "actor": AGENT, "entity": spec, "op": "comment.close", "text": "Why?", "note": "Said." },
            { "kind": "doc-comment", "actor": "Ada", "entity": spec, "op": "comment.add", "text": "Why?" },
        ])
    );

    // One kind is that kind's entries; two are both's, in the one order.
    let all = rows(&resolved);
    for kind in Kind::ALL {
        let want: Vec<Value> = all
            .iter()
            .filter(|row| row["kind"] == kind.as_str())
            .cloned()
            .collect();
        assert!(!want.is_empty(), "{kind:?}");
        assert_eq!(rows_of(&resolved, &of(&[kind])), want, "{kind:?}");
    }
    let two = rows_of(&resolved, &of(&[Kind::Created, Kind::Comment]));
    assert_eq!(kinds(&two), ["comment", "created"]);
}

#[test]
fn an_option_is_named_as_it_was_when_it_was_approved() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "T");
    let qid = question(&mut resolved, &id, "Before?");
    advance_for_tests(1);
    ticket::questions::approve_with(&mut resolved, &id, &qid, 1).unwrap();
    advance_for_tests(1);
    let body = json!({ "question": "After?", "suggestions": [{ "text": "Other" }] });
    ticket::questions::edit_with(
        &mut resolved,
        &id,
        &qid,
        &body.to_string(),
        LocalFiles::Disabled,
    )
    .expect("edit");
    let found = rows_of(&resolved, &of(&[Kind::Answered]));
    assert_eq!(found[0]["note"], "This");
    assert_eq!(found[0]["text"], "After?", "the question as it is now");
}

#[test]
fn filters_are_by_ticket_kind_and_actor() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    now_as(&mut resolved, "Ada");
    let one = new_ticket(&mut resolved, "One");
    let two = new_ticket(&mut resolved, "Two");
    now_as(&mut resolved, AGENT);
    move_with(&mut resolved, &one, TicketStatus::Doing).unwrap();
    question(&mut resolved, &two, "Which?");
    asset(&mut resolved, &two, "a.txt");
    now_as(&mut resolved, "agent:other");
    move_with(&mut resolved, &two, TicketStatus::Doing).unwrap();
    set_doc_log(&sb, &doc_line(1, "c-7k2m9xq", AGENT, doc_add("Why?")));

    let of_ticket = |id: &str| ActivityQuery {
        ticket: Some(id.to_string()),
        ..ActivityQuery::default()
    };
    let found = rows_of(&resolved, &of_ticket(&one));
    assert_eq!(kinds(&found), ["moved", "created"]);
    // Any case of an id, as everywhere.
    assert_eq!(rows_of(&resolved, &of_ticket(&one.to_lowercase())), found);
    let err = activity_with(&resolved, &of_ticket("PRJ-zzzz")).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);

    // Every log and the histories are filtered.
    assert_eq!(
        kinds(&rows_of(&resolved, &by("Ada"))),
        ["created", "created"]
    );
    let claude = rows_of(&resolved, &by(AGENT));
    let claude = kinds_sorted(&claude);
    assert_eq!(claude, ["asset", "doc-comment", "moved", "question"]);
    let agents = rows_of(&resolved, &by("agent:"));
    let agents = kinds_sorted(&agents);
    assert_eq!(
        agents,
        ["asset", "doc-comment", "moved", "moved", "question"]
    );
    // A prefix is nobody.
    assert!(rows_of(&resolved, &by("agent:claude")).is_empty());
    let mut both = by("agent:");
    both.kinds = vec![Kind::Moved];
    both.ticket = Some(two.clone());
    assert_eq!(rows_of(&resolved, &both).len(), 1);
    assert!(ActorFilter::parse("").is_err());
}

fn kinds_sorted(rows: &[Value]) -> Vec<&str> {
    let mut kinds = kinds(rows);
    kinds.sort_unstable();
    kinds
}

/// Walk the feed in pages of `limit`.
fn walk(resolved: &ResolvedProject, limit: usize) -> Vec<Value> {
    let mut out = Vec::new();
    let mut query = ActivityQuery {
        limit: Some(limit),
        ..ActivityQuery::default()
    };
    loop {
        let page = list(resolved, &query);
        let rows = page["rows"].as_array().unwrap();
        assert!(rows.len() <= limit);
        out.extend(rows.iter().cloned());
        assert!(out.len() < 1000, "the walk does not end");
        match page["next"].as_str() {
            None => return out,
            Some(next) => query.after = Some(Position::parse(next).expect("cursor")),
        }
    }
}

#[test]
fn pages_give_what_one_page_gives_whatever_ties() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    for title in ["One", "Two", "Three"] {
        let id = new_ticket(&mut resolved, title);
        move_with(&mut resolved, &id, TicketStatus::Doing).unwrap();
        move_with(&mut resolved, &id, TicketStatus::Todo).unwrap();
        move_with(&mut resolved, &id, TicketStatus::Doing).unwrap();
        let qid = question(&mut resolved, &id, "Which?");
        ticket::questions::approve_with(&mut resolved, &id, &qid, 1).unwrap();
        ticket::questions::approve_with(&mut resolved, &id, &qid, 2).unwrap();
        ticket::questions::resolve_with(&mut resolved, &id, &qid).unwrap();
        asset(&mut resolved, &id, "a.txt");
        asset(&mut resolved, &id, "b.txt");
        comment(&mut resolved, &id, "Hm.");
    }
    set_doc_log(
        &sb,
        &[
            doc_line(1, "c-7k2m9xq", "Ada", doc_add("One")),
            doc_line(1, "c-8k2m9xq", "Ada", doc_add("Two")),
        ]
        .concat(),
    );
    // All of the database in one second.
    let at = now_utc();
    let db = database(&sb);
    for log in ["discussion_events", "asset_events"] {
        db.execute(&format!("UPDATE {log} SET at = ?1"), [&at])
            .unwrap();
    }
    db.execute("UPDATE tickets SET created_at = ?1", [&at])
        .unwrap();
    let mut histories = db
        .prepare("SELECT id, status_history FROM tickets")
        .unwrap();
    let found: Vec<(String, String)> = histories
        .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for (id, history) in found {
        let tied: Vec<String> = history
            .split(' ')
            .map(|token| format!("{}@{at}", token.split('@').next().unwrap()))
            .collect();
        let set = "UPDATE tickets SET status_history = ?1 WHERE id = ?2";
        db.execute(set, [&tied.join(" "), &id]).unwrap();
    }

    let all = rows(&resolved);
    assert_eq!(all.len(), 3 * (4 + 4 + 2 + 1) + 2);
    assert_eq!(
        list(&resolved, &ActivityQuery::default())["next"],
        Value::Null
    );
    for limit in [1, 2, 7, all.len()] {
        assert_eq!(walk(&resolved, limit), all, "pages of {limit}");
    }
    // Newest first within a second too: each ticket's creation is its last,
    // its moves go backwards, and a question comes before its answers.
    for chunk in all[..33].chunks(11) {
        assert_eq!(
            kinds(chunk),
            [
                "asset", "asset", "comment", "resolved", "answered", "answered", "question",
                "moved", "moved", "moved", "created"
            ]
        );
        let to = |index: usize| chunk[index]["to"].as_str().unwrap();
        assert_eq!([to(7), to(8), to(9)], ["doing", "todo", "doing"]);
        assert!(chunk.iter().all(|row| row["ticket"] == chunk[0]["ticket"]));
    }

    // What comes in later is before the cursor: the walk neither repeats
    // nor skips.
    let mut query = ActivityQuery {
        limit: Some(10),
        ..ActivityQuery::default()
    };
    let first = list(&resolved, &query);
    advance_for_tests(60);
    new_ticket(&mut resolved, "Later");
    query.after = Some(Position::parse(first["next"].as_str().unwrap()).unwrap());
    assert_eq!(list(&resolved, &query)["rows"], json!(all[10..20]));
}

#[test]
fn a_limit_and_a_cursor_are_checked() {
    let sb = Sandbox::new();
    let resolved = sb.resolved();
    for limit in [0, 501] {
        let query = ActivityQuery {
            limit: Some(limit),
            ..ActivityQuery::default()
        };
        let err = activity_with(&resolved, &query).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{limit}");
    }
    for cursor in ["", "7", "zz", "é", "7b7d", "2026-11-25T10:00:00Z"] {
        assert!(Position::parse(cursor).is_err(), "{cursor:?}");
    }
    assert!(Kind::parse("doing").is_err());
}

#[test]
fn a_deleted_ticket_keeps_its_entries_and_a_purged_one_has_none() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Going");
    let other = new_ticket(&mut resolved, "Staying");
    for id in [&id, &other] {
        move_with(&mut resolved, id, TicketStatus::Doing).unwrap();
        question(&mut resolved, id, "Which?");
        comment(&mut resolved, id, "Hm.");
        asset(&mut resolved, id, "a.txt");
    }
    let before = rows(&resolved).len();
    delete(&mut resolved, &id, false);
    let found = rows(&resolved);
    assert_eq!(found.len(), before);
    for row in &found {
        let deleted = row.get("deleted").is_some();
        assert_eq!(deleted, row["ticket"] == id.as_str());
    }
    let alone = ActivityQuery {
        ticket: Some(id.clone()),
        ..ActivityQuery::default()
    };
    assert_eq!(rows_of(&resolved, &alone).len(), before / 2);

    delete(&mut resolved, &id, true);
    let found = rows(&resolved);
    assert_eq!(found.len(), before / 2);
    assert!(found.iter().all(|row| row["ticket"] == other.as_str()));
}

#[test]
fn a_removed_comment_keeps_its_entry_without_its_text() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "T");
    let cid = comment(&mut resolved, &id, "A secret.");
    ticket::comments::remove_with(&mut resolved, &id, &cid).unwrap();
    let aid = asset(&mut resolved, &id, "a.txt");
    ticket::assets::remove_with(&mut resolved, &id, &aid).unwrap();
    set_doc_log(
        &sb,
        &format!(
            "{}{}",
            doc_line(1, "c-7k2m9xq", "Ada", doc_add("A secret.")),
            doc_line(2, "c-7k2m9xq", "Ada", Op::Remove),
        ),
    );
    let found = rows_of(
        &resolved,
        &of(&[Kind::Comment, Kind::Asset, Kind::DocComment]),
    );
    assert_eq!(found.len(), 3);
    assert!(found.iter().all(|row| row["removed"] == true), "{found:?}");
    assert!(!json!(found).to_string().contains("secret"));
    assert_eq!(found[0]["text"], "a.txt");
}

#[test]
fn a_ticket_without_a_recorded_history_has_a_creation_only() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    now_as(&mut resolved, "Ada");
    let id = new_ticket(&mut resolved, "Legacy");
    move_with(&mut resolved, &id, TicketStatus::Doing).unwrap();
    // A ticket from before TCK-0118.
    let legacy = "UPDATE tickets SET status_history = NULL";
    database(&sb).execute(legacy, ()).unwrap();
    let found = rows(&resolved);
    assert_eq!(kinds(&found), ["created"]);
    assert!(found[0].get("actor").is_none(), "nobody is recorded");
    // Its first recorded move seeds the history with the status it left.
    advance_for_tests(5);
    move_with(&mut resolved, &id, TicketStatus::Done).unwrap();
    let found = rows(&resolved);
    assert_eq!(kinds(&found), ["moved", "created"]);
    assert_eq!(
        (&found[0]["from"], &found[0]["to"]),
        (&json!("doing"), &json!("done"))
    );
}

#[test]
fn a_broken_document_log_hides_its_entries_only() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    new_ticket(&mut resolved, "T");
    set_doc_log(&sb, "not a log\n");
    let out = activity_with(&resolved, &ActivityQuery::default()).expect("activity");
    assert_eq!(kinds(out.data["rows"].as_array().unwrap()), ["created"]);
    assert_eq!(out.notes.len(), 1);
    assert!(out.notes[0].contains("comments.jsonl"), "{:?}", out.notes);
}
