//! TCK-0015 in-process command tests (everything injected): `question add`
//! batch atomicity (invalid line 3 of 4 → zero inserts, error naming line
//! 3), the inserted table + summary line, list filters/tables/JSON shapes,
//! the mutation blocks, the guard matrix at the command layer, and the
//! mirror contract — questions.md regen only (ticket.md/spec.md and their
//! mirror_state rows untouched), placeholder→real first regen is an
//! ordinary write, hand-edited questions.md warns + skips + exits 2 with
//! the DB committed, and `task show`'s open-question count tracks live
//! rows. Storage-level seams live in `questions_store.rs`.

use std::path::PathBuf;

use serde_json::{json, Value};
use ticket::envelope::Output;
use ticket::error::{ErrorKind, TicketError};
use ticket::model::TicketStatus;
use ticket::project::resolution::ResolvedProject;
use ticket::questions::{
    add_with, answer_with, approve_with, clarify_with, edit_with, list_project_with, list_with,
    reopen_with, resolve_with, unanswer_with, unapprove_with, unclarify_with,
};
use ticket::task::{new_with, show_with};

use crate::common;
use common::Sandbox;

use common::ids;

thread_local! {
    /// TCK-0128: this test's placeholder ↔ real id map (`TCK-0001` = the
    /// first ticket created, …).
    static IDS: ids::Ids = ids::Ids::new();
}

/// `text` with every placeholder id replaced by the real one.
fn r(text: &str) -> String {
    IDS.with(|ids| ids.real(text))
}

/// Create a ticket through the `task new` core and learn its id.
fn create(resolved: &mut ResolvedProject, title: &str) {
    let out = new_with(resolved, title, TicketStatus::Todo, None, None).unwrap();
    IDS.with(|ids| ids.learn(out.data["id"].as_str().unwrap()));
}

// --- sandbox ------------------------------------------------------------------

/// Fresh resolved project with one live ticket `TCK-0001` (its mirror
/// directory and three placeholder/real files already on disk).
fn with_ticket(title: &str) -> (Sandbox, ResolvedProject) {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    create(&mut resolved, title);
    (sb, resolved)
}

/// The ticket's mirror directory on disk (exactly one `<id>-*` dir in a
/// test sandbox).
fn mirror_dir(resolved: &ResolvedProject, id: &str) -> PathBuf {
    let prefix = format!("{id}-");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&resolved.task_dir)
        .unwrap()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.is_dir()
                && path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with(&prefix))
        })
        .collect();
    dirs.sort();
    assert_eq!(dirs.len(), 1, "one mirror directory for {id}");
    dirs.remove(0)
}

/// `question add` on the ticket behind `placeholder`, learning the ids.
fn add_to(resolved: &mut ResolvedProject, placeholder: &str, stdin: &str) -> Output {
    let out = add_with(
        resolved,
        &r(placeholder),
        stdin,
        ticket::questions::LocalFiles::Disabled,
    )
    .unwrap();
    IDS.with(|ids| ids.learn_discussion(&out.data));
    out
}

fn add(resolved: &mut ResolvedProject, stdin: &str) -> Result<Output, TicketError> {
    let out = add_with(
        resolved,
        &r("TCK-0001"),
        stdin,
        ticket::questions::LocalFiles::Disabled,
    );
    // TCK-0131: question ids are random — learn them as `q-00000N`.
    if let Ok(out) = &out {
        IDS.with(|ids| ids.learn_discussion(&out.data));
    }
    out
}

const MIX: &str =
    "{\"question\":\"You want A or B?\",\"suggestions\":[{\"text\":\"A\"},{\"text\":\"B\"}]}\n\
                   {\"question\":\"What is the target release?\"}\n";

// --- add ----------------------------------------------------------------------

#[test]
fn add_prints_the_inserted_table_and_summary_line() {
    let (_sb, mut resolved) = with_ticket("Questions");
    let out = add(&mut resolved, MIX).unwrap();
    assert_eq!(
        out.markdown,
        r("| ID | Question |\n|---|---|\n\
         | q-000001 | You want A or B? |\n\
         | q-000002 | What is the target release? |\n\
         \n2 questions added → TCK-0001 has 2 open")
    );
    assert_eq!(out.data["added"], 2);
    assert_eq!(out.data["open"], 2);
    assert_eq!(out.data["rows"][0]["suggestions"][0]["text"], "A");
    assert_eq!(out.data["rows"][0]["suggestions"][0]["approved"], false);
    assert_eq!(
        out.data["rows"][1]["suggestions"].as_array().unwrap().len(),
        0
    );
    assert_eq!(out.data["rows"][1]["answer"], serde_json::json!(null));
    // A clean add is drift-free (exit 0).
    assert!(!out.needs_attention_code());
}

#[test]
fn add_singular_summary_and_60_char_preview() {
    let (_sb, mut resolved) = with_ticket("Questions");
    let long = "x".repeat(72);
    let out = add(&mut resolved, &format!("{{\"question\":\"{long}\"}}\n")).unwrap();
    assert!(out
        .markdown
        .contains(&r(&format!("| q-000001 | {}… |", "x".repeat(60)))));
    assert!(out
        .markdown
        .contains(&r("\n1 question added → TCK-0001 has 1 open")));
}

#[test]
fn invalid_line_3_of_4_aborts_the_whole_batch_before_any_write() {
    let (_sb, mut resolved) = with_ticket("Questions");
    let before = resolved.store.get_ticket(&r("TCK-0001")).unwrap().unwrap();
    let stdin = "{\"question\":\"one\"}\n\
                 {\"question\":\"two\"}\n\
                 {\"queston\":\"typo key\"}\n\
                 {\"question\":\"four\"}\n";
    let err = add(&mut resolved, stdin).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message.starts_with("line 3:"),
        "the error names the physical line: {}",
        err.message
    );
    // Zero inserts, counter untouched, ticket row untouched.
    let count: i64 = resolved
        .store
        .conn()
        .query_row("SELECT COUNT(*) FROM questions", (), |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
    let counter: i64 = resolved
        .store
        .conn()
        .query_row(
            "SELECT value FROM counters WHERE name = 'question'",
            (),
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(counter, 0, "a rolled-back batch consumes no ids");
    let after = resolved.store.get_ticket(&r("TCK-0001")).unwrap().unwrap();
    assert_eq!(after.modified_at, before.modified_at);
    // And the next batch starts from q-000001.
    let out = add(&mut resolved, "{\"question\":\"clean\"}\n").unwrap();
    assert!(out.markdown.contains(&r("| q-000001 | clean |")));
}

#[test]
fn batch_line_validation_matrix() {
    let (_sb, mut resolved) = with_ticket("Questions");
    // Empty lines are skipped (physical numbering keeps them).
    let out = add(
        &mut resolved,
        "\n{\"question\":\"one\"}\n\n{\"question\":\"two\"}\n",
    )
    .unwrap();
    assert!(out.markdown.contains("2 questions added"));
    // Each invalid shape names its line.
    for (stdin, needle) in [
        ("{\"suggestions\":[]}\n", "line 1: missing field `question`"),
        (
            "{\"question\":\"  \"}\n",
            "line 1: question must be non-empty",
        ),
        (
            "{\"question\":\"q\",\"suggestions\":[{\"text\":\"\"}]}\n",
            "line 1: suggestions[0].text must be at least 1 char",
        ),
        (
            "{\"question\":\"q\",\"extra\":true}\n",
            "line 1: unknown field `extra`",
        ),
        // TCK-vhsa: only a leading `{` is JSONL — anything else is markdown.
        ("[1,2]\n", "line 1: text before the first \"# \" question"),
        ("{\"question\": broken\n", "line 1: expected value"),
    ] {
        let err = add(&mut resolved, stdin).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{stdin:?}");
        assert!(
            err.message.contains(needle),
            "{stdin:?}: {} does not contain {needle:?}",
            err.message
        );
    }
    // Whitespace-only suggestion text is the empty case too (the repo's
    // piping-mistake stance), named with its index.
    let err = add(
        &mut resolved,
        "{\"question\":\"q\",\"suggestions\":[{\"text\":\"ok\"},{\"text\":\" \"}]}\n",
    )
    .unwrap_err();
    assert!(
        err.message
            .contains("suggestions[1].text must be at least 1 char"),
        "{}",
        err.message
    );
    // No questions at all: the empty-input guard.
    for stdin in ["", "\n", "   \n\n"] {
        let err = add(&mut resolved, stdin).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert!(
            err.message.contains("empty question batch"),
            "{stdin:?}: {}",
            err.message
        );
    }
}

// --- list ---------------------------------------------------------------------

#[test]
fn list_defaults_to_open_with_the_checklist_shape() {
    let (_sb, mut resolved) = with_ticket("Questions");
    add(&mut resolved, MIX).unwrap();
    add(
        &mut resolved,
        "{\"question\":\"Settled?\",\"suggestions\":[{\"text\":\"yes\"},{\"text\":\"no\"}]}\n",
    )
    .unwrap();
    approve_with(&mut resolved, &r("TCK-0001"), &r("q-000003"), 1).unwrap();

    let out = list_with(&mut resolved, &r("TCK-0001"), None).unwrap();
    assert_eq!(
        out.markdown,
        r("## Open questions · TCK-0001\n\n\
         | ID | Question | Suggestions |\n|---|---|---|\n\
         | q-000001 | You want A or B? | 2 (0 approved) |\n\
         | q-000002 | What is the target release? | 0 |")
    );
    assert_eq!(out.data["total"], 2);
    assert_eq!(out.data["shown"], 2);

    let answered = list_with(&mut resolved, &r("TCK-0001"), Some("answered")).unwrap();
    assert!(answered
        .markdown
        .starts_with(&r("## Answered questions · TCK-0001")));
    assert!(answered
        .markdown
        .contains(&r("| q-000003 | Settled? | 2 (1 approved) |")));
    assert_eq!(answered.data["total"], 1);

    resolve_question(&mut resolved, &r("q-000003"));
    let resolved_list = list_with(&mut resolved, &r("TCK-0001"), Some("resolved")).unwrap();
    assert!(resolved_list
        .markdown
        .starts_with(&r("## Resolved questions · TCK-0001")));
    assert!(resolved_list
        .markdown
        .contains(&r("| q-000003 | Settled? | 2 (1 approved) |")));

    let err = list_with(&mut resolved, &r("TCK-0001"), Some("bogus")).unwrap_err();
    assert!(
        err.message
            .contains("must be one of open|answered|resolved"),
        "{}",
        err.message
    );

    // An empty result keeps the heading and says so.
    add(&mut resolved, "{\"question\":\"only\"}\n").unwrap();
    approve_with(&mut resolved, &r("TCK-0001"), &r("q-000004"), 1).unwrap_err(); // no suggestions
    answer_with(&mut resolved, &r("TCK-0001"), &r("q-000004"), "done").unwrap();
    let answered = list_with(&mut resolved, &r("TCK-0001"), Some("answered")).unwrap();
    assert!(answered
        .markdown
        .contains(&r("## Answered questions · TCK-0001")));
    assert!(answered.markdown.contains(&r("| q-000004 | only | 0 |")));
    let open = list_with(&mut resolved, &r("TCK-0001"), None).unwrap();
    assert_eq!(
        open.markdown,
        r("## Open questions · TCK-0001\n\n\
         | ID | Question | Suggestions |\n|---|---|---|\n\
         | q-000001 | You want A or B? | 2 (0 approved) |\n\
         | q-000002 | What is the target release? | 0 |")
    );
    // A second sandbox: its ticket is the second one this test created.
    let mut none = with_ticket("Empty");
    let out = list_with(&mut none.1, &r("TCK-0002"), None).unwrap();
    assert_eq!(out.markdown, r("## Open questions · TCK-0002\n\n_None._"));
    assert_eq!(out.data["total"], 0);
}

#[test]
fn list_json_carries_the_spec_443_object_shape() {
    let (_sb, mut resolved) = with_ticket("Questions");
    add(&mut resolved, MIX).unwrap();
    answer_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), "Do A.").unwrap();
    let out = list_with(&mut resolved, &r("TCK-0001"), Some("answered")).unwrap();
    let row = &out.data["rows"][0];
    assert_eq!(row["id"], r("q-000001"));
    assert_eq!(row["status"], "answered");
    assert_eq!(row["question"], "You want A or B?");
    assert_eq!(
        row["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (s["text"].clone(), s["approved"].clone()))
            .collect::<Vec<_>>(),
        vec![
            (serde_json::json!("A"), serde_json::json!(false)),
            (serde_json::json!("B"), serde_json::json!(false))
        ]
    );
    let answer = &row["answer"];
    assert!(answer["text"] == "Do A.");
    assert!(answer["date"].as_str().unwrap().ends_with('Z'));
    // The storage spellings never leak into the JSON view.
    assert!(row.get("answer_date").is_none());
    assert!(row.get("answer_text").is_none());
}

// --- mutations ----------------------------------------------------------------

#[test]
fn mutations_print_the_updated_question_block() {
    let (_sb, mut resolved) = with_ticket("Questions");
    add(&mut resolved, MIX).unwrap();

    let out = approve_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), 2).unwrap();
    assert_eq!(
        out.markdown,
        r("## q-000001 · answered\n\n\
         You want A or B?\n\n\
         - [ ] A\n\
         - [x] B")
    );
    assert_eq!(out.data["status"], "answered");
    assert_eq!(out.data["suggestions"][1]["approved"], true);

    let out = answer_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), "B, please.").unwrap();
    assert!(out
        .markdown
        .starts_with(&r("## q-000001 · answered\n\nYou want A or B?\n\n")));
    assert!(
        out.markdown.contains("> **Answer** ("),
        "the blockquote with the datetime form: {}",
        out.markdown
    );
    assert!(out.markdown.ends_with("): B, please."));
    assert_eq!(out.data["answer"]["text"], "B, please.");

    let out = resolve_with(&mut resolved, &r("TCK-0001"), &r("q-000001")).unwrap();
    assert!(out.markdown.starts_with(&r("## q-000001 · resolved\n")));
    assert_eq!(out.data["status"], "resolved");
}

#[test]
fn answer_guards_and_overwrite() {
    let (_sb, mut resolved) = with_ticket("Questions");
    add(&mut resolved, MIX).unwrap();
    for text in ["", "  \n "] {
        let err = answer_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), text).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert!(
            err.message.contains("empty answer text"),
            "{text:?}: {}",
            err.message
        );
    }
    // A trailing newline from stdin is dropped; interior newlines stay and
    // every line rides inside the blockquote.
    let out = answer_with(
        &mut resolved,
        &r("TCK-0001"),
        &r("q-000001"),
        "line one\nline two\n",
    )
    .unwrap();
    assert!(out.markdown.contains("> **Answer** ("));
    assert!(out.markdown.contains("\n> line two"));
    assert_eq!(out.data["answer"]["text"], "line one\nline two");
}

// --- mirror: questions.md only -------------------------------------------------

#[test]
fn question_ops_regenerate_only_questions_md() {
    let (_sb, mut resolved) = with_ticket("Questions");
    // Bytes and bookkeeping BEFORE any question op: ticket.md/spec.md must
    // come out of the whole test byte-identical, their mirror_state rows
    // unchanged (the fresh-render comparison the mirror suite pins).
    let dir = mirror_dir(&resolved, &r("TCK-0001"));
    let ticket_md_before = std::fs::read(dir.join("ticket.md")).unwrap();
    let spec_md_before = std::fs::read(dir.join("spec.md")).unwrap();
    let ticket = resolved.store.get_ticket(&r("TCK-0001")).unwrap().unwrap();
    let links = resolved.store.ticket_links(&r("TCK-0001")).unwrap();
    let rows_before: Vec<_> = resolved
        .store
        .mirror_states()
        .unwrap()
        .into_iter()
        .filter(|row| !row.path.ends_with("questions.md"))
        .collect();

    add(&mut resolved, MIX).unwrap();
    answer_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), "Do A.").unwrap();

    let questions_md = std::fs::read_to_string(dir.join("questions.md")).unwrap();
    assert!(
        questions_md.starts_with(&r(
            "<!-- generated by ticket; edits are not imported -->\n\n# Questions · TCK-0001\n"
        )),
        "header marker + id heading: {questions_md}"
    );
    // open section first, then answered; the spec's order.
    let open_at = questions_md
        .find(&r("## q-000002 · open"))
        .expect("open section");
    let answered_at = questions_md
        .find(&r("## q-000001 · answered"))
        .expect("answered");
    assert!(open_at < answered_at);
    assert!(questions_md.contains("- [ ] A\n- [ ] B"));
    assert!(questions_md.contains("> **Answer** ("));

    // The resolved collapse: id list at the bottom, no section body.
    add(&mut resolved, "{\"question\":\"resolved one\"}\n").unwrap();
    answer_with(&mut resolved, &r("TCK-0001"), &r("q-000003"), "done").unwrap();
    resolve_with(&mut resolved, &r("TCK-0001"), &r("q-000003")).unwrap();
    let questions_md = std::fs::read_to_string(dir.join("questions.md")).unwrap();
    assert!(questions_md.ends_with(&r("## Resolved\n\n- q-000003\n")));
    assert!(!questions_md.contains(&r("## q-000003 ·")));

    // ticket.md/spec.md still equal a fresh render of the (hash-frozen) DB
    // row, byte for byte, and their mirror_state rows never moved.
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        ticket_md_before,
        "question ops never touch ticket.md"
    );
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        ticket::mirror::render_ticket_md(&ticket, &links.blocks, &links.related).as_bytes(),
        "ticket.md still equals a fresh render"
    );
    assert_eq!(
        std::fs::read(dir.join("spec.md")).unwrap(),
        spec_md_before,
        "question ops never touch spec.md"
    );
    let rows_after: Vec<_> = resolved
        .store
        .mirror_states()
        .unwrap()
        .into_iter()
        // TCK-0131: question ops also append to discussion.jsonl.
        .filter(|row| {
            !row.path.ends_with("questions.md") && !row.path.ends_with("discussion.jsonl")
        })
        .collect();
    assert_eq!(
        rows_before, rows_after,
        "mirror_state rows for ticket.md/spec.md frozen"
    );

    // The questions.md row exists, hashes the current bytes, and carries the
    // ticket's (unchanged) revision.
    let bytes = std::fs::read(dir.join("questions.md")).unwrap();
    let row = resolved
        .store
        .mirror_states()
        .unwrap()
        .into_iter()
        .find(|row| row.path.ends_with("questions.md"))
        .expect("questions.md row");
    assert_eq!(row.hash, ticket::hashes::file_hash(&bytes));
    assert_eq!(row.ticket_revision, ticket.revision);
}

#[test]
fn placeholder_to_real_first_regen_is_an_ordinary_write_not_drift() {
    let (_sb, mut resolved) = with_ticket("Questions");
    // The placeholder was written by `task new` and hash-recorded; the first
    // question mutation replaces it without any drift warning.
    let out = add(&mut resolved, "{\"question\":\"first?\"}\n").unwrap();
    assert!(out.warnings.is_empty(), "no drift: {:?}", out.warnings);
    assert!(!out.needs_attention_code());
    let dir = mirror_dir(&resolved, &r("TCK-0001"));
    let text = std::fs::read_to_string(dir.join("questions.md")).unwrap();
    assert!(text.contains(&r("# Questions · TCK-0001")));
    assert!(!text.contains("_None._"));
}

#[test]
fn hand_edited_questions_md_warns_skips_and_exits_2_but_db_commits() {
    let (_sb, mut resolved) = with_ticket("Questions");
    add(&mut resolved, MIX).unwrap();
    let dir = mirror_dir(&resolved, &r("TCK-0001"));
    let hand_edited = "<!-- hand-edited -->\n\n# My questions\n";
    std::fs::write(dir.join("questions.md"), hand_edited).unwrap();

    let out = answer_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), "Do A.").unwrap();
    assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
    let rel = format!(
        "{}/questions.md",
        dir.strip_prefix(&resolved.root).unwrap().to_string_lossy()
    );
    assert_eq!(
        out.warnings[0],
        format!(
            "mirror conflict: {rel} · questions.md is a generated read-only view — edits are \
             never imported (Q-034) · file preserved, not imported — resolve with ticket sync \
             --keep-file or --keep-db"
        )
    );
    assert!(out.needs_attention_code(), "exit 2");
    // The DB change committed; the hand edit survived untouched.
    let view = list_with(&mut resolved, &r("TCK-0001"), Some("answered"))
        .unwrap()
        .data["rows"][0]
        .clone();
    assert_eq!(view["answer"]["text"], "Do A.");
    assert_eq!(
        std::fs::read_to_string(dir.join("questions.md")).unwrap(),
        hand_edited
    );
    // And the drift persists across later question ops (exit 2 again) while
    // the DB keeps moving.
    let err = approve_with(&mut resolved, &r("TCK-0001"), &r("q-000002"), 1).unwrap_err();
    // q-000002 has no suggestions — Invalid before the mirror seam.
    assert_eq!(err.kind, ErrorKind::Invalid);
    add(&mut resolved, "{\"question\":\"another\"}\n").unwrap();
    let out = list_with(&mut resolved, &r("TCK-0001"), None).unwrap();
    assert_eq!(out.data["total"], 2);
}

// --- show integration ---------------------------------------------------------

#[test]
fn show_open_question_count_reflects_live_rows() {
    let (_sb, mut resolved) = with_ticket("Questions");
    let show = show_with(&mut resolved, &r("TCK-0001")).unwrap();
    assert!(show.markdown.contains("open questions: 0 ·"));

    add(&mut resolved, MIX).unwrap();
    let show = show_with(&mut resolved, &r("TCK-0001")).unwrap();
    assert!(show.markdown.contains(&r(
        "open questions: 2 (q-000001, q-000002) · open comments: 0"
    )));
    assert_eq!(show.data["open_questions"], 2);
    assert_eq!(
        show.data["open_question_ids"],
        serde_json::json!([r("q-000001"), r("q-000002")])
    );

    answer_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), "Do A.").unwrap();
    let show = show_with(&mut resolved, &r("TCK-0001")).unwrap();
    assert!(show
        .markdown
        .contains(&r("open questions: 1 (q-000002) · open comments: 0")));
}

// --- reopen (TCK-0106) -------------------------------------------------------------

#[test]
fn reopen_revises_a_resolved_decision_and_regenerates_questions_md() {
    let (_sb, mut resolved) = with_ticket("Questions");
    let dir = mirror_dir(&resolved, &r("TCK-0001"));
    add(&mut resolved, MIX).unwrap();
    approve_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), 1).unwrap();
    answer_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), "Build it.").unwrap();
    resolve_question(&mut resolved, &r("q-000001"));
    let md = std::fs::read_to_string(dir.join("questions.md")).unwrap();
    assert!(md.contains(&r("## Resolved\n\n- q-000001")), "{md}");

    let out = reopen_with(&mut resolved, &r("TCK-0001"), &r("q-000001")).unwrap();
    assert!(
        out.markdown
            .starts_with(&r("## q-000001 · answered · revised ")),
        "{}",
        out.markdown
    );
    assert!(
        out.markdown.contains("- [ ] A\n- [ ] B"),
        "approvals cleared"
    );
    assert!(out.markdown.contains("> **Answer** ("));
    assert_eq!(out.data["status"], "answered");
    assert!(out.data["revised"].is_string());
    assert_eq!(out.data["answer"]["text"], "Build it.");
    let md = std::fs::read_to_string(dir.join("questions.md")).unwrap();
    assert!(md.contains(&r("## q-000001 · answered · revised ")), "{md}");

    answer_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), "Skip it.").unwrap();
    let done = resolve_question(&mut resolved, &r("q-000001"));
    assert_eq!(done.data["answer"]["text"], "Skip it.");
    assert_eq!(done.data["revised"], out.data["revised"]);

    // A never-reopened question carries `revised: null` (additive JSON).
    let open = list_with(&mut resolved, &r("TCK-0001"), None).unwrap();
    assert_eq!(open.data["rows"][0]["revised"], serde_json::Value::Null);

    let err = reopen_with(&mut resolved, &r("TCK-0001"), &r("q-000002")).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err
        .message
        .contains("only a resolved question can be reopened"));
}

// --- helper wrappers used above ------------------------------------------------

fn resolve_question(resolved: &mut ResolvedProject, qid: &str) -> Output {
    resolve_with(resolved, &r("TCK-0001"), qid).expect("resolve")
}

// --- project-wide list (TCK-0027 inbox core) --------------------------------------

#[test]
fn project_list_core_defaults_to_open_and_joins_ticket_id_and_title() {
    let (_sb, mut resolved) = with_ticket("Host one");
    create(&mut resolved, "Host two");
    add_to(
        &mut resolved,
        "TCK-0001",
        "{\"question\":\"You want A or B?\",\"suggestions\":[{\"text\":\"A\"},{\"text\":\"B\"}]}\n",
    );
    add_to(&mut resolved, "TCK-0002", "{\"question\":\"Settled?\"}\n");
    answer_with(&mut resolved, &r("TCK-0002"), &r("q-000002"), "later").unwrap();

    // Default (EMPTY statuses) = the CLI default `open`: only q-000001,
    // its row carrying the join fields alongside the SPEC §4.3 view.
    let out = list_project_with(&mut resolved, &[]).unwrap();
    assert!(out.markdown.starts_with("## Open questions · TCK\n\n"));
    assert!(out
        .markdown
        .contains(&r("| q-000001 | You want A or B? | 2 (0 approved) |")));
    assert_eq!(out.data["total"], 1);
    let row = &out.data["rows"][0];
    assert_eq!(row["id"], r("q-000001"));
    assert_eq!(row["ticket"], r("TCK-0001").as_str());
    assert_eq!(row["ticket_title"], "Host one");
    assert_eq!(row["suggestions"][1]["text"], "B");

    // The inbox's one call: both statuses, oldest first, the heading
    // naming the pair.
    let both = list_project_with(&mut resolved, &["open", "answered"]).unwrap();
    assert!(both
        .markdown
        .starts_with("## Open+Answered questions · TCK\n\n"));
    let ids: Vec<&str> = both.data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![r("q-000001"), r("q-000002")]);
    assert_eq!(both.data["rows"][1]["ticket_title"], "Host two");
    assert_eq!(both.data["rows"][1]["answer"]["text"], "later");

    // An invalid status value: the SHARED `question list` error.
    let err = list_project_with(&mut resolved, &["open", "bogus"]).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message
            .contains("must be one of open|answered|resolved"),
        "{}",
        err.message
    );

    // No matches: the heading plus _None._ (the list shape).
    let none = list_project_with(&mut resolved, &["resolved"]).unwrap();
    assert_eq!(none.markdown, "## Resolved questions · TCK\n\n_None._");
    assert_eq!(none.data["total"], 0);

    // The soft-delete flag rides every row (Run 2 F3): a soft-deleted
    // ticket's questions stay listed, flagged for the inbox's chip.
    assert_eq!(both.data["rows"][0]["ticket_deleted"], false);
    assert_eq!(both.data["rows"][1]["ticket_deleted"], false);
    resolved.store.soft_delete_ticket(&r("TCK-0002")).unwrap();
    let after = list_project_with(&mut resolved, &["open", "answered"]).unwrap();
    let flagged: Vec<(String, bool)> = after.data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["id"].as_str().unwrap().to_string(),
                row["ticket_deleted"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        flagged,
        vec![(r("q-000001"), false), (r("q-000002"), true),],
        "the deleted ticket's row carries ticket_deleted=true"
    );
}

// --- TCK-97av: the rich question model -------------------------------------------

/// Every new JSONL key on one question (option 1 recommended, option 2 the
/// default), plus a plain question after it.
const RICH: &str = concat!(
    r#"{"question":"Which cache?","context":"\nWhy now: reads dominate.\n\n- p99 is 2 s\n","suggestions":[{"text":"LRU","detail":"Simple and bounded.\n\n| cost | low |","recommended":true},{"text":"No cache","detail":"Keep the zorblat path."},{"text":"Ask later"}],"default":2,"blocking":true,"multiple":true}"#,
    "\n",
    r#"{"question":"Plain one?","suggestions":[{"text":"yes"}]}"#,
    "\n"
);

/// The discussion log of the sandbox's one ticket.
fn log_lines(resolved: &ResolvedProject) -> Vec<String> {
    let path = mirror_dir(resolved, &r("TCK-0001")).join("discussion.jsonl");
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn a_rich_question_round_trips_through_every_view() {
    let (_sb, mut resolved) = with_ticket("Questions");
    let out = add(&mut resolved, RICH).unwrap();
    let row = out.data["rows"][0].clone();
    assert_eq!(row["context"], "Why now: reads dominate.\n\n- p99 is 2 s");
    assert_eq!(row["default"], 2);
    assert_eq!(row["blocking"], true);
    assert_eq!(row["multiple"], true);
    let options: Vec<(Value, Value, Value)> = row["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["text"].clone(),
                s["detail"].clone(),
                s["recommended"].clone(),
            )
        })
        .collect();
    assert_eq!(
        options,
        vec![
            (
                json!("LRU"),
                json!("Simple and bounded.\n\n| cost | low |"),
                json!(true)
            ),
            (
                json!("No cache"),
                json!("Keep the zorblat path."),
                json!(false)
            ),
            (json!("Ask later"), Value::Null, json!(false)),
        ]
    );
    // A plain question carries every new key too, null/false.
    let plain = &out.data["rows"][1];
    assert_eq!(plain["context"], Value::Null);
    assert_eq!(plain["default"], Value::Null);
    assert_eq!(plain["blocking"], false);
    assert_eq!(plain["multiple"], false);
    assert_eq!(plain["suggestions"][0]["detail"], Value::Null);
    assert_eq!(plain["suggestions"][0]["recommended"], false);

    // `question list --json` and the project inbox give the same view.
    let listed = list_with(&mut resolved, &r("TCK-0001"), None).unwrap();
    assert_eq!(listed.data["rows"][0], row);
    let inbox = list_project_with(&mut resolved, &[]).unwrap();
    let mut joined = inbox.data["rows"][0].clone();
    for key in [
        "ticket",
        "ticket_title",
        "ticket_deleted",
        "ticket_status",
        "ticket_theme",
        "ticket_excerpt",
    ] {
        joined.as_object_mut().unwrap().remove(key);
    }
    assert_eq!(joined, row);

    // Both events are v2; the rich one in canonical key order.
    let lines = log_lines(&resolved);
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().all(|line| line.starts_with("{\"v\":2,")));
    let tail = lines[0].split_once("\"by\":null").unwrap().1;
    assert_eq!(
        tail,
        ",\"text\":\"Which cache?\",\"context\":\"Why now: reads dominate.\\n\\n- p99 is 2 s\",\
         \"suggestions\":[{\"text\":\"LRU\",\"detail\":\"Simple and bounded.\\n\\n| cost | low |\"},\
         {\"text\":\"No cache\",\"detail\":\"Keep the zorblat path.\"},\"Ask later\"],\
         \"recommended\":1,\"default\":2,\"blocking\":true,\"multiple\":true}"
    );
    // The plain payload is exactly the pre-TCK-97av shape.
    assert!(lines[1].ends_with(",\"by\":null,\"text\":\"Plain one?\",\"suggestions\":[\"yes\"]}"));

    // TCK-6cbv: approve adds on a multiple question (no `replace`).
    approve_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), 1).unwrap();
    let out = approve_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), 3).unwrap();
    let approved: Vec<Value> = out.data["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["approved"].clone())
        .collect();
    assert_eq!(approved, vec![json!(true), json!(false), json!(true)]);
}

#[test]
fn rich_renders_mark_blocking_recommended_and_default() {
    let (_sb, mut resolved) = with_ticket("Questions");
    add(&mut resolved, RICH).unwrap();
    let list = list_with(&mut resolved, &r("TCK-0001"), None).unwrap();
    assert!(list.markdown.contains(&r(
        "| q-000001 | **blocking** · Which cache? | 3 (0 approved) · multiple · default 2 |"
    )));
    assert!(list
        .markdown
        .contains(&r("| q-000002 | Plain one? | 1 (0 approved) |")));
    let show = show_with(&mut resolved, &r("TCK-0001")).unwrap();
    assert!(show.markdown.contains(&r(
        "open questions: 2 (q-000001 blocking, q-000002) · open comments: 0"
    )));
    let questions_md =
        std::fs::read_to_string(mirror_dir(&resolved, &r("TCK-0001")).join("questions.md"))
            .unwrap();
    assert!(
        questions_md.contains(&r("## q-000001 · open · blocking · multiple choice\n\n\
         Which cache?\n\n\
         Why now: reads dominate.\n\n\
         - p99 is 2 s\n\n\
         - [ ] LRU *(recommended)*\n\n\
         \x20 Simple and bounded.\n\n\
         \x20 | cost | low |\n\n\
         - [ ] No cache *(default if unanswered)*\n\n\
         \x20 Keep the zorblat path.\n\n\
         - [ ] Ask later\n")),
        "{questions_md}"
    );
    // The plain question keeps the pre-TCK-97av bytes.
    assert!(questions_md.contains(&r("## q-000002 · open\n\nPlain one?\n\n- [ ] yes\n")));
}

#[test]
fn context_and_option_words_are_searchable_in_the_question_scope() {
    let (_sb, mut resolved) = with_ticket("Questions");
    add(&mut resolved, RICH).unwrap();
    for word in ["dominate", "zorblat", "bounded", "LRU"] {
        let out =
            ticket::search::search_with(&resolved, word, ticket::search::SearchScope::Questions)
                .unwrap();
        let ids: Vec<&str> = out
            .data
            .as_array()
            .unwrap()
            .iter()
            .map(|hit| hit["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec![r("TCK-0001")], "{word}");
    }
}

#[test]
fn a_failing_rich_batch_writes_nothing() {
    let (sb, mut resolved) = with_ticket("Questions");
    let dir = mirror_dir(&resolved, &r("TCK-0001"));
    let before = common::api::dump_db_raw(sb.root());
    for stdin in [
        r#"{"question":"q","suggestions":[{"text":"a","recommended":true},{"text":"b","recommended":true}]}"#,
        r#"{"question":"q","suggestions":[{"text":"a"},{"text":"b"}],"default":3}"#,
        r#"{"question":"q","default":1}"#,
        r#"{"question":"q","suggestions":[{"text":"a"}],"multiple":true}"#,
        r#"{"question":"q","suggestions":[{"text":"a","pros":"x"}]}"#,
    ] {
        let err = add(
            &mut resolved,
            &format!("{{\"question\":\"ok\"}}\n{stdin}\n"),
        )
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert!(err.message.starts_with("line 2: "), "{}", err.message);
    }
    assert_eq!(common::api::dump_db_raw(sb.root()), before);
    assert!(!dir.join("discussion.jsonl").exists());
}

// --- edit (TCK-sydn) ----------------------------------------------------------------

fn edit(resolved: &mut ResolvedProject, qid: &str, stdin: &str) -> Result<Output, TicketError> {
    edit_with(
        resolved,
        &r("TCK-0001"),
        &r(qid),
        stdin,
        ticket::questions::LocalFiles::Disabled,
    )
}

/// The `note:` advisories (the input-quality `warning:` lines aside).
fn notes(out: &Output) -> Vec<String> {
    out.advisories
        .iter()
        .filter(|line| line.starts_with("note:"))
        .cloned()
        .collect()
}

/// The rows of the `suggestions` table for one question (idx, text).
fn suggestion_rows(sb: &Sandbox, qid: &str) -> Vec<(i64, String)> {
    let conn = rusqlite::Connection::open(sb.root().join(".ticket/ticket.db")).unwrap();
    let mut stmt = conn
        .prepare("SELECT idx, text FROM suggestions WHERE question = ?1 ORDER BY idx")
        .unwrap();
    stmt.query_map([r(qid)], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

const EDITED: &str = "# You want A or B, given the latency budget?

Reads dominate; the p99 budget is 2 s.

## A (recommended)

Cache in front.

## B

Keep the direct path.
";

#[test]
fn edit_replaces_the_body_in_every_view() {
    let (_sb, mut resolved) = with_ticket("Questions");
    let dir = mirror_dir(&resolved, &r("TCK-0001"));
    add(&mut resolved, MIX).unwrap();
    let out = edit(&mut resolved, "q-000001", EDITED).unwrap();
    assert!(
        out.markdown.starts_with(&r("## q-000001 · open · edited ")),
        "{}",
        out.markdown
    );
    assert!(out
        .markdown
        .contains("Reads dominate; the p99 budget is 2 s.\n\n- [ ] A *(recommended)*"));
    assert!(out.advisories.is_empty(), "{:?}", out.advisories);
    let row = &out.data;
    assert_eq!(
        row["question"],
        "You want A or B, given the latency budget?"
    );
    assert_eq!(row["context"], "Reads dominate; the p99 budget is 2 s.");
    assert_eq!(row["suggestions"][0]["detail"], "Cache in front.");
    assert_eq!(row["suggestions"][0]["recommended"], true);
    assert!(row["edited"].is_string());
    assert!(row.get("edited_by").is_none(), "no actor in-process");
    // `question list --json` and the inbox carry the same view.
    let listed = list_with(&mut resolved, &r("TCK-0001"), None).unwrap();
    assert_eq!(&listed.data["rows"][0], row);
    assert_eq!(listed.data["rows"][1]["edited"], Value::Null);
    let md = std::fs::read_to_string(dir.join("questions.md")).unwrap();
    assert!(md.contains(&r("## q-000001 · open · edited ")), "{md}");
    assert!(
        md.contains("You want A or B, given the latency budget?"),
        "{md}"
    );
    assert!(
        md.contains(&r("## q-000002 · open\n")),
        "the other keeps its bytes"
    );
    // One v2 `question.edit` line, the add's body keys.
    let lines = log_lines(&resolved);
    assert_eq!(lines.len(), 3);
    assert!(lines[2].starts_with("{\"v\":2,"), "{}", lines[2]);
    assert!(
        lines[2].contains("\"op\":\"question.edit\""),
        "{}",
        lines[2]
    );
    assert!(lines[2].contains(&r("\"id\":\"q-000001\"")));
    assert!(!lines[2].contains("\"was\""));
}

#[test]
fn edit_keeps_or_clears_approvals_and_says_so() {
    let (_sb, mut resolved) = with_ticket("Questions");
    add(&mut resolved, MIX).unwrap();
    approve_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), 2).unwrap();
    // The question line and context only: the approval stands.
    let out = edit(
        &mut resolved,
        "q-000001",
        "{\"question\":\"A or B?\",\"context\":\"Why.\",\"suggestions\":[{\"text\":\"A\"},{\"text\":\"B\"}]}",
    )
    .unwrap();
    assert_eq!(out.data["status"], "answered");
    assert_eq!(out.data["suggestions"][1]["approved"], true);
    assert!(notes(&out).is_empty(), "{:?}", out.advisories);
    // Changed options clear it — no free answer: open again.
    let out = edit(
        &mut resolved,
        "q-000001",
        "{\"question\":\"A or B?\",\"context\":\"Why.\",\"suggestions\":[{\"text\":\"A\"},{\"text\":\"B, cached\"}]}",
    )
    .unwrap();
    assert_eq!(out.data["status"], "open");
    assert_eq!(out.data["suggestions"][1]["approved"], false);
    assert_eq!(
        notes(&out),
        [r(
            "note: q-000001 approvals cleared — the options changed; the question is open again"
        )]
    );
    // With a free answer: answered, the text kept.
    approve_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), 1).unwrap();
    answer_with(
        &mut resolved,
        &r("TCK-0001"),
        &r("q-000001"),
        "A, but small.",
    )
    .unwrap();
    let out = edit(
        &mut resolved,
        "q-000001",
        "{\"question\":\"A or B?\",\"context\":\"Why.\",\"suggestions\":[{\"text\":\"A\"},{\"text\":\"B, cached\"}],\"multiple\":true}",
    )
    .unwrap();
    assert_eq!(out.data["status"], "answered");
    assert_eq!(out.data["answer"]["text"], "A, but small.");
    assert_eq!(
        out.data["suggestions"][0]["approved"], false,
        "a multiple flip clears"
    );
    assert_eq!(
        notes(&out),
        [r(
            "note: q-000001 approvals cleared — the options changed; the free answer is kept"
        )]
    );
}

#[test]
fn edit_refusals_write_nothing() {
    let (sb, mut resolved) = with_ticket("Questions");
    let dir = mirror_dir(&resolved, &r("TCK-0001"));
    add(&mut resolved, MIX).unwrap();
    approve_with(&mut resolved, &r("TCK-0001"), &r("q-000001"), 1).unwrap();
    resolve_question(&mut resolved, &r("q-000001"));
    let before = common::api::dump_db_raw(sb.root());
    let log = std::fs::read_to_string(dir.join("discussion.jsonl")).unwrap();
    let cases: [(&str, &str, &str); 6] = [
        (
            "q-000001",
            EDITED,
            "question q-000001 is resolved — reopen it first",
        ),
        (
            "q-000002",
            "{\"question\":\"What is the target release?\"}",
            "question q-000002 unchanged",
        ),
        (
            "q-000002",
            "",
            "question edit takes exactly one question (got 0)",
        ),
        (
            "q-000002",
            "# A\n# B\n",
            "question edit takes exactly one question (got 2)",
        ),
        (
            "q-000002",
            "{\"question\":\" \"}",
            "line 1: question must be non-empty",
        ),
        (
            "q-000002",
            "{\"question\":\"x\",\"pros\":1}",
            "line 1: unknown field",
        ),
    ];
    for (qid, stdin, message) in cases {
        let err = edit(&mut resolved, qid, stdin).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{}", err.message);
        assert!(
            err.message.starts_with(&r(message)),
            "{} vs {message}",
            err.message
        );
    }
    assert_eq!(common::api::dump_db_raw(sb.root()), before);
    assert_eq!(
        std::fs::read_to_string(dir.join("discussion.jsonl")).unwrap(),
        log
    );
}

#[test]
fn edit_to_fewer_options_drops_their_rows_and_search_words() {
    let (sb, mut resolved) = with_ticket("Questions");
    add(
        &mut resolved,
        "# Which store?\nwhy\n## quokka\nq\n## wombat\nw\n## numbat\nn\n",
    )
    .unwrap();
    assert_eq!(suggestion_rows(&sb, "q-000001").len(), 3);
    edit(
        &mut resolved,
        "q-000001",
        "# Which store?\nwhy, platypus\n## quokka\nq\n## wombat\nw\n",
    )
    .unwrap();
    assert_eq!(
        suggestion_rows(&sb, "q-000001"),
        [(0, "quokka".to_string()), (1, "wombat".to_string())]
    );
    let hits = |word: &str| -> usize {
        ticket::search::search_with(&resolved, word, ticket::search::SearchScope::Questions)
            .unwrap()
            .data
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(hits("platypus"), 1, "the new context word");
    assert_eq!(hits("numbat"), 0, "the dropped option");
    assert_eq!(hits("quokka"), 1);
    sb.assert_fts_consistent();
}

// --- clarify and decision changes (TCK-6cbv) ----------------------------------------

/// A single-choice and a multiple-choice question, three options each.
const CHOICES: &str = "{\"question\":\"Which store?\",\"suggestions\":[{\"text\":\"A\"},{\"text\":\"B\"},{\"text\":\"C\"}]}\n\
     {\"question\":\"Which regions?\",\"suggestions\":[{\"text\":\"eu\"},{\"text\":\"us\"},{\"text\":\"ap\"}],\"multiple\":true}\n";

fn approved(out: &Output) -> Vec<bool> {
    out.data["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["approved"].as_bool().unwrap())
        .collect()
}

#[test]
fn single_choice_approve_switches_and_writes_replace() {
    let (_sb, mut resolved) = with_ticket("Questions");
    add(&mut resolved, CHOICES).unwrap();
    let t = r("TCK-0001");
    let q1 = r("q-000001");
    approve_with(&mut resolved, &t, &q1, 1).unwrap();
    let out = approve_with(&mut resolved, &t, &q1, 2).unwrap();
    assert_eq!(approved(&out), [false, true, false]);
    assert_eq!(out.data["status"], "answered");
    let err = approve_with(&mut resolved, &t, &q1, 2).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("already approved"), "{}", err.message);
    let lines = log_lines(&resolved);
    let approves: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("question.approve"))
        .collect();
    assert_eq!(approves.len(), 2);
    assert!(approves
        .iter()
        .all(|line| line.contains(",\"replace\":true}")));
    // unapprove (no N) → open again.
    let out = unapprove_with(&mut resolved, &t, &q1, None).unwrap();
    assert_eq!(out.data["status"], "open");
    assert_eq!(approved(&out), [false, false, false]);
    assert!(
        out.markdown.starts_with(&r("## q-000001 · open\n")),
        "{}",
        out.markdown
    );
}

#[test]
fn multiple_choice_approve_adds_and_unapprove_removes_one_pick() {
    let (_sb, mut resolved) = with_ticket("Questions");
    add(&mut resolved, CHOICES).unwrap();
    let t = r("TCK-0001");
    let q2 = r("q-000002");
    approve_with(&mut resolved, &t, &q2, 1).unwrap();
    let out = approve_with(&mut resolved, &t, &q2, 3).unwrap();
    assert_eq!(approved(&out), [true, false, true]);
    let err = approve_with(&mut resolved, &t, &q2, 3).unwrap_err();
    assert!(
        err.message.contains("already approved") && err.message.contains("unapprove"),
        "{}",
        err.message
    );
    assert!(log_lines(&resolved)
        .iter()
        .filter(|line| line.contains("question.approve"))
        .all(|line| !line.contains("replace")));
    let out = unapprove_with(&mut resolved, &t, &q2, Some(1)).unwrap();
    assert_eq!(approved(&out), [false, false, true]);
    assert_eq!(out.data["status"], "answered");
    let out = unapprove_with(&mut resolved, &t, &q2, None).unwrap();
    assert_eq!(out.data["status"], "open");
    assert!(log_lines(&resolved)
        .iter()
        .any(|line| line.contains("\"op\":\"question.unapprove\"")
            && line.contains("\"suggestion\":1}")));
}

#[test]
fn answer_then_unanswer_is_open_and_a_later_resolve_holds() {
    let (_sb, mut resolved) = with_ticket("Questions");
    add(&mut resolved, CHOICES).unwrap();
    let t = r("TCK-0001");
    let q1 = r("q-000001");
    answer_with(&mut resolved, &t, &q1, "Neither.").unwrap();
    let out = unanswer_with(&mut resolved, &t, &q1).unwrap();
    assert_eq!(out.data["status"], "open");
    assert_eq!(out.data["answer"], Value::Null);
    // A change, then a resolve that saw it: resolved, not stale.
    approve_with(&mut resolved, &t, &q1, 1).unwrap();
    answer_with(&mut resolved, &t, &q1, "A, small.").unwrap();
    unanswer_with(&mut resolved, &t, &q1).unwrap();
    let out = resolve_with(&mut resolved, &t, &q1).unwrap();
    assert_eq!(out.data["status"], "resolved");
    assert!(out.notes.is_empty(), "{:?}", out.notes);
}

#[test]
fn clarify_shows_everywhere_and_an_edit_clears_it() {
    let (_sb, mut resolved) = with_ticket("Questions");
    let dir = mirror_dir(&resolved, &r("TCK-0001"));
    add(&mut resolved, MIX).unwrap();
    let t = r("TCK-0001");
    let q1 = r("q-000001");
    let out = clarify_with(&mut resolved, &t, &q1, Some("Why A at all?\n")).unwrap();
    assert!(
        out.markdown
            .starts_with(&r("## q-000001 · open · clarify\n")),
        "{}",
        out.markdown
    );
    assert!(out.markdown.contains("> **Clarify** ("), "{}", out.markdown);
    assert!(
        out.markdown.ends_with("): Why A at all?"),
        "{}",
        out.markdown
    );
    assert_eq!(out.data["status"], "open");
    assert_eq!(out.data["clarify"]["note"], "Why A at all?");
    assert_eq!(
        out.data["clarify"]["by"],
        Value::Null,
        "no actor in-process"
    );
    assert!(out.data["clarify"]["date"].is_string());
    // question list, inbox JSON, questions.md, show, brief, next.
    let listed = list_with(&mut resolved, &t, None).unwrap();
    assert!(
        listed
            .markdown
            .contains("| **clarify** · You want A or B? — clarify: Why A at all? |"),
        "{}",
        listed.markdown
    );
    assert_eq!(listed.data["rows"][0]["clarify"], out.data["clarify"]);
    assert_eq!(listed.data["rows"][1]["clarify"], Value::Null);
    let inbox = list_project_with(&mut resolved, &[]).unwrap();
    assert_eq!(inbox.data["rows"][0]["clarify"], out.data["clarify"]);
    let md = std::fs::read_to_string(dir.join("questions.md")).unwrap();
    assert!(md.contains(&r("## q-000001 · open · clarify")), "{md}");
    let show = show_with(&mut resolved, &t).unwrap();
    assert!(
        show.markdown
            .contains(&r("open questions: 2 (q-000001 clarify, q-000002)")),
        "{}",
        show.markdown
    );
    let brief = ticket::brief::brief_with(&mut resolved, &t).unwrap();
    assert!(
        brief
            .markdown
            .contains("- clarify requested: edit the question"),
        "{}",
        brief.markdown
    );
    let next = ticket::task::order::next_with(&mut resolved, TicketStatus::Todo, false).unwrap();
    assert_eq!(
        next.notes,
        [r(
            "clarify requested: TCK-0001 q-000001 — edit it (question edit)"
        )]
    );
    assert_eq!(next.data["clarify"], json!([{ "ticket": t, "qid": q1 }]));
    // The same note again: already flagged; another note replaces it.
    let err = clarify_with(&mut resolved, &t, &q1, Some("Why A at all?")).unwrap_err();
    assert!(err.message.contains("already flagged"), "{}", err.message);
    let out = clarify_with(&mut resolved, &t, &q1, Some("  ")).unwrap();
    assert_eq!(
        out.data["clarify"]["note"],
        Value::Null,
        "whitespace is no note"
    );
    // The agent edits: the flag clears, the log keeps the request.
    let out = edit_with(
        &mut resolved,
        &t,
        &q1,
        "{\"question\":\"You want A or B, given C?\",\"suggestions\":[{\"text\":\"A\"},{\"text\":\"B\"}]}",
        ticket::questions::LocalFiles::Disabled,
    )
    .unwrap();
    assert_eq!(out.data["clarify"], Value::Null);
    assert!(!out.markdown.contains("Clarify"), "{}", out.markdown);
    assert!(log_lines(&resolved)
        .iter()
        .any(|line| line.contains("\"op\":\"question.clarify\"")
            && line.contains("\"note\":\"Why A at all?\"")));
    let next = ticket::task::order::next_with(&mut resolved, TicketStatus::Todo, false).unwrap();
    assert!(next.notes.is_empty(), "{:?}", next.notes);
    assert!(next.data.get("clarify").is_none());
}

#[test]
fn decisions_and_unclarify_clear_the_flag() {
    let (_sb, mut resolved) = with_ticket("Questions");
    add(&mut resolved, CHOICES).unwrap();
    let t = r("TCK-0001");
    let q1 = r("q-000001");
    clarify_with(&mut resolved, &t, &q1, None).unwrap();
    let out = approve_with(&mut resolved, &t, &q1, 1).unwrap();
    assert_eq!(out.data["clarify"], Value::Null);
    unapprove_with(&mut resolved, &t, &q1, None).unwrap();
    clarify_with(&mut resolved, &t, &q1, None).unwrap();
    let out = answer_with(&mut resolved, &t, &q1, "C").unwrap();
    assert_eq!(out.data["clarify"], Value::Null);
    unanswer_with(&mut resolved, &t, &q1).unwrap();
    let out = clarify_with(&mut resolved, &t, &q1, None).unwrap();
    let quote = out.markdown.rsplit("\n\n").next().unwrap();
    assert!(
        quote.starts_with("> **Clarify** (") && quote.ends_with(')'),
        "the stamp without a note: {}",
        out.markdown
    );
    let out = unclarify_with(&mut resolved, &t, &q1).unwrap();
    assert_eq!(out.data["clarify"], Value::Null);
    assert_eq!(out.data["status"], "open");
}

#[test]
fn next_caps_the_clarify_lines_at_five() {
    let (_sb, mut resolved) = with_ticket("Questions");
    let batch: String = (1..=7)
        .map(|n| format!("{{\"question\":\"Q{n}?\"}}\n"))
        .collect();
    add(&mut resolved, &batch).unwrap();
    for n in 1..=7 {
        clarify_with(
            &mut resolved,
            &r("TCK-0001"),
            &r(&format!("q-00000{n}")),
            None,
        )
        .unwrap();
    }
    let next = ticket::task::order::next_with(&mut resolved, TicketStatus::Todo, false).unwrap();
    assert_eq!(next.notes.len(), 6, "{:?}", next.notes);
    assert_eq!(
        next.notes[5],
        "… and 2 more (see the Questions inbox in `ticket serve`)"
    );
    assert_eq!(next.data["clarify"].as_array().unwrap().len(), 7);
}

#[test]
fn decision_change_and_clarify_refusals_write_nothing() {
    let (sb, mut resolved) = with_ticket("Questions");
    let dir = mirror_dir(&resolved, &r("TCK-0001"));
    add(&mut resolved, CHOICES).unwrap();
    add(
        &mut resolved,
        "{\"question\":\"Done?\",\"suggestions\":[{\"text\":\"y\"}]}\n",
    )
    .unwrap();
    let t = r("TCK-0001");
    let (q1, q2, q3) = (r("q-000001"), r("q-000002"), r("q-000003"));
    approve_with(&mut resolved, &t, &q2, 1).unwrap();
    approve_with(&mut resolved, &t, &q3, 1).unwrap();
    resolve_question(&mut resolved, &q3);
    let before = common::api::dump_db_raw(sb.root());
    let log = std::fs::read_to_string(dir.join("discussion.jsonl")).unwrap();
    let refusals: Vec<(TicketError, &str)> = vec![
        (
            unapprove_with(&mut resolved, &t, &q1, None).unwrap_err(),
            "has nothing to unapprove",
        ),
        (
            unapprove_with(&mut resolved, &t, &q2, Some(2)).unwrap_err(),
            "option 2 of question",
        ),
        (
            unapprove_with(&mut resolved, &t, &q2, Some(4)).unwrap_err(),
            "out of range",
        ),
        (
            unapprove_with(&mut resolved, &t, &q3, None).unwrap_err(),
            "is resolved — reopen it first",
        ),
        (
            unanswer_with(&mut resolved, &t, &q1).unwrap_err(),
            "has no answer to clear",
        ),
        (
            unanswer_with(&mut resolved, &t, &q3).unwrap_err(),
            "is resolved — reopen it first",
        ),
        (
            clarify_with(&mut resolved, &t, &q2, None).unwrap_err(),
            "is answered — clarify asks before a decision; unapprove/unanswer first",
        ),
        (
            clarify_with(&mut resolved, &t, &q3, None).unwrap_err(),
            "is resolved — clarify asks before a decision",
        ),
        (
            unclarify_with(&mut resolved, &t, &q1).unwrap_err(),
            "has no clarify request",
        ),
    ];
    for (err, needle) in refusals {
        assert_eq!(err.kind, ErrorKind::Invalid, "{}", err.message);
        assert!(err.message.contains(needle), "{} vs {needle}", err.message);
    }
    assert_eq!(common::api::dump_db_raw(sb.root()), before);
    assert_eq!(
        std::fs::read_to_string(dir.join("discussion.jsonl")).unwrap(),
        log
    );
}

#[test]
fn a_clarify_note_is_not_indexed() {
    let (sb, mut resolved) = with_ticket("Questions");
    add(&mut resolved, MIX).unwrap();
    clarify_with(
        &mut resolved,
        &r("TCK-0001"),
        &r("q-000001"),
        Some("what about zebrafish?"),
    )
    .unwrap();
    let hits = ticket::search::search_with(
        &resolved,
        "zebrafish",
        ticket::search::SearchScope::Questions,
    )
    .unwrap();
    assert_eq!(
        hits.data.as_array().unwrap().len(),
        0,
        "a request, not content"
    );
    sb.assert_fts_consistent();
}
