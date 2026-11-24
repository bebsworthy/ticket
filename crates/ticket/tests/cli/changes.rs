//! TCK-sscm through the binary: `ticket changes` with each kind of point, a
//! mark per actor, the errors, the HEAD of a worktree, and that listing
//! writes nothing.

use crate::common;

use std::path::{Path, PathBuf};

use serde_json::Value;

use common::{commit_all, git, require_git, Out, World};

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

    /// A git repository with the mirror (and not the database) committed.
    fn committed() -> Setup {
        let setup = Setup::new();
        git(&setup.project, &["init", "-q", "-b", "main"]);
        std::fs::write(setup.project.join(".gitignore"), "/.ticket/\n").unwrap();
        setup.ticket("Probe");
        commit_all(&setup.project, "one");
        setup
    }

    fn run(&self, actor: &str, args: &[&str]) -> Out {
        self.run_in(&self.project, actor, args)
    }

    fn run_in(&self, cwd: &Path, actor: &str, args: &[&str]) -> Out {
        self.world.cli(cwd).actor(actor).run(args)
    }

    fn ticket(&self, title: &str) -> String {
        let out = self.run("ada", &["--json", "task", "new", title]);
        out.ok().json()["data"]["id"].as_str().unwrap().to_string()
    }

    fn changes(&self, args: &[&str]) -> Value {
        let mut full = vec!["--json", "changes"];
        full.extend_from_slice(args);
        let out = self.run("ada", &full);
        out.ok().json()["data"].clone()
    }
}

#[test]
fn a_mark_is_the_actors_own() {
    let s = Setup::new();
    s.ticket("Probe");
    let out = s.run("ada", &["changes"]);
    assert_eq!(
        out.ok().stdout,
        "changes: no mark yet for ada — `ticket changes --mark` sets one\n"
    );
    s.run("ada", &["changes", "--mark"]).ok();
    let late = s.ticket("Late");
    for _ in 0..2 {
        let out = s.run("ada", &["changes", "--since", "last"]);
        assert!(out.ok().stdout.contains(&late), "{}", out.stdout);
        assert!(out.stdout.contains("for ada\n"), "{}", out.stdout);
    }
    let out = s.run("bob", &["changes"]);
    assert!(
        out.ok().stdout.contains("no mark yet for bob"),
        "{}",
        out.stdout
    );
    // Without an actor there is still one mark.
    let nobody = |args: &[&str]| s.world.cli(&s.project).run(args).ok().stdout.clone();
    nobody(&["changes", "--mark"]);
    assert!(nobody(&["changes"]).contains("nothing changed"));
}

#[test]
fn a_date_and_json() {
    let s = Setup::new();
    let id = s.ticket("Probe");
    let data = s.changes(&["--since", "2020-01-01"]);
    assert_eq!(data["total"], 1);
    assert_eq!(data["created"][0]["id"], id.as_str());
    assert_eq!(data["created"][0]["by"], "ada");
    assert!(data["retitled"].is_null());
    assert_eq!(data["since"]["kind"], "date");
    assert_eq!(data["since"]["at"], "2020-01-01T00:00:00Z");
    assert!(data.get("marked").is_none());
}

#[test]
fn a_commit_is_one_of_the_checkout_the_command_runs_in() {
    if !require_git() {
        return;
    }
    let s = Setup::committed();
    let tree = s.world.root().join("tree");
    git(
        &s.project,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            tree.to_str().unwrap(),
        ],
    );
    let late = s.ticket("Late");
    commit_all(&s.project, "two");
    assert_eq!(s.changes(&["--since", "HEAD"])["total"], 0);
    let data = s.changes(&["--since", "HEAD~1"]);
    assert_eq!(data["created"][0]["id"], late.as_str());
    assert_eq!(data["since"]["commit"].as_str().unwrap().len(), 40);
    // The worktree's HEAD is still the first commit.
    let out = s.run_in(&tree, "ada", &["--json", "changes", "--since", "HEAD"]);
    assert_eq!(out.ok().json()["data"]["created"][0]["id"], late.as_str());
}

#[test]
fn a_bad_point_exits_1_and_marks_nothing() {
    if !require_git() {
        return;
    }
    let outside = Setup::new();
    let out = outside.run("ada", &["changes", "--since", "HEAD"]);
    assert!(
        out.code(1).stderr.contains("is not in a git repository"),
        "{}",
        out.stderr
    );
    let s = Setup::committed();
    for point in ["nope", "2026-99-01", "HEAD~99", "--since=-x"] {
        let flag = match point.strip_prefix("--since=") {
            Some(_) => point.to_string(),
            None => format!("--since={point}"),
        };
        let out = s.run("ada", &["changes", "--mark", &flag]);
        assert!(out.code(1).stderr.contains("give `last`"), "{}", out.stderr);
        assert_eq!(out.stdout, "");
    }
    assert!(s.run("ada", &["changes"]).stdout.contains("no mark yet"));
}

#[test]
fn listing_writes_nothing() {
    if !require_git() {
        return;
    }
    let s = Setup::committed();
    s.run("ada", &["changes", "--mark"]).ok();
    s.ticket("Late");
    let snapshot = || {
        (
            common::api::dump_db_raw(&s.project),
            common::api::dump_mirror_tree(&s.project.join("docs/tasks")),
            git(&s.project, &["status", "--porcelain"]),
        )
    };
    let before = snapshot();
    for point in ["last", "HEAD", "2020-01-01"] {
        assert_ne!(s.changes(&["--since", point])["total"], 0, "{point}");
    }
    assert_eq!(snapshot(), before);
}
