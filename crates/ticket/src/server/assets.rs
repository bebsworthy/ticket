//! SPA asset source + static-file semantics (TCK-0019, SPEC §7).
//!
//! Two asset backends behind one [`Assets::get`]:
//!
//! - [`Assets::Embedded`] — the `rust-embed` folder `crates/ticket/spa/dist`
//!   (the literal `#[folder = "spa/dist/"]` resolves against
//!   `CARGO_MANIFEST_DIR`). Release builds embed the bytes into the binary;
//!   **debug builds read the folder from disk at runtime** (rust-embed's
//!   default; `debug-embed` would force embedding and is deliberately NOT
//!   enabled — dev keeps the no-rebuild loop). The checked-in placeholder
//!   `index.html` keeps every profile compiling without node.
//! - [`Assets::Disk`] — `$TICKET_SPA_DIR` (read once at startup): serve
//!   straight from a directory, dev mode during M3 (spec "Embedding").
//!   Works on any profile, unlike the debug-dynamic trick.
//!
//! Traversal guard: [`Assets::Disk`] reads go through [`safe_rel_path`] —
//! only `Component::Normal` segments are allowed, so `..`, absolute paths,
//! and prefix components never reach the filesystem. The embedded arm
//! cannot traverse (rust-embed keys are fixed at build time).
//!
//! Request paths are served as-is (no percent-decoding): emitted asset
//! names are plain (`index.html`, `app.<hash>.js`), and SPA history routes
//! never need decoding to fall through to the index.

use std::path::{Component, Path, PathBuf};

/// The embedded SPA folder (`crates/ticket/spa/dist` — see module docs).
/// `Clone`/`Debug` derive on the unit struct itself; `RustEmbed` adds the
/// asset accessors (`SpaDist::get`).
#[derive(Clone, Debug, rust_embed::RustEmbed)]
#[folder = "spa/dist/"]
pub struct SpaDist;

/// One asset lookup result: bytes plus a Content-Type.
pub struct Asset {
    /// File bytes.
    pub data: Vec<u8>,
    /// Content-Type (from `mime_guess`, `application/octet-stream` fallthrough).
    pub mime: String,
}

/// Where `serve` reads SPA assets from (see module docs).
#[derive(Debug, Clone)]
pub enum Assets {
    /// The rust-embed folder (release: embedded; debug: disk at the compile-
    /// time path).
    Embedded(SpaDist),
    /// `$TICKET_SPA_DIR` — explicit directory (dev mode).
    Disk(PathBuf),
}

impl Assets {
    /// The process's asset source: `$TICKET_SPA_DIR` when set (dev mode —
    /// also the hermetic-test injection point), else the embedded folder.
    pub fn from_env() -> Self {
        match std::env::var_os("TICKET_SPA_DIR") {
            Some(dir) => Assets::Disk(PathBuf::from(dir)),
            None => Assets::Embedded(SpaDist),
        }
    }

    /// Look one asset up by request path (`""` and `"/"` mean `index.html`).
    /// `Ok(None)` = no such asset (the static handler's miss path).
    pub fn get(&self, request_path: &str) -> Option<Asset> {
        let trimmed = request_path.trim_start_matches('/');
        let rel = if trimmed.is_empty() {
            "index.html"
        } else {
            trimmed
        };
        let data = match self {
            Assets::Embedded(_embedded) => SpaDist::get(rel)?.data.into_owned(),
            Assets::Disk(dir) => {
                let path = safe_rel_path(rel)?;
                std::fs::read(dir.join(path)).ok()?
            }
        };
        Some(Asset {
            data,
            mime: mime_guess::from_path(rel)
                .first_or_octet_stream()
                .to_string(),
        })
    }
}

/// Disk-mode traversal guard: `Some(path)` only when every component of
/// `rel` is a normal segment (no `..`, no leading `/`, no prefix). The
/// returned path is safe to join onto the SPA root.
fn safe_rel_path(rel: &str) -> Option<PathBuf> {
    let path = Path::new(rel);
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => out.push(part),
            // CurDir (`.`) is harmless but pointless; everything else —
            // ParentDir, RootDir, prefix — is a traversal or escape.
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

/// Cache-Control for an exact asset hit (spec "Process shape"; heuristic
/// logged in the TCK-0019 journal): a filename segment that looks like a
/// content hash (≥8 hex chars, at least one digit — hashed bundles always
/// mix digits in) earns `max-age=31536000, immutable`; everything else
/// revalidates after 5 minutes.
pub fn cache_control_for(request_path: &str) -> &'static str {
    if is_hashed_asset(request_path) {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=300"
    }
}

/// The hashed-asset heuristic: the file name (last path segment), split on
/// `.`/`-`/`_`, counts as hashed when ANY part is ≥8 hex characters and
/// contains at least one digit — `app.9f8e7d6c.js` matches, `style.css`
/// and `aaaaaaaa.js` (no digit) do not.
fn is_hashed_asset(request_path: &str) -> bool {
    let file_name = request_path.rsplit('/').next().unwrap_or_default();
    file_name.split(['.', '-', '_']).any(looks_like_hash)
}

/// ≥8 hex chars with ≥1 digit (`9f8e7d6c` yes, `aaaaaaaa` no, `main` no).
fn looks_like_hash(part: &str) -> bool {
    part.len() >= 8
        && part.bytes().all(|b| b.is_ascii_hexdigit())
        && part.bytes().any(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk_with(files: &[(&str, &str)]) -> (tempfile::TempDir, Assets) {
        let dir = tempfile::tempdir().expect("spa tempdir");
        for (name, body) in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("spa subdir");
            std::fs::write(path, body).expect("spa file");
        }
        let assets = Assets::Disk(dir.path().to_path_buf());
        (dir, assets)
    }

    #[test]
    fn hash_heuristic_matches_hashed_bundles_only() {
        assert!(is_hashed_asset("app.9f8e7d6c.js"));
        assert!(is_hashed_asset("assets/logo.a1b2c3d4e5f67890.png"));
        assert!(is_hashed_asset("vendor-9f8e7d6c.js"));
        assert!(is_hashed_asset("main.d3adb33fcafe.js"));
        // Plain names, too-short segments, all-alpha hex-length runs.
        assert!(!is_hashed_asset("style.css"));
        assert!(!is_hashed_asset("index.html"));
        assert!(!is_hashed_asset("aaaaaaaa.js"));
        assert!(!is_hashed_asset("app.9f8e7.js"));
        // Deep paths hash-check the FILE name only.
        assert!(!is_hashed_asset("9f8e7d6c/style.css"));
    }

    #[test]
    fn cache_control_split() {
        assert_eq!(
            cache_control_for("app.9f8e7d6c.js"),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(cache_control_for("index.html"), "public, max-age=300");
        assert_eq!(cache_control_for("style.css"), "public, max-age=300");
    }

    #[test]
    fn disk_assets_serve_index_and_files() {
        let (_keep, assets) = disk_with(&[
            ("index.html", "<html>SPA</html>"),
            ("app.9f8e7d6c.js", "console.log(1)"),
            ("assets/style.css", "body{}"),
        ]);
        let index = assets.get("").expect("index via empty path");
        assert_eq!(index.data, b"<html>SPA</html>");
        assert_eq!(index.mime, "text/html");
        let root = assets.get("/").expect("index via slash");
        assert_eq!(root.data, b"<html>SPA</html>");
        let js = assets.get("app.9f8e7d6c.js").expect("js");
        assert_eq!(js.mime, "text/javascript");
        let css = assets.get("assets/style.css").expect("nested css");
        assert_eq!(css.data, b"body{}");
        assert_eq!(css.mime, "text/css");
        assert!(assets.get("missing.png").is_none());
    }

    #[test]
    fn disk_assets_reject_traversal_and_absolute_paths() {
        let outside = tempfile::tempdir().expect("outside tempdir");
        std::fs::write(outside.path().join("secret.txt"), "secret").expect("outside file");
        let (_spa, assets) = disk_with(&[("index.html", "ok")]);
        // None of these may escape the SPA root — including a hand-built
        // relative climb that would resolve into the tempdir's parent.
        assert!(assets.get("../secret.txt").is_none());
        assert!(assets.get("..").is_none());
        assert!(assets.get("sub/../../secret.txt").is_none());
        assert!(assets.get("/etc/passwd").is_none());
        assert!(assets.get("").is_some());
        // The outside file stays unreadable through the assets API.
        let escapee = format!(
            "../{}",
            outside.path().file_name().unwrap().to_string_lossy()
        );
        assert!(assets.get(&escapee).is_none());
    }

    #[test]
    fn safe_rel_path_only_allows_normal_components() {
        assert_eq!(safe_rel_path("a/b.js"), Some(PathBuf::from("a/b.js")));
        assert_eq!(safe_rel_path("./a"), Some(PathBuf::from("a")));
        assert_eq!(safe_rel_path("../a"), None);
        assert_eq!(safe_rel_path("a/../../b"), None);
        assert_eq!(safe_rel_path("/abs"), None);
    }

    #[test]
    fn embedded_folder_ships_the_real_spa() {
        // Debug builds read crates/ticket/spa/dist from disk at runtime
        // (rust-embed default): this pins the CHECKED-IN build (the vite
        // shell with its mount point + hashed entry — TCK-0023 replaced
        // the old "SPA lands in TCK-0023" placeholder), so the marker the
        // integration tests assert on cannot silently vanish.
        let assets = Assets::Embedded(SpaDist);
        let index = assets.get("").expect("embedded index.html");
        let body = String::from_utf8_lossy(&index.data);
        assert!(body.contains("id=\"app\""), "no mount point: {body}");
        assert!(
            !body.contains("SPA lands in TCK-0023"),
            "the placeholder is back: {body}"
        );
    }
}
