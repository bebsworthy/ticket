//! TCK-0031 performance budgets (SPEC §10 "the local tool feels
//! instant"): `show` < 50 ms · `list` < 100 ms · `search` < 150 ms ·
//! `sync` (clean audit) < 2 s, each asserted at the GENEROUS ±3× ceiling
//! (runner noise tolerance — the journal's "guardrails, not tuning").
//! Measured wall times are printed for the journal; a failure means
//! investigate-and-fix, never a silent ceiling bump.
//!
//! The 10k-ticket fixture is GENERATED into a hermetic `common::World`
//! (TCK-46ek: every spawn gets its empty-env allowlist) by the helper
//! below (never committed; realistic bodies = lorem + duplicated
//! real-spec sample lines; comments/questions on 20%, a blocked-by link
//! on 10%) and shared by all
//! `perf_*` tests through one process-wide [`OnceLock`]. The mirror
//! files are materialized once via `ticket sync --repair` so the sync
//! budget measures a real clean audit over 30k files.
//!
//! TCK-96sw: the SSE feed's latency budgets live here too (moved off the
//! correctness suite, where wall-clock asserts flaked under load): a
//! cross-process CLI write surfaces on a connected feed in < 1 s, and
//! SIGTERM ends open streams and the process in < 2 s. They spawn their
//! own small server (not the 10k fixture) and assert the budget itself,
//! not a ±3× ceiling — the 1 s / 2 s numbers already are the ceilings.
//!
//! Run: `cargo test --release perf_ -- --ignored --test-threads=1` (CI: the
//! `perf` job; serial is load-bearing — the fixture world is shared).
//! The budgets are USER-FACING numbers — the release binary is what a
//! user runs, so the leg measures the release profile (LOGGED: a debug
//! run measures the compiler's intermediate, not the product; the
//! debug-build sync audit additionally exposed a real O(n^2) over
//! mirror_state, fixed by `mirror::locate_tickets` in this same ticket).
//! Wall times include process spawn and SQLite open — what a real agent
//! pays per call.

mod common;
use common::copy_tree;
use common::ids::Ids;
use common::serve::{ServeOpts, Server};
use common::sse::{SseClient, EXPECT};

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use ticket::comments::Anchor;
use ticket::model::TicketStatus;
use ticket::project::registry::Registry;
use ticket::project::resolution::resolve_with;
use ticket::store::{ContentTarget, LinkKind, NewQuestion, NewTicket, TicketFilter};

const TICKETS: usize = 10_000;

/// The budgets: (measured ceiling, the ±3× assertion ceiling).
const SHOW: Duration = Duration::from_millis(50);
const LIST: Duration = Duration::from_millis(100);
const SEARCH: Duration = Duration::from_millis(150);
const SYNC: Duration = Duration::from_millis(2_000);
/// TCK-yj16: `ticket query`.
const QUERY: Duration = Duration::from_millis(150);
/// TCK-9trw: a page of the activity, in the server.
const ACTIVITY: Duration = Duration::from_millis(100);
/// TCK-2gjd: placing 20 comments in a 1 MiB document.
const DOC_COMMENTS: Duration = Duration::from_millis(2_000);
/// TCK-stcf: a fresh-database adopt-all (`ticket sync` on an empty
/// database over the 10k fixture's materialized task dir — a new clone,
/// a per-worktree database, a rebuilt DB). Quadratic before (ADR 0003:
/// 95 s at 10k, release); the ±3× ceiling (30 s) catches that. The
/// shared fixture is only read: the task dir is COPIED into a second
/// project (same shortcode, its own hermetic HOME/registry).
#[test]
#[ignore]
fn perf_adopt_all_under_budget() {
    let f = fixture();
    let (_, repair_code) = timed(&["sync", "--repair"]);
    assert_eq!(repair_code, 0);
    let source_task_dir = {
        let reg = Registry::at(&f.registry_file).expect("fixture registry");
        resolve_with(None, &f.root, &reg)
            .expect("fixture resolve")
            .task_dir
            .clone()
    };

    let world = common::World::new();
    let registry_file = world.registry_path();
    let root = world.dir("project");
    let mut reg = Registry::at(&registry_file).expect("adopt registry create");
    common::sandbox::init_project(&world, &mut reg, "PRF", &root, None);
    let task_dir = resolve_with(None, &root, &reg)
        .expect("adopt resolve")
        .task_dir
        .clone();
    copy_tree(&source_task_dir, &task_dir);

    let started = Instant::now();
    let output = world
        .ticket()
        .current_dir(&root)
        .args(["sync", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("adopt-all sync finished");
    let elapsed = started.elapsed();
    assert_eq!(
        output.status.code(),
        Some(0),
        "adopt-all sync failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("sync --json output");
    let adopted = report["data"]["adoptions"]
        .as_array()
        .map(Vec::len)
        .unwrap_or_default();
    assert_eq!(adopted, TICKETS, "every fixture ticket adopts");
    assert_budget("adopt-all", elapsed, ADOPT);
}

/// TCK-0134: a mutation right after git HEAD moved, with zero drift — the
/// check pass stats every mirror file once and reads none.
const HEAD_MOVE: Duration = Duration::from_millis(300);
/// TCK-stcf: a fresh-database adopt-all of the 10k fixture (was 95 s,
/// quadratic — ADR 0003).
const ADOPT: Duration = Duration::from_secs(10);

// --- the fixture ----------------------------------------------------------------

/// Realistic body text: lorem lines plus fragments duplicated from this
/// repository's own spec prose (the journal's "real-spec samples").
const SPEC_SAMPLES: &[&str] = &[
    "The registry maps shortcodes to project paths.",
    "Hand-edits are detected, never destroyed.",
    "Anchors pin the document hash, not the line numbers.",
    "One binary, one embedded SQLite database per project.",
    "The mirror is a readable, git-friendly projection of the database.",
    "Questions are answered asynchronously by the human.",
    "Every mutation prints the updated entity.",
    "Stable section order, always-visible ID, token-lean tables.",
];
const LOREM: &[&str] = &[
    "Lorem ipsum dolor sit amet, consectetur adipiscing elit.",
    "Sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.",
    "Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris.",
    "Nisi ut aliquip ex ea commodo consequat duis aute irure dolor.",
    "In reprehenderit in voluptate velit esse cillum dolore eu fugiat.",
];

/// The shared fixture world (kept alive for the process).
struct Fixture {
    world: common::World,
    registry_file: PathBuf,
    root: PathBuf,
    /// TCK-0128: the id of fixture ticket #5000 (`show`'s target) — hash
    /// ids are drawn, so it is captured (the store is seeded for a stable
    /// fixture).
    mid_id: String,
}

fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let started = Instant::now();
        let world = common::World::new();
        let registry_file = world.registry_path();
        let root = world.dir("project");
        let mut reg = Registry::at(&registry_file).expect("registry create");
        common::sandbox::init_project(&world, &mut reg, "PRF", &root, None);

        let resolved = resolve_with(None, &root, &reg).expect("fixture resolve");
        resolved.store.set_id_seed(0x0128_0031);
        let store = &resolved.store;
        let mut mid_id = String::new();
        let statuses = [
            TicketStatus::Idea,
            TicketStatus::Backlog,
            TicketStatus::Todo,
            TicketStatus::Doing,
            TicketStatus::Done,
            TicketStatus::Canceled,
        ];
        let mut previous: Option<String> = None;
        for index in 0..TICKETS {
            let title = format!(
                "{} ticket {:05} of the performance fixture",
                LOREM[index % LOREM.len()]
                    .split_whitespace()
                    .next()
                    .unwrap_or("Lorem"),
                index
            );
            let ticket = store
                .create_ticket(
                    "PRF",
                    NewTicket {
                        title,
                        status: statuses[index % statuses.len()],
                        theme: Some(str::to_string(match index % 3 {
                            0 => "core",
                            1 => "cli",
                            _ => "storage",
                        })),
                        release: Some((index % 4) as i64),
                    },
                )
                .expect("fixture ticket");
            let id = ticket.id.clone();
            if index + 1 == 5000 {
                mid_id = id.clone();
            }
            // Realistic description: 3-9 mixed lines.
            let desc: String = (0..3 + index % 7)
                .map(|line| {
                    if (index + line) % 2 == 0 {
                        SPEC_SAMPLES[(index + line) % SPEC_SAMPLES.len()]
                    } else {
                        LOREM[(index + line) % LOREM.len()]
                    }
                    .to_string()
                })
                .collect::<Vec<_>>()
                .join("\n")
                + "\n";
            store
                .set_ticket_content(&id, ContentTarget::Desc, &desc)
                .expect("fixture desc");
            if index % 5 == 0 {
                let spec: String = (0..4 + index % 9)
                    .map(|line| format!("Plan line {line:02}: {}\n", LOREM[line % LOREM.len()]))
                    .collect();
                store
                    .set_ticket_content(&id, ContentTarget::Spec, &spec)
                    .expect("fixture spec");
            }
            // 20%: one anchored comment.
            if index % 5 == 0 {
                store
                    .add_comment(
                        &id,
                        ContentTarget::Desc,
                        Anchor { line: 1, char: 1 },
                        Anchor { line: 1, char: 6 },
                        None,
                        &format!(
                            "Fixture comment {index}: {}",
                            SPEC_SAMPLES[index % SPEC_SAMPLES.len()]
                        ),
                    )
                    .expect("fixture comment");
            }
            // 10%: blocked by the previous ticket (disjoint pairs, no
            // chains) — TCK-0097: `list` carries per-row blocker counts, so
            // the budget must measure a link table that is not empty.
            if index % 10 == 3 {
                let blocker = previous.as_deref().expect("index 3+ has a predecessor");
                store
                    .link_add(&id, LinkKind::BlockedBy, blocker)
                    .expect("fixture link");
            }
            // 10%: a child of that blocked ticket (TCK-p3gf: readiness
            // walks the families of blocked tickets).
            if index % 10 == 4 {
                let parent = previous.as_deref().expect("index 4+ has a predecessor");
                store
                    .link_add(&id, LinkKind::Parent, parent)
                    .expect("fixture parent");
            }
            // 20%: one question with suggestions.
            if index % 5 == 2 {
                let body = ticket::discussion::QuestionBody {
                    // Half of them hold their ticket (TCK-p3gf).
                    blocking: index % 10 == 2,
                    ..ticket::discussion::QuestionBody::plain(
                        format!(
                            "Fixture question {index}: {}",
                            SPEC_SAMPLES[index % SPEC_SAMPLES.len()]
                        ),
                        vec!["yes".to_string(), "no".to_string()],
                    )
                };
                store
                    .add_questions(&id, &[NewQuestion { body }])
                    .expect("fixture question");
            }
            previous = Some(id);
        }
        drop(resolved);
        eprintln!(
            "perf fixture: {TICKETS} tickets generated in {:?} (temp, never committed)",
            started.elapsed()
        );
        let fixture = Fixture {
            world,
            registry_file,
            root,
            mid_id,
        };
        // Leave the database checkpointed and warm: the bulk generation
        // leaves a large WAL whose FIRST reader pays one-time recovery
        // (~0.4 s at this scale — measured, not guessed). Budgets are
        // steady-state per-call costs, so the fixture pays that once here
        // (the same way a real project's next command after a bulk import
        // would).
        let warm = fixture
            .world
            .ticket()
            .current_dir(&fixture.root)
            .args(["list"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .expect("warmup run");
        assert_eq!(
            warm.status.code(),
            Some(0),
            "fixture warmup failed: {}",
            String::from_utf8_lossy(&warm.stderr)
        );
        eprintln!(
            "perf fixture: warmed + WAL checkpointed in {:?} total",
            started.elapsed()
        );
        fixture
    })
}

/// One CLI run in the fixture world, returning (elapsed, exit code).
/// A non-zero exit prints the command's output for diagnosis.
fn timed(args: &[&str]) -> (Duration, i32) {
    let f = fixture();
    let started = Instant::now();
    let output = f
        .world
        .ticket()
        .current_dir(&f.root)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("ticket run finished");
    let code = output.status.code().unwrap_or(-1);
    if code != 0 {
        eprintln!(
            "perf command {args:?} exited {code}:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    (started.elapsed(), code)
}

/// Assert a budget at the ±3× ceiling and print the measured number.
fn assert_budget(what: &str, measured: Duration, budget: Duration) {
    println!(
        "perf {what}: {:?} (budget {budget:?}, ceiling {:?})",
        measured,
        budget * 3
    );
    assert!(
        measured < budget * 3,
        "{what} took {measured:?} — over the ±3× ceiling of {:?} (budget {budget:?}); \
         investigate the regression and record evidence, never widen silently",
        budget * 3
    );
}

/// Materialize the 30k mirror files once (not itself a budget — the
/// generation path), so the sync test audits a real fully-mirrored tree.
#[test]
#[ignore]
fn perf_fixture_materializes_the_mirror() {
    let (elapsed, code) = timed(&["sync", "--repair"]);
    assert_eq!(code, 0, "sync --repair must succeed");
    println!("perf fixture mirror materialization: {elapsed:?}");
    // And prove the audit is now clean.
    let (elapsed, code) = timed(&["sync"]);
    assert_eq!(code, 0);
    println!("perf post-repair audit: {elapsed:?}");
}

#[test]
#[ignore]
fn perf_show_under_budget() {
    let id = fixture().mid_id.clone();
    let (elapsed, code) = timed(&["task", &id]);
    assert_eq!(code, 0);
    assert_budget("show", elapsed, SHOW);
}

#[test]
#[ignore]
fn perf_list_under_budget() {
    let (elapsed, code) = timed(&["list"]);
    assert_eq!(code, 0);
    assert_budget("list", elapsed, LIST);
}

/// TCK-0128: creation order is `(created_at, id)` now (`num` is a local
/// sequence) — the same budget, walked through `idx_tickets_created`.
#[test]
#[ignore]
fn perf_list_created_order_under_budget() {
    let (elapsed, code) = timed(&["list", "--sort", "created", "--all"]);
    assert_eq!(code, 0);
    assert_budget("list --sort created", elapsed, LIST);
}

/// TCK-9trw: a page of the activity is put together from the status history
/// of every ticket and from the logs, so what it costs is the project's size
/// and not the page's. The first page, one further down, and the one with the
/// filter that looks into the events.
#[test]
#[ignore]
fn perf_activity_under_budget() {
    use ticket::activity::{activity_with, ActivityQuery, ActorFilter, Position};
    let f = fixture();
    let reg = Registry::at(&f.registry_file).expect("registry");
    let resolved = resolve_with(None, &f.root, &reg).expect("fixture resolve");
    let page = |query: &ActivityQuery| activity_with(&resolved, query).expect("page").data;
    let first = page(&ActivityQuery::default());
    assert_eq!(first["rows"].as_array().expect("rows").len(), 100);
    let cursor = first["next"].as_str().expect("there is more");
    let queries = [
        ("activity, first page", ActivityQuery::default()),
        (
            "activity, second page",
            ActivityQuery {
                after: Some(Position::parse(cursor).expect("cursor")),
                ..ActivityQuery::default()
            },
        ),
        (
            "activity, agents only",
            ActivityQuery {
                actor: Some(ActorFilter::Agents),
                ..ActivityQuery::default()
            },
        ),
    ];
    for (what, query) in queries {
        let best = (0..3)
            .map(|_| {
                let started = Instant::now();
                page(&query);
                started.elapsed()
            })
            .min()
            .expect("three runs");
        assert_budget(what, best, ACTIVITY);
    }
}

/// TCK-p3gf: what a board load reads beside its lists — every open
/// ticket's reasons, named — and the Ready filter, its count included
/// (the API's queries, best of 3, in process: no CLI command lists
/// through them).
#[test]
#[ignore]
fn perf_readiness_under_budget() {
    let f = fixture();
    let reg = Registry::at(&f.registry_file).expect("registry");
    let resolved = resolve_with(None, &f.root, &reg).expect("fixture resolve");
    let store = &resolved.store;
    let best = |run: &dyn Fn()| {
        (0..3)
            .map(|_| {
                let started = Instant::now();
                run();
                started.elapsed()
            })
            .min()
            .expect("three runs")
    };
    let open = |ready: bool| TicketFilter {
        open_only: true,
        ready,
        ..TicketFilter::default()
    };
    let total = |ready: bool| store.count_tickets(&open(ready)).expect("count");
    let reasons = store.not_ready().expect("reasons");
    assert!(reasons.len() > 1_000, "the fixture holds tickets back");
    assert_eq!(total(true), total(false) - reasons.len());
    let reasons = best(&|| {
        store.not_ready().expect("reasons");
        store.reason_labels().expect("labels");
    });
    let list = |ready: bool, limit: Option<usize>| {
        let filter = TicketFilter {
            limit,
            ..open(ready)
        };
        best(&|| {
            store.list_tickets_with_counts(&filter).expect("rows");
            total(ready);
        })
    };
    assert_budget("readiness reasons", reasons, LIST);
    assert_budget("list, ready only", list(true, Some(50)), LIST);
    // The board reads every open ticket in one go: the filter must not
    // make that read slower than the read without it.
    let (every, ready) = (list(false, None), list(true, None));
    println!("perf board list: every open ticket {every:?}, ready only {ready:?}");
    assert!(ready < every * 3 / 2, "{ready:?} against {every:?}");
}

#[test]
#[ignore]
fn perf_search_under_budget() {
    let (elapsed, code) = timed(&["search", "fixture performance"]);
    assert_eq!(code, 0);
    assert_budget("search", elapsed, SEARCH);
}

/// TCK-yj16: a query reads every live ticket's fields and the links its
/// terms ask for. The spec's examples, every fact at once as a tree, and the
/// same term a whole kibibyte long.
#[test]
#[ignore]
fn perf_query_under_budget() {
    let id = fixture().mid_id.clone();
    let facts = "is:ready,blocked -has:report has:spec,children,parent,blockers modified:7d";
    let repeated = |term: &str| format!("{term} ").repeat(1024 / (term.len() + 1));
    for (what, query) in [
        ("under", format!("under:{id}")),
        ("blocks, open", format!("-blocks:{id} is:open")),
        ("ready", "is:ready status:todo modified:7d".to_string()),
        ("no spec", "-has:spec status:todo".to_string()),
        ("words", "fixture performance".to_string()),
        ("every fact", facts.to_string()),
        (
            "a kibibyte of is:",
            repeated("is:open,ready,blocked,closed"),
        ),
        ("a kibibyte of has:", repeated("-has:questions,report")),
        ("a kibibyte of links", repeated(&format!("-under:{id}"))),
        ("32 words", "fixture ".repeat(32)),
    ] {
        let (elapsed, code) = timed(&["query", "--tree", "--limit", "50", "--", &query]);
        assert_eq!(code, 0, "{what}");
        let (budget, what) = (QUERY, format!("query: {what}"));
        assert_budget(&what, elapsed, budget);
    }
}

#[test]
#[ignore]
fn perf_sync_clean_audit_under_budget() {
    // The audit must be CLEAN first (the materialization test ran in CI
    // order; locally a fresh run repairs here too).
    let (_, repair_code) = timed(&["sync", "--repair"]);
    assert_eq!(repair_code, 0);
    let (elapsed, code) = timed(&["sync"]);
    assert_eq!(code, 0, "the audit must be clean for the budget run");
    assert_budget("sync clean-audit", elapsed, SYNC);
}

/// TCK-0134: the mutation pre-flight after a HEAD move over the 10k
/// fixture (~40k mirror rows): one stat per file, no reads (nothing
/// drifted), then the mutation itself.
#[test]
#[ignore]
fn perf_head_move_check_under_budget() {
    let f = fixture();
    let (_, repair_code) = timed(&["sync", "--repair"]);
    assert_eq!(repair_code, 0);
    let git = f.root.join(".git");
    std::fs::create_dir_all(git.join("refs/heads")).unwrap();
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let head = |sha: char| {
        std::fs::write(
            git.join("refs/heads/main"),
            format!("{}\n", sha.to_string().repeat(40)),
        )
        .unwrap();
    };
    head('1');
    let id = f.mid_id.clone();
    // First sight records the fingerprint.
    let (_, code) = timed(&["task", &id, "move", "doing"]);
    assert_eq!(code, 0);
    head('2');
    let (elapsed, code) = timed(&["task", &id, "move", "todo"]);
    assert_eq!(code, 0, "a zero-drift HEAD move must not pause");
    std::fs::remove_dir_all(&git).unwrap();
    assert_budget("head-move check + mutation", elapsed, HEAD_MOVE);
}

/// TCK-2gjd: document comments are placed on every read, and the search for
/// a changed quote walks the whole document. 20 comments on 1 MiB, half of
/// them drifted.
#[test]
#[ignore]
fn perf_document_comments_under_budget() {
    let text: String = (0..14_000)
        .map(|n| {
            format!(
                "{n}. Rule {} holds for the tickets of lane {}, as agreed.\n",
                n % 97,
                n % 13
            )
        })
        .collect();
    let doc = ticket::comments::SearchDoc::new(&text);
    let (from, to) = (Anchor { line: 500, char: 1 }, Anchor { line: 503, char: 1 });
    let started = Instant::now();
    for n in 0..20 {
        let quote = match n % 2 {
            0 => {
                format!("{n}. Nothing in this document says this, or anything like it. ").repeat(4)
            }
            _ => {
                let lines: Vec<&str> = text.lines().skip(n * 600).take(3).collect();
                lines.join("\n").replace("agreed", "decided") + "\n"
            }
        };
        let lines = quote.matches('\n').count();
        let to = Anchor {
            line: from.line + lines,
            ..to
        };
        let found = doc.find_recorded(&quote, from, to);
        assert_eq!(found.is_some(), n % 2 == 1, "{quote}");
    }
    assert_budget("20 document comments", started.elapsed(), DOC_COMMENTS);
}

/// Diagnostic (not a budget): EXPLAIN the hot plans on the fixture so a
/// regression has evidence. Prints the query plans and per-phase timings.
#[test]
#[ignore]
fn perf_probe_plans() {
    use std::process::Command as C;
    let f = fixture();
    let explain = |sql: &str| {
        let out = C::new("sqlite3")
            .arg(f.root.join(".ticket/ticket.db"))
            .arg(format!("EXPLAIN QUERY PLAN {sql};"))
            .output()
            .expect("sqlite3");
        println!("PLAN {sql}\n{}", String::from_utf8_lossy(&out.stdout));
    };
    explain("SELECT id FROM tickets ORDER BY created_at, id LIMIT 50");
    // TCK-stcf: the mirror_state prefix query must SEARCH the primary-key
    // autoindex by range, never SCAN the table (adopt-all was quadratic).
    let prefix_sql = "SELECT path, hash, generated_at, ticket_revision FROM mirror_state \
                      WHERE path >= 'docs/tasks/PRF-x-' AND path < 'docs/tasks/PRF-x.' \
                      AND substr(path, 1, length('docs/tasks/PRF-x-')) = 'docs/tasks/PRF-x-' \
                      ORDER BY path";
    explain(prefix_sql);
    let out = C::new("sqlite3")
        .arg(f.root.join(".ticket/ticket.db"))
        .arg(format!("EXPLAIN QUERY PLAN {prefix_sql};"))
        .output()
        .expect("sqlite3");
    let plan = String::from_utf8_lossy(&out.stdout);
    assert!(
        plan.contains("SEARCH mirror_state USING")
            && plan.contains("sqlite_autoindex_mirror_state_1 (path>? AND path<?)")
            && !plan.contains("SCAN mirror_state"),
        "the prefix query must range-search the primary key:\n{plan}"
    );
    explain(
        "SELECT id, num, title FROM tickets WHERE deleted_at IS NULL ORDER BY created_at, id LIMIT 50",
    );
    let out = C::new("sqlite3")
        .arg(f.root.join(".ticket/ticket.db"))
        .arg("SELECT COUNT(*) FROM tickets; SELECT COUNT(*) FROM mirror_state;")
        .output()
        .unwrap();
    println!("counts: {}", String::from_utf8_lossy(&out.stdout).trim());
    let out = C::new("sqlite3")
        .arg(f.root.join(".ticket/ticket.db"))
        .arg("PRAGMA index_list(tickets);")
        .output()
        .unwrap();
    println!("indexes:\n{}", String::from_utf8_lossy(&out.stdout));
    // Phase timings through the real binary, repeated for stability.
    for args in [
        vec!["task", f.mid_id.as_str()],
        vec!["list"],
        vec!["search", "fixture"],
    ] {
        let mut best = Duration::from_secs(99);
        for _ in 0..3 {
            let (elapsed, code) = timed(&args);
            assert_eq!(code, 0);
            best = best.min(elapsed);
        }
        println!("best of 3 for {args:?}: {best:?}");
    }
}

// --- TCK-96sw: the SSE budgets ---------------------------------------------------------

/// A CLI-subprocess write surfaces on a connected feed within this: the
/// watcher's 250 ms cadence plus the commit↦emit grace (acceptance
/// ~300 ms).
const SSE_CLI_WRITE: Duration = Duration::from_secs(1);
/// SIGTERM → every stream ended and the process exited 0 (the server's
/// 2 s graceful-drain deadline must never be waited out by a live SSE
/// connection).
const SSE_SHUTDOWN: Duration = Duration::from_secs(2);

/// Assert a hard ceiling (no ±3×) and print the measured number.
fn assert_ceiling(what: &str, measured: Duration, ceiling: Duration) {
    println!("perf {what}: {measured:?} (ceiling {ceiling:?})");
    assert!(
        measured < ceiling,
        "{what} took {measured:?} — over the {ceiling:?} ceiling; investigate the \
         regression and record evidence, never widen silently"
    );
}

/// Every cross-process write shape the old `sse.rs` budgeted: a create, a
/// move, a comment and a question mutation (the child fingerprints), a
/// theme rename, a link add and a stream claim — each timed from the CLI
/// spawn to its frame on the feed.
#[test]
#[ignore]
fn perf_sse_cli_write_latency() {
    let server = Server::spawn(ServeOpts::new("TCK"));
    let ids = Ids::new();
    let cli = |args: &[&str], stdin: &str| {
        let args: Vec<String> = args.iter().map(|arg| ids.real(arg)).collect();
        let out = server
            .world
            .cli(&server.root)
            .actor("agent-perf")
            .stdin(ids.real(stdin))
            .run(&args);
        out.ok();
        if args
            .windows(2)
            .any(|pair| pair[0] == "task" && pair[1] == "new")
        {
            ids.learn_output(&out.stdout);
        }
        if args.windows(2).any(|pair| pair[1] == "add") {
            ids.learn_new_ids(&out.stdout);
        }
    };
    cli(&["task", "new", "Latency one"], "");
    cli(&["task", "new", "Latency two"], "");
    cli(&["task", "TCK-0001", "desc", "set"], "hello line\n");
    cli(
        &[
            "task", "TCK-0001", "comment", "add", "--target", "desc", "--from", "L1-C1", "--to",
            "L1-C5",
        ],
        "a note",
    );
    cli(
        &["task", "TCK-0001", "question", "add"],
        r#"{"question":"ship it?"}"#,
    );
    cli(&["stream", "set"], "## A\n- TCK-0002\n");

    let mut client = SseClient::connect(server.port, &[]);
    client.next_frame(EXPECT).expect("hello");
    // (what, argv, event, kind): each write's own frame is recognised by
    // its kind, so a straggler of the previous probe cannot stop a clock.
    let probes: &[(&str, &[&str], &str, &str)] = &[
        (
            "sse create",
            &["task", "new", "Latency three"],
            "task",
            "created",
        ),
        (
            "sse move",
            &["task", "TCK-0001", "move", "doing"],
            "task",
            "updated",
        ),
        (
            "sse comment edit",
            &[
                "task",
                "TCK-0001",
                "comment",
                "edit",
                "c-000001",
                "--text",
                "a longer note",
            ],
            "comment",
            "updated",
        ),
        (
            "sse question answer",
            &[
                "task",
                "TCK-0001",
                "question",
                "answer",
                "q-000001",
                "--text",
                "yes indeed",
            ],
            "question",
            "answered",
        ),
        (
            "sse theme rename",
            &["theme", "rename", "core", "--name", "Kernl"],
            "theme",
            "updated",
        ),
        (
            "sse link add",
            &["task", "TCK-0001", "link", "add", "related", "TCK-0002"],
            "link",
            "changed",
        ),
        (
            "sse stream claim",
            &["stream", "claim", "A"],
            "stream",
            "changed",
        ),
    ];
    for (what, args, event, kind) in probes {
        let started = Instant::now();
        cli(args, "");
        loop {
            let frame = client
                .next_named(event, EXPECT)
                .unwrap_or_else(|| panic!("{what}: no {event} {kind} frame"));
            if frame.data_json()["kind"] == *kind {
                break;
            }
        }
        assert_ceiling(what, started.elapsed(), SSE_CLI_WRITE);
    }
}

/// SIGTERM with two live streams: both end and the server exits 0
/// inside the drain budget.
#[test]
#[ignore]
fn perf_sse_shutdown_budget() {
    let mut server = Server::spawn(ServeOpts::new("TCK"));
    let mut one = SseClient::connect(server.port, &[]);
    let mut two = SseClient::connect(server.port, &[]);
    one.next_frame(EXPECT).expect("hello one");
    two.next_frame(EXPECT).expect("hello two");

    let signalled = Instant::now();
    server.sigterm();
    assert!(one.ends_within(SSE_SHUTDOWN), "first stream did not end");
    assert!(two.ends_within(SSE_SHUTDOWN), "second stream did not end");
    assert_eq!(server.wait_within(SSE_SHUTDOWN), 0);
    assert_ceiling("sse shutdown", signalled.elapsed(), SSE_SHUTDOWN);
}
