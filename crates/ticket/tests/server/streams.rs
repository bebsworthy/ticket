//! TCK-0138 API parity: every stream route answers what its CLI twin
//! prints with `--json` — `GET /api/projects/TCK/streams` (`stream`), `PUT /api/projects/TCK/streams`
//! (`stream set`, the body is the text), `DELETE /api/projects/TCK/streams` (`stream
//! clear`), `POST /api/projects/TCK/streams/{name}/claim|release` (`stream
//! claim|release`) and `GET /api/projects/TCK/streams/{name}/next` (`next
//! --stream`) — on twin projects (one driven through the binary, one
//! through a spawned server), with the same error envelopes, and equal
//! databases at the end.
//!
//! Hermetic: temp registries and projects, ephemeral ports, injected SPA
//! dir; both twins act as `TICKET_ACTOR=agent-p` (the server's actor is
//! its own environment).

use crate::common;

use std::path::Path;

use common::api::{api_server_with_env, cli_project, dump_db, normalize_timestamps};
use common::ids::Ids;
use serde_json::Value;

const ACTOR: &str = "agent-p";

/// One CLI step as `ACTOR`; returns (exit code, stdout).
fn cli(
    world: &common::World,
    cwd: &Path,
    ids: &Ids,
    args: &[&str],
    stdin: Option<&str>,
) -> (i32, String) {
    let args: Vec<String> = args.iter().map(|arg| ids.real(arg)).collect();
    let out = world
        .cli(cwd)
        .actor(ACTOR)
        .stdin(stdin.map(|text| ids.real(text)).unwrap_or_default())
        .run(&args);
    if args
        .windows(2)
        .any(|pair| pair[0] == "task" && pair[1] == "new")
    {
        ids.learn_output(&out.stdout);
    }
    (out.code, out.stdout)
}

/// The world-independent form of a payload: ids back to placeholders,
/// timestamps normalized, 16-hex hashes (revisions embed both) masked.
fn canon(ids: &Ids, value: &Value) -> String {
    mask_hex16(&normalize_timestamps(&ids.fake(&value.to_string())))
}

/// Replace every standalone run of exactly 16 lowercase hex digits.
fn mask_hex16(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let is_hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if is_hex(chars[i]) && (i == 0 || !chars[i - 1].is_ascii_alphanumeric()) {
            let mut j = i;
            while j < chars.len() && is_hex(chars[j]) {
                j += 1;
            }
            if j - i == 16 && (j == chars.len() || !chars[j].is_ascii_alphanumeric()) {
                out.push_str("<HEX>");
                i = j;
                continue;
            }
            out.extend(&chars[i..j]);
            i = j;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

#[test]
fn stream_routes_match_the_cli() {
    let twin = cli_project("TCK");
    let api = api_server_with_env("TCK", &[("TICKET_ACTOR", ACTOR)]);
    let (cli_ids, api_ids) = (Ids::new(), Ids::new());
    let run =
        |args: &[&str], stdin: Option<&str>| cli(&twin.world, &twin.root, &cli_ids, args, stdin);
    let call = |method: &str, path: &str, body: Option<&str>| {
        let body = body.map(|text| api_ids.real(text));
        let reply =
            common::api::request(api.port, method, &api_ids.real(path), &[], body.as_deref());
        if method == "POST" && path == "/api/projects/TCK/tasks" && reply.status == 200 {
            if let Some(id) = reply.json()["data"]["ticket"]["id"].as_str() {
                api_ids.learn(id);
            }
        }
        reply
    };
    // Twin data payloads must agree (modulo ids and timestamps).
    let same = |what: &str, cli_out: &str, api_body: &[u8]| {
        let cli_value: Value = serde_json::from_str(cli_out.trim())
            .unwrap_or_else(|err| panic!("{what}: cli json ({err}): {cli_out}"));
        let api_value: Value = serde_json::from_slice(api_body).expect("api json");
        assert_eq!(
            canon(&cli_ids, &cli_value),
            canon(&api_ids, &api_value),
            "{what}: payloads differ"
        );
    };

    for title in ["One", "Two", "Three"] {
        assert_eq!(run(&["task", "new", title, "--status", "todo"], None).0, 0);
        assert_eq!(
            call(
                "POST",
                "/api/projects/TCK/tasks",
                Some(&format!(r#"{{"title":"{title}","status":"todo"}}"#))
            )
            .status,
            200
        );
    }
    let text = "## A\n- TCK-0001 first\n- TCK-0002\n\n## B after A\n- TCK-0003\n";

    // set (the no-stream/closed warnings channel included)
    let (code, out) = run(&["--json", "stream", "set"], Some(text));
    assert_eq!(code, 0, "{out}");
    let reply = call("PUT", "/api/projects/TCK/streams", Some(text));
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    same("stream set", &out, &reply.body);

    // claim, then the strict re-claim conflict (409 ok:false)
    let (code, out) = run(&["--json", "stream", "claim", "A"], None);
    assert_eq!(code, 0, "{out}");
    let reply = call("POST", "/api/projects/TCK/streams/A/claim", None);
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    same("stream claim", &out, &reply.body);
    let (code, out) = run(&["--json", "stream", "claim", "A"], None);
    assert_eq!(code, 1);
    let reply = call("POST", "/api/projects/TCK/streams/A/claim", None);
    assert_eq!(reply.status, 409);
    common::api::assert_error_envelopes_equal(&out, &reply.body_str(), "re-claim");

    // next --stream: the current ticket, and a waiting stream
    let (code, out) = run(&["--json", "next", "--stream", "A"], None);
    assert_eq!(code, 0, "{out}");
    let reply = call("GET", "/api/projects/TCK/streams/A/next", None);
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    same("next --stream A", &out, &reply.body);
    let (code, out) = run(&["--json", "next", "--stream", "B", "--brief"], None);
    assert_eq!(code, 0, "{out}");
    let reply = call("GET", "/api/projects/TCK/streams/B/next?brief=1", None);
    assert_eq!(reply.status, 200);
    same("next --stream B", &out, &reply.body);
    assert_eq!(reply.json()["data"]["reason"], "waiting");

    // GET /api/projects/TCK/streams == stream --json, plus the web UI's `ready`
    // (TCK-p3gf; `api::ready` pins its values)
    let (code, out) = run(&["--json", "stream"], None);
    assert_eq!(code, 0);
    let reply = call("GET", "/api/projects/TCK/streams", None);
    assert_eq!(reply.status, 200);
    let mut streams = reply.json();
    let rows = |data: &mut Value, at: &str| -> usize {
        let rows = data.pointer_mut(at).and_then(Value::as_array_mut);
        rows.into_iter()
            .flatten()
            .filter_map(|row| row.as_object_mut()?.remove("ready"))
            .count()
    };
    assert_eq!(rows(&mut streams, "/data/streams/0/tickets"), 2);
    assert_eq!(rows(&mut streams, "/data/streams/1/tickets"), 1);
    same("stream", &out, streams.to_string().as_bytes());

    // release (and the no-op second release)
    for what in ["release", "release again"] {
        let (code, out) = run(&["--json", "stream", "release", "A"], None);
        assert_eq!(code, 0, "{out}");
        let reply = call("POST", "/api/projects/TCK/streams/A/release", None);
        assert_eq!(reply.status, 200);
        same(what, &out, &reply.body);
    }

    // error envelopes: unknown stream (404), invalid input (422)
    let (code, out) = run(&["--json", "stream", "claim", "Z"], None);
    assert_eq!(code, 1);
    let reply = call("POST", "/api/projects/TCK/streams/Z/claim", None);
    assert_eq!(reply.status, 404);
    common::api::assert_error_envelopes_equal(&out, &reply.body_str(), "unknown stream");
    let (code, out) = run(&["--json", "next", "--stream", "Z"], None);
    assert_eq!(code, 1);
    let reply = call("GET", "/api/projects/TCK/streams/Z/next", None);
    assert_eq!(reply.status, 404);
    common::api::assert_error_envelopes_equal(&out, &reply.body_str(), "next unknown");
    let bad = "## A after A\n- TCK-0001\n";
    let (code, out) = run(&["--json", "stream", "set"], Some(bad));
    assert_eq!(code, 1);
    let reply = call("PUT", "/api/projects/TCK/streams", Some(bad));
    assert_eq!(reply.status, 422);
    common::api::assert_error_envelopes_equal(&out, &reply.body_str(), "cycle");
    // strict routes: a body on claim is refused, an unknown query too
    assert_eq!(
        call(
            "POST",
            "/api/projects/TCK/streams/A/claim",
            Some("{\"x\":1}")
        )
        .status,
        422
    );
    assert_eq!(
        call("GET", "/api/projects/TCK/streams/A/next?claim=1", None).status,
        422
    );

    // the databases agree before the clear (claims, positions, items)
    let dumps = |root: &Path, ids: &Ids| -> String {
        dump_db(root)
            .lines()
            .skip_while(|line| !line.starts_with("== plan_items"))
            .take_while(|line| !line.starts_with("== questions"))
            .map(|line| ids.fake(line))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(dumps(&twin.root, &cli_ids), dumps(&api.root, &api_ids));
    assert!(dumps(&twin.root, &cli_ids).contains("ticket_id=\"TCK-0003\""));

    // clear
    let (code, out) = run(&["--json", "stream", "clear"], None);
    assert_eq!(code, 0);
    let reply = call("DELETE", "/api/projects/TCK/streams", None);
    assert_eq!(reply.status, 200);
    same("stream clear", &out, &reply.body);
    assert_eq!(
        call("GET", "/api/projects/TCK/streams", None).json()["data"]["streams"],
        serde_json::json!([])
    );
}

/// TCK-01fd: the routes' old names are gone; nothing answers or writes there.
#[test]
fn the_old_plan_routes_are_not_found() {
    let api = api_server_with_env("TCK", &[("TICKET_ACTOR", ACTOR)]);
    let call = |method: &str, path: &str, body: Option<&str>| {
        let path = format!("/api/projects/TCK{path}");
        common::api::request(api.port, method, &path, &[], body)
    };
    let made = call("POST", "/tasks", Some(r#"{"title":"One","status":"todo"}"#));
    let id = made.json()["data"]["ticket"]["id"]
        .as_str()
        .map(String::from);
    let text = format!("## A\n- {}\n", id.expect("an id"));
    assert_eq!(call("PUT", "/streams", Some(&text)).status, 200);
    for (method, path, body) in [
        ("GET", "/plan", None),
        ("PUT", "/plan", Some(text.as_str())),
        ("DELETE", "/plan", None),
        ("POST", "/plan/streams/A/claim", None),
        ("POST", "/plan/streams/A/release", None),
        ("GET", "/plan/streams/A/next", None),
    ] {
        let reply = call(method, path, body);
        assert_eq!(reply.status, 404, "{method} {path}: {}", reply.body_str());
        assert_eq!(
            reply.json()["error"]["code"],
            "not-found",
            "{method} {path}"
        );
    }
    let streams = call("GET", "/streams", None).json();
    assert_eq!(streams["data"]["streams"][0]["name"], "A", "{streams}");
    assert_eq!(streams["data"]["streams"][0]["claimed_by"], Value::Null);
}
