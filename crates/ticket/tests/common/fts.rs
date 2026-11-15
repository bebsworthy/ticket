//! TCK-4c29: the FTS consistency assertion every write-path suite ends
//! with. The check itself lives in the library
//! ([`Store::fts_consistency`]: the live index against an in-memory
//! rebuild, plus the `fts_rows` owner map); this module only renders a
//! failure readably.

use std::path::Path;

use ticket::store::{FtsConsistency, Store};

use super::clones::TwoClones;
use super::sandbox::Sandbox;

/// Panic (with the four fields rendered) unless `store`'s index equals
/// what a rebuild would write. Call it after the test's last mutation.
#[track_caller]
pub fn assert_fts_consistent(store: &Store) {
    let report = store.fts_consistency().expect("fts consistency check");
    if !report.is_consistent() {
        panic!("FTS index is inconsistent:\n{}", render(&report));
    }
}

/// [`assert_fts_consistent`] on a fresh `Store::open(root)`, for
/// binary-driven suites that have no store in hand. Run it only once no
/// child process still writes the project.
#[track_caller]
pub fn assert_fts_consistent_at(root: &Path) {
    let store = Store::open(root).expect("open store for the fts check");
    assert_fts_consistent(&store);
}

fn render(report: &FtsConsistency) -> String {
    let rows = |rows: &[ticket::store::FtsRow]| -> String {
        rows.iter()
            .map(|row| format!("    {} {} {:?}\n", row.ticket_id, row.source, row.body))
            .collect()
    };
    format!(
        "  unmapped (fts rows without an fts_rows owner): {}\n  \
         dangling (fts_rows entries without an fts row): {}\n  \
         missing (expected, not indexed): {}\n{}  \
         extra (indexed, not expected): {}\n{}",
        report.unmapped,
        report.dangling,
        report.missing.len(),
        rows(&report.missing),
        report.extra.len(),
        rows(&report.extra),
    )
}

impl Sandbox {
    /// [`assert_fts_consistent`] on a fresh handle onto this sandbox.
    #[track_caller]
    pub fn assert_fts_consistent(&self) {
        assert_fts_consistent(&self.resolved().store);
    }
}

impl TwoClones {
    /// [`assert_fts_consistent`] on both clones.
    #[track_caller]
    pub fn assert_fts_consistent(&self) {
        assert_fts_consistent(&self.a.store);
        assert_fts_consistent(&self.b.store);
    }
}
