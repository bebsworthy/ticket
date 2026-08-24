//! Provisional golden test for the TCK-0007 `links` view render. Like the
//! TCK-0004 goldens, this pins the provisional shape byte-for-byte so it
//! cannot churn silently before TCK-0009 formalizes the markdown contract
//! (CONVENTIONS: goldens under tests/golden/).

use ticket::render;
use ticket::store::{LinkEntries, LinkEntry};

fn entry(id: &str, title: &str) -> LinkEntry {
    LinkEntry {
        id: id.to_string(),
        title: title.to_string(),
    }
}

/// Load one golden file (fails with the path on any I/O problem).
fn golden(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read golden {name} ({}): {err}", path.display()))
}

#[test]
fn links_view_render_is_pinned_by_the_golden_file() {
    let entries = LinkEntries {
        blocks: vec![
            entry(
                "TCK-0011",
                "Drift detection between the database and the markdown mirror",
            ),
            entry("TCK-0017", "Mirror auto-import"),
        ],
        blocked_by: vec![entry(
            "TCK-0005",
            "Document hashes and composite ticket revisions",
        )],
        related: vec![entry("TCK-0017", "Mirror auto-import")],
    };
    let rendered = render::links_view("TCK-0010", &entries);
    assert_eq!(
        format!("{rendered}\n"),
        golden("links-view.md"),
        "links view drifted from the golden file — if the change is \
         intentional, update tests/golden/links-view.md in the same commit"
    );
    // Deterministic across calls (nothing map- or time-order-dependent).
    assert_eq!(rendered, render::links_view("TCK-0010", &entries));
}

#[test]
fn links_view_titles_truncate_at_40_chars_with_an_ellipsis() {
    let entries = LinkEntries {
        blocks: vec![entry("TCK-0001", &"x".repeat(40))],
        blocked_by: vec![entry("TCK-0002", &"y".repeat(41))],
        related: vec![],
    };
    let rendered = render::links_view("TCK-0009", &entries);
    // 40 exactly fits untouched; 41 truncates to 40 + ellipsis; empty lists
    // render `-`.
    assert!(
        rendered.contains(&format!("TCK-0001 ({})", "x".repeat(40))),
        "{rendered}"
    );
    assert!(
        rendered.contains(&format!("TCK-0002 ({}…)", "y".repeat(40))),
        "{rendered}"
    );
    assert!(rendered.contains("related:     -"), "{rendered}");
    // Char-boundary safety: a multi-byte char straddling the cut never
    // panics and the cut stays within the width.
    let cjk = "票".repeat(45);
    let entries = LinkEntries {
        blocks: vec![entry("TCK-0003", &cjk)],
        blocked_by: vec![],
        related: vec![],
    };
    let rendered = render::links_view("TCK-0009", &entries);
    assert!(
        rendered.contains(&format!("TCK-0003 ({}…)", "票".repeat(40))),
        "{rendered}"
    );
}
