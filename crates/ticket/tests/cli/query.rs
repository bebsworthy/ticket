//! TCK-yj16: `ticket query` through the real binary — how a query is passed,
//! exit codes, and that it is a read.

use crate::common;

use std::path::PathBuf;

use serde_json::json;

use common::{Out, World};

struct Setup {
    world: World,
    root: PathBuf,
}

impl Setup {
    fn new() -> Setup {
        let world = World::new();
        let root = world.dir("project");
        let setup = Setup { world, root };
        setup.run(&["init", "KITE"]).ok();
        setup
    }

    fn run(&self, args: &[&str]) -> Out {
        self.world.cli(&self.root).actor("ada").run(args)
    }

    fn new_ticket(&self, args: &[&str]) -> String {
        let args = [&["--json", "task", "new"], args].concat();
        let out = self.run(&args);
        out.ok();
        out.json()["data"]["id"].as_str().expect("id").to_string()
    }
}

#[test]
fn it_takes_a_query_as_an_argument_or_from_stdin() {
    let s = Setup::new();
    let epic = s.new_ticket(&["Epic"]);
    let child = s.new_ticket(&["Café tail", "--parent", &epic, "--status", "todo"]);
    for args in [
        &["query", "has:parent cafe"][..],
        &["query", "has:parent", "--limit", "0"],
        &["query", "--tree", "-has:children"],
        &["query", "-has:children", "--tree"],
        &["query", "--", "-has:children"],
        &["query", "-epic"],
        &["query", "status:TODO", "--json"],
    ] {
        let out = s.run(args);
        out.ok();
        assert!(out.stdout.contains(&child), "{args:?}: {}", out.stdout);
        let lone = format!("{epic} |");
        assert!(!out.stdout.contains(&lone), "{args:?}: {}", out.stdout);
    }
    let out = s
        .world
        .cli(&s.root)
        .stdin(format!("  under:{epic}\n  -is:closed\n"))
        .run(["--json", "query", "-", "--tree"]);
    out.ok();
    let data = &out.json()["data"];
    assert_eq!(
        data["query"],
        json!(format!("  under:{epic}\n  -is:closed"))
    );
    assert_eq!(data["rows"][1]["id"], json!(child));
    assert_eq!(data["rows"][1]["depth"], json!(1));
    // The start of an id, and which ticket it named.
    let out = s.run(&["query", &format!("under:{}", &epic[..epic.len() - 1])]);
    assert!(
        out.stderr.contains(&format!("is {epic} · Epic")),
        "{}",
        out.stderr
    );
}

#[test]
fn a_bad_query_exits_1_with_a_caret_and_nothing_found_exits_0() {
    let s = Setup::new();
    s.new_ticket(&["Alpha"]);
    let out = s.run(&["query", "café status:fo"]);
    out.code(1);
    assert_eq!(
        out.stderr,
        "error: position 13: \"fo\" is not a status — one of: idea, backlog, todo, doing, done, \
         canceled, open, closed\n  café status:fo\n              ^\n"
    );
    let out = s.run(&["--json", "query", "theme:core nope:x"]);
    out.code(1);
    let error = &serde_json::from_str::<serde_json::Value>(&out.stdout).expect("json")["error"];
    assert_eq!(error["code"], "invalid");
    assert_eq!(error["details"]["position"], 11);
    s.run(&["query", "id:KITE-zzzz"]).code(1);
    s.run(&["query", "is:open\u{7f}"]).code(1);
    s.run(&["query", &"a ".repeat(600)]).code(1);
    let out = s.run(&["query", "is:open status:done"]);
    out.code(0);
    assert_eq!(out.stdout, "nothing left after status:done (1 before)\n");
}

#[test]
fn it_reads_the_database_and_imports_nothing() {
    let s = Setup::new();
    let id = s.new_ticket(&["Alpha", "--status", "todo"]);
    let dir = common::owned_dir_in(&s.root.join("docs/tasks"), &id);
    let path = dir.join("ticket.md");
    let edited = std::fs::read_to_string(&path)
        .expect("mirror")
        .replace("status: todo", "status: doing");
    std::fs::write(&path, &edited).expect("edit");
    let out = s.run(&["query", "status:todo"]);
    out.code(0);
    assert!(out.stdout.contains(&id), "{}", out.stdout);
    assert_eq!(std::fs::read_to_string(&path).expect("mirror"), edited);
}
