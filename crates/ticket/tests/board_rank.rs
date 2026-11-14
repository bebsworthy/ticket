//! TCK-0133: the board rank lives in each ticket's `ticket.md` (`rank:`)
//! instead of the shared `_board.md`.
//!
//! - the render, the parse (range-checked) and the import rules: a
//!   rank-only edit reorders without moving the revision; a pulled move
//!   keeps the file's rank; a status-only edit appends; a closed status
//!   ignores the line;
//! - `resolve_rank_markers`: a git conflict on the rank line alone takes
//!   the lower key; any other hunk stays a conflict;
//! - adoption keeps the file rank (a fresh clone restores every column);
//!   equal keys order by `(created_at, id)` and the next insert between
//!   them re-spaces the run narrowly;
//! - the catch-up adds `rank:` to clean upgraded files quietly, and the
//!   one-time retirement of `_board.md`;
//! - two real git clones: drags of different cards merge clean; both
//!   dragging one card conflicts on the rank line only and imports the
//!   lower key; both appending to one tail gives equal keys, the same
//!   order on both sides, and a later drag between them heals.

use std::path::{Path, PathBuf};

use serde_json::json;
use tempfile::{tempdir, TempDir};

use ticket::clock::now_utc;
use ticket::hashes::file_hash;
use ticket::mirror::import::{parse_ticket_md, resolve_rank_markers};
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::BoardPosition;
use ticket::sync::{audit_with, sync_with};
use ticket::task::order::order_get_with;
use ticket::task::{move_positioned_with, move_with, new_with};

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

fn ticket_md(resolved: &ResolvedProject, id: &str) -> String {
    std::fs::read_to_string(owned_dir(resolved, id).join("ticket.md")).expect("ticket.md")
}

/// Replace the `rank:` line of a ticket's `ticket.md` (a hand edit).
fn set_rank_line(resolved: &ResolvedProject, id: &str, line: &str) {
    let path = owned_dir(resolved, id).join("ticket.md");
    let text = std::fs::read_to_string(&path).unwrap();
    let edited: Vec<&str> = text
        .lines()
        .map(|l| if l.starts_with("rank:") { line } else { l })
        .collect();
    std::fs::write(&path, format!("{}\n", edited.join("\n"))).unwrap();
}

fn rank_of(resolved: &ResolvedProject, id: &str) -> Option<String> {
    resolved.store.get_ticket(id).unwrap().unwrap().card_rank
}

fn column(resolved: &ResolvedProject, status: TicketStatus) -> Vec<String> {
    order_get_with(resolved, status).expect("order get").data["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_string())
        .collect()
}

fn conflicts(out: &ticket::envelope::Output) -> u64 {
    out.data["counts"]["conflicts"].as_u64().unwrap()
}

// --- render + parse ------------------------------------------------------------------

#[test]
fn rank_renders_as_its_own_group_and_round_trips() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let a = new_ticket(&mut resolved, "Alpha");
    let b = new_ticket(&mut resolved, "Beta");
    // Creation appends to the column tail: one step, then two.
    assert_eq!(rank_of(&resolved, &a).as_deref(), Some("000000065536"));
    assert_eq!(rank_of(&resolved, &b).as_deref(), Some("000000131072"));
    let text = ticket_md(&resolved, &b);
    assert!(text.contains("\nparent:\n\nrank: 131072\n---\n"), "{text}");
    assert_eq!(
        parse_ticket_md(text.as_bytes(), &b).unwrap().rank,
        Some(131072)
    );
    // Closed: a bare line.
    move_with(&mut resolved, &a, TicketStatus::Done).unwrap();
    assert!(ticket_md(&resolved, &a).contains("\n\nrank:\n---\n"));
    assert_eq!(
        parse_ticket_md(ticket_md(&resolved, &a).as_bytes(), &a)
            .unwrap()
            .rank,
        None
    );
    // A clean project audits clean.
    let out = audit_with(&resolved, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert!(out.data.get("outdated").is_none(), "{}", out.markdown);
}

#[test]
fn a_drag_rewrites_only_the_rank_line_and_keeps_the_revision() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let a = new_ticket(&mut resolved, "Alpha");
    let b = new_ticket(&mut resolved, "Beta");
    let before = ticket_md(&resolved, &b);
    let revision = resolved.store.get_ticket(&b).unwrap().unwrap().revision;
    move_positioned_with(
        &mut resolved,
        &b,
        TicketStatus::Todo,
        Some(BoardPosition::Top),
    )
    .unwrap();
    let after = ticket_md(&resolved, &b);
    let diff: Vec<(&str, &str)> = before
        .lines()
        .zip(after.lines())
        .filter(|(x, y)| x != y)
        .collect();
    assert_eq!(diff, [("rank: 131072", "rank: 32768")]);
    assert_eq!(
        resolved.store.get_ticket(&b).unwrap().unwrap().revision,
        revision
    );
    assert_eq!(
        column(&resolved, TicketStatus::Todo),
        [b.clone(), a.clone()]
    );
}

#[test]
fn out_of_range_and_non_integer_ranks_conflict_with_the_file_preserved() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let a = new_ticket(&mut resolved, "Alpha");
    for line in ["rank: 0", "rank: -3", "rank: 1000000000000", "rank: soon"] {
        set_rank_line(&resolved, &a, line);
        let before = ticket_md(&resolved, &a);
        let out = sync_with(&resolved, false, false, false).unwrap();
        assert_eq!(conflicts(&out), 1, "{line}: {}", out.markdown);
        assert!(out.markdown.contains("rank"), "{line}: {}", out.markdown);
        assert_eq!(ticket_md(&resolved, &a), before, "{line}: file preserved");
        assert_eq!(rank_of(&resolved, &a).as_deref(), Some("000000065536"));
    }
    let err = parse_ticket_md(
        ticket_md(&resolved, &a)
            .replace("rank: soon", "rank: 0")
            .as_bytes(),
        &a,
    )
    .unwrap_err();
    assert!(err.message.contains("out of range"), "{}", err.message);
    assert!(err.message.contains("(line "), "{}", err.message);
}

// --- import ----------------------------------------------------------------------------

#[test]
fn a_rank_only_edit_reorders_and_moves_modified_at_not_the_revision() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let a = new_ticket(&mut resolved, "Alpha");
    let b = new_ticket(&mut resolved, "Beta");
    let old = resolved.store.get_ticket(&b).unwrap().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    set_rank_line(&resolved, &b, "rank: 100");
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(out.data["imports"][0]["fields"], json!(["rank"]));
    let new = resolved.store.get_ticket(&b).unwrap().unwrap();
    assert_eq!(new.card_rank.as_deref(), Some("000000000100"));
    assert_eq!(new.revision, old.revision, "order is not revision-covered");
    assert!(new.modified_at > old.modified_at);
    assert_eq!(
        column(&resolved, TicketStatus::Todo),
        [b.clone(), a.clone()]
    );
    // A missing or bare line is never an edit: regeneration re-adds it.
    set_rank_line(&resolved, &b, "rank:");
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(rank_of(&resolved, &b).as_deref(), Some("000000000100"));
    assert!(ticket_md(&resolved, &b).contains("\nrank: 100\n"));
}

#[test]
fn a_status_edit_with_a_new_rank_keeps_it_and_alone_appends() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let d1 = new_ticket(&mut resolved, "Doing one");
    move_with(&mut resolved, &d1, TicketStatus::Doing).unwrap();
    let d2 = new_ticket(&mut resolved, "Doing two");
    move_with(&mut resolved, &d2, TicketStatus::Doing).unwrap();
    let x = new_ticket(&mut resolved, "Mover");
    let y = new_ticket(&mut resolved, "Plain mover");
    // A pulled move: status and rank change together → the file's place.
    let path = owned_dir(&resolved, &x).join("ticket.md");
    let text = std::fs::read_to_string(&path).unwrap();
    let text = text.replace("status: todo", "status: doing");
    std::fs::write(&path, &text).unwrap();
    set_rank_line(&resolved, &x, "rank: 7");
    // A status-only hand edit (rank left at the old key) → the tail.
    let path = owned_dir(&resolved, &y).join("ticket.md");
    let text = std::fs::read_to_string(&path)
        .unwrap()
        .replace("status: todo", "status: doing");
    std::fs::write(&path, text).unwrap();
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(rank_of(&resolved, &x).as_deref(), Some("000000000007"));
    assert_eq!(
        column(&resolved, TicketStatus::Doing),
        [x.clone(), d1.clone(), d2.clone(), y.clone()]
    );
    // A rank on a closed status is ignored (the file regenerates bare).
    let path = owned_dir(&resolved, &d1).join("ticket.md");
    let text = std::fs::read_to_string(&path)
        .unwrap()
        .replace("status: doing", "status: done");
    std::fs::write(&path, text).unwrap();
    set_rank_line(&resolved, &d1, "rank: 3");
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(rank_of(&resolved, &d1), None);
    assert!(ticket_md(&resolved, &d1).contains("\n\nrank:\n---\n"));
}

// --- conflict markers --------------------------------------------------------------------

const FRONT: &str = "---\nid: TCK-k3v9\n\ntitle: T\n\nstatus: todo\n\nparent:\n\n";
const TAIL: &str = "---\n\n# Description\n";

#[test]
fn rank_only_hunks_take_the_lower_key() {
    // Two-way.
    let text =
        format!("{FRONT}<<<<<<< HEAD\nrank: 900\n=======\nrank: 300\n>>>>>>> origin/main\n{TAIL}");
    let resolved = resolve_rank_markers(&text);
    assert_eq!(resolved, format!("{FRONT}rank: 300\n{TAIL}"));
    assert_eq!(
        parse_ticket_md(text.as_bytes(), "TCK-k3v9").unwrap().rank,
        Some(300)
    );
    // diff3, with a longer marker.
    let text = format!(
        "{FRONT}<<<<<<<< ours\nrank: 200\n|||||||| base\nrank: 500\n========\nrank: 400\n\
         >>>>>>>> theirs\n{TAIL}"
    );
    assert_eq!(
        resolve_rank_markers(&text),
        format!("{FRONT}rank: 200\n{TAIL}")
    );
    // One invalid side yields to the valid one.
    let text = format!("{FRONT}<<<<<<< a\nrank: 0\n=======\nrank: 42\n>>>>>>> b\n{TAIL}");
    assert_eq!(
        resolve_rank_markers(&text),
        format!("{FRONT}rank: 42\n{TAIL}")
    );
    // No markers: untouched (borrowed).
    let plain = format!("{FRONT}rank: 5\n{TAIL}");
    assert!(matches!(
        resolve_rank_markers(&plain),
        std::borrow::Cow::Borrowed(_)
    ));
}

#[test]
fn any_other_hunk_stays_a_conflict() {
    // A hunk mixing rank with another line.
    let text =
        format!("{FRONT}<<<<<<< a\nrank: 1\nrelease: 2\n=======\nrank: 3\n>>>>>>> b\n{TAIL}");
    assert_eq!(resolve_rank_markers(&text), text);
    assert!(parse_ticket_md(text.as_bytes(), "TCK-k3v9").is_err());
    // A rank hunk next to a title hunk: not every hunk is rank-only.
    let text = format!(
        "---\nid: TCK-k3v9\n\n<<<<<<< a\ntitle: A\n=======\ntitle: B\n>>>>>>> b\n\n\
         status: todo\n\n<<<<<<< a\nrank: 1\n=======\nrank: 3\n>>>>>>> b\n{TAIL}"
    );
    assert_eq!(resolve_rank_markers(&text), text);
    assert!(parse_ticket_md(text.as_bytes(), "TCK-k3v9").is_err());
    // Neither side valid; an unterminated hunk.
    let text = format!("{FRONT}<<<<<<< a\nrank: x\n=======\nrank: 0\n>>>>>>> b\n{TAIL}");
    assert_eq!(resolve_rank_markers(&text), text);
    let text = format!("{FRONT}<<<<<<< a\nrank: 1\n=======\nrank: 3\n{TAIL}");
    assert_eq!(resolve_rank_markers(&text), text);
}

// --- adoption, ties, narrow re-space -------------------------------------------------------

/// A fresh root holding only `.ticket/config.toml` and a copy of the task
/// dir (the fresh-clone shape), resolved.
fn fresh_copy(source: &Sandbox, world: &Path) -> (Sandbox, ResolvedProject) {
    let fresh = world.join("fresh");
    std::fs::create_dir_all(fresh.join(".ticket")).unwrap();
    std::fs::copy(
        source.project_path.join(".ticket/config.toml"),
        fresh.join(".ticket/config.toml"),
    )
    .unwrap();
    copy_tree(
        &source.project_path.join("docs/tasks"),
        &fresh.join("docs/tasks"),
    );
    let sb = sandbox_at(&fresh);
    let resolved = sb.resolved();
    (sb, resolved)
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

#[test]
fn a_fresh_db_restores_column_order_from_rank_lines_alone() {
    let world = tempdir().unwrap();
    let source_path = world.path().join("source");
    std::fs::create_dir_all(&source_path).unwrap();
    let sb = sandbox_at(&source_path);
    let mut resolved = sb.resolved();
    let ids: Vec<String> = ["A", "B", "C", "D"]
        .iter()
        .map(|t| new_ticket(&mut resolved, t))
        .collect();
    // Reorder: D to the top, B under C.
    move_positioned_with(
        &mut resolved,
        &ids[3],
        TicketStatus::Todo,
        Some(BoardPosition::Top),
    )
    .unwrap();
    move_positioned_with(
        &mut resolved,
        &ids[1],
        TicketStatus::Todo,
        Some(BoardPosition::After(ids[2].clone())),
    )
    .unwrap();
    let order = column(&resolved, TicketStatus::Todo);
    assert_eq!(
        order,
        [
            ids[3].clone(),
            ids[0].clone(),
            ids[2].clone(),
            ids[1].clone()
        ]
    );

    let (_fresh_sb, fresh) = fresh_copy(&sb, world.path());
    let out = sync_with(&fresh, false, false, false).unwrap();
    assert_eq!(out.data["adoptions"].as_array().unwrap().len(), 4);
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(column(&fresh, TicketStatus::Todo), order);
    for id in &ids {
        assert_eq!(rank_of(&fresh, id), rank_of(&resolved, id), "{id}");
        assert_eq!(ticket_md(&fresh, id), ticket_md(&resolved, id), "{id}");
    }
}

#[test]
fn equal_keys_order_deterministically_and_an_insert_between_respaces_narrowly() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let ids: Vec<String> = ["A", "B", "C", "D", "E"]
        .iter()
        .map(|t| new_ticket(&mut resolved, t))
        .collect();
    // B and C carry the same key (two clones appended to one tail).
    set_rank_line(&resolved, &ids[2], "rank: 131072");
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(rank_of(&resolved, &ids[1]), rank_of(&resolved, &ids[2]));
    let tie = {
        let b = resolved.store.get_ticket(&ids[1]).unwrap().unwrap();
        let c = resolved.store.get_ticket(&ids[2]).unwrap().unwrap();
        if (b.created_at.as_str(), b.id.as_str()) <= (c.created_at.as_str(), c.id.as_str()) {
            [ids[1].clone(), ids[2].clone()]
        } else {
            [ids[2].clone(), ids[1].clone()]
        }
    };
    let order = column(&resolved, TicketStatus::Todo);
    assert_eq!(&order[1..3], &tie, "ties break by (created_at, id)");

    // E dropped between the tied pair: the gap is exhausted → re-space.
    let before: Vec<(String, Option<String>)> = ids
        .iter()
        .map(|id| (id.clone(), rank_of(&resolved, id)))
        .collect();
    move_positioned_with(
        &mut resolved,
        &ids[4],
        TicketStatus::Todo,
        Some(BoardPosition::After(tie[0].clone())),
    )
    .unwrap();
    assert_eq!(
        column(&resolved, TicketStatus::Todo),
        [
            ids[0].clone(),
            tie[0].clone(),
            ids[4].clone(),
            tie[1].clone(),
            ids[3].clone()
        ]
    );
    // Narrow: A (head) and D keep their keys.
    for (id, rank) in &before {
        if id == &ids[0] || id == &ids[3] {
            assert_eq!(&rank_of(&resolved, id), rank, "{id} untouched");
        }
    }
    // Every re-keyed file was regenerated: the project audits clean.
    let out = audit_with(&resolved, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert!(out.data.get("outdated").is_none(), "{}", out.markdown);
    for id in &ids {
        let rank = rank_of(&resolved, id).unwrap();
        assert!(
            ticket_md(&resolved, id)
                .contains(&format!("\nrank: {}\n", rank.trim_start_matches('0'))),
            "{id}"
        );
    }
}

// --- upgrade: catch-up + retirement ----------------------------------------------------------

#[test]
fn the_catch_up_adds_the_rank_line_quietly() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let a = new_ticket(&mut resolved, "Alpha");
    let done = new_ticket(&mut resolved, "Closed");
    move_with(&mut resolved, &done, TicketStatus::Done).unwrap();
    // Plant the pre-TCK-0133 bytes (no rank group), recorded as generated.
    for id in [&a, &done] {
        let dir = owned_dir(&resolved, id);
        let text = ticket_md(&resolved, id);
        let old = text
            .replace("\n\nrank: 65536\n", "\n")
            .replace("\n\nrank:\n", "\n");
        assert!(!old.contains("rank:"), "{old}");
        std::fs::write(dir.join("ticket.md"), &old).unwrap();
        let ticket = resolved.store.get_ticket(id).unwrap().unwrap();
        resolved
            .store
            .mirror_record(
                &format!(
                    "docs/tasks/{}/ticket.md",
                    dir.file_name().unwrap().to_string_lossy()
                ),
                &file_hash(old.as_bytes()),
                &now_utc(),
                &ticket.revision,
            )
            .unwrap();
    }
    let modified: Vec<String> = [&a, &done]
        .iter()
        .map(|id| resolved.store.get_ticket(id).unwrap().unwrap().modified_at)
        .collect();
    let out = audit_with(&resolved, false).unwrap();
    assert_eq!(out.data["outdated"], 2, "{}", out.markdown);
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(out.data["reformatted"], 2, "{}", out.markdown);
    assert!(
        out.data["imports"].as_array().unwrap().is_empty(),
        "{}",
        out.markdown
    );
    assert!(ticket_md(&resolved, &a).contains("\n\nrank: 65536\n---\n"));
    assert!(ticket_md(&resolved, &done).contains("\n\nrank:\n---\n"));
    let after: Vec<String> = [&a, &done]
        .iter()
        .map(|id| resolved.store.get_ticket(id).unwrap().unwrap().modified_at)
        .collect();
    assert_eq!(after, modified, "the catch-up never moves modified_at");
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert!(
        out.data.get("reformatted").is_none(),
        "once: {}",
        out.markdown
    );
}

fn legacy_board(sections: &[(&str, &[&String])]) -> String {
    let mut out = String::from(
        "<!-- generated by ticket; column order of every open status — hand edits import when \
         the database order has not moved -->\n\n# Board order\n",
    );
    for (status, ids) in sections {
        out.push_str(&format!("\n## {status}\n"));
        for id in *ids {
            out.push_str(&format!("- {id}\n"));
        }
    }
    out
}

#[test]
fn a_clean_board_file_is_deleted_and_a_drifted_one_is_kept() {
    let project = tempdir().unwrap();
    let sb = sandbox_at(project.path());
    let mut resolved = sb.resolved();
    let a = new_ticket(&mut resolved, "Alpha");
    let b = new_ticket(&mut resolved, "Beta");
    let board = resolved.task_dir.join("_board.md");
    // Clean: the bytes the old binary rendered for this order.
    std::fs::write(
        &board,
        legacy_board(&[
            ("idea", &[]),
            ("backlog", &[]),
            ("todo", &[&a, &b]),
            ("doing", &[]),
        ]),
    )
    .unwrap();
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert!(!board.exists(), "a clean board file is deleted");
    assert_eq!(
        out.data["retired_board"]["deleted"], true,
        "{}",
        out.markdown
    );
    assert!(out.markdown.contains("retired:"), "{}", out.markdown);
    assert!(out.data.get("board").is_none(), "the board object is gone");

    // Drifted (a hand edit the old binary never imported): kept, never a
    // conflict, never applied.
    let edited = legacy_board(&[
        ("idea", &[]),
        ("backlog", &[]),
        ("todo", &[&b, &a]),
        ("doing", &[]),
    ]);
    std::fs::write(&board, &edited).unwrap();
    let out = sync_with(&resolved, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(std::fs::read_to_string(&board).unwrap(), edited);
    assert_eq!(out.data["retired_board"]["deleted"], false);
    assert_eq!(
        column(&resolved, TicketStatus::Todo),
        [a.clone(), b.clone()]
    );
    // Mutations ignore it entirely.
    move_positioned_with(
        &mut resolved,
        &b,
        TicketStatus::Todo,
        Some(BoardPosition::Top),
    )
    .unwrap();
    assert_eq!(std::fs::read_to_string(&board).unwrap(), edited);
}

// --- two clones, real git ---------------------------------------------------------------------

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

/// Two clones of one project: A seeds `titles` in todo (and commits), B
/// clones and adopts; each has the other as `origin`.
fn clones(titles: &[&str]) -> Clones {
    let world = tempdir().unwrap();
    let a_path = world.path().join("a");
    let b_path = world.path().join("b");
    std::fs::create_dir_all(&a_path).unwrap();
    git(&a_path, &["init", "-q", "-b", "main"]);
    std::fs::write(a_path.join(".gitignore"), "/.ticket/\n").unwrap();
    let a_sb = sandbox_at(&a_path);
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
        "adoption is byte-stable (rank lines included)"
    );
    assert_eq!(
        column(&b, TicketStatus::Todo),
        column(&a, TicketStatus::Todo)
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

#[test]
fn drags_of_different_cards_merge_clean_and_import_both() {
    let mut c = clones(&["A", "B", "C", "D"]);
    let ids = c.ids.clone();
    // A drags D to the top; B drags A to the bottom.
    move_positioned_with(
        &mut c.a,
        &ids[3],
        TicketStatus::Todo,
        Some(BoardPosition::Top),
    )
    .unwrap();
    commit_all(&c.a_path, "a: D top");
    move_positioned_with(
        &mut c.b,
        &ids[0],
        TicketStatus::Todo,
        Some(BoardPosition::Bottom),
    )
    .unwrap();
    commit_all(&c.b_path, "b: A bottom");
    assert!(!pull(&c.b_path), "different cards never conflict");
    let out = sync_with(&c.b, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(
        column(&c.b, TicketStatus::Todo),
        [
            ids[3].clone(),
            ids[1].clone(),
            ids[2].clone(),
            ids[0].clone()
        ]
    );
    assert_eq!(git(&c.b_path, &["status", "--porcelain"]), "");
    // A takes the merge and converges on the same order.
    assert!(!pull(&c.a_path));
    let out = sync_with(&c.a, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(
        column(&c.a, TicketStatus::Todo),
        column(&c.b, TicketStatus::Todo)
    );
    assert_eq!(git(&c.a_path, &["status", "--porcelain"]), "");
}

#[test]
fn both_dragging_one_card_conflicts_on_the_rank_line_and_imports_the_lower_key() {
    let mut c = clones(&["A", "B", "C"]);
    let ids = c.ids.clone();
    // Both move C: A to the top, B between A and B.
    move_positioned_with(
        &mut c.a,
        &ids[2],
        TicketStatus::Todo,
        Some(BoardPosition::Top),
    )
    .unwrap();
    commit_all(&c.a_path, "a: C top");
    move_positioned_with(
        &mut c.b,
        &ids[2],
        TicketStatus::Todo,
        Some(BoardPosition::After(ids[0].clone())),
    )
    .unwrap();
    commit_all(&c.b_path, "b: C second");
    let a_key = rank_of(&c.a, &ids[2]).unwrap();
    let b_key = rank_of(&c.b, &ids[2]).unwrap();
    let lower = a_key.clone().min(b_key.clone());
    assert_ne!(a_key, b_key);

    assert!(pull(&c.b_path), "the same rank line conflicts in git");
    let rel = format!(
        "docs/tasks/{}/ticket.md",
        owned_dir(&c.b, &ids[2])
            .file_name()
            .unwrap()
            .to_string_lossy()
    );
    let unmerged = git(&c.b_path, &["diff", "--name-only", "--diff-filter=U"]);
    assert_eq!(unmerged.trim(), rel, "only C's ticket.md: {unmerged}");
    let marked = std::fs::read_to_string(c.b_path.join(&rel)).unwrap();
    assert!(marked.contains("<<<<<<<"), "{marked}");
    // The import pre-pass settles it: lower key, no conflict, clean file.
    let out = sync_with(&c.b, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(rank_of(&c.b, &ids[2]), Some(lower.clone()));
    let text = std::fs::read_to_string(c.b_path.join(&rel)).unwrap();
    assert!(!text.contains("<<<<<<<"), "{text}");
    assert!(
        text.contains(&format!("\nrank: {}\n", lower.trim_start_matches('0'))),
        "{text}"
    );
    commit_all(&c.b_path, "merge");
    assert!(!pull(&c.a_path));
    let out = sync_with(&c.a, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(rank_of(&c.a, &ids[2]), Some(lower));
    assert_eq!(
        column(&c.a, TicketStatus::Todo),
        column(&c.b, TicketStatus::Todo)
    );
}

#[test]
fn both_appending_to_one_tail_ties_deterministically_and_a_drag_heals() {
    let mut c = clones(&["A", "B"]);
    let ids = c.ids.clone();
    let x = new_ticket(&mut c.a, "From A");
    commit_all(&c.a_path, "a: new");
    let y = new_ticket(&mut c.b, "From B");
    commit_all(&c.b_path, "b: new");
    assert_eq!(
        rank_of(&c.a, &x),
        rank_of(&c.b, &y),
        "both took tail + step"
    );
    assert!(!pull(&c.b_path), "new directories never conflict");
    let out = sync_with(&c.b, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(
        git(&c.b_path, &["status", "--porcelain"]),
        "",
        "adopting the pulled directory is byte-stable"
    );
    assert!(!pull(&c.a_path));
    let out = sync_with(&c.a, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    let order = column(&c.a, TicketStatus::Todo);
    assert_eq!(
        order,
        column(&c.b, TicketStatus::Todo),
        "same order on both"
    );
    assert_eq!(&order[..2], &ids[..]);
    assert_eq!(rank_of(&c.a, &x), rank_of(&c.a, &y), "equal keys are legal");

    // A drag between the tied pair re-spaces the run; B pulls it clean.
    move_positioned_with(
        &mut c.a,
        &ids[0],
        TicketStatus::Todo,
        Some(BoardPosition::After(order[2].clone())),
    )
    .unwrap();
    let healed = column(&c.a, TicketStatus::Todo);
    assert_eq!(
        healed,
        [
            ids[1].clone(),
            order[2].clone(),
            ids[0].clone(),
            order[3].clone()
        ]
    );
    assert_ne!(rank_of(&c.a, &x), rank_of(&c.a, &y));
    let out = audit_with(&c.a, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    commit_all(&c.a_path, "a: heal");
    assert!(!pull(&c.b_path));
    let out = sync_with(&c.b, false, false, false).unwrap();
    assert_eq!(conflicts(&out), 0, "{}", out.markdown);
    assert_eq!(column(&c.b, TicketStatus::Todo), healed);
    assert_eq!(git(&c.b_path, &["status", "--porcelain"]), "");
}
