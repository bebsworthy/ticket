//! TCK-0009 command-level tests for `ticket list`: the filter matrix
//! (default scope, group words, intersections, theme/release composition,
//! `--all`, limit/hint semantics, invalid status error text — all against
//! the deterministic fixture from `tests/common/`) and the `--json`
//! envelope shape.

use crate::common;

use common::Fixture;
use ticket::error::ErrorKind;
use ticket::task::{list_with, ListQuery};

fn query() -> ListQuery {
    ListQuery::default()
}

/// Row ids of a list output, in order (ordering is `(created_at, id)`
/// ASC — the fixture's creation stamps are distinct), as the fixture's
/// placeholders (TCK-0128: the real ids are seeded hash ids).
fn ids(fx: &Fixture, out: &ticket::envelope::Output) -> Vec<String> {
    out.data["rows"]
        .as_array()
        .expect("rows array")
        .iter()
        .map(|row| fx.ids.fake(row["id"].as_str().expect("id")))
        .collect()
}

#[test]
fn default_scope_is_open_and_not_deleted() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let out = list_with(&resolved, &query()).expect("list");
    assert_eq!(
        ids(&fx, &out),
        ["TCK-0001", "TCK-0002", "TCK-0003", "TCK-0005", "TCK-0006"]
    );
    assert_eq!(out.data["total"], 5);
    assert_eq!(out.data["shown"], 5);
    assert_eq!(out.data["truncated"], false);
    assert_eq!(out.data["limit"], 50, "default limit");
    assert!(!out.markdown.contains("…("));
}

#[test]
fn all_disables_both_defaults() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let out = list_with(
        &resolved,
        &ListQuery {
            all: true,
            ..query()
        },
    )
    .expect("list");
    assert_eq!(
        ids(&fx, &out),
        ["TCK-0001", "TCK-0002", "TCK-0003", "TCK-0004", "TCK-0005", "TCK-0006", "TCK-0007"]
    );
    // Closed and deleted rows render as plain rows (five fixed columns).
    assert!(out.markdown.contains(&fx.ids.real("| TCK-0004 | done |")));
    assert!(out.markdown.contains(
        &fx.ids
            .real("| TCK-0007 | todo | Search across tickets | search |")
    ));
}

#[test]
fn group_words_and_flags_select_the_groups() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let by_word = list_with(
        &resolved,
        &ListQuery {
            statuses: vec!["open".to_string()],
            ..query()
        },
    )
    .expect("list");
    let by_flag = list_with(
        &resolved,
        &ListQuery {
            open: true,
            ..query()
        },
    )
    .expect("list");
    assert_eq!(ids(&fx, &by_word), ids(&fx, &by_flag));
    assert_eq!(
        ids(&fx, &by_word),
        ["TCK-0001", "TCK-0002", "TCK-0003", "TCK-0005", "TCK-0006"],
        "open group == the default scope"
    );

    let closed = list_with(
        &resolved,
        &ListQuery {
            statuses: vec!["closed".to_string()],
            ..query()
        },
    )
    .expect("list");
    let closed_flag = list_with(
        &resolved,
        &ListQuery {
            closed: true,
            ..query()
        },
    )
    .expect("list");
    assert_eq!(ids(&fx, &closed), ["TCK-0004"]);
    assert_eq!(closed.markdown, closed_flag.markdown);
}

#[test]
fn repeated_status_filters_intersect() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let out = list_with(
        &resolved,
        &ListQuery {
            statuses: vec!["todo".to_string(), "open".to_string()],
            ..query()
        },
    )
    .expect("list");
    assert_eq!(ids(&fx, &out), ["TCK-0001", "TCK-0006"], "todo ∩ open");

    // A disjoint intersection matches nothing: empty table, no hint.
    let empty = list_with(
        &resolved,
        &ListQuery {
            statuses: vec!["open".to_string(), "closed".to_string()],
            ..query()
        },
    )
    .expect("list");
    assert!(ids(&fx, &empty).is_empty());
    assert_eq!(empty.data["total"], 0);
    assert_eq!(
        empty.markdown,
        "| # | ID | Status | Title | Theme | Rel |\n|---|---|---|---|---|---|"
    );
}

#[test]
fn theme_release_and_composition() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let theme = list_with(
        &resolved,
        &ListQuery {
            themes: vec!["cli".to_string()],
            ..query()
        },
    )
    .expect("list");
    assert_eq!(ids(&fx, &theme), ["TCK-0002", "TCK-0006"]);

    let theme_all = list_with(
        &resolved,
        &ListQuery {
            themes: vec!["cli".to_string()],
            all: true,
            ..query()
        },
    )
    .expect("list");
    assert_eq!(ids(&fx, &theme_all), ["TCK-0002", "TCK-0004", "TCK-0006"]);

    let release = list_with(
        &resolved,
        &ListQuery {
            release: Some(2),
            all: true,
            ..query()
        },
    )
    .expect("list");
    assert_eq!(ids(&fx, &release), ["TCK-0007"]);

    // Filters compose with AND.
    let combined = list_with(
        &resolved,
        &ListQuery {
            statuses: vec!["doing".to_string()],
            themes: vec!["storage".to_string()],
            release: Some(1),
            ..query()
        },
    )
    .expect("list");
    assert_eq!(ids(&fx, &combined), ["TCK-0003"]);

    // An unknown theme slug is a query that matches nothing (filters are
    // queries; absence of a match is an answer, not an error).
    let unknown = list_with(
        &resolved,
        &ListQuery {
            themes: vec!["nope".to_string()],
            ..query()
        },
    )
    .expect("list");
    assert!(ids(&fx, &unknown).is_empty());
}

#[test]
fn limit_semantics_and_the_exact_hint_line() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let cut = list_with(
        &resolved,
        &ListQuery {
            limit: Some(2),
            ..query()
        },
    )
    .expect("list");
    assert_eq!(ids(&fx, &cut), ["TCK-0001", "TCK-0002"]);
    assert_eq!(cut.data["shown"], 2);
    assert_eq!(cut.data["total"], 5);
    assert_eq!(cut.data["truncated"], true);
    assert!(cut
        .markdown
        .ends_with("…(2 of 5 — use --limit/--status to narrow)"));

    // limit == total: no hint.
    let exact = list_with(
        &resolved,
        &ListQuery {
            limit: Some(5),
            ..query()
        },
    )
    .expect("list");
    assert_eq!(ids(&fx, &exact).len(), 5);
    assert!(!exact.markdown.contains("…("));

    // 0 = unlimited.
    let unlimited = list_with(
        &resolved,
        &ListQuery {
            limit: Some(0),
            all: true,
            ..query()
        },
    )
    .expect("list");
    assert_eq!(ids(&fx, &unlimited).len(), 7);
    assert_eq!(unlimited.data["limit"], 0);
    assert!(!unlimited.markdown.contains("…("));
}

#[test]
fn invalid_status_values_error_with_deterministic_text() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    for bad in ["bogus", "Doing", "open closed"] {
        let err = list_with(
            &resolved,
            &ListQuery {
                statuses: vec![bad.to_string()],
                ..query()
            },
        )
        .expect_err("invalid status must fail");
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert_eq!(
            err.message,
            format!(
                "invalid status {bad:?}: must be one of idea|backlog|todo|doing|done|canceled, \
                 or one of the group words open|closed"
            )
        );
    }
}

#[test]
fn json_rows_carry_full_ticket_fields() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let out = list_with(&resolved, &query()).expect("list");
    let row = &out.data["rows"][0];
    for field in [
        "id",
        "num",
        "title",
        "status",
        "theme",
        "release",
        "created_at",
        "modified_at",
        "closed_at",
        "desc_hash",
        "spec_hash",
        "report_hash",
        "revision",
        "description",
        "spec",
        "report",
        "deleted_at",
    ] {
        assert!(row.get(field).is_some(), "row field {field} missing");
    }
    assert_eq!(row["title"], "Rust workspace and CLI scaffold");
    assert_eq!(row["revision"].as_str().map(str::len), Some(16));
}
