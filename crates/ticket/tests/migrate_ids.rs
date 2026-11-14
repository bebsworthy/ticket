//! TCK-0128 `ticket migrate ids`: every test starts from a git-init
//! tempdir holding a LEGACY mirror (`TST-0001-…` directories, adopted by
//! `ticket sync`) and drives the real binary in a hermetic world (HOME,
//! registry and model cache in temp; cwd a tempdir; TICKET_WORKTREE and
//! TICKET_PROJECT removed).

use std::path::{Path, PathBuf};
use std::process::Output;

use assert_cmd::Command;
use rusqlite::Connection;
use serde_json::Value;
use tempfile::{tempdir, TempDir};

/// Hermetic process world.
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

    fn cmd(&self, cwd: &Path) -> Command {
        let mut cmd = Command::cargo_bin("ticket").expect("binary");
        cmd.current_dir(cwd)
            .env("HOME", self.home.path())
            .env(
                "TICKET_REGISTRY",
                self.registry.path().join("projects.toml"),
            )
            .env("TICKET_EMBED_MODELS_DIR", self.home.path().join("models"))
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .env_remove("TICKET_PROJECT")
            .env_remove("TICKET_WORKTREE")
            .env_remove("TICKET_TEST_POISON_MIGRATE");
        cmd
    }

    fn run(&self, cwd: &Path, args: &[&str]) -> Output {
        self.cmd(cwd).args(args).output().expect("spawn")
    }

    fn ok(&self, cwd: &Path, args: &[&str]) -> String {
        let out = self.run(cwd, args);
        assert!(
            out.status.success(),
            "{args:?} failed: {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn json(&self, cwd: &Path, args: &[&str]) -> (i32, Value) {
        let mut full = args.to_vec();
        full.push("--json");
        let out = self.run(cwd, &full);
        let text = if out.stdout.is_empty() {
            out.stderr.clone()
        } else {
            out.stdout.clone()
        };
        let value: Value = serde_json::from_slice(&text).unwrap_or_else(|err| {
            panic!(
                "not json ({err}): {}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        });
        (out.status.code().unwrap_or(-1), value)
    }

    fn migrate(&self, cwd: &Path, dry_run: bool) -> (i32, Value) {
        let mut args = vec!["migrate", "ids"];
        if dry_run {
            args.push("--dry-run");
        }
        self.json(cwd, &args)
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// One legacy ticket directory, hand-written in the pre-TCK-0128 shape.
fn write_legacy(task_dir: &Path, id: &str, title: &str, created: &str, description: &str) {
    let slug = title.replace(' ', "_");
    let dir = task_dir.join(format!("{id}-{slug}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("ticket.md"),
        format!(
            "---\nid: {id}\ntitle: {title}\nstatus: todo\ntheme:\nrelease:\ncreated: {created}\n\
             modified: {created}\nclosed:\nrevision: x\nblocks: []\nrelated: []\n---\n\n\
             # Description\n\n{description}\n"
        ),
    )
    .unwrap();
}

/// A git repo with project `code` and `n` legacy tickets (`<code>-0001`…),
/// adopted by `ticket sync` and committed. Ticket 1's description
/// mentions tickets 2 and 3, a foreign `OTHER-0001` and its own path.
fn legacy_project(world: &World, code: &str, n: usize) -> TempDir {
    let root = tempdir().unwrap();
    git(root.path(), &["init", "-q"]);
    std::fs::write(root.path().join(".gitignore"), "/.ticket/*.db*\n").unwrap();
    world.ok(root.path(), &["init", code]);
    let task_dir = root.path().join("docs/tasks");
    for i in 1..=n {
        let id = format!("{code}-{i:04}");
        let description = if i == 1 {
            format!(
                "Depends on {code}-0002 and `{code}-0003`; not OTHER-0001 nor {code}-9999.\n\n\
                 See docs/tasks/{code}-0002-Ticket_2/spec.md."
            )
        } else {
            format!("Ticket number {i}.")
        };
        write_legacy(
            &task_dir,
            &id,
            &format!("Ticket {i}"),
            &format!("2026-01-{:02}T00:00:00Z", (i % 28) + 1),
            &description,
        );
    }
    world.ok(root.path(), &["sync"]);
    git(root.path(), &["add", "-A"]);
    git(root.path(), &["commit", "-qm", "legacy"]);
    root
}

fn db(root: &Path) -> Connection {
    Connection::open(root.join(".ticket/ticket.db")).unwrap()
}

fn project_row<'a>(report: &'a Value, code: &str) -> &'a Value {
    report["data"]["projects"]
        .as_array()
        .or_else(|| report["error"]["details"]["projects"].as_array())
        .expect("projects")
        .iter()
        .find(|row| row["project"] == code)
        .unwrap_or_else(|| panic!("no row for {code}: {report}"))
}

fn map_of(row: &Value) -> Vec<(String, String)> {
    row["map"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| {
            (
                pair["old"].as_str().unwrap().to_string(),
                pair["new"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn task_dirs(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root.join("docs/tasks"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        // TCK-0132: the theme registry mirror is not a ticket directory.
        .filter(|name| name != "_themes")
        .collect();
    names.sort();
    names
}

#[test]
fn migrates_a_legacy_project_and_a_rerun_is_a_no_op() {
    let world = World::new();
    let root = legacy_project(&world, "TST", 3);
    let r = root.path();
    // Links, a comment quoting an id, a question mentioning one.
    world.ok(
        r,
        &["task", "TST-0002", "link", "add", "blocks", "TST-0003"],
    );
    world.ok(
        r,
        &["task", "TST-0003", "link", "add", "related", "TST-0001"],
    );
    world
        .cmd(r)
        .args([
            "task", "TST-0001", "comment", "add", "--target", "desc", "--from", "L1-C12", "--to",
            "L1-C20",
        ])
        .write_stdin("why TST-0002?")
        .assert()
        .success();
    world
        .cmd(r)
        .args(["task", "TST-0003", "question", "add"])
        .write_stdin(
            "{\"question\":\"Split TST-0001?\",\"suggestions\":[{\"text\":\"Keep TST-0001\"}]}\n",
        )
        .assert()
        .success();
    let modified_before: Vec<(String, String)> = {
        let conn = db(r);
        let mut stmt = conn
            .prepare("SELECT title, modified_at FROM tickets ORDER BY title")
            .unwrap();
        stmt.query_map((), |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    git(r, &["add", "-A"]);
    git(r, &["commit", "-qm", "work"]);
    let commits_before = git(r, &["rev-list", "--count", "HEAD"]);

    let (code, report) = world.migrate(r, false);
    assert_eq!(code, 0, "{report}");
    let row = project_row(&report, "TST");
    assert_eq!(row["status"], "migrated");
    assert_eq!(row["length"], 4);
    let map = map_of(row);
    assert_eq!(map.len(), 3);
    let new = |old: &str| {
        map.iter()
            .find(|(o, _)| o == old)
            .map(|(_, n)| n.clone())
            .unwrap()
    };
    let (a, b, c) = (new("TST-0001"), new("TST-0002"), new("TST-0003"));
    for id in [&a, &b, &c] {
        assert!(ticket::ids::is_hash_id("TST", id), "{id}");
    }
    // TCK-0131: discussion texts (comment, question, suggestion) are log
    // content shared with every clone — never rewritten; the title, the
    // documents and the anchor quotes are.
    assert!(row["mentions"].as_u64().unwrap() >= 4, "{row}");
    assert!(row["backup"]
        .as_str()
        .unwrap()
        .starts_with(".ticket/ticket.db.pre-ids-"));

    // Directories renamed, `was:` lines written, mentions rewritten.
    assert_eq!(task_dirs(r), {
        let mut want = vec![
            format!("{a}-Ticket_1"),
            format!("{b}-Ticket_2"),
            format!("{c}-Ticket_3"),
        ];
        want.sort();
        want
    });
    let md = std::fs::read_to_string(r.join(format!("docs/tasks/{a}-Ticket_1/ticket.md"))).unwrap();
    assert!(
        md.starts_with(&format!("---\nid: {a}\nwas: TST-0001\n\ntitle: Ticket 1\n")),
        "{md}"
    );
    assert!(md.contains(&format!(
        "Depends on {b} and `{c}`; not OTHER-0001 nor TST-9999.\n\nSee docs/tasks/{b}-Ticket_2/spec.md."
    )), "{md}");
    assert!(md.contains(&format!("related: [{c}]")), "{md}");

    // One commit, task dir only, clean tree after.
    let commits_after = git(r, &["rev-list", "--count", "HEAD"]);
    assert_eq!(
        commits_after.trim().parse::<u32>().unwrap(),
        commits_before.trim().parse::<u32>().unwrap() + 1
    );
    let subject = git(r, &["log", "-1", "--format=%s"]);
    assert_eq!(
        subject.trim(),
        "chore: migrate ticket ids to hash ids (TST)"
    );
    assert_eq!(git(r, &["status", "--porcelain"]).trim(), "");
    assert!(!r.join(".ticket/MIGRATING-IDS").exists());

    // The database: every id-keyed table re-keyed, FKs clean, related
    // normalized, FTS finds the new id, comments re-anchored, modified kept.
    let conn = db(r);
    let fk: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", (), |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(fk, 0);
    let legacy_refs: i64 = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM tickets WHERE id LIKE 'TST-0%') \
             + (SELECT COUNT(*) FROM blocks WHERE blocker LIKE 'TST-0%' OR blocked LIKE 'TST-0%') \
             + (SELECT COUNT(*) FROM related WHERE a LIKE 'TST-0%' OR b LIKE 'TST-0%') \
             + (SELECT COUNT(*) FROM comments WHERE ticket LIKE 'TST-0%') \
             + (SELECT COUNT(*) FROM questions WHERE ticket LIKE 'TST-0%') \
             + (SELECT COUNT(*) FROM mirror_state WHERE path LIKE '%TST-0%') \
             + (SELECT COUNT(*) FROM mirror_parents WHERE ticket LIKE 'TST-0%') \
             + (SELECT COUNT(*) FROM fts WHERE ticket_id LIKE 'TST-0%')",
            (),
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(legacy_refs, 0);
    let (ra, rb): (String, String) = conn
        .query_row("SELECT a, b FROM related", (), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert!(ra < rb);
    let blocks: (String, String) = conn
        .query_row("SELECT blocker, blocked FROM blocks", (), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(blocks, (b.clone(), c.clone()));
    let (src, drifted, text): (String, i64, String) = conn
        .query_row("SELECT src_text, drifted, text FROM comments", (), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap();
    assert_eq!(src, b);
    assert_eq!(drifted, 0);
    assert_eq!(text, "why TST-0002?", "discussion text is never rewritten");
    let (question, suggestion): (String, String) = conn
        .query_row(
            "SELECT q.question, s.text FROM questions q JOIN suggestions s ON s.question = q.id",
            (),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(question, "Split TST-0001?");
    assert_eq!(suggestion, "Keep TST-0001");
    let modified_after: Vec<(String, String)> = {
        let mut stmt = conn
            .prepare("SELECT title, modified_at FROM tickets ORDER BY title")
            .unwrap();
        stmt.query_map((), |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(modified_after, modified_before, "modified_at is kept");
    drop(conn);
    let search = world.ok(r, &["search", &format!("\"{b}\"")]);
    assert!(
        search.contains(&a),
        "FTS finds the rewritten mention: {search}"
    );

    // Old ids keep resolving; show names the legacy id.
    let show = world.ok(r, &["task", "tst-0001"]);
    assert!(show.starts_with(&format!("# {a} · Ticket 1")), "{show}");
    assert!(show.contains(" · was TST-0001\n"), "{show}");
    let (_, json) = world.json(r, &["task", "TST-0002"]);
    assert_eq!(json["data"]["ticket"]["id"], b.as_str());
    assert_eq!(json["data"]["ticket"]["was"], "TST-0002");
    let synced = world.run(r, &["sync"]);
    assert_eq!(synced.status.code(), Some(0), "{synced:?}");

    // A re-run is a no-op.
    let (code, again) = world.migrate(r, false);
    assert_eq!(code, 0, "{again}");
    assert_eq!(project_row(&again, "TST")["status"], "already");
    assert_eq!(
        git(r, &["rev-list", "--count", "HEAD"]).trim(),
        commits_after.trim()
    );
}

#[test]
fn the_map_is_pinned_and_two_clones_agree() {
    let world_a = World::new();
    let one = legacy_project(&world_a, "TST", 4);
    let world_b = World::new();
    let two = legacy_project(&world_b, "TST", 4);
    let (_, a) = world_a.migrate(one.path(), true);
    let (_, b) = world_b.migrate(two.path(), true);
    let map_a = map_of(project_row(&a, "TST"));
    assert_eq!(map_a, map_of(project_row(&b, "TST")));
    // The derivation is sha256-based and versioned (`ticket-id-v1`): this
    // vector must never change.
    let pinned: Vec<(String, String)> = (1..=4)
        .map(|i| {
            let old = format!("TST-{i:04}");
            let new = ticket::migrate::derive_id("TST", &old, 4, &Default::default());
            (old, new)
        })
        .collect();
    assert_eq!(map_a, pinned);
    let literal: Vec<String> = pinned.iter().map(|(_, new)| new.clone()).collect();
    assert_eq!(literal, PINNED_TST_1_TO_4);
}

/// `derive_id("TST", "TST-000N", 4, {})` for N = 1..4 — the pinned
/// derivation vector (sha256("ticket-id-v1\0TST\0TST-000N"), Crockford).
const PINNED_TST_1_TO_4: [&str; 4] = ["TST-y7mn", "TST-2g04", "TST-mzsb", "TST-hvfc"];

#[test]
fn dry_run_writes_nothing() {
    let world = World::new();
    let root = legacy_project(&world, "TST", 3);
    let r = root.path();
    let db_before = std::fs::read(r.join(".ticket/ticket.db")).unwrap();
    let dirs_before = task_dirs(r);
    let (code, report) = world.migrate(r, true);
    assert_eq!(code, 0, "{report}");
    let row = project_row(&report, "TST");
    assert_eq!(row["status"], "would migrate");
    assert_eq!(row["length"], 4);
    assert!(row["mentions"].as_u64().unwrap() >= 3, "{row}");
    assert_eq!(map_of(row).len(), 3);
    let text = world.ok(r, &["migrate", "ids", "--dry-run"]);
    assert!(text.contains("dry run"), "{text}");
    assert!(text.contains("TST-0001 → TST-"), "{text}");
    assert_eq!(task_dirs(r), dirs_before);
    assert_eq!(git(r, &["status", "--porcelain"]).trim(), "");
    assert!(!r.join(".ticket/MIGRATING-IDS").exists());
    let backups = std::fs::read_dir(r.join(".ticket"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains("pre-ids"))
        .count();
    assert_eq!(backups, 0);
    let ids: i64 = db(r)
        .query_row(
            "SELECT COUNT(*) FROM tickets WHERE id LIKE 'TST-0%'",
            (),
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(ids, 3);
    let _ = db_before;
}

#[test]
fn a_dirty_tree_is_refused() {
    let world = World::new();
    let root = legacy_project(&world, "TST", 2);
    let r = root.path();
    // Untracked elsewhere: ignored.
    std::fs::write(r.join("notes.txt"), "scratch\n").unwrap();
    // Tracked change: refused.
    std::fs::write(r.join(".gitignore"), "/.ticket/*.db*\n# edit\n").unwrap();
    let (code, report) = world.migrate(r, false);
    assert_eq!(code, 1, "{report}");
    let status = project_row(&report, "TST")["status"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        status.starts_with("skipped: dirty working tree: .gitignore"),
        "{status}"
    );
    assert!(task_dirs(r).iter().all(|d| d.starts_with("TST-000")));

    // Untracked under the task dir: refused too.
    git(r, &["checkout", "--", ".gitignore"]);
    std::fs::write(r.join("docs/tasks/stray.md"), "x\n").unwrap();
    let (code, report) = world.migrate(r, false);
    assert_eq!(code, 1, "{report}");
    let status = project_row(&report, "TST")["status"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(status.contains("docs/tasks/stray.md"), "{status}");

    // Clean again (untracked notes.txt stays): migrates.
    std::fs::remove_file(r.join("docs/tasks/stray.md")).unwrap();
    let (code, report) = world.migrate(r, false);
    assert_eq!(code, 0, "{report}");
    assert_eq!(project_row(&report, "TST")["status"], "migrated");
}

#[test]
fn an_unclean_audit_is_refused() {
    let world = World::new();
    let root = legacy_project(&world, "TST", 2);
    let r = root.path();
    // A hand-written legacy directory nobody adopted yet: an extra.
    write_legacy(
        &r.join("docs/tasks"),
        "TST-0009",
        "Late",
        "2026-02-01T00:00:00Z",
        "late",
    );
    git(r, &["add", "-A"]);
    git(r, &["commit", "-qm", "late"]);
    let (code, report) = world.migrate(r, false);
    assert_eq!(code, 1, "{report}");
    let status = project_row(&report, "TST")["status"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        status.starts_with("skipped: sync audit not clean"),
        "{status}"
    );
    assert!(status.contains("TST-0009-Late"), "{status}");
}

#[test]
fn the_marker_blocks_other_commands_and_a_crash_resumes() {
    let world = World::new();
    let root = legacy_project(&world, "TST", 3);
    let r = root.path();
    // Crash right after the database transaction (step 5 → 6).
    let crashed = world
        .cmd(r)
        .args(["migrate", "ids"])
        .env("TICKET_TEST_POISON_MIGRATE", "after-db")
        .output()
        .unwrap();
    assert!(!crashed.status.success());
    assert!(r.join(".ticket/MIGRATING-IDS").is_file());
    // The DB is migrated, the files are not.
    assert!(task_dirs(r).iter().all(|d| d.starts_with("TST-000")));
    let migrated: i64 = db(r)
        .query_row("SELECT COUNT(*) FROM ticket_aliases", (), |row| row.get(0))
        .unwrap();
    assert_eq!(migrated, 3);

    // Every other command refuses the project.
    let list = world.run(r, &["list"]);
    assert_eq!(list.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&list.stderr);
    assert!(
        stderr.contains("ID migration in progress — run `ticket migrate ids`"),
        "{stderr}"
    );

    // The re-run resumes at the file step (the dirty-tree check waives the
    // task dir) and finishes.
    let (code, report) = world.migrate(r, false);
    assert_eq!(code, 0, "{report}");
    let row = project_row(&report, "TST");
    assert_eq!(row["status"], "migrated");
    assert!(!r.join(".ticket/MIGRATING-IDS").exists());
    assert!(
        task_dirs(r).iter().all(|d| !d.starts_with("TST-000")),
        "{:?}",
        task_dirs(r)
    );
    assert_eq!(git(r, &["status", "--porcelain"]).trim(), "");
    world.ok(r, &["task", "TST-0003"]);
    let synced = world.run(r, &["sync"]);
    assert_eq!(synced.status.code(), Some(0));
}

#[test]
fn cross_project_mentions_are_rewritten_in_one_run() {
    let world = World::new();
    let alpha = legacy_project(&world, "ALP", 2);
    let beta = legacy_project(&world, "BET", 1);
    // A mention of ALP-0002 in BET's ticket.
    world
        .cmd(beta.path())
        .args(["task", "BET-0001", "desc", "set"])
        .write_stdin("Waits on ALP-0002 (and UNK-0001).\n")
        .assert()
        .success();
    git(beta.path(), &["add", "-A"]);
    git(beta.path(), &["commit", "-qm", "x"]);
    let (code, report) = world.migrate(alpha.path(), false);
    assert_eq!(code, 0, "{report}");
    let alp = map_of(project_row(&report, "ALP"));
    let new_alp2 = &alp.iter().find(|(o, _)| o == "ALP-0002").unwrap().1;
    let desc = world.ok(beta.path(), &["task", "BET-0001", "desc", "get"]);
    assert_eq!(desc, format!("Waits on {new_alp2} (and UNK-0001).\n"));
    // Each repo got its own commit.
    for root in [alpha.path(), beta.path()] {
        let subject = git(root, &["log", "-1", "--format=%s"]);
        assert!(
            subject.starts_with("chore: migrate ticket ids"),
            "{subject}"
        );
    }
}

#[test]
fn the_global_project_flag_is_refused() {
    let world = World::new();
    let root = legacy_project(&world, "TST", 1);
    let out = world.run(root.path(), &["--project", "TST", "migrate", "ids"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("every registered project"));
    let out = world
        .cmd(root.path())
        .env("TICKET_PROJECT", "TST")
        .args(["migrate", "ids"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn a_project_outside_git_backs_up_its_task_dir() {
    let world = World::new();
    let root = tempdir().unwrap();
    let r = root.path();
    world.ok(r, &["init", "TST"]);
    write_legacy(
        &r.join("docs/tasks"),
        "TST-0001",
        "Solo",
        "2026-01-01T00:00:00Z",
        "solo",
    );
    world.ok(r, &["sync"]);
    // Make sure no enclosing repo is found (tempdirs live outside git).
    let (code, report) = world.migrate(r, false);
    assert_eq!(code, 0, "{report}");
    let row = project_row(&report, "TST");
    assert_eq!(row["status"], "migrated");
    assert!(row["commit"].is_null(), "{row}");
    let backup = row["backup"].as_str().unwrap();
    assert!(backup.contains(" + .ticket/tasks.pre-ids-"), "{backup}");
    let tasks_backup: PathBuf = r.join(backup.split(" + ").nth(1).unwrap());
    assert!(tasks_backup.join("TST-0001-Solo/ticket.md").is_file());
}

/// L = 5 (≥ 725 tickets): the id grows by one char, so every quoted id
/// shifts the columns after it — comments still re-anchor exactly
/// (drifted = 0). In-process world (adoption + regeneration through the
/// library) for speed; the migration itself runs through the binary.
#[test]
fn comments_reanchor_when_the_id_grows_to_five_chars() {
    use ticket::model::TicketStatus;
    use ticket::project::registry::Registry;
    use ticket::project::resolution::resolve_with;
    use ticket::store::AdoptTicket;

    let world = World::new();
    let root = tempdir().unwrap();
    let r = root.path();
    git(r, &["init", "-q"]);
    std::fs::write(r.join(".gitignore"), "/.ticket/*.db*\n").unwrap();
    world.ok(r, &["init", "BIG"]);
    {
        let registry = Registry::at(world.registry.path().join("projects.toml")).unwrap();
        let resolved = resolve_with(None, r, &registry).unwrap();
        for i in 1..=725 {
            let description = if i == 1 {
                "Blocked by BIG-0002 then BIG-0003 here.\n".to_string()
            } else {
                String::new()
            };
            resolved
                .store
                .adopt_ticket(AdoptTicket {
                    deleted_at: None,
                    id: format!("BIG-{i:04}"),
                    was: None,
                    title: format!("T{i}"),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                    created_at: "2026-01-01T00:00:00Z".into(),
                    modified_at: "2026-01-01T00:00:00Z".into(),
                    closed_at: None,
                    status_changed_at: "2026-01-01T00:00:00Z".into(),
                    status_history: Vec::new(),
                    card_rank: None,
                    description,
                    spec: String::new(),
                    assignee: None,
                })
                .unwrap();
        }
        // "BIG-0003" sits after "BIG-0002": at L=5 it shifts by one column.
        resolved
            .store
            .add_comment(
                "BIG-0001",
                ticket::store::ContentTarget::Desc,
                ticket::comments::Anchor::parse("L1-C26").unwrap(),
                ticket::comments::Anchor::parse("L1-C34").unwrap(),
                Some("BIG-0003"),
                "the later one",
            )
            .unwrap();
    }
    world.ok(r, &["sync", "--repair"]);
    git(r, &["add", "-A"]);
    git(r, &["commit", "-qm", "big"]);
    let (code, report) = world.migrate(r, false);
    assert_eq!(code, 0, "{report}");
    let row = project_row(&report, "BIG");
    assert_eq!(row["length"], 5);
    let map = map_of(row);
    let new3 = &map.iter().find(|(o, _)| o == "BIG-0003").unwrap().1;
    assert_eq!(new3.len(), "BIG-".len() + 5);
    let (src, drifted, from_lc, to_lc): (String, i64, String, String) = db(r)
        .query_row(
            "SELECT src_text, drifted, from_lc, to_lc FROM comments",
            (),
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(&src, new3);
    assert_eq!(drifted, 0);
    // "Blocked by " (11) + 9-char id + " then " (6) → the quote starts at
    // column 27 (was 26) and spans the 9-char id.
    assert_eq!((from_lc.as_str(), to_lc.as_str()), ("L1-C27", "L1-C36"));
}
