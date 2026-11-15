//! TCK-0007 in-process command tests (everything injected): the link
//! mutation summary line + JSON envelope shapes, sugar equivalence at the
//! output level (identical bytes), the spec-exact cycle warning (2-cycle
//! and 4-cycle, warned exactly once), the `links` view render in both
//! modes, and the command-level error surface. Hermeticity: tempdir
//! home/registry/project per test (the `task_commands.rs` convention).

use std::path::PathBuf;

use tempfile::{tempdir, TempDir};

use ticket::error::ErrorKind;
use ticket::model::TicketStatus;
use ticket::project::commands::init_with;
use ticket::project::registry::Registry;
use ticket::project::resolution::{resolve_with, ResolvedProject};
use ticket::store::{invalid_link_kind, LinkKind};
use ticket::task::{link_with, links_with, new_with, LinkAction};

#[path = "common/ids.rs"]
mod ids;

/// TCK-0128: every sandbox draws ids from this seed, so the k-th ticket of
/// every sandbox in a test carries the same hash id (two sandboxes compare
/// equal). Its first eight draws ASCEND, so the id order the link engine
/// sorts by (cycle rotation to the smallest id) equals creation order.
const SEED: u64 = 85107;

thread_local! {
    /// The placeholders `TCK-0001..` ↔ the seeded hash ids.
    static IDS: ids::Ids = ids::Ids::new();
}

/// Rewrite placeholders (`TCK-0001` = the first ticket) to the real ids.
fn t(text: &str) -> String {
    IDS.with(|ids| ids.real(text))
}

// --- sandbox ------------------------------------------------------------------

struct Sandbox {
    _home: TempDir,
    _registry_dir: TempDir,
    _project: TempDir,
    registry_path: PathBuf,
    project_path: PathBuf,
}

impl Sandbox {
    fn new() -> Sandbox {
        let home = tempdir().unwrap();
        let registry_dir = tempdir().unwrap();
        let project = tempdir().unwrap();
        let registry_path = registry_dir.path().join("projects.toml");
        let project_path = project.path().to_path_buf();
        let mut registry = Registry::at(&registry_path).unwrap();
        init_with(
            "TCK",
            Some(project_path.to_str().unwrap()),
            None,
            false,
            home.path(),
            &std::env::temp_dir(),
            &mut registry,
        )
        .unwrap();
        Sandbox {
            _home: home,
            _registry_dir: registry_dir,
            _project: project,
            registry_path,
            project_path,
        }
    }

    fn resolved(&self) -> ResolvedProject {
        let registry = Registry::at(&self.registry_path).unwrap();
        let resolved = resolve_with(None, &self.project_path, &registry).unwrap();
        resolved.store.set_id_seed(SEED);
        resolved
    }

    /// `n` tickets TCK-0001..=n titled `Ticket k`.
    fn tickets(&self, n: usize) {
        let mut resolved = self.resolved();
        for k in 1..=n {
            let out = new_with(
                &mut resolved,
                &format!("Ticket {k}"),
                TicketStatus::Todo,
                None,
                None,
            )
            .unwrap();
            IDS.with(|ids| ids.learn(out.data["id"].as_str().unwrap()));
        }
    }
}

// --- mutation output shapes ------------------------------------------------------

#[test]
fn link_add_remove_print_one_summary_line_with_stored_edges() {
    let sb = Sandbox::new();
    sb.tickets(3);
    let mut resolved = sb.resolved();

    let out = link_with(
        &mut resolved,
        &t("TCK-0001"),
        LinkAction::Add,
        LinkKind::Blocks,
        &t("TCK-0002"),
    )
    .unwrap();
    assert_eq!(out.markdown, t("link added: TCK-0001 blocks TCK-0002"));
    assert_eq!(out.data["action"], "add");
    assert_eq!(out.data["from"], t("TCK-0001"));
    assert_eq!(out.data["kind"], "blocks");
    assert_eq!(out.data["to"], t("TCK-0002"));
    assert!(
        out.data.get("cycle").is_none(),
        "no cycle key without a cycle: {}",
        out.data
    );

    // blocked-by sugar reports the STORED edge, so both spellings of one
    // edge print identical output (pinned by the next test).
    let out = link_with(
        &mut resolved,
        &t("TCK-0003"),
        LinkAction::Add,
        LinkKind::BlockedBy,
        &t("TCK-0001"),
    )
    .unwrap();
    assert_eq!(out.markdown, t("link added: TCK-0001 blocks TCK-0003"));
    assert_eq!(out.data["kind"], "blocks");

    let out = link_with(
        &mut resolved,
        &t("TCK-0002"),
        LinkAction::Remove,
        LinkKind::BlockedBy,
        &t("TCK-0001"),
    )
    .unwrap();
    assert_eq!(out.markdown, t("link removed: TCK-0001 blocks TCK-0002"));
    assert_eq!(out.data["action"], "remove");
    assert_eq!(out.data["from"], t("TCK-0001"));
    assert_eq!(out.data["to"], t("TCK-0002"));

    let out = link_with(
        &mut resolved,
        &t("TCK-0001"),
        LinkAction::Add,
        LinkKind::Related,
        &t("TCK-0003"),
    )
    .unwrap();
    assert_eq!(out.markdown, t("link added: TCK-0001 related TCK-0003"));
    assert_eq!(out.data["kind"], "related");
}

#[test]
fn sugar_spellings_produce_identical_output() {
    // `A link add blocked-by B` ≡ `B link add blocks A` — byte-identical
    // markdown AND identical JSON, because both report the stored edge.
    let sb_a = Sandbox::new();
    sb_a.tickets(2);
    let mut a = sb_a.resolved();
    let out_a = link_with(
        &mut a,
        &t("TCK-0001"),
        LinkAction::Add,
        LinkKind::BlockedBy,
        &t("TCK-0002"),
    )
    .unwrap();

    let sb_b = Sandbox::new();
    sb_b.tickets(2);
    let mut b = sb_b.resolved();
    let out_b = link_with(
        &mut b,
        &t("TCK-0002"),
        LinkAction::Add,
        LinkKind::Blocks,
        &t("TCK-0001"),
    )
    .unwrap();

    assert_eq!(out_a.markdown, out_b.markdown);
    assert_eq!(out_a.data, out_b.data);
    assert_eq!(out_a.markdown, t("link added: TCK-0002 blocks TCK-0001"));

    // Sugar removal finds the stored direction from either side.
    let out = link_with(
        &mut a,
        &t("TCK-0001"),
        LinkAction::Remove,
        LinkKind::BlockedBy,
        &t("TCK-0002"),
    )
    .unwrap();
    assert_eq!(out.markdown, t("link removed: TCK-0002 blocks TCK-0001"));
}

// --- cycle warning ----------------------------------------------------------------

#[test]
fn two_cycle_warns_once_with_the_spec_exact_line() {
    let sb = Sandbox::new();
    sb.tickets(2);
    let mut resolved = sb.resolved();
    link_with(
        &mut resolved,
        &t("TCK-0001"),
        LinkAction::Add,
        LinkKind::Blocks,
        &t("TCK-0002"),
    )
    .unwrap();

    let out = link_with(
        &mut resolved,
        &t("TCK-0002"),
        LinkAction::Add,
        LinkKind::Blocks,
        &t("TCK-0001"),
    )
    .unwrap();
    assert_eq!(
        out.markdown,
        t("link added: TCK-0002 blocks TCK-0001\n\
         ⚠ blocks cycle detected: TCK-0001 → TCK-0002 → TCK-0001")
    );
    assert_eq!(
        out.data["cycle"],
        serde_json::json!([&t("TCK-0001"), &t("TCK-0002"), &t("TCK-0001")])
    );
    // Exactly one warning line, never an error: exit path stays Ok.
    assert_eq!(out.markdown.matches("⚠").count(), 1);
    assert_eq!(out.markdown.matches("cycle detected").count(), 1);

    // Re-adding the closing edge via the sugar direction gives the same
    // cycle report (stored edge (TCK-0001, TCK-0002), rotated the same).
    link_with(
        &mut resolved,
        &t("TCK-0002"),
        LinkAction::Remove,
        LinkKind::Blocks,
        &t("TCK-0001"),
    )
    .unwrap();
    let out = link_with(
        &mut resolved,
        &t("TCK-0001"),
        LinkAction::Add,
        LinkKind::BlockedBy,
        &t("TCK-0002"),
    )
    .unwrap();
    assert!(
        out.markdown.ends_with(&t(
            "⚠ blocks cycle detected: TCK-0001 → TCK-0002 → TCK-0001"
        )),
        "{}",
        out.markdown
    );
}

#[test]
fn four_cycle_and_dag() {
    let sb = Sandbox::new();
    sb.tickets(4);
    let mut resolved = sb.resolved();
    for (a, b) in [
        (&t("TCK-0001"), &t("TCK-0002")),
        (&t("TCK-0002"), &t("TCK-0003")),
    ] {
        let out = link_with(&mut resolved, a, LinkAction::Add, LinkKind::Blocks, b).unwrap();
        assert!(
            !out.markdown.contains("cycle"),
            "DAG edge: {}",
            out.markdown
        );
        assert!(out.data.get("cycle").is_none());
    }
    let out = link_with(
        &mut resolved,
        &t("TCK-0003"),
        LinkAction::Add,
        LinkKind::Blocks,
        &t("TCK-0004"),
    )
    .unwrap();
    assert!(!out.markdown.contains("cycle"));
    let out = link_with(
        &mut resolved,
        &t("TCK-0001"),
        LinkAction::Add,
        LinkKind::BlockedBy,
        &t("TCK-0004"),
    )
    .unwrap();
    assert!(
        out.markdown.starts_with(&t(
            "link added: TCK-0004 blocks TCK-0001\n⚠ blocks cycle detected: \
         TCK-0001 → TCK-0002 → TCK-0003 → TCK-0004 → TCK-0001"
        )),
        "{}",
        out.markdown
    );
    assert_eq!(
        out.data["cycle"],
        serde_json::json!([
            &t("TCK-0001"),
            &t("TCK-0002"),
            &t("TCK-0003"),
            &t("TCK-0004"),
            &t("TCK-0001")
        ])
    );

    // `links` on the cyclic graph terminates and renders, from every node.
    let out = links_with(&mut resolved, &t("TCK-0002")).unwrap();
    assert!(out.markdown.starts_with(&t("# TCK-0002 · links")));
    assert!(out.markdown.contains(&t("TCK-0003 (Ticket 3)")));
    for k in 1..=4 {
        let id = t(&format!("TCK-{k:04}"));
        let out = links_with(&mut resolved, &id).unwrap();
        assert!(out.markdown.starts_with(&format!("# {id} · links")));
    }
}

// --- links view --------------------------------------------------------------------

#[test]
fn links_view_renders_titles_inline_and_aligned() {
    let sb = Sandbox::new();
    sb.tickets(2);
    let mut resolved = sb.resolved();
    link_with(
        &mut resolved,
        &t("TCK-0001"),
        LinkAction::Add,
        LinkKind::Blocks,
        &t("TCK-0002"),
    )
    .unwrap();
    let out = links_with(&mut resolved, &t("TCK-0001")).unwrap();
    assert_eq!(
        out.markdown,
        t("# TCK-0001 · links\n\nblocks:      TCK-0002 (Ticket 2)\n\
         blocked-by:  -\nrelated:     -\nparent:      -\nchildren:    -")
    );
    // The other side derives the inverse from the same row.
    let out = links_with(&mut resolved, &t("TCK-0002")).unwrap();
    assert_eq!(
        out.markdown,
        t("# TCK-0002 · links\n\nblocks:      -\n\
         blocked-by:  TCK-0001 (Ticket 1)\nrelated:     -\nparent:      -\nchildren:    -")
    );
    // JSON: three arrays of {id, title}.
    let out = links_with(&mut resolved, &t("TCK-0002")).unwrap();
    assert_eq!(
        out.data,
        serde_json::json!({
            "id": &t("TCK-0002"),
            "blocks": [],
            "blocked_by": [{ "id": &t("TCK-0001"), "title": "Ticket 1" }],
            "related": [],
            "parent": null,
            "children": [],
            "children_done": 0,
            "children_total": 0,
        })
    );
}

#[test]
fn links_view_truncates_long_titles_in_markdown_only() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let long = "Drift detection between the database and the markdown mirror";
    for title in ["Anchor", long] {
        let out = new_with(&mut resolved, title, TicketStatus::Todo, None, None).unwrap();
        IDS.with(|ids| ids.learn(out.data["id"].as_str().unwrap()));
    }
    link_with(
        &mut resolved,
        &t("TCK-0001"),
        LinkAction::Add,
        LinkKind::Related,
        &t("TCK-0002"),
    )
    .unwrap();
    let out = links_with(&mut resolved, &t("TCK-0001")).unwrap();
    let shown = out.markdown.lines().nth(4).unwrap_or_default().to_string();
    assert!(shown.starts_with(&t("related:     TCK-0002 (")), "{shown}");
    assert!(shown.ends_with("…)"), "ellipsis-terminated: {shown}");
    // The rendered title is a strict prefix of the real one + ellipsis.
    let title = shown
        .trim_start_matches(&t("related:     TCK-0002 ("))
        .trim_end_matches(')')
        .trim_end_matches('…')
        .to_string();
    assert!(long.starts_with(&title), "{title} vs {long}");
    // JSON keeps the FULL title — truncation is display-only.
    assert_eq!(out.data["related"][0]["title"], long);
}

#[test]
fn links_on_an_unknown_ticket_is_not_found() {
    let sb = Sandbox::new();
    sb.tickets(1);
    let mut resolved = sb.resolved();
    let err = links_with(&mut resolved, "TCK-9999").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(err.message.contains("TCK-9999"));
}

// --- kind parsing ----------------------------------------------------------------

#[test]
fn link_kind_parsing_and_the_invalid_kind_error() {
    for (raw, kind) in [
        ("blocks", LinkKind::Blocks),
        ("blocked-by", LinkKind::BlockedBy),
        ("related", LinkKind::Related),
    ] {
        assert_eq!(LinkKind::parse(raw), Some(kind));
        assert_eq!(kind.as_str(), raw);
    }
    for raw in ["blockedby", "BLOCKS", " blocks", "blocks "] {
        assert_eq!(LinkKind::parse(raw), None, "{raw:?}");
    }
    let err = invalid_link_kind("blockedby");
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message.contains("invalid link kind \"blockedby\""),
        "{}",
        err.message
    );
    assert!(err.message.contains("blocks|blocked-by|related"));
}
