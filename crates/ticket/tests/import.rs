//! TCK-0017 lib-level tests: the strict parsers (`parse_ticket_md` /
//! `parse_spec_md`), the import/conflict decision matrix (clean / import /
//! both-changed conflict / unparsable conflict / stale-revision crash
//! healing), the strictness quartet (unknown key with line, wrong types,
//! unterminated frontmatter, id/dir mismatch), the apply rules (diffs
//! only, blocks/related read-only, revision/deleted never trusted,
//! control-char titles), idempotence (import → regen → audit clean, FTS
//! reflects the imported description, re-anchoring ran on an imported
//! description change), and the adoption suite (whole-backlog no-row
//! adoption, counter coherence with gaps, timestamp preservation,
//! canonicalization rename, invalid theme / control-char / bad-id
//! conflicts). Binary-level probes (exit codes, stderr notes, JSON
//! shapes) live in `import_cli.rs`.

use std::path::PathBuf;

use tempfile::{tempdir, TempDir};

use ticket::hashes::file_hash;
use ticket::mirror::import::{parse_spec_md, parse_ticket_md};
use ticket::mirror::{locate_ticket, regenerate_ticket, FileAudit};
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::{ContentTarget, TicketFilter};
use ticket::sync::sync_with;
use ticket::task::{content_with, move_with, new_with, ContentOp};

/// A tempdir-backed project (registry + home), resolved fresh per call —
/// the mirror.rs harness shape.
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
}

fn new_ticket(resolved: &mut ResolvedProject, title: &str) -> String {
    let out = new_with(resolved, title, TicketStatus::Todo, None, None).expect("task new");
    out.data["id"].as_str().expect("id").to_string()
}

/// The single `<id>-*` directory under the task dir.
fn owned_dir(resolved: &ResolvedProject, id: &str) -> PathBuf {
    let prefix = format!("{id}-");
    let mut names: Vec<String> = std::fs::read_dir(&resolved.task_dir)
        .expect("read task dir")
        .flatten()
        .filter(|entry| {
            entry.file_name().to_string_lossy().starts_with(&prefix) && entry.path().is_dir()
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 1, "one dir for {id}: {names:?}");
    resolved.task_dir.join(&names[0])
}

/// A minimal valid ticket.md body for hand edits: rewrite the fields the
/// test cares about into the CURRENT canonical render of the file (so the
/// edit stays parseable and only the intended field differs).
fn edit_ticket_md(dir: &std::path::Path, edits: &[(&str, &str)]) {
    let text = std::fs::read_to_string(dir.join("ticket.md")).expect("ticket.md");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    for (field, value) in edits {
        let line = format!("{field}: {value}");
        match lines
            .iter()
            .position(|l| l.starts_with(&format!("{field}:")))
        {
            Some(index) => lines[index] = line,
            None => panic!("field {field} not present in the render"),
        }
    }
    // Rebuild: frontmatter lines, closing fence, then the untouched body
    // after the `---` terminator.
    let close = lines.iter().position(|l| l == "---").expect("closing ---");
    let body: Vec<String> = lines.split_off(close + 1);
    let mut out = lines.join("\n");
    out.push('\n');
    out.push_str(&body.join("\n"));
    if text.ends_with('\n') && !out.ends_with('\n') {
        out.push('\n');
    }
    std::fs::write(dir.join("ticket.md"), out).expect("write edit");
}

/// Replace the description block of a rendered ticket.md.
fn edit_description(dir: &std::path::Path, description: &str) {
    let text = std::fs::read_to_string(dir.join("ticket.md")).expect("ticket.md");
    let (front, _) = text
        .split_once("\n# Description\n")
        .expect("description heading");
    std::fs::write(
        dir.join("ticket.md"),
        format!("{front}\n# Description\n\n{description}"),
    )
    .expect("write desc edit");
}

// --- parsers -----------------------------------------------------------------------

#[test]
fn parser_reads_the_canonical_render_back_exactly() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Parsed back");
    content_with(
        &mut resolved,
        &id,
        ContentTarget::Desc,
        ContentOp::Set,
        b"Line one.\nLine two.\n".as_ref(),
        false,
    )
    .expect("desc");
    let dir = owned_dir(&resolved, &id);
    let bytes = std::fs::read(dir.join("ticket.md")).expect("ticket.md");
    let parsed = parse_ticket_md(&bytes, &id).expect("parses the canonical render");
    assert_eq!(parsed.id, id);
    assert_eq!(parsed.title, "Parsed back");
    assert_eq!(parsed.status, "todo");
    assert_eq!(parsed.theme, None);
    assert_eq!(parsed.release, None);
    assert_eq!(parsed.description, "Line one.\nLine two.\n");
    assert_eq!(parsed.blocks, Vec::<String>::new());
    assert_eq!(parsed.related, Vec::<String>::new());
    // TCK-0129: the volatile lines are gone from the render.
    assert_eq!(parsed.modified, None);
    let text = String::from_utf8(bytes).expect("utf8");
    assert!(!text.contains("\nrevision:"), "{text}");
    assert!(!text.contains("\nmodified:"), "{text}");
}

#[test]
fn parser_canonicalizes_newlines_and_bom() {
    let crlf = b"---\r\nid: TCK-0001\r\ntitle: CRLF hand edit\r\nstatus: todo\r\n---\r\n\r\n# Description\r\n\r\nWindows edit.\r\n";
    let parsed = parse_ticket_md(crlf, "TCK-0001").expect("CRLF parses");
    assert_eq!(parsed.title, "CRLF hand edit");
    assert_eq!(parsed.description, "Windows edit.\n");
    let bom = "---\nid: TCK-0001\ntitle: BOM file\nstatus: todo\n---\n# Description\nBOM body\n";
    let parsed = parse_ticket_md(format!("\u{feff}{bom}").as_bytes(), "TCK-0001")
        .expect("leading BOM stripped");
    assert_eq!(parsed.title, "BOM file");
}

#[test]
fn parser_tolerant_read_absent_description_heading_is_whole_body() {
    let md = "---\nid: TCK-0001\ntitle: No heading\nstatus: todo\n---\nJust a body line.\n";
    let parsed = parse_ticket_md(md.as_bytes(), "TCK-0001").expect("parses");
    assert_eq!(parsed.description, "Just a body line.\n");
}

#[test]
fn parser_takes_first_exact_description_h1_only() {
    let md = "---\nid: TCK-0001\ntitle: T\nstatus: todo\n---\n\n# Description\n\nReal body\n\n## not an h1\n# Description\nsecond occurrence is content\n";
    let parsed = parse_ticket_md(md.as_bytes(), "TCK-0001").expect("parses");
    assert!(
        parsed.description.starts_with("Real body\n"),
        "{}",
        parsed.description
    );
    assert!(parsed
        .description
        .contains("# Description\nsecond occurrence"));
}

#[test]
fn parser_rejects_id_dir_mismatch_non_utf8_and_missing_delimiter() {
    let md = "---\nid: TCK-0002\ntitle: Moved\nstatus: todo\n---\nbody\n";
    let err = parse_ticket_md(md.as_bytes(), "TCK-0001").expect_err("mismatch");
    assert!(
        err.message
            .contains("frontmatter id TCK-0002 does not match its directory id TCK-0001"),
        "{}",
        err.message
    );
    let err = parse_ticket_md(b"not frontmatter at all\n", "TCK-0001").expect_err("no opener");
    assert!(err.message.contains("must start with a '---' line"));
    let err = parse_spec_md(b"\xff\xfe binary").expect_err("non-utf8 spec");
    assert!(err.message.contains("spec.md is not valid UTF-8"));
    assert!(err.message.contains("offset"));
}

#[test]
fn parse_spec_md_canonicalizes_the_whole_file() {
    assert_eq!(
        parse_spec_md(b"# Plan\r\n\r\nStep.\r\n").unwrap(),
        "# Plan\n\nStep.\n"
    );
    assert_eq!(parse_spec_md(b"").unwrap(), "");
    // No trailing newline is normalized like any store write.
    assert_eq!(parse_spec_md(b"one\ntwo").unwrap(), "one\ntwo\n");
}

// --- strictness quartet (through the import boundary) -------------------------------

/// Each broken hand edit must produce a CONFLICT with a precise message
/// while the file's bytes are preserved exactly.
fn assert_strict_conflict(edit: impl FnOnce(&std::path::Path), want_reason: &str) {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Strictness carrier");
    let dir = owned_dir(&resolved, &id);
    edit(&dir);
    let before = std::fs::read(dir.join("ticket.md")).expect("ticket.md");
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    let reason = out.data["conflicts"][0]["reason"]
        .as_str()
        .expect("reason")
        .to_string();
    assert!(
        reason.contains(want_reason),
        "reason {reason:?} must contain {want_reason:?}"
    );
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        before,
        "byte-preserved"
    );
    assert!(out.needs_attention_code(), "exit 2");
}

#[test]
fn strictness_unknown_key_names_the_line() {
    assert_strict_conflict(
        |dir| {
            let text = std::fs::read_to_string(dir.join("ticket.md")).expect("ticket.md");
            // `urgency` sits on line 5 of the frontmatter (after id,
            // title, status, theme).
            let edited = text.replace("status: todo\n", "status: todo\nurgency: high\n");
            std::fs::write(dir.join("ticket.md"), edited).unwrap();
        },
        "unknown field `urgency`",
    );
}

/// serde_yaml's location suffix rides the same message; checked via the
/// direct parser for a precise line assertion without the sync plumbing.
#[test]
fn strictness_unknown_key_error_carries_line_and_column() {
    let md = "---\nid: TCK-0001\ntitle: T\nstatus: todo\nmystery: 1\n---\n";
    let err = parse_ticket_md(md.as_bytes(), "TCK-0001").expect_err("unknown key");
    assert!(
        err.message.contains("unknown field `mystery`"),
        "{}",
        err.message
    );
    assert!(err.message.contains("line 5"), "{}", err.message);
}

#[test]
fn strictness_wrong_type_is_a_conflict() {
    // A sequence where a string belongs: serde_yaml rejects it with the
    // location; scalar numbers are intentionally tolerated (serde_yaml
    // coerces them to strings, and a hand edit `title: 42` is a title).
    assert_strict_conflict(
        |dir| {
            let text = std::fs::read_to_string(dir.join("ticket.md")).expect("ticket.md");
            let edited = text.replace("title: Strictness carrier\n", "title: [a, b]\n");
            std::fs::write(dir.join("ticket.md"), edited).unwrap();
        },
        "invalid type: sequence",
    );
}

#[test]
fn strictness_unterminated_frontmatter_is_a_conflict() {
    assert_strict_conflict(
        |dir| {
            let text = std::fs::read_to_string(dir.join("ticket.md")).expect("ticket.md");
            // Drop everything from the closing fence: no `\n---\n` remains.
            let open_end = text.find('\n').map(|i| i + 1).expect("after ---");
            std::fs::write(dir.join("ticket.md"), &text[..open_end]).unwrap();
        },
        "unterminated",
    );
}

#[test]
fn strictness_id_dir_mismatch_is_a_conflict() {
    assert_strict_conflict(
        |dir| edit_ticket_md(dir, &[("id", "TCK-9999")]),
        "frontmatter id TCK-9999 does not match its directory id",
    );
}

// --- decision matrix ----------------------------------------------------------------

/// Clean matrix cell: no drift, sync is clean and exits-0-shaped.
#[test]
fn matrix_clean_file_regenerates_normally() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let _id = new_ticket(&mut resolved, "Clean matrix");
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0);
    assert_eq!(out.data["counts"]["clean"], 1);
    assert_eq!(out.data["imports"].as_array().unwrap().len(), 0);
    assert!(!out.needs_attention_code());
}

/// THE acceptance: hand edit of description, then any CLI op → imported,
/// reported, file canonical, idempotent second run clean.
#[test]
fn matrix_hand_edited_desc_imports_on_single_op_and_sync() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Matrix import");
    let dir = owned_dir(&resolved, &id);
    edit_description(&dir, "Hand-authored description.\nWith two lines.\n");

    // Single-op path: a `move` imports FIRST (before its own DB write),
    // then applies the move and lands the canonical files.
    let out = move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    assert!(out.warnings.is_empty(), "no conflict: {:?}", out.warnings);
    assert!(!out.needs_attention_code(), "imports exit 0");
    assert_eq!(out.notes.len(), 1, "one import note: {:?}", out.notes);
    assert!(
        out.notes[0].contains(&format!(
            "imported: docs/tasks/{id}-Matrix_Import/ticket.md · desc 0→2 lines"
        )),
        "{}",
        out.notes[0]
    );
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(
        ticket.description,
        "Hand-authored description.\nWith two lines.\n"
    );
    assert_eq!(ticket.status, "doing", "the op itself still applied");
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(text.contains("status: doing"));
    assert!(text.contains("Hand-authored description."));
    // Idempotence: the next sync is clean (canonical bytes recorded).
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0);
    assert_eq!(out.data["counts"]["clean"], 1, "{}", out.markdown);
}

/// Both sides changed → conflict, file untouched, DB keeps its write.
#[test]
fn matrix_both_sides_changed_conflicts_and_preserves_the_file() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Both sides");
    let dir = owned_dir(&resolved, &id);
    edit_description(&dir, "Hand side of the edit.\n");
    edit_ticket_md(&dir, &[("title", "Hand retitled")]);
    // DB-side change with NO regeneration (the crash/foreign-tool shape):
    // the store commits, the files stay — then the hand edit exists too.
    resolved
        .store
        .update_ticket(&id, &ticket_patch_title("DB retitled"))
        .expect("db-side change");
    let hand_bytes = std::fs::read(dir.join("ticket.md")).unwrap();

    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    let reason = out.data["conflicts"][0]["reason"].as_str().unwrap();
    assert!(
        reason.starts_with("both sides changed since the last generation"),
        "{reason}"
    );
    assert_eq!(
        out.data["conflicts"][0]["db_rev"].as_str().unwrap().len(),
        16
    );
    assert_eq!(
        out.data["conflicts"][0]["file_hash"].as_str().unwrap(),
        file_hash(&hand_bytes),
        "the record carries the file's current hash"
    );
    // The rename-under-conflict decision still applies: the file moved
    // along with the directory (the DB title renamed it), un-overwritten.
    let dir = owned_dir(&resolved, &id);
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        hand_bytes,
        "file untouched (it moved with its directory)"
    );
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.title, "DB retitled", "DB is the truth");
    assert!(out.needs_attention_code(), "exit 2");
}

/// Unparsable file → conflict with the parse error, byte-preserved (the
/// byte-preservation half also lives in every strictness test).
#[test]
fn matrix_unparsable_file_conflicts() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Unparsable");
    let dir = owned_dir(&resolved, &id);
    std::fs::write(dir.join("ticket.md"), b"garbage, not markdown\n").unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1);
    let reason = out.data["conflicts"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("must start with a '---' line"), "{reason}");
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        b"garbage, not markdown\n"
    );
}

/// The dedicated crash-ordering test (spec): `mirror_state`'s
/// `ticket_revision` commits BEFORE the file write; a crash between them
/// leaves the file whole-but-stale (its recorded revision ≠ the ticket's
/// current revision) while the file still matches the recorded HASH. The
/// guard's hash-equal check runs FIRST, so the ordinary regenerate heals
/// the state — no import, no conflict.
#[test]
fn matrix_stale_revision_with_matching_hash_heals_instead_of_conflicting() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Crash ordering");
    let dir = owned_dir(&resolved, &id);
    let before = std::fs::read(dir.join("ticket.md")).unwrap();

    // Simulate the crash window at lib level: the store commits a
    // mutation whose mirror regeneration never runs (store writes never
    // regenerate — that is the command layer's job).
    resolved
        .store
        .update_ticket(&id, &ticket_patch_title("Crash ordering moved on"))
        .expect("committed, files untouched");
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    let rows = resolved.store.mirror_states().unwrap();
    let row = rows.iter().find(|r| r.path.ends_with("ticket.md")).unwrap();
    assert_ne!(
        row.ticket_revision, ticket.revision,
        "the crash state: revision differs while the hash matches"
    );
    assert_eq!(row.hash, file_hash(&before));

    // The next regeneration heals: hash-equal wins over revision-differs.
    let report = regenerate_ticket(&resolved, &id).expect("regen");
    assert!(report.is_clean(), "no conflict: {report:?}");
    assert!(
        report.imported.is_empty(),
        "and no import — the file is ours"
    );
    let after = std::fs::read(owned_dir(&resolved, &id).join("ticket.md")).unwrap();
    assert!(String::from_utf8(after.clone())
        .unwrap()
        .contains("Crash ordering moved on"));
    let mirror = locate_ticket(&resolved, &id).unwrap();
    use ticket::mirror::classify_mirror_file;
    assert_eq!(
        classify_mirror_file(&resolved, &mirror, "ticket.md").unwrap(),
        FileAudit::Clean,
        "fully healed"
    );
}

// --- apply rules --------------------------------------------------------------------

/// Only diffs apply: a hand edit that changes title alone leaves every
/// other field (and the documents) untouched — one mutation, no noise.
#[test]
fn apply_imports_only_the_changed_fields() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Original title");
    content_with(
        &mut resolved,
        &id,
        ContentTarget::Desc,
        ContentOp::Set,
        b"Stable description.\n".as_ref(),
        false,
    )
    .expect("desc");
    let dir = owned_dir(&resolved, &id);
    let before = resolved.store.get_ticket(&id).unwrap().unwrap();
    edit_ticket_md(&dir, &[("title", "Hand retitled")]);

    let out = sync_with(&resolved, false, false, false).expect("sync");
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.title, "Hand retitled");
    assert_eq!(ticket.description, before.description, "desc untouched");
    assert_eq!(ticket.status, before.status);
    assert_eq!(ticket.theme, before.theme);
    assert_eq!(ticket.release, before.release);
    assert_eq!(ticket.desc_hash, before.desc_hash);
    // The import note names exactly the changed field.
    assert_eq!(
        out.data["imports"][0]["fields"],
        serde_json::json!(["title"])
    );
    // And the directory follows the new title's slug.
    let dir = owned_dir(&resolved, &id);
    assert!(dir
        .file_name()
        .unwrap()
        .to_string_lossy()
        .ends_with("Hand_Retitled"));
}

/// Frontmatter edits import with full validation: an unknown theme fails
/// the import as a conflict and the original file is preserved.
#[test]
fn apply_invalid_theme_conflicts_and_preserves_the_file() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    // Seed a real theme, then point the hand edit at one that does not exist.
    resolved
        .store
        .theme_add(ticket::store::NewTheme {
            name: "Real theme".to_string(),
            slug: None,
            description: None,
            color: None,
        })
        .expect("theme add");
    let id = new_ticket(&mut resolved, "Theme validation");
    let dir = owned_dir(&resolved, &id);
    edit_ticket_md(&dir, &[("theme", "no-such-theme")]);
    let before = std::fs::read(dir.join("ticket.md")).unwrap();

    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    let reason = out.data["conflicts"][0]["reason"].as_str().unwrap();
    assert!(reason.contains("unknown theme"), "{reason}");
    assert_eq!(std::fs::read(dir.join("ticket.md")).unwrap(), before);
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.theme, None, "DB untouched");
}

/// TCK-0132: blocks/related import like `parent:` — a hand-edited link
/// list adds the edge (a set diff against the generated baseline), and the
/// file converges on the canonical render.
#[test]
fn apply_links_import() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let a = new_ticket(&mut resolved, "Link holder");
    let b = new_ticket(&mut resolved, "Link target");
    let dir = owned_dir(&resolved, &a);
    edit_ticket_md(&dir, &[("blocks", &format!("[{b}]"))]);

    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(
        out.data["imports"][0]["fields"],
        serde_json::json!(["blocks"]),
        "{}",
        out.markdown
    );
    let links = resolved.store.ticket_links(&a).unwrap();
    assert_eq!(links.blocks, vec![b.clone()], "the edge was created");
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(text.contains(&format!("blocks: [{b}]")), "{text}");
}

/// `revision` frontmatter is never trusted: a bogus value imports as
/// stale-but-harmless and the recomputed truth lands on regeneration.
#[test]
fn apply_revision_frontmatter_is_never_trusted() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Revision untrusted");
    let dir = owned_dir(&resolved, &id);
    // TCK-0129: the render no longer carries the line — a legacy (or
    // hand-added) one is tolerated and never trusted.
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    std::fs::write(
        dir.join("ticket.md"),
        text.replacen("\nblocks:", "\nrevision: deadbeefdeadbeef\nblocks:", 1),
    )
    .unwrap();
    edit_description(&dir, "Edited under a lying revision.\n");

    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_ne!(ticket.revision, "deadbeefdeadbeef");
    assert_eq!(ticket.description, "Edited under a lying revision.\n");
    // TCK-0129: the legacy line imports as nothing and the regeneration
    // drops it (the revision is database state).
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(!text.contains("revision:"), "{text}");
}

/// TCK-0132: `deleted:` is honored — a hand-added tombstone line on a
/// LIVE ticket soft-deletes it with the file's stamp; removing the line
/// restores it.
#[test]
fn apply_deleted_frontmatter_tombstones_and_restores() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Deleted honored");
    let dir = owned_dir(&resolved, &id);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    let edited = text.replace(
        "related: []\n",
        "related: []\ndeleted: 2026-01-01T00:00:00Z\n",
    );
    assert_ne!(edited, text, "the deleted line was inserted");
    std::fs::write(dir.join("ticket.md"), &edited).unwrap();

    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.deleted_at.as_deref(), Some("2026-01-01T00:00:00Z"));
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(text.contains("deleted: 2026-01-01T00:00:00Z"), "{text}");

    // A stamp-only edit is ignored, like `closed:`.
    std::fs::write(
        dir.join("ticket.md"),
        text.replace("2026-01-01T00:00:00Z", "2026-02-02T00:00:00Z"),
    )
    .unwrap();
    sync_with(&resolved, false, false, false).expect("sync");
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.deleted_at.as_deref(), Some("2026-01-01T00:00:00Z"));

    // Removing the line restores (the import scope includes tombstones).
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    std::fs::write(
        dir.join("ticket.md"),
        text.replace("\ndeleted: 2026-01-01T00:00:00Z\n", "\n"),
    )
    .unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert!(ticket.deleted_at.is_none(), "restored");

    // A malformed stamp is a conflict, nothing applied.
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    std::fs::write(
        dir.join("ticket.md"),
        text.replace("related: []\n", "related: []\ndeleted: yesterday\n"),
    )
    .unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    assert!(resolved
        .store
        .get_ticket(&id)
        .unwrap()
        .unwrap()
        .deleted_at
        .is_none());
}

/// A joint hand edit of ticket.md AND spec.md (one editing session) must
/// import BOTH in one pass: the ticket.md import bumps the revision, and
/// the spec.md decision compares against the PASS-START revision for
/// exactly this reason — otherwise the second file would be stranded as a
/// permanent "both sides changed" conflict (it never re-records state
/// while blocked).
#[test]
fn matrix_joint_hand_edit_of_ticket_md_and_spec_md_imports_both() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Joint edit carrier");
    content_with(
        &mut resolved,
        &id,
        ContentTarget::Spec,
        ContentOp::Set,
        b"# Old spec\n\nOld body.\n".as_ref(),
        false,
    )
    .expect("spec");
    let dir = owned_dir(&resolved, &id);
    edit_ticket_md(&dir, &[("title", "Joint retitled")]);
    std::fs::write(dir.join("spec.md"), "# New spec\n\nHand-edited body.\n").unwrap();

    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let imports = out.data["imports"].as_array().unwrap().clone();
    assert_eq!(imports.len(), 2, "both sides imported: {imports:?}");
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert_eq!(ticket.title, "Joint retitled");
    assert_eq!(ticket.spec, "# New spec\n\nHand-edited body.\n");
    // And the second run is clean — no stranded conflict.
    let out = sync_with(&resolved, false, false, false).expect("sync again");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(out.data["counts"]["clean"], 1);
}

/// A control-character title is rejected at the boundary with a precise
/// conflict — never imported, never re-rendered as invalid YAML.
#[test]
fn apply_control_char_title_conflicts_never_invalid_yaml() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Control char boundary");
    let dir = owned_dir(&resolved, &id);
    // \x01 inside a double-quoted YAML scalar parses as a string — the
    // boundary (not the parser) must reject it.
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    let edited = text.replace(
        "title: Control char boundary\n",
        "title: \"bad \\x01 title\"\n",
    );
    std::fs::write(dir.join("ticket.md"), edited).unwrap();
    let before = std::fs::read(dir.join("ticket.md")).unwrap();

    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    let reason = out.data["conflicts"][0]["reason"].as_str().unwrap();
    assert!(
        reason.contains("control character") && reason.contains("U+0001"),
        "{reason}"
    );
    assert_eq!(std::fs::read(dir.join("ticket.md")).unwrap(), before);
}

/// The hardened validate_title also refuses control characters at the
/// CREATE boundary (task new), so no future row can produce invalid YAML.
#[test]
fn create_with_control_char_title_is_rejected() {
    let sb = sandbox();
    let resolved = sb.resolved();
    let err = {
        let input = ticket::store::NewTicket {
            title: "bad \u{1} title".to_string(),
            status: TicketStatus::Todo,
            theme: None,
            release: None,
        };
        resolved.store.create_ticket(&resolved.shortcode, input)
    }
    .expect_err("control chars rejected");
    assert!(err.message.contains("control character"), "{}", err.message);
}

// --- idempotence: FTS + re-anchoring ------------------------------------------------

/// FTS reflects an imported description change immediately (the TCK-0016
/// forward note: imports land through the normal mutation helpers).
#[test]
fn idempotence_fts_reflects_the_imported_desc() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Fts import carrier");
    let dir = owned_dir(&resolved, &id);
    edit_description(&dir, "Zorglubian needle sentence.\n");
    // Before: only the title matches.
    let before = resolved
        .store
        .search_fts("zorglubian", &[])
        .expect("search");
    assert!(before.is_empty());
    sync_with(&resolved, false, false, false).expect("sync imports");
    let hits = resolved
        .store
        .search_fts("zorglubian", &["desc"])
        .expect("search");
    assert_eq!(hits.len(), 1, "the imported desc is searchable");
    assert_eq!(hits[0].ticket_id, id);
}

/// Re-anchoring ran on an imported description change: a planted comment
/// follows the hand edit (the TCK-0014 seam runs inside the import).
#[test]
fn idempotence_reanchor_runs_on_imported_desc_change() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Reanchor import");
    content_with(
        &mut resolved,
        &id,
        ContentTarget::Desc,
        ContentOp::Set,
        b"alpha line one\nbeta line two\ngamma line three\n".as_ref(),
        false,
    )
    .expect("desc");
    // Plant a comment anchored over line 2 (beta).
    ticket::comments::add_with(
        &mut resolved,
        &id,
        "desc",
        "L2-C1",
        "L2-C13",
        None,
        "about beta",
    )
    .expect("comment add");
    // Hand edit: insert a line ABOVE the anchor.
    let dir = owned_dir(&resolved, &id);
    edit_description(
        &dir,
        "alpha line one\nNEW INSERTED LINE\nbeta line two\ngamma line three\n",
    );

    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let note = &out.data["imports"][0];
    assert_eq!(note["reanchored"], 1, "the import re-anchored the comment");
    // The stored comment moved to line 3 and is not flagged drifted.
    let comments = resolved
        .store
        .ticket_comments_for_show(&id)
        .expect("comments");
    let comment = comments.first().expect("the planted comment");
    assert_eq!(comment.from_lc, "L3-C1", "anchor followed the edit");
    assert!(!comment.drifted, "re-anchored, not drifted");
    // And the markdown note line carries all three counts (GATE-2: the
    // segment is the same shape the TCK-0014 content summary freezes).
    assert!(
        out.markdown
            .contains("comments: 1 re-anchored (0 fuzzy), 0 drifted"),
        "{}",
        out.markdown
    );
    assert_eq!(note["reanchor_drifted"], 0, "{}", out.markdown);
}

/// GATE-2 hardening pin: an import whose description change could not
/// re-anchor a comment reports the drift — `0 re-anchored (0 fuzzy),
/// 1 drifted` in the note line and `reanchor_drifted: 1` in JSON (the
/// pre-hardening note omitted the drifted count entirely).
#[test]
fn import_note_reports_drifted_comments() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Drift import note");
    content_with(
        &mut resolved,
        &id,
        ContentTarget::Desc,
        ContentOp::Set,
        b"alpha line one\nbeta line two\ngamma line three\n".as_ref(),
        false,
    )
    .expect("desc");
    ticket::comments::add_with(
        &mut resolved,
        &id,
        "desc",
        "L2-C1",
        "L2-C13",
        None,
        "about beta",
    )
    .expect("comment add");
    // Hand edit: REPLACE the anchored line outright (no exact match, no
    // same-line-count fuzzy window scores >= 0.8) — the comment must drift.
    let dir = owned_dir(&resolved, &id);
    edit_description(
        &dir,
        "alpha line one\ncompletely rewritten line\n totally different tail\n",
    );

    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let note = &out.data["imports"][0];
    assert_eq!(note["reanchored"], 0, "{}", out.markdown);
    assert_eq!(note["reanchor_drifted"], 1, "{}", out.markdown);
    assert!(
        out.markdown
            .contains("comments: 0 re-anchored (0 fuzzy), 1 drifted"),
        "{}",
        out.markdown
    );
    let comments = resolved
        .store
        .ticket_comments_for_show(&id)
        .expect("comments");
    assert!(
        comments.first().expect("the planted comment").drifted,
        "the import drifted the comment"
    );
}

// --- adoption ------------------------------------------------------------------------

/// Hand-author a no-row directory (the cutover fixture shape).
fn hand_author_dir(
    resolved: &ResolvedProject,
    dir_name: &str,
    id: &str,
    title: &str,
    description: &str,
) -> PathBuf {
    let dir = resolved.task_dir.join(dir_name);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let ticket_md = format!(
        "---\nid: {id}\ntitle: {title}\nstatus: backlog\ntheme:\nrelease:\ncreated: \
         2026-08-20T10:00:00Z\nmodified: 2026-08-21T11:30:00Z\nclosed:\nrevision: \
         hand-authored\nblocks: []\nrelated: []\n---\n\n# Description\n\n{description}"
    );
    std::fs::write(dir.join("ticket.md"), ticket_md).expect("ticket.md");
    std::fs::write(dir.join("spec.md"), "# Hand spec\n").expect("spec.md");
    dir
}

#[test]
fn adoption_adopts_a_whole_hand_authored_backlog() {
    let sb = sandbox();
    let resolved = sb.resolved();
    // The cutover premise: NOTHING has a row — the entire backlog is
    // hand-authored directories (odd slugs included).
    hand_author_dir(
        &resolved,
        "TCK-0005-fifth_thing",
        "TCK-0005",
        "Fifth thing",
        "Hand-written description five.\n",
    );
    hand_author_dir(
        &resolved,
        "TCK-0042-forty_second",
        "TCK-0042",
        "Forty second",
        "Hand-written description forty two.\n",
    );

    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert_eq!(out.data["counts"]["clean"], 2);
    assert_eq!(out.data["extra"], serde_json::json!([]));
    assert!(!out.needs_attention_code(), "adoptions exit 0");
    let adoptions = out.data["adoptions"].as_array().unwrap().clone();
    assert_eq!(adoptions.len(), 2);
    assert_eq!(
        adoptions[0]["path"],
        "docs/tasks/TCK-0005-fifth_thing/ticket.md"
    );
    assert_eq!(adoptions[0]["id"], "TCK-0005");
    assert!(out
        .markdown
        .contains("  adopted:  1  docs/tasks/TCK-0005-fifth_thing/ticket.md"));

    // Rows exist with the FILE's identity (not now), searchable at once.
    let five = resolved.store.get_ticket("TCK-0005").unwrap().unwrap();
    assert_eq!(five.title, "Fifth thing");
    assert_eq!(five.status, "backlog");
    assert_eq!(five.created_at, "2026-08-20T10:00:00Z");
    assert_eq!(five.modified_at, "2026-08-21T11:30:00Z");
    assert_eq!(five.description, "Hand-written description five.\n");
    assert_eq!(five.spec, "# Hand spec\n");
    let hits = resolved
        .store
        .search_fts("forty", &["desc"])
        .expect("search");
    assert_eq!(hits.len(), 1, "adopted tickets are searchable immediately");
    // The one-time canonicalization: slugs renamed onto the canonical form
    // and the files re-rendered (revision recomputed, not trusted).
    assert!(owned_dir(&resolved, "TCK-0005")
        .file_name()
        .unwrap()
        .to_string_lossy()
        .ends_with("Fifth_Thing"));
    assert!(owned_dir(&resolved, "TCK-0042")
        .file_name()
        .unwrap()
        .to_string_lossy()
        .ends_with("Forty_Second"));
    let text = std::fs::read_to_string(owned_dir(&resolved, "TCK-0005").join("ticket.md"))
        .expect("ticket.md");
    // TCK-0129: neither volatile line survives the canonicalization.
    assert!(!text.contains("revision:"), "{text}");
    assert!(!text.contains("modified:"), "{text}");
    assert!(
        !text.contains("hand-authored"),
        "the lying revision is gone"
    );
    // Second run is clean (idempotent convergence).
    let out = sync_with(&resolved, false, false, false).expect("sync again");
    assert_eq!(out.data["counts"]["clean"], 2);
    assert_eq!(out.data["adoptions"].as_array().unwrap().len(), 0);
}

/// TCK-0128: adopting legacy-shaped directories (an unmigrated project, a
/// fresh clone of one) still works, and a new ticket afterwards takes a
/// fresh hash id — no number floor, and nothing adopted is ever reused.
/// The local `num` sequence keeps counting across the adoptions.
#[test]
fn adoption_keeps_the_counter_coherent_across_gaps() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    hand_author_dir(
        &resolved,
        "TCK-0005-five",
        "TCK-0005",
        "Five",
        "desc five\n",
    );
    hand_author_dir(
        &resolved,
        "TCK-0042-forty_two",
        "TCK-0042",
        "Forty two",
        "desc forty two\n",
    );
    sync_with(&resolved, false, false, false).expect("sync adopts");
    let id = new_ticket(&mut resolved, "Post adoption");
    assert!(ticket::ids::is_hash_id("TCK", &id), "{id}");
    hand_author_dir(
        &resolved,
        "TCK-0007-seven",
        "TCK-0007",
        "Seven",
        "desc seven\n",
    );
    sync_with(&resolved, false, false, false).expect("sync adopts 7");
    let next = new_ticket(&mut resolved, "Past the floor");
    assert!(ticket::ids::is_hash_id("TCK", &next), "{next}");
    assert_ne!(next, id);
    let nums: Vec<i64> = [
        "TCK-0005",
        "TCK-0042",
        id.as_str(),
        "TCK-0007",
        next.as_str(),
    ]
    .iter()
    .map(|id| resolved.store.get_ticket(id).unwrap().unwrap().num)
    .collect();
    let mut sorted = nums.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), 5, "local nums never repeat: {nums:?}");
    assert_eq!(
        nums[2..],
        [3, 4, 5],
        "the local sequence keeps counting in insertion order: {nums:?}"
    );
}

// --- TCK-0128: hash-id directories and the `was:` line ------------------------------

/// A hand-authored hash-id directory adopts (the fresh-clone shape after
/// the migration).
#[test]
fn adoption_takes_a_hash_id_directory() {
    let sb = sandbox();
    let resolved = sb.resolved();
    hand_author_dir(&resolved, "TCK-k3v9-hashed", "TCK-k3v9", "Hashed", "desc\n");
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(
        out.data["adoptions"].as_array().unwrap().len(),
        1,
        "{}",
        out.markdown
    );
    let ticket = resolved
        .store
        .get_ticket("TCK-k3v9")
        .unwrap()
        .expect("adopted");
    assert_eq!(ticket.title, "Hashed");
    assert_eq!(ticket.was, None);
    assert!(resolved.task_dir.join("TCK-k3v9-Hashed").is_dir());
    assert!(!out.needs_attention_code());
}

/// Write a `was:` line right after `id:` of a hand-authored ticket.md.
fn add_was(dir: &std::path::Path, was: &str) {
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    let (first, rest) = text.split_once("\ntitle:").unwrap();
    std::fs::write(
        dir.join("ticket.md"),
        format!("{first}\nwas: {was}\ntitle:{rest}"),
    )
    .unwrap();
}

/// Adopting a migrated ticket (a fresh clone): the `was:` line becomes an
/// alias row — the legacy id then resolves to the ticket on every surface
/// — and the regeneration keeps the line.
#[test]
fn adoption_records_the_was_line_as_an_alias() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let dir = hand_author_dir(
        &resolved,
        "TCK-k3v9-migrated",
        "TCK-k3v9",
        "Migrated",
        "d\n",
    );
    add_was(&dir, "TCK-0004");
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(
        out.data["adoptions"].as_array().unwrap().len(),
        1,
        "{}",
        out.markdown
    );
    assert_eq!(
        resolved.store.alias_target("TCK-0004").unwrap().as_deref(),
        Some("TCK-k3v9")
    );
    assert_eq!(
        resolved.store.resolve_ticket_id("tck-0004").unwrap(),
        "TCK-k3v9"
    );
    let ticket = resolved.store.get_ticket("TCK-k3v9").unwrap().unwrap();
    assert_eq!(ticket.was.as_deref(), Some("TCK-0004"));
    let text =
        std::fs::read_to_string(resolved.task_dir.join("TCK-k3v9-Migrated/ticket.md")).unwrap();
    assert!(
        text.starts_with("---\nid: TCK-k3v9\nwas: TCK-0004\n\ntitle: Migrated\n"),
        "{text}"
    );
    // The legacy id works through a core.
    let shown = ticket::task::show_with(&mut resolved, "TCK-0004").expect("show by alias");
    assert_eq!(shown.data["ticket"]["id"], "TCK-k3v9");
    assert!(!out.needs_attention_code());
}

/// `was:` must name a legacy id of THIS project.
#[test]
fn adoption_refuses_a_was_line_that_is_not_legacy_shaped() {
    let sb = sandbox();
    let resolved = sb.resolved();
    for (name, id, was) in [
        ("TCK-k3v9-a", "TCK-k3v9", "TCK-m2x7"),
        ("TCK-q8r4-b", "TCK-q8r4", "KITE-0004"),
    ] {
        let dir = hand_author_dir(&resolved, name, id, "Bad was", "d\n");
        add_was(&dir, was);
    }
    let out = sync_with(&resolved, false, false, false).expect("sync");
    let conflicts = out.data["conflicts"].as_array().unwrap().clone();
    assert_eq!(conflicts.len(), 2, "{}", out.markdown);
    for conflict in &conflicts {
        assert!(
            conflict["reason"]
                .as_str()
                .unwrap()
                .contains("is not a legacy TCK id"),
            "{conflict}"
        );
    }
    assert!(resolved.store.get_ticket("TCK-k3v9").unwrap().is_none());
    for was in ["TCK-m2x7", "KITE-0004"] {
        assert!(resolved.store.alias_target(was).unwrap().is_none(), "{was}");
    }
}

/// `was:` already aliased to another ticket → conflict, nothing adopted.
#[test]
fn adoption_refuses_a_was_line_aliased_elsewhere() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let live = new_ticket(&mut resolved, "Already migrated");
    resolved.store.record_alias("TCK-0004", &live).unwrap();
    let dir = hand_author_dir(&resolved, "TCK-k3v9-dup", "TCK-k3v9", "Dup", "d\n");
    add_was(&dir, "TCK-0004");
    let before = std::fs::read(dir.join("ticket.md")).unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    let conflicts = out.data["conflicts"].as_array().unwrap().clone();
    assert_eq!(conflicts.len(), 1, "{}", out.markdown);
    let reason = conflicts[0]["reason"].as_str().unwrap();
    assert!(reason.contains("already the alias of"), "{reason}");
    assert!(reason.contains(&live), "{reason}");
    assert!(resolved.store.get_ticket("TCK-k3v9").unwrap().is_none());
    assert_eq!(std::fs::read(dir.join("ticket.md")).unwrap(), before);
}

/// A legacy-shaped directory whose id is already an alias predates the
/// migration (an unmigrated branch merged later): conflict whose hint says
/// to copy edits into the migrated ticket and delete the directory (TCK-47ms:
/// no longer `ticket migrate ids`), files preserved, never adopted.
#[test]
fn adoption_refuses_a_pre_migration_directory_of_a_migrated_ticket() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let live = new_ticket(&mut resolved, "Migrated one");
    resolved.store.record_alias("TCK-0042", &live).unwrap();
    let dir = hand_author_dir(&resolved, "TCK-0042-old", "TCK-0042", "Old", "d\n");
    let before = std::fs::read(dir.join("ticket.md")).unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    let conflicts = out.data["conflicts"].as_array().unwrap().clone();
    assert_eq!(conflicts.len(), 1, "{}", out.markdown);
    let reason = conflicts[0]["reason"].as_str().unwrap();
    assert!(
        reason.contains(&format!("TCK-0042 was migrated to {live}")),
        "{reason}"
    );
    assert!(reason.contains("predates the id migration"), "{reason}");
    assert!(reason.contains("delete this directory"), "{reason}");
    assert!(!reason.contains("ticket migrate"), "{reason}");
    assert!(resolved.store.get_ticket("TCK-0042").unwrap().is_none());
    assert_eq!(std::fs::read(dir.join("ticket.md")).unwrap(), before);
    assert!(out.needs_attention_code());
}

/// The `was:` line is DB-owned: a hand edit (or removal) of it imports
/// nothing — the alias stays — and the regeneration restores the line.
#[test]
fn hand_edits_of_the_was_line_are_ignored_and_restored() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Was owner");
    resolved.store.record_alias("TCK-0007", &id).unwrap();
    // Any write regenerates the file with the line.
    move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    let dir = owned_dir(&resolved, &id);
    let canonical = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(canonical.contains("\nwas: TCK-0007\n"), "{canonical}");

    for edited in [
        canonical.replace("was: TCK-0007\n", "was: TCK-0008\n"),
        canonical.replace("was: TCK-0007\n", ""),
    ] {
        std::fs::write(dir.join("ticket.md"), &edited).unwrap();
        let out = sync_with(&resolved, false, false, false).expect("sync");
        assert!(!out.needs_attention_code(), "{}", out.markdown);
        assert_eq!(
            resolved.store.alias_target("TCK-0007").unwrap().as_deref(),
            Some(id.as_str())
        );
        assert!(resolved.store.alias_target("TCK-0008").unwrap().is_none());
        let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
        assert!(text.contains("\nwas: TCK-0007\n"), "restored: {text}");
    }
}

#[test]
fn adoption_invalid_anything_is_a_conflict_files_preserved() {
    let sb = sandbox();
    let resolved = sb.resolved();
    // Control-char title (parses as quoted YAML; the boundary rejects it).
    let dir = hand_author_dir(
        &resolved,
        "TCK-0003-ctrl",
        "TCK-0003",
        "ctrl \u{1} title",
        "desc\n",
    );
    let ctrl_before = std::fs::read(dir.join("ticket.md")).unwrap();
    // Unknown theme (the cutover runbook gotcha: themes must pre-exist).
    let dir2 = hand_author_dir(
        &resolved,
        "TCK-0004-theme",
        "TCK-0004",
        "Themeless",
        "desc\n",
    );
    let text = std::fs::read_to_string(dir2.join("ticket.md")).unwrap();
    std::fs::write(
        dir2.join("ticket.md"),
        text.replace("theme:\n", "theme: missing-theme\n"),
    )
    .unwrap();
    let theme_before = std::fs::read(dir2.join("ticket.md")).unwrap();
    // A foreign id shape: this project is TCK, not OTHER.
    let dir3 = hand_author_dir(
        &resolved,
        "OTHER-0009-nine",
        "OTHER-0009",
        "Foreign",
        "desc\n",
    );
    let foreign_before = std::fs::read(dir3.join("ticket.md")).unwrap();
    // A bad timestamp.
    let dir4 = hand_author_dir(
        &resolved,
        "TCK-0010-dates",
        "TCK-0010",
        "Bad dates",
        "desc\n",
    );
    let text = std::fs::read_to_string(dir4.join("ticket.md")).unwrap();
    std::fs::write(
        dir4.join("ticket.md"),
        text.replace("created: 2026-08-20T10:00:00Z", "created: 20/08/2026"),
    )
    .unwrap();

    let out = sync_with(&resolved, false, false, false).expect("sync");
    let conflicts = out.data["conflicts"].as_array().unwrap().clone();
    assert_eq!(conflicts.len(), 4, "{}", out.markdown);
    let reason_of = |dir: &str| {
        conflicts
            .iter()
            .find(|c| c["path"].as_str().unwrap().contains(dir))
            .unwrap_or_else(|| panic!("no conflict for {dir}: {conflicts:?}"))["reason"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let reason = reason_of("TCK-0003-ctrl");
    assert!(reason.contains("control character"), "{reason}");
    let reason = reason_of("TCK-0004-theme");
    assert!(reason.contains("unknown theme"), "{reason}");
    let reason = reason_of("OTHER-0009-nine");
    assert!(
        reason.contains("does not belong to project TCK"),
        "{reason}"
    );
    let reason = reason_of("TCK-0010-dates");
    assert!(reason.contains("canonical format"), "{reason}");
    // No rows were created and every file kept its bytes.
    assert_eq!(
        resolved
            .store
            .list_tickets(&TicketFilter::default())
            .unwrap()
            .len(),
        0
    );
    assert_eq!(std::fs::read(dir.join("ticket.md")).unwrap(), ctrl_before);
    assert_eq!(std::fs::read(dir2.join("ticket.md")).unwrap(), theme_before);
    assert_eq!(
        std::fs::read(dir3.join("ticket.md")).unwrap(),
        foreign_before
    );
    assert!(out.needs_attention_code());
}

/// A hand-authored dir whose frontmatter id disagrees with the directory
/// id conflicts (the moved-file catch at the adoption boundary).
#[test]
fn adoption_id_dir_mismatch_conflicts() {
    let sb = sandbox();
    let resolved = sb.resolved();
    let dir = hand_author_dir(&resolved, "TCK-0002-two", "TCK-0002", "Two", "desc\n");
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    std::fs::write(
        dir.join("ticket.md"),
        text.replace("id: TCK-0002", "id: TCK-0003"),
    )
    .unwrap();
    let before = std::fs::read(dir.join("ticket.md")).unwrap();
    let out = sync_with(&resolved, false, false, false).expect("sync");
    let conflicts = out.data["conflicts"].as_array().unwrap().clone();
    assert_eq!(conflicts.len(), 1, "{}", out.markdown);
    assert!(
        conflicts[0]["reason"]
            .as_str()
            .unwrap()
            .contains("does not match its directory id"),
        "{}",
        conflicts[0]["reason"]
    );
    assert_eq!(std::fs::read(dir.join("ticket.md")).unwrap(), before);
}

/// Directories without a ticket.md stay extra (never adopted, never
/// touched); adoption requires the file.
#[test]
fn adoption_requires_a_ticket_md() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    new_ticket(&mut resolved, "Live ticket");
    std::fs::create_dir_all(resolved.task_dir.join("TCK-9999-Empty")).expect("empty dir");
    let out = sync_with(&resolved, false, false, false).expect("sync");
    assert_eq!(out.data["adoptions"].as_array().unwrap().len(), 0);
    assert_eq!(
        out.data["extra"],
        serde_json::json!(["docs/tasks/TCK-9999-Empty"])
    );
    assert!(out.needs_attention_code());
}

// --- helpers -------------------------------------------------------------------------

fn ticket_patch_title(title: &str) -> ticket::store::TicketPatch {
    ticket::store::TicketPatch {
        title: Some(title.to_string()),
        ..ticket::store::TicketPatch::default()
    }
}
