//! TCK-z7vr: the implementation report end to end through the real binary
//! with real git — the commands, the search scope, and the life of
//! `report.md`: no file until a report is written, the first pull imports
//! it, conflicts, git checkouts, adoption, rename, purge and the upgrade of
//! an old database.
//!
//! Hermetic (TCK-46ek): everything runs in `common::World`s.

use crate::common;

use std::path::{Path, PathBuf};

use common::{commit_all, git, owned_dir_in, pull, Out, World};
use serde_json::{json, Value};

use ticket::hashes::doc_hash;

const REPORT: &str = "## Result\nThe zorglub works.\n\n## Decisions\n";
const PAUSE: &str = "git HEAD moved since the last `ticket sync`";

/// One project (a git repository) in its own world.
struct Project {
    world: World,
    root: PathBuf,
}

impl Project {
    fn new() -> Project {
        let world = World::new();
        let root = world.dir("main");
        git(&root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join(".gitignore"), "/.ticket/\n").expect(".gitignore");
        let project = Project { world, root };
        project.run(&["init", "KITE"], 0);
        project
    }

    /// A clone of `from` with its own world and database, adopted by `sync`.
    fn clone_of(from: &Project) -> Project {
        let world = World::new();
        let root = world.dir("clone");
        git(&root, &["init", "-q", "-b", "main"]);
        git(
            &root,
            &["remote", "add", "origin", from.root.to_str().unwrap()],
        );
        assert!(!pull(&root), "the first pull is a fast-forward");
        let clone = Project { world, root };
        clone.run(&["init", "KITE"], 0);
        clone.run(&["sync"], 0);
        assert_eq!(git(&clone.root, &["status", "--porcelain"]), "");
        clone
    }

    fn run(&self, args: &[&str], code: i32) -> Out {
        let out = self.world.cli(&self.root).run(args);
        out.code(code);
        out
    }

    fn pipe(&self, args: &[&str], stdin: &str, code: i32) -> Out {
        let out = self.world.cli(&self.root).stdin(stdin).run(args);
        out.code(code);
        out
    }

    fn data(&self, args: &[&str], code: i32) -> Value {
        let mut full = vec!["--json"];
        full.extend_from_slice(args);
        self.run(&full, code).json()["data"].clone()
    }

    fn ticket(&self, title: &str) -> String {
        self.data(&["task", "new", title], 0)["id"]
            .as_str()
            .expect("id")
            .to_string()
    }

    fn report(&self, id: &str) -> String {
        self.run(&["task", id, "report"], 0).stdout
    }

    fn set_report(&self, id: &str, text: &str) {
        self.pipe(&["task", id, "report", "set"], text, 0);
    }

    fn dir(&self, id: &str) -> PathBuf {
        owned_dir_in(&self.root.join("docs/tasks"), id)
    }

    fn file(&self, id: &str) -> PathBuf {
        self.dir(id).join("report.md")
    }

    fn on_disk(&self, id: &str) -> String {
        std::fs::read_to_string(self.file(id)).expect("report.md")
    }

    /// Git rewrites the work tree; its files' mtimes move past the slack.
    fn checkout(&self, rev: &str) {
        git(&self.root, &["checkout", "-q", rev]);
        common::mtime::forward(&self.root.join("docs/tasks"));
    }

    fn pull(&self) {
        assert!(!pull(&self.root), "no git conflict");
        common::mtime::forward(&self.root.join("docs/tasks"));
    }

    fn rel(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    /// The one conflict `ticket sync` reports: the report's, with `reason`.
    #[track_caller]
    fn one_conflict(&self, id: &str, reason: &str) -> Value {
        let data = self.data(&["sync"], 2);
        let conflicts = data["conflicts"].as_array().expect("conflicts").clone();
        assert_eq!(conflicts.len(), 1, "{data}");
        assert_eq!(
            conflicts[0]["path"],
            json!(format!("{}/report.md", self.rel(&self.dir(id))))
        );
        let got = conflicts[0]["reason"].as_str().expect("reason");
        assert!(got.starts_with(reason), "{got}");
        conflicts[0].clone()
    }

    #[track_caller]
    fn assert_clean(&self) {
        let data = self.data(&["sync"], 0);
        for list in ["conflicts", "imports", "adoptions"] {
            assert_eq!(data[list], json!([]), "{list}: {data}");
        }
        common::assert_fts_consistent_at(&self.root);
    }
}

// --- the commands -----------------------------------------------------------

#[test]
fn the_report_commands_read_write_and_show_the_document() {
    let p = Project::new();
    let id = p.ticket("Reported work");
    let show = p.run(&["task", &id], 0).stdout;
    assert!(!show.contains("## Report"), "{show}");
    let bare = p.data(&["task", &id], 0);
    assert_eq!(bare["ticket"]["report"], json!(""));
    assert_eq!(bare["ticket"]["report_hash"], json!(doc_hash("")));
    assert_eq!(p.report(&id), "");

    let out = p.pipe(&["task", &id, "report", "set"], REPORT, 0);
    assert!(
        out.stdout.starts_with("report: 0 → 4 lines · hash "),
        "{}",
        out.stdout
    );
    assert_eq!(p.report(&id), REPORT);
    p.pipe(&["task", &id, "report", "append"], "## Left out\n", 0);
    p.pipe(
        &["task", &id, "report", "patch"],
        "<<<<<<< SEARCH\nThe zorglub\n=======\nThe smurf\n>>>>>>> REPLACE\n",
        0,
    );
    let text = "## Result\nThe smurf works.\n\n## Decisions\n\n## Left out\n";
    assert_eq!(p.run(&["task", &id, "report", "get"], 0).stdout, text);
    assert_eq!(p.on_disk(&id), text);
    let data = p.data(&["task", &id, "report"], 0);
    assert_eq!(data["target"], json!("report"));
    assert_eq!(data["hash"], json!(doc_hash(text)));
    let show = p.run(&["task", &id], 0).stdout;
    assert!(
        show.contains("## Report summary\n\n6 lines · hash "),
        "{show}"
    );

    // The empty guard is `desc set`'s: nothing is written without the flag.
    for op in ["set", "append", "patch"] {
        p.pipe(&["task", &id, "report", op], "", 1);
    }
    assert_eq!(p.report(&id), text);
    p.pipe(&["task", &id, "report", "set", "--allow-empty"], "", 0);
    assert_eq!(p.report(&id), "");
    p.assert_clean();
}

#[test]
fn the_template_is_a_ready_to_paste_report_set() {
    let p = Project::new();
    let id = p.ticket("Reported work");
    let suffix = id.strip_prefix("KITE-").unwrap();
    let out = p.run(&["task", &id, "report", "template"], 0);
    assert_eq!(out.stdout, ticket::render::report_template(&id));
    // The id is the canonical one, whatever its spelling.
    let spelled = format!("kite-{suffix}");
    assert_eq!(
        p.run(&["task", &spelled, "report", "template"], 0).stdout,
        out.stdout
    );
    let data = p.data(&["task", &id, "report", "template"], 0);
    assert_eq!(
        data,
        json!({"ticket": id, "template": ticket::render::REPORT_TEMPLATE_BODY})
    );

    // The body is a valid report as it stands.
    let body = ticket::render::REPORT_TEMPLATE_BODY;
    p.set_report(&id, body);
    assert_eq!(p.report(&id), body);

    p.run(&["task", "KITE-zzzz", "report", "template"], 1);
}

/// TCK-3ejs: a status change into `done` without a report prints one stderr
/// line, in both modes, and changes nothing else.
#[test]
fn done_without_a_report_prints_a_hint() {
    let p = Project::new();
    let hint = |id: &str| {
        format!("hint: {id} is done without a report: ticket task {id} report template\n")
    };
    let stderr = |id: &str, tail: &[&str], stdin: &str| {
        let args = [&["task", id], tail].concat();
        p.pipe(&args, stdin, 0).stderr
    };
    let (moved, updated) = (p.ticket("Moved"), p.ticket("Updated"));
    assert_eq!(stderr(&moved, &["move", "done"], ""), hint(&moved));
    let patch = r#"{"status":"done"}"#;
    assert_eq!(stderr(&updated, &["update"], patch), hint(&updated));
    // Already done; a change that is not into done.
    assert_eq!(stderr(&moved, &["move", "done"], ""), "");
    assert_eq!(stderr(&updated, &["update"], patch), "");
    assert_eq!(stderr(&updated, &["update"], r#"{"title":"Renamed"}"#), "");
    assert_eq!(stderr(&moved, &["move", "canceled"], ""), "");
    assert_eq!(stderr(&moved, &["move", "backlog"], ""), "");

    // `--json`: the line is on stderr, and the payload is silent.
    let args = [
        "--json", "task", &moved, "move", "done", "--reason", "shipped",
    ];
    let out = p.run(&args, 0);
    assert_eq!(out.stderr, hint(&moved));
    let data = &out.json()["data"];
    assert!(data.get("warnings").is_none() && data.get("notes").is_none());
    assert!(!out.stdout.contains("report template"), "{}", out.stdout);

    // With a report there is nothing to say; a spec is not one.
    for (document, silent) in [("report", true), ("spec", false)] {
        let id = p.ticket("Written");
        p.pipe(&["task", &id, document, "set"], "It works.\n", 0);
        let expected = if silent { String::new() } else { hint(&id) };
        assert_eq!(stderr(&id, &["move", "done"], ""), expected, "{document}");
    }
    // After the advisory lines (the parent-status rule).
    let parent = p.ticket("Parent");
    let args = ["task", "new", "Child", "--parent", &parent];
    let child = p.data(&args, 0)["id"].as_str().expect("id").to_string();
    let err = stderr(&child, &["move", "done"], "");
    assert!(err.starts_with("note: "), "{err}");
    assert!(err.ends_with(&hint(&child)), "{err}");
}

#[test]
fn a_deleted_ticket_keeps_its_report_readable_and_refuses_writes() {
    let p = Project::new();
    let id = p.ticket("Reported work");
    p.set_report(&id, REPORT);
    p.run(&["task", &id, "delete"], 0);
    assert_eq!(p.report(&id), REPORT);
    let block = "<<<<<<< SEARCH\nworks\n=======\nruns\n>>>>>>> REPLACE\n";
    for (op, input) in [("set", "More.\n"), ("append", "More.\n"), ("patch", block)] {
        let out = p.pipe(&["task", &id, "report", op], input, 1);
        assert!(out.stderr.contains("deleted"), "{}", out.stderr);
    }
    p.run(&["task", &id, "restore"], 0);
    assert_eq!(p.report(&id), REPORT);
    assert_eq!(p.on_disk(&id), REPORT);
    p.assert_clean();
}

#[test]
fn a_report_is_found_by_its_scope_and_column() {
    let p = Project::new();
    let reported = p.ticket("First");
    let described = p.ticket("Second");
    p.set_report(&reported, "The flumph converges.\n");
    p.pipe(&["task", &described, "desc", "set"], "A flumph.\n", 0);
    let hits = |args: &[&str]| -> Vec<String> {
        let data = p.data(args, 0);
        data.as_array()
            .unwrap_or_else(|| panic!("hits: {data}"))
            .iter()
            .map(|hit| hit["id"].as_str().expect("id").to_string())
            .collect()
    };
    assert_eq!(hits(&["search", "flumph"]).len(), 2);
    for args in [
        vec!["search", "flumph", "--scope", "report"],
        vec!["search", "report:flumph"],
    ] {
        assert_eq!(hits(&args), vec![reported.clone()], "{args:?}");
    }
    assert_eq!(hits(&["search", "flumph", "--scope", "desc"]), [described]);
    p.pipe(&["task", &reported, "report", "set"], "Gone.\n", 0);
    assert!(hits(&["search", "flumph", "--scope", "report"]).is_empty());
}

// --- the file -----------------------------------------------------------------

#[test]
fn no_command_creates_the_file_before_there_is_a_report() {
    let p = Project::new();
    let id = p.ticket("Not reported");
    p.run(&["task", &id, "move", "doing"], 0);
    p.pipe(&["task", &id, "spec", "set"], "Plan.\n", 0);
    p.run(&["sync"], 0);
    p.run(&["sync", "--repair"], 0);
    assert!(!p.file(&id).exists());
    // A whole directory is recreated without one, too.
    std::fs::remove_dir_all(p.dir(&id)).expect("rm");
    p.run(&["sync", "--repair"], 0);
    assert!(p.dir(&id).join("spec.md").is_file());
    assert!(!p.file(&id).exists());
    p.assert_clean();

    // Written, then emptied: the file stays, empty.
    p.set_report(&id, REPORT);
    assert_eq!(p.on_disk(&id), REPORT);
    p.pipe(&["task", &id, "report", "set", "--allow-empty"], "", 0);
    assert_eq!(p.on_disk(&id), "");
    p.assert_clean();
    std::fs::remove_dir_all(p.dir(&id)).expect("rm");
    p.run(&["sync", "--repair"], 0);
    p.assert_clean();
}

#[test]
fn the_first_report_reaches_the_other_clone_by_pull_and_sync() {
    if !common::require_git() {
        return;
    }
    let a = Project::new();
    let id = a.ticket("Reported work");
    a.run(&["sync"], 0);
    commit_all(&a.root, "seed");
    let b = Project::clone_of(&a);
    assert!(!b.file(&id).exists());

    a.set_report(&id, REPORT);
    commit_all(&a.root, "report");
    b.pull();
    let data = b.data(&["sync"], 0);
    assert_eq!(data["conflicts"], json!([]), "{data}");
    assert_eq!(b.report(&id), REPORT);
    assert_eq!(
        git(&b.root, &["status", "--porcelain"]),
        "",
        "no byte moved"
    );
    b.assert_clean();

    // Edited and emptied there, it comes back the same way.
    git(
        &a.root,
        &["remote", "add", "origin", b.root.to_str().unwrap()],
    );
    for text in ["## Result\nBetter.\n", ""] {
        b.pipe(&["task", &id, "report", "set", "--allow-empty"], text, 0);
        commit_all(&b.root, "edited");
        a.pull();
        a.run(&["sync"], 0);
        assert_eq!(a.report(&id), text);
        assert_eq!(a.on_disk(&id), text);
        a.assert_clean();
    }
}

/// The same pull, imported by an ordinary command instead of `sync`.
#[test]
fn a_pulled_first_report_imports_on_the_next_command() {
    if !common::require_git() {
        return;
    }
    let a = Project::new();
    let (id, other) = (a.ticket("Reported work"), a.ticket("Unrelated"));
    a.run(&["sync"], 0);
    commit_all(&a.root, "seed");
    let b = Project::clone_of(&a);
    a.set_report(&id, REPORT);
    commit_all(&a.root, "report");
    b.pull();
    b.pipe(&["task", &other, "update"], r#"{"release":3}"#, 0);
    assert_eq!(b.report(&id), REPORT);
    b.assert_clean();
}

#[test]
fn a_report_in_an_adopted_directory_comes_with_the_ticket() {
    if !common::require_git() {
        return;
    }
    let a = Project::new();
    let reported = a.ticket("Reported work");
    let bare = a.ticket("Not reported");
    a.set_report(&reported, REPORT);
    a.run(&["sync"], 0);
    commit_all(&a.root, "seed");
    let b = Project::clone_of(&a);
    assert_eq!(b.report(&reported), REPORT);
    let (left, right) = (
        a.data(&["task", &reported], 0),
        b.data(&["task", &reported], 0),
    );
    assert_eq!(left["ticket"]["revision"], right["ticket"]["revision"]);
    assert!(!b.file(&bare).exists());
    b.assert_clean();
}

#[test]
fn a_hand_edit_imports_and_both_sides_changed_conflicts() {
    let p = Project::new();
    let id = p.ticket("Reported work");
    p.set_report(&id, REPORT);
    std::fs::write(p.file(&id), "Edited by hand.\n").unwrap();
    let data = p.data(&["sync"], 0);
    assert_eq!(data["imports"][0]["report_new_lines"], json!(1), "{data}");
    assert_eq!(p.report(&id), "Edited by hand.\n");

    // The database moves while the edited file is on disk.
    std::fs::write(p.file(&id), "Again by hand.\n").unwrap();
    db(&p)
        .execute("UPDATE tickets SET revision = 'ffffffffffffffff'", [])
        .expect("moved");
    p.one_conflict(&id, "both sides changed since the last generation");
    assert_eq!(p.on_disk(&id), "Again by hand.\n", "never overwritten");
    let key = format!("{id}:report.md");
    p.run(&["sync", "--keep-file", &key], 0);
    assert_eq!(p.report(&id), "Again by hand.\n");
    p.assert_clean();
}

/// With no record of an earlier file only an EMPTY report takes a file in:
/// a written one conflicts instead of being replaced.
#[test]
fn an_unrecorded_file_never_replaces_a_written_report() {
    let p = Project::new();
    let id = p.ticket("Reported work");
    p.set_report(&id, REPORT);
    db(&p)
        .execute("DELETE FROM mirror_state WHERE path LIKE '%/report.md'", [])
        .expect("forget");
    std::fs::write(p.file(&id), "Somebody else's.\n").unwrap();
    p.one_conflict(&id, "no recorded generation state for this file");
    assert_eq!(p.report(&id), REPORT);
    let key = format!("{id}:report.md");
    p.run(&["sync", "--keep-db", &key], 0);
    assert_eq!(p.on_disk(&id), REPORT);
    p.assert_clean();
}

#[test]
fn a_deleted_file_conflicts_until_keep_db() {
    let p = Project::new();
    let id = p.ticket("Reported work");
    p.set_report(&id, REPORT);
    std::fs::remove_file(p.file(&id)).unwrap();
    p.one_conflict(&id, "deleted while its generated hash is recorded");
    p.run(&["task", &id, "move", "doing"], 2);
    p.run(&["sync", "--repair"], 2);
    assert!(!p.file(&id).exists(), "never resurrected");
    let key = format!("{id}:report.md");
    p.run(&["sync", "--keep-db", &key], 0);
    assert_eq!(p.on_disk(&id), REPORT);
    p.assert_clean();
}

#[test]
fn an_earlier_version_put_back_is_regressed_not_imported() {
    let p = Project::new();
    let id = p.ticket("Reported work");
    p.set_report(&id, "First.\n");
    p.set_report(&id, "Second.\n");
    std::fs::write(p.file(&id), "First.\n").unwrap();
    let conflict = p.one_conflict(&id, "regressed:");
    assert_eq!(conflict["regressed"]["rule"], json!("generation"));
    assert_eq!(p.report(&id), "Second.\n");
    let key = format!("{id}:report.md");
    p.run(&["sync", "--keep-db", &key], 0);
    assert_eq!(p.on_disk(&id), "Second.\n");
    p.assert_clean();
}

#[test]
fn a_rename_takes_the_file_along() {
    let p = Project::new();
    let id = p.ticket("Reported work");
    p.set_report(&id, REPORT);
    let before = p.dir(&id);
    p.pipe(&["task", &id, "update"], r#"{"title":"New name"}"#, 0);
    assert!(!before.exists());
    assert_eq!(p.on_disk(&id), REPORT);
    p.assert_clean();
}

#[test]
fn a_purge_removes_the_file_and_keep_file_brings_a_purged_report_back() {
    if !common::require_git() {
        return;
    }
    let a = Project::new();
    let id = a.ticket("Reported work");
    a.set_report(&id, REPORT);
    a.run(&["sync"], 0);
    commit_all(&a.root, "seed");
    let b = Project::clone_of(&a);

    let gone = a.dir(&id);
    a.run(&["task", &id, "delete", "--purge", "--yes-purge"], 0);
    assert!(!gone.exists());
    commit_all(&a.root, "purge");

    // B has an edit the purge has never seen: kept, and restored whole.
    std::fs::write(b.file(&id), "Edited by hand.\n").unwrap();
    git(&b.root, &["fetch", "-q", "origin"]);
    git(
        &b.root,
        &["checkout", "origin/main", "--", "docs/tasks/_purged.log"],
    );
    let data = b.data(&["sync"], 2);
    assert!(data.to_string().contains("purged on "), "{data}");
    assert_eq!(b.on_disk(&id), "Edited by hand.\n");
    let key = format!("{id}:ticket.md");
    b.run(&["sync", "--keep-file", &key], 0);
    assert_eq!(b.report(&id), "Edited by hand.\n");
    b.assert_clean();
}

/// An asset that happens to be called `report.md` is an asset.
#[test]
fn an_asset_called_report_md_is_not_the_report() {
    let p = Project::new();
    let id = p.ticket("Reported work");
    let source = p.world.root().join("report.md");
    std::fs::write(&source, "An attachment.\n").unwrap();
    p.run(&["task", &id, "asset", "add", source.to_str().unwrap()], 0);
    p.assert_clean();
    assert!(!p.file(&id).exists());
    assert_eq!(p.report(&id), "");
    p.set_report(&id, REPORT);
    p.assert_clean();
    // The first pulled report imports beside it as well.
    db(&p)
        .execute_batch(
            "DELETE FROM mirror_state WHERE path LIKE '%/report.md' AND path NOT LIKE '%/assets/%';",
        )
        .expect("forget");
    std::fs::write(p.file(&id), "Theirs.\n").unwrap();
    p.one_conflict(&id, "no recorded generation state for this file");
}

// --- git moves ------------------------------------------------------------------

/// A branch with a report, left and come back to: the report's absence
/// pauses, nothing is imported or deleted, and back on the branch every
/// file is clean.
#[test]
fn a_branch_switch_and_back_leaves_every_file_clean() {
    if !common::require_git() {
        return;
    }
    let p = Project::new();
    let (id, other) = (p.ticket("Reported work"), p.ticket("Unrelated"));
    p.run(&["sync"], 0);
    commit_all(&p.root, "seed");
    git(&p.root, &["checkout", "-q", "-b", "work"]);
    p.set_report(&id, REPORT);
    p.run(&["sync"], 0);
    commit_all(&p.root, "report");

    // Back without touching anything in between.
    p.checkout("main");
    assert!(!p.file(&id).exists());
    p.checkout("work");
    p.assert_clean();
    assert_eq!(git(&p.root, &["status", "--porcelain"]), "");

    // And with a command run on the other branch.
    p.checkout("main");
    let out = p.pipe(&["task", &other, "update"], r#"{"release":5}"#, 2);
    assert!(out.stderr.contains(PAUSE), "{}", out.stderr);
    assert!(!p.file(&id).exists(), "nothing written into main");
    assert_eq!(p.report(&id), REPORT, "the database keeps it");
    p.checkout("work");
    p.pipe(&["task", &other, "update"], r#"{"release":6}"#, 0);
    assert_eq!(p.on_disk(&id), REPORT);
    p.assert_clean();
}

/// Only `report.md` differs between two commits: it disappearing, and one
/// we never wrote appearing, are both seen as a git move.
#[test]
fn a_git_move_of_report_md_alone_pauses() {
    if !common::require_git() {
        return;
    }
    let p = Project::new();
    let (id, other) = (p.ticket("Reported work"), p.ticket("Unrelated"));
    p.set_report(&id, REPORT);
    p.run(&["sync"], 0);
    commit_all(&p.root, "with");
    git(&p.root, &["rm", "-q", &p.rel(&p.file(&id))]);
    git(&p.root, &["commit", "-q", "-m", "without"]);
    git(&p.root, &["tag", "without"]);
    git(&p.root, &["reset", "-q", "--hard", "HEAD~1"]);
    common::mtime::forward(&p.root.join("docs/tasks"));
    p.assert_clean();

    p.checkout("without");
    let out = p.pipe(&["task", &id, "update"], r#"{"release":5}"#, 2);
    assert!(out.stderr.contains(PAUSE), "{}", out.stderr);
    assert!(!p.file(&id).exists());
    git(&p.root, &["checkout", "-q", "--", "."]);
    p.checkout("main");
    p.run(&["sync"], 0);
    assert_eq!(p.on_disk(&id), REPORT);

    // A file that is not recorded: a switch to a branch that has one, by
    // somebody else, for a ticket whose report is empty here.
    git(&p.root, &["checkout", "-q", "-b", "theirs"]);
    let theirs = p.file(&other);
    std::fs::write(&theirs, "Theirs.\n").unwrap();
    commit_all(&p.root, "theirs");
    git(&p.root, &["checkout", "-q", "main"]);
    common::mtime::forward(&p.root.join("docs/tasks"));
    p.run(&["sync"], 0);
    assert_eq!(p.report(&other), "", "gone before any command saw it");
    p.checkout("theirs");
    let out = p.pipe(&["task", &id, "update"], r#"{"release":7}"#, 2);
    assert!(out.stderr.contains(PAUSE), "{}", out.stderr);
    // Nor does a write to the ticket itself.
    p.pipe(&["task", &other, "update"], r#"{"release":7}"#, 2);
    assert_eq!(p.report(&other), "", "a switch never imports by itself");
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "Theirs.\n");
    p.checkout("main");
    assert!(!theirs.exists());
    p.assert_clean();
    assert_eq!(p.report(&other), "");
}

// --- comments on the report (TCK-5mw7) ---------------------------------------------

/// `comment add` on the report; the new id.
fn comment(p: &Project, id: &str, from: &str, to: &str, text: &str) -> String {
    let args = [
        "task", id, "comment", "add", "--target", "report", "--from", from, "--to", to,
    ];
    let out = p.pipe(&args, text, 0);
    out.stdout.lines().next().expect("id").to_string()
}

fn comments(p: &Project, id: &str, args: &[&str]) -> Vec<Value> {
    let mut full = vec!["task", id, "comment", "list"];
    full.extend_from_slice(args);
    let rows = p.data(&full, 0)["rows"].clone();
    rows.as_array().expect("rows").clone()
}

#[test]
fn a_report_comment_is_labelled_report_everywhere() {
    let p = Project::new();
    let id = p.ticket("Reported work");
    // Nothing to anchor to before there is a report.
    p.pipe(
        &[
            "task", &id, "comment", "add", "--target", "report", "--from", "L1-C1", "--to", "L1-C2",
        ],
        "x",
        1,
    );
    p.pipe(&["task", &id, "spec", "set"], "The zorglub.\n", 0);
    p.set_report(&id, REPORT);
    let before = p.data(&["task", &id], 0)["ticket"]["revision"].clone();
    let on_report = comment(&p, &id, "L2-C5", "L2-C12", "which gargle?");
    let spec_args = [
        "task", &id, "comment", "add", "--target", "spec", "--from", "L1-C5", "--to", "L1-C12",
    ];
    let on_spec = p
        .pipe(&spec_args, "a spec remark", 0)
        .stdout
        .lines()
        .next()
        .unwrap()
        .to_string();
    let data = p.data(&["task", &id], 0);
    assert_eq!(data["ticket"]["revision"], before, "comments move no hash");
    let row = data["comments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(on_report))
        .expect("the report comment")
        .clone();
    assert_eq!(row["target"], json!("report"));
    assert_eq!(row["src_text"], json!("zorglub"));
    assert_eq!(row["target_revision"], json!(doc_hash(REPORT)));
    assert_eq!(row["drifted"], json!(false));

    // The sections come in the documents' order.
    let show = p.run(&["task", &id], 0).stdout;
    let spec_at = show.find("## Comments on spec").expect("spec section");
    let report_at = show.find("## Comments on report").expect("report section");
    assert!(spec_at < report_at, "{show}");
    let brief = p.run(&["task", &id, "brief"], 0).stdout;
    let plain = brief.find("## Open comments\n").expect("brief section");
    let labelled = brief
        .find("## Open comments on report\n")
        .expect("brief report section");
    let (spec, report) = (
        brief.find("a spec remark").unwrap(),
        brief.find("which gargle?").unwrap(),
    );
    assert!(
        plain < spec && spec < labelled && labelled < report,
        "{brief}"
    );
    let table = p.run(&["task", &id, "comment", "list"], 0).stdout;
    assert!(
        table.contains(&format!("| {on_report} | report | L2-C5 → L2-C12 | open |")),
        "{table}"
    );
    let ids = |args: &[&str]| -> Vec<String> {
        comments(&p, &id, args)
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(ids(&["--target", "report"]), [on_report.as_str()]);
    assert_eq!(ids(&["--target", "spec"]), [on_spec]);
    assert!(ids(&["--target", "desc"]).is_empty());
    let found = p.run(&["search", "gargle"], 0).stdout;
    assert!(found.contains("comment: "), "{found}");

    let closed = p.run(&["task", &id, "comment", "close", &on_report], 0);
    assert_eq!(
        closed.stdout.trim_end(),
        format!("{on_report} closed (report @L2-C5→L2-C12)")
    );
    let show = p.run(&["task", &id], 0).stdout;
    assert!(
        show.contains(&format!("closed comments on report: 1 ({on_report})")),
        "{show}"
    );
    assert!(show.contains("open comments: 1"), "{show}");
    p.run(&["task", &id, "comment", "remove", &on_report], 0);
    assert!(ids(&["--target", "report"]).is_empty());
    assert_eq!(ids(&["--target", "report", "--all"]), [on_report]);
    p.assert_clean();
}

#[test]
fn every_way_to_change_the_report_re_anchors_its_comments() {
    let p = Project::new();
    let id = p.ticket("Reported work");
    p.set_report(&id, REPORT);
    let cid = comment(&p, &id, "L2-C5", "L2-C12", "why?");
    let from = |p: &Project| -> String {
        let rows = comments(p, &id, &["--target", "report"]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], json!(cid));
        assert_eq!(rows[0]["drifted"], json!(false), "{rows:?}");
        rows[0]["from"].as_str().unwrap().to_string()
    };
    let out = p.pipe(&["task", &id, "report", "append"], "More.\n", 0);
    assert!(
        out.stdout
            .contains("comments: 1 re-anchored (0 fuzzy), 0 drifted"),
        "{}",
        out.stdout
    );
    assert_eq!(from(&p), "L2-C5");
    p.pipe(
        &["task", &id, "report", "patch"],
        "<<<<<<< SEARCH\n## Result\n=======\n# Top\n\n## Result\n>>>>>>> REPLACE\n",
        0,
    );
    assert_eq!(from(&p), "L4-C5");
    // A hand edit of report.md, by the import pass.
    std::fs::write(p.file(&id), format!("One.\n\n{}", p.on_disk(&id))).unwrap();
    common::mtime::forward(&p.root.join("docs/tasks"));
    p.run(&["sync"], 0);
    assert_eq!(from(&p), "L6-C5");
    p.set_report(&id, REPORT);
    assert_eq!(from(&p), "L2-C5");
    // Not on the report: untouched.
    p.pipe(&["task", &id, "spec", "set"], "zorglub\n", 0);
    assert_eq!(from(&p), "L2-C5");
    // Delete and restore, then a drift.
    p.run(&["task", &id, "delete"], 0);
    p.run(&["task", &id, "restore"], 0);
    assert_eq!(from(&p), "L2-C5");
    let out = p.pipe(&["task", &id, "report", "set"], "Gone.\n", 0);
    assert!(out.stdout.contains("0 re-anchored"), "{}", out.stdout);
    let rows = comments(&p, &id, &["--target", "report"]);
    assert_eq!(rows[0]["drifted"], json!(true));
    assert_eq!(rows[0]["target_revision"], json!(doc_hash(REPORT)));
    let show = p.run(&["task", &id], 0).stdout;
    assert!(
        show.contains("## Comments on report\n\n(drifted · @"),
        "{show}"
    );
    p.assert_clean();
}

#[test]
fn a_fresh_clone_has_the_comment_on_the_report() {
    if !common::require_git() {
        return;
    }
    let a = Project::new();
    let id = a.ticket("Reported work");
    a.set_report(&id, REPORT);
    let cid = comment(&a, &id, "L2-C5", "L2-C12", "why?");
    // The report moved since: the clone anchors to the one it adopts.
    a.set_report(&id, &format!("Intro.\n\n{REPORT}"));
    a.run(&["sync"], 0);
    commit_all(&a.root, "report and comment");
    let b = Project::clone_of(&a);
    let (mine, theirs) = (comments(&a, &id, &[]), comments(&b, &id, &[]));
    assert_eq!(theirs, mine);
    assert_eq!(theirs[0]["id"], json!(cid));
    assert_eq!(theirs[0]["target"], json!("report"));
    assert_eq!(theirs[0]["from"], json!("L4-C5"));
    b.assert_clean();
    b.run(&["task", &id, "delete", "--purge", "--yes-purge"], 0);
    common::assert_fts_consistent_at(&b.root);
}

// --- upgrade ----------------------------------------------------------------------

/// A database from before the report opens with every revision it had, and
/// its mirror stays byte for byte the same.
#[test]
fn an_upgraded_database_keeps_every_revision_and_file() {
    let p = Project::new();
    let id = p.ticket("Old work");
    p.pipe(&["task", &id, "desc", "set"], "Described.\n", 0);
    p.pipe(&["task", &id, "spec", "set"], "Planned.\n", 0);
    p.run(&["task", &id, "move", "doing"], 0);
    p.run(&["sync"], 0);
    let before = p.data(&["task", &id], 0)["ticket"]["revision"].clone();
    let ticket_md = std::fs::read(p.dir(&id).join("ticket.md")).unwrap();

    common::rebuild_at_version(&p.root, 26);
    let after = p.data(&["task", &id], 0);
    assert_eq!(after["ticket"]["revision"], before);
    assert_eq!(after["ticket"]["report"], json!(""));
    assert_eq!(after["ticket"]["report_hash"], json!(doc_hash("")));
    p.assert_clean();
    assert_eq!(
        std::fs::read(p.dir(&id).join("ticket.md")).unwrap(),
        ticket_md
    );
    // And it is the revision the formula still gives: a no-op write keeps it.
    p.pipe(&["task", &id, "spec", "set"], "Planned.\n", 0);
    assert_eq!(p.data(&["task", &id], 0)["ticket"]["revision"], before);
    p.set_report(&id, REPORT);
    assert_ne!(p.data(&["task", &id], 0)["ticket"]["revision"], before);
    p.assert_clean();
}

fn db(p: &Project) -> rusqlite::Connection {
    rusqlite::Connection::open(p.root.join(".ticket/ticket.db")).expect("open db")
}
