//! TCK-tgxb: where the links of a document lead (`src/doc_links.rs`).

use std::collections::BTreeSet;

use ticket::doc_links::linked_paths;

/// `spa/tests/docLinks.test.ts` renders the same rows: what the page shows as
/// a link, and where it leads.
#[test]
fn linked_paths_match_the_shared_fixture() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(include_str!(
        "../../../../spa/tests/fixtures/doc-links.json"
    ))
    .expect("fixture parses");
    assert!(rows.len() >= 30);
    for row in rows {
        let text = |key: &str| row[key].as_str().expect("text").to_string();
        let paths = row["paths"].as_array().expect("paths").iter();
        let want: BTreeSet<String> = paths
            .map(|path| path.as_str().expect("path").to_string())
            .collect();
        assert_eq!(
            linked_paths(&text("doc"), &text("source")),
            want,
            "{:?}",
            text("source")
        );
    }
}

/// Where the parser here and the page's may not agree, nothing is counted.
/// (Not in the fixture: the page does show these.)
#[test]
fn what_the_page_might_not_show_is_not_counted() {
    for source in [
        "[^unused](no.txt)",
        "/www.[a](no.txt)",
        "http://[a](no.txt)",
    ] {
        assert!(linked_paths("d.md", source).is_empty(), "{source}");
    }
}
