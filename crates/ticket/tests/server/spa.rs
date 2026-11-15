//! TCK-0023 serve-level smoke: the COMMITTED build output in
//! `crates/ticket/spa/dist/` (what `npm run build` emits and the repo
//! checks in — the node-free `cargo build` story) served by the real
//! binary: `/` and a deep-link route return the SPA index (history
//! fallback, `no-cache`), the hashed asset carries the immutable cache
//! header, and the TCK-0019 placeholder is gone.
//!
//! Unlike `serve.rs` (hermetic tempdir SPAs), this test deliberately
//! serves the REPO's `spa/dist` via `$TICKET_SPA_DIR` — the artifact is
//! the thing under test. The project/registry stay hermetic (a
//! `common::World`).

use crate::common;

use std::path::{Path, PathBuf};

use common::serve::{http_get, ServeOpts, Server, Spa};

/// The repo's committed SPA build output (the rust-embed folder contents).
fn dist_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("spa")
        .join("dist")
}

/// `ticket serve --port 0 --no-open` on a hermetic project, serving the
/// repo's real `spa/dist` (panics upfront, with a fix hint, when the SPA
/// was never built — same contract as the justfile/CI ordering).
fn serve_dist() -> Server {
    Server::spawn(ServeOpts::new("TCK").spa(Spa::Dist))
}

/// All file names directly under `dist/assets/` (unsorted).
fn asset_names(assets: &Path) -> Vec<String> {
    std::fs::read_dir(assets)
        .expect("read dist/assets")
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

/// The hashed entry chunk under `dist/assets/` (name changes per build).
fn hashed_entry(dist: &Path) -> String {
    let mut names: Vec<String> = asset_names(&dist.join("assets"))
        .into_iter()
        .filter(|name| name.starts_with("index-"))
        .collect();
    names.sort();
    assert!(
        !names.is_empty(),
        "no hashed chunks in {} — the SPA build is incomplete",
        dist.join("assets").display()
    );
    let js: Vec<&String> = names.iter().filter(|n| n.ends_with(".js")).collect();
    let name = js.first().copied().unwrap_or(names.first().unwrap());
    format!("assets/{name}")
}

#[test]
fn root_serves_the_real_spa_index_not_the_placeholder() {
    let server = serve_dist();
    let reply = http_get(server.port, "/");
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "text/html");
    assert_eq!(reply.header("cache-control"), "public, max-age=300");
    let body = reply.body_str();
    // The real vite shell (TCK-0023), never the TCK-0019 placeholder.
    assert!(body.contains("id=\"app\""), "no mount point in: {body}");
    assert!(
        !body.contains("SPA lands in TCK-0023"),
        "placeholder still served: {body}"
    );
    assert!(
        body.contains("assets/index-"),
        "no hashed entry chunk referenced: {body}"
    );
}

#[test]
fn deep_link_routes_serve_the_spa_shell_with_no_cache() {
    let server = serve_dist();
    for path in ["/TCK", "/TCK/t/TCK-0001", "/TCK/themes", "/TCK/q"] {
        let reply = http_get(server.port, path);
        assert_eq!(reply.status, 200, "{path}");
        assert!(
            reply.body_str().contains("id=\"app\""),
            "{path}: not the SPA index"
        );
        assert_eq!(reply.header("cache-control"), "no-cache", "{path}");
    }
}

#[test]
fn hashed_assets_are_served_immutable() {
    let dist = dist_dir();
    let entry = hashed_entry(&dist);
    let server = serve_dist();
    let reply = http_get(server.port, &format!("/{entry}"));
    assert_eq!(reply.status, 200, "{entry}");
    assert_eq!(reply.header("content-type"), "text/javascript");
    assert_eq!(
        reply.header("cache-control"),
        "public, max-age=31536000, immutable"
    );
    let on_disk = std::fs::read(dist.join(&entry)).expect("chunk on disk");
    assert_eq!(
        reply.body, on_disk,
        "served bytes must equal the build output"
    );
    // Sanity: it is the real bundle (Svelte runtime marker), not a stub.
    assert!(reply.body.len() > 50_000, "suspiciously small bundle");
}

#[test]
fn the_built_stylesheet_is_served() {
    let dist = dist_dir();
    let mut names: Vec<String> = asset_names(&dist.join("assets"))
        .into_iter()
        .filter(|name| name.ends_with(".css"))
        .collect();
    names.sort();
    let css = names.first().expect("a css chunk").clone();
    let server = serve_dist();
    let reply = http_get(server.port, &format!("/assets/{css}"));
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "text/css");
    assert!(
        reply.body_str().contains("--tk-status-doing"),
        "design tokens missing from the built css"
    );
}
