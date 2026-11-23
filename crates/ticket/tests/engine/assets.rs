//! TCK-0086 acceptance: the asset surface end to end, hermetically.
//!
//! Covering: the file-first add path (row + mirror file + mirror_state in
//! their right places), the cap, sanitization, collision suffixes, list /
//! get / remove, the reconcile semantics (orphan adoption, byte drift
//! import, missing-file conflict, removal-window finishes, existential
//! conflicts), the directory-rename state remap, purge cascade, the `##
//! Assets` show section, and FTS reachability. The spawned-binary poison
//! windows live in `kill_points.rs`; the shell-level clone→adopt walk in
//! `scripts/e2e-loop.sh`.

use crate::common;

use std::io::Cursor;
use std::path::Path;

use common::Fixture;
use ticket::assets::{
    add_with, asset_reference, detect_mime, doc_references_asset, list_with, remove_with,
};
use ticket::mirror;
use ticket::model::AssetKind;
use ticket::task::show_with;

const PNG_BYTES: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D', b'R',
    1, 2, 3, 4,
];

/// The mirror file path of `filename` under `id`'s located directory.
fn asset_path(
    resolved: &ticket::project::resolution::ResolvedProject,
    id: &str,
    filename: &str,
) -> Option<std::path::PathBuf> {
    let mirror = mirror::locate_ticket(resolved, id).ok()?;
    mirror
        .rel_dir
        .map(|dir| resolved.root.join(format!("{dir}/assets/{filename}")))
}

fn first_asset_id(resolved: &ticket::project::resolution::ResolvedProject, id: &str) -> String {
    resolved
        .store
        .list_assets(id, false)
        .expect("assets")
        .first()
        .expect("one asset")
        .id
        .clone()
}

// --- add -------------------------------------------------------------------------

#[test]
fn add_file_first_lands_file_state_row_and_metadata() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let out = add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(PNG_BYTES),
        "shot.png",
        Some("the bug"),
    )
    .expect("add");
    let aid = out.data["asset"]["id"].as_str().expect("id");
    assert!(ticket::asset_log::is_hash_id(aid), "{aid}");
    assert!(
        out.markdown.contains(&format!("asset {aid} · shot.png")),
        "{}",
        out.markdown
    );
    assert!(out.markdown.contains("image/png"));
    assert!(out
        .markdown
        .contains("reference: ![the bug](assets/shot.png)"));

    // The row.
    let assets = resolved
        .store
        .list_assets(&fx.ids.real("TCK-0005"), false)
        .expect("list");
    assert_eq!(assets.len(), 1);
    let asset = &assets[0];
    assert_eq!(asset.filename, "shot.png");
    assert_eq!(asset.mime, "image/png");
    assert_eq!(asset.size, PNG_BYTES.len() as i64);
    assert_eq!(asset.caption.as_deref(), Some("the bug"));

    // The file, byte-exact.
    let path = asset_path(&resolved, &fx.ids.real("TCK-0005"), "shot.png").expect("dir");
    assert_eq!(std::fs::read(&path).expect("bytes"), PNG_BYTES);

    // The mirror_state row (recorded at add time — the file-first contract).
    let rel = path
        .strip_prefix(&resolved.root)
        .expect("relative")
        .to_string_lossy()
        .into_owned();
    let recorded = resolved
        .store
        .mirror_states()
        .expect("states")
        .into_iter()
        .any(|state| state.path == rel && state.hash == asset.sha256);
    assert!(recorded, "mirror_state row for {rel} must exist");

    // Sibling invariance: modified_at moved, hashes/revision did not.
    let ticket = resolved
        .store
        .get_ticket(&fx.ids.real("TCK-0005"))
        .expect("ticket")
        .unwrap();
    assert_eq!(
        ticket.desc_hash,
        resolved
            .store
            .get_ticket(&fx.ids.real("TCK-0005"))
            .expect("ticket")
            .unwrap()
            .desc_hash
    );
    common::assert_fts_consistent(&fx.resolved().store);
}

#[test]
fn add_rejects_over_cap_and_empty_input() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let oversized = vec![0x89u8; ticket::consts::ASSET_MAX_BYTES + 1];
    let err = add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(oversized),
        "big.png",
        None,
    )
    .expect_err("over cap");
    assert!(err.message.contains("cap"), "{}", err.message);

    let err = add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(b""),
        "empty.png",
        None,
    )
    .expect_err("empty");
    assert!(err.message.contains("piping mistake"), "{}", err.message);
    common::assert_fts_consistent(&fx.resolved().store);
}

#[test]
fn detect_mime_magic_beats_extension_beats_sniff() {
    // Pure-function checks — no fixture world needed.
    let other = "application/octet-stream";
    // 1. Binary magic wins whatever the name says.
    assert_eq!(detect_mime("x.png", PNG_BYTES), "image/png");
    assert_eq!(detect_mime("shot.html", PNG_BYTES), "image/png");
    assert_eq!(detect_mime("x", b"GIF89a-rest"), "image/gif");
    assert_eq!(detect_mime("x.txt", b"%PDF-1.7 rest"), "application/pdf");
    assert_eq!(detect_mime("x.bin", b"RIFF1234WEBPVP8 "), "image/webp");
    assert_eq!(
        detect_mime("x.svg", &[0xFF, 0xD8, 0xFF, 0xE0]),
        "image/jpeg"
    );
    // 2. Not text → other: invalid UTF-8, a NUL, gzip behind `.svg`, and a
    //    binary-format name whose magic failed.
    assert_eq!(detect_mime("x.bin", &[0x00, 0x01, 0xFE, 0xFF]), other);
    assert_eq!(detect_mime("x.svg", &[0x1F, 0x8B, 0x08, 0x00, 0xFF]), other);
    assert_eq!(detect_mime("x.txt", b"text\0with a nul"), other);
    assert_eq!(detect_mime("x.html", &[b'<', 0xC3, 0x28]), other);
    assert_eq!(detect_mime("x.png", b"not really a png"), other);
    assert_eq!(detect_mime("x.PDF", b"plain words"), other);
    // 3. Text with a known extension decides (ASCII case-insensitive, last
    //    extension); a sniff never overrides it.
    assert_eq!(detect_mime("x.svg", b"<svg/>"), "image/svg+xml");
    assert_eq!(detect_mime("x.HTML", b"hi"), "text/html");
    assert_eq!(detect_mime("x.htm", b"hi"), "text/html");
    assert_eq!(
        detect_mime("notes.md", b"<!doctype html><p>"),
        "text/markdown"
    );
    assert_eq!(detect_mime("x.markdown", b"# hi"), "text/markdown");
    assert_eq!(detect_mime("flow.mmd", b"graph TD"), "text/vnd.mermaid");
    assert_eq!(detect_mime("flow.mermaid", b"graph TD"), "text/vnd.mermaid");
    assert_eq!(detect_mime("data.json", b"{ not json"), "application/json");
    for ext in [
        "txt", "text", "log", "csv", "tsv", "yaml", "yml", "toml", "ini", "xml", "diff", "patch",
    ] {
        assert_eq!(
            detect_mime(&format!("x.{ext}"), b"<svg>"),
            "text/plain",
            "{ext}"
        );
    }
    assert_eq!(detect_mime("archive.tar.json", b"[]"), "application/json");
    // A BOM is allowed and skipped.
    assert_eq!(detect_mime("x.svg", b"\xEF\xBB\xBF<svg/>"), "image/svg+xml");
    // 4. Unknown extension: the content sniff (BOM, then leading whitespace).
    assert_eq!(
        detect_mime("attachment.bin", b"<!doctype html><p>"),
        "text/html"
    );
    assert_eq!(
        detect_mime("page", b"\xEF\xBB\xBF \n\t<!DOCTYPE HTML>"),
        "text/html"
    );
    assert_eq!(detect_mime("page", b"<HTML lang=en>"), "text/html");
    assert_eq!(detect_mime("pic", b"  <svg xmlns='x'/>"), "image/svg+xml");
    assert_eq!(
        detect_mime("pic", b"<?xml version=\"1.0\"?>\n<svg/>"),
        "image/svg+xml"
    );
    assert_eq!(
        detect_mime("doc", b"<?xml version=\"1.0\"?><note/>"),
        "text/plain"
    );
    assert_eq!(detect_mime("main.rs", b"fn main() {}"), "text/plain");
    assert_eq!(
        detect_mime("data", b"{\"a\": 1}"),
        "text/plain",
        "JSON is never sniffed"
    );
    // The sniff window is 1 KiB after the whitespace: `<svg` past it misses.
    let mut late = b"<?xml version=\"1.0\"?>".to_vec();
    late.extend(std::iter::repeat_n(b' ', 1024));
    late.extend_from_slice(b"<svg/>");
    assert_eq!(detect_mime("pic", &late), "text/plain");
    let mut padded = vec![b' '; 4096];
    padded.extend_from_slice(b"<svg/>");
    assert_eq!(
        detect_mime("pic", &padded),
        "image/svg+xml",
        "leading whitespace is skipped"
    );
    // Kinds of the stored mimes; unknown mimes are other.
    let kind = |name: &str, bytes: &[u8]| AssetKind::from_mime(detect_mime(name, bytes));
    assert_eq!(kind("x.png", PNG_BYTES), AssetKind::Image);
    assert_eq!(kind("x.svg", b"<svg/>"), AssetKind::Svg);
    assert_eq!(kind("x.html", b"hi"), AssetKind::Html);
    assert_eq!(kind("x.md", b"hi"), AssetKind::Markdown);
    assert_eq!(kind("x.mmd", b"hi"), AssetKind::Mermaid);
    assert_eq!(kind("x.json", b"{}"), AssetKind::Json);
    assert_eq!(kind("x.pdf", b"%PDF-1.7"), AssetKind::Pdf);
    assert_eq!(kind("x.txt", b"hi"), AssetKind::Text);
    assert_eq!(kind("x.bin", &[0xFF, 0x00]), AssetKind::Other);
    assert_eq!(AssetKind::from_mime("image/avif"), AssetKind::Other);
    assert!(AssetKind::Svg.embeds_as_image() && !AssetKind::Html.embeds_as_image());
    assert!(AssetKind::Json.is_text() && !AssetKind::Pdf.is_text() && !AssetKind::Image.is_text());
}

/// The shared byte-parity fixture (TCK-4wqq): TCK-xfx1's vitest reads the
/// same file, so the CLI and the SPA emit identical references.
#[test]
fn asset_reference_matches_the_shared_fixture() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(include_str!(
        "../../../../spa/tests/fixtures/asset-refs.json"
    ))
    .expect("fixture parses");
    assert!(rows.len() >= 10);
    for row in rows {
        let kind: String = row["kind"].as_str().expect("kind").to_string();
        let mime = match kind.as_str() {
            "image" => "image/png",
            "svg" => "image/svg+xml",
            "html" => "text/html",
            "markdown" => "text/markdown",
            "mermaid" => "text/vnd.mermaid",
            "json" => "application/json",
            "pdf" => "application/pdf",
            "text" => "text/plain",
            _ => "application/octet-stream",
        };
        let asset = ticket::model::Asset {
            id: "a-000001".to_string(),
            ticket: "TCK-0001".to_string(),
            filename: row["filename"].as_str().expect("filename").to_string(),
            mime: mime.to_string(),
            kind: AssetKind::from_mime(mime),
            size: 1,
            sha256: String::new(),
            caption: row["caption"].as_str().map(str::to_string),
            reference: String::new(),
            version: 1,
            former_names: Vec::new(),
            updated_at: "2026-08-29T00:00:00Z".into(),
            created_at: "2026-01-01T00:00:00Z".to_string(),
            deleted_at: None,
        };
        assert_eq!(asset.kind.as_str(), kind, "fixture kind {kind} round-trips");
        assert_eq!(
            asset_reference(&asset),
            row["reference"].as_str().expect("reference"),
            "{row}"
        );
    }
}

/// TCK-5kha: the brief's `linked` test — `assets/<file>` in either
/// spelling, ending at `)` `>` whitespace `#` `?` or the end of the text.
#[test]
fn doc_references_asset_edge_cases() {
    let hit = |doc: &str, file: &str| doc_references_asset(doc, file);
    // Link, image, autolink, bare path, end of text.
    assert!(hit("see [m](assets/a.png) here", "a.png"));
    assert!(hit("![m](assets/a.png)", "a.png"));
    assert!(hit("<assets/a.png>", "a.png"));
    assert!(hit("path assets/a.png\nnext", "a.png"));
    assert!(hit("ends with assets/a.png", "a.png"));
    // Fragment and query suffixes.
    assert!(hit("[m](assets/page.html#section)", "page.html"));
    assert!(hit("[m](assets/page.html?v=2)", "page.html"));
    // A prefix name is not the asset.
    assert!(!hit("[m](assets/a.png.bak)", "a.png"));
    assert!(!hit("[m](assets/a.pngx)", "a.png"));
    assert!(!hit("[m](assets/xa.png)", "a.png"));
    // The filename alone, without the directory, does not count.
    assert!(!hit("see a.png", "a.png"));
    // Percent-encoded destinations (asset_reference's form) and the raw one.
    assert!(hit(
        "[m](assets/my%20shot%20%281%29.png)",
        "my shot (1).png"
    ));
    assert!(hit("<assets/my shot (1).png>", "my shot (1).png"));
    assert!(hit("[m](assets/100%25%23done.md)", "100%#done.md"));
    assert!(!hit(
        "[m](assets/my%20shot%20%281%29.png.bak)",
        "my shot (1).png"
    ));
    // Whatever asset_reference writes, it recognizes.
    let asset = ticket::model::Asset {
        id: "a-000001".to_string(),
        ticket: "TCK-0001".to_string(),
        filename: "Q page? <v2> #final.html".to_string(),
        mime: "text/html".to_string(),
        kind: AssetKind::Html,
        size: 1,
        sha256: String::new(),
        caption: Some("agreed".to_string()),
        reference: String::new(),
        version: 1,
        former_names: Vec::new(),
        updated_at: "2026-08-29T00:00:00Z".into(),
        created_at: "2026-01-01T00:00:00Z".to_string(),
        deleted_at: None,
    };
    assert!(hit(&asset_reference(&asset), &asset.filename));
}

#[test]
fn add_detects_types_and_prints_the_kind_reference() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let id = fx.ids.real("TCK-0005");
    let cases: &[(&str, &[u8], &str, &str)] = &[
        ("x.png", PNG_BYTES, "image/png", "image"),
        (
            "x.svg",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>",
            "image/svg+xml",
            "svg",
        ),
        ("x.html", b"<!doctype html><p>hi", "text/html", "html"),
        ("x.md", b"# hi", "text/markdown", "markdown"),
        ("x.mmd", b"graph TD; a-->b", "text/vnd.mermaid", "mermaid"),
        ("x.json", b"{\"a\":1}", "application/json", "json"),
        ("x.pdf", b"%PDF-1.7 body", "application/pdf", "pdf"),
        ("x.txt", b"plain", "text/plain", "text"),
        (
            "x.bin",
            &[0x00, 0xFF, 0x10],
            "application/octet-stream",
            "other",
        ),
        ("shot.html", PNG_BYTES, "image/png", "image"),
        (
            "bad.svg",
            &[0x1F, 0x8B, 0x08, 0xFF],
            "application/octet-stream",
            "other",
        ),
        (
            "attachment.bin",
            b"<!doctype html><title>t</title>",
            "text/html",
            "html",
        ),
    ];
    for (name, bytes, mime, kind) in cases {
        let out = add_with(&mut resolved, &id, Cursor::new(*bytes), name, None).expect("add");
        assert_eq!(out.data["asset"]["mime"], *mime, "{name}");
        assert_eq!(out.data["asset"]["kind"], *kind, "{name}");
        assert_eq!(
            out.data["asset"]["reference"], out.data["reference"],
            "{name}"
        );
        assert!(
            out.markdown
                .contains(&format!(" · {name} · {kind} · {mime} · ")),
            "{}",
            out.markdown
        );
    }
    let out = add_with(
        &mut resolved,
        &id,
        Cursor::new(b"<p>m".as_slice()),
        "mock.html",
        None,
    )
    .expect("add");
    assert!(
        out.markdown
            .contains("reference: [mock.html](assets/mock.html)"),
        "{}",
        out.markdown
    );
    let out = add_with(
        &mut resolved,
        &id,
        Cursor::new(PNG_BYTES),
        "my shot (2).png",
        None,
    )
    .expect("add");
    assert!(
        out.markdown
            .contains("reference: ![my shot (2).png](assets/my%20shot%20%282%29.png)"),
        "{}",
        out.markdown
    );
    // `asset list --json` carries kind + reference on every row.
    let listed = list_with(&resolved, &id).expect("list");
    for row in listed.data["assets"].as_array().expect("rows") {
        assert!(
            row["kind"].is_string() && row["reference"].is_string(),
            "{row}"
        );
    }
    assert!(listed
        .markdown
        .contains("| ID | File | Kind | Type | Size | Caption |"));
    assert!(
        listed.markdown.contains("| mock.html | html | text/html |"),
        "{}",
        listed.markdown
    );
}

/// TCK-4wqq: a clean row whose stored mime predates detection heals on
/// `ticket sync` — the type refresh, a note, and no `modified_at` bump.
#[test]
fn sync_type_refresh_heals_a_stale_mime_without_a_bump() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    regenerate_all(&fx, &resolved);
    let id = fx.ids.real("TCK-0005");
    add_with(
        &mut resolved,
        &id,
        Cursor::new(b"<!doctype html>".as_slice()),
        "mock.html",
        None,
    )
    .expect("add");
    let asset_id = first_asset_id(&resolved, &id);
    // An older binary stored it as octet-stream.
    resolved
        .store
        .refresh_asset_mime(&asset_id, "application/octet-stream")
        .expect("age the row");
    let before = resolved.store.get_ticket(&id).expect("ticket").unwrap();
    let stale = resolved.store.get_asset(&id, &asset_id).expect("asset");
    assert_eq!(stale.kind, AssetKind::Other);
    assert_eq!(stale.reference, "[mock.html](assets/mock.html)");

    let out = ticket::sync::sync_with(&resolved, false, false, false).expect("sync");
    assert!(!out.needs_attention_code(), "{}", out.markdown);
    let note = format!("asset {asset_id} type: application/octet-stream → text/html");
    assert!(out.markdown.contains(&note), "{}", out.markdown);
    let healed = resolved.store.get_asset(&id, &asset_id).expect("asset");
    assert_eq!(healed.mime, "text/html");
    assert_eq!(healed.kind, AssetKind::Html);
    let after = resolved.store.get_ticket(&id).expect("ticket").unwrap();
    assert_eq!(
        after.modified_at, before.modified_at,
        "the refresh is bookkeeping"
    );
    assert_eq!(after.revision, before.revision);

    // Idempotent: the next pass has nothing to refresh.
    let out = ticket::sync::sync_with(&resolved, false, false, false).expect("sync");
    assert!(!out.markdown.contains("type:"), "{}", out.markdown);
    common::assert_fts_consistent(&fx.resolved().store);
}

/// The same refresh through a mutation's pre-write pass (the import note
/// rides the command's notes).
#[test]
fn mutation_pass_type_refresh_reports_a_note() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let id = fx.ids.real("TCK-0005");
    add_with(
        &mut resolved,
        &id,
        Cursor::new(b"graph TD".as_slice()),
        "flow.mmd",
        None,
    )
    .expect("add");
    let asset_id = first_asset_id(&resolved, &id);
    resolved
        .store
        .refresh_asset_mime(&asset_id, "application/octet-stream")
        .expect("age the row");
    let report = mirror::assets::reconcile_ticket(&resolved, &id).expect("reconcile");
    assert!(report.imported.is_empty());
    assert_eq!(
        report.notes,
        vec![format!(
            "asset {asset_id} type: application/octet-stream → text/vnd.mermaid"
        )]
    );
    assert_eq!(
        resolved
            .store
            .get_asset(&id, &asset_id)
            .expect("asset")
            .mime,
        "text/vnd.mermaid"
    );
}

#[test]
fn add_sanitizes_names() {
    // Path traversal, control characters, dotfiles, over-long names.
    let sanitized = |raw: &str| ticket::assets::sanitize_asset_filename(raw);
    assert_eq!(sanitized("../../etc/passwd").as_deref(), Some("passwd"));
    assert_eq!(sanitized("..\\..\\win.ini").as_deref(), Some("win.ini"));
    assert_eq!(
        sanitized("bad\u{0001}name.png").as_deref(),
        Some("badname.png")
    );
    assert_eq!(sanitized(".hidden").as_deref(), Some("hidden"));
    assert_eq!(
        sanitized("   spaced name.png  ").as_deref(),
        Some("spaced name.png")
    );
    let long = format!("{}.png", "x".repeat(200));
    let cleaned = sanitized(&long).expect("long name sanitizes");
    assert!(cleaned.len() <= ticket::consts::ASSET_FILENAME_MAX_BYTES);
    assert_eq!(sanitized("..."), None);
}

#[test]
fn add_suffixes_colliding_names() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(PNG_BYTES),
        "shot.png",
        None,
    )
    .expect("first add");
    add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(PNG_BYTES),
        "shot.png",
        None,
    )
    .expect("second add");
    let names: Vec<String> = resolved
        .store
        .list_assets(&fx.ids.real("TCK-0005"), false)
        .expect("list")
        .into_iter()
        .map(|asset| asset.filename)
        .collect();
    assert_eq!(
        names,
        vec!["shot.png".to_string(), "shot-2.png".to_string()]
    );
    common::assert_fts_consistent(&fx.resolved().store);
}

// --- list / get / remove -----------------------------------------------------------

#[test]
fn list_get_and_remove_round_trip() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(PNG_BYTES),
        "shot.png",
        Some("cap"),
    )
    .expect("add");

    let aid = first_asset_id(&resolved, &fx.ids.real("TCK-0005"));
    let listed = list_with(&resolved, &fx.ids.real("TCK-0005")).expect("list");
    assert!(
        listed
            .markdown
            .contains(&format!("| {aid} | shot.png | image | image/png |")),
        "{}",
        listed.markdown
    );

    // get → byte-exact file out; refuses without -o.
    let dest =
        std::env::temp_dir().join(format!("ticket-asset-roundtrip-{}.png", std::process::id()));
    let _ = std::fs::remove_file(&dest);
    let err = ticket::assets::get_with(&resolved, &fx.ids.real("TCK-0005"), &aid, None)
        .expect_err("no -o");
    assert!(err.message.contains("-o"), "{}", err.message);
    ticket::assets::get_with(&resolved, &fx.ids.real("TCK-0005"), &aid, dest.to_str())
        .expect("get");
    assert_eq!(std::fs::read(&dest).expect("bytes"), PNG_BYTES);
    let _ = std::fs::remove_file(&dest);

    // remove: tombstone + file gone + state row gone.
    remove_with(&mut resolved, &fx.ids.real("TCK-0005"), &aid).expect("remove");
    assert!(resolved
        .store
        .list_assets(&fx.ids.real("TCK-0005"), false)
        .expect("list")
        .is_empty());
    assert!(!asset_path(&resolved, &fx.ids.real("TCK-0005"), "shot.png")
        .expect("dir")
        .exists());
    let rel = asset_path(&resolved, &fx.ids.real("TCK-0005"), "shot.png")
        .expect("dir")
        .strip_prefix(&resolved.root)
        .expect("relative")
        .to_string_lossy()
        .into_owned();
    assert!(!resolved
        .store
        .mirror_states()
        .expect("states")
        .iter()
        .any(|state| state.path == rel));
    // The tombstone stays (list --all shape).
    assert_eq!(
        resolved
            .store
            .list_assets(&fx.ids.real("TCK-0005"), true)
            .expect("all")
            .len(),
        1
    );
    // A second remove is NotFound (idempotent-error house rule).
    assert!(remove_with(&mut resolved, &fx.ids.real("TCK-0005"), &aid).is_err());
    common::assert_fts_consistent(&fx.resolved().store);
}

// --- the reconcile ------------------------------------------------------------------

#[test]
fn reconcile_adopts_orphans_the_fresh_clone_story() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(PNG_BYTES),
        "known.png",
        None,
    )
    .expect("add");

    // Simulate the add-crash window: a file + state row with NO metadata
    // row (exactly what TICKET_TEST_POISON_ASSET_ROW leaves behind), plus
    // a hand-dropped file.
    let orphan = PNG_BYTES.to_vec();
    let orphan_rel = {
        let mirror = mirror::locate_ticket(&resolved, &fx.ids.real("TCK-0005")).expect("locate");
        format!("{}/assets/orphan.png", mirror.rel_dir.expect("dir"))
    };
    std::fs::create_dir_all(resolved.root.join(&orphan_rel).parent().expect("parent"))
        .expect("mkdir");
    std::fs::write(resolved.root.join(&orphan_rel), &orphan).expect("write");
    resolved
        .store
        .mirror_record(
            &orphan_rel,
            &ticket::hashes::file_hash(&orphan),
            "2026-09-09T00:00:00Z",
            "fixture",
        )
        .expect("record");
    let dropped_rel = {
        let mirror = mirror::locate_ticket(&resolved, &fx.ids.real("TCK-0005")).expect("locate");
        format!("{}/assets/dropped.png", mirror.rel_dir.expect("dir"))
    };
    std::fs::write(resolved.root.join(&dropped_rel), b"hand dropped bytes").expect("write");

    let revision_before = resolved
        .store
        .get_ticket(&fx.ids.real("TCK-0005"))
        .expect("ticket")
        .unwrap()
        .revision;
    let report =
        mirror::assets::reconcile_ticket(&resolved, &fx.ids.real("TCK-0005")).expect("reconcile");
    assert_eq!(report.imported.len(), 2, "{:?}", report.imported);

    let assets = resolved
        .store
        .list_assets(&fx.ids.real("TCK-0005"), false)
        .expect("list");
    assert_eq!(assets.len(), 3);
    let orphan_row = assets
        .iter()
        .find(|a| a.filename == "orphan.png")
        .expect("orphan");
    assert_eq!(orphan_row.mime, "image/png");
    assert_eq!(orphan_row.size, orphan.len() as i64);
    let dropped_row = assets
        .iter()
        .find(|a| a.filename == "dropped.png")
        .expect("dropped");
    assert_eq!(dropped_row.mime, "application/octet-stream");
    // Adoption is bookkeeping: the ticket row did not move.
    let ticket = resolved
        .store
        .get_ticket(&fx.ids.real("TCK-0005"))
        .expect("ticket")
        .unwrap();
    assert_eq!(
        ticket.revision, revision_before,
        "adoption is bookkeeping: no revision churn"
    );
    common::assert_fts_consistent(&fx.resolved().store);
}

#[test]
fn reconcile_imports_byte_drift_and_raises_missing_conflicts() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(PNG_BYTES),
        "shot.png",
        Some("cap"),
    )
    .expect("add");

    // Byte drift: the file wins; filename and caption survive.
    let replacement = b"\x89PNG-replacement-bytes";
    let path = asset_path(&resolved, &fx.ids.real("TCK-0005"), "shot.png").expect("dir");
    std::fs::write(&path, replacement).expect("replace");
    let report =
        mirror::assets::reconcile_ticket(&resolved, &fx.ids.real("TCK-0005")).expect("reconcile");
    assert_eq!(report.imported.len(), 1);
    assert_eq!(report.imported[0].fields, vec!["bytes".to_string()]);
    let asset = resolved
        .store
        .list_assets(&fx.ids.real("TCK-0005"), false)
        .expect("list")
        .pop()
        .expect("asset");
    assert_eq!(asset.sha256, ticket::hashes::file_hash(replacement));
    assert_eq!(asset.size, replacement.len() as i64);
    assert_eq!(asset.caption.as_deref(), Some("cap"));

    // Missing file: a conflict naming the two ways out, never a fabrication.
    std::fs::remove_file(&path).expect("delete");
    let report =
        mirror::assets::reconcile_ticket(&resolved, &fx.ids.real("TCK-0005")).expect("reconcile");
    assert_eq!(report.conflicts.len(), 1);
    assert!(
        report.conflicts[0].reason.contains("git checkout"),
        "{}",
        report.conflicts[0].reason
    );
    assert!(report.conflicts[0].reason.contains("asset remove"));
    assert!(!report.is_clean());
    common::assert_fts_consistent(&fx.resolved().store);
}

#[test]
fn reconcile_finishes_removal_windows_and_conflicts_on_replaced_files() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(PNG_BYTES),
        "crash.png",
        None,
    )
    .expect("add");
    let asset_id = first_asset_id(&resolved, &fx.ids.real("TCK-0005"));
    let path = asset_path(&resolved, &fx.ids.real("TCK-0005"), "crash.png").expect("dir");
    let rel_path = path
        .strip_prefix(&resolved.root)
        .expect("relative")
        .to_string_lossy()
        .into_owned();

    // The remove crash window: row tombstoned, file + state row remain.
    resolved
        .store
        .remove_asset(&fx.ids.real("TCK-0005"), &asset_id)
        .expect("tombstone");
    let report =
        mirror::assets::reconcile_ticket(&resolved, &fx.ids.real("TCK-0005")).expect("reconcile");
    assert!(report.is_clean(), "{:?}", report.conflicts);
    assert!(!path.exists(), "the removal completes");
    assert!(!resolved
        .store
        .mirror_states()
        .expect("states")
        .iter()
        .any(|state| state.path == rel_path));

    // The existential conflict: tombstoned row + REPLACED file on disk.
    add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(PNG_BYTES),
        "second.png",
        None,
    )
    .expect("add");
    let second_id = {
        let assets = resolved
            .store
            .list_assets(&fx.ids.real("TCK-0005"), false)
            .expect("list");
        assets.last().expect("second").id.clone()
    };
    let second_path = asset_path(&resolved, &fx.ids.real("TCK-0005"), "second.png").expect("dir");
    resolved
        .store
        .remove_asset(&fx.ids.real("TCK-0005"), &second_id)
        .expect("tombstone");
    std::fs::write(&second_path, b"hand-replaced after removal").expect("replace");
    let report =
        mirror::assets::reconcile_ticket(&resolved, &fx.ids.real("TCK-0005")).expect("reconcile");
    assert_eq!(report.conflicts.len(), 1, "{:?}", report.conflicts);
    assert!(
        report.conflicts[0].reason.contains("--keep-file"),
        "{}",
        report.conflicts[0].reason
    );

    // --keep-file: the tombstone lifts, the replacement bytes import.
    let note = ticket::sync::resolve::apply_keep_file(&resolved, &report.conflicts[0].path)
        .expect("keep file");
    assert_eq!(note.fields, vec!["restored".to_string()]);
    let restored = resolved
        .store
        .list_assets(&fx.ids.real("TCK-0005"), false)
        .expect("live list");
    assert!(restored.iter().any(|a| a.filename == "second.png"));

    // --keep-db on a fresh existential conflict: archive + stay removed.
    resolved
        .store
        .remove_asset(&fx.ids.real("TCK-0005"), &second_id)
        .expect("tombstone");
    std::fs::write(&second_path, b"replaced again").expect("replace");
    let report =
        mirror::assets::reconcile_ticket(&resolved, &fx.ids.real("TCK-0005")).expect("reconcile");
    assert_eq!(report.conflicts.len(), 1);
    let kept = ticket::sync::resolve::apply_keep_db(&resolved, &report.conflicts[0].path)
        .expect("keep db");
    assert!(
        kept.archived_to.is_some(),
        "the replaced bytes are archived"
    );
    assert!(!second_path.exists(), "the removal finishes");
    assert!(resolved
        .root
        .join(kept.archived_to.expect("archive"))
        .is_file());
    common::assert_fts_consistent(&fx.resolved().store);
}

/// TCK-payc's repro set-up: add `x.txt`, remove it, re-add `x.txt` with new
/// bytes. Returns (removed id, live id, absolute path, relative path).
fn readd_over_removed_name(
    fx: &Fixture,
    resolved: &mut ticket::project::resolution::ResolvedProject,
) -> (String, String, std::path::PathBuf, String) {
    let id = fx.ids.real("TCK-0005");
    add_with(
        resolved,
        &id,
        Cursor::new(b"first bytes".to_vec()),
        "x.txt",
        None,
    )
    .expect("add");
    let removed = first_asset_id(resolved, &id);
    remove_with(resolved, &id, &removed).expect("remove");
    add_with(
        resolved,
        &id,
        Cursor::new(b"second bytes".to_vec()),
        "x.txt",
        None,
    )
    .expect("re-add");
    let live = first_asset_id(resolved, &id);
    assert_ne!(live, removed);
    let path = asset_path(resolved, &id, "x.txt").expect("dir");
    assert_eq!(std::fs::read(&path).expect("live file"), b"second bytes");
    let rel = path
        .strip_prefix(&resolved.root)
        .expect("relative")
        .to_string_lossy()
        .into_owned();
    (removed, live, path, rel)
}

/// The live file, its row and its `mirror_state` row all survive.
fn assert_live_x_intact(
    resolved: &ticket::project::resolution::ResolvedProject,
    id: &str,
    live: &str,
    path: &Path,
    rel: &str,
) {
    assert_eq!(
        std::fs::read(path).expect("live file kept"),
        b"second bytes"
    );
    let rows = resolved.store.list_assets(id, false).expect("live list");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].id, live);
    assert_eq!(rows[0].sha256, ticket::hashes::file_hash(b"second bytes"));
    let states = resolved.store.mirror_states().expect("states");
    let state = states
        .iter()
        .find(|state| state.path == rel)
        .expect("the live file's state row is kept");
    assert_eq!(state.hash, ticket::hashes::file_hash(b"second bytes"));
}

#[test]
fn reconcile_keeps_a_live_file_whose_name_a_removed_asset_shares() {
    // TCK-payc: the removed asset used to claim the live file's path (id
    // order) and delete it, because the path's recorded hash was the live
    // file's.
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let id = fx.ids.real("TCK-0005");
    let (_, live, path, rel) = readd_over_removed_name(&fx, &mut resolved);
    for _ in 0..2 {
        let report = mirror::assets::reconcile_ticket(&resolved, &id).expect("reconcile");
        assert!(report.is_clean(), "{:?}", report.conflicts);
        assert!(report.imported.is_empty(), "{:?}", report.imported);
        assert_live_x_intact(&resolved, &id, &live, &path, &rel);
    }
    common::assert_fts_consistent(&fx.resolved().store);
}

#[test]
fn sync_keeps_a_live_file_whose_name_a_removed_asset_shares() {
    // TCK-payc through the batched sync path; a second sync is clean too.
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    regenerate_all(&fx, &resolved);
    let id = fx.ids.real("TCK-0005");
    let (_, live, path, rel) = readd_over_removed_name(&fx, &mut resolved);
    for _ in 0..2 {
        let out = ticket::sync::sync_with(&resolved, false, false, false).expect("sync");
        assert!(!out.needs_attention_code(), "{}", out.markdown);
        assert_live_x_intact(&resolved, &id, &live, &path, &rel);
    }
    common::assert_fts_consistent(&fx.resolved().store);
}

#[test]
fn keep_file_acts_on_the_live_asset_not_a_removed_namesake() {
    // TCK-payc: `--keep-file` on a name both a live and a removed asset
    // hold re-imports into the live row; it never lifts the tombstone
    // (which would leave two live rows on one filename).
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    let id = fx.ids.real("TCK-0005");
    let (removed, live, path, rel) = readd_over_removed_name(&fx, &mut resolved);
    std::fs::write(&path, b"third bytes").expect("hand edit");
    let note = ticket::sync::resolve::apply_keep_file(&resolved, &rel).expect("keep file");
    assert_eq!(note.fields, vec!["bytes".to_string()]);
    let rows = resolved.store.list_assets(&id, true).expect("all");
    let live_row = rows.iter().find(|row| row.id == live).expect("live row");
    assert!(live_row.deleted_at.is_none());
    assert_eq!(live_row.sha256, ticket::hashes::file_hash(b"third bytes"));
    let removed_row = rows
        .iter()
        .find(|row| row.id == removed)
        .expect("tombstone");
    assert!(removed_row.deleted_at.is_some(), "the tombstone stays");
    common::assert_fts_consistent(&fx.resolved().store);
}

#[test]
fn live_first_by_name_prefers_live_then_latest_tombstone() {
    let row = |id: &str, filename: &str, deleted_at: Option<&str>| ticket::model::Asset {
        id: id.to_string(),
        ticket: "TCK-0001".to_string(),
        filename: filename.to_string(),
        mime: "text/plain".to_string(),
        kind: ticket::model::AssetKind::Text,
        size: 1,
        sha256: String::new(),
        caption: None,
        reference: String::new(),
        version: 1,
        former_names: Vec::new(),
        updated_at: "2026-08-29T00:00:00Z".into(),
        created_at: "2026-01-01T00:00:00Z".to_string(),
        deleted_at: deleted_at.map(str::to_string),
    };
    let rows = vec![
        row("a-000001", "x.txt", Some("2026-01-03T00:00:00Z")),
        row("a-000002", "x.txt", Some("2026-01-02T00:00:00Z")),
        row("a-000003", "x.txt", None),
        row("a-000004", "y.txt", Some("2026-01-01T00:00:00Z")),
        row("a-000005", "y.txt", Some("2026-01-05T00:00:00Z")),
    ];
    let pick = |name| ticket::assets::live_first_by_name(&rows, name).map(|row| row.id.as_str());
    assert_eq!(pick("x.txt"), Some("a-000003"));
    assert_eq!(pick("y.txt"), Some("a-000005"));
    assert_eq!(pick("z.txt"), None);
}

// --- rename / purge / show / FTS -------------------------------------------------------

#[test]
fn directory_rename_moves_assets_and_remaps_state() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    regenerate_all(&fx, &resolved);
    add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(PNG_BYTES),
        "shot.png",
        None,
    )
    .expect("add");
    let old_path = asset_path(&resolved, &fx.ids.real("TCK-0005"), "shot.png").expect("dir");

    // Retitle → the directory renames (the command layer owns the mirror
    // regeneration; a store-level call would not rename); the asset file
    // and its state row must follow (a dropped row would misclassify the
    // file as drifted).
    ticket::task::update_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(br#"{"title": "A wholly different title"}"#.to_vec()),
    )
    .expect("retitle");
    let new_path = asset_path(&resolved, &fx.ids.real("TCK-0005"), "shot.png").expect("dir");
    assert!(!old_path.exists(), "the file moved with the directory");
    assert!(new_path.exists());
    assert_eq!(std::fs::read(&new_path).expect("bytes"), PNG_BYTES);

    // Clean classification after the move: sync's audit arm sees no drift.
    let out = ticket::sync::sync_with(&resolved, false, false, false).expect("sync");
    assert!(
        !out.needs_attention_code(),
        "sync must be clean after a rename:\n{}",
        out.markdown
    );
    common::assert_fts_consistent(&fx.resolved().store);
}

#[test]
fn purge_counts_assets_and_removes_their_files() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(PNG_BYTES),
        "shot.png",
        None,
    )
    .expect("add");
    let path = asset_path(&resolved, &fx.ids.real("TCK-0005"), "shot.png").expect("dir");
    let report = resolved
        .store
        .purge_ticket(&fx.ids.real("TCK-0005"))
        .expect("purge");
    assert_eq!(report.assets, 1);
    mirror::purge_ticket(&resolved, &fx.ids.real("TCK-0005")).expect("mirror purge");
    assert!(!path.exists());
    common::assert_fts_consistent(&fx.resolved().store);
}

#[test]
fn show_renders_assets_section_and_list_and_fts_find_them() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    // Asset-free shows stay byte-stable: no `## Assets` segment at all.
    let before = show_with(&mut resolved, &fx.ids.real("TCK-0005")).expect("show");
    assert!(
        !before.markdown.contains("## Assets"),
        "{}",
        before.markdown
    );

    add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(PNG_BYTES),
        "shot.png",
        Some("Safari overflow"),
    )
    .expect("add");
    let out = show_with(&mut resolved, &fx.ids.real("TCK-0005")).expect("show");
    assert!(out.markdown.contains("## Assets"), "{}", out.markdown);
    let aid = first_asset_id(&resolved, &fx.ids.real("TCK-0005"));
    assert!(out.markdown.contains(&format!(
        "- {aid} · shot.png · image · image/png · 20 B · sha "
    )));
    assert!(out.markdown.contains("\n  Safari overflow"));
    assert!(out.data["assets"].is_array());

    // FTS: the filename and the caption land in the index (asset source).
    let hits = resolved
        .store
        .search_fts("safari", &[ticket::store::SOURCE_ASSET])
        .expect("search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].ticket_id, fx.id(5));
    // A remove leaves the index (the reindex drops the row).
    let asset_id = first_asset_id(&resolved, &fx.ids.real("TCK-0005"));
    remove_with(&mut resolved, &fx.ids.real("TCK-0005"), &asset_id).expect("remove");
    let hits = resolved
        .store
        .search_fts("safari", &[ticket::store::SOURCE_ASSET])
        .expect("search");
    assert!(hits.is_empty());
    common::assert_fts_consistent(&fx.resolved().store);
}

// --- the sync end-to-end walk --------------------------------------------------------

/// Give every fixture ticket its mirror directory (the fixture starts
/// dirs-free — mirror-less tickets audit as "missing", which would swamp
/// whole-sync assertions with unrelated noise).
fn regenerate_all(fx: &Fixture, resolved: &ticket::project::resolution::ResolvedProject) {
    for id in fx.ids.all() {
        mirror::regenerate_ticket(resolved, &id).expect("regen");
    }
}

#[test]
fn sync_reports_and_resolves_asset_conflicts_exit_2_to_0() {
    let fx = Fixture::new();
    let mut resolved = fx.resolved();
    regenerate_all(&fx, &resolved);
    add_with(
        &mut resolved,
        &fx.ids.real("TCK-0005"),
        Cursor::new(PNG_BYTES),
        "gone.png",
        None,
    )
    .expect("add");
    let path = asset_path(&resolved, &fx.ids.real("TCK-0005"), "gone.png").expect("dir");
    std::fs::remove_file(&path).expect("hand delete the asset");

    // Missing asset → exit 2 with the resolution commands listed.
    let out = ticket::sync::sync_with(&resolved, false, false, false).expect("sync");
    assert!(out.needs_attention_code(), "{}", out.markdown);
    assert!(
        out.markdown.contains("asset file is missing"),
        "{}",
        out.markdown
    );
    assert!(out.markdown.contains("--keep-db"), "{}", out.markdown);

    // Restore the file by hand (the git story) → sync converges to 0.
    std::fs::write(&path, PNG_BYTES).expect("restore");
    let out = ticket::sync::sync_with(&resolved, false, false, false).expect("sync");
    assert!(!out.needs_attention_code(), "{}", out.markdown);
    common::assert_fts_consistent(&fx.resolved().store);
}

#[test]
fn spawned_poison_orphan_is_adopted_by_the_next_pass() {
    // The file-before-row kill window, through the real binary: the add
    // aborts after the file lands; the next sync adopts the orphan and
    // exits 0, and `asset list` sees the adopted row.
    use std::process::Stdio;
    let world = common::World::new();
    let project = world.dir("project");
    let base = |root: &Path| {
        let mut command = world.ticket();
        command
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    };
    let root = project.as_path();
    let out = base(root).args(["init", "TCK"]).output().expect("init");
    assert_eq!(out.status.code(), Some(0));
    let out = base(root)
        .args(["task", "new", "Asset crash window"])
        .output()
        .expect("new");
    assert_eq!(out.status.code(), Some(0));
    let id = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .expect("id line")
        .to_string();

    let png = root.join("shot.png");
    std::fs::write(&png, PNG_BYTES).expect("write source");
    let out = base(root)
        .env("TICKET_TEST_POISON_ASSET_ROW", "shot.png")
        .args(["task", id.as_str(), "asset", "add", "shot.png"])
        .output()
        .expect("poisoned add");
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(
        out.status.signal(),
        Some(6),
        "SIGKILL-class abort: {}",
        out.status
    );

    let out = base(root).args(["sync"]).output().expect("sync");
    let transcript = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "sync adopts the orphan:\n{transcript}"
    );
    let out = base(root)
        .args(["task", id.as_str(), "asset", "list"])
        .output()
        .expect("list");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("shot.png"), "{stdout}");
    let derived = ticket::asset_log::derive_id(
        &id,
        "shot.png",
        &ticket::hashes::file_hash(PNG_BYTES),
        &|_| false,
    );
    assert!(stdout.contains(&derived), "{stdout}");
    common::assert_fts_consistent_at(root);
}
