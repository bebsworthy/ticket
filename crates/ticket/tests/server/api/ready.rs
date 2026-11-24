//! TCK-p3gf: readiness on the wire — `?ready=1` on the list, the reasons on
//! rows and on one ticket, the `ready` flag of the history and stream rows —
//! and that the CLI's `--json` of the same cores gains none of it.

use crate::common;
use common::api::{api_server_with_env, ApiServer};
use common::learn::{create, error_code, ok, run_cli, status};
use serde_json::{json, Value};

const TASKS: &str = "/api/projects/TCK/tasks";

fn new(port: u16, title: &str) -> String {
    create(port, title)["id"].as_str().expect("id").to_string()
}

fn patch(port: u16, id: &str, body: &str) {
    ok(port, "PATCH", &format!("{TASKS}/{id}"), Some(body));
}

fn link(port: u16, id: &str, kind: &str, other: &str) {
    let body = json!({ "kind": kind, "other": other }).to_string();
    ok(port, "POST", &format!("{TASKS}/{id}/links"), Some(&body));
}

fn list(port: u16, query: &str) -> Value {
    ok(port, "GET", &format!("{TASKS}?{query}"), None)
}

fn ids(data: &Value) -> Vec<String> {
    let rows = data["rows"].as_array().expect("rows");
    let mut ids: Vec<String> = rows
        .iter()
        .map(|row| row["id"].as_str().expect("id").to_string())
        .collect();
    ids.sort_unstable();
    ids
}

fn row<'a>(rows: &'a Value, id: &str) -> &'a Value {
    rows.as_array()
        .expect("rows")
        .iter()
        .find(|row| row["id"] == json!(id))
        .unwrap_or_else(|| panic!("{id} missing from {rows}"))
}

struct Fixture {
    server: ApiServer,
    blocker: String,
    blocked: String,
    epic: String,
    child: String,
    asked: String,
    qid: String,
    claimed: String,
    done: String,
}

/// blocker ⊣ blocked; blocker ⊣ epic > child; asked (a blocking and a plain
/// question); claimed; done.
fn fixture() -> Fixture {
    let server = api_server_with_env("TCK", &[("TICKET_ACTOR", "agent:api for Ada")]);
    let port = server.port;
    let blocker = new(port, "Schema first");
    let blocked = new(port, "Needs the schema");
    let epic = new(port, "Epic");
    let child = new(port, "Child of the epic");
    let asked = new(port, "Asked");
    let claimed = new(port, "Claimed");
    let done = new(port, "Done already");
    link(port, &blocked, "blocked-by", &blocker);
    link(port, &epic, "blocked-by", &blocker);
    link(port, &child, "parent", &epic);
    link(port, &done, "blocked-by", &blocker);
    patch(port, &done, r#"{"status":"done"}"#);
    let questions = ok(
        port,
        "POST",
        &format!("{TASKS}/{asked}/questions"),
        Some(r#"[{"question":"Which color?","blocking":true},{"question":"Plain?"}]"#),
    );
    let qid = questions["rows"][0]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("a question id in {questions}"))
        .to_string();
    ok(port, "POST", &format!("{TASKS}/{claimed}/claim"), None);
    Fixture {
        server,
        blocker,
        blocked,
        epic,
        child,
        asked,
        qid,
        claimed,
        done,
    }
}

#[test]
fn ready_keeps_what_can_start_and_counts_past_the_window() {
    let f = fixture();
    let port = f.server.port;
    let sorted = |mut ids: Vec<&String>| {
        ids.sort_unstable();
        ids.into_iter().cloned().collect::<Vec<String>>()
    };
    assert_eq!(ids(&list(port, "ready=1")), sorted(vec![&f.blocker]));
    // 0 and no parameter are the whole open list.
    assert_eq!(list(port, "ready=0")["total"], json!(6));
    assert_eq!(list(port, "")["total"], json!(6));
    // A closed ticket is never ready.
    assert_eq!(list(port, "ready=1&status=closed")["total"], json!(0));

    // The blocker done: its three are free, and the total covers the rows
    // the window cut. `q` filters before the window, as without `ready`.
    patch(port, &f.blocker, r#"{"status":"done"}"#);
    let ready = list(port, "ready=1&status=open&limit=2");
    assert_eq!(ready["total"], json!(3), "{ready}");
    assert_eq!(ready["shown"], json!(2));
    assert_eq!(ready["truncated"], json!(true));
    assert_eq!(
        ids(&list(port, "ready=1")),
        sorted(vec![&f.blocked, &f.epic, &f.child])
    );
    assert_eq!(
        ids(&list(port, &format!("ready=1&parent={}", f.epic))),
        sorted(vec![&f.child])
    );
    let found = list(port, "ready=1&q=epic&limit=1");
    assert_eq!(found["total"], json!(2), "{found}");
    assert_eq!(found["shown"], json!(1));

    // Deciding frees the asked one.
    ok(
        port,
        "POST",
        &format!("{TASKS}/{}/questions/{}/answer", f.asked, f.qid),
        Some(r#"{"text":"Blue"}"#),
    );
    assert!(ids(&list(port, "ready=1")).contains(&f.asked));

    let (code, body) = status(port, "GET", &format!("{TASKS}?ready=maybe"), None);
    assert_eq!(code, 422, "{body}");
    assert_eq!(error_code(&body), "invalid");
}

#[test]
fn rows_and_a_ticket_say_what_holds_them() {
    let f = fixture();
    let port = f.server.port;
    let reasons = |id: &str| {
        let open = list(port, "status=open&limit=0");
        let listed = row(&open["rows"], id)["not_ready"].clone();
        let shown = ok(port, "GET", &format!("{TASKS}/{id}"), None);
        assert_eq!(shown["not_ready"], listed, "{id}");
        listed
    };
    assert_eq!(reasons(&f.blocker), json!([]));
    assert_eq!(
        reasons(&f.blocked),
        json!([{ "kind": "blocked", "blocker": f.blocker, "via": null, "title": "Schema first" }])
    );
    assert_eq!(
        reasons(&f.child),
        json!([{ "kind": "blocked", "blocker": f.blocker, "via": f.epic, "title": "Schema first" }])
    );
    let asked = |clarify: bool| json!([{ "kind": "question", "question": f.qid, "text": "Which color?", "clarify": clarify }]);
    assert_eq!(reasons(&f.asked), asked(false));
    ok(
        port,
        "POST",
        &format!("{TASKS}/{}/questions/{}/clarify", f.asked, f.qid),
        Some("{}"),
    );
    assert_eq!(reasons(&f.asked), asked(true));
    let claimed = reasons(&f.claimed);
    assert_eq!(claimed[0]["kind"], json!("assigned"), "{claimed}");
    assert_eq!(claimed[0]["assignee"], json!("agent:api for Ada"));

    // A closed ticket has none, in a closed list and in a mixed one.
    for query in ["status=closed", "status=done&q=already"] {
        let closed = list(port, query);
        assert_eq!(row(&closed["rows"], &f.done)["not_ready"], json!([]));
    }
    let shown = ok(port, "GET", &format!("{TASKS}/{}", f.done), None);
    assert_eq!(shown["not_ready"], json!([]));
}

#[test]
fn history_and_stream_rows_say_whether_a_ticket_is_ready() {
    let f = fixture();
    let port = f.server.port;
    let history = ok(port, "GET", "/api/projects/TCK/history", None);
    let todo = new(port, "In no stream, free");
    patch(port, &todo, r#"{"status":"todo"}"#);
    patch(port, &f.blocked, r#"{"status":"todo"}"#);
    let text = format!("## A\n- {}\n- {}\n- {}\n", f.blocker, f.child, f.done);
    ok(port, "PUT", "/api/projects/TCK/streams", Some(&text));
    let streams = ok(port, "GET", "/api/projects/TCK/streams", None);
    let placed = &streams["streams"][0]["tickets"];
    for (id, ready) in [
        (&f.blocker, true),
        (&f.blocked, false),
        (&f.child, false),
        (&f.asked, false),
        (&f.claimed, false),
        (&f.done, false),
    ] {
        assert_eq!(
            row(&history["rows"], id)["ready"],
            json!(ready),
            "{history}"
        );
    }
    assert_eq!(row(placed, &f.blocker)["ready"], json!(true));
    assert_eq!(row(placed, &f.child)["ready"], json!(false));
    assert_eq!(row(placed, &f.done)["ready"], json!(false));
    assert_eq!(row(&streams["no_stream"], &todo)["ready"], json!(true));
    assert_eq!(
        row(&streams["no_stream"], &f.blocked)["ready"],
        json!(false)
    );
}

/// The cores are shared; what this adds is the API's alone.
#[test]
fn the_cli_json_gains_no_key() {
    let f = fixture();
    let port = f.server.port;
    let text = format!("## A\n- {}\n", f.blocked);
    ok(port, "PUT", "/api/projects/TCK/streams", Some(&text));
    for args in [
        vec!["--json", "list", "--all", "--limit", "0"],
        vec!["--json", "task", &f.blocked],
        vec!["--json", "stream"],
    ] {
        let out = run_cli(&f.server.world, &f.server.root, args.clone(), None);
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        let text = String::from_utf8(out.stdout).expect("utf8");
        assert!(text.contains(&f.blocked), "{args:?}: {text}");
        assert!(!text.contains("\"not_ready\""), "{args:?}: {text}");
        assert!(!text.contains("\"ready\":"), "{args:?}: {text}");
    }
}
