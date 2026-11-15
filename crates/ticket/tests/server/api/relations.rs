//! Links, themes and search, and TCK-0028's chain route (usage counts,
//! a 2000-deep chain).

use crate::common;
use common::api::api_server;
use common::learn::{create, error_code, ok, r, request, status};
use serde_json::json;

#[test]
fn links_themes_list_and_search() {
    let server = api_server("TCK");
    let port = server.port;
    create(port, "Alpha ticket");
    create(port, "Beta ticket");
    ok(
        port,
        "PUT",
        &r("/api/projects/TCK/tasks/TCK-0001/spec"),
        Some(r#"{"content":"searchneedle here\n"}"#),
    );

    // links
    let link = ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/links"),
        Some(&r(r#"{"kind":"blocks","other":"TCK-0002"}"#)),
    );
    assert_eq!(link["kind"], json!("blocks"));
    assert_eq!(link["from"], json!(&r("TCK-0001")));
    assert_eq!(link["to"], json!(&r("TCK-0002")));
    ok(
        port,
        "DELETE",
        &r("/api/projects/TCK/tasks/TCK-0001/links"),
        Some(&r(r#"{"kind":"blocks","other":"TCK-0002"}"#)),
    );

    // themes
    let theme = ok(
        port,
        "POST",
        "/api/projects/TCK/themes",
        Some(r#"{"name":"Api Ops"}"#),
    );
    assert_eq!(theme["slug"], json!("api-ops"));
    let themes = ok(port, "GET", "/api/projects/TCK/themes", None);
    assert!(themes.as_array().expect("rows").len() >= 10);
    let renamed = ok(
        port,
        "PATCH",
        "/api/projects/TCK/themes/api-ops",
        Some(r#"{"description":"renamed","color":null}"#),
    );
    assert_eq!(renamed["theme"]["description"], json!("renamed"));
    // duplicate slug is a Conflict (store guard) → 409 ok:false
    let (code, body) = status(
        port,
        "POST",
        "/api/projects/TCK/themes",
        Some(r#"{"name":"Api Ops"}"#),
    );
    assert_eq!(code, 409);
    assert_eq!(error_code(&body), "conflict");
    ok(port, "DELETE", "/api/projects/TCK/themes/api-ops", None);

    // list filters ≡ CLI list (group word + limit)
    let rows = ok(
        port,
        "GET",
        "/api/projects/TCK/tasks?status=open&limit=1",
        None,
    );
    assert_eq!(rows["shown"], json!(1));
    assert_eq!(rows["truncated"], json!(true));
    // TCK-0117: limit=0 is unlimited, with and without `q`.
    let all = ok(
        port,
        "GET",
        "/api/projects/TCK/tasks?status=open&limit=0",
        None,
    );
    assert_eq!(all["truncated"], json!(false));
    assert_eq!(all["shown"], all["total"]);
    assert_eq!(
        all["rows"].as_array().map(Vec::len),
        Some(all["total"].as_u64().unwrap_or(0) as usize)
    );
    let needle = rows["rows"][0]["title"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let path = format!(
        "/api/projects/TCK/tasks?status=open&limit=0&q={}",
        needle.replace(' ', "%20")
    );
    let found = ok(port, "GET", &path, None);
    assert_eq!(found["truncated"], json!(false));
    assert!(found["shown"].as_u64().unwrap_or(0) >= 1);
    let none = ok(port, "GET", "/api/projects/TCK/tasks?status=done", None);
    assert_eq!(none["total"], json!(0));
    // q filter (API-only title substring)
    let filtered = ok(port, "GET", "/api/projects/TCK/tasks?q=beta", None);
    assert_eq!(filtered["total"], json!(1));
    assert_eq!(filtered["rows"][0]["id"], json!(&r("TCK-0002")));
    // TCK-0113/TCK-0128: q also matches a partial ticket id (the hash
    // suffix, an optional `#`, or a PREFIX-xxx id prefix) — never a bare
    // prefix.
    let beta = r("TCK-0002");
    let suffix = beta.rsplit('-').next().expect("suffix").to_string();
    let by_number = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks?q=%23{suffix}"),
        None,
    );
    assert_eq!(by_number["total"], json!(1));
    assert_eq!(by_number["rows"][0]["id"], json!(beta));
    let prefix = beta.to_lowercase();
    let by_prefix = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks?q={prefix}"),
        None,
    );
    assert_eq!(by_prefix["rows"][0]["id"], json!(beta));
    let bare = ok(port, "GET", "/api/projects/TCK/tasks?q=tck", None);
    assert_eq!(bare["total"], json!(0));

    // search (scope + limit)
    let hits = ok(
        port,
        "GET",
        "/api/projects/TCK/search?q=searchneedle&scope=spec",
        None,
    );
    assert_eq!(hits.as_array().expect("hits").len(), 1);
    assert_eq!(hits[0]["id"], json!(&r("TCK-0001")));
    let empty = ok(
        port,
        "GET",
        "/api/projects/TCK/search?q=searchneedle&scope=questions",
        None,
    );
    assert_eq!(empty.as_array().expect("hits").len(), 0);
}

#[test]
fn chain_route_walks_the_blocked_path_and_usage_counts_live_refs() {
    let server = api_server("TCK");
    let port = server.port;

    // The 4-deep fixture: TCK-0004 ← TCK-0003 ← TCK-0002 ← TCK-0001.
    create(port, "Root");
    create(port, "Mid");
    create(port, "Inner");
    create(port, "Leaf");
    for (id, other) in [
        (&r("TCK-0004"), &r("TCK-0003")),
        (&r("TCK-0003"), &r("TCK-0002")),
        (&r("TCK-0002"), &r("TCK-0001")),
    ] {
        ok(
            port,
            "POST",
            &format!("/api/projects/TCK/tasks/{id}/links"),
            Some(&format!(r#"{{"kind":"blocked-by","other":"{other}"}}"#)),
        );
    }
    let chain = ok(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0004/chain"),
        None,
    );
    assert_eq!(chain["id"], json!(&r("TCK-0004")));
    assert_eq!(
        chain["chain"],
        json!([&r("TCK-0003"), &r("TCK-0002"), &r("TCK-0001")])
    );
    // Mid-chain and unblocked.
    let chain = ok(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0002/chain"),
        None,
    );
    assert_eq!(chain["chain"], json!([&r("TCK-0001")]));
    let chain = ok(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0001/chain"),
        None,
    );
    assert_eq!(chain["chain"], json!([]), "unblocked -> empty chain");
    // Unknown id keeps the shared not-found envelope.
    let (code, body) = status(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-9999/chain"),
        None,
    );
    assert_eq!(code, 404);
    assert_eq!(error_code(&body), "not-found");

    // Themes rows carry BOTH counts: usage (non-deleted) and the CLI-pinned
    // tickets (delete guard, tombstones included).
    ok(
        port,
        "POST",
        "/api/projects/TCK/tasks",
        Some(r#"{"title":"Live user","theme":"cli"}"#),
    );
    ok(
        port,
        "POST",
        "/api/projects/TCK/tasks",
        Some(r#"{"title":"Dead user","theme":"cli"}"#),
    );
    ok(port, "DELETE", &r("/api/projects/TCK/tasks/TCK-0006"), None); // soft delete keeps the ref
    let themes = ok(port, "GET", "/api/projects/TCK/themes", None);
    let cli = themes
        .as_array()
        .expect("rows")
        .iter()
        .find(|row| row["slug"] == json!("cli"))
        .expect("cli seed");
    assert_eq!(cli["usage"], json!(1), "usage counts non-deleted refs only");
    assert_eq!(cli["tickets"], json!(2), "guard number keeps tombstones");

    // The folded TCK-0027 fix: every /api JSON response (success AND the
    // routing-miss envelope) carries Cache-Control: no-store, so
    // Back/Forward never replays a stale envelope.
    let reply = request(port, "GET", "/api/health", &[], None);
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("cache-control"), "no-store");
    let reply = request(
        port,
        "GET",
        &r("/api/projects/TCK/tasks/TCK-0004/chain"),
        &[],
        None,
    );
    assert_eq!(reply.header("cache-control"), "no-store");
    let reply = request(port, "GET", "/api/projects/TCK/no-such-route", &[], None);
    assert_eq!(reply.status, 404);
    assert_eq!(reply.header("cache-control"), "no-store");

    // Closing the cycle over the chain fixture: the add response carries
    // the CLI warning line VERBATIM in `warning` (TCK-0028's banner
    // contract — the SPA renders these exact bytes, never re-formatted).
    let closing = ok(
        port,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/links"),
        Some(&r(r#"{"kind":"blocked-by","other":"TCK-0004"}"#)),
    );
    // The cycle is rotated to start at its smallest id (TCK-0128: the hash
    // order, no longer creation order).
    let ring: Vec<String> = ["TCK-0001", "TCK-0002", "TCK-0003", "TCK-0004"]
        .iter()
        .map(|p| r(p))
        .collect();
    let start = (0..ring.len())
        .min_by_key(|&i| ring[i].clone())
        .expect("min");
    let mut expected: Vec<String> = (0..ring.len())
        .map(|k| ring[(start + k) % ring.len()].clone())
        .collect();
    expected.push(expected[0].clone());
    assert_eq!(closing["cycle"], json!(expected));
    assert_eq!(
        closing["warning"],
        json!(format!("⚠ blocks cycle detected: {}", expected.join(" → "))),
        "the warning field is the CLI markdown line byte-for-byte"
    );
}

#[test]
fn chain_route_survives_a_2000_deep_chain() {
    // Regression (TCK-0028 Run 3, F1): a ~1450-deep chain GET used to
    // overflow the tokio worker's 2 MB stack and ABORT the whole
    // `ticket serve` process — every client of the server died with it.
    // Now: 200 with the full path, and the process lives on.
    let server = api_server("TCK");
    let port = server.port;
    const DEPTH: usize = 2000;
    for k in 1..=DEPTH {
        create(port, &format!("Deep {k}"));
    }
    // Ascending order keeps every add's own cycle DFS one hop deep (the
    // new leaf blocks nothing yet) — the BUILD never recurses, only the
    // chain walk's shape is under test here.
    for k in 2..=DEPTH {
        ok(
            port,
            "POST",
            &format!("/api/projects/TCK/tasks/TCK-{k:04}/links"),
            Some(&format!(
                r#"{{"kind":"blocked-by","other":"TCK-{:04}"}}"#,
                k - 1
            )),
        );
    }
    let chain = ok(
        port,
        "GET",
        &format!("/api/projects/TCK/tasks/TCK-{DEPTH:04}/chain"),
        None,
    );
    assert_eq!(chain["id"], json!(&r("TCK-2000")));
    let expected: Vec<String> = (1..DEPTH)
        .rev()
        .map(|k| r(&format!("TCK-{k:04}")))
        .collect();
    assert_eq!(chain["chain"], json!(expected), "the full 1999-link path");
    // The process survived the walk: it still answers.
    ok(port, "GET", "/api/health", None);
}
