//! Cross-process (CLI-subprocess) writes reach connected views through
//! the watcher: ticket writes, comment/question mutations, per-ticket
//! ordering across both sources, theme/link/parent registry writes
//! (TCK-0031/0116, one table), sync imports (TCK-0132), assets
//! (TCK-0087), replayed discussion logs (TCK-0131) and the streams
//! (TCK-0138).

use super::*;

/// Cross-process writes surface: each CLI write is detected by the
/// 250 ms watcher (the latency budget is `perf_sse_cli_write_latency`),
/// including the soft-delete path (`deleted_at`, not `modified_at`).
#[test]
fn cli_subprocess_writes_surface() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    cli(&server, &["task", "new", "CLI one"], None);
    let sentinel = server.sentinel();

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    cli(&server, &["task", "new", "CLI two"], None);
    let frame = client
        .next_named("task", EXPECT)
        .expect("synthetic created event");
    assert_eq!(frame.data_json()["kind"], "created");
    assert_eq!(frame.data_json()["id"], json!(r("TCK-0002")));

    cli(&server, &["task", &r("TCK-0001"), "move", "doing"], None);
    let frame = client
        .next_named("task", EXPECT)
        .expect("synthetic updated event");
    assert_eq!(frame.data_json()["kind"], "updated");

    // An external comment: the rowid sweep announces the comment (the
    // ticket row's revision did not move — comment ops bump only
    // modified_at — so there is no task event to expect).
    cli(
        &server,
        &["task", &r("TCK-0001"), "desc", "set"],
        Some("hello line\n"),
    );
    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "comment",
            "add",
            "--target",
            "desc",
            "--from",
            "L1-C1",
            "--to",
            "L1-C1",
        ],
        Some("external note"),
    );
    let frame = client
        .next_named("comment", EXPECT)
        .expect("external comment event");
    assert_eq!(frame.data_json()["kind"], "created");
    // No task event accompanies an external comment (revision unmoved).
    assert_quiet(&mut client, &server, &sentinel);

    // An external soft delete surfaces as `deleted` even though the
    // store never bumps modified_at for it.
    cli(&server, &["task", &r("TCK-0002"), "delete"], None);
    let frame = client
        .next_named("task", EXPECT)
        .expect("synthetic deleted event");
    assert_eq!(frame.data_json()["kind"], "deleted");
    assert_eq!(frame.data_json()["id"], json!(r("TCK-0002")));
}

/// TCK-qg4r: the comments on documents are in a file, not in the database:
/// a CLI write to it and the server's own each announce one `doc_comment`,
/// and nothing else.
#[test]
fn a_moved_document_comment_log_is_announced_once() {
    if !common::require_git() {
        return;
    }
    let server = Server::spawn(ServeOpts::new("TCK"));
    common::git(&server.root, &["init", "-q", "-b", "main"]);
    let text = "# Guide\n";
    std::fs::write(server.root.join("GUIDE.md"), text).expect("write");
    let sentinel = server.sentinel();
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello
    settle(&mut client, &server, &sentinel);

    let announced = |client: &mut SseClient| {
        let frame = client.next_named("doc_comment", EXPECT).expect("event");
        assert_eq!(
            frame.data_json(),
            json!({ "type": "doc_comment", "kind": "changed" })
        );
        assert_quiet(client, &server, &sentinel);
    };
    let added = api(
        &server,
        "POST",
        "/api/projects/TCK/docs/comments",
        json!({
            "path": "GUIDE.md",
            "hash": ticket::hashes::file_hash(text.as_bytes()),
            "from": "L1-C3",
            "to": "L1-C8",
            "text": "Which?",
        }),
    );
    announced(&mut client);
    let id = added.json()["data"]["id"].as_str().expect("id").to_string();
    cli(&server, &["doc", "comment", "close", &id], None);
    announced(&mut client);
    cli(&server, &["doc", "comment", "reopen", &id], None);
    announced(&mut client);
    // A checkout that takes the log away is a move too.
    std::fs::remove_file(server.root.join("docs/tasks/_docs/comments.jsonl")).expect("rm");
    announced(&mut client);
}

/// TCK-6whs: a heartbeat keeps the revision, so the watcher tells it by the
/// lease: every one is an `updated`, also right after the claim's own.
#[test]
fn an_external_heartbeat_reaches_open_pages() {
    let server = Server::spawn(ServeOpts::new("TCK").env("TICKET_ACTOR", "Ada"));
    let as_ada = |args: &[&str]| {
        server.world.cli(&server.root).actor("Ada").run(args).ok();
    };
    cli(&server, &["task", "new", "Leased"], None);
    let id = r("TCK-0001");
    let _ = server.sentinel();
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello
    as_ada(&["task", &id, "claim", "--ttl", "1h"]);
    let mut rev = serde_json::Value::Null;
    for ttl in [None, Some("2h"), Some("3h"), Some("4h")] {
        if let Some(ttl) = ttl {
            as_ada(&["task", &id, "heartbeat", "--ttl", ttl]);
        }
        let frame = client.next_named("task", EXPECT).expect("updated event");
        let data = frame.data_json();
        assert_eq!(
            (&data["kind"], &data["id"]),
            (&json!("updated"), &json!(id))
        );
        if ttl.is_some() {
            assert_eq!(data["rev"], rev, "the revision stands still");
        }
        rev = data["rev"].clone();
    }
}

/// TCK-s19b: a reason alone moves no revision and no child row, so it has no
/// event of its own: the watcher's gap frame has the pages refetch.
#[test]
fn an_external_reason_note_reaches_open_pages() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    cli(
        &server,
        &["task", "new", "Noted", "--status", "doing"],
        None,
    );
    let _ = server.sentinel();
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello
    let id = r("TCK-0001");
    cli(
        &server,
        &["task", &id, "move", "doing", "--reason", "why"],
        None,
    );
    client.next_named("gap", EXPECT).expect("a gap frame");
}

/// The agent-in-terminal Q&A flow (Run 2 finding 1): CLI-subprocess
/// comment/question MUTATIONS — `comment edit|close|reopen|remove`,
/// `question answer|approve|resolve|reopen` — each surface as ONE per-ticket
/// event (child ops never bump the ticket revision, so the
/// child-fingerprint sweep owns them).
#[test]
fn cli_child_mutations_surface_as_single_events() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let id = seed_child_rows(&server);
    let sentinel = server.sentinel();

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    // One op = one event: no duplicate for any kind.
    let mut op = |args: &[&str], event: &str, kind: &str| {
        cli(&server, args, None);
        expect_child_event(&mut client, event, kind, &id);
        assert_quiet(&mut client, &server, &sentinel);
    };

    op(
        &[
            "task",
            &r("TCK-0001"),
            "comment",
            "edit",
            "c-000001",
            "--text",
            "edited note, now longer",
        ],
        "comment",
        "updated",
    );
    op(
        &["task", &r("TCK-0001"), "comment", "close", "c-000001"],
        "comment",
        "closed",
    );
    op(
        &["task", &r("TCK-0001"), "comment", "reopen", "c-000001"],
        "comment",
        "reopened",
    );
    op(
        &["task", &r("TCK-0001"), "comment", "remove", "c-000001"],
        "comment",
        "deleted",
    );
    op(
        &[
            "task",
            &r("TCK-0001"),
            "question",
            "answer",
            "q-000001",
            "--text",
            "yes, after review",
        ],
        "question",
        "answered",
    );
    op(
        &[
            "task",
            &r("TCK-0001"),
            "question",
            "approve",
            "q-000001",
            "--suggestion",
            "1",
        ],
        "question",
        "approved",
    );
    op(
        &["task", &r("TCK-0001"), "question", "resolve", "q-000001"],
        "question",
        "resolved",
    );
    // TCK-0106: the reopen announces itself (the reopen mass moved), not
    // as an answer op (its resolved → answered flip is credited back).
    op(
        &["task", &r("TCK-0001"), "question", "reopen", "q-000001"],
        "question",
        "reopened",
    );
}

/// Per-ticket ordering across BOTH write sources: six sequential
/// mutations (alternating API/CLI), each waited for before the next —
/// the ticket revision recorded after each mutation must be exactly
/// what its event carries, in order. (Unwaited bursts may legitimately
/// coalesce intermediate states between watcher ticks — identity events
/// promise the final state, never every intermediate.)
#[test]
fn per_ticket_ordering_across_api_and_cli() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let created = api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({"title": "ordering target"}),
    );
    let id = created.json()["data"]["id"]
        .as_str()
        .expect("id")
        .to_string();
    let sentinel = server.sentinel();

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    for round in 0..6u32 {
        let status = if round % 4 == 1 { "doing" } else { "todo" };
        if round % 2 == 0 {
            api(
                &server,
                "PATCH",
                &format!("/api/projects/TCK/tasks/{id}"),
                json!({"title": format!("v{round}")}),
            );
        } else {
            cli(&server, &["task", &id, "move", status], None);
        }
        let shown = request(
            server.port,
            "GET",
            &format!("/api/projects/TCK/tasks/{id}"),
            &[],
            None,
        );
        let expected_rev = shown.json()["data"]["ticket"]["revision"]
            .as_str()
            .expect("revision")
            .to_string();
        let frame = client
            .next_named("task", EXPECT)
            .expect("one event per waited mutation");
        let data = frame.data_json();
        assert_eq!(data["id"], id.as_str());
        assert_eq!(data["kind"], "updated");
        assert_eq!(
            data["rev"].as_str().expect("rev"),
            expected_rev,
            "round {round}: the event must carry the mutation's revision, in order"
        );
    }
    // No stray events after the six mutations.
    assert_quiet(&mut client, &server, &sentinel);
}

/// One external registry write: `setup` (CLI, before the client
/// connects), the write itself, and the frames it must announce — one
/// `event`/`kind` frame per ticket in `tickets` (placeholders, compared
/// as a set), or exactly one id-less frame when `tickets` is empty.
struct ExternalWrite {
    name: &'static str,
    setup: &'static [&'static [&'static str]],
    write: &'static [&'static str],
    event: &'static str,
    kind: &'static str,
    tickets: &'static [&'static str],
}

/// The external registry writes (TCK-0031: the GATE-3 MEDIUM staleness
/// finding — an external theme/link write left a CONNECTED view stale
/// forever; TCK-0116: the link fingerprint covers `parents`). Each
/// surfaces through the watcher's aggregate fingerprints as id-less
/// synthetics, and one write is exactly its frames.
const EXTERNAL_WRITES: &[ExternalWrite] = &[
    // A same-length rename moves the FNV mass (pins the hash, not lengths).
    ExternalWrite {
        name: "theme rename",
        setup: &[&["task", "new", "Theme probe"]],
        write: &["theme", "rename", "core", "--name", "Kernl"],
        event: "theme",
        kind: "updated",
        tickets: &[],
    },
    ExternalWrite {
        name: "theme add",
        setup: &[&["task", "new", "Theme probe"]],
        write: &["theme", "add", "Fresh coat"],
        event: "theme",
        kind: "created",
        tickets: &[],
    },
    ExternalWrite {
        name: "theme delete",
        setup: &[
            &["task", "new", "Theme probe"],
            &["theme", "add", "Fresh coat"],
        ],
        write: &["theme", "delete", "fresh-coat"],
        event: "theme",
        kind: "deleted",
        tickets: &[],
    },
    // A link moves BOTH endpoints' fingerprints: one `changed` per
    // endpoint, the same two-event shape the in-process API ops emit.
    ExternalWrite {
        name: "link add",
        setup: &[&["task", "new", "Link one"], &["task", "new", "Link two"]],
        write: &["task", "TCK-0001", "link", "add", "related", "TCK-0002"],
        event: "link",
        kind: "changed",
        tickets: &["TCK-0001", "TCK-0002"],
    },
    ExternalWrite {
        name: "link remove",
        setup: &[
            &["task", "new", "Link one"],
            &["task", "new", "Link two"],
            &["task", "TCK-0001", "link", "add", "related", "TCK-0002"],
        ],
        write: &["task", "TCK-0001", "link", "remove", "related", "TCK-0002"],
        event: "link",
        kind: "changed",
        tickets: &["TCK-0001", "TCK-0002"],
    },
    // A parent REPLACE is an in-place update of the child's row (same
    // rowid, same edge count): child, old parent and new parent move.
    ExternalWrite {
        name: "parent replace",
        setup: &[
            &["task", "new", "Old feature"],
            &["task", "new", "New feature"],
            &["task", "new", "Slice"],
            &["task", "TCK-0003", "link", "add", "parent", "TCK-0001"],
        ],
        write: &["task", "TCK-0003", "link", "add", "parent", "TCK-0002"],
        event: "link",
        kind: "changed",
        tickets: &["TCK-0001", "TCK-0002", "TCK-0003"],
    },
];

/// [`EXTERNAL_WRITES`], each row on its own server and thread (the
/// placeholder map is per thread, so every row counts from `TCK-0001`).
#[test]
fn external_registry_writes_reach_connected_views() {
    std::thread::scope(|scope| {
        let rows: Vec<_> = EXTERNAL_WRITES
            .iter()
            .map(|row| {
                std::thread::Builder::new()
                    .name(row.name.to_string())
                    .spawn_scoped(scope, || external_write_row(row))
                    .expect("spawn row thread")
            })
            .collect();
        for (row, handle) in EXTERNAL_WRITES.iter().zip(rows) {
            if let Err(panic) = handle.join() {
                eprintln!("external write row {:?} failed", row.name);
                std::panic::resume_unwind(panic);
            }
        }
    });
}

fn external_write_row(row: &ExternalWrite) {
    let server = Server::spawn(ServeOpts::new("TCK"));
    for args in row.setup {
        cli(&server, args, None);
    }
    let sentinel = server.sentinel();
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello
                                       // Whatever the setup writes still announce is not under test.
    let _ = settle(&mut client, &server, &sentinel);

    cli(&server, row.write, None);
    let mut seen = Vec::new();
    for _ in 0..row.tickets.len().max(1) {
        let frame = client
            .next_named(row.event, EXPECT)
            .unwrap_or_else(|| panic!("{}: only {seen:?} {} events", row.name, row.event));
        let data = frame.data_json();
        assert_eq!(data["kind"], row.kind, "{}: {data}", row.name);
        if row.tickets.is_empty() {
            assert!(
                data.get("id").is_none() && data.get("ticket").is_none(),
                "{}: the aggregate synthetic names no slug: {data}",
                row.name
            );
        }
        seen.push(data["ticket"].as_str().unwrap_or_default().to_string());
    }
    if !row.tickets.is_empty() {
        let want = sorted(row.tickets.iter().map(|id| r(id)).collect());
        assert_eq!(sorted(seen), want, "{}: one event per endpoint", row.name);
    }
    // One write = exactly those frames: no synthetic duplicate.
    assert_quiet(&mut client, &server, &sentinel);
}

/// TCK-0132: an external `ticket sync` that IMPORTS a hand-edited theme
/// file and a hand-edited `blocks:` line writes the database through the
/// store (no in-process emit) — the existing theme and link fingerprints
/// surface both as synthetics, so connected views refetch.
#[test]
fn external_sync_imports_of_themes_and_links_reach_connected_views() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    cli(&server, &["task", "new", "Holder"], None);
    cli(&server, &["task", "new", "Target"], None);
    cli(&server, &["sync"], None); // writes `_themes/` (the upgrade catch-up)
    let task_dir = server.root.join("docs/tasks");

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    let core = task_dir.join("_themes/core.toml");
    let text = std::fs::read_to_string(&core).expect("core.toml");
    std::fs::write(&core, text.replace("\"Core\"", "\"Kernel\"")).unwrap();
    cli(&server, &["sync"], None);
    let frame = client
        .next_named("theme", EXPECT)
        .expect("theme event for the imported theme file");
    assert_eq!(frame.data_json()["kind"], "updated");

    let holder = std::fs::read_dir(&task_dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.to_string_lossy().ends_with("-Holder"))
        .expect("holder dir");
    let md = std::fs::read_to_string(holder.join("ticket.md")).unwrap();
    std::fs::write(
        holder.join("ticket.md"),
        md.replace("blocks: []", &r("blocks: [TCK-0002]")),
    )
    .unwrap();
    cli(&server, &["sync"], None);
    let frame = client
        .next_named("link", EXPECT)
        .expect("link event for the imported blocks edge");
    assert_eq!(frame.data_json()["kind"], "changed");
}

/// The asset twin (TCK-0087): an external CLI `asset add` touches no
/// ticket row the revision covers, so the per-ticket asset fingerprint is
/// what surfaces it — one id-less `changed` event naming the ticket.
#[test]
fn external_asset_writes_reach_connected_views() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    cli(&server, &["task", "new", "Asset probe"], None);
    let png = server.root.join("probe.png");
    std::fs::write(&png, b"\x89PNG\r\n\x1a\nprobe-bytes").expect("write asset source");
    let sentinel = server.sentinel();

    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "asset",
            "add",
            png.to_str().expect("utf8"),
        ],
        None,
    );
    let frame = client
        .next_named("asset", EXPECT)
        .expect("asset event for the external add");
    assert_eq!(frame.data_json()["kind"], "changed");
    assert_eq!(frame.data_json()["ticket"], json!(r("TCK-0001")));
    // One add = one synthetic (the CLI's own in-process path emitted
    // nothing here).
    assert_quiet(&mut client, &server, &sentinel);

    // An in-process write is announced by itself, with its own kind.
    let reply = request(
        server.port,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0001/assets/a-000001"),
        &[],
        Some(r#"{"caption":"probed"}"#),
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    let frame = client
        .next_named("asset", EXPECT)
        .expect("asset event for the caption edit");
    assert_eq!(frame.data_json()["kind"], "updated");

    // External edits: new bytes, then a new name.
    let next = server.root.join("next.png");
    std::fs::write(&next, b"\x89PNG\r\n\x1a\nnext-bytes").expect("write next source");
    let replace = ["replace", "a-000001", next.to_str().expect("utf8")];
    let rename = ["update", "a-000001", "--name", "renamed.png"];
    for edit in [replace.as_slice(), &rename] {
        let ticket = r("TCK-0001");
        let args = [&["task", ticket.as_str(), "asset"], edit].concat();
        cli(&server, &args, None);
        let frame = client
            .next_named("asset", EXPECT)
            .expect("asset event for the external edit");
        assert_eq!(frame.data_json()["kind"], "changed", "{edit:?}");
        assert!(frame.data_json().get("rev").is_none());
        assert_quiet(&mut client, &server, &sentinel);
    }

    // TCK-8n07: a hand rename an external sync reconciles.
    let assets =
        common::owned_dir_in(&server.root.join("docs/tasks"), &r("TCK-0001")).join("assets");
    std::fs::rename(assets.join("renamed.png"), assets.join("by-hand.png")).expect("mv");
    cli(&server, &["sync"], None);
    let frame = client
        .next_named("asset", EXPECT)
        .expect("asset event for the reconciled rename");
    assert_eq!(frame.data_json()["kind"], "changed");
    assert_eq!(frame.data_json()["ticket"], json!(r("TCK-0001")));
    assert_quiet(&mut client, &server, &sentinel);

    cli(
        &server,
        &["task", &r("TCK-0001"), "asset", "remove", "a-000001"],
        None,
    );
    let frame = client
        .next_named("asset", EXPECT)
        .expect("asset event for the external remove");
    // The aggregate cannot name the op — every external move is the same
    // id-less `changed`; the client refetches the ticket family.
    assert_eq!(frame.data_json()["kind"], "changed");
}

/// TCK-0131: a replayed `discussion.jsonl` (events pulled from another
/// clone, imported by an external `ticket sync`) reaches open browsers
/// through the watcher like any external write — a `created` frame for the
/// new comment and a `closed` flip for an existing one — and replaying
/// the same file again (an idempotent re-sync) announces nothing.
#[test]
fn replayed_discussion_events_announce_and_an_idempotent_replay_is_silent() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let id = seed_child_rows(&server);
    let sentinel = server.sentinel();
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    // The "pulled" events: a new comment + a close of the seeded one,
    // appended to the log the way a union merge would.
    let dir = std::fs::read_dir(server.root.join("docs/tasks"))
        .unwrap()
        .filter_map(Result::ok)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("{id}-"))
        })
        .expect("ticket dir")
        .path();
    let log = dir.join("discussion.jsonl");
    let mut text = std::fs::read_to_string(&log).unwrap();
    let ticket = ticket::store::Store::open(&server.root)
        .unwrap()
        .get_ticket(&id)
        .unwrap()
        .unwrap();
    let pulled_add = ticket::discussion::Event::new(
        "2031-01-01T00:00:00Z",
        0,
        "c-p0zz3dk",
        None,
        ticket::discussion::Op::CommentAdd {
            target: "desc".into(),
            rev: ticket.desc_hash.clone(),
            from: "L1-C1".into(),
            to: "L1-C5".into(),
            src: "hello".into(),
            text: "from another clone".into(),
            was: None,
        },
    );
    let pulled_close = ticket::discussion::Event::new(
        "2031-01-01T00:00:00Z",
        1,
        &r("c-000001"),
        None,
        ticket::discussion::Op::CommentClose,
    );
    text.push_str(&pulled_add.line());
    text.push_str(&pulled_close.line());
    std::fs::write(&log, &text).unwrap();

    cli(&server, &["sync"], None);
    let mut seen: Vec<(String, String)> = Vec::new();
    while seen.len() < 2 {
        let frame = client
            .next_named("comment", EXPECT)
            .unwrap_or_else(|| panic!("replayed comment events: only {seen:?}"));
        let data = frame.data_json();
        seen.push((
            data["kind"].as_str().unwrap_or_default().to_string(),
            data["id"].as_str().unwrap_or_default().to_string(),
        ));
    }
    assert!(
        seen.iter()
            .any(|(kind, cid)| kind == "created" && cid == "c-p0zz3dk"),
        "{seen:?}"
    );
    assert!(seen.iter().any(|(kind, _)| kind == "closed"), "{seen:?}");

    // Idempotent replay: the same bytes again — nothing new to announce.
    // (Whatever the first sync still announces is not under test.)
    let _ = settle(&mut client, &server, &sentinel);
    cli(&server, &["sync"], None);
    // No churn on an idempotent replay.
    assert_quiet(&mut client, &server, &sentinel);
}

/// An API `PUT /api/projects/TCK/streams` announces one id-less `stream` event (the
/// in-process emit; the watcher's fingerprint twin is deduped), and a
/// CLI-subprocess `stream claim` / `stream clear` surfaces through the
/// watcher's streams fingerprint as the same shape.
#[test]
fn stream_writes_announce_stream_events() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    cli(&server, &["task", "new", "In a stream"], None);
    let sentinel = server.sentinel();
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    // In-process: PUT /api/projects/TCK/streams (the body is the text).
    let reply = request(
        server.port,
        "PUT",
        "/api/projects/TCK/streams",
        &[],
        Some("## A\n- TCK-0001\n"),
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    let frame = client
        .next_named("stream", EXPECT)
        .expect("stream event for PUT /api/projects/TCK/streams");
    assert_eq!(
        frame.data_json(),
        json!({"type": "stream", "kind": "changed"})
    );
    // No duplicate synthetic twin for the same write: one write = one
    // stream event.
    assert_quiet(&mut client, &server, &sentinel);

    // Cross-process: a CLI claim, then a CLI clear.
    server
        .world
        .cli(&server.root)
        .actor("agent-sse")
        .run(["stream", "claim", "A"])
        .ok();
    let frame = client
        .next_named("stream", EXPECT)
        .expect("synthetic stream event for a CLI claim");
    assert_eq!(
        frame.data_json(),
        json!({"type": "stream", "kind": "changed"})
    );
    cli(&server, &["stream", "clear"], None);
    let frame = client
        .next_named("stream", EXPECT)
        .expect("synthetic stream event for a CLI clear");
    assert_eq!(frame.data_json()["type"], "stream");
}

/// TCK-sscm: a mark set by another process is a `changes` event, not a gap.
#[test]
fn an_external_mark_reaches_open_pages() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    cli(&server, &["task", "new", "Probe"], None);
    let sentinel = server.sentinel();
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello
    cli(&server, &["changes", "--mark"], None);
    let frame = client.next_frame(EXPECT).expect("a frame");
    assert_eq!(frame.event.as_deref(), Some("changes"));
    assert_eq!(
        frame.data_json(),
        json!({ "type": "changes", "kind": "seen" })
    );
    // Listing is no event.
    cli(&server, &["changes"], None);
    assert_quiet(&mut client, &server, &sentinel);
}

/// Marking as seen in the web UI is one event, also with the watcher's scan.
#[test]
fn marking_as_seen_is_one_event() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    cli(&server, &["task", "new", "Probe"], None);
    let sentinel = server.sentinel();
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello
    let panel = || common::serve::http_get(server.port, "/api/projects/TCK/changes").json();
    panel();
    // The first look starts the mark.
    let frame = client.next_frame(EXPECT).expect("a frame");
    assert_eq!(frame.event.as_deref(), Some("changes"));
    cli(&server, &["task", "new", "Late"], None);
    client.next_named("task", EXPECT).expect("the new ticket");
    let token = panel()["data"]["token"].clone();
    api(
        &server,
        "POST",
        "/api/projects/TCK/changes/seen",
        json!({ "token": token }),
    );
    let frame = client.next_frame(EXPECT).expect("a frame");
    assert_eq!(frame.event.as_deref(), Some("changes"));
    assert_quiet(&mut client, &server, &sentinel);
}
