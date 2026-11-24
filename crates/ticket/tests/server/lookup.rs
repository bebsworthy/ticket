//! TCK-9hkw: `GET /api/lookup` — tickets and questions by the ids in a
//! text, in every project. What counts as an id is `lookup`'s unit tests;
//! the strict query is `api::errors`, the request boundary `guard`.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::common;
use common::api::dump_db_raw;
use common::serve::{http_get, ServeOpts, ServeProcess, Server};
use common::World;
use fs2::FileExt;
use serde_json::{json, Value};

const GENEROUS: Duration = Duration::from_secs(60);

fn encode(text: &str) -> String {
    text.bytes().map(|byte| format!("%{byte:02X}")).collect()
}

/// The answer for `text` on the page of `project`. A machine too loaded to
/// read a healthy project in time is asked again (`HUNG` never answers, on
/// purpose).
fn lookup(port: u16, text: &str, project: Option<&str>) -> Value {
    let mut path = format!("/api/lookup?q={}", encode(text));
    if let Some(project) = project {
        path.push_str(&format!("&project={project}"));
    }
    let deadline = Instant::now() + GENEROUS;
    loop {
        let reply = http_get(port, &path);
        assert_eq!(reply.status, 200, "{}", reply.body_str());
        assert_eq!(reply.header("cache-control"), "no-store");
        let data = reply.json()["data"].clone();
        let late = data["skipped"]
            .as_array()
            .expect("skipped")
            .iter()
            .any(|skip| {
                let message = skip["error"]["message"].as_str().unwrap_or_default();
                skip["shortcode"] != "HUNG" && message.contains("did not answer")
            });
        if !late {
            return data;
        }
        assert!(Instant::now() < deadline, "{data}");
    }
}

/// `<project>/<id> <match>` per row.
fn rows(port: u16, text: &str, project: Option<&str>) -> Vec<String> {
    let data = lookup(port, text, project);
    assert_eq!(data["skipped"], json!([]), "{data}");
    shown(&data)
}

fn shown(data: &Value) -> Vec<String> {
    let text = |row: &Value, key: &str| row[key].as_str().expect("text").to_string();
    data["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| {
            format!(
                "{}/{} {}",
                text(row, "project"),
                text(row, "id"),
                text(row, "match")
            )
        })
        .collect()
}

fn sql(root: &Path, statement: &str) {
    rusqlite::Connection::open(root.join(".ticket/ticket.db"))
        .expect("open database")
        .execute_batch(statement)
        .unwrap_or_else(|err| panic!("{statement}: {err}"));
}

/// A ticket with an id of our choosing.
fn ticket(root: &Path, id: &str, title: &str, status: &str) {
    sql(
        root,
        &format!(
            "INSERT INTO tickets (id, num, title, status, created_at, modified_at, desc_hash, \
             spec_hash, revision) VALUES ('{id}', (SELECT COUNT(*) + 1 FROM tickets), '{title}', \
             '{status}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', '', '', '')"
        ),
    );
}

fn question(root: &Path, id: &str, ticket: &str, text: &str, status: &str) {
    sql(
        root,
        &format!(
            "INSERT INTO questions (id, ticket, date, status, question) VALUES \
             ('{id}', '{ticket}', '2026-01-01T00:00:00Z', '{status}', '{text}')"
        ),
    );
}

fn alias(root: &Path, old: &str, new: &str) {
    sql(
        root,
        &format!("INSERT INTO ticket_aliases VALUES ('{old}', '{new}', '2026-01-01T00:00:00Z')"),
    );
}

/// TCK and AF with the ids the tests name.
fn server() -> Server {
    let server = Server::spawn(ServeOpts::new("TCK").project("AF", "second"));
    let (tck, af) = (server.root.clone(), server.extra_roots[0].clone());
    ticket(&tck, "TCK-jvaf", "Jump by id", "done");
    ticket(&tck, "TCK-jvb1", "Open one", "todo");
    ticket(&tck, "TCK-s19b", "Reason", "doing");
    ticket(&tck, "TCK-sc5p", "Readiness", "canceled");
    ticket(&tck, "TCK-gone", "Deleted", "todo");
    sql(
        &tck,
        "UPDATE tickets SET deleted_at = '2026-01-02T00:00:00Z' WHERE id = 'TCK-gone'",
    );
    alias(&tck, "TCK-0042", "TCK-s19b");
    question(&tck, "q-ca1cyjb", "TCK-jvaf", "Which form?", "resolved");
    question(&tck, "q-ca1zzzz", "TCK-s19b", "Open?", "open");
    question(&tck, "q-k3v9xyz", "TCK-s19b", "Migrated?", "answered");
    sql(
        &tck,
        "INSERT INTO discussion_aliases VALUES ('TCK-s19b', 'q-000045', 'q-k3v9xyz')",
    );
    ticket(&af, "AF-00krg", "Elsewhere", "todo");
    ticket(&af, "AF-jvaf", "The same suffix", "todo");
    ticket(&af, "AF-jvc2", "Open there", "todo");
    alias(&af, "AF-0042", "AF-00krg");
    question(&af, "q-af00000", "AF-00krg", "There?", "answered");
    sql(
        &af,
        "INSERT INTO discussion_aliases VALUES ('AF-00krg', 'q-000045', 'q-af00000')",
    );
    server
}

/// The table of the ticket, on `/TCK/…`.
#[test]
fn ids_whole_and_partial_in_every_project() {
    let server = server();
    let port = server.port;
    let on_tck = |text: &str| rows(port, text, Some("TCK"));

    let data = lookup(port, "TCK-jvaf", Some("tck"));
    assert_eq!(
        data,
        json!({"rows": [{
            "kind": "ticket", "project": "TCK", "id": "TCK-jvaf", "ticket": null,
            "title": "Jump by id", "status": "done", "match": "exact",
        }], "skipped": []})
    );
    let data = lookup(port, "q-ca1cyjb", Some("TCK"));
    assert_eq!(
        data["rows"],
        json!([{
            "kind": "question", "project": "TCK", "id": "q-ca1cyjb", "ticket": "TCK-jvaf",
            "title": "Which form?", "status": "resolved", "match": "exact",
        }])
    );

    // The whole id first, the current project's before the others'.
    assert_eq!(on_tck("jvaf"), ["TCK/TCK-jvaf exact", "AF/AF-jvaf exact"]);
    assert_eq!(
        rows(port, "jvaf", Some("AF")),
        ["AF/AF-jvaf exact", "TCK/TCK-jvaf exact"]
    );
    assert_eq!(
        rows(port, "jvaf", None),
        ["AF/AF-jvaf exact", "TCK/TCK-jvaf exact"],
        "no current project: what is open first"
    );
    // Parts: open before closed.
    assert_eq!(
        on_tck("TCK-jv"),
        ["TCK/TCK-jvb1 partial", "TCK/TCK-jvaf partial"]
    );
    assert_eq!(on_tck("jva"), ["TCK/TCK-jvaf word", "AF/AF-jvaf word"]);
    assert_eq!(on_tck("tck-JVA"), ["TCK/TCK-jvaf partial"]);
    // Another project, written out.
    assert_eq!(on_tck("AF-00krg"), ["AF/AF-00krg exact"]);
    assert_eq!(on_tck("AF-00"), ["AF/AF-00krg partial"]);
    // Questions.
    assert_eq!(
        on_tck("q-ca1"),
        ["TCK/q-ca1zzzz partial", "TCK/q-ca1cyjb partial"]
    );
    assert_eq!(on_tck("ca1cyjb"), ["TCK/q-ca1cyjb exact"]);
    assert_eq!(on_tck("ca1c"), ["TCK/q-ca1cyjb word"]);
    // Pasted.
    assert_eq!(on_tck("`TCK-jvaf`,"), ["TCK/TCK-jvaf exact"]);
    assert_eq!(
        on_tck("http://127.0.0.1:7878/AF/t/AF-jvaf"),
        ["AF/AF-jvaf exact"]
    );
    assert_eq!(
        on_tck("TCK-s19b, TCK-sc5p q-af00000"),
        [
            "TCK/TCK-s19b exact",
            "TCK/TCK-sc5p exact",
            "AF/q-af00000 exact"
        ],
        "one row each, in the order they were written"
    );
    // Legacy numbers; a bare one is the current project's.
    assert_eq!(on_tck("TCK-0042"), ["TCK/TCK-s19b exact"]);
    assert_eq!(on_tck("tck-42"), ["TCK/TCK-s19b exact"]);
    assert_eq!(on_tck("42"), ["TCK/TCK-s19b exact"]);
    assert_eq!(rows(port, "42", Some("AF")), ["AF/AF-00krg exact"]);
    assert_eq!(
        rows(port, "42", None),
        ["TCK/TCK-s19b exact", "AF/AF-00krg exact"]
    );
    assert_eq!(
        on_tck("q-000045"),
        ["TCK/q-k3v9xyz exact", "AF/q-af00000 exact"]
    );
    assert_eq!(on_tck("/AF/q/q-000045"), ["AF/q-af00000 exact"]);

    // Nothing: unknown, deleted, words.
    for text in [
        "TCK-zzzz", "TCK-gone", "gone", "task", "jump", "", "ZZ-jvaf",
    ] {
        assert!(on_tck(text).is_empty(), "{text}");
    }
    // A page without a project, and one of a project that is none.
    assert_eq!(rows(port, "TCK-s19b", None), ["TCK/TCK-s19b exact"]);
    assert_eq!(rows(port, "TCK-s19b", Some("NOPE")), ["TCK/TCK-s19b exact"]);
}

/// At most 8 partial rows, and 20 in all.
#[test]
fn rows_are_limited() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let ids: Vec<String> = (0..25).map(|n| format!("TCK-ab{n:02}")).collect();
    for (n, id) in ids.iter().enumerate() {
        ticket(&server.root, id, "T", if n < 20 { "done" } else { "todo" });
    }
    let partial = rows(server.port, "TCK-ab", Some("TCK"));
    assert_eq!(partial.len(), 8);
    assert_eq!(partial[0], "TCK/TCK-ab20 partial", "open ones first");
    assert_eq!(partial[5], "TCK/TCK-ab00 partial");
    let all = rows(server.port, &ids.join("\n"), Some("TCK"));
    assert_eq!(all.len(), 20);
    assert_eq!(all[19], "TCK/TCK-ab19 exact");
}

/// A project that cannot be read, or hangs, is skipped and named; nothing
/// is written anywhere, and only the projects the ids can be in are read.
#[cfg(unix)]
#[test]
fn unreadable_projects_are_skipped() {
    let world = World::new();
    let project = |dir: &str, code: &str| {
        let root = world.dir(dir);
        world.cli(&root).run(["init", code]).ok();
        root
    };
    let good = project("good", "GOOD");
    let empty = project("empty", "NODB");
    let hung = project("hung", "HUNG");
    let corrupt = project("corrupt", "BAD");
    ticket(&good, "GOOD-jvaf", "Here", "todo");
    for name in ["ticket.db", "ticket.db-wal", "ticket.db-shm"] {
        let _ = std::fs::remove_file(empty.join(".ticket").join(name));
        let _ = std::fs::remove_file(corrupt.join(".ticket").join(name));
    }
    std::fs::write(corrupt.join(".ticket/ticket.db"), "garbage ".repeat(1000)).expect("corrupt");
    let config = hung.join(".ticket/config.toml");
    std::fs::remove_file(&config).expect("rm config");
    let made = world
        .command("mkfifo")
        .arg(&config)
        .status()
        .expect("mkfifo");
    assert!(made.success());
    let before = dump_db_raw(&good);

    let spa = world.dir("spa");
    std::fs::write(spa.join("index.html"), "<html>spa</html>").expect("spa index");
    let server = ServeProcess::start(&world, world.root(), &spa, &ServeOpts::new("all"));
    let data = lookup(server.port, "jvaf", None);
    assert_eq!(shown(&data), ["GOOD/GOOD-jvaf exact"]);
    let skipped: Vec<(&str, &str)> = data["skipped"]
        .as_array()
        .expect("skipped")
        .iter()
        .map(|skip| {
            (
                skip["shortcode"].as_str().expect("code"),
                skip["error"]["code"].as_str().expect("error"),
            )
        })
        .collect();
    assert_eq!(
        skipped,
        [
            ("NODB", "not-found"),
            ("HUNG", "storage"),
            ("BAD", "storage")
        ]
    );
    // Written out, only its own project is looked at: no skipped ones.
    assert_eq!(
        rows(server.port, "GOOD-jvaf", None),
        ["GOOD/GOOD-jvaf exact"]
    );
    assert_eq!(dump_db_raw(&good), before, "reading wrote nothing");
    assert!(!empty.join(".ticket/ticket.db").exists());
}

/// It waits for no writer: neither the mirror lock nor SQLite's write lock.
#[test]
fn a_busy_project_still_answers() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    ticket(&server.root, "TCK-jvaf", "Busy", "todo");
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(server.root.join(".ticket/ticket.db-mirror.lock"))
        .expect("lock file");
    lock.lock_exclusive().expect("mirror lock");
    let writer =
        rusqlite::Connection::open(server.root.join(".ticket/ticket.db")).expect("database");
    writer
        .execute_batch("BEGIN IMMEDIATE; UPDATE tickets SET title = 'Uncommitted'")
        .expect("write lock");
    let data = lookup(server.port, "TCK-jvaf", Some("TCK"));
    assert_eq!(data["rows"][0]["title"], json!("Busy"));
    writer.execute_batch("ROLLBACK").expect("rollback");
}
