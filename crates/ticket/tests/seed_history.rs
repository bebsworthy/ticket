//! TCK-0118 — the one-off git seed (`scripts/seed-history-from-git.py`):
//! a scripted fixture repo whose ticket.md versions walk todo → doing →
//! (retitle: the directory renames) → done, with and without
//! `status_changed:` stamps, plus an uncommitted working-tree move. The
//! seeded file must parse under the strict importer and carry the real
//! transition sequence, pinned to the file's current status + stamp.
//! Skips (passes) when `git` or `python3` is unavailable.

use std::path::Path;
use std::process::Command;

use tempfile::tempdir;
use ticket::mirror::import::parse_ticket_md;
use ticket::model::fold_status_history;

fn have(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .output()
        .is_ok_and(|out| out.status.success())
}

fn git(root: &Path, args: &[&str], date: Option<&str>) {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root).args(args);
    cmd.env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid");
    if let Some(date) = date {
        cmd.env("GIT_COMMITTER_DATE", date)
            .env("GIT_AUTHOR_DATE", date);
    }
    let out = cmd.output().expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn ticket_md(title: &str, status: &str, closed: &str, stamp: Option<&str>) -> String {
    let stamp = stamp
        .map(|value| format!("status_changed: {value}\n"))
        .unwrap_or_default();
    format!(
        "---\nid: TCK-0001\ntitle: {title}\nstatus: {status}\ntheme:\nrelease:\ncreated: \
         2026-08-20T10:00:00Z\nmodified: 2026-08-25T10:00:00Z\nclosed:{closed}\n{stamp}\
         revision: 0123456789abcdef\nblocks: []\nrelated: []\nparent:\n---\n\n# Description\n\
         \nBody.\n"
    )
}

fn write(root: &Path, dir: &str, text: &str) {
    let dir = root.join("docs/tasks").join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ticket.md"), text).unwrap();
}

#[test]
fn the_git_seed_rebuilds_the_transitions_across_a_rename() {
    if !have("git") || !have("python3") {
        eprintln!("skipping: git and python3 are required");
        return;
    }
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    git(root, &["init", "-q", "-b", "main"], None);

    // A ticket git only ever sees closed (filed and closed in one commit):
    // the seed must leave it alone.
    let single =
        ticket_md("Single", "done", " 2026-08-20T11:00:00Z", None).replace("TCK-0001", "TCK-0002");
    write(root, "TCK-0002-Single", &single);
    // v1 (pre-TCK-0108: no stamp): created in todo.
    write(
        root,
        "TCK-0001-First",
        &ticket_md("First", "todo", "", None),
    );
    git(root, &["add", "-A"], None);
    git(
        root,
        &["commit", "-qm", "v1"],
        Some("2026-08-20T12:00:00+02:00"),
    );
    // v2 (still no stamp): moved to doing — the commit time is the move.
    write(
        root,
        "TCK-0001-First",
        &ticket_md("First", "doing", "", None),
    );
    git(
        root,
        &["commit", "-qam", "v2"],
        Some("2026-08-21T09:30:00+02:00"),
    );
    // v3: retitled (the directory renames), status unchanged, stamped.
    std::fs::remove_dir_all(root.join("docs/tasks/TCK-0001-First")).unwrap();
    write(
        root,
        "TCK-0001-Renamed",
        &ticket_md("Renamed", "doing", "", Some("2026-08-21T07:30:00Z")),
    );
    git(root, &["add", "-A"], None);
    git(root, &["commit", "-qm", "v3"], Some("2026-08-22T09:00:00Z"));
    // v4: closed, stamped — the stamp (not the commit time) is the move.
    write(
        root,
        "TCK-0001-Renamed",
        &ticket_md(
            "Renamed",
            "done",
            " 2026-08-23T15:00:00Z",
            Some("2026-08-23T15:00:00Z"),
        ),
    );
    git(
        root,
        &["commit", "-qam", "v4"],
        Some("2026-08-24T08:00:00Z"),
    );
    // Working tree (uncommitted): reopened.
    write(
        root,
        "TCK-0001-Renamed",
        &ticket_md("Renamed", "todo", "", Some("2026-08-25T10:00:00Z")),
    );

    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/seed-history-from-git.py");
    let dry = Command::new("python3")
        .arg(&script)
        .arg(root)
        .output()
        .expect("script runs");
    assert!(
        dry.status.success(),
        "{}",
        String::from_utf8_lossy(&dry.stderr)
    );
    let path = root.join("docs/tasks/TCK-0001-Renamed/ticket.md");
    let log = root.join("docs/tasks/TCK-0001-Renamed/history.log");
    let md_before = std::fs::read(&path).unwrap();
    assert!(!log.exists(), "the dry run writes nothing");

    let out = Command::new("python3")
        .arg(&script)
        .arg(root)
        .arg("--write")
        .output()
        .expect("script runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // TCK-0130: the seed writes history.log and leaves ticket.md alone.
    assert_eq!(std::fs::read(&path).unwrap(), md_before);
    let parsed = parse_ticket_md(&md_before, "TCK-0001").expect("ticket.md parses strictly");
    let bytes = std::fs::read(&log).unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    let tokens: Vec<String> = fold_status_history(&text, &parsed.status)
        .expect("the seeded log folds")
        .iter()
        .map(|entry| entry.token())
        .collect();
    assert_eq!(text, format!("{}\n", tokens.join("\n")), "already folded");
    assert_eq!(
        tokens,
        [
            "todo@2026-08-20T10:00:00Z",
            "doing@2026-08-21T07:30:00Z",
            "done@2026-08-23T15:00:00Z",
            "todo@2026-08-25T10:00:00Z",
        ],
        "{}",
        String::from_utf8_lossy(&bytes)
    );

    // The one-status ticket is untouched (its timeline already shows all
    // git knows), and the run says why.
    let single_path = root.join("docs/tasks/TCK-0002-Single/ticket.md");
    assert_eq!(std::fs::read_to_string(&single_path).unwrap(), single);
    assert!(!root.join("docs/tasks/TCK-0002-Single/history.log").exists());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("git only saw it as done"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Idempotent: a directory that already holds a log is skipped (a
    // re-run never overwrites real history) — and so is a legacy file
    // still carrying a `history:` block.
    std::fs::write(&log, "todo@2026-08-20T10:00:00Z\n").unwrap();
    let legacy = ticket_md("Legacy", "doing", "", Some("2026-08-21T07:30:00Z"))
        .replace("TCK-0001", "TCK-0003")
        .replace(
            "status_changed: 2026-08-21T07:30:00Z\n",
            "status_changed: 2026-08-21T07:30:00Z\nhistory:\n- doing@2026-08-21T07:30:00Z\n",
        );
    write(root, "TCK-0003-Legacy", &legacy);
    let again = Command::new("python3")
        .arg(&script)
        .arg(root)
        .arg("--write")
        .output()
        .expect("script runs");
    assert!(again.status.success());
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "todo@2026-08-20T10:00:00Z\n"
    );
    assert!(!root.join("docs/tasks/TCK-0003-Legacy/history.log").exists());
}
