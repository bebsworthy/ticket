//! TCK-0031 kill-point matrix: the crash windows of the spec's
//! crash-recovery table, each driven through a REAL child process of the
//! binary (hermetic temp worlds — `$HOME`, `$TICKET_REGISTRY`,
//! `$TICKET_EMBED_MODELS_DIR` exported before every invocation, the
//! twice-bitten rule), each asserting the heal lands `ticket sync` exit 0
//! with ZERO data loss: database content survives, hand bytes are either
//! applied or archived to `.ticket/lost+found/` — never silently
//! destroyed.
//!
//! Fault injection reuses the established TCK-0010/TCK-0018 machinery —
//! documented test-only env-var abort hooks inside the write paths
//! (`TICKET_TEST_POISON_MIRROR`, plus the new
//! `TICKET_TEST_POISON_MIRROR_STATE` for the file↔state-row window), a
//! REAL SIGKILL of a foreign process holding an open transaction (row 4,
//! via the spawned-child test below), and a direct-SQL reconstruction of
//! the post-crash state where the window is inside one SQLite
//! transaction and cannot be hooked (row 3's counter gap — the
//! `conflicted()` precedent).
//!
//! | # | Kill between… | Proven here |
//! |---|---------------|-------------|
//! | 1 | DB commit ↔ mirror file write | file stale vs DB → sync exit 0 (stale informational; a stale `history.log` is caught up by the sync itself, TCK-0130), next write converges |
//! | 2 | mirror write ↔ mirror_state update | file newer than record → conflict (bytes preserved) → `--keep-file` no-op import → sync exit 0 |
//! | 3 | counter increment ↔ insert rollback | gap accepted, next id skips it, sync exit 0 |
//! | 4 | transaction begin ↔ commit | nothing applied (WAL rollback), commands work, sync exit 0 |
//! | 5 | regen temp-write ↔ rename | old file intact + `.tmp` stray, retry lands, sync exit 0 |
//! | 6 | lost+found write ↔ overwrite | archive on disk BEFORE the overwrite (order proven), retry converges, both archives kept |
//! | 7 | asset file+state row ↔ metadata row (TCK-0086) | add aborts after the file lands → orphan adopted by the next pass, sync exit 0 (test: `assets.rs::spawned_poison_orphan_is_adopted_by_the_next_pass`) |
//! | 8 | pre-flight imports ↔ fingerprint record (TCK-0134) | a pulled edit imported, the HEAD move not recorded → the next run re-checks, imports nothing new, sync exit 0 |
//! | 9 | `asset replace`: file ↔ row (TCK-33rh) | old bytes in lost+found, the new file is importable drift → the next version, sync exit 0 |
//! | 10 | `asset update --name`: file ↔ row (TCK-33rh) | row, record and log still the old name, the file under the new one with the recorded hash → sync finds the rename (TCK-8n07), exit 0 |
//! | 11 | `task new --key`: DB commit ↔ mirror files, each file (TCK-218a) | the same command again finds the key, creates nothing and writes the mirror, sync exit 0 (after a file landed without its state row it is row 2's conflict) |
//! | 12 | `report set`: DB commit ↔ `report.md` (first and later), file ↔ state row (TCK-z7vr) | the first file is written by the sync catch-up; a later one keeps its old bytes until the next write; file newer than record → conflict → `--keep-file`, sync exit 0 |
//!
//! Every crash row also asserts the TCK-0136 mirror lock is free afterwards
//! (the kernel releases a dead holder's flock — never a stale lock).

use crate::common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use rusqlite::Connection;

use common::ids;

/// One hermetic world: a `common::World` (empty env; world HOME, registry
/// and models dir) holding the project. Every binary invocation spawns
/// through it, so the guard set is in place BEFORE the process starts.
struct World {
    base: common::World,
    root: PathBuf,
    /// TCK-0128: `<SC>-0001`… in args are placeholders for the hash ids
    /// `task new` printed (learned by [`run`]).
    ids: ids::Ids,
}

fn world(shortcode: &str) -> World {
    let base = common::World::new();
    let root = base.dir("project");
    let w = World {
        base,
        root,
        ids: ids::Ids::new(),
    };
    let out = run(&w, &[], &["init", shortcode]);
    assert_eq!(out.status.code(), Some(0), "init failed:\n{}", both(&out));
    w
}

/// Run the binary in the world with extra env (the poison hooks).
fn run(w: &World, extra_env: &[(&str, &str)], args: &[&str]) -> Output {
    let mut command = w.base.ticket();
    command
        .current_dir(&w.root)
        .args(args.iter().map(|arg| w.ids.real(arg)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let out = command.output().expect("ticket run finished");
    if args.starts_with(&["task", "new"]) && out.status.success() {
        w.ids.learn_output(&String::from_utf8_lossy(&out.stdout));
    }
    out
}

fn both(out: &Output) -> String {
    format!(
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// The mirror file of the world's first ticket (`docs/tasks/<id>-<slug>/
/// ticket.md`, located by scan — the slug is not the tests' business).
fn first_ticket_md(w: &World) -> PathBuf {
    let tasks = w.root.join("docs/tasks");
    let mut dirs: Vec<_> = std::fs::read_dir(&tasks)
        .expect("task dir")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    let dir = dirs.first().expect("one ticket dir").join("ticket.md");
    assert!(dir.is_file(), "no ticket.md under {dir:?}");
    dir
}

fn md5_of(path: &Path) -> String {
    let bytes = std::fs::read(path).expect("read file");
    // A cheap stand-in for byte identity: the exact bytes themselves.
    format!("{:x}", xxhash_free(&bytes))
}

/// Deterministic 64-bit FNV-1a digest (test-only byte identity; not a
/// cryptographic claim — it compares a file against ITSELF across time).
fn xxhash_free(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Open the project's database directly (the foreign-tool shape).
fn db(w: &World) -> Connection {
    Connection::open(w.root.join(".ticket/ticket.db")).expect("open db")
}

/// Sync to exit 0 — the heal assertion every test ends with.
fn sync_clean(w: &World) -> String {
    let out = run(w, &[], &["sync"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "sync must be clean (exit 0) after the heal:\n{}",
        both(&out)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The poison hooks die by `abort()` — a signal death, so `code()` is
/// `None` (the shell's 134 is its rendering of SIGABRT). Assert the
/// signal itself on unix.
fn assert_aborted(out: &Output, what: &str) {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        let signal = out
            .status
            .signal()
            .unwrap_or_else(|| panic!("{what} must die by signal, exited {:?}", out.status));
        assert_eq!(
            signal, 6,
            "{what}: SIGABRT (the abort hook), got signal {signal}"
        );
    }
    #[cfg(not(unix))]
    {
        assert!(!out.status.success(), "{what} must die");
    }
}

/// TCK-0136: the mirror lock is free after every crash — the kernel
/// releases a dead process's flock (SIGKILL/SIGABRT alike), so there is
/// never a stale lock for the next command to wait on.
fn assert_lock_free(w: &World) {
    use fs2::FileExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(w.root.join(".ticket/ticket.db-mirror.lock"))
        .expect("open the mirror lock file");
    assert!(
        file.try_lock_exclusive().is_ok(),
        "the mirror lock must be free after a crash"
    );
    let _ = FileExt::unlock(&file);
}

// --- row 4's crasher: a REAL process dying inside an open transaction --------------

/// The child half of the row-4 test: when `$TCK0031_CRASH_DB` is set it
/// opens the database, BEGINs, writes, and DIES (`abort`) without
/// committing — a genuine process death mid-transaction. Without the env
/// (the normal harness run) it is an instant no-op, so it pollutes
/// nothing. Spawned via `current_exe()` + `--exact` by
/// [`sigkill_mid_transaction_applies_nothing_and_heals`].
#[test]
fn zz_txn_crasher_child() {
    let Some(db_path) = std::env::var("TCK0031_CRASH_DB").ok() else {
        return;
    };
    let conn = Connection::open(&db_path).expect("child open");
    conn.busy_timeout(std::time::Duration::from_millis(5000))
        .expect("child busy timeout");
    conn.execute("BEGIN IMMEDIATE", ()).expect("child begin");
    conn.execute(
        "UPDATE tickets SET status = 'done', title = 'SHOULD NEVER LAND', \
         closed_at = '2026-01-01T00:00:00Z' WHERE id = (SELECT MIN(id) FROM tickets)",
        (),
    )
    .expect("child write");
    // Die with the transaction open — never committed, never rolled back
    // by us. WAL recovery owns the rest.
    std::process::abort();
}

fn spawn_txn_crasher(w: &World) -> std::process::ExitStatus {
    let exe = std::env::current_exe().expect("current exe");
    // The libtest name is the module path minus the crate segment
    // (`kill_points::zz_txn_crasher_child` inside the `crash` target), so
    // moving the file cannot silently turn `--exact` into a zero-test run.
    let child = match module_path!().split_once("::") {
        Some((_, module)) => format!("{module}::zz_txn_crasher_child"),
        None => "zz_txn_crasher_child".to_string(),
    };
    let status = Command::new(exe)
        .arg("--exact")
        .arg(child)
        .arg("--test-threads=1")
        .env("TCK0031_CRASH_DB", w.root.join(".ticket/ticket.db"))
        .env("RUST_BACKTRACE", "0")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("spawn crasher child");
    assert!(
        !status.success(),
        "the crasher child must die mid-transaction, got {status}"
    );
    status
}

// --- the matrix ----------------------------------------------------------------------

/// Row 1 — kill between DB commit and the mirror file write
/// (`TICKET_TEST_POISON_MIRROR`, the TCK-0010/TCK-0018 hook): the
/// database mutation is committed, the file keeps its previous whole
/// bytes. `ticket sync` is exit 0 (the recorded hash still matches the
/// file — clean, with the informational `stale:` line), the next
/// ordinary write converges the file to the database, and no bytes are
/// lost on either side.
#[test]
fn row1_db_commit_vs_mirror_write_heals_clean() {
    let w = world("KP1");
    let out = run(&w, &[], &["task", "new", "Crash probe one"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let file = first_ticket_md(&w);
    let before = md5_of(&file);

    let out = run(
        &w,
        &[("TICKET_TEST_POISON_MIRROR", "ticket.md")],
        &["task", "KP1-0001", "move", "doing"],
    );
    assert_aborted(&out, "poisoned run must abort");
    assert_lock_free(&w);
    // The file kept its previous whole bytes (the half-write lives only
    // in the abandoned temp file).
    assert_eq!(md5_of(&file), before, "old file bytes intact");
    // The database side committed.
    let status: String = db(&w)
        .query_row("SELECT status FROM tickets", [], |row| row.get(0))
        .expect("db row");
    assert_eq!(status, "doing", "DB committed before the crash");

    // Heal: the audit is clean, exit 0. TCK-0130: a status move's crash
    // window leaves `history.log` behind the database too — the sync
    // catch-up rewrites the (clean) files at once, so the report shows
    // the rewrite instead of the informational stale line.
    let report = sync_clean(&w);
    assert!(report.contains("clean: 1"), "{report}");
    assert!(
        report.contains("reformatted: 1"),
        "the stale history.log is caught up: {report}"
    );
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("status: doing"), "{text}");

    // The next ordinary write converges the file onto the database.
    let out = run(&w, &[], &["task", "KP1-0001", "move", "todo"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("status: todo"), "{text}");
    let report = sync_clean(&w);
    assert!(!report.contains("stale:"), "converged: {report}");
    common::assert_fts_consistent_at(&w.root);
}

/// Row 11 — `task new --key` dies after its commit, before each of its
/// mirror files lands: the retry is the heal — one ticket, its whole
/// mirror, exit 0.
#[test]
fn row11_keyed_create_retry_heals_the_mirror_and_creates_nothing() {
    for (code, file) in [("KQA", "ticket.md"), ("KQB", "spec.md")] {
        let w = world(code);
        let args = ["task", "new", "Keyed", "--key", "run-7"];
        let out = run(&w, &[("TICKET_TEST_POISON_MIRROR", file)], &args);
        assert_aborted(&out, "poisoned create must abort");
        assert_lock_free(&w);
        let id: String = db(&w)
            .query_row("SELECT id FROM tickets", [], |row| row.get(0))
            .expect("the create committed");

        let out = run(&w, &[], &args);
        assert_eq!(out.status.code(), Some(0), "{file}: {}", both(&out));
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            stdout.starts_with(&format!("{id}\n\nnothing created: ")),
            "{stdout}"
        );
        let rows: i64 = db(&w)
            .query_row("SELECT COUNT(*) FROM tickets", [], |row| row.get(0))
            .expect("count");
        assert_eq!(rows, 1, "{file}");
        let md = first_ticket_md(&w);
        for name in ["spec.md", "history.log"] {
            assert!(md.with_file_name(name).is_file(), "{file}: no {name}");
        }
        let report = sync_clean(&w);
        assert!(report.contains("clean: 1"), "{file}: {report}");
        assert!(!report.contains("reformatted"), "{file}: {report}");
    }
}

/// Row 2 — kill between the mirror file write (the atomic rename) and
/// the `mirror_state` upsert (`TICKET_TEST_POISON_MIRROR_STATE`): the
/// file is NEWER than its record. The audit cannot prove the bytes were
/// not a hand edit, so it lists a conflict (exit 2 — the designed
/// needs-attention surface; the spec sketch's "unchanged revision" does
/// not hold here because the DB mutation always commits before the
/// regeneration pass) and preserves the bytes; `--keep-file` imports the
/// no-op diff (the file already IS the canonical render of the DB
/// state), and sync lands exit 0 with the file byte-identical
/// throughout — zero data loss by construction.
#[test]
fn row2_mirror_write_vs_state_update_heals_through_one_resolution() {
    let w = world("KP2");
    let out = run(&w, &[], &["task", "new", "Crash probe two"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let file = first_ticket_md(&w);

    let out = run(
        &w,
        &[("TICKET_TEST_POISON_MIRROR_STATE", "ticket.md")],
        &["task", "KP2-0001", "move", "doing"],
    );
    assert_aborted(&out, "poisoned run must abort");
    assert_lock_free(&w);
    // The NEW bytes landed (file newer than its record).
    let landed = std::fs::read_to_string(&file).unwrap();
    assert!(landed.contains("status: doing"), "{landed}");
    let bytes_after_crash = md5_of(&file);

    // The audit: conflict, bytes preserved, exit 2.
    let out = run(&w, &[], &["sync"]);
    assert_eq!(out.status.code(), Some(2), "{}", both(&out));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("conflict: 1"), "{stdout}");
    assert_eq!(md5_of(&file), bytes_after_crash, "conflict never rewrites");

    // One resolution heals: keep-file imports the no-op diff.
    let rel = format!(
        "docs/tasks/{}/ticket.md",
        file.parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
    );
    let out = run(&w, &[], &["sync", "--keep-file", rel.as_str()]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    assert_eq!(
        md5_of(&file),
        bytes_after_crash,
        "no-op import changes nothing"
    );

    sync_clean(&w);
    common::assert_fts_consistent_at(&w.root);
}

/// Row 3 — kill between the local-sequence increment and the ticket
/// insert (the insert rolled back): the post-crash state is a burned
/// `counters.ticket` value with no ticket. TCK-0128: the counter is only
/// the local `num` sequence now (ids are random hash ids), so the gap is
/// accepted by design — the next `task new` takes the next `num`, its id
/// is a fresh hash id nothing reuses — and sync is clean. The window sits
/// inside one SQLite transaction and cannot be hooked, so the test
/// reconstructs the exact post-crash state by direct SQL (the
/// `conflicted()` precedent for foreign-tool shapes).
#[test]
fn row3_counter_gap_is_accepted_and_never_reused() {
    let w = world("KP3");
    for title in ["Counter one", "Counter two"] {
        let out = run(&w, &[], &["task", "new", title]);
        assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    }
    // Crash state: counter burned past the last inserted ticket.
    db(&w)
        .execute(
            "UPDATE counters SET value = value + 1 WHERE name = 'ticket'",
            [],
        )
        .expect("burn the counter");

    let out = run(&w, &[], &["task", "new", "Counter three"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let third = w.ids.id("KP3-0003");
    assert!(ids::is_hash("KP3", &third), "{third}");

    let rows: Vec<(String, i64)> = {
        let conn = db(&w);
        let mut stmt = conn
            .prepare("SELECT id, num FROM tickets ORDER BY num")
            .unwrap();
        stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))
            .unwrap()
            .flatten()
            .collect()
    };
    assert_eq!(
        rows,
        vec![
            (w.ids.id("KP3-0001"), 1),
            (w.ids.id("KP3-0002"), 2),
            (third, 4)
        ],
        "the burned local num 3 is skipped, never reused"
    );
    sync_clean(&w);
    common::assert_fts_consistent_at(&w.root);
}

/// Row 4 — kill between transaction begin and commit (any op): a REAL
/// foreign process (the crasher child above) dies holding an open write
/// transaction. WAL recovery applies nothing, every command still works,
/// and the sync audit is clean — "nothing applied, nothing to heal".
#[test]
fn sigkill_mid_transaction_applies_nothing_and_heals() {
    let w = world("KP4");
    let out = run(&w, &[], &["task", "new", "Txn probe", "--status", "todo"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));

    let _ = spawn_txn_crasher(&w);
    assert_lock_free(&w);

    let (status, title): (String, String) = db(&w)
        .query_row("SELECT status, title FROM tickets", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("db readable after the crash");
    assert_eq!(status, "todo", "the uncommitted txn applied nothing");
    assert_eq!(title, "Txn probe", "no partial write survived");

    let out = run(&w, &[], &["list"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let report = sync_clean(&w);
    assert!(report.contains("clean: 1"), "{report}");
    common::assert_fts_consistent_at(&w.root);
}

/// Row 5 — kill between the regeneration's temp write and the rename
/// (`TICKET_TEST_POISON_MIRROR`'s half-written temp): the destination
/// keeps its old whole bytes, the abandoned `.tmp` sibling is the only
/// artifact (reported informationally, never removed), and the retry
/// (the next ordinary write) lands the new bytes cleanly.
#[test]
fn row5_regen_temp_write_vs_rename_old_file_intact_retry_wins() {
    let w = world("KP5");
    let out = run(&w, &[], &["task", "new", "Regen probe"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let file = first_ticket_md(&w);
    let before = md5_of(&file);
    let dir = file.parent().unwrap().to_path_buf();

    let out = run(
        &w,
        &[("TICKET_TEST_POISON_MIRROR", "ticket.md")],
        &["task", "KP5-0001", "move", "doing"],
    );
    assert_aborted(&out, "poisoned run must abort");
    assert_lock_free(&w);
    assert_eq!(md5_of(&file), before, "old file intact through the crash");
    let strays: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".tmp"))
        .collect();
    assert_eq!(
        strays.len(),
        1,
        "exactly one abandoned temp file: {strays:?}"
    );

    // The audit reports the stray informationally and stays exit 0.
    let report = sync_clean(&w);
    assert!(report.contains("stray:"), "{report}");

    // Retry: the next ordinary write succeeds and lands the new bytes.
    let out = run(&w, &[], &["task", "KP5-0001", "move", "doing"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "the retry must win:\n{}",
        both(&out)
    );
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("status: doing"), "{text}");
    sync_clean(&w);
    common::assert_fts_consistent_at(&w.root);
}

/// Row 6 — kill between the lost+found archive write and the canonical
/// overwrite (`--keep-db`): the ORDER is the safety property — the
/// archive is already on disk, byte-exact, BEFORE the canonical render
/// ever touches the file (the poisoned run leaves the hand bytes
/// un-overwritten). The retry completes, and BOTH archives survive
/// (same-second collision takes the `-2` suffix) — the hand edit is
/// never silently destroyed.
#[test]
fn row6_keep_db_crash_between_archive_and_overwrite_loses_nothing() {
    let w = world("KP6");
    let out = run(
        &w,
        &[],
        &["task", "new", "Lost found probe", "--status", "todo"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let file = first_ticket_md(&w);

    // A real both-sides conflict: hand-edit the file, move the DB side.
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("status: todo", "status: canceled")).unwrap();
    let hand_bytes = md5_of(&file);
    db(&w)
        .execute(
            "UPDATE tickets SET revision = 'ffffffffffffffff', \
             modified_at = '2026-08-24T10:00:00Z' WHERE id = ?1",
            [w.ids.id("KP6-0001")],
        )
        .expect("db side moves");

    // Poisoned --keep-db: abort inside the canonical write.
    let out = run(
        &w,
        &[("TICKET_TEST_POISON_MIRROR", "ticket.md")],
        &["sync", "--keep-db", "KP6-0001:ticket.md"],
    );
    assert_aborted(&out, "poisoned keep-db must abort");
    assert_lock_free(&w);
    let lost: Vec<String> = {
        let dir = w.root.join(".ticket/lost+found");
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .expect("lost+found exists (archive before overwrite)")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    assert_eq!(lost.len(), 1, "one archive before the crash: {lost:?}");
    assert_eq!(
        md5_of(&w.root.join(".ticket/lost+found").join(&lost[0])),
        hand_bytes,
        "the archive carries the exact hand bytes"
    );
    assert_eq!(md5_of(&file), hand_bytes, "the file was never overwritten");

    // Retry completes: canonical bytes land, sync clean, both archives kept.
    let out = run(&w, &[], &["sync", "--keep-db", "KP6-0001:ticket.md"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("status: todo"),
        "canonical render landed: {text}"
    );
    let lost: Vec<String> = {
        let dir = w.root.join(".ticket/lost+found");
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    assert_eq!(lost.len(), 2, "both archives survive the retry: {lost:?}");
    for name in &lost {
        assert_eq!(
            md5_of(&w.root.join(".ticket/lost+found").join(name)),
            hand_bytes,
            "every archive carries the hand bytes"
        );
    }
    sync_clean(&w);
    common::assert_fts_consistent_at(&w.root);
}

/// `report set` in the crash world, `stdin` as the report.
fn set_report(w: &World, extra_env: &[(&str, &str)], stdin: &str) -> Output {
    let mut command = w.base.ticket();
    command
        .current_dir(&w.root)
        .args(["task", &w.ids.real("KPR-0001"), "report", "set"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let mut child = command.spawn().expect("spawn");
    {
        use std::io::Write as _;
        let mut pipe = child.stdin.take().expect("stdin");
        pipe.write_all(stdin.as_bytes()).expect("write stdin");
    }
    child.wait_with_output().expect("ticket run finished")
}

/// Row 12 — `report set` dies around its file, at each point.
#[test]
fn report_crash_windows_heal() {
    let w = world("KPR");
    let out = run(&w, &[], &["task", "new", "Crash probe report"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let file = first_ticket_md(&w).with_file_name("report.md");
    let stored = || -> String {
        db(&w)
            .query_row("SELECT report FROM tickets", [], |row| row.get(0))
            .expect("db row")
    };
    let poison = [("TICKET_TEST_POISON_MIRROR", "report.md")];

    // Before the first file: the database has it, and sync writes it.
    let out = set_report(&w, &poison, "First.\n");
    assert_aborted(&out, "poisoned run must abort");
    assert_lock_free(&w);
    assert!(!file.exists(), "no file yet");
    assert_eq!(stored(), "First.\n");
    sync_clean(&w);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "First.\n");

    // Before a later one: the old whole bytes, then the next write lands.
    let out = set_report(&w, &poison, "Second.\n");
    assert_aborted(&out, "poisoned run must abort");
    assert_lock_free(&w);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "First.\n");
    assert_eq!(stored(), "Second.\n");
    let report = sync_clean(&w);
    assert!(report.contains("stale:"), "{report}");
    assert_eq!(stored(), "Second.\n", "the old file never imports");
    let out = run(&w, &[], &["task", "KPR-0001", "move", "doing"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Second.\n");

    // Between the file and its record: newer than the record, so a
    // conflict with both sides holding the same bytes.
    let out = set_report(
        &w,
        &[("TICKET_TEST_POISON_MIRROR_STATE", "report.md")],
        "Third.\n",
    );
    assert_aborted(&out, "poisoned run must abort");
    assert_lock_free(&w);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Third.\n");
    assert_eq!(stored(), "Third.\n");
    let out = run(&w, &[], &["sync"]);
    assert_eq!(out.status.code(), Some(2), "{}", both(&out));
    let key = format!("{}:report.md", w.ids.real("KPR-0001"));
    let out = run(&w, &[], &["sync", "--keep-file", &key]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    assert_eq!(stored(), "Third.\n");
    let report = sync_clean(&w);
    assert!(!report.contains("stale:"), "converged: {report}");
    common::assert_fts_consistent_at(&w.root);
}

/// Row 12, the first file: it landed, its record did not. The same bytes
/// are in the database, so nothing is lost either way.
#[test]
fn a_first_report_without_its_record_heals() {
    let w = world("KPR");
    let out = run(&w, &[], &["task", "new", "Crash probe report"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let file = first_ticket_md(&w).with_file_name("report.md");
    let out = set_report(
        &w,
        &[("TICKET_TEST_POISON_MIRROR_STATE", "report.md")],
        "First.\n",
    );
    assert_aborted(&out, "poisoned run must abort");
    assert_lock_free(&w);
    let key = format!("{}:report.md", w.ids.real("KPR-0001"));
    let out = run(&w, &[], &["sync", "--keep-file", &key]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "First.\n");
    sync_clean(&w);
    common::assert_fts_consistent_at(&w.root);
}

/// TCK-0130 — kill between the `ticket.md` write and the `history.log`
/// write of one status move (`TICKET_TEST_POISON_MIRROR=history.log`):
/// `ticket.md` carries the new status, the log keeps its previous whole
/// bytes (clean, behind the database). The next `ticket sync` heals it
/// itself — the catch-up rewrites the clean log — so a commit taken after
/// that sync never carries the mismatch.
#[test]
fn history_log_crash_window_heals_on_the_next_sync() {
    let w = world("KP7");
    let out = run(
        &w,
        &[],
        &["task", "new", "Crash probe log", "--status", "todo"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let file = first_ticket_md(&w);
    let log = file.with_file_name("history.log");
    let log_before = std::fs::read_to_string(&log).expect("log");
    assert!(log_before.starts_with("todo@"), "{log_before}");

    let out = run(
        &w,
        &[("TICKET_TEST_POISON_MIRROR", "history.log")],
        &["task", "KP7-0001", "move", "doing"],
    );
    assert_aborted(&out, "poisoned run must abort");
    assert_lock_free(&w);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("status: doing"), "ticket.md landed: {text}");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), log_before);

    let report = sync_clean(&w);
    assert!(report.contains("reformatted: 1"), "{report}");
    let healed = std::fs::read_to_string(&log).unwrap();
    assert_eq!(healed.lines().count(), 2, "{healed}");
    assert!(
        healed.lines().last().unwrap().starts_with("doing@"),
        "{healed}"
    );
    let report = sync_clean(&w);
    assert!(!report.contains("reformatted"), "converged: {report}");
    common::assert_fts_consistent_at(&w.root);
}

/// TCK-0131 — kill between a question op's database commit and its
/// `discussion.jsonl` append (`TICKET_TEST_POISON_MIRROR=discussion.jsonl`,
/// a half-written temp file abandoned): the log keeps its previous whole
/// bytes (behind the database — never a conflict). The next `ticket sync`
/// appends the missing event itself (the quiet catch-up), and a second
/// sync is a no-op.
#[test]
fn discussion_log_crash_window_heals_on_the_next_sync() {
    let w = world("KP8");
    let out = run(&w, &[], &["task", "new", "Crash probe discussion"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let file = first_ticket_md(&w);
    let log = file.with_file_name("discussion.jsonl");
    let ask = |extra_env: &[(&str, &str)], question: &str| -> Output {
        let mut command = w.base.ticket();
        command
            .current_dir(&w.root)
            .args(["task", &w.ids.real("KP8-0001"), "question", "add"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in extra_env {
            command.env(key, value);
        }
        let mut child = command.spawn().expect("spawn");
        {
            use std::io::Write as _;
            let mut stdin = child.stdin.take().expect("stdin");
            writeln!(stdin, "{{\"question\":\"{question}\"}}").expect("write stdin");
        }
        child.wait_with_output().expect("ticket run finished")
    };
    let out = ask(&[], "First?");
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let log_before = std::fs::read_to_string(&log).expect("log");
    assert_eq!(log_before.lines().count(), 1);

    let out = ask(
        &[("TICKET_TEST_POISON_MIRROR", "discussion.jsonl")],
        "Second?",
    );
    assert_aborted(&out, "poisoned run must abort");
    assert_lock_free(&w);
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        log_before,
        "previous whole bytes"
    );
    let events: i64 = db(&w)
        .query_row("SELECT COUNT(*) FROM discussion_events", (), |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(events, 2, "the database committed the second event");

    let report = sync_clean(&w);
    assert!(report.contains("reformatted: 1"), "{report}");
    let healed = std::fs::read_to_string(&log).unwrap();
    assert!(healed.starts_with(&log_before), "appended, not rewritten");
    assert_eq!(healed.lines().count(), 2, "{healed}");
    let report = sync_clean(&w);
    assert!(!report.contains("reformatted"), "converged: {report}");
    common::assert_fts_consistent_at(&w.root);
}

/// TCK-5yyv — the two kill points of an asset write. Between the file and
/// the row (`TICKET_TEST_POISON_ASSET_ROW`): no row, no event, and the next
/// sync adopts the file under its derived id and logs it. Between the row
/// and its log line (`TICKET_TEST_POISON_MIRROR=assets.jsonl`): the log
/// keeps its previous whole bytes, behind the database and never a
/// conflict, and the next sync appends the missing event.
#[test]
fn asset_log_crash_windows_heal_on_the_next_sync() {
    let w = world("KP9");
    let out = run(&w, &[], &["task", "new", "Crash probe assets"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let id = w.ids.real("KP9-0001");
    let log = first_ticket_md(&w).with_file_name("assets.jsonl");
    for (name, bytes) in [
        ("one.txt", "one"),
        ("two.txt", "two"),
        ("three.txt", "three"),
    ] {
        std::fs::write(w.root.join(name), bytes).unwrap();
    }
    let counts = |w: &World| -> (i64, i64) {
        db(w)
            .query_row(
                "SELECT (SELECT COUNT(*) FROM assets), (SELECT COUNT(*) FROM asset_events)",
                (),
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
    };

    // File landed, row did not.
    let out = run(
        &w,
        &[("TICKET_TEST_POISON_ASSET_ROW", "one.txt")],
        &["task", &id, "asset", "add", "one.txt"],
    );
    assert_aborted(&out, "poisoned add must abort");
    assert_lock_free(&w);
    assert_eq!(counts(&w), (0, 0));
    assert!(!log.exists());
    sync_clean(&w);
    assert_eq!(counts(&w), (1, 1));
    let adopted = std::fs::read_to_string(&log).expect("the adoption is logged");
    let derived =
        ticket::asset_log::derive_id(&id, "one.txt", &ticket::hashes::file_hash(b"one"), &|_| {
            false
        });
    assert!(adopted.contains(&derived), "{adopted}");

    // Row and event landed, the log line did not.
    let out = run(
        &w,
        &[("TICKET_TEST_POISON_MIRROR", "assets.jsonl")],
        &["task", &id, "asset", "add", "two.txt"],
    );
    assert_aborted(&out, "poisoned log write must abort");
    assert_lock_free(&w);
    assert_eq!(counts(&w), (2, 2), "row and event commit together");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), adopted);
    let report = sync_clean(&w);
    assert!(report.contains("reformatted: 1"), "{report}");
    let healed = std::fs::read_to_string(&log).unwrap();
    assert!(healed.starts_with(&adopted), "appended, not rewritten");
    assert_eq!(healed.lines().count(), 2, "{healed}");
    let report = sync_clean(&w);
    assert!(!report.contains("reformatted"), "converged: {report}");

    // The removal: the row commits before its file goes; a later write
    // catches the log up as well as a sync does.
    let out = run(
        &w,
        &[("TICKET_TEST_POISON_MIRROR", "assets.jsonl")],
        &["task", &id, "asset", "remove", &derived],
    );
    assert_aborted(&out, "poisoned remove must abort");
    let out = run(&w, &[], &["task", &id, "asset", "add", "three.txt"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.starts_with(&healed), "{text}");
    assert_eq!(text.lines().count(), 4, "the remove and the add: {text}");
    assert!(text.contains("\"op\":\"asset.remove\""), "{text}");
    assert!(!log.with_file_name("assets").join("one.txt").exists());
    sync_clean(&w);
    common::assert_fts_consistent_at(&w.root);
}

/// TCK-33rh — the kill point of `asset replace`, between the file and the
/// row: the old bytes are already in lost+found, the new file is drift on a
/// live asset, and the next sync imports it as the next version.
#[test]
fn asset_replace_crash_window_imports_as_a_version() {
    let w = world("KITE");
    let (id, aid, dir) = crash_asset(&w);
    std::fs::write(w.root.join("new.txt"), "new bytes").unwrap();

    let out = run(
        &w,
        &[("TICKET_TEST_POISON_MIRROR_STATE", "assets/a.txt")],
        &["task", &id, "asset", "replace", &aid, "new.txt"],
    );
    assert_aborted(&out, "poisoned replace must abort");
    assert_lock_free(&w);
    assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"new bytes");
    assert_eq!(
        asset_row(&w),
        ("a.txt".into(), ticket::hashes::file_hash(b"one"), 1)
    );
    let copies: Vec<PathBuf> = std::fs::read_dir(w.root.join(".ticket/lost+found"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(std::fs::read(&copies[0]).unwrap(), b"one");

    let report = sync_clean(&w);
    assert!(report.contains("a.txt"), "the import is reported: {report}");
    assert_eq!(
        asset_row(&w),
        ("a.txt".into(), ticket::hashes::file_hash(b"new bytes"), 2)
    );
    let versions = run(&w, &[], &["task", &id, "asset", "versions", &aid, "--json"]);
    let data: serde_json::Value = serde_json::from_slice(&versions.stdout).unwrap();
    assert_eq!(data["data"]["versions"][0]["n"], 2, "{data}");
    assert_eq!(
        data["data"]["versions"][1]["sha256"],
        ticket::hashes::file_hash(b"one")
    );
    sync_clean(&w);
    common::assert_fts_consistent_at(&w.root);
}

/// TCK-33rh — the kill point of `asset update --name`, between the file and
/// the row: nothing of the rename is recorded, and the missing file's
/// recorded hash is the new file's — the pair the next sync finds the rename
/// by (TCK-8n07): same id, the new name, no conflict.
#[test]
fn asset_rename_crash_window_heals_as_a_rename() {
    let w = world("KITE");
    let (id, aid, dir) = crash_asset(&w);
    let log = std::fs::read_to_string(dir.with_file_name("assets.jsonl")).unwrap();

    let out = run(
        &w,
        &[("TICKET_TEST_POISON_ASSET_ROW", "b.txt")],
        &["task", &id, "asset", "update", &aid, "--name", "b.txt"],
    );
    assert_aborted(&out, "poisoned rename must abort");
    assert_lock_free(&w);
    let sha256 = ticket::hashes::file_hash(b"one");
    assert!(!dir.join("a.txt").exists());
    assert_eq!(
        ticket::hashes::file_hash(&std::fs::read(dir.join("b.txt")).unwrap()),
        sha256
    );
    assert_eq!(asset_row(&w), ("a.txt".into(), sha256.clone(), 1));
    let recorded: Vec<(String, String)> = db(&w)
        .prepare("SELECT path, hash FROM mirror_state WHERE path LIKE '%/assets/%'")
        .unwrap()
        .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(recorded.len(), 1, "{recorded:?}");
    assert!(recorded[0].0.ends_with("/assets/a.txt"), "{recorded:?}");
    assert_eq!(recorded[0].1, sha256);
    assert_eq!(
        std::fs::read_to_string(dir.with_file_name("assets.jsonl")).unwrap(),
        log
    );

    let out = run(&w, &[], &["sync"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    assert!(
        both(&out).contains("assets/a.txt → b.txt"),
        "{}",
        both(&out)
    );
    assert_eq!(asset_row(&w), ("b.txt".into(), sha256, 1));
    let text = std::fs::read_to_string(dir.with_file_name("assets.jsonl")).unwrap();
    assert!(text.starts_with(&log), "{text}");
    assert!(text.contains("\"op\":\"asset.rename\""), "{text}");
    // The command again: the name is already this asset's.
    let out = run(
        &w,
        &[],
        &["task", &id, "asset", "update", &aid, "--name", "b.txt"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    sync_clean(&w);
    common::assert_fts_consistent_at(&w.root);
}

/// A ticket with one asset, `a.txt` holding "one": the ticket id, the asset
/// id, the asset dir.
fn crash_asset(w: &World) -> (String, String, PathBuf) {
    let out = run(w, &[], &["task", "new", "Crash probe asset edits"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let id = w.ids.real("KITE-0001");
    std::fs::write(w.root.join("a.txt"), "one").unwrap();
    let out = run(w, &[], &["task", &id, "asset", "add", "a.txt", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let aid = data["data"]["asset"]["id"].as_str().unwrap().to_string();
    sync_clean(w);
    (id, aid, first_ticket_md(w).with_file_name("assets"))
}

/// The only asset row: filename, sha256, version.
fn asset_row(w: &World) -> (String, String, i64) {
    db(w)
        .query_row("SELECT filename, sha256, version FROM assets", (), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap()
}

// --- row 8: the mutation pre-flight (TCK-0134) --------------------------------------

/// A fabricated repository at the world's root (HEAD on `main` at `sha`).
fn fabricate_head(w: &World, sha: &str) {
    let git = w.root.join(".git");
    std::fs::create_dir_all(git.join("refs/heads")).unwrap();
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(git.join("refs/heads/main"), format!("{sha}\n")).unwrap();
}

#[test]
fn row8_preflight_imports_vs_fingerprint_record_heals_clean() {
    let w = world("TCK");
    for title in ["Pulled", "Bystander"] {
        let out = run(&w, &[], &["task", "new", title, "--status", "todo"]);
        assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    }
    fabricate_head(&w, "1111111111111111111111111111111111111111");
    // First sight: the fingerprint is recorded.
    let out = run(&w, &[], &["task", "TCK-0002", "move", "doing"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));

    // "The pull": X's title changes on disk (mtime well past its
    // generation, as git writes it) and HEAD advances.
    let md = first_ticket_md(&w);
    let text = std::fs::read_to_string(&md).unwrap();
    let pulled_md = if text.contains("title: Pulled\n") {
        md.clone()
    } else {
        // `first_ticket_md` sorts by id: find the "Pulled" one.
        std::fs::read_dir(w.root.join("docs/tasks"))
            .unwrap()
            .flatten()
            .map(|entry| entry.path().join("ticket.md"))
            .find(|path| {
                std::fs::read_to_string(path).is_ok_and(|text| text.contains("title: Pulled\n"))
            })
            .expect("the Pulled ticket.md")
    };
    let text = std::fs::read_to_string(&pulled_md).unwrap();
    std::fs::write(
        &pulled_md,
        text.replace("title: Pulled\n", "title: Pulled edit\n"),
    )
    .unwrap();
    std::fs::File::options()
        .write(true)
        .open(&pulled_md)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(30))
        .unwrap();
    fabricate_head(&w, "2222222222222222222222222222222222222222");

    let out = run(
        &w,
        &[("TICKET_TEST_POISON_PREFLIGHT", "1")],
        &["task", "TCK-0002", "move", "todo"],
    );
    assert_aborted(&out, "the pre-flight after its imports");
    assert_lock_free(&w);
    let title: String = db(&w)
        .query_row(
            "SELECT title FROM tickets WHERE title LIKE 'Pulled%'",
            (),
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        title, "Pulled edit",
        "the import committed before the crash"
    );

    // The next run re-checks (HEAD still unrecorded), finds the imported
    // file clean, imports nothing new, and records the move.
    let out = run(&w, &[], &["task", "TCK-0002", "move", "todo"]);
    assert_eq!(out.status.code(), Some(0), "{}", both(&out));
    assert!(
        !String::from_utf8_lossy(&out.stderr).contains("imported:"),
        "{}",
        both(&out)
    );
    sync_clean(&w);
    common::assert_fts_consistent_at(&w.root);
}
