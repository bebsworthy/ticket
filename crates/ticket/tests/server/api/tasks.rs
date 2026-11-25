//! The task routes end to end: CRUD + content, list (the `q` filter,
//! the closed window, badge counts), strict bodies and query strings
//! (the error mapping: envelope + status per kind), the purge
//! confirmation rule, the history feed and the brief, and the TCK-0137
//! stale-write 409s and claim routes.

use crate::common;
use common::api::api_server;
use common::learn::{create, error_code, fake, ok, r, request, run_cli, status};
use serde_json::{json, Value};

/// TCK-218a: `key` on the create body is `task new --key`.
#[test]
fn a_create_with_a_known_key_returns_that_ticket() {
    let server = api_server("TCK");
    let port = server.port;
    let url = "/api/projects/TCK/tasks";
    let first = ok(
        port,
        "POST",
        url,
        Some(r#"{"title":"Once","key":"run-7","status":"todo"}"#),
    );
    assert_eq!(first["key"], json!("run-7"));
    assert_eq!(first["created"], json!(true));
    let id = first["id"].as_str().expect("an id").to_string();

    // Nothing is applied, and nothing advised (todo without a spec).
    let again = ok(
        port,
        "POST",
        url,
        Some(r#"{"title":"Twice","key":"run-7","status":"todo","parent":"TCK-zzzz"}"#),
    );
    assert_eq!(again["created"], json!(false));
    assert_eq!(again["id"], first["id"]);
    assert_eq!(again["ticket"], first["ticket"]);
    assert!(again.get("warnings").is_none(), "{again}");
    let shown = ok(port, "GET", &format!("{url}/{id}"), None);
    assert_eq!(shown["key"], json!("run-7"));

    let plain = ok(port, "POST", url, Some(r#"{"title":"No key","key":null}"#));
    assert!(plain.get("key").is_none() && plain.get("created").is_none());

    for (method, path, body) in [
        ("POST", url.to_string(), r#"{"title":"Bad","key":7}"#),
        ("POST", url.to_string(), r#"{"title":"Bad","key":""}"#),
        ("PATCH", format!("{url}/{id}"), r#"{"key":"other"}"#),
    ] {
        let (code, reply) = status(port, method, &path, Some(body));
        assert_eq!(code, 422, "{body}: {reply}");
        assert_eq!(error_code(&reply), "invalid", "{body}");
    }
    let rows = ok(port, "GET", url, None);
    assert_eq!(rows["rows"].as_array().expect("rows").len(), 2);
}

#[test]
fn task_crud_and_content_routes() {
    let server = api_server("TCK");
    let port = server.port;

    // create (with options)
    let created = ok(
        port,
        "POST",
        "/api/projects/TCK/tasks",
        Some(r#"{"title":"Route matrix","theme":"core","release":1}"#),
    );
    assert_eq!(created["ticket"]["id"], json!(&r("TCK-0001")));
    assert_eq!(created["ticket"]["theme"], json!("core"));
    assert_eq!(created["ticket"]["release"], json!(1));

    // show
    let shown = ok(port, "GET", &r("/api/projects/TCK/tasks/TCK-0001"), None);
    assert_eq!(shown["ticket"]["title"], json!("Route matrix"));
    assert_eq!(shown["deleted"], json!(false));

    // update (merge-patch; null clears the optional fields)
    let patched = ok(
        port,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0001"),
        Some(r#"{"theme":null,"release":2}"#),
    );
    assert_eq!(patched["ticket"]["theme"], Value::Null);
    assert_eq!(patched["ticket"]["release"], json!(2));

    // content: set, get, append (desc + spec)
    ok(
        port,
        "PUT",
        &r("/api/projects/TCK/tasks/TCK-0001/desc"),
        Some(r#"{"content":"First description line.\n"}"#),
    );
    let desc = ok(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0001/desc"),
        None,
    );
    assert_eq!(desc["target"], json!("desc"));
    assert_eq!(desc["content"], json!("First description line.\n"));
    assert!(desc["hash"].is_string());
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/desc/append"),
        Some(r#"{"content":"Appended line.\n"}"#),
    );
    let desc = ok(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0001/desc"),
        None,
    );
    // Append joins blocks with exactly one blank line (the CLI rule).
    assert_eq!(
        desc["content"],
        json!("First description line.\n\nAppended line.\n")
    );
    ok(
        port,
        "PUT",
        &r("/api/projects/TCK/tasks/TCK-0001/spec"),
        Some(r#"{"content":"Spec body.\n"}"#),
    );
    let spec = ok(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0001/spec"),
        None,
    );
    assert_eq!(spec["target"], json!("spec"));
    assert_eq!(spec["content"], json!("Spec body.\n"));

    // the report (TCK-z7vr): empty until written, then set and append
    let report_route = r("/api/projects/TCK/tasks/TCK-0001/report");
    let empty = ok(port, "GET", &report_route, None);
    assert_eq!(empty["target"], json!("report"));
    assert_eq!(empty["content"], json!(""));
    ok(
        port,
        "PUT",
        &report_route,
        Some(r###"{"content":"## Result\nDone.\n"}"###),
    );
    ok(
        port,
        "POST",
        &format!("{report_route}/append"),
        Some(r#"{"content":"One more line.\n"}"#),
    );
    let report = ok(port, "GET", &report_route, None);
    let text = "## Result\nDone.\n\nOne more line.\n";
    assert_eq!(report["content"], json!(text));
    let shown = ok(port, "GET", &r("/api/projects/TCK/tasks/TCK-0001"), None);
    assert_eq!(shown["ticket"]["report"], json!(text));
    assert_eq!(shown["ticket"]["report_hash"], report["hash"]);
    let (code, body) = status(port, "PUT", &report_route, Some(r#"{"content":""}"#));
    assert_eq!(code, 422);
    assert_eq!(error_code(&body), "invalid");

    // empty set is refused (no --allow-empty on the API; the empty guard
    // is on canonicalized bytes — "" canonicalizes to "")
    let (code, body) = status(
        port,
        "PUT",
        &r("/api/projects/TCK/tasks/TCK-0001/spec"),
        Some(r#"{"content":""}"#),
    );
    assert_eq!(code, 422);
    assert_eq!(error_code(&body), "invalid");

    // restore-on-live is Invalid (the shared store error)
    let (code, body) = status(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/restore"),
        None,
    );
    assert_eq!(code, 422);
    assert_eq!(error_code(&body), "invalid");
    assert!(body["error"]["message"]
        .as_str()
        .expect("message")
        .contains("nothing to restore"));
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
    // TCK-0128: creation order is `(created_at, id)` — pin distinct stamps
    // so the order under test is the creation order, not a hash tie-break.
    let conn = rusqlite::Connection::open(server.root.join(".ticket/ticket.db")).expect("db");
    for n in 1..=4 {
        conn.execute(
            "UPDATE tickets SET created_at = ?1 WHERE id = ?2",
            [format!("2025-12-01T00:00:0{n}Z"), r(&format!("TCK-{n:04}"))],
        )
        .expect("pin created_at");
    }
    drop(conn);

    // The needle lives beyond row 1: the old composition reported
    // total:0 (the window was cut before the filter ran).
    let page = ok(
        port,
        "GET",
        "/api/projects/TCK/tasks?q=needle&limit=1",
        None,
    );
    assert_eq!(page["total"], json!(3), "{}", page);
    assert_eq!(page["shown"], json!(1));
    assert_eq!(page["truncated"], json!(true));
    assert_eq!(page["limit"], json!(1));
    assert_eq!(page["rows"].as_array().expect("rows").len(), 1);
    assert_eq!(page["rows"][0]["id"], json!(&r("TCK-0002"))); // creation order kept

    // Without an explicit limit the window is the CLI default (50): every
    // match fits, nothing truncated.
    let full = ok(port, "GET", "/api/projects/TCK/tasks?q=needle", None);
    assert_eq!(full["total"], json!(3), "{}", full);
    assert_eq!(full["shown"], json!(3));
    assert_eq!(full["truncated"], json!(false));

    // A needle nothing matches stays an honest empty page.
    let none = ok(
        port,
        "GET",
        "/api/projects/TCK/tasks?q=nomatch&limit=2",
        None,
    );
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
        (&r("TCK-0001"), "done"),
        (&r("TCK-0002"), "done"),
        (&r("TCK-0003"), "done"),
        (&r("TCK-0004"), "done"),
        (&r("TCK-0005"), "canceled"),
    ] {
        ok(
            port,
            "PATCH",
            &format!("/api/projects/TCK/tasks/{id}"),
            Some(&format!(r#"{{"status":"{status}"}}"#)),
        );
    }
    // Pin distinct close times out of `num` order (a foreign write — the
    // close stamps are second-precision `now`, all equal in a fast test).
    // TCK-0003/0004 tie: `(created_at, id)` DESC breaks it (TCK-0128) —
    // creation stamps are pinned too, in creation order.
    let conn = rusqlite::Connection::open(server.root.join(".ticket/ticket.db")).expect("db");
    for n in 1..=7 {
        conn.execute(
            "UPDATE tickets SET created_at = ?1 WHERE id = ?2",
            [format!("2025-12-01T00:00:0{n}Z"), r(&format!("TCK-{n:04}"))],
        )
        .expect("pin created_at");
    }
    for (id, closed_at) in [
        (&r("TCK-0001"), "2026-01-05T00:00:00Z"),
        (&r("TCK-0002"), "2026-01-01T00:00:00Z"),
        (&r("TCK-0003"), "2026-01-04T00:00:00Z"),
        (&r("TCK-0004"), "2026-01-04T00:00:00Z"),
        (&r("TCK-0005"), "2026-01-03T00:00:00Z"),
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
            .map(|row| fake(row["id"].as_str().expect("id")))
            .collect()
    };

    let full = ok(port, "GET", "/api/projects/TCK/tasks?status=closed", None);
    assert_eq!(
        ids(&full),
        ["TCK-0001", "TCK-0004", "TCK-0003", "TCK-0005", "TCK-0002"]
    );
    // The window keeps the head of THAT order — the newest closes.
    let page = ok(
        port,
        "GET",
        "/api/projects/TCK/tasks?status=closed&limit=2",
        None,
    );
    assert_eq!(ids(&page), ["TCK-0001", "TCK-0004"]);
    assert_eq!(page["total"], json!(5));
    assert_eq!(page["shown"], json!(2));
    assert_eq!(page["truncated"], json!(true));
    // A raised limit is the board's "show more": a superset, same order.
    let more = ok(
        port,
        "GET",
        "/api/projects/TCK/tasks?status=closed&limit=4",
        None,
    );
    assert_eq!(ids(&more), ["TCK-0001", "TCK-0004", "TCK-0003", "TCK-0005"]);
    // A single closed status is Closed-only too.
    let done = ok(port, "GET", "/api/projects/TCK/tasks?status=done", None);
    assert_eq!(ids(&done), ["TCK-0001", "TCK-0004", "TCK-0003", "TCK-0002"]);
    // `q` filters first and keeps the closed order.
    let needle = ok(
        port,
        "GET",
        "/api/projects/TCK/tasks?status=closed&q=c&limit=3",
        None,
    );
    assert_eq!(ids(&needle), ["TCK-0001", "TCK-0004", "TCK-0003"]);
    assert_eq!(needle["total"], json!(5));
    // Open scopes are untouched: `num` ASC.
    let open = ok(port, "GET", "/api/projects/TCK/tasks?status=open", None);
    assert_eq!(ids(&open), ["TCK-0006", "TCK-0007"]);

    // The CLI twin: TCK-0122 board order — done, then canceled, each most
    // recently closed first; `--sort num` (the hidden alias of `created`)
    // is creation order.
    let cli = run_cli(
        &server.world,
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
        &server.world,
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
    for other in [
        &r("TCK-0002"),
        &r("TCK-0003"),
        &r("TCK-0004"),
        &r("TCK-0005"),
    ] {
        ok(
            port,
            "POST",
            &r("/api/projects/TCK/tasks/TCK-0001/links"),
            Some(&format!(r#"{{"kind":"blocked-by","other":"{other}"}}"#)),
        );
    }
    ok(
        port,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0003"),
        Some(r#"{"status":"done"}"#),
    );
    ok(
        port,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0004"),
        Some(r#"{"status":"canceled"}"#),
    );
    ok(port, "DELETE", &r("/api/projects/TCK/tasks/TCK-0005"), None);
    // Two open questions + one answered (not open) on the blocked ticket.
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions"),
        Some(r#"[{"question":"One?"},{"question":"Two?"},{"question":"Three?"}]"#),
    );
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000003/answer"),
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
    let open = ok(port, "GET", "/api/projects/TCK/tasks?status=open", None);
    let blocked = row(&open, &r("TCK-0001"));
    assert_eq!(blocked["open_questions"], json!(2), "{blocked}");
    assert_eq!(blocked["total_blockers"], json!(4), "{blocked}");
    assert_eq!(blocked["open_blockers"], json!(1), "{blocked}");
    let free = row(&open, &r("TCK-0006"));
    assert_eq!(free["open_questions"], json!(0));
    assert_eq!(free["total_blockers"], json!(0));
    assert_eq!(free["open_blockers"], json!(0));
    // The ticket fields ride unchanged beside the counts.
    assert_eq!(blocked["title"], json!("blocked"));

    // A blocker closing drops the open count to zero; the edge stays.
    ok(
        port,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0002"),
        Some(r#"{"status":"done"}"#),
    );
    let after = row(
        &ok(port, "GET", "/api/projects/TCK/tasks?status=open", None),
        &r("TCK-0001"),
    );
    assert_eq!(after["open_blockers"], json!(0), "{after}");
    assert_eq!(after["total_blockers"], json!(4), "{after}");
    // Closed scopes carry the counts too (a done blocker has none itself).
    let closed = ok(port, "GET", "/api/projects/TCK/tasks?status=closed", None);
    assert_eq!(row(&closed, &r("TCK-0002"))["open_blockers"], json!(0));

    // The CLI twin's --json rows are the same shape.
    let cli = run_cli(&server.world, &server.root, ["--json", "list"], None);
    assert_eq!(cli.status.code(), Some(0));
    let envelope: Value = serde_json::from_slice(&cli.stdout).expect("cli list envelope");
    let cli_row = row(&envelope["data"], &r("TCK-0001"));
    assert_eq!(cli_row["open_questions"], json!(2));
    assert_eq!(cli_row["total_blockers"], json!(4));
    assert_eq!(cli_row["open_blockers"], json!(0));
}

#[test]
fn strict_bodies_and_query_strings() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Strict");

    // Unknown body field → the CLI's shared parse message.
    let (code, body) = status(
        port,
        "POST",
        "/api/projects/TCK/tasks",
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
        &r("/api/projects/TCK/tasks/TCK-0001/desc"),
        Some(r#"{"content":"x","extra":true}"#),
    );
    assert_eq!(code, 422);
    assert_eq!(error_code(&body), "invalid");

    // Comment patch with both text and status.
    let (code, body) = status(
        port,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0001/comments/c-000001"),
        Some(r#"{"text":"a","status":"open"}"#),
    );
    assert_eq!(code, 422);
    assert!(body["error"]["message"]
        .as_str()
        .expect("message")
        .contains("exactly one"));

    // Unknown query parameter.
    let (code, body) = status(port, "GET", "/api/projects/TCK/tasks?bogus=1", None);
    assert_eq!(code, 422);
    assert_eq!(error_code(&body), "invalid");
    // Malformed query value.
    let (code, _) = status(port, "GET", "/api/projects/TCK/tasks?limit=xx", None);
    assert_eq!(code, 422);
    // Missing q.
    let (code, _) = status(port, "GET", "/api/projects/TCK/search", None);
    assert_eq!(code, 422);
    // Non-JSON body.
    let (code, _) = status(port, "POST", "/api/projects/TCK/tasks", Some("not json"));
    assert_eq!(code, 422);
    // Unknown kind mapping already covered by the parity matrix; the
    // 404/405 routing envelopes are pinned in tests/server/serve.rs.
}

#[test]
fn purge_requires_the_exact_confirmation_body() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Purge me");
    create(port, "Keep me");

    // ?purge=1 without a body → 422, nothing destroyed.
    let (code, body) = status(
        port,
        "DELETE",
        &r("/api/projects/TCK/tasks/TCK-0001?purge=1"),
        None,
    );
    assert_eq!(code, 422);
    assert!(body["error"]["message"]
        .as_str()
        .expect("message")
        .contains(&r("purge TCK-0001")));
    assert_eq!(
        ok(port, "GET", &r("/api/projects/TCK/tasks/TCK-0001"), None)["ticket"]["id"],
        json!(&r("TCK-0001"))
    );

    // Wrong confirmation (right shape, wrong id).
    let (code, _) = status(
        port,
        "DELETE",
        &r("/api/projects/TCK/tasks/TCK-0001?purge=1"),
        Some(&r(r#"{"confirm":"purge TCK-0002"}"#)),
    );
    assert_eq!(code, 422);

    // Extra field in the confirmation body is rejected (strict).
    let (code, _) = status(
        port,
        "DELETE",
        &r("/api/projects/TCK/tasks/TCK-0001?purge=1"),
        Some(&r(r#"{"confirm":"purge TCK-0001","force":true}"#)),
    );
    assert_eq!(code, 422);

    // Exact confirmation purges.
    let purged = ok(
        port,
        "DELETE",
        &r("/api/projects/TCK/tasks/TCK-0001?purge=1"),
        Some(&r(r#"{"confirm":"purge TCK-0001"}"#)),
    );
    assert_eq!(purged["purged"], json!(&r("TCK-0001")));
    let (code, _) = status(port, "GET", &r("/api/projects/TCK/tasks/TCK-0001"), None);
    assert_eq!(code, 404);
    // The mirror directory is gone with it.
    assert!(!server.root.join(r("docs/tasks/TCK-0001-Purge_me")).exists());

    // Soft delete + restore cycle (no purge).
    ok(port, "DELETE", &r("/api/projects/TCK/tasks/TCK-0002"), None);
    let shown = ok(port, "GET", &r("/api/projects/TCK/tasks/TCK-0002"), None);
    assert_eq!(shown["deleted"], json!(true));
    let restored = ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0002/restore"),
        None,
    );
    assert_eq!(restored["ticket"]["deleted_at"], Value::Null);
}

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
            &format!("/api/projects/TCK/tasks/{walked}"),
            Some(&format!(r#"{{"status":"{status}"}}"#)),
        );
    }
    ok(
        port,
        "DELETE",
        &format!("/api/projects/TCK/tasks/{gone}"),
        None,
    );

    // No status word: every status (the closed ticket included), no
    // tombstones, no documents.
    let data = ok(port, "GET", "/api/projects/TCK/history", None);
    let ids: Vec<&str> = data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    // TCK-0128: same-second creations tie-break by id (random) — compare
    // as a set and pick the walked row by id.
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    let mut expected = [walked.as_str(), open.as_str()];
    expected.sort_unstable();
    assert_eq!(sorted, expected);
    let row = data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(walked))
        .expect("walked row");
    let statuses: Vec<&str> = row["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses, ["backlog", "doing", "done"]);
    assert_eq!(row["recorded"], json!(true));
    assert_eq!(row["closed_at"], row["status_changed_at"]);
    assert!(row.get("description").is_none(), "no documents: {row}");

    // Filters: status words (list semantics) and q.
    let closed = ok(port, "GET", "/api/projects/TCK/history?status=closed", None);
    assert_eq!(closed["total"], json!(1));
    let found = ok(port, "GET", "/api/projects/TCK/history?q=still", None);
    assert_eq!(found["rows"][0]["id"], json!(open));
    assert_eq!(found["total"], json!(1));
    // Unknown query keys stay strict.
    let (code, body) = status(port, "GET", "/api/projects/TCK/history?limit=5", None);
    assert_eq!(code, 422, "{body}");
}

#[test]
fn brief_route_returns_the_rendered_brief() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "The briefed ticket");
    create(port, "The deleted twin");
    ok(
        port,
        "PUT",
        &r("/api/projects/TCK/tasks/TCK-0001/desc"),
        Some(r#"{"content":"Do the thing, carefully.\n"}"#),
    );
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions"),
        Some(r#"{"question":"Which way?"}"#),
    );
    let brief = ok(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0001/brief"),
        None,
    );
    assert_eq!(brief["id"], json!(&r("TCK-0001")));
    assert!(brief["revision"].is_string());
    let text = brief["brief"].as_str().expect("brief string");
    assert!(
        text.starts_with(&r("# Brief · TCK-0001 — The briefed ticket")),
        "{text}"
    );
    assert!(text.contains("Do the thing, carefully."));
    assert!(text.contains(&r("q-000001")));
    assert!(text.contains("## Reporting back"));
    assert!(!text.contains("## Assets"), "{text}");
    // TCK-5kha: with an asset, the route still equals the CLI byte for byte
    // (both call `brief_with`), and both carry the `## Assets` section.
    ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/assets?filename=mockup.html&caption=agreed"),
        Some("<!doctype html><p>mockup</p>"),
    );
    let brief = ok(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0001/brief"),
        None,
    );
    let text = brief["brief"].as_str().expect("brief string");
    assert!(
        text.contains(&r("## Assets\n\nFiles in docs/tasks/TCK-0001-")),
        "{text}"
    );
    assert!(
        text.contains(" · mockup.html · html · 28 B\n  agreed\n"),
        "{text}"
    );
    let cli = run_cli(
        &server.world,
        &server.root,
        ["--json", "task", "TCK-0001", "brief"],
        None,
    );
    assert!(cli.status.success());
    let cli: Value = serde_json::from_slice(&cli.stdout).expect("cli json");
    assert_eq!(cli["data"]["brief"], brief["brief"]);
    // Soft-deleted and unknown ids share the not-found envelope.
    ok(port, "DELETE", &r("/api/projects/TCK/tasks/TCK-0002"), None);
    let (code, body) = status(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0002/brief"),
        None,
    );
    assert_eq!(code, 404);
    assert_eq!(error_code(&body), "not-found");
    let (code, body) = status(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-9999/brief"),
        None,
    );
    assert_eq!(code, 404);
    assert_eq!(error_code(&body), "not-found");
    // The house no-store header rides the route like every /api reply.
    let reply = request(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0001/brief"),
        &[],
        None,
    );
    assert_eq!(reply.header("cache-control"), "no-store");
}

#[test]
fn stale_writes_are_409_ok_false_and_claims_need_an_actor() {
    let server = api_server("TCK");
    let port = server.port;
    let created = create(port, "Guarded");
    let id = created["ticket"]["id"].as_str().unwrap().to_string();
    let loaded = created["ticket"]["revision"].as_str().unwrap().to_string();
    ok(
        port,
        "PATCH",
        &format!("/api/projects/TCK/tasks/{id}"),
        Some(r#"{"title":"Elsewhere"}"#),
    );
    // A PATCH carrying the loaded (now stale) revision: 409 ok:false conflict.
    let (code, body) = status(
        port,
        "PATCH",
        &format!("/api/projects/TCK/tasks/{id}"),
        Some(&format!(
            r#"{{"title":"Mine","expect_revision":"{loaded}"}}"#
        )),
    );
    assert_eq!(code, 409, "{body}");
    assert_eq!(body["ok"], json!(false));
    assert_eq!(error_code(&body), "conflict");
    assert_eq!(body["error"]["details"]["expected_revision"], json!(loaded));
    // The content GET carries the revision; a stale PUT is refused the same way.
    let desc = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/{id}/desc"),
        None,
    );
    let current = desc["revision"].as_str().unwrap().to_string();
    let (code, body) = status(
        port,
        "PUT",
        &format!("/api/projects/TCK/tasks/{id}/desc"),
        Some(&format!(
            r#"{{"content":"Mine.\n","expect_revision":"{loaded}"}}"#
        )),
    );
    assert_eq!((code, error_code(&body)), (409, "conflict"), "{body}");
    assert_eq!(
        ok(
            port,
            "GET",
            &format!("/api/projects/TCK/tasks/{id}/desc"),
            None
        )["content"],
        json!("")
    );
    ok(
        port,
        "PUT",
        &format!("/api/projects/TCK/tasks/{id}/desc"),
        Some(&format!(
            r#"{{"content":"Mine.\n","expect_revision":"{current}"}}"#
        )),
    );
    // No server identity: claim is 422 invalid (the CLI's exit-1 Invalid).
    let (code, body) = status(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/claim"),
        None,
    );
    assert_eq!((code, error_code(&body)), (422, "invalid"), "{body}");
}

/// TCK-rcvp: the server never detects an agent, in the project it booted
/// with or in one it opens later — a click is the human. An explicit
/// `TICKET_ACTOR` is honored, agent or not.
#[test]
fn a_server_started_by_an_agent_records_the_human() {
    if !common::require_git() {
        return;
    }
    let human = |server: &common::api::ApiServer, root: &std::path::Path| {
        for args in [&["init", "-q"][..], &["config", "user.name", "Ada"][..]] {
            let out = server
                .world
                .command("git")
                .current_dir(root)
                .args(args)
                .output();
            assert!(out.expect("git runs").status.success(), "git {args:?}");
        }
    };
    let creator = |port: u16, code: &str| {
        let created = ok(
            port,
            "POST",
            &format!("/api/projects/{code}/tasks"),
            Some(r#"{"title":"Clicked"}"#),
        );
        created["ticket"]["status_history"][0]["actor"].clone()
    };
    let server = common::serve::Server::spawn(
        common::serve::ServeOpts::new("TCK")
            .project("ALP", "second")
            .env("CLAUDECODE", "1")
            .env("TICKET_AGENT", "codex"),
    );
    human(&server, &server.root);
    human(&server, &server.extra_roots[0]);
    assert_eq!(creator(server.port, "TCK"), json!("Ada"));
    assert_eq!(creator(server.port, "ALP"), json!("Ada"));

    let server = common::api::api_server_with_env("TCK", &[("TICKET_ACTOR", "agent:codex")]);
    assert_eq!(creator(server.port, "TCK"), json!("agent:codex"));
}

#[test]
fn claim_routes_answer_200_409_and_unclaim() {
    let server = common::api::api_server_with_env("TCK", &[("TICKET_ACTOR", "server-agent")]);
    let port = server.port;
    let id = create(port, "Claim me")["ticket"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let claimed = ok(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/claim"),
        None,
    );
    assert_eq!(claimed["ticket"]["assignee"], json!("server-agent"));
    assert_eq!(claimed["ticket"]["status"], json!("doing"));
    let (code, body) = status(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/claim"),
        None,
    );
    assert_eq!((code, error_code(&body)), (409, "conflict"), "{body}");
    assert_eq!(body["ok"], json!(false));
    assert_eq!(body["error"]["details"]["assignee"], json!("server-agent"));
    let released = ok(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/unclaim"),
        None,
    );
    assert_eq!(released["ticket"]["assignee"], Value::Null);
    // A non-empty body is refused (empty-body routes, like restore).
    let (code, _) = status(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/claim"),
        Some("x"),
    );
    assert_eq!(code, 422);
}

/// TCK-6whs: the API twins of `claim --ttl`, `heartbeat` and `reclaim`.
#[test]
fn lease_routes_claim_renew_and_reclaim() {
    let server = common::api::api_server_with_env("TCK", &[("TICKET_ACTOR", "server-agent")]);
    let port = server.port;
    let id = create(port, "Lease me")["ticket"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let path = |verb: &str| format!("/api/projects/TCK/tasks/{id}/{verb}");
    let db = |sql: &str| {
        let conn = rusqlite::Connection::open(server.root.join(".ticket/ticket.db")).unwrap();
        conn.execute(sql, []).unwrap();
    };
    // The duration is judged before anything is written.
    let bad = status(port, "POST", &path("claim"), Some(r#"{"ttl":"soon"}"#));
    assert_eq!((bad.0, error_code(&bad.1)), (422, "invalid"), "{}", bad.1);
    let claimed = ok(port, "POST", &path("claim"), Some(r#"{"ttl":"2h"}"#));
    assert_eq!(claimed["ticket"]["lease"]["ttl"], json!(7200));
    assert!(claimed["ticket"]["claimed_at"].is_string(), "{claimed}");
    let beat = ok(port, "POST", &path("heartbeat"), None);
    assert_eq!(beat["assignee"], "server-agent");
    assert_eq!(beat["lease"]["ttl"], json!(7200), "its own length");
    let beat = ok(port, "POST", &path("heartbeat"), Some(r#"{"ttl":"30m"}"#));
    assert_eq!(beat["lease"]["ttl"], json!(1800));
    // Running: 409, and it says until when.
    let (code, body) = status(port, "POST", &path("reclaim"), None);
    assert_eq!((code, error_code(&body)), (409, "conflict"), "{body}");
    assert_eq!(body["error"]["details"]["lease"], beat["lease"]);
    db("UPDATE tickets SET assignee = 'gone', lease_expires_at = '2020-01-01T00:00:00Z'");
    let (code, body) = status(port, "POST", &path("claim"), None);
    assert_eq!((code, error_code(&body)), (409, "conflict"), "{body}");
    let taken = ok(port, "POST", &path("reclaim"), Some(r#"{"ttl":"1h"}"#));
    assert_eq!(taken["ticket"]["assignee"], "server-agent");
    assert_eq!(taken["ticket"]["lease"]["ttl"], json!(3600));
    // Another holder's.
    db("UPDATE tickets SET assignee = 'gone'");
    let (code, body) = status(port, "POST", &path("heartbeat"), None);
    assert_eq!((code, error_code(&body)), (409, "conflict"), "{body}");
    let (code, _) = status(port, "POST", &path("heartbeat"), Some(r#"{"for":"1h"}"#));
    assert_eq!(code, 422, "an unknown key");
}

/// TCK-e97g: the templates route has what `template list` has; a POST with
/// `template` creates from it, a field of the body wins, `null` too.
#[test]
fn templates_list_and_create() {
    let server = api_server("TCK");
    let port = server.port;
    let dir = server.root.join("docs/tasks/_templates");
    let chore = "---\ntitle: Chore\nstatus: todo\ntheme: core\nrelease: 2\n---\n\n## What\n";
    std::fs::write(dir.join("chore.md"), chore).unwrap();
    std::fs::write(dir.join("chore.spec.md"), "## Plan\n<!-- how -->\n").unwrap();
    std::fs::write(dir.join("odd.md"), "---\nowner: me\n---\n").unwrap();
    let listed = ok(port, "GET", "/api/projects/TCK/templates", None);
    let names: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["bug", "chore", "feature", "odd", "spike"]);
    assert_eq!(
        listed[1],
        json!({
            "name": "chore", "title": "Chore", "status": "todo", "theme": "core", "release": 2,
            "description": "## What\n", "spec": "## Plan\n<!-- how -->\n",
        })
    );
    assert!(listed[3]["problem"].as_str().unwrap().contains("owner"));
    let cli = server
        .world
        .cli(&server.root)
        .run(["--json", "template", "list"]);
    assert_eq!(cli.json()["data"], listed);

    let make = |body: Value| {
        let body = body.to_string();
        ok(port, "POST", "/api/projects/TCK/tasks", Some(&body))
    };
    let made = make(json!({"title": "One", "template": "chore"}));
    assert_eq!(made["ticket"]["status"], "todo");
    assert_eq!(made["ticket"]["theme"], "core");
    assert_eq!(made["ticket"]["release"], 2);
    assert_eq!(made["ticket"]["description"], "## What\n");
    assert_eq!(made["ticket"]["spec"], "## Plan\n<!-- how -->\n");
    assert_eq!(made["warnings"][0]["kind"], "todo_without_spec");
    let other = make(json!({
        "title": "Two", "template": "chore", "status": "backlog", "theme": null, "release": null,
    }));
    assert_eq!(other["ticket"]["status"], "backlog");
    assert_eq!(other["ticket"]["theme"], Value::Null);
    assert_eq!(other["ticket"]["release"], Value::Null);
    let none = make(json!({"title": "Three", "template": null}));
    assert_eq!(none["ticket"]["description"], "");
    let full = make(json!({"title": "Four"}));
    let spec = format!(
        "/api/projects/TCK/tasks/{}/spec",
        full["id"].as_str().unwrap()
    );
    ok(
        port,
        "PUT",
        &spec,
        Some(r###"{"content":"## Plan\nDo it.\n"}"###),
    );

    // Whether the spec is blank, on each row, whatever its status.
    let rows = ok(port, "GET", "/api/projects/TCK/tasks", None);
    let blank = |title: &str| {
        let rows = rows["rows"].as_array().unwrap();
        rows.iter().find(|row| row["title"] == title).unwrap()["spec_blank"].clone()
    };
    assert_eq!(
        ["One", "Two", "Three", "Four"].map(blank),
        [json!(true), json!(true), json!(true), json!(false)]
    );
    let done = format!("/api/projects/TCK/tasks/{}", full["id"].as_str().unwrap());
    ok(port, "PATCH", &done, Some(r#"{"status":"done"}"#));
    let closed = ok(port, "GET", "/api/projects/TCK/tasks?status=closed", None);
    assert_eq!(closed["rows"][0]["spec_blank"], false);

    for (body, want, kind) in [
        (json!({"title": "X", "template": "odd"}), 422, "invalid"),
        (json!({"title": "X", "template": "nope"}), 404, "not-found"),
        (json!({"title": "X", "template": "../up"}), 404, "not-found"),
        (json!({"title": "X", "template": 3}), 422, "invalid"),
    ] {
        let text = body.to_string();
        let (code, answer) = status(port, "POST", "/api/projects/TCK/tasks", Some(&text));
        assert_eq!((code, error_code(&answer)), (want, kind), "{body} {answer}");
    }
    let open = ok(port, "GET", "/api/projects/TCK/tasks", None)["total"].clone();
    assert_eq!(open, 3, "nothing else created");
    // A PATCH takes no template.
    let (code, _) = status(port, "PATCH", &done, Some(r#"{"template":"bug"}"#));
    assert_eq!(code, 422);
}

/// TCK-ma7j: a POST without a status creates in backlog; a POST or PATCH
/// into todo without a spec answers 200 with the CLI's warning object.
#[test]
fn todo_without_a_spec_warns_with_http_200() {
    let server = api_server("TCK");
    let port = server.port;
    let warned = |data: &Value| data["warnings"][0]["kind"] == "todo_without_spec";

    let created = create(port, "No status");
    assert_eq!(created["ticket"]["status"], "backlog");
    assert!(created.get("warnings").is_none(), "{created}");
    let id = created["id"].as_str().unwrap().to_string();
    let path = format!("/api/projects/TCK/tasks/{id}");
    // `ok` asserts the 200.
    let moved = ok(port, "PATCH", &path, Some(r#"{"status":"todo"}"#));
    assert!(warned(&moved), "{moved}");
    assert_eq!(moved["warnings"][0]["data"], json!({ "id": id }));
    ok(port, "PATCH", &path, Some(r#"{"status":"idea"}"#));
    ok(
        port,
        "PUT",
        &format!("{path}/spec"),
        Some(r##"{"content":"# Plan\n\nDo it.\n"}"##),
    );
    let moved = ok(port, "PATCH", &path, Some(r#"{"status":"todo"}"#));
    assert!(moved.get("warnings").is_none(), "{moved}");

    let born = ok(
        port,
        "POST",
        "/api/projects/TCK/tasks",
        Some(r#"{"title":"Born in todo","status":"todo"}"#),
    );
    assert!(warned(&born), "{born}");
}

/// TCK-8aa8: a PATCH into doing with an open blocker answers 200 with the
/// CLI's warning object.
#[test]
fn starting_with_an_open_blocker_warns_with_http_200() {
    let server = api_server("TCK");
    let port = server.port;
    let id = |created: Value| created["id"].as_str().unwrap().to_string();
    let (blocked, blocker) = (
        id(create(port, "Blocked")),
        id(create(port, "First things first")),
    );
    let path = format!("/api/projects/TCK/tasks/{blocked}");
    ok(
        port,
        "POST",
        &format!("{path}/links"),
        Some(&json!({ "kind": "blocked-by", "other": blocker }).to_string()),
    );
    // `ok` asserts the 200.
    let advice = json!({
        "id": blocked,
        "blockers": [{ "kind": "blocked", "blocker": blocker, "via": null }],
    });
    let moved = ok(port, "PATCH", &path, Some(r#"{"status":"doing"}"#));
    assert_eq!(moved["warnings"][0]["kind"], "open_blockers", "{moved}");
    assert_eq!(moved["warnings"][0]["data"], advice);
    let moved = ok(port, "PATCH", &path, Some(r#"{"status":"backlog"}"#));
    assert!(moved.get("warnings").is_none(), "{moved}");
}

/// TCK-3ejs: the CLI's hint on `done` without a report is not in a response.
#[test]
fn done_without_a_report_says_nothing_over_http() {
    let server = api_server("TCK");
    let port = server.port;
    let created = create(port, "No report");
    let path = format!(
        "/api/projects/TCK/tasks/{}",
        created["id"].as_str().unwrap()
    );
    let moved = ok(port, "PATCH", &path, Some(r#"{"status":"done"}"#));
    assert_eq!(moved["ticket"]["status"], "done");
    for channel in ["warnings", "notes", "hints"] {
        assert!(moved.get(channel).is_none(), "{moved}");
    }
    assert!(!moved.to_string().contains("report template"), "{moved}");
}

/// TCK-s19b: a PATCH and a claim take a `reason`; the next PATCH of the same
/// status adds one, guarded by the revision the page last read.
#[test]
fn a_patch_and_a_claim_take_a_reason() {
    let server = common::api::api_server_with_env("TCK", &[("TICKET_ACTOR", "ada")]);
    let port = server.port;
    let id = create(port, "Probe")["id"].as_str().unwrap().to_string();
    let path = format!("/api/projects/TCK/tasks/{id}");
    let moved = ok(
        port,
        "PATCH",
        &path,
        Some(r#"{"status":"todo","reason":"small"}"#),
    );
    assert_eq!(moved["status_notes"][0]["text"], "small", "{moved}");
    let revision = moved["ticket"]["revision"].clone();
    let body = json!({ "status": "todo", "reason": "and clear", "expect_revision": revision });
    let noted = ok(port, "PATCH", &path, Some(&body.to_string()));
    assert_eq!(noted["ticket"]["revision"], revision);
    assert_eq!(noted["status_notes"][1]["text"], "and clear");
    assert!(noted.get("warnings").is_none(), "{noted}");
    let claim = format!("{path}/claim");
    let refused = request(port, "POST", &claim, &[], Some(r#"{"why":"x"}"#));
    assert_eq!(refused.status, 422, "{}", refused.body_str());
    let claimed = ok(port, "POST", &claim, Some(r#"{"reason":"mine"}"#));
    assert_eq!(claimed["status_notes"][2]["status"], "doing");
    assert_eq!(claimed["status_notes"][2]["text"], "mine");
    let show = ok(port, "GET", &path, None);
    assert_eq!(show["status_notes"], claimed["status_notes"]);
    let history = ok(port, "GET", "/api/projects/TCK/history", None);
    assert_eq!(history["rows"][0]["status_notes"], claimed["status_notes"]);
}
