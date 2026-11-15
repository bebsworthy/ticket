//! TCK-5akk: the golden-file comparison shared by every suite that pins
//! bytes under `tests/golden/` (TCK-0009's regime). Each file there is a
//! frozen contract: `scripts/check-goldens.sh` fails a diff that changes
//! one without touching `MD_FMT_VERSION`. Re-pin deliberately with
//! `BLESS=1 cargo test --test <suite>`.

use std::path::PathBuf;

/// `tests/golden/<name>` (`name` may carry a subdirectory, e.g.
/// `mirror/ticket-md-full.md`).
pub fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(name)
}

/// The pinned bytes of `tests/golden/<name>`.
#[track_caller]
pub fn read_golden(name: &str) -> String {
    let path = golden_path(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("cannot read golden {name} ({}): {err}", path.display()))
}

/// Byte-compare `rendered` (one trailing newline added) against the golden
/// file — or rewrite the file when `BLESS` is set (re-pinning mode).
#[track_caller]
pub fn check_or_bless(name: &str, rendered: &str) {
    let path = golden_path(name);
    if std::env::var_os("BLESS").is_some() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .unwrap_or_else(|err| panic!("cannot create golden dir {}: {err}", dir.display()));
        }
        std::fs::write(&path, format!("{rendered}\n"))
            .unwrap_or_else(|err| panic!("cannot write golden {name} ({}): {err}", path.display()));
        return;
    }
    let pinned = read_golden(name);
    assert_eq!(
        format!("{rendered}\n"),
        pinned,
        "{name} drifted from the golden file — if the change is intentional, \
         re-pin with `BLESS=1 cargo test --test {suite}` and bump \
         render::MD_FMT_VERSION in the same change",
        suite = env!("CARGO_CRATE_NAME"),
    );
}
