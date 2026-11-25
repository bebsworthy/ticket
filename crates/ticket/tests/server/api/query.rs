//! TCK-yj16: `GET …/query` and the list's `query=` — the core over HTTP,
//! and a bad query's place.

use crate::common;
use common::api::{api_server_with_env, dump_db_raw};
use common::learn::{create, error_code, ok, request, status};
use common::sandbox::resolve_at;
use serde_json::{json, Value};
use ticket::query::query_with;

const QUERY: &str = "/api/projects/TCK/query";
const TASKS: &str = "/api/projects/TCK/tasks";

fn ids(rows: &Value) -> Vec<&str> {
    let rows = rows.as_array().expect("rows").iter();
    rows.map(|row| row["id"].as_str().expect("id")).collect()
}

#[test]
fn a_query_over_http_is_the_core() {
    let server = api_server_with_env("TCK", &[("TICKET_ACTOR", "Ada")]);
    let port = server.port;
    let id = |title: &str| create(port, title)["id"].as_str().unwrap().to_string();
    let (one, two, three) = (id("One kite"), id("Two"), id("Three kite"));
    let patch = |id: &str, body: &str| ok(port, "PATCH", &format!("{TASKS}/{id}"), Some(body));
    patch(&one, r#"{"status":"todo"}"#);
    patch(&three, r#"{"status":"done"}"#);
    let get = |path: &str| ok(port, "GET", path, None);

    let before = dump_db_raw(&server.root);
    let data = get(&format!("{QUERY}?q=kite&limit=1"));
    assert_eq!(data["query"], "kite");
    assert_eq!((&data["total"], &data["shown"]), (&json!(2), &json!(1)));
    assert_eq!(ids(&data["rows"]), [&one]);
    // The rows say what holds a ticket, as the list's do.
    assert_eq!(data["rows"][0]["not_ready"], json!([]));

    // The same as the core's, aside from that.
    let resolved = resolve_at(&server.world.registry_path(), &server.root);
    let core = query_with(&resolved, "is:open,closed", false, None)
        .unwrap()
        .data;
    let mut data = get(&format!("{QUERY}?q=is:open,closed"));
    for row in data["rows"].as_array_mut().unwrap() {
        for added in ["not_ready", "spec_blank"] {
            assert!(row.as_object_mut().unwrap().remove(added).is_some());
        }
    }
    assert_eq!(data, core);

    // Every id, whatever the limit of rows.
    assert_eq!(
        get(&format!("{QUERY}?q=-status:todo&ids=1")),
        json!({ "query": "-status:todo", "ids": [two, three], "total": 2 })
    );
    // The list keeps its own scope, order and limit.
    let list = |query: &str| get(&format!("{TASKS}?{query}"));
    assert_eq!(ids(&list("query=kite")["rows"]), [&one]);
    assert_eq!(ids(&list("query=kite&status=closed")["rows"]), [&three]);
    assert_eq!(ids(&list("query=-kite&theme=core")["rows"]), [&two; 0]);
    let cut = list("query=is:open&limit=1");
    assert_eq!(
        (&cut["total"], &cut["truncated"]),
        (&json!(2), &json!(true))
    );
    assert_eq!(dump_db_raw(&server.root), before);
}

#[test]
fn a_bad_query_is_a_422_with_its_place() {
    let server = api_server_with_env("TCK", &[("TICKET_ACTOR", "Ada")]);
    let port = server.port;
    create(port, "One");
    for path in [
        format!("{QUERY}?q=%C3%A9+status:fo"),
        format!("{QUERY}?ids=1&q=%C3%A9+status:fo"),
        format!("{TASKS}?query=%C3%A9+status:fo"),
    ] {
        let reply = request(port, "GET", &path, &[], None);
        assert_eq!(reply.status, 422, "{path}");
        let error = &reply.json()["error"];
        assert_eq!(error["code"], "invalid");
        assert_eq!(error["details"]["position"], 10);
        assert_eq!(error["details"]["expected"][2], "todo");
        assert_eq!(
            error["details"]["reason"],
            "\"fo\" is not a status — one of: idea, backlog, todo, doing, done, canceled, open, \
             closed"
        );
    }
    for query in [
        "",
        "?limit=x&q=a",
        "?q=a&q=b",
        "?q=a&x=1",
        "?q=a&ids=2",
        "?q=id:zzzz",
    ] {
        let path = format!("{QUERY}{query}");
        let (code, body) = status(port, "GET", &path, None);
        assert_eq!((code, error_code(&body)), (422, "invalid"), "{path}");
    }
}
