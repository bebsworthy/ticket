//! TCK-0014 end-to-end tests through the real binary (real exit codes):
//! the summary-line extension (exact bytes, with and without comments),
//! shifted anchors visible in `show` (not drifted), the drifted rendering
//! after a heavy rewrite, un-drift on restore, and the fuzzy path keeping
//! the original quote. The store/transactional layer lives in `reanchor.rs`.
//!
//! Hermeticity: `$TICKET_REGISTRY` at a tempdir (child-process env), tempdir
//! projects (the `comments_cli.rs` convention).

use assert_cmd::Command;
use serde_json::Value;
use tempfile::{tempdir, TempDir};

fn ticket(registry: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("ticket").expect("cargo builds the ticket binary");
    cmd.env("TICKET_REGISTRY", registry.path().join("projects.toml"))
        // TCK-0137: hermetic actor (no developer git identity).
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("TICKET_ACTOR")
        .env_remove("TICKET_PROJECT");
    cmd
}

fn sandbox(shortcode: &str) -> (TempDir, TempDir) {
    let registry = tempdir().unwrap();
    let project = tempdir().unwrap();
    ticket(&registry)
        .current_dir(project.path())
        .args(["init", shortcode])
        .assert()
        .code(0);
    (registry, project)
}

fn run(
    registry: &TempDir,
    project: &TempDir,
    args: &[&str],
    stdin: &str,
) -> assert_cmd::assert::Assert {
    // TCK-0128: every test drives ONE ticket; `TCK-0001` is a placeholder
    // for its (random hash) id, read back from the mirror directory.
    let args: Vec<String> = args
        .iter()
        .map(|arg| {
            if *arg == "TCK-0001" {
                only_id(project)
            } else {
                arg.to_string()
            }
        })
        .collect();
    let mut cmd = ticket(registry);
    cmd.current_dir(project.path())
        .args(&args)
        .write_stdin(stdin);
    cmd.assert()
}

/// The id of the project's only ticket (its `<ID>-<slug>` directory).
fn only_id(project: &TempDir) -> String {
    let mut ids: Vec<String> = std::fs::read_dir(project.path().join("docs/tasks"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| {
            ticket::mirror::dir_ticket_id(&entry.file_name().to_string_lossy(), "TCK")
                .map(str::to_string)
        })
        .collect();
    ids.dedup();
    assert_eq!(ids.len(), 1, "one ticket per test: {ids:?}");
    ids.remove(0)
}

fn stdout_of(result: &assert_cmd::assert::Assert) -> String {
    let output = result.get_output().stdout.clone();
    String::from_utf8(output).expect("utf8 stdout")
}

fn add_desc_comment(registry: &TempDir, project: &TempDir, from: &str, to: &str, text: &str) {
    run(
        registry,
        project,
        &[
            "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", from, "--to", to,
        ],
        text,
    )
    .code(0);
}

/// The `task show --json` envelope: the ticket row (documents, hashes,
/// revision) plus the SPEC §4.2 comments array.
fn show_json(registry: &TempDir, project: &TempDir) -> Value {
    let out = stdout_of(&run(registry, project, &["--json", "task", "TCK-0001"], ""));
    let value: Value = serde_json::from_str(&out).unwrap();
    value["data"].clone()
}

fn show_markdown(registry: &TempDir, project: &TempDir) -> String {
    stdout_of(&run(registry, project, &["task", "TCK-0001"], ""))
}

fn set_desc(registry: &TempDir, project: &TempDir, body: &str) -> String {
    stdout_of(&run(
        registry,
        project,
        &["task", "TCK-0001", "desc", "set"],
        body,
    ))
}

/// `desc set` on a ticket with anchored comments: the summary line is the
/// frozen TCK-0006 line plus the exact ` · comments: 2 re-anchored (0
/// fuzzy), 0 drifted` segment, and `show` renders the SHIFTED anchor (not
/// drifted) — the TCK-0013 render and the persisted column agree.
#[test]
fn shifted_anchors_show_up_after_an_insert_before() {
    let (registry, project) = sandbox("TCK");
    run(&registry, &project, &["task", "new", "Anchors"], "").code(0);
    set_desc(&registry, &project, "alpha beta\ngamma delta\n");
    add_desc_comment(&registry, &project, "L1-C1", "L1-C6", "watch alpha");
    add_desc_comment(&registry, &project, "L2-C1", "L2-C6", "watch gamma");
    let before = show_json(&registry, &project);
    let old_hash = before["ticket"]["desc_hash"].as_str().unwrap().to_string();
    let old_revision = before["ticket"]["revision"].as_str().unwrap().to_string();

    let stdout = set_desc(&registry, &project, "NEW TOP\nalpha beta\ngamma delta\n");
    let after = show_json(&registry, &project);
    let new_hash = after["ticket"]["desc_hash"].as_str().unwrap().to_string();
    let new_revision = after["ticket"]["revision"].as_str().unwrap().to_string();
    let expected = format!(
        "desc: 2 → 3 lines · hash {}→{} · rev {}→{} · comments: 2 re-anchored (0 fuzzy), 0 \
         drifted\n",
        &old_hash[..4],
        &new_hash[..4],
        &old_revision[..8],
        &new_revision[..8],
    );
    assert_eq!(stdout, expected, "the summary line is exact");

    let show = show_markdown(&registry, &project);
    assert!(show.contains(&format!(
        "> \"alpha\"  (L2-C1 → L2-C6 · @{} · drifted=false)",
        &new_hash[..4]
    )));
    assert!(show.contains(&format!(
        "> \"gamma\"  (L3-C1 → L3-C6 · @{} · drifted=false)",
        &new_hash[..4]
    )));
    assert!(!show.contains("(drifted"));
    // The JSON view agrees (read-time drifted=false, fresh ranges).
    for comment in after["comments"].as_array().unwrap() {
        assert_eq!(comment["drifted"], false);
    }
}

/// A zero-comment write keeps the plain TCK-0006 summary line byte-for-byte
/// (no comments segment).
#[test]
fn zero_comment_write_prints_the_plain_summary_line() {
    let (registry, project) = sandbox("TCK");
    run(&registry, &project, &["task", "new", "No comments"], "").code(0);
    set_desc(&registry, &project, "first body\n");
    let before = show_json(&registry, &project);
    let old_hash = before["ticket"]["desc_hash"].as_str().unwrap().to_string();
    let old_revision = before["ticket"]["revision"].as_str().unwrap().to_string();

    let stdout = set_desc(&registry, &project, "first body\nsecond body\n");
    let after = show_json(&registry, &project);
    let new_hash = after["ticket"]["desc_hash"].as_str().unwrap().to_string();
    let new_revision = after["ticket"]["revision"].as_str().unwrap().to_string();
    let expected = format!(
        "desc: 1 → 2 lines · hash {}→{} · rev {}→{}\n",
        &old_hash[..4],
        &new_hash[..4],
        &old_revision[..8],
        &new_revision[..8],
    );
    assert_eq!(stdout, expected);
    assert!(!stdout.contains("comments:"));
}

/// A heavy rewrite drifts the comment: the summary names it, `show` renders
/// the `(drifted · @hash)` form with no quote/range — and restoring the
/// original document UN-DRIFTS it (fresh anchor, same quote).
#[test]
fn heavy_rewrite_drifts_and_restoring_un_drifts() {
    let (registry, project) = sandbox("TCK");
    run(&registry, &project, &["task", "new", "Drift"], "").code(0);
    let original = "The cat jumps on the table\nThe end\n";
    set_desc(&registry, &project, original);
    add_desc_comment(
        &registry,
        &project,
        "L1-C1",
        "L1-C27",
        "about the first line",
    );
    let pinned = show_json(&registry, &project);
    let pinned_hash = pinned["ticket"]["desc_hash"].as_str().unwrap().to_string();

    let stdout = set_desc(
        &registry,
        &project,
        "Completely unrelated prose here\nBye\n",
    );
    assert!(
        stdout
            .trim_end()
            .ends_with("comments: 0 re-anchored (0 fuzzy), 1 drifted"),
        "{stdout}"
    );
    let show = show_markdown(&registry, &project);
    assert!(show.contains(&format!("(drifted · @{})", &pinned_hash[..4])));
    assert!(!show.contains("> \""), "no quote when drifted");
    assert!(
        show.contains("about the first line"),
        "the comment is still readable"
    );
    let drifted = show_json(&registry, &project);
    assert_eq!(drifted["comments"][0]["drifted"], true);

    // Restore: drift is not terminal.
    let stdout = set_desc(&registry, &project, original);
    assert!(
        stdout
            .trim_end()
            .ends_with("comments: 1 re-anchored (0 fuzzy), 0 drifted"),
        "{stdout}"
    );
    let after = show_json(&registry, &project);
    let new_hash = after["ticket"]["desc_hash"].as_str().unwrap().to_string();
    assert_eq!(
        new_hash, pinned_hash,
        "restoring the bytes restores the hash"
    );
    let show = show_markdown(&registry, &project);
    assert!(show.contains(&format!(
        "> \"The cat jumps on the table\"  (L1-C1 → L1-C27 · @{} · drifted=false)",
        &new_hash[..4]
    )));
}

/// Verifier Finding 1 (regression, the exact repro): a comment quoting
/// `abcdefghij` (L1-C1→L1-C11) on `abcdefghij\nzz\n`, then `desc set` to
/// `short\n`. The write SUCCEEDS (exit 0 — it used to panic with a slice
/// out of range at exit 101 and could never land), the summary names the
/// drift, and `show` renders the drifted comment with its stale range.
#[test]
fn shortening_below_the_quote_length_drifts_instead_of_panicking() {
    let (registry, project) = sandbox("TCK");
    run(&registry, &project, &["task", "new", "Shrink"], "").code(0);
    set_desc(&registry, &project, "abcdefghij\nzz\n");
    add_desc_comment(
        &registry,
        &project,
        "L1-C1",
        "L1-C11",
        "watch the long line",
    );
    let pinned = show_json(&registry, &project);
    let pinned_hash = pinned["ticket"]["desc_hash"].as_str().unwrap().to_string();

    let stdout = stdout_of(
        &run(
            &registry,
            &project,
            &["task", "TCK-0001", "desc", "set"],
            "short\n",
        )
        .code(0),
    );
    assert!(
        stdout
            .trim_end()
            .ends_with("comments: 0 re-anchored (0 fuzzy), 1 drifted"),
        "{stdout}"
    );
    let show = show_markdown(&registry, &project);
    assert!(show.contains(&format!("(drifted · @{})", &pinned_hash[..4])));
    assert!(!show.contains("> \""), "no quote when drifted");
    assert!(show.contains("watch the long line"), "still readable");
    let after = show_json(&registry, &project);
    assert_eq!(after["comments"][0]["drifted"], true);
    assert_eq!(after["comments"][0]["from"], "L1-C1", "stale range kept");
    assert_eq!(after["comments"][0]["to"], "L1-C11");
}

/// A mild rename inside the span rides the fuzzy phase: the summary names
/// the fuzzy count and `show` keeps the ORIGINAL quote (the human's
/// reference) with fresh positions.
#[test]
fn mild_rename_is_fuzzy_reanchored_with_the_original_quote() {
    let (registry, project) = sandbox("TCK");
    run(&registry, &project, &["task", "new", "Fuzzy"], "").code(0);
    set_desc(&registry, &project, "The cat jumps on the table\n");
    add_desc_comment(&registry, &project, "L1-C1", "L1-C27", "typo watch");

    let stdout = set_desc(&registry, &project, "The dog jumps on the table\n");
    assert!(
        stdout
            .trim_end()
            .ends_with("comments: 1 re-anchored (1 fuzzy), 0 drifted"),
        "{stdout}"
    );
    let after = show_json(&registry, &project);
    let new_hash = after["ticket"]["desc_hash"].as_str().unwrap().to_string();
    assert_eq!(after["comments"][0]["drifted"], false);
    assert_eq!(after["comments"][0]["from"], "L1-C1");
    assert_eq!(after["comments"][0]["to"], "L1-C27");
    let show = show_markdown(&registry, &project);
    assert!(show.contains(&format!(
        "> \"The cat jumps on the table\"  (L1-C1 → L1-C27 · @{} · drifted=false)",
        &new_hash[..4]
    )));
}

/// `desc append` rides the same store path: a pure append keeps every
/// anchor's positions identical (the fast path) and says so.
#[test]
fn desc_append_keeps_anchor_positions() {
    let (registry, project) = sandbox("TCK");
    run(&registry, &project, &["task", "new", "Append"], "").code(0);
    set_desc(&registry, &project, "alpha beta\n");
    add_desc_comment(&registry, &project, "L1-C1", "L1-C6", "stays put");

    let stdout = stdout_of(&run(
        &registry,
        &project,
        &["task", "TCK-0001", "desc", "append"],
        "appended tail\n",
    ));
    assert!(
        stdout
            .trim_end()
            .ends_with("comments: 1 re-anchored (0 fuzzy), 0 drifted"),
        "{stdout}"
    );
    let after = show_json(&registry, &project);
    assert_eq!(
        after["comments"][0]["from"], "L1-C1",
        "identical positions under a pure append"
    );
    assert_eq!(after["comments"][0]["to"], "L1-C6");
    assert_eq!(after["comments"][0]["drifted"], false);
}
