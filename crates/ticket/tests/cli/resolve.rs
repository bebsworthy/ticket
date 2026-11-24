//! TCK-0018 tests through the real binary: the non-TTY report listing
//! with the two copy-pasteable resolve commands per conflict (byte-pinned,
//! exit 2), `--keep-file`/`--keep-db` across the path forms (exact,
//! `<ID>:<file>`, `<ID>:*`), parse-failure-during-keep-file (exit 1,
//! nothing applied), the lost+found capture during `--keep-db` — including
//! the ORDER proof via the poison hook (the archive already landed when
//! the canonical write aborts) — flags composing in one run, the
//! end-to-end crash-window story (hand-edit → poisoned CLI write → sync
//! exit 2 → resolve → sync clean exit 0), the JSON commands/resolutions
//! payloads, and the TTY picker's f/d/s paths under a real pty (`script`).
//! Hermeticity: every spawn (the binary and the `script` driver) runs in
//! a `common::World` — empty env, world HOME/registry/models dir.

use crate::common;
use common::owned_dir_in;

use assert_cmd::Command;
use predicates::str::contains;
use rusqlite::Connection;
use tempfile::TempDir;

use common::World;

fn ticket(world: &World) -> Command {
    world.cli(world.root()).cmd()
}

/// Fresh world + initialized project inside it.
fn cli_sandbox() -> (World, TempDir) {
    let world = World::new();
    let project = tempfile::tempdir_in(world.root()).unwrap();
    ticket(&world)
        .current_dir(project.path())
        .args(["init", "TCK"])
        .assert()
        .code(0);
    (world, project)
}

fn cli_new_ticket(world: &World, project: &TempDir, title: &str) -> String {
    let out = ticket(world)
        .current_dir(project.path())
        .args(["task", "new", title, "--status", "todo"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out)
        .expect("utf8")
        .lines()
        .next()
        .expect("id line")
        .to_string()
}

fn task_dir(project: &TempDir) -> std::path::PathBuf {
    project.path().join("docs/tasks")
}

fn db(project: &TempDir) -> Connection {
    Connection::open(project.path().join(".ticket").join("ticket.db")).unwrap()
}

fn ticket_column(project: &TempDir, id: &str, column: &str) -> String {
    db(project)
        .query_row(
            &format!("SELECT COALESCE(CAST({column} AS TEXT), '') FROM tickets WHERE id = ?1"),
            [id],
            |row| row.get(0),
        )
        .unwrap()
}

/// Replace the description block of a rendered ticket.md (parseable).
fn edit_description(project: &TempDir, id: &str, description: &str) {
    let dir = owned_dir_in(&task_dir(project), id);
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    let (front, _) = text
        .split_once("\n# Description\n")
        .expect("description heading");
    std::fs::write(
        dir.join("ticket.md"),
        format!("{front}\n# Description\n\n{description}"),
    )
    .unwrap();
}

/// Move the database side without a regeneration (the foreign-tool shape):
/// release + revision bump while the file keeps its hand-edited bytes.
fn db_side_moves(project: &TempDir, id: &str) {
    db(project)
        .execute(
            "UPDATE tickets SET release = 9, modified_at = '2026-08-24T10:00:00Z', \
             revision = 'ffffffffffffffff' WHERE id = ?1",
            [id],
        )
        .unwrap();
}

/// The slug `slug_for` produces for a plain space-separated title (each
/// word's first letter uppercased, joined with `_`).
fn slug_of(title: &str) -> String {
    title
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join("_")
}

/// A both-sides-changed conflict on `ticket.md`: returns (id, rel path).
fn conflicted(world: &World, project: &TempDir, title: &str) -> (String, String) {
    let id = cli_new_ticket(world, project, title);
    edit_description(project, &id, "The hand side.\n");
    db_side_moves(project, &id);
    let rel = format!("docs/tasks/{id}-{}/ticket.md", slug_of(title));
    // The fixture must name the real directory.
    assert!(
        project.path().join(&rel).is_file(),
        "fixture path {rel} must exist"
    );
    (id, rel)
}

/// The lost+found archive files, sorted (empty when the directory has
/// never been created — nothing was ever archived).
fn lost_and_found(project: &TempDir) -> Vec<String> {
    let dir = project.path().join(".ticket").join("lost+found");
    let mut names: Vec<String> = match std::fs::read_dir(&dir) {
        Ok(entries) => entries
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(err) => panic!("cannot list lost+found: {err}"),
    };
    names.sort();
    names
}

// --- the non-TTY listing (golden-pinned bytes) -----------------------------------------

/// Non-TTY with remaining conflicts: exit 2 and, per conflict, the exact
/// two copy-pasteable commands — the byte-pinned listing.
#[test]
fn non_tty_remaining_conflicts_print_the_exact_two_commands() {
    let (world, project) = cli_sandbox();
    let (id, rel) = conflicted(&world, &project, "Both sides");

    let output = ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();
    let expected = [
        "sync audit · TCK".to_string(),
        format!(
            "  conflict: 1  {rel} · both sides changed since the last generation (database \
             revision ffffffffffffffff)"
        ),
        format!("      resolve: ticket sync --keep-file {rel}"),
        format!("            or ticket sync --keep-db  {id}:ticket.md"),
        "  conflicts: 1 · missing: 0 · extra: 0 · clean: 0".to_string(),
    ]
    .join("\n")
        + "\n";
    assert_eq!(String::from_utf8(output).unwrap(), expected);
}

// --- --keep-file -----------------------------------------------------------------------

/// Exact-path `--keep-file`: force-import lands the file side, exit 0,
/// the report carries the import note, and a follow-up audit is clean.
#[test]
fn keep_file_by_exact_path_resolves_and_exits_0() {
    let (world, project) = cli_sandbox();
    let (id, rel) = conflicted(&world, &project, "File keeper");
    let dir = owned_dir_in(&task_dir(&project), &id);

    ticket(&world)
        .current_dir(project.path())
        .args(["sync", "--keep-file", &rel])
        .assert()
        .code(0)
        .stdout(contains(&*format!(
            "  imported: 1  docs/tasks/{id}-File_Keeper/ticket.md · release changed · desc \
             0→1 lines"
        )))
        .stdout(contains("conflicts: 0 · missing: 0 · extra: 0 · clean: 1"));

    let desc: String = db(&project)
        .query_row(
            "SELECT description FROM tickets WHERE id = ?1",
            [&id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(desc, "The hand side.\n", "the DB absorbed the edit");
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(text.contains("The hand side."), "canonical render");

    // Idempotent clean second run (the siblings' rows predate the imported
    // revision — the informational stale line, never attention).
    ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0)
        .stdout(contains("conflicts: 0 · missing: 0 · extra: 0 · clean: 1"))
        .stdout(contains("  stale:    2 files match recorded bytes"));
}

/// `--keep-file` on an UNPARSABLE file: exit 1, NOTHING applied — the DB
/// row and the file bytes are both untouched.
#[test]
fn keep_file_parse_failure_is_exit_1_with_nothing_applied() {
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "Broken force");
    let dir = owned_dir_in(&task_dir(&project), &id);
    let hand_edit = b"---\nid: hand\n---\nNOT A VALID FRONTMATTER\n";
    std::fs::write(dir.join("ticket.md"), hand_edit).expect("hand edit");
    let revision_before = ticket_column(&project, &id, "revision");

    ticket(&world)
        .current_dir(project.path())
        .args([
            "sync",
            "--keep-file",
            &*format!("docs/tasks/{id}-Broken_Force/ticket.md"),
        ])
        .assert()
        .code(1)
        .stderr(contains(
            "ticket.md frontmatter is not valid YAML: missing field `title`",
        ));

    assert_eq!(
        ticket_column(&project, &id, "revision"),
        revision_before,
        "nothing applied"
    );
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        hand_edit,
        "file untouched"
    );
    // The conflict stands.
    ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2);
}

/// `--keep-file` on the deleted-with-recorded-hash conflict: exit 1 with
/// the error pointing at `--keep-db`.
#[test]
fn keep_file_on_deleted_file_points_at_keep_db() {
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "Deleted file");
    std::fs::remove_file(owned_dir_in(&task_dir(&project), &id).join("spec.md"))
        .expect("hand delete");

    ticket(&world)
        .current_dir(project.path())
        .args(["sync", "--keep-file", &*format!("{id}:spec.md")])
        .assert()
        .code(1)
        .stderr(contains(&*format!(
            "is deleted (its generated hash is recorded) — there is nothing to import; \
             regenerate it with ticket sync --keep-db {id}:spec.md"
        )));
}

// --- --keep-db -------------------------------------------------------------------------

/// The one live asset's id (ids are random, TCK-5yyv).
fn live_asset(project: &TempDir) -> String {
    db(project)
        .query_row(
            "SELECT id FROM assets WHERE deleted_at IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

/// TCK-payc: with a live and a removed asset on one filename, `--keep-db`
/// acts on the LIVE one — whose missing-file conflict it cannot honor — so
/// it refuses (exit 1) and writes nothing. It used to find the tombstone
/// first (id order) and report the conflict resolved.
#[test]
fn keep_db_on_a_name_shared_with_a_removed_asset_acts_on_the_live_one() {
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "Shared asset name");
    let run = |args: &[&str], code: i32| {
        ticket(&world)
            .current_dir(project.path())
            .args(args)
            .assert()
            .code(code)
    };
    std::fs::write(project.path().join("x.txt"), b"first bytes").unwrap();
    run(&["task", &id, "asset", "add", "x.txt"], 0);
    run(&["task", &id, "asset", "remove", &live_asset(&project)], 0);
    std::fs::write(project.path().join("x.txt"), b"second bytes").unwrap();
    run(&["task", &id, "asset", "add", "x.txt"], 0);
    let live = live_asset(&project);
    let dir = owned_dir_in(&task_dir(&project), &id);
    let live_file = dir.join("assets/x.txt");
    let rel = live_file
        .strip_prefix(project.path())
        .unwrap()
        .to_string_lossy()
        .into_owned();
    // The live asset's file goes missing: its conflict is the only one.
    std::fs::remove_file(&live_file).unwrap();
    run(&["sync"], 2).stdout(contains(format!("row {live} records it")));
    let state_rows = |project: &TempDir| -> i64 {
        db(project)
            .query_row(
                "SELECT COUNT(*) FROM mirror_state WHERE path = ?1",
                [&rel],
                |row| row.get(0),
            )
            .unwrap()
    };
    let before = state_rows(&project);
    run(&["sync", "--keep-db", &rel], 1).stderr(contains(format!("asset {live} of")));
    assert_eq!(
        state_rows(&project),
        before,
        "a failing keep-db writes nothing"
    );
    assert!(lost_and_found(&project).is_empty());
    // Restoring the bytes converges: the live row is intact.
    std::fs::write(&live_file, b"second bytes").unwrap();
    run(&["sync"], 0);
    run(&["sync"], 0);
}

/// TCK-8n07 (defects 3 and 4): a live asset's file is gone. `--keep-db` has
/// nothing to keep and refuses, the report's own commands work, and
/// `--keep-file` accepts the deletion.
#[test]
fn a_missing_asset_file_resolves_by_accepting_the_deletion() {
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "Deleted asset");
    let run = |args: &[&str], code: i32| {
        ticket(&world)
            .current_dir(project.path())
            .args(args)
            .assert()
            .code(code)
    };
    std::fs::write(project.path().join("my shot.txt"), b"bytes").unwrap();
    run(&["task", &id, "asset", "add", "my shot.txt"], 0);
    let dir = owned_dir_in(&task_dir(&project), &id);
    std::fs::remove_file(dir.join("assets/my shot.txt")).unwrap();
    let spec = format!("{id}:assets/my shot.txt");
    run(&["sync"], 2)
        .stdout(contains("  conflicts: 1 · missing: 0"))
        .stdout(contains(format!("or ticket sync --keep-db  '{spec}'")));
    let dump = || common::api::dump_db_raw(project.path());
    let before = dump();
    run(&["sync", "--keep-db", &spec], 1)
        .stderr(contains("git checkout -- "))
        .stderr(contains("git log --all -- "));
    assert_eq!(dump(), before, "a failing keep-db writes nothing");
    assert!(lost_and_found(&project).is_empty());
    run(&["sync", "--keep-file", &spec], 0)
        .stdout(contains("assets/my shot.txt · removed"))
        .stdout(contains("conflicts: 0 · missing: 0"));
    run(&["sync"], 0);
}

/// `<ID>:<file>` `--keep-db`: the hand edit is archived to lost+found
/// BEFORE the canonical render lands, exit 0, follow-up audit clean.
#[test]
fn keep_db_by_id_basename_archives_and_regenerates() {
    let (world, project) = cli_sandbox();
    let (id, _rel) = conflicted(&world, &project, "Db keeper");
    let dir = owned_dir_in(&task_dir(&project), &id);

    ticket(&world)
        .current_dir(project.path())
        .args(["sync", "--keep-db", &*format!("{id}:ticket.md")])
        .assert()
        .code(0)
        .stdout(contains(&*format!(
            "  kept db:  1  docs/tasks/{id}-Db_Keeper/ticket.md · hand edit archived to \
             .ticket/lost+found/{id}-ticket-"
        )))
        .stdout(contains("conflicts: 0 · missing: 0 · extra: 0 · clean: 1"));

    let archives = lost_and_found(&project);
    assert_eq!(archives.len(), 1);
    assert!(
        archives[0].starts_with(&*format!("{id}-ticket-")),
        "{:?}",
        archives
    );
    let archived = std::fs::read_to_string(
        project
            .path()
            .join(".ticket")
            .join("lost+found")
            .join(&archives[0]),
    )
    .unwrap();
    assert!(archived.contains("The hand side."), "the discarded bytes");
    let text = std::fs::read_to_string(dir.join("ticket.md")).unwrap();
    assert!(!text.contains("The hand side."));
    assert!(text.contains("release: 9"), "canonical from DB truth");

    ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0);
}

/// The ORDER proof (acceptance-critical): with the poison hook aborting
/// the canonical write mid-flight, the lost+found archive has ALREADY
/// landed — archive-before-overwrite, tested as order, not just outcome.
#[test]
fn keep_db_archives_before_the_canonical_write_lands() {
    let (world, project) = cli_sandbox();
    let (id, rel) = conflicted(&world, &project, "Ordered");
    let dir = owned_dir_in(&task_dir(&project), &id);
    let hand_bytes = std::fs::read(dir.join("ticket.md")).unwrap();

    // The canonical write aborts (SIGABRT) inside write_mirror_file.
    ticket(&world)
        .current_dir(project.path())
        .args(["sync", "--keep-db", &rel])
        .env("TICKET_TEST_POISON_MIRROR", "ticket.md")
        .assert()
        .failure();

    // The archive exists with the discarded hand bytes…
    let archives = lost_and_found(&project);
    assert_eq!(archives.len(), 1, "the archive landed before the write");
    let archived = std::fs::read(
        project
            .path()
            .join(".ticket")
            .join("lost+found")
            .join(&archives[0]),
    )
    .unwrap();
    assert_eq!(archived, hand_bytes, "the exact hand-edit bytes");
    // …while the mirror file was NEVER overwritten (the abort preceded it).
    assert_eq!(
        std::fs::read(dir.join("ticket.md")).unwrap(),
        hand_bytes,
        "the overwrite never landed"
    );
}

/// `<ID>:*` globs every current conflict of the ticket: both files
/// archived and regenerated in one run.
#[test]
fn keep_db_glob_resolves_every_conflict_of_the_ticket() {
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "Glob target");
    edit_description(&project, &id, "Globbed hand edit.\n");
    std::fs::write(
        owned_dir_in(&task_dir(&project), &id).join("spec.md"),
        "# Hand spec\n",
    )
    .expect("spec hand edit");
    db_side_moves(&project, &id);

    ticket(&world)
        .current_dir(project.path())
        .args(["sync", "--keep-db", &*format!("{id}:*")])
        .assert()
        .code(0)
        .stdout(contains(&*format!(
            "  kept db:  1  docs/tasks/{id}-Glob_Target/ticket.md"
        )))
        .stdout(contains(&*format!(
            "  kept db:  2  docs/tasks/{id}-Glob_Target/spec.md"
        )))
        .stdout(contains("conflicts: 0 · missing: 0 · extra: 0 · clean: 1"));

    let archives = lost_and_found(&project);
    assert_eq!(archives.len(), 2, "both hand edits archived");
    assert!(archives
        .iter()
        .any(|a| a.starts_with(&*format!("{id}-ticket-"))));
    assert!(archives
        .iter()
        .any(|a| a.starts_with(&*format!("{id}-spec-"))));
    let spec =
        std::fs::read_to_string(owned_dir_in(&task_dir(&project), &id).join("spec.md")).unwrap();
    assert!(spec.is_empty(), "regenerated from the (empty) DB spec");
}

/// The deleted-with-recorded-hash case via `--keep-db`: the file comes
/// back regenerated, nothing to archive, and the next audit is clean.
#[test]
fn keep_db_regenerates_a_deleted_file_with_recorded_hash() {
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "Half gone");
    let dir = owned_dir_in(&task_dir(&project), &id);
    std::fs::remove_file(dir.join("spec.md")).expect("hand delete");

    ticket(&world)
        .current_dir(project.path())
        .args(["sync", "--keep-db", &*format!("{id}:spec.md")])
        .assert()
        .code(0)
        .stdout(contains(
            "file was deleted with its hash recorded — regenerated from the database",
        ));
    assert!(dir.join("spec.md").is_file(), "back from the database");
    assert!(lost_and_found(&project).is_empty(), "nothing to archive");
    ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0);
}

// --- composition + errors --------------------------------------------------------------

/// Both flags in one run: each names its side per path.
#[test]
fn keep_file_and_keep_db_compose_in_one_run() {
    let (world, project) = cli_sandbox();
    let (a, rel_a) = conflicted(&world, &project, "Compose file");
    let (b, _rel_b) = conflicted(&world, &project, "Compose db");

    ticket(&world)
        .current_dir(project.path())
        .args([
            "sync",
            "--keep-file",
            &rel_a,
            "--keep-db",
            &*format!("{b}:*"),
        ])
        .assert()
        .code(0)
        .stdout(contains(&*format!(
            "  imported: 1  docs/tasks/{a}-Compose_File/ticket.md"
        )))
        .stdout(contains(&*format!(
            "  kept db:  1  docs/tasks/{b}-Compose_Db/ticket.md"
        )))
        .stdout(contains("conflicts: 0 · missing: 0 · extra: 0 · clean: 2"));
    assert_eq!(lost_and_found(&project).len(), 1);
}

/// Unknown path → exit 1 with the candidates listed (the operational
/// "1" of the exit trichotomy; 0 = clean, 2 = conflicts remain).
#[test]
fn unknown_path_lists_candidates_and_exits_1() {
    let (world, project) = cli_sandbox();
    let (_id, rel) = conflicted(&world, &project, "Candidate lister");

    ticket(&world)
        .current_dir(project.path())
        .args(["sync", "--keep-file", "TCK-0099:*"])
        .assert()
        .code(1)
        .stderr(contains(
            "no current conflict matches 'TCK-0099:*' — candidates: ",
        ))
        .stderr(contains(&rel));
}

// --- end-to-end: the crash-window story -------------------------------------------------

/// Hand-edit → CLI write that crashes between the DB commit and the
/// mirror write → sync exit 2 → resolve → sync clean exit 0.
#[test]
fn e2e_crash_window_hand_edit_sync_resolve_clean() {
    let (world, project) = cli_sandbox();
    let id = cli_new_ticket(&world, &project, "E2e flow");
    let dir = owned_dir_in(&task_dir(&project), &id);

    // The CLI write commits to the DB, then dies before the file write.
    ticket(&world)
        .current_dir(project.path())
        .args(["task", &id, "move", "doing"])
        .env("TICKET_TEST_POISON_MIRROR", "ticket.md")
        .assert()
        .failure();
    assert_eq!(ticket_column(&project, &id, "status"), "doing");

    // The hand edit lands on the moved database — both sides changed.
    edit_description(&project, &id, "Recovered by force import.\n");
    ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .stdout(contains(&*format!(
            "  conflict: 1  docs/tasks/{id}-E2e_Flow/ticket.md · both sides changed"
        )))
        .stdout(contains("      resolve: ticket sync --keep-file"));

    // Resolve for the file side, then the world is consistent.
    ticket(&world)
        .current_dir(project.path())
        .args(["sync", "--keep-file", &*format!("{id}:ticket.md")])
        .assert()
        .code(0);
    assert_eq!(
        ticket_column(&project, &id, "status"),
        "todo",
        "the file side wins wholesale"
    );
    let desc: String = db(&project)
        .query_row(
            "SELECT description FROM tickets WHERE id = ?1",
            [&id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(desc, "Recovered by force import.\n");
    ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0)
        .stdout(contains("conflicts: 0 · missing: 0 · extra: 0 · clean: 1"));
    assert!(dir.join("ticket.md").is_file());
}

// --- JSON -------------------------------------------------------------------------------

/// `--json` conflicts carry the machine-actionable command strings —
/// byte-identical to the markdown listing lines.
#[test]
fn json_conflicts_carry_the_machine_actionable_commands() {
    let (world, project) = cli_sandbox();
    let (id, rel) = conflicted(&world, &project, "Json commands");

    let output = ticket(&world)
        .current_dir(project.path())
        .args(["--json", "sync"])
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();
    let envelope: serde_json::Value = serde_json::from_slice(&output).expect("envelope");
    let commands = &envelope["data"]["conflicts"][0]["commands"];
    assert_eq!(
        commands["keep_file"],
        serde_json::json!(format!("ticket sync --keep-file {rel}"))
    );
    assert_eq!(
        commands["keep_db"],
        serde_json::json!(&*format!("ticket sync --keep-db  {id}:ticket.md"))
    );
    // Identical to the markdown listing's strings.
    let markdown = ticket(&world)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();
    let markdown = String::from_utf8(markdown).unwrap();
    assert!(markdown.contains(&format!(
        "resolve: {}",
        commands["keep_file"].as_str().unwrap()
    )));
    assert!(markdown.contains(&format!("or {}", commands["keep_db"].as_str().unwrap())));
}

/// `--json` after `--keep-file`: ok:true, the resolutions object, clean
/// counts, exit 0 — and the imported content is searchable (FTS ran).
#[test]
fn json_resolutions_after_keep_file_and_fts_ran() {
    let (world, project) = cli_sandbox();
    let (_id, rel) = conflicted(&world, &project, "Json resolve");

    let output = ticket(&world)
        .current_dir(project.path())
        .args(["--json", "sync", "--keep-file", &rel])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let envelope: serde_json::Value = serde_json::from_slice(&output).expect("envelope");
    assert_eq!(envelope["ok"], serde_json::Value::Bool(true));
    assert_eq!(
        envelope["data"]["resolutions"]["kept_file"],
        serde_json::json!([rel])
    );
    assert_eq!(
        envelope["data"]["counts"],
        serde_json::json!({"conflicts": 0, "missing": 0, "extra": 0, "clean": 1})
    );
    ticket(&world)
        .current_dir(project.path())
        .args(["search", "\"hand side\""])
        .assert()
        .code(0)
        .stdout(contains("1 match"));
}

// --- TTY via a real pty (script(1)) ------------------------------------------------------

/// `script(1)` argv running `bin args…` under a pty, logging to `typescript`.
/// BSD/macOS and util-linux forms differ.
#[cfg(unix)]
fn script_argv(bin: &str, args: &[&str], typescript: &std::path::Path) -> Vec<String> {
    #[cfg(target_os = "macos")]
    {
        let mut argv = vec!["-q".to_string(), typescript.display().to_string()];
        argv.push(bin.to_string());
        argv.extend(args.iter().map(|a| a.to_string()));
        argv
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut quoted = format!("'{}'", bin.replace('\'', "'\\''"));
        for arg in args {
            quoted.push_str(&format!(" '{}'", arg.replace('\'', "'\\''")));
        }
        vec!["-qec".to_string(), quoted, typescript.display().to_string()]
    }
}

#[cfg(unix)]
fn script_available() -> bool {
    std::process::Command::new("script")
        .arg("-h")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok()
        || std::path::Path::new("/usr/bin/script").exists()
}

/// Run the binary under a pty; returns (exit-ok, transcript bytes). The
/// stdin pipe stays OPEN until the child exits (the BSD `script` ^D
/// gotcha — see CONVENTIONS).
#[cfg(unix)]
fn run_under_pty(
    world: &World,
    current_dir: &std::path::Path,
    args: &[&str],
    stdin_bytes: &[u8],
) -> (bool, Vec<u8>) {
    use std::io::Write as _;
    use std::process::Stdio;

    if !script_available() {
        panic!("script(1) unavailable: cannot exercise the TTY picker here");
    }
    // A unique typescript per call: the pty tests run on parallel threads
    // of one process (one pid) and would clobber a shared log path.
    static CALL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let call = CALL.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let typescript = world.root().join(format!(
        "tck0018-typescript-{}-{call}.log",
        std::process::id()
    ));
    let mut cmd = world.command("script");
    cmd.args(script_argv(common::BIN, args, &typescript))
        .current_dir(current_dir)
        .stdin(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn script");
    {
        let stdin = child.stdin.as_mut().expect("piped stdin");
        stdin
            .write_all(stdin_bytes)
            .expect("feed the picker answer");
        stdin.flush().expect("flush the picker answer");
    }
    // Keep the pipe OPEN until the child exits (the ^D gotcha).
    let _stdin_still_open = child.stdin.take();
    let output = child.wait_with_output().expect("wait for script");
    let mut transcript = output.stdout;
    transcript.extend_from_slice(&output.stderr);
    transcript.extend(std::fs::read(&typescript).unwrap_or_default());
    let _ = std::fs::remove_file(&typescript);
    (output.status.success(), transcript)
}

/// The picker's [f] path under a real pty: the diff and prompt appear,
/// the answer drives the force-import, exit 0.
#[cfg(unix)]
#[test]
fn tty_picker_f_keeps_the_file() {
    let (world, project) = cli_sandbox();
    let (id, _rel) = conflicted(&world, &project, "Picked file");

    let (ok, transcript) = run_under_pty(&world, project.path(), &["sync"], b"f\n");
    let text = String::from_utf8_lossy(&transcript);
    assert!(
        text.contains(&*format!(
            "⚠ conflict: docs/tasks/{id}-Picked_File/ticket.md"
        )),
        "{text}"
    );
    assert!(text.contains("--- file (hand edit)"), "{text}");
    assert!(text.contains("+++ regenerate (database)"), "{text}");
    assert!(text.contains("keep [f]ile · keep [d]b · [s]kip"), "{text}");
    assert!(ok, "resolved inside the picker → exit 0:\n{text}");
    let desc: String = db(&project)
        .query_row(
            "SELECT description FROM tickets WHERE id = ?1",
            [&id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(desc, "The hand side.\n", "the file side won");
    assert!(lost_and_found(&project).is_empty(), "nothing discarded");
}

/// The picker's [d] path under a real pty: the database wins, the hand
/// edit lands in lost+found, exit 0.
#[cfg(unix)]
#[test]
fn tty_picker_d_keeps_the_db() {
    let (world, project) = cli_sandbox();
    let (id, _rel) = conflicted(&world, &project, "Picked db");

    let (ok, transcript) = run_under_pty(&world, project.path(), &["sync"], b"d\n");
    let text = String::from_utf8_lossy(&transcript);
    assert!(text.contains("keep [f]ile · keep [d]b · [s]kip"), "{text}");
    assert!(ok, "resolved inside the picker → exit 0:\n{text}");
    let desc: String = db(&project)
        .query_row(
            "SELECT description FROM tickets WHERE id = ?1",
            [&id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(desc, "", "the database side won");
    assert_eq!(lost_and_found(&project).len(), 1, "the hand edit archived");
    let file =
        std::fs::read_to_string(owned_dir_in(&task_dir(&project), &id).join("ticket.md")).unwrap();
    assert!(!file.contains("The hand side."), "canonical render");
}

/// The picker's [s] path under a real pty: skip leaves the conflict for
/// the listing — exit 2 with the copy-pasteable commands.
#[cfg(unix)]
#[test]
fn tty_picker_s_skips_and_leaves_the_conflict() {
    let (world, project) = cli_sandbox();
    let (id, rel) = conflicted(&world, &project, "Picked skip");
    let hand_bytes =
        std::fs::read(owned_dir_in(&task_dir(&project), &id).join("ticket.md")).unwrap();

    let (ok, transcript) = run_under_pty(&world, project.path(), &["sync"], b"s\n");
    let text = String::from_utf8_lossy(&transcript);
    assert!(text.contains("keep [f]ile · keep [d]b · [s]kip"), "{text}");
    assert!(
        text.contains(&format!("resolve: ticket sync --keep-file {rel}")),
        "the listing still carries the commands: {text}"
    );
    assert!(!ok, "the conflict remains → exit 2");
    assert_eq!(lost_and_found(&project).len(), 0, "nothing was resolved");
    assert_eq!(
        std::fs::read(owned_dir_in(&task_dir(&project), &id).join("ticket.md")).unwrap(),
        hand_bytes,
        "skip changed nothing"
    );
}
