//! The feed's wire contract: headers, the hello frame, identity events
//! for API writes, idle silence, heartbeats, the shutdown drop, the
//! per-project path (TCK-nmah) and its 404s.

use super::*;

/// The endpoint's headers, the hello contract (snapshot tag + SPA
/// fallback), and identity events for API writes — including the
/// comment/question dedupe (no redundant synthetic `task updated` for
/// the same write) and the 405 on non-GET.
#[test]
fn hello_contract_and_api_write_events() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let mut client = SseClient::connect(server.port, &[]);

    assert_eq!(client.status, 200);
    assert!(
        client
            .header("content-type")
            .starts_with("text/event-stream"),
        "content-type: {}",
        client.header("content-type")
    );
    assert_eq!(client.header("cache-control"), "no-cache");

    let hello = client.next_frame(EXPECT).expect("hello frame");
    assert_eq!(hello.event.as_deref(), Some("hello"));
    let data = hello.data_json();
    assert_eq!(data["type"], "hello");
    assert_eq!(data["project"], "TCK");
    assert!(data["snapshot"].is_null(), "empty project: {data}");
    assert_eq!(data["fallback"]["poll_ms"], 10_000, "{data}");
    assert!(hello.id.is_some(), "hello carries the resume id");

    // The quiet barrier's sentinel, created after the empty-project hello
    // (its `created` frame is consumed here, not by the checks below).
    let sentinel = server.sentinel();
    let frame = client
        .next_named("task", EXPECT)
        .expect("sentinel created event");
    assert_eq!(frame.data_json()["id"], sentinel.id.as_str());

    // A create, a metadata update, a content write.
    let created = api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({"title": "SSE one", "status": "todo"}),
    );
    let id = created.json()["data"]["id"]
        .as_str()
        .expect("id")
        .to_string();
    let frame = client
        .next_named("task", EXPECT)
        .expect("task created event");
    let data = frame.data_json();
    assert_eq!(data["type"], "task");
    assert_eq!(data["kind"], "created");
    assert_eq!(data["id"], id.as_str());
    assert!(data["rev"].is_string());
    assert!(frame.id.is_some(), "identity events carry id:");

    api(
        &server,
        "PATCH",
        &format!("/api/projects/TCK/tasks/{id}"),
        json!({"title": "SSE one renamed"}),
    );
    let frame = client
        .next_named("task", EXPECT)
        .expect("task updated event");
    assert_eq!(frame.data_json()["kind"], "updated");

    api(
        &server,
        "PUT",
        &format!("/api/projects/TCK/tasks/{id}/desc"),
        json!({"content": "line one\n"}),
    );
    let frame = client
        .next_named("task", EXPECT)
        .expect("task updated event after content write");
    assert_eq!(frame.data_json()["kind"], "updated");

    // A comment on that content: the direct comment event, and NO
    // follow-up synthetic task event for the same write (the revision
    // pair covers the modified_at bump) — the quiet barrier proves it.
    api(
        &server,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/comments"),
        json!({"target": "desc", "from": "L1-C1", "to": "L1-C5", "text": "note"}),
    );
    let frame = client
        .next_named("comment", EXPECT)
        .expect("comment created event");
    let data = frame.data_json();
    assert_eq!(data["kind"], "created");
    assert_eq!(data["ticket"], id.as_str());
    assert_eq!(data["id"], r("c-000001"));
    // No synthetic task event may follow an in-process comment.
    assert_quiet(&mut client, &server, &sentinel);

    // A question: the direct event only, same reasoning.
    api(
        &server,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/questions"),
        json!({"question": "ship it?", "suggestions": [{"text": "yes"}]}),
    );
    let frame = client
        .next_named("question", EXPECT)
        .expect("question created event");
    assert_eq!(frame.data_json()["kind"], "created");
    assert_eq!(frame.data_json()["id"], r("q-000001"));
    // No synthetic task event may follow an in-process question.
    assert_quiet(&mut client, &server, &sentinel);

    // Themes and links carry identity too.
    api(
        &server,
        "POST",
        "/api/projects/TCK/themes",
        json!({"name": "SSE Feature"}),
    );
    let frame = client
        .next_named("theme", EXPECT)
        .expect("theme created event");
    assert_eq!(frame.data_json()["id"], "sse-feature");

    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({"title": "SSE two"}),
    );
    let other = &r("TCK-0002");
    let _ = client.next_named("task", EXPECT);
    api(
        &server,
        "POST",
        &format!("/api/projects/TCK/tasks/{id}/links"),
        json!({"kind": "related", "other": other}),
    );
    let mut linked = Vec::new();
    while linked.len() < 2 {
        let frame = client
            .next_named("link", EXPECT)
            .expect("link events for both endpoints");
        linked.push(
            frame.data_json()["ticket"]
                .as_str()
                .expect("ticket")
                .to_string(),
        );
    }
    linked.sort();
    assert_eq!(linked, sorted(vec![id.clone(), other.to_string()]));

    // Non-GET on the events route: the house 405 envelope.
    let reply = request(
        server.port,
        "POST",
        "/api/projects/TCK/events",
        &[],
        Some("{}"),
    );
    assert_eq!(reply.status, 405);
    assert_eq!(reply.json()["error"]["code"], "method-not-allowed");
}

/// The idle stream is silent (the watcher's cheap `data_version` path
/// emits nothing when nothing changed).
#[test]
fn idle_stream_emits_nothing() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello
    assert!(
        client.next_frame(Duration::from_millis(1500)).is_none(),
        "an idle stream must stay silent (default heartbeat is 15 s)"
    );
}

/// The heartbeat comment (interval injected via the test hook): bare
/// `:` comments, no data, repeating.
#[test]
fn heartbeat_comments_arrive() {
    let server = Server::spawn(ServeOpts::new("TCK").env("TICKET_SSE_HEARTBEAT_MS", "300"));
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello
    let first = client.next_frame(EXPECT).expect("first heartbeat");
    assert!(first.comment, "heartbeat is a comment frame");
    assert!(first.data.is_none());
    assert!(first.event.is_none());
    let second = client.next_frame(EXPECT).expect("second heartbeat");
    assert!(second.comment);
}

/// SIGTERM ends every open stream (clean EOF, no hang) and the server
/// exits 0 — the graceful drain never waits out its deadline on a live
/// SSE connection. The precise 2 s budget is `perf_sse_shutdown_budget`;
/// here the bound is only "no hang" (deadline plus slack).
#[cfg(unix)]
#[test]
fn shutdown_drops_streams_cleanly() {
    let mut server = Server::spawn(ServeOpts::new("TCK"));
    let mut one = SseClient::connect(server.port, &[]);
    let mut two = SseClient::connect(server.port, &[]);
    let _ = one.next_frame(EXPECT);
    let _ = two.next_frame(EXPECT);

    server.sigterm();

    let limit = SHUTDOWN_DEADLINE + Duration::from_secs(2);
    assert!(
        one.ends_within(limit),
        "first stream did not end on shutdown"
    );
    assert!(
        two.ends_within(limit),
        "second stream did not end on shutdown"
    );
    let code = server.wait_within(limit);
    assert_eq!(code, 0);
}

/// The path selects the feed (`/api/projects/ALP/events`, TCK-nmah):
/// events are per project, two clients on the same project both
/// converge, and the other project's writes stay invisible. A stray
/// `X-Ticket-Project` header selects nothing.
#[test]
fn project_path_selects_an_isolated_feed() {
    // A second project in the server's registry (its dir lives in the
    // server's world, so it outlives every write).
    let server = Server::spawn(ServeOpts::new("TCK").project("ALP", "alp"));
    let alp_root = server.extra_roots[0].clone();
    let sentinel = Sentinel::create(&server, &alp_root);

    let mut one = SseClient::connect_to(server.port, "ALP", &[]);
    let hello = one.next_frame(EXPECT).expect("hello");
    assert_eq!(hello.data_json()["project"], "ALP");
    let mut two = SseClient::connect_to(server.port, "ALP", &[("x-ticket-project", "TCK")]);
    let hello = two.next_frame(EXPECT).expect("hello");
    assert_eq!(
        hello.data_json()["project"],
        "ALP",
        "the header selects nothing"
    );

    // A CLI write IN ALP: both ALP clients see it.
    let output = run_cli(&server.world, &alp_root, ["task", "new", "in alp"], None);
    assert_eq!(output.status.code(), Some(0));
    let frame = one
        .next_named("task", EXPECT)
        .expect("alp event on client one");
    assert_eq!(frame.data_json()["id"], json!(r("ALP-0001")));
    let frame = two
        .next_named("task", EXPECT)
        .expect("alp event on client two");
    assert_eq!(frame.data_json()["id"], json!(r("ALP-0001")));

    // A write in the PRIMARY project: invisible on the ALP feed.
    let reply = request(
        server.port,
        "POST",
        "/api/projects/TCK/tasks",
        &[("content-type", "application/json")],
        Some(r#"{"title":"in tck"}"#),
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    // Cross-project events must not leak into another project's feed.
    assert_quiet(&mut one, &server, &sentinel);
}

/// An unknown project code answers with the house NotFound envelope,
/// like every other /api surface.
#[test]
fn unknown_project_is_the_house_not_found() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let mut client = SseClient::connect_to(server.port, "NOPE", &[]);
    assert_eq!(client.status, 404);
    let reply_body = client.read_rest_as_json();
    assert_eq!(reply_body["error"]["code"], "not-found");
    assert!(reply_body["error"]["message"]
        .as_str()
        .expect("message")
        .contains("NOPE"));
}

/// TCK-33rh: each asset op the server makes is announced by its kind, with the asset's id; a replace carries the new sha256, so a
/// client can tell whether it already shows those bytes.
#[test]
fn asset_edits_are_announced_by_kind() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    common::learn::create(server.port, "Asset edits");
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    let ticket = r("TCK-0001");
    let assets = format!("/api/projects/TCK/tasks/{ticket}/assets");
    let send = |method: &str, path: &str, body: &str| {
        let reply = request(server.port, method, path, &[], Some(body));
        assert_eq!(reply.status, 200, "{method} {path}: {}", reply.body_str());
        reply.json()["data"].clone()
    };
    let mut announced = |kind: &str| {
        loop {
            let frame = client
                .next_named("asset", EXPECT)
                .unwrap_or_else(|| panic!("no asset event of kind {kind}"));
            let data = frame.data_json();
            // The fingerprint's id-less echo of the same write.
            if data["kind"] == "changed" {
                continue;
            }
            assert_eq!(data["kind"], kind);
            assert_eq!(data["ticket"], json!(ticket));
            return data;
        }
    };

    let added = send("POST", &format!("{assets}?filename=a.txt"), "one");
    let aid = added["asset"]["id"].as_str().expect("id").to_string();
    let one = format!("{assets}/{aid}");
    assert_eq!(announced("created")["id"], json!(aid));

    let replaced = send("PUT", &one, "two");
    let event = announced("replaced");
    assert_eq!(event["id"], json!(aid));
    assert_eq!(event["rev"], replaced["asset"]["sha256"]);

    send("PATCH", &one, r#"{"filename":"b.txt","caption":"x"}"#);
    let event = announced("updated");
    assert_eq!(event["id"], json!(aid));
    assert!(event.get("rev").is_none());

    // Nothing moved, nothing announced.
    send("PUT", &one, "two");
    send("PATCH", &one, r#"{"filename":"b.txt","caption":"x"}"#);

    send("DELETE", &one, "");
    assert_eq!(announced("deleted")["id"], json!(aid));

    // Another file lands under the removed name; the human keeps it.
    let file = server
        .root
        .join(added["path"].as_str().expect("path"))
        .with_file_name("b.txt");
    std::fs::write(file, b"three").expect("file");
    let rel = added["path"]
        .as_str()
        .expect("path")
        .replace("a.txt", "b.txt");
    send(
        "POST",
        "/api/projects/TCK/sync",
        &json!({ "keep_file": rel }).to_string(),
    );
    assert_eq!(announced("restored")["id"], json!(aid));
}
