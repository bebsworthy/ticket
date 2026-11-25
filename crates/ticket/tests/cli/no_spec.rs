//! TCK-ma7j: new tickets start in `backlog`, and a ticket that enters `todo`
//! without a spec warns (stderr / a `{kind, message, data}` entry of
//! `data.warnings`) with exit 0; `next`, `ready` and `stream` still return it,
//! flagged.

use crate::common;

use std::path::PathBuf;

use serde_json::{json, Value};

use common::World;

const KIND: &str = "todo_without_spec";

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

    /// Exit 0 in markdown mode: `(stdout, stderr)`.
    fn run(&self, args: &[&str], stdin: &str) -> (String, String) {
        let out = self
            .world
            .cli(&self.project)
            .actor("ada")
            .stdin(stdin)
            .run(args);
        out.ok();
        (out.stdout, out.stderr)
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

    fn ticket(&self, status: &str) -> String {
        let (out, _) = self.run(&["task", "new", "Probe", "--status", status], "");
        out.lines().next().expect("id line").to_string()
    }

    fn spec(&self, id: &str, text: &str) {
        self.run(&["task", id, "spec", "set"], text);
    }
}

/// The `todo_without_spec` entries of a payload.
fn fired(data: &Value) -> Vec<Value> {
    data["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["kind"] == KIND)
        .cloned()
        .collect()
}

fn entering(id: &str) -> String {
    format!(
        "warning: {id} is in todo without a spec — todo means ready to implement.\n  \
         Write it now:   ticket task {id} spec set <<'EOF' … EOF\n  \
         Or park it:     ticket task {id} move backlog\n  \
         Or say why:     ticket task {id} move todo --reason \"…\"\n"
    )
}

fn picked(id: &str) -> String {
    format!(
        "warning: {id} has no spec — write it before you implement it.\n  \
         Write it now:   ticket task {id} spec set <<'EOF' … EOF\n"
    )
}

#[test]
fn a_new_ticket_starts_in_backlog_quietly() {
    let s = Setup::new();
    let (out, err) = s.run(&["task", "new", "Plain"], "");
    assert!(out.contains("[BACKLOG]"), "{out}");
    assert_eq!(err, "");
    let data = s.json(&["task", "new", "Plain"], "");
    assert_eq!(data["ticket"]["status"], "backlog");
    assert!(data.get("warnings").is_none(), "{data}");
}

/// TCK-s19b: with a reason the warning stays, without its last line.
#[test]
fn an_entry_with_a_reason_is_not_asked_for_one() {
    let s = Setup::new();
    let id = s.ticket("backlog");
    let (out, err) = s.run(&["task", &id, "move", "todo", "--reason", "tiny"], "");
    let want = entering(&id);
    let (want, _) = want.trim_end().rsplit_once('\n').unwrap();
    assert_eq!(err, format!("{want}\n"));
    assert!(out.contains("\nreason: tiny"), "{out}");
}

#[test]
fn every_entry_into_todo_without_a_spec_warns_and_exits_zero() {
    let s = Setup::new();
    let (out, err) = s.run(&["task", "new", "Born in todo", "--status", "todo"], "");
    assert_eq!(err, entering(out.lines().next().unwrap()));
    let id = s.ticket("backlog");
    let (_, err) = s.run(&["task", &id, "move", "todo"], "");
    assert_eq!(err, entering(&id));
    let id = s.ticket("idea");
    let (_, err) = s.run(&["task", &id, "update"], r#"{"status":"todo"}"#);
    assert_eq!(err, entering(&id));

    // The JSON twins: one object, whose message is the stderr text.
    let born = s.json(&["task", "new", "Born in todo", "--status", "todo"], "");
    let moved = s.ticket("doing");
    let updated = s.ticket("done");
    for (id, data) in [
        (born["id"].as_str().unwrap().to_string(), born.clone()),
        (
            moved.clone(),
            s.json(&["task", &moved, "move", "todo", "--top"], ""),
        ),
        (
            updated.clone(),
            s.json(&["task", &updated, "update"], r#"{"status":"todo"}"#),
        ),
    ] {
        let text = entering(&id);
        let message = text.trim_start_matches("warning: ").trim_end();
        assert_eq!(
            data["warnings"],
            json!([{ "kind": KIND, "message": message, "data": { "id": id } }])
        );
    }
}

#[test]
fn a_blank_spec_is_no_spec() {
    let s = Setup::new();
    let id = s.ticket("backlog");
    s.spec(&id, "  \n\t\n");
    assert_eq!(
        fired(&s.json(&["task", &id, "move", "todo"], "")).len(),
        1,
        "whitespace is not a spec"
    );
}

#[test]
fn only_entering_todo_without_a_spec_warns() {
    let s = Setup::new();
    let id = s.ticket("todo");
    // Already there: a reorder, a rename, a move to the same status.
    for (args, stdin) in [
        (vec!["task", &id, "move", "todo", "--top"], ""),
        (vec!["task", &id, "update"], r#"{"title":"Renamed"}"#),
        (vec!["task", &id, "update"], r#"{"status":"todo"}"#),
    ] {
        assert!(fired(&s.json(&args, stdin)).is_empty(), "{args:?}");
    }
    // Any other status.
    for status in ["doing", "idea", "backlog", "done"] {
        let data = s.json(&["task", &id, "move", status], "");
        assert!(data.get("warnings").is_none(), "{status}: {data}");
    }
    // A spec.
    s.spec(&id, "# Plan\n\nDo it.\n");
    let data = s.json(&["task", &id, "move", "todo"], "");
    assert!(data.get("warnings").is_none(), "{data}");
}

/// With a parent-rule message on the same move: the object comes before
/// the parent strings, which stay the array's tail.
#[test]
fn it_shares_the_channel_with_the_parent_rule() {
    let s = Setup::new();
    let parent = s.ticket("backlog");
    let data = s.json(
        &[
            "task", "new", "Slice", "--parent", &parent, "--status", "todo",
        ],
        "",
    );
    let warnings = data["warnings"].as_array().expect("warnings");
    assert_eq!(warnings.len(), 2, "{data}");
    assert_eq!(warnings[0]["kind"], KIND);
    assert!(warnings[1].as_str().expect("a string").contains(&parent));
    assert_eq!(data["parent_hint"]["kind"], "match");
}

#[test]
fn the_queue_returns_it_flagged() {
    let s = Setup::new();
    let bare = s.ticket("todo");
    let full = s.ticket("todo");
    s.spec(&full, "# Plan\n\nDo it.\n");
    let backlog = s.ticket("backlog");

    let (out, err) = s.run(&["next"], "");
    assert!(out.starts_with(&format!("# {bare} ·")), "{out}");
    assert_eq!(err, picked(&bare));
    assert_eq!(
        fired(&s.json(&["next"], ""))[0]["data"],
        json!({ "id": bare })
    );
    // Not in todo: an empty spec is nothing unusual there.
    let data = s.json(&["next", "--status", "backlog"], "");
    assert_eq!(data["id"], backlog.as_str());
    assert!(fired(&data).is_empty(), "{data}");

    let (out, _) = s.run(&["ready"], "");
    assert!(
        out.ends_with(&format!(
            "\n\nno spec: {bare} — write it before you implement (`ticket task <ID> spec set`)\n"
        )),
        "{out}"
    );
    let data = s.json(&["ready"], "");
    assert_eq!(data["ready"][0]["no_spec"], true);
    assert_eq!(data["ready"][1]["no_spec"], false);
    let (out, _) = s.run(&["ready", "--status", "backlog"], "");
    assert!(!out.contains("no spec"), "{out}");

    s.run(
        &["stream", "set"],
        &format!("## A\n- {bare}\n- {backlog}\n\n## B\n- {full}\n"),
    );
    let (out, _) = s.run(&["stream"], "");
    assert!(
        out.contains(&format!("- {bare} · todo · current · no spec · Probe\n")),
        "{out}"
    );
    assert_eq!(out.matches("no spec").count(), 1, "{out}");
    let items = s.json(&["stream"], "")["streams"][0]["tickets"].clone();
    assert_eq!(items[0]["no_spec"], true);
    assert_eq!(items[1]["no_spec"], false);
    let (out, _) = s.run(&["stream", "ready"], "");
    assert!(
        out.contains(&format!("- A · 0/2 · current {bare} · no spec · Probe\n")),
        "{out}"
    );
    let (_, err) = s.run(&["next", "--stream", "A"], "");
    assert_eq!(err, picked(&bare));
    let (_, err) = s.run(&["next", "--stream", "B"], "");
    assert_eq!(err, "");

    // Claimed: it is in doing now, and still needs its spec first.
    let data = s.json(&["next", "--stream", "A", "--claim"], "");
    assert_eq!(data["claimed"], true);
    assert_eq!(fired(&data).len(), 1, "{data}");
    let other = s.ticket("todo");
    s.run(&["task", &other, "move", "todo", "--top"], "");
    let (out, err) = s.run(&["next", "--claim"], "");
    assert!(out.starts_with(&format!("# {other} ·")), "{out}");
    assert_eq!(err, picked(&other));
    let (_, err) = s.run(&["next", "--claim"], "");
    assert_eq!(err, "", "the one with a spec");
}

/// TCK-e97g: a spec of headings, comments and empty items is none, for the
/// advice and for every flag; one line of text is one.
#[test]
fn a_skeleton_is_no_spec() {
    let s = Setup::new();
    let id = s.ticket("backlog");
    s.spec(&id, "## Plan\n\n<!-- The steps. -->\n\n- [ ]\n1.\n\n---\n");
    let moved = s.json(&["task", &id, "move", "todo"], "");
    assert_eq!(fired(&moved).len(), 1, "{moved}");
    assert_eq!(fired(&s.json(&["next"], "")).len(), 1);
    let row = |data: Value| data["ready"][0]["no_spec"].clone();
    assert_eq!(row(s.json(&["ready"], "")), json!(true));
    let (out, _) = s.run(&["stream"], "");
    assert!(out.contains(&format!("- {id} · no spec")), "{out}");
    // The text is there all the same.
    let (out, _) = s.run(&["task", &id], "");
    assert!(out.contains("8 lines"), "{out}");
    let (out, _) = s.run(&["task", &id, "spec"], "");
    assert!(out.contains("## Plan"), "{out}");

    s.spec(&id, "## Plan\n\n<!-- The steps. -->\n\n- [ ] Do it.\n");
    s.run(&["task", &id, "move", "backlog"], "");
    let moved = s.json(&["task", &id, "move", "todo"], "");
    assert!(fired(&moved).is_empty(), "{moved}");
    assert_eq!(row(s.json(&["ready"], "")), json!(false));
}

#[test]
fn todo_tickets_in_no_stream_are_flagged() {
    let s = Setup::new();
    let bare = s.ticket("todo");
    let full = s.ticket("todo");
    s.spec(&full, "# Plan\n\nDo it.\n");
    let (out, _) = s.run(&["stream"], "");
    assert!(
        out.ends_with(&format!("- {bare} · no spec · Probe\n- {full} · Probe\n")),
        "{out}"
    );
    let no_stream = s.json(&["stream"], "")["no_stream"].clone();
    assert_eq!(no_stream[0]["no_spec"], true);
    assert_eq!(no_stream[1]["no_spec"], false);
}
