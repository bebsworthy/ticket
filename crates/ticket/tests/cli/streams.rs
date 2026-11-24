//! TCK-0138 end-to-end: the work streams through the real binary.
//!
//! - `stream set` validation: every refusal (exit 1, nothing changed) and
//!   every warning (exit 0, saved);
//! - the computed state over status changes; claims survive `stream set` by
//!   name; `after` never creates a `blocks` link;
//! - `next --stream`: waiting, done, blocked and assigned-elsewhere are
//!   exit 0 with `data.id: null`; it never skips ahead; a lost `--claim`
//!   exits 1;
//! - the strict stream claim: 8 racing processes, exactly one winner;
//!   same-actor re-claim loses; release is a compare-and-set;
//! - a soft-deleted ticket in a stream counts as closed and `stream set` drops
//!   it with a note; a purge removes the item (FK cascade);
//! - `stream` output round-trips through `stream set`;
//! - the v16 → v17 migration keeps existing data.
//!
//! Hermetic (TCK-46ek): every spawn runs through a `common::World` — an
//! empty env plus the world's HOME, registry and model dir and
//! `GIT_CONFIG_NOSYSTEM=1`/the world's `GIT_CONFIG_GLOBAL`; no
//! `TICKET_ACTOR` leaks in; every CWD is inside the world.

use crate::common;

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use serde_json::Value;

struct World {
    base: common::World,
    root: PathBuf,
}

impl World {
    fn new() -> World {
        let base = common::World::new();
        let root = base.dir("proj");
        let world = World { base, root };
        world.run(None, &["init", "TST"], None, 0);
        world
    }

    fn cmd(&self, actor: Option<&str>) -> Command {
        let mut cmd = self.base.ticket();
        cmd.current_dir(&self.root);
        if let Some(actor) = actor {
            cmd.env("TICKET_ACTOR", actor);
        }
        cmd
    }

    fn run(&self, actor: Option<&str>, args: &[&str], stdin: Option<&str>, code: i32) -> Output {
        let mut cmd = self.cmd(actor);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().expect("spawn ticket");
        {
            use std::io::Write;
            let mut pipe = child.stdin.take().unwrap();
            if let Some(stdin) = stdin {
                pipe.write_all(stdin.as_bytes()).unwrap();
            }
        }
        let out = child.wait_with_output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(code),
            "ticket {args:?}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    fn json(&self, actor: Option<&str>, args: &[&str], stdin: Option<&str>, code: i32) -> Value {
        let mut full = vec!["--json"];
        full.extend_from_slice(args);
        let out = self.run(actor, &full, stdin, code);
        serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|err| panic!("json ({err}): {}", String::from_utf8_lossy(&out.stdout)))
    }

    fn stdout(&self, actor: Option<&str>, args: &[&str], stdin: Option<&str>, code: i32) -> String {
        String::from_utf8(self.run(actor, args, stdin, code).stdout).unwrap()
    }

    fn new_ticket(&self, title: &str) -> String {
        self.json(None, &["task", "new", title, "--status", "todo"], None, 0)["data"]["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn tickets(&self, n: usize) -> Vec<String> {
        (1..=n)
            .map(|i| self.new_ticket(&format!("Ticket {i}")))
            .collect()
    }

    fn streams(&self) -> Value {
        self.json(None, &["stream"], None, 0)["data"].clone()
    }

    fn stream(&self, name: &str) -> Value {
        self.streams()["streams"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .unwrap_or_else(|| panic!("no stream {name}"))
            .clone()
    }

    fn mv(&self, id: &str, status: &str) {
        self.run(None, &["task", id, "move", status], None, 0);
    }
}

fn error_code(value: &Value) -> &str {
    value["error"]["code"].as_str().unwrap_or_default()
}

/// The spec's example: A (1,2,3); B (4,5,6) and C (7,8) after A; D after B, C.
fn abcd(t: &[String]) -> String {
    format!(
        "## A\n- {} first\n- {}\n- {}\n\n## B after A\n- {}\n- {}\n- {}\n\n## C after A\n- {}\n- {}\n\n## D after B, C\n- {}\n",
        t[0], t[1], t[2], t[3], t[4], t[5], t[6], t[7], t[8]
    )
}

#[test]
fn stream_set_stores_streams_and_reports_states() {
    let world = World::new();
    let t = world.tickets(9);
    let out = world.json(None, &["stream", "set"], Some(&abcd(&t)), 0);
    let data = &out["data"];
    let names: Vec<&str> = data["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["A", "B", "C", "D"]);
    assert_eq!(data["waves"], serde_json::json!([["A"], ["B", "C"], ["D"]]));
    let a = &data["streams"][0];
    assert_eq!(a["state"], "ready");
    assert_eq!(a["current"], t[0].as_str());
    assert_eq!(a["progress"], serde_json::json!({"done": 0, "total": 3}));
    assert_eq!(data["streams"][1]["state"], "waiting");
    assert_eq!(data["streams"][1]["waiting_on"], serde_json::json!(["A"]));
    assert_eq!(data["streams"][3]["after"], serde_json::json!(["B", "C"]));
    assert_eq!(
        data["streams"][3]["waiting_on"],
        serde_json::json!(["A", "B", "C"])
    );
    // `after` is scheduling only: no `blocks` link anywhere.
    for id in &t {
        let links = world.json(None, &["task", id, "links"], None, 0);
        assert_eq!(
            links["data"]["blocks"],
            serde_json::json!([]),
            "{id}: {links}"
        );
        assert_eq!(
            links["data"]["blocked_by"],
            serde_json::json!([]),
            "{id}: {links}"
        );
    }
    // The markdown: the input format plus state lines.
    let md = world.stdout(None, &["stream"], None, 0);
    assert!(
        md.starts_with("# Streams · 4: 0 done · 0 active · 1 ready · 3 waiting\n"),
        "{md}"
    );
    assert!(
        md.contains("\n## D after B, C\nstate: waiting on A, B, C · 0/1"),
        "{md}"
    );
    assert!(
        md.contains(&format!(
            "- {} · todo · current · no spec · Ticket 1\n",
            t[0]
        )),
        "{md}"
    );
}

#[test]
fn states_follow_ticket_status_changes() {
    let world = World::new();
    let t = world.tickets(9);
    world.run(None, &["stream", "set"], Some(&abcd(&t)), 0);
    world.mv(&t[0], "doing");
    assert_eq!(world.stream("A")["state"], "active");
    world.mv(&t[0], "done");
    assert_eq!(world.stream("A")["state"], "ready");
    assert_eq!(world.stream("A")["current"], t[1].as_str());
    world.mv(&t[1], "canceled");
    world.mv(&t[2], "done");
    let a = world.stream("A");
    assert_eq!(a["state"], "done");
    assert_eq!(a["current"], Value::Null);
    assert_eq!(a["progress"]["done"], 3);
    assert_eq!(world.stream("B")["state"], "ready");
    assert_eq!(world.stream("C")["state"], "ready");
    assert_eq!(world.stream("D")["state"], "waiting");
    assert_eq!(
        world.stream("D")["waiting_on"],
        serde_json::json!(["B", "C"])
    );
    // `stream ready` lists B and C.
    let ready = world.json(None, &["stream", "ready"], None, 0);
    let names: Vec<&str> = ready["data"]["ready"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["B", "C"]);
    // A claim makes a stream active (and leaves `stream ready`).
    world.run(Some("agent-c"), &["stream", "claim", "C"], None, 0);
    assert_eq!(world.stream("C")["state"], "active");
    assert_eq!(world.stream("C")["claimed_by"], "agent-c");
    let ready = world.stdout(None, &["stream", "ready"], None, 0);
    assert!(
        ready.starts_with("# Ready streams · 1\n- B · 0/3 · current "),
        "{ready}"
    );
    // Reopening a ticket of a done stream reopens the stream.
    world.mv(&t[2], "todo");
    assert_eq!(world.stream("A")["state"], "ready");
    assert_eq!(world.stream("B")["state"], "waiting");
    // Backlog is open like any other status.
    world.mv(&t[2], "backlog");
    assert_eq!(world.stream("A")["current"], t[2].as_str());
}

#[test]
fn every_validation_error_refuses_the_whole_input() {
    let world = World::new();
    let t = world.tickets(3);
    let good = format!("## A\n- {}\n", t[0]);
    world.run(None, &["stream", "set"], Some(&good), 0);
    world.run(None, &["task", &t[2], "delete"], None, 0);
    let idea = world.new_ticket("An idea");
    world.mv(&idea, "idea");
    let before = world.streams();
    let cases: Vec<(String, &str)> = vec![
        ("## A\n- TST-zzzz\n".to_string(), "unknown ticket TST-zzzz"),
        (format!("## A\n- {}\n", t[2]), "is deleted"),
        (format!("## A\n- {idea}\n"), "is an idea"),
        (
            format!("## A\n- {}\n## B\n- {}\n", t[0], t[0]),
            "already in stream A",
        ),
        (format!("## A\n- {}\n- {}\n", t[0], t[0]), "listed twice"),
        (
            format!("## A after Q\n- {}\n", t[0]),
            "unknown stream \"Q\"",
        ),
        (
            format!("## A after B\n- {}\n## B after A\n- {}\n", t[0], t[1]),
            "cycle: ",
        ),
        (
            format!("## A\n- {}\n## A\n- {}\n", t[0], t[1]),
            "duplicate stream name",
        ),
        ("just text\n".to_string(), "names no stream"),
        (String::new(), "names no stream"),
        (
            "## A\n- garbage\n".to_string(),
            "line 2: expected a ticket ID",
        ),
        ("## A b c\n".to_string(), "line 1"),
    ];
    for (input, needle) in cases {
        let err = world.json(None, &["stream", "set"], Some(&input), 1);
        assert_eq!(error_code(&err), "invalid", "{input:?}: {err}");
        let message = err["error"]["message"].as_str().unwrap();
        assert!(message.contains(needle), "{input:?}: {message}");
        assert_eq!(
            world.streams(),
            before,
            "streams changed by a refused set: {input:?}"
        );
    }
    // Several problems are reported together.
    let err = world.json(
        None,
        &["stream", "set"],
        Some("## A after Q\n- TST-zzzz\n## A\n"),
        1,
    );
    assert_eq!(
        err["error"]["details"]["errors"].as_array().unwrap().len(),
        3,
        "{err}"
    );
}

#[test]
fn warnings_save_the_streams_and_keep_the_exit_code() {
    let world = World::new();
    let t = world.tickets(6);
    world.mv(&t[0], "done");
    // t[1] (stream A) is blocked by t[3] (stream B, later) and t[4]
    // (stream C, parallel to A? no — C is unrelated to A: parallel), and
    // t[2] by t[5] later in its own stream.
    world.run(
        None,
        &["task", &t[1], "link", "add", "blocked-by", &t[3]],
        None,
        0,
    );
    world.run(
        None,
        &["task", &t[1], "link", "add", "blocked-by", &t[4]],
        None,
        0,
    );
    world.run(
        None,
        &["task", &t[2], "link", "add", "blocked-by", &t[5]],
        None,
        0,
    );
    let left_out = world.new_ticket("Left out");
    let input = format!(
        "## A\n- {}\n- {}\n- {}\n- {}\n## B after A\n- {}\n## C\n- {}\n",
        t[0], t[1], t[2], t[5], t[3], t[4]
    );
    let out = world.run(None, &["stream", "set"], Some(&input), 0);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&format!(
            "warning: {} is done — kept in stream A; it counts as done",
            t[0]
        )),
        "{stderr}"
    );
    assert!(
        stderr.contains(&format!(
            "is blocked by {}, in stream B, which comes later",
            t[3]
        )),
        "{stderr}"
    );
    assert!(
        stderr.contains(&format!(
            "is blocked by {}, in stream C, which runs in parallel",
            t[4]
        )),
        "{stderr}"
    );
    assert!(
        stderr.contains(&format!("is blocked by {}, later in stream A", t[5])),
        "{stderr}"
    );
    assert!(
        stderr.contains(&format!(
            "warning: 1 todo ticket is in no stream: {left_out}"
        )),
        "{stderr}"
    );
    // JSON: the warnings ride data.warnings; exit 0.
    let json = world.json(None, &["stream", "set"], Some(&input), 0);
    assert_eq!(
        json["data"]["warnings"].as_array().unwrap().len(),
        5,
        "{json}"
    );
    assert_eq!(json["data"]["no_stream"][0]["id"], left_out.as_str());
    // A blocked-by from an EARLIER stream is no contradiction.
    let ok = format!("## B\n- {}\n## A after B\n- {}\n", t[3], t[1]);
    let out = world.run(None, &["stream", "set"], Some(&ok), 0);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains(&format!("blocked by {}", t[3])),
        "{stderr}"
    );
}

#[test]
fn stream_output_round_trips_through_stream_set() {
    let world = World::new();
    let t = world.tickets(9);
    world.run(None, &["stream", "set"], Some(&abcd(&t)), 0);
    world.mv(&t[0], "done");
    world.run(Some("agent-x"), &["task", &t[1], "claim"], None, 0);
    world.run(Some("agent-a"), &["stream", "claim", "A"], None, 0);
    world.run(
        None,
        &["task", &t[4], "link", "add", "blocked-by", &t[8]],
        None,
        0,
    );
    let first = world.stdout(None, &["stream"], None, 0);
    let first_json = world.streams();
    world.run(None, &["stream", "set"], Some(&first), 0);
    let second = world.stdout(None, &["stream"], None, 0);
    assert_eq!(first, second);
    let mut second_json = world.streams();
    // The claim stamp survives byte-for-byte too.
    assert_eq!(first_json, std::mem::take(&mut second_json));
}

#[test]
fn claims_survive_stream_set_by_name() {
    let world = World::new();
    let t = world.tickets(3);
    world.run(
        None,
        &["stream", "set"],
        Some(&format!("## A\n- {}\n## B\n- {}\n", t[0], t[1])),
        0,
    );
    world.run(Some("agent-a"), &["stream", "claim", "A"], None, 0);
    world.run(Some("agent-b"), &["stream", "claim", "B"], None, 0);
    let stamp = world.stream("A")["claimed_at"].clone();
    // A survives (with other tickets), B goes, C is new.
    let out = world.run(
        None,
        &["stream", "set"],
        Some(&format!("## C\n- {}\n## A after C\n- {}\n", t[1], t[2])),
        0,
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("note: dropped the claim of agent-b on stream B: the stream is gone"),
        "{stderr}"
    );
    let a = world.stream("A");
    assert_eq!(a["claimed_by"], "agent-a");
    assert_eq!(a["claimed_at"], stamp);
    assert_eq!(world.stream("C")["claimed_by"], Value::Null);
    // `stream clear` drops everything.
    let cleared = world.stdout(None, &["stream", "clear"], None, 0);
    assert_eq!(cleared, "stream clear · 2 streams removed\n");
    assert_eq!(world.streams()["streams"], serde_json::json!([]));
    assert_eq!(
        world.stdout(None, &["stream", "clear"], None, 0),
        "stream clear · there were no streams\n"
    );
    let md = world.stdout(None, &["stream"], None, 0);
    assert!(
        md.starts_with("# Streams · none — write them with `ticket stream set`"),
        "{md}"
    );
}

#[test]
fn stream_claim_is_strict_and_release_compares_and_sets() {
    let world = World::new();
    let t = world.tickets(1);
    world.run(
        None,
        &["stream", "set"],
        Some(&format!("## A\n- {}\n", t[0])),
        0,
    );
    // No actor at all: exit 1.
    let err = world.json(None, &["stream", "claim", "A"], None, 1);
    assert!(err["error"]["message"]
        .as_str()
        .unwrap()
        .contains("no actor identity"));
    // Unknown stream: not_found.
    let err = world.json(Some("agent-a"), &["stream", "claim", "Z"], None, 1);
    assert_eq!(error_code(&err), "not-found", "{err}");
    world.run(Some("agent-a"), &["stream", "claim", "A"], None, 0);
    // The same actor cannot claim again (agents may share an actor).
    let err = world.json(Some("agent-a"), &["stream", "claim", "A"], None, 1);
    assert_eq!(error_code(&err), "conflict");
    assert_eq!(err["error"]["details"]["claimed_by"], "agent-a");
    let err = world.json(Some("agent-b"), &["stream", "claim", "A"], None, 1);
    assert_eq!(error_code(&err), "conflict");
    // Someone else's release is a conflict and changes nothing.
    let err = world.json(Some("agent-b"), &["stream", "release", "A"], None, 1);
    assert_eq!(error_code(&err), "conflict");
    assert_eq!(world.stream("A")["claimed_by"], "agent-a");
    let out = world.json(Some("agent-a"), &["stream", "release", "A"], None, 0);
    assert_eq!(out["data"]["released"], true);
    assert_eq!(world.stream("A")["claimed_by"], Value::Null);
    // Unclaimed: a no-op.
    let md = world.stdout(Some("agent-b"), &["stream", "release", "A"], None, 0);
    assert!(
        md.starts_with("stream release · A · not claimed (nothing to release)\n"),
        "{md}"
    );
    // Stream claims never touch the tickets.
    assert_eq!(
        world.json(None, &["task", &t[0]], None, 0)["data"]["ticket"]["assignee"],
        Value::Null
    );
}

#[test]
fn eight_processes_racing_one_stream_claim_have_exactly_one_winner() {
    let world = World::new();
    let t = world.tickets(1);
    world.run(
        None,
        &["stream", "set"],
        Some(&format!("## A\n- {}\n", t[0])),
        0,
    );
    let children: Vec<_> = (0..8)
        .map(|n| {
            let mut cmd = world.cmd(Some(&format!("agent-{n}")));
            cmd.args(["--json", "stream", "claim", "A"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            (n, cmd.spawn().expect("spawn"))
        })
        .collect();
    let mut winners = Vec::new();
    for (n, child) in children {
        let out = child.wait_with_output().unwrap();
        match out.status.code() {
            Some(0) => winners.push(format!("agent-{n}")),
            Some(1) => {
                let err: Value = serde_json::from_slice(&out.stdout).unwrap();
                assert_eq!(error_code(&err), "conflict", "{err}");
            }
            other => panic!(
                "unexpected exit {other:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            ),
        }
    }
    assert_eq!(winners.len(), 1, "exactly one winner: {winners:?}");
    assert_eq!(world.stream("A")["claimed_by"], winners[0].as_str());
}

#[test]
fn next_stream_answers_the_current_ticket_or_nothing() {
    let world = World::new();
    let t = world.tickets(9);
    world.run(None, &["stream", "set"], Some(&abcd(&t)), 0);
    // Waiting: names the streams it waits on.
    let out = world.json(None, &["next", "--stream", "B"], None, 0);
    assert_eq!(out["data"]["id"], Value::Null);
    assert_eq!(out["data"]["reason"], "waiting");
    assert_eq!(out["data"]["waiting_on"], serde_json::json!(["A"]));
    assert_eq!(
        world.stdout(None, &["next", "--stream", "D"], None, 0),
        "next: nothing — stream D waits on A, B, C\n"
    );
    // Ready: the first ticket.
    let out = world.json(None, &["next", "--stream", "A"], None, 0);
    assert_eq!(out["data"]["id"], t[0].as_str());
    assert_eq!(out["data"]["view"]["ticket"]["id"], t[0].as_str());
    // Blocked: nothing, and it never skips ahead to t[1].
    let blocker = world.new_ticket("Outside blocker");
    world.run(
        None,
        &["task", &t[0], "link", "add", "blocked-by", &blocker],
        None,
        0,
    );
    let out = world.json(None, &["next", "--stream", "A"], None, 0);
    assert_eq!(out["data"]["id"], Value::Null, "{out}");
    assert_eq!(out["data"]["reason"], "blocked");
    assert_eq!(out["data"]["blocked_by"], serde_json::json!([blocker]));
    assert_eq!(
        world.stdout(
            Some("agent-z"),
            &["next", "--stream", "A", "--claim"],
            None,
            0
        ),
        format!(
            "next: nothing — {} (current in stream A) is blocked by {blocker}\n",
            t[0]
        ),
    );
    // --claim needs an actor.
    world.run(None, &["next", "--stream", "A", "--claim"], None, 1);
    world.mv(&blocker, "done");
    // Assigned to someone else: nothing (never skips ahead).
    world.run(Some("agent-x"), &["task", &t[0], "claim"], None, 0);
    let out = world.json(Some("agent-y"), &["next", "--stream", "A"], None, 0);
    assert_eq!(out["data"]["id"], Value::Null);
    assert_eq!(out["data"]["reason"], "assigned");
    assert_eq!(out["data"]["assignee"], "agent-x");
    let out = world.json(
        Some("agent-y"),
        &["next", "--stream", "A", "--claim"],
        None,
        0,
    );
    assert_eq!(out["data"]["id"], Value::Null);
    // ... but its holder gets it back.
    let out = world.json(Some("agent-x"), &["next", "--stream", "A"], None, 0);
    assert_eq!(out["data"]["id"], t[0].as_str());
    // A lost claim exits 1: the holder's own strict re-claim.
    let err = world.json(
        Some("agent-x"),
        &["next", "--stream", "A", "--claim"],
        None,
        1,
    );
    assert_eq!(error_code(&err), "conflict", "{err}");
    assert_eq!(
        world.json(None, &["task", &t[1]], None, 0)["data"]["ticket"]["assignee"],
        Value::Null
    );
    // Done: once every ticket is closed.
    for id in &t[0..3] {
        world.mv(id, "done");
    }
    let out = world.json(None, &["next", "--stream", "A"], None, 0);
    assert_eq!(out["data"]["id"], Value::Null);
    assert_eq!(out["data"]["reason"], "done");
    assert_eq!(
        world.stdout(None, &["next", "--stream", "A"], None, 0),
        "next: nothing — stream A done\n"
    );
    // Unknown stream: exit 1, not found.
    let err = world.json(None, &["next", "--stream", "Q"], None, 1);
    assert_eq!(error_code(&err), "not-found");
    // --stream and --status do not mix (clap usage error, exit 1).
    world.run(
        None,
        &["next", "--stream", "A", "--status", "doing"],
        None,
        1,
    );
}

/// TCK-sc5p: `next --stream` follows the shared readiness rule — an open
/// blocking question and a blocker inherited from the parent stop the
/// current ticket, and `stream` says so.
#[test]
fn next_stream_stops_at_a_blocking_question_and_an_inherited_blocker() {
    let world = World::new();
    let t = world.tickets(2);
    world.run(
        None,
        &["stream", "set"],
        Some(&format!("## A\n- {}\n- {}\n", t[0], t[1])),
        0,
    );
    let ask = |text: &str| -> String {
        let out = world.json(None, &["task", &t[0], "question", "add"], Some(text), 0);
        out["data"]["rows"][0]["id"].as_str().unwrap().to_string()
    };
    ask("# Plain?\nWhy.\n## A\nx\n");
    let out = world.json(None, &["next", "--stream", "A"], None, 0);
    assert_eq!(out["data"]["id"], t[0].as_str(), "{out}");
    let qid = ask("---\nblocking: true\n---\n# Which?\nWhy.\n## A\nx\n");
    let out = world.json(None, &["next", "--stream", "A"], None, 0);
    assert_eq!(out["data"]["id"], Value::Null, "{out}");
    assert_eq!(out["data"]["reason"], "question");
    assert_eq!(out["data"]["questions"], serde_json::json!([qid]));
    assert_eq!(
        world.stdout(Some("ada"), &["next", "--stream", "A", "--claim"], None, 0),
        format!(
            "next: nothing — {} (current in stream A) is waiting on blocking question {qid}\n",
            t[0]
        )
    );
    let stream = world.stream("A");
    assert_eq!(
        stream["tickets"][0]["blocking_questions"],
        serde_json::json!([qid])
    );
    world.run(
        None,
        &[
            "task",
            &t[0],
            "question",
            "approve",
            &qid,
            "--suggestion",
            "1",
        ],
        None,
        0,
    );
    // Decided: the stream goes on, until the parent's blocker.
    let out = world.json(None, &["next", "--stream", "A"], None, 0);
    assert_eq!(out["data"]["id"], t[0].as_str(), "{out}");
    let (feature, blocker) = (world.new_ticket("Feature"), world.new_ticket("Blocker"));
    world.run(
        None,
        &["task", &t[0], "link", "add", "parent", &feature],
        None,
        0,
    );
    world.run(
        None,
        &["task", &feature, "link", "add", "blocked-by", &blocker],
        None,
        0,
    );
    let out = world.json(None, &["next", "--stream", "A"], None, 0);
    assert_eq!(out["data"]["reason"], "blocked", "{out}");
    assert_eq!(out["data"]["blocked_by"], serde_json::json!([blocker]));
    let shown = world.stdout(None, &["stream"], None, 0);
    assert!(
        shown.contains(&format!(
            "- {} · todo · current · blocked by {blocker} (via {feature}) · no spec · Ticket 1",
            t[0]
        )),
        "{shown}"
    );
    // `ready` and `next` agree: t[0] is out, t[1] leads.
    let out = world.json(None, &["ready"], None, 0);
    assert_eq!(out["data"]["ready"][0]["id"], t[1].as_str(), "{out}");
    assert_eq!(
        out["data"]["deferred"][0]["reasons"][0]["via"],
        feature.as_str()
    );
    let out = world.json(None, &["next"], None, 0);
    assert_eq!(out["data"]["id"], t[1].as_str(), "{out}");
}

#[test]
fn next_stream_claim_loop_walks_the_stream_in_order() {
    let world = World::new();
    let t = world.tickets(9);
    world.run(None, &["stream", "set"], Some(&abcd(&t)), 0);
    world.run(Some("impl-a"), &["stream", "claim", "A"], None, 0);
    for expected in &t[0..3] {
        let out = world.json(
            Some("impl-a"),
            &["next", "--stream", "A", "--claim"],
            None,
            0,
        );
        assert_eq!(out["data"]["id"], expected.as_str(), "{out}");
        assert_eq!(out["data"]["claimed"], true);
        let ticket = world.json(None, &["task", expected], None, 0);
        assert_eq!(ticket["data"]["ticket"]["status"], "doing");
        assert_eq!(ticket["data"]["ticket"]["assignee"], "impl-a");
        world.mv(expected, "done");
    }
    let out = world.json(
        Some("impl-a"),
        &["next", "--stream", "A", "--claim"],
        None,
        0,
    );
    assert_eq!(out["data"]["reason"], "done");
    // B is now ready; --brief prints the briefing.
    let brief = world.stdout(
        Some("impl-b"),
        &["next", "--stream", "B", "--brief"],
        None,
        0,
    );
    assert!(brief.contains(&t[3]), "{brief}");
}

#[test]
fn soft_deleted_counts_as_closed_and_purge_removes_the_item() {
    let world = World::new();
    let t = world.tickets(3);
    world.run(
        None,
        &["stream", "set"],
        Some(&format!("## A\n- {}\n- {}\n- {}\n", t[0], t[1], t[2])),
        0,
    );
    world.run(None, &["task", &t[0], "delete"], None, 0);
    let a = world.stream("A");
    assert_eq!(a["progress"]["done"], 1);
    assert_eq!(a["current"], t[1].as_str());
    assert_eq!(a["tickets"][0]["deleted"], true);
    assert_eq!(a["tickets"][0]["closed"], true);
    let md = world.stdout(None, &["stream"], None, 0);
    assert!(
        md.contains(&format!("- ~~{}~~ · deleted · Ticket 1\n", t[0])),
        "{md}"
    );
    // Round trip: `stream set` drops it with a note.
    let out = world.run(None, &["stream", "set"], Some(&md), 0);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&format!(
            "note: dropped {} from stream A: the ticket is deleted",
            t[0]
        )),
        "{stderr}"
    );
    assert_eq!(world.stream("A")["tickets"].as_array().unwrap().len(), 2);
    // Purge: the item goes with the ticket (FK cascade).
    world.run(
        None,
        &["task", &t[2], "delete", "--purge", "--yes-purge"],
        None,
        0,
    );
    let a = world.stream("A");
    let ids: Vec<&str> = a["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [t[1].as_str()]);
}

/// TCK-rxzg: what the web UI's shared filters match on rides every row,
/// nullable, in the JSON only.
#[test]
fn rows_carry_theme_release_parent_and_was() {
    let world = World::new();
    let t = world.tickets(4);
    world.run(None, &["theme", "add", "Filter bar"], None, 0);
    for id in [&t[0], &t[2]] {
        world.run(
            None,
            &["task", id, "update"],
            Some(r#"{"theme":"filter-bar","release":3}"#),
            0,
        );
        world.run(None, &["task", id, "link", "add", "parent", &t[3]], None, 0);
    }
    let conn = rusqlite::Connection::open(world.root.join(".ticket/ticket.db")).unwrap();
    for (old, id) in [("TST-0091", &t[0]), ("TST-0093", &t[2])] {
        conn.execute(
            "INSERT INTO ticket_aliases(old_id, new_id, migrated_at) \
             VALUES (?1, ?2, '2026-01-01T00:00:00Z')",
            (old, id),
        )
        .unwrap();
    }
    drop(conn);
    let markdown = world.stdout(
        None,
        &["stream", "set"],
        Some(&format!("## A\n- {}\n- {}\n", t[0], t[1])),
        0,
    );
    assert!(!markdown.contains("filter-bar"), "{markdown}");
    let facets =
        |row: &Value| serde_json::json!([row["theme"], row["release"], row["parent"], row["was"]]);
    let streams = world.streams();
    let rows = &streams["streams"][0]["tickets"];
    assert_eq!(
        facets(&rows[0]),
        serde_json::json!(["filter-bar", 3, t[3], "TST-0091"])
    );
    assert_eq!(
        facets(&rows[1]),
        serde_json::json!([null, null, null, null])
    );
    assert!(rows[1].as_object().unwrap().contains_key("parent"));
    let left: Vec<&Value> = streams["no_stream"].as_array().unwrap().iter().collect();
    assert_eq!(left[0]["id"], t[2].as_str());
    assert_eq!(
        facets(left[0]),
        serde_json::json!(["filter-bar", 3, t[3], "TST-0093"])
    );
    assert_eq!(facets(left[1]), serde_json::json!([null, null, null, null]));
    // A soft-deleted ticket in a stream keeps them.
    world.run(None, &["task", &t[0], "delete"], None, 0);
    let gone = &world.streams()["streams"][0]["tickets"][0];
    assert_eq!(gone["deleted"], true);
    assert_eq!(gone["theme"], "filter-bar");
}

/// TCK-01fd: `plan` is the agent's own word now — no alias is left, and the
/// old spelling writes nothing.
#[test]
fn the_old_plan_command_is_a_usage_error() {
    let world = World::new();
    let t = world.tickets(2);
    let text = format!("## A\n- {}\n", t[0]);
    world.run(None, &["stream", "set"], Some(&text), 0);
    let before = world.streams();
    let other = format!("## B\n- {}\n", t[1]);
    for (args, stdin) in [
        (&["plan"][..], None),
        (&["plan", "set"], Some(other.as_str())),
        (&["plan", "ready"], None),
        (&["plan", "claim", "A"], None),
        (&["plan", "release", "A"], None),
        (&["plan", "clear"], None),
    ] {
        let err = world.json(None, args, stdin, 1);
        assert_eq!(error_code(&err), "usage", "{args:?}: {err}");
        assert_eq!(world.streams(), before, "{args:?}");
    }
}

#[test]
fn the_v16_to_v17_migration_keeps_existing_data() {
    let world = World::new();
    let t = world.tickets(2);
    world.run(None, &["task", &t[0], "move", "doing"], None, 0);
    // A genuine v16 database holding those rows (TCK-zx2w).
    common::rebuild_at_version(&world.root, 16);
    // The next command migrates; existing tickets are intact.
    let shown = world.json(None, &["task", &t[0]], None, 0);
    assert_eq!(shown["data"]["ticket"]["status"], "doing");
    let conn = rusqlite::Connection::open(world.root.join(".ticket/ticket.db")).unwrap();
    let version: u32 = conn
        .query_row("PRAGMA user_version", (), |row| row.get(0))
        .unwrap();
    assert_eq!(version, ticket::consts::STORAGE_SCHEMA_VERSION);
    drop(conn);
    world.run(
        None,
        &["stream", "set"],
        Some(&format!("## A\n- {}\n- {}\n", t[0], t[1])),
        0,
    );
    assert_eq!(world.stream("A")["state"], "active");
}

#[test]
fn racing_next_stream_claims_take_the_current_ticket_once() {
    let world = World::new();
    let t = world.tickets(2);
    world.run(
        None,
        &["stream", "set"],
        Some(&format!("## A\n- {}\n- {}\n", t[0], t[1])),
        0,
    );
    let children: Vec<_> = (0..8)
        .map(|n| {
            let mut cmd = world.cmd(Some(&format!("agent-{n}")));
            cmd.args(["--json", "next", "--stream", "A", "--claim"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            cmd.spawn().expect("spawn")
        })
        .collect();
    let mut claimed = Vec::new();
    for child in children {
        let out = child.wait_with_output().unwrap();
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        match out.status.code() {
            // A claim, or (started after the winner) the `assigned` nothing.
            Some(0) => {
                if let Some(id) = value["data"]["id"].as_str() {
                    claimed.push(id.to_string());
                } else {
                    assert_eq!(value["data"]["reason"], "assigned", "{value}");
                }
            }
            // A lost claim: exit 1, never a later ticket.
            Some(1) => assert_eq!(error_code(&value), "conflict", "{value}"),
            other => panic!("unexpected exit {other:?}: {value}"),
        }
    }
    assert_eq!(claimed, [t[0].clone()], "only the current ticket, once");
    assert_eq!(
        world.json(None, &["task", &t[1]], None, 0)["data"]["ticket"]["assignee"],
        Value::Null,
        "never skips ahead"
    );
}
