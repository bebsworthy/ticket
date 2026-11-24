//! TCK-5yyv: the asset routes take an asset by its id or by the legacy id
//! it had before the asset log, and answer with the canonical one.
//! TCK-33rh: PUT (with `If-Match`), PATCH, the versions and the by-name
//! route.

use crate::common;
use common::api::{api_server, dump_db_raw, dump_mirror_tree, request_bytes, ApiServer};
use common::learn::{create, ok, r, status};
use common::serve::Reply;
use serde_json::{json, Value};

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

/// A served project with one ticket; the assets go on it.
struct Api {
    server: ApiServer,
    base: String,
}

impl Api {
    fn new() -> Api {
        let server = api_server("TCK");
        create(server.port, "Assets");
        Api {
            server,
            base: r("/api/projects/TCK/tasks/TCK-0001/assets"),
        }
    }

    fn send(&self, method: &str, tail: &str, headers: &[(&str, &str)], body: &[u8]) -> Reply {
        let path = format!("{}{tail}", self.base);
        request_bytes(self.server.port, method, &path, headers, Some(body))
    }

    fn get(&self, tail: &str) -> Reply {
        self.send("GET", tail, &[], b"")
    }

    /// `data` of a successful call.
    fn ok(&self, method: &str, tail: &str, body: &[u8]) -> Value {
        let reply = self.send(method, tail, &[], body);
        assert_eq!(reply.status, 200, "{method} {tail}: {}", reply.body_str());
        reply.json()["data"].clone()
    }

    /// The uploaded asset's id and sha256.
    fn upload(&self, encoded_name: &str, bytes: &[u8]) -> (String, String) {
        let data = self.ok("POST", &format!("?filename={encoded_name}"), bytes);
        let text = |key: &str| data["asset"][key].as_str().expect(key).to_string();
        (text("id"), text("sha256"))
    }

    fn world(&self) -> (String, String) {
        (
            dump_db_raw(&self.server.root),
            dump_mirror_tree(&self.server.root.join("docs/tasks")),
        )
    }
}

#[test]
fn put_replaces_the_bytes_the_caller_saw() {
    let api = Api::new();
    let (aid, first) = api.upload("a.txt", b"one");
    let path = format!("/{aid}");
    let quoted = |sha: &str| format!("\"{sha}\"");

    let put = |if_match: &[&str], body: &[u8]| {
        let headers: Vec<(&str, &str)> = if_match.iter().map(|tag| ("If-Match", *tag)).collect();
        api.send("PUT", &path, &headers, body)
    };
    let reply = put(&[&quoted(&first)], b"two");
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    let data = reply.json()["data"].clone();
    assert_eq!(data["asset"]["id"], json!(aid));
    assert_eq!(data["asset"]["version"], json!(2));
    assert_eq!(data["previous"]["sha256"], json!(first));
    let second = data["asset"]["sha256"].as_str().expect("sha").to_string();
    let copy = data["archived"].as_str().expect("archived");
    assert_eq!(
        std::fs::read(api.server.root.join(copy)).expect("copy"),
        b"one"
    );
    assert_eq!(api.get(&path).body, b"two");

    // Stale, or a tag no asset can have: 412, and nothing is written.
    let before = api.world();
    let weak = format!("W/{}", quoted(&second));
    for stale in [
        quoted(&first).as_str(),
        &second,
        &weak,
        &quoted(&second[..8]),
        "\"\"",
        "",
    ] {
        let reply = put(&[stale], b"three");
        assert_eq!(reply.status, 412, "{stale}: {}", reply.body_str());
        let body = reply.json();
        assert_eq!(body["ok"], json!(false));
        assert_eq!(body["error"]["code"], json!("conflict"));
        assert_eq!(body["error"]["details"]["current_sha256"], json!(second));
        assert_eq!(api.world(), before, "{stale}");
    }
    assert_eq!(api.get(&path).body, b"two");

    // Any tag of a list, `*`, or none.
    let list = format!("{}, {}", quoted(&first), quoted(&second));
    assert_eq!(put(&[&list], b"three").status, 200);
    assert_eq!(put(&["*"], b"four").status, 200);
    assert_eq!(put(&[], b"five").status, 200);

    let data = api.ok("GET", &format!("{path}/versions"), b"");
    let versions = data["versions"].as_array().expect("versions");
    let numbers: Vec<i64> = versions.iter().map(|v| v["n"].as_i64().unwrap()).collect();
    assert_eq!(numbers, [5, 4, 3, 2, 1]);
    let oldest = &versions[4];
    assert_eq!(oldest["sha256"], json!(first));
    assert_eq!(oldest["sha8"], json!(first[..8]));
    assert_eq!(oldest["size"], json!(3));
    assert_eq!(oldest["name"], json!("a.txt"));
    assert!(oldest["at"].is_string() && oldest.get("by").is_some());
    common::assert_fts_consistent_at(&api.server.root);
}

/// The type follows the bytes; the row, the route and the headers agree.
#[test]
fn put_detects_the_type_again() {
    let api = Api::new();
    let (aid, _) = api.upload("page", b"plain");
    assert_eq!(
        api.get(&format!("/{aid}")).header("content-type"),
        "text/plain; charset=utf-8"
    );
    let data = api.ok("PUT", &format!("/{aid}"), b"<!doctype html><p>x");
    assert_eq!(data["asset"]["kind"], json!("html"));
    assert_eq!(
        api.get(&format!("/{aid}")).header("content-type"),
        "text/html; charset=utf-8"
    );
}

#[test]
fn patch_tells_absent_from_null() {
    let api = Api::new();
    let (aid, _) = api.upload("a.txt", b"one");
    let patch = |body: Value| {
        let data = api.ok("PATCH", &format!("/{aid}"), body.to_string().as_bytes());
        (
            data["asset"]["filename"].clone(),
            data["asset"]["caption"].clone(),
        )
    };
    assert_eq!(patch(json!({"caption": "x"})), (json!("a.txt"), json!("x")));
    let before = api.world();
    assert_eq!(patch(json!({})), (json!("a.txt"), json!("x")));
    assert_eq!(api.world(), before, "{{}} changes nothing");
    assert_eq!(
        patch(json!({"filename": "b.txt"})),
        (json!("b.txt"), json!("x"))
    );
    assert_eq!(
        patch(json!({"caption": null})),
        (json!("b.txt"), Value::Null)
    );
    assert_eq!(
        patch(json!({"caption": "y", "filename": "c.txt"})),
        (json!("c.txt"), json!("y"))
    );
    assert_eq!(patch(json!({"caption": ""})), (json!("c.txt"), Value::Null));

    // A taken name: the caption beside it is not written either.
    api.upload("taken.txt", b"two");
    let before = api.world();
    let reply = api.send(
        "PATCH",
        &format!("/{aid}"),
        &[],
        br#"{"caption":"z","filename":"taken.txt"}"#,
    );
    assert_eq!(reply.status, 409, "{}", reply.body_str());
    assert_eq!(reply.json()["error"]["code"], json!("conflict"));
    assert_eq!(api.world(), before);
}

#[test]
fn the_by_name_route_serves_what_the_id_route_does() {
    let api = Api::new();
    // One asset per response kind, and names the path must encode.
    let cases: &[(&str, &[u8])] = &[
        ("shot.png", b"\x89PNG\r\n\x1a\n...."),
        ("pic.svg", b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
        ("page.html", b"<!doctype html><img src='shot.png'>"),
        ("notes.md", b"# notes"),
        ("doc.pdf", b"%PDF-1.7 body"),
        ("dump.bin", &[0x00, 0xFF, 0x01]),
        ("caf%C3%A9%20(2)%231%25.txt", b"odd name"),
    ];
    for (name, bytes) in cases {
        let (aid, sha) = api.upload(name, bytes);
        for query in ["", "?download=1", "?v=deadbeef", "?v=deadbeef&remote=1"] {
            let by_id = api.get(&format!("/{aid}{query}"));
            let by_name = api.get(&format!("/by-name/{name}{query}"));
            assert_eq!(by_name.status, 200, "{name}: {}", by_name.body_str());
            assert_eq!(by_name.body, *bytes, "{name}");
            let headers = |reply: &Reply| {
                let mut headers = reply.headers.clone();
                headers.retain(|(name, _)| name != "date");
                headers
            };
            assert_eq!(headers(&by_name), headers(&by_id), "{name}{query}");
        }
        let etag = format!("\"{sha}\"");
        let path = format!("/by-name/{name}");
        let reply = api.send("GET", &path, &[("If-None-Match", &etag)], b"");
        assert_eq!(reply.status, 304, "{name}");
    }
}

#[test]
fn the_by_name_route_follows_renames_and_ends_with_the_asset() {
    let api = Api::new();
    let (aid, _) = api.upload("old.txt", b"one");
    api.ok("PATCH", &format!("/{aid}"), br#"{"filename":"new.txt"}"#);
    let replaced = api.ok("PUT", &format!("/{aid}"), b"two");
    assert_eq!(replaced["asset"]["former_names"], json!(["old.txt"]));
    for name in ["old.txt", "new.txt"] {
        let reply = api.get(&format!("/by-name/{name}"));
        assert_eq!(reply.status, 200, "{name}");
        assert_eq!(reply.body, b"two", "{name}");
        assert_eq!(
            reply.headers.iter().find(|(key, _)| key == "etag"),
            api.get(&format!("/{aid}"))
                .headers
                .iter()
                .find(|(key, _)| key == "etag"),
        );
    }
    // The old name goes to another asset, which then is what it means.
    let (other, _) = api.upload("old.txt", b"other");
    assert_eq!(api.get("/by-name/old.txt").body, b"other");
    api.ok("DELETE", &format!("/{other}"), b"");
    assert_eq!(api.get("/by-name/old.txt").body, b"two");
    api.ok("DELETE", &format!("/{aid}"), b"");
    for name in ["old.txt", "new.txt", "never.txt"] {
        let reply = api.get(&format!("/by-name/{name}"));
        assert_eq!(reply.status, 404, "{name}");
        assert_eq!(reply.json()["error"]["code"], json!("not-found"), "{name}");
    }
}

#[test]
fn the_by_name_route_takes_one_plain_segment() {
    let api = Api::new();
    api.upload("a.txt", b"one");
    for bad in [
        "..",
        "%2e%2e",
        "a%2fb",
        "..%2fa.txt",
        "%2fetc%2fpasswd",
        "a%5cb",
        ".env",
        "a%00.txt",
    ] {
        let reply = api.get(&format!("/by-name/{bad}"));
        assert_eq!(reply.status, 400, "{bad}: {}", reply.body_str());
        assert_eq!(reply.json()["error"]["code"], json!("invalid"), "{bad}");
    }
    // Not UTF-8: refused where every route refuses it.
    assert_eq!(api.get("/by-name/%ff").status, 422);
    // A literal slash is another path, which no route has.
    assert_eq!(api.get("/by-name/a/b").status, 404);
    assert_eq!(api.get("/by-name/").status, 404);
    // `by-name` is never read as an asset id, nor `versions` as a file's
    // route: a file of that name is served.
    api.upload("versions", b"a file");
    assert_eq!(api.get("/by-name/versions").body, b"a file");
}

/// A deleted ticket's assets stay readable and refuse every edit.
#[test]
fn a_deleted_tickets_assets_are_read_only() {
    let api = Api::new();
    let (aid, _) = api.upload("a.txt", b"one");
    ok(
        api.server.port,
        "DELETE",
        "/api/projects/TCK/tasks/TCK-0001",
        None,
    );
    let before = api.world();
    for (method, body) in [
        ("PUT", b"two".as_slice()),
        ("PATCH", br#"{"filename":"b.txt"}"#),
    ] {
        let reply = api.send(method, &format!("/{aid}"), &[], body);
        assert_eq!(reply.status, 422, "{method}: {}", reply.body_str());
    }
    assert_eq!(api.world(), before);
    assert_eq!(api.get(&format!("/{aid}/versions")).status, 200);
    assert_eq!(api.get("/by-name/a.txt").body, b"one");
}
