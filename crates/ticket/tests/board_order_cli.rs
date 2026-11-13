//! TCK-0122: board order on the CLI — `ticket list`'s board sort and `#`
//! column, `order <status> [get|set]`, `move <status> --top|--bottom`, and
//! `next`. Command-core tests in a hermetic temp project (TCK-0133: each
//! re-keyed ticket's `ticket.md` `rank:` line follows every write, and
//! nothing else changes).

use std::path::PathBuf;

use tempfile::{tempdir, TempDir};

#[path = "common/ids.rs"]
mod idmap;
use idmap::Ids;

use ticket::error::ErrorKind;
use ticket::mirror::dir_ticket_id;
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::{BoardPosition, LinkKind};
use ticket::task::order::{next_with, order_get_with, order_set_with, parse_order_input};
use ticket::task::{link_with, list_with, move_positioned_with, new_with, LinkAction, ListQuery};

struct Sandbox {
    _home: TempDir,
    _registry_dir: TempDir,
    _project: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

fn sandbox() -> Sandbox {
    let home = tempdir().expect("home tempdir");
    let registry_dir = tempdir().expect("registry tempdir");
    let project = tempdir().expect("project tempdir");
    let registry_path = registry_dir.path().join("projects.toml");
    let project_path = project.path().to_path_buf();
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
        _project: project,
        registry_path,
        project_path,
    }
}

impl Sandbox {
    fn resolved(&self) -> ResolvedProject {
        let registry = Registry::at(&self.registry_path).expect("registry load");
        resolve_with(None, &self.project_path, &registry).expect("resolve")
    }

    /// Every ticket's `ticket.md`, keyed by its directory name.
    fn ticket_mds(&self) -> std::collections::BTreeMap<String, String> {
        let task_dir = self.project_path.join("docs/tasks");
        std::fs::read_dir(&task_dir)
            .expect("task dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.path().join("ticket.md").is_file())
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    std::fs::read_to_string(entry.path().join("ticket.md")).expect("ticket.md"),
                )
            })
            .collect()
    }

    /// The directory names whose `ticket.md` differs between two snapshots.
    fn changed_since(&self, before: &std::collections::BTreeMap<String, String>) -> Vec<String> {
        self.ticket_mds()
            .into_iter()
            .filter(|(dir, text)| before.get(dir) != Some(text))
            .map(|(dir, _)| dir)
            .collect()
    }
}

fn new_ticket(resolved: &mut ResolvedProject, title: &str, status: TicketStatus) -> String {
    let out = new_with(resolved, title, status, None, None).expect("task new");
    out.data["id"].as_str().expect("id").to_string()
}

fn ids(out: &ticket::envelope::Output) -> Vec<String> {
    out.data["rows"]
        .as_array()
        .expect("rows array")
        .iter()
        .map(|row| row["id"].as_str().expect("id").to_string())
        .collect()
}

fn cli_list() -> ListQuery {
    ListQuery {
        all: true,
        board_order: true,
        ..ListQuery::default()
    }
}

/// Five todo tickets, one doing, one backlog, two closed — learned as the
/// placeholders TCK-0001..TCK-0009 (TCK-0128: the real ids are random).
fn seeded(sandbox: &Sandbox) -> (ResolvedProject, Ids) {
    let mut resolved = sandbox.resolved();
    let map = Ids::new();
    for title in ["A", "B", "C", "D", "E"] {
        map.learn(&new_ticket(&mut resolved, title, TicketStatus::Todo)); // 0001..0005
    }
    map.learn(&new_ticket(&mut resolved, "Doing", TicketStatus::Doing)); // 0006
    map.learn(&new_ticket(&mut resolved, "Backlog", TicketStatus::Backlog)); // 0007
    map.learn(&new_ticket(&mut resolved, "Done", TicketStatus::Done)); // 0008
    map.learn(&new_ticket(
        &mut resolved,
        "Canceled",
        TicketStatus::Canceled,
    )); // 0009
    (resolved, map)
}

/// Real ids → placeholders (whole-list comparisons).
fn fake(map: &Ids, ids: Vec<String>) -> Vec<String> {
    ids.iter().map(|id| map.fake(id)).collect()
}

#[test]
fn list_sorts_by_lane_then_column_position() {
    let sandbox = sandbox();
    let (resolved, map) = seeded(&sandbox);
    let out = list_with(&resolved, &cli_list()).expect("list");
    assert_eq!(
        fake(&map, ids(&out)),
        [
            "TCK-0006", "TCK-0001", "TCK-0002", "TCK-0003", "TCK-0004", "TCK-0005", "TCK-0007",
            "TCK-0008", "TCK-0009"
        ],
        "doing, todo, backlog, then done, canceled"
    );
    let rows = out.data["rows"].as_array().expect("rows");
    assert_eq!(rows[0]["board_position"], 1);
    assert_eq!(rows[5]["board_position"], 5);
    assert!(rows[7]["board_position"].is_null(), "closed: no position");
    assert!(out
        .markdown
        .contains(&map.real("\n| 5 | TCK-0005 | todo | E | - | 0 |")));
    assert!(out
        .markdown
        .contains(&map.real("\n| - | TCK-0008 | done | Done | - | 0 |")));
}

#[test]
fn position_counts_the_whole_column_whatever_the_filters() {
    let sandbox = sandbox();
    let (resolved, map) = seeded(&sandbox);
    let out = list_with(
        &resolved,
        &ListQuery {
            limit: Some(2),
            statuses: vec!["todo".to_string()],
            board_order: true,
            ..ListQuery::default()
        },
    )
    .expect("list");
    assert_eq!(fake(&map, ids(&out)), ["TCK-0001", "TCK-0002"]);
    // A parent filter that keeps only the third todo ticket still reports
    // its column position, not its row index.
    let mut resolved = sandbox.resolved();
    link_with(
        &mut resolved,
        &map.real("TCK-0003"),
        LinkAction::Add,
        LinkKind::Parent,
        &map.real("TCK-0007"),
    )
    .expect("link");
    let out = list_with(
        &resolved,
        &ListQuery {
            parent: Some(map.id("TCK-0007")),
            board_order: true,
            ..ListQuery::default()
        },
    )
    .expect("list");
    assert_eq!(out.data["rows"][0]["board_position"], 3);
}

#[test]
fn order_set_puts_listed_first_and_keeps_the_rest() {
    let sandbox = sandbox();
    let (mut resolved, map) = seeded(&sandbox);
    let before = sandbox.ticket_mds();
    assert!(
        !sandbox.project_path.join("docs/tasks/_board.md").exists(),
        "TCK-0133: no board file"
    );
    let out = order_set_with(
        &mut resolved,
        TicketStatus::Todo,
        // Case-folded ids resolve (TCK-0128 canonical: upper prefix, lower suffix).
        &format!(
            "{}\n- {} · B\n",
            map.id("TCK-0004"),
            map.id("TCK-0002")
                .to_ascii_uppercase()
                .replace("TCK-", "tck-")
        ),
    )
    .expect("order set");
    assert_eq!(
        fake(&map, ids(&out)),
        ["TCK-0004", "TCK-0002", "TCK-0001", "TCK-0003", "TCK-0005"]
    );
    assert!(out.markdown.starts_with("order · todo · 3 moved\n\n| # |"));
    assert_eq!(
        out.data["moved"].as_array().expect("moved").len(),
        3,
        "TCK-0002 and TCK-0005 keep their slots"
    );
    // TCK-0133: only the re-keyed tickets' ticket.md files change — the
    // listed two take keys above TCK-0001; every unlisted card keeps its
    // key (and its file's bytes).
    let id_of = |dir: &str| dir_ticket_id(dir, "TCK").expect("ticket dir").to_string();
    let mut changed: Vec<String> = sandbox
        .changed_since(&before)
        .iter()
        .map(|dir| map.fake(&id_of(dir)))
        .collect();
    changed.sort();
    assert_eq!(changed, ["TCK-0002", "TCK-0004"]);
    for (dir, text) in sandbox.ticket_mds() {
        let rank = resolved
            .store
            .get_ticket(&id_of(&dir))
            .unwrap()
            .unwrap()
            .card_rank;
        let expected = match rank {
            Some(key) if !text.contains("status: done") && !text.contains("status: canceled") => {
                format!("\n\nrank: {}\n", key.trim_start_matches('0'))
            }
            _ => "\n\nrank:\n".to_string(),
        };
        assert!(text.contains(&expected), "{dir}: {expected:?} in {text}");
    }
    // `get` reads the same order back; repeating the set is a no-op.
    let got = order_get_with(&resolved, TicketStatus::Todo).expect("get");
    assert_eq!(
        fake(&map, ids(&got)),
        ["TCK-0004", "TCK-0002", "TCK-0001", "TCK-0003", "TCK-0005"]
    );
    let settled = sandbox.ticket_mds();
    let again = order_set_with(
        &mut resolved,
        TicketStatus::Todo,
        &map.real("TCK-0004\nTCK-0002\n"),
    )
    .expect("order set again");
    assert!(again.markdown.starts_with("order · todo · 0 moved"));
    assert!(
        sandbox.changed_since(&settled).is_empty(),
        "a no-op writes nothing"
    );
}

#[test]
fn order_set_refuses_bad_input_without_writing() {
    let sandbox = sandbox();
    let (mut resolved, map) = seeded(&sandbox);
    let before = sandbox.ticket_mds();
    for (input, kind) in [
        (map.real("TCK-0006\n"), ErrorKind::Invalid), // doing, not todo
        (map.real("TCK-0099\n"), ErrorKind::NotFound), // unknown
        (map.real("TCK-0001\nTCK-0001\n"), ErrorKind::Invalid),
        (map.real("TCK-0001\nnot an id\n"), ErrorKind::Invalid),
        ("\n  \n".to_string(), ErrorKind::Invalid),
    ] {
        let err = order_set_with(&mut resolved, TicketStatus::Todo, &input).unwrap_err();
        assert_eq!(err.kind, kind, "input {input:?}: {}", err.message);
    }
    assert_eq!(sandbox.ticket_mds(), before, "nothing written");
}

#[test]
fn order_input_accepts_bullets_numbering_and_trailing_text() {
    assert_eq!(
        parse_order_input(
            "1. TCK-0003 first\n* tck-K3V9\n- TCK-0002, later\n\nTCK-0010\nTCK-m2x7\n"
        )
        .expect("parse"),
        ["TCK-0003", "TCK-k3v9", "TCK-0002", "TCK-0010", "TCK-m2x7"]
    );
}

#[test]
fn move_top_and_bottom_place_the_card() {
    let sandbox = sandbox();
    let (mut resolved, map) = seeded(&sandbox);
    // Same status + --top: a reorder.
    move_positioned_with(
        &mut resolved,
        &map.real("TCK-0005"),
        TicketStatus::Todo,
        Some(BoardPosition::Top),
    )
    .expect("top");
    // Into another column at its top.
    move_positioned_with(
        &mut resolved,
        &map.real("TCK-0007"),
        TicketStatus::Todo,
        Some(BoardPosition::Top),
    )
    .expect("move top");
    move_positioned_with(
        &mut resolved,
        &map.real("TCK-0007"),
        TicketStatus::Todo,
        Some(BoardPosition::Bottom),
    )
    .expect("bottom");
    let got = order_get_with(&resolved, TicketStatus::Todo).expect("get");
    assert_eq!(
        fake(&map, ids(&got)),
        ["TCK-0005", "TCK-0001", "TCK-0002", "TCK-0003", "TCK-0004", "TCK-0007"]
    );
    let err = move_positioned_with(
        &mut resolved,
        &map.real("TCK-0001"),
        TicketStatus::Done,
        Some(BoardPosition::Top),
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
}

#[test]
fn next_skips_blocked_tickets() {
    let sandbox = sandbox();
    let (mut resolved, map) = seeded(&sandbox);
    // TCK-0006 (doing) blocks TCK-0001, the head of todo.
    link_with(
        &mut resolved,
        &map.real("TCK-0006"),
        LinkAction::Add,
        LinkKind::Blocks,
        &map.real("TCK-0001"),
    )
    .expect("link");
    let out = next_with(&mut resolved, TicketStatus::Todo, false).expect("next");
    assert_eq!(out.data["id"], map.id("TCK-0002").as_str());
    assert_eq!(out.data["skipped"][0]["id"], map.id("TCK-0001").as_str());
    assert!(out.markdown.starts_with(&map.real("# TCK-0002 · B")));
    assert_eq!(
        out.notes,
        [map.real("skipped TCK-0001: blocked by TCK-0006")]
    );

    // A closed blocker no longer blocks.
    move_positioned_with(
        &mut resolved,
        &map.real("TCK-0006"),
        TicketStatus::Done,
        None,
    )
    .expect("done");
    let out = next_with(&mut resolved, TicketStatus::Todo, true).expect("next brief");
    assert_eq!(out.data["id"], map.id("TCK-0001").as_str());
    assert!(out.notes.is_empty());

    // Empty column: an ordinary answer, not an error.
    let out = next_with(&mut resolved, TicketStatus::Doing, false).expect("next doing");
    assert!(out.data["id"].is_null());
    assert_eq!(out.markdown, "next: nothing — the doing column is empty");
}
