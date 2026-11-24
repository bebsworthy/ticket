//! `ticket search` command tests (TCK-0016), in-process through
//! [`ticket::search::search_with`] over the deterministic fixture: scope +
//! column-filter composition, the output shapes (header, one-row-per-ticket
//! table, `_None._`, plural), the fixed limit, the JSON payload, and the
//! error mapping. Store-level index behavior lives in fts_store.rs;
//! binary-level (exit codes, envelopes) in search_cli.rs. The tail of the
//! file tests [`ticket::search::similar_fts_with`] (TCK-0060) — the
//! similar-API's title-match FTS core over the same store surface.

use crate::common;

use common::Fixture;
use ticket::error::ErrorKind;
use ticket::model::TicketStatus;
use ticket::project::resolution::ResolvedProject;
use ticket::search::{
    search_with, similar_fts_with, SearchScope, SEARCH_DEFAULT_LIMIT, SEARCH_TERM_CAP,
    SIMILAR_FTS_DEFAULT_LIMIT,
};
use ticket::store::{ContentTarget, NewTicket};

/// Create a fixture ticket through the LIVE store path (indexed). The
/// fixture's raw-SQL seed rows deliberately bypass the index hooks; these
/// tests only search live-path content.
/// TCK-0128: the new id is learned into the fixture's placeholder map —
/// the fixture holds TCK-0001..0007, so adds continue at TCK-0008.
fn add_ticket(fixture: &Fixture, resolved: &ResolvedProject, title: &str) {
    let ticket = resolved
        .store
        .create_ticket(
            "TCK",
            NewTicket {
                title: title.to_string(),
                status: TicketStatus::Todo,
                theme: None,
                release: None,
            },
        )
        .expect("create");
    fixture.ids.learn(&ticket.id);
}

fn set_desc(resolved: &ticket::project::resolution::ResolvedProject, id: &str, desc: &str) {
    resolved
        .store
        .set_ticket_content(id, ContentTarget::Desc, desc)
        .expect("desc");
}

#[test]
fn column_filters_work_without_scope_and_compose_with_it() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    add_ticket(&fixture, &resolved, "Zephyr title with unobtainium");
    set_desc(
        &resolved,
        &fixture.ids.real("TCK-0008"),
        "Body mentions unobtainium and zephyr.\n",
    );
    resolved
        .store
        .set_ticket_content(
            &fixture.ids.real("TCK-0008"),
            ContentTarget::Spec,
            "Spec mentions unobtainium.\n",
        )
        .expect("spec");

    // --scope restricts the sources that may hit.
    let title_only = search_with(&resolved, "unobtainium", SearchScope::Title).expect("t");
    assert_eq!(title_only.data.as_array().expect("array").len(), 1);
    assert!(
        title_only.markdown.contains(
            &fixture
                .ids
                .real("| TCK-0008 | Zephyr title with unobtainium | title:")
        ),
        "{}",
        title_only.markdown
    );
    let spec_only = search_with(&resolved, "unobtainium", SearchScope::Spec).expect("s");
    assert!(
        spec_only.markdown.contains(
            &fixture
                .ids
                .real("| TCK-0008 | Zephyr title with unobtainium | spec:")
        ),
        "spec scope must hit the spec row: {}",
        spec_only.markdown
    );
    let comments = search_with(&resolved, "unobtainium", SearchScope::Comments).expect("c");
    assert!(comments.markdown.contains("_None._"), "no comment hits");

    // THE REGRESSION (Run 2 blocker): a column filter in the query works
    // with NO --scope at all — `allowed` falls back to the query's own
    // sources instead of intersecting with an empty All list. Real
    // outcomes, not the header's echo of the query.
    let no_scope = search_with(&resolved, "spec:unobtainium", SearchScope::All).expect("ns");
    assert!(
        no_scope.markdown.contains("1 match"),
        "spec: filter with no scope must match the spec row: {}",
        no_scope.markdown
    );
    assert!(
        no_scope
            .markdown
            .contains(&fixture.ids.real("| TCK-0008 |")),
        "the matching ticket must be listed: {}",
        no_scope.markdown
    );

    // Several column filters UNION their sources (FTS5-natural): title +
    // desc both become allowed, so both hits land (the terms still AND).
    let union = search_with(
        &resolved,
        "title:unobtainium desc:unobtainium",
        SearchScope::All,
    )
    .expect("union");
    assert!(
        union.markdown.contains("1 match"),
        "title: + desc: union their sources, both hit: {}",
        union.markdown
    );
    assert!(
        union.markdown.contains(&fixture.ids.real("| TCK-0008 |")),
        "{}",
        union.markdown
    );

    // ...and the AND of disjoint sources is structurally empty.
    let disjoint = search_with(&resolved, "desc:unobtainium", SearchScope::Title).expect("d");
    assert!(
        disjoint.markdown.contains("0 matches"),
        "desc: under --scope title must match nothing: {}",
        disjoint.markdown
    );
    assert!(disjoint.markdown.contains("_None._"));
}

#[test]
fn hyphenated_bare_queries_match_single_tokens() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    add_ticket(&fixture, &resolved, "Wire the PRJ-0042 kebab-case handler");
    let out = search_with(&resolved, "PRJ-0042", SearchScope::All).expect("search");
    assert!(
        out.markdown.contains("1 match (limit"),
        "bare hyphenated id must match: {}",
        out.markdown
    );
    let kebab = search_with(&resolved, "kebab-case", SearchScope::All).expect("kebab");
    assert!(kebab.markdown.contains(&fixture.ids.real("| TCK-0008 |")));
    // Prefix over the quoted token.
    let prefix = search_with(&resolved, "PRJ-00*", SearchScope::All).expect("prefix");
    assert!(prefix.markdown.contains(&fixture.ids.real("| TCK-0008 |")));
}

/// Bare `-term` is the spec's NOT shorthand (Run 2 finding 2): the
/// translation rewrites it to the FTS5 `NOT` keyword instead of passing
/// FTS5's column-negation sugar through (`flimflam -gadgetron` used to
/// exit 1 with `no such column: gadgetron`).
#[test]
fn bare_minus_prefix_is_not() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    add_ticket(&fixture, &resolved, "Both terms ticket");
    set_desc(
        &resolved,
        &fixture.ids.real("TCK-0008"),
        "flim kebab-case other things\n",
    );
    add_ticket(&fixture, &resolved, "Flim only ticket");
    set_desc(
        &resolved,
        &fixture.ids.real("TCK-0009"),
        "flim all by itself\n",
    );

    // The exclusion works: the both-terms doc is filtered out.
    let not_other = search_with(&resolved, "flim -other", SearchScope::All).expect("not other");
    assert!(
        not_other.markdown.contains("1 match"),
        "`flim -other` must exclude the doc containing other: {}",
        not_other.markdown
    );
    assert!(
        not_other
            .markdown
            .contains(&fixture.ids.real("| TCK-0009 |")),
        "the flim-only ticket matches: {}",
        not_other.markdown
    );
    assert!(
        !not_other
            .markdown
            .contains(&fixture.ids.real("| TCK-0008 |")),
        "the both-terms ticket must NOT match: {}",
        not_other.markdown
    );

    // The rewrite composes with the hyphen-bareword quoting.
    let not_kebab = search_with(&resolved, "flim -kebab-case", SearchScope::All).expect("kebab");
    assert!(
        not_kebab.markdown.contains("1 match"),
        "`-kebab-case` must negate the whole quoted token: {}",
        not_kebab.markdown
    );
    assert!(not_kebab
        .markdown
        .contains(&fixture.ids.real("| TCK-0009 |")));

    // Without the exclusion both docs match (the NOT is what removed one).
    let plain = search_with(&resolved, "flim", SearchScope::All).expect("plain");
    assert!(plain.markdown.contains("2 matches"), "{}", plain.markdown);
}

/// The query-complexity cap (Run 2 finding 3): a query AT the cap runs
/// normally; one term over is Invalid with a message naming the cap and
/// suggesting to narrow the query. Cold terms keep the at-cap probe fast
/// (the cap's own worst case is measured in SEARCH_TERM_CAP's docs).
#[test]
fn or_queries_at_the_term_cap_work_and_one_over_fail() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    add_ticket(&fixture, &resolved, "Cap probe ticket");
    let or_chain = |terms: usize| {
        (1..=terms)
            .map(|n| format!("zt{n:02}"))
            .collect::<Vec<_>>()
            .join(" OR ")
    };

    let at_cap = search_with(&resolved, &or_chain(SEARCH_TERM_CAP), SearchScope::All)
        .expect("at-cap query is valid");
    assert!(
        at_cap.markdown.contains("0 matches"),
        "at-cap query runs (and matches nothing here): {}",
        at_cap.markdown
    );

    let err = search_with(&resolved, &or_chain(SEARCH_TERM_CAP + 1), SearchScope::All)
        .expect_err("over the cap");
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert_eq!(err.exit_code(), 1);
    assert!(
        err.message.contains("too complex"),
        "message names the problem: {}",
        err.message
    );
    assert!(
        err.message.contains(&format!("cap {SEARCH_TERM_CAP}")),
        "message names the cap: {}",
        err.message
    );
    assert!(
        err.message.contains("narrow"),
        "message suggests narrowing: {}",
        err.message
    );
}

#[test]
fn one_row_per_ticket_with_the_best_hit() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    add_ticket(&fixture, &resolved, "Zorglub master plan");
    set_desc(
        &resolved,
        &fixture.ids.real("TCK-0008"),
        "The zorglub needs a smurf because reasons.\n",
    );
    let out = search_with(&resolved, "zorglub", SearchScope::All).expect("search");
    assert!(
        out.markdown
            .starts_with("search \"zorglub\" · 1 match (limit 10)\n\n"),
        "header: {}",
        out.markdown
    );
    let rows = out
        .markdown
        .lines()
        .filter(|line| line.starts_with("| TCK-"))
        .count();
    assert_eq!(
        rows, 1,
        "one row per ticket even with 2 hits: {}",
        out.markdown
    );
    // The title boost puts the title row's snippet in the Best hit column.
    assert!(
        out.markdown.contains(
            &fixture
                .ids
                .real("| TCK-0008 | Zorglub master plan | title: «Zorglub» master plan |")
        ),
        "{}",
        out.markdown
    );
}

#[test]
fn header_counts_total_matches_and_the_limit_truncates() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    // 11 tickets matching one term: the header counts all 11, the fixed
    // limit shows 10 (the frozen tree has no --limit flag). The fixture
    // already holds 7 tickets, so these land at TCK-0008..0018.
    for n in 0..11 {
        add_ticket(
            &fixture,
            &resolved,
            &format!("Unobtainium ticket number {n}"),
        );
    }
    let out = search_with(&resolved, "unobtainium", SearchScope::All).expect("search");
    assert!(
        out.markdown.starts_with(&format!(
            "search \"unobtainium\" · 11 matches (limit {SEARCH_DEFAULT_LIMIT})\n\n"
        )),
        "{}",
        out.markdown
    );
    let rows = out
        .markdown
        .lines()
        .filter(|line| line.starts_with("| TCK-"))
        .count();
    assert_eq!(rows, SEARCH_DEFAULT_LIMIT);
    assert_eq!(
        out.data.as_array().expect("array").len(),
        SEARCH_DEFAULT_LIMIT,
        "JSON carries the shown tickets only"
    );
}

#[test]
fn empty_result_renders_the_header_and_none() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    let out = search_with(&resolved, "quuxzznotaword", SearchScope::All).expect("search");
    assert_eq!(
        out.markdown,
        "search \"quuxzznotaword\" · 0 matches (limit 10)\n\n_None._"
    );
}

#[test]
fn json_carries_id_score_and_all_hits() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    add_ticket(&fixture, &resolved, "Zorglub master plan");
    set_desc(
        &resolved,
        &fixture.ids.real("TCK-0008"),
        "The zorglub needs a smurf because reasons.\n",
    );
    let out = search_with(&resolved, "zorglub", SearchScope::All).expect("search");
    let array = out.data.as_array().expect("array data");
    assert_eq!(array.len(), 1);
    let entry = &array[0];
    assert_eq!(entry["id"], fixture.ids.id("TCK-0008").as_str());
    assert!(
        entry["score"].as_f64().expect("score").is_finite(),
        "score is a JSON number"
    );
    let hits = entry["hits"].as_array().expect("hits");
    assert_eq!(hits.len(), 2, "title + desc both hit: {hits:?}");
    assert_eq!(hits[0]["source"], "title", "best hit first");
    assert_eq!(hits[1]["source"], "desc");
    for hit in hits {
        assert!(
            hit["snippet"]
                .as_str()
                .expect("snippet")
                .to_lowercase()
                .contains("«zorglub»"),
            "snippet: {hit:?}"
        );
    }
}

#[test]
fn empty_query_and_bad_scope_are_invalid() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    let err = search_with(&resolved, "   ", SearchScope::All).expect_err("empty");
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert_eq!(err.exit_code(), 1);

    let err = SearchScope::parse("everywhere").expect_err("bad scope");
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message
            .contains("title|desc|spec|report|comments|questions|assets|all"),
        "{}",
        err.message
    );
    for word in [
        "title",
        "desc",
        "spec",
        "report",
        "comments",
        "questions",
        "all",
    ] {
        assert!(SearchScope::parse(word).is_ok(), "{word} must parse");
    }
}

#[test]
fn fts5_syntax_errors_are_invalid_with_the_sqlite_message() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    let err = search_with(&resolved, "(", SearchScope::All).expect_err("syntax");
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message.contains("invalid search query"),
        "{}",
        err.message
    );
}

#[test]
fn search_reflects_mutations_and_the_deleted_exclusion() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    add_ticket(&fixture, &resolved, "Mutable title");
    set_desc(
        &resolved,
        &fixture.ids.real("TCK-0008"),
        "Original body text.\n",
    );

    let out = search_with(&resolved, "original", SearchScope::All).expect("before");
    assert!(out.markdown.contains("1 match"));

    // Retitle + rewrite the desc through the live paths: no stale hits.
    resolved
        .store
        .update_ticket(
            &fixture.ids.real("TCK-0008"),
            &ticket::store::TicketPatch {
                position: None,
                title: Some("Retitled completely".to_string()),
                ..Default::default()
            },
        )
        .expect("retitle");
    set_desc(
        &resolved,
        &fixture.ids.real("TCK-0008"),
        "Replacement body text.\n",
    );
    let stale = search_with(&resolved, "original", SearchScope::All).expect("stale");
    assert!(stale.markdown.contains("0 matches"), "no stale hits");
    let fresh = search_with(&resolved, "replacement", SearchScope::All).expect("fresh");
    assert!(fresh.markdown.contains("1 match"));

    // Soft delete removes the ticket from search; restore brings it back.
    resolved
        .store
        .soft_delete_ticket(&fixture.ids.real("TCK-0008"))
        .expect("delete");
    let deleted = search_with(&resolved, "replacement", SearchScope::All).expect("deleted");
    assert!(deleted.markdown.contains("0 matches"));
    resolved
        .store
        .restore_ticket(&fixture.ids.real("TCK-0008"))
        .expect("restore");
    let restored = search_with(&resolved, "replacement", SearchScope::All).expect("restored");
    assert!(restored.markdown.contains("1 match"));
}

// --- similar_fts_with (TCK-0060): the similar-API's FTS fallback core ----

#[test]
fn similar_fts_ranks_title_shares_and_excludes_self() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    add_ticket(
        &fixture,
        &resolved,
        "Rust workspace and CLI scaffold extended",
    );

    let out = similar_fts_with(
        &resolved,
        &fixture.ids.real("TCK-0001"),
        SIMILAR_FTS_DEFAULT_LIMIT,
    )
    .expect("similar fts query");
    assert_eq!(out.data["engine"], "fts", "the engine tag drives the panel");
    let rows = out.data["rows"].as_array().expect("rows");
    let ids: Vec<&str> = rows
        .iter()
        .map(|row| row["id"].as_str().expect("id"))
        .collect();
    assert_eq!(
        ids,
        vec![fixture.ids.id("TCK-0008").as_str()],
        "only the title-overlap sibling; the target never matches itself, and no \
         other fixture title carries TCK-0001's full vocabulary"
    );
    assert_eq!(rows[0]["title"], "Rust workspace and CLI scaffold extended");
    let snippet = rows[0]["snippet"].as_str().expect("snippet");
    assert!(snippet.contains("«"), "snippet marks the match: {snippet}");
    // FTS row shape: exactly {id, title, snippet} — deliberately scoreless.
    let mut keys: Vec<&str> = rows[0]
        .as_object()
        .expect("row object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["id", "snippet", "title"]);
    assert_eq!(out.data["shown"], 1);
    assert_eq!(out.data["total"], 1);

    // The markdown twin (no CLI surface — the API's Output pair).
    assert!(
        out.markdown.starts_with(&fixture.ids.real(
            "similar to TCK-0001 (Rust workspace and CLI scaffold) · top 1 of 1 · title match"
        )),
        "header: {}",
        out.markdown
    );
    assert!(
        out.markdown.contains(
            &fixture
                .ids
                .real("| 1 | TCK-0008 | Rust workspace and CLI scaffold extended |")
        ),
        "table row: {}",
        out.markdown
    );
}

#[test]
fn similar_fts_empty_overlap_is_a_payload_not_an_error() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    // TCK-0005's vocabulary (links/between/tickets) appears in no other
    // fixture title (TCK-0007 is a tombstone with no index rows at all).
    let out = similar_fts_with(
        &resolved,
        &fixture.ids.real("TCK-0005"),
        SIMILAR_FTS_DEFAULT_LIMIT,
    )
    .expect("empty result is Ok");
    assert_eq!(out.data["engine"], "fts");
    assert_eq!(out.data["rows"].as_array().expect("rows").len(), 0);
    assert_eq!(out.data["shown"], 0);
    assert_eq!(out.data["total"], 0);
    assert_eq!(
        out.markdown,
        fixture.ids.real(
            "similar to TCK-0005 (Links between tickets) · top 0 of 0 · title match\n\n_None._"
        )
    );
}

#[test]
fn similar_fts_never_lets_a_title_break_the_match() {
    // Punctuation-rich, hyphenated, and non-ASCII titles: the quoting
    // keeps the query valid, non-tokenized runs (em dash) are dropped, and
    // a punctuation-only title yields zero rows — never a MATCH syntax
    // error bubbling out as Invalid.
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    add_ticket(&fixture, &resolved, "«Zorglub: (v2) — PRJ-0042!»");
    add_ticket(&fixture, &resolved, "Fix the Zorglub (v2) — PRJ-0042!");
    add_ticket(&fixture, &resolved, "— «» ！");

    let out = similar_fts_with(
        &resolved,
        &fixture.ids.real("TCK-0008"),
        SIMILAR_FTS_DEFAULT_LIMIT,
    )
    .expect("punctuation-rich query stays valid");
    let ids: Vec<&str> = out.data["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["id"].as_str().expect("id"))
        .collect();
    assert_eq!(
        ids,
        vec![fixture.ids.id("TCK-0009").as_str()],
        "the token-sharing sibling matches across the punctuation noise"
    );
    let out = similar_fts_with(
        &resolved,
        &fixture.ids.real("TCK-0010"),
        SIMILAR_FTS_DEFAULT_LIMIT,
    )
    .expect("punctuation-only title is Ok");
    assert_eq!(out.data["rows"].as_array().expect("rows").len(), 0);
    assert_eq!(out.data["total"], 0);
}

#[test]
fn similar_fts_limit_windows_like_the_list_convention() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    // TCK-0008 is the target ("Scaffold probe"); seven siblings share BOTH
    // of its tokens (the numbered tails differ, the shared head is what
    // the AND of the target's title terms requires).
    add_ticket(&fixture, &resolved, "Scaffold probe");
    for name in ["one", "two", "three", "four", "five", "six", "seven"] {
        add_ticket(&fixture, &resolved, &format!("Scaffold probe {name}"));
    }
    let out = similar_fts_with(
        &resolved,
        &fixture.ids.real("TCK-0008"),
        SIMILAR_FTS_DEFAULT_LIMIT,
    )
    .expect("default window");
    assert_eq!(out.data["total"], 7, "every sibling shares the vocabulary");
    assert_eq!(
        out.data["shown"], SIMILAR_FTS_DEFAULT_LIMIT,
        "the default window caps the panel"
    );
    let out = similar_fts_with(&resolved, &fixture.ids.real("TCK-0008"), 2).expect("cut window");
    assert_eq!(out.data["shown"], 2);
    assert_eq!(out.data["total"], 7, "total stays the candidate count");
    let out = similar_fts_with(&resolved, &fixture.ids.real("TCK-0008"), 0).expect("0 = unlimited");
    assert_eq!(out.data["shown"], 7);
}

#[test]
fn similar_fts_unknown_and_deleted_targets_are_not_found() {
    let fixture = Fixture::new();
    let resolved = fixture.resolved();
    add_ticket(&fixture, &resolved, "Scaffold probe sibling");
    add_ticket(&fixture, &resolved, "Scaffold probe second sibling");

    let err =
        similar_fts_with(&resolved, "TCK-zzzz", SIMILAR_FTS_DEFAULT_LIMIT).expect_err("unknown id");
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert_eq!(
        err.message,
        "ticket TCK-zzzz not found in project TCK — check the id, or run `ticket list`",
        "the shared task::require_live envelope, byte-identical with the CLI twin"
    );

    // A deleted target answers NotFound too; a deleted candidate drops out
    // (soft-deleted tickets have no index rows, structurally).
    resolved
        .store
        .soft_delete_ticket(&fixture.ids.real("TCK-0009"))
        .expect("delete candidate");
    let err = similar_fts_with(
        &resolved,
        &fixture.ids.real("TCK-0009"),
        SIMILAR_FTS_DEFAULT_LIMIT,
    )
    .expect_err("deleted target");
    assert_eq!(err.kind, ErrorKind::NotFound);
    let out = similar_fts_with(
        &resolved,
        &fixture.ids.real("TCK-0008"),
        SIMILAR_FTS_DEFAULT_LIMIT,
    )
    .expect("query against a world with a deleted candidate");
    let ids: Vec<&str> = out.data["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["id"].as_str().expect("id"))
        .collect();
    assert!(
        !ids.contains(&fixture.ids.id("TCK-0009").as_str()),
        "deleted absent: {ids:?}"
    );
}
