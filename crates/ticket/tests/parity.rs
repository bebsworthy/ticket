//! TCK-0020 parity: the acceptance core. One scenario (the spec's list —
//! create → spec set → comment → question → answer → resolve → link →
//! theme rename → status moves → sync audit, plus desc set, a comment
//! close and a spec append to exercise re-anchoring) runs TWICE on twin
//! tempdir projects — once through the CLI binary, once against a
//! spawned API server — and the worlds are compared: SQLite dumps equal
//! modulo timestamps (and the revision hashes that embed them), mirror
//! trees byte-equal under the same normalization, search (FTS) results
//! equal, sync audits both clean. A second test runs the shared
//! invalid-input matrix through both surfaces and asserts the error
//! envelopes (code + message) are identical — the one-message-table
//! requirement, end to end.
//!
//! The harness is `tests/common/api.rs` (reusable; TCK-0021/0023+
//! extend it). Everything is hermetic: temp registries, temp projects,
//! ephemeral ports, injected SPA dir.

mod common;

use common::api::{
    api_server, assert_error_envelopes_equal, assert_worlds_equal, cli_expect, cli_project,
    request, run_cli,
};
use serde_json::Value;

/// Run one API step and require 200 + `ok:true`; returns the parsed body.
fn expect_ok(port: u16, method: &str, path: &str, body: Option<&str>) -> Value {
    let reply = request(port, method, path, &[], body);
    assert_eq!(
        reply.status,
        200,
        "{method} {path} -> {}\n{}",
        reply.status,
        reply.body_str()
    );
    let body = reply.json();
    assert_eq!(body["ok"], serde_json::json!(true), "{method} {path}");
    body
}

#[test]
fn cli_and_api_produce_identical_worlds() {
    let cli = cli_project("TCK");
    let api = api_server("TCK");
    let port = api.port;

    // theme add (the tickets reference it)
    cli_expect(
        &cli.registry_file,
        &cli.root,
        ["theme", "add", "Ops", "--description", "ops work"],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/themes",
        Some(r#"{"name":"Ops","description":"ops work"}"#),
    );

    // create
    cli_expect(
        &cli.registry_file,
        &cli.root,
        [
            "task",
            "new",
            "Parity ticket one",
            "--theme",
            "ops",
            "--release",
            "3",
        ],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/tasks",
        Some(r#"{"title":"Parity ticket one","theme":"ops","release":3}"#),
    );
    cli_expect(
        &cli.registry_file,
        &cli.root,
        ["task", "new", "Parity ticket two"],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/tasks",
        Some(r#"{"title":"Parity ticket two"}"#),
    );

    // spec set (with the FTS needle) + desc set
    let spec = "Line one carries parityneedle text.\nLine two.\n";
    cli_expect(
        &cli.registry_file,
        &cli.root,
        ["task", "TCK-0001", "spec", "set"],
        Some(spec),
        0,
    );
    expect_ok(
        port,
        "PUT",
        "/api/tasks/TCK-0001/spec",
        Some(&format!(
            r#"{{"content":{}}}"#,
            serde_json::to_string(spec).unwrap()
        )),
    );
    let desc = "Short description.\n";
    cli_expect(
        &cli.registry_file,
        &cli.root,
        ["task", "TCK-0001", "desc", "set"],
        Some(desc),
        0,
    );
    expect_ok(
        port,
        "PUT",
        "/api/tasks/TCK-0001/desc",
        Some(&format!(
            r#"{{"content":{}}}"#,
            serde_json::to_string(desc).unwrap()
        )),
    );

    // comment on the spec
    cli_expect(
        &cli.registry_file,
        &cli.root,
        [
            "task", "TCK-0001", "comment", "add", "--target", "spec", "--from", "L1-C1", "--to",
            "L1-C4",
        ],
        Some("first four chars"),
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/comments",
        Some(r#"{"target":"spec","from":"L1-C1","to":"L1-C4","text":"first four chars"}"#),
    );

    // question → approve → answer → resolve
    let jsonl = r#"{"question":"Ship parity?","suggestions":[{"text":"yes"},{"text":"no"}]}"#;
    cli_expect(
        &cli.registry_file,
        &cli.root,
        ["task", "TCK-0001", "question", "add"],
        Some(jsonl),
        0,
    );
    expect_ok(port, "POST", "/api/tasks/TCK-0001/questions", Some(jsonl));
    cli_expect(
        &cli.registry_file,
        &cli.root,
        [
            "task",
            "TCK-0001",
            "question",
            "approve",
            "q-000001",
            "--suggestion",
            "1",
        ],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions/q-000001/approve",
        Some(r#"{"suggestion":1}"#),
    );
    cli_expect(
        &cli.registry_file,
        &cli.root,
        [
            "task",
            "TCK-0001",
            "question",
            "answer",
            "q-000001",
            "--text",
            "Yes, ship it.",
        ],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions/q-000001/answer",
        Some(r#"{"text":"Yes, ship it."}"#),
    );
    cli_expect(
        &cli.registry_file,
        &cli.root,
        ["task", "TCK-0001", "question", "resolve", "q-000001"],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/questions/q-000001/resolve",
        None,
    );

    // link
    cli_expect(
        &cli.registry_file,
        &cli.root,
        ["task", "TCK-0001", "link", "add", "blocks", "TCK-0002"],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/links",
        Some(r#"{"kind":"blocks","other":"TCK-0002"}"#),
    );

    // theme rename
    cli_expect(
        &cli.registry_file,
        &cli.root,
        ["theme", "rename", "ops", "--name", "Operations"],
        None,
        0,
    );
    expect_ok(
        port,
        "PATCH",
        "/api/themes/ops",
        Some(r#"{"name":"Operations"}"#),
    );

    // status moves (TCK-0002 → doing → done)
    for status in ["doing", "done"] {
        cli_expect(
            &cli.registry_file,
            &cli.root,
            ["task", "TCK-0002", "move", status],
            None,
            0,
        );
        expect_ok(
            port,
            "PATCH",
            "/api/tasks/TCK-0002",
            Some(&format!(r#"{{"status":"{status}"}}"#)),
        );
    }

    // comment close (the lifecycle's other half)
    cli_expect(
        &cli.registry_file,
        &cli.root,
        ["task", "TCK-0001", "comment", "close", "c-000001"],
        None,
        0,
    );
    expect_ok(
        port,
        "PATCH",
        "/api/tasks/TCK-0001/comments/c-000001",
        Some(r#"{"status":"closed"}"#),
    );

    // spec append (the comment re-anchors through the store's write path)
    let more = "Line three after append.\n";
    cli_expect(
        &cli.registry_file,
        &cli.root,
        ["task", "TCK-0001", "spec", "append"],
        Some(more),
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/tasks/TCK-0001/spec/append",
        Some(&format!(
            r#"{{"content":{}}}"#,
            serde_json::to_string(more).unwrap()
        )),
    );

    // sync audit: both twins converge clean (the mirror invariance).
    cli_expect(&cli.registry_file, &cli.root, ["sync", "--json"], None, 0);
    let audit = expect_ok(port, "GET", "/api/sync", None);
    assert_eq!(
        audit["data"]["counts"]["conflicts"],
        serde_json::json!(0),
        "api twin drifted"
    );
    assert_eq!(audit["data"]["counts"]["missing"], serde_json::json!(0));

    // FTS parity: identical search results (score + hits) on both twins.
    let cli_search = run_cli(
        &cli.registry_file,
        &cli.root,
        ["search", "parityneedle", "--json"],
        None,
    );
    assert_eq!(cli_search.status.code(), Some(0));
    let api_search = request(port, "GET", "/api/search?q=parityneedle", &[], None);
    assert_eq!(api_search.status, 200);
    let cli_body: Value = serde_json::from_slice(&cli_search.stdout).expect("cli search json");
    let api_body: Value = serde_json::from_slice(&api_search.body).expect("api search json");
    assert_eq!(cli_body["ok"], serde_json::json!(true));
    assert_eq!(
        cli_body["data"], api_body["data"],
        "search payloads differ between the twins"
    );

    // THE assertion: same database, same mirror tree.
    assert_worlds_equal(&cli.root, &api.root, &api.root.join("docs/tasks"));
}

/// The shared invalid-input matrix: every input the CLI rejects, the API
/// rejects with the SAME code + message (one message table), at the
/// kind-mapped HTTP status.
#[test]
fn invalid_input_matrix_matches_between_cli_and_api() {
    let cli = cli_project("TCK");
    let api = api_server("TCK");
    let port = api.port;
    cli_expect(
        &cli.registry_file,
        &cli.root,
        ["task", "new", "Matrix ticket"],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/tasks",
        Some(r#"{"title":"Matrix ticket"}"#),
    );
    let spec = "Line one carries parityneedle text.\nLine two.\n";
    cli_expect(
        &cli.registry_file,
        &cli.root,
        ["task", "TCK-0001", "spec", "set"],
        Some(spec),
        0,
    );
    expect_ok(
        port,
        "PUT",
        "/api/tasks/TCK-0001/spec",
        Some(&format!(
            r#"{{"content":{}}}"#,
            serde_json::to_string(spec).unwrap()
        )),
    );

    // A matrix case, spelled once per surface.
    struct Case {
        what: &'static str,
        cli_args: Vec<String>,
        cli_stdin: Option<&'static str>,
        method: &'static str,
        path: String,
        body: Option<&'static str>,
        status: u16,
    }
    let case = |what: &'static str,
                cli_args: &[&str],
                cli_stdin: Option<&'static str>,
                method: &'static str,
                path: &str,
                body: Option<&'static str>,
                status: u16| Case {
        what,
        cli_args: cli_args.iter().map(|arg| arg.to_string()).collect(),
        cli_stdin,
        method,
        path: path.to_string(),
        body,
        status,
    };
    let cap_query = format!(
        "q={}",
        (1..=40)
            .map(|n| format!("w{n}"))
            .collect::<Vec<_>>()
            .join("%20OR%20")
    );
    let cap_plain = (1..=40)
        .map(|n| format!("w{n}"))
        .collect::<Vec<_>>()
        .join(" OR ");
    let matrix = vec![
        case(
            "missing ticket",
            &["task", "TCK-0099", "--json"],
            None,
            "GET",
            "/api/tasks/TCK-0099",
            None,
            404,
        ),
        case(
            "patch unknown field",
            &["task", "TCK-0001", "update", "--json"],
            Some(r#"{"bogus":1}"#),
            "PATCH",
            "/api/tasks/TCK-0001",
            Some(r#"{"bogus":1}"#),
            422,
        ),
        case(
            "patch bad status",
            &["task", "TCK-0001", "update", "--json"],
            Some(r#"{"status":"nope"}"#),
            "PATCH",
            "/api/tasks/TCK-0001",
            Some(r#"{"status":"nope"}"#),
            422,
        ),
        case(
            "bad link kind",
            &[
                "task", "TCK-0001", "link", "add", "bogus", "TCK-0002", "--json",
            ],
            None,
            "POST",
            "/api/tasks/TCK-0001/links",
            Some(r#"{"kind":"bogus","other":"TCK-0002"}"#),
            422,
        ),
        case(
            "empty question",
            &["task", "TCK-0001", "question", "add", "--json"],
            Some(r#"{"question":""}"#),
            "POST",
            "/api/tasks/TCK-0001/questions",
            Some(r#"{"question":""}"#),
            422,
        ),
        case(
            "bad search scope",
            &["search", "x", "--scope", "bogus", "--json"],
            None,
            "GET",
            "/api/search?q=x&scope=bogus",
            None,
            422,
        ),
        case(
            "search term cap",
            &["search", &cap_plain, "--json"],
            None,
            "GET",
            &format!("/api/search?{cap_query}"),
            None,
            422,
        ),
        case(
            "bad anchor",
            &[
                "task", "TCK-0001", "comment", "add", "--target", "spec", "--from", "X1-Y2",
                "--to", "L1-C2", "--json",
            ],
            Some("text"),
            "POST",
            "/api/tasks/TCK-0001/comments",
            Some(r#"{"target":"spec","from":"X1-Y2","to":"L1-C2","text":"text"}"#),
            422,
        ),
        case(
            "unknown theme",
            &["theme", "rename", "nope", "--name", "X", "--json"],
            None,
            "PATCH",
            "/api/themes/nope",
            Some(r#"{"name":"X"}"#),
            404,
        ),
        case(
            "restore a live ticket",
            &["task", "TCK-0001", "restore", "--json"],
            None,
            "POST",
            "/api/tasks/TCK-0001/restore",
            None,
            422,
        ),
    ];

    for entry in matrix {
        let args: Vec<&str> = entry.cli_args.iter().map(String::as_str).collect();
        let cli_run = run_cli(&cli.registry_file, &cli.root, args, entry.cli_stdin);
        assert_eq!(
            cli_run.status.code(),
            Some(1),
            "{}: cli should exit 1, got {:?} ({})",
            entry.what,
            cli_run.status.code(),
            String::from_utf8_lossy(&cli_run.stderr)
        );
        let reply = request(port, entry.method, &entry.path, &[], entry.body);
        assert_eq!(
            reply.status, entry.status,
            "{}: unexpected API status",
            entry.what
        );
        assert_error_envelopes_equal(
            &String::from_utf8_lossy(&cli_run.stdout),
            &reply.body_str(),
            entry.what,
        );
    }
}
