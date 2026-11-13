//! TCK-0102 regressions: a fresh/empty `.ticket/ticket.db` over an
//! already-populated task dir — the git-worktree / fresh-clone shape (the
//! DB is gitignored, `Store::open` silently creates an empty one) — must
//! never re-issue a committed id nor rename a committed ticket's
//! directory, and must tell the user to `ticket sync` (stderr only).
//! TCK-0128: ids are random hash ids now, so the number floor is gone —
//! only the in-transaction `vacant` guard remains (a drawn id whose
//! directory exists is redrawn).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use predicates::prelude::PredicateBooleanExt;
use predicates::str::contains;
use tempfile::{tempdir, TempDir};

use ticket::error::ErrorKind;
use ticket::mirror::{dir_ticket_id, ensure_no_owned_dir};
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
fn fresh_root_over_populated_task_dir(world: &World) -> (TempDir, TempDir, Vec<String>) {
    let source = tempdir().unwrap();
    world
        .ticket(source.path())
        .args(["init", "KITE"])
        .assert()
        .code(0);
    let mut ids = Vec::new();
    for title in ["Alpha", "Beta", "Gamma"] {
        let id = world.new_ticket(source.path(), title);
        assert!(ticket::ids::is_hash_id("KITE", &id), "{id}");
        ids.push(id);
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
    (source, fresh, ids)
}

/// The confirmed bug: the first `task new` in a DB-less root used to get
/// KITE-0001 and `git mv`/rename `KITE-0001-Alpha/` to `KITE-0001-Delta/`.
/// TCK-0128: a random id cannot land on a committed one (and the vacant
/// guard redraws if it ever did) — every committed ticket directory keeps
/// its name and bytes.
#[test]
fn task_new_on_a_fresh_db_skips_committed_ids_and_renames_nothing() {
    let world = World::new();
    let (_source, fresh, ids) = fresh_root_over_populated_task_dir(&world);
    let task_dir = fresh.path().join("docs/tasks");
    let before = ticket_dir_snapshot(&task_dir);
    assert_eq!(before.len(), 12, "3 dirs x 4 mirror files: {before:?}");
    let names: Vec<String> = ids
        .iter()
        .zip(["Alpha", "Beta", "Gamma"])
        .map(|(id, title)| format!("{id}-{title}"))
        .collect();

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
    let delta = stdout.lines().next().unwrap().to_string();
    assert!(ticket::ids::is_hash_id("KITE", &delta), "{stdout}");
    assert!(!ids.contains(&delta), "{stdout}");
    assert!(
        !stdout.contains("warning"),
        "the hint is stderr only: {stdout}"
    );

    // Nothing pre-existing was renamed, rewritten or removed.
    let after = ticket_dir_snapshot(&task_dir);
    for (path, bytes) in &before {
        assert_eq!(after.get(path), Some(bytes), "{} changed", path.display());
    }
    for name in &names {
        assert!(task_dir.join(name).is_dir(), "{name} survives");
    }
    let delta_dir = format!("{delta}-Delta");
    assert!(task_dir.join(&delta_dir).join("ticket.md").is_file());
    let extra: Vec<_> = after
        .keys()
        .filter(|path| !before.contains_key(*path))
        .collect();
    assert!(
        extra.iter().all(|path| path.starts_with(&delta_dir)),
        "only the new ticket's directory appears: {extra:?}"
    );

    // `sync` adopts the committed tickets around the new one.
    world
        .ticket(fresh.path())
        .arg("sync")
        .assert()
        .code(0)
        .stderr(contains("not in the database").not());
    let epsilon = world.new_ticket(fresh.path(), "Epsilon");
    assert!(!ids.contains(&epsilon) && epsilon != delta);
    for name in &names {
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
    let (source, fresh, ids) = fresh_root_over_populated_task_dir(&world);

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
        .stdout(contains(ids[2].as_str()));

    // The source project (DB present and populated) never hints.
    world
        .ticket(source.path())
        .arg("list")
        .assert()
        .code(0)
        .stderr(contains("not in the database").not());
}

/// Creation-time guard (fix part 2, TCK-0128 form): a drawn id whose
/// `<ID>-*` directory exists is rejected in-transaction and redrawn — the
/// squatter directory is never adopted or renamed. A guard that rejects
/// every draw ends in a Conflict after the bounded attempts.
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
    let input = |title: &str| NewTicket {
        title: title.to_string(),
        status: TicketStatus::Todo,
        theme: None,
        release: None,
    };

    // Learn the seed's first draw on a scratch project.
    let scratch = tempdir().unwrap();
    let probe = ticket::store::Store::open(scratch.path())
        .unwrap()
        .with_id_seed(7);
    let first_draw = probe.create_ticket("KITE", input("Probe")).unwrap().id;

    let resolved = resolve_with(None, project.path(), &registry).unwrap();
    resolved.store.set_id_seed(7);
    let squatter = resolved.task_dir.join(format!("{first_draw}-Squatter"));
    std::fs::create_dir_all(&squatter).unwrap();
    std::fs::write(squatter.join("ticket.md"), "hand bytes\n").unwrap();

    let guard = |id: &str| ensure_no_owned_dir(&resolved, id);
    let created = resolved
        .store
        .create_ticket_vacant("KITE", input("First"), &guard)
        .unwrap();
    assert_ne!(created.id, first_draw, "the squatted draw was rejected");
    assert!(resolved.store.get_ticket(&first_draw).unwrap().is_none());
    assert_eq!(
        std::fs::read_to_string(squatter.join("ticket.md")).unwrap(),
        "hand bytes\n"
    );

    // Every draw squatted: bounded retries, then a Conflict, nothing written.
    let refuse = |id: &str| -> Result<(), ticket::error::TicketError> {
        Err(ticket::error::TicketError::new(
            ErrorKind::Conflict,
            format!("{id} taken"),
        ))
    };
    let err = resolved
        .store
        .create_ticket_vacant("KITE", input("Hijacker"), &refuse)
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict, "{err:?}");
    assert_eq!(resolved.store.ticket_count().unwrap(), 1);

    // The real `task new` path never lands on the squatter either.
    let mut resolved = resolved;
    let out = new_with(&mut resolved, "Next", TicketStatus::Todo, None, None).unwrap();
    assert_ne!(out.data["id"], first_draw.as_str());
    assert!(squatter.is_dir());
}

#[test]
fn dir_ticket_id_matches_the_owned_dir_prefix_shape() {
    assert_eq!(dir_ticket_id("KITE-0004-Delta", "KITE"), Some("KITE-0004"));
    assert_eq!(dir_ticket_id("KITE-12345-Big", "KITE"), Some("KITE-12345"));
    assert_eq!(dir_ticket_id("KITE-k3v9-Delta", "KITE"), Some("KITE-k3v9"));
    assert_eq!(dir_ticket_id("KITE-k3v9-2fa-2", "KITE"), Some("KITE-k3v9"));
    assert_eq!(dir_ticket_id("KITE-0004", "KITE"), None);
    assert_eq!(dir_ticket_id("KITE-x-Delta", "KITE"), None);
    assert_eq!(dir_ticket_id("KITE-K3V9-Delta", "KITE"), None);
    assert_eq!(dir_ticket_id("KITEX-0004-Delta", "KITE"), None);
    assert_eq!(dir_ticket_id("TCK-0004-Delta", "KITE"), None);
    assert_eq!(dir_ticket_id("_board.md", "KITE"), None);
}
