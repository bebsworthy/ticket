//! TCK-n1kg: keep release SPA embeds fresh, and optionally assert a real
//! SPA. Never invokes node — building the SPA is `just spa`'s job.
//!
//! - Release-like builds (no debug assertions) track `spa/dist` and export
//!   `TICKET_SPA_STAMP` (a content hash of every dist file, or `absent`).
//!   `server/assets.rs` reads it with `env!`, so a changed dist recompiles
//!   the crate and the `RustEmbed` derive re-embeds it. Without this, a
//!   release build compiled before `just spa` keeps the placeholder
//!   forever (rust-embed only tracks files that existed at compile time).
//! - Debug builds read the dist from disk at runtime: no tracking, so
//!   `just spa` needs no Rust rebuild in dev.
//! - `TICKET_REQUIRE_SPA=1` (any profile) fails the build unless dist holds
//!   a real vite build — the release/CI assertion.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

const PLACEHOLDER_MARKER: &str = r#"<meta name="ticket-spa" content="placeholder">"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=TICKET_REQUIRE_SPA");

    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
    let Some(manifest) = manifest else {
        fail("CARGO_MANIFEST_DIR is not set");
    };
    let dist = manifest.join("spa").join("dist");

    if std::env::var("TICKET_REQUIRE_SPA").as_deref() == Ok("1") {
        if let Err(problem) = check_real_spa(&dist) {
            fail(&format!(
                "TICKET_REQUIRE_SPA=1: {problem} in crates/ticket/spa/dist — run `just spa` \
                 (node 24) before this build"
            ));
        }
    }

    if std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_none() {
        // A directory path makes cargo scan the tree's mtimes (directories
        // included). The PARENT `spa/` is tracked, not `spa/dist`: its own
        // mtime moves whenever dist is created, removed or moved back in,
        // even when the files inside keep old mtimes (`mv`, `cp -p`).
        println!("cargo:rerun-if-changed=spa");
        let stamp = if dist.is_dir() {
            match stamp(&dist) {
                Ok(stamp) => stamp,
                Err(err) => fail(&format!("cannot hash crates/ticket/spa/dist: {err}")),
            }
        } else {
            println!(
                "cargo:warning=building without the web UI (crates/ticket/spa/dist missing) \
                 — the binary will serve a placeholder"
            );
            "absent".to_string()
        };
        println!("cargo:rustc-env=TICKET_SPA_STAMP={stamp}");
    }
}

/// `Ok` when `dist` holds a real build: an `index.html` with the mount
/// point and without the placeholder marker, and at least one `.js` under
/// `assets/`.
fn check_real_spa(dist: &Path) -> Result<(), String> {
    let index = std::fs::read_to_string(dist.join("index.html"))
        .map_err(|_| "no index.html".to_string())?;
    if !index.contains("id=\"app\"") {
        return Err("index.html has no id=\"app\" mount point".to_string());
    }
    if index.contains(PLACEHOLDER_MARKER) {
        return Err("index.html is the placeholder page".to_string());
    }
    let has_js = std::fs::read_dir(dist.join("assets"))
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .any(|entry| entry.path().extension().is_some_and(|ext| ext == "js"))
        })
        .unwrap_or(false);
    if !has_js {
        return Err("no .js bundle under assets/".to_string());
    }
    Ok(())
}

/// sha256 over the sorted `(relative path, length, content sha256)` of
/// every file under `dist`.
fn stamp(dist: &Path) -> std::io::Result<String> {
    let mut files = Vec::new();
    collect(dist, dist, &mut files)?;
    files.sort();
    let mut hasher = Sha256::new();
    for rel in files {
        let bytes = std::fs::read(dist.join(&rel))?;
        hasher.update(rel.as_bytes());
        hasher.update([0]);
        hasher.update(bytes.len().to_string().as_bytes());
        hasher.update([0]);
        hasher.update(hex(&Sha256::digest(&bytes)).as_bytes());
        hasher.update(b"\n");
    }
    Ok(hex(&hasher.finalize()))
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<String>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(root, &path, out)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn fail(message: &str) -> ! {
    eprintln!("error: {message}");
    std::process::exit(1);
}
