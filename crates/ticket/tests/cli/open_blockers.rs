//! TCK-8aa8: a ticket that starts (enters `doing`, or is claimed) with open
//! blockers warns (stderr / an `open_blockers` entry of `data.warnings`)
//! with exit 0, by the readiness rule of SPEC §4.4.

use crate::common;

use std::path::PathBuf;

use serde_json::{json, Value};

use common::World;

const KIND: &str = "open_blockers";

struct Setup {
    world: World,
    project: PathBuf,
}

impl Setup {
    fn new() -> Setup {
        let world = World::new();
        let project = world.dir("project");
        world.cli(&project).run(["init", "KITE"]).ok();
        Setup { world, project }
    }

    /// Exit 0 in markdown mode: stderr.
    fn run(&self, args: &[&str], stdin: &str) -> String {
        let out = self
            .world
            .cli(&self.project)
            .actor("ada")
            .stdin(stdin)
            .run(args);
        out.ok();
        out.stderr
    }

    /// Exit 0 in JSON mode: `data`.
    fn json(&self, args: &[&str], stdin: &str) -> Value {
        let mut full = vec!["--json"];
        full.extend_from_slice(args);
        let out = self
            .world
            .cli(&self.project)
            .actor("ada")
            .stdin(stdin)
            .run(&full);
        out.ok();
        out.json()["data"].clone()
    }

    fn ticket(&self, status: &str, parent: Option<&str>) -> String {
        let mut args = vec!["task", "new", "Probe", "--status", status];
        args.extend(parent.iter().flat_map(|parent| ["--parent", parent]));
        let data = self.json(&args, "");
        data["id"].as_str().expect("an id").to_string()
    }

    /// Two backlog tickets, the first blocked by the second.
    fn pair(&self) -> (String, String) {
        let (id, blocker) = (self.ticket("backlog", None), self.ticket("backlog", None));
        self.block(&id, &blocker);
        (id, blocker)
    }

    fn block(&self, id: &str, blocker: &str) {
        self.run(&["task", id, "link", "add", "blocked-by", blocker], "");
    }
}

/// The `open_blockers` entries of a payload.
fn fired(data: &Value) -> Vec<Value> {
    data["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["kind"] == KIND)
        .cloned()
        .collect()
}

fn one(id: &str, blocker: &str) -> String {
    format!(
        "{id} has 1 open blocker: {blocker}.\n  \
         Look first:     ticket task {blocker}\n  \
         Or say why:     ticket task {id} move doing --reason \"…\""
    )
}

fn blocked(blocker: &str, via: Option<&str>) -> Value {
    json!({ "kind": "blocked", "blocker": blocker, "via": via })
}

#[test]
fn every_start_with_an_open_blocker_warns_and_exits_zero() {
    let s = Setup::new();
    let starts: [(&[&str], &str); 3] = [
        (&["move", "doing"], ""),
        (&["update"], r#"{"status":"doing"}"#),
        (&["claim"], ""),
    ];
    for (tail, stdin) in starts {
        let (id, blocker) = s.pair();
        let args = |id| [&["task", id], tail].concat();
        assert_eq!(
            s.run(&args(&id), stdin),
            format!("warning: {}\n", one(&id, &blocker)),
            "{tail:?}"
        );
        let (id, blocker) = s.pair();
        let data = s.json(&args(&id), stdin);
        assert_eq!(data["ticket"]["status"], "doing", "{tail:?}");
        assert_eq!(
            data["warnings"],
            json!([{
                "kind": KIND,
                "message": one(&id, &blocker),
                "data": { "id": id, "blockers": [blocked(&blocker, None)] },
            }]),
            "{tail:?}"
        );
    }
}

/// TCK-s19b: with a reason the warning stays and its last line goes; the
/// reason is on the change, by its writer.
#[test]
fn a_start_with_a_reason_is_not_asked_for_one() {
    let s = Setup::new();
    let starts: [(&[&str], &str); 4] = [
        (&["move", "doing", "--reason", "only a doc"], ""),
        (
            &["update", "--reason", "only a doc"],
            r#"{"status":"doing"}"#,
        ),
        (&["update"], r#"{"status":"doing","reason":"only a doc"}"#),
        (&["claim", "--reason", "only a doc"], ""),
    ];
    for (tail, stdin) in starts {
        let (id, blocker) = s.pair();
        let args = |id| [&["task", id], tail].concat();
        let want = one(&id, &blocker);
        let (want, _) = want.rsplit_once('\n').unwrap();
        assert_eq!(
            s.run(&args(&id), stdin),
            format!("warning: {want}\n"),
            "{tail:?}"
        );
        let show = s.json(&["task", &id], "");
        let notes = show["status_notes"].as_array().unwrap();
        assert_eq!(notes.len(), 1, "{tail:?}");
        assert_eq!(notes[0]["text"], "only a doc", "{tail:?}");
        assert_eq!(notes[0]["status"], "doing", "{tail:?}");
        assert!(
            notes[0]["by"].as_str().unwrap().contains("ada"),
            "{notes:?}"
        );
    }
}

/// The suggested command, run as printed.
#[test]
fn the_suggested_command_notes_the_change_it_warned_about() {
    let s = Setup::new();
    let (id, _) = s.pair();
    let data = s.json(&["task", &id, "move", "doing"], "");
    let message = data["warnings"][0]["message"].as_str().unwrap().to_string();
    let command = message.rsplit_once("Or say why:     ticket ").unwrap().1;
    let mut args: Vec<&str> = command.split(' ').collect();
    assert_eq!(args.pop(), Some("\"…\""), "{message}");
    args.push("the doc comes first");
    assert_eq!(s.run(&args, ""), "", "quiet: nothing started");
    let show = s.json(&["task", &id], "");
    assert_eq!(show["status_notes"][0]["text"], "the doc comes first");
    assert_eq!(
        show["status_notes"][0]["since"],
        data["ticket"]["status_changed_at"]
    );
}

#[test]
fn blockers_are_counted_and_inherited_ones_say_where_from() {
    let s = Setup::new();
    let parent = s.ticket("backlog", None);
    let child = s.ticket("backlog", Some(&parent));
    let (own, inherited) = (s.ticket("idea", None), s.ticket("doing", None));
    s.block(&child, &own);
    s.block(&parent, &inherited);
    // A sibling under the same parent is not inherited.
    let sibling = s.ticket("backlog", Some(&parent));
    s.block(&parent, &sibling);

    let data = s.json(&["task", &child, "move", "doing"], "");
    let warnings = fired(&data);
    assert_eq!(
        warnings[0]["message"],
        format!(
            "{child} has 2 open blockers: {own}, {inherited} (via {parent}).\n  \
             Look first:     ticket task {own}\n  \
             Or say why:     ticket task {child} move doing --reason \"…\""
        )
    );
    assert_eq!(
        warnings[0]["data"],
        json!({ "id": child, "blockers": [
            blocked(&own, None),
            blocked(&inherited, Some(&parent)),
        ] })
    );
    // With a parent-rule message on the same move: the object comes first.
    let all = data["warnings"].as_array().expect("warnings");
    assert_eq!(all.len(), 2, "{data}");
    assert!(all[1].as_str().expect("a string").contains(&parent));

    // Born in doing under a blocked parent.
    let data = s.json(
        &[
            "task", "new", "Slice", "--parent", &parent, "--status", "doing",
        ],
        "",
    );
    assert_eq!(
        fired(&data)[0]["data"]["blockers"],
        json!([blocked(&inherited, Some(&parent))])
    );
}

#[test]
fn only_a_start_with_an_open_blocker_warns() {
    let s = Setup::new();
    let (id, blocker) = s.pair();
    for status in ["todo", "idea", "canceled", "done"] {
        assert!(
            fired(&s.json(&["task", &id, "move", status], "")).is_empty(),
            "{status}"
        );
    }
    assert_eq!(fired(&s.json(&["task", &id, "move", "doing"], "")).len(), 1);
    // Already there: a reorder, a rename, the same status.
    for (args, stdin) in [
        (vec!["task", &id, "move", "doing", "--top"], ""),
        (vec!["task", &id, "update"], r#"{"title":"Renamed"}"#),
        (vec!["task", &id, "update"], r#"{"status":"doing"}"#),
    ] {
        assert!(fired(&s.json(&args, stdin)).is_empty(), "{args:?}");
    }
    // A claim is a new start, also in doing.
    assert_eq!(fired(&s.json(&["task", &id, "claim"], "")).len(), 1);
    s.run(&["task", &id, "unclaim"], "");

    // Closed or deleted, it blocks no more; the blocker itself never warns.
    let data = s.json(&["task", &blocker, "move", "doing"], "");
    assert!(data.get("warnings").is_none(), "{data}");
    s.run(&["task", &blocker, "move", "done"], "");
    s.run(&["task", &id, "move", "backlog"], "");
    assert!(fired(&s.json(&["task", &id, "move", "doing"], "")).is_empty());
    s.run(&["task", &blocker, "move", "todo"], "");
    s.run(&["task", &blocker, "delete"], "");
    assert!(fired(&s.json(&["task", &id, "claim"], "")).is_empty());
}

#[test]
fn a_blocking_question_is_not_a_blocker() {
    let s = Setup::new();
    let id = s.ticket("backlog", None);
    s.run(
        &["task", &id, "question", "add"],
        r#"{"question":"Which way?","blocking":true}"#,
    );
    let data = s.json(&["task", &id, "move", "doing"], "");
    assert!(data.get("warnings").is_none(), "{data}");
}

/// `next --claim` only takes a ticket that is ready: it skips the blocked
/// one and has nothing to warn about.
#[test]
fn next_claim_skips_it_in_silence() {
    let s = Setup::new();
    let (id, blocker) = s.pair();
    s.run(&["task", &id, "spec", "set"], "# Plan\n\nDo it.\n");
    s.run(&["task", &blocker, "spec", "set"], "# Plan\n\nDo it.\n");
    s.run(&["task", &id, "move", "todo"], "");
    s.run(&["task", &blocker, "move", "todo"], "");
    let data = s.json(&["next", "--claim"], "");
    assert_eq!(data["id"], blocker.as_str());
    assert!(data.get("warnings").is_none(), "{data}");
}
