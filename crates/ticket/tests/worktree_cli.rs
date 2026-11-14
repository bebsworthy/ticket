//! TCK-0104 end-to-end tests through the real binary with REAL
//! `git worktree add`: a linked worktree resolves to the main checkout's
//! project (database, task dir, mirror renames — plain renames since
//! TCK-0136, serialized across worktrees), nested worktrees under
//! `.claude/worktrees/` included; a worktree whose config declares a
//! different shortcode stays its own project; `TICKET_WORKTREE=local`
//! restores the per-worktree database; a submodule-style `.git` file does
//! not redirect; a bypassed per-worktree database with tickets prints one
//! stderr note per process; `--project` / `TICKET_PROJECT` are untouched.
//!
//! Every test skips (with a message on stderr) when `git` is not on PATH.
//! Hermeticity: HOME, registry and model cache are temp; every binary
//! invocation runs with its CWD inside the temp world (asserted), and git
//! runs with the inherited `GIT_*` repository overrides removed so it can
//! only ever touch the temp repositories.

use std::path::{Path, PathBuf};
use std::process::Output;

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

const NOTE: &str = "note: ignoring this git worktree's own database";

fn git_available() -> bool {
    std::process::Command::new("git")
        .arg("--version")
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

/// Skip the calling test when git is missing (these tests need a real
/// `git worktree add`; the fabricated-layout coverage in `worktree.rs`
/// runs everywhere).
macro_rules! require_git {
    () => {
        if !git_available() {
            eprintln!("skipping: `git` not found on PATH — TCK-0104 worktree CLI test needs it");
            return;
        }
    };
}

struct World {
    _tmp: TempDir,
    base: PathBuf,
    home: PathBuf,
    /// TCK-0128: the main checkout's committed seed ticket id (random).
    seed: std::cell::RefCell<String>,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let home = base.join("home");
        std::fs::create_dir_all(&home).unwrap();
        World {
            _tmp: tmp,
            base,
            home,
            seed: std::cell::RefCell::new(String::new()),
        }
    }

    /// The committed seed ticket's id (set by [`World::main_checkout`]).
    fn seed(&self) -> String {
        self.seed.borrow().clone()
    }

    fn ticket(&self, cwd: &Path) -> Command {
        assert!(
            cwd.starts_with(&self.base),
            "binary CWD must stay inside the temp world: {}",
            cwd.display()
        );
        let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
        cmd.current_dir(cwd)
            .env("HOME", &self.home)
            .env("TICKET_REGISTRY", self.base.join("projects.toml"))
            .env("TICKET_EMBED_MODELS_DIR", self.home.join("models"))
            .env_remove("TICKET_PROJECT")
            .env_remove("TICKET_WORKTREE")
            .env_remove("TICKET_TEST_POISON_MIRROR")
            .env_remove("RUST_LOG");
        cmd
    }

    fn git(&self, cwd: &Path, args: &[&str]) -> String {
        assert!(
            cwd.starts_with(&self.base),
            "git CWD outside the temp world"
        );
        let out = std::process::Command::new("git")
            .current_dir(cwd)
            .env("HOME", &self.home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_OBJECT_DIRECTORY")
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
        String::from_utf8(out.stdout).unwrap()
    }

    /// A main checkout `<base>/main` with project KITE, one committed
    /// ticket ([`World::seed`]) and the database gitignored — the dogfood
    /// shape.
    fn main_checkout(&self) -> PathBuf {
        let main = self.base.join("main");
        std::fs::create_dir_all(&main).unwrap();
        self.git(&main, &["init", "-q"]);
        self.ticket(&main).args(["init", "KITE"]).assert().code(0);
        std::fs::write(
            main.join(".gitignore"),
            ".ticket/ticket.db*\n.ticket/lost+found/\n",
        )
        .unwrap();
        let id = self.new_ticket(&main, "Seed ticket", &[]);
        assert!(ticket::ids::is_hash_id("KITE", &id), "{id}");
        *self.seed.borrow_mut() = id;
        self.git(&main, &["add", "-A"]);
        self.git(&main, &["commit", "-q", "-m", "seed"]);
        main
    }

    fn add_worktree(&self, main: &Path, path: &Path, branch: &str) -> PathBuf {
        self.git(
            main,
            &[
                "worktree",
                "add",
                "-q",
                path.to_str().unwrap(),
                "-b",
                branch,
            ],
        );
        path.canonicalize().unwrap()
    }

    fn run(&self, cwd: &Path, args: &[&str], env: &[(&str, &str)], code: i32) -> Output {
        let mut cmd = self.ticket(cwd);
        for (key, value) in env {
            cmd.env(key, value);
        }
        cmd.args(args).assert().code(code).get_output().clone()
    }

    /// `task new` → the new id (first stdout line's leading token).
    fn new_ticket(&self, cwd: &Path, title: &str, env: &[(&str, &str)]) -> String {
        let out = self.run(cwd, &["--json", "task", "new", title], env, 0);
        let json: Value = serde_json::from_slice(&out.stdout).unwrap();
        json["data"]["id"].as_str().expect("data.id").to_string()
    }

    fn project_show(&self, cwd: &Path, args: &[&str]) -> Value {
        let mut full = vec!["--json"];
        full.extend_from_slice(args);
        full.extend_from_slice(&["project", "show"]);
        let out = self.run(cwd, &full, &[], 0);
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["data"].clone()
    }
}

/// The `<ID>-*` directories under `task_dir`.
fn dirs_for(task_dir: &Path, id: &str) -> Vec<String> {
    let prefix = format!("{id}-");
    let mut names: Vec<String> = std::fs::read_dir(task_dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with(&prefix))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn sibling_worktree_writes_land_in_the_main_checkout() {
    require_git!();
    let w = World::new();
    let main = w.main_checkout();
    let wt = w.add_worktree(&main, &w.base.join("wt"), "feature");
    assert!(
        wt.join(".ticket/config.toml").is_file(),
        "config is committed"
    );
    let sub = wt.join("docs");

    let id = w.new_ticket(&sub, "From the worktree", &[]);
    assert!(ticket::ids::is_hash_id("KITE", &id) && id != w.seed());
    assert_eq!(dirs_for(&main.join("docs/tasks"), &id).len(), 1);
    assert!(dirs_for(&wt.join("docs/tasks"), &id).is_empty());
    assert!(!wt.join(".ticket/ticket.db").exists(), "no per-worktree DB");
    assert_eq!(w.git(&wt, &["status", "--porcelain"]), "", "W untouched");

    // The main checkout sees it (same database).
    w.run(&main, &["task", &id], &[], 0);

    // project show --json names the redirect (additive field).
    let show = w.project_show(&sub, &[]);
    assert_eq!(show["path"].as_str(), Some(main.to_str().unwrap()));
    assert_eq!(
        show["resolved_from_worktree"].as_str(),
        Some(wt.to_str().unwrap())
    );
    // …and only then.
    assert!(w
        .project_show(&main, &[])
        .get("resolved_from_worktree")
        .is_none());

    // Mirror renames land in M's working tree as plain renames (TCK-0136:
    // no `git mv` — nothing is staged into M's index; git pairs the
    // paths at `git add -A` time): a title change from W renames M's
    // committed directory.
    // TCK-0128: commit the worktree's new ticket first — its byte-identical
    // spec.md/questions.md would otherwise compete with the seed's for
    // git's rename pairing (ids no longer sort in creation order).
    w.git(&main, &["add", "-A"]);
    w.git(&main, &["commit", "-q", "-m", "worktree ticket"]);
    let seed = w.seed();
    let out = w
        .ticket(&wt)
        .args(["task", &seed, "update"])
        .write_stdin(r#"{"title":"Renamed from worktree"}"#)
        .assert()
        .code(0)
        .get_output()
        .clone();
    assert!(!stderr(&out).contains("warning"), "{}", stderr(&out));
    assert_eq!(
        dirs_for(&main.join("docs/tasks"), &seed),
        vec![format!("{seed}-Renamed_From_Worktree")]
    );
    assert_eq!(
        w.git(&main, &["diff", "--cached", "--name-status"]),
        "",
        "nothing staged in M's index"
    );
    // (The seed's ticket.md is too small for similarity pairing once its
    // title changes; spec.md/questions.md move byte-identical.)
    w.git(&main, &["add", "-A"]);
    let staged = w.git(&main, &["diff", "--cached", "--name-status"]);
    assert!(
        staged.lines().any(|line| line.starts_with('R')
            && line.ends_with(&format!("{seed}-Renamed_From_Worktree/spec.md"))),
        "git detects the rename once staged:\n{staged}"
    );
    assert_eq!(
        w.git(&wt, &["status", "--porcelain"]),
        "",
        "W still untouched"
    );
}

/// (h) TCK-0136: concurrent title renames from two linked worktrees (both
/// redirected to M) all exit 0 with no warning, never touch M's index,
/// and leave `ticket sync` clean.
#[test]
fn concurrent_renames_from_two_worktrees_are_serialized() {
    require_git!();
    let w = World::new();
    let main = w.main_checkout();
    let ids: Vec<String> = (0..6)
        .map(|n| w.new_ticket(&main, &format!("Shared ticket {n}"), &[]))
        .collect();
    w.git(&main, &["add", "-A"]);
    w.git(&main, &["commit", "-q", "-m", "tickets"]);
    let index_before = std::fs::read(main.join(".git/index")).unwrap();
    let wt_a = w.add_worktree(&main, &w.base.join("wt-a"), "agent-a");
    let wt_b = w.add_worktree(&main, &w.base.join("wt-b"), "agent-b");

    let bin = assert_cmd::cargo::cargo_bin("ticket");
    let children: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(n, id)| {
            let cwd = if n % 2 == 0 { &wt_a } else { &wt_b };
            let mut child = std::process::Command::new(&bin)
                .current_dir(cwd)
                .env("HOME", &w.home)
                .env("TICKET_REGISTRY", w.base.join("projects.toml"))
                .env("TICKET_EMBED_MODELS_DIR", w.home.join("models"))
                .env_remove("TICKET_PROJECT")
                .env_remove("TICKET_WORKTREE")
                .env_remove("TICKET_TEST_POISON_MIRROR")
                .args(["task", id, "update"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .expect("spawn update");
            use std::io::Write as _;
            child
                .stdin
                .take()
                .unwrap()
                .write_all(format!("{{\"title\":\"Moved by agent {n}\"}}").as_bytes())
                .unwrap();
            child
        })
        .collect();
    for child in children {
        let out = child.wait_with_output().unwrap();
        let err = stderr(&out);
        assert_eq!(out.status.code(), Some(0), "update failed: {err}");
        assert!(!err.contains("warning"), "no warning: {err}");
    }
    for (n, id) in ids.iter().enumerate() {
        assert_eq!(
            dirs_for(&main.join("docs/tasks"), id),
            vec![format!("{id}-Moved_By_Agent_{n}")]
        );
    }
    assert_eq!(
        std::fs::read(main.join(".git/index")).unwrap(),
        index_before,
        "M's index is untouched"
    );
    for wt in [&wt_a, &wt_b] {
        assert_eq!(
            w.git(wt, &["status", "--porcelain"]),
            "",
            "worktree untouched"
        );
    }
    w.run(&wt_a, &["sync"], &[], 0);
}

#[test]
fn nested_worktree_under_dot_claude_resolves_to_the_main_checkout() {
    require_git!();
    let w = World::new();
    let main = w.main_checkout();
    let nested = w.add_worktree(&main, &main.join(".claude/worktrees/x"), "nested");

    let show = w.project_show(&nested, &[]);
    assert_eq!(show["shortcode"].as_str(), Some("KITE"));
    assert_eq!(show["path"].as_str(), Some(main.to_str().unwrap()));
    assert_eq!(
        show["resolved_from_worktree"].as_str(),
        Some(nested.to_str().unwrap())
    );
    let id = w.new_ticket(&nested.join("docs/tasks"), "Nested", &[]);
    assert!(ticket::ids::is_hash_id("KITE", &id) && id != w.seed());
    assert_eq!(dirs_for(&main.join("docs/tasks"), &id).len(), 1);
    assert!(!nested.join(".ticket/ticket.db").exists());
}

#[test]
fn worktree_with_a_different_shortcode_is_its_own_project() {
    require_git!();
    let w = World::new();
    let main = w.main_checkout();
    let wt = w.add_worktree(&main, &w.base.join("wt"), "other");
    let config = wt.join(".ticket/config.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(text.contains("\"KITE\""), "{text}");
    std::fs::write(&config, text.replace("\"KITE\"", "\"OTHER\"")).unwrap();

    let show = w.project_show(&wt, &[]);
    assert_eq!(show["shortcode"].as_str(), Some("OTHER"));
    assert_eq!(show["path"].as_str(), Some(wt.to_str().unwrap()));
    assert!(show.get("resolved_from_worktree").is_none());
    let id = w.new_ticket(&wt, "Other project ticket", &[]);
    assert!(ticket::ids::is_hash_id("OTHER", &id), "{id}");
    assert!(wt.join(".ticket/ticket.db").is_file());
    assert!(dirs_for(&main.join("docs/tasks"), &id).is_empty());
}

#[test]
fn ticket_worktree_local_restores_the_per_worktree_database() {
    require_git!();
    let w = World::new();
    let main = w.main_checkout();
    let wt = w.add_worktree(&main, &w.base.join("wt"), "local");
    let local = [("TICKET_WORKTREE", "local")];

    // TCK-gchx: the fresh per-worktree DB sits over the committed seed
    // directory — a write refuses (exit 2, nothing written) until
    // `ticket sync` adopts it.
    let out = w.run(&wt, &["task", "new", "Local ticket"], &local, 2);
    let err = stderr(&out);
    assert!(
        err.contains("1 ticket directory in docs/tasks is not in the database — run `ticket sync`"),
        "{err}"
    );
    let dirs = std::fs::read_dir(wt.join("docs/tasks"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .count();
    assert_eq!(dirs, 1, "only the seed directory (plus init's .gitignore)");
    w.run(&wt, &["sync"], &local, 0);

    // TCK-0102 protections still apply to the per-worktree DB: the new id
    // never lands on the committed seed directory (TCK-0128: a random
    // draw, redrawn if its directory exists).
    let id = w.new_ticket(&wt, "Local ticket", &local);
    assert!(ticket::ids::is_hash_id("KITE", &id) && id != w.seed());
    assert!(wt.join(".ticket/ticket.db").is_file());
    assert_eq!(dirs_for(&wt.join("docs/tasks"), &id).len(), 1);
    assert_eq!(dirs_for(&wt.join("docs/tasks"), &w.seed()).len(), 1);
    assert!(dirs_for(&main.join("docs/tasks"), &id).is_empty());

    // An unrecognized value fails clearly instead of guessing.
    let out = w.run(&wt, &["list"], &[("TICKET_WORKTREE", "lcoal")], 1);
    let err = stderr(&out);
    assert!(err.contains("TICKET_WORKTREE"), "{err}");
    assert!(err.contains("lcoal"), "{err}");
    // An empty value is the same as unset.
    let out = w.run(
        &wt,
        &["--json", "project", "show"],
        &[("TICKET_WORKTREE", "")],
        0,
    );
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["data"]["path"].as_str(), Some(main.to_str().unwrap()));
}

#[test]
fn bypassed_worktree_database_with_tickets_prints_one_note() {
    require_git!();
    let w = World::new();
    let main = w.main_checkout();
    let wt = w.add_worktree(&main, &w.base.join("wt"), "legacy");
    // A pre-TCK-0104 worktree: its own DB with a ticket in it (synced
    // first — TCK-gchx refuses writes over the unadopted seed).
    w.run(&wt, &["sync"], &[("TICKET_WORKTREE", "local")], 0);
    w.new_ticket(&wt, "Legacy local ticket", &[("TICKET_WORKTREE", "local")]);

    let out = w.run(&wt, &["--json", "list"], &[], 0);
    let err = stderr(&out);
    assert_eq!(err.matches(NOTE).count(), 1, "exactly one note:\n{err}");
    assert!(err.contains("TICKET_WORKTREE=local"), "{err}");
    assert!(err.contains(main.to_str().unwrap()), "{err}");
    // stdout stays a clean envelope of M's rows.
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], Value::Bool(true));

    // No note when the bypassed DB is empty, or in local mode.
    let out = w.run(&wt, &["list"], &[("TICKET_WORKTREE", "local")], 0);
    assert!(!stderr(&out).contains(NOTE));
    let fresh = w.add_worktree(&main, &w.base.join("fresh"), "fresh");
    w.run(
        &fresh,
        &["--json", "project", "show"],
        &[("TICKET_WORKTREE", "local")],
        0,
    );
    assert!(fresh.join(".ticket/ticket.db").is_file(), "empty local DB");
    let out = w.run(&fresh, &["list"], &[], 0);
    assert!(!stderr(&out).contains(NOTE), "{}", stderr(&out));
    // And never from the main checkout itself.
    let out = w.run(&main, &["list"], &[], 0);
    assert!(!stderr(&out).contains(NOTE));
}

#[test]
fn submodule_style_git_file_does_not_redirect() {
    require_git!();
    let w = World::new();
    let main = w.main_checkout();
    // A submodule's `.git` file points at `<super>/.git/modules/<name>`,
    // which has no `commondir`.
    let modules = main.join(".git/modules/vendored");
    std::fs::create_dir_all(&modules).unwrap();
    let sub = main.join("vendored");
    std::fs::create_dir_all(sub.join("src")).unwrap();
    std::fs::write(sub.join(".git"), "gitdir: ../.git/modules/vendored\n").unwrap();

    let show = w.project_show(&sub.join("src"), &[]);
    assert_eq!(show["path"].as_str(), Some(main.to_str().unwrap()));
    assert!(show.get("resolved_from_worktree").is_none());
}

#[test]
fn project_flag_and_env_are_unaffected_by_worktrees() {
    require_git!();
    let w = World::new();
    let main = w.main_checkout();
    let wt = w.add_worktree(&main, &w.base.join("wt"), "flags");
    let other = w.base.join("other");
    std::fs::create_dir_all(&other).unwrap();
    w.ticket(&other).args(["init", "OTH"]).assert().code(0);

    let show = w.project_show(&wt, &["--project", "OTH"]);
    assert_eq!(show["path"].as_str(), Some(other.to_str().unwrap()));
    assert!(show.get("resolved_from_worktree").is_none());
    let out = w.run(
        &wt,
        &["--json", "project", "show"],
        &[("TICKET_PROJECT", "OTH")],
        0,
    );
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["data"]["path"].as_str(), Some(other.to_str().unwrap()));
    // `--project KITE` goes through the registry to M — no redirect
    // provenance, same project.
    let show = w.project_show(&wt, &["--project", "KITE"]);
    assert_eq!(show["path"].as_str(), Some(main.to_str().unwrap()));
    assert!(show.get("resolved_from_worktree").is_none());
}
