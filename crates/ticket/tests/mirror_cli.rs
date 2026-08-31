//! TCK-0010 mirror tests through the real binary: the git-repo rename path
//! (`git mv` — asserted via `git status --porcelain` rename records), the
//! non-git plain-rename path, the git-failure fallback warning, the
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

fn db(project: &TempDir) -> Connection {
    Connection::open(project.path().join(".ticket").join("ticket.db")).unwrap()
}

fn porcelain(project: &TempDir) -> String {
    let out = std::process::Command::new("git")
        .current_dir(project.path())
        .args(["status", "--porcelain"])
        .output()
        .expect("git status");
    String::from_utf8(out.stdout).expect("utf8 porcelain")
}

// --- rename paths ---------------------------------------------------------------------

#[test]
fn git_repo_title_change_moves_the_directory_with_git_mv() {
    let (registry, project) = sandbox(true);
    let id = new_ticket(&registry, &project, "Old title here");
    let task_dir = project.path().join("docs/tasks");
    let old_dir = task_dir.join("TCK-0001-Old_Title_Here");
    assert!(
        old_dir.is_dir(),
        "mirror directory exists: {}",
        old_dir.display()
    );

    // git mv operates on tracked entries: commit the baseline first, so
    // the rename shows as R in porcelain (delete+add would show A/D).
    for command in [vec!["add", "-A"], vec!["commit", "-q", "-m", "baseline"]] {
        let status = std::process::Command::new("git")
            .current_dir(project.path())
            .args(&command)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .status()
            .expect("git baseline");
        assert!(status.success(), "git {command:?} failed");
    }

    update_title(&registry, &project, &id, "New title here");
    let new_dir = task_dir.join("TCK-0001-New_Title_Here");
    assert!(new_dir.is_dir(), "renamed directory exists");
    assert!(!old_dir.exists(), "old directory is gone");
    let porcelain = porcelain(&project);
    // ticket.md is R+M (renamed by git mv, then rewritten by the render);
    // the untouched files are plain renames.
    assert!(
        porcelain.contains(
            "RM docs/tasks/TCK-0001-Old_Title_Here/ticket.md -> \
             docs/tasks/TCK-0001-New_Title_Here/ticket.md"
        ) && porcelain.contains(
            "R  docs/tasks/TCK-0001-Old_Title_Here/spec.md -> \
             docs/tasks/TCK-0001-New_Title_Here/spec.md"
        ),
        "git mv records renames (porcelain R):\n{porcelain}"
    );
    // The moved files are the live render (title updated inside, too).
    let text = std::fs::read_to_string(new_dir.join("ticket.md")).unwrap();
    assert!(text.contains("title: New title here"));
}

#[test]
fn non_git_title_change_is_a_plain_rename_without_warnings() {
    let (registry, project) = sandbox(false);
    let id = new_ticket(&registry, &project, "Before rename");
    update_title(&registry, &project, &id, "After rename");
    let task_dir = project.path().join("docs/tasks");
    assert!(!task_dir.join("TCK-0001-Before_Rename").exists());
    let dir = task_dir.join("TCK-0001-After_Rename");
    assert!(dir.is_dir());
    for name in ["ticket.md", "spec.md", "questions.md"] {
        assert!(dir.join(name).is_file(), "{name} present");
    }
}

#[test]
fn git_failure_falls_back_to_a_plain_rename_with_a_warning() {
    let (registry, project) = sandbox(true);
    let id = new_ticket(&registry, &project, "Untracked source");
    // No `git add`: `git mv` refuses untracked sources → fallback expected.
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "update"])
        .write_stdin(r#"{"title":"Renamed anyway"}"#)
        .assert()
        .code(0)
        .stderr(contains("falling back to a plain rename"));
    let task_dir = project.path().join("docs/tasks");
    assert!(!task_dir.join("TCK-0001-Untracked_Source").exists());
    assert!(task_dir.join("TCK-0001-Renamed_Anyway").is_dir());
}

#[test]
fn hand_deleted_directory_is_regenerated_with_a_warning() {
    let (registry, project) = sandbox(false);
    let id = new_ticket(&registry, &project, "Survivor");
    let dir = project.path().join("docs/tasks/TCK-0001-Survivor");
    std::fs::remove_dir_all(&dir).unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "move", "doing"])
        .assert()
        .code(0)
        .stderr(contains("warning: mirror directory for TCK-0001 is gone"));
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
    let registered = task_dir.join("TCK-0001-Moved_By_Hand");
    let hand_renamed = task_dir.join("TCK-0001-Moved_By_Hand_Renamed");
    // The rows still name `registered`, the directory on disk does not
    // exist under that name anymore — but the ticket's directory is found.
    std::fs::rename(&registered, &hand_renamed).unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", &id, "move", "doing"])
        .assert()
        .code(0)
        .stderr(contains(
            "warning: stale mirror_state rows for TCK-0001 (registered under \
             docs/tasks/TCK-0001-Moved_By_Hand, which does not exist)",
        ))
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
    // 3 ticket files + the board-order file (TCK-0080).
    assert_eq!(rows.len(), 4, "{rows:?}");
    assert_eq!(
        rows.iter()
            .filter(|path| path.starts_with("docs/tasks/TCK-0001-Moved_By_Hand/"))
            .count(),
        3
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
    let dir = project.path().join("docs/tasks/TCK-0001-Crash_Window");
    let before = std::fs::read(dir.join("ticket.md")).unwrap();
    let before_row: (String, String) = db(&project)
        .query_row(
            "SELECT hash, ticket_revision FROM mirror_state \
             WHERE path = 'docs/tasks/TCK-0001-Crash_Window/ticket.md'",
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
            "SELECT status FROM tickets WHERE id = 'TCK-0001'",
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
            "SELECT revision FROM tickets WHERE id = 'TCK-0001'",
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
    assert_eq!(
        rows, 4,
        "self-healed bookkeeping (3 ticket files + the board file)"
    );
}
