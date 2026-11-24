//! TCK-sscm: the panel's routes. `GET …/changes` starts the web mark and
//! never moves it; `POST …/changes/seen` moves it, only for the state that
//! was shown.

use crate::common;
use common::api::{api_server_with_env, dump_db_raw};
use common::learn::{create, error_code, ok, request, status};
use serde_json::{json, Value};

const CHANGES: &str = "/api/projects/TCK/changes";
const SEEN: &str = "/api/projects/TCK/changes/seen";

fn get(port: u16) -> Value {
    ok(port, "GET", CHANGES, None)
}

fn seen(port: u16, token: &Value) -> common::serve::Reply {
    let body = json!({ "token": token }).to_string();
    request(port, "POST", SEEN, &[], Some(&body))
}

#[test]
fn the_panel_shows_what_changed_until_it_is_marked_as_seen() {
    let server = api_server_with_env("TCK", &[("TICKET_ACTOR", "Ada")]);
    let port = server.port;
    create(port, "Before");
    let first = get(port);
    assert_eq!(first["total"], 0);
    assert_eq!(first["since"]["kind"], "last");
    assert_eq!(first["actor"], "Ada");
    let token = first["token"].clone();

    // Someone else, from another process.
    let cli = |args: &[&str]| server.world.cli(&server.root).actor("bob").run(args);
    let out = cli(&["--json", "task", "new", "By Bob"]);
    let id = out.ok().json()["data"]["id"].clone();
    let before = dump_db_raw(&server.root);
    for _ in 0..2 {
        let data = get(port);
        assert_eq!(data["total"], 1, "{data}");
        assert_eq!(data["created"][0]["id"], id);
        assert_eq!(data["created"][0]["by"], "bob");
        assert_eq!(data["since"], first["since"]);
    }
    assert_eq!(dump_db_raw(&server.root), before, "looking writes nothing");

    // The token of a list without Bob's ticket marks nothing.
    let reply = seen(port, &token);
    assert_eq!(reply.status, 409, "{}", reply.body_str());
    assert_eq!(reply.json()["error"]["code"], "conflict");
    let data = get(port);
    assert_eq!(reply.json()["error"]["details"]["token"], data["token"]);
    assert_eq!(dump_db_raw(&server.root), before);

    // A CLI mark is another reader's.
    cli(&["changes", "--mark"]).ok();
    assert_eq!(get(port)["total"], 1);
    assert_eq!(seen(port, &data["token"]).status, 200);
    assert_eq!(get(port)["total"], 0);
}

#[test]
fn the_panel_routes_are_strict() {
    let server = api_server_with_env("TCK", &[]);
    let port = server.port;
    let data = get(port);
    assert!(data.get("actor").is_none(), "nobody is known: {data}");
    for (method, path, body) in [
        ("GET", format!("{CHANGES}?since=HEAD"), None),
        ("POST", SEEN.to_string(), Some("{}")),
        ("POST", SEEN.to_string(), Some(r#"{"token":"x","also":1}"#)),
    ] {
        let (code, body) = status(port, method, &path, body);
        assert_eq!(
            (code, error_code(&body)),
            (422, "invalid"),
            "{method} {path}"
        );
    }
}
