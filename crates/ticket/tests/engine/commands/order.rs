//! TCK-0122: board order on the CLI — `ticket list`'s board sort and `#`
//! column, `order <status> [get|set]`, `move <status> --top|--bottom`, and
//! `next`. Command-core tests in a hermetic temp project (TCK-0133: each
//! re-keyed ticket's `ticket.md` `rank:` line follows every write, and
//! nothing else changes).

use crate::common;
use common::ids::Ids;
use common::{new_ticket_as, Sandbox};

use ticket::error::ErrorKind;
use ticket::mirror::dir_ticket_id;
use ticket::model::TicketStatus;
use ticket::project::resolution::ResolvedProject;
use ticket::store::{BoardPosition, LinkKind};
use ticket::task::order::{
    next_with, order_get_with, order_set_with, parse_order_input, ready_with,
};
use ticket::task::{link_with, list_with, move_positioned_with, LinkAction, ListQuery};

impl Sandbox {
    /// Every ticket's `ticket.md`, keyed by its directory name.
    fn ticket_mds(&self) -> std::collections::BTreeMap<String, String> {
        let task_dir = self.task_dir().to_path_buf();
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
        map.learn(&new_ticket_as(&mut resolved, title, TicketStatus::Todo)); // 0001..0005
    }
    map.learn(&new_ticket_as(&mut resolved, "Doing", TicketStatus::Doing)); // 0006
    map.learn(&new_ticket_as(
        &mut resolved,
        "Backlog",
        TicketStatus::Backlog,
    )); // 0007
    map.learn(&new_ticket_as(&mut resolved, "Done", TicketStatus::Done)); // 0008
    map.learn(&new_ticket_as(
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
    let sandbox = Sandbox::new();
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
    let sandbox = Sandbox::new();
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
    let sandbox = Sandbox::new();
    let (mut resolved, map) = seeded(&sandbox);
    let before = sandbox.ticket_mds();
    assert!(
        !sandbox.root().join("docs/tasks/_board.md").exists(),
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
    let sandbox = Sandbox::new();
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
    let sandbox = Sandbox::new();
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
    let sandbox = Sandbox::new();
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

/// TCK-sc5p: `ready` lists what `next` hands out, in its order, and every
/// reason is the same on both.
#[test]
fn ready_lists_the_column_next_picks_from() {
    let sandbox = Sandbox::new();
    let (mut resolved, map) = seeded(&sandbox);
    let t = |placeholder: &str| map.real(placeholder);
    // 0001 is blocked, 0002 waits on a blocking question, 0004 is assigned;
    // 0003 (a plain question) and 0005 are ready.
    link_with(
        &mut resolved,
        &t("TCK-0006"),
        LinkAction::Add,
        LinkKind::Blocks,
        &t("TCK-0001"),
    )
    .expect("link");
    let ask = |resolved: &ResolvedProject, id: &str, blocking: bool| {
        let body = ticket::discussion::QuestionBody {
            blocking,
            ..ticket::discussion::QuestionBody::plain("Which?".into(), vec!["A".into()])
        };
        resolved
            .store
            .add_questions(id, &[ticket::store::NewQuestion { body }])
            .expect("question")[0]
            .question
            .id
            .clone()
    };
    let qid = ask(&resolved, &t("TCK-0002"), true);
    ask(&resolved, &t("TCK-0003"), false);
    resolved
        .store
        .update_ticket(
            &t("TCK-0004"),
            &ticket::store::TicketPatch {
                assignee: Some(Some("ada".into())),
                ..Default::default()
            },
        )
        .expect("assign");

    let out = ready_with(&resolved, TicketStatus::Todo, true).expect("ready");
    let ids_of = |key: &str| -> Vec<String> {
        out.data[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| map.fake(row["id"].as_str().unwrap()))
            .collect()
    };
    assert_eq!(ids_of("ready"), ["TCK-0003", "TCK-0005"]);
    assert_eq!(ids_of("deferred"), ["TCK-0001", "TCK-0002", "TCK-0004"]);
    assert_eq!(
        out.data["deferred"][1]["reasons"][0]["question"],
        qid.as_str()
    );
    assert!(out.markdown.starts_with("# Ready · todo · 2 of 5\n\n| # |"));
    assert!(out.markdown.ends_with(&t(&format!(
        "# Deferred · 3\n\n\
         - TCK-0001 · blocked by TCK-0006 · A\n\
         - TCK-0002 · waiting on blocking question {qid} · B\n\
         - TCK-0004 · assigned to ada · D"
    ))));
    // Without --explain: the queue only, the same data.
    let plain = ready_with(&resolved, TicketStatus::Todo, false).expect("ready");
    assert!(!plain.markdown.contains("Deferred"), "{}", plain.markdown);
    assert_eq!(plain.data, out.data);

    // `next` picks the first and skips the ones before it, same reasons.
    let next = next_with(&mut resolved, TicketStatus::Todo, false).expect("next");
    assert_eq!(next.data["id"], out.data["ready"][0]["id"]);
    assert_eq!(
        next.notes,
        [
            t("skipped TCK-0001: blocked by TCK-0006"),
            t(&format!(
                "skipped TCK-0002: waiting on blocking question {qid}"
            )),
        ]
    );
    assert_eq!(next.data["skipped"][0]["open_blockers"], 1);
    for index in 0..2 {
        assert_eq!(
            next.data["skipped"][index]["reasons"],
            out.data["deferred"][index]["reasons"]
        );
    }

    // Another column, and one with nothing ready.
    let doing = ready_with(&resolved, TicketStatus::Doing, false).expect("ready");
    assert_eq!(doing.data["ready"][0]["id"], t("TCK-0006").as_str());
    ask(&resolved, &t("TCK-0006"), true);
    for (markdown, word) in [
        (
            ready_with(&resolved, TicketStatus::Doing, false)
                .expect("ready")
                .markdown,
            "ready",
        ),
        (
            next_with(&mut resolved, TicketStatus::Doing, false)
                .expect("next")
                .markdown,
            "next",
        ),
    ] {
        assert_eq!(
            markdown,
            format!(
                "{word}: nothing — every ticket in the doing column is blocked or waiting on a \
                 blocking question"
            )
        );
    }
    let idea = ready_with(&resolved, TicketStatus::Idea, true).expect("ready");
    assert_eq!(idea.markdown, "ready: nothing — the idea column is empty");
    assert_eq!(idea.data["ready"], serde_json::json!([]));
}
