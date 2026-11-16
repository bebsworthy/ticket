//! One write, one event: in-process writes are never echoed by the
//! watcher's synthetic twin, and the fingerprint sweeps never swallow a
//! mutation (TCK-0025's first-flip, TCK-0027's rapid bursts).

use super::*;

/// API parity for child mutations (finding 1's flip side): the direct
/// in-process event is the ONLY event — the fingerprint sweep's
/// synthetic twin is suppressed by the ring (the quiet barriers).
#[test]
fn api_child_mutations_stay_single_events() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let id = seed_child_rows(&server);

    let sentinel = server.sentinel();
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    api(
        &server,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0001/comments/c-000001"),
        json!({ "text": "api edited, rather longer" }),
    );
    let frame = client
        .next_named("comment", EXPECT)
        .expect("direct comment updated event");
    let data = frame.data_json();
    assert_eq!(data["kind"], "updated");
    assert_eq!(data["id"], r("c-000001"));
    assert_eq!(data["ticket"], id.as_str());
    // The watcher must not add a synthetic twin for an in-process edit.
    assert_quiet(&mut client, &server, &sentinel);

    api(
        &server,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0001/comments/c-000001"),
        json!({ "status": "closed" }),
    );
    let frame = client
        .next_named("comment", EXPECT)
        .expect("direct comment closed event");
    assert_eq!(frame.data_json()["kind"], "closed");
    // No synthetic twin after an in-process close.
    assert_quiet(&mut client, &server, &sentinel);

    api(
        &server,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001/answer"),
        json!({ "text": "api answer, sufficiently long" }),
    );
    let frame = client
        .next_named("question", EXPECT)
        .expect("direct question answered event");
    let data = frame.data_json();
    assert_eq!(data["kind"], "answered");
    assert_eq!(data["id"], r("q-000001"));
    // No synthetic twin after an in-process answer.
    assert_quiet(&mut client, &server, &sentinel);
    api(
        &server,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001/resolve"),
        json!({}),
    );
    let frame = client
        .next_named("question", EXPECT)
        .expect("direct question resolved event");
    assert_eq!(frame.data_json()["kind"], "resolved");
    api(
        &server,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001/reopen"),
        json!({}),
    );
    let frame = client
        .next_named("question", EXPECT)
        .expect("direct question reopened event");
    assert_eq!(frame.data_json()["kind"], "reopened");
    // No synthetic twin after an in-process reopen.
    assert_quiet(&mut client, &server, &sentinel);
    // TCK-sydn: an edit is one `edited` frame, no twin.
    api(
        &server,
        "PATCH",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001"),
        json!({ "question": "api edited question?", "context": "Why." }),
    );
    let frame = client
        .next_named("question", EXPECT)
        .expect("direct question edited event");
    let data = frame.data_json();
    assert_eq!(data["kind"], "edited");
    assert_eq!(data["id"], r("q-000001"));
    assert_quiet(&mut client, &server, &sentinel);
    // TCK-6cbv: unanswer, clarify, unclarify — one frame each, no twin.
    let base = r("/api/projects/TCK/tasks/TCK-0001/questions/q-000001");
    for (method, path, body, kind) in [
        ("DELETE", format!("{base}/answer"), json!({}), "unanswered"),
        (
            "POST",
            format!("{base}/clarify"),
            json!({ "note": "why?" }),
            "clarified",
        ),
        (
            "DELETE",
            format!("{base}/clarify"),
            json!({}),
            "unclarified",
        ),
    ] {
        api(&server, method, &path, body);
        let frame = client
            .next_named("question", EXPECT)
            .unwrap_or_else(|| panic!("direct question {kind} event"));
        let data = frame.data_json();
        assert_eq!(data["kind"], kind);
        assert_eq!(data["id"], r("q-000001"));
        assert_quiet(&mut client, &server, &sentinel);
    }
}

/// TCK-0025's Run 2 finding (the first-flip swallow): an insert batch
/// from empty announces every `created`, and the FIRST mutation after
/// the batch announces exactly one event. The old reconcile scanned the
/// child fingerprints with the OLD rowid watermark in the same pass
/// whose insert sweep advanced it, so a ticket with no baseline print
/// (booted from empty) had its first post-batch scan record the
/// baseline and DROP the delta — `question add` ×2 then `answer q1`
/// produced zero frames while every later flip announced.
#[test]
fn first_question_flip_after_insert_batch_is_announced() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    cli(&server, &["task", "new", "first flip"], None);
    cli(
        &server,
        &["task", &r("TCK-0001"), "desc", "set"],
        Some("hello line\n"),
    );

    // Connect BEFORE any question exists: the hub's boot snapshot has
    // no question baseline for the ticket.
    let sentinel = server.sentinel();
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    // The insert batch from empty: two CLI `question add`s.
    for prompt in ["ship it?", "really?"] {
        cli(
            &server,
            &["task", &r("TCK-0001"), "question", "add"],
            Some(&format!(
                r#"{{"question":"{prompt}","suggestions":[{{"text":"yes"}}]}}"#
            )),
        );
    }
    for id in ["q-000001", "q-000002"] {
        let frame = client
            .next_named("question", EXPECT)
            .unwrap_or_else(|| panic!("no created frame for {id}"));
        let data = frame.data_json();
        assert_eq!(data["kind"], "created", "{data}");
        assert_eq!(data["id"], r(id), "{data}");
    }

    // THE probe: answer the first question → exactly ONE event (the
    // old code delivered ZERO here), kind `answered`, the ticket named,
    // no row id.
    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "question",
            "answer",
            "q-000001",
            "--text",
            "yes, after review",
        ],
        None,
    );
    expect_child_event(&mut client, "question", "answered", &r("TCK-0001"));
    // Exactly one event for the first flip after the batch.
    assert_quiet(&mut client, &server, &sentinel);

    // Every later flip keeps announcing (the probe's tail).
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "resolve", "q-000001"],
        None,
    );
    expect_child_event(&mut client, "question", "resolved", &r("TCK-0001"));
    // TCK-sydn: a CLI edit announces one `edited` (the watcher's edit
    // mass).
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "edit", "q-000002"],
        Some(r#"{"question":"really, truly?","suggestions":[{"text":"yes"}]}"#),
    );
    expect_child_event(&mut client, "question", "edited", &r("TCK-0001"));
    assert_quiet(&mut client, &server, &sentinel);

    // TCK-6cbv: each CLI decision change and clarify announces its kind
    // (the watcher's approved-position, answer and clarify prints) — a
    // single-choice switch included.
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "add"],
        Some(r#"{"question":"which?","suggestions":[{"text":"a"},{"text":"b"}]}"#),
    );
    let frame = client.next_named("question", EXPECT).expect("created");
    assert_eq!(frame.data_json()["kind"], "created");
    let t = r("TCK-0001");
    let steps: [(&[&str], &str); 7] = [
        (&["clarify", "q-000003", "--note", "why?"], "clarified"),
        (&["unclarify", "q-000003"], "unclarified"),
        (&["approve", "q-000003", "--suggestion", "1"], "approved"),
        (&["approve", "q-000003", "--suggestion", "2"], "approved"),
        (&["unapprove", "q-000003"], "unapproved"),
        (&["answer", "q-000003", "--text", "neither"], "answered"),
        (&["unanswer", "q-000003"], "unanswered"),
    ];
    for (args, kind) in steps {
        let mut argv = vec!["task", t.as_str(), "question"];
        let real: Vec<String> = args.iter().map(|arg| r(arg)).collect();
        argv.extend(real.iter().map(String::as_str));
        cli(&server, &argv, None);
        expect_child_event(&mut client, "question", kind, &t);
        assert_quiet(&mut client, &server, &sentinel);
    }
}

/// The comments twin of the first-flip probe: `comment add` ×2 from
/// empty, then `close` on the first → exactly one `closed` event (the
/// swallow applied to the comment fingerprints the same way).
#[test]
fn first_comment_flip_after_insert_batch_is_announced() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    cli(&server, &["task", "new", "comment flip"], None);
    cli(
        &server,
        &["task", &r("TCK-0001"), "desc", "set"],
        Some("hello line\n"),
    );

    let sentinel = server.sentinel();
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    for text in ["first note", "second note"] {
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
                "L1-C5",
            ],
            Some(text),
        );
    }
    for id in ["c-000001", "c-000002"] {
        let frame = client
            .next_named("comment", EXPECT)
            .unwrap_or_else(|| panic!("no created frame for {id}"));
        let data = frame.data_json();
        assert_eq!(data["kind"], "created", "{data}");
        assert_eq!(data["id"], r(id), "{data}");
    }
    cli(
        &server,
        &["task", &r("TCK-0001"), "comment", "close", "c-000001"],
        None,
    );
    expect_child_event(&mut client, "comment", "closed", &r("TCK-0001"));
    // Exactly one event for the first comment flip after the batch.
    assert_quiet(&mut client, &server, &sentinel);
    cli(
        &server,
        &["task", &r("TCK-0001"), "comment", "reopen", "c-000001"],
        None,
    );
    expect_child_event(&mut client, "comment", "reopened", &r("TCK-0001"));
}

/// TCK-0027's Run 2 finding 1 (the loop's cadence repro): rapid
/// same-ticket question mutations — each burst fired without waiting
/// between its moves, so the 250 ms watcher legitimately sees several
/// deltas in ONE fingerprint window — announce EVERY mutation exactly
/// once, none consumed. Before the fix the ranked single kind (and the
/// seed's absorb of just-inserted mutations, and the prior scan's
/// same-kind ring twin) silently swallowed the losers: the feed stays
/// "connected", so the SPA never learns (the loop's closing beat died
/// here 9/25 rounds in the verifier's plain-HTTP repro). Bursts: add +
/// answer; the loop's own add → API approve → CLI resolve; answer +
/// resolve of a baselined question; approve + resolve of another.
#[test]
fn rapid_same_ticket_question_bursts_announce_every_op() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    seed_child_rows(&server);
    // A second baselined open question for the approve+resolve burst.
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "add"],
        Some(r#"{"question":"second baselined?","suggestions":[{"text":"yes"}]}"#),
    );

    let sentinel = server.sentinel();
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello

    /// Collect `count` question frames as a sorted (kind, has-id)
    /// multiset — order across sources (in-process vs watcher) is not
    /// deterministic, identity is.
    fn collect(client: &mut SseClient, count: usize, what: &str) -> Vec<(String, bool)> {
        let mut seen: Vec<(String, bool)> = Vec::new();
        let deadline = Instant::now() + EXPECT;
        while seen.len() < count {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .unwrap_or(Duration::from_millis(1));
            let frame = client
                .next_named("question", remaining)
                .unwrap_or_else(|| panic!("{what}: only {seen:?} of {count} events"));
            let data = frame.data_json();
            assert_eq!(data["ticket"], json!(r("TCK-0001")), "{what}: {data}");
            seen.push((
                data["kind"].as_str().expect("kind").to_string(),
                data.get("id").is_some(),
            ));
        }
        seen.sort();
        seen
    }

    // Burst 1: CLI add + CLI answer inside one window — the exact-id
    // `created` AND the flip (the old seed absorb consumed the flip).
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "add"],
        Some(r#"{"question":"rushed one?"}"#),
    );
    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "question",
            "answer",
            "q-000003",
            "--text",
            "rushed answer",
        ],
        None,
    );
    assert_eq!(
        collect(&mut client, 2, "add+answer"),
        vec![("answered".into(), false), ("created".into(), true)],
        "add+answer in one window: created AND answered, none consumed"
    );
    // Add+answer may not echo.
    assert_quiet(&mut client, &server, &sentinel);

    // Burst 2: THE LOOP's own cadence — CLI add, API approve (the
    // in-process twin), CLI resolve: three mutations, three events (the
    // synthetic `approved` suppresses against the in-process twin; the
    // resolve must survive the approve in the same window).
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "add"],
        Some(r#"{"question":"whole loop?","suggestions":[{"text":"yes"},{"text":"no"}]}"#),
    );
    api(
        &server,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/questions/q-000004/approve"),
        json!({"suggestion": 1}),
    );
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "resolve", "q-000004"],
        None,
    );
    assert_eq!(
        collect(&mut client, 3, "add+approve+resolve"),
        vec![
            ("approved".into(), true),
            ("created".into(), true),
            ("resolved".into(), false),
        ],
        "the whole loop in one window announces all three mutations once"
    );
    // The loop burst may not echo.
    assert_quiet(&mut client, &server, &sentinel);

    // Burst 3: answer + resolve of the BASELINED q-000001 — the
    // per-dimension diff must announce both kinds (the old ranked diff
    // kept only `resolved`).
    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "question",
            "answer",
            "q-000001",
            "--text",
            "answered at last",
        ],
        None,
    );
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "resolve", "q-000001"],
        None,
    );
    assert_eq!(
        collect(&mut client, 2, "answer+resolve"),
        vec![("answered".into(), false), ("resolved".into(), false)],
    );
    // Answer+resolve may not echo.
    assert_quiet(&mut client, &server, &sentinel);

    // Burst 4: approve + resolve of the BASELINED q-000002 — and the
    // `resolved` here must not be swallowed by burst 3's `resolved` ring
    // twin (the phase-1 floor predates the prior scan's own emissions —
    // the consecutive same-kind window).
    cli(
        &server,
        &[
            "task",
            &r("TCK-0001"),
            "question",
            "approve",
            "q-000002",
            "--suggestion",
            "1",
        ],
        None,
    );
    cli(
        &server,
        &["task", &r("TCK-0001"), "question", "resolve", "q-000002"],
        None,
    );
    assert_eq!(
        collect(&mut client, 2, "approve+resolve"),
        vec![("approved".into(), false), ("resolved".into(), false)],
        "approve+resolve in one window, and after a prior resolve — none consumed"
    );
    // Approve+resolve may not echo.
    assert_quiet(&mut client, &server, &sentinel);
}

/// API parity holds for the new fingerprints: an in-process theme rename
/// and an in-process link add stay SINGLE events (one per endpoint for
/// the link) — the watcher's synthetic is deduped against the ring twin.
#[test]
fn api_theme_and_link_writes_stay_single_events_with_fingerprints() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({"title": "Parity one"}),
    );
    api(
        &server,
        "POST",
        "/api/projects/TCK/tasks",
        json!({"title": "Parity two"}),
    );

    let sentinel = server.sentinel();
    let mut client = SseClient::connect(server.port, &[]);
    let _ = client.next_frame(EXPECT); // hello
                                       // TCK-18yy: the old test drained "the two task-created events the
                                       // connect straddles" with two blind 2 s waits; the barrier drains
                                       // whatever the setup still announces, deterministically.
    let _ = settle(&mut client, &server, &sentinel);

    api(
        &server,
        "PATCH",
        "/api/projects/TCK/themes/core",
        json!({"name": "Renamed live"}),
    );
    let frame = client
        .next_named("theme", EXPECT)
        .expect("in-process theme event");
    assert_eq!(frame.data_json()["id"], "core");
    // No synthetic duplicate after the in-process twin.
    assert_quiet(&mut client, &server, &sentinel);

    api(
        &server,
        "POST",
        &r("/api/projects/TCK/tasks/TCK-0001/links"),
        json!({"kind": "related", "other": &r("TCK-0002")}),
    );
    let mut linked = Vec::new();
    while linked.len() < 2 {
        let frame = client
            .next_named("link", EXPECT)
            .expect("in-process link events");
        linked.push(frame.data_json()["ticket"].as_str().unwrap().to_string());
    }
    // No synthetic duplicates after the in-process link twins.
    assert_quiet(&mut client, &server, &sentinel);
}
