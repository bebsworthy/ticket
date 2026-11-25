//! TCK-9trw: `GET …/activity` — the core over HTTP: parameters, pages, one
//! project's entries only.

use crate::common;
use common::api::{api_server_with_env, dump_db_raw};
use common::learn::{create, error_code, ok, status};
use common::sandbox::resolve_at;
use serde_json::{json, Value};
use ticket::activity::{activity_with, ActivityQuery};

const ACTIVITY: &str = "/api/projects/TCK/activity";

fn get(port: u16, query: &str) -> Value {
    ok(port, "GET", &format!("{ACTIVITY}{query}"), None)
}

#[test]
fn the_activity_lists_pages_and_filters_what_was_done() {
    let server = api_server_with_env("TCK", &[("TICKET_ACTOR", "Ada")]);
    let port = server.port;
    create(port, "One");
    create(port, "Two");
    let cli = |args: &[&str]| server.world.cli(&server.root).actor("agent:bob").run(args);
    let id = cli(&["--json", "task", "new", "By Bob"]).ok().json()["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    cli(&["task", &id, "move", "doing", "--reason", "because"]).ok();

    let before = dump_db_raw(&server.root);
    let data = get(port, "");
    let rows = data["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 4, "{data}");
    assert_eq!(
        (&data["next"], &data["actor"]),
        (&Value::Null, &json!("Ada"))
    );
    // The same as the core's.
    let resolved = resolve_at(&server.world.registry_path(), &server.root);
    let core = activity_with(&resolved, &ActivityQuery::default()).unwrap();
    assert_eq!(data["rows"], core.data["rows"]);

    let mut walked = Vec::new();
    let mut query = "?limit=1".to_string();
    loop {
        let page = get(port, &query);
        walked.extend(page["rows"].as_array().unwrap().clone());
        let Some(next) = page["next"].as_str() else {
            break;
        };
        query = format!("?limit=1&cursor={next}");
    }
    assert_eq!(&walked, rows);

    let count = |query: &str| get(port, query)["rows"].as_array().unwrap().len();
    assert_eq!(count(&format!("?ticket={id}")), 2);
    assert_eq!(count("?kind=created"), 3);
    assert_eq!(count("?kind=created&kind=moved"), 4);
    assert_eq!(count("?kind=asset"), 0);
    assert_eq!(count("?actor=agent%3A"), 2);
    assert_eq!(count("?actor=Ada"), 2);
    let moved = &get(port, "?kind=moved")["rows"][0];
    assert_eq!(
        (&moved["actor"], &moved["note"], &moved["title"]),
        (&json!("agent:bob"), &json!("because"), &json!("By Bob"))
    );
    assert_eq!(dump_db_raw(&server.root), before, "looking writes nothing");
}

#[test]
fn the_activity_of_a_project_is_its_own() {
    let server = api_server_with_env("TCK", &[("TICKET_ACTOR", "Ada")]);
    let port = server.port;
    create(port, "One");
    let other = server.world.dir("other");
    let out = server.world.cli(&other).run(["init", "OTH"]);
    out.ok();
    assert_eq!(
        ok(port, "GET", "/api/projects/OTH/activity", None)["rows"],
        json!([])
    );
    assert_eq!(get(port, "")["rows"].as_array().unwrap().len(), 1);
}

#[test]
fn the_activity_route_is_strict() {
    let server = api_server_with_env("TCK", &[]);
    let port = server.port;
    assert!(get(port, "").get("actor").is_none(), "nobody is known");
    for query in [
        "since=HEAD",
        "kind=doing",
        "kind=created&kind=doing",
        "actor=",
        "actor=Ada&actor=Bob",
        "limit=0",
        "limit=501",
        "limit=many",
        "cursor=zz",
        "cursor=",
    ] {
        let (code, body) = status(port, "GET", &format!("{ACTIVITY}?{query}"), None);
        assert_eq!((code, error_code(&body)), (422, "invalid"), "{query}");
    }
    let (code, body) = status(port, "GET", &format!("{ACTIVITY}?ticket=TCK-zzzz"), None);
    assert_eq!((code, error_code(&body)), (404, "not-found"));
}
