//! TCK-ag4w: `GET …/refs`, what the ids written in a text name.

use crate::common;
use common::api::api_server;
use common::learn::{create, error_code, ok, r, status};
use serde_json::json;

const REFS: &str = "/api/projects/TCK/refs";

#[test]
fn refs_name_canonical_legacy_and_deleted_tickets() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Alpha");
    create(port, "Beta");
    let (alpha, beta) = (r("TCK-0001"), r("TCK-0002"));
    ticket::store::Store::open(&server.root)
        .expect("store")
        .record_alias("TCK-0042", &alpha)
        .expect("alias");
    ok(
        port,
        "DELETE",
        &format!("/api/projects/TCK/tasks/{beta}"),
        None,
    );

    let path = format!(
        "{REFS}?id={beta}&id={alpha}&id=TCK-0042&id={}&id=TCK-zzzz9&id=ALP-k3v9&id=no%20id",
        alpha.to_lowercase()
    );
    let data = ok(port, "GET", &path, None);
    let row = |reference: &str, id: &str, title: &str, deleted: bool| {
        json!({
            "ref": reference, "id": id, "title": title,
            "status": "backlog", "deleted": deleted,
        })
    };
    assert_eq!(
        data,
        json!({ "rows": [
            row(&beta, &beta, "Beta", true),
            row(&alpha, &alpha, "Alpha", false),
            row("TCK-0042", &alpha, "Alpha", false),
            row(&alpha.to_lowercase(), &alpha, "Alpha", false),
        ]})
    );

    let none = ok(port, "GET", REFS, None);
    assert_eq!(none, json!({ "rows": [] }));
    let (code, body) = status(port, "GET", &format!("{REFS}?ids=TCK-0001"), None);
    assert_eq!((code, error_code(&body)), (422, "invalid"));
}
