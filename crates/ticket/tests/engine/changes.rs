//! TCK-sscm: what changed since a point — every fact from each of the three
//! points (a commit, a date, the mark), and what must not be lost or shown.
//! Pins the `changes*.md` goldens.

use crate::common;
use common::{check_or_bless, commit_all, git, new_ticket, pull, require_git, Sandbox, TwoClones};

use serde_json::{json, Value};

use ticket::changes::{changes_with, panel_with, seen_with};
use ticket::clock::{advance_for_tests, now_utc};
use ticket::error::ErrorKind;
use ticket::model::TicketStatus;
use ticket::project::resolution::ResolvedProject;
use ticket::questions::{add_with as ask, answer_with, approve_with, unanswer_with, LocalFiles};
use ticket::store::{ContentTarget, QuestionFilter};
use ticket::sync::sync_with;
use ticket::task::{delete_with, move_reasoned_with, move_with, restore_with, update_with};

const GROUPS: [&str; 9] = [
    "created",
    "closed",
    "moved",
    "retitled",
    "deleted",
    "restored",
    "questions",
    "answered",
    "comments",
];

fn since(resolved: &ResolvedProject, point: &str) -> Value {
    changes_with(resolved, point, false).expect(point).data
}

fn mark(resolved: &ResolvedProject) {
    changes_with(resolved, "last", true).expect("mark");
}

/// The ids of a group's rows, sorted.
fn ids(data: &Value, group: &str) -> Vec<String> {
    let mut ids: Vec<String> = data[group]
        .as_array()
        .unwrap_or_else(|| panic!("no {group}: {data}"))
        .iter()
        .map(|row| row["id"].as_str().expect("id").to_string())
        .collect();
    ids.sort();
    ids
}

/// Nothing in any group but `expected`.
fn assert_only(data: &Value, expected: &[(&str, &[&str])]) {
    for group in GROUPS {
        let want: Vec<String> = expected
            .iter()
            .filter(|(name, _)| *name == group)
            .flat_map(|(_, ids)| ids.iter().map(ToString::to_string))
            .collect();
        if data[group].is_null() {
            assert!(want.is_empty(), "{group} is not known: {data}");
            continue;
        }
        assert_eq!(ids(data, group), want, "{group}: {data}");
    }
}

fn retitle(resolved: &mut ResolvedProject, id: &str, title: &str) {
    let patch = json!({ "title": title }).to_string();
    update_with(resolved, id, patch.as_bytes()).expect("retitle");
}

fn delete(resolved: &mut ResolvedProject, id: &str, purge: bool) {
    let mut no = || Ok(String::new());
    delete_with(resolved, id, purge, purge, false, &mut no).expect("delete");
}

fn question(resolved: &mut ResolvedProject, id: &str, text: &str) -> String {
    let stdin = json!({
        "question": text,
        "suggestions": [{ "text": "This" }, { "text": "That" }],
    })
    .to_string();
    ask(resolved, id, &stdin, LocalFiles::Disabled).expect("ask");
    resolved
        .store
        .list_questions(id, &QuestionFilter::default())
        .unwrap()
        .into_iter()
        .find(|view| view.question.question == text)
        .expect("the question")
        .question
        .id
}

fn comment(resolved: &mut ResolvedProject, id: &str, text: &str) -> String {
    let out = ticket::comments::add_with(resolved, id, "desc", "L1-C1", "L1-C4", None, text)
        .expect("comment add");
    out.data["id"].as_str().expect("cid").to_string()
}

fn describe(resolved: &mut ResolvedProject, id: &str) {
    ticket::task::content_with(
        resolved,
        id,
        ContentTarget::Desc,
        ticket::task::ContentOp::Set,
        &b"One line.\n"[..],
        false,
    )
    .expect("describe");
}

/// A git project with the mirror committed, then one of every change.
struct Busy {
    sb: Sandbox,
    resolved: ResolvedProject,
    /// When the point was.
    at: String,
    moved: String,
    closed: String,
    retitled: String,
    deleted: String,
    purged: String,
    restored: String,
    talk: String,
    created: String,
    old_qid: String,
    new_qid: String,
    cid: String,
}

fn busy() -> Busy {
    let sb = Sandbox::builder().git().build();
    let mut resolved = sb.resolved();
    let mut t = |title: &str| new_ticket(&mut resolved, title);
    let (moved, closed, retitled) = (t("Moved"), t("Closed"), t("Old title"));
    let (deleted, purged, restored, talk) = (t("Deleted"), t("Purged"), t("Restored"), t("Talk"));
    t("Untouched");
    describe(&mut resolved, &talk);
    let old_qid = question(&mut resolved, &talk, "Asked before?");
    comment(&mut resolved, &talk, "Said before.");
    delete(&mut resolved, &restored, false);
    commit_all(sb.root(), "before");
    advance_for_tests(10);
    mark(&resolved);
    let at = now_utc();

    advance_for_tests(10);
    move_reasoned_with(
        &mut resolved,
        &moved,
        TicketStatus::Doing,
        None,
        Some("starting now"),
    )
    .unwrap();
    move_with(&mut resolved, &closed, TicketStatus::Doing).unwrap();
    advance_for_tests(1);
    move_reasoned_with(
        &mut resolved,
        &closed,
        TicketStatus::Done,
        None,
        Some("all shipped"),
    )
    .unwrap();
    retitle(&mut resolved, &retitled, "New title");
    delete(&mut resolved, &deleted, false);
    advance_for_tests(1);
    delete(&mut resolved, &purged, true);
    restore_with(&mut resolved, &restored).unwrap();
    let new_qid = question(&mut resolved, &talk, "Asked since?");
    answer_with(&mut resolved, &talk, &old_qid, "Yes, do.").unwrap();
    let cid = comment(&mut resolved, &talk, "Said since.");
    let created = new_ticket(&mut resolved, "Created");
    // Came and went.
    let gone = new_ticket(&mut resolved, "Gone");
    delete(&mut resolved, &gone, false);
    Busy {
        sb,
        resolved,
        at,
        moved,
        closed,
        retitled,
        deleted,
        purged,
        restored,
        talk,
        created,
        old_qid,
        new_qid,
        cid,
    }
}

fn row<'d>(data: &'d Value, group: &str, id: &str) -> &'d Value {
    data[group]
        .as_array()
        .expect(group)
        .iter()
        .find(|row| row["id"] == id)
        .unwrap_or_else(|| panic!("{id} not in {group}: {data}"))
}

#[test]
fn a_commit_and_the_mark_give_every_fact() {
    if !require_git() {
        return;
    }
    let b = busy();
    let mut gone = vec![b.deleted.as_str(), b.purged.as_str()];
    gone.sort_unstable();
    for point in ["HEAD", "last"] {
        let data = since(&b.resolved, point);
        assert_only(
            &data,
            &[
                ("created", &[&b.created]),
                ("closed", &[&b.closed]),
                ("moved", &[&b.moved]),
                ("retitled", &[&b.retitled]),
                ("deleted", &gone),
                ("restored", &[&b.restored]),
                ("questions", &[&b.new_qid]),
                ("answered", &[&b.old_qid]),
                ("comments", &[&b.cid]),
            ],
        );
        assert_eq!(data["total"], 10, "{point}");
        let moved = row(&data, "moved", &b.moved);
        assert_eq!(
            (&moved["from"], &moved["to"]),
            (&json!("todo"), &json!("doing"))
        );
        assert_eq!(moved["steps"][0]["reasons"], json!(["starting now"]));
        let closed = row(&data, "closed", &b.closed);
        assert_eq!(
            (&closed["from"], &closed["to"]),
            (&json!("todo"), &json!("done"))
        );
        assert_eq!(closed["steps"].as_array().unwrap().len(), 2);
        assert_eq!(closed["steps"][1]["reasons"], json!(["all shipped"]));
        let retitled = row(&data, "retitled", &b.retitled);
        assert_eq!(
            (&retitled["from"], &retitled["to"]),
            (&json!("Old title"), &json!("New title"))
        );
        assert_eq!(row(&data, "deleted", &b.deleted)["purged"], false);
        let purged = row(&data, "deleted", &b.purged);
        assert_eq!(
            (&purged["purged"], &purged["title"]),
            (&json!(true), &json!("Purged"))
        );
        let answered = row(&data, "answered", &b.old_qid);
        assert_eq!(answered["answer"], "Yes, do.");
        assert_eq!(answered["ticket"], b.talk.as_str());
        assert_eq!(
            row(&data, "questions", &b.new_qid)["question"],
            "Asked since?"
        );
        assert_eq!(row(&data, "comments", &b.cid)["text"], "Said since.");
    }
    assert_eq!(since(&b.resolved, "HEAD")["since"]["kind"], "ref");
}

#[test]
fn a_date_gives_what_is_stamped_since() {
    if !require_git() {
        return;
    }
    let b = busy();
    let data = since(&b.resolved, &b.at);
    // Nothing dates a new title or a restore.
    assert!(data["retitled"].is_null(), "{data}");
    let mut gone = vec![b.deleted.as_str(), b.purged.as_str()];
    gone.sort_unstable();
    assert_only(
        &data,
        &[
            ("created", &[&b.created]),
            ("closed", &[&b.closed]),
            ("moved", &[&b.moved]),
            ("deleted", &gone),
            ("questions", &[&b.new_qid]),
            ("answered", &[&b.old_qid]),
            ("comments", &[&b.cid]),
        ],
    );
    assert_eq!(row(&data, "closed", &b.closed)["from"], "todo");
    // A purged ticket left nothing but its id.
    let purged = row(&data, "deleted", &b.purged);
    assert_eq!(purged["purged"], true);
    assert!(purged.get("title").is_none(), "{purged}");

    // Nothing since now; a point before everything has it all as created.
    advance_for_tests(100);
    assert_eq!(since(&b.resolved, &now_utc())["total"], 0);
    let all = since(&b.resolved, "2020-01-01");
    assert_eq!(all["created"].as_array().unwrap().len(), 7, "{all}");
}

/// The output with stable ids and times.
fn golden(b: &Busy, markdown: &str) -> String {
    let mut text = markdown.to_string();
    for (id, name) in [
        (&b.moved, "PRJ-moved"),
        (&b.closed, "PRJ-closed"),
        (&b.retitled, "PRJ-retitled"),
        (&b.deleted, "PRJ-deleted"),
        (&b.purged, "PRJ-purged"),
        (&b.restored, "PRJ-restored"),
        (&b.talk, "PRJ-talk"),
        (&b.created, "PRJ-created"),
        (&b.old_qid, "q-old"),
        (&b.new_qid, "q-new"),
        (&b.cid, "c-new"),
    ] {
        text = text.replace(id.as_str(), name);
    }
    // `YYYY-MM-DD HH:MM`
    let is_time = |text: &[u8]| {
        text.iter().zip(b"0000-00-00 00:00").all(|(have, want)| {
            if *want == b'0' {
                have.is_ascii_digit()
            } else {
                have == want
            }
        })
    };
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(c) = rest.chars().next() {
        let time = rest.as_bytes().get(..16).filter(|bytes| is_time(bytes));
        match time {
            Some(_) => out.push_str("<TIME>"),
            None => out.push(c),
        }
        rest = &rest[time.map_or(c.len_utf8(), <[u8]>::len)..];
    }
    out
}

#[test]
fn the_markdown_is_pinned() {
    if !require_git() {
        return;
    }
    let b = busy();
    for (point, file) in [("last", "changes.md"), (b.at.as_str(), "changes-date.md")] {
        let out = changes_with(&b.resolved, point, false).unwrap();
        check_or_bless(file, &golden(&b, &out.markdown));
    }
    // A commit differs from the mark in its first line only.
    let of = |point: &str| changes_with(&b.resolved, point, false).unwrap().markdown;
    let (commit, marked) = (of("HEAD"), of("last"));
    let hash = git(b.sb.root(), &["rev-parse", "HEAD"]);
    let (first, rest) = commit.split_once('\n').unwrap();
    assert!(
        first.starts_with(&format!("# Changes since HEAD ({} · ", &hash[..8])),
        "{first}"
    );
    assert_eq!(rest, marked.split_once('\n').unwrap().1);

    let out = changes_with(&b.resolved, "last", true).unwrap();
    assert!(out.markdown.contains("\n\nmarked "), "{}", out.markdown);
    let out = changes_with(&b.resolved, "last", true).unwrap();
    check_or_bless("changes-none.md", &golden(&b, &out.markdown));
    let sb = Sandbox::new();
    let out = changes_with(&sb.resolved(), "last", false).unwrap();
    check_or_bless("changes-no-mark.md", &golden(&b, &out.markdown));
}

#[test]
fn every_group_is_newest_first() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    mark(&resolved);
    let mut order = Vec::new();
    for title in ["One", "Two", "Three"] {
        advance_for_tests(5);
        order.insert(0, new_ticket(&mut resolved, title));
    }
    let shown: Vec<Value> = since(&resolved, "last")["created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].clone())
        .collect();
    assert_eq!(shown, order);
}

// --- a commit -----------------------------------------------------------------------

#[test]
fn a_commit_is_compared_by_content_not_by_time() {
    if !require_git() {
        return;
    }
    let sb = Sandbox::builder().git().build();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Probe");
    commit_all(sb.root(), "one");
    // Written before the next commit, but not in it.
    move_with(&mut resolved, &id, TicketStatus::Doing).unwrap();
    git(sb.root(), &["commit", "-q", "--allow-empty", "-m", "two"]);
    let data = since(&resolved, "HEAD");
    assert_only(&data, &[("moved", &[&id])]);
    commit_all(sb.root(), "three");
    assert_eq!(since(&resolved, "HEAD")["total"], 0);
    assert_only(&since(&resolved, "HEAD~1"), &[("moved", &[&id])]);
    // A tag, a branch and a short hash name commits too.
    git(sb.root(), &["tag", "v1", "HEAD~2"]);
    let hash = git(sb.root(), &["rev-parse", "--short", "HEAD~2"]);
    for point in ["v1", hash.trim(), "HEAD~2"] {
        assert_only(&since(&resolved, point), &[("moved", &[&id])]);
    }
}

#[test]
fn a_project_below_the_repository_root_reads_its_own_mirror() {
    if !require_git() {
        return;
    }
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Probe");
    let top = sb.world().root().to_path_buf();
    git(&top, &["init", "-q", "-b", "main"]);
    let rel = sb
        .task_dir()
        .strip_prefix(&top)
        .expect("below")
        .to_path_buf();
    git(&top, &["add", rel.to_str().unwrap()]);
    git(&top, &["commit", "-q", "-m", "tickets"]);
    assert_eq!(since(&resolved, "HEAD")["total"], 0);
    retitle(&mut resolved, &id, "Renamed");
    assert_only(&since(&resolved, "HEAD"), &[("retitled", &[&id])]);
}

#[test]
fn a_bad_point_is_invalid_and_says_what_to_give() {
    if !require_git() {
        return;
    }
    let sb = Sandbox::builder().git().build();
    let mut resolved = sb.resolved();
    new_ticket(&mut resolved, "Probe");
    commit_all(sb.root(), "one");
    for point in [
        "nope",
        "HEAD~9",
        "^HEAD",
        "HEAD..HEAD",
        "--all",
        "2026-02-30",
    ] {
        let err = changes_with(&resolved, point, true).expect_err(point);
        assert_eq!(err.kind, ErrorKind::Invalid, "{point}: {}", err.message);
        assert!(
            err.message.contains(&format!("{point:?}")),
            "{}",
            err.message
        );
        assert!(err.message.contains("give `last`"), "{}", err.message);
    }
    assert!(resolved.store.change_mark("actor:").unwrap().is_none());
}

#[test]
fn a_commit_without_the_mirror_is_refused() {
    if !require_git() {
        return;
    }
    let sb = Sandbox::builder().git().build();
    let mut resolved = sb.resolved();
    // Before the first ticket, an empty mirror is the truth.
    git(sb.root(), &["commit", "-q", "--allow-empty", "-m", "empty"]);
    advance_for_tests(100);
    let id = new_ticket(&mut resolved, "Probe");
    assert_only(&since(&resolved, "HEAD"), &[("created", &[&id])]);
    // With older tickets it means that the mirror is not committed.
    rusqlite::Connection::open(sb.root().join(".ticket/ticket.db"))
        .unwrap()
        .execute("UPDATE tickets SET created_at = '2020-01-01T00:00:00Z'", ())
        .unwrap();
    let err = changes_with(&resolved, "HEAD", false).expect_err("no mirror");
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message.contains("is the mirror committed?"),
        "{}",
        err.message
    );
    assert!(err.message.contains("--since 20"), "{}", err.message);
}

// --- the mark -----------------------------------------------------------------------

#[test]
fn only_a_mark_moves_the_mark() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Probe");
    let out = changes_with(&resolved, "last", false).unwrap();
    assert!(out.markdown.contains("no mark yet"), "{}", out.markdown);
    assert_eq!(out.data["total"], 0);
    mark(&resolved);
    assert_eq!(since(&resolved, "last")["total"], 0);
    // The same second as the mark.
    move_with(&mut resolved, &id, TicketStatus::Doing).unwrap();
    for _ in 0..2 {
        assert_only(&since(&resolved, "last"), &[("moved", &[&id])]);
    }
    // Marking shows what it marks.
    let out = changes_with(&resolved, "last", true).unwrap();
    assert_only(&out.data, &[("moved", &[&id])]);
    assert!(out.data["marked"].is_string());
    assert_eq!(since(&resolved, "last")["total"], 0);
    // With another point too.
    new_ticket(&mut resolved, "Another");
    changes_with(&resolved, "2020-01-01", true).unwrap();
    assert_eq!(since(&resolved, "last")["total"], 0);
}

#[test]
fn an_older_change_that_arrives_after_the_mark_is_new() {
    if !require_git() {
        return;
    }
    let mut c = TwoClones::builder().titles(&["Shared"]).build();
    let id = c.ids[0].clone();
    advance_for_tests(5);
    move_with(&mut c.a, &id, TicketStatus::Doing).unwrap();
    commit_all(&c.a_path, "a: doing");
    advance_for_tests(60);
    mark(&c.b);
    panel_with(&c.b).unwrap();
    advance_for_tests(5);
    assert!(!pull(&c.b_path));
    sync_with(&c.b, false, false, false).expect("sync");
    assert_only(&since(&c.b, "last"), &[("moved", &[&id])]);
    assert_only(&panel_with(&c.b).unwrap().data, &[("moved", &[&id])]);
}

#[test]
fn what_was_taken_back_is_not_a_change() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Probe");
    describe(&mut resolved, &id);
    let qid = question(&mut resolved, &id, "Which?");
    mark(&resolved);
    advance_for_tests(2);
    answer_with(&mut resolved, &id, &qid, "This.").unwrap();
    let cid = comment(&mut resolved, &id, "Hm.");
    assert_only(
        &since(&resolved, "last"),
        &[("answered", &[&qid]), ("comments", &[&cid])],
    );
    advance_for_tests(2);
    unanswer_with(&mut resolved, &id, &qid).unwrap();
    ticket::comments::remove_with(&mut resolved, &id, &cid).unwrap();
    assert_only(&since(&resolved, "last"), &[]);
    // An approved option is an answer.
    advance_for_tests(2);
    approve_with(&mut resolved, &id, &qid, 2).unwrap();
    let data = since(&resolved, "last");
    assert_eq!(row(&data, "answered", &qid)["approved"], json!(["That"]));
}

// --- the web panel ------------------------------------------------------------------

#[test]
fn the_panel_is_seen_only_as_it_was_shown() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Probe");
    // The first look starts the record, apart from the CLI's.
    let first = panel_with(&resolved).unwrap().data;
    assert_eq!(first["total"], 0);
    assert!(resolved.store.change_mark("actor:").unwrap().is_none());
    move_with(&mut resolved, &id, TicketStatus::Doing).unwrap();
    let shown = panel_with(&resolved).unwrap().data;
    assert_only(&shown, &[("moved", &[&id])]);
    assert_eq!(shown["since"], first["since"], "looking moves nothing");
    // Something comes in before the click.
    let late = new_ticket(&mut resolved, "Late");
    let token = shown["token"].as_str().unwrap();
    let err = seen_with(&resolved, token).expect_err("stale");
    assert_eq!(err.kind, ErrorKind::Conflict);
    let again = panel_with(&resolved).unwrap().data;
    assert_only(&again, &[("created", &[&late]), ("moved", &[&id])]);
    assert_eq!(err.details["token"], again["token"]);
    seen_with(&resolved, again["token"].as_str().unwrap()).unwrap();
    assert_eq!(panel_with(&resolved).unwrap().data["total"], 0);
}
