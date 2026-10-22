//! TCK-0102 regressions: a fresh/empty `.ticket/ticket.db` over an
//! already-populated task dir — the git-worktree / fresh-clone shape (the
//! DB is gitignored, `Store::open` silently creates an empty one) — must
//! never re-issue a committed id nor rename a committed ticket's
//! directory, and must tell the user to `ticket sync` (stderr only).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use tempfile::{tempdir, TempDir};

use ticket::error::ErrorKind;
use ticket::mirror::{dir_ticket_number, ensure_no_owned_dir, highest_dir_number};
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::resolve_with;
use ticket::store::NewTicket;
use ticket::task::new_with;

const HINT: &str = "warning: 3 ticket directories in docs/tasks are not in the database — run \
                    `ticket sync` to adopt them";

/// Hermetic process world: HOME, registry and model cache all in temp.
struct World {
    home: TempDir,
    registry: TempDir,
}

impl World {
    fn new() -> World {
        World {
            home: tempdir().unwrap(),
            registry: tempdir().unwrap(),
        }
    }

    fn ticket(&self, cwd: &Path) -> Command {
        let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
        cmd.current_dir(cwd)
            .env("HOME", self.home.path())
            .env(
                "TICKET_REGISTRY",
                self.registry.path().join("projects.toml"),
            )
            .env("TICKET_EMBED_MODELS_DIR", self.home.path().join("models"))
            .env_remove("TICKET_PROJECT")
            .env_remove("TICKET_TEST_POISON_MIRROR");
        cmd
    }

    fn new_ticket(&self, cwd: &Path, title: &str) -> String {
        let out = self
            .ticket(cwd)
            .args(["task", "new", title])
            .assert()
            .code(0)
            .get_output()
            .stdout
            .clone();
        String::from_utf8(out)
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .to_string()
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// Every file under the task dir's ticket directories, relative path →
/// bytes (the project-level `_board.md` is a regenerated projection and
/// deliberately not part of the "committed ticket data" snapshot).
fn ticket_dir_snapshot(task_dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                out.insert(
                    path.strip_prefix(base).unwrap().to_path_buf(),
                    std::fs::read(&path).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(task_dir).unwrap().flatten() {
        if entry.path().is_dir() {
            walk(task_dir, &entry.path(), &mut out);
        }
    }
    out
}

/// `init KITE` + Alpha/Beta/Gamma in a source project, then a fresh root
/// holding only `.ticket/config.toml` and a copy of the task dir — no DB.
fn fresh_root_over_populated_task_dir(world: &World) -> (TempDir, TempDir) {
    let source = tempdir().unwrap();
    world
        .ticket(source.path())
        .args(["init", "KITE"])
        .assert()
        .code(0);
    for (title, expected) in [
        ("Alpha", "KITE-0001"),
        ("Beta", "KITE-0002"),
        ("Gamma", "KITE-0003"),
    ] {
        assert_eq!(world.new_ticket(source.path(), title), expected);
    }
    let fresh = tempdir().unwrap();
    std::fs::create_dir_all(fresh.path().join(".ticket")).unwrap();
    std::fs::copy(
        source.path().join(".ticket/config.toml"),
        fresh.path().join(".ticket/config.toml"),
    )
    .unwrap();
    copy_tree(
        &source.path().join("docs/tasks"),
        &fresh.path().join("docs/tasks"),
    );
    assert!(!fresh.path().join(".ticket/ticket.db").exists());
    (source, fresh)
}

/// The confirmed bug: the first `task new` in a DB-less root used to get
/// KITE-0001 and `git mv`/rename `KITE-0001-Alpha/` to `KITE-0001-Delta/`.
/// Now the counter floors at the highest directory on disk: KITE-0004, and
/// every committed ticket directory keeps its name and bytes.
#[test]
fn task_new_on_a_fresh_db_skips_committed_ids_and_renames_nothing() {
    let world = World::new();
    let (_source, fresh) = fresh_root_over_populated_task_dir(&world);
    let task_dir = fresh.path().join("docs/tasks");
    let before = ticket_dir_snapshot(&task_dir);
    assert_eq!(before.len(), 9, "3 dirs x 3 mirror files: {before:?}");

    let out = world
        .ticket(fresh.path())
        .args(["task", "new", "Delta"])
        .assert()
        .code(0)
        .stderr(contains(HINT))
        .get_output()
        .stdout
        .clone();
    let stdout = String::from_utf8(out).unwrap();
    assert_eq!(stdout.lines().next(), Some("KITE-0004"), "{stdout}");
    assert!(
        !stdout.contains("warning"),
        "the hint is stderr only: {stdout}"
    );

    // Nothing pre-existing was renamed, rewritten or removed.
    let after = ticket_dir_snapshot(&task_dir);
    for (path, bytes) in &before {
        assert_eq!(after.get(path), Some(bytes), "{} changed", path.display());
    }
    for name in ["KITE-0001-Alpha", "KITE-0002-Beta", "KITE-0003-Gamma"] {
        assert!(task_dir.join(name).is_dir(), "{name} survives");
    }
    assert!(task_dir.join("KITE-0004-Delta/ticket.md").is_file());
    let extra: Vec<_> = after
        .keys()
        .filter(|path| !before.contains_key(*path))
        .collect();
    assert!(
        extra.iter().all(|path| path.starts_with("KITE-0004-Delta")),
        "only the new ticket's directory appears: {extra:?}"
    );

    // `sync` adopts the committed tickets around the new one; the next
    // allocation continues above everything.
    world
        .ticket(fresh.path())
        .arg("sync")
        .assert()
        .code(0)
        .stderr(contains("not in the database").not());
    assert_eq!(world.new_ticket(fresh.path(), "Epsilon"), "KITE-0005");
    for name in ["KITE-0001-Alpha", "KITE-0002-Beta", "KITE-0003-Gamma"] {
        assert!(task_dir.join(name).is_dir(), "{name} survives the sync");
    }
}

/// The bootstrap hint: an empty DB over adoption-shaped directories warns
/// on stderr (one line) and leaves stdout/JSON untouched; `sync` (the
/// command the hint points at) does not print it and adopts; afterwards
/// the hint is gone. A populated project never prints it.
#[test]
fn empty_db_over_ticket_dirs_hints_at_sync_on_stderr_only() {
    let world = World::new();
    let (source, fresh) = fresh_root_over_populated_task_dir(&world);

    let assert = world.ticket(fresh.path()).arg("list").assert().code(0);
    let stderr = String::from_utf8(assert.get_output().stderr.clone()).unwrap();
    assert_eq!(stderr, format!("{HINT}\n"), "exactly one hint line");
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(!stdout.contains("warning"), "{stdout}");

    let json = world
        .ticket(fresh.path())
        .args(["list", "--json"])
        .assert()
        .code(0)
        .stderr(contains(HINT))
        .get_output()
        .stdout
        .clone();
    let envelope: serde_json::Value = serde_json::from_slice(&json).expect("stdout stays JSON");
    assert_eq!(envelope["ok"], true);

    world
        .ticket(fresh.path())
        .arg("sync")
        .assert()
        .code(0)
        .stderr(contains("not in the database").not())
        .stdout(contains("adopted"));
    world
        .ticket(fresh.path())
        .arg("list")
        .assert()
        .code(0)
        .stderr(contains("not in the database").not())
        .stdout(contains("KITE-0003"));

    // The source project (DB present and populated) never hints.
    world
        .ticket(source.path())
        .arg("list")
        .assert()
        .code(0)
        .stderr(contains("not in the database").not());
}

/// Creation-time guard (fix part 2): even if the allocation lands on an
/// id whose `<ID>-*` directory exists (the floor makes that a race-only
/// case through `task new`, so the store seam is driven directly), the
/// create fails with Conflict, rolls back, and the directory is untouched.
#[test]
fn creating_over_an_existing_directory_is_a_conflict_not_a_rename() {
    let home = tempdir().unwrap();
    let registry_dir = tempdir().unwrap();
    let project = tempdir().unwrap();
    let registry_path = registry_dir.path().join("projects.toml");
    let mut registry = Registry::at(&registry_path).unwrap();
    init_with(
        "KITE",
        Some(project.path().to_str().unwrap()),
        None,
        false,
        home.path(),
        &std::env::temp_dir(),
        &mut registry,
    )
    .unwrap();
    let mut resolved = resolve_with(None, project.path(), &registry).unwrap();
    let squatter = resolved.task_dir.join("KITE-0002-Squatter");
    std::fs::create_dir_all(&squatter).unwrap();
    std::fs::write(squatter.join("ticket.md"), "hand bytes\n").unwrap();
    assert_eq!(highest_dir_number(&resolved).unwrap(), 2);

    let input = |title: &str| NewTicket {
        title: title.to_string(),
        status: TicketStatus::Todo,
        theme: None,
        release: None,
    };
    let guard = |id: &str| ensure_no_owned_dir(&resolved, id);
    let first = resolved
        .store
        .create_ticket_floored("KITE", input("First"), 0, &guard)
        .unwrap();
    assert_eq!(first.id, "KITE-0001");
    let err = resolved
        .store
        .create_ticket_floored("KITE", input("Hijacker"), 0, &guard)
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict, "{err:?}");
    assert!(
        err.message.contains("KITE-0002-Squatter"),
        "{}",
        err.message
    );
    assert!(resolved.store.get_ticket("KITE-0002").unwrap().is_none());
    assert_eq!(
        std::fs::read_to_string(squatter.join("ticket.md")).unwrap(),
        "hand bytes\n"
    );

    // The real `task new` path floors past the squatter instead.
    let out = new_with(&mut resolved, "Next", TicketStatus::Todo, None, None).unwrap();
    assert_eq!(out.data["id"], "KITE-0003");
    assert!(squatter.is_dir());
    assert!(!resolved.task_dir.join("KITE-0002-Next").exists());
}

#[test]
fn dir_ticket_number_matches_the_owned_dir_prefix_shape() {
    assert_eq!(dir_ticket_number("KITE-0004-Delta", "KITE"), Some(4));
    assert_eq!(dir_ticket_number("KITE-12345-Big", "KITE"), Some(12345));
    assert_eq!(dir_ticket_number("KITE-0004", "KITE"), None);
    assert_eq!(dir_ticket_number("KITE-x-Delta", "KITE"), None);
    assert_eq!(dir_ticket_number("KITEX-0004-Delta", "KITE"), None);
    assert_eq!(dir_ticket_number("TCK-0004-Delta", "KITE"), None);
    assert_eq!(dir_ticket_number("_board.md", "KITE"), None);
}
