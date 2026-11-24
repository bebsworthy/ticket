//! TCK-0137 end-to-end: actor identity, the stale-write check, the
//! assignee and the atomic claim — through the real binary.
//!
//! - agents (TCK-rcvp): a harness marker or `TICKET_AGENT` composes
//!   `agent:<agent> for <principal>`; `TICKET_ACTOR` wins verbatim;
//! - actor resolution order: `TICKET_ACTOR` > git `user.name` (repo-local
//!   config in a temp repo) > none; an invalid `TICKET_ACTOR` is exit 1;
//! - claim / unclaim compare-and-set cases (unassigned, held by another,
//!   held by the same actor, closed; unclaim own / other / unassigned);
//! - a real race: 8 processes claim one ticket, exactly one wins; 8
//!   processes `next --claim` over three tickets, each ticket claimed once;
//! - `next` skips assigned tickets; `next --claim` with nothing ready is
//!   exit 0 with `data.id: null`;
//! - `expect_revision` on `update`: stale → exit 1 `conflict`;
//! - the mirror: `assignee:` written (omitted when null), actor-suffixed
//!   `history.log` tokens, a hand edit imports, adoption keeps both;
//! - comment / question events carry `by`;
//! - leases (TCK-6whs): `claim --ttl`, `claim_ttl`, heartbeat, reclaim (its
//!   race too), and how `next` / `ready` show an expired one.
//!
//! Hermetic (TCK-46ek): every spawn (ticket and git) runs through a
//! `common::World` — an empty env plus the world's HOME, registry and
//! model dir, `GIT_CONFIG_NOSYSTEM=1` and the world's `GIT_CONFIG_GLOBAL`;
//! every CWD is inside the world. The only identity a child sees is the
//! one a test sets (`TICKET_ACTOR` or a repo-local `user.name`).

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

    fn new_ticket(&self, actor: Option<&str>, title: &str) -> String {
        self.json(actor, &["task", "new", title, "--status", "todo"], None, 0)["data"]["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn show(&self, id: &str) -> Value {
        self.json(None, &["task", id], None, 0)["data"]["ticket"].clone()
    }

    fn dir(&self, id: &str) -> PathBuf {
        let task_dir = self.root.join("docs/tasks");
        let name = std::fs::read_dir(&task_dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .find(|name| name.starts_with(&format!("{id}-")))
            .unwrap_or_else(|| panic!("no directory for {id}"));
        task_dir.join(name)
    }

    fn git(&self, args: &[&str]) {
        let out = self
            .base
            .command("git")
            .current_dir(&self.root)
            .args(args)
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

fn last_actor(ticket: &Value) -> Value {
    ticket["status_history"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .get("actor")
        .cloned()
        .unwrap_or(Value::Null)
}

fn error_code(value: &Value) -> &str {
    value["error"]["code"].as_str().unwrap_or_default()
}

// --- actor resolution -----------------------------------------------------------------

#[test]
fn ticket_actor_wins_then_git_user_name_then_none() {
    let world = World::new();
    // No git repository, no global config: nobody.
    let anon = world.new_ticket(None, "Anonymous");
    assert_eq!(last_actor(&world.show(&anon)), Value::Null);
    // TICKET_ACTOR (trimmed).
    let named = world.new_ticket(Some("  alice  "), "Named");
    assert_eq!(last_actor(&world.show(&named)), "alice");
    if common::require_git() {
        world.git(&["init", "-q"]);
        world.git(&["config", "user.name", "Repo User"]);
        let gitted = world.new_ticket(None, "From git");
        assert_eq!(last_actor(&world.show(&gitted)), "Repo User");
        // TICKET_ACTOR still wins over git.
        let both = world.new_ticket(Some("bob"), "Both");
        assert_eq!(last_actor(&world.show(&both)), "bob");
    }
    // The mirror carries the creator in history.log (percent-encoded).
    let log = std::fs::read_to_string(world.dir(&named).join("history.log")).unwrap();
    assert!(log.ends_with("@alice\n"), "{log}");
    // An actor-less entry keeps the pre-TCK-0137 token shape.
    let log = std::fs::read_to_string(world.dir(&anon).join("history.log")).unwrap();
    assert_eq!(log.matches('@').count(), 1, "{log}");
}

#[test]
fn an_invalid_ticket_actor_fails_the_mutation_and_spaces_are_encoded() {
    let world = World::new();
    let long = "x".repeat(101);
    let err = world.json(Some(&long), &["task", "new", "Nope"], None, 1);
    assert_eq!(error_code(&err), "invalid", "{err}");
    let err = world.json(Some("a\u{7}b"), &["task", "new", "Nope"], None, 1);
    assert_eq!(error_code(&err), "invalid", "{err}");
    // Reads never resolve an actor.
    world.run(Some(&long), &["list"], None, 0);
    let id = world.new_ticket(Some("Ada Lovelace @ home"), "Spaced");
    assert_eq!(last_actor(&world.show(&id)), "Ada Lovelace @ home");
    let log = std::fs::read_to_string(world.dir(&id).join("history.log")).unwrap();
    assert!(
        log.trim_end().ends_with("@Ada%20Lovelace%20%40%20home"),
        "{log}"
    );
}

/// The actor `TST` records for a new ticket under `env`.
fn actor_under(world: &World, env: &[(&str, &str)]) -> Value {
    let mut cmd = world.cmd(None);
    cmd.envs(env.iter().copied())
        .args(["--json", "task", "new", "By"]);
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{env:?}: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    last_actor(&world.show(json["data"]["id"].as_str().unwrap()))
}

#[test]
fn an_agent_is_recorded_for_its_principal() {
    let world = World::new();
    // No git identity: the agent alone.
    assert_eq!(actor_under(&world, &[("CLAUDECODE", "1")]), "agent:claude");
    assert_eq!(
        actor_under(&world, &[("CLAUDECODE", "0")]),
        Value::Null,
        "only the documented value counts"
    );
    if !common::require_git() {
        return;
    }
    world.git(&["init", "-q"]);
    world.git(&["config", "user.name", "Ada"]);
    let claude = ("CLAUDECODE", "1");
    for (env, want) in [
        (&[claude][..], "agent:claude for Ada"),
        (&[("TICKET_AGENT", "codex")][..], "agent:codex for Ada"),
        // The explicit name wins over the marker; trimmed.
        (
            &[claude, ("TICKET_AGENT", " auth ")][..],
            "agent:auth for Ada",
        ),
        // Set but empty: no agent, no detection.
        (&[claude, ("TICKET_AGENT", "")][..], "Ada"),
        (&[claude, ("TICKET_AGENT", " ")][..], "Ada"),
        // TICKET_ACTOR wins verbatim, and is never composed; an unread
        // TICKET_AGENT is not validated.
        (&[claude, ("TICKET_ACTOR", "x")][..], "x"),
        (
            &[
                claude,
                ("TICKET_AGENT", "Not A Name"),
                ("TICKET_ACTOR", "agent:me"),
            ][..],
            "agent:me",
        ),
        // A blank TICKET_ACTOR is unset.
        (&[claude, ("TICKET_ACTOR", " ")][..], "agent:claude for Ada"),
    ] {
        assert_eq!(actor_under(&world, env), want, "{env:?}");
    }
    // Over the cap: the principal goes, the agent stays.
    world.git(&["config", "user.name", &"n".repeat(90)]);
    assert_eq!(actor_under(&world, &[claude]), "agent:claude");
}

#[test]
fn an_invalid_ticket_agent_fails_the_mutation_and_writes_nothing() {
    let world = World::new();
    let long = "a".repeat(33);
    for bad in ["Claude", "a b", "agent:x", "-x", long.as_str()] {
        let run = |args: &[&str]| {
            world
                .cmd(None)
                .env("TICKET_AGENT", bad)
                .args(args)
                .output()
                .unwrap()
        };
        let out = run(&["--json", "task", "new", "Nope"]);
        assert_eq!(out.status.code(), Some(1), "{bad:?}");
        let err: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(error_code(&err), "invalid", "{err}");
        assert!(err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("TICKET_AGENT"));
        // Reads never resolve an actor.
        assert!(run(&["list"]).status.success());
    }
    let list = world.json(None, &["list"], None, 0);
    assert!(!list.to_string().contains("Nope"), "{list}");
}

/// Two implementers under one human are two actors, in every place an actor
/// is recorded: questions, assignees (the mirror round-trips the form) and
/// the events on disk.
#[test]
fn two_agents_of_one_human_are_two_actors() {
    if !common::require_git() {
        return;
    }
    let world = World::new();
    world.git(&["init", "-q"]);
    world.git(&["config", "user.name", "Ada"]);
    let run = |agent: &str, args: &[&str], stdin: Option<&str>, code: i32| {
        let mut cmd = world.cmd(None);
        cmd.env("TICKET_AGENT", agent).args(args);
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        {
            use std::io::Write;
            let mut pipe = child.stdin.take().unwrap();
            pipe.write_all(stdin.unwrap_or_default().as_bytes())
                .unwrap();
        }
        let out = child.wait_with_output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert_eq!(out.status.code(), Some(code), "{args:?}: {text}");
        text
    };
    let id = world.new_ticket(None, "Shared");
    run("auth", &["task", &id, "claim"], None, 0);
    assert_eq!(world.show(&id)["assignee"], "agent:auth for Ada");
    // Held by one, refused to the other.
    run("ui", &["task", &id, "claim"], None, 1);
    run("ui", &["task", &id, "unclaim"], None, 1);

    run(
        "auth",
        &["task", &id, "question", "add"],
        Some("# Which?\n\nWhy.\n\n## A\n\nx\n\n## B\n\ny\n"),
        0,
    );
    let list = world.json(None, &["task", &id, "question", "list"], None, 0);
    let question = &list["data"]["rows"][0];
    assert_eq!(question["asked_by"], "agent:auth for Ada", "{list}");
    let qid = question["id"].as_str().unwrap().to_string();
    let args = [
        "task",
        &id,
        "question",
        "approve",
        "--suggestion",
        "1",
        &qid,
    ];
    let block = run("ui", &args, None, 0);
    assert!(block.contains(" · by agent:auth for Ada"), "{block}");
    let args = ["task", &id, "question", "list", "--status", "answered"];
    let list = world.json(None, &args, None, 0);
    assert_eq!(
        list["data"]["rows"][0]["answered_by"], "agent:ui for Ada",
        "{list}"
    );
    let log = std::fs::read_to_string(world.dir(&id).join("discussion.jsonl")).unwrap();
    assert!(log.contains("\"by\":\"agent:auth for Ada\""), "{log}");
    assert!(log.contains("\"by\":\"agent:ui for Ada\""), "{log}");

    // The mirror carries it and reads back clean.
    world.run(None, &["sync"], None, 0);
    assert_eq!(world.show(&id)["assignee"], "agent:auth for Ada");
    run("auth", &["task", &id, "unclaim"], None, 0);
    assert_eq!(world.show(&id)["assignee"], Value::Null);
}

// --- claim / unclaim -----------------------------------------------------------------

#[test]
fn claim_is_strict_and_unclaim_compares_and_sets() {
    let world = World::new();
    let id = world.new_ticket(None, "Work");
    // No identity: claim needs one.
    let err = world.json(None, &["task", &id, "claim"], None, 1);
    assert_eq!(error_code(&err), "invalid", "{err}");
    assert!(err["error"]["message"]
        .as_str()
        .unwrap()
        .contains("TICKET_ACTOR"));

    let out = world.json(Some("alice"), &["task", &id, "claim"], None, 0);
    let ticket = &out["data"]["ticket"];
    assert_eq!(ticket["assignee"], "alice");
    assert_eq!(ticket["status"], "doing");
    assert_eq!(last_actor(ticket), "alice");
    let changed: Vec<&str> = out["data"]["changed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(
        changed.contains(&"assignee: (none) -> alice"),
        "{changed:?}"
    );
    // The show view names the holder.
    let shown = world.run(None, &["task", &id], None, 0);
    assert!(String::from_utf8_lossy(&shown.stdout).contains(" · assignee: alice"));

    // Held by another: conflict naming the holder.
    let err = world.json(Some("bob"), &["task", &id, "claim"], None, 1);
    assert_eq!(error_code(&err), "conflict", "{err}");
    assert_eq!(err["error"]["details"]["assignee"], "alice");
    assert!(err["error"]["message"]
        .as_str()
        .unwrap()
        .contains("already claimed by alice"));
    // Held by the SAME actor: still a loss (strict).
    let err = world.json(Some("alice"), &["task", &id, "claim"], None, 1);
    assert_eq!(error_code(&err), "conflict", "{err}");

    // Unclaim by someone else: conflict; by the holder: cleared, status kept.
    let err = world.json(Some("bob"), &["task", &id, "unclaim"], None, 1);
    assert_eq!(error_code(&err), "conflict", "{err}");
    let out = world.json(Some("alice"), &["task", &id, "unclaim"], None, 0);
    assert_eq!(out["data"]["ticket"]["assignee"], Value::Null);
    assert_eq!(out["data"]["ticket"]["status"], "doing");
    // Unassigned: a no-op.
    let out = world.json(Some("bob"), &["task", &id, "unclaim"], None, 0);
    assert_eq!(out["data"]["changed"], serde_json::json!([]));

    // A closed ticket cannot be claimed.
    world.run(None, &["task", &id, "move", "done"], None, 0);
    let err = world.json(Some("bob"), &["task", &id, "claim"], None, 1);
    assert_eq!(error_code(&err), "invalid", "{err}");
}

#[test]
fn eight_processes_racing_one_claim_have_exactly_one_winner() {
    let world = World::new();
    let id = world.new_ticket(None, "Contested");
    let children: Vec<_> = (0..8)
        .map(|n| {
            let mut cmd = world.cmd(Some(&format!("agent-{n}")));
            cmd.args(["--json", "task", &id, "claim"])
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
    let ticket = world.show(&id);
    assert_eq!(ticket["assignee"], winners[0].as_str());
    assert_eq!(last_actor(&ticket), winners[0].as_str());
    let md = std::fs::read_to_string(world.dir(&id).join("ticket.md")).unwrap();
    assert!(
        md.contains(&format!("\nassignee: {}\n", winners[0])),
        "{md}"
    );
}

#[test]
fn next_claim_racers_each_take_a_different_ticket() {
    let world = World::new();
    let ids: Vec<String> = (0..3)
        .map(|n| world.new_ticket(None, &format!("Queue {n}")))
        .collect();
    let children: Vec<_> = (0..8)
        .map(|n| {
            let mut cmd = world.cmd(Some(&format!("agent-{n}")));
            cmd.args(["--json", "next", "--claim"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            cmd.spawn().expect("spawn")
        })
        .collect();
    let mut claimed: Vec<String> = Vec::new();
    for child in children {
        let out = child.wait_with_output().unwrap();
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        match out.status.code() {
            Some(0) => {
                // Either a claim, or (started after the queue emptied) the
                // ordinary nothing answer.
                if let Some(id) = value["data"]["id"].as_str() {
                    assert_eq!(value["data"]["claimed"], true, "{value}");
                    claimed.push(id.to_string());
                }
            }
            Some(1) => assert_eq!(error_code(&value), "conflict", "{value}"),
            other => panic!("unexpected exit {other:?}: {value}"),
        }
    }
    claimed.sort();
    let mut expected = ids.clone();
    expected.sort();
    assert_eq!(claimed, expected, "each ticket claimed exactly once");
    let holders: std::collections::BTreeSet<String> = ids
        .iter()
        .map(|id| world.show(id)["assignee"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(holders.len(), 3, "three different winners: {holders:?}");
}

/// TCK-sc5p: racing claimers only ever get ready tickets, each once, and
/// closing the blocker lets the next race have the blocked one.
#[test]
fn next_claim_racers_never_take_a_ticket_that_is_not_ready() {
    let world = World::new();
    let ids: Vec<String> = (0..5)
        .map(|n| world.new_ticket(None, &format!("Queue {n}")))
        .collect();
    let (blocked, asked, ready) = (&ids[0], &ids[1], &ids[2..]);
    world.run(
        None,
        &["task", blocked, "link", "add", "blocked-by", &ready[0]],
        None,
        0,
    );
    world.run(
        None,
        &["task", asked, "question", "add"],
        Some("---\nblocking: true\n---\n# Which?\nWhy.\n## A\nx\n"),
        0,
    );
    let race = || -> Vec<String> {
        let children: Vec<_> = (0..6)
            .map(|n| {
                let mut cmd = world.cmd(Some(&format!("agent-{n}")));
                cmd.args(["--json", "next", "--claim"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped());
                cmd.spawn().expect("spawn")
            })
            .collect();
        let mut claimed: Vec<String> = children
            .into_iter()
            .filter_map(|child| {
                let out = child.wait_with_output().unwrap();
                let value: Value = serde_json::from_slice(&out.stdout).unwrap();
                value["data"]["id"].as_str().map(str::to_string)
            })
            .collect();
        claimed.sort();
        claimed
    };
    let mut expected = ready.to_vec();
    expected.sort();
    assert_eq!(race(), expected);
    for id in [blocked, asked] {
        assert_eq!(world.show(id)["assignee"], Value::Null);
    }
    world.run(None, &["task", &ready[0], "move", "done"], None, 0);
    assert_eq!(race(), std::slice::from_ref(blocked));
}

#[test]
fn next_skips_assigned_tickets_and_next_claim_with_nothing_ready_is_null() {
    let world = World::new();
    let first = world.new_ticket(None, "First");
    let second = world.new_ticket(None, "Second");
    world.run(
        None,
        &["task", &first, "update"],
        Some(r#"{"assignee":"carol"}"#),
        0,
    );
    let out = world.run(None, &["--json", "next"], None, 0);
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["data"]["id"], second.as_str());
    assert_eq!(value["data"]["skipped"][0]["assignee"], "carol");
    let out = world.run(None, &["next"], None, 0);
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains(&format!("skipped {first}: assigned to carol")),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // next --claim takes the second; the queue is then empty.
    let value = world.json(Some("dave"), &["next", "--claim"], None, 0);
    assert_eq!(value["data"]["id"], second.as_str());
    assert_eq!(value["data"]["claimed"], true);
    let value = world.json(Some("dave"), &["next", "--claim"], None, 0);
    assert_eq!(value["data"]["id"], Value::Null);
    // Claimed tickets left todo for doing; `next --status doing` skips them.
    let value = world.json(None, &["next", "--status", "doing"], None, 0);
    assert_eq!(value["data"]["id"], Value::Null);
    let out = world.run(None, &["next", "--status", "doing"], None, 0);
    assert!(String::from_utf8_lossy(&out.stdout).contains("blocked or assigned"));
}

// --- expect_revision ---------------------------------------------------------------

#[test]
fn a_stale_expect_revision_is_a_conflict_and_writes_nothing() {
    let world = World::new();
    let id = world.new_ticket(None, "Guarded");
    let revision = world.show(&id)["revision"].as_str().unwrap().to_string();
    // Someone else moves it.
    world.run(
        None,
        &["task", &id, "update"],
        Some(r#"{"title":"Moved on"}"#),
        0,
    );
    let patch = format!(r#"{{"title":"Mine","expect_revision":"{revision}"}}"#);
    let err = world.json(None, &["task", &id, "update"], Some(&patch), 1);
    assert_eq!(error_code(&err), "conflict", "{err}");
    assert_eq!(
        err["error"]["details"]["expected_revision"],
        revision.as_str()
    );
    assert_eq!(world.show(&id)["title"], "Moved on");
    // The current revision passes.
    let current = world.show(&id)["revision"].as_str().unwrap().to_string();
    let patch = format!(r#"{{"title":"Mine","expect_revision":"{current}"}}"#);
    world.run(None, &["task", &id, "update"], Some(&patch), 0);
    assert_eq!(world.show(&id)["title"], "Mine");
    // A non-string is a type error.
    let err = world.json(
        None,
        &["task", &id, "update"],
        Some(r#"{"expect_revision":3}"#),
        1,
    );
    assert_eq!(error_code(&err), "invalid", "{err}");
}

// --- the mirror --------------------------------------------------------------------

#[test]
fn assignee_is_mirrored_imported_and_adopted() {
    let world = World::new();
    let id = world.new_ticket(None, "Mirrored");
    let md_path = world.dir(&id).join("ticket.md");
    let before = std::fs::read_to_string(&md_path).unwrap();
    assert!(!before.contains("assignee"), "omitted when null: {before}");
    world.run(Some("alice"), &["task", &id, "claim"], None, 0);
    let claimed = std::fs::read_to_string(&md_path).unwrap();
    assert!(claimed.contains("\nrank: "), "{claimed}");
    assert!(
        claimed.contains("\n\nassignee: alice\n---\n"),
        "own group after rank: {claimed}"
    );
    // A hand edit of the line imports on the next mutation…
    std::fs::write(
        &md_path,
        claimed.replace("assignee: alice", "assignee: zed"),
    )
    .unwrap();
    world.run(None, &["sync"], None, 0);
    assert_eq!(world.show(&id)["assignee"], "zed");
    // …and removing the line clears it.
    let now = std::fs::read_to_string(&md_path).unwrap();
    std::fs::write(&md_path, now.replace("\n\nassignee: zed\n", "\n")).unwrap();
    world.run(None, &["sync"], None, 0);
    assert_eq!(world.show(&id)["assignee"], Value::Null);
    // An invalid value is a conflict (file preserved).
    world.run(Some("alice"), &["task", &id, "unclaim"], None, 0);
    world.run(
        None,
        &["task", &id, "update"],
        Some(r#"{"assignee":"bea"}"#),
        0,
    );
    let held = std::fs::read_to_string(&md_path).unwrap();
    let long = "y".repeat(120);
    std::fs::write(
        &md_path,
        held.replace("assignee: bea", &format!("assignee: {long}")),
    )
    .unwrap();
    world.run(None, &["sync"], None, 2);
    std::fs::write(&md_path, &held).unwrap();
    world.run(None, &["sync"], None, 0);

    // Adoption: a second project with the same shortcode picks the
    // directory up with its assignee and actor-stamped history.
    let other = World::new();
    let dir = world.dir(&id);
    let target = other.root.join("docs/tasks").join(dir.file_name().unwrap());
    common::copy_tree(&dir, &target);
    other.run(None, &["sync"], None, 0);
    let adopted = other.show(&id);
    assert_eq!(adopted["assignee"], "bea");
    assert_eq!(adopted["status"], "doing");
    let history = adopted["status_history"].as_array().unwrap();
    assert_eq!(history.last().unwrap()["actor"], "alice", "{history:?}");
    assert_eq!(adopted["revision"], world.show(&id)["revision"]);
}

// --- discussion actors --------------------------------------------------------------

#[test]
fn comment_and_question_events_carry_by() {
    let world = World::new();
    let id = world.new_ticket(None, "Discussed");
    world.run(None, &["task", &id, "desc", "set"], Some("Line one.\n"), 0);
    let comment = world.json(
        Some("rita"),
        &[
            "task", &id, "comment", "add", "--target", "desc", "--from", "L1-C1", "--to", "L1-C5",
        ],
        Some("Look here."),
        0,
    );
    assert_eq!(comment["data"]["actor"], "rita", "{comment}");
    world.run(
        Some("quinn"),
        &["task", &id, "question", "add"],
        Some("{\"question\":\"A or B?\"}\n"),
        0,
    );
    let list = world.json(None, &["task", &id, "question", "list"], None, 0);
    let qid = list["data"]["rows"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(list["data"]["rows"][0]["asked_by"], "quinn", "{list}");
    world.run(
        Some("ada"),
        &["task", &id, "question", "answer", "--text", "A.", &qid],
        None,
        0,
    );
    let list = world.json(
        None,
        &["task", &id, "question", "list", "--status", "answered"],
        None,
        0,
    );
    assert_eq!(list["data"]["rows"][0]["answered_by"], "ada", "{list}");
    let log = std::fs::read_to_string(world.dir(&id).join("discussion.jsonl")).unwrap();
    assert!(log.contains("\"by\":\"rita\""), "{log}");
    assert!(log.contains("\"by\":\"quinn\""), "{log}");
    assert!(log.contains("\"by\":\"ada\""), "{log}");
    // The show view names the comment's author.
    let shown = world.run(None, &["task", &id], None, 0);
    assert!(String::from_utf8_lossy(&shown.stdout).contains("· by rita"));
}

#[test]
fn a_linked_worktree_suffixes_the_git_name_with_its_directory() {
    if !common::require_git() {
        return;
    }
    let world = World::new();
    world.git(&["init", "-q"]);
    world.git(&["config", "user.name", "Repo User"]);
    world.git(&["config", "user.email", "r@example.invalid"]);
    world.git(&["add", "-A"]);
    world.git(&["-c", "commit.gpgsign=false", "commit", "-q", "-m", "seed"]);
    let wt = world.root.parent().unwrap().join("wt-auth");
    world.git(&["worktree", "add", "-q", wt.to_str().unwrap()]);
    let mut cmd = world.cmd(None);
    cmd.current_dir(&wt)
        .args(["--json", "task", "new", "From the worktree"]);
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    let id = value["data"]["id"].as_str().unwrap();
    assert_eq!(last_actor(&world.show(id)), "Repo User (wt-auth)");
    // TCK-rcvp: the suffix belongs to an agent's principal.
    let mut cmd = world.cmd(None);
    cmd.current_dir(&wt).env("CLAUDECODE", "1").args([
        "--json",
        "task",
        "new",
        "By the agent in the worktree",
    ]);
    let out = cmd.output().unwrap();
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    let id = value["data"]["id"].as_str().unwrap();
    assert_eq!(
        last_actor(&world.show(id)),
        "agent:claude for Repo User (wt-auth)"
    );
    // The main checkout is the plain name.
    let main = world.new_ticket(None, "From main");
    assert_eq!(last_actor(&world.show(&main)), "Repo User");
}

// --- leases (TCK-6whs) ----------------------------------------------------------------

/// Let every lease of the project run out: spawned binaries read the wall
/// clock, so the stored end moves, not the clock.
fn expire_leases(world: &World) {
    rusqlite::Connection::open(world.root.join(".ticket/ticket.db"))
        .unwrap()
        .execute(
            "UPDATE tickets SET lease_expires_at = '2020-01-01T00:00:00Z' \
             WHERE lease_expires_at IS NOT NULL",
            (),
        )
        .unwrap();
}

/// Every file under the mirror: path, bytes, mtime.
fn mirror_files(dir: &std::path::Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
    let mut files = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let mtime = entry.metadata().unwrap().modified().unwrap();
                files.push((path.clone(), std::fs::read(&path).unwrap(), mtime));
            }
        }
    }
    files.sort();
    files
}

#[test]
fn a_leased_claim_is_renewed_and_reclaimed_through_the_cli() {
    let world = World::new();
    let id = world.new_ticket(None, "Work");
    let claimed = world.json(
        Some("alice"),
        &["task", &id, "claim", "--ttl", "2h"],
        None,
        0,
    );
    let ticket = &claimed["data"]["ticket"];
    assert_eq!(ticket["lease"]["ttl"], 7200, "{claimed}");
    let until = ticket["lease"]["expires_at"].as_str().unwrap().to_string();
    let changed = claimed["data"]["changed"].to_string();
    assert!(changed.contains(&format!("lease: (none) -> {until}")));
    assert!(ticket["claimed_at"].is_string());
    let row = world.json(None, &["list"], None, 0)["data"]["rows"][0].clone();
    assert_eq!(row["lease"], ticket["lease"], "{row}");

    // A heartbeat writes nothing but the lease, and prints one line.
    let files = mirror_files(&world.root.join("docs/tasks"));
    let before = world.show(&id);
    let args = ["task", &id, "heartbeat", "--ttl", "3h"];
    let beat = world.json(Some("alice"), &args, None, 0);
    assert_eq!(beat["data"]["lease"]["ttl"], 10_800, "{beat}");
    assert_eq!(beat["data"]["assignee"], "alice");
    let out = world.run(Some("alice"), &["task", &id, "heartbeat"], None, 0);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.starts_with(&format!("heartbeat · {id} · lease until ")));
    let after = world.show(&id);
    assert_eq!(after["lease"]["ttl"], 10_800, "its length stays");
    for key in ["modified_at", "revision", "claimed_at", "status_history"] {
        assert_eq!(after[key], before[key], "{key}");
    }
    assert_eq!(mirror_files(&world.root.join("docs/tasks")), files);
    assert!(
        !files
            .iter()
            .any(|(_, bytes, _)| String::from_utf8_lossy(bytes).contains(&until)),
        "a lease is not in the mirror"
    );

    // Held: neither claimed nor reclaimed, and the loser can tell.
    let lost = |verb: &str, says: &str| {
        let err = world.json(Some("bob"), &["task", &id, verb], None, 1);
        assert_eq!(error_code(&err), "conflict", "{err}");
        assert_eq!(err["error"]["details"]["claim"], "lost", "{err}");
        assert_eq!(err["error"]["details"]["assignee"], "alice", "{err}");
        let message = err["error"]["message"].as_str().unwrap();
        assert!(message.contains(says), "{message}");
    };
    lost("claim", "already claimed by alice");
    lost("reclaim", "whose lease runs until");
    lost("heartbeat", "alice");

    expire_leases(&world);
    let shown = world.run(None, &["task", &id], None, 0);
    assert!(String::from_utf8_lossy(&shown.stdout).contains(" · lease expired 2020-01-01 00:00"));
    lost("claim", &format!("`ticket task {id} reclaim`"));
    let taken = world.json(Some("bob"), &["task", &id, "reclaim"], None, 0);
    assert_eq!(taken["data"]["ticket"]["assignee"], "bob", "{taken}");
    assert_eq!(taken["data"]["ticket"]["lease"], Value::Null, "{taken}");
    assert!(
        taken.to_string().contains("taken over from alice"),
        "{taken}"
    );
    let md = std::fs::read_to_string(world.dir(&id).join("ticket.md")).unwrap();
    assert!(md.contains("\nassignee: bob\n"), "{md}");
    // The first holder finds out.
    let err = world.json(Some("alice"), &["task", &id, "heartbeat"], None, 1);
    assert_eq!(err["error"]["details"]["assignee"], "bob", "{err}");

    // A lease ends with the ticket's time in doing.
    let args = ["task", &id, "heartbeat", "--ttl", "1h"];
    world.json(Some("bob"), &args, None, 0);
    world.run(None, &["task", &id, "move", "todo"], None, 0);
    assert_eq!(world.show(&id)["lease"], Value::Null);
    for ttl in ["0m", "forever", "31d"] {
        let args = ["task", &id, "claim", "--ttl", ttl];
        let err = world.json(Some("bob"), &args, None, 1);
        assert_eq!(error_code(&err), "invalid", "{err}");
    }
}

#[test]
fn claim_ttl_leases_agents_claims_and_nobody_elses() {
    let world = World::new();
    let agent = Some("agent:auth for ada");
    let lease = |actor: Option<&str>, args: &[&str]| {
        let id = world.new_ticket(None, "Work");
        let mut full = vec!["task", id.as_str(), "claim"];
        full.extend_from_slice(args);
        let out = world.json(actor, &full, None, 0);
        out["data"]["ticket"]["lease"]["ttl"].clone()
    };
    // Off until configured.
    assert_eq!(lease(agent, &[]), Value::Null);
    let path = world.root.join(".ticket/config.toml");
    let plain = std::fs::read_to_string(&path).unwrap();
    let configure = |ttl: &str| {
        std::fs::write(&path, format!("{plain}claim_ttl = \"{ttl}\"\n")).unwrap();
    };
    configure("4h");
    assert_eq!(lease(agent, &[]), 14_400);
    assert_eq!(lease(agent, &["--ttl", "30m"]), 1800, "its own length wins");
    assert_eq!(
        lease(Some("ada"), &[]),
        Value::Null,
        "a human's claim stays"
    );
    assert_eq!(lease(Some("ada"), &["--ttl", "1d"]), 86_400);
    let id = world.new_ticket(None, "Next");
    let out = world.json(agent, &["next", "--claim"], None, 0);
    assert_eq!(out["data"]["view"]["ticket"]["id"], id.as_str(), "{out}");
    assert_eq!(
        out["data"]["view"]["ticket"]["lease"]["ttl"], 14_400,
        "{out}"
    );
    let id = world.new_ticket(None, "Next");
    let out = world.json(agent, &["next", "--claim", "--ttl", "5m"], None, 0);
    assert_eq!(out["data"]["view"]["ticket"]["id"], id.as_str(), "{out}");
    assert_eq!(out["data"]["view"]["ticket"]["lease"]["ttl"], 300, "{out}");
    // Nonsense fails the claim that needs it, and writes nothing.
    configure("a while");
    let id = world.new_ticket(None, "Nonsense");
    let err = world.json(agent, &["task", &id, "claim"], None, 1);
    assert_eq!(error_code(&err), "invalid", "{err}");
    let message = err["error"]["message"].as_str().unwrap();
    assert!(message.contains("claim_ttl in .ticket/config.toml"));
    assert_eq!(world.show(&id)["assignee"], Value::Null);
    world.run(Some("ada"), &["task", &id, "claim"], None, 0);
}

#[test]
fn eight_processes_racing_one_reclaim_have_exactly_one_winner() {
    let world = World::new();
    let id = world.new_ticket(None, "Contested");
    world.run(
        Some("gone"),
        &["task", &id, "claim", "--ttl", "1h"],
        None,
        0,
    );
    expire_leases(&world);
    let children: Vec<_> = (0..8)
        .map(|n| {
            let mut cmd = world.cmd(Some(&format!("agent-{n}")));
            cmd.args(["--json", "task", &id, "reclaim", "--ttl", "1h"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            (n, cmd.spawn().expect("spawn"))
        })
        .collect();
    let mut winners = Vec::new();
    for (n, child) in children {
        let out = child.wait_with_output().unwrap();
        let json: Value = serde_json::from_slice(&out.stdout).unwrap();
        match out.status.code() {
            Some(0) => winners.push(format!("agent-{n}")),
            Some(1) => {
                assert_eq!(error_code(&json), "conflict", "{json}");
                assert_eq!(json["error"]["details"]["claim"], "lost", "{json}");
            }
            other => panic!("unexpected exit {other:?}: {json}"),
        }
    }
    assert_eq!(winners.len(), 1, "exactly one winner: {winners:?}");
    assert_eq!(world.show(&id)["assignee"], winners[0].as_str());
}

/// An expired lease is named where an agent looks for work, and taken over
/// only by asking for work in doing or in its stream.
#[test]
fn next_and_ready_name_an_expired_lease_and_doing_hands_it_out() {
    let world = World::new();
    let stale = world.new_ticket(None, "Stale");
    let fresh = world.new_ticket(None, "Fresh");
    let args = ["task", &stale, "claim", "--ttl", "1h"];
    world.run(Some("alice"), &args, None, 0);
    let next = |args: &[&str]| world.json(Some("bob"), args, None, 0);
    for args in [&["next"][..], &["ready"], &["next", "--status", "doing"]] {
        let out = next(args);
        assert!(out["data"].get("expired_leases").is_none(), "{out}");
    }
    expire_leases(&world);
    let expired = serde_json::json!([{
        "id": stale, "assignee": "alice", "expires_at": "2020-01-01T00:00:00Z",
    }]);
    let out = next(&["next"]);
    assert_eq!(out["data"]["view"]["ticket"]["id"], fresh.as_str(), "{out}");
    assert_eq!(out["data"]["expired_leases"], expired, "{out}");
    let out = next(&["ready"]);
    assert_eq!(out["data"]["ready"].as_array().unwrap().len(), 1, "{out}");
    assert_eq!(out["data"]["expired_leases"], expired, "{out}");
    let out = world.run(None, &["ready"], None, 0);
    let says = format!("expired lease: {stale} — alice until 2020-01-01T00:00:00Z");
    assert!(String::from_utf8_lossy(&out.stdout).contains(&says));
    // The todo queue hands out fresh work only.
    let out = next(&["next", "--claim"]);
    assert_eq!(out["data"]["view"]["ticket"]["id"], fresh.as_str(), "{out}");
    let out = next(&["next", "--claim"]);
    assert_eq!(out["data"]["id"], Value::Null, "{out}");
    assert_eq!(out["data"]["expired_leases"], expired, "{out}");
    // Doing hands out the expired one, and not the one just claimed.
    let out = next(&["next", "--status", "doing"]);
    assert_eq!(out["data"]["view"]["ticket"]["id"], stale.as_str(), "{out}");
    let out = next(&["next", "--status", "doing", "--claim"]);
    assert_eq!(out["data"]["view"]["ticket"]["id"], stale.as_str(), "{out}");
    assert_eq!(out["data"]["view"]["ticket"]["assignee"], "bob", "{out}");
    assert!(out.to_string().contains("taken over from alice"), "{out}");
}

#[test]
fn a_stream_hands_out_an_expired_lease() {
    let world = World::new();
    let id = world.new_ticket(None, "Current");
    let text = format!("## core\n- {id}\n");
    world.run(None, &["stream", "set"], Some(&text), 0);
    let claim = ["next", "--stream", "core", "--claim"];
    let leased = [&claim[..], &["--ttl", "1h"]].concat();
    let out = world.json(Some("alice"), &leased, None, 0);
    assert_eq!(out["data"]["view"]["ticket"]["lease"]["ttl"], 3600, "{out}");
    let out = world.json(Some("bob"), &claim, None, 0);
    assert_eq!(out["data"]["reason"], "assigned", "{out}");
    expire_leases(&world);
    let shown = world.json(None, &["stream"], None, 0);
    let item = &shown["data"]["streams"][0]["tickets"][0];
    assert_eq!(item["lease_expired"], true, "{shown}");
    let out = world.json(Some("bob"), &claim, None, 0);
    assert_eq!(out["data"]["view"]["ticket"]["assignee"], "bob", "{out}");
}

/// Another clone sees who holds a ticket and no lease: there it never
/// expires, and cannot be reclaimed. A holder that arrives from another
/// clone ends this one's lease.
#[test]
fn a_lease_stays_in_its_clone() {
    let world = World::new();
    let id = world.new_ticket(None, "Work");
    let args = ["task", &id, "claim", "--ttl", "1h"];
    world.run(Some("alice"), &args, None, 0);
    expire_leases(&world);
    let other = World::new();
    let dir = world.dir(&id);
    let target = other.root.join("docs/tasks").join(dir.file_name().unwrap());
    common::copy_tree(&dir, &target);
    other.run(None, &["sync"], None, 0);
    let adopted = other.show(&id);
    assert_eq!(adopted["assignee"], "alice");
    assert_eq!(adopted["claimed_at"], adopted["status_changed_at"]);
    assert_eq!(adopted["lease"], Value::Null);
    let err = other.json(Some("bob"), &["task", &id, "reclaim"], None, 1);
    let message = err["error"]["message"].as_str().unwrap();
    assert!(message.contains("without a lease"), "{message}");

    let md = dir.join("ticket.md");
    let text = std::fs::read_to_string(&md).unwrap();
    std::fs::write(&md, text.replace("assignee: alice", "assignee: zed")).unwrap();
    world.run(None, &["sync"], None, 0);
    let imported = world.show(&id);
    assert_eq!(imported["assignee"], "zed");
    assert_eq!(imported["lease"], Value::Null);
}
