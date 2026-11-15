//! `Last-Event-ID` resume: the future-id clamp, the stale resume after a
//! restart, the mid-stream reconnect and the hundred-write replay.

use super::*;

/// A `Last-Event-ID` AHEAD of the newest seq (Run 2 finding 3) must not
/// silence the connection forever: the id clamps to newest, the server
/// says so with an honest gap frame, and live events flow afterwards.
#[test]
fn future_last_event_id_clamps_and_streams() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let mut seeding = SseClient::connect(server.port, &[]);
    let _ = seeding.next_frame(EXPECT); // hello (+ hub creation)
    drop(seeding);
    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({ "title": "one" }),
    );
    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({ "title": "two" }),
    );
    // Two events exist: the newest allocated seq is 2.

    let mut client = SseClient::connect(server.port, &[("last-event-id", "999999")]);
    let hello = client.next_frame(EXPECT).expect("hello");
    assert_eq!(hello.id, Some(2), "the resume floor clamps to newest");
    let gap = client.next_frame(EXPECT).expect("gap frame");
    assert_eq!(gap.event.as_deref(), Some("gap"));
    let data = gap.data_json();
    assert!(
        data["reason"]
            .as_str()
            .expect("reason")
            .starts_with("Last-Event-ID is ahead"),
        "gap payload: {data}"
    );
    assert!(
        gap.id.is_none(),
        "a gap carries no id (the client keeps its last real event)"
    );

    // The old failure mode: every live event sat at/below the future
    // floor and was Skip'ed forever. Now they flow.
    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({ "title": "three" }),
    );
    let frame = client
        .next_named("task", EXPECT)
        .expect("live events flow after the clamp");
    assert_eq!(frame.data_json()["id"], json!(r("TCK-0003")));
    assert!(frame.id.unwrap_or(0) > 2, "seqs continue past the clamp");
}

/// A stale resume after a server restart (Run 2 finding 4): the new
/// hub's ring is empty and the underflow check cannot fire, so the old
/// code silently streamed nothing. Now the reconnect gets an honest gap
/// (the refetch nudge — writes from the downtime are NOT replayable),
/// the forced reconcile runs, and live events continue on the persisted
/// seq line.
#[cfg(unix)]
#[test]
fn stale_resume_after_restart_gets_gap_and_lives() {
    let mut server = Server::spawn(ServeOpts::new("TCK"));

    // Generation one: two events (seqs 1 and 2) land in the ring and
    // the persistent counter.
    let mut seeding = SseClient::connect(server.port, &[]);
    let _ = seeding.next_frame(EXPECT); // hello
    for title in ["before restart one", "before restart two"] {
        let reply = request(
            server.port,
            "POST",
            "/api/projects/TCK/tasks",
            &[("content-type", "application/json")],
            Some(&format!(r#"{{"title":"{title}"}}"#)),
        );
        assert_eq!(reply.status, 200, "{}", reply.body_str());
        let frame = seeding
            .next_named("task", EXPECT)
            .expect("pre-restart event");
        assert!(frame.id.unwrap_or(0) <= 2);
    }
    drop(seeding);

    // A clean stop, a write DURING downtime (no listener → no events,
    // but the world moves), and a fresh process on the same dirs.
    server.sigterm();
    let code = server.wait_within(SHUTDOWN_DEADLINE + Duration::from_secs(2));
    assert_eq!(code, 0);
    run_cli(
        &server.world,
        &server.root,
        ["task", "new", "written during downtime"],
        None,
    );
    let sentinel = server.sentinel();

    server.restart();
    let mut client = SseClient::connect(server.port, &[("last-event-id", "1")]);
    let hello = client.next_frame(EXPECT).expect("hello");
    assert_eq!(hello.id, Some(1), "the stale resume id stays the floor");
    let gap = client.next_frame(EXPECT).expect("gap frame");
    assert_eq!(gap.event.as_deref(), Some("gap"));
    let data = gap.data_json();
    assert!(
        data["reason"].as_str().expect("reason").contains("reset"),
        "gap payload: {data}"
    );
    // The boot-baselined reconcile adds nothing beyond the gap nudge; the
    // barrier's own two sentinels are the first allocations after the
    // restart — seqs 3 and 4, continuing from the persisted counter.
    let last = assert_quiet(&mut client, &server, &sentinel);
    assert_eq!(last.id, Some(4), "seqs continue from the persisted counter");

    // Live events continue on the persisted seq line (next is 5).
    let reply = request(
        server.port,
        "POST",
        "/api/projects/TCK/tasks",
        &[("content-type", "application/json")],
        Some(r#"{"title":"after restart"}"#),
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    let frame = client
        .next_named("task", EXPECT)
        .expect("live events flow after the restart gap");
    assert_eq!(frame.data_json()["id"], json!(r("TCK-0004")));
    assert_eq!(frame.id, Some(5), "seqs continue past the sentinels");
}

/// TCK-wjqn: a CURRENT resume after a restart — the client saw every
/// event (its `Last-Event-ID` IS the newest persisted seq), then a CLI
/// write landed while the server was down. The new hub's boot snapshot
/// already contains that write and its ring is empty, so neither the
/// replay nor the forced reconcile can name it: the resume must still
/// answer the reset gap, or the client never refetches (the e2e restart
/// smoke caught this — the old rule only fired for `resume < newest`).
#[cfg(unix)]
#[test]
fn current_resume_after_restart_gets_gap() {
    let mut server = Server::spawn(ServeOpts::new("TCK"));

    let mut seeding = SseClient::connect(server.port, &[]);
    let _ = seeding.next_frame(EXPECT); // hello
    let reply = request(
        server.port,
        "POST",
        "/api/projects/TCK/tasks",
        &[("content-type", "application/json")],
        Some(r#"{"title":"before restart"}"#),
    );
    assert_eq!(reply.status, 200, "{}", reply.body_str());
    let seen = seeding
        .next_named("task", EXPECT)
        .expect("pre-restart event")
        .id
        .expect("event id");
    drop(seeding);

    server.sigterm();
    let code = server.wait_within(SHUTDOWN_DEADLINE + Duration::from_secs(2));
    assert_eq!(code, 0);
    run_cli(
        &server.world,
        &server.root,
        ["task", "new", "written during downtime"],
        None,
    );

    server.restart();
    let resume = seen.to_string();
    let mut client = SseClient::connect(server.port, &[("last-event-id", resume.as_str())]);
    let hello = client.next_frame(EXPECT).expect("hello");
    assert_eq!(hello.id, Some(seen), "the resume id stays the floor");
    let gap = client.next_frame(EXPECT).expect("gap frame");
    assert_eq!(gap.event.as_deref(), Some("gap"), "frame: {gap:?}");
    assert!(
        gap.data_json()["reason"]
            .as_str()
            .expect("reason")
            .contains("reset"),
        "gap payload: {:?}",
        gap.data
    );
}

/// `Last-Event-ID` mid-stream reconnect: events missed while offline
/// replay exactly once, then the live tail continues.
#[test]
fn last_event_id_reconnect_mid_stream() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let mut first = SseClient::connect(server.port, &[]);
    let _ = first.next_frame(EXPECT); // hello

    for index in 0..3 {
        api(
            &server,
            "POST",
            "/api/projects/TCK/tasks",
            json!({"title": format!("offline {index}")}),
        );
        let frame = first
            .next_named("task", EXPECT)
            .expect("event before the drop");
        let _ = frame;
    }
    let resume = 3u64; // the third event's seq (1-based, nothing else emitted)
    drop(first); // the connection dies mid-stream

    // Two writes while nobody listens: the hub + ring persist.
    for index in 3..5 {
        api(
            &server,
            "POST",
            "/api/projects/TCK/tasks",
            json!({"title": format!("offline {index}")}),
        );
    }

    let mut second = SseClient::connect(server.port, &[("last-event-id", &resume.to_string())]);
    let hello = second.next_frame(EXPECT).expect("hello");
    // The floor covers the replayed seqs too (the double-delivery fix):
    // the replay is about to deliver 4 and 5, so an EventSource that
    // auto-reconnects off this hello resumes after 5, not after 3.
    assert_eq!(hello.id, Some(5), "hello carries the post-replay floor");

    let mut replayed = Vec::new();
    while replayed.len() < 2 {
        let frame = second.next_frame(EXPECT).expect("replayed events");
        if frame.event.as_deref() == Some("task") {
            replayed.push(frame.data_json()["id"].as_str().expect("id").to_string());
        }
    }
    assert_eq!(replayed, vec![r("TCK-0004"), r("TCK-0005")]);

    // The live tail continues after the replay.
    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({"title": "back live"}),
    );
    let frame = second
        .next_named("task", EXPECT)
        .expect("live event after replay");
    assert_eq!(frame.data_json()["id"], json!(r("TCK-0006")));
}

/// 100 rapid writes across both sources: a live reader loses nothing
/// (every id exactly once — the dedupe contract), and a `Last-Event-ID`
/// reconnect replays the full set from the ring.
#[test]
fn hundred_rapid_writes_no_loss_and_replay() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let mut client = SseClient::connect(server.port, &[]);
    let hello = client.next_frame(EXPECT).expect("hello");
    let resume = hello.id.expect("hello id");

    const TOTAL: usize = 100;
    let mut expected = std::collections::HashSet::new();
    for index in 0..TOTAL {
        let title = format!("rapid {index:03}");
        if index % 5 == 0 {
            // CLI-subprocess write (watcher-synthetic events).
            cli(&server, &["task", "new", &title], None);
        } else {
            // API write (direct in-process events).
            let created = api(
                &server,
                "POST",
                "/api/projects/TCK/tasks",
                json!({ "title": title }),
            );
            let _ = created;
        }
    }
    // TCK-0128: the wrappers learned each created id, in creation order.
    for index in 0..TOTAL {
        expected.insert(r(&format!("TCK-{:0>4}", index + 1)));
    }

    let mut seen: Vec<String> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(60);
    while seen.len() < TOTAL {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .unwrap_or(Duration::from_millis(1));
        let frame = client
            .next_named("task", remaining)
            .expect("100 created events");
        assert_eq!(frame.data_json()["kind"], "created");
        seen.push(frame.data_json()["id"].as_str().expect("id").to_string());
    }
    let unique: std::collections::HashSet<_> = seen.iter().cloned().collect();
    assert_eq!(unique.len(), TOTAL, "ids must be unique (no duplicates)");
    let expected: Vec<String> = expected.into_iter().collect();
    for id in &expected {
        assert!(seen.contains(id), "lost event for {id}");
    }

    // The reconnect replay: from the hello's id, the whole run is in the
    // ring (100 < 1000), no gap frame, no duplicates.
    let mut replayed = SseClient::connect(server.port, &[("last-event-id", &resume.to_string())]);
    let _ = replayed.next_frame(EXPECT).expect("hello");
    let mut replay_ids: Vec<String> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while replay_ids.len() < TOTAL {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .unwrap_or(Duration::from_millis(1));
        let frame = replayed.next_frame(remaining).expect("replayed events");
        // The ring covers the run: no replay gap. (A recorded watcher
        // `gap` — the TCK-0073 unattributed-commit nudge, emitted when a
        // loaded machine starves the watcher past WATCH_MAX_DEFER and it
        // reconciles mid-batch — is a ring entry like any event, not a
        // hole in the replay.)
        if frame.event.as_deref() == Some("gap") {
            let data = frame.data_json();
            assert!(
                frame.id.is_some()
                    && data["reason"]
                        .as_str()
                        .is_some_and(|reason| reason.starts_with("external commit")),
                "ring covers the run: {data}"
            );
        }
        if frame.event.as_deref() == Some("task") {
            replay_ids.push(frame.data_json()["id"].as_str().expect("id").to_string());
        }
    }
    let unique: std::collections::HashSet<_> = replay_ids.iter().cloned().collect();
    assert_eq!(unique.len(), TOTAL);
    for id in &expected {
        assert!(replay_ids.contains(id), "replay lost {id}");
    }
}
