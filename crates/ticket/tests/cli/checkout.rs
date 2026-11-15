//! TCK-0134 end-to-end tests through the real binary with REAL git:
//! branch checkouts, stashes and pulls change the mirror under the
//! database.
//!
//! - (a) checking out an older commit after the database moved on pauses
//!   auto-import: an unrelated mutation exits 2 with the pause warning,
//!   nothing is imported, `ticket sync` reports the regressed file, and
//!   checking the newer commit back out clears the pause;
//! - (b) a `git stash` of an uncommitted generation is regressed (the
//!   database keeps the newer state); `stash pop` is clean again;
//! - (c) a pull with an edit and a new ticket directory imports and adopts
//!   on the next unrelated mutation (exit 0);
//! - (d) a pull touching more than `MOVE_AUTO_IMPORT_MAX` tickets pauses;
//!   `ticket sync` imports them deliberately;
//! - (e) `sync --keep-file <path>` is the deliberate rollback;
//! - (f) read commands stay silent after HEAD moved;
//! - (g) a fresh database keeps only the TCK-0102 hint;
//! - (h) a rewritten file whose mtime is not past its generation is never
//!   read (the control for forwarding every mtime).
//!
//! A missing `git` fails the run (`common::require_git`). Git writes
//! mtime = now and the check pass only reads files touched more than two
//! seconds after their generation, so [`Side::git`] forwards every mirror
//! mtime after a tree-rewriting command (`common::mtime::forward`, TCK-9zgt)
//! instead of sleeping between generating a file and git rewriting it. Hermetic
//! (TCK-46ek): each clone lives in its own `common::World` (own HOME,
//! registry and model dir); every binary and git spawn starts from the
//! world's empty env (no `GIT_*` overrides, no identity, no `TICKET_*`)
//! and its CWD is asserted to lie inside that world.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Output;

use assert_cmd::Command;
use serde_json::Value;

const PAUSE: &str = "git HEAD moved since the last `ticket sync`";

/// The scenario: a factory of clones.
struct World;

/// One clone in its own `common::World` (own HOME and registry —
/// shortcodes are unique per registry, so two clones of KITE need two).
/// `root` (canonical) does not exist until the clone or `repo` makes it.
struct Side {
    base: PathBuf,
    root: PathBuf,
    world: common::World,
}

impl World {
    fn new() -> World {
        World
    }

    fn side(&self, name: &str) -> Side {
        let world = common::World::new();
        let base = world.root().canonicalize().unwrap();
        Side {
            root: base.join(name),
            base,
            world,
        }
    }

    /// A repository `<name>` with project KITE, `titles` created, synced
    /// (so `_themes/` is written) and committed.
    fn repo(&self, name: &str, titles: &[&str]) -> (Side, Vec<String>) {
        let side = self.side(name);
        std::fs::create_dir_all(&side.root).unwrap();
        side.git(&["init", "-q"]);
        side.run(&["init", "KITE"], 0);
        std::fs::write(side.root.join(".gitignore"), "/.ticket/\n").unwrap();
        let ids: Vec<String> = titles.iter().map(|title| side.new_ticket(title)).collect();
        side.run(&["sync"], 0);
        side.git(&["add", "-A"]);
        side.git(&["commit", "-q", "-m", "seed"]);
        (side, ids)
    }

    /// Clone `from` as `name` and adopt it (a fresh database + `sync`).
    fn clone_of(&self, from: &Side, name: &str) -> Side {
        let side = self.side(name);
        from.git(&[
            "clone",
            "-q",
            from.root.to_str().unwrap(),
            side.root.to_str().unwrap(),
        ]);
        side.git(&["checkout", "-q", "-B", "main"]);
        side.run(&["init", "KITE"], 0);
        side.run(&["sync"], 0);
        assert_eq!(
            side.git(&["status", "--porcelain"]),
            "",
            "adoption is byte-stable"
        );
        side
    }
}

impl Side {
    /// TCK-4c29: this clone's FTS index equals a rebuild.
    #[track_caller]
    fn assert_fts_consistent(&self) {
        common::assert_fts_consistent_at(&self.root);
    }

    fn ticket(&self) -> Command {
        assert!(
            self.root.starts_with(&self.base),
            "CWD inside the temp world"
        );
        self.world.cli(&self.root).cmd()
    }

    fn run(&self, args: &[&str], code: i32) -> Output {
        self.run_stdin(args, None, code)
    }

    fn run_stdin(&self, args: &[&str], stdin: Option<&str>, code: i32) -> Output {
        let mut cmd = self.ticket();
        cmd.args(args);
        if let Some(stdin) = stdin {
            cmd.write_stdin(stdin);
        }
        let out = cmd.output().expect("ticket runs");
        assert_eq!(
            out.status.code(),
            Some(code),
            "ticket {args:?}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    fn json(&self, args: &[&str], code: i32) -> Value {
        let mut full = vec!["--json"];
        full.extend_from_slice(args);
        serde_json::from_slice(&self.run(&full, code).stdout).expect("json")
    }

    fn new_ticket(&self, title: &str) -> String {
        self.json(&["task", "new", title], 0)["data"]["id"]
            .as_str()
            .expect("id")
            .to_string()
    }

    /// `task <id> update` with a JSON patch; returns the output.
    fn update(&self, id: &str, patch: &str, code: i32) -> Output {
        self.run_stdin(&["task", id, "update"], Some(patch), code)
    }

    fn release(&self, id: &str) -> Value {
        self.json(&["task", id], 0)["data"]["ticket"]["release"].clone()
    }

    fn git(&self, args: &[&str]) -> String {
        let cwd = if self.root.exists() {
            self.root.clone()
        } else {
            self.base.clone()
        };
        assert!(cwd.starts_with(&self.base), "git CWD inside the temp world");
        let out = self
            .world
            .command("git")
            .current_dir(&cwd)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        forward_after(&self.root, args);
        String::from_utf8(out.stdout).unwrap()
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    /// The `ticket.md` of `id` (its one `<id>-*` directory).
    fn ticket_md(&self, id: &str) -> PathBuf {
        let task_dir = self.root.join("docs/tasks");
        let name = std::fs::read_dir(&task_dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .find(|name| name.starts_with(&format!("{id}-")))
            .unwrap_or_else(|| panic!("no directory for {id}"));
        task_dir.join(name).join("ticket.md")
    }

    fn rel(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }
}

/// After a git command that rewrites the work tree, forward the mirror's
/// mtimes past the checkout slack (see the module docs).
fn forward_after(root: &Path, args: &[&str]) {
    if matches!(
        args.first(),
        Some(&("checkout" | "merge" | "pull" | "stash" | "reset"))
    ) {
        common::mtime::forward(&root.join("docs/tasks"));
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

// --- (a) a checkout of an older commit -------------------------------------------

#[test]
fn a_checkout_of_an_older_commit_pauses_and_checking_back_out_clears_it() {
    if !common::require_git() {
        return;
    }
    let world = World::new();
    let (main, ids) = world.repo("main", &["Edited later", "Unrelated"]);
    let (x, y) = (&ids[0], &ids[1]);
    main.git(&["tag", "old"]);
    main.update(x, r#"{"release": 2}"#, 0);
    main.commit("edit x");
    let current = std::fs::read(main.ticket_md(x)).unwrap();
    main.git(&["checkout", "-q", "old"]);
    let old_bytes = std::fs::read(main.ticket_md(x)).unwrap();
    assert_ne!(old_bytes, current);

    // An unrelated mutation: exit 2, the pause warning, nothing imported.
    let out = main.update(y, r#"{"release": 5}"#, 2);
    let err = stderr(&out);
    assert!(err.contains(PAUSE), "{err}");
    assert!(err.contains("(switch: "), "{err}");
    assert!(err.contains("1 regressed"), "{err}");
    assert!(err.contains("auto-import is paused"), "{err}");
    assert_eq!(main.release(x), 2, "the database keeps the newer state");
    assert_eq!(main.release(y), 5, "the mutation itself landed");
    assert_eq!(
        std::fs::read(main.ticket_md(x)).unwrap(),
        old_bytes,
        "never overwritten"
    );

    // `ticket sync` reports the regressed file (exit 2) and lifts the pause.
    let sync = main.json(&["sync"], 2);
    let conflicts = sync["data"]["conflicts"].as_array().unwrap();
    assert_eq!(conflicts.len(), 1, "{sync}");
    assert_eq!(conflicts[0]["path"], main.rel(&main.ticket_md(x)));
    assert_eq!(conflicts[0]["regressed"]["rule"], "generation", "{sync}");
    assert!(
        conflicts[0]["reason"]
            .as_str()
            .unwrap()
            .starts_with("regressed:"),
        "{sync}"
    );
    assert_eq!(main.release(x), 2);
    assert_eq!(std::fs::read(main.ticket_md(x)).unwrap(), old_bytes);

    // Back to the commit the database matches: clean, no pause.
    main.git(&["checkout", "-q", "main"]);
    let out = main.update(y, r#"{"release": 6}"#, 0);
    assert!(!stderr(&out).contains(PAUSE), "{}", stderr(&out));
    main.run(&["sync"], 0);
    assert_eq!(std::fs::read(main.ticket_md(x)).unwrap(), current);
    main.assert_fts_consistent();
}

// --- (b) a stash of an uncommitted generation -------------------------------------

#[test]
fn a_stash_of_an_uncommitted_generation_is_regressed_and_stash_pop_is_clean() {
    if !common::require_git() {
        return;
    }
    let world = World::new();
    let (main, ids) = world.repo("main", &["Stashed"]);
    let x = &ids[0];
    main.update(x, r#"{"release": 3}"#, 0);
    let newer = std::fs::read(main.ticket_md(x)).unwrap();
    main.git(&["stash", "-q"]);
    let older = std::fs::read(main.ticket_md(x)).unwrap();
    assert_ne!(older, newer);

    let out = main.update(x, r#"{"theme": "core"}"#, 2);
    let err = stderr(&out);
    assert!(err.contains("regressed:"), "{err}");
    assert_eq!(main.release(x), 3, "the database keeps the newer state");
    assert_eq!(
        std::fs::read(main.ticket_md(x)).unwrap(),
        older,
        "never overwritten"
    );

    main.git(&["stash", "pop", "-q"]);
    let out = main.update(x, r#"{"release": 4}"#, 0);
    assert!(!stderr(&out).contains("regressed"), "{}", stderr(&out));
    assert!(!stderr(&out).contains(PAUSE), "{}", stderr(&out));
    main.run(&["sync"], 0);
    main.assert_fts_consistent();
}

// --- (c) a pull: imported and adopted on the next mutation ------------------------

#[test]
fn a_pull_imports_and_adopts_on_the_next_unrelated_mutation() {
    if !common::require_git() {
        return;
    }
    let world = World::new();
    let (a, ids) = world.repo("a", &["Edited on a", "Unrelated"]);
    let b = world.clone_of(&a, "b");
    let (x, y) = (&ids[0], &ids[1]);
    a.update(x, r#"{"release": 7}"#, 0);
    let z = a.new_ticket("Created on a");
    a.commit("a: edit x, create z");
    b.git(&["pull", "-q", "--no-rebase", "origin", "main"]);

    let out = b.update(y, r#"{"release": 1}"#, 0);
    let err = stderr(&out);
    assert!(!err.contains(PAUSE), "{err}");
    assert!(err.contains("imported:"), "{err}");
    assert!(err.contains("adopted: ") && err.contains(&z), "{err}");
    assert_eq!(b.release(x), 7);
    assert_eq!(
        b.json(&["task", &z], 0)["data"]["ticket"]["title"],
        "Created on a"
    );
    b.run(&["sync"], 0);
    a.assert_fts_consistent();
    b.assert_fts_consistent();
}

// --- (d) a big pull pauses; sync imports ------------------------------------------

#[test]
fn a_pull_touching_many_tickets_pauses_and_sync_imports_them() {
    if !common::require_git() {
        return;
    }
    let world = World::new();
    // One edited ticket past the cap, plus one bystander the mutation
    // touches (the smallest bulk that pauses: every ticket is two spawns).
    let bulk = ticket::consts::MOVE_AUTO_IMPORT_MAX + 1;
    let titles: Vec<String> = (0..=bulk).map(|n| format!("Bulk {n}")).collect();
    let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
    let (a, ids) = world.repo("a", &titles);
    let b = world.clone_of(&a, "b");
    let (edited, bystander) = (&ids[..bulk], &ids[bulk]);
    for id in edited {
        a.update(id, r#"{"release": 9}"#, 0);
    }
    a.commit("a: bulk edit");
    b.git(&["pull", "-q", "--no-rebase", "origin", "main"]);

    let out = b.update(bystander, r#"{"theme": "core"}"#, 2);
    let err = stderr(&out);
    assert!(err.contains(PAUSE), "{err}");
    assert!(err.contains("(advance: "), "{err}");
    assert!(
        err.contains(&format!("{bulk} files changed, 0 regressed")),
        "{err}"
    );
    assert_eq!(b.release(&edited[0]), Value::Null, "nothing auto-imported");

    let sync = b.json(&["sync"], 0);
    assert_eq!(sync["data"]["counts"]["conflicts"], 0, "{sync}");
    for id in edited {
        assert_eq!(b.release(id), 9);
    }
    let out = b.update(bystander, r#"{"release": 1}"#, 0);
    assert!(!stderr(&out).contains(PAUSE), "{}", stderr(&out));
    a.assert_fts_consistent();
    b.assert_fts_consistent();
}

// --- (e) the deliberate rollback --------------------------------------------------

#[test]
fn keep_file_rolls_back_a_regressed_file() {
    if !common::require_git() {
        return;
    }
    let world = World::new();
    let (main, ids) = world.repo("main", &["Rolled back"]);
    let x = &ids[0];
    main.git(&["tag", "old"]);
    main.update(x, r#"{"release": 2}"#, 0);
    main.commit("edit x");
    main.git(&["checkout", "-q", "old"]);
    let path = main.rel(&main.ticket_md(x));

    let sync = main.json(&["sync"], 2);
    assert_eq!(
        sync["data"]["conflicts"][0]["regressed"]["rule"],
        "generation"
    );
    let out = main.json(&["sync", "--keep-file", &path], 0);
    assert_eq!(out["data"]["counts"]["conflicts"], 0, "{out}");
    assert_eq!(main.release(x), Value::Null, "rolled back to the file");
    let out = main.update(x, r#"{"theme": "core"}"#, 0);
    assert!(!stderr(&out).contains(PAUSE), "{}", stderr(&out));
    main.assert_fts_consistent();
}

// --- (f) reads stay silent --------------------------------------------------------

#[test]
fn read_commands_stay_silent_after_head_moves() {
    if !common::require_git() {
        return;
    }
    let world = World::new();
    let (main, ids) = world.repo("main", &["Listed", "Also listed"]);
    main.git(&["tag", "old"]);
    main.update(&ids[0], r#"{"release": 2}"#, 0);
    main.commit("edit");
    let before = main.run(&["list"], 0);
    let before_json = main.run(&["--json", "list"], 0);
    main.git(&["checkout", "-q", "old"]);
    let after = main.run(&["list"], 0);
    let after_json = main.run(&["--json", "list"], 0);
    assert_eq!(after.stdout, before.stdout);
    assert_eq!(after.stderr, before.stderr);
    assert!(!stderr(&after).contains(PAUSE));
    assert_eq!(after_json.stdout, before_json.stdout);
    main.run(&["task", &ids[0]], 0);
    main.assert_fts_consistent();
}

// --- (g) a fresh database ---------------------------------------------------------

#[test]
fn a_fresh_database_refuses_mutations_until_sync() {
    if !common::require_git() {
        return;
    }
    let world = World::new();
    let (a, ids) = world.repo("a", &["Committed"]);
    let b = world.side("b");
    a.git(&[
        "clone",
        "-q",
        a.root.to_str().unwrap(),
        b.root.to_str().unwrap(),
    ]);
    b.run(&["init", "KITE"], 0);
    let out = b.run(&["list"], 0);
    let err = stderr(&out);
    assert!(
        err.contains("not in the database — run `ticket sync` to adopt"),
        "{err}"
    );
    assert!(!err.contains(PAUSE), "{err}");
    // TCK-gchx: a first mutation on the fresh database refuses (exit 2,
    // nothing written) instead of hiding the committed backlog.
    let out = b.run(&["task", "new", "Fresh"], 2);
    let err = stderr(&out);
    assert!(
        err.contains("run `ticket sync` to adopt it before writing"),
        "{err}"
    );
    let listed = b.json(&["list"], 0);
    assert_eq!(
        listed["data"]["rows"].as_array().unwrap().len(),
        0,
        "{listed}"
    );
    // `ticket sync` adopts; then writes go through.
    b.run(&["sync"], 0);
    let fresh = b.new_ticket("Fresh");
    let listed = b.json(&["list"], 0);
    let rows: Vec<&str> = listed["data"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(rows.len(), 2, "{listed}");
    assert!(
        rows.contains(&fresh.as_str()) && rows.contains(&ids[0].as_str()),
        "{listed}"
    );
    a.assert_fts_consistent();
    b.assert_fts_consistent();
}

// --- (h) candidate selection is mtime-gated ---------------------------------------

/// The control for forwarding every mtime (TCK-9zgt): a file git rewrote
/// but whose mtime is NOT past its generation is never read — the same
/// checkout that pauses in (a) stays silent.
#[test]
fn a_rewritten_file_dated_before_its_generation_is_not_read() {
    if !common::require_git() {
        return;
    }
    let world = World::new();
    let (main, ids) = world.repo("main", &["Edited later", "Unrelated"]);
    let (x, y) = (&ids[0], &ids[1]);
    main.git(&["tag", "old"]);
    main.update(x, r#"{"release": 2}"#, 0);
    main.commit("edit x");
    main.git(&["checkout", "-q", "old"]);
    // Undo `Side::git`'s forwarding for this one file: date it at the epoch.
    std::fs::File::options()
        .write(true)
        .open(main.ticket_md(x))
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();

    let out = main.update(y, r#"{"release": 5}"#, 0);
    let err = stderr(&out);
    assert!(!err.contains(PAUSE), "{err}");
    assert!(!err.contains("regressed"), "{err}");
    assert_eq!(main.release(x), 2, "the old file was never imported");
    main.assert_fts_consistent();
}
