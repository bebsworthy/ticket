//! TCK-0007 end-to-end tests through the real binary (real exit codes):
//! sugar equivalence at the stdout-byte level, the spec-exact cycle warning
//! line (2-cycle, 4-cycle, DAG silence), the `links` view in markdown and
//! JSON, the error matrix, the TCK-0005 invariance (ticket rows
//! byte-identical across link ops, read back over raw SQL), and the purge
//! cascade re-verified with CLI-created links. Hermeticity: tempdir
//! registry/project per test (`task_cli.rs` convention).

use assert_cmd::Command;
use predicates::prelude::PredicateBooleanExt;
use predicates::str::{contains, is_empty};
use rusqlite::Connection;
use tempfile::{tempdir, TempDir};

#[path = "common/ids.rs"]
mod ids;

thread_local! {
    /// TCK-0128: one placeholder map per project root (`TCK-0001` = the
    /// project's first created ticket) — ids are random hash ids.
    static IDS: std::cell::RefCell<std::collections::HashMap<std::path::PathBuf, ids::Ids>> =
        Default::default();
}

/// Rewrite the placeholders of `project` in `text` to its real ids.
fn r(project: &TempDir, text: &str) -> String {
    IDS.with(|map| {
        map.borrow()
            .get(project.path())
            .map(|ids| ids.real(text))
            .unwrap_or_else(|| text.to_string())
    })
}

/// `r` over an argv.
fn rargs(project: &TempDir, args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| r(project, arg)).collect()
}

/// Rewrite the real ids of `project` in `text` back to placeholders.
fn f(project: &TempDir, text: &str) -> String {
    IDS.with(|map| {
        map.borrow()
            .get(project.path())
            .map(|ids| ids.fake(text))
            .unwrap_or_else(|| text.to_string())
    })
}

/// A cycle as the engine reports it: rotated to start at the smallest REAL
/// id, closed back to it, joined with ` → ` (placeholders).
fn rotated(project: &TempDir, ring: &[&str]) -> Vec<String> {
    let start = (0..ring.len())
        .min_by_key(|index| r(project, ring[*index]))
        .unwrap();
    let mut out: Vec<String> = (0..ring.len())
        .map(|k| ring[(start + k) % ring.len()].to_string())
        .collect();
    out.push(out[0].clone());
    out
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

/// Fresh registry tempdir + initialized project; returns (registry, project).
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

fn db(project: &TempDir) -> Connection {
    Connection::open(project.path().join(".ticket").join("ticket.db")).unwrap()
}

fn create_one(registry: &TempDir, project: &TempDir, title: &str) -> String {
    let out = ticket(registry)
        .current_dir(project.path())
        .args(["task", "new", title])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(out).expect("utf8 stdout");
    let id = text
        .lines()
        .next()
        .unwrap_or_else(|| panic!("task new printed no ID line: {text:?}"))
        .to_string();
    IDS.with(|map| {
        map.borrow_mut()
            .entry(project.path().to_path_buf())
            .or_default()
            .learn(&id)
    });
    id
}

/// Run one link command and return (exit-relevant) stdout bytes.
fn link(registry: &TempDir, project: &TempDir, args: &[&str]) -> assert_cmd::assert::Assert {
    ticket(registry)
        .current_dir(project.path())
        .args(["task"])
        .args(rargs(project, args))
        .assert()
}

// --- sugar equivalence ------------------------------------------------------------

#[test]
fn sugar_spellings_print_identical_stdout_and_one_row() {
    // `A link add blocked-by B` ≡ `B link add blocks A`: identical stdout
    // bytes, one (B, A) row.
    let (reg_a, proj_a) = sandbox("TCK");
    create_one(&reg_a, &proj_a, "First");
    create_one(&reg_a, &proj_a, "Second");
    let out_a = link(
        &reg_a,
        &proj_a,
        &["TCK-0001", "link", "add", "blocked-by", "TCK-0002"],
    )
    .code(0)
    .get_output()
    .stdout
    .clone();

    let (reg_b, proj_b) = sandbox("TCK");
    create_one(&reg_b, &proj_b, "First");
    create_one(&reg_b, &proj_b, "Second");
    let out_b = link(
        &reg_b,
        &proj_b,
        &["TCK-0002", "link", "add", "blocks", "TCK-0001"],
    )
    .code(0)
    .get_output()
    .stdout
    .clone();

    let text_a = String::from_utf8(out_a).unwrap();
    let text_b = String::from_utf8(out_b).unwrap();
    assert_eq!(
        f(&proj_a, &text_a),
        f(&proj_b, &text_b),
        "byte-identical output for the two sugar spellings (up to the random ids)"
    );
    assert_eq!(text_a, r(&proj_a, "link added: TCK-0002 blocks TCK-0001\n"));
    assert_eq!(text_b, r(&proj_b, "link added: TCK-0002 blocks TCK-0001\n"));
    for proj in [&proj_a, &proj_b] {
        let conn = db(proj);
        let (rows, stored): (i64, i64) = conn
            .query_row(
                &r(
                    proj,
                    "SELECT (SELECT COUNT(*) FROM blocks), (SELECT COUNT(*) FROM blocks \
                     WHERE blocker = 'TCK-0002' AND blocked = 'TCK-0001')",
                ),
                (),
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((rows, stored), (1, 1));
    }

    // Sugar removal finds the stored direction from either side.
    link(
        &reg_a,
        &proj_a,
        &["TCK-0001", "link", "remove", "blocked-by", "TCK-0002"],
    )
    .code(0)
    .stdout(contains(r(
        &proj_a,
        "link removed: TCK-0002 blocks TCK-0001",
    )));
    let conn = db(&proj_a);
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM blocks", (), |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

// --- cycle warning -----------------------------------------------------------------

#[test]
fn cycle_warning_is_spec_exact_and_warned_once() {
    let (registry, project) = sandbox("TCK");
    create_one(&registry, &project, "One");
    create_one(&registry, &project, "Two");

    // DAG edge: summary line only, no warning.
    let out = link(
        &registry,
        &project,
        &["TCK-0001", "link", "add", "blocks", "TCK-0002"],
    )
    .code(0)
    .get_output()
    .stdout
    .clone();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        r(&project, "link added: TCK-0001 blocks TCK-0002\n")
    );

    // Closing edge: summary line + exactly one spec-exact warning line.
    let out = link(
        &registry,
        &project,
        &["TCK-0002", "link", "add", "blocks", "TCK-0001"],
    )
    .code(0)
    .get_output()
    .stdout
    .clone();
    let text = String::from_utf8(out).unwrap();
    // The ring is rotated to its smallest (random) id.
    let ring = rotated(&project, &["TCK-0001", "TCK-0002"]);
    assert_eq!(
        text,
        r(
            &project,
            &format!(
                "link added: TCK-0002 blocks TCK-0001\n\
                 ⚠ blocks cycle detected: {}\n",
                ring.join(" → ")
            )
        )
    );
    assert_eq!(text.matches('⚠').count(), 1);

    // Rebuild the cycle via the sugar direction and check the JSON cycle
    // array: strip both edges, re-add edge one (no cycle), then the
    // closing edge via blocked-by.
    for (id, other) in [("TCK-0001", "TCK-0002"), ("TCK-0002", "TCK-0001")] {
        ticket(&registry)
            .current_dir(project.path())
            .args(rargs(
                &project,
                &["--json", "task", id, "link", "remove", "blocks", other],
            ))
            .assert()
            .code(0);
    }
    ticket(&registry)
        .current_dir(project.path())
        .args(rargs(
            &project,
            &[
                "--json", "task", "TCK-0001", "link", "add", "blocks", "TCK-0002",
            ],
        ))
        .assert()
        .code(0)
        .stdout(contains(r#""cycle""#).not());
    ticket(&registry)
        .current_dir(project.path())
        .args(rargs(
            &project,
            &[
                "--json",
                "task",
                "TCK-0001",
                "link",
                "add",
                "blocked-by",
                "TCK-0002",
            ],
        ))
        .assert()
        .code(0)
        .stdout(contains(r(
            &project,
            &format!(r#""cycle":["{}"]"#, ring.join(r#"",""#)),
        )));
}

#[test]
fn four_cycle_warns_links_terminates_and_dag_edges_stay_silent() {
    let (registry, project) = sandbox("TCK");
    for title in ["One", "Two", "Three", "Four"] {
        create_one(&registry, &project, title);
    }
    // A three-edge chain is a DAG: every add prints the summary line ONLY.
    for (a, b) in [
        ("TCK-0001", "TCK-0002"),
        ("TCK-0002", "TCK-0003"),
        ("TCK-0003", "TCK-0004"),
    ] {
        let out = link(&registry, &project, &[a, "link", "add", "blocks", b])
            .code(0)
            .get_output()
            .stdout
            .clone();
        let text = String::from_utf8(out).unwrap();
        assert_eq!(
            text,
            r(&project, &format!("link added: {a} blocks {b}\n")),
            "DAG edge prints the summary line only, no warning"
        );
    }

    // Close the 4-cycle.
    link(
        &registry,
        &project,
        &["TCK-0004", "link", "add", "blocks", "TCK-0001"],
    )
    .code(0)
    .stdout(contains(r(
        &project,
        "link added: TCK-0004 blocks TCK-0001",
    )))
    .stdout(contains(r(
        &project,
        &format!(
            "⚠ blocks cycle detected: {}",
            rotated(&project, &["TCK-0001", "TCK-0002", "TCK-0003", "TCK-0004"]).join(" → ")
        ),
    )));

    // `links` terminates on every node of the cyclic graph.
    for k in 1..=4 {
        link(&registry, &project, &[&format!("TCK-{k:04}"), "links"])
            .code(0)
            .stdout(contains("· links"));
    }
}

// --- links view ----------------------------------------------------------------------

#[test]
fn links_view_renders_in_markdown_and_json() {
    let (registry, project) = sandbox("TCK");
    create_one(&registry, &project, "Links hub");
    create_one(
        &registry,
        &project,
        "Drift detection between the database and the mirror",
    );
    create_one(&registry, &project, "Third");
    link(
        &registry,
        &project,
        &["TCK-0001", "link", "add", "blocks", "TCK-0002"],
    )
    .code(0);
    link(
        &registry,
        &project,
        &["TCK-0001", "link", "add", "related", "TCK-0003"],
    )
    .code(0);
    link(
        &registry,
        &project,
        &["TCK-0003", "link", "add", "blocks", "TCK-0001"],
    )
    .code(0);

    let out = link(&registry, &project, &["TCK-0001", "links"])
        .code(0)
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(out).unwrap();
    assert_eq!(
        f(&project, &text),
        format!(
            "# TCK-0001 · links\n\nblocks:      {}\nblocked-by:  {}\nrelated:     {}\nparent:      -\nchildren:    -\n",
            "TCK-0002 (Drift detection between the database and…)",
            "TCK-0003 (Third)",
            "TCK-0003 (Third)",
        ),
        "spec-exact view: header, aligned labels, inline titles"
    );

    // JSON mode: three arrays of {id, title} (full, untruncated titles).
    ticket(&registry)
        .current_dir(project.path())
        .args(rargs(&project, &["--json", "task", "TCK-0001", "links"]))
        .assert()
        .code(0)
        .stdout(contains(r(&project, r#""id":"TCK-0001""#)))
        .stdout(contains(r(&project, r#""blocks":[{"id":"TCK-0002","title":"Drift detection between the database and the mirror"}]"#)))
        .stdout(contains(r(&project, r#""blocked_by":[{"id":"TCK-0003","title":"Third"}]"#)))
        .stdout(contains(r(&project, r#""related":[{"id":"TCK-0003","title":"Third"}]"#)));

    // Post-ID --json folds into the envelope (two-stage re-parse path);
    // object keys are alphabetical (serde_json default) — assert the
    // envelope head and the payload keys, not their order.
    ticket(&registry)
        .current_dir(project.path())
        .args(rargs(&project, &["task", "TCK-0001", "links", "--json"]))
        .assert()
        .code(0)
        .stdout(contains(r#"{"ok":true,"data":{"blocked_by""#))
        .stdout(contains(r(&project, r#""id":"TCK-0001""#)))
        .stdout(contains(r(
            &project,
            r#""related":[{"id":"TCK-0003","title":"Third"}]}"#,
        )));
}

// --- error matrix ----------------------------------------------------------------------

#[test]
fn link_error_matrix() {
    let (registry, project) = sandbox("TCK");
    create_one(&registry, &project, "One");
    create_one(&registry, &project, "Two");
    create_one(&registry, &project, "Three");
    link(
        &registry,
        &project,
        &["TCK-0001", "link", "add", "blocks", "TCK-0002"],
    )
    .code(0);

    // Self-link.
    link(
        &registry,
        &project,
        &["TCK-0001", "link", "add", "related", "TCK-0001"],
    )
    .code(1)
    .stdout(is_empty())
    .stderr(contains(r(
        &project,
        "cannot link ticket TCK-0001 to itself",
    )));

    // Unknown other id.
    link(
        &registry,
        &project,
        &["TCK-0001", "link", "add", "blocks", "TCK-9999"],
    )
    .code(1)
    .stderr(contains(r(&project, "ticket TCK-9999 not found")));

    // Unknown from id.
    link(
        &registry,
        &project,
        &["TCK-9999", "link", "add", "blocks", "TCK-0001"],
    )
    .code(1)
    .stderr(contains(r(&project, "ticket TCK-9999 not found")));

    // Cross-project shortcode (and prefix-less junk).
    for other in ["PRJ-0002", "junk"] {
        link(
            &registry,
            &project,
            &["TCK-0001", "link", "add", "blocks", other],
        )
        .code(1)
        .stdout(is_empty())
        .stderr(contains("cannot link across projects"))
        .stderr(contains("TCK"));
    }

    // Duplicate edge.
    link(
        &registry,
        &project,
        &["TCK-0001", "link", "add", "blocks", "TCK-0002"],
    )
    .code(1)
    .stdout(is_empty())
    .stderr(contains(r(
        &project,
        "link already exists: TCK-0001 blocks TCK-0002",
    )));

    // Tombstoned target: --all + restore hints (soft delete keeps links —
    // the existing TCK-0001→TCK-0002 edge survives the tombstone).
    ticket(&registry)
        .current_dir(project.path())
        .args(rargs(&project, &["task", "TCK-0002", "delete"]))
        .assert()
        .code(0);
    link(
        &registry,
        &project,
        &["TCK-0003", "link", "add", "blocks", "TCK-0002"],
    )
    .code(1)
    .stdout(is_empty())
    .stderr(contains(r(
        &project,
        "cannot link to deleted ticket TCK-0002",
    )))
    .stderr(contains("`ticket list --all`"))
    .stderr(contains(r(&project, "`ticket task TCK-0002 restore`")));
    // The pre-existing edge is still visible through `links` (soft delete
    // keeps links) — the row survived, with its title.
    link(&registry, &project, &["TCK-0001", "links"])
        .code(0)
        .stdout(contains(r(&project, "TCK-0002 (Two)")));

    // Invalid kind.
    link(
        &registry,
        &project,
        &["TCK-0001", "link", "add", "blockedby", "TCK-0003"],
    )
    .code(1)
    .stdout(is_empty())
    .stderr(contains("invalid link kind \"blockedby\""))
    .stderr(contains("blocks|blocked-by|related"));

    // Removing an edge that does not exist names it.
    link(
        &registry,
        &project,
        &["TCK-0001", "link", "remove", "related", "TCK-0003"],
    )
    .code(1)
    .stdout(is_empty())
    .stderr(contains(r(
        &project,
        "no such link: TCK-0001 related TCK-0003",
    )));
    link(
        &registry,
        &project,
        &["TCK-0002", "link", "remove", "blocked-by", "TCK-0003"],
    )
    .code(1)
    .stderr(contains(r(
        &project,
        "no such link: TCK-0002 blocked-by TCK-0003",
    )));

    // JSON error envelope on one representative failure.
    ticket(&registry)
        .current_dir(project.path())
        .args(rargs(
            &project,
            &[
                "--json", "task", "TCK-0001", "link", "add", "blocks", "TCK-0001",
            ],
        ))
        .assert()
        .code(1)
        .stdout(contains(r#""code":"invalid""#))
        .stderr(is_empty());
}

// --- invariance + purge -------------------------------------------------------------------

#[test]
fn link_ops_leave_ticket_rows_byte_identical() {
    let (registry, project) = sandbox("TCK");
    create_one(&registry, &project, "One");
    create_one(&registry, &project, "Two");

    let snapshot = |proj: &TempDir| -> Vec<(String, String)> {
        let conn = db(proj);
        let mut stmt = conn
            .prepare(
                "SELECT id, title, status, theme, release, created_at, modified_at, closed_at, \
                 desc_hash, spec_hash, revision, description, spec, deleted_at FROM tickets \
                 ORDER BY id",
            )
            .unwrap();
        let rows = stmt
            .query_map((), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    format!(
                        "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
                        r.get::<_, String>(1)?,          // title
                        r.get::<_, String>(2)?,          // status
                        r.get::<_, Option<String>>(3)?,  // theme
                        r.get::<_, Option<i64>>(4)?,     // release
                        r.get::<_, String>(5)?,          // created_at
                        r.get::<_, String>(6)?,          // modified_at
                        r.get::<_, Option<String>>(7)?,  // closed_at
                        r.get::<_, String>(8)?,          // desc_hash
                        r.get::<_, String>(9)?,          // spec_hash
                        r.get::<_, String>(10)?,         // revision
                        r.get::<_, String>(11)?,         // description
                        r.get::<_, String>(12)?,         // spec
                        r.get::<_, Option<String>>(13)?, // deleted_at
                    ),
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        rows
    };
    let before = snapshot(&project);

    link(
        &registry,
        &project,
        &["TCK-0001", "link", "add", "blocks", "TCK-0002"],
    )
    .code(0);
    link(
        &registry,
        &project,
        &["TCK-0001", "link", "add", "related", "TCK-0002"],
    )
    .code(0);
    let mid = snapshot(&project);
    assert_eq!(mid, before, "link adds leave every column untouched");

    link(
        &registry,
        &project,
        &["TCK-0001", "link", "remove", "blocks", "TCK-0002"],
    )
    .code(0);
    link(
        &registry,
        &project,
        &["TCK-0002", "link", "remove", "related", "TCK-0001"],
    )
    .code(0);
    let after = snapshot(&project);
    assert_eq!(after, before, "link removes leave every column untouched");
}

#[test]
fn purge_cascades_cli_created_links() {
    let (registry, project) = sandbox("TCK");
    create_one(&registry, &project, "Doomed");
    create_one(&registry, &project, "Peer one");
    create_one(&registry, &project, "Peer two");
    link(
        &registry,
        &project,
        &["TCK-0001", "link", "add", "blocks", "TCK-0002"],
    )
    .code(0);
    link(
        &registry,
        &project,
        &["TCK-0001", "link", "add", "blocked-by", "TCK-0003"],
    )
    .code(0);
    link(
        &registry,
        &project,
        &["TCK-0001", "link", "add", "related", "TCK-0002"],
    )
    .code(0);

    ticket(&registry)
        .current_dir(project.path())
        .args(rargs(
            &project,
            &["task", "TCK-0001", "delete", "--purge", "--yes-purge"],
        ))
        .assert()
        .code(0)
        .stdout(contains(r(&project, "purged TCK-0001")))
        .stdout(contains("3 links"));

    let conn = db(&project);
    let (blocks, related): (i64, i64) = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM blocks), (SELECT COUNT(*) FROM related)",
            (),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((blocks, related), (0, 0), "no dangling edges after purge");
    // Survivors are untouched and fully unlinked from the purged id.
    link(&registry, &project, &["TCK-0002", "links"])
        .code(0)
        .stdout(contains("blocks:      -"))
        .stdout(contains("blocked-by:  -"))
        .stdout(contains("related:     -"));
}
