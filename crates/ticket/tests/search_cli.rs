//! `ticket search` and `ticket sync --reindex` through the real binary
//! (TCK-0016): markdown + JSON outputs, exit codes (0 ok · 1 invalid query),
//! the deleted exclusion end-to-end, and the reindex repair hammer —
//! including the logged semantics that a mirror drift still exits 2 while
//! the index rebuild runs (a database write never blocked by drift).

use assert_cmd::Command;
use predicates::str::{contains, is_empty};
use rusqlite::Connection;
use serde_json::Value;
use tempfile::{tempdir, TempDir};

fn ticket(registry: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
    cmd.env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        // TCK-0137: hermetic actor (no developer git identity).
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("TICKET_ACTOR")
        .env_remove("TICKET_PROJECT")
        .env_remove("TICKET_TEST_POISON_MIRROR");
    cmd
}

/// Fresh registry + initialized project.
fn sandbox() -> (TempDir, TempDir) {
    let registry = tempdir().unwrap();
    let project = tempdir().unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["init", "TCK"])
        .assert()
        .code(0);
    (registry, project)
}

fn new_ticket(registry: &TempDir, project: &TempDir, title: &str) -> String {
    let out = ticket(registry)
        .current_dir(project.path())
        .args(["task", "new", title])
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

fn db(project: &TempDir) -> Connection {
    Connection::open(project.path().join(".ticket").join("ticket.db")).unwrap()
}

// --- search -------------------------------------------------------------------

#[test]
fn search_prints_the_header_and_table() {
    let (registry, project) = sandbox();
    let t1 = new_ticket(&registry, &project, "Zorglub integration PRJ-0042");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", t1.as_str(), "desc", "set", "--allow-empty"])
        .write_stdin("The zorglub needs a smurf because reasons.\n")
        .assert()
        .code(0);

    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "zorglub"])
        .assert()
        .code(0)
        .stdout(contains("search \"zorglub\" · 1 match (limit 10)"))
        .stdout(contains("| ID | Title | Best hit |"))
        .stdout(contains(format!("| {t1} | Zorglub integration PRJ-0042 |")));

    // The bare hyphenated id matches (the command quotes it for FTS5).
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "PRJ-0042"])
        .assert()
        .code(0)
        .stdout(contains("1 match (limit 10)"));

    // --scope composes; a scope with no hit renders _None._.
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "zorglub", "--scope", "comments"])
        .assert()
        .code(0)
        .stdout(contains("0 matches (limit 10)"))
        .stdout(contains("_None._"));
}

#[test]
fn search_json_carries_the_spec_array() {
    let (registry, project) = sandbox();
    let t1 = new_ticket(&registry, &project, "Zorglub integration");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", t1.as_str(), "desc", "set", "--allow-empty"])
        .write_stdin("The zorglub needs a smurf.\n")
        .assert()
        .code(0);

    let out = ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "search", "zorglub"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let envelope: Value = serde_json::from_slice(&out).expect("envelope json");
    assert_eq!(envelope["ok"], true);
    let data = envelope["data"].as_array().expect("data array");
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["id"], t1.as_str());
    assert!(data[0]["score"].as_f64().expect("score").is_finite());
    let hits = data[0]["hits"].as_array().expect("hits");
    assert_eq!(hits.len(), 2, "title + desc: {hits:?}");
    assert_eq!(hits[0]["source"], "title");
    assert!(hits[0]["snippet"]
        .as_str()
        .expect("snippet")
        .contains("Zorglub"));
}

#[test]
fn a_bad_fts5_query_is_exit_1_with_the_sqlite_message() {
    let (registry, project) = sandbox();
    new_ticket(&registry, &project, "Anything");

    // Markdown mode: error on stderr, nothing on stdout, exit 1.
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "zorglub AND (OR"])
        .assert()
        .code(1)
        .stderr(contains("error: invalid search query:"))
        .stdout(is_empty());

    // JSON mode: ok:false envelope with the invalid code, exit 1.
    let out = ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "search", "\"unterminated"])
        .assert()
        .code(1)
        .get_output()
        .stdout
        .clone();
    let envelope: Value = serde_json::from_slice(&out).expect("envelope json");
    assert_eq!(envelope["ok"], false);
    assert_eq!(envelope["error"]["code"], "invalid");
    assert!(envelope["error"]["message"]
        .as_str()
        .expect("message")
        .contains("invalid search query"));

    // An empty query and a bad scope are Invalid too (exit 1).
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", ""])
        .assert()
        .code(1)
        .stderr(contains("empty search query"));
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "x", "--scope", "everywhere"])
        .assert()
        .code(1)
        .stderr(contains("invalid scope"));
}

#[test]
fn deleted_tickets_never_match_end_to_end() {
    let (registry, project) = sandbox();
    let t1 = new_ticket(&registry, &project, "Zorglub to delete");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", t1.as_str(), "delete"])
        .assert()
        .code(0);
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "zorglub"])
        .assert()
        .code(0)
        .stdout(contains("0 matches"))
        .stdout(contains("_None._"));
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", t1.as_str(), "restore"])
        .assert()
        .code(0);
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "zorglub"])
        .assert()
        .code(0)
        .stdout(contains("1 match"));
}

/// THE BLOCKER REGRESSION (Run 2 finding 1): a column filter in the query
/// works in its default, documented form — no `--scope` (and `--scope
/// all`) must mean "no constraint", not an empty intersection.
#[test]
fn column_filters_work_without_any_scope() {
    let (registry, project) = sandbox();
    let t1 = new_ticket(&registry, &project, "Zephyr probe");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", t1.as_str(), "desc", "set", "--allow-empty"])
        .write_stdin("The gadgetron hums quietly.\n")
        .assert()
        .code(0);

    // No --scope at all: the filter restricts to desc and MATCHES.
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "desc:gadgetron"])
        .assert()
        .code(0)
        .stdout(contains("1 match (limit 10)"))
        .stdout(contains(format!("| {t1} | Zephyr probe | desc:")));

    // Explicit --scope all: same result (all = no constraint).
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "desc:gadgetron", "--scope", "all"])
        .assert()
        .code(0)
        .stdout(contains("1 match (limit 10)"))
        .stdout(contains(format!("| {t1} |")));

    // The filter really filters: the term is absent from the title.
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "title:gadgetron"])
        .assert()
        .code(0)
        .stdout(contains("0 matches (limit 10)"))
        .stdout(contains("_None._"));
}

/// Bare `-term` is NOT through the real binary (Run 2 finding 2): no more
/// `no such column` exit 1 — the doc containing the negated term is
/// excluded, the doc without it still matches.
#[test]
fn bare_minus_term_is_not_end_to_end() {
    let (registry, project) = sandbox();
    let t1 = new_ticket(&registry, &project, "Both terms");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", t1.as_str(), "desc", "set", "--allow-empty"])
        .write_stdin("flim sits next to other words\n")
        .assert()
        .code(0);
    let t2 = new_ticket(&registry, &project, "Flim only");
    ticket(&registry)
        .current_dir(project.path())
        .args(["task", t2.as_str(), "desc", "set", "--allow-empty"])
        .write_stdin("flim all by itself\n")
        .assert()
        .code(0);

    // Plain flim: both tickets match.
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "flim"])
        .assert()
        .code(0)
        .stdout(contains("2 matches (limit 10)"));

    // flim NOT other: only the flim-only ticket remains.
    let out = ticket(&registry)
        .current_dir(project.path())
        .args(["search", "flim -other"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let table = String::from_utf8(out).expect("utf8");
    assert!(
        table.contains("1 match (limit 10)"),
        "`flim -other` matches exactly one: {table}"
    );
    assert!(
        table.contains(&format!("| {t2} |")),
        "flim-only matches: {table}"
    );
    assert!(
        !table.contains(&format!("| {t1} |")),
        "the both-terms ticket is excluded by -other: {table}"
    );
}

/// The query-complexity cap through the real binary (Run 2 finding 3):
/// an over-cap OR chain is Invalid (exit 1) naming the cap instead of
/// burning CPU; an at-cap chain runs normally.
#[test]
fn over_cap_or_chains_exit_1_naming_the_cap() {
    let (registry, project) = sandbox();
    new_ticket(&registry, &project, "Cap probe");
    let or_chain = |terms: usize| {
        (1..=terms)
            .map(|n| format!("zt{n:02}"))
            .collect::<Vec<_>>()
            .join(" OR ")
    };
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", &or_chain(32)])
        .assert()
        .code(0)
        .stdout(contains("0 matches (limit 10)"));
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", &or_chain(33)])
        .assert()
        .code(1)
        .stderr(contains("error: search query too complex"))
        .stderr(contains("cap 32"))
        .stderr(contains("narrow"));
}

// --- sync --reindex --------------------------------------------------------------

#[test]
fn sync_reindex_rebuilds_a_wiped_index() {
    let (registry, project) = sandbox();
    new_ticket(&registry, &project, "Zorglub rebuild target");
    // Wipe the index behind the CLI's back (the corruption --reindex exists
    // to repair).
    db(&project).execute("DELETE FROM fts", ()).unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "zorglub"])
        .assert()
        .code(0)
        .stdout(contains("0 matches"));

    // Clean project: rebuild runs, audit stays clean, exit 0.
    ticket(&registry)
        .current_dir(project.path())
        .args(["sync", "--reindex"])
        .assert()
        .code(0)
        .stdout(contains("sync audit · TCK"))
        .stdout(contains("reindexed: 1 tickets (fts rebuilt)"));

    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "zorglub"])
        .assert()
        .code(0)
        .stdout(contains("1 match"));

    // --json carries the rebuilt count.
    let out = ticket(&registry)
        .current_dir(project.path())
        .args(["--json", "sync", "--reindex"])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let envelope: Value = serde_json::from_slice(&out).expect("envelope json");
    assert_eq!(envelope["data"]["reindexed"], 1);
}

/// The logged semantics: --reindex is a pure DB write, so mirror conflicts
/// can never block it — but the audit verdict (exit 2 while conflict
/// remains) is untouched: the conflict report and the rebuilt index land
/// together. (Since TCK-0017 a hand-edited ticket.md would simply be
/// imported — the drift that still exits 2 is a questions.md edit, which
/// is never imported, Q-034.)
#[test]
fn sync_reindex_runs_under_conflict_but_still_exits_2() {
    let (registry, project) = sandbox();
    let id = new_ticket(&registry, &project, "Zorglub under drift");
    // Hand-edit the generated questions.md view (drift the audit finds and
    // the importer must refuse).
    let task_dir = project.path().join("docs/tasks");
    let dir = std::fs::read_dir(&task_dir)
        .unwrap()
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("{id}-"))
        })
        .unwrap()
        .path();
    std::fs::write(dir.join("questions.md"), "<!-- hand edit -->\n").unwrap();

    db(&project).execute("DELETE FROM fts", ()).unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["sync", "--reindex"])
        .assert()
        .code(2)
        .stdout(contains("conflict: 1"))
        .stdout(contains("reindexed: 1 tickets (fts rebuilt)"));

    // The index WAS rebuilt despite the conflict exit.
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "zorglub"])
        .assert()
        .code(0)
        .stdout(contains("1 match"));
}

/// Plain `sync` never touches the index (the flag is the only path) — a
/// wiped index stays wiped without --reindex.
#[test]
fn sync_without_reindex_leaves_the_index_alone() {
    let (registry, project) = sandbox();
    new_ticket(&registry, &project, "Zorglub untouched");
    db(&project).execute("DELETE FROM fts", ()).unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["sync"])
        .assert()
        .code(0)
        .stdout(contains("clean: 1"));
    ticket(&registry)
        .current_dir(project.path())
        .args(["search", "zorglub"])
        .assert()
        .code(0)
        .stdout(contains("0 matches"));
}
