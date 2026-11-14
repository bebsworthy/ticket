//! TCK-0130: the status history in a union-merged `history.log`.
//!
//! - two real git clones moving the SAME ticket concurrently: with the
//!   committed `.gitattributes` (`merge=union`, written by `ticket init`)
//!   the log merges without a git conflict; `ticket.md`'s status group
//!   still conflicts in git, and once the human picks the side that
//!   matches the log's latest entry `ticket sync` imports the union (exit
//!   0); picking the other side is a ticket conflict until the log gets
//!   the missing entry;
//! - two clones moving DIFFERENT tickets merge clean, end to end;
//! - TCK-j36d: a pulled close (done, canceled, a done→canceled refresh)
//!   keeps the mover's `closed:` stamp — equal revisions, identical
//!   `ticket.md` bytes, a clean tree; both clones closing one ticket
//!   converge on one stamp;
//! - a merge WITHOUT the attribute leaves conflict markers in the log —
//!   the fold skips them and imports the union;
//! - the catch-up: a clean `ticket.md` still carrying a `history:` block
//!   (an upgraded checkout) is rewritten once by `ticket sync` into
//!   `ticket.md` without the block + `history.log` — quietly (no import,
//!   no conflict) and without moving `modified_at`;
//! - `--keep-file` / `--keep-db` accept `<ID>:history.log`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use tempfile::{tempdir, TempDir};

use ticket::clock::now_utc;
use ticket::hashes::file_hash;
use ticket::model::{StatusEntry, TicketStatus};
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::sync::{audit_with, sync_full, sync_with};
use ticket::task::{move_with, new_with};

// --- harness -----------------------------------------------------------------------

struct Sandbox {
    _home: TempDir,
    _registry_dir: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

/// Init a `TCK` project at `project_path` with its own registry and home.
fn sandbox_at(project_path: &Path) -> Sandbox {
    let home = tempdir().expect("home tempdir");
    let registry_dir = tempdir().expect("registry tempdir");
    let registry_path = registry_dir.path().join("projects.toml");
    let mut registry = Registry::at(&registry_path).expect("registry create");
    init_with(
        "TCK",
        Some(project_path.to_str().expect("utf8 path")),
        None,
        false,
        home.path(),
        &std::env::temp_dir(),
        &mut registry,
    )
    .expect("init");
    Sandbox {
        _home: home,
        _registry_dir: registry_dir,
        registry_path,
        project_path: project_path.to_path_buf(),
    }
}

impl Sandbox {
    fn resolved(&self) -> ResolvedProject {
        let registry = Registry::at(&self.registry_path).expect("registry load");
        resolve_with(None, &self.project_path, &registry).expect("resolve")
    }
}

fn new_ticket(resolved: &mut ResolvedProject, title: &str) -> String {
    let out = new_with(resolved, title, TicketStatus::Todo, None, None).expect("task new");
    out.data["id"].as_str().expect("id").to_string()
}

fn owned_dir(resolved: &ResolvedProject, id: &str) -> PathBuf {
    let prefix = format!("{id}-");
    let mut names: Vec<String> = std::fs::read_dir(&resolved.task_dir)
        .expect("task dir")
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_name().to_string_lossy().starts_with(&prefix) && entry.path().is_dir()
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 1, "one dir for {id}: {names:?}");
    resolved.task_dir.join(&names[0])
}

fn tokens(resolved: &ResolvedProject, id: &str) -> Vec<String> {
    resolved
        .store
        .get_ticket(id)
        .unwrap()
        .unwrap()
        .status_history
        .iter()
        .map(StatusEntry::token)
        .collect()
}

fn statuses(resolved: &ResolvedProject, id: &str) -> Vec<String> {
    resolved
        .store
        .get_ticket(id)
        .unwrap()
        .unwrap()
        .status_history
        .into_iter()
        .map(|entry| entry.status)
        .collect()
}

fn git_raw(dir: &Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .expect("git")
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_raw(dir, args);
    assert!(
        out.status.success(),
        "git {args:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn commit_all(dir: &Path, message: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// Merge the other clone's `main`; returns whether git reported a conflict.
fn pull(dir: &Path) -> bool {
    git(dir, &["fetch", "-q", "origin"]);
    !git_raw(dir, &["merge", "-q", "--no-edit", "origin/main"])
        .status
        .success()
}

/// Two clones of one project: A seeds `titles` (and commits), B clones
/// and adopts; each has the other as `origin`. `attributes: false` drops
/// the `.gitattributes` before the seed commit (a pre-TCK-0130 repo).
struct Clones {
    _world: TempDir,
    a_path: PathBuf,
    b_path: PathBuf,
    _a_sb: Sandbox,
    _b_sb: Sandbox,
    a: ResolvedProject,
    b: ResolvedProject,
    ids: Vec<String>,
}

fn clones(titles: &[&str], attributes: bool) -> Clones {
    let world = tempdir().unwrap();
    let a_path = world.path().join("a");
    let b_path = world.path().join("b");
    std::fs::create_dir_all(&a_path).unwrap();
    git(&a_path, &["init", "-q", "-b", "main"]);
    // TCK-0133 retired `_board.md` (each ticket.md carries its `rank:`).
    std::fs::write(a_path.join(".gitignore"), "/.ticket/\n").unwrap();
    let a_sb = sandbox_at(&a_path);
    let attrs = std::fs::read_to_string(a_path.join(".gitattributes")).expect("init wrote it");
    assert!(
        attrs.contains("docs/tasks/**/history.log merge=union"),
        "{attrs}"
    );
    if !attributes {
        std::fs::remove_file(a_path.join(".gitattributes")).unwrap();
    }
    let mut a = a_sb.resolved();
    let ids: Vec<String> = titles.iter().map(|t| new_ticket(&mut a, t)).collect();
    // TCK-0132: the first sync writes the theme registry mirror (`_themes/`).
    ticket::sync::sync_with(&a, false, false, false).expect("seed sync");
    commit_all(&a_path, "seed");
    git(
        world.path(),
        &[
            "clone",
            "-q",
            a_path.to_str().unwrap(),
            b_path.to_str().unwrap(),
        ],
    );
    git(&b_path, &["checkout", "-q", "-B", "main"]);
    let b_sb = sandbox_at(&b_path);
    if !attributes {
        // B's init re-creates it; keep the pre-TCK-0130 world.
        std::fs::remove_file(b_path.join(".gitattributes")).unwrap();
    }
    let b = b_sb.resolved();
    let out = sync_with(&b, false, false, false).expect("adopt");
    assert_eq!(
        out.data["adoptions"].as_array().unwrap().len(),
        titles.len(),
        "{}",
        out.markdown
    );
    assert_eq!(
        git(&b_path, &["status", "--porcelain"]),
        "",
        "adoption is byte-stable (history.log included)"
    );
    git(
        &a_path,
        &["remote", "add", "origin", b_path.to_str().unwrap()],
    );
    Clones {
        _world: world,
        a_path,
        b_path,
        _a_sb: a_sb,
        _b_sb: b_sb,
        a,
        b,
        ids,
    }
}

/// Distinct second-precision stamps for the two sides' moves (two
/// seconds: a write right after another can be stamped one second ahead
/// — `modified_at` is strictly monotonic).
fn next_second() {
    std::thread::sleep(Duration::from_millis(2100));
}

// --- two clones, real git ------------------------------------------------------------

#[test]
fn moves_of_different_tickets_merge_clean_end_to_end() {
    let mut c = clones(&["First", "Second"], true);
    let (x, y) = (c.ids[0].clone(), c.ids[1].clone());
    move_with(&mut c.a, &x, TicketStatus::Doing).expect("a moves x");
    commit_all(&c.a_path, "a: x doing");
    move_with(&mut c.b, &y, TicketStatus::Done).expect("b moves y");
    commit_all(&c.b_path, "b: y done");
    assert!(!pull(&c.b_path), "different tickets never conflict");
    let out = sync_with(&c.b, false, false, false).expect("import");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(statuses(&c.b, &x), ["todo", "doing"]);
    assert_eq!(statuses(&c.b, &y), ["todo", "done"]);
    assert_eq!(git(&c.b_path, &["status", "--porcelain"]), "");
}

#[test]
fn concurrent_moves_of_one_ticket_union_merge_the_log() {
    let mut c = clones(&["Shared"], true);
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Doing).expect("a moves");
    commit_all(&c.a_path, "a: doing");
    next_second();
    // TCK-j36d: a close — the pulled side stamps `closed:` with the move's
    // time, not the import's.
    move_with(&mut c.b, &id, TicketStatus::Done).expect("b moves");
    commit_all(&c.b_path, "b: done");
    let a_tokens = tokens(&c.a, &id);
    let b_tokens = tokens(&c.b, &id);

    // B merges A: ticket.md's status group conflicts in git; the log
    // never does (merge=union).
    assert!(pull(&c.b_path), "the status lines conflict in ticket.md");
    let rel_dir = owned_dir(&c.b, &id)
        .file_name()
        .map(|name| format!("docs/tasks/{}", name.to_string_lossy()))
        .unwrap();
    let unmerged = git(&c.b_path, &["diff", "--name-only", "--diff-filter=U"]);
    assert_eq!(
        unmerged.trim(),
        format!("{rel_dir}/ticket.md"),
        "{unmerged}"
    );
    let log = std::fs::read_to_string(c.b_path.join(&rel_dir).join("history.log")).unwrap();
    assert!(!log.contains("<<<<<<<"), "{log}");
    for token in a_tokens.iter().chain(&b_tokens) {
        assert!(log.contains(token.as_str()), "{token} in {log}");
    }

    // The human keeps B's side (done — the latest entry): imports clean.
    git(
        &c.b_path,
        &["checkout", "--ours", &format!("{rel_dir}/ticket.md")],
    );
    commit_all(&c.b_path, "merge");
    let out = sync_with(&c.b, false, false, false).expect("import");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(statuses(&c.b, &id), ["todo", "doing", "done"]);
    let ticket = c.b.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.status, "done");
    let last = ticket.status_history.last().unwrap().at.clone();
    assert_eq!(ticket.status_changed_at, last);
    assert_eq!(ticket.closed_at.as_deref(), Some(last.as_str()));
    assert_eq!(
        git(&c.b_path, &["status", "--porcelain"]),
        format!(" M {rel_dir}/history.log\n"),
        "the regeneration lands the folded (sorted) log"
    );
    commit_all(&c.b_path, "b: fold");

    // A takes the merge (fast-forward) and converges on the same history
    // — and on B's close stamp, though it imports a second later.
    next_second();
    assert!(!pull(&c.a_path));
    let out = sync_with(&c.a, false, false, false).expect("a imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(tokens(&c.a, &id), tokens(&c.b, &id));
    let a_ticket = c.a.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(a_ticket.status, "done");
    assert_eq!(a_ticket.closed_at.as_deref(), Some(last.as_str()));
    assert_eq!(a_ticket.status_changed_at, last);
    assert_eq!(a_ticket.revision, ticket.revision);
    assert_eq!(git(&c.a_path, &["status", "--porcelain"]), "");
}

/// The pulled side of a close (TCK-j36d): B fast-forwards onto A's commit
/// and syncs; both clones then hold the same `closed_at` and revision, the
/// same `ticket.md` bytes, and B's tree stays clean.
fn assert_pulled_side_agrees(c: &Clones, id: &str) {
    // Import time is strictly later than the move: a regression to
    // stamping now() cannot pass by landing in the same second.
    next_second();
    assert!(!pull(&c.b_path), "a fast-forward");
    let out = sync_with(&c.b, false, false, false).expect("b imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let a_ticket = c.a.store.get_ticket(id).unwrap().unwrap();
    let b_ticket = c.b.store.get_ticket(id).unwrap().unwrap();
    assert_eq!(b_ticket.status, a_ticket.status);
    assert!(a_ticket.closed_at.is_some());
    assert_eq!(b_ticket.closed_at, a_ticket.closed_at);
    assert_eq!(
        b_ticket.closed_at.as_deref(),
        Some(b_ticket.status_changed_at.as_str())
    );
    assert_eq!(b_ticket.revision, a_ticket.revision);
    let a_md = std::fs::read(owned_dir(&c.a, id).join("ticket.md")).unwrap();
    let b_md = std::fs::read(owned_dir(&c.b, id).join("ticket.md")).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&b_md),
        String::from_utf8_lossy(&a_md)
    );
    assert_eq!(git(&c.b_path, &["status", "--porcelain"]), "");
}

#[test]
fn pulled_close_keeps_the_movers_closed_stamp() {
    let mut c = clones(&["Closing"], true);
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Done).expect("a closes");
    commit_all(&c.a_path, "a: done");
    assert_pulled_side_agrees(&c, &id);
}

#[test]
fn pulled_cancel_keeps_the_movers_closed_stamp() {
    let mut c = clones(&["Canceling"], true);
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Canceled).expect("a cancels");
    commit_all(&c.a_path, "a: canceled");
    assert_pulled_side_agrees(&c, &id);
}

#[test]
fn pulled_closed_to_closed_move_refreshes_to_the_movers_stamp() {
    let mut c = clones(&["Refreshing"], true);
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Done).expect("a closes");
    commit_all(&c.a_path, "a: done");
    assert_pulled_side_agrees(&c, &id);
    let first = c.b.store.get_ticket(&id).unwrap().unwrap().closed_at;
    next_second();
    move_with(&mut c.a, &id, TicketStatus::Canceled).expect("a cancels");
    commit_all(&c.a_path, "a: canceled");
    assert_pulled_side_agrees(&c, &id);
    let second = c.b.store.get_ticket(&id).unwrap().unwrap().closed_at;
    assert_ne!(second, first, "closed→closed refreshes the stamp");
}

/// Register the field-level `ticket.md` merge driver (TCK-0135) in `dir`
/// with the built binary — the in-process `init_with` skips it.
fn register_driver(dir: &Path) {
    let command =
        ticket::project::git_driver::driver_command(Path::new(env!("CARGO_BIN_EXE_ticket")));
    git(
        dir,
        &[
            "config",
            "--local",
            "merge.ticket.name",
            ticket::project::git_driver::DRIVER_NAME,
        ],
    );
    git(dir, &["config", "--local", "merge.ticket.driver", &command]);
}

#[test]
fn both_clones_closing_one_ticket_converge_on_one_closed_stamp() {
    let mut c = clones(&["Both close"], true);
    register_driver(&c.a_path);
    register_driver(&c.b_path);
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Done).expect("a closes");
    commit_all(&c.a_path, "a: done");
    next_second();
    move_with(&mut c.b, &id, TicketStatus::Done).expect("b closes");
    commit_all(&c.b_path, "b: done");

    // The driver merges the same status (the earlier stamp, A's); the log
    // unions and its fold collapses the repeated `done`, keeping the
    // earliest. B's own `done` entry is folded away, so B's sync reads the
    // log as diverged (TCK-0134 R2) until the human keeps the file.
    assert!(!pull(&c.b_path), "the driver merges a same-status move");
    let rel_dir = owned_dir(&c.b, &id)
        .file_name()
        .map(|name| format!("docs/tasks/{}", name.to_string_lossy()))
        .unwrap();
    let merged = std::fs::read_to_string(c.b_path.join(&rel_dir).join("ticket.md")).unwrap();
    let a_ticket = c.a.store.get_ticket(&id).unwrap().unwrap();
    let a_stamp = a_ticket.status_changed_at;
    assert!(
        merged.contains(&format!("status_changed: {a_stamp}\n")),
        "the driver keeps the earlier stamp: {merged}"
    );
    let out = sync_with(&c.b, false, false, false).expect("b audits");
    assert!(
        out.markdown.contains("history diverged"),
        "{}",
        out.markdown
    );
    let keep = format!("{rel_dir}/ticket.md");
    let out = sync_full(&c.b, Some(&keep), None, false, false, false, false).expect("keep file");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let b_ticket = c.b.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(b_ticket.status_changed_at, a_stamp);
    assert_eq!(b_ticket.closed_at.as_deref(), Some(a_stamp.as_str()));
    if !git(&c.b_path, &["status", "--porcelain"]).is_empty() {
        commit_all(&c.b_path, "b: regenerate");
    }
    assert!(!pull(&c.a_path), "a fast-forwards onto the merge");
    let out = sync_with(&c.a, false, false, false).expect("a imports");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);

    let a_ticket = c.a.store.get_ticket(&id).unwrap().unwrap();
    let b_ticket = c.b.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(a_ticket.status, "done");
    assert_eq!(b_ticket.status, "done");
    assert!(a_ticket.closed_at.is_some());
    assert_eq!(a_ticket.closed_at, b_ticket.closed_at);
    assert_eq!(
        a_ticket.closed_at.as_deref(),
        Some(a_ticket.status_changed_at.as_str())
    );
    assert_eq!(a_ticket.status_changed_at, b_ticket.status_changed_at);
    assert_eq!(a_ticket.revision, b_ticket.revision);
    assert_eq!(tokens(&c.a, &id), tokens(&c.b, &id));
    assert_eq!(git(&c.a_path, &["status", "--porcelain"]), "");
    assert_eq!(git(&c.b_path, &["status", "--porcelain"]), "");
}

#[test]
fn picking_the_older_status_is_a_conflict_until_the_log_agrees() {
    let mut c = clones(&["Shared"], true);
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Doing).expect("a moves");
    commit_all(&c.a_path, "a: doing");
    next_second();
    move_with(&mut c.b, &id, TicketStatus::Done).expect("b moves");
    commit_all(&c.b_path, "b: done");
    assert!(pull(&c.b_path));
    let dir = owned_dir(&c.b, &id);
    let rel_dir = dir
        .file_name()
        .map(|name| format!("docs/tasks/{}", name.to_string_lossy()))
        .unwrap();
    // The human keeps A's side (doing) — but done@… is the log's latest.
    git(
        &c.b_path,
        &["checkout", "--theirs", &format!("{rel_dir}/ticket.md")],
    );
    commit_all(&c.b_path, "merge");
    let before = tokens(&c.b, &id);
    let out = sync_with(&c.b, false, false, false).expect("sync");
    let records = out.data["conflicts"].as_array().unwrap();
    assert_eq!(
        records.len(),
        2,
        "ticket.md + history.log: {}",
        out.markdown
    );
    assert!(
        out.markdown.contains("does not match status: doing"),
        "{}",
        out.markdown
    );
    assert_eq!(tokens(&c.b, &id), before, "nothing applied");
    assert_eq!(c.b.store.get_ticket(&id).unwrap().unwrap().status, "done");

    // The hint's second fix: append the status ticket.md names.
    let mut log = std::fs::read_to_string(dir.join("history.log")).unwrap();
    log.push_str(&format!("doing@{}\n", now_utc()));
    std::fs::write(dir.join("history.log"), log).unwrap();
    let out = sync_with(&c.b, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(statuses(&c.b, &id), ["todo", "doing", "done", "doing"]);
    assert_eq!(c.b.store.get_ticket(&id).unwrap().unwrap().status, "doing");
}

#[test]
fn a_merge_without_the_attribute_leaves_markers_the_fold_skips() {
    let mut c = clones(&["Shared"], false);
    let id = c.ids[0].clone();
    move_with(&mut c.a, &id, TicketStatus::Doing).expect("a moves");
    commit_all(&c.a_path, "a: doing");
    next_second();
    move_with(&mut c.b, &id, TicketStatus::Done).expect("b moves");
    commit_all(&c.b_path, "b: done");
    assert!(pull(&c.b_path));
    let dir = owned_dir(&c.b, &id);
    let rel_dir = dir
        .file_name()
        .map(|name| format!("docs/tasks/{}", name.to_string_lossy()))
        .unwrap();
    let log = std::fs::read_to_string(dir.join("history.log")).unwrap();
    assert!(log.contains("<<<<<<<"), "plain merge conflicts: {log}");
    // The human resolves ticket.md and commits the log as git left it.
    git(
        &c.b_path,
        &["checkout", "--ours", &format!("{rel_dir}/ticket.md")],
    );
    commit_all(&c.b_path, "merge");
    let out = sync_with(&c.b, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(statuses(&c.b, &id), ["todo", "doing", "done"]);
    let log = std::fs::read_to_string(dir.join("history.log")).unwrap();
    assert!(!log.contains("<<<<<<<"), "regenerated: {log}");
}

// --- the catch-up of old `history:` frontmatter ----------------------------------------

/// The pre-TCK-0130 render: the current one plus the `history:` block
/// after `status_changed:` — and NO `history.log` (an old binary never
/// wrote one). Recorded as generated, exactly what an upgrade finds.
fn plant_history_block(resolved: &ResolvedProject, id: &str) -> String {
    let ticket = resolved.store.get_ticket(id).unwrap().unwrap();
    let dir = owned_dir(resolved, id);
    let current = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    let mut block = String::from("history:\n");
    for entry in &ticket.status_history {
        block.push_str(&format!("- {}\n", entry.token()));
    }
    let stamp = format!("status_changed: {}\n", ticket.status_changed_at);
    let old = current.replacen(&stamp, &format!("{stamp}{block}"), 1);
    assert_ne!(old, current);
    std::fs::write(dir.join("ticket.md"), &old).unwrap();
    std::fs::remove_file(dir.join("history.log")).unwrap();
    let rel_dir = format!("docs/tasks/{}", dir.file_name().unwrap().to_string_lossy());
    resolved
        .store
        .mirror_delete_path(&format!("{rel_dir}/history.log"))
        .unwrap();
    resolved
        .store
        .mirror_record(
            &format!("{rel_dir}/ticket.md"),
            &file_hash(old.as_bytes()),
            &now_utc(),
            &ticket.revision,
        )
        .unwrap();
    old
}

#[test]
fn a_clean_history_block_is_caught_up_into_the_log_once_and_quietly() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Upgraded");
    move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    let before = resolved.store.get_ticket(&id).unwrap().unwrap();
    plant_history_block(&resolved, &id);

    // Read-only audit: clean (recorded bytes), outdated, nothing missing.
    let audit = audit_with(&resolved, false).expect("audit");
    assert_eq!(audit.data["counts"]["conflicts"], 0, "{}", audit.markdown);
    assert_eq!(audit.data["counts"]["missing"], 0, "{}", audit.markdown);
    assert_eq!(audit.data["outdated"], 1, "{}", audit.markdown);

    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(out.data["reformatted"], 1, "{}", out.markdown);
    assert_eq!(out.data["imports"], serde_json::json!([]), "quiet");
    let after = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(after.modified_at, before.modified_at, "modified_at kept");
    assert_eq!(after.revision, before.revision);
    let dir = owned_dir(&resolved, &id);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(!text.contains("history:"), "{text}");
    assert_eq!(
        std::fs::read_to_string(dir.join("history.log")).unwrap(),
        format!(
            "todo@{}\ndoing@{}\n",
            before.status_history[0].at, before.status_history[1].at
        )
    );
    // Once.
    let again = sync_with(&resolved, false, false, false).expect("sync");
    assert!(
        again.data.get("reformatted").is_none(),
        "{}",
        again.markdown
    );
    assert!(again.data.get("outdated").is_none(), "{}", again.markdown);
}

#[test]
fn a_hand_edited_history_block_still_imports_and_moves_to_the_log() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Upgraded edit");
    let old = plant_history_block(&resolved, &id);
    // The human backdates a move in the old block (a hand edit: drifted).
    let created = resolved
        .store
        .get_ticket(&id)
        .unwrap()
        .unwrap()
        .status_history[0]
        .at
        .clone();
    let edited = old.replace(
        &format!("history:\n- todo@{created}\n"),
        &format!("history:\n- backlog@2026-01-01T00:00:00Z\n- todo@{created}\n"),
    );
    assert_ne!(edited, old);
    let dir = owned_dir(&resolved, &id);
    std::fs::write(dir.join("ticket.md"), edited).unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(statuses(&resolved, &id), ["backlog", "todo"]);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(!text.contains("history:"), "{text}");
    assert!(std::fs::read_to_string(dir.join("history.log"))
        .unwrap()
        .starts_with("backlog@2026-01-01T00:00:00Z\n"));
}

// --- resolution -------------------------------------------------------------------------

/// A both-sides conflict on the log: the database moved (a direct write
/// outside the import pass — the `conflicted()` precedent) and the log
/// was hand-edited.
fn conflicted_log(resolved: &mut ResolvedProject, id: &str) -> PathBuf {
    let dir = owned_dir(resolved, id);
    let created = resolved
        .store
        .get_ticket(id)
        .unwrap()
        .unwrap()
        .status_history[0]
        .at
        .clone();
    std::fs::write(
        dir.join("history.log"),
        format!("backlog@2026-01-01T00:00:00Z\ntodo@{created}\n"),
    )
    .unwrap();
    resolved
        .store
        .update_ticket(
            id,
            &ticket::store::TicketPatch {
                title: Some("Moved underneath".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let out = sync_with(resolved, false, false, false).expect("sync");
    let records = out.data["conflicts"].as_array().unwrap();
    assert_eq!(records.len(), 1, "{}", out.markdown);
    assert!(
        records[0]["path"]
            .as_str()
            .unwrap()
            .ends_with("/history.log"),
        "{}",
        out.markdown
    );
    owned_dir(resolved, id)
}

#[test]
fn keep_file_on_the_log_imports_it() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Keep file");
    conflicted_log(&mut resolved, &id);
    let spec = format!("{id}:history.log");
    let out = sync_full(&resolved, Some(&spec), None, false, false, false, false).expect("keep");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(statuses(&resolved, &id), ["backlog", "todo"]);
    let again = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(again.data["counts"]["conflicts"], 0, "{}", again.markdown);
}

#[test]
fn keep_db_on_the_log_archives_and_regenerates_it() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Keep db");
    let before = tokens(&resolved, &id);
    let dir = conflicted_log(&mut resolved, &id);
    let spec = format!("{id}:history.log");
    let out = sync_full(&resolved, None, Some(&spec), false, false, false, false).expect("keep");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(tokens(&resolved, &id), before);
    let log = std::fs::read_to_string(dir.join("history.log")).unwrap();
    assert_eq!(log, format!("{}\n", before.join("\n")));
    let archived = std::fs::read_dir(project.path().join(".ticket/lost+found"))
        .unwrap()
        .count();
    assert_eq!(archived, 1);
}

#[test]
fn a_deleted_log_is_a_conflict_and_keep_db_restores_it() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Deleted log");
    let dir = owned_dir(&resolved, &id);
    let log = std::fs::read_to_string(dir.join("history.log")).unwrap();
    std::fs::remove_file(dir.join("history.log")).unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    assert!(out.markdown.contains("deleted while"), "{}", out.markdown);
    let spec = format!("{id}:history.log");
    let out = sync_full(&resolved, None, Some(&spec), false, false, false, false).expect("keep");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(
        std::fs::read_to_string(dir.join("history.log")).unwrap(),
        log
    );
}
