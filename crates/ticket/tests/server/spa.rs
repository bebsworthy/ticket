//! SPA serve semantics (TCK-0023), split by TCK-n1kg now that
//! `crates/ticket/spa/dist/` is a gitignored build artifact:
//!
//! - **Hermetic** (always run): index, `max-age=300`, deep-link history
//!   fallback with `no-cache`, immutable hashed assets and the css mime,
//!   against a tiny vite-shaped [`Spa::Files`] fixture.
//! - **Real build** (guarded): the repo's built dist served through
//!   `$TICKET_SPA_DIR` — the artifact is the thing under test. Without a
//!   dist these print `skipped: SPA not built` and return; with
//!   `TICKET_REQUIRE_SPA=1` (the CI `spa` job) a missing dist panics.
//! - **Placeholder** (only when dist is absent — the CI `gate` job): the
//!   embedded server (no `$TICKET_SPA_DIR`) serves the compiled-in
//!   placeholder at `/` and deep links, and the API still answers.
//!
//! The project/registry stay hermetic (a `common::World`).

use crate::common;

use std::path::{Path, PathBuf};

use common::serve::{http_get, ServeOpts, Server, Spa};

/// The fixture's hashed entry chunk and stylesheet (vite-shaped names).
const FIXTURE_JS: &str = "assets/index-0123456789ab.js";
const FIXTURE_CSS: &str = "assets/index-0123456789ab.css";

/// A vite-shaped SPA tree: an index with the mount point plus one hashed
/// chunk and stylesheet.
fn fixture_files() -> Vec<(String, String)> {
    vec![
        (
            "index.html".to_string(),
            format!(
                "<!doctype html><html><head><script type=\"module\" src=\"/{FIXTURE_JS}\"></script>\
                 <link rel=\"stylesheet\" href=\"/{FIXTURE_CSS}\"></head>\
                 <body><div id=\"app\"></div></body></html>"
            ),
        ),
        (FIXTURE_JS.to_string(), "console.log('spa')".to_string()),
        (FIXTURE_CSS.to_string(), ":root{--tk-x:1}".to_string()),
    ]
}

fn serve_fixture() -> Server {
    Server::spawn(ServeOpts::new("TCK").spa(Spa::Files(fixture_files())))
}

// --- hermetic serve semantics --------------------------------------------------------

#[test]
fn root_serves_the_index_with_a_short_cache() {
    let server = serve_fixture();
    let reply = http_get(server.port, "/");
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "text/html");
    assert_eq!(reply.header("cache-control"), "public, max-age=300");
    assert!(
        reply.body_str().contains("id=\"app\""),
        "{}",
        reply.body_str()
    );
}

#[test]
fn deep_link_routes_serve_the_spa_shell_with_no_cache() {
    let server = serve_fixture();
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
    let server = serve_fixture();
    let reply = http_get(server.port, &format!("/{FIXTURE_JS}"));
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "text/javascript");
    assert_eq!(
        reply.header("cache-control"),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(reply.body_str(), "console.log('spa')");
}

#[test]
fn stylesheets_carry_the_css_mime() {
    let server = serve_fixture();
    let reply = http_get(server.port, &format!("/{FIXTURE_CSS}"));
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "text/css");
}

// --- the real build (guarded) --------------------------------------------------------

/// The repo's SPA build output (the rust-embed folder contents).
fn dist_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("spa")
        .join("dist")
}

/// `true` when the real dist is there to test. Absent: `false` (the
/// caller returns — a pure-cargo checkout has no SPA), unless
/// `TICKET_REQUIRE_SPA=1` demands one.
fn real_spa_built() -> bool {
    if dist_dir().join("index.html").is_file() {
        return true;
    }
    assert!(
        std::env::var("TICKET_REQUIRE_SPA").as_deref() != Ok("1"),
        "TICKET_REQUIRE_SPA=1 but {} has no index.html — run `just spa`",
        dist_dir().display()
    );
    eprintln!("skipped: SPA not built");
    false
}

/// `ticket serve` on a hermetic project, serving the repo's real dist.
fn serve_dist() -> Server {
    Server::spawn(ServeOpts::new("TCK").spa(Spa::Dist))
}

/// All file names directly under `dist/assets/`, sorted.
fn asset_names(assets: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(assets)
        .expect("read dist/assets")
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

#[test]
fn the_real_index_is_the_vite_shell() {
    if !real_spa_built() {
        return;
    }
    let server = serve_dist();
    let body = http_get(server.port, "/").body_str();
    assert!(body.contains("id=\"app\""), "no mount point in: {body}");
    assert!(
        !body.contains(r#"content="placeholder""#),
        "the placeholder is in the dist: {body}"
    );
    assert!(
        body.contains("assets/index-"),
        "no hashed entry chunk referenced: {body}"
    );
}

#[test]
fn the_real_bundle_is_served_byte_for_byte() {
    if !real_spa_built() {
        return;
    }
    let dist = dist_dir();
    let js = asset_names(&dist.join("assets"))
        .into_iter()
        .find(|name| name.starts_with("index-") && name.ends_with(".js"))
        .expect("a hashed entry chunk in dist/assets");
    let entry = format!("assets/{js}");
    let server = serve_dist();
    let reply = http_get(server.port, &format!("/{entry}"));
    assert_eq!(reply.status, 200, "{entry}");
    assert_eq!(
        reply.header("cache-control"),
        "public, max-age=31536000, immutable"
    );
    let on_disk = std::fs::read(dist.join(&entry)).expect("chunk on disk");
    assert_eq!(
        reply.body, on_disk,
        "served bytes must equal the build output"
    );
    // Sanity: it is the real bundle, not a stub.
    assert!(reply.body.len() > 50_000, "suspiciously small bundle");
}

#[test]
fn the_real_stylesheet_carries_the_design_tokens() {
    if !real_spa_built() {
        return;
    }
    let css = asset_names(&dist_dir().join("assets"))
        .into_iter()
        .find(|name| name.ends_with(".css"))
        .expect("a css chunk");
    let server = serve_dist();
    let reply = http_get(server.port, &format!("/assets/{css}"));
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), "text/css");
    assert!(
        reply.body_str().contains("--tk-status-doing"),
        "design tokens missing from the built css"
    );
}

#[test]
fn the_real_icons_are_served_as_images() {
    if !real_spa_built() {
        return;
    }
    let server = serve_dist();
    let index = http_get(server.port, "/").body_str();
    for (name, mime) in [
        ("favicon.svg", "image/svg+xml"),
        ("favicon.png", "image/png"),
        ("apple-touch-icon.png", "image/png"),
    ] {
        assert!(
            index.contains(&format!("href=\"/{name}\"")),
            "{name} is not linked in: {index}"
        );
        let reply = http_get(server.port, &format!("/{name}"));
        assert_eq!(reply.status, 200, "{name}");
        assert_eq!(reply.header("content-type"), mime, "{name}");
        // Unhashed: short-lived, so a new icon arrives.
        assert_eq!(
            reply.header("cache-control"),
            "public, max-age=300",
            "{name}"
        );
    }
}

// --- the placeholder (dist absent) ---------------------------------------------------

#[test]
fn an_unbuilt_binary_serves_the_placeholder_and_the_api() {
    // Debug binaries read the dist from disk, so this leg exists only
    // where it was never built (the CI `gate` job); the other leg is the
    // `is_placeholder` unit test.
    if dist_dir().join("index.html").is_file() {
        eprintln!("skipped: SPA is built (placeholder leg runs without dist)");
        return;
    }
    let server = Server::spawn(ServeOpts::new("TCK").spa(Spa::Embedded));
    for path in ["/", "/TCK/t/TCK-0001"] {
        let reply = http_get(server.port, path);
        assert_eq!(reply.status, 200, "{path}");
        assert_eq!(reply.header("content-type"), "text/html", "{path}");
        let body = reply.body_str();
        assert!(
            body.contains(r#"<meta name="ticket-spa" content="placeholder">"#),
            "{path}: not the placeholder: {body}"
        );
        assert!(!body.contains("id=\"app\""), "{path}");
    }
    assert_eq!(
        http_get(server.port, "/TCK/t/TCK-0001").header("cache-control"),
        "no-cache"
    );
    let projects = http_get(server.port, "/api/projects");
    assert_eq!(projects.status, 200);
    assert!(projects.json().is_object(), "{}", projects.body_str());
}
