//! The TCK-0009 golden regime: every contractual render is generated from
//! the deterministic fixture project (`tests/common/`) and byte-compared
//! against `tests/golden/`. Re-pin deliberately:
//!
//! ```text
//! BLESS=1 cargo test
//! ```
//!
//! (plain `cargo test`: the `engine` suites `commands::content` and
//! `mirror::core` pin goldens too), then commit the golden files
//! **together with the `MD_FMT_VERSION` bump** — `scripts/check-goldens.sh` (CI + `just check-goldens`) fails a diff
//! that touches goldens without the version change.
//!
//! Two goldens stay deliberately synthetic (still byte-stable): the
//! `changed:` lines and the content-summary line embed the write-time
//! timestamps the store computes from the clock, which a fixture cannot
//! fix without inventing a clock-injection seam; fixed-string pairs pin
//! MORE than a fixture pair could (the closed/deleted entries), and the
//! content summary reproduces the TCK-0006 spec's own example bytes. The
//! content-summary golden lives in `content_commands.rs` beside its spec.

use crate::common;

use common::{check_or_bless, Fixture};
use serde_json::json;
use ticket::model::Ticket;
use ticket::render;
use ticket::status_notes::StatusNote;
use ticket::task::{list_with, show_with, ListQuery};

/// The CLI's list query: board order is `ticket list`'s default (TCK-0122).
fn query() -> ListQuery {
    ListQuery {
        board_order: true,
        ..ListQuery::default()
    }
}

// --- show -----------------------------------------------------------------------

#[test]
fn show_with_empty_relations_is_pinned() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let out = show_with(&mut resolved, &fx.ids.real("TCK-0005")).expect("show");
    // Contract spot-checks the golden also pins: no relation lines at all
    // (omitted entirely — not `related: -`), no question ids at count 0.
    assert!(!out.markdown.contains("related:"));
    assert!(!out.markdown.contains("blocks:"));
    assert!(out
        .markdown
        .contains("open questions: 0 · open comments: 0"));
    check_or_bless("show-empty.md", &out.markdown);
}

#[test]
fn show_with_full_relations_is_pinned() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let out = show_with(&mut resolved, &fx.ids.real("TCK-0006")).expect("show");
    // TCK-0131: the fixture's legacy ids are aliases of content-derived ids.
    let t6 = fx.ids.real("TCK-0006");
    let q = |legacy: &str| resolved.store.resolve_question_id(&t6, legacy).unwrap();
    assert!(out.markdown.contains(&format!(
        "open questions: 2 ({}, {}) · open comments: 1",
        q("q-000001"),
        q("q-000002")
    )));
    // TCK-0013: the ticket's comments now render (additive sections — every
    // pre-TCK-0013 line above is byte-identical; the file only grew).
    assert!(out.markdown.contains("## Comments on description"));
    check_or_bless("show-full.md", &out.markdown);
}

/// The TCK-0013 comment-mix golden (open non-drifted + drifted + closed
/// collapse, both targets, a removed comment hidden everywhere, and the
/// counts line naming three open comments).
#[test]
fn show_with_comment_mix_is_pinned() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let out = show_with(&mut resolved, &fx.ids.real("TCK-0002")).expect("show");
    let t2 = fx.ids.real("TCK-0002");
    let c = |legacy: &str| resolved.store.resolve_comment_id(&t2, legacy).unwrap();
    assert!(out.markdown.contains("open comments: 3 ·"));
    assert!(out.markdown.contains("## Comments on description"));
    assert!(out.markdown.contains("## Comments on spec"));
    // Drifted open comment: no quote, no range — `(drifted · @a1b2)`.
    assert!(out.markdown.contains("(drifted · @a1b2)"));
    // Closed collapse, one line per target.
    assert!(out.markdown.contains(&format!(
        "closed comments on description: 1 ({})",
        c("c-000005")
    )));
    assert!(out
        .markdown
        .contains(&format!("closed comments on spec: 1 ({})", c("c-000007"))));
    // The removed comment is nowhere in the render.
    assert!(!out.markdown.contains(&c("c-000008")));
    assert!(!out.markdown.contains("hidden after removal"));
    check_or_bless("show-comments.md", &out.markdown);
}

/// A comment-free ticket renders NO comment sections at all (the additive
/// rule — the pre-TCK-0013 bytes for every comment-free ticket).
#[test]
fn show_without_comments_has_no_comment_sections() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let out = show_with(&mut resolved, &fx.ids.real("TCK-0005")).expect("show");
    assert!(!out.markdown.contains("## Comments on"));
    assert!(!out.markdown.contains("closed comments on"));
}

#[test]
fn show_with_assets_is_pinned_additively() {
    // TCK-0086: the `## Assets` section rides the frozen order (after
    // `## Spec summary`, before the comment sections). Deterministic: the
    // section renders id/filename/mime/size/sha8 — no clock reads.
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    resolved.store.set_id_seed(common::FIXTURE_ID_SEED ^ 0x0e5a);
    let png: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R', 1, 2, 3, 4,
    ];
    ticket::assets::add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        std::io::Cursor::new(png),
        "overflow-shot.png",
        Some("Similar panel overflows the sidebar on Safari"),
    )
    .expect("add");
    // The add bumped modified_at from the wall clock; re-stamp it (the
    // populate() technique — modified_at is not hashed, so no recomputes).
    let conn = resolved.store.conn();
    conn.execute(
        &fx.ids
            .real("UPDATE tickets SET modified_at = '2026-08-20T09:25:00Z' WHERE id = 'TCK-0005'"),
        (),
    )
    .expect("fixture modified_at fix");
    let out = show_with(&mut resolved, &fx.ids.real("TCK-0005")).expect("show");
    check_or_bless("show-assets.md", &out.markdown);
}

/// TCK-4wqq: the `asset list` table with its `Kind` column, one row per
/// kind family (a raster image, an HTML page, a text file and an opaque
/// binary). Deterministic: no clock-read column.
#[test]
fn asset_list_table_is_pinned() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    resolved.store.set_id_seed(common::FIXTURE_ID_SEED ^ 0x0e5a);
    let png: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R', 1, 2, 3, 4,
    ];
    let id = fx.ids.real("TCK-0005");
    let adds: &[(&[u8], &str, Option<&str>)] = &[
        (png, "my shot (2).png", Some("Safari overflow")),
        (b"<!doctype html><p>mock", "mockup.html", None),
        (b"line one\nline two\n", "notes.txt", Some("Build log")),
        (&[0x00, 0xFF, 0x7F, 0x00], "dump.bin", None),
    ];
    for (bytes, name, caption) in adds {
        ticket::assets::add_with(
            &mut resolved,
            &id,
            std::io::Cursor::new(*bytes),
            name,
            *caption,
        )
        .expect("add");
    }
    let out = ticket::assets::list_with(&resolved, &id).expect("list");
    check_or_bless("asset-list.md", &out.markdown);
}

/// TCK-e97g: `template list`, one template with a problem included, `show`,
/// and `install` with a file kept.
#[test]
fn the_template_commands_are_pinned() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let dir = resolved.task_dir.join("_templates");
    let list = || {
        ticket::templates::list_with(&resolved)
            .expect("list")
            .markdown
    };
    std::fs::write(
        dir.join("chore.md"),
        "---\ntitle: Chore | upkeep\nstatus: todo\ntheme: core\nrelease: 2\n---\n\n## What\n\n\
         <!-- One sentence. -->\n",
    )
    .expect("write");
    std::fs::write(dir.join("odd.md"), "---\nowner: me\n---\n").expect("write");
    std::fs::remove_file(dir.join("feature.spec.md")).expect("remove");
    check_or_bless("template-list.md", &list());
    let show = |name: &str| {
        ticket::templates::show_with(&resolved, name)
            .expect("show")
            .markdown
    };
    check_or_bless("template-show.md", &show("chore"));
    let install = ticket::templates::install_with(&resolved)
        .expect("install")
        .markdown;
    let root = resolved.task_dir.display().to_string();
    check_or_bless("template-install.md", &install.replace(&root, "docs/tasks"));
    std::fs::remove_dir_all(&dir).expect("remove");
    check_or_bless("template-none.md", &list());
}

/// The clock and the fixture cannot agree on a time, so `…Z` stamps are
/// masked: 20 characters each, whatever the day.
fn mask_stamps(markdown: &str) -> String {
    let is_stamp = |bytes: &[u8]| {
        bytes.len() >= 20
            && bytes
                .iter()
                .zip(b"0000-00-00T00:00:00Z")
                .all(|(byte, shape)| match shape {
                    b'0' => byte.is_ascii_digit(),
                    _ => byte == shape,
                })
    };
    let mut out = String::new();
    let mut rest = markdown;
    while let Some(first) = rest.chars().next() {
        if is_stamp(rest.as_bytes()) {
            out.push_str("2026-11-23T10:00:00Z");
            rest = &rest[20..];
        } else {
            out.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    out
}

/// TCK-33rh: `asset replace` (where the old bytes went; then the same bytes
/// again), `asset update` (a caption; a rename with the references left
/// behind) and `asset versions` (newest first).
#[test]
fn asset_edits_are_pinned() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    resolved.store.set_id_seed(common::FIXTURE_ID_SEED ^ 0x0e5a);
    resolved.actor = ticket::actor::ActorSource::Fixed(Some("Ana".into()));
    let id = fx.ids.real("TCK-0005");
    let added = ticket::assets::add_with(
        &mut resolved,
        &id,
        std::io::Cursor::new(b"line one\n"),
        "build log.txt",
        None,
    )
    .expect("add");
    let aid = added.data["asset"]["id"].as_str().expect("id").to_string();
    ticket::task::content_with(
        &mut resolved,
        &id,
        ticket::store::ContentTarget::Spec,
        ticket::task::ContentOp::Set,
        "See [the log](<assets/build log.txt>) and [again](assets/build%20log.txt).\n".as_bytes(),
        false,
    )
    .expect("spec");

    let mut replace = || {
        let input = std::io::Cursor::new(b"line one\nline two\n");
        let out = ticket::assets::replace_with(&mut resolved, &id, &aid, input, None);
        out.expect("replace").markdown
    };
    let replaced = format!("{}\n\n{}", replace(), replace());
    check_or_bless("asset-replace.md", &mask_stamps(&replaced));

    let mut update = |caption, name| {
        let out = ticket::assets::update_with(&mut resolved, &id, &aid, caption, name);
        out.expect("update").markdown
    };
    let captioned = update(Some(Some("The failing build")), None);
    let renamed = update(None, Some("build-2.txt"));
    check_or_bless("asset-update.md", &format!("{captioned}\n\n{renamed}"));

    let out = ticket::assets::versions_with(&resolved, &id, &aid).expect("versions");
    check_or_bless("asset-versions.md", &mask_stamps(&out.markdown));
}

/// TCK-vhsa: `question add` with local images — the inserted table, one
/// `image <source> → assets/<file> (<asset>[, already attached])` line per
/// image, then the summary line. `old.png` matches an attached asset by
/// sha256 (reused), `my shot.png` uploads (its link percent-encoded).
#[test]
fn question_add_images_is_pinned() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    resolved.store.set_id_seed(common::FIXTURE_ID_SEED ^ 0x0e5a);
    let id = fx.ids.real("TCK-0006");
    let png = |tag: u8| -> Vec<u8> {
        vec![
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, b'I', b'H', b'D', b'R',
            tag,
        ]
    };
    ticket::assets::add_with(
        &mut resolved,
        &id,
        std::io::Cursor::new(png(1)),
        "old.png",
        None,
    )
    .expect("asset add");
    let images = tempfile::tempdir().expect("images dir");
    std::fs::write(images.path().join("old.png"), png(1)).expect("old");
    std::fs::write(images.path().join("my shot.png"), png(2)).expect("shot");
    let out = ticket::questions::add_with(
        &mut resolved,
        &id,
        "# Which layout?\n\nToday: ![now](./old.png)\n\n## Sidebar (recommended)\n![s](<./my shot.png>)\n",
        ticket::questions::LocalFiles::Cwd(images.path().to_path_buf()),
    )
    .expect("question add");
    check_or_bless("question-add-images.md", &out.markdown);
}

/// `--json` carries the full comments array (SPEC §4.2 view: `from`/`to`,
/// read-time `drifted`; the removed comment absent).
#[test]
fn show_json_carries_the_full_comments_array() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let out = show_with(&mut resolved, &fx.ids.real("TCK-0002")).expect("show");
    let comments = out
        .data
        .get("comments")
        .and_then(|value| value.as_array())
        .expect("comments array");
    assert_eq!(comments.len(), 5, "removed c-000008 excluded");
    // Both STALE-pinned rows read as drifted (open c-000004 and closed
    // c-000007 — drift is read-time state, independent of status).
    let drifted_ids: Vec<&str> = comments
        .iter()
        .filter(|comment| comment.get("drifted") == Some(&serde_json::json!(true)))
        .map(|comment| comment.get("id").unwrap().as_str().unwrap())
        .collect();
    let mut expected: Vec<String> = ["c-000004", "c-000007"]
        .iter()
        .map(|legacy| {
            resolved
                .store
                .resolve_comment_id(&fx.ids.real("TCK-0002"), legacy)
                .unwrap()
        })
        .collect();
    let mut drifted_ids: Vec<String> = drifted_ids.into_iter().map(str::to_string).collect();
    expected.sort();
    drifted_ids.sort();
    assert_eq!(drifted_ids, expected);
    for comment in comments {
        assert!(comment.get("from").is_some() && comment.get("to").is_some());
        assert!(comment.get("from_lc").is_none(), "SPEC §4.2 view spellings");
    }
}

#[test]
fn show_of_a_deleted_ticket_carries_the_banner() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let out = show_with(&mut resolved, &fx.ids.real("TCK-0007")).expect("show");
    assert!(out
        .markdown
        .starts_with("**[DELETED]** 2026-08-23 — soft-deleted;"));
    check_or_bless("show-deleted.md", &out.markdown);
}

// --- list -----------------------------------------------------------------------

#[test]
fn list_default_scope_is_pinned() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let out = list_with(&resolved, &query()).expect("list");
    assert!(out
        .markdown
        .starts_with("| # | ID | Status | Title | Theme | Rel |\n|---|---|---|---|---|---|\n"));
    // 5 matches, under the default limit: no hint line.
    assert!(!out.markdown.contains("…("));
    check_or_bless("list-default.md", &out.markdown);
}

#[test]
fn list_truncation_hint_is_pinned() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let out = list_with(
        &resolved,
        &ListQuery {
            limit: Some(2),
            ..query()
        },
    )
    .expect("list");
    assert!(out
        .markdown
        .ends_with("…(2 of 5 — use --limit/--status to narrow)"));
    check_or_bless("list-truncated.md", &out.markdown);
}

#[test]
fn list_status_filter_is_pinned() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let out = list_with(
        &resolved,
        &ListQuery {
            statuses: vec!["doing".to_string()],
            ..query()
        },
    )
    .expect("list");
    check_or_bless("list-filters.md", &out.markdown);
}

// --- links view + tombstone (fixture re-pins of TCK-0004/0007 goldens) -----------

#[test]
fn links_view_is_pinned_from_the_fixture() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let out = ticket::task::links_with(&mut resolved, &fx.ids.real("TCK-0006")).expect("links");
    check_or_bless("links-view.md", &out.markdown);
}

#[test]
fn tombstone_is_pinned_from_the_fixture() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let ticket = resolved
        .store
        .get_ticket(&fx.ids.real("TCK-0007"))
        .expect("read")
        .expect("row");
    check_or_bless("tombstone.md", &render::tombstone(&ticket));
}

// --- questions.md (TCK-0015; additive golden, MD_FMT_VERSION stays 1) -------------

/// The status-mix golden of the generated `questions.md` view: header
/// marker, `# Questions · <ID>`, open sections before answered, resolved
/// collapsed to an id list at the bottom, checkbox suggestions and the
/// answer blockquote byte-exact (fixture dates are fixed strings).
#[test]
fn questions_md_status_mix_is_pinned() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let views = resolved
        .store
        .list_questions(
            &fx.ids.real("TCK-0006"),
            &ticket::store::QuestionFilter::default(),
        )
        .expect("questions");
    assert_eq!(views.len(), 4, "open ×2, answered ×1, resolved ×1");
    let rendered = ticket::mirror::render_questions_md(&fx.ids.real("TCK-0006"), &views);
    assert!(
        rendered.starts_with(&fx.ids.real(
            "<!-- generated by ticket; edits are not imported -->\n\n# Questions · TCK-0006\n"
        )),
        "header marker first: {rendered}"
    );
    check_or_bless("questions-md.md", &rendered);
}

/// The `question list` open checklist from the same fixture (the agent's
/// default surface; suggestion hints `2 (0 approved)` and bare `0`).
#[test]
fn question_list_open_checklist_is_pinned() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let out =
        ticket::questions::list_with(&mut resolved, &fx.ids.real("TCK-0006"), None).expect("list");
    assert!(out.markdown.starts_with(
        &fx.ids
            .real("## Open questions · TCK-0006\n\n| ID | Question | Suggestions |")
    ));
    check_or_bless("question-list-open.md", &out.markdown);
}

/// A reopened question's block (TCK-0106, additive — MD_FMT_VERSION stays
/// 2): the heading gains ` · revised <YYYY-MM-DD HH:MM>`, approvals are
/// cleared, the kept answer quotes as before. Built from fixed strings (the
/// store stamps `revised_at` from the clock); a never-reopened question
/// keeps the pre-TCK-0106 bytes, which every other question golden pins.
#[test]
fn reopened_question_block_is_pinned() {
    use ticket::model::{Question, Suggestion};
    let view = ticket::store::QuestionView {
        question: Question {
            id: "q-m2x7k3a".into(),
            ticket: "TCK-m2x7".into(),
            date: "2026-08-22T09:00:00Z".into(),
            status: "answered".into(),
            question: "Build the account check?".into(),
            answer_date: Some("2026-08-22T11:00:00Z".into()),
            answer_text: Some("Build it with id_token.".into()),
            revised_at: Some("2026-08-23T08:30:00Z".into()),
            was: None,
            asked_by: None,
            answered_by: None,
            resolved_by: None,
            revised_by: None,
            context: None,
            recommended_option: None,
            default_option: None,
            blocking: false,
            multiple: false,
            edited_at: None,
            edited_by: None,
            clarify_at: None,
            clarify_note: None,
            clarify_by: None,
            decided_at: None,
        },
        suggestions: ["Build it", "Skip it"]
            .iter()
            .enumerate()
            .map(|(idx, text)| Suggestion {
                question: "q-m2x7k3a".into(),
                idx: idx as i64,
                text: text.to_string(),
                detail: None,
                approved: false,
            })
            .collect(),
    };
    let rendered = render::question_block(&view);
    assert!(rendered.starts_with("## q-m2x7k3a · answered · revised 2026-08-23 08:30\n"));
    check_or_bless("question-revised.md", &rendered);
}

/// An edited question's block (TCK-sydn, additive — MD_FMT_VERSION 13):
/// the heading gains ` · edited <YYYY-MM-DD HH:MM>` after the status (and
/// after ` · revised …` when both apply) and before ` · by <asked_by>`.
/// Built from fixed strings (the store stamps `edited_at` from the clock);
/// a never-edited question keeps its earlier bytes, which every other
/// question golden pins.
#[test]
fn edited_question_block_is_pinned() {
    use ticket::model::{Question, Suggestion};
    let view = ticket::store::QuestionView {
        question: Question {
            id: "q-m2x7k3a".into(),
            ticket: "TCK-m2x7".into(),
            date: "2026-08-22T09:00:00Z".into(),
            status: "answered".into(),
            question: "Build the account check, or defer it?".into(),
            answer_date: Some("2026-08-22T11:00:00Z".into()),
            answer_text: Some("Build it with id_token.".into()),
            revised_at: None,
            was: None,
            asked_by: Some("agent".into()),
            answered_by: Some("Boyd".into()),
            resolved_by: None,
            revised_by: None,
            context: Some("The check needs the provider's id_token.".into()),
            recommended_option: Some(1),
            default_option: None,
            blocking: false,
            multiple: false,
            edited_at: Some("2026-08-23T08:30:00Z".into()),
            edited_by: Some("agent".into()),
            clarify_at: None,
            clarify_note: None,
            clarify_by: None,
            decided_at: None,
        },
        suggestions: ["Build it", "Defer it"]
            .iter()
            .enumerate()
            .map(|(idx, text)| Suggestion {
                question: "q-m2x7k3a".into(),
                idx: idx as i64,
                text: text.to_string(),
                detail: None,
                approved: false,
            })
            .collect(),
    };
    let rendered = render::question_block(&view);
    assert!(rendered.starts_with("## q-m2x7k3a · answered · edited 2026-08-23 08:30 · by agent\n"));
    check_or_bless("question-edited.md", &rendered);
    // Reopened and edited: ` · revised …` first.
    let mut both = view.clone();
    both.question.revised_at = Some("2026-08-23T08:00:00Z".into());
    assert!(render::question_block(&both).starts_with(
        "## q-m2x7k3a · answered · revised 2026-08-23 08:00 · edited 2026-08-23 08:30 · by \
         agent\n"
    ));
}

// --- search (TCK-0016; additive goldens, MD_FMT_VERSION stays 1) ------------------

/// The `ticket search` output over the fixture. "registry" hits TCK-0002
/// through title, one desc paragraph, and the spec — one table row (one per
/// ticket), the title-boosted best hit in the last column. The search only
/// sees fixture content written through the live store paths (the raw-SQL
/// seed rows bypass the index by design — `sync --reindex` is their repair
/// path), which keeps this golden deterministic.
#[test]
fn search_output_is_pinned() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let out = ticket::search::search_with(&resolved, "registry", ticket::search::SearchScope::All)
        .expect("search");
    assert!(
        out.markdown
            .starts_with("search \"registry\" · 1 match (limit 10)\n\n| ID | Title |"),
        "{}",
        out.markdown
    );
    check_or_bless("search-basic.md", &out.markdown);
}

/// The empty-result convention: header + `_None._`.
#[test]
fn search_empty_output_is_pinned() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let out = ticket::search::search_with(&resolved, "quuxzz", ticket::search::SearchScope::All)
        .expect("search");
    assert_eq!(
        out.markdown,
        "search \"quuxzz\" · 0 matches (limit 10)\n\n_None._"
    );
    check_or_bless("search-empty.md", &out.markdown);
}

// --- brief (TCK-0064; additive goldens, MD_FMT_VERSION stays 1) -------------------

/// The full-case briefing from the fixture (desc+spec, all three link
/// kinds, open q-000001/q-000002 + answered q-000003, resolved q-000004
/// collapsed to the id line, open c-000001 verbatim, the fixed footer).
#[test]
fn brief_full_is_pinned() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let out = ticket::brief::brief_with(&mut resolved, &fx.ids.real("TCK-0006")).expect("brief");
    assert!(
        out.markdown.starts_with(
            &fx.ids
                .real("# Brief · TCK-0006 — Markdown output contract and list\n")
        ),
        "{}",
        out.markdown
    );
    // The JSON payload is the `desc get` pattern: `brief` is the markdown
    // verbatim, the id rides beside the revision.
    assert_eq!(out.data["id"], json!(&fx.ids.real("TCK-0006")));
    assert_eq!(out.data["brief"], out.markdown.as_str());
    check_or_bless("brief-full.md", &out.markdown);
}

/// TCK-0116: the parent/children renders on top of the fixture — TCK-0006
/// gets parent TCK-0005 and children TCK-0002/0003/0004 (one done). Parent
/// ops never touch ticket rows, so every fixed timestamp holds. Pins show's
/// family line, the links view's `parent:`/`children:` lines, and a child's
/// `## Parent` brief section (the parent's desc + spec, siblings).
#[test]
fn family_renders_are_pinned() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    resolved
        .store
        .parent_set(&fx.ids.real("TCK-0006"), &fx.ids.real("TCK-0005"))
        .expect("parent");
    for child in [
        &fx.ids.real("TCK-0002"),
        &fx.ids.real("TCK-0003"),
        &fx.ids.real("TCK-0004"),
    ] {
        resolved
            .store
            .parent_set(child, &fx.ids.real("TCK-0006"))
            .expect("child");
    }
    let show = show_with(&mut resolved, &fx.ids.real("TCK-0006")).expect("show");
    assert!(show.markdown.contains(&fx.ids.real(
        "\nparent: TCK-0005 (Links between tickets) · children: TCK-0002, TCK-0003, TCK-0004 \
         (1/3 done)\n"
    )));
    check_or_bless("show-family.md", &show.markdown);
    let links = ticket::task::links_with(&mut resolved, &fx.ids.real("TCK-0006")).expect("links");
    check_or_bless("links-family.md", &links.markdown);
    let brief = ticket::brief::brief_with(&mut resolved, &fx.ids.real("TCK-0003")).expect("brief");
    assert!(brief.markdown.contains(
        &fx.ids
            .real("## Parent\n\nTCK-0006 · Markdown output contract and list · status: todo")
    ));
    assert!(brief.markdown.contains("### Sibling children"));
    check_or_bless("brief-parent.md", &brief.markdown);
}

/// TCK-3ejs: a ticket's own report after its spec, and those of the tickets
/// it is linked to after `## Parent`: blockers, then children.
#[test]
fn brief_with_reports_is_pinned() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let id = fx.ids.real("TCK-0006");
    let parent = fx.ids.real("TCK-0005");
    let (blocker, child) = (fx.ids.real("TCK-0001"), fx.ids.real("TCK-0004"));
    let store = &mut resolved.store;
    store.parent_set(&id, &parent).expect("parent");
    store.parent_set(&child, &id).expect("child");
    for (ticket, report) in [
        (&id, "Handover: the list is next.\n"),
        (&parent, "Not a linked ticket's report.\n"),
        (
            &blocker,
            "## Result\nThe CLI runs.\n\n## Decisions\n### clap, not a hand-written parser\n\
             It writes the help. Undo cost: low. Source: my call\n\n## Left out\nColors.\n",
        ),
        (&child, "One line is enough.\n"),
    ] {
        store
            .set_ticket_content(ticket, ticket::store::ContentTarget::Report, report)
            .expect("report");
    }
    // The writes stamped the wall clock (modified_at is not hashed).
    let stamp = "UPDATE tickets SET modified_at = '2026-08-22T10:00:00Z'";
    resolved.store.conn().execute(stamp, ()).expect("stamp");
    let brief = ticket::brief::brief_with(&mut resolved, &id).expect("brief");
    check_or_bless("brief-reports.md", &brief.markdown);
}

/// TCK-5kha: the brief's `## Assets` section — after `## Spec`, newest
/// first by `created_at` (the later-stamped first add leads the second), `linked from spec` on the one the spec
/// references, the caption on a continuation line.
#[test]
fn brief_with_assets_is_pinned() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    resolved.store.set_id_seed(common::FIXTURE_ID_SEED ^ 0x0e5a);
    let id = fx.ids.real("TCK-0005");
    let mut assets = Vec::new();
    for (bytes, name, caption) in [
        (
            &b"<!doctype html><title>v2</title><p>agreed</p>"[..],
            "question-page-v2.html",
            "Question page mockup — agreed 2026-11-14",
        ),
        (
            &b"<!doctype html><title>v1</title>"[..],
            "question-page-v1.html",
            "First draft (superseded)",
        ),
    ] {
        let out = ticket::assets::add_with(
            &mut resolved,
            &id,
            std::io::Cursor::new(bytes),
            name,
            Some(caption),
        )
        .expect("add");
        assets.push(out.data["asset"]["id"].as_str().expect("id").to_string());
    }
    ticket::task::content_with(
        &mut resolved,
        &id,
        ticket::store::ContentTarget::Spec,
        ticket::task::ContentOp::Set,
        "Build the [agreed page](assets/question-page-v2.html).\n".as_bytes(),
        false,
    )
    .expect("spec");
    // Re-stamp the wall-clock columns (modified_at and the asset adds'
    // created_at are not hashed, so no recomputes).
    let conn = resolved.store.conn();
    for sql in [
        fx.ids
            .real("UPDATE tickets SET modified_at = '2026-08-20T09:25:00Z' WHERE id = 'TCK-0005'"),
        format!(
            "UPDATE assets SET created_at = '2026-11-14T10:00:00Z' WHERE id = '{}'",
            assets[0]
        ),
        format!(
            "UPDATE assets SET created_at = '2026-11-13T10:00:00Z' WHERE id = '{}'",
            assets[1]
        ),
    ] {
        conn.execute(&sql, ()).expect("fixture stamp");
    }
    let out = ticket::brief::brief_with(&mut resolved, &id).expect("brief");
    let spec_at = out.markdown.find("## Spec").expect("spec");
    let assets_at = out.markdown.find("## Assets").expect("assets");
    assert!(spec_at < assets_at);
    assert!(out.markdown.contains(&format!(
        "\n- {} · question-page-v2.html · html · 45 B · linked from spec\n  Question page mockup — agreed 2026-11-14\n- {} · question-page-v1.html · html · 32 B\n  First draft (superseded)\n",
        assets[0], assets[1]
    )), "{}", out.markdown);
    check_or_bless("brief-assets.md", &out.markdown);
}

/// The minimal case (TCK-0005: no desc, no spec, no relations, no
/// questions, no comments) — only header, meta, the `(no description)`
/// placeholder, and the footer survive; every optional section is absent.
#[test]
fn brief_minimal_is_pinned() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let out = ticket::brief::brief_with(&mut resolved, &fx.ids.real("TCK-0005")).expect("brief");
    assert!(out.markdown.contains("## Description\n\n(no description)"));
    for absent in [
        "## Spec",
        "## Open questions",
        "## Answered questions",
        "resolved questions:",
        "## Links",
        "## Open comments",
    ] {
        assert!(!out.markdown.contains(absent), "unexpected {absent}");
    }
    assert!(out.markdown.contains("## Reporting back"));
    check_or_bless("brief-minimal.md", &out.markdown);
}

#[test]
fn changed_lines_are_pinned() {
    fn base_ticket() -> Ticket {
        Ticket {
            id: "TCK-0042".to_string(),
            was: None,
            num: 42,
            title: "Implement the smurf in the zorglub".to_string(),
            status: "doing".to_string(),
            theme: Some("user-experience".to_string()),
            release: Some(2),
            card_rank: None,
            created_at: "2026-08-24T10:00:00Z".to_string(),
            modified_at: "2026-08-24T12:30:00Z".to_string(),
            closed_at: None,
            status_changed_at: "2026-08-24T11:00:00Z".to_string(),
            status_history: Vec::new(),
            desc_hash: "d1".to_string(),
            spec_hash: "s1".to_string(),
            report_hash: ticket::hashes::doc_hash(""),
            revision: "r9".to_string(),
            description: "The zorglub needs a smurf because…".to_string(),
            spec: "## Plan".to_string(),
            report: String::new(),
            deleted_at: None,
            assignee: None,
            claimed_at: None,
            lease: None,
        }
    }
    let mut old = base_ticket();
    old.title = "Implement the smurf".to_string();
    old.status = "todo".to_string();
    old.theme = None;
    old.release = None;
    old.description = String::new();
    let mut new = base_ticket();
    new.status = "done".to_string();
    new.theme = Some("storage".to_string());
    new.closed_at = Some("2026-08-24T13:00:00Z".to_string());
    new.description = "Now with a description.".to_string();

    let entries = render::changed_entries(&old, &new);
    assert_eq!(
        entries[0],
        "title: Implement the smurf -> Implement the smurf in the zorglub"
    );
    assert!(render::changed_entries(&old, &old).is_empty());
    check_or_bless("changed-lines.txt", &render::changed_markdown(&entries));
}

// --- determinism (spec Tests: two connections, identical bytes) ------------------

#[test]
fn rendering_twice_from_two_connections_is_byte_identical() {
    let fixture = Fixture::new();
    let fx = &fixture;
    let mut first = fixture.resolved();
    let mut second = fixture.resolved();
    let show_a = show_with(&mut first, &fx.ids.real("TCK-0006")).expect("show a");
    let show_b = show_with(&mut second, &fx.ids.real("TCK-0006")).expect("show b");
    assert_eq!(show_a.markdown, show_b.markdown);
    assert_eq!(show_a.data.to_string(), show_b.data.to_string());
    let list_a = list_with(&first, &query()).expect("list a");
    let list_b = list_with(&second, &query()).expect("list b");
    assert_eq!(list_a.markdown, list_b.markdown);
    assert_eq!(list_a.data.to_string(), list_b.data.to_string());
    // TCK-0064: the brief rides the same determinism rule.
    let brief_a = ticket::brief::brief_with(&mut first, &fx.ids.real("TCK-0006")).expect("brief a");
    let brief_b =
        ticket::brief::brief_with(&mut second, &fx.ids.real("TCK-0006")).expect("brief b");
    assert_eq!(brief_a.markdown, brief_b.markdown);
    assert_eq!(brief_a.data.to_string(), brief_b.data.to_string());
    // And against a fresh fixture build in the same process (the seeded
    // ids are the same — TCK-0128).
    let fresh = Fixture::new();
    assert_eq!(fresh.id(6), fixture.id(6));
    let mut third = fresh.resolved();
    let show_c = show_with(&mut third, &fresh.id(6)).expect("show c");
    assert_eq!(show_a.markdown, show_c.markdown);
}

// --- inline truncation (contract rule, unit level) -------------------------------

#[test]
fn show_relation_titles_truncate_at_40_chars() {
    let long_title = "x".repeat(61);
    let entries = ticket::store::LinkEntries {
        blocks: vec![ticket::store::LinkEntry {
            id: "TCK-k3v9".to_string(),
            title: long_title.clone(),
        }],
        blocked_by: vec![],
        related: vec![],
        ..Default::default()
    };
    let ticket = Ticket {
        id: "TCK-m2x7".to_string(),
        was: None,
        num: 2,
        title: "T".to_string(),
        status: "todo".to_string(),
        theme: None,
        release: None,
        card_rank: None,
        created_at: "2026-08-24T10:00:00Z".to_string(),
        modified_at: "2026-08-24T10:00:00Z".to_string(),
        closed_at: None,
        status_changed_at: "2026-08-24T10:00:00Z".to_string(),
        status_history: Vec::new(),
        desc_hash: "d".to_string(),
        spec_hash: "s".to_string(),
        report_hash: ticket::hashes::doc_hash(""),
        revision: "r".to_string(),
        description: String::new(),
        spec: String::new(),
        report: String::new(),
        deleted_at: None,
        assignee: None,
        claimed_at: None,
        lease: None,
    };
    let counts = Default::default();
    let rendered = render::ticket_show(&ticket, &entries, &counts, &[], &[], &[]);
    assert!(
        rendered.contains(&format!("blocks: TCK-k3v9 ({}…)", "x".repeat(40))),
        "{rendered}"
    );
    // Spec summary of an empty spec: 0 lines + the empty-document hash.
    assert!(
        rendered.contains("## Spec summary\n\n0 lines · hash "),
        "{rendered}"
    );
}

/// TCK-0132: the `ticket sync` report's `purged:` line kind (a purge
/// another clone made, propagated here). Synthetic like the `changed:`
/// lines: the timestamp is the other clone's, so a fixture cannot fix it.
#[test]
fn golden_sync_purged_lines() {
    let lines = [
        render::sync_purged_line(1, "TST-k3v9", "2026-08-24T10:00:00Z"),
        render::sync_purged_line(2, "TST-m4x2", "2026-08-24T11:30:00Z"),
    ];
    check_or_bless("sync-purged.md", &lines.join("\n"));
}

/// TCK-8n07: what `ticket sync` reports of asset files — a hand rename and
/// an adoption, one conflict per kind, then the two resolutions of a name
/// two live assets share.
#[test]
fn sync_assets_is_pinned() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    resolved.store.set_id_seed(common::FIXTURE_ID_SEED ^ 0x0e5a);
    for id in fx.ids.all() {
        ticket::mirror::regenerate_ticket(&resolved, &id).expect("mirror");
    }
    let dir_of = |id: &str| {
        let mirror = ticket::mirror::locate_ticket(&resolved, id).expect("locate");
        resolved.root.join(mirror.rel_dir.expect("dir"))
    };
    let (one, two) = (fx.ids.real("TCK-0004"), fx.ids.real("TCK-0005"));
    let (one_dir, two_dir) = (dir_of(&one), dir_of(&two));
    let mut add = |id: &str, name: &str, bytes: &str| {
        let bytes = std::io::Cursor::new(bytes.as_bytes().to_vec());
        let out = ticket::assets::add_with(&mut resolved, id, bytes, name, None).expect("add");
        out.data["asset"]["id"].as_str().expect("id").to_string()
    };
    // Two live assets on one name, in a ticket of their own.
    add(&one, "my shot.txt", "mine");
    let theirs = ticket::asset_log::Event::new(
        "2026-01-01T10:00:00Z",
        0,
        "a-7k2m9xq",
        Some("Bo".to_string()),
        ticket::asset_log::Op::Add {
            file: "my shot.txt".to_string(),
            sha256: ticket::hashes::file_hash(b"theirs"),
            size: 6,
            caption: None,
        },
    );
    // Moved, gone, removed and edited files.
    add(&two, "moved.txt", "moved");
    add(&two, "gone.txt", "gone");
    add(&two, "marked.txt", "marked");
    let removed = add(&two, "removed.txt", "removed");
    ticket::assets::remove_with(&mut resolved, &two, &removed).expect("remove");
    let log = one_dir.join("assets.jsonl");
    let mut text = std::fs::read_to_string(&log).expect("log");
    text.push_str(&theirs.line());
    std::fs::write(&log, text).expect("log");
    let assets = two_dir.join("assets");
    let write = |name: &str, text: &str| std::fs::write(assets.join(name), text).expect(name);
    std::fs::rename(assets.join("moved.txt"), assets.join("renamed.txt")).expect("mv");
    std::fs::remove_file(assets.join("gone.txt")).expect("rm");
    write("dropped.txt", "dropped");
    write("marked.txt", "<<<<<<< HEAD\na\n=======\nb\n>>>>>>> topic\n");
    write("removed.txt", "other bytes");
    write("big.png", "version https://git-lfs.github.com/spec/v1\n");

    let sync = |keep_file: Option<&str>, keep_db: Option<&str>| {
        ticket::sync::sync_full(&resolved, keep_file, keep_db, false, false, false, false)
            .expect("sync")
            .markdown
    };
    let report = sync(None, None);
    // Of the two runs with a flag, what they resolved.
    let resolved_lines = |report: String| {
        let kept = |line: &&str| line.starts_with("  kept") || line.starts_with("  imported");
        report.lines().filter(kept).collect::<Vec<_>>().join("\n")
    };
    let spec = format!("{one}:assets/my shot.txt");
    let kept = resolved_lines(sync(None, Some(&spec)));
    let accepted = resolved_lines(sync(Some(&format!("{two}:assets/gone.txt")), None));
    check_or_bless("sync-assets.md", &format!("{report}\n\n{kept}\n{accepted}"));
}

// --- TCK-0137: assignee and actors (MD_FMT_VERSION 8) -----------------------------

fn actor_ticket() -> Ticket {
    Ticket {
        id: "TCK-m2x7".to_string(),
        was: None,
        num: 2,
        title: "Claimed work".to_string(),
        status: "doing".to_string(),
        theme: Some("core".to_string()),
        release: None,
        card_rank: None,
        created_at: "2026-08-24T10:00:00Z".to_string(),
        modified_at: "2026-08-24T12:00:00Z".to_string(),
        closed_at: None,
        status_changed_at: "2026-08-24T12:00:00Z".to_string(),
        status_history: Vec::new(),
        desc_hash: ticket::hashes::doc_hash("Line one.\n"),
        spec_hash: ticket::hashes::doc_hash(""),
        report_hash: ticket::hashes::doc_hash(""),
        revision: "0123456789abcdef".to_string(),
        assignee: Some("agent-auth (wt-auth)".to_string()),
        claimed_at: None,
        lease: None,
        description: "Line one.\n".to_string(),
        spec: String::new(),
        report: String::new(),
        deleted_at: None,
    }
}

/// A ticket with a report shows its summary after the spec's (TCK-z7vr); one
/// without shows no such section (every other show golden).
#[test]
fn show_with_a_report_golden() {
    let render = |ticket: &Ticket| {
        render::ticket_show(
            ticket,
            &Default::default(),
            &Default::default(),
            &[],
            &[],
            &[],
        )
    };
    let mut ticket = actor_ticket();
    let without = render(&ticket);
    assert!(!without.contains("Report"), "{without}");
    ticket.report = "## Result\nIt works.\n\n## Decisions\n".to_string();
    ticket.report_hash = ticket::hashes::doc_hash(&ticket.report);
    check_or_bless("show-report.md", &render(&ticket));
}

/// The comments on a report come after those on the description and spec,
/// in `task <ID>` and under their own heading in `brief` (TCK-5mw7).
#[test]
fn report_comments_are_pinned() {
    let mut ticket = actor_ticket();
    ticket.report = "## Result\nIt works.\n".to_string();
    ticket.report_hash = ticket::hashes::doc_hash(&ticket.report);
    let comment = |target: &str, revision: &str, text: &str, status: &str| ticket::model::Comment {
        id: format!("c-7k2m9x{}", &target[..1]),
        ticket: ticket.id.clone(),
        date: "2026-08-24T12:05:00Z".into(),
        target: target.into(),
        target_revision: revision.into(),
        from_lc: "L2-C1".into(),
        to_lc: "L2-C10".into(),
        src_text: "It works.".into(),
        text: text.into(),
        status: status.into(),
        drifted: false,
        deleted_at: None,
        actor: Some("Ada".into()),
    };
    let comments = [
        comment("report", &ticket.report_hash, "How was it checked?", "open"),
        comment("desc", &ticket.desc_hash, "Say more here.", "open"),
        comment("report", &ticket.desc_hash, "On an older report.", "open"),
        comment("report", &ticket.report_hash, "Settled.", "closed"),
    ];
    let show = render::ticket_show(
        &ticket,
        &Default::default(),
        &Default::default(),
        &comments,
        &[],
        &[],
    );
    check_or_bless("show-report-comments.md", &show);
    let brief = render::task_brief(
        &ticket,
        &Default::default(),
        &[],
        &[],
        &[],
        &comments[..3],
        &[],
        "docs/tasks/TCK-m2x7-Claimed_Work",
        None,
        &[],
    );
    check_or_bless("brief-report-comments.md", &brief);
}

/// The show meta line of an assigned ticket gains ` · assignee: <name>`
/// (an unassigned ticket keeps the earlier bytes — every other show golden).
#[test]
fn assigned_show_is_pinned() {
    let ticket = actor_ticket();
    let rendered = render::ticket_show(
        &ticket,
        &Default::default(),
        &Default::default(),
        &[],
        &[],
        &[],
    );
    assert!(
        rendered.contains(" · assignee: agent-auth (wt-auth)\n"),
        "{rendered}"
    );
    check_or_bless("show-assigned.md", &rendered);
    let mut plain = ticket.clone();
    plain.assignee = None;
    assert!(!render::ticket_show(
        &plain,
        &Default::default(),
        &Default::default(),
        &[],
        &[],
        &[]
    )
    .contains("assignee"));
}

/// TCK-6whs: a leased claim says until when, or since when it expired.
#[test]
fn a_leased_show_is_pinned() {
    for (name, expires_at) in [
        ("show-leased.md", "2999-08-24T14:00:00Z"),
        ("show-lease-expired.md", "2026-08-24T14:00:00Z"),
    ] {
        let mut ticket = actor_ticket();
        ticket.lease = Some(ticket::model::Lease {
            ttl: 7200,
            expires_at: expires_at.to_string(),
        });
        let rendered = render::ticket_show(
            &ticket,
            &Default::default(),
            &Default::default(),
            &[],
            &[],
            &[],
        );
        check_or_bless(name, &rendered);
    }
}

/// TCK-s19b: the notes on the current status render one `reason:` line
/// each; one on an earlier status does not.
#[test]
fn a_reasoned_show_is_pinned() {
    let ticket = actor_ticket();
    let note = |status: &str, since: &str, text: &str, by: Option<&str>| StatusNote {
        status: status.into(),
        since: since.into(),
        text: text.into(),
        at: "2026-08-24T12:00:00Z".into(),
        by: by.map(str::to_string),
    };
    let now = ticket.status_changed_at.as_str();
    let notes = [
        note("todo", "2026-08-24T11:00:00Z", "An earlier status.", None),
        note("doing", now, "The blocker is a formality.", Some("Ada")),
        note("doing", now, "Agreed in chat.", None),
    ];
    let rendered = render::ticket_show(
        &ticket,
        &Default::default(),
        &Default::default(),
        &[],
        &[],
        &notes,
    );
    check_or_bless("show-reason.md", &rendered);
}

/// A comment with a known author: the status line gains ` · by <actor>`.
#[test]
fn comment_with_actor_is_pinned() {
    let ticket = actor_ticket();
    let comment = ticket::model::Comment {
        id: "c-7k2m9xq".into(),
        ticket: ticket.id.clone(),
        date: "2026-08-24T12:05:00Z".into(),
        target: "desc".into(),
        target_revision: ticket.desc_hash.clone(),
        from_lc: "L1-C1".into(),
        to_lc: "L1-C10".into(),
        src_text: "Line one.".into(),
        text: "Say more here.".into(),
        status: "open".into(),
        drifted: false,
        deleted_at: None,
        actor: Some("Ada".into()),
    };
    let rendered = render::ticket_show(
        &ticket,
        &Default::default(),
        &Default::default(),
        std::slice::from_ref(&comment),
        &[],
        &[],
    );
    assert!(rendered.contains("Say more here.  · open · 2026-08-24 12:05 · by Ada"));
    check_or_bless("show-comments-actor.md", &rendered);
}

/// A question block with known actors: ` · by <asker>` on the heading and
/// ` · by <answerer>` inside the answer's parenthesis.
#[test]
fn question_block_with_actors_is_pinned() {
    use ticket::model::{Question, Suggestion};
    let view = ticket::store::QuestionView {
        question: Question {
            id: "q-m2x7k3a".into(),
            ticket: "TCK-m2x7".into(),
            date: "2026-08-22T09:00:00Z".into(),
            status: "answered".into(),
            question: "Build the account check?".into(),
            answer_date: Some("2026-08-22T11:00:00Z".into()),
            answer_text: Some("Build it.".into()),
            revised_at: None,
            was: None,
            asked_by: Some("agent-auth".into()),
            answered_by: Some("Ada".into()),
            resolved_by: None,
            revised_by: None,
            context: None,
            recommended_option: None,
            default_option: None,
            blocking: false,
            multiple: false,
            edited_at: None,
            edited_by: None,
            clarify_at: None,
            clarify_note: None,
            clarify_by: None,
            decided_at: None,
        },
        suggestions: vec![Suggestion {
            question: "q-m2x7k3a".into(),
            idx: 0,
            text: "Build it".into(),
            detail: None,
            approved: true,
        }],
    };
    let rendered = render::question_block(&view);
    assert!(rendered.starts_with("## q-m2x7k3a · answered · by agent-auth\n"));
    assert!(rendered.contains("> **Answer** (2026-08-22 11:00 · by Ada): Build it."));
    check_or_bless("question-block-actor.md", &rendered);
}

// --- TCK-0138: the work streams (MD_FMT_VERSION 9) ----------------------------------------

/// `ticket stream` over the fixture: a ready stream (with the legacy alias
/// TCK-0042 stored as its canonical hash id), an active stream holding a
/// closed and a since-soft-deleted ticket, and a claimed stream; then
/// `stream ready`. With no streams, the list of todo tickets in none alone.
#[test]
fn stream_renders_are_pinned() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let r = |text: &str| fx.ids.real(text);
    let empty = ticket::streams::stream_show_with(&resolved).expect("streams");
    check_or_bless("streams-empty.md", &empty.markdown);
    let input = r(
        "## core\n- TCK-0001 scaffold\n- TCK-0042 legacy id\n\n## cli after core\n- TCK-0002\n- TCK-0004\n\n## storage after core\n- TCK-0003\n- TCK-0005\n",
    );
    let set = ticket::streams::stream_set_with(&resolved, &input).expect("stream set");
    assert_eq!(
        set.advisories,
        vec![r(
            "warning: TCK-0004 is done — kept in stream cli; it counts as done"
        )]
    );
    // The alias resolved: the stream stores the canonical id.
    let rows = resolved.store.streams().unwrap();
    assert_eq!(rows[0].tickets, vec![fx.id(1), fx.id(6)]);
    assert_eq!(rows[1].after, vec!["core".to_string()]);
    // A ticket soft-deleted since the streams were set (bypassing validation,
    // as a later delete would), and a stream claim at a fixed stamp.
    let mut specs: Vec<ticket::store::StreamSpec> = rows
        .iter()
        .map(|row| ticket::store::StreamSpec {
            name: row.name.clone(),
            after: row.after.clone(),
            tickets: row.tickets.clone(),
        })
        .collect();
    specs[1].tickets.push(fx.id(7));
    resolved.store.streams_replace(&specs).unwrap();
    resolved
        .store
        .stream_claim("storage", "agent-storage", "2026-08-24T12:00:00Z")
        .unwrap();
    let shown = ticket::streams::stream_show_with(&resolved).expect("streams");
    check_or_bless("streams-show.md", &shown.markdown);
    // The render round-trips: parsing it gives back the stored streams.
    let parsed = ticket::streams::parse_streams(&shown.markdown).unwrap();
    let names: Vec<&str> = parsed.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["core", "cli", "storage"]);
    assert_eq!(parsed[1].items.len(), 3);
    let ready = ticket::streams::stream_ready_with(&resolved).expect("ready");
    check_or_bless("streams-ready.md", &ready.markdown);
}

// --- TCK-sc5p: ready (MD_FMT_VERSION 22) ------------------------------------------

/// `ticket ready`, its `--explain` form, the same column with nothing
/// ready, and the streams' item lines: a blocked ticket, an inherited
/// blocker, an open blocking question and an assignee.
#[test]
fn ready_renders_are_pinned() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    resolved.store.set_id_seed(common::FIXTURE_ID_SEED ^ 0x5c5b);
    let ready = |explain| {
        ticket::task::order::ready_with(&resolved, ticket::model::TicketStatus::Todo, explain)
            .expect("ready")
            .markdown
    };
    check_or_bless("ready.md", &ready(false));
    // TCK-0006 (blocked by TCK-0001) becomes the parent of TCK-0005, gets a
    // holder and a blocking question.
    let link = |id: &str, kind, other: &str| {
        resolved
            .store
            .link_add(&fx.ids.real(id), kind, &fx.ids.real(other))
            .expect("link");
    };
    link("TCK-0005", ticket::store::LinkKind::Parent, "TCK-0006");
    let body = ticket::discussion::QuestionBody {
        blocking: true,
        ..ticket::discussion::QuestionBody::plain("Which format?".into(), vec!["A".into()])
    };
    resolved
        .store
        .add_questions(&fx.id(6), &[ticket::store::NewQuestion { body }])
        .expect("question");
    let held = ticket::store::TicketPatch {
        assignee: Some(Some("agent:auth for Ada".into())),
        ..Default::default()
    };
    resolved
        .store
        .update_ticket(&fx.id(6), &held)
        .expect("hold");
    check_or_bless("ready-explain.md", &ready(true));
    let text = fx.ids.real("## core\n- TCK-0001\n- TCK-0006\n- TCK-0005\n");
    ticket::streams::stream_set_with(&resolved, &text).expect("stream set");
    let shown = ticket::streams::stream_show_with(&resolved).expect("streams");
    check_or_bless("streams-not-ready.md", &shown.markdown);
    // Nothing ready.
    let held = ticket::store::TicketPatch {
        assignee: Some(Some("Ada".into())),
        ..Default::default()
    };
    resolved
        .store
        .update_ticket(&fx.id(1), &held)
        .expect("hold");
    check_or_bless("ready-none.md", &ready(true));
}

/// TCK-6whs: `ready` and the streams with a running lease (TCK-0001) and an
/// expired one (TCK-0006).
#[test]
fn lease_renders_are_pinned() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    for n in [1, 6] {
        let request = ticket::store::ClaimRequest {
            ttl: Some(7200),
            ..ticket::store::ClaimRequest::new(
                "agent:auth for Ada",
                ticket::store::ClaimMode::Unassigned,
            )
        };
        resolved.store.claim(&fx.id(n), &request).expect("claim");
    }
    let conn = rusqlite::Connection::open(resolved.root.join(".ticket/ticket.db")).unwrap();
    for (n, expires_at) in [(1, "2999-08-24T14:00:00Z"), (6, "2026-08-24T14:00:00Z")] {
        conn.execute(
            "UPDATE tickets SET lease_expires_at = ?2 WHERE id = ?1",
            [fx.id(n).as_str(), expires_at],
        )
        .unwrap();
    }
    let ready = |status| {
        ticket::task::order::ready_with(&resolved, status, true)
            .expect("ready")
            .markdown
    };
    let both = format!(
        "{}\n{}",
        ready(ticket::model::TicketStatus::Todo),
        ready(ticket::model::TicketStatus::Doing)
    );
    check_or_bless("ready-leases.md", &both);
    let text = fx.ids.real("## core\n- TCK-0006\n- TCK-0001\n");
    ticket::streams::stream_set_with(&resolved, &text).expect("stream set");
    let shown = ticket::streams::stream_show_with(&resolved).expect("streams");
    check_or_bless("streams-leases.md", &shown.markdown);
}

// --- the root help / visible CLI tree (TCK-47ms) -------------------------------------------

/// The root `--help` bytes pin the visible command tree (SPEC §6: the CLI
/// tree is a frozen contract): adding, removing or re-describing a visible
/// top-level command moves this golden, so it rides with an
/// `MD_FMT_VERSION` bump. The `embeddings` feature un-hides `similar` and
/// `index`, so each build leg pins its own file.
#[test]
fn golden_root_help() {
    use clap::CommandFactory;
    let help = ticket::cli::Cli::command().render_help().to_string();
    let name = if cfg!(feature = "embeddings") {
        "root-help-embeddings.txt"
    } else {
        "root-help.txt"
    };
    check_or_bless(name, help.trim_end());
}

/// The `--help` page of one [`ticket::cli::live_command_paths`] entry,
/// rendered in-process exactly as the binary renders it: the root parser
/// for stage-one paths, the stage-two [`ticket::cli::try_parse_task_target`]
/// for `task <ID> …` (the help never prints the id, so any one stands in).
/// Not `render_help()` on a sub-command: without the parser's `build()`
/// it loses the propagated `bin_name` and the usage line.
fn help_page(path: &str) -> String {
    let words: Vec<&str> = path.split(' ').skip(1).collect();
    let err = match words.as_slice() {
        ["task", "<ID>", rest @ ..] => {
            let mut tokens = vec!["TST-0001".to_string()];
            tokens.extend(rest.iter().map(|word| word.to_string()));
            tokens.push("--help".to_string());
            ticket::cli::try_parse_task_target(&tokens).expect_err("--help is an early exit")
        }
        _ => {
            use clap::Parser;
            let argv = std::iter::once("ticket")
                .chain(words.iter().copied())
                .chain(["--help"]);
            ticket::cli::Cli::try_parse_from(argv).expect_err("--help is an early exit")
        }
    };
    assert_eq!(
        err.kind(),
        clap::error::ErrorKind::DisplayHelp,
        "`{path} --help` must render help: {err}"
    );
    err.render().to_string()
}

/// Every help page below the root (TCK-5akk; the root is
/// [`golden_root_help`]): one `===== <path> --help =====` section per
/// [`ticket::cli::live_command_paths`] entry, in walk order, stage two
/// (`task <ID> …`) included. One file catches added and removed commands
/// alike, so any help, flag or subcommand change moves this golden and
/// rides with an `MD_FMT_VERSION` line change. The `embeddings` feature
/// only changes which commands the root lists, so both legs share it.
#[test]
fn golden_help_tree() {
    let paths = ticket::cli::live_command_paths();
    assert_eq!(paths[0], "ticket", "the walk starts at the root");
    let mut out = String::new();
    for path in &paths[1..] {
        out.push_str(&format!("===== {path} --help =====\n"));
        out.push_str(help_page(path).trim_end());
        out.push_str("\n\n");
    }
    check_or_bless("help-tree.txt", out.trim_end());
}

// --- TCK-97av: the rich question model (MD_FMT_VERSION 11) -------------------------

/// A question view from fixed strings: `(text, detail, approved)` options.
fn rich_view(
    id: &str,
    status: &str,
    text: &str,
    options: &[(&str, Option<&str>, bool)],
) -> ticket::store::QuestionView {
    use ticket::model::{Question, Suggestion};
    ticket::store::QuestionView {
        question: Question {
            id: id.into(),
            ticket: "TCK-m2x7".into(),
            date: "2026-08-22T09:00:00Z".into(),
            status: status.into(),
            question: text.into(),
            answer_date: None,
            answer_text: None,
            revised_at: None,
            was: None,
            asked_by: None,
            answered_by: None,
            resolved_by: None,
            revised_by: None,
            context: None,
            recommended_option: None,
            default_option: None,
            blocking: false,
            multiple: false,
            edited_at: None,
            edited_by: None,
            clarify_at: None,
            clarify_note: None,
            clarify_by: None,
            decided_at: None,
        },
        suggestions: options
            .iter()
            .enumerate()
            .map(|(idx, (text, detail, approved))| Suggestion {
                question: id.into(),
                idx: idx as i64,
                text: text.to_string(),
                detail: detail.map(str::to_string),
                approved: *approved,
            })
            .collect(),
    }
}

/// Every rich field on one block: blocking + multiple choice in the
/// heading, the context after the question, the recommended and default
/// markers, details as list continuations (blank lines kept empty).
fn rich_block_view() -> ticket::store::QuestionView {
    let mut view = rich_view(
        "q-m2x7k3a",
        "answered",
        "Which session store?",
        &[
            (
                "Redis",
                Some("Fast, but one more service.\n\n| cost | ops |\n|---|---|\n| low | high |"),
                true,
            ),
            (
                "Postgres",
                Some("Already deployed.\n\n### Risk\n\nLock contention."),
                false,
            ),
            ("Cookies only", None, true),
        ],
    );
    let question = &mut view.question;
    question.context = Some(
        "Sessions outgrew memory (2 GB at peak).\n\n```mermaid\ngraph LR\n  A --> B\n```".into(),
    );
    question.recommended_option = Some(2);
    question.default_option = Some(2);
    question.blocking = true;
    question.multiple = true;
    question.asked_by = Some("agent-auth".into());
    question.answer_date = Some("2026-08-22T11:00:00Z".into());
    question.answer_text = Some("Both, behind a flag.".into());
    question.answered_by = Some("Ada".into());
    view
}

#[test]
fn rich_question_block_is_pinned() {
    let rendered = render::question_block(&rich_block_view());
    assert!(rendered
        .starts_with("## q-m2x7k3a · answered · blocking · multiple choice · by agent-auth\n"));
    assert!(rendered.contains("- [ ] Postgres *(recommended · default if unanswered)*\n\n  Already deployed.\n\n  ### Risk\n"));
    check_or_bless("question-block-rich.md", &rendered);
}

#[test]
fn rich_questions_md_is_pinned() {
    let mut recommended = rich_view(
        "q-k3v9m2a",
        "open",
        "Ship behind a flag?",
        &[("Yes", None, false), ("No", None, false)],
    );
    recommended.question.recommended_option = Some(1);
    recommended.question.default_option = Some(2);
    let plain = rich_view("q-p4n8x2b", "open", "Name the flag?", &[]);
    let rendered =
        ticket::mirror::render_questions_md("TCK-m2x7", &[rich_block_view(), recommended, plain]);
    check_or_bless("questions-md-rich.md", &rendered);
}

#[test]
fn rich_question_list_is_pinned() {
    let mut blocking = rich_view(
        "q-k3v9m2a",
        "open",
        "Ship behind a flag before the migration lands, or wait for the next release?",
        &[
            ("Flag", None, false),
            ("Wait", None, false),
            ("Both", None, false),
        ],
    );
    blocking.question.blocking = true;
    blocking.question.multiple = true;
    blocking.question.default_option = Some(2);
    let mut defaulted = rich_view(
        "q-p4n8x2b",
        "open",
        "Name the flag?",
        &[("ff_sessions", None, false), ("sessions_v2", None, false)],
    );
    defaulted.question.default_option = Some(1);
    let plain = rich_view("q-w7c5d1e", "open", "Anything else?", &[]);
    let rendered = format!(
        "{}\n\n{}",
        render::question_list_heading("TCK-m2x7", "open"),
        render::question_list_table(&[blocking, defaulted, plain])
    );
    assert!(rendered.contains("| **blocking** · Ship behind"));
    assert!(rendered.contains("| 3 (0 approved) · multiple · default 2 |"));
    check_or_bless("question-list-rich.md", &rendered);
}

/// `project questions` (TCK-st5d): a section per project that has any, the
/// `question list` table with the ticket id in front. The markers are pinned
/// by question-list-rich.md / question-list-clarify.md.
#[test]
fn project_questions_are_pinned() {
    let fx = Fixture::new();
    let mut registry = fx.registry();
    let home = tempfile::tempdir().expect("home");
    let mut init = |code: &str| {
        let root = tempfile::tempdir().expect("project");
        ticket::project::commands::init_with(
            ticket::project::commands::InitRequest {
                path: root.path().to_str(),
                ..ticket::project::commands::InitRequest::new(code)
            },
            home.path(),
            home.path(),
            &mut registry,
        )
        .expect("init");
        root
    };
    let _quiet = init("NONE");
    let kite = init("KITE");
    let store = ticket::store::Store::open(kite.path())
        .expect("open")
        .with_id_seed(7);
    let ticket = store
        .create_ticket(
            "KITE",
            ticket::store::NewTicket {
                title: "Second project".into(),
                status: ticket::model::TicketStatus::Todo,
                theme: None,
                release: None,
            },
        )
        .expect("ticket");
    store
        .add_questions(
            &ticket.id,
            &[ticket::store::NewQuestion::plain(
                "Which first?",
                &["A", "B"],
            )],
        )
        .expect("question");
    let list =
        |status| ticket::questions::inbox::list_with(&fx.registry(), status, false).expect("list");
    let out = list(None);
    assert!(out.advisories.is_empty(), "{:?}", out.advisories);
    check_or_bless("project-questions.md", &out.markdown);
    let resolved = list(Some("resolved")).markdown;
    assert!(resolved.starts_with("## Resolved questions · TCK\n\n| Ticket | ID |"));
    assert!(!resolved.contains("KITE"), "{resolved}");
}

/// The counts line marks a blocking open question `q-… blocking`.
#[test]
fn show_with_a_blocking_question_is_pinned() {
    let mut ticket = actor_ticket();
    ticket.assignee = None;
    let counts = ticket::store::TicketCounts {
        open_questions: 2,
        open_question_ids: vec!["q-k3v9m2a".into(), "q-p4n8x2b".into()],
        open_blocking_question_ids: vec!["q-k3v9m2a".into()],
        ..Default::default()
    };
    let rendered = render::ticket_show(&ticket, &Default::default(), &counts, &[], &[], &[]);
    assert!(
        rendered.contains("open questions: 2 (q-k3v9m2a blocking, q-p4n8x2b) · open comments: 0")
    );
    check_or_bless("show-blocking.md", &rendered);
}

// --- TCK-6cbv: the clarify flag (MD_FMT_VERSION 14) --------------------------------

/// An open question flagged for clarification, with a two-line note.
fn clarify_view(id: &str, text: &str, note: Option<&str>) -> ticket::store::QuestionView {
    let mut view = rich_view(
        id,
        "open",
        text,
        &[("Redis", None, false), ("Postgres", None, false)],
    );
    view.question.asked_by = Some("agent-auth".into());
    view.question.clarify_at = Some("2026-08-23T08:30:00Z".into());
    view.question.clarify_note = note.map(str::to_string);
    view.question.clarify_by = Some("Ada".into());
    view
}

/// The block: ` · clarify` right after ` · blocking`, and the request
/// quoted after the options (a multi-line note line by line).
#[test]
fn clarify_question_block_is_pinned() {
    let mut view = clarify_view(
        "q-m2x7k3a",
        "Which session store?",
        Some("Why not both?\nAnd what does each cost?"),
    );
    view.question.blocking = true;
    let rendered = render::question_block(&view);
    assert!(rendered.starts_with("## q-m2x7k3a · open · blocking · clarify · by agent-auth\n"));
    assert!(rendered.ends_with(
        "> **Clarify** (2026-08-23 08:30 · by Ada): Why not both?\n> And what does each cost?"
    ));
    let bare = render::question_block(&clarify_view("q-m2x7k3a", "Which session store?", None));
    assert!(bare.ends_with("- [ ] Postgres\n\n> **Clarify** (2026-08-23 08:30 · by Ada)"));
    check_or_bless("question-clarify.md", &rendered);
}

/// The list: `**clarify** · ` after the blocking prefix, the note
/// (truncated) after the question.
#[test]
fn clarify_question_list_is_pinned() {
    let mut both = clarify_view(
        "q-k3v9m2a",
        "Ship behind a flag?",
        Some("Which flag system — the old one is being retired next quarter, right?"),
    );
    both.question.blocking = true;
    let bare = clarify_view("q-p4n8x2b", "Name the flag?", None);
    let plain = rich_view("q-w7c5d1e", "open", "Anything else?", &[]);
    let rendered = format!(
        "{}\n\n{}",
        render::question_list_heading("TCK-m2x7", "open"),
        render::question_list_table(&[both, bare, plain])
    );
    assert!(rendered.contains(
        "| **blocking** · **clarify** · Ship behind a flag? — clarify: Which flag system — the old one is being…"
    ));
    assert!(rendered.contains("| **clarify** · Name the flag? | 2 (0 approved) |"));
    check_or_bless("question-list-clarify.md", &rendered);
}

/// The counts line marks a flagged open question `q-… clarify`.
#[test]
fn show_with_a_clarify_request_is_pinned() {
    let mut ticket = actor_ticket();
    ticket.assignee = None;
    let counts = ticket::store::TicketCounts {
        open_questions: 2,
        open_question_ids: vec!["q-k3v9m2a".into(), "q-p4n8x2b".into()],
        open_blocking_question_ids: vec!["q-k3v9m2a".into()],
        open_clarify_question_ids: vec!["q-k3v9m2a".into(), "q-p4n8x2b".into()],
        ..Default::default()
    };
    let rendered = render::ticket_show(&ticket, &Default::default(), &counts, &[], &[], &[]);
    assert!(rendered.contains(
        "open questions: 2 (q-k3v9m2a blocking clarify, q-p4n8x2b clarify) · open comments: 0"
    ));
    check_or_bless("show-clarify.md", &rendered);
}

/// The brief inherits the block and its footer names the clarify duty —
/// only while a flagged question exists.
#[test]
fn brief_with_a_clarify_request_is_pinned() {
    let mut ticket = actor_ticket();
    ticket.assignee = None;
    let open = [clarify_view(
        "q-k3v9m2a",
        "Ship behind a flag?",
        Some("Which flag system?"),
    )];
    let rendered = render::task_brief(
        &ticket,
        &Default::default(),
        &open,
        &[],
        &[],
        &[],
        &[],
        "docs/tasks/TCK-m2x7-Claimed_work",
        None,
        &[],
    );
    let duty = "- clarify requested: edit the question (`question edit <qid>`, same format as add) — the edit clears the flag";
    assert!(rendered.contains(duty), "{rendered}");
    let mut unflagged = open[0].clone();
    unflagged.question.clarify_at = None;
    let plain = render::task_brief(
        &ticket,
        &Default::default(),
        &[unflagged],
        &[],
        &[],
        &[],
        &[],
        "docs/tasks/TCK-m2x7-Claimed_work",
        None,
        &[],
    );
    assert!(!plain.contains("clarify"), "{plain}");
    check_or_bless("brief-clarify.md", &rendered);
}

/// TCK-1fxx: the `question template` output — the quoted heredoc around
/// the question format, for the given id (emitted raw; one trailing newline).
#[test]
fn question_template_golden() {
    let rendered = render::question_template("PRJ-k3v9");
    assert!(rendered.ends_with("EOF\n"));
    check_or_bless(
        "question-template.md",
        rendered.strip_suffix('\n').unwrap_or(&rendered),
    );
}

/// The report template (TCK-z7vr): the sections agreed on TCK-1re7, in order,
/// in a quoted heredoc.
#[test]
fn report_template_golden() {
    let rendered = render::report_template("PRJ-k3v9");
    assert!(rendered.starts_with("ticket task PRJ-k3v9 report set <<'EOF'\n## Result\n"));
    assert!(rendered.ends_with("\nEOF\n"));
    check_or_bless(
        "report-template.md",
        rendered.strip_suffix('\n').unwrap_or(&rendered),
    );
}

// --- query ------------------------------------------------------------------------------

/// TCK-yj16: the table of `ticket list` with every status, a tree, and the
/// two answers without a ticket.
#[test]
fn query_output_is_pinned() {
    let fx = Fixture::new();
    let resolved = fx.resolved();
    let store = &resolved.store;
    for (child, parent) in [
        ("TCK-0003", "TCK-0002"),
        ("TCK-0006", "TCK-0003"),
        ("TCK-0004", "TCK-0001"),
    ] {
        let kind = ticket::store::LinkKind::Parent;
        store
            .link_add(&fx.ids.real(child), kind, &fx.ids.real(parent))
            .expect("parent");
    }
    let run = |query: &str, tree: bool, limit: Option<usize>| {
        ticket::query::query_with(&resolved, &fx.ids.real(query), tree, limit)
    };
    let md = |query: &str, tree, limit| run(query, tree, limit).expect(query).markdown;
    check_or_bless("query.md", &md("release:1 -has:spec", false, None));
    check_or_bless("query-cut.md", &md("is:open", false, Some(2)));
    check_or_bless("query-tree.md", &md("under:TCK-0002,TCK-0001", true, None));
    check_or_bless("query-tree-cut.md", &md("release:1", true, Some(3)));
    check_or_bless(
        "query-none.md",
        &md("is:open theme:cli has:report", false, None),
    );
    let wrong = run("theme:cli has:specs", false, None).expect_err("wrong");
    check_or_bless("query-error.txt", &wrong.message);
}
