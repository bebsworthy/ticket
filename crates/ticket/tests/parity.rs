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

use std::path::Path;

use common::api::{api_server, cli_project, dump_db, dump_mirror_tree, mask_discussion, Reply};
use common::ids::Ids;
use serde_json::Value;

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
        && (path_only.ends_with("/comments") || path_only.ends_with("/questions"))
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
    common::api::request_bytes(port, method, &api_r(path), headers, body)
}

fn run_cli<I, S>(
    world: &common::World,
    cwd: &Path,
    args: I,
    stdin: Option<&str>,
) -> std::process::Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let real = |text: &str| CLI_IDS.with(|ids| ids.real(text));
    let args: Vec<String> = args.into_iter().map(|arg| real(arg.as_ref())).collect();
    let stdin = stdin.map(real);
    let out = common::api::run_cli(world, cwd, &args, stdin.as_deref());
    let creates = args
        .windows(2)
        .any(|pair| pair[0] == "task" && pair[1] == "new");
    if creates && out.status.success() {
        CLI_IDS.with(|ids| {
            ids.learn_output(&String::from_utf8_lossy(&out.stdout));
        });
    }
    // TCK-0131: comment/question ids are random — learn them on add.
    let adds = args
        .windows(2)
        .any(|pair| (pair[0] == "comment" || pair[0] == "question") && pair[1] == "add");
    if adds && out.status.success() {
        CLI_IDS.with(|ids| ids.learn_new_ids(&String::from_utf8_lossy(&out.stdout)));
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
        output.status.code(),
        Some(code),
        "cli step failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

fn cli_fake(text: &str) -> String {
    CLI_IDS.with(|ids| ids.fake(text))
}

fn api_fake(text: &str) -> String {
    API_IDS.with(|ids| ids.fake(text))
}

/// A dump with its world's ids mapped back to placeholders, then made
/// order-independent where the engine sorts by id: lines sorted within
/// each `== section ==` (rowid order follows id-sorted write loops), the
/// two cells of a normalized `related` row (`a < b` over the REAL ids)
/// sorted, and the board file's id-bearing hash masked.
fn canonical_dump(dump: &str) -> String {
    let mut out = String::new();
    let mut section: Vec<String> = Vec::new();
    let mut header: Option<String> = None;
    let flush = |header: &Option<String>, section: &mut Vec<String>, out: &mut String| {
        section.sort();
        if let Some(header) = header {
            out.push_str(header);
            out.push('\n');
        }
        for line in section.drain(..) {
            out.push_str(&line);
            out.push('\n');
        }
    };
    for line in dump.lines() {
        if line.starts_with("== ") && line.ends_with(" ==") {
            flush(&header, &mut section, &mut out);
            header = Some(line.to_string());
            continue;
        }
        let mut line = line.to_string();
        if header.as_deref() == Some("== related ==") {
            let cells: Vec<(&str, &str)> = line
                .split(" | ")
                .filter_map(|cell| cell.split_once('='))
                .collect();
            let mut values: Vec<&str> = cells.iter().map(|(_, value)| *value).collect();
            values.sort_unstable();
            line = cells
                .iter()
                .zip(values)
                .map(|((key, _), value)| format!("{key}={value}"))
                .collect::<Vec<_>>()
                .join(" | ");
        }
        // The board file's bytes name real ids (its hash differs per world);
        // its CONTENT is compared, id-mapped, by the mirror-tree dump.
        if line.starts_with("path=\"") && line.contains("/_board.md\" | hash=\"") {
            line = line
                .split(" | ")
                .map(|cell| {
                    if cell.starts_with("hash=") {
                        "hash=<ID-HASH>".to_string()
                    } else {
                        cell.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(" | ");
        }
        section.push(line);
    }
    flush(&header, &mut section, &mut out);
    out
}

/// A mirror-tree dump with ids mapped back: entries re-sorted by their
/// (placeholder) path, file lines kept in order except the items of the
/// id-sorted `blocks:`/`related:` flow lists.
fn canonical_tree(dump: &str) -> String {
    let mut entries: Vec<(String, Vec<String>)> = Vec::new();
    for line in dump.lines() {
        if line.starts_with("== ") && line.ends_with(" ==") {
            entries.push((line.to_string(), Vec::new()));
            continue;
        }
        let mut line = line.to_string();
        for key in ["blocks: [", "related: ["] {
            if let Some(rest) = line.strip_prefix(key).and_then(|r| r.strip_suffix(']')) {
                let mut items: Vec<&str> = rest.split(", ").filter(|i| !i.is_empty()).collect();
                items.sort();
                line = format!("{key}{}]", items.join(", "));
            }
        }
        if let Some((_, lines)) = entries.last_mut() {
            lines.push(line);
        }
    }
    entries.sort();
    entries
        .into_iter()
        .map(|(header, lines)| format!("{header}\n{}\n", lines.join("\n")))
        .collect()
}

/// The parity assertion (TCK-0128 form of `common::api::assert_worlds_equal`).
fn assert_worlds_equal(cli_root: &Path, api_root: &Path, api_task_dir: &Path) {
    let cli_dump = canonical_dump(&mask_discussion(&cli_fake(&dump_db(cli_root))));
    let api_dump = canonical_dump(&mask_discussion(&api_fake(&dump_db(api_root))));
    assert_eq!(
        cli_dump, api_dump,
        "sqlite dumps differ (modulo timestamps and ids)"
    );
    let cli_tree = canonical_tree(&mask_discussion(&cli_fake(&dump_mirror_tree(
        &cli_root.join("docs/tasks"),
    ))));
    let api_tree = canonical_tree(&mask_discussion(&api_fake(&dump_mirror_tree(api_task_dir))));
    assert_eq!(
        cli_tree, api_tree,
        "mirror trees differ (modulo timestamps and ids)"
    );
}

/// [`common::api::assert_error_envelopes_equal`] with each side's ids
/// mapped back to placeholders.
fn assert_error_envelopes_equal(cli_envelope: &str, api_body: &str, what: &str) {
    common::api::assert_error_envelopes_equal(&cli_fake(cli_envelope), &api_fake(api_body), what);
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
    let api = api_server("TCK");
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

    // question → approve → answer → resolve → reopen
    let jsonl = r#"{"question":"Ship parity?","suggestions":[{"text":"yes"},{"text":"no"}]}"#;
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
    assert_eq!(cli_out.status.code(), Some(0), "cli asset get");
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
            ["task", "TCK-0002", "move", status],
            None,
            0,
        );
        expect_ok(
            port,
            "PATCH",
            "/api/projects/TCK/tasks/TCK-0002",
            Some(&format!(r#"{{"status":"{status}"}}"#)),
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
    assert_eq!(cli_search.status.code(), Some(0));
    let api_search = request(
        port,
        "GET",
        "/api/projects/TCK/search?q=parityneedle",
        &[],
        None,
    );
    assert_eq!(api_search.status, 200);
    let cli_body: Value = serde_json::from_slice(&cli_search.stdout).expect("cli search json");
    let api_body: Value = serde_json::from_slice(&api_search.body).expect("api search json");
    assert_eq!(cli_body["ok"], serde_json::json!(true));
    assert_eq!(
        cli_fake(&cli_body["data"].to_string()),
        api_fake(&api_body["data"].to_string()),
        "search payloads differ between the twins"
    );

    // THE assertion: same database, same mirror tree.
    assert_worlds_equal(&cli.root, &api.root, &api.root.join("docs/tasks"));
}

#[test]
fn asset_byte_route_serves_allowlist_headers_and_etag() {
    let api = api_server("TCK");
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

    // SVG uploads sniff to octet-stream and serve attachment-only — never
    // inline, never image/svg+xml (SPEC §5.3).
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
    let reply = request_bytes(
        port,
        "POST",
        "/api/projects/TCK/tasks/TCK-0001/assets?filename=evil.svg",
        &[],
        Some(svg),
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    let reply = request(
        port,
        "GET",
        "/api/projects/TCK/tasks/TCK-0001/assets/a-000002",
        &[],
        None,
    );
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "application/octet-stream");
    assert!(reply
        .header("content-disposition")
        .starts_with("attachment"));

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
    let api = api_server("TCK");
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
            "bad search scope",
            &["search", "x", "--scope", "bogus", "--json"],
            None,
            "GET",
            "/api/projects/TCK/search?q=x&scope=bogus",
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
