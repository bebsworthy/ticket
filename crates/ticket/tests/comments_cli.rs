//! TCK-0013 end-to-end tests through the real binary (real exit codes):
//! the add → show flow, multibyte anchor probes, the close/reopen/edit/
//! remove lifecycle, the list table and `--json` envelopes, the empty-stdin
//! error, and the store-path invariance observable from outside (revision
//! line byte-identical across comment ops; the mirror tree untouched).
//! Hermeticity: `$TICKET_REGISTRY` at a tempdir (child-process env), tempdir
//! projects.

use assert_cmd::Command;
use tempfile::{tempdir, TempDir};

#[path = "common/ids.rs"]
mod ids;

thread_local! {
    /// TCK-0128: this test's placeholder ↔ real id map. `run` learns every
    /// `task new` id and translates args/stdin; `stdout_of`/`stderr_of`
    /// translate real ids back, so assertions keep the placeholders
    /// (`TCK-0001` = the first ticket created).
    static IDS: ids::Ids = ids::Ids::new();
}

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
    let args: Vec<String> = IDS.with(|ids| args.iter().map(|arg| ids.real(arg)).collect());
    let stdin = IDS.with(|ids| ids.real(stdin));
    let mut cmd = ticket(registry);
    cmd.current_dir(project.path())
        .args(&args)
        .write_stdin(stdin);
    let result = cmd.assert();
    let creates = args
        .windows(2)
        .any(|pair| pair[0] == "task" && pair[1] == "new");
    if creates && result.get_output().status.success() {
        let stdout = String::from_utf8(result.get_output().stdout.clone()).expect("utf8");
        IDS.with(|ids| ids.learn_output(&stdout));
    }
    // TCK-0131: comment/question ids are random — learn them as
    // `c-00000N`/`q-00000N` placeholders.
    let adds = args
        .windows(2)
        .any(|pair| (pair[0] == "comment" || pair[0] == "question") && pair[1] == "add");
    if adds && result.get_output().status.success() {
        let stdout = String::from_utf8(result.get_output().stdout.clone()).expect("utf8");
        IDS.with(|ids| ids.learn_new_ids(&stdout));
    }
    result
}

fn stdout_of(result: &assert_cmd::assert::Assert) -> String {
    let output = result.get_output().stdout.clone();
    IDS.with(|ids| ids.fake(&String::from_utf8(output).expect("utf8 stdout")))
}

fn stderr_of(result: &assert_cmd::assert::Assert) -> String {
    let output = result.get_output().stderr.clone();
    IDS.with(|ids| ids.fake(&String::from_utf8(output).expect("utf8 stderr")))
}

/// New ticket + desc content; returns nothing (ids are TCK-0001…).
fn seed_ticket(registry: &TempDir, project: &TempDir, desc: &str, spec: &str) {
    run(registry, project, &["task", "new", "Comment flows"], "").code(0);
    run(
        registry,
        project,
        &["task", "TCK-0001", "desc", "set"],
        desc,
    )
    .code(0);
    if !spec.is_empty() {
        run(
            registry,
            project,
            &["task", "TCK-0001", "spec", "set"],
            spec,
        )
        .code(0);
    }
}

/// The full file tree of the project's task dir as (path, bytes) pairs —
/// the invariance probe's "no mirror writes" evidence.
fn task_tree(project: &TempDir) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    fn walk(dir: &std::path::Path, out: &mut Vec<(std::path::PathBuf, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.path().is_dir() {
                walk(&entry.path(), out);
            } else {
                let bytes = std::fs::read(entry.path()).unwrap();
                out.push((entry.path(), bytes));
            }
        }
    }
    let mut tree = Vec::new();
    walk(&project.path().join("docs").join("tasks"), &mut tree);
    tree.sort_by(|a, b| a.0.cmp(&b.0));
    tree
}

const DESC: &str = "alpha beta\n\ngamma delta\n";

// --- add → show ----------------------------------------------------------------

#[test]
fn add_prints_the_block_and_show_renders_the_section() {
    let (registry, project) = sandbox("TCK");
    seed_ticket(&registry, &project, DESC, "spec body\n");

    let out = run(
        &registry,
        &project,
        &[
            "task",
            "TCK-0001",
            "comment",
            "add",
            "--target",
            "desc",
            "--from",
            "L1-C1",
            "--to",
            "L1-C6",
            "--src-text",
            "alpha",
        ],
        "Cross-check matches, so no hint.",
    )
    .code(0);
    let stdout = stdout_of(&out);
    // TCK-0131: the new id leads alone on line 1.
    assert!(
        stdout.starts_with("c-000001\n> \"alpha\"  (L1-C1 → L1-C6 · @"),
        "{stdout}"
    );
    assert!(stdout.contains(" · drifted=false)\n\nCross-check matches, so no hint.  · open · "));
    assert_eq!(stderr_of(&out), "", "matching --src-text is silent");

    let show = run(&registry, &project, &["task", "TCK-0001"], "").code(0);
    let show = stdout_of(&show);
    assert!(show.contains("open comments: 1 · revision: "));
    assert!(show.contains("## Comments on description"));
    assert!(show.contains("> \"alpha\"  (L1-C1 → L1-C6 · @"));
    assert!(show.contains("Cross-check matches, so no hint.  · open · "));
    // The show's last line is the comment body line, ending in the header
    // datetime form (16 chars: YYYY-MM-DD HH:MM after `· open · `).
    let last = show.trim_end().rsplit('\n').next().unwrap();
    assert_eq!(
        last.len(),
        "Cross-check matches, so no hint.  · open · ".len() + 16,
        "body line with datetime: {last:?}"
    );
}

#[test]
fn add_on_multibyte_documents_anchors_by_char() {
    let (registry, project) = sandbox("TCK");
    let doc = "日本語テキスト\n👍 done\n";
    seed_ticket(&registry, &project, doc, "");

    // Chars, not bytes: line 1 has 7 chars → C3..C5 extracts 語テ.
    let out = run(
        &registry,
        &project,
        &[
            "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L1-C3", "--to",
            "L1-C5",
        ],
        "CJK anchor",
    )
    .code(0);
    assert!(stdout_of(&out).contains("> \"語テ\"  (L1-C3 → L1-C5 · @"));
    // Emoji = one char.
    let out = run(
        &registry,
        &project,
        &[
            "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L2-C1", "--to",
            "L2-C2",
        ],
        "emoji anchor",
    )
    .code(0);
    assert!(stdout_of(&out).contains("> \"👍\"  (L2-C1 → L2-C2 · @"));
    // Off-by-one in CHARS names the char bounds (line 1: 7 chars, 1..=8).
    let out = run(
        &registry,
        &project,
        &[
            "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L1-C9", "--to",
            "L1-C9",
        ],
        "x",
    )
    .code(1);
    assert!(stderr_of(&out)
        .contains("char 9 is out of range on line 1 — that line has 7 chars (valid chars: 1..=8)"));
}

#[test]
fn add_src_text_mismatch_warns_on_stderr_and_extracts() {
    let (registry, project) = sandbox("TCK");
    seed_ticket(&registry, &project, DESC, "");

    let out = run(
        &registry,
        &project,
        &[
            "task",
            "TCK-0001",
            "comment",
            "add",
            "--target",
            "desc",
            "--from",
            "L1-C1",
            "--to",
            "L1-C6",
            "--src-text",
            "wrong on purpose",
        ],
        "mismatch path",
    )
    .code(0);
    assert!(
        stdout_of(&out).contains("> \"alpha\"  ("),
        "extracted value renders: {}",
        stdout_of(&out)
    );
    assert!(
        stderr_of(&out).contains("hint: --src-text does not match the extracted anchor text"),
        "{}",
        stderr_of(&out)
    );
}

#[test]
fn empty_stdin_is_an_error() {
    let (registry, project) = sandbox("TCK");
    seed_ticket(&registry, &project, DESC, "");
    for stdin in ["", "\n   "] {
        let out = run(
            &registry,
            &project,
            &[
                "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L1-C1",
                "--to", "L1-C6",
            ],
            stdin,
        )
        .code(1);
        assert!(stderr_of(&out).contains("empty comment text"));
    }
    // edit via empty --text too.
    run(
        &registry,
        &project,
        &[
            "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L1-C1", "--to",
            "L1-C6",
        ],
        "seed",
    )
    .code(0);
    let out = run(
        &registry,
        &project,
        &[
            "task", "TCK-0001", "comment", "edit", "c-000001", "--text", "  ",
        ],
        "",
    )
    .code(1);
    assert!(stderr_of(&out).contains("empty comment text"));
}

// --- lifecycle through the binary ----------------------------------------------

#[test]
fn close_reopen_edit_remove_flows() {
    let (registry, project) = sandbox("TCK");
    seed_ticket(&registry, &project, DESC, "spec body\n");
    run(
        &registry,
        &project,
        &[
            "task", "TCK-0001", "comment", "add", "--target", "spec", "--from", "L1-C1", "--to",
            "L1-C10",
        ],
        "spec remark",
    )
    .code(0);

    let out = run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "close", "c-000001"],
        "",
    )
    .code(0);
    assert_eq!(stdout_of(&out), "c-000001 closed (spec @L1-C1→L1-C10)\n");
    // Closing again is a usage error naming the state.
    let out = run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "close", "c-000001"],
        "",
    )
    .code(1);
    assert!(stderr_of(&out).contains("already closed"));

    let out = run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "reopen", "c-000001"],
        "",
    )
    .code(0);
    assert_eq!(stdout_of(&out), "c-000001 reopened (spec @L1-C1→L1-C10)\n");

    // Show's closed collapse: close it again, the show collapses.
    run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "close", "c-000001"],
        "",
    )
    .code(0);
    let show = stdout_of(&run(&registry, &project, &["task", "TCK-0001"], "").code(0));
    assert!(show.contains("closed comments on spec: 1 (c-000001)"));
    assert!(show.contains("open comments: 0"));

    // Edit (stdin), edit (--text), remove.
    let out = run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "edit", "c-000001"],
        "edited over stdin",
    )
    .code(0);
    assert!(stdout_of(&out).contains("edited over stdin  · closed · "));
    let out = run(
        &registry,
        &project,
        &[
            "task",
            "TCK-0001",
            "comment",
            "edit",
            "c-000001",
            "--text",
            "edited by flag",
        ],
        "",
    )
    .code(0);
    assert!(stdout_of(&out).contains("edited by flag  · closed · "));

    let out = run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "remove", "c-000001"],
        "",
    )
    .code(0);
    assert_eq!(stdout_of(&out), "c-000001 removed (spec @L1-C1→L1-C10)\n");
    let show = stdout_of(&run(&registry, &project, &["task", "TCK-0001"], "").code(0));
    assert!(!show.contains("## Comments on"));
    assert!(show.contains("open comments: 0"));
    // Hidden from list; --all shows it.
    let list = stdout_of(
        &run(
            &registry,
            &project,
            &["task", "TCK-0001", "comment", "list"],
            "",
        )
        .code(0),
    );
    assert_eq!(
        list.trim_end(),
        "| ID | Target | Range | Status | Text |\n|---|---|---|---|---|"
    );
    let list = stdout_of(
        &run(
            &registry,
            &project,
            &["task", "TCK-0001", "comment", "list", "--all"],
            "",
        )
        .code(0),
    );
    assert!(list.contains("| c-000001 | spec | L1-C1 → L1-C10 | closed | edited by flag |"));

    // Ops on the removed comment: NotFound.
    let out = run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "close", "c-000001"],
        "",
    )
    .code(1);
    assert!(
        stderr_of(&out).contains("comment c-000001 not found on ticket TCK-0001"),
        "{}",
        stderr_of(&out)
    );
}

// --- list + json -----------------------------------------------------------------

#[test]
fn list_table_filters_and_json_envelope() {
    let (registry, project) = sandbox("TCK");
    seed_ticket(&registry, &project, DESC, "spec body\n");
    run(
        &registry,
        &project,
        &[
            "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L1-C1", "--to",
            "L1-C6",
        ],
        "first remark",
    )
    .code(0);
    run(
        &registry,
        &project,
        &[
            "task", "TCK-0001", "comment", "add", "--target", "spec", "--from", "L1-C1", "--to",
            "L1-C5",
        ],
        "second remark",
    )
    .code(0);
    run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "close", "c-000002"],
        "",
    )
    .code(0);

    let list = stdout_of(
        &run(
            &registry,
            &project,
            &["task", "TCK-0001", "comment", "list"],
            "",
        )
        .code(0),
    );
    assert_eq!(
        list.trim_end(),
        "| ID | Target | Range | Status | Text |\n|---|---|---|---|---|\n\
         | c-000001 | desc | L1-C1 → L1-C6 | open | first remark |\n\
         | c-000002 | spec | L1-C1 → L1-C5 | closed | second remark |"
    );
    let open = stdout_of(
        &run(
            &registry,
            &project,
            &["task", "TCK-0001", "comment", "list", "--status", "open"],
            "",
        )
        .code(0),
    );
    assert!(open.contains("c-000001") && !open.contains("c-000002"));
    let spec = stdout_of(
        &run(
            &registry,
            &project,
            &[
                "task", "TCK-0001", "comment", "list", "--target", "spec", "--status", "all",
            ],
            "",
        )
        .code(0),
    );
    assert!(spec.contains("c-000002") && !spec.contains("c-000001"));

    // JSON: envelope + full rows.
    let json = stdout_of(
        &run(
            &registry,
            &project,
            &[
                "--json", "task", "TCK-0001", "comment", "list", "--status", "open",
            ],
            "",
        )
        .code(0),
    );
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["data"]["total"], 1);
    assert_eq!(value["data"]["rows"][0]["id"], "c-000001");
    assert_eq!(value["data"]["rows"][0]["from"], "L1-C1");
    assert_eq!(value["data"]["rows"][0]["drifted"], false);

    // show --json carries the comments array.
    let json = stdout_of(&run(&registry, &project, &["--json", "task", "TCK-0001"], "").code(0));
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["data"]["comments"].as_array().unwrap().len(), 2);
    assert_eq!(value["data"]["open_comments"], 1);

    // add --json emits the SPEC §4.2 object.
    let json = stdout_of(
        &run(
            &registry,
            &project,
            &[
                "--json", "task", "TCK-0001", "comment", "add", "--target", "desc", "--from",
                "L3-C1", "--to", "L3-C6",
            ],
            "third",
        )
        .code(0),
    );
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["data"]["id"], "c-000003");
    assert_eq!(value["data"]["from"], "L3-C1");
    assert_eq!(value["data"]["src_text"], "gamma");
}

// --- invariance observable from the binary ----------------------------------------

#[test]
fn comment_ops_keep_the_revision_line_and_mirror_bytes_identical() {
    let (registry, project) = sandbox("TCK");
    seed_ticket(&registry, &project, DESC, "spec body\n");

    let show_before = stdout_of(&run(&registry, &project, &["task", "TCK-0001"], "").code(0));
    let revision_line = show_before
        .lines()
        .find(|line| line.contains("revision: "))
        .expect("revision line")
        .to_string();
    let tree_before = task_tree(&project);
    // One ticket's four files (history.log since TCK-0130); TCK-0133
    // retired the board-order file; TCK-h33c: plus init's task-dir
    // `.gitignore`.
    assert_eq!(tree_before.len(), 5, "mirror generated one ticket's files");

    run(
        &registry,
        &project,
        &[
            "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L1-C1", "--to",
            "L1-C6",
        ],
        "invariance probe",
    )
    .code(0);
    run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "close", "c-000001"],
        "",
    )
    .code(0);
    run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "reopen", "c-000001"],
        "",
    )
    .code(0);
    run(
        &registry,
        &project,
        &[
            "task", "TCK-0001", "comment", "edit", "c-000001", "--text", "edited",
        ],
        "",
    )
    .code(0);
    run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "remove", "c-000001"],
        "",
    )
    .code(0);

    let show_after = stdout_of(&run(&registry, &project, &["task", "TCK-0001"], "").code(0));
    let revision_after = show_after
        .lines()
        .find(|line| line.contains("revision: "))
        .expect("revision line")
        .to_string();
    assert_eq!(revision_after, revision_line, "revision untouched");
    // TCK-0131: the ONLY mirror write is the discussion log (one line per
    // op); every other file keeps its bytes.
    let tree_after: Vec<_> = task_tree(&project)
        .into_iter()
        .filter(|(path, _)| !path.ends_with("discussion.jsonl"))
        .collect();
    assert_eq!(tree_after, tree_before, "no other mirror writes");
    let log = task_tree(&project)
        .into_iter()
        .find(|(path, _)| path.ends_with("discussion.jsonl"))
        .expect("the log");
    assert_eq!(
        log.1.iter().filter(|b| **b == b'\n').count(),
        5,
        "one line per op"
    );

    // modified_at DID move (the meta line's modified segment) — compare via
    // --json where full precision is visible.
    let json = |args: &[&str]| {
        let out = stdout_of(&run(&registry, &project, args, "").code(0));
        serde_json::from_str::<serde_json::Value>(&out).unwrap()
    };
    let modified = json(&["--json", "task", "TCK-0001"])["data"]["ticket"]["modified_at"]
        .as_str()
        .unwrap()
        .to_string();
    run(
        &registry,
        &project,
        &[
            "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L1-C1", "--to",
            "L1-C2",
        ],
        "one more",
    )
    .code(0);
    let bumped = json(&["--json", "task", "TCK-0001"])["data"]["ticket"]["modified_at"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        bumped > modified,
        "modified_at bumps: {modified} -> {bumped}"
    );
    let tree_after: Vec<_> = task_tree(&project)
        .into_iter()
        .filter(|(path, _)| !path.ends_with("discussion.jsonl"))
        .collect();
    assert_eq!(tree_after, tree_before, "still no other mirror writes");
}

// --- guards ------------------------------------------------------------------------

#[test]
fn soft_deleted_ticket_refuses_and_lists_via_the_binary() {
    let (registry, project) = sandbox("TCK");
    seed_ticket(&registry, &project, DESC, "");
    run(
        &registry,
        &project,
        &[
            "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L1-C1", "--to",
            "L1-C6",
        ],
        "kept",
    )
    .code(0);
    run(&registry, &project, &["task", "TCK-0001", "delete"], "").code(0);
    for args in [
        vec![
            "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L1-C1", "--to",
            "L1-C6",
        ],
        vec!["task", "TCK-0001", "comment", "close", "c-000001"],
        vec![
            "task", "TCK-0001", "comment", "edit", "c-000001", "--text", "x",
        ],
        vec!["task", "TCK-0001", "comment", "remove", "c-000001"],
    ] {
        let out = run(&registry, &project, &args, "body").code(1);
        assert!(
            stderr_of(&out).contains("is deleted") && stderr_of(&out).contains("restore"),
            "{args:?}: {}",
            stderr_of(&out)
        );
    }
    let list = run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "list"],
        "",
    )
    .code(0);
    assert!(stdout_of(&list).contains("c-000001"));
}

#[test]
fn unknown_cid_and_unknown_ticket_via_the_binary() {
    let (registry, project) = sandbox("TCK");
    seed_ticket(&registry, &project, DESC, "");
    let out = run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "close", "c-999999"],
        "",
    )
    .code(1);
    assert!(
        stderr_of(&out).contains("comment c-999999 not found on ticket TCK-0001"),
        "{}",
        stderr_of(&out)
    );
    let out = run(
        &registry,
        &project,
        &[
            "task", "TCK-0042", "comment", "add", "--target", "desc", "--from", "L1-C1", "--to",
            "L1-C1",
        ],
        "x",
    )
    .code(1);
    assert!(stderr_of(&out).contains("ticket TCK-0042 not found"));
    // Bad target / bad status: deterministic Invalid errors.
    let out = run(
        &registry,
        &project,
        &[
            "task", "TCK-0001", "comment", "add", "--target", "title", "--from", "L1-C1", "--to",
            "L1-C2",
        ],
        "x",
    )
    .code(1);
    assert!(stderr_of(&out).contains("must be one of desc|spec"));
    let out = run(
        &registry,
        &project,
        &["task", "TCK-0001", "comment", "list", "--status", "bogus"],
        "",
    )
    .code(1);
    assert!(stderr_of(&out).contains("must be one of open|closed|all"));
}

#[test]
fn validation_errors_name_the_real_bounds_via_the_binary() {
    let (registry, project) = sandbox("TCK");
    seed_ticket(&registry, &project, DESC, "");

    let probes: [(&[&str], &str); 5] = [
        (
            &[
                "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L4-C1",
                "--to", "L4-C1",
            ],
            "line 4 is out of range — the description has 3 lines (valid lines: 1..=3)",
        ),
        (
            &[
                "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L0-C1",
                "--to", "L1-C1",
            ],
            "line 0 is out of range",
        ),
        (
            &[
                "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L1-C12",
                "--to", "L1-C12",
            ],
            "char 12 is out of range on line 1 — that line has 10 chars (valid chars: 1..=11)",
        ),
        (
            &[
                "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L3-C1",
                "--to", "L1-C11",
            ],
            "the anchor end L1-C11 precedes its start L3-C1",
        ),
        (
            &[
                "task", "TCK-0001", "comment", "add", "--target", "spec", "--from", "L1-C1",
                "--to", "L1-C1",
            ],
            "the spec of this ticket is empty",
        ),
    ];
    for (args, message) in probes {
        let out = run(&registry, &project, args, "x").code(1);
        assert!(
            stderr_of(&out).contains(message),
            "{args:?}: {}",
            stderr_of(&out)
        );
    }

    // An empty-desc ticket names the description.
    run(&registry, &project, &["task", "new", "Empty desc"], "").code(0);
    let out = run(
        &registry,
        &project,
        &[
            "task", "TCK-0002", "comment", "add", "--target", "desc", "--from", "L1-C1", "--to",
            "L1-C1",
        ],
        "x",
    )
    .code(1);
    assert!(
        stderr_of(&out).contains("the description of this ticket is empty"),
        "{}",
        stderr_of(&out)
    );
    // JSON mode carries the error envelope.
    let out = run(
        &registry,
        &project,
        &[
            "--json", "task", "TCK-0002", "comment", "add", "--target", "desc", "--from", "L1-C1",
            "--to", "L1-C1",
        ],
        "x",
    )
    .code(1);
    let value: serde_json::Value = serde_json::from_str(&stdout_of(&out)).unwrap();
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["code"], "invalid");
    assert!(value["error"]["message"]
        .as_str()
        .unwrap()
        .contains("is empty"));
}
