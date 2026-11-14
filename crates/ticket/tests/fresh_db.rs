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
/// The TCK-gchx mutation refusal over the same three directories.
const REFUSAL: &str = "3 ticket directories in docs/tasks are not in the database — run \
                       `ticket sync` to adopt them before writing";
/// The bootstrap marker's `mirror_meta` key.
const MARKER: &str = "bootstrap.adopted";

/// The bootstrap marker of the project at `root` (`None` = unset).
fn marker(root: &Path) -> Option<String> {
    ticket::store::Store::open(root)
        .unwrap()
        .mirror_meta_get(MARKER)
        .unwrap()
}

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

/// Every listed ticket id (`list --json`), in listing order.
fn listed_ids(world: &World, cwd: &Path) -> Vec<String> {
    let out = world
        .ticket(cwd)
        .args(["list", "--json"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let envelope: serde_json::Value = serde_json::from_slice(&out).unwrap();
    envelope["data"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_string())
        .collect()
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
/// bytes (top-level files — the retired `_board.md` — are not ticket
/// data).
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

/// The confirmed bug (TCK-0102): the first `task new` in a DB-less root
/// used to get KITE-0001 and rename `KITE-0001-Alpha/`. TCK-gchx: that
/// first write now refuses outright (exit 2, nothing written — no new
/// directory, no ticket row) until `ticket sync` adopts the backlog; after
/// the sync, new tickets land beside the committed ones, renaming nothing.
#[test]
fn task_new_on_a_fresh_db_refuses_until_sync_and_renames_nothing() {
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

    let assert = world
        .ticket(fresh.path())
        .args(["task", "new", "Delta"])
        .assert()
        .code(2)
        .stderr(contains(REFUSAL));
    assert!(
        assert.get_output().stdout.is_empty(),
        "nothing created: {assert:?}"
    );
    assert_eq!(ticket_dir_snapshot(&task_dir), before, "nothing written");
    assert_eq!(
        std::fs::read_dir(&task_dir)
            .unwrap()
            .flatten()
            .filter(|entry| entry.path().is_dir())
            .count(),
        3
    );
    assert_eq!(listed_ids(&world, fresh.path()), Vec::<String>::new());

    // JSON mode: the refusal is the `conflict` error envelope.
    let out = world
        .ticket(fresh.path())
        .args(["task", "new", "Delta", "--json"])
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();
    let envelope: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(envelope["ok"], false, "{envelope}");
    assert_eq!(envelope["error"]["code"], "conflict", "{envelope}");
    assert_eq!(envelope["error"]["message"], REFUSAL, "{envelope}");
    assert_eq!(envelope["error"]["details"]["unadopted"], 3, "{envelope}");

    // `sync` adopts the committed tickets (and bootstraps the database).
    world
        .ticket(fresh.path())
        .arg("sync")
        .assert()
        .code(0)
        .stderr(contains("not in the database").not());
    assert!(marker(fresh.path()).is_some(), "sync sets the marker");
    let delta = world.new_ticket(fresh.path(), "Delta");
    assert!(ticket::ids::is_hash_id("KITE", &delta), "{delta}");
    assert!(!ids.contains(&delta));
    let after = ticket_dir_snapshot(&task_dir);
    for (path, bytes) in &before {
        assert_eq!(after.get(path), Some(bytes), "{} changed", path.display());
    }
    for name in &names {
        assert!(task_dir.join(name).is_dir(), "{name} survives the sync");
    }
    let mut listed = listed_ids(&world, fresh.path());
    listed.sort();
    let mut expected = ids.clone();
    expected.push(delta);
    expected.sort();
    assert_eq!(listed, expected);
}

/// The TCK-gchx regression: a database that already holds a ticket row
/// (created before the marker existed — or the first write that used to
/// slip through) is still not bootstrapped. Every mutation keeps refusing
/// and reads keep the hint; the row count is no longer the proxy.
#[test]
fn one_ticket_row_does_not_hide_the_unadopted_backlog() {
    let world = World::new();
    let (_source, fresh, _ids) = fresh_root_over_populated_task_dir(&world);
    let store = ticket::store::Store::open(fresh.path()).unwrap();
    let early = store
        .create_ticket(
            "KITE",
            NewTicket {
                title: "Early".to_string(),
                status: TicketStatus::Todo,
                theme: None,
                release: None,
            },
        )
        .unwrap()
        .id;
    drop(store);
    let task_dir = fresh.path().join("docs/tasks");
    let before = ticket_dir_snapshot(&task_dir);

    for (args, stdin) in [
        (vec!["task", "new", "Delta"], ""),
        (vec!["task", early.as_str(), "move", "doing"], ""),
        (
            vec!["task", early.as_str(), "update"],
            r#"{"title":"Renamed"}"#,
        ),
        (
            vec!["task", early.as_str(), "desc", "append"],
            "more words\n",
        ),
    ] {
        world
            .ticket(fresh.path())
            .args(&args)
            .write_stdin(stdin)
            .assert()
            .code(2)
            .stderr(contains(REFUSAL));
    }
    assert_eq!(ticket_dir_snapshot(&task_dir), before, "nothing written");
    assert_eq!(listed_ids(&world, fresh.path()), vec![early.clone()]);
    let shown = world
        .ticket(fresh.path())
        .args(["task", early.as_str(), "--json"])
        .assert()
        .code(0)
        .stderr(contains(HINT))
        .get_output()
        .stdout
        .clone();
    let shown: serde_json::Value = serde_json::from_slice(&shown).unwrap();
    assert_eq!(shown["data"]["ticket"]["status"], "todo", "{shown}");
    assert!(marker(fresh.path()).is_none());

    // The sync adopts the three directories (exit 2: the directly
    // inserted row has no mirror yet — `missing`) and bootstraps.
    world
        .ticket(fresh.path())
        .arg("sync")
        .assert()
        .code(2)
        .stdout(contains("adopted:"));
    assert!(marker(fresh.path()).is_some());
    world
        .ticket(fresh.path())
        .args(["task", early.as_str(), "move", "doing"])
        .assert()
        .code(0)
        .stderr(contains("not in the database").not());
    assert_eq!(listed_ids(&world, fresh.path()).len(), 4);
}

/// A brand-new project (empty task dir) bootstraps lazily on its first
/// write — no `ticket sync` needed, and the marker records it. A later
/// directory that appears (a pull) still adopts during a mutation
/// (TCK-0134's path, unchanged by the gate).
#[test]
fn a_brand_new_project_bootstraps_on_its_first_write() {
    let world = World::new();
    let project = tempdir().unwrap();
    world
        .ticket(project.path())
        .args(["init", "KITE"])
        .assert()
        .code(0);
    assert!(marker(project.path()).is_none());
    let first = world.new_ticket(project.path(), "First");
    assert!(marker(project.path()).is_some(), "set lazily");

    // A pulled directory (copied from another project) adopts on the next
    // mutation — the bootstrapped gate stays out of the way.
    let (_source, other, ids) = fresh_root_over_populated_task_dir(&World::new());
    let pulled = std::fs::read_dir(other.path().join("docs/tasks"))
        .unwrap()
        .flatten()
        .find(|entry| entry.file_name().to_string_lossy().starts_with(&ids[0]))
        .unwrap();
    copy_tree(
        &pulled.path(),
        &project.path().join("docs/tasks").join(pulled.file_name()),
    );
    world
        .ticket(project.path())
        .args(["task", first.as_str(), "move", "doing"])
        .assert()
        .code(0);
    let listed = listed_ids(&world, project.path());
    assert!(
        listed.contains(&ids[0]) && listed.contains(&first),
        "{listed:?}"
    );
}

/// An upgraded, complete database (every directory adopted, marker
/// absent — written before TCK-gchx): the first mutation checks once and
/// sets the marker; from then on the gate does no readdir. Proof: a
/// directory planted behind the task dir's recorded mtime (so the
/// TCK-0134 directory check cannot see it either) would refuse an
/// unbootstrapped write, yet the second mutation goes through.
#[test]
fn an_upgraded_complete_database_checks_once_then_never() {
    let world = World::new();
    let (source, _copy, ids) = fresh_root_over_populated_task_dir(&world);
    // Another project's tickets: ids `source` has never seen.
    let (_other_source, other, _) = fresh_root_over_populated_task_dir(&World::new());
    let store = ticket::store::Store::open(source.path()).unwrap();
    assert!(store.mirror_meta_get(MARKER).unwrap().is_some());
    store.mirror_meta_delete(MARKER).unwrap();
    drop(store);

    world
        .ticket(source.path())
        .args(["task", ids[0].as_str(), "move", "doing"])
        .assert()
        .code(0)
        .stderr(contains("not in the database").not());
    assert!(marker(source.path()).is_some(), "set by the first mutation");

    // Plant an unknown ticket directory, then put the task dir's mtime
    // back: only a readdir could find it now.
    let task_dir = source.path().join("docs/tasks");
    let mtime = std::fs::metadata(&task_dir).unwrap().modified().unwrap();
    let foreign = std::fs::read_dir(other.path().join("docs/tasks"))
        .unwrap()
        .flatten()
        .next()
        .unwrap();
    copy_tree(&foreign.path(), &task_dir.join(foreign.file_name()));
    std::fs::File::open(&task_dir)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    assert_eq!(
        std::fs::metadata(&task_dir).unwrap().modified().unwrap(),
        mtime
    );

    world
        .ticket(source.path())
        .args(["task", ids[1].as_str(), "move", "doing"])
        .assert()
        .code(0)
        .stdout(contains("adopted").not());
    assert_eq!(listed_ids(&world, source.path()).len(), 3, "no readdir ran");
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
    // TCK-gchx: bootstrap the (empty) project first — the squatter below
    // is a directory the database does not know, which would otherwise
    // refuse the closing `task new` until a sync.
    ticket::sync::sync_with(&resolved, false, false, false).unwrap();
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

/// TCK-stcf: adoption serves its owned-directory scans from ONE task-dir
/// listing per pass, which the pass keeps current as it renames. Every
/// directory here sits under a wrong slug, so each adoption renames onto
/// the canonical one while later-sorting ids are still to come — and the
/// parent edge defers one ticket's regeneration to the end of the pass.
/// The result must be exactly the source tree (same names, same bytes),
/// and a second sync finds nothing to do.
#[test]
fn adopt_all_renames_onto_canonical_slugs_across_the_pass() {
    let world = World::new();
    let source = tempdir().unwrap();
    world
        .ticket(source.path())
        .args(["init", "KITE"])
        .assert()
        .code(0);
    let mut ids = Vec::new();
    for title in ["Alpha", "Beta", "Gamma", "Delta"] {
        ids.push(world.new_ticket(source.path(), title));
    }
    world
        .ticket(source.path())
        .args(["task", "new", "--parent", ids[0].as_str(), "Epsilon child"])
        .assert()
        .code(0);
    let source_tasks = source.path().join("docs/tasks");
    let expected = ticket_dir_snapshot(&source_tasks);

    let fresh = tempdir().unwrap();
    std::fs::create_dir_all(fresh.path().join(".ticket")).unwrap();
    std::fs::copy(
        source.path().join(".ticket/config.toml"),
        fresh.path().join(".ticket/config.toml"),
    )
    .unwrap();
    let fresh_tasks = fresh.path().join("docs/tasks");
    copy_tree(&source_tasks, &fresh_tasks);
    let mut renamed = 0;
    for entry in std::fs::read_dir(&fresh_tasks).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(id) = dir_ticket_id(&name, "KITE") {
            std::fs::rename(entry.path(), fresh_tasks.join(format!("{id}-wrong_slug"))).unwrap();
            renamed += 1;
        }
    }
    assert_eq!(renamed, 5);

    let out = world
        .ticket(fresh.path())
        .args(["sync", "--json"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let report: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(
        report["data"]["adoptions"].as_array().map(Vec::len),
        Some(5),
        "{report}"
    );
    // Ticket directories only (`_themes/` is the fresh project's own).
    let tickets_only = |mut snapshot: BTreeMap<PathBuf, Vec<u8>>| {
        snapshot.retain(|path, _| {
            let top = path.components().next().unwrap().as_os_str();
            dir_ticket_id(&top.to_string_lossy(), "KITE").is_some()
        });
        snapshot
    };
    let (got, expected) = (
        tickets_only(ticket_dir_snapshot(&fresh_tasks)),
        tickets_only(expected),
    );
    assert_eq!(expected.len(), 20, "five tickets, four files each");
    assert!(
        got == expected,
        "adopted tree differs: {:?} vs {:?}",
        got.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>()
    );
    world
        .ticket(fresh.path())
        .arg("sync")
        .assert()
        .code(0)
        .stdout(contains("adopted").not());
}
