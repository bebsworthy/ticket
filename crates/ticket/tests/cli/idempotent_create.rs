//! TCK-218a: `task new --key` — a retry with the same key returns the
//! ticket the first run created (exit 0), in markdown and JSON.

use crate::common;

use std::path::PathBuf;
use std::process::Stdio;

use serde_json::{json, Value};

use common::World;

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

    /// Exit 0: stdout, with nothing on stderr.
    fn run(&self, args: &[&str]) -> String {
        let out = self.world.cli(&self.project).actor("ada").run(args);
        out.ok();
        assert_eq!(out.stderr, "", "{args:?}");
        out.stdout
    }

    /// Exit 0 in JSON mode: `data`.
    fn json(&self, args: &[&str]) -> Value {
        let mut full = vec!["--json"];
        full.extend_from_slice(args);
        let out = self.world.cli(&self.project).actor("ada").run(&full);
        out.ok();
        out.json()["data"].clone()
    }

    /// Exit 1 in JSON mode: the error message.
    fn refused(&self, args: &[&str]) -> String {
        let mut full = vec!["--json"];
        full.extend_from_slice(args);
        let out = self.world.cli(&self.project).actor("ada").run(&full);
        out.code(1);
        out.json()["error"]["message"]
            .as_str()
            .expect("a message")
            .to_string()
    }

    fn rows(&self) -> usize {
        let data = self.json(&["list", "--all"]);
        data["rows"].as_array().expect("rows").len()
    }
}

#[test]
fn a_retry_prints_the_first_ticket_and_says_nothing_was_created() {
    let s = Setup::new();
    let args = ["task", "new", "Ship it", "--key", "run-7"];
    let first = s.run(&args);
    let id = first.lines().next().expect("the id").to_string();
    assert!(!first.contains("run-7"), "a create prints as ever: {first}");
    let render = first.strip_prefix(&format!("{id}\n\n")).expect("render");

    let retry = s.run(&args);
    assert_eq!(
        retry,
        format!(
            "{id}\n\nnothing created: {id} already has key \"run-7\"; this call's title and \
             options were not applied\n\n{render}"
        )
    );
    assert_eq!(s.rows(), 1);
}

#[test]
fn json_carries_the_key_and_whether_it_created() {
    let s = Setup::new();
    let plain = s.json(&["task", "new", "No key"]);
    assert!(plain.get("key").is_none() && plain.get("created").is_none());

    let first = s.json(&["task", "new", "Ship it", "--key", "run-7"]);
    assert_eq!(first["key"], json!("run-7"));
    assert_eq!(first["created"], json!(true));
    let retry = s.json(&["task", "new", "Ship it", "--key", "run-7"]);
    assert_eq!(retry["created"], json!(false));
    assert_eq!(retry["key"], json!("run-7"));
    assert_eq!(retry["id"], first["id"]);
    assert_eq!(retry["ticket"], first["ticket"]);

    let id = first["id"].as_str().expect("an id");
    assert_eq!(s.json(&["task", id])["key"], json!("run-7"));
    let plain = plain["id"].as_str().expect("an id");
    assert_eq!(s.json(&["task", plain])["key"], Value::Null);
}

/// The retry's values are neither applied nor checked against the project:
/// its parent and theme are gone, todo without a spec advises nothing.
#[test]
fn a_retry_with_other_values_changes_nothing() {
    let s = Setup::new();
    let parent = s.json(&["task", "new", "Feature"]);
    let parent = parent["id"].as_str().expect("an id");
    let first = s.json(&["task", "new", "Ship it", "--key", "k"]);
    let id = first["id"].as_str().expect("an id");
    s.run(&["task", parent, "delete"]);

    let retry = s.run(&[
        "task",
        "new",
        "Other",
        "--key",
        "k",
        "--status",
        "todo",
        "--theme",
        "gone",
        "--release",
        "4",
        "--parent",
        parent,
    ]);
    assert!(
        retry.contains("were not applied (title given: \"Other\")\n"),
        "{retry}"
    );
    let shown = s.json(&["task", id]);
    assert_eq!(shown["ticket"], first["ticket"]);
    assert_eq!(shown["parent"], Value::Null);
    // Syntax is still checked.
    let message = s.refused(&["task", "new", "Other", "--key", "k", "--status", "nope"]);
    assert!(message.contains("nope"), "{message}");
}

#[test]
fn a_deleted_ticket_is_returned_and_a_purged_one_is_not() {
    let s = Setup::new();
    let first = s.json(&["task", "new", "Ship it", "--key", "k"]);
    let id = first["id"].as_str().expect("an id");
    s.run(&["task", id, "delete"]);
    let retry = s.run(&["task", "new", "Ship it", "--key", "k"]);
    assert!(
        retry.contains(&format!(
            "were not applied — it is deleted (restore: ticket task {id} restore)\n"
        )),
        "{retry}"
    );
    assert_eq!(s.json(&["task", id])["deleted"], json!(true));

    s.run(&["task", id, "delete", "--purge", "--yes-purge"]);
    let second = s.json(&["task", "new", "Ship it", "--key", "k"]);
    assert_eq!(second["created"], json!(true));
    assert_ne!(second["id"], first["id"]);
}

#[test]
fn a_bad_key_creates_nothing() {
    let s = Setup::new();
    for key in ["", " k", "a\tb"] {
        let message = s.refused(&["task", "new", "Ship it", "--key", key]);
        assert!(message.starts_with("key "), "{key:?}: {message}");
    }
    assert_eq!(s.rows(), 0);
}

#[test]
fn concurrent_runs_with_one_key_create_one_ticket() {
    let s = Setup::new();
    let children: Vec<_> = (0..4)
        .map(|_| {
            s.world
                .ticket()
                .current_dir(&s.project)
                .args(["--json", "task", "new", "Race", "--key", "race"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn")
        })
        .collect();
    let data: Vec<Value> = children
        .into_iter()
        .map(|child| {
            let out = child.wait_with_output().expect("output");
            assert_eq!(out.status.code(), Some(0), "{out:?}");
            let body: Value = serde_json::from_slice(&out.stdout).expect("JSON");
            body["data"].clone()
        })
        .collect();
    assert!(data.iter().all(|d| d["id"] == data[0]["id"]), "{data:?}");
    let creations = data.iter().filter(|d| d["created"] == json!(true)).count();
    assert_eq!(creations, 1, "{data:?}");
    assert_eq!(s.rows(), 1);
}
