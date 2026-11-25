//! TCK-0020 parity: the acceptance core. One scenario (the spec's list —
//! create → spec set → comment → question → answer → resolve → link →
//! theme rename → status moves → sync audit, plus desc set, a comment
//! close and a spec append to exercise re-anchoring) runs TWICE on twin
//! tempdir projects — once through the CLI binary, once against a
//! spawned API server — and the worlds are compared: SQLite dumps equal
//! modulo timestamps (and the revision hashes that embed them), mirror
//! trees byte-equal under the same normalization, search (FTS) results
//! equal, sync audits both clean. TCK-0pk8 extended the scenario to every
//! other write the CLI and API share: claim → unclaim, desc append,
//! comment reopen → edit → remove, a field update, link remove, asset
//! remove, theme add → delete, delete → restore, and board order
//! (`order <status> set` ↔ PATCH `position`). Purge stays in
//! `api/tasks.rs` (its confirmation body has no CLI twin); the work
//! stream routes have their own parity in `streams.rs`.
//!
//! A second test runs the shared invalid-input matrix (including a stale
//! `expect_revision` 409) through both surfaces and asserts the error
//! envelopes (code + message) are identical — the one-message-table
//! requirement, end to end.
//!
//! The harness is `tests/common/api.rs` (reusable; TCK-0021/0023+
//! extend it). Everything is hermetic: temp registries, temp projects,
//! ephemeral ports, injected SPA dir.

use crate::common;

use std::path::Path;

use common::api::{
    api_server_with_env, assert_error_envelopes_equal, assert_worlds_equal, cli_project, Reply,
};
use common::cli::Out;
use common::ids::Ids;
use serde_json::Value;

/// Both twins' actor (claims need one; authored rows carry it).
const ACTOR: &str = "parity-agent";

/// TCK-97av: a rich-question validation error (exit 1 / 422 alike).
const TWO_RECOMMENDED: &str = r#"{"question":"q","suggestions":[{"text":"a","recommended":true},{"text":"b","recommended":true}]}"#;

// TCK-0128: ids are random hash ids, so the two twins allocate DIFFERENT
// ids for the same scenario. Each world keeps its own placeholder map
// (`TCK-0001` = that world's first ticket): CLI steps translate through
// `CLI_IDS`, API steps through `API_IDS`, and every cross-world comparison
// maps each side's real ids back to placeholders first.
thread_local! {
    static CLI_IDS: Ids = Ids::new();
    static API_IDS: Ids = Ids::new();
}

/// Placeholders → this test's API-world ids.
fn api_r(text: &str) -> String {
    API_IDS.with(|ids| ids.real(text))
}

fn request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Reply {
    let body = body.map(api_r);
    let reply = common::api::request(port, method, &api_r(path), headers, body.as_deref());
    if method == "POST"
        && path.split('?').next() == Some("/api/projects/TCK/tasks")
        && reply.status == 200
    {
        if let Some(id) = reply.json()["data"]["ticket"]["id"].as_str() {
            API_IDS.with(|ids| {
                ids.learn(id);
            });
        }
    }
    let path_only = path.split('?').next().unwrap_or(path);
    if method == "POST"
        && ["/comments", "/questions", "/assets"]
            .iter()
            .any(|tail| path_only.ends_with(tail))
        && reply.status == 200
    {
        API_IDS.with(|ids| ids.learn_new_ids(&reply.body_str()));
    }
    reply
}

fn request_bytes(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Reply {
    let reply = common::api::request_bytes(port, method, &api_r(path), headers, body);
    if method == "POST" && reply.status == 200 {
        API_IDS.with(|ids| ids.learn_new_ids(&reply.body_str()));
    }
    reply
}

/// One CLI step as [`ACTOR`] (the API twin runs as the same actor).
fn run_cli<I, S>(world: &common::World, cwd: &Path, args: I, stdin: Option<&str>) -> Out
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let real = |text: &str| CLI_IDS.with(|ids| ids.real(text));
    let args: Vec<String> = args.into_iter().map(|arg| real(arg.as_ref())).collect();
    let mut cli = world.cli(cwd).actor(ACTOR);
    if let Some(text) = stdin {
        cli = cli.stdin(real(text));
    }
    let out = cli.run(&args);
    let creates = args
        .windows(2)
        .any(|pair| pair[0] == "task" && pair[1] == "new");
    if creates && out.code == 0 {
        CLI_IDS.with(|ids| {
            ids.learn_output(&out.stdout);
        });
    }
    // TCK-0131/TCK-5yyv: comment, question and asset ids are random —
    // learn them on add.
    let adds = args.windows(2).any(|pair| {
        ["comment", "question", "asset"].contains(&pair[0].as_str()) && pair[1] == "add"
    });
    if adds && out.code == 0 {
        CLI_IDS.with(|ids| ids.learn_new_ids(&out.stdout));
    }
    out
}

fn cli_expect<I, S>(world: &common::World, cwd: &Path, args: I, stdin: Option<&str>, code: i32)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let output = run_cli(world, cwd, args, stdin);
    assert_eq!(
        output.code, code,
        "cli step failed:\nstdout: {}\nstderr: {}",
        output.stdout, output.stderr,
    );
}

fn cli_fake(text: &str) -> String {
    CLI_IDS.with(|ids| ids.fake(text))
}

fn api_fake(text: &str) -> String {
    API_IDS.with(|ids| ids.fake(text))
}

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
    let api = api_server_with_env("TCK", &[("TICKET_ACTOR", ACTOR)]);
    let port = api.port;

    // theme add (the tickets reference it)
    cli_expect(
        &cli.world,
        &cli.root,
        ["theme", "add", "Ops", "--description", "ops work"],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/themes",
        Some(r#"{"name":"Ops","description":"ops work"}"#),
    );

    // create
    cli_expect(
        &cli.world,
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
        "/api/projects/TCK/tasks",
        Some(r#"{"title":"Parity ticket one","theme":"ops","release":3}"#),
    );
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "new", "Parity ticket two"],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks",
        Some(r#"{"title":"Parity ticket two"}"#),
    );

    // spec set (with the FTS needle) + desc set
    let spec = "Line one carries parityneedle text.\nLine two.\n";
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "spec", "set"],
        Some(spec),
        0,
    );
    expect_ok(
        port,
        "PUT",
        "/api/projects/TCK/tasks/TCK-0001/spec",
        Some(&format!(
            r#"{{"content":{}}}"#,
            serde_json::to_string(spec).unwrap()
        )),
    );
    // TCK-z7vr: report set + append (a new mirror file on both sides)
    let report = "## Result\nreportneedle landed.\n";
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "report", "set"],
        Some(report),
        0,
    );
    expect_ok(
        port,
        "PUT",
        "/api/projects/TCK/tasks/TCK-0001/report",
        Some(&format!(
            r#"{{"content":{}}}"#,
            serde_json::to_string(report).unwrap()
        )),
    );
    let checked = "## Checked\nBoth twins.\n";
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "report", "append"],
        Some(checked),
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/report/append",
        Some(&format!(
            r#"{{"content":{}}}"#,
            serde_json::to_string(checked).unwrap()
        )),
    );
    let desc = "Short description.\n";
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "desc", "set"],
        Some(desc),
        0,
    );
    expect_ok(
        port,
        "PUT",
        "/api/projects/TCK/tasks/TCK-0001/desc",
        Some(&format!(
            r#"{{"content":{}}}"#,
            serde_json::to_string(desc).unwrap()
        )),
    );

    // comment on the spec
    cli_expect(
        &cli.world,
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
        "/api/projects/TCK/tasks/TCK-0001/comments",
        Some(r#"{"target":"spec","from":"L1-C1","to":"L1-C4","text":"first four chars"}"#),
    );

    // question → approve → answer → resolve → reopen (TCK-97av: every
    // rich key, so the twins' stored bodies are compared too)
    let jsonl = r#"{"question":"Ship parity?","context":"Why: the twins must agree.","suggestions":[{"text":"yes","detail":"Ship *now*.","recommended":true},{"text":"no"}],"default":2,"blocking":true,"multiple":true}"#;
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "question", "add"],
        Some(jsonl),
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/questions",
        Some(jsonl),
    );
    cli_expect(
        &cli.world,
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
        "/api/projects/TCK/tasks/TCK-0001/questions/q-000001/approve",
        Some(r#"{"suggestion":1}"#),
    );
    cli_expect(
        &cli.world,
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
        "/api/projects/TCK/tasks/TCK-0001/questions/q-000001/answer",
        Some(r#"{"text":"Yes, ship it."}"#),
    );
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "question", "resolve", "q-000001"],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/questions/q-000001/resolve",
        None,
    );
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "question", "reopen", "q-000001"],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/questions/q-000001/reopen",
        None,
    );
    // TCK-sydn: the PATCH twin of `question edit` (changed options — the
    // reopened question has no approval left; the answer stays).
    let edited = r#"{"question":"Ship parity, both twins?","context":"Why: the twins must agree.","suggestions":[{"text":"yes","detail":"Ship *now*, both.","recommended":true},{"text":"no"},{"text":"later"}],"default":3,"multiple":true}"#;
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "question", "edit", "q-000001"],
        Some(edited),
        0,
    );
    expect_ok(
        port,
        "PATCH",
        "/api/projects/TCK/tasks/TCK-0001/questions/q-000001",
        Some(edited),
    );
    // TCK-6cbv: the decision changes and the clarify flag — unanswer
    // (open again), clarify with a note, two approvals on the now-multiple
    // question (the second adds; the first cleared the flag), unapprove all.
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "question", "unanswer", "q-000001"],
        None,
        0,
    );
    expect_ok(
        port,
        "DELETE",
        "/api/projects/TCK/tasks/TCK-0001/questions/q-000001/answer",
        None,
    );
    cli_expect(
        &cli.world,
        &cli.root,
        [
            "task",
            "TCK-0001",
            "question",
            "clarify",
            "q-000001",
            "--note",
            "Why later?",
        ],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/questions/q-000001/clarify",
        Some(r#"{"note":"Why later?"}"#),
    );
    for n in ["1", "3"] {
        cli_expect(
            &cli.world,
            &cli.root,
            [
                "task",
                "TCK-0001",
                "question",
                "approve",
                "q-000001",
                "--suggestion",
                n,
            ],
            None,
            0,
        );
        expect_ok(
            port,
            "POST",
            "/api/projects/TCK/tasks/TCK-0001/questions/q-000001/approve",
            Some(&format!("{{\"suggestion\":{n}}}")),
        );
    }
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "question", "unapprove", "q-000001"],
        None,
        0,
    );
    expect_ok(
        port,
        "DELETE",
        "/api/projects/TCK/tasks/TCK-0001/questions/q-000001/approve",
        None,
    );

    // link
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "link", "add", "blocks", "TCK-0002"],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/links",
        Some(r#"{"kind":"blocks","other":"TCK-0002"}"#),
    );

    // assets (TCK-0087): the same bytes land through the CLI (file source)
    // and the API (raw POST) — identical rows (modulo timestamps), so the
    // world compare covers the asset table, and the byte routes return
    // byte-equal bodies.
    let asset_bytes: &[u8] = b"parity asset bytes\nsecond line\n";
    let cli_asset = cli.root.join("parity-asset.txt");
    std::fs::write(&cli_asset, asset_bytes).expect("write cli asset source");
    let api_asset = api.root.join("parity-asset.txt");
    std::fs::write(&api_asset, asset_bytes).expect("write api asset source");
    cli_expect(
        &cli.world,
        &cli.root,
        [
            "task",
            "TCK-0001",
            "asset",
            "add",
            cli_asset.to_str().expect("utf8"),
            "--name",
            "parity-asset.txt",
            "--caption",
            "parity shot",
        ],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/assets?filename=parity-asset.txt&caption=parity%20shot",
        Some(std::str::from_utf8(asset_bytes).expect("utf8 asset")),
    );
    // Byte routes agree (and both verify against the row sha).
    let cli_out = run_cli(
        &cli.world,
        &cli.root,
        [
            "task",
            "TCK-0001",
            "asset",
            "get",
            "a-000001",
            "-o",
            cli.root.join("out.txt").to_str().expect("utf8"),
        ],
        None,
    );
    assert_eq!(cli_out.code, 0, "cli asset get");
    assert_eq!(
        std::fs::read(cli.root.join("out.txt")).expect("cli bytes"),
        asset_bytes
    );
    let fetched = request(
        port,
        "GET",
        "/api/projects/TCK/tasks/TCK-0001/assets/a-000001",
        &[],
        None,
    );
    assert_eq!(fetched.status, 200, "asset byte route");
    assert_eq!(fetched.body, asset_bytes);
    // The list route rides along (metadata only, no bytes).
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "asset", "list"],
        None,
        0,
    );
    expect_ok(port, "GET", "/api/projects/TCK/tasks/TCK-0001/assets", None);

    // theme rename
    cli_expect(
        &cli.world,
        &cli.root,
        ["theme", "rename", "ops", "--name", "Operations"],
        None,
        0,
    );
    expect_ok(
        port,
        "PATCH",
        "/api/projects/TCK/themes/ops",
        Some(r#"{"name":"Operations"}"#),
    );

    // status moves (TCK-0002 → doing → done)
    for status in ["doing", "done"] {
        cli_expect(
            &cli.world,
            &cli.root,
            ["task", "TCK-0002", "move", status, "--reason", "because"],
            None,
            0,
        );
        // TCK-s19b: `--reason` ↔ the patch key.
        expect_ok(
            port,
            "PATCH",
            "/api/projects/TCK/tasks/TCK-0002",
            Some(&format!(r#"{{"status":"{status}","reason":"because"}}"#)),
        );
    }

    // comment close (the lifecycle's other half)
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "comment", "close", "c-000001"],
        None,
        0,
    );
    expect_ok(
        port,
        "PATCH",
        "/api/projects/TCK/tasks/TCK-0001/comments/c-000001",
        Some(r#"{"status":"closed"}"#),
    );

    // spec append (the comment re-anchors through the store's write path)
    let more = "Line three after append.\n";
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "spec", "append"],
        Some(more),
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/spec/append",
        Some(&format!(
            r#"{{"content":{}}}"#,
            serde_json::to_string(more).unwrap()
        )),
    );

    // TCK-0pk8: the remaining shared writes — claim → unclaim, desc
    // append, comment reopen → edit → remove, a field update, link
    // remove, asset remove, theme add → delete, delete → restore, and
    // board order.
    // TCK-6whs: under a lease, renewed at another length.
    for (verb, ttl) in [("claim", "2h"), ("heartbeat", "30m"), ("unclaim", "")] {
        let args = ["task", "TCK-0001", verb, "--ttl", ttl];
        let args = &args[..if ttl.is_empty() { 3 } else { 5 }];
        cli_expect(&cli.world, &cli.root, args, None, 0);
        let body = format!(r#"{{"ttl":"{ttl}"}}"#);
        expect_ok(
            port,
            "POST",
            &format!("/api/projects/TCK/tasks/TCK-0001/{verb}"),
            (!ttl.is_empty()).then_some(body.as_str()),
        );
        assert_worlds_equal(
            &cli.root,
            &api.root,
            &api.root.join("docs/tasks"),
            cli_fake,
            api_fake,
        );
    }
    let appended = "Appended description line.\n";
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "desc", "append"],
        Some(appended),
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/desc/append",
        Some(&format!(
            r#"{{"content":{}}}"#,
            serde_json::to_string(appended).unwrap()
        )),
    );
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "comment", "reopen", "c-000001"],
        None,
        0,
    );
    expect_ok(
        port,
        "PATCH",
        "/api/projects/TCK/tasks/TCK-0001/comments/c-000001",
        Some(r#"{"status":"open"}"#),
    );
    cli_expect(
        &cli.world,
        &cli.root,
        [
            "task",
            "TCK-0001",
            "comment",
            "edit",
            "c-000001",
            "--text",
            "edited note",
        ],
        None,
        0,
    );
    expect_ok(
        port,
        "PATCH",
        "/api/projects/TCK/tasks/TCK-0001/comments/c-000001",
        Some(r#"{"text":"edited note"}"#),
    );
    let fields = r#"{"title":"Parity ticket one, renamed","release":4}"#;
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "update"],
        Some(fields),
        0,
    );
    expect_ok(
        port,
        "PATCH",
        "/api/projects/TCK/tasks/TCK-0001",
        Some(fields),
    );
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "comment", "remove", "c-000001"],
        None,
        0,
    );
    expect_ok(
        port,
        "DELETE",
        "/api/projects/TCK/tasks/TCK-0001/comments/c-000001",
        None,
    );
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "link", "remove", "blocks", "TCK-0002"],
        None,
        0,
    );
    expect_ok(
        port,
        "DELETE",
        "/api/projects/TCK/tasks/TCK-0001/links",
        Some(r#"{"kind":"blocks","other":"TCK-0002"}"#),
    );
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "asset", "remove", "a-000001"],
        None,
        0,
    );
    expect_ok(
        port,
        "DELETE",
        "/api/projects/TCK/tasks/TCK-0001/assets/a-000001",
        None,
    );
    cli_expect(&cli.world, &cli.root, ["theme", "add", "Spare"], None, 0);
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/themes",
        Some(r#"{"name":"Spare"}"#),
    );
    cli_expect(&cli.world, &cli.root, ["theme", "delete", "spare"], None, 0);
    expect_ok(port, "DELETE", "/api/projects/TCK/themes/spare", None);
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0002", "delete"],
        None,
        0,
    );
    expect_ok(port, "DELETE", "/api/projects/TCK/tasks/TCK-0002", None);
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0002", "restore"],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0002/restore",
        None,
    );
    // Board order: two fresh tickets share a column; the later one moves
    // to the top (`order <status> set` ↔ PATCH `position`).
    for title in ["Parity ticket three", "Parity ticket four"] {
        cli_expect(&cli.world, &cli.root, ["task", "new", title], None, 0);
        expect_ok(
            port,
            "POST",
            "/api/projects/TCK/tasks",
            Some(&format!(r#"{{"title":"{title}"}}"#)),
        );
    }
    // From a template, one field given (TCK-e97g).
    cli_expect(
        &cli.world,
        &cli.root,
        [
            "task",
            "new",
            "Parity bug",
            "--template",
            "bug",
            "--release",
            "4",
        ],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks",
        Some(r#"{"title":"Parity bug","template":"bug","release":4}"#),
    );
    let column = expect_ok(port, "GET", "/api/projects/TCK/tasks/TCK-0004", None)["data"]["ticket"]
        ["status"]
        .as_str()
        .expect("status")
        .to_string();
    cli_expect(
        &cli.world,
        &cli.root,
        ["order", &column, "set"],
        Some("TCK-0004\n"),
        0,
    );
    expect_ok(
        port,
        "PATCH",
        "/api/projects/TCK/tasks/TCK-0004",
        Some(r#"{"position":"top"}"#),
    );
    let board = expect_ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks?status={column}"),
        None,
    );
    let position = |placeholder: &str| -> i64 {
        board["data"]["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .find(|row| row["id"].as_str().map(api_fake).as_deref() == Some(placeholder))
            .and_then(|row| row["board_position"].as_i64())
            .unwrap_or_else(|| panic!("no board_position for {placeholder}: {board}"))
    };
    assert!(
        position("TCK-0004") < position("TCK-0003"),
        "the reorder moved nothing: {board}"
    );

    // sync audit: both twins converge clean (the mirror invariance).
    cli_expect(&cli.world, &cli.root, ["sync", "--json"], None, 0);
    let audit = expect_ok(port, "GET", "/api/projects/TCK/sync", None);
    assert_eq!(
        audit["data"]["counts"]["conflicts"],
        serde_json::json!(0),
        "api twin drifted"
    );
    assert_eq!(audit["data"]["counts"]["missing"], serde_json::json!(0));

    // FTS parity: identical search results (score + hits) on both twins.
    let cli_search = run_cli(
        &cli.world,
        &cli.root,
        ["search", "parityneedle", "--json"],
        None,
    );
    assert_eq!(cli_search.code, 0);
    let api_search = request(
        port,
        "GET",
        "/api/projects/TCK/search?q=parityneedle",
        &[],
        None,
    );
    assert_eq!(api_search.status, 200);
    let cli_body: Value = serde_json::from_str(&cli_search.stdout).expect("cli search json");
    let api_body: Value = serde_json::from_slice(&api_search.body).expect("api search json");
    assert_eq!(cli_body["ok"], serde_json::json!(true));
    assert_eq!(
        cli_fake(&cli_body["data"].to_string()),
        api_fake(&api_body["data"].to_string()),
        "search payloads differ between the twins"
    );

    // THE assertion: same database, same mirror tree.
    assert_worlds_equal(
        &cli.root,
        &api.root,
        &api.root.join("docs/tasks"),
        cli_fake,
        api_fake,
    );
}

#[test]
fn asset_byte_route_serves_per_kind_headers_and_etag() {
    let api = api_server_with_env("TCK", &[("TICKET_ACTOR", ACTOR)]);
    let port = api.port;
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks",
        Some(r#"{"title":"Asset route probe"}"#),
    );

    // PNG (allowlist) uploads and serves inline with nosniff + ETag.
    let png: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D,
    ];
    let reply = request_bytes(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/assets?filename=shot.png",
        &[],
        Some(png),
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    let body = reply.json();
    let sha = body["data"]["asset"]["sha256"]
        .as_str()
        .expect("sha")
        .to_string();
    assert_eq!(body["data"]["asset"]["mime"], "image/png");

    let reply = request(
        port,
        "GET",
        "/api/projects/TCK/tasks/TCK-0001/assets/a-000001",
        &[],
        None,
    );
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "image/png");
    assert_eq!(reply.header("x-content-type-options"), "nosniff");
    assert_eq!(reply.header("etag"), format!("\"{sha}\""));
    assert!(reply.header("content-disposition").starts_with("inline"));
    assert_eq!(reply.body, png);

    // Conditional GET: a matching ETag is a header-only 304.
    let reply = request(
        port,
        "GET",
        "/api/projects/TCK/tasks/TCK-0001/assets/a-000001",
        &[("If-None-Match", &format!("\"{sha}\""))],
        None,
    );
    assert_eq!(reply.status, 304);

    // TCK-4wqq: one upload-and-GET per kind, every header asserted. The
    // policy strings are byte-exact (TCK-97s7 relies on them).
    const DOCUMENT: &str = "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; frame-ancestors 'self'";
    const REMOTE: &str = "sandbox; default-src 'none'; style-src 'unsafe-inline' https:; img-src data: https:; font-src data: https:; base-uri 'none'; form-action 'none'; frame-ancestors 'self'";
    const INERT: &str = "sandbox; default-src 'none'";
    const PDF: &str = "frame-ancestors 'self'";
    assert_eq!(ticket::server::ASSET_CSP_DOCUMENT, DOCUMENT);
    assert_eq!(ticket::server::ASSET_CSP_DOCUMENT_REMOTE, REMOTE);
    assert_eq!(ticket::server::ASSET_CSP_INERT, INERT);
    assert_eq!(ticket::server::ASSET_CSP_PDF, PDF);
    let assert_common = |reply: &Reply| {
        assert_eq!(reply.header("x-content-type-options"), "nosniff");
        assert_eq!(reply.header("cache-control"), "no-store");
        assert_eq!(reply.header("referrer-policy"), "no-referrer");
        assert_eq!(reply.header("cross-origin-resource-policy"), "same-origin");
        assert!(reply.header("etag").starts_with('"'));
    };
    // The PNG above: image, stored mime, inline, inert.
    let reply = request(
        port,
        "GET",
        "/api/projects/TCK/tasks/TCK-0001/assets/a-000001",
        &[],
        None,
    );
    assert_common(&reply);
    assert_eq!(reply.header("content-security-policy"), INERT);
    assert_eq!(
        reply.header("content-disposition"),
        "inline; filename=\"shot.png\"; filename*=UTF-8''shot.png"
    );

    // (filename, bytes, kind, content-type, disposition, CSP)
    type KindCase<'a> = (&'a str, &'a [u8], &'a str, &'a str, &'a str, &'a str);
    let cases: &[KindCase] = &[
        (
            "evil.svg",
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>",
            "svg",
            "image/svg+xml",
            "inline",
            DOCUMENT,
        ),
        (
            "mock.html",
            b"<!doctype html><script>alert(1)</script>",
            "html",
            "text/html; charset=utf-8",
            "inline",
            DOCUMENT,
        ),
        (
            "notes.md",
            b"# notes",
            "markdown",
            "text/plain; charset=utf-8",
            "inline",
            DOCUMENT,
        ),
        (
            "flow.mmd",
            b"graph TD",
            "mermaid",
            "text/plain; charset=utf-8",
            "inline",
            DOCUMENT,
        ),
        (
            "data.json",
            b"{\"a\":1}",
            "json",
            "text/plain; charset=utf-8",
            "inline",
            DOCUMENT,
        ),
        (
            "log.txt",
            b"plain",
            "text",
            "text/plain; charset=utf-8",
            "inline",
            DOCUMENT,
        ),
        (
            "spec.pdf",
            b"%PDF-1.7 body",
            "pdf",
            "application/pdf",
            "inline",
            PDF,
        ),
        (
            "dump.bin",
            &[0x00, 0xFF, 0x01],
            "other",
            "application/octet-stream",
            "attachment",
            INERT,
        ),
    ];
    for (name, bytes, kind, content_type, disposition, csp) in cases {
        let reply = request_bytes(
            port,
            "POST",
            &format!("/api/projects/TCK/tasks/TCK-0001/assets?filename={name}"),
            &[],
            Some(bytes),
        );
        assert_eq!(reply.status, 200, "{}", reply.body_str());
        let body = reply.json();
        let asset = &body["data"]["asset"];
        assert_eq!(asset["kind"], *kind, "{name}");
        assert_eq!(asset["reference"], body["data"]["reference"], "{name}");
        let aid = asset["id"].as_str().expect("id").to_string();
        let path = format!("/api/projects/TCK/tasks/TCK-0001/assets/{aid}");
        let reply = request(port, "GET", &path, &[], None);
        assert_eq!(reply.status, 200, "{name}");
        assert_common(&reply);
        assert_eq!(reply.header("content-type"), *content_type, "{name}");
        assert_eq!(reply.header("content-security-policy"), *csp, "{name}");
        assert_eq!(
            reply.header("content-disposition"),
            format!("{disposition}; filename=\"{name}\"; filename*=UTF-8''{name}"),
            "{name}"
        );
        assert_eq!(reply.body, *bytes, "{name}");
        // TCK-a077: `?remote=1` changes one header of two kinds.
        let with_flag = request(port, "GET", &format!("{path}?remote=1"), &[], None);
        assert_eq!(with_flag.status, 200, "{name}");
        let csp = if matches!(*kind, "html" | "svg") {
            REMOTE
        } else {
            *csp
        };
        let but_csp = |reply: &Reply| {
            let mut headers = reply.headers.clone();
            headers.retain(|(name, _)| name != "date" && name != "content-security-policy");
            headers
        };
        assert_eq!(with_flag.header("content-security-policy"), csp, "{name}");
        assert_eq!(but_csp(&with_flag), but_csp(&reply), "{name}");
        assert_eq!(with_flag.body, *bytes, "{name}");
        // Only `1` is the flag.
        for other in ["remote=0", "remote=true", "remote"] {
            let off = request(port, "GET", &format!("{path}?{other}"), &[], None);
            assert_eq!(
                off.header("content-security-policy"),
                reply.header("content-security-policy"),
                "{name}?{other}"
            );
        }
        // `?download=1` forces attachment for any kind.
        let reply = request(port, "GET", &format!("{path}?download=1"), &[], None);
        assert_eq!(reply.status, 200, "{name}");
        assert!(
            reply
                .header("content-disposition")
                .starts_with("attachment; "),
            "{name}: {}",
            reply.header("content-disposition")
        );
        assert_eq!(reply.header("content-type"), *content_type, "{name}");
    }
    // HTML served directly runs no script: a sandbox without allow-scripts.
    for policy in [DOCUMENT, REMOTE] {
        assert!(policy.starts_with("sandbox;") && !policy.contains("allow-"));
        assert!(policy.contains("default-src 'none'") && !policy.contains("script-src"));
    }

    // The list route and the task payload carry kind + reference.
    let reply = request(
        port,
        "GET",
        "/api/projects/TCK/tasks/TCK-0001/assets",
        &[],
        None,
    );
    let body = reply.json();
    let rows = body["data"]["assets"].as_array().expect("rows");
    assert_eq!(rows.len(), 9);
    let html = rows
        .iter()
        .find(|row| row["filename"] == "mock.html")
        .expect("html row");
    assert_eq!(html["kind"], "html");
    assert_eq!(html["reference"], "[mock.html](assets/mock.html)");
    let reply = request(port, "GET", "/api/projects/TCK/tasks/TCK-0001", &[], None);
    let body = reply.json();
    let svg = body["data"]["assets"]
        .as_array()
        .expect("task payload assets")
        .iter()
        .find(|row| row["filename"] == "evil.svg")
        .expect("svg row")
        .clone();
    assert_eq!(svg["kind"], "svg");
    assert_eq!(svg["reference"], "![evil.svg](assets/evil.svg)");

    // A non-ASCII name: ASCII fallback plus the exact RFC 8187 form.
    let reply = request_bytes(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/assets?filename=caf%C3%A9%20%22q%22.txt",
        &[],
        Some(b"hi"),
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    let aid = reply.json()["data"]["asset"]["id"]
        .as_str()
        .expect("id")
        .to_string();
    let reply = request(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/TCK-0001/assets/{aid}"),
        &[],
        None,
    );
    assert_eq!(
        reply.header("content-disposition"),
        "inline; filename=\"caf_ q.txt\"; filename*=UTF-8''caf%C3%A9%20%22q%22.txt"
    );

    // Empty body: 422 with the house envelope (the CLI's piping-mistake
    // message — the same read path, no half-read-body RST race that an
    // over-cap raw-TCP upload would hit).
    let reply = request_bytes(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/assets?filename=empty.bin",
        &[],
        Some(&[]),
    );
    assert_eq!(reply.status, 422, "{}", reply.body_str());
    let body = reply.json();
    assert_eq!(body["ok"], serde_json::json!(false));
}

/// The shared invalid-input matrix: every input the CLI rejects, the API
/// rejects with the SAME code + message (one message table), at the
/// kind-mapped HTTP status.
#[test]
fn invalid_input_matrix_matches_between_cli_and_api() {
    let cli = cli_project("TCK");
    let api = api_server_with_env("TCK", &[("TICKET_ACTOR", ACTOR)]);
    let port = api.port;
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "new", "Matrix ticket"],
        None,
        0,
    );
    expect_ok(
        port,
        "POST",
        "/api/projects/TCK/tasks",
        Some(r#"{"title":"Matrix ticket"}"#),
    );
    let spec = "Line one carries parityneedle text.\nLine two.\n";
    cli_expect(
        &cli.world,
        &cli.root,
        ["task", "TCK-0001", "spec", "set"],
        Some(spec),
        0,
    );
    expect_ok(
        port,
        "PUT",
        "/api/projects/TCK/tasks/TCK-0001/spec",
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
            "/api/projects/TCK/tasks/TCK-0099",
            None,
            404,
        ),
        case(
            "unknown template",
            &["task", "new", "X", "--template", "nope", "--json"],
            None,
            "POST",
            "/api/projects/TCK/tasks",
            Some(r#"{"title":"X","template":"nope"}"#),
            404,
        ),
        case(
            "patch unknown field",
            &["task", "TCK-0001", "update", "--json"],
            Some(r#"{"bogus":1}"#),
            "PATCH",
            "/api/projects/TCK/tasks/TCK-0001",
            Some(r#"{"bogus":1}"#),
            422,
        ),
        case(
            "patch bad status",
            &["task", "TCK-0001", "update", "--json"],
            Some(r#"{"status":"nope"}"#),
            "PATCH",
            "/api/projects/TCK/tasks/TCK-0001",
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
            "/api/projects/TCK/tasks/TCK-0001/links",
            Some(r#"{"kind":"bogus","other":"TCK-0002"}"#),
            422,
        ),
        case(
            "empty question",
            &["task", "TCK-0001", "question", "add", "--json"],
            Some(r#"{"question":""}"#),
            "POST",
            "/api/projects/TCK/tasks/TCK-0001/questions",
            Some(r#"{"question":""}"#),
            422,
        ),
        case(
            "two recommended options",
            &["task", "TCK-0001", "question", "add", "--json"],
            Some(TWO_RECOMMENDED),
            "POST",
            "/api/projects/TCK/tasks/TCK-0001/questions",
            Some(TWO_RECOMMENDED),
            422,
        ),
        case(
            "bad search scope",
            &["search", "x", "--scope", "bogus", "--json"],
            None,
            "GET",
            "/api/projects/TCK/search?q=x&scope=bogus",
            None,
            422,
        ),
        case(
            "bad query",
            &["query", "is:open theme:nope", "--json"],
            None,
            "GET",
            "/api/projects/TCK/query?q=is:open+theme:nope",
            None,
            422,
        ),
        case(
            "query with an unknown id",
            &["query", "under:TCK-0099", "--json"],
            None,
            "GET",
            "/api/projects/TCK/query?q=under:TCK-0099",
            None,
            422,
        ),
        case(
            "search term cap",
            &["search", &cap_plain, "--json"],
            None,
            "GET",
            &format!("/api/projects/TCK/search?{cap_query}"),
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
            "/api/projects/TCK/tasks/TCK-0001/comments",
            Some(r#"{"target":"spec","from":"X1-Y2","to":"L1-C2","text":"text"}"#),
            422,
        ),
        case(
            "unknown theme",
            &["theme", "rename", "nope", "--name", "X", "--json"],
            None,
            "PATCH",
            "/api/projects/TCK/themes/nope",
            Some(r#"{"name":"X"}"#),
            404,
        ),
        case(
            "a reason without a status",
            &["task", "TCK-0001", "update", "--json"],
            Some(r#"{"reason":"because"}"#),
            "PATCH",
            "/api/projects/TCK/tasks/TCK-0001",
            Some(r#"{"reason":"because"}"#),
            422,
        ),
        case(
            "a reason of two lines",
            &[
                "task", "TCK-0001", "move", "done", "--reason", "a\nb", "--json",
            ],
            None,
            "PATCH",
            "/api/projects/TCK/tasks/TCK-0001",
            Some(r#"{"status":"done","reason":"a\nb"}"#),
            422,
        ),
        case(
            "stale expect_revision",
            &["task", "TCK-0001", "update", "--json"],
            Some(r#"{"title":"Stale","expect_revision":"0000000000000000"}"#),
            "PATCH",
            "/api/projects/TCK/tasks/TCK-0001",
            Some(r#"{"title":"Stale","expect_revision":"0000000000000000"}"#),
            409,
        ),
        case(
            "restore a live ticket",
            &["task", "TCK-0001", "restore", "--json"],
            None,
            "POST",
            "/api/projects/TCK/tasks/TCK-0001/restore",
            None,
            422,
        ),
    ];

    for entry in matrix {
        let args: Vec<&str> = entry.cli_args.iter().map(String::as_str).collect();
        let cli_run = run_cli(&cli.world, &cli.root, args, entry.cli_stdin);
        assert_eq!(
            cli_run.code, 1,
            "{}: cli should exit 1, got {} ({})",
            entry.what, cli_run.code, cli_run.stderr
        );
        let reply = request(port, entry.method, &entry.path, &[], entry.body);
        assert_eq!(
            reply.status, entry.status,
            "{}: unexpected API status",
            entry.what
        );
        assert_error_envelopes_equal(
            &mask_current_revision(&cli_fake(&cli_run.stdout)),
            &mask_current_revision(&api_fake(&reply.body_str())),
            entry.what,
        );
    }
}

/// The stale-revision message names the ticket's CURRENT revision, which
/// embeds each twin's own timestamps: mask the `(now <rev>)` value (the
/// expected revision and the rest of the message still compare raw).
fn mask_current_revision(envelope: &str) -> String {
    let mut out = String::new();
    let mut rest = envelope;
    while let Some(at) = rest.find("(now ") {
        out.push_str(&rest[..at + "(now ".len()]);
        rest = &rest[at + "(now ".len()..];
        let len = rest.find(')').unwrap_or(0);
        out.push_str("<REV>");
        rest = &rest[len..];
    }
    out.push_str(rest);
    out
}

/// The harness's own normalizer/dump checks (TCK-46ek: moved here from
/// `common/api.rs`, where every suite declaring `mod common;` ran them).
mod harness {
    use super::common::api::{cli_project, dump_db, normalize_timestamps};

    /// The normalizer's whole job (and the bug that made it dead code
    /// until TCK-0023: the trailing `Z` must END the timestamp, not fail
    /// a separator check).
    #[test]
    fn canonical_timestamps_normalize() {
        assert_eq!(
            normalize_timestamps("date=\"2026-08-25T21:48:17Z\""),
            "date=\"<TS>\""
        );
        assert_eq!(normalize_timestamps("x2026-01-02T03:04:05Zy"), "x<TS>y");
    }

    #[test]
    fn near_misses_stay_literal() {
        // Date-shaped but not canonical (missing Z, bad separators,
        // short fields) must not be touched.
        assert_eq!(
            normalize_timestamps("2026-08-25 21:48:17"),
            "2026-08-25 21:48:17"
        );
        assert_eq!(
            normalize_timestamps("2026-08-25T21:48Z"),
            "2026-08-25T21:48Z"
        );
        assert_eq!(normalize_timestamps("v1.2.3"), "v1.2.3");
    }

    /// The mirror_state hash exemption must key off the row's `path`
    /// COLUMN (ticket.md/questions.md → `<HASH>`; spec.md stays raw).
    /// Keying on the `hash` CELL was dead code — the cell is a sha256
    /// digest, never a path — so the rendered hashes were compared raw
    /// and flaked parity on a wall-clock second straddle.
    #[test]
    fn mirror_hash_exemption_keys_off_the_path_column() {
        // Hermetic twin project via the existing sandbox helper: `init`
        // gives us the real mirror_state schema; the planted rows are
        // then fully deterministic.
        let project = cli_project("TCK");
        let hash = "ab".repeat(32); // sha256-shaped: no timestamp shape to normalize
        let conn = rusqlite::Connection::open(project.root.join(".ticket/ticket.db"))
            .expect("open twin db");
        for name in ["ticket.md", "questions.md", "spec.md"] {
            conn.execute(
                "INSERT OR REPLACE INTO mirror_state \
                 (path, hash, generated_at, ticket_revision) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![
                    format!("docs/tasks/TCK-0001-example/{name}"),
                    hash,
                    "2026-08-25T21:48:17Z",
                    "0123456789abcdef"
                ],
            )
            .expect("plant mirror_state row");
        }
        drop(conn);
        let dump = dump_db(&project.root);
        for name in ["ticket.md", "questions.md", "spec.md"] {
            let needle = format!(r#"path="docs/tasks/TCK-0001-example/{name}""#);
            let line = dump
                .lines()
                .find(|line| line.contains(&needle))
                .unwrap_or_else(|| panic!("no {name} row in the dump:\n{dump}"));
            if name == "spec.md" {
                assert!(
                    line.contains(&format!(r#"hash="{hash}""#)),
                    "spec.md hash must stay raw: {line}"
                );
            } else {
                assert!(
                    line.contains(r#"hash="<HASH>""#),
                    "{name} hash must blank: {line}"
                );
            }
        }
    }
}
