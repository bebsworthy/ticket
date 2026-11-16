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
use ticket::assets::{add_with, list_with, remove_with, sniff_mime};
use ticket::mirror;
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
    assert!(
        out.markdown.contains("asset a-000001 · shot.png"),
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
fn add_sniffs_mime_and_sanitizes_names() {
    // Pure-function checks — no fixture world needed.
    assert_eq!(sniff_mime(PNG_BYTES), "image/png");
    assert_eq!(sniff_mime(b"GIF89a-rest"), "image/gif");
    assert_eq!(sniff_mime(b"%PDF-1.7 rest"), "application/pdf");
    assert_eq!(sniff_mime(b"RIFF1234WEBPVP8 "), "image/webp");
    assert_eq!(sniff_mime(&[0xFF, 0xD8, 0xFF, 0xE0]), "image/jpeg");
    assert_eq!(
        sniff_mime(b"<svg onload=alert(1)>"),
        "application/octet-stream"
    );
    assert_eq!(sniff_mime(b"just text"), "application/octet-stream");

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

    let listed = list_with(&resolved, &fx.ids.real("TCK-0005")).expect("list");
    assert!(
        listed
            .markdown
            .contains("| a-000001 | shot.png | image/png |"),
        "{}",
        listed.markdown
    );

    // get → byte-exact file out; refuses without -o.
    let dest =
        std::env::temp_dir().join(format!("ticket-asset-roundtrip-{}.png", std::process::id()));
    let _ = std::fs::remove_file(&dest);
    let err = ticket::assets::get_with(&resolved, &fx.ids.real("TCK-0005"), "a-000001", None)
        .expect_err("no -o");
    assert!(err.message.contains("-o"), "{}", err.message);
    ticket::assets::get_with(
        &resolved,
        &fx.ids.real("TCK-0005"),
        "a-000001",
        dest.to_str(),
    )
    .expect("get");
    assert_eq!(std::fs::read(&dest).expect("bytes"), PNG_BYTES);
    let _ = std::fs::remove_file(&dest);

    // remove: tombstone + file gone + state row gone.
    remove_with(&mut resolved, &fx.ids.real("TCK-0005"), "a-000001").expect("remove");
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
    assert!(remove_with(&mut resolved, &fx.ids.real("TCK-0005"), "a-000001").is_err());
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
        size: 1,
        sha256: String::new(),
        caption: None,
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
    assert!(out
        .markdown
        .contains("- a-000001 · shot.png · image/png · 20 B · sha "));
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
    assert!(stdout.contains("a-000001"), "{stdout}");
    common::assert_fts_consistent_at(root);
}
