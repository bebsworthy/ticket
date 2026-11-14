//! TCK-0010 mirror tests through the real binary: the rename paths (plain
//! atomic renames in and out of git repos since TCK-0136 — the index is
//! never touched, a held `index.lock` is irrelevant, git records the
//! rename at commit time, concurrent renames all land), the
//! missing-directory regeneration warning, and the crash simulation (the
//! `TICKET_TEST_POISON_MIRROR` hook aborts a real child process between
//! the DB commit and the mirror write — old files stay whole,
//! `mirror_state` goes stale: TCK-0011's detection surface).

use assert_cmd::Command;
use predicates::boolean::PredicateBooleanExt;
use predicates::str::contains;
use rusqlite::Connection;
use tempfile::{tempdir, TempDir};

use ticket::hashes::file_hash;

fn ticket(registry: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
    cmd.env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        // TCK-0137: hermetic actor (no developer git identity).
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("TICKET_ACTOR")
        .env_remove("TICKET_PROJECT")
        .env_remove("TICKET_TEST_POISON_MIRROR");
    cmd
}

/// Fresh registry + initialized project; `git_init` adds a git repository.
fn sandbox(git_init: bool) -> (TempDir, TempDir) {
    let registry = tempdir().unwrap();
    let project = tempdir().unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["init", "TCK"])
        .assert()
        .code(0);
    if git_init {
        let status = std::process::Command::new("git")
            .current_dir(project.path())
            .args(["init", "-q"])
            .status()
            .expect("git init");
        assert!(status.success(), "git init failed");
    }
    (registry, project)
}

fn new_ticket(registry: &TempDir, project: &TempDir, title: &str) -> String {
    let out = ticket(registry)
        .current_dir(project.path())
        .args(["task", "new", title])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out)
        .expect("utf8")
        .lines()
        .next()
        .expect("id line")
        .to_string()
}

fn update_title(registry: &TempDir, project: &TempDir, id: &str, title: &str) {
    ticket(registry)
        .current_dir(project.path())
        .args(["task", id, "update"])
        .write_stdin(format!("{{\"title\":\"{title}\"}}"))
        .assert()
        .code(0);
}

/// TCK-0128: substitute the (random) id for the `TCK-0001` the expectation
/// was written with.
fn r(id: &str, text: &str) -> String {
    text.replace("TCK-0001", id)
}

fn db(project: &TempDir) -> Connection {
    Connection::open(project.path().join(".ticket").join("ticket.db")).unwrap()
}

// --- rename paths ---------------------------------------------------------------------

fn git_available() -> bool {
    std::process::Command::new("git")
        .arg("--version")
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

/// Skip the calling test when git is missing (TCK-0136 rename tests).
macro_rules! require_git {
    () => {
        if !git_available() {
            eprintln!("skipping: `git` not found on PATH — this mirror rename test needs it");
            return;
        }
    };
}

/// Run git in the project (identity + no signing via `-c`, repository
/// overrides removed so it can only touch the temp repo); asserts success.
fn git(project: &TempDir, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(project.path())
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf8 git output")
}

/// The index's raw bytes (absent → empty): "the index is untouched" is
/// asserted byte-for-byte.
fn index_bytes(project: &TempDir) -> Vec<u8> {
    std::fs::read(project.path().join(".git/index")).unwrap_or_default()
}

/// Commit the current tree as the baseline (the rename tests rename a
/// committed directory, the real-world shape).
fn commit_all(project: &TempDir, message: &str) {
    git(project, &["add", "-A"]);
    git(project, &["commit", "-q", "-m", message]);
}

/// (e) TCK-0136: a title change is a plain rename — no git call at all —
/// so a held `.git/index.lock` (another git process mid-commit) neither
/// blocks nor warns, and the index is left exactly as it was.
#[test]
fn git_repo_title_change_is_a_plain_rename_that_never_touches_the_index() {
    require_git!();
    let (registry, project) = sandbox(true);
    let id = new_ticket(&registry, &project, "Old title here");
    commit_all(&project, "baseline");
    let index_before = index_bytes(&project);
    let index_lock = project.path().join(".git/index.lock");
    std::fs::write(&index_lock, "").unwrap();

    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "update"])
        .write_stdin(r#"{"title":"New title here"}"#)
        .assert()
        .code(0)
        .stderr(contains("warning").not());

    let task_dir = project.path().join("docs/tasks");
    assert!(!task_dir.join(r(&id, "TCK-0001-Old_Title_Here")).exists());
    let new_dir = task_dir.join(r(&id, "TCK-0001-New_Title_Here"));
    assert!(new_dir.is_dir(), "renamed directory exists");
    let text = std::fs::read_to_string(new_dir.join("ticket.md")).unwrap();
    assert!(text.contains("title: New title here"));
    assert!(index_lock.exists(), "a foreign index.lock is never touched");
    assert_eq!(
        index_bytes(&project),
        index_before,
        "the index is untouched"
    );
}

/// (f) TCK-0136: git's rename detection records the plain rename at
/// `git add -A` + commit time (`R` in `git show --name-status`).
#[test]
fn git_records_the_plain_rename_as_a_rename_at_commit_time() {
    require_git!();
    let (registry, project) = sandbox(true);
    let id = new_ticket(&registry, &project, "Before the move");
    // A realistic body so similarity detection has content to pair.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "desc", "set"])
        .write_stdin("A description long enough to dominate the title line.\n\nSecond paragraph.\n")
        .assert()
        .code(0);
    commit_all(&project, "baseline");
    update_title(&registry, &project, &id, "After the move");
    // Nothing staged by ticket itself.
    assert_eq!(git(&project, &["diff", "--cached", "--name-status"]), "");
    commit_all(&project, "rename");
    let status = git(&project, &["show", "--name-status", "--format=", "HEAD"]);
    // TCK-h33c: the git-ignored questions.md view is never committed.
    assert!(!status.contains("questions.md"), "{status}");
    for name in ["ticket.md", "spec.md"] {
        let line = status
            .lines()
            .find(|line| line.ends_with(&format!("{id}-After_The_Move/{name}")))
            .unwrap_or_else(|| panic!("{name} in the commit:\n{status}"));
        assert!(
            line.starts_with('R') && line.contains(&format!("{id}-Before_The_Move/{name}")),
            "{name} recorded as a rename:\n{status}"
        );
    }
}

/// (g) TCK-0136: 8 concurrent title renames of distinct tickets all exit
/// 0 with no warning, none touches the index, and `ticket sync` is clean.
#[test]
fn concurrent_title_renames_all_succeed_without_touching_the_index() {
    require_git!();
    let (registry, project) = sandbox(true);
    let ids: Vec<String> = (0..8)
        .map(|n| new_ticket(&registry, &project, &format!("Ticket number {n}")))
        .collect();
    commit_all(&project, "baseline");
    let index_before = index_bytes(&project);

    let bin = assert_cmd::cargo::cargo_bin("ticket");
    let children: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(n, id)| {
            let mut child = {
                let mut c = std::process::Command::new(&bin);
                c.env("GIT_CONFIG_GLOBAL", "/dev/null")
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env_remove("TICKET_ACTOR");
                c
            }
            .current_dir(project.path())
            .env("TICKET_REGISTRY", registry.path().join("projects.toml"))
            .env_remove("TICKET_PROJECT")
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
                .expect("stdin")
                .write_all(format!("{{\"title\":\"Renamed concurrently {n}\"}}").as_bytes())
                .expect("patch");
            child
        })
        .collect();
    for child in children {
        let out = child.wait_with_output().expect("update finishes");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "update failed: {stderr}");
        assert!(!stderr.contains("warning"), "no warning: {stderr}");
    }
    assert_eq!(
        index_bytes(&project),
        index_before,
        "the index is untouched"
    );
    let task_dir = project.path().join("docs/tasks");
    for (n, id) in ids.iter().enumerate() {
        let dir = task_dir.join(format!("{id}-Renamed_Concurrently_{n}"));
        assert!(dir.join("ticket.md").is_file(), "{} renamed", dir.display());
    }
    ticket(&registry)
        .current_dir(project.path())
        .arg("sync")
        .assert()
        .code(0);
}

#[test]
fn non_git_title_change_is_a_plain_rename_without_warnings() {
    let (registry, project) = sandbox(false);
    let id = new_ticket(&registry, &project, "Before rename");
    update_title(&registry, &project, &id, "After rename");
    let task_dir = project.path().join("docs/tasks");
    assert!(!task_dir.join(r(&id, "TCK-0001-Before_Rename")).exists());
    let dir = task_dir.join(r(&id, "TCK-0001-After_Rename"));
    assert!(dir.is_dir());
    for name in ["ticket.md", "spec.md", "questions.md"] {
        assert!(dir.join(name).is_file(), "{name} present");
    }
}

#[test]
fn hand_deleted_directory_is_regenerated_with_a_warning() {
    let (registry, project) = sandbox(false);
    let id = new_ticket(&registry, &project, "Survivor");
    let dir = project.path().join(r(&id, "docs/tasks/TCK-0001-Survivor"));
    std::fs::remove_dir_all(&dir).unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "move", "doing"])
        .assert()
        .code(0)
        .stderr(contains(r(
            &id,
            "warning: mirror directory for TCK-0001 is gone",
        )));
    assert!(dir.is_dir(), "directory regenerated");
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(text.contains("status: doing"));
}

/// Verifier finding 3: stale `mirror_state` rows pointing at a nonexistent
/// directory while the ticket's real directory IS on disk (the crash-
/// artifact class) must warn about the STALE ROWS — not claim the mirror
/// directory is gone. The "is gone … regenerating" wording stays reserved
/// for a directory that truly cannot be found.
#[test]
fn stale_state_rows_with_directory_present_warn_about_rows_not_a_missing_dir() {
    let (registry, project) = sandbox(false);
    let id = new_ticket(&registry, &project, "Moved by hand");
    let task_dir = project.path().join("docs/tasks");
    let registered = task_dir.join(r(&id, "TCK-0001-Moved_By_Hand"));
    let hand_renamed = task_dir.join(r(&id, "TCK-0001-Moved_By_Hand_Renamed"));
    // The rows still name `registered`, the directory on disk does not
    // exist under that name anymore — but the ticket's directory is found.
    std::fs::rename(&registered, &hand_renamed).unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "move", "doing"])
        .assert()
        .code(0)
        .stderr(contains(r(
            &id,
            "warning: stale mirror_state rows for TCK-0001 (registered under \
             docs/tasks/TCK-0001-Moved_By_Hand, which does not exist)",
        )))
        .stderr(contains("is gone").not());
    // Recovery: the found directory is renamed back onto the slug-correct
    // name and regenerated, with the rows tracking the fresh bytes.
    assert!(registered.is_dir(), "slug-correct directory restored");
    assert!(!hand_renamed.exists(), "hand-renamed directory consumed");
    let text = std::fs::read_to_string(registered.join("ticket.md")).unwrap();
    assert!(text.contains("status: doing"));
    let rows: Vec<String> = db(&project)
        .prepare("SELECT path FROM mirror_state ORDER BY path")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    // 4 ticket files (history.log, TCK-0130); no board file (TCK-0133).
    assert_eq!(rows.len(), 4, "{rows:?}");
    assert_eq!(
        rows.iter()
            .filter(|path| path.starts_with(&r(&id, "docs/tasks/TCK-0001-Moved_By_Hand/")))
            .count(),
        4
    );
    for path in &rows {
        let file = project.path().join(path);
        let bytes = std::fs::read(&file).unwrap();
        let hash: String = db(&project)
            .query_row(
                "SELECT hash FROM mirror_state WHERE path = ?1",
                [path],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(hash, file_hash(&bytes), "{path} hash tracks the bytes");
    }
}

// --- crash simulation --------------------------------------------------------------------

#[test]
fn poisoned_write_aborts_between_commit_and_mirror_leaving_whole_files() {
    let (registry, project) = sandbox(false);
    let id = new_ticket(&registry, &project, "Crash window");
    let dir = project
        .path()
        .join(r(&id, "docs/tasks/TCK-0001-Crash_Window"));
    let before = std::fs::read(dir.join("ticket.md")).unwrap();
    let before_row: (String, String) = db(&project)
        .query_row(
            &r(
                &id,
                "SELECT hash, ticket_revision FROM mirror_state \
                 WHERE path = 'docs/tasks/TCK-0001-Crash_Window/ticket.md'",
            ),
            (),
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();

    // A non-title mutation keeps the directory stable, so the abort lands
    // squarely inside the mirror write (a title change would rename first).
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "move", "doing"])
        .env("TICKET_TEST_POISON_MIRROR", "ticket.md")
        .assert()
        .failure(); // std::process::abort (SIGABRT) — a hard crash

    // Old file intact, never partial: identical bytes, and its hash still
    // equals the recorded one…
    let after = std::fs::read(dir.join("ticket.md")).unwrap();
    assert_eq!(after, before, "no partial file was ever visible");
    assert_eq!(file_hash(&after), before_row.0);
    // …while the DB moved on: the status write committed before the crash.
    let status: String = db(&project)
        .query_row(
            &r(&id, "SELECT status FROM tickets WHERE id = 'TCK-0001'"),
            (),
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "doing");
    // TCK-0011's detection surface, documented by this state: the file is
    // whole but stale (its recorded revision no longer matches the row),
    // and the row set is incomplete (spec.md/questions.md never re-written).
    let revision: String = db(&project)
        .query_row(
            &r(&id, "SELECT revision FROM tickets WHERE id = 'TCK-0001'"),
            (),
            |row| row.get(0),
        )
        .unwrap();
    assert_ne!(
        before_row.1, revision,
        "mirror_state.ticket_revision is stale relative to the committed row"
    );
    // The next real write self-heals the whole mirror.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "move", "todo"])
        .assert()
        .code(0);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(text.contains("status: todo"));
    let rows: i64 = db(&project)
        .query_row("SELECT COUNT(*) FROM mirror_state", (), |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 4, "self-healed bookkeeping (4 ticket files)");
}
