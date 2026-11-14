//! TCK-7ev9 end-to-end tests through the real binary with REAL git: a
//! fresh `ticket init` keeps the per-checkout state under `.ticket/` out
//! of `git status` (the managed `.ticket/.gitignore` allowlist), for a
//! project at the repository root and in a subdirectory, including the
//! `migrate ids` backups and the `lost+found/` archive a `sync --keep-db`
//! writes; and a database already tracked by git earns the
//! `git rm --cached` hint (exit 0).
//!
//! Every test skips (with a message on stderr) when `git` is not on PATH.
//! Hermetic: HOME, registry and model cache are temp; git runs with its
//! `GIT_*` overrides removed and no global/system config.

use std::path::{Path, PathBuf};
use std::process::Output;

use assert_cmd::Command;
use tempfile::TempDir;

const HINT: &str =
    "hint: .ticket/ticket.db is tracked by git — run git rm --cached .ticket/ticket.db*";

fn git_available() -> bool {
    std::process::Command::new("git")
        .arg("--version")
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

macro_rules! require_git {
    () => {
        if !git_available() {
            eprintln!("skipping: `git` not found on PATH — TCK-7ev9 test needs it");
            return;
        }
    };
}

struct World {
    _tmp: TempDir,
    base: PathBuf,
    home: PathBuf,
    repo: PathBuf,
}

impl World {
    /// A temp world with an initialized (empty) git repository `repo/`.
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let home = base.join("home");
        let repo = base.join("repo");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        let world = World {
            _tmp: tmp,
            base,
            home,
            repo,
        };
        world.git(&["init", "-q"]);
        world
    }

    fn ticket(&self, cwd: &Path, args: &[&str], code: i32) -> Output {
        assert!(cwd.starts_with(&self.base), "CWD inside the temp world");
        let out = Command::cargo_bin("ticket")
            .expect("cargo builds the ticket binary")
            .current_dir(cwd)
            .env("HOME", &self.home)
            .env("TICKET_REGISTRY", self.home.join("projects.toml"))
            .env("TICKET_EMBED_MODELS_DIR", self.home.join("models"))
            .env_remove("TICKET_PROJECT")
            .env_remove("TICKET_WORKTREE")
            .env_remove("TICKET_TEST_POISON_MIRROR")
            .env_remove("TICKET_TEST_POISON_PREFLIGHT")
            .env_remove("RUST_LOG")
            .args(args)
            .output()
            .expect("ticket runs");
        assert_eq!(
            out.status.code(),
            Some(code),
            "ticket {args:?}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    fn new_ticket(&self, cwd: &Path, title: &str) -> String {
        let out = self.ticket(cwd, &["--json", "task", "new", title], 0);
        let value: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
        value["data"]["id"].as_str().expect("id").to_string()
    }

    fn git(&self, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(&self.repo)
            .env("HOME", &self.home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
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

    /// `git status --porcelain --untracked-files=all` paths, sorted.
    fn status(&self) -> Vec<String> {
        let mut paths: Vec<String> = self
            .git(&["status", "--porcelain", "--untracked-files=all"])
            .lines()
            .map(|line| line[3..].to_string())
            .collect();
        paths.sort();
        paths
    }
}

/// The `.ticket/` entries of `status`, prefixed by `prefix` (the project's
/// repo-relative directory, `""` at the root).
fn ticket_entries(status: &[String], prefix: &str) -> Vec<String> {
    let dir = format!("{prefix}.ticket/");
    status
        .iter()
        .filter(|path| path.starts_with(&dir))
        .cloned()
        .collect()
}

fn assert_only_committable(world: &World, prefix: &str) {
    let status = world.status();
    assert_eq!(
        ticket_entries(&status, prefix),
        vec![
            format!("{prefix}.ticket/.gitignore"),
            format!("{prefix}.ticket/config.toml")
        ],
        "full status: {status:?}"
    );
}

#[test]
fn fresh_init_leaves_only_committable_files_under_dot_ticket() {
    require_git!();
    let world = World::new();
    let out = world.ticket(&world.repo, &["init", "KITE"], 0);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains(&format!(
            "gitignore: {} (updated)",
            world.repo.join(".ticket/.gitignore").display()
        )),
        "{stdout}"
    );
    assert!(
        !String::from_utf8_lossy(&out.stderr).contains("is tracked by git"),
        "no tracked-db hint on a fresh init"
    );
    let id = world.new_ticket(&world.repo, "First ticket");
    // The database, WAL/SHM and the mirror lock exist but stay invisible.
    assert!(world.repo.join(".ticket/ticket.db").is_file());
    assert!(world.repo.join(".ticket/ticket.db-mirror.lock").exists());
    assert_only_committable(&world, "");

    // `sync --keep-db` archives a hand edit to `.ticket/lost+found/`: still
    // invisible. The conflict: a hand edit of ticket.md plus a database
    // side change that did not regenerate the file.
    let task_dir = world.repo.join("docs/tasks");
    let dir = std::fs::read_dir(&task_dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(&format!("{id}-")))
        })
        .expect("ticket dir");
    let md = dir.join("ticket.md");
    let text = std::fs::read_to_string(&md).unwrap();
    std::fs::write(&md, format!("{text}\nThe hand side.\n")).unwrap();
    rusqlite::Connection::open(world.repo.join(".ticket/ticket.db"))
        .unwrap()
        .execute(
            "UPDATE tickets SET release = 9, modified_at = '2026-08-24T10:00:00Z', \
             revision = 'ffffffffffffffff' WHERE id = ?1",
            [&id],
        )
        .unwrap();
    world.ticket(
        &world.repo,
        &["sync", "--keep-db", &format!("{id}:ticket.md")],
        0,
    );
    let lost = world.repo.join(".ticket/lost+found");
    assert_eq!(std::fs::read_dir(&lost).unwrap().count(), 1, "archived");
    assert_only_committable(&world, "");

    // The `migrate ids` backups (`ticket.db.pre-ids-<stamp>`,
    // `tasks.pre-ids-<stamp>/`) land in `.ticket/` under the same names.
    let stamp = "20261114T000000Z";
    std::fs::write(
        world
            .repo
            .join(format!(".ticket/ticket.db.pre-ids-{stamp}")),
        b"backup",
    )
    .unwrap();
    let tasks_backup = world.repo.join(format!(".ticket/tasks.pre-ids-{stamp}/X"));
    std::fs::create_dir_all(&tasks_backup).unwrap();
    std::fs::write(tasks_backup.join("ticket.md"), "x").unwrap();
    assert_only_committable(&world, "");

    // A re-run is byte-stable and reports `present`.
    let before = std::fs::read(world.repo.join(".ticket/.gitignore")).unwrap();
    let out = world.ticket(&world.repo, &["init", "KITE"], 0);
    assert!(String::from_utf8_lossy(&out.stdout).contains("(present)\nmerge driver"));
    assert_eq!(
        std::fs::read(world.repo.join(".ticket/.gitignore")).unwrap(),
        before
    );
}

#[test]
fn a_project_in_a_subdirectory_is_covered_too() {
    require_git!();
    let world = World::new();
    let sub = world.repo.join("apps/web");
    std::fs::create_dir_all(&sub).unwrap();
    world.ticket(&sub, &["init", "KITE"], 0);
    world.new_ticket(&sub, "Nested");
    assert_only_committable(&world, "apps/web/");
}

#[test]
fn a_tracked_database_earns_the_git_rm_hint() {
    require_git!();
    let world = World::new();
    world.ticket(&world.repo, &["init", "KITE"], 0);
    // Not tracked yet: no hint on a re-run either.
    let out = world.ticket(&world.repo, &["init", "KITE"], 0);
    assert!(!String::from_utf8_lossy(&out.stderr).contains(HINT));

    // A pre-TCK-7ev9 accident: the database was force-added.
    world.git(&["add", "-f", ".ticket/ticket.db"]);
    let out = world.ticket(&world.repo, &["init", "KITE"], 0);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.lines().any(|line| line == HINT), "{stderr}");
    // JSON mode: the hint stays on stderr, the payload is unchanged in shape.
    let out = world.ticket(&world.repo, &["--json", "init", "KITE"], 0);
    assert!(String::from_utf8_lossy(&out.stderr).contains(HINT));
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(value["data"]["gitignore"]["status"], "present");

    // Untracked again → the hint goes away.
    world.git(&["rm", "-q", "--cached", ".ticket/ticket.db"]);
    let out = world.ticket(&world.repo, &["init", "KITE"], 0);
    assert!(!String::from_utf8_lossy(&out.stderr).contains(HINT));
}

#[test]
fn outside_git_the_file_is_written_and_no_hint_is_printed() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let home = base.join("home");
    let proj = base.join("proj");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&proj).unwrap();
    let out = Command::cargo_bin("ticket")
        .unwrap()
        .current_dir(&proj)
        .env("HOME", &home)
        .env("TICKET_REGISTRY", home.join("projects.toml"))
        .env("TICKET_EMBED_MODELS_DIR", home.join("models"))
        .env("GIT_CEILING_DIRECTORIES", &base)
        .env_remove("TICKET_PROJECT")
        .env_remove("TICKET_WORKTREE")
        .args(["init", "KITE"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        std::fs::read_to_string(proj.join(".ticket/.gitignore")).unwrap(),
        "# >>> ticket\n*\n!.gitignore\n!config.toml\n# <<< ticket\n"
    );
    assert!(!String::from_utf8_lossy(&out.stderr).contains("is tracked by git"));
}
