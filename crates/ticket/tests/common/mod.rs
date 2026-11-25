//! Shared deterministic fixture project for the TCK-0009 golden/contract
//! tests. One helper, `Fixture::new()`, builds a fully populated project
//! whose rendered bytes are **stable across runs, processes, and machines**:
//!
//! - every timestamp is a fixed string, written *after* the store calls
//!   (which stamp `now_utc()` first) — the fixture then rewrites the
//!   `created_at`/`modified_at`/`closed_at`/`deleted_at` columns and
//!   recomputes the revision through the same `recompute_hashes` helper the
//!   write path uses (the revision hashes `closed_at` and, since TCK-0108,
//!   `status_changed_at` — fixed to `closed`-else-`modified`, the v8
//!   backfill rule — so fixing them without recomputing would leave hash
//!   and state disagreeing);
//! - all titles/themes/descriptions/specs are constants; no clock, map
//!   iteration order, or environment value feeds a render;
//! - comment/question rows are seeded with raw SQL (their CLIs land in
//!   M2) so the counts line's `ids-in-parens` branch is pinned too.
//!
//! Golden files are generated from this fixture (`BLESS=1 cargo test`
//! rewrites them); they are committed so CI only
//! byte-compares (CONVENTIONS: goldens under tests/golden/ co-change with
//! `render::MD_FMT_VERSION`).
//!
//! Layout (shortcode `TCK`, themes from the seeded registry). TCK-0128:
//! the ids in the table are PLACEHOLDERS ([`ids::Ids`]) for the seeded hash
//! ids — `Fixture::id(6)` / `fixture.ids.real("TCK-0006")` give the real
//! one:
//!
//! | id | title | status | theme | release | notes |
//! |----|-------|--------|-------|---------|-------|
//! | TCK-0001 | Rust workspace and CLI scaffold | todo | core | 1 | blocks TCK-0006 |
//! | TCK-0002 | Init and project registry | doing | cli | 1 | desc+spec bodies; comment mix legacy c-000003..c-000008 (open non-drifted/drifted, closed, removed) |
//! | TCK-0003 | Ticket CRUD and lifecycle | doing | storage | 1 | |
//! | TCK-0004 | Content commands for desc and spec | done | cli | 1 | closed; related TCK-0006 |
//! | TCK-0005 | Links between tickets | backlog | — | — | no relations at all |
//! | TCK-0006 | Markdown output contract and list | todo | cli | 1 | desc+spec bodies, full relations, open legacy q-000001/q-000002 (+answered q-000003, resolved q-000004), open c-000001 (+closed c-000002); migrated from TCK-0042 (alias, `was`) |
//! | TCK-0007 | Search across tickets | todo | search | 2 | soft-deleted (tombstone) |
//!
//! Comment seeding (TCK-0013) still uses raw SQL (the established
//! convention for fixture dependents), but with REAL document hashes where
//! a non-drifted anchor is wanted — `target_revision` equal to the ticket's
//! current `desc_hash`/`spec_hash`, and a stale hex string where the golden
//! pins the drifted formatting. TCK-0131: the raw rows carry LEGACY ids
//! (`c-000001`, `q-000001`) and the fixture then runs the v13 backfill,
//! so they come out with deterministic content-derived ids and the legacy
//! ids resolve as aliases — exactly a migrated pre-v13 project.

#![allow(dead_code)]

/// The reusable API/CLI parity harness (TCK-0020 acceptance core):
/// spawned-server plumbing, the minimal HTTP client, twin-project
/// builders, and the dump/normalize/compare helpers. TCK-0021/0023+
/// extend this module — it is the one place the "same scenario, two
/// surfaces, equal world" machinery lives.
pub mod api;

/// TCK-0128: placeholder ↔ real id map (hash ids are random).
pub mod ids;

/// TCK-96sw: the thread-local id-learning wrappers (`r`, `request`,
/// `run_cli`, …) over [`ids::Ids`].
pub mod learn;

/// TCK-96sw: the one `ticket serve` spawner ([`serve::Server`]) and the
/// one HTTP client ([`serve::Reply`]).
pub mod serve;

/// TCK-96sw: the recorder SSE client and the two-sentinel quiet barrier.
pub mod sse;

/// TCK-1qaa: the fixture model and the loopback server it is fetched from.
#[cfg(feature = "embeddings")]
pub mod model;

/// TCK-46ek: the hermetic world (home, registry, models, project dirs)
/// and its env-scrubbed `Command` — shared with the engine sandbox.
pub mod world;

/// TCK-46ek: the CLI spawner on top of [`world::World`] (`BIN`, `Cli`,
/// `Out`).
pub mod cli;

/// TCK-bwvx: the in-process engine sandbox (builder) and the shared
/// ticket / directory helpers.
pub mod sandbox;

/// TCK-bwvx: the hermetic git runner (`git`, `commit_all`, `pull`,
/// `require_git`).
pub mod git;

/// TCK-bwvx: two real git clones of one project (`TwoClones`).
pub mod clones;

/// TCK-9zgt: forward mirror mtimes past the checkout slack (no sleeps).
pub mod mtime;

/// TCK-zx2w: genuine old-schema databases (`rebuild_at_version`).
pub mod old_db;

/// TCK-4c29: the FTS consistency assertion (`assert_fts_consistent`,
/// `assert_fts_consistent_at`).
pub mod fts;

/// TCK-5akk: the golden-file comparison (`check_or_bless`, `read_golden`)
/// shared by every suite that pins bytes under `tests/golden/`.
pub mod golden;

#[allow(unused_imports)]
pub use cli::{Out, BIN};
#[allow(unused_imports)]
pub use clones::TwoClones;
#[allow(unused_imports)]
pub use fts::{assert_fts_consistent, assert_fts_consistent_at};
#[allow(unused_imports)]
pub use git::{commit_all, git, git_raw, pull, require_git, require_tool};
#[allow(unused_imports)]
pub use golden::{check_or_bless, read_golden};
#[allow(unused_imports)]
pub use old_db::rebuild_at_version;
#[allow(unused_imports)]
pub use sandbox::{copy_tree, new_ticket, new_ticket_as, owned_dir, owned_dir_in, Sandbox};
#[allow(unused_imports)]
pub use world::World;

use std::path::PathBuf;

use rusqlite::params;
use tempfile::{tempdir, TempDir};

use ticket::hashes::recompute_hashes;
use ticket::model::TicketStatus;
use ticket::project::commands::{init_with, InitRequest};
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::{ContentTarget, LinkKind, NewTicket};

/// The fixture's id seed (TCK-0128): the seeded allocation makes the hash
/// ids — and so every golden byte — stable across runs and machines.
pub const FIXTURE_ID_SEED: u64 = 0x5eed_0128;

/// A tempdir-backed fixture project (registry + project + home). Keep the
/// [`TempDir`]s alive for as long as the [`ResolvedProject`] handles.
pub struct Fixture {
    /// TCK-0128: the fixture's tickets under their table placeholders
    /// (`TCK-0001`..`TCK-0007` → the seeded hash ids).
    pub ids: ids::Ids,
    _home: TempDir,
    _registry_dir: TempDir,
    _project: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

impl Fixture {
    /// Build the deterministic fixture project (see the module docs).
    pub fn new() -> Fixture {
        let home = tempdir().expect("home tempdir");
        let registry_dir = tempdir().expect("registry tempdir");
        let project = tempdir().expect("project tempdir");
        let registry_path = registry_dir.path().join("projects.toml");
        let project_path = project.path().to_path_buf();
        let mut registry = Registry::at(&registry_path).expect("registry create");
        init_with(
            InitRequest {
                path: Some(project_path.to_str().expect("utf8 project path")),
                ..InitRequest::new("TCK")
            },
            home.path(),
            &std::env::temp_dir(),
            &mut registry,
        )
        .expect("fixture init");

        let mut fixture = Fixture {
            ids: ids::Ids::new(),
            _home: home,
            _registry_dir: registry_dir,
            _project: project,
            registry_path,
            project_path,
        };
        fixture.populate();
        fixture
    }

    /// The real id of fixture ticket `n` (1-based table row: `id(6)` is the
    /// `TCK-0006` row — the seeded hash id).
    pub fn id(&self, n: usize) -> String {
        self.ids.id(&format!("TCK-{n:04}"))
    }

    /// The fixture's registry (it registers the one project).
    pub fn registry(&self) -> Registry {
        Registry::at(&self.registry_path).expect("registry load")
    }

    /// A fresh resolved handle (a new SQLite connection) onto the fixture.
    pub fn resolved(&self) -> ResolvedProject {
        let registry = Registry::at(&self.registry_path).expect("registry load");
        resolve_with(None, &self.project_path, &registry).expect("fixture resolve")
    }

    fn populate(&mut self) {
        let resolved = self.resolved();
        // TCK-0128: deterministic hash ids — the goldens pin them.
        resolved.store.set_id_seed(FIXTURE_ID_SEED);
        let store = &resolved.store;
        let ids = &self.ids;

        // 1. Tickets (ids TCK-0001..0007 in table order).
        let cases = [
            (
                "Rust workspace and CLI scaffold",
                TicketStatus::Todo,
                Some("core"),
                Some(1),
            ),
            (
                "Init and project registry",
                TicketStatus::Doing,
                Some("cli"),
                Some(1),
            ),
            (
                "Ticket CRUD and lifecycle",
                TicketStatus::Doing,
                Some("storage"),
                Some(1),
            ),
            (
                "Content commands for desc and spec",
                TicketStatus::Done,
                Some("cli"),
                Some(1),
            ),
            ("Links between tickets", TicketStatus::Backlog, None, None),
            (
                "Markdown output contract and list",
                TicketStatus::Todo,
                Some("cli"),
                Some(1),
            ),
            (
                "Search across tickets",
                TicketStatus::Todo,
                Some("search"),
                Some(2),
            ),
        ];
        for (title, status, theme, release) in cases {
            let ticket = store
                .create_ticket(
                    "TCK",
                    NewTicket {
                        title: title.to_string(),
                        status,
                        theme: theme.map(str::to_string),
                        release: release.map(i64::from),
                    },
                )
                .expect("fixture ticket");
            ids.learn(&ticket.id);
        }

        // 2. Content bodies for the show-full golden (12 spec lines).
        store
            .set_ticket_content(
                &ids.real("TCK-0006"),
                ContentTarget::Desc,
                "The agent-facing markdown contract: `task show`, `ticket list`, \
                 and the shared rendering rules.\n\nStable section order, \
                 always-visible ID, token-lean tables.\n",
            )
            .expect("fixture desc");
        let spec: String = (1..=12)
            .map(|line| format!("Plan line {line:02}\n"))
            .collect();
        store
            .set_ticket_content(&ids.real("TCK-0006"), ContentTarget::Spec, &spec)
            .expect("fixture spec");
        // TCK-0002 carries the TCK-0013 comment-mix golden (its show is not
        // otherwise pinned; content never reaches the list goldens).
        store
            .set_ticket_content(
                &ids.real("TCK-0002"),
                ContentTarget::Desc,
                "The registry maps shortcodes to project paths.\n\nRegistered at \
                 init; portable across machines.\n",
            )
            .expect("fixture desc 0002");
        store
            .set_ticket_content(
                &ids.real("TCK-0002"),
                ContentTarget::Spec,
                "Registry entry: {shortcode, path, task_dir, registered_at}.\n\nStored as \
                 TOML at ~/.config/ticket/projects.toml.\n",
            )
            .expect("fixture spec 0002");

        // 3. Links: TCK-0006 blocks 0002/0003, is blocked by 0001, related
        //    to 0004 (stored once, normalized 0004 < 0006).
        store
            .link_add(
                &ids.real("TCK-0006"),
                LinkKind::Blocks,
                &ids.real("TCK-0002"),
            )
            .expect("fixture link");
        store
            .link_add(
                &ids.real("TCK-0006"),
                LinkKind::Blocks,
                &ids.real("TCK-0003"),
            )
            .expect("fixture link");
        store
            .link_add(
                &ids.real("TCK-0001"),
                LinkKind::Blocks,
                &ids.real("TCK-0006"),
            )
            .expect("fixture link");
        store
            .link_add(
                &ids.real("TCK-0004"),
                LinkKind::Related,
                &ids.real("TCK-0006"),
            )
            .expect("fixture link");

        // TCK-0128: TCK-0006 is a migrated ticket — its legacy id is an
        // alias, so show renders ` · was TCK-0042` (pinned by show-full).
        store
            .record_alias("TCK-0042", &ids.id("TCK-0006"))
            .expect("fixture alias");

        // 4. Tombstone.
        store
            .soft_delete_ticket(&ids.real("TCK-0007"))
            .expect("fixture delete");

        // 5. Open items on TCK-0006 (the question CLI is live since
        //    TCK-0015, but fixtures still seed raw SQL — the established
        //    convention keeps timestamps fixed; the `question` counter is
        //    aligned below, the TCK-0014 fixture quirk).
        let conn = store.conn();
        conn.execute(
            "INSERT INTO questions (id, ticket, date, status, question) VALUES \
             ('q-000001', ?1, '2026-08-22T09:00:00Z', 'open', \
              'Group words or plain values for --status?')",
            params![ids.id("TCK-0006")],
        )
        .expect("fixture question");
        conn.execute(
            "INSERT INTO questions (id, ticket, date, status, question) VALUES \
             ('q-000002', ?1, '2026-08-22T09:05:00Z', 'open', \
              'Truncate link titles at 40 chars?')",
            params![ids.id("TCK-0006")],
        )
        .expect("fixture question");
        // Answered: exists, but must not count as open.
        conn.execute(
            "INSERT INTO questions (id, ticket, date, status, question, answer_date, \
             answer_text) VALUES ('q-000003', ?1, '2026-08-22T09:10:00Z', 'answered', \
              'Show the spec hash?', '2026-08-22T11:00:00Z', \
              'Yes — 8 hex chars, same as the revision prefix.')",
            params![ids.id("TCK-0006")],
        )
        .expect("fixture question");
        // Resolved: collapsed to an id list in the questions.md view.
        conn.execute(
            "INSERT INTO questions (id, ticket, date, status, question, answer_date, \
             answer_text) VALUES ('q-000004', ?1, '2026-08-21T09:00:00Z', 'resolved', \
              'Pin the counts line order?', '2026-08-21T10:00:00Z', 'Settled in review.')",
            params![ids.id("TCK-0006")],
        )
        .expect("fixture question");
        let seed_suggestion = |question: &str, idx: i64, text: &str, approved: i64| {
            conn.execute(
                "INSERT INTO suggestions (question, idx, text, approved) VALUES (?1, ?2, ?3, ?4)",
                params![question, idx, text, approved],
            )
            .expect("fixture suggestion");
        };
        seed_suggestion("q-000001", 0, "Group words (open|closed)", 0);
        seed_suggestion("q-000001", 1, "Plain values only", 0);
        seed_suggestion("q-000003", 0, "Yes, show it", 1);
        seed_suggestion("q-000003", 1, "No, JSON only", 0);
        // The TCK-0014 counter quirk: raw-SQL seeds must leave the `question`
        // counter aligned with the highest seeded number, or the first real
        // `question add` would collide.
        conn.execute("UPDATE counters SET value = 4 WHERE name = 'question'", ())
            .expect("fixture question counter");
        // Seed one comment: real document hashes make non-drifted anchors
        // (drift = target_revision != the ticket's current hash, read time).
        let seed_comment = |ticket: &str,
                            id: &str,
                            date: &str,
                            target: &str,
                            revision: &str,
                            from_lc: &str,
                            to_lc: &str,
                            src: &str,
                            text: &str,
                            status: &str,
                            deleted: Option<&str>| {
            conn.execute(
                "INSERT INTO comments (id, ticket, date, target, target_revision, from_lc, \
                 to_lc, src_text, text, status, deleted_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, \
                 ?7, ?8, ?9, ?10, ?11)",
                params![
                    id, ticket, date, target, revision, from_lc, to_lc, src, text, status, deleted
                ],
            )
            .expect("fixture comment");
        };
        let t6 = store
            .get_ticket(&ids.real("TCK-0006"))
            .expect("t6")
            .expect("row");
        seed_comment(
            &ids.real("TCK-0006"),
            "c-000001",
            "2026-08-22T10:00:00Z",
            "desc",
            &t6.desc_hash,
            "L2-C1",
            "L2-C7",
            "Stable",
            "say 40 chars here, not 30",
            "open",
            None,
        );
        // Closed: exists, but must not count as open (stale revision —
        // invisible in the collapsed summary, but keeps drift realistic).
        let t2 = store
            .get_ticket(&ids.real("TCK-0002"))
            .expect("t2")
            .expect("row");
        seed_comment(
            &ids.real("TCK-0006"),
            "c-000002",
            "2026-08-22T10:05:00Z",
            "spec",
            "seed",
            "L1-C1",
            "L1-C9",
            "Plan line",
            "resolved",
            "closed",
            None,
        );
        // The TCK-0013 comment-mix golden on TCK-0002: open non-drifted,
        // open drifted, closed (per target), one removed (hidden).
        const STALE: &str = "a1b2c3d4e5f60718";
        seed_comment(
            &ids.real("TCK-0002"),
            "c-000003",
            "2026-08-22T10:00:00Z",
            "desc",
            &t2.desc_hash,
            "L1-C5",
            "L1-C13",
            "registry",
            "Anchors pin the document hash, not the line numbers.",
            "open",
            None,
        );
        seed_comment(
            &ids.real("TCK-0002"),
            "c-000004",
            "2026-08-22T10:05:00Z",
            "desc",
            STALE,
            "L3-C1",
            "L3-C11",
            "Registered",
            "Line numbers are hints; this one no longer matches.",
            "open",
            None,
        );
        seed_comment(
            &ids.real("TCK-0002"),
            "c-000005",
            "2026-08-22T10:10:00Z",
            "desc",
            &t2.desc_hash,
            "L3-C15",
            "L3-C19",
            "init",
            "wording settled",
            "closed",
            None,
        );
        seed_comment(
            &ids.real("TCK-0002"),
            "c-000006",
            "2026-08-22T10:15:00Z",
            "spec",
            &t2.spec_hash,
            "L1-C1",
            "L1-C4",
            "Reg",
            "The registry is the multi-project index.",
            "open",
            None,
        );
        seed_comment(
            &ids.real("TCK-0002"),
            "c-000007",
            "2026-08-22T10:20:00Z",
            "spec",
            STALE,
            "L2-C1",
            "L2-C6",
            "Store",
            "superseded",
            "closed",
            None,
        );
        // Removed: soft-deleted, hidden from every surface (list --all sees
        // it; show's counts and sections never do).
        seed_comment(
            &ids.real("TCK-0002"),
            "c-000008",
            "2026-08-22T10:25:00Z",
            "desc",
            &t2.desc_hash,
            "L1-C1",
            "L1-C4",
            "The",
            "hidden after removal",
            "open",
            Some("2026-08-23T08:00:00Z"),
        );

        // TCK-0131: the raw rows above are a pre-v13 database's legacy rows
        // — the migration backfill re-keys them to content-derived ids
        // (deterministic: the seeded ticket ids feed the derivation; the
        // legacy ids stay as aliases) and synthesizes their event log.
        store.backfill_discussion().expect("fixture backfill");
        // TCK-4c29: raw SQL bypasses the FTS index — index the seeded
        // comments and questions the way the write paths would have.
        store.rebuild_fts().expect("fixture fts rebuild");

        // 6. Fixed timestamps. The store wrote real `now_utc()` values;
        //    rewrite them with constants so renders are byte-stable. The
        //    revision hashes `closed_at` (not created/modified/deleted), so
        //    it is recomputed through the standard helper after the fix —
        //    the same function the write path uses, never a second hashing
        //    implementation.
        let fixes: [(&str, &str, &str, Option<&str>); 7] = [
            (
                &ids.real("TCK-0001"),
                "2026-08-20T09:00:00Z",
                "2026-08-21T10:30:00Z",
                None,
            ),
            (
                &ids.real("TCK-0002"),
                "2026-08-20T09:05:00Z",
                "2026-08-22T08:00:00Z",
                None,
            ),
            (
                &ids.real("TCK-0003"),
                "2026-08-20T09:10:00Z",
                "2026-08-22T09:00:00Z",
                None,
            ),
            (
                &ids.real("TCK-0004"),
                "2026-08-20T09:15:00Z",
                "2026-08-23T16:00:00Z",
                Some("2026-08-23T16:00:00Z"),
            ),
            (
                &ids.real("TCK-0005"),
                "2026-08-20T09:20:00Z",
                "2026-08-20T09:20:00Z",
                None,
            ),
            (
                &ids.real("TCK-0006"),
                "2026-08-21T09:00:00Z",
                "2026-08-22T09:15:00Z",
                None,
            ),
            (
                &ids.real("TCK-0007"),
                "2026-08-21T09:30:00Z",
                "2026-08-21T09:30:00Z",
                None,
            ),
        ];
        for (id, created, modified, closed) in fixes {
            let mut ticket = store.get_ticket(id).expect("fixture re-read").expect("row");
            ticket.created_at = created.to_string();
            ticket.modified_at = modified.to_string();
            ticket.closed_at = closed.map(str::to_string);
            ticket.status_changed_at = closed.unwrap_or(modified).to_string();
            // TCK-0118: pin the history's real `now`s — the creation entry
            // at `created`, every later move at the status stamp.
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
                "UPDATE tickets SET created_at = ?1, modified_at = ?2, closed_at = ?3, \
                 desc_hash = ?4, spec_hash = ?5, revision = ?6, status_changed_at = ?8, \
                 status_history = ?9 WHERE id = ?7",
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
            .expect("fixture timestamp fix");
        }
        // deleted_at is not hashed; `soft_delete_ticket` stamped a real now.
        conn.execute(
            &ids.real(
                "UPDATE tickets SET deleted_at = '2026-08-23T18:00:00Z' WHERE id = 'TCK-0007'",
            ),
            (),
        )
        .expect("fixture deleted_at fix");
    }
}
