//! TCK-2gjd through the binary: `ticket doc comment list|close|reopen`, the
//! actor, the exit codes, and a linked worktree.

use crate::common;

use std::path::{Path, PathBuf};

use serde_json::Value;
use ticket::comments::Anchor;
use ticket::doc_comment_log::{Event, Op};

use common::{commit_all, git, require_git, Out, World};

const LOG: &str = "docs/tasks/_docs/comments.jsonl";
const CID: &str = "c-7k2m9xq";

struct Setup {
    world: World,
    project: PathBuf,
}

impl Setup {
    /// A git project with a document and a comment on "two" of it.
    fn new() -> Setup {
        let world = World::new();
        let project = world.dir("project").canonicalize().unwrap();
        git(&project, &["init", "-q", "-b", "main"]);
        world.cli(&project).run(["init", "KITE"]).ok();
        std::fs::write(project.join(".gitignore"), "/.ticket/\n").unwrap();
        std::fs::write(project.join("notes.md"), "one\ntwo\n").unwrap();
        let op = Op::Add {
            path: "notes.md".to_string(),
            from: Anchor { line: 2, char: 1 },
            to: Anchor { line: 2, char: 4 },
            src: "two".to_string(),
            text: "Why two?".to_string(),
        };
        let event = Event::new("2026-11-25T10:00:00Z", 0, CID, Some("ada".into()), op);
        std::fs::create_dir_all(project.join("docs/tasks/_docs")).unwrap();
        std::fs::write(project.join(LOG), event.line()).unwrap();
        commit_all(&project, "seed");
        Setup { world, project }
    }

    fn run_in(&self, cwd: &Path, args: &[&str]) -> Out {
        let full = ["doc", "comment"].iter().chain(args).copied();
        self.world.cli(cwd).actor("bob").run(full)
    }

    fn run(&self, args: &[&str]) -> Out {
        self.run_in(&self.project, args)
    }

    fn rows_in(&self, cwd: &Path, args: &[&str]) -> Value {
        let mut full = vec!["list", "--json"];
        full.extend_from_slice(args);
        self.run_in(cwd, &full).ok().json()["data"]["rows"].clone()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.project.join(LOG)).unwrap()
    }
}

#[test]
fn list_close_and_reopen() {
    if !require_git() {
        return;
    }
    let s = Setup::new();
    let out = s.run(&["list"]);
    for part in [
        "# Open comments on documents · 1",
        "## notes.md",
        CID,
        "> two",
        "Why two?",
        "by ada",
    ] {
        assert!(out.ok().stdout.contains(part), "{part}: {}", out.stdout);
    }
    let before = s.log();
    let out = s.run(&["close", CID, "--note", "Two it is."]);
    assert_eq!(
        out.ok().stdout,
        format!("{CID} closed (notes.md @L2-C1→L2-C4)\n")
    );
    let after = s.log();
    let line = after.strip_prefix(&before).expect("one line more");
    assert!(line.contains("\"op\":\"comment.close\""), "{line}");
    assert!(line.contains("\"by\":\"bob\""), "{line}");
    assert!(line.contains("\"note\":\"Two it is.\""), "{line}");

    assert_eq!(s.rows_in(&s.project, &[]), serde_json::json!([]));
    let closed = s.rows_in(&s.project, &["--status", "closed"]);
    assert_eq!(closed[0]["note"], "Two it is.");
    assert_eq!(closed[0]["closed_by"], "bob");
    let out = s.run(&["list", "--status", "all", "notes.md"]);
    assert!(
        out.ok().stdout.contains("by bob · Two it is."),
        "{}",
        out.stdout
    );

    let out = s.run(&["close", CID]);
    out.code(1);
    assert!(out.stderr.contains("already closed"), "{}", out.stderr);
    s.run(&["reopen", CID]).ok();
    s.run(&["reopen", CID]).code(1);
    assert_eq!(s.rows_in(&s.project, &[])[0]["status"], "open");
}

#[test]
fn a_failing_command_writes_nothing() {
    if !require_git() {
        return;
    }
    let s = Setup::new();
    let before = s.log();
    for args in [
        &["close", "c-nope123"][..],
        &["close", CID, "--note", "a\nb"],
        &["reopen", CID],
        &["list", "nope.md"],
        &["list", "--status", "shut"],
    ] {
        let out = s.run(args);
        out.code(1);
        assert_eq!(s.log(), before, "{args:?}");
    }
    let out = s
        .world
        .cli(&s.project)
        .env("TICKET_ACTOR", "two\nlines")
        .run(["doc", "comment", "close", CID]);
    out.code(1);
    assert_eq!(s.log(), before);
    assert_eq!(git(&s.project, &["status", "--porcelain"]), "");

    std::fs::write(s.project.join(LOG), before.replace("Why", "How")).unwrap();
    let out = s.run(&["list", "--json"]);
    out.code(1);
    assert_eq!(out.json()["error"]["code"], "conflict");
    s.world.cli(&s.project).run(["sync"]).code(2);
    s.world.cli(&s.project).run(["task", "new", "x"]).ok();
}

/// One log for all checkouts of a database; the places are the worktree's.
#[test]
fn a_worktree_reads_the_projects_log_against_its_own_files() {
    if !require_git() {
        return;
    }
    let s = Setup::new();
    let tree = s.world.root().canonicalize().unwrap().join("tree");
    git(
        &s.project,
        &[
            "worktree",
            "add",
            "-q",
            tree.to_str().unwrap(),
            "-b",
            "work",
        ],
    );
    std::fs::write(tree.join("notes.md"), "zero\none\ntwo\n").unwrap();
    assert_eq!(s.rows_in(&tree, &[])[0]["from"], "L3-C1");
    assert_eq!(s.rows_in(&s.project, &[])[0]["from"], "L2-C1");
    // Its own copy of the log is not read.
    std::fs::write(tree.join(LOG), "").unwrap();
    assert_eq!(s.rows_in(&tree, &[]).as_array().unwrap().len(), 1);
    std::fs::remove_file(tree.join("notes.md")).unwrap();
    assert_eq!(s.rows_in(&tree, &[])[0]["file_missing"], true);
    assert_eq!(s.rows_in(&s.project, &[])[0]["file_missing"], false);
    // A write goes to the project's, where everyone sees it.
    s.run_in(&tree, &["close", CID]).ok();
    assert!(s.log().contains("comment.close"));
    assert_eq!(std::fs::read_to_string(tree.join(LOG)).unwrap(), "");
    assert_eq!(s.rows_in(&s.project, &[]), serde_json::json!([]));
}

/// `TICKET_WORKTREE=local`: a checkout with its own database has its own log.
#[test]
fn a_worktree_with_its_own_database_has_its_own_log() {
    if !require_git() {
        return;
    }
    let s = Setup::new();
    git(&s.project, &["add", "-f", ".ticket/config.toml"]);
    commit_all(&s.project, "config");
    let tree = s.world.root().canonicalize().unwrap().join("tree");
    git(
        &s.project,
        &[
            "worktree",
            "add",
            "-q",
            tree.to_str().unwrap(),
            "-b",
            "work",
        ],
    );
    let local = |args: &[&str]| {
        let full = ["doc", "comment"].iter().chain(args).copied();
        s.world.cli(&tree).env("TICKET_WORKTREE", "local").run(full)
    };
    local(&["close", CID]).ok();
    assert!(std::fs::read_to_string(tree.join(LOG))
        .unwrap()
        .contains("comment.close"));
    assert!(!s.log().contains("comment.close"));
}
