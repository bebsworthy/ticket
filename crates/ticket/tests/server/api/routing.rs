//! Project selection by path (`/api/projects/{CODE}/…`, TCK-nmah: no
//! header, no default) and TCK-0128's legacy ids on every per-ticket
//! route.

use crate::common;
use common::api::{api_server, api_server_pair};
use common::learn::{create, error_code, ok, r, request, status};
use serde_json::json;

/// TCK-nmah: the project is in the path, never a header or a default.
/// The server boots in TCK; ALP is registered beside it and holds a
/// ticket with a PNG asset — the `<img src>` / new-tab case, which sends
/// no custom header at all.
#[test]
fn the_path_selects_the_project_with_no_header_and_no_default() {
    let (server, other) = api_server_pair("TCK", Some("ALP"));
    let port = server.port;

    // Global health: versions + the boot project, informational only.
    let health = ok(port, "GET", "/api/health", None);
    assert_eq!(health["served"], json!("TCK"));
    assert!(health["versions"]["app"].is_string(), "{health}");
    assert!(health["versions"]["md_fmt"].is_number(), "{health}");
    assert!(health.get("project").is_none(), "{health}");

    // The switcher listing: both projects, with counts.
    let projects = ok(port, "GET", "/api/projects", None);
    let shortcodes: Vec<&str> = projects
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["shortcode"].as_str().expect("code"))
        .collect();
    assert!(
        shortcodes.contains(&"TCK") && shortcodes.contains(&"ALP"),
        "{shortcodes:?}"
    );

    // A write into the non-boot project, named by the path alone.
    let created = ok(
        port,
        "POST",
        "/api/projects/ALP/tasks",
        Some(r#"{"title":"Other project task"}"#),
    );
    assert_eq!(created["ticket"]["id"], json!(&r("ALP-0001")));
    let png: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D,
    ];
    let upload = common::api::request_bytes(
        port,
        "POST",
        &r("/api/projects/ALP/tasks/ALP-0001/assets?filename=probe.png"),
        &[],
        Some(png),
    );
    assert_eq!(upload.status, 200, "{}", upload.body_str());
    let sha = upload.json()["data"]["asset"]["sha256"]
        .as_str()
        .expect("sha")
        .to_string();
    common::learn::learn(upload.json()["data"]["asset"]["id"].as_str().expect("id"));

    // The bytes route with NO headers at all → ALP's bytes.
    let bytes = common::api::request(
        port,
        "GET",
        &r("/api/projects/ALP/tasks/ALP-0001/assets/a-000001"),
        &[],
        None,
    );
    assert_eq!(bytes.status, 200, "{}", bytes.body_str());
    assert_eq!(bytes.header("content-type"), "image/png");
    assert_eq!(bytes.header("etag"), format!("\"{sha}\""));
    assert_eq!(bytes.body, png);

    // Strict id/project match: ALP's id under TCK's path is a 404.
    let (code, body) = status(port, "GET", "/api/projects/TCK/tasks/ALP-0001", None);
    assert_eq!(code, 404, "{body}");
    assert_eq!(error_code(&body), "not-found");
    assert!(
        body["error"]["message"]
            .as_str()
            .expect("message")
            .contains("not found in project TCK"),
        "{body}"
    );
    let (code, _) = status(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/ALP-0001/assets/a-000001"),
        None,
    );
    assert_eq!(code, 404);

    // The boot project does not see it; ALP does (store cached per project).
    let primary = ok(port, "GET", "/api/projects/TCK/tasks", None);
    assert_eq!(primary["total"], json!(0));
    let alp = ok(port, "GET", "/api/projects/ALP/tasks", None);
    assert_eq!(alp["total"], json!(1));

    // Codes match case-insensitively.
    let lower = ok(port, "GET", "/api/projects/alp/tasks", None);
    assert_eq!(lower["total"], json!(1));

    // A stray X-Ticket-Project header selects nothing: the path wins.
    let stray = request(
        port,
        "GET",
        "/api/projects/ALP/tasks",
        &[("X-Ticket-Project", "TCK")],
        None,
    );
    assert_eq!(stray.status, 200);
    assert_eq!(stray.json()["data"]["total"], json!(1));

    // Project identity and counts moved off health onto the project route.
    let info = ok(port, "GET", "/api/projects/ALP", None);
    assert_eq!(info["project"], json!("ALP"));
    assert_eq!(info["tickets"], json!(1));
    assert!(info["schema"].is_number(), "{info}");
    assert!(info["root"].is_string() && info["task_dir"].is_string());

    // TCK-590a: the listing's `open_tickets` leaves out closed and deleted
    // tickets; `tickets` counts the closed ones.
    for (title, status) in [("Shipped", "done"), ("Dropped", "canceled")] {
        let body = json!({ "title": title, "status": status }).to_string();
        ok(port, "POST", "/api/projects/ALP/tasks", Some(&body));
    }
    let gone = ok(
        port,
        "POST",
        "/api/projects/ALP/tasks",
        Some(r#"{"title":"Deleted"}"#),
    );
    let gone = gone["ticket"]["id"].as_str().expect("id");
    ok(
        port,
        "DELETE",
        &format!("/api/projects/ALP/tasks/{gone}"),
        None,
    );
    let projects = ok(port, "GET", "/api/projects", None);
    let alp = projects
        .as_array()
        .expect("rows")
        .iter()
        .find(|row| row["shortcode"] == "ALP")
        .expect("ALP row");
    assert_eq!(alp["tickets"], json!(3), "{alp}");
    assert_eq!(alp["open_tickets"], json!(1), "{alp}");

    // The ALP mirror landed in the ALP project dir, not the boot project's.
    let alp_root = other.expect("alp root");
    assert!(alp_root
        .join(r("docs/tasks/ALP-0001-Other_project_task/ticket.md"))
        .is_file());
    assert!(!server
        .root
        .join(r("docs/tasks/ALP-0001-Other_project_task"))
        .exists());

    // Unknown code → the shared resolution error naming it, in a 404.
    let (code, missing) = status(port, "GET", "/api/projects/NOPE/tasks", None);
    assert_eq!(code, 404, "{missing}");
    assert_eq!(error_code(&missing), "not-found");
    let message = missing["error"]["message"].as_str().expect("message");
    assert!(
        message.contains("unknown project code") && message.contains("NOPE"),
        "{message}"
    );

    // Old unprefixed routes are not routed — never answered from TCK.
    for path in ["/api/tasks", "/api/streams", "/api/themes"] {
        let (code, body) = status(port, "GET", path, None);
        assert_eq!(code, 404, "{path}: {body}");
        assert_eq!(error_code(&body), "not-found");
        assert!(
            body["error"]["message"]
                .as_str()
                .expect("message")
                .contains("project routes live under /api/projects/{CODE}/"),
            "{body}"
        );
    }
    let old = request(
        port,
        "GET",
        "/api/tasks",
        &[("X-Ticket-Project", "TCK")],
        None,
    );
    assert_eq!(old.status, 404, "the header never resurrects a default");
}

/// The alias mirror of `tests/cli/task.rs`'s matrix: a migrated ticket
/// (its legacy id recorded in `ticket_aliases`) answers every per-ticket
/// route under the LEGACY id, every response carries the canonical hash
/// id, and the `q` filter also hits the legacy number (`was`).
#[test]
fn legacy_ids_resolve_on_every_per_ticket_route() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Migrated ticket");
    create(port, "Plain neighbour");
    let id = r("TCK-0001");
    let other = r("TCK-0002");
    assert!(common::ids::is_hash("TCK", &id), "{id}");
    ticket::store::Store::open(&server.root)
        .expect("store")
        .record_alias("TCK-0042", &id)
        .expect("alias");
    // Any case resolves; the alias is not a placeholder (never learned).
    let legacy = "TCK-0042";

    let shown = ok(port, "GET", "/api/projects/TCK/tasks/tck-0042", None);
    assert_eq!(shown["ticket"]["id"], json!(id));
    assert_eq!(shown["ticket"]["was"], json!(legacy));
    let shown = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/{legacy}"),
        None,
    );
    assert_eq!(shown["ticket"]["id"], json!(id));

    let patched = ok(
        port,
        "PATCH",
        &format!("/api/projects/TCK/tasks/{legacy}"),
        Some(r#"{"title":"Migrated ticket renamed"}"#),
    );
    assert_eq!(patched["ticket"]["id"], json!(id));
    assert_eq!(patched["ticket"]["title"], json!("Migrated ticket renamed"));

    for target in ["desc", "spec"] {
        ok(
            port,
            "PUT",
            &format!("/api/projects/TCK/tasks/{legacy}/{target}"),
            Some(r#"{"content":"One two three four.\n"}"#),
        );
        ok(
            port,
            "POST",
            &format!("/api/projects/TCK/tasks/{legacy}/{target}/append"),
            Some(r#"{"content":"More.\n"}"#),
        );
        let doc = ok(
            port,
            "GET",
            &format!("/api/projects/TCK/tasks/{legacy}/{target}"),
            None,
        );
        assert_eq!(doc["content"], json!("One two three four.\n\nMore.\n"));
    }

    let comment = ok(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{legacy}/comments"),
        Some(r#"{"target":"spec","from":"L1-C1","to":"L1-C3","text":"first"}"#),
    );
    assert_eq!(comment["id"], json!(r("c-000001")), "{comment}");
    let listed = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/{legacy}/comments"),
        None,
    );
    assert_eq!(listed["total"], json!(1));
    ok(
        port,
        "PATCH",
        &format!("/api/projects/TCK/tasks/{legacy}/comments/c-000001"),
        Some(r#"{"status":"closed"}"#),
    );
    ok(
        port,
        "DELETE",
        &format!("/api/projects/TCK/tasks/{legacy}/comments/c-000001"),
        None,
    );

    let question = ok(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{legacy}/questions"),
        Some(r#"{"question":"Proceed?","suggestions":[{"text":"yes"}]}"#),
    );
    assert_eq!(question["ticket"], json!(id), "{question}");
    ok(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{legacy}/questions/q-000001/answer"),
        Some(r#"{"text":"yes"}"#),
    );
    ok(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{legacy}/questions/q-000001/resolve"),
        None,
    );
    let questions = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/{legacy}/questions?status=resolved"),
        None,
    );
    assert_eq!(
        questions["rows"][0]["id"],
        json!(r("q-000001")),
        "{questions}"
    );

    // Links: the legacy id as the path id AND as the other end.
    let link = ok(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{legacy}/links"),
        Some(&format!(r#"{{"kind":"blocks","other":"{other}"}}"#)),
    );
    assert_eq!(link["from"], json!(id));
    let related = ok(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{other}/links"),
        Some(&format!(r#"{{"kind":"related","other":"{legacy}"}}"#)),
    );
    // `related` is stored normalized (a < b): the pair, either way round.
    let mut pair = [
        related["from"].as_str().unwrap_or_default().to_string(),
        related["to"].as_str().unwrap_or_default().to_string(),
    ];
    pair.sort();
    let mut want = [id.clone(), other.clone()];
    want.sort();
    assert_eq!(pair, want, "{related}");
    let links = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/{legacy}"),
        None,
    )["links"]
        .clone();
    assert!(links.to_string().contains(&other), "{links}");
    let chain = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/{other}/chain"),
        None,
    );
    assert_eq!(chain["chain"], json!([id]));
    let chain = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/{legacy}/chain"),
        None,
    );
    assert_eq!(chain["id"], json!(id));

    let brief = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/{legacy}/brief"),
        None,
    );
    assert_eq!(brief["id"], json!(id));
    let similar = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/{legacy}/similar"),
        None,
    );
    assert!(similar.is_object() || similar.is_array(), "{similar}");
    let assets = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/{legacy}/assets"),
        None,
    );
    assert_eq!(assets["assets"], json!([]), "{assets}");

    ok(
        port,
        "DELETE",
        &format!("/api/projects/TCK/tasks/{legacy}"),
        None,
    );
    let shown = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/{legacy}"),
        None,
    );
    assert_eq!(shown["deleted"], json!(true));
    let restored = ok(
        port,
        "POST",
        &format!("/api/projects/TCK/tasks/{legacy}/restore"),
        None,
    );
    assert_eq!(restored["ticket"]["id"], json!(id), "{restored}");

    // `q`: the legacy number (digits, `#`-prefixed, a PREFIX-digits prefix)
    // finds the migrated ticket — and only it.
    for needle in ["0042", "%230042", "tck-004"] {
        let found = ok(
            port,
            "GET",
            &format!("/api/projects/TCK/tasks?q={needle}"),
            None,
        );
        assert_eq!(found["total"], json!(1), "q={needle}: {found}");
        assert_eq!(found["rows"][0]["id"], json!(id));
        assert_eq!(found["rows"][0]["was"], json!(legacy));
    }
    // Unknown legacy ids stay a plain 404 naming the canonical spelling.
    let (code, body) = status(port, "GET", "/api/projects/TCK/tasks/tck-0043", None);
    assert_eq!(code, 404, "{body}");
    assert!(body["error"]["message"]
        .as_str()
        .expect("message")
        .contains("TCK-0043"));
}
