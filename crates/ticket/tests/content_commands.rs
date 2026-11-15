//! TCK-0006 in-process command tests (everything injected): the shared
//! `content_with` core for get/set/append on both targets — byte-exact
//! round-trips for tricky markdown, append separation, the empty-input and
//! non-UTF-8 guards, the spec-exact summary line (golden-pinned), hash and
//! revision verification per TCK-0005, soft-delete semantics, and the JSON
//! envelope shapes. Hermeticity: tempdir home/registry/project per test
//! (the `task_commands.rs` convention).

use std::io::Cursor;
use std::path::PathBuf;

use tempfile::{tempdir, TempDir};

use ticket::error::ErrorKind;
use ticket::hashes::{canonicalize_document, doc_hash, revision};
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::ContentTarget;
use ticket::task::{content_with, new_with, ContentOp};

// --- sandbox ------------------------------------------------------------------

struct Sandbox {
    _home: TempDir,
    _registry_dir: TempDir,
    _project: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

impl Sandbox {
    fn new() -> Sandbox {
        let home = tempdir().unwrap();
        let registry_dir = tempdir().unwrap();
        let project = tempdir().unwrap();
        let registry_path = registry_dir.path().join("projects.toml");
        let project_path = project.path().to_path_buf();
        let mut registry = Registry::at(&registry_path).unwrap();
        init_with(
            "TCK",
            Some(project_path.to_str().unwrap()),
            None,
            false,
            home.path(),
            &std::env::temp_dir(),
            &mut registry,
        )
        .unwrap();
        Sandbox {
            _home: home,
            _registry_dir: registry_dir,
            _project: project,
            registry_path,
            project_path,
        }
    }

    fn resolved(&self) -> ResolvedProject {
        let registry = Registry::at(&self.registry_path).unwrap();
        resolve_with(None, &self.project_path, &registry).unwrap()
    }

    /// Fresh resolved project with one live ticket ([`tid`] names it —
    /// TCK-0128 hash ids are random).
    fn with_ticket(title: &str) -> (Sandbox, ResolvedProject) {
        let sb = Sandbox::new();
        let mut resolved = sb.resolved();
        new_with(&mut resolved, title, TicketStatus::Todo, None, None).unwrap();
        (sb, resolved)
    }
}

fn content(
    resolved: &mut ResolvedProject,
    target: ContentTarget,
    op: ContentOp,
    input: impl Into<Cursor<Vec<u8>>>,
    allow_empty: bool,
) -> Result<ticket::envelope::Output, ticket::error::TicketError> {
    let id = tid(resolved);
    content_with(resolved, &id, target, op, input.into(), allow_empty)
}

/// The sandbox's one ticket id (TCK-0128: captured, not hard-coded).
fn tid(resolved: &ResolvedProject) -> String {
    resolved
        .store
        .list_tickets(&ticket::store::TicketFilter {
            deleted: ticket::store::DeletedFilter::Include,
            ..Default::default()
        })
        .unwrap()[0]
        .id
        .clone()
}

fn bytes(raw: &str) -> Cursor<Vec<u8>> {
    Cursor::new(raw.as_bytes().to_vec())
}

/// Load one golden file.
fn golden(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read golden {name} ({}): {err}", path.display()))
}

/// `golden()` for a pair the test itself renders: under `BLESS=1` the golden
/// is (re)written from the rendered bytes instead of compared (the
/// render_golden re-pinning convention, inlined for these fixed pairs).
fn golden_or_bless(name: &str, rendered: &str) -> String {
    if std::env::var_os("BLESS").is_some() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("golden")
            .join(name);
        std::fs::write(&path, format!("{rendered}\n"))
            .unwrap_or_else(|err| panic!("cannot write golden {name}: {err}"));
        return format!("{rendered}\n");
    }
    golden(name)
}

// --- byte-exact round-trips -----------------------------------------------------

/// The tricky-content matrix from the TCK-0006 spec Tests section: code
/// fences with backticks, CRLF input, no trailing newline, unicode, very
/// long lines. Each raw form must `set` → `get` back to its canonical form
/// byte-exactly, with the DB hash equal to the independent doc hash.
#[test]
fn set_then_get_round_trips_tricky_content_byte_exactly() {
    let fences = "Intro:\n\n```rust\nfn main() {\n    println!(\"hi\\\");\n}\n```\n\n```text\nplain fence\n```\n";
    let crlf = "line one\r\nline two\r\n\r\nline three\r\n";
    let no_trailing = "# Heading\n\nbody without a final newline";
    let unicode = "Ünïcödé — em-dashes, CJK 汉字, emoji 🎫 and combining é\n naïve café\n";
    let long_line = format!("{} and a tail\n", "x".repeat(100_000));
    let cases: [(&str, String); 5] = [
        ("fences", fences.to_string()),
        ("crlf", crlf.to_string()),
        ("no trailing newline", no_trailing.to_string()),
        ("unicode", unicode.to_string()),
        ("very long line", long_line),
    ];
    for target in [ContentTarget::Desc, ContentTarget::Spec] {
        for (name, raw) in &cases {
            let (sb, mut resolved) = Sandbox::with_ticket("Round trip");
            let expected = canonicalize_document(raw);
            content(&mut resolved, target, ContentOp::Set, bytes(raw), false).unwrap();
            let out = content(&mut resolved, target, ContentOp::Get, bytes(""), false).unwrap();
            assert_eq!(out.markdown, expected, "{name} via {target:?}");
            // Raw channel: no newline bookkeeping beyond the stored bytes.
            assert!(out.raw);
            let row = resolved.store.get_ticket(&tid(&resolved)).unwrap().unwrap();
            assert_eq!(target.document(&row), expected);
            let hash = match target {
                ContentTarget::Desc => &row.desc_hash,
                ContentTarget::Spec => &row.spec_hash,
            };
            assert_eq!(hash, &doc_hash(&expected), "{name} via {target:?}");
            assert_eq!(row.revision, revision(&row));
            drop(sb);
        }
    }
}

/// The JSON `get` envelope is exactly the spec's {target, hash, content}.
#[test]
fn get_json_envelope_is_target_hash_content() {
    let (_sb, mut resolved) = Sandbox::with_ticket("Json get");
    content(
        &mut resolved,
        ContentTarget::Spec,
        ContentOp::Set,
        bytes("spec body\n"),
        false,
    )
    .unwrap();
    let out = content(
        &mut resolved,
        ContentTarget::Spec,
        ContentOp::Get,
        bytes(""),
        false,
    )
    .unwrap();
    assert_eq!(out.data["target"], "spec");
    assert_eq!(out.data["content"], "spec body\n");
    assert_eq!(out.data["hash"], doc_hash("spec body\n"));
    // TCK-0137: plus the ticket's revision (additive — the stale-write
    // check's input).
    let revision = out.data["revision"].as_str().unwrap().to_string();
    assert_eq!(
        serde_json::to_string(&out.data).unwrap(),
        format!(
            r#"{{"content":"spec body\n","hash":"{}","revision":"{revision}","target":"spec"}}"#,
            doc_hash("spec body\n")
        ),
        "field set is exactly target/hash/content/revision"
    );
}

// --- set: guards -----------------------------------------------------------------

#[test]
fn set_rejects_empty_stdin_with_an_allow_empty_hint() {
    let (_sb, mut resolved) = Sandbox::with_ticket("Guarded");
    for target in [ContentTarget::Desc, ContentTarget::Spec] {
        for op in [ContentOp::Set, ContentOp::Append] {
            let err = content(&mut resolved, target, op, bytes(""), false).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Invalid, "{op:?}");
            assert!(
                err.message.contains("--allow-empty"),
                "{op:?}: {}",
                err.message
            );
            assert!(
                err.message.contains("empty input on stdin"),
                "{op:?}: {}",
                err.message
            );
        }
    }
    // Input that canonicalizes to empty — newline-only or BOM-only — hits
    // the same guard (canonicalization defines emptiness; spaces/tabs are
    // genuine, if odd, markdown content and store).
    for raw in ["\n\n", "\u{feff}\r\n"] {
        let err = content(
            &mut resolved,
            ContentTarget::Desc,
            ContentOp::Set,
            bytes(raw),
            false,
        )
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{raw:?}");
    }
    // Nothing was written.
    let row = resolved.store.get_ticket(&tid(&resolved)).unwrap().unwrap();
    assert_eq!(row.description, "");
}

#[test]
fn set_allow_empty_stores_the_empty_document() {
    let (_sb, mut resolved) = Sandbox::with_ticket("Clearable");
    content(
        &mut resolved,
        ContentTarget::Desc,
        ContentOp::Set,
        bytes("was here\n"),
        false,
    )
    .unwrap();
    let out = content(
        &mut resolved,
        ContentTarget::Desc,
        ContentOp::Set,
        bytes(""),
        true,
    )
    .unwrap();
    let row = resolved.store.get_ticket(&tid(&resolved)).unwrap().unwrap();
    assert_eq!(row.description, "", "cleared");
    assert_eq!(row.desc_hash, doc_hash(""), "hash of the empty string");
    assert_eq!(row.revision, revision(&row));
    assert_eq!(out.data["new_lines"], 0);
    assert_eq!(out.data["old_lines"], 1);
}

#[test]
fn set_rejects_non_utf8_input_naming_the_byte_offset() {
    let (_sb, mut resolved) = Sandbox::with_ticket("Utf8");
    // b"ab\xff\xfecd": first invalid byte at offset 2.
    let err = content(
        &mut resolved,
        ContentTarget::Spec,
        ContentOp::Set,
        Cursor::new(b"ab\xff\xfecd".to_vec()),
        false,
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("not valid UTF-8"), "{}", err.message);
    assert!(
        err.message.contains("offset 2"),
        "must name the byte offset: {}",
        err.message
    );
    assert_eq!(err.details["utf8_error_offset"], 2);
    assert_eq!(err.details["target"], "spec");
    // Nothing written.
    assert_eq!(
        resolved
            .store
            .get_ticket(&tid(&resolved))
            .unwrap()
            .unwrap()
            .spec,
        ""
    );
}

// --- append separation -------------------------------------------------------------

#[test]
fn append_on_an_empty_document_is_a_set() {
    let (_sb, mut resolved) = Sandbox::with_ticket("Append empty");
    let out = content(
        &mut resolved,
        ContentTarget::Spec,
        ContentOp::Append,
        bytes("first block\nsecond line\n"),
        false,
    )
    .unwrap();
    let row = resolved.store.get_ticket(&tid(&resolved)).unwrap().unwrap();
    assert_eq!(row.spec, "first block\nsecond line\n", "no leading blank");
    assert_eq!(out.data["op"], "append");
    assert_eq!(out.data["old_lines"], 0);
    assert_eq!(out.data["new_lines"], 2);
}

#[test]
fn append_separates_blocks_with_exactly_one_blank_line() {
    let (_sb, mut resolved) = Sandbox::with_ticket("Append sep");
    // Seed without a trailing newline (stored canonically with one) — the
    // joint must still produce exactly one blank line.
    content(
        &mut resolved,
        ContentTarget::Spec,
        ContentOp::Set,
        bytes("existing body"),
        false,
    )
    .unwrap();
    content(
        &mut resolved,
        ContentTarget::Spec,
        ContentOp::Append,
        bytes("appended body\n"),
        false,
    )
    .unwrap();
    let row = resolved.store.get_ticket(&tid(&resolved)).unwrap().unwrap();
    assert_eq!(row.spec, "existing body\n\nappended body\n");
    // Canonicalization is idempotent on the joined result.
    assert_eq!(canonicalize_document(&row.spec), row.spec);
    // Appending the same block again grows the document, still separated.
    content(
        &mut resolved,
        ContentTarget::Spec,
        ContentOp::Append,
        bytes("appended body\n"),
        false,
    )
    .unwrap();
    let row = resolved.store.get_ticket(&tid(&resolved)).unwrap().unwrap();
    assert_eq!(
        row.spec, "existing body\n\nappended body\n\nappended body\n",
        "never glues lines together"
    );
}

#[test]
fn append_after_a_fenced_block_keeps_the_fences_intact() {
    let (_sb, mut resolved) = Sandbox::with_ticket("Append fence");
    let fenced = "## Plan\n\n```rust\nfn a() {}\n```\n";
    content(
        &mut resolved,
        ContentTarget::Spec,
        ContentOp::Set,
        bytes(fenced),
        false,
    )
    .unwrap();
    content(
        &mut resolved,
        ContentTarget::Spec,
        ContentOp::Append,
        bytes("## Later\n\n```text\nplain\n```\n"),
        false,
    )
    .unwrap();
    let out = content(
        &mut resolved,
        ContentTarget::Spec,
        ContentOp::Get,
        bytes(""),
        false,
    )
    .unwrap();
    assert_eq!(
        out.markdown, "## Plan\n\n```rust\nfn a() {}\n```\n\n## Later\n\n```text\nplain\n```\n",
        "blank line between blocks, both fences intact"
    );
}

#[test]
fn append_with_allow_empty_input_is_a_noop() {
    let (_sb, mut resolved) = Sandbox::with_ticket("Append nothing");
    content(
        &mut resolved,
        ContentTarget::Desc,
        ContentOp::Set,
        bytes("body\n"),
        false,
    )
    .unwrap();
    let before = resolved.store.get_ticket(&tid(&resolved)).unwrap().unwrap();
    let out = content(
        &mut resolved,
        ContentTarget::Desc,
        ContentOp::Append,
        bytes(""),
        true,
    )
    .unwrap();
    let after = resolved.store.get_ticket(&tid(&resolved)).unwrap().unwrap();
    assert_eq!(after, before, "no write, no modified_at bump");
    assert_eq!(out.data["old_lines"], out.data["new_lines"]);
    assert_eq!(out.data["old_hash"], out.data["new_hash"]);
    assert_eq!(out.data["old_revision"], out.data["new_revision"]);
}

// --- summary line + JSON envelope of writes ------------------------------------------

/// The summary-line format is frozen by the TCK-0006 spec: this golden test
/// reproduces the spec's own example byte-for-byte (12→31 lines, 4-char
/// hash prefixes, 8-char revision prefixes, spaced `→` in the line counts,
/// unspaced in the hash/rev pairs, ` · ` separators). The TCK-0014 re-anchor
/// report argument is the empty/default report — a zero-comment write keeps
/// the exact TCK-0006 bytes.
#[test]
fn content_summary_format_is_pinned_by_the_spec_example() {
    use ticket::comments::ReanchorReport;
    use ticket::model::Ticket;
    fn doc(lines: usize) -> String {
        (1..=lines).map(|i| format!("line {i}\n")).collect()
    }
    fn synthetic_ticket(spec: String, spec_hash: &str, revision: &str) -> Ticket {
        Ticket {
            id: "TCK-0042".to_string(),
            was: None,
            num: 42,
            title: "Synthetic".to_string(),
            status: "todo".to_string(),
            theme: None,
            release: None,
            card_rank: None,
            created_at: "2026-08-24T10:00:00Z".to_string(),
            modified_at: "2026-08-24T12:30:00Z".to_string(),
            closed_at: None,
            status_changed_at: "2026-08-24T10:00:00Z".to_string(),
            status_history: Vec::new(),
            desc_hash: "0000000000000000".to_string(),
            spec_hash: spec_hash.to_string(),
            revision: revision.to_string(),
            description: String::new(),
            spec,
            deleted_at: None,
            assignee: None,
        }
    }
    let old = synthetic_ticket(doc(12), "4f2a000000000000", "77bd023100000000");
    let mut new = old.clone();
    new.spec = doc(31);
    new.spec_hash = "9c11000000000000".to_string();
    new.revision = "e0f5aa4200000000".to_string();
    let empty = ReanchorReport::default();
    let summary = ticket::render::content_summary(ContentTarget::Spec, &old, &new, &empty);
    assert_eq!(
        format!("{summary}\n"),
        golden("content-summary.txt"),
        "summary line drifted from the spec example — the format is frozen"
    );
    // desc names the other target.
    let desc_summary = ticket::render::content_summary(ContentTarget::Desc, &old, &new, &empty);
    assert!(desc_summary.starts_with("desc: 0 → 0 lines · hash 0000→0000 · rev "));
}

/// The TCK-0014 extension: a write that re-anchored comments appends one
/// final ` · comments: N re-anchored (M fuzzy), K drifted` segment — golden-
/// pinned beside the base line (the synthetic-pair convention; see the
/// render_golden module docs).
#[test]
fn content_summary_with_comments_extends_the_frozen_line() {
    use ticket::comments::ReanchorReport;
    use ticket::model::Ticket;
    fn synthetic_ticket(spec: String, spec_hash: &str, revision: &str) -> Ticket {
        Ticket {
            id: "TCK-0042".to_string(),
            was: None,
            num: 42,
            title: "Synthetic".to_string(),
            status: "todo".to_string(),
            theme: None,
            release: None,
            card_rank: None,
            created_at: "2026-08-24T10:00:00Z".to_string(),
            modified_at: "2026-08-24T12:30:00Z".to_string(),
            closed_at: None,
            status_changed_at: "2026-08-24T10:00:00Z".to_string(),
            status_history: Vec::new(),
            desc_hash: "0000000000000000".to_string(),
            spec_hash: spec_hash.to_string(),
            revision: revision.to_string(),
            description: String::new(),
            spec,
            deleted_at: None,
            assignee: None,
        }
    }
    let old = synthetic_ticket(String::new(), "4f2a000000000000", "77bd023100000000");
    let mut new = old.clone();
    new.spec = (1..=31).map(|i| format!("line {i}\n")).collect();
    new.spec_hash = "9c11000000000000".to_string();
    new.revision = "e0f5aa4200000000".to_string();
    // The spec example's own counts: 3 re-anchored of which 1 fuzzy, 1
    // drifted (3 considered = 2 exact + 1 fuzzy + 1 drifted... the example
    // line reads "3 re-anchored (1 fuzzy), 1 drifted" → 4 considered).
    let report = ReanchorReport {
        considered: 4,
        fuzzy: 1,
        drifted: 1,
        outcomes: Vec::new(),
    };
    let summary = ticket::render::content_summary(ContentTarget::Spec, &old, &new, &report);
    assert_eq!(
        format!("{summary}\n"),
        golden_or_bless("content-summary-comments.txt", &summary),
        "the comments segment must match the frozen extension byte-for-byte"
    );
    assert!(summary.starts_with("spec: 0 → 31 lines · hash 4f2a→9c11 · rev 77bd0231→e0f5aa42"));
}

/// A real write's markdown output is the summary line ONLY — no full ticket
/// render, no `changed:` lines — and its values are the real old/new
/// hashes, revisions and line counts.
#[test]
fn write_output_is_the_summary_line_only_with_real_values() {
    let (_sb, mut resolved) = Sandbox::with_ticket("Summary");
    let before = resolved.store.get_ticket(&tid(&resolved)).unwrap().unwrap();
    let out = content(
        &mut resolved,
        ContentTarget::Spec,
        ContentOp::Set,
        bytes("# One\n\n# Two\n"),
        false,
    )
    .unwrap();
    let after = resolved.store.get_ticket(&tid(&resolved)).unwrap().unwrap();
    let expected = format!(
        "spec: {} → {} lines · hash {}→{} · rev {}→{}",
        ticket::render::canonical_line_count(&before.spec),
        ticket::render::canonical_line_count(&after.spec),
        &before.spec_hash[..4],
        &after.spec_hash[..4],
        &before.revision[..8],
        &after.revision[..8],
    );
    assert_eq!(out.markdown, expected, "spec-exact summary line");
    assert!(!out.markdown.contains("changed:"), "no changed lines");
    assert!(
        !out.markdown.contains(&format!("# {}", tid(&resolved))),
        "no full render"
    );
    // JSON carries the full (untruncated) values in the agreed envelope.
    assert_eq!(out.data["target"], "spec");
    assert_eq!(out.data["op"], "set");
    assert_eq!(out.data["old_lines"], 0);
    assert_eq!(out.data["new_lines"], 3);
    assert_eq!(out.data["old_hash"], before.spec_hash);
    assert_eq!(out.data["new_hash"], after.spec_hash);
    assert_eq!(out.data["old_revision"], before.revision);
    assert_eq!(out.data["new_revision"], after.revision);
    // Hash/revision movement per the TCK-0005 definitions.
    assert_ne!(before.spec_hash, after.spec_hash);
    assert_ne!(before.revision, after.revision);
    assert_eq!(after.spec_hash, doc_hash("# One\n\n# Two\n"));
    assert_eq!(after.revision, revision(&after));

    // Re-setting a canonically-equal document (no trailing newline) is a
    // no-op: no write, and the summary pairs show identical values.
    let out = content(
        &mut resolved,
        ContentTarget::Spec,
        ContentOp::Set,
        bytes("# One\n\n# Two"),
        false,
    )
    .unwrap();
    let unchanged = resolved.store.get_ticket(&tid(&resolved)).unwrap().unwrap();
    assert_eq!(unchanged, after, "no write, no modified_at bump");
    assert_eq!(
        out.markdown,
        format!(
            "spec: 3 → 3 lines · hash {h}→{h} · rev {r}→{r}",
            h = &after.spec_hash[..4],
            r = &after.revision[..8],
        ),
        "canonical-equality no-op summary"
    );
}

// --- deleted / missing tickets ---------------------------------------------------

#[test]
fn writes_refuse_soft_deleted_tickets_but_get_still_returns_content() {
    let (_sb, mut resolved) = Sandbox::with_ticket("Deleted");
    content(
        &mut resolved,
        ContentTarget::Desc,
        ContentOp::Set,
        bytes("kept body\n"),
        false,
    )
    .unwrap();
    resolved.store.soft_delete_ticket(&tid(&resolved)).unwrap();

    for op in [ContentOp::Set, ContentOp::Append] {
        let err = content(
            &mut resolved,
            ContentTarget::Desc,
            op,
            bytes("late\n"),
            false,
        )
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "{op:?}");
        assert!(
            err.message.contains("restore it before changing it"),
            "{op:?}: {}",
            err.message
        );
    }
    // get works on tombstones and returns the content verbatim (spec
    // silent; a banner would corrupt the byte channel — journal note).
    let out = content(
        &mut resolved,
        ContentTarget::Desc,
        ContentOp::Get,
        bytes(""),
        false,
    )
    .unwrap();
    assert_eq!(out.markdown, "kept body\n");
    assert!(!out.markdown.contains("DELETED"));
}

#[test]
fn content_on_unknown_ticket_is_not_found() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    for op in [ContentOp::Get, ContentOp::Set, ContentOp::Append] {
        let err = content_with(
            &mut resolved,
            "TCK-zzzz",
            ContentTarget::Desc,
            op,
            bytes("x"),
            false,
        )
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::NotFound, "{op:?}");
    }
}
