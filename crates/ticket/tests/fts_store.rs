//! FTS index tests (TCK-0016 spec "Tests"), store-level: schema-v2
//! migration + backfill, the tokenizer acceptance set, chunking, the
//! maintenance property (index rows ≡ renderable content after EVERY
//! mutation op, dump-compared), deleted/restore/purge exclusion, rebuild ≡
//! incremental equivalence, source filtering, the bm25 title boost, and the
//! fts5 syntax-error mapping. CLI/output behavior lives in search.rs and
//! search_cli.rs; the markdown golden in render_golden.rs.

use rusqlite::Connection;
use tempfile::{tempdir, TempDir};

use ticket::comments::Anchor;
use ticket::model::TicketStatus;
use ticket::search::{normalize_query, SearchScope};
use ticket::store::{
    chunk_body, CommentFilter, ContentTarget, ContentWrite, DeletedFilter, NewQuestion, NewTicket,
    QuestionFilter, Store, TicketFilter, TicketPatch,
};

/// TCK-0128: every store here allocates from one id seed, so the n-th
/// ticket created in a test is always [`tid`]`(n)`.
const SEED: u64 = 16;

fn open() -> (TempDir, Store) {
    let tmp = tempdir().expect("tempdir");
    let store = Store::open(tmp.path()).expect("open").with_id_seed(SEED);
    (tmp, store)
}

/// The id of the n-th (1-based) ticket a seeded [`open`] store creates
/// (learned once from a scratch store with the same seed).
fn tid(n: usize) -> String {
    static IDS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    IDS.get_or_init(|| {
        let tmp = tempdir().expect("tempdir");
        let store = Store::open(tmp.path()).expect("open").with_id_seed(SEED);
        (0..8)
            .map(|i| {
                store
                    .create_ticket("TCK", new_ticket(&format!("probe {i}")))
                    .expect("probe")
                    .id
            })
            .collect()
    })[n - 1]
        .clone()
}

fn new_ticket(title: &str) -> NewTicket {
    NewTicket {
        title: title.to_string(),
        status: TicketStatus::Todo,
        theme: None,
        release: None,
    }
}

/// The EXPECTED index rows for one ticket, rebuilt from store reads through
/// the same public chunking helper the index uses — the property test's
/// oracle. Order mirrors the index's deterministic insert order: title,
/// desc chunks, spec chunks, visible comments (id-asc), questions (id-asc).
fn expected_rows(store: &Store, id: &str) -> Vec<(String, String, String)> {
    let ticket = store.get_ticket(id).expect("read").expect("row");
    if ticket.deleted_at.is_some() {
        return Vec::new();
    }
    let mut rows = vec![("title".to_string(), ticket.title.clone())];
    for body in chunk_body(&ticket.description) {
        rows.push(("desc".to_string(), body));
    }
    for body in chunk_body(&ticket.spec) {
        rows.push(("spec".to_string(), body));
    }
    for comment in store
        .list_comments(id, &CommentFilter::default())
        .expect("comments")
    {
        rows.push(("comment".to_string(), comment.text));
    }
    for view in store
        .list_questions(id, &QuestionFilter::default())
        .expect("questions")
    {
        let body = match &view.question.answer_text {
            Some(answer) => format!("{}\n\n{answer}", view.question.question),
            None => view.question.question.clone(),
        };
        rows.push(("question".to_string(), body));
    }
    let mut rows: Vec<(String, String, String)> = rows
        .into_iter()
        .map(|(source, body)| (id.to_string(), source, body))
        .collect();
    rows.sort();
    rows
}

/// The index dump as plain tuples.
fn dump(store: &Store) -> Vec<(String, String, String)> {
    store
        .fts_rows()
        .expect("fts rows")
        .into_iter()
        .map(|row| (row.ticket_id, row.source, row.body))
        .collect()
}

/// Distinct matching ticket ids, best-first (hits come back ranked; the
/// same ticket can hit through several sources).
fn ids(store: &Store, query: &str) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for hit in store.search_fts(query, &[]).expect("search") {
        if !seen.contains(&hit.ticket_id) {
            seen.push(hit.ticket_id);
        }
    }
    seen
}

// --- schema / migration ------------------------------------------------------

#[test]
fn fresh_database_is_schema_v9_with_an_empty_fts_table() {
    let (_tmp, store) = open();
    assert_eq!(store.schema_version().expect("version"), 18);
    assert!(dump(&store).is_empty());
    assert!(store
        .search_fts("anything", &[])
        .expect("search")
        .is_empty());
}

/// The migration test: build real content through the live (v2) paths, then
/// regress the database to v1 (drop the fts table, force `user_version`
/// back — the test-only crafting the journal suggests), and reopen with the
/// migration runner: step 2 must recreate the table AND backfill every
/// non-deleted ticket through the same helpers. Deleted tickets stay out.
#[test]
fn migration_step_2_migrates_a_v1_database_and_backfills() {
    let (tmp, store) = open();
    store
        .create_ticket("TCK", new_ticket("Search across tickets PRJ-0042"))
        .expect("create");
    store
        .set_ticket_content(
            &tid(1),
            ContentTarget::Desc,
            "The zorglub needs a smurf because reasons.\n",
        )
        .expect("desc");
    store
        .add_comment(
            &tid(1),
            ContentTarget::Desc,
            Anchor::parse("L1-C1").expect("from"),
            Anchor::parse("L1-C5").expect("to"),
            None,
            "zorglub comment text",
        )
        .expect("comment");
    store
        .add_questions(
            &tid(1),
            &[NewQuestion {
                question: "Is the zorglub searchable?".to_string(),
                suggestions: Vec::new(),
            }],
        )
        .expect("question");
    store
        .create_ticket("TCK", new_ticket("Deleted zorglub ticket"))
        .expect("create 2");
    store.soft_delete_ticket(&tid(2)).expect("delete");
    drop(store);

    // Regress to v1: no fts table, user_version 1.
    {
        let conn = Connection::open(tmp.path().join(".ticket").join("ticket.db")).expect("raw");
        conn.execute_batch(
            "DROP TABLE fts; DROP INDEX idx_tickets_card_rank; ALTER TABLE tickets DROP \
             COLUMN priority; ALTER TABLE tickets DROP COLUMN card_rank; \
             ALTER TABLE questions DROP COLUMN revised_at; \
             ALTER TABLE tickets DROP COLUMN status_changed_at; \
             ALTER TABLE tickets DROP COLUMN status_history; ALTER TABLE tickets DROP COLUMN assignee; \
             ALTER TABLE comments DROP COLUMN actor; \
             ALTER TABLE questions DROP COLUMN asked_by; \
             ALTER TABLE questions DROP COLUMN answered_by; \
             ALTER TABLE questions DROP COLUMN resolved_by; \
             ALTER TABLE questions DROP COLUMN revised_by; \
             PRAGMA user_version=1;",
        )
        .expect("regress to v1");
    }

    // Reopen: migration step 2 recreates the table and backfills (and the
    // v5/v6/v7/v8/v9/v10/v11 steps re-apply their additive DDL over the regressed row).
    let store = Store::open(tmp.path()).expect("reopen");
    assert_eq!(store.schema_version().expect("version"), 18);
    for query in ["zorglub", "\"PRJ-0042\"", "smurf"] {
        assert_eq!(
            ids(&store, query),
            vec![tid(1)],
            "backfill must make pre-migration {query:?} content searchable"
        );
    }
    // The tombstone was not backfilled.
    assert!(!ids(&store, "Deleted").contains(&tid(2)));

    // Reopening does not re-run: clear the index by hand, reopen, and the
    // rows stay gone (a re-running backfill would have restored them).
    drop(store);
    {
        let conn = Connection::open(tmp.path().join(".ticket").join("ticket.db")).expect("raw");
        conn.execute("DELETE FROM fts", ()).expect("wipe fts");
    }
    let store = Store::open(tmp.path()).expect("reopen 2");
    assert_eq!(store.schema_version().expect("version"), 18);
    assert!(
        dump(&store).is_empty(),
        "backfill must not re-run on reopen"
    );
    // ...and the repair hammer recovers it (equivalence with the backfill).
    store.rebuild_fts().expect("rebuild");
    assert_eq!(ids(&store, "zorglub"), vec![tid(1)]);
}

// --- tokenizer (acceptance set) ----------------------------------------------

#[test]
fn tokenizer_matches_the_acceptance_set() {
    let (_tmp, store) = open();
    store
        .create_ticket("TCK", new_ticket("Fix PRJ-0042 in the kebab-case module"))
        .expect("t1");
    store
        .set_ticket_content(
            &tid(1),
            ContentTarget::Desc,
            "Uses snake_case naming and café checkpoints.\n\nCJK run: 中文测试文本 here.\n",
        )
        .expect("desc");

    // Single tokens (quoted on the query side — the FTS5 query parser does
    // not honor tokenchars; the search command quotes hyphenated barewords).
    assert_eq!(ids(&store, "\"PRJ-0042\""), vec![tid(1)]);
    assert_eq!(ids(&store, "\"kebab-case\""), vec![tid(1)]);
    assert_eq!(ids(&store, "snake_case"), vec![tid(1)]);
    // Prefix of a hyphenated token.
    assert_eq!(ids(&store, "\"PRJ-00\"*"), vec![tid(1)]);
    // A hyphenless prefix cannot match inside the token.
    assert!(ids(&store, "kebab").is_empty());
    // Diacritics fold both ways (remove_diacritics 1).
    assert_eq!(ids(&store, "cafe"), vec![tid(1)]);
    assert_eq!(ids(&store, "café"), vec![tid(1)]);
    // CJK: the run is ONE token — the full quoted run and a prefix match;
    // a bare multi-character sub-run does not.
    assert_eq!(ids(&store, "\"中文测试文本\""), vec![tid(1)]);
    assert_eq!(ids(&store, "中*"), vec![tid(1)]);
    assert!(ids(&store, "中文").is_empty());
}

// --- chunking -----------------------------------------------------------------

#[test]
fn chunk_body_splits_on_blank_lines_and_hard_splits_long_paragraphs() {
    assert!(chunk_body("").is_empty());
    assert!(chunk_body("  \n\n \n").is_empty());
    assert_eq!(
        chunk_body("first para\nsecond line\n\nsecond para\n"),
        vec![
            "first para\nsecond line".to_string(),
            "second para".to_string()
        ]
    );

    // A >2 KB paragraph hard-splits at char boundaries (multi-byte safe).
    let marker = "é"; // 2 bytes per char
    let long = marker.repeat(2000); // 4000 bytes, one paragraph
    let chunks = chunk_body(&long);
    assert!(chunks.len() > 1, "must hard-split: {} chunks", chunks.len());
    for chunk in &chunks {
        assert!(chunk.len() <= 2048, "chunk over the ~2 KB ceiling");
    }
    let rejoined = chunks.concat();
    assert_eq!(rejoined, long, "hard split must not drop characters");
}

// --- maintenance property ------------------------------------------------------

/// The property test: after EVERY mutation op, the index rows equal the
/// renderable content rebuilt from reads (exact order — the index insert
/// order is deterministic). Ops that change no searchable text (comment
/// close/reopen, question approve/resolve, link ops, mirror regeneration)
/// must leave the dump byte-identical, which the next assert catches too.
#[test]
fn index_rows_match_renderable_content_after_every_mutation() {
    let (_tmp, store) = open();
    let check = |store: &Store| {
        let all = store
            .list_tickets(&TicketFilter {
                deleted: DeletedFilter::Include,
                ..TicketFilter::default()
            })
            .expect("tickets");
        let mut expected = Vec::new();
        for ticket in &all {
            expected.extend(expected_rows(store, &ticket.id));
        }
        // `fts_rows` orders by (ticket_id, source, body); since TCK-0128
        // ids are random, so the list order is not the id order.
        expected.sort();
        assert_eq!(dump(store), expected, "index drifted from content");
    };

    store
        .create_ticket("TCK", new_ticket("Original title"))
        .expect("create");
    check(&store);

    store
        .update_ticket(
            &tid(1),
            &TicketPatch {
                position: None,
                title: Some("Retitled with zorglub".to_string()),
                ..TicketPatch::default()
            },
        )
        .expect("retitle");
    check(&store);

    // A metadata-only patch (move) reindexes nothing wrong either.
    store
        .update_ticket(
            &tid(1),
            &TicketPatch {
                status: Some(TicketStatus::Doing),
                ..TicketPatch::default()
            },
        )
        .expect("move");
    check(&store);

    let write: ContentWrite = store
        .set_ticket_content(
            &tid(1),
            ContentTarget::Desc,
            "The zorglub needs a smurf.\n\nSecond paragraph with blorp.\n",
        )
        .expect("desc set");
    assert_eq!(write.reanchor.considered, 0);
    check(&store);

    store
        .set_ticket_content(&tid(1), ContentTarget::Spec, "Spec line one only.\n")
        .expect("spec set");
    check(&store);

    // Comment lifecycle: add, edit, close (no text change), reopen, remove.
    let (comment, _) = store
        .add_comment(
            &tid(1),
            ContentTarget::Desc,
            Anchor::parse("L1-C1").expect("from"),
            Anchor::parse("L1-C5").expect("to"),
            None,
            "a comment about blorp",
        )
        .expect("comment add");
    check(&store);

    store
        .edit_comment(&tid(1), &comment.id, "edited text about zorglub")
        .expect("comment edit");
    check(&store);

    store
        .set_comment_status(&tid(1), &comment.id, false)
        .expect("comment close");
    check(&store); // closed comments stay searchable (text unchanged)
    assert!(
        ids(&store, "zorglub").contains(&tid(1)),
        "closed comment text still matches"
    );

    store
        .set_comment_status(&tid(1), &comment.id, true)
        .expect("comment reopen");
    check(&store);

    store
        .remove_comment(&tid(1), &comment.id)
        .expect("comment remove");
    check(&store);
    assert!(
        !dump(&store)
            .iter()
            .any(|(_, source, body)| source == "comment" && body.contains("zorglub")),
        "removed comment must leave the index immediately"
    );

    // Question lifecycle: add (with suggestions), answer, approve, resolve.
    let added = store
        .add_questions(
            &tid(1),
            &[
                NewQuestion {
                    question: "Where is the zorglub?".to_string(),
                    suggestions: vec!["In the index".to_string(), "Nowhere".to_string()],
                },
                NewQuestion {
                    question: "Is blorp settled?".to_string(),
                    suggestions: Vec::new(),
                },
            ],
        )
        .expect("questions");
    let (q1, q2) = (added[0].question.id.clone(), added[1].question.id.clone());
    check(&store);

    store
        .answer_question(&tid(1), &q1, "Yes, in the smurf cave.")
        .expect("answer");
    check(&store);
    assert!(
        ids(&store, "smurf").contains(&tid(1)),
        "answer text must be searchable"
    );

    store
        .approve_suggestion(&tid(1), &q1, 2)
        .expect("approve (multi-select on the answered question)");
    check(&store);

    store
        .answer_question(&tid(1), &q2, "Answered, so it can resolve.")
        .expect("answer 2");
    check(&store);
    store.resolve_question(&tid(1), &q2).expect("resolve");
    check(&store);

    // Second ticket + link ops (no searchable text — index untouched).
    store
        .create_ticket("TCK", new_ticket("Other ticket mentioning blorp"))
        .expect("create 2");
    check(&store);
    store
        .link_add(&tid(1), ticket::store::LinkKind::Related, &tid(2))
        .expect("link");
    check(&store);

    // Soft delete removes the rows; restore reindexes them.
    store.soft_delete_ticket(&tid(1)).expect("delete");
    assert!(
        !dump(&store).iter().any(|(id, _, _)| id == &tid(1)),
        "soft delete must remove every index row"
    );
    store.restore_ticket(&tid(1)).expect("restore");
    check(&store);

    // Purge drops the rows with the ticket.
    store.purge_ticket(&tid(2)).expect("purge");
    assert!(
        !dump(&store).iter().any(|(id, _, _)| id == &tid(2)),
        "purge must drop the index rows"
    );
    check(&store);
}

#[test]
fn deleted_tickets_never_match_across_their_comments_and_questions() {
    let (_tmp, store) = open();
    store
        .create_ticket("TCK", new_ticket("zorglub title"))
        .expect("t1");
    store
        .set_ticket_content(&tid(1), ContentTarget::Desc, "zorglub body\n")
        .expect("desc");
    store
        .add_comment(
            &tid(1),
            ContentTarget::Desc,
            Anchor::parse("L1-C1").expect("from"),
            Anchor::parse("L1-C8").expect("to"),
            None,
            "zorglub comment",
        )
        .expect("comment");
    store
        .add_questions(
            &tid(1),
            &[NewQuestion {
                question: "zorglub question".to_string(),
                suggestions: Vec::new(),
            }],
        )
        .expect("question");
    store.soft_delete_ticket(&tid(1)).expect("delete");
    assert!(
        ids(&store, "zorglub").is_empty(),
        "deleted tickets and their comments/questions never match"
    );
    store.restore_ticket(&tid(1)).expect("restore");
    let hits = ids(&store, "zorglub");
    assert_eq!(hits.len(), 1, "restore reindexes: one ticket again");
}

// --- rebuild (sync --reindex) ---------------------------------------------------

#[test]
fn rebuild_fts_is_equivalent_to_incremental_and_idempotent() {
    let (_tmp, store) = open();
    populate(&store);
    let incremental = dump(&store);
    assert!(!incremental.is_empty());

    // The repair hammer: delete everything, rebuild, compare byte-for-byte.
    store.conn().execute("DELETE FROM fts", ()).expect("wipe");
    assert!(dump(&store).is_empty());
    let count = store.rebuild_fts().expect("rebuild");
    assert_eq!(count, 2, "one index rebuild per non-deleted ticket");
    assert_eq!(dump(&store), incremental, "rebuild must equal incremental");

    // Idempotent: a second rebuild changes nothing.
    store.rebuild_fts().expect("rebuild 2");
    assert_eq!(dump(&store), incremental);
}

fn populate(store: &Store) {
    store
        .create_ticket("TCK", new_ticket("Zorglub implementation PRJ-0042"))
        .expect("t1");
    store
        .set_ticket_content(
            &tid(1),
            ContentTarget::Desc,
            "First paragraph about the zorglub.\n\nSecond paragraph, other words.\n",
        )
        .expect("d1");
    store
        .set_ticket_content(&tid(1), ContentTarget::Spec, "Spec with kebab-case ids.\n")
        .expect("s1");
    store
        .add_comment(
            &tid(1),
            ContentTarget::Desc,
            Anchor::parse("L1-C1").expect("from"),
            Anchor::parse("L1-C6").expect("to"),
            None,
            "comment one",
        )
        .expect("c1");
    store
        .add_questions(
            &tid(1),
            &[NewQuestion {
                question: "question one".to_string(),
                suggestions: Vec::new(),
            }],
        )
        .expect("q1");
    store
        .create_ticket("TCK", new_ticket("Second ticket, smurf content"))
        .expect("t2");
    store
        .set_ticket_content(&tid(2), ContentTarget::Desc, "The smurf paragraph.\n")
        .expect("d2");
    store
        .create_ticket("TCK", new_ticket("Deleted tombstone ticket"))
        .expect("t3");
    store.soft_delete_ticket(&tid(3)).expect("del");
}

// --- query surface ---------------------------------------------------------------

#[test]
fn search_filters_by_source_scope() {
    let (_tmp, store) = open();
    populate(&store);
    let all = store.search_fts("zorglub", &[]).expect("all");
    assert!(all.iter().any(|hit| hit.source == "title"));
    assert!(all.iter().any(|hit| hit.source == "desc"));

    let titles = store.search_fts("zorglub", &["title"]).expect("title");
    assert!(!titles.is_empty());
    assert!(titles.iter().all(|hit| hit.source == "title"));

    let questions = store.search_fts("zorglub", &["question"]).expect("q");
    assert!(questions.is_empty(), "zorglub is not in a question here");
}

#[test]
fn title_hits_rank_first_via_the_bm25_boost() {
    let (_tmp, store) = open();
    populate(&store);
    let hits = store.search_fts("zorglub", &[]).expect("search");
    assert_eq!(
        hits[0].source, "title",
        "5.0 x bm25 must outrank desc's 1.0"
    );
    assert!(
        hits[0].score < 0.0,
        "bm25 scores are negative (lower = better)"
    );
    // And a desc-only hit still appears.
    assert!(hits.iter().any(|hit| hit.source == "desc"));
}

#[test]
fn fts5_syntax_errors_map_to_invalid_with_the_sqlite_message() {
    let (_tmp, store) = open();
    for query in ["(", "spec:zorglub", "\"unterminated", "a OR"] {
        let err = store.search_fts(query, &[]).expect_err("must fail");
        assert_eq!(
            err.kind,
            ticket::error::ErrorKind::Invalid,
            "query {query:?}: {err}"
        );
        assert_eq!(err.exit_code(), 1);
        assert!(
            err.message.contains("invalid search query"),
            "message: {}",
            err.message
        );
    }
}

#[test]
fn fts5_operators_pass_through() {
    let (_tmp, store) = open();
    populate(&store);
    // Implicit AND, explicit OR, NOT, phrase, prefix — all live syntax.
    assert_eq!(ids(&store, "zorglub smurf"), Vec::<String>::new());
    assert_eq!(ids(&store, "zorglub OR smurf").len(), 2);
    assert_eq!(ids(&store, "smurf NOT zorglub"), vec![tid(2)]);
    assert_eq!(ids(&store, "\"smurf content\""), vec![tid(2)]);
    assert_eq!(ids(&store, "zorgl*"), vec![tid(1)]);
}

// --- query translation (unit level) ----------------------------------------------

/// The translation the search command applies (verified against the bundled
/// FTS5 above): domain column filters become `body:` + source constraints;
/// hyphenated barewords are quoted; everything else is verbatim.
#[test]
fn normalize_query_translates_domain_columns_and_hyphens() {
    use ticket::store::{SOURCE_DESC, SOURCE_TITLE};
    let (q, s) = normalize_query("spec:zorglub");
    assert_eq!(
        (q.as_str(), s.as_slice()),
        ("body:zorglub", ["spec"].as_slice())
    );
    let (q, s) = normalize_query("PRJ-0042");
    assert_eq!(q, "\"PRJ-0042\"");
    assert!(s.is_empty());
    let (q, s) = normalize_query("title:PRJ-0042*");
    assert_eq!(q, "body:\"PRJ-0042\"*");
    assert_eq!(s, [SOURCE_TITLE]);
    let (q, s) = normalize_query("comments:\"a phrase\" OR question:foo");
    assert_eq!(q, "body:\"a phrase\" OR body:foo");
    assert_eq!(s, ["comment", "question"]);
    // Plural scope words map to the singular sources.
    let (_, s) = normalize_query("desc:zebra questions:quetzal");
    assert_eq!(s, ["desc", "question"]);
    assert_eq!(SOURCE_DESC, "desc");
    // Inside quotes nothing is rewritten.
    let (q, s) = normalize_query("\"spec:zorglub PRJ-0042\"");
    assert_eq!(q, "\"spec:zorglub PRJ-0042\"");
    assert!(s.is_empty());
    // A leading '-' is FTS5 column-filter sugar — left verbatim.
    let (q, s) = normalize_query("-spec:zorglub");
    assert_eq!(q, "-spec:zorglub");
    assert!(s.is_empty());
    // A leading '-' with NO column after it is the spec's NOT shorthand.
    let (q, s) = normalize_query("flimflam -gadgetron");
    assert_eq!(q, "flimflam NOT gadgetron");
    assert!(s.is_empty());
    // ...composing with the hyphen-bareword quoting.
    let (q, _) = normalize_query("-kebab-case");
    assert_eq!(q, "NOT \"kebab-case\"");
    // ...but a '-' in a filter's term position keeps its column meaning.
    let (q, _) = normalize_query("title:-foo");
    assert_eq!(q, "body:-foo");
    // Real column names pass through untouched.
    let (q, s) = normalize_query("body:zorglub");
    assert_eq!(
        (q.as_str(), s.as_slice()),
        ("body:zorglub", Vec::<&str>::new().as_slice())
    );
    // NOT keywords and snake_case are untouched.
    let (q, s) = normalize_query("snake_case NOT other");
    assert_eq!(
        (q.as_str(), s.as_slice()),
        ("snake_case NOT other", Vec::<&str>::new().as_slice())
    );
}

// A scope-sources sanity check from the search surface (kept here because
// the store owns the source spellings).
#[test]
fn search_scope_maps_to_sources() {
    use ticket::store::{SOURCE_COMMENT, SOURCE_DESC, SOURCE_QUESTION, SOURCE_SPEC, SOURCE_TITLE};
    assert_eq!(SearchScope::Title.sources(), [SOURCE_TITLE]);
    assert_eq!(SearchScope::Desc.sources(), [SOURCE_DESC]);
    assert_eq!(SearchScope::Spec.sources(), [SOURCE_SPEC]);
    assert_eq!(SearchScope::Comments.sources(), [SOURCE_COMMENT]);
    assert_eq!(SearchScope::Questions.sources(), [SOURCE_QUESTION]);
    assert!(SearchScope::All.sources().is_empty());
}

/// TCK-stcf: every index row has exactly one `fts_rows` owner entry, so a
/// ticket's rows are deleted by rowid. Reindexing, soft delete, restore,
/// purge and a raw wipe + rebuild keep the map and the index in step, and
/// a reindex never leaves an earlier generation's row behind.
#[test]
fn the_fts_row_map_tracks_every_index_row() {
    let (_tmp, store) = open();
    populate(&store);
    let consistent = |store: &Store| {
        let unmapped: i64 = store
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM fts WHERE rowid NOT IN \
                 (SELECT fts_rowid FROM fts_rows WHERE fts_rows.ticket_id = fts.ticket_id)",
                (),
                |row| row.get(0),
            )
            .expect("unmapped");
        let dangling: i64 = store
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM fts_rows WHERE fts_rowid NOT IN (SELECT rowid FROM fts)",
                (),
                |row| row.get(0),
            )
            .expect("dangling");
        assert_eq!((unmapped, dangling), (0, 0));
        for id in [tid(1), tid(2)] {
            let mut got: Vec<_> = dump(store).into_iter().filter(|row| row.0 == id).collect();
            let mut want = match store.get_ticket(&id).expect("get") {
                Some(ticket) if ticket.deleted_at.is_none() => expected_rows(store, &id),
                _ => Vec::new(),
            };
            got.sort();
            want.sort();
            assert_eq!(got, want, "{id}");
        }
    };
    consistent(&store);
    for round in 0..3 {
        store
            .set_ticket_content(
                &tid(1),
                ContentTarget::Desc,
                &format!("Round {round} paragraph.\n\nAnother {round}.\n"),
            )
            .expect("desc");
        consistent(&store);
    }
    store.soft_delete_ticket(&tid(2)).expect("delete");
    consistent(&store);
    store.restore_ticket(&tid(2)).expect("restore");
    consistent(&store);
    store.conn().execute("DELETE FROM fts", ()).expect("wipe");
    store.rebuild_fts().expect("rebuild");
    consistent(&store);
    store.purge_ticket(&tid(2)).expect("purge");
    consistent(&store);
}
