//! TCK-0010 mirror tests (lib level): golden renders for the three files,
//! the mutation-parity acceptance invariant (after any mutation the mirror
//! files equal a fresh render of DB state, byte-for-byte), the slug rules,
//! rename semantics (non-git path here; the git path is driven through the
//! binary in `mirror_cli.rs`), collision disambiguation, the
//! missing-old-directory edge, `mirror_state` bookkeeping across
//! writes/renames/purge, and the no-mirror-writes-for-project-ops audit.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection};
use tempfile::{tempdir, TempDir};

use ticket::hashes::{file_hash, recompute_hashes};
use ticket::mirror::{
    purge_ticket, regenerate_ticket, render_questions_md, render_spec_md, render_ticket_md,
    slug_for,
};
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::{ContentTarget, LinkKind};
use ticket::task::{
    content_with, delete_with, link_with, move_with, new_with, restore_with, update_with,
    ContentOp, LinkAction,
};

/// A tempdir-backed project (registry + home), resolved fresh per call.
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

fn patch(json: &str, resolved: &mut ResolvedProject, id: &str) {
    update_with(resolved, id, json.as_bytes()).expect("update");
}

/// Rewrite one ticket's timestamps with fixed literals and recompute the
/// revision through the standard helper (the tests/common/mod.rs
/// convention) so golden renders are byte-stable.
fn fix_timestamps(
    conn: &Connection,
    id: &str,
    created: &str,
    modified: &str,
    closed: Option<&str>,
) {
    let mut ticket = resolved_ticket(conn, id);
    ticket.created_at = created.to_string();
    ticket.modified_at = modified.to_string();
    ticket.closed_at = closed.map(str::to_string);
    ticket.status_changed_at = closed.unwrap_or(modified).to_string();
    // TCK-0118: the history's stamps are real `now`s too — pin them: the
    // creation entry at `created`, every later move at the status stamp.
    let stamp = ticket.status_changed_at.clone();
    for (index, entry) in ticket.status_history.iter_mut().enumerate() {
        entry.at = if index == 0 {
            ticket.created_at.clone()
        } else {
            stamp.clone()
        };
    }
    recompute_hashes(&mut ticket);
    conn.execute(
        "UPDATE tickets SET created_at = ?1, modified_at = ?2, closed_at = ?3, desc_hash = ?4, \
         spec_hash = ?5, revision = ?6, status_changed_at = ?8, status_history = ?9 WHERE id = ?7",
        params![
            ticket.created_at,
            ticket.modified_at,
            ticket.closed_at,
            ticket.desc_hash,
            ticket.spec_hash,
            ticket.revision,
            id,
            ticket.status_changed_at,
            ticket::model::encode_status_history(&ticket.status_history)
        ],
    )
    .expect("timestamp fix");
}

/// Read one ticket straight off the connection (raw row → model, for
/// fixtures that bypass the store API).
fn resolved_ticket(conn: &Connection, id: &str) -> ticket::model::Ticket {
    conn.query_row(
        "SELECT id, num, title, status, theme, release, created_at, modified_at, closed_at, \
         desc_hash, spec_hash, revision, description, spec, deleted_at, card_rank, \
         status_changed_at, status_history FROM tickets WHERE id = ?1",
        params![id],
        |row| {
            Ok(ticket::model::Ticket {
                id: row.get(0)?,
                was: None,
                num: row.get(1)?,
                title: row.get(2)?,
                status: row.get(3)?,
                theme: row.get(4)?,
                release: row.get(5)?,
                card_rank: row.get(15)?,
                created_at: row.get(6)?,
                modified_at: row.get(7)?,
                closed_at: row.get(8)?,
                status_changed_at: row.get(16)?,
                status_history: ticket::model::decode_status_history(
                    row.get::<_, Option<String>>(17)?.as_deref(),
                ),
                desc_hash: row.get(9)?,
                spec_hash: row.get(10)?,
                revision: row.get(11)?,
                description: row.get(12)?,
                spec: row.get(13)?,
                deleted_at: row.get(14)?,
                assignee: None,
            })
        },
    )
    .expect("ticket row")
}

/// The task dir relative to the project root, forward-slashed (the
/// `mirror_state.path` form).
fn rel_task_dir(resolved: &ResolvedProject) -> String {
    resolved
        .task_dir
        .strip_prefix(&resolved.root)
        .expect("task dir inside root")
        .iter()
        .map(|component| component.to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// The single `<id>-*` directory under the task dir (fails on 0 or >1 —
/// the parity invariant demands exactly one).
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
    assert_eq!(
        names.len(),
        1,
        "expected exactly one mirror directory for {id}, found {names:?}"
    );
    resolved.task_dir.join(&names[0])
}

/// The ticket's directory per `mirror_state` (the authoritative record —
/// used where a foreign `<id>-*` occupant also exists, e.g. the collision
/// test: all three rows must name one and the same parent directory).
fn state_owned_dir(resolved: &ResolvedProject, id: &str) -> PathBuf {
    let prefix = format!("{}/{id}-", rel_task_dir(resolved));
    let paths: Vec<String> = resolved
        .store
        .mirror_states()
        .expect("states")
        .into_iter()
        .map(|row| row.path)
        .filter(|path| path.starts_with(&prefix))
        .collect();
    // ticket.md, spec.md, questions.md + history.log (TCK-0130).
    assert_eq!(paths.len(), 4, "four rows under one directory: {paths:?}");
    let dir = paths[0].rsplit_once('/').expect("dir/file").0;
    for path in &paths {
        assert_eq!(path.rsplit_once('/').expect("dir/file").0, dir);
    }
    resolved.root.join(dir)
}

/// THE acceptance invariant: the mirror files on disk equal a fresh render
/// of the database state byte-for-byte, and the `mirror_state` rows for
/// them are exact (path, full-64 hash, generated_at format, ticket
/// revision) with no stray rows for the id.
fn assert_mirror_matches_db(resolved: &ResolvedProject, id: &str) {
    let ticket = resolved
        .store
        .get_ticket(id)
        .expect("read ticket")
        .expect("ticket row");
    let links = resolved.store.ticket_links(id).expect("links");
    let questions = resolved
        .store
        .list_questions(id, &ticket::store::QuestionFilter::default())
        .expect("questions");
    let dir = owned_dir(resolved, id);

    let on_disk = |name: &str| std::fs::read(dir.join(name)).expect("mirror file");
    assert_eq!(
        on_disk("ticket.md"),
        render_ticket_md(&ticket, &links.blocks, &links.related).as_bytes(),
        "ticket.md must equal a fresh render of DB state"
    );
    assert_eq!(
        on_disk("spec.md"),
        render_spec_md(&ticket).as_bytes(),
        "spec.md must equal the stored spec bytes verbatim"
    );
    assert_eq!(
        on_disk("questions.md"),
        render_questions_md(&ticket.id, &questions).as_bytes(),
        "questions.md must equal the generated questions view"
    );

    // TCK-0130: the history log, while the history is non-empty.
    let with_log = !ticket.status_history.is_empty();
    if with_log {
        assert_eq!(
            on_disk("history.log"),
            ticket::mirror::render_history_log(&ticket).as_bytes(),
            "history.log must equal the rendered status history"
        );
    } else {
        assert!(
            !dir.join("history.log").exists(),
            "no log for an empty history"
        );
    }

    // Bookkeeping: exactly one row per file for this ticket, under the
    // on-disk directory, hashing the exact bytes, stamped with the current
    // revision.
    let rel_dir = dir
        .strip_prefix(&resolved.root)
        .expect("dir inside root")
        .to_string_lossy()
        .replace('\\', "/");
    let states = resolved.store.mirror_states().expect("mirror states");
    let owned: Vec<_> = states
        .iter()
        .filter(|row| row.path.starts_with(&format!("{}/", rel_dir)))
        .collect();
    let names: &[&str] = if with_log {
        &["ticket.md", "spec.md", "questions.md", "history.log"]
    } else {
        &["ticket.md", "spec.md", "questions.md"]
    };
    assert_eq!(
        owned.len(),
        names.len(),
        "one mirror_state row per file: {:?}",
        states
    );
    for name in names {
        let rel_path = format!("{rel_dir}/{name}");
        let row = states
            .iter()
            .find(|row| row.path == rel_path)
            .unwrap_or_else(|| panic!("missing mirror_state row for {rel_path}"));
        assert_eq!(row.hash.len(), 64, "full 64-hex file hash");
        assert_eq!(row.hash, file_hash(&on_disk(name)), "hash of {rel_path}");
        assert_eq!(
            row.ticket_revision, ticket.revision,
            "revision of {rel_path}"
        );
        assert_eq!(row.generated_at.len(), "2026-08-24T18:00:00Z".len());
        assert!(row.generated_at.ends_with('Z'), "canonical timestamp");
    }
    // No rows stranded under any other directory of this id.
    let id_prefix = format!("{}/{id}-", rel_task_dir(resolved));
    for row in &states {
        if row.path.starts_with(&id_prefix) {
            assert!(
                row.path.starts_with(&format!("{rel_dir}/")),
                "stray mirror_state row {} (dir is {rel_dir})",
                row.path
            );
        }
    }
}

// --- golden renders ----------------------------------------------------------------

#[test]
fn golden_ticket_md_full_fields_matches_spec_5_2_bytes() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Implement the smurf in the zorglub");
    patch(
        r#"{"status":"doing","theme":"mirror-sync","release":2}"#,
        &mut resolved,
        &id,
    );
    resolved
        .store
        .set_ticket_content(
            &id,
            ContentTarget::Desc,
            "The zorglub needs a smurf because …\n",
        )
        .expect("desc");
    // A second ticket to carry the links.
    let other = new_ticket(&mut resolved, "Zorglub calibration");
    let other2 = new_ticket(&mut resolved, "Ancillary smurfing");
    resolved
        .store
        .link_add(&id, LinkKind::Blocks, &other)
        .expect("blocks");
    resolved
        .store
        .link_add(&id, LinkKind::Related, &other2)
        .expect("related");
    // Close it so `closed:` carries a value, then freeze time.
    move_with(&mut resolved, &id, TicketStatus::Done).expect("move");
    let conn = resolved.store.conn();
    fix_timestamps(
        conn,
        &id,
        "2026-08-24T10:00:00Z",
        "2026-08-24T12:30:00Z",
        Some("2026-08-24T12:30:00Z"),
    );
    regenerate_ticket(&resolved, &id).expect("regen");

    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    let expected = format!(
        "---\n\
         id: {id}\n\
         \n\
         title: Implement the smurf in the zorglub\n\
         \n\
         status: done\n\
         closed: 2026-08-24T12:30:00Z\n\
         status_changed: 2026-08-24T12:30:00Z\n\
         \n\
         theme: mirror-sync\n\
         \n\
         release: 2\n\
         \n\
         created: 2026-08-24T10:00:00Z\n\
         \n\
         blocks: [{other}]\n\
         \n\
         related: [{other2}]\n\
         \n\
         parent:\n\
         \n\
         rank:\n\
         ---\n\
         \n\
         # Description\n\
         \n\
         The zorglub needs a smurf because …\n",
        id = ticket.id,
        other = other,
        other2 = other2,
    );
    let dir = owned_dir(&resolved, &id);
    assert_eq!(
        dir.file_name().unwrap().to_string_lossy(),
        format!("{id}-Implement_The_Smurf_In_The_Zorglub")
    );
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        expected.as_bytes(),
        "ticket.md must match SPEC §5.2's example byte-for-byte (field order, flow lists, \
         filled closed:)"
    );
    // TCK-0130: the history sits beside it, one token per line.
    assert_eq!(
        std::fs::read_to_string(dir.join("history.log")).unwrap(),
        "todo@2026-08-24T10:00:00Z\ndoing@2026-08-24T12:30:00Z\ndone@2026-08-24T12:30:00Z\n"
    );
}

#[test]
fn golden_ticket_md_empty_optionals_render_bare_fields() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Empty optional ticket");
    fix_timestamps(
        resolved.store.conn(),
        &id,
        "2026-08-24T10:00:00Z",
        "2026-08-24T10:00:00Z",
        None,
    );
    regenerate_ticket(&resolved, &id).expect("regen");
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    let expected = format!(
        "---\n\
         id: {id}\n\
         \n\
         title: Empty optional ticket\n\
         \n\
         status: todo\n\
         closed:\n\
         status_changed: 2026-08-24T10:00:00Z\n\
         \n\
         theme:\n\
         \n\
         release:\n\
         \n\
         created: 2026-08-24T10:00:00Z\n\
         \n\
         blocks: []\n\
         \n\
         related: []\n\
         \n\
         parent:\n\
         \n\
         rank: 65536\n\
         ---\n\
         \n\
         # Description\n",
        id = ticket.id,
    );
    let dir = owned_dir(&resolved, &id);
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        expected.as_bytes(),
        "optional fields render bare (the example's `closed:` null style), empty lists flow-empty; \
         an empty description ends at the heading (TCK-0040: the separator blank alone would be \
         a blank line at EOF)"
    );
}

#[test]
fn golden_ticket_md_tombstone_keeps_dir_and_adds_deleted() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Doomed ticket");
    delete_with(&mut resolved, &id, false, false, false, &mut || {
        Ok(String::new())
    })
    .expect("soft delete");
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    assert!(ticket.deleted_at.is_some());
    let dir = owned_dir(&resolved, &id); // soft delete keeps the directory
    let text = String::from_utf8(std::fs::read(dir.join("ticket.md")).unwrap()).unwrap();
    assert!(
        text.contains(&format!(
            "deleted: {}\n",
            ticket.deleted_at.as_deref().unwrap()
        )),
        "tombstone frontmatter carries deleted: {text}"
    );
    // And restore drops the line again.
    restore_with(&mut resolved, &id).expect("restore");
    let text =
        String::from_utf8(std::fs::read(owned_dir(&resolved, &id).join("ticket.md")).unwrap())
            .unwrap();
    assert!(
        !text.contains("deleted:"),
        "restored ticket has no deleted line"
    );
    assert_mirror_matches_db(&resolved, &id);
}

#[test]
fn golden_spec_md_is_the_stored_bytes_verbatim() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Spec carrier");
    let spec = "# Plan\n\nStep one.\nStep two.\n";
    resolved
        .store
        .set_ticket_content(&id, ContentTarget::Spec, spec)
        .expect("spec set");
    regenerate_ticket(&resolved, &id).expect("regen");
    let dir = owned_dir(&resolved, &id);
    assert_eq!(
        std::fs::read(dir.join("spec.md")).unwrap(),
        spec.as_bytes(),
        "spec.md is spec-get bytes: no frontmatter, no injected heading"
    );
    // The empty spec renders as an empty file (canonical empty document).
    let empty_id = new_ticket(&mut resolved, "No spec yet");
    regenerate_ticket(&resolved, &empty_id).expect("regen");
    let empty = std::fs::read(owned_dir(&resolved, &empty_id).join("spec.md")).unwrap();
    assert!(empty.is_empty(), "empty spec → empty spec.md");
}

#[test]
fn golden_questions_md_is_the_generated_header_and_none() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Questionless");
    regenerate_ticket(&resolved, &id).expect("regen");
    let bytes = std::fs::read(owned_dir(&resolved, &id).join("questions.md")).unwrap();
    assert_eq!(
        bytes,
        render_questions_md(&id, &[]).as_bytes(),
        "no-questions questions.md (Q-034): header comment, heading, _None._ — \
         byte-identical to the pre-TCK-0015 placeholder"
    );
    assert_eq!(
        bytes, b"<!-- generated by ticket; edits are not imported -->\n\n# Questions\n\n_None._\n",
        "the placeholder bytes stay frozen (existing mirrors never churn)"
    );
}

#[test]
fn yaml_quoting_fires_only_for_ambiguous_titles() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    // A title with `: ` would be ambiguous as a plain YAML scalar; the
    // renderer single-quotes it so TCK-0017's importer can round-trip.
    let id = new_ticket(&mut resolved, "Fix: the zorglub, or not?");
    let dir = owned_dir(&resolved, &id);
    let text = String::from_utf8(std::fs::read(dir.join("ticket.md")).unwrap()).unwrap();
    assert!(
        text.contains("title: 'Fix: the zorglub, or not?'\n"),
        "colon+space titles are quoted: {text}"
    );
    // Slug lost the punctuation: Fix_The_Zorglub_Or_Not.
    assert!(dir
        .file_name()
        .unwrap()
        .to_string_lossy()
        .ends_with("Fix_The_Zorglub_Or_Not"));
}

/// The `title:` line a render produces for `title` (the quoting matrix is
/// asserted through the real renderer — `yaml_scalar` is not exported).
fn title_line(title: &str, base: &ticket::model::Ticket) -> String {
    let mut ticket = base.clone();
    ticket.title = title.to_string();
    let line = render_ticket_md(&ticket, &[], &[])
        .lines()
        .find(|line| line.starts_with("title: "))
        .expect("title line")
        .to_string();
    line
}

#[test]
fn yaml_quoting_matrix_keeps_safe_titles_plain_and_quotes_typed_shapes() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Quoting matrix carrier");
    let base = resolved.store.get_ticket(&id).unwrap().unwrap();
    // Byte stability: everything the SPEC §5.2 example and existing goldens
    // render stays PLAIN (canonical timestamps included).
    for plain in [
        "Implement the smurf in the zorglub",
        "Ticket CRUD IDs and lifecycle",
        "07:30:15Z",
        "2026-08-24",
        "cli-ux",
        "42 numbers 4 life",
    ] {
        assert_eq!(title_line(plain, &base), format!("title: {plain}"));
    }
    // Every ambiguous or typed-scalar shape single-quotes (with `''`
    // escaping): `": "` interiors, YAML numbers (decimal, radix-prefixed,
    // legacy octal, underscored, sexagesimal, floats/exponents), booleans
    // (1.1 family incl. y/n), null words.
    for quoted in [
        "Fix: bug",
        "a: b",
        "key: value: more",
        "123",
        "1.5",
        "1e5",
        "1.5E-3",
        "0x1A",
        "0755",
        "1_000",
        "07:30",
        "true",
        "false",
        "on",
        "off",
        "yes",
        "No",
        "y",
        "null",
        "Null",
        "~",
        "",
        "trailing:",
    ] {
        let expected = format!("title: '{}'", quoted.replace('\'', "''"));
        let actual = title_line(quoted, &base);
        assert_eq!(actual, expected, "typed/ambiguous shape must quote");
    }
}

/// The frontmatter block between the `---` markers of a rendered
/// ticket.md (what a YAML importer would parse).
fn frontmatter_block(md: &str) -> &str {
    let after_open = md.strip_prefix("---\n").expect("opens with ---");
    let end = after_open.find("\n---\n").expect("closes with ---");
    &after_open[..end]
}

/// REAL-parser round-trip over an adversarial title corpus (verifier
/// finding 2): whatever the renderer writes must parse as VALID YAML whose
/// `title` field is the exact same STRING — never a syntax error, never an
/// Integer/Bool/Float/Nil. serde_yaml here is the dev-dependency standing
/// in for TCK-0017's importer (same crate family); ruby psych agreement is
/// re-verified manually in the journal evidence.
#[test]
fn adversarial_titles_round_trip_through_a_real_yaml_parser() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Corpus carrier");
    let base = resolved.store.get_ticket(&id).unwrap().unwrap();
    let corpus = [
        "Fix: bug",
        "a: b",
        "key: value: more",
        "123",
        "true",
        "on",
        "1.5",
        "null",
        "~",
        "0x1A",
        "0755",
        ".inf",
        ".nan",
        "yes",
        "No",
        "07:30",
        "2026-08-24",
        "1_000",
        "1e5",
        "12:34:56",
        "-",
        "?",
        ":",
        "*star",
        "&anchor",
        "[bracket]",
        "{brace}",
        "#hash",
        " leading",
        "trailing ",
        "trailing:",
        "don't",
        "it's a 'quoted' word",
        "multi word ünïcode title",
        "café latte",
        "y",
        "n",
        "False",
        "NULL",
        "",
    ];
    for title in corpus {
        let mut ticket = base.clone();
        ticket.title = title.to_string();
        let md = render_ticket_md(&ticket, &[], &[]);
        let frontmatter = frontmatter_block(&md);
        let parsed: serde_yaml::Value = serde_yaml::from_str(frontmatter).unwrap_or_else(|err| {
            panic!("frontmatter for title {title:?} is not valid YAML: {err}\n{frontmatter}")
        });
        assert_eq!(
            parsed.get("title"),
            Some(&serde_yaml::Value::String(title.to_string())),
            "title {title:?} must parse back as the exact same string:\n{frontmatter}"
        );
    }
}

// --- mutation parity (acceptance invariant) ------------------------------------------

#[test]
fn after_every_mutation_mirror_files_match_a_fresh_render() {
    let sb = sandbox();
    let mut resolved = sb.resolved();

    // new
    let a = new_ticket(&mut resolved, "Alpha ticket");
    let b = new_ticket(&mut resolved, "Beta ticket");
    assert_mirror_matches_db(&resolved, &a);
    assert_mirror_matches_db(&resolved, &b);

    // update (metadata, incl. a title change that renames the directory)
    patch(
        r#"{"title":"Alpha ticket retitled","theme":"cli","release":3}"#,
        &mut resolved,
        &a,
    );
    assert!(owned_dir(&resolved, &a)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .ends_with("Alpha_Ticket_Retitled"));
    assert_mirror_matches_db(&resolved, &a);

    // move (status transition, closed_at appears)
    move_with(&mut resolved, &a, TicketStatus::Doing).expect("move");
    assert_mirror_matches_db(&resolved, &a);

    // desc set / spec set / spec append
    content_with(
        &mut resolved,
        &a,
        ContentTarget::Desc,
        ContentOp::Set,
        b"Alpha description.\n".as_ref(),
        false,
    )
    .expect("desc set");
    assert_mirror_matches_db(&resolved, &a);
    content_with(
        &mut resolved,
        &a,
        ContentTarget::Spec,
        ContentOp::Set,
        b"# Alpha plan\n".as_ref(),
        false,
    )
    .expect("spec set");
    content_with(
        &mut resolved,
        &a,
        ContentTarget::Spec,
        ContentOp::Append,
        b"More plan.\n".as_ref(),
        false,
    )
    .expect("spec append");
    assert_mirror_matches_db(&resolved, &a);

    // link add: blocks shows on the blocker; related shows on BOTH endpoints
    link_with(&mut resolved, &a, LinkAction::Add, LinkKind::Blocks, &b).expect("blocks add");
    assert_mirror_matches_db(&resolved, &a);
    assert_mirror_matches_db(&resolved, &b);
    let a_text = frontmatter_text(&resolved, &a);
    assert!(a_text.contains(&format!("blocks: [{b}]")), "{a_text}");
    link_with(&mut resolved, &a, LinkAction::Add, LinkKind::Related, &b).expect("related add");
    assert_mirror_matches_db(&resolved, &a);
    assert_mirror_matches_db(&resolved, &b);
    let a_text = frontmatter_text(&resolved, &a);
    let b_text = frontmatter_text(&resolved, &b);
    assert!(a_text.contains(&format!("related: [{b}]")), "{a_text}");
    assert!(b_text.contains(&format!("related: [{a}]")), "{b_text}");

    // link remove — both endpoints again
    link_with(&mut resolved, &a, LinkAction::Remove, LinkKind::Blocks, &b).expect("blocks remove");
    link_with(&mut resolved, &a, LinkAction::Remove, LinkKind::Related, &b)
        .expect("related remove");
    assert_mirror_matches_db(&resolved, &a);
    assert_mirror_matches_db(&resolved, &b);
    assert!(frontmatter_text(&resolved, &a).contains("blocks: []"));

    // delete / restore — tombstone state reaches the frontmatter
    delete_with(&mut resolved, &b, false, false, false, &mut || {
        Ok(String::new())
    })
    .expect("delete");
    assert_mirror_matches_db(&resolved, &b);
    restore_with(&mut resolved, &b).expect("restore");
    assert_mirror_matches_db(&resolved, &b);
}

fn frontmatter_text(resolved: &ResolvedProject, id: &str) -> String {
    String::from_utf8(std::fs::read(owned_dir(resolved, id).join("ticket.md")).expect("ticket.md"))
        .expect("utf8")
}

// --- slug ----------------------------------------------------------------------------

#[test]
fn slug_title_cases_words_and_collapses_separators() {
    // Words = ASCII-alphanumeric runs; each word's first letter uppercased,
    // the rest untouched; joined by `_`; output charset [A-Za-z0-9_].
    assert_eq!(
        slug_for("Implement the smurf in the zorglub"),
        "Implement_The_Smurf_In_The_Zorglub"
    );
    assert_eq!(
        slug_for("Ticket CRUD IDs and lifecycle"),
        "Ticket_CRUD_IDs_And_Lifecycle"
    );
    assert_eq!(
        slug_for("  Mirror   generation (one-way)! "),
        "Mirror_Generation_One_Way"
    );
    assert_eq!(
        slug_for("café latte"),
        "Caf_Latte",
        "non-ASCII letters are separators"
    );
    assert_eq!(
        slug_for("!!!"),
        "Untitled",
        "no words → deterministic fallback"
    );
    assert_eq!(slug_for("42 numbers 4 life"), "42_Numbers_4_Life");
}

#[test]
fn slug_truncates_at_a_word_boundary_within_60_chars() {
    let long = "Word ".repeat(20).trim_end().to_string(); // 100 chars, 20 words
    let slug = slug_for(&long);
    assert!(slug.len() <= 60, "{slug}");
    assert!(!slug.ends_with('_'), "no dangling separator: {slug}");
    // A single word longer than the limit cuts hard (no boundary exists).
    assert_eq!(slug_for(&"a".repeat(80)).len(), 60);
    assert_eq!(
        slug_for(&"Z".repeat(60)),
        "Z".repeat(60),
        "exactly 60 stays whole"
    );
}

// --- rename ---------------------------------------------------------------------------

#[test]
fn title_change_renames_directory_via_plain_rename_without_git() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Old title here");
    let old_dir = owned_dir(&resolved, &id);
    patch(r#"{"title":"New title here"}"#, &mut resolved, &id);
    let new_dir = owned_dir(&resolved, &id);
    assert_ne!(old_dir, new_dir);
    assert!(!old_dir.exists(), "old directory is gone (fs::rename)");
    assert!(new_dir.ends_with(format!("{id}-New_Title_Here")));
    assert_mirror_matches_db(&resolved, &id);
    // A same-slug re-render does NOT rename (target equals current).
    let stable = new_dir.clone();
    move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    assert_eq!(
        owned_dir(&resolved, &id),
        stable,
        "no rename when the slug is unchanged"
    );
}

#[test]
fn slug_collision_with_a_foreign_directory_disambiguates_with_suffixes() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "First title");
    // Hand-create the directory the next title wants: foreign occupant.
    std::fs::create_dir_all(resolved.task_dir.join(format!("{id}-Wanted_Slug"))).expect("mkdir");
    patch(r#"{"title":"wanted slug"}"#, &mut resolved, &id);
    let dir = state_owned_dir(&resolved, &id);
    assert_eq!(
        dir.file_name().unwrap().to_string_lossy(),
        format!("{id}-Wanted_Slug-2"),
        "occupied target takes -2; the foreign directory is untouched"
    );
    assert!(resolved.task_dir.join(format!("{id}-Wanted_Slug")).exists());
    // The files under the disambiguated directory still match a fresh
    // render (the parity helper's "exactly one <id>- dir" premise does not
    // hold here by construction, so check the bytes directly).
    let ticket = resolved.store.get_ticket(&id).unwrap().unwrap();
    let links = resolved.store.ticket_links(&id).unwrap();
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        render_ticket_md(&ticket, &links.blocks, &links.related).as_bytes()
    );
    assert_eq!(
        std::fs::read(dir.join("spec.md")).unwrap(),
        render_spec_md(&ticket).as_bytes()
    );
    assert_eq!(
        std::fs::read(dir.join("questions.md")).unwrap(),
        render_questions_md(
            &ticket.id,
            &resolved
                .store
                .list_questions(&id, &ticket::store::QuestionFilter::default())
                .unwrap()
        )
        .as_bytes()
    );
    // Renaming again keeps the suffix stable while the occupant remains.
    patch(r#"{"title":"wanted slug two"}"#, &mut resolved, &id);
    assert!(state_owned_dir(&resolved, &id)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .ends_with("Wanted_Slug_Two"));
    assert!(resolved.task_dir.join(format!("{id}-Wanted_Slug")).exists());
}

#[test]
fn hand_deleted_directory_is_recreated_with_a_warning_on_stderr() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Survivor");
    let dir = owned_dir(&resolved, &id);
    std::fs::remove_dir_all(&dir).expect("hand delete");
    move_with(&mut resolved, &id, TicketStatus::Doing).expect("move");
    // The functional contract (warning text is asserted at binary level):
    // the directory is recreated and correct.
    assert_mirror_matches_db(&resolved, &id);
    assert!(owned_dir(&resolved, &id).exists());
}

// --- mirror_state bookkeeping ----------------------------------------------------------

#[test]
fn rename_moves_mirror_state_rows_to_the_new_paths() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Before rename");
    let before: Vec<String> = resolved
        .store
        .mirror_states()
        .unwrap()
        .into_iter()
        .map(|row| row.path)
        .collect();
    // 4 ticket files (history.log, TCK-0130); no board file (TCK-0133).
    assert_eq!(before.len(), 4);
    assert_eq!(
        before
            .iter()
            .filter(|path| path.contains("Before_Rename"))
            .count(),
        4
    );
    patch(r#"{"title":"After rename"}"#, &mut resolved, &id);
    let after: Vec<String> = resolved
        .store
        .mirror_states()
        .unwrap()
        .into_iter()
        .map(|row| row.path)
        .collect();
    assert_eq!(after.len(), 4, "no stranded rows: {after:?}");
    assert_eq!(
        after
            .iter()
            .filter(|path| path.contains("After_Rename"))
            .count(),
        4
    );
    assert_mirror_matches_db(&resolved, &id);
}

#[test]
fn purge_removes_the_directory_and_the_mirror_state_rows() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Purge me");
    let other = new_ticket(&mut resolved, "Bystander");
    let dir = owned_dir(&resolved, &id);
    delete_with(&mut resolved, &id, true, true, false, &mut || {
        Ok(String::new())
    })
    .expect("purge");
    assert!(!dir.exists(), "purge removes the mirror directory");
    assert_eq!(
        resolved.store.mirror_states().unwrap().len(),
        4, // bystander's four files (TCK-0133: no board file)
        "only the bystander rows remain"
    );
    assert_mirror_matches_db(&resolved, &other);
    // Purging again (row already gone) is a store-level NotFound before the
    // seam runs; the seam itself is a no-op-safe cleanup when called on a
    // clean state.
    purge_ticket(&resolved, &id).expect("purge seam tolerates nothing-to-do");
    assert_eq!(resolved.store.mirror_states().unwrap().len(), 4);
}

/// Verifier finding 1: purging a linked ticket must refresh the SURVIVING
/// endpoints' mirrors immediately — their frontmatter named the purged id,
/// and no mirror file may reference a nonexistent ticket. All three link
/// kinds at once (the purged ticket is blocked-by one survivor, blocks
/// another, related to a third), plus a soft-deleted survivor (soft delete
/// keeps links, so the cascade reaches it too).
#[test]
fn purge_of_a_linked_ticket_refreshes_the_survivors_mirrors() {
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let blocker = new_ticket(&mut resolved, "Blocker survivor"); // blocks the purged
    let blocked = new_ticket(&mut resolved, "Blocked survivor"); // the purged blocks it
    let related = new_ticket(&mut resolved, "Related survivor");
    let doomed = new_ticket(&mut resolved, "Doomed linked ticket");
    link_with(
        &mut resolved,
        &blocker,
        LinkAction::Add,
        LinkKind::Blocks,
        &doomed,
    )
    .expect("blocker blocks doomed");
    link_with(
        &mut resolved,
        &doomed,
        LinkAction::Add,
        LinkKind::Blocks,
        &blocked,
    )
    .expect("doomed blocks blocked");
    link_with(
        &mut resolved,
        &doomed,
        LinkAction::Add,
        LinkKind::Related,
        &related,
    )
    .expect("doomed related related");
    // A tombstoned survivor keeps its links (TCK-0004) — link first, then
    // soft-delete it so its mirror carries `deleted:` alongside the purge.
    let ghost = new_ticket(&mut resolved, "Tombstoned survivor");
    link_with(
        &mut resolved,
        &ghost,
        LinkAction::Add,
        LinkKind::Related,
        &doomed,
    )
    .expect("ghost related doomed");
    delete_with(&mut resolved, &ghost, false, false, false, &mut || {
        Ok(String::new())
    })
    .expect("soft delete ghost");

    // Pre-state: the survivors' mirrors really do name the doomed id.
    assert!(frontmatter_text(&resolved, &blocker).contains(&format!("blocks: [{doomed}]")));
    assert!(frontmatter_text(&resolved, &related).contains(&format!("related: [{doomed}]")));
    assert!(frontmatter_text(&resolved, &ghost).contains(&format!("related: [{doomed}]")));

    delete_with(&mut resolved, &doomed, true, true, false, &mut || {
        Ok(String::new())
    })
    .expect("purge");

    // Every survivor's mirror is clean IMMEDIATELY (no later mutation, no
    // TCK-0011 audit needed) and its mirror_state rows track the fresh
    // bytes (hash + revision exact).
    for survivor in [&blocker, &blocked, &related, &ghost] {
        let text = frontmatter_text(&resolved, survivor);
        assert!(
            !text.contains(&doomed),
            "{survivor}'s mirror still names {doomed}:\n{text}"
        );
        assert_mirror_matches_db(&resolved, survivor);
    }
    assert!(frontmatter_text(&resolved, &blocker).contains("blocks: []"));
    assert!(frontmatter_text(&resolved, &related).contains("related: []"));
    assert!(frontmatter_text(&resolved, &ghost).contains("related: []"));
    // And the doomed id left nothing behind: no directory, no rows.
    assert!(resolved
        .task_dir
        .read_dir()
        .expect("task dir")
        .flatten()
        .all(|entry| !entry
            .file_name()
            .to_string_lossy()
            .starts_with(&format!("{doomed}-"))));
    assert_eq!(resolved.store.mirror_states().unwrap().len(), 16); // 4 survivors × 4 files
}

// --- atomicity ---------------------------------------------------------------------------

#[test]
fn regenerated_files_land_whole_or_not_at_all() {
    // The atomic-write property without crashing: an overwrite replaces the
    // previous whole file; at no observable point does a partial file exist
    // (NamedTempFile + persist is a rename; the crash-window probe with a
    // real killed process is driven at binary level in mirror_cli.rs).
    let sb = sandbox();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Atomic writer");
    let dir = owned_dir(&resolved, &id);
    let first = std::fs::read(dir.join("ticket.md")).unwrap();
    content_with(
        &mut resolved,
        &id,
        ContentTarget::Desc,
        ContentOp::Set,
        b"# Description heading\n\nBody.\n".as_ref(),
        false,
    )
    .expect("desc");
    let second = std::fs::read(dir.join("ticket.md")).unwrap();
    assert_ne!(first, second);
    assert!(second.ends_with(b"# Description\n\n# Description heading\n\nBody.\n"));
    assert_mirror_matches_db(&resolved, &id);
}

// --- scope: no mirror writes for project-level ops -----------------------------------------

#[test]
fn project_level_operations_never_touch_the_task_dir() {
    let sb = sandbox();
    let mut registry = Registry::at(&sb.registry_path).unwrap();
    // register/unregister + reads on a second project: task_dir stays empty.
    let other = tempdir().unwrap();
    ticket::project::commands::init_with(
        "PRJ",
        Some(other.path().to_str().unwrap()),
        None,
        false,
        std::env::temp_dir().as_path(),
        &std::env::temp_dir(),
        &mut registry,
    )
    .expect("init 2");
    let listing = ticket::project::commands::list_with(&registry).expect("project list");
    assert!(listing.markdown.contains("PRJ"));
    ticket::project::commands::unregister_with("PRJ", &mut registry).expect("unregister");
    for project in [&sb.project_path, other.path()] {
        let task_dir = project.join("docs/tasks");
        assert!(task_dir.is_dir(), "init creates the task dir");
        let entries: Vec<_> = std::fs::read_dir(&task_dir)
            .expect("read task dir")
            .flatten()
            // TCK-h33c: init's own task-dir `.gitignore` block.
            .filter(|entry| entry.file_name() != ".gitignore")
            .collect();
        assert!(entries.is_empty(), "no mirror writes for project ops");
    }
    // And the static audit: no project module references the mirror.
    // (TCK-0132: theme ops DO write the registry mirror,
    // `<task_dir>/_themes/<slug>.toml` — `tests/theme_cli.rs` pins that.)
    let manifest = env!("CARGO_MANIFEST_DIR");
    for dir in ["src/project"] {
        for entry in std::fs::read_dir(Path::new(manifest).join(dir)).expect("src dir") {
            let path = entry.expect("entry").path();
            if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                // TCK-0135: `mirror::git` (the one way to spawn git, under
                // the mirror lock) is allowed — init's `git config` call
                // writes no mirror file.
                let text = std::fs::read_to_string(&path)
                    .expect("src file")
                    .replace("mirror::git::", "");
                assert!(
                    !text.contains("mirror::"),
                    "{} must not call the mirror (project-level ops write no mirror)",
                    path.display()
                );
            }
        }
    }
}
