//! TCK-5yyv: the asset routes take an asset by its id or by the legacy id
//! it had before the asset log, and answer with the canonical one.

use crate::common;
use common::api::{api_server, request_bytes};
use common::learn::{create, ok, r, status};
use serde_json::json;

#[test]
fn asset_routes_resolve_a_legacy_id() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Legacy asset id");
    let upload = request_bytes(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/assets?filename=shape.txt&caption=first"),
        &[],
        Some(b"shape bytes\n"),
    );
    assert_eq!(upload.status, 200, "{}", upload.body_str());
    let asset = upload.json()["data"]["asset"].clone();
    let aid = asset["id"].as_str().expect("id").to_string();
    assert!(ticket::asset_log::is_hash_id(&aid), "{aid}");
    assert_eq!(asset["version"], json!(1));
    assert_eq!(asset["updated_at"], asset["created_at"]);
    assert_eq!(asset["former_names"], json!([]));

    // The alias the migration leaves for a row that was a-000012.
    rusqlite::Connection::open(server.root.join(".ticket/ticket.db"))
        .expect("db")
        .execute(
            "INSERT INTO asset_aliases (alias, id) VALUES ('a-000012', ?1)",
            [&aid],
        )
        .expect("alias");
    let base = r("/api/projects/TCK/tasks/TCK-0001/assets");
    for name in ["a-000012", "A-000012", aid.as_str()] {
        let reply = common::serve::request(port, "GET", &format!("{base}/{name}"), &[], None);
        assert_eq!(reply.status, 200, "{name}");
        assert_eq!(reply.body, b"shape bytes\n", "{name}");
    }
    let patched = ok(
        port,
        "PATCH",
        &format!("{base}/a-000012"),
        Some(r#"{"caption":"second"}"#),
    );
    assert_eq!(patched["asset"]["id"], json!(aid));
    assert_eq!(patched["asset"]["caption"], json!("second"));
    assert_eq!(patched["asset"]["version"], json!(1));
    let removed = ok(port, "DELETE", &format!("{base}/a-000012"), None);
    assert_eq!(removed["asset"]["id"], json!(aid));
    for name in ["a-000012", "a-000013", aid.as_str()] {
        let (code, _) = status(port, "GET", &format!("{base}/{name}"), None);
        assert_eq!(code, 404, "{name}");
    }
    common::assert_fts_consistent_at(&server.root);
}
