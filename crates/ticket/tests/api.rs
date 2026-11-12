//! TCK-0020 API integration: the route matrix end-to-end through a
//! spawned hermetic server — CRUD + content + comments + questions +
//! links + themes + list + search, the error mapping (envelope + status
//! per kind), strict bodies and query strings, the `X-Ticket-Project`
//! multi-project flow, the purge confirmation rule, the sync GET purity
//! (a GET never imports/adopts/resolves) and the exit-2→409 contract
//! with TCK-0018's byte-pinned resolve commands. Routing 404/405
//! envelopes live in `tests/serve.rs` next to the TCK-0019 lifecycle
//! tests.

mod common;

use common::api::{api_server, api_server_pair, dump_db, dump_mirror_tree, request, run_cli};
use serde_json::{json, Value};

fn ok(port: u16, method: &str, path: &str, body: Option<&str>) -> Value {
    let reply = request(port, method, path, &[], body);
    assert_eq!(
        reply.status,
        200,
        "{method} {path} -> {}\n{}",
        reply.status,
        reply.body_str()
    );
    let parsed = reply.json();
    assert_eq!(parsed["ok"], json!(true), "{method} {path}");
    parsed["data"].clone()
}

fn status(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
    let reply = request(port, method, path, &[], body);
    (reply.status, reply.json())
}

fn error_code(body: &Value) -> &str {
    body["error"]["code"].as_str().expect("error code")
}

fn create(port: u16, title: &str) -> Value {
    ok(
        port,
        "POST",
        "/api/tasks",
        Some(&format!(r#"{{"title":"{title}"}}"#)),
    )
}

// --- route matrix ------------------------------------------------------------------

#[test]
fn task_crud_and_content_routes() {
    let server = api_server("TCK");
    let port = server.port;

    // create (with options)
    let created = ok(
        port,
        "POST",
        "/api/tasks",
        Some(r#"{"title":"Route matrix","theme":"core","release":1}"#),
    );
    assert_eq!(created["ticket"]["id"], json!("TCK-0001"));
    assert_eq!(created["ticket"]["theme"], json!("core"));
    assert_eq!(created["ticket"]["release"], json!(1));

    // show
    let shown = ok(port, "GET", "/api/tasks/TCK-0001", None);
    assert_eq!(shown["ticket"]["title"], json!("Route matrix"));
    assert_eq!(shown["deleted"], json!(false));

    // update (merge-patch; null clears the optional fields)
    let patched = ok(
        port,
        "PATCH",
        "/api/tasks/TCK-0001",
        Some(r#"{"theme":null,"release":2}"#),
    );
    assert_eq!(patched["ticket"]["theme"], Value::Null);
    assert_eq!(patched["ticket"]["release"], json!(2));

    // content: set, get, append (desc + spec)
    ok(
        port,
        "PUT",
        "/api/tasks/TCK-0001/desc",
        Some(r#"{"content":"First description line.\n"}"#),
    );
    let desc = ok(port, "GET", "/api/tasks/TCK-0001/desc", None);
    assert_eq!(desc["target"], json!("desc"));
    assert_eq!(desc["content"], json!("First description line.\n"));
    assert!(desc["hash"].is_string());
    ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/desc/append",
        Some(r#"{"content":"Appended line.\n"}"#),
    );
    let desc = ok(port, "GET", "/api/tasks/TCK-0001/desc", None);
    // Append joins blocks with exactly one blank line (the CLI rule).
    assert_eq!(
        desc["content"],
        json!("First description line.\n\nAppended line.\n")
    );
    ok(
        port,
        "PUT",
        "/api/tasks/TCK-0001/spec",
        Some(r#"{"content":"Spec body.\n"}"#),
    );
    let spec = ok(port, "GET", "/api/tasks/TCK-0001/spec", None);
    assert_eq!(spec["target"], json!("spec"));
    assert_eq!(spec["content"], json!("Spec body.\n"));

    // empty set is refused (no --allow-empty on the API; the empty guard
    // is on canonicalized bytes — "" canonicalizes to "")
    let (code, body) = status(
        port,
        "PUT",
        "/api/tasks/TCK-0001/spec",
        Some(r#"{"content":""}"#),
    );
    assert_eq!(code, 422);
    assert_eq!(error_code(&body), "invalid");

    // restore-on-live is Invalid (the shared store error)
    let (code, body) = status(port, "POST", "/api/tasks/TCK-0001/restore", None);
    assert_eq!(code, 422);
    assert_eq!(error_code(&body), "invalid");
    assert!(body["error"]["message"]
        .as_str()
        .expect("message")
        .contains("nothing to restore"));
}

#[test]
fn comments_and_questions_lifecycles() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Lifecycle");
    ok(
        port,
        "PUT",
        "/api/tasks/TCK-0001/spec",
        Some(r#"{"content":"One two three four.\n"}"#),
    );

    // comment add / list / patch(text) / patch(status) / delete
    let comment = ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/comments",
        Some(r#"{"target":"spec","from":"L1-C1","to":"L1-C4","text":"first word"}"#),
    );
    assert_eq!(comment["id"], json!("c-000001"));
    assert_eq!(comment["from"], json!("L1-C1"));
    let listed = ok(
        port,
        "GET",
        "/api/tasks/TCK-0001/comments?status=open",
        None,
    );
    assert_eq!(listed["total"], json!(1));
    ok(
        port,
        "PATCH",
        "/api/tasks/TCK-0001/comments/c-000001",
        Some(r#"{"text":"edited text"}"#),
    );
    let closed = ok(
        port,
        "PATCH",
        "/api/tasks/TCK-0001/comments/c-000001",
        Some(r#"{"status":"closed"}"#),
    );
    assert_eq!(closed["status"], json!("closed"));
    let listed = ok(
        port,
        "GET",
        "/api/tasks/TCK-0001/comments?status=open",
        None,
    );
    assert_eq!(listed["total"], json!(0));
    ok(
        port,
        "DELETE",
        "/api/tasks/TCK-0001/comments/c-000001",
        None,
    );

    // question add (single + array), approve, answer, resolve
    let question = ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions",
        Some(r#"{"question":"Proceed?","suggestions":[{"text":"yes"},{"text":"no"}]}"#),
    );
    assert_eq!(question["rows"][0]["id"], json!("q-000001"));
    ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions",
        Some(r#"[{"question":"Second?"},{"question":"Third?"}]"#),
    );
    let open = ok(port, "GET", "/api/tasks/TCK-0001/questions", None);
    assert_eq!(open["total"], json!(3));
    let answered = ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions",
        Some(r#"[{"question":"Second?"}]"#),
    );
    assert_eq!(answered["added"], json!(1));
    let approved = ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions/q-000001/approve",
        Some(r#"{"suggestion":1}"#),
    );
    assert_eq!(approved["suggestions"][0]["approved"], json!(true));
    let answered = ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions/q-000001/answer",
        Some(r#"{"text":"go"}"#),
    );
    assert_eq!(answered["status"], json!("answered"));
    assert_eq!(answered["answer"]["text"], json!("go"));
    let resolved = ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions/q-000001/resolve",
        None,
    );
    assert_eq!(resolved["status"], json!("resolved"));
}

#[test]
fn questions_inbox_project_wide_join() {
    let server = api_server("TCK");
    let port = server.port;

    // An empty project answers with the house envelope, zero rows.
    let empty = ok(port, "GET", "/api/questions", None);
    assert_eq!(empty["total"], json!(0));
    assert_eq!(empty["rows"].as_array().map(Vec::len), Some(0));

    create(port, "Alpha ticket");
    create(port, "Beta ticket");
    create(port, "Gamma ticket");
    ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions",
        Some(r#"{"question":"A or B?","suggestions":[{"text":"A"},{"text":"B"}]}"#),
    );
    ok(
        port,
        "POST",
        "/api/tasks/TCK-0002/questions",
        Some(r#"{"question":"Still open?"}"#),
    );
    ok(
        port,
        "POST",
        "/api/tasks/TCK-0003/questions",
        Some(r#"{"question":"Settled?"}"#),
    );
    // q-000001 answered via approve, q-000003 answered then resolved.
    ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions/q-000001/approve",
        Some(r#"{"suggestion":1}"#),
    );
    ok(
        port,
        "POST",
        "/api/tasks/TCK-0003/questions/q-000003/answer",
        Some(r#"{"text":"went with none"}"#),
    );
    ok(
        port,
        "POST",
        "/api/tasks/TCK-0003/questions/q-000003/resolve",
        None,
    );

    // Absent status = the CLI default `open`.
    let open = ok(port, "GET", "/api/questions", None);
    assert_eq!(open["total"], json!(1));
    assert_eq!(open["rows"][0]["id"], json!("q-000002"));

    // TCK-0100: the join also carries the owning ticket's status + theme.
    ok(
        port,
        "PATCH",
        "/api/tasks/TCK-0002",
        Some(r#"{"status":"doing","theme":"web-ui"}"#),
    );

    // The inbox's ONE call: open + answered, oldest first, every row
    // joined with its ticket id + title and carrying the SPEC §4.3 view.
    let both = ok(
        port,
        "GET",
        "/api/questions?status=open&status=answered",
        None,
    );
    assert_eq!(both["total"], json!(2));
    assert_eq!(both["shown"], json!(2));
    assert_eq!(both["rows"][0]["id"], json!("q-000001"));
    assert_eq!(both["rows"][0]["ticket"], json!("TCK-0001"));
    assert_eq!(both["rows"][0]["ticket_title"], json!("Alpha ticket"));
    assert_eq!(both["rows"][0]["suggestions"][0]["approved"], json!(true));
    assert_eq!(both["rows"][1]["id"], json!("q-000002"));
    assert_eq!(both["rows"][1]["ticket"], json!("TCK-0002"));
    assert_eq!(both["rows"][1]["ticket_title"], json!("Beta ticket"));
    // The soft-delete flag rides every row (Run 2 F3), false until a
    // ticket is soft-deleted — asserted below on the deleted corner.
    assert_eq!(both["rows"][0]["ticket_deleted"], json!(false));
    assert_eq!(both["rows"][1]["ticket_deleted"], json!(false));
    assert_eq!(both["rows"][1]["ticket_status"], json!("doing"));
    assert_eq!(both["rows"][1]["ticket_theme"], json!("web-ui"));
    assert_eq!(both["rows"][0]["ticket_theme"], json!(null));
    assert!(both["rows"][0]["ticket_status"].is_string());

    // Single-status and the resolved corner.
    let answered = ok(port, "GET", "/api/questions?status=answered", None);
    assert_eq!(answered["total"], json!(1));
    assert_eq!(answered["rows"][0]["id"], json!("q-000001"));
    let resolved = ok(port, "GET", "/api/questions?status=resolved", None);
    assert_eq!(resolved["total"], json!(1));
    assert_eq!(
        resolved["rows"][0]["answer"]["text"],
        json!("went with none")
    );

    // Strict query + the SHARED invalid-status message (question list's).
    let (code, body) = status(port, "GET", "/api/questions?status=wat", None);
    assert_eq!(code, 422);
    assert_eq!(error_code(&body), "invalid");
    assert!(body["error"]["message"]
        .as_str()
        .expect("message")
        .contains("must be one of open|answered|resolved"));
    let (code, body) = status(port, "GET", "/api/questions?bogus=1", None);
    assert_eq!(code, 422);
    assert!(body["error"]["message"]
        .as_str()
        .expect("message")
        .contains("unknown query parameter"));

    // Known path, wrong method: envelope 405.
    let (code, body) = status(port, "POST", "/api/questions", Some("{}"));
    assert_eq!(code, 405);
    assert_eq!(error_code(&body), "method-not-allowed");

    // A soft-deleted ticket's questions stay listed, the row flagged
    // (the inbox's deleted chip, Run 2 F3).
    ok(port, "DELETE", "/api/tasks/TCK-0002", None);
    let after = ok(port, "GET", "/api/questions", None);
    assert_eq!(after["total"], json!(1));
    assert_eq!(after["rows"][0]["id"], json!("q-000002"));
    assert_eq!(after["rows"][0]["ticket_deleted"], json!(true));
}

#[test]
fn links_themes_list_and_search() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Alpha ticket");
    create(port, "Beta ticket");
    ok(
        port,
        "PUT",
        "/api/tasks/TCK-0001/spec",
        Some(r#"{"content":"searchneedle here\n"}"#),
    );

    // links
    let link = ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/links",
        Some(r#"{"kind":"blocks","other":"TCK-0002"}"#),
    );
    assert_eq!(link["kind"], json!("blocks"));
    assert_eq!(link["from"], json!("TCK-0001"));
    assert_eq!(link["to"], json!("TCK-0002"));
    ok(
        port,
        "DELETE",
        "/api/tasks/TCK-0001/links",
        Some(r#"{"kind":"blocks","other":"TCK-0002"}"#),
    );

    // themes
    let theme = ok(port, "POST", "/api/themes", Some(r#"{"name":"Api Ops"}"#));
    assert_eq!(theme["slug"], json!("api-ops"));
    let themes = ok(port, "GET", "/api/themes", None);
    assert!(themes.as_array().expect("rows").len() >= 10);
    let renamed = ok(
        port,
        "PATCH",
        "/api/themes/api-ops",
        Some(r#"{"description":"renamed","color":null}"#),
    );
    assert_eq!(renamed["theme"]["description"], json!("renamed"));
    // duplicate slug is a Conflict (store guard) → 409 ok:false
    let (code, body) = status(port, "POST", "/api/themes", Some(r#"{"name":"Api Ops"}"#));
    assert_eq!(code, 409);
    assert_eq!(error_code(&body), "conflict");
    ok(port, "DELETE", "/api/themes/api-ops", None);

    // list filters ≡ CLI list (group word + limit)
    let rows = ok(port, "GET", "/api/tasks?status=open&limit=1", None);
    assert_eq!(rows["shown"], json!(1));
    assert_eq!(rows["truncated"], json!(true));
    // TCK-0117: limit=0 is unlimited, with and without `q`.
    let all = ok(port, "GET", "/api/tasks?status=open&limit=0", None);
    assert_eq!(all["truncated"], json!(false));
    assert_eq!(all["shown"], all["total"]);
    assert_eq!(
        all["rows"].as_array().map(Vec::len),
        Some(all["total"].as_u64().unwrap_or(0) as usize)
    );
    let needle = rows["rows"][0]["title"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let path = format!(
        "/api/tasks?status=open&limit=0&q={}",
        needle.replace(' ', "%20")
    );
    let found = ok(port, "GET", &path, None);
    assert_eq!(found["truncated"], json!(false));
    assert!(found["shown"].as_u64().unwrap_or(0) >= 1);
    let none = ok(port, "GET", "/api/tasks?status=done", None);
    assert_eq!(none["total"], json!(0));
    // q filter (API-only title substring)
    let filtered = ok(port, "GET", "/api/tasks?q=beta", None);
    assert_eq!(filtered["total"], json!(1));
    assert_eq!(filtered["rows"][0]["id"], json!("TCK-0002"));
    // TCK-0113: q also matches a partial ticket number (digits in the id's
    // number, or a PREFIX-digits id prefix) — never a bare prefix.
    let by_number = ok(port, "GET", "/api/tasks?q=%230002", None);
    assert_eq!(by_number["total"], json!(1));
    assert_eq!(by_number["rows"][0]["id"], json!("TCK-0002"));
    let by_prefix = ok(port, "GET", "/api/tasks?q=tck-0002", None);
    assert_eq!(by_prefix["rows"][0]["id"], json!("TCK-0002"));
    let bare = ok(port, "GET", "/api/tasks?q=tck", None);
    assert_eq!(bare["total"], json!(0));

    // search (scope + limit)
    let hits = ok(port, "GET", "/api/search?q=searchneedle&scope=spec", None);
    assert_eq!(hits.as_array().expect("hits").len(), 1);
    assert_eq!(hits[0]["id"], json!("TCK-0001"));
    let empty = ok(
        port,
        "GET",
        "/api/search?q=searchneedle&scope=questions",
        None,
    );
    assert_eq!(empty.as_array().expect("hits").len(), 0);
}

/// TCK-0020 Run 3 (LOW finding): `q` filters BEFORE the limit window —
/// matches beyond the first rows are found, and `total`/`shown`/
/// `truncated` describe the filtered world honestly instead of the
/// pre-filter window the limit happened to cut.
#[test]
fn tasks_q_filter_runs_before_the_limit_window() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "zeta unrelated");
    create(port, "needle one");
    create(port, "needle two");
    create(port, "needle three");

    // The needle lives beyond row 1: the old composition reported
    // total:0 (the window was cut before the filter ran).
    let page = ok(port, "GET", "/api/tasks?q=needle&limit=1", None);
    assert_eq!(page["total"], json!(3), "{}", page);
    assert_eq!(page["shown"], json!(1));
    assert_eq!(page["truncated"], json!(true));
    assert_eq!(page["limit"], json!(1));
    assert_eq!(page["rows"].as_array().expect("rows").len(), 1);
    assert_eq!(page["rows"][0]["id"], json!("TCK-0002")); // num ASC kept

    // Without an explicit limit the window is the CLI default (50): every
    // match fits, nothing truncated.
    let full = ok(port, "GET", "/api/tasks?q=needle", None);
    assert_eq!(full["total"], json!(3), "{}", full);
    assert_eq!(full["shown"], json!(3));
    assert_eq!(full["truncated"], json!(false));

    // A needle nothing matches stays an honest empty page.
    let none = ok(port, "GET", "/api/tasks?q=nomatch&limit=2", None);
    assert_eq!(none["total"], json!(0));
    assert_eq!(none["shown"], json!(0));
    assert_eq!(none["truncated"], json!(false));
}

/// TCK-0092: a Closed-only status scope orders most recently closed
/// first (`closed_at` DESC, `num` DESC on ties) — the board's closed-column
/// order — so the default 50-row window keeps the NEWEST closes (the bug:
/// `num` ASC kept the oldest 50 and the board never showed recent work).
/// Open scopes and the CLI's `ticket list --closed` stay `num` ASC.
#[test]
fn closed_scoped_lists_keep_the_newest_closes_in_the_window() {
    let server = api_server("TCK");
    let port = server.port;
    for title in ["c1", "c2", "c3", "c4", "c5 needle", "open one", "open two"] {
        create(port, title);
    }
    for (id, status) in [
        ("TCK-0001", "done"),
        ("TCK-0002", "done"),
        ("TCK-0003", "done"),
        ("TCK-0004", "done"),
        ("TCK-0005", "canceled"),
    ] {
        ok(
            port,
            "PATCH",
            &format!("/api/tasks/{id}"),
            Some(&format!(r#"{{"status":"{status}"}}"#)),
        );
    }
    // Pin distinct close times out of `num` order (a foreign write — the
    // close stamps are second-precision `now`, all equal in a fast test).
    // TCK-0003/0004 tie: `num` DESC breaks it.
    let conn = rusqlite::Connection::open(server.root.join(".ticket/ticket.db")).expect("db");
    for (id, closed_at) in [
        ("TCK-0001", "2026-01-05T00:00:00Z"),
        ("TCK-0002", "2026-01-01T00:00:00Z"),
        ("TCK-0003", "2026-01-04T00:00:00Z"),
        ("TCK-0004", "2026-01-04T00:00:00Z"),
        ("TCK-0005", "2026-01-03T00:00:00Z"),
    ] {
        conn.execute(
            "UPDATE tickets SET closed_at = ?1 WHERE id = ?2",
            [closed_at, id],
        )
        .expect("pin closed_at");
    }
    drop(conn);

    let ids = |data: &Value| -> Vec<String> {
        data["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| row["id"].as_str().expect("id").to_string())
            .collect()
    };

    let full = ok(port, "GET", "/api/tasks?status=closed", None);
    assert_eq!(
        ids(&full),
        ["TCK-0001", "TCK-0004", "TCK-0003", "TCK-0005", "TCK-0002"]
    );
    // The window keeps the head of THAT order — the newest closes.
    let page = ok(port, "GET", "/api/tasks?status=closed&limit=2", None);
    assert_eq!(ids(&page), ["TCK-0001", "TCK-0004"]);
    assert_eq!(page["total"], json!(5));
    assert_eq!(page["shown"], json!(2));
    assert_eq!(page["truncated"], json!(true));
    // A raised limit is the board's "show more": a superset, same order.
    let more = ok(port, "GET", "/api/tasks?status=closed&limit=4", None);
    assert_eq!(ids(&more), ["TCK-0001", "TCK-0004", "TCK-0003", "TCK-0005"]);
    // A single closed status is Closed-only too.
    let done = ok(port, "GET", "/api/tasks?status=done", None);
    assert_eq!(ids(&done), ["TCK-0001", "TCK-0004", "TCK-0003", "TCK-0002"]);
    // `q` filters first and keeps the closed order.
    let needle = ok(port, "GET", "/api/tasks?status=closed&q=c&limit=3", None);
    assert_eq!(ids(&needle), ["TCK-0001", "TCK-0004", "TCK-0003"]);
    assert_eq!(needle["total"], json!(5));
    // Open scopes are untouched: `num` ASC.
    let open = ok(port, "GET", "/api/tasks?status=open", None);
    assert_eq!(ids(&open), ["TCK-0006", "TCK-0007"]);

    // The CLI twin: TCK-0122 board order — done, then canceled, each most
    // recently closed first; `--sort num` is creation order.
    let cli = run_cli(
        &server.registry_file,
        &server.root,
        ["--json", "list", "--closed"],
        None,
    );
    assert_eq!(cli.status.code(), Some(0));
    let envelope: Value = serde_json::from_slice(&cli.stdout).expect("cli list envelope");
    assert_eq!(
        ids(&envelope["data"]),
        ["TCK-0001", "TCK-0004", "TCK-0003", "TCK-0002", "TCK-0005"]
    );
    let cli = run_cli(
        &server.registry_file,
        &server.root,
        ["--json", "list", "--closed", "--sort", "num"],
        None,
    );
    assert_eq!(cli.status.code(), Some(0));
    let envelope: Value = serde_json::from_slice(&cli.stdout).expect("cli list envelope");
    assert_eq!(
        ids(&envelope["data"]),
        ["TCK-0001", "TCK-0002", "TCK-0003", "TCK-0004", "TCK-0005"]
    );
}

/// TCK-0097: list rows carry the board-badge inputs — `open_questions`,
/// `total_blockers`, `open_blockers` — so a board renders every card's
/// badges from its group's list fetch (no per-card `task show`). An open
/// blocker is one in idea|backlog|todo|doing that is not tombstoned; a
/// done/canceled/deleted blocker still counts toward `total_blockers`.
/// The CLI's `--json` rows are the same core's shape.
#[test]
fn list_rows_carry_badge_counts() {
    let server = api_server("TCK");
    let port = server.port;
    for title in [
        "blocked",
        "open blocker",
        "done blocker",
        "canceled blocker",
        "gone",
        "free",
    ] {
        create(port, title);
    }
    for other in ["TCK-0002", "TCK-0003", "TCK-0004", "TCK-0005"] {
        ok(
            port,
            "POST",
            "/api/tasks/TCK-0001/links",
            Some(&format!(r#"{{"kind":"blocked-by","other":"{other}"}}"#)),
        );
    }
    ok(
        port,
        "PATCH",
        "/api/tasks/TCK-0003",
        Some(r#"{"status":"done"}"#),
    );
    ok(
        port,
        "PATCH",
        "/api/tasks/TCK-0004",
        Some(r#"{"status":"canceled"}"#),
    );
    ok(port, "DELETE", "/api/tasks/TCK-0005", None);
    // Two open questions + one answered (not open) on the blocked ticket.
    ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions",
        Some(r#"[{"question":"One?"},{"question":"Two?"},{"question":"Three?"}]"#),
    );
    ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions/q-000003/answer",
        Some(r#"{"text":"done"}"#),
    );

    let row = |data: &Value, id: &str| -> Value {
        data["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .find(|row| row["id"] == json!(id))
            .cloned()
            .unwrap_or_else(|| panic!("{id} missing from {data}"))
    };
    let open = ok(port, "GET", "/api/tasks?status=open", None);
    let blocked = row(&open, "TCK-0001");
    assert_eq!(blocked["open_questions"], json!(2), "{blocked}");
    assert_eq!(blocked["total_blockers"], json!(4), "{blocked}");
    assert_eq!(blocked["open_blockers"], json!(1), "{blocked}");
    let free = row(&open, "TCK-0006");
    assert_eq!(free["open_questions"], json!(0));
    assert_eq!(free["total_blockers"], json!(0));
    assert_eq!(free["open_blockers"], json!(0));
    // The ticket fields ride unchanged beside the counts.
    assert_eq!(blocked["title"], json!("blocked"));

    // A blocker closing drops the open count to zero; the edge stays.
    ok(
        port,
        "PATCH",
        "/api/tasks/TCK-0002",
        Some(r#"{"status":"done"}"#),
    );
    let after = row(&ok(port, "GET", "/api/tasks?status=open", None), "TCK-0001");
    assert_eq!(after["open_blockers"], json!(0), "{after}");
    assert_eq!(after["total_blockers"], json!(4), "{after}");
    // Closed scopes carry the counts too (a done blocker has none itself).
    let closed = ok(port, "GET", "/api/tasks?status=closed", None);
    assert_eq!(row(&closed, "TCK-0002")["open_blockers"], json!(0));

    // The CLI twin's --json rows are the same shape.
    let cli = run_cli(
        &server.registry_file,
        &server.root,
        ["--json", "list"],
        None,
    );
    assert_eq!(cli.status.code(), Some(0));
    let envelope: Value = serde_json::from_slice(&cli.stdout).expect("cli list envelope");
    let cli_row = row(&envelope["data"], "TCK-0001");
    assert_eq!(cli_row["open_questions"], json!(2));
    assert_eq!(cli_row["total_blockers"], json!(4));
    assert_eq!(cli_row["open_blockers"], json!(0));
}

// --- strict bodies / error mapping ---------------------------------------------------

#[test]
fn strict_bodies_and_query_strings() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Strict");

    // Unknown body field → the CLI's shared parse message.
    let (code, body) = status(
        port,
        "POST",
        "/api/tasks",
        Some(r#"{"title":"x","bogus":1}"#),
    );
    assert_eq!(code, 422);
    assert!(
        body["error"]["message"]
            .as_str()
            .expect("message")
            .contains("unknown field(s): bogus"),
        "{}",
        body
    );

    // Unknown content-wrapper field.
    let (code, body) = status(
        port,
        "PUT",
        "/api/tasks/TCK-0001/desc",
        Some(r#"{"content":"x","extra":true}"#),
    );
    assert_eq!(code, 422);
    assert_eq!(error_code(&body), "invalid");

    // Comment patch with both text and status.
    let (code, body) = status(
        port,
        "PATCH",
        "/api/tasks/TCK-0001/comments/c-000001",
        Some(r#"{"text":"a","status":"open"}"#),
    );
    assert_eq!(code, 422);
    assert!(body["error"]["message"]
        .as_str()
        .expect("message")
        .contains("exactly one"));

    // Unknown query parameter.
    let (code, body) = status(port, "GET", "/api/tasks?bogus=1", None);
    assert_eq!(code, 422);
    assert_eq!(error_code(&body), "invalid");
    // Malformed query value.
    let (code, _) = status(port, "GET", "/api/tasks?limit=xx", None);
    assert_eq!(code, 422);
    // Missing q.
    let (code, _) = status(port, "GET", "/api/search", None);
    assert_eq!(code, 422);
    // Non-JSON body.
    let (code, _) = status(port, "POST", "/api/tasks", Some("not json"));
    assert_eq!(code, 422);
    // Unknown kind mapping already covered by the parity matrix; the
    // 404/405 routing envelopes are pinned in tests/serve.rs.
}

// --- multi-project ------------------------------------------------------------------

#[test]
fn x_ticket_project_header_selects_and_opens_registry_projects() {
    let (server, other) = api_server_pair("TCK", Some("ALP"));
    let port = server.port;

    // Primary default.
    let health = ok(port, "GET", "/api/health", None);
    assert_eq!(health["project"], json!("TCK"));

    // The switcher listing: both projects, with counts.
    let projects = ok(port, "GET", "/api/projects", None);
    let shortcodes: Vec<&str> = projects
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["shortcode"].as_str().expect("code"))
        .collect();
    assert!(
        shortcodes.contains(&"TCK") && shortcodes.contains(&"ALP"),
        "{shortcodes:?}"
    );

    // Cross-project write via the header.
    let created = request(
        port,
        "POST",
        "/api/tasks",
        &[("X-Ticket-Project", "ALP")],
        Some(r#"{"title":"Other project task"}"#),
    );
    assert_eq!(created.status, 200, "{}", created.body_str());
    assert_eq!(created.json()["data"]["ticket"]["id"], json!("ALP-0001"));

    // The primary does not see it; ALP does (store cached per project).
    let primary = ok(port, "GET", "/api/tasks", None);
    assert_eq!(primary["total"], json!(0));
    let alp = request(
        port,
        "GET",
        "/api/tasks",
        &[("X-Ticket-Project", "ALP")],
        None,
    );
    assert_eq!(alp.status, 200);
    assert_eq!(alp.json()["data"]["total"], json!(1));

    // The ALP mirror landed in the ALP project dir, not the primary's.
    let alp_root = other.expect("alp root");
    assert!(alp_root
        .join("docs/tasks/ALP-0001-Other_project_task/ticket.md")
        .is_file());
    assert!(!server
        .root
        .join("docs/tasks/ALP-0001-Other_project_task")
        .exists());

    // Unknown code → the shared resolution error in a 404 envelope.
    let missing = request(
        port,
        "GET",
        "/api/tasks",
        &[("X-Ticket-Project", "NOPE")],
        None,
    );
    assert_eq!(missing.status, 404, "{}", missing.body_str());
    assert_eq!(error_code(&missing.json()), "not-found");
    assert!(missing.json()["error"]["message"]
        .as_str()
        .expect("message")
        .contains("unknown project code"));
}

// --- purge guards -------------------------------------------------------------------

#[test]
fn purge_requires_the_exact_confirmation_body() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Purge me");
    create(port, "Keep me");

    // ?purge=1 without a body → 422, nothing destroyed.
    let (code, body) = status(port, "DELETE", "/api/tasks/TCK-0001?purge=1", None);
    assert_eq!(code, 422);
    assert!(body["error"]["message"]
        .as_str()
        .expect("message")
        .contains("purge TCK-0001"));
    assert_eq!(
        ok(port, "GET", "/api/tasks/TCK-0001", None)["ticket"]["id"],
        json!("TCK-0001")
    );

    // Wrong confirmation (right shape, wrong id).
    let (code, _) = status(
        port,
        "DELETE",
        "/api/tasks/TCK-0001?purge=1",
        Some(r#"{"confirm":"purge TCK-0002"}"#),
    );
    assert_eq!(code, 422);

    // Extra field in the confirmation body is rejected (strict).
    let (code, _) = status(
        port,
        "DELETE",
        "/api/tasks/TCK-0001?purge=1",
        Some(r#"{"confirm":"purge TCK-0001","force":true}"#),
    );
    assert_eq!(code, 422);

    // Exact confirmation purges.
    let purged = ok(
        port,
        "DELETE",
        "/api/tasks/TCK-0001?purge=1",
        Some(r#"{"confirm":"purge TCK-0001"}"#),
    );
    assert_eq!(purged["purged"], json!("TCK-0001"));
    let (code, _) = status(port, "GET", "/api/tasks/TCK-0001", None);
    assert_eq!(code, 404);
    // The mirror directory is gone with it.
    assert!(!server.root.join("docs/tasks/TCK-0001-Purge_me").exists());

    // Soft delete + restore cycle (no purge).
    ok(port, "DELETE", "/api/tasks/TCK-0002", None);
    let shown = ok(port, "GET", "/api/tasks/TCK-0002", None);
    assert_eq!(shown["deleted"], json!(true));
    let restored = ok(port, "POST", "/api/tasks/TCK-0002/restore", None);
    assert_eq!(restored["ticket"]["deleted_at"], Value::Null);
}

// --- sync: GET purity, 409 contracts, POST resolution ---------------------------------

#[test]
fn sync_get_is_pure_and_reports_conflicts_with_resolve_commands() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Sync purity");
    ok(
        port,
        "PUT",
        "/api/tasks/TCK-0001/spec",
        Some(r#"{"content":"Original line.\n"}"#),
    );

    // A hand edit creates importable drift (the DB side has not moved).
    let spec_path = server.root.join("docs/tasks/TCK-0001-Sync_purity/spec.md");
    let hand_edit = "Original line.\nhand edit line\n";
    std::fs::write(&spec_path, hand_edit).expect("hand edit");

    // GET: needs-attention 409, ok:true, conflicts with the byte-pinned
    // commands, and — purity — no imports, unchanged world.
    let first = request(port, "GET", "/api/sync", &[], None);
    assert_eq!(first.status, 409, "{}", first.body_str());
    let data = &first.json()["data"];
    assert_eq!(data["counts"]["conflicts"], json!(1));
    assert_eq!(data["imports"], json!([])); // a GET never imports
    let record = &data["conflicts"][0];
    assert!(
        record["path"].as_str().expect("path").ends_with("/spec.md"),
        "{}",
        record
    );
    let path = record["path"].as_str().expect("path").to_string();
    assert_eq!(
        record["commands"]["keep_file"],
        json!(format!("ticket sync --keep-file {path}"))
    );
    assert_eq!(
        record["commands"]["keep_db"],
        json!("ticket sync --keep-db  TCK-0001:spec.md") // two spaces, byte-pinned
    );

    // Purity proof: a second GET reports byte-identically and the world
    // (db + mirror tree + the hand-edited file) is unchanged.
    let before_db = dump_db(&server.root);
    let before_tree = dump_mirror_tree(&server.root.join("docs/tasks"));
    let second = request(port, "GET", "/api/sync", &[], None);
    assert_eq!(second.body, first.body, "GET /api/sync mutated the world");
    assert_eq!(before_db, dump_db(&server.root));
    assert_eq!(
        before_tree,
        dump_mirror_tree(&server.root.join("docs/tasks"))
    );
    assert_eq!(
        std::fs::read_to_string(&spec_path).expect("hand edit intact"),
        hand_edit
    );

    // POST /api/sync (empty body) runs the auto-import pass: 200, the
    // hand edit imported, the audit clean afterwards.
    let run = request(port, "POST", "/api/sync", &[], Some("{}"));
    assert_eq!(run.status, 200, "{}", run.body_str());
    let data = run.json()["data"].clone();
    assert_eq!(data["imports"].as_array().expect("imports").len(), 1);
    assert_eq!(data["counts"]["conflicts"], json!(0));
    let after = request(port, "GET", "/api/sync", &[], None);
    assert_eq!(after.status, 200, "{}", after.body_str());
}

#[test]
fn sync_post_resolves_both_sides_conflicts_by_path() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Resolve me");
    ok(
        port,
        "PUT",
        "/api/tasks/TCK-0001/spec",
        Some(r#"{"content":"Base line.\n"}"#),
    );

    // Both sides changed — the CONVENTIONS shape: sequential API/CLI use
    // always converges (every mutating core imports first), so like
    // `tests/resolve_cli.rs` the fixture moves the DB side with a direct
    // SQL write outside the import pass.
    let spec_path = server.root.join("docs/tasks/TCK-0001-Resolve_me/spec.md");
    std::fs::write(&spec_path, "Base line.\nhand edit\n").expect("hand edit");
    rusqlite::Connection::open(server.root.join(".ticket/ticket.db"))
        .expect("open db")
        .execute(
            "UPDATE tickets SET release = 9, modified_at = '2026-08-24T10:00:00Z', \
             revision = 'ffffffffffffffff' WHERE id = 'TCK-0001'",
            (),
        )
        .expect("move the db side");

    // Exit-2 semantics on a MUTATION: the PATCH commits (new title) but
    // the un-importable drift rides a 409 ok:true envelope.
    let mutated = request(
        port,
        "PATCH",
        "/api/tasks/TCK-0001",
        &[],
        Some(r#"{"title":"Resolve me moved"}"#),
    );
    assert_eq!(mutated.status, 409, "{}", mutated.body_str());
    let data = &mutated.json()["data"];
    assert_eq!(data["ticket"]["title"], json!("Resolve me moved"));
    assert!(
        data["warnings"].as_array().expect("warnings").len() == 1,
        "{}",
        data
    );

    // The audit still reports it (not importable — both sides moved).
    let audit = request(port, "GET", "/api/sync", &[], None);
    assert_eq!(audit.status, 409);
    let record = &audit.json()["data"]["conflicts"][0];
    let path = record["path"].as_str().expect("path").to_string();

    // Same path in both flags → the CLI's Invalid refusal (path still a
    // live conflict, so the overlap rule is what fires).
    let both = request(
        port,
        "POST",
        "/api/sync",
        &[],
        Some(&format!(
            r#"{{"keep_file":["{path}"],"keep_db":["{path}"]}}"#
        )),
    );
    assert_eq!(both.status, 422, "{}", both.body_str());

    // POST resolution: the exact-path keep_file form imports the file.
    let body = format!(r#"{{"keep_file":["{path}"]}}"#);
    let resolved = request(port, "POST", "/api/sync", &[], Some(&body));
    assert_eq!(resolved.status, 200, "{}", resolved.body_str());
    let data = resolved.json()["data"].clone();
    assert_eq!(data["counts"]["conflicts"], json!(0));
    assert_eq!(data["resolutions"]["kept_file"], json!([path]));
    let clean = request(port, "GET", "/api/sync", &[], None);
    assert_eq!(clean.status, 200);

    // Unknown spec → the shared NotFound message, 404.
    let missing = request(
        port,
        "POST",
        "/api/sync",
        &[],
        Some(r#"{"keep_file":["docs/tasks/nope.md"]}"#),
    );
    assert_eq!(missing.status, 404, "{}", missing.body_str());
    assert!(missing.json()["error"]["message"]
        .as_str()
        .expect("message")
        .contains("no current conflict matches"));
}

/// TCK-0020 Run 3 (MEDIUM finding): the `GET /api/sync` conflict REASONS.
/// Importable-but-not-imported drift (the GET-purity case) carries the
/// LOGGED pointer at the POST surface; a true both-sides conflict carries
/// the SAME reason `ticket sync --json` emits on the same world — byte
/// for byte, from the shared import decision, never a second string.
#[test]
fn sync_get_conflict_reasons_name_post_and_match_the_cli_report() {
    let server = api_server("TCK");
    let port = server.port;

    // (a) Importable drift: clean DB, hand-edited spec.md on disk.
    create(port, "Importable drift");
    ok(
        port,
        "PUT",
        "/api/tasks/TCK-0001/spec",
        Some(r#"{"content":"Original line.\n"}"#),
    );
    let spec = server
        .root
        .join("docs/tasks/TCK-0001-Importable_Drift/spec.md");
    std::fs::write(&spec, "Original line.\nhand edit line\n").expect("hand edit");
    let audit = request(port, "GET", "/api/sync", &[], None);
    assert_eq!(audit.status, 409, "{}", audit.body_str());
    let record = &audit.json()["data"]["conflicts"][0];
    assert!(
        record["path"]
            .as_str()
            .expect("path")
            .ends_with("/TCK-0001-Importable_Drift/spec.md"),
        "{}",
        record
    );
    assert_eq!(
        record["reason"],
        json!(
            "hand edit not imported yet — a mutating pass (ticket sync, or POST /api/sync) \
             imports it"
        ),
        "{}",
        record
    );

    // (b) Both sides changed: the CONVENTIONS fixture — a hand edit plus a
    // direct SQL move of the DB side (sequential API/CLI use always
    // converges, so the drift guard cannot produce this alone).
    create(port, "Both sides");
    ok(
        port,
        "PUT",
        "/api/tasks/TCK-0002/spec",
        Some(r#"{"content":"Base line.\n"}"#),
    );
    let spec = server.root.join("docs/tasks/TCK-0002-Both_Sides/spec.md");
    std::fs::write(&spec, "Base line.\nhand edit\n").expect("hand edit");
    rusqlite::Connection::open(server.root.join(".ticket/ticket.db"))
        .expect("open db")
        .execute(
            "UPDATE tickets SET release = 9, modified_at = '2026-08-24T10:00:00Z', \
             revision = 'ffffffffffffffff' WHERE id = 'TCK-0002'",
            (),
        )
        .expect("move the db side");

    let audit = request(port, "GET", "/api/sync", &[], None);
    assert_eq!(audit.status, 409, "{}", audit.body_str());
    let record = audit.json()["data"]["conflicts"]
        .as_array()
        .expect("conflicts")
        .iter()
        .find(|record| {
            record["path"]
                .as_str()
                .expect("path")
                .ends_with("/TCK-0002-Both_Sides/spec.md")
        })
        .expect("both-sides record")
        .clone();
    assert!(
        record["reason"]
            .as_str()
            .expect("reason")
            .contains("both sides changed"),
        "{}",
        record
    );

    // The CLI's own report on the SAME world: `ticket sync --json` cannot
    // import the both-sides file (exit 2), so the world stands and its
    // reason must equal the GET reason byte-for-byte.
    let cli = run_cli(
        &server.registry_file,
        &server.root,
        ["sync", "--json"],
        None,
    );
    assert_eq!(
        cli.status.code(),
        Some(2),
        "cli sync --json:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&cli.stdout),
        String::from_utf8_lossy(&cli.stderr),
    );
    let cli_envelope: Value = serde_json::from_slice(&cli.stdout).expect("cli sync envelope");
    let cli_record = cli_envelope["data"]["conflicts"]
        .as_array()
        .expect("cli conflicts")
        .iter()
        .find(|record| {
            record["path"]
                .as_str()
                .expect("path")
                .ends_with("/TCK-0002-Both_Sides/spec.md")
        })
        .expect("cli both-sides record");
    assert_eq!(
        cli_record["reason"], record["reason"],
        "GET and CLI reasons diverged on the same world"
    );
    assert_eq!(cli_record["path"], record["path"]);
    assert_eq!(cli_record["db_rev"], record["db_rev"]);
}

// --- TCK-0028: usage rows, the chain route, no-store ----------------------------------

#[test]
fn chain_route_walks_the_blocked_path_and_usage_counts_live_refs() {
    let server = api_server("TCK");
    let port = server.port;

    // The 4-deep fixture: TCK-0004 ← TCK-0003 ← TCK-0002 ← TCK-0001.
    create(port, "Root");
    create(port, "Mid");
    create(port, "Inner");
    create(port, "Leaf");
    for (id, other) in [
        ("TCK-0004", "TCK-0003"),
        ("TCK-0003", "TCK-0002"),
        ("TCK-0002", "TCK-0001"),
    ] {
        ok(
            port,
            "POST",
            &format!("/api/tasks/{id}/links"),
            Some(&format!(r#"{{"kind":"blocked-by","other":"{other}"}}"#)),
        );
    }
    let chain = ok(port, "GET", "/api/tasks/TCK-0004/chain", None);
    assert_eq!(chain["id"], json!("TCK-0004"));
    assert_eq!(chain["chain"], json!(["TCK-0003", "TCK-0002", "TCK-0001"]));
    // Mid-chain and unblocked.
    let chain = ok(port, "GET", "/api/tasks/TCK-0002/chain", None);
    assert_eq!(chain["chain"], json!(["TCK-0001"]));
    let chain = ok(port, "GET", "/api/tasks/TCK-0001/chain", None);
    assert_eq!(chain["chain"], json!([]), "unblocked -> empty chain");
    // Unknown id keeps the shared not-found envelope.
    let (code, body) = status(port, "GET", "/api/tasks/TCK-9999/chain", None);
    assert_eq!(code, 404);
    assert_eq!(error_code(&body), "not-found");

    // Themes rows carry BOTH counts: usage (non-deleted) and the CLI-pinned
    // tickets (delete guard, tombstones included).
    ok(
        port,
        "POST",
        "/api/tasks",
        Some(r#"{"title":"Live user","theme":"cli"}"#),
    );
    ok(
        port,
        "POST",
        "/api/tasks",
        Some(r#"{"title":"Dead user","theme":"cli"}"#),
    );
    ok(port, "DELETE", "/api/tasks/TCK-0006", None); // soft delete keeps the ref
    let themes = ok(port, "GET", "/api/themes", None);
    let cli = themes
        .as_array()
        .expect("rows")
        .iter()
        .find(|row| row["slug"] == json!("cli"))
        .expect("cli seed");
    assert_eq!(cli["usage"], json!(1), "usage counts non-deleted refs only");
    assert_eq!(cli["tickets"], json!(2), "guard number keeps tombstones");

    // The folded TCK-0027 fix: every /api JSON response (success AND the
    // routing-miss envelope) carries Cache-Control: no-store, so
    // Back/Forward never replays a stale envelope.
    let reply = request(port, "GET", "/api/health", &[], None);
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("cache-control"), "no-store");
    let reply = request(port, "GET", "/api/tasks/TCK-0004/chain", &[], None);
    assert_eq!(reply.header("cache-control"), "no-store");
    let reply = request(port, "GET", "/api/no-such-route", &[], None);
    assert_eq!(reply.status, 404);
    assert_eq!(reply.header("cache-control"), "no-store");

    // Closing the cycle over the chain fixture: the add response carries
    // the CLI warning line VERBATIM in `warning` (TCK-0028's banner
    // contract — the SPA renders these exact bytes, never re-formatted).
    let closing = ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/links",
        Some(r#"{"kind":"blocked-by","other":"TCK-0004"}"#),
    );
    assert_eq!(
        closing["cycle"],
        json!(["TCK-0001", "TCK-0002", "TCK-0003", "TCK-0004", "TCK-0001"])
    );
    assert_eq!(
        closing["warning"],
        json!("⚠ blocks cycle detected: TCK-0001 → TCK-0002 → TCK-0003 → TCK-0004 → TCK-0001"),
        "the warning field is the CLI markdown line byte-for-byte"
    );
}

#[test]
fn chain_route_survives_a_2000_deep_chain() {
    // Regression (TCK-0028 Run 3, F1): a ~1450-deep chain GET used to
    // overflow the tokio worker's 2 MB stack and ABORT the whole
    // `ticket serve` process — every client of the server died with it.
    // Now: 200 with the full path, and the process lives on.
    let server = api_server("TCK");
    let port = server.port;
    const DEPTH: usize = 2000;
    for k in 1..=DEPTH {
        create(port, &format!("Deep {k}"));
    }
    // Ascending order keeps every add's own cycle DFS one hop deep (the
    // new leaf blocks nothing yet) — the BUILD never recurses, only the
    // chain walk's shape is under test here.
    for k in 2..=DEPTH {
        ok(
            port,
            "POST",
            &format!("/api/tasks/TCK-{k:04}/links"),
            Some(&format!(
                r#"{{"kind":"blocked-by","other":"TCK-{:04}"}}"#,
                k - 1
            )),
        );
    }
    let chain = ok(
        port,
        "GET",
        &format!("/api/tasks/TCK-{DEPTH:04}/chain"),
        None,
    );
    assert_eq!(chain["id"], json!("TCK-2000"));
    let expected: Vec<String> = (1..DEPTH).rev().map(|k| format!("TCK-{k:04}")).collect();
    assert_eq!(chain["chain"], json!(expected), "the full 1999-link path");
    // The process survived the walk: it still answers.
    ok(port, "GET", "/api/health", None);
}

// --- TCK-0064: the brief route -------------------------------------------------------

#[test]
fn brief_route_returns_the_rendered_brief() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "The briefed ticket");
    create(port, "The deleted twin");
    ok(
        port,
        "PUT",
        "/api/tasks/TCK-0001/desc",
        Some(r#"{"content":"Do the thing, carefully.\n"}"#),
    );
    ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions",
        Some(r#"{"question":"Which way?"}"#),
    );
    let brief = ok(port, "GET", "/api/tasks/TCK-0001/brief", None);
    assert_eq!(brief["id"], json!("TCK-0001"));
    assert!(brief["revision"].is_string());
    let text = brief["brief"].as_str().expect("brief string");
    assert!(
        text.starts_with("# Brief · TCK-0001 — The briefed ticket"),
        "{text}"
    );
    assert!(text.contains("Do the thing, carefully."));
    assert!(text.contains("q-000001"));
    assert!(text.contains("## Reporting back"));
    // Soft-deleted and unknown ids share the not-found envelope.
    ok(port, "DELETE", "/api/tasks/TCK-0002", None);
    let (code, body) = status(port, "GET", "/api/tasks/TCK-0002/brief", None);
    assert_eq!(code, 404);
    assert_eq!(error_code(&body), "not-found");
    let (code, body) = status(port, "GET", "/api/tasks/TCK-9999/brief", None);
    assert_eq!(code, 404);
    assert_eq!(error_code(&body), "not-found");
    // The house no-store header rides the route like every /api reply.
    let reply = request(port, "GET", "/api/tasks/TCK-0001/brief", &[], None);
    assert_eq!(reply.header("cache-control"), "no-store");
}

/// TCK-0103 over the API (the server shares the cores): two directories
/// carrying one id — KITE-0004-FromA (registered) plus a merged-in
/// KITE-0004-FromB — never panic and never pick. A PATCH commits but its
/// mirror side rides the 409 ok:true warnings channel with both dirs
/// untouched; GET /api/sync reports the duplicate records; POST /api/sync
/// aimed at a duplicate path refuses with a Conflict (409 ok:false) and
/// the manual fix; asset bytes refuse the same way.
#[test]
fn duplicate_id_dirs_conflict_over_the_api_without_a_pick() {
    let server = api_server("KITE");
    let port = server.port;
    for title in ["Alpha", "Beta", "Gamma", "FromA"] {
        create(port, title);
    }
    let task_dir = server.root.join("docs/tasks");
    let dir_a = task_dir.join("KITE-0004-FromA");
    let dir_b = task_dir.join("KITE-0004-FromB");
    std::fs::create_dir_all(&dir_b).expect("mkdir FromB");
    for name in ["ticket.md", "spec.md", "questions.md"] {
        let text = std::fs::read_to_string(dir_a.join(name)).expect("generated bytes");
        std::fs::write(
            dir_b.join(name),
            text.replacen("title: FromA", "title: FromB", 1),
        )
        .expect("write FromB");
    }
    let tree = || dump_mirror_tree(&task_dir);
    let before = tree();

    let patched = request(
        port,
        "PATCH",
        "/api/tasks/KITE-0004",
        &[],
        Some(r#"{"title":"Renamed over the api"}"#),
    );
    assert_eq!(patched.status, 409, "{}", patched.body_str());
    let data = &patched.json()["data"];
    assert_eq!(data["ticket"]["title"], json!("Renamed over the api"));
    let warnings = data["warnings"].as_array().expect("warnings");
    assert_eq!(warnings.len(), 2, "{data}");
    assert!(warnings.iter().all(|w| w
        .as_str()
        .expect("warning")
        .contains("duplicate id: KITE-0004 is carried by 2 directories")));
    assert!(!task_dir.join("KITE-0004-Renamed_over_the_api").exists());

    let audit = request(port, "GET", "/api/sync", &[], None);
    assert_eq!(audit.status, 409, "{}", audit.body_str());
    let data = &audit.json()["data"];
    assert_eq!(data["counts"]["conflicts"], json!(1));
    let conflicts = data["conflicts"].as_array().expect("conflicts");
    assert_eq!(conflicts.len(), 2, "{data}");
    assert_eq!(conflicts[0]["path"], json!("docs/tasks/KITE-0004-FromA"));
    assert_eq!(conflicts[1]["path"], json!("docs/tasks/KITE-0004-FromB"));
    assert_eq!(
        conflicts[0]["duplicate"]["registered"],
        json!("docs/tasks/KITE-0004-FromA")
    );
    assert_eq!(
        conflicts[1]["commands"]["move"],
        json!("mv docs/tasks/KITE-0004-FromB docs/tasks/KITE-0005-FromB")
    );

    let refused = request(
        port,
        "POST",
        "/api/sync",
        &[],
        Some(r#"{"keep_db":["docs/tasks/KITE-0004-FromB/ticket.md"]}"#),
    );
    assert_eq!(refused.status, 409, "{}", refused.body_str());
    let body = refused.json();
    assert_eq!(body["ok"], json!(false));
    assert!(body["error"]["message"]
        .as_str()
        .expect("message")
        .contains("mv docs/tasks/KITE-0004-FromB docs/tasks/KITE-0005-FromB"));

    let ran = request(port, "POST", "/api/sync", &[], Some("{}"));
    assert_eq!(ran.status, 409, "{}", ran.body_str());
    assert_eq!(ran.json()["data"]["adoptions"], json!([]));
    assert_eq!(before, tree(), "neither directory was touched");
}

// --- history timeline feed (TCK-0119) ---------------------------------------------

#[test]
fn history_route_lists_every_status_with_the_history() {
    let server = api_server("TCK");
    let port = server.port;
    let walked = create(port, "Walked through")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let open = create(port, "Still open")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let gone = create(port, "Soft deleted")["id"]
        .as_str()
        .unwrap()
        .to_string();
    for status in ["doing", "done"] {
        ok(
            port,
            "PATCH",
            &format!("/api/tasks/{walked}"),
            Some(&format!(r#"{{"status":"{status}"}}"#)),
        );
    }
    ok(port, "DELETE", &format!("/api/tasks/{gone}"), None);

    // No status word: every status (the closed ticket included), no
    // tombstones, no documents.
    let data = ok(port, "GET", "/api/history", None);
    let ids: Vec<&str> = data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [walked.as_str(), open.as_str()]);
    let row = &data["rows"][0];
    let statuses: Vec<&str> = row["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses, ["todo", "doing", "done"]);
    assert_eq!(row["recorded"], json!(true));
    assert_eq!(row["closed_at"], row["status_changed_at"]);
    assert!(row.get("description").is_none(), "no documents: {row}");

    // Filters: status words (list semantics) and q.
    let closed = ok(port, "GET", "/api/history?status=closed", None);
    assert_eq!(closed["total"], json!(1));
    let found = ok(port, "GET", "/api/history?q=still", None);
    assert_eq!(found["rows"][0]["id"], json!(open));
    assert_eq!(found["total"], json!(1));
    // Unknown query keys stay strict.
    let (code, body) = status(port, "GET", "/api/history?limit=5", None);
    assert_eq!(code, 422, "{body}");
}
