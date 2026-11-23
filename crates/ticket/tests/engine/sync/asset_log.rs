//! TCK-5yyv: asset ids, captions and history travel through git as each
//! ticket's union-merged `assets.jsonl` event log.
//!
//! - a fresh clone gets the ids and captions of the log; two clones write
//!   to one ticket's assets and converge, with no git conflict and no
//!   ping-pong;
//! - two clones that adopt one committed file derive the same id;
//! - byte drift and a removal from the other clone replay; a file the other
//!   clone removed but this one changed is kept, as a conflict;
//! - one id with two contents, and two live assets on one name, are log
//!   conflicts that preserve the file; adoption waits for a log it cannot
//!   read;
//! - the v22 migration re-keys, aliases and captions every row, writes the
//!   log once, quietly, and does nothing the second time; two upgraded
//!   clones converge;
//! - every local write leaves the log and the rows agreeing.

use crate::common;
use common::{
    commit_all, copy_tree, git, new_ticket, pull, rebuild_at_version, Sandbox, TwoClones,
};

use std::io::Cursor;
use std::path::{Path, PathBuf};

use ticket::asset_log::{self, derive_id, fold, Event, Op};
use ticket::hashes::file_hash;
use ticket::model::Asset;
use ticket::project::resolution::ResolvedProject;
use ticket::sync::{audit_with, sync_full, sync_with};

// --- harness -----------------------------------------------------------------------

fn add(resolved: &mut ResolvedProject, id: &str, name: &str, bytes: &[u8], cap: &str) -> String {
    let caption = (!cap.is_empty()).then_some(cap);
    let out = ticket::assets::add_with(resolved, id, Cursor::new(bytes), name, caption)
        .expect("asset add");
    out.data["asset"]["id"].as_str().expect("id").to_string()
}

fn caption(resolved: &mut ResolvedProject, id: &str, aid: &str, text: &str) {
    ticket::assets::update_with(resolved, id, aid, Some(Some(text)), None).expect("caption");
}

fn replace(resolved: &mut ResolvedProject, id: &str, aid: &str, bytes: &[u8]) {
    ticket::assets::replace_with(resolved, id, aid, Cursor::new(bytes), None).expect("replace");
}

fn rename(resolved: &mut ResolvedProject, id: &str, aid: &str, name: &str) {
    ticket::assets::update_with(resolved, id, aid, None, Some(name)).expect("rename");
}

fn rel_dir(resolved: &ResolvedProject, id: &str) -> String {
    ticket::mirror::locate_ticket(resolved, id)
        .expect("locate")
        .rel_dir
        .expect("dir")
}

fn log_path(resolved: &ResolvedProject, id: &str) -> PathBuf {
    resolved
        .root
        .join(rel_dir(resolved, id))
        .join("assets.jsonl")
}

fn read_log(resolved: &ResolvedProject, id: &str) -> String {
    std::fs::read_to_string(log_path(resolved, id)).expect("assets.jsonl")
}

fn file_path(resolved: &ResolvedProject, id: &str, name: &str) -> PathBuf {
    resolved
        .root
        .join(rel_dir(resolved, id))
        .join("assets")
        .join(name)
}

fn rows(resolved: &ResolvedProject, id: &str) -> Vec<Asset> {
    resolved.store.list_assets(id, true).expect("assets")
}

/// Everything the fold owns, one line per asset.
fn state(resolved: &ResolvedProject, id: &str) -> String {
    rows(resolved, id)
        .iter()
        .map(|a| {
            format!(
                "{} {} {} {} {:?} v{} {} {} {:?} {:?}\n",
                a.id,
                a.filename,
                a.sha256,
                a.size,
                a.caption,
                a.version,
                a.created_at,
                a.updated_at,
                a.deleted_at,
                a.former_names
            )
        })
        .collect()
}

/// The row/log invariant: the file holds exactly the database's events, and
/// the rows are their fold.
fn assert_agree(resolved: &ResolvedProject, id: &str) {
    let events = resolved.store.asset_events(id).expect("events");
    let parsed = asset_log::parse_log(read_log(resolved, id).as_bytes()).expect("log");
    assert_eq!(ticket::eventlog::sort_dedupe(parsed.events), events, "log");
    let folded = fold(&events).expect("fold");
    let rows = rows(resolved, id);
    assert_eq!(rows.len(), folded.assets.len());
    for (row, want) in rows.iter().zip(&folded.assets) {
        assert_eq!(row.id, want.id);
        assert_eq!(row.filename, want.file);
        assert_eq!(row.sha256, want.sha256);
        assert_eq!(row.size, want.size);
        assert_eq!(row.caption, want.caption);
        assert_eq!(row.version, want.version);
        assert_eq!(row.created_at, want.created_at);
        assert_eq!(row.updated_at, want.updated_at);
        assert_eq!(row.deleted_at, want.deleted_at);
    }
}

fn ops(resolved: &ResolvedProject, id: &str) -> Vec<&'static str> {
    resolved
        .store
        .asset_events(id)
        .expect("events")
        .iter()
        .map(|event| event.op.name())
        .collect()
}

fn sync_clean(resolved: &ResolvedProject) -> ticket::envelope::Output {
    let out = sync_with(resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    out
}

fn assert_quiet(resolved: &ResolvedProject, path: &Path) {
    let before = git(path, &["status", "--porcelain"]);
    let out = sync_clean(resolved);
    assert_eq!(
        out.data["imports"].as_array().expect("imports").len(),
        0,
        "{}",
        out.markdown
    );
    assert!(out.data.get("reformatted").is_none(), "{}", out.markdown);
    assert_eq!(git(path, &["status", "--porcelain"]), before);
}

/// The time the fold orders by moves on, so "later" is later.
fn next_second() {
    ticket::clock::advance_for_tests(2);
}

// --- two clones, real git ------------------------------------------------------------

#[test]
fn a_fresh_clone_keeps_the_ids_captions_and_history() {
    let mut aid = String::new();
    let mut gone = String::new();
    let c = TwoClones::builder()
        .titles(&["Shared"])
        .seed(|a, ids| {
            gone = add(a, &ids[0], "old.txt", b"old", "first");
            ticket::assets::remove_with(a, &ids[0], &gone).expect("remove");
            next_second();
            aid = add(a, &ids[0], "shot.txt", b"bytes", "second");
            next_second();
            caption(a, &ids[0], &aid, "reworded");
        })
        .build();
    let id = &c.ids[0];
    assert_eq!(state(&c.a, id), state(&c.b, id), "identical folds");
    let live = c.b.store.list_assets(id, false).expect("live");
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].id, aid);
    assert_eq!(live[0].caption.as_deref(), Some("reworded"));
    let all = rows(&c.b, id);
    assert_eq!(all[0].id, gone, "the removed one travels too, in add order");
    assert!(all[0].deleted_at.is_some());
    assert_agree(&c.a, id);
    assert_agree(&c.b, id);
    assert_quiet(&c.b, &c.b_path);
    common::assert_fts_consistent(&c.b.store);
}

/// TCK-33rh: a replace and a rename travel — the bytes, the name, the
/// versions and the former name.
#[test]
fn a_replace_and_a_rename_travel_between_clones() {
    let mut aid = String::new();
    let mut c = TwoClones::builder()
        .titles(&["Shared"])
        .seed(|a, ids| aid = add(a, &ids[0], "shot.txt", b"one", "cap"))
        .build();
    let id = c.ids[0].clone();
    next_second();
    replace(&mut c.a, &id, &aid, b"two");
    next_second();
    rename(&mut c.a, &id, &aid, "renamed.txt");
    commit_all(&c.a_path, "replace and rename");
    assert!(!pull(&c.b_path));
    sync_clean(&c.b);
    assert_eq!(state(&c.a, &id), state(&c.b, &id));
    assert_agree(&c.b, &id);
    assert_eq!(
        std::fs::read(file_path(&c.b, &id, "renamed.txt")).expect("bytes"),
        b"two"
    );
    assert!(!file_path(&c.b, &id, "shot.txt").exists());
    let versions = |resolved: &ResolvedProject| {
        ticket::assets::versions_with(resolved, &id, &aid)
            .expect("versions")
            .markdown
    };
    assert_eq!(versions(&c.a), versions(&c.b));
    let by_name =
        c.b.store
            .asset_by_name(&id, "shot.txt")
            .expect("former name");
    assert_eq!(by_name.id, aid);
    assert_quiet(&c.a, &c.a_path);
    assert_quiet(&c.b, &c.b_path);
    // B goes on from there, and A follows.
    next_second();
    replace(&mut c.b, &id, &aid, b"three");
    commit_all(&c.b_path, "replace again");
    assert!(!pull(&c.a_path));
    sync_clean(&c.a);
    assert_eq!(state(&c.a, &id), state(&c.b, &id));
    assert_eq!(versions(&c.a), versions(&c.b));
    common::assert_fts_consistent(&c.b.store);
}

#[test]
fn writes_from_two_clones_merge_and_converge() {
    let mut aid = String::new();
    let mut c = TwoClones::builder()
        .titles(&["Shared"])
        .seed(|a, ids| aid = add(a, &ids[0], "shot.txt", b"bytes", ""))
        .build();
    let id = c.ids[0].clone();
    let before = read_log(&c.a, &id);
    // A captions and adds; B replaces the bytes by hand and adds its own.
    next_second();
    caption(&mut c.a, &id, &aid, "from A");
    let from_a = add(&mut c.a, &id, "a.txt", b"a", "");
    let after = read_log(&c.a, &id);
    assert!(after.starts_with(&before), "a local write appends");
    assert_eq!(after.lines().count(), before.lines().count() + 2);
    commit_all(&c.a_path, "a");
    next_second();
    std::fs::write(file_path(&c.b, &id, "shot.txt"), b"replaced").expect("replace");
    let out = sync_clean(&c.b);
    assert!(out.markdown.contains("bytes changed"), "{}", out.markdown);
    let from_b = add(&mut c.b, &id, "b.txt", b"b", "from B");
    commit_all(&c.b_path, "b");

    assert!(!pull(&c.b_path), "union merge, no git conflict");
    assert!(!read_log(&c.b, &id).contains("<<<<<<<"));
    sync_clean(&c.b);
    commit_all(&c.b_path, "b: merged");
    assert!(!pull(&c.a_path));
    sync_clean(&c.a);

    assert_eq!(state(&c.a, &id), state(&c.b, &id), "identical folds");
    let live = c.a.store.list_assets(&id, false).expect("live");
    let shot = live.iter().find(|a| a.id == aid).expect("shot");
    assert_eq!(shot.caption.as_deref(), Some("from A"));
    assert_eq!(shot.version, 2, "B's bytes are a version");
    assert_eq!(shot.sha256, file_hash(b"replaced"));
    for other in [&from_a, &from_b] {
        assert!(live.iter().any(|a| &a.id == other), "{other}");
    }
    for (resolved, path) in [(&c.a, &c.a_path), (&c.b, &c.b_path)] {
        assert_agree(resolved, &id);
        assert_eq!(git(path, &["status", "--porcelain"]), "");
        assert_quiet(resolved, path);
        common::assert_fts_consistent(&resolved.store);
    }
}

#[test]
fn two_clones_adopting_one_committed_file_derive_one_id() {
    let mut c = TwoClones::builder().titles(&["Shared"]).build();
    let id = c.ids[0].clone();
    // A file that no log mentions (another tool, or an older ticket).
    let dir = file_path(&c.a, &id, "drop.txt");
    std::fs::create_dir_all(dir.parent().expect("assets")).expect("assets dir");
    std::fs::write(&dir, b"dropped").expect("drop");
    commit_all(&c.a_path, "a: a bare file");
    assert!(!pull(&c.b_path));
    sync_clean(&c.a);
    next_second();
    sync_clean(&c.b);
    let want = derive_id(&id, "drop.txt", &file_hash(b"dropped"), &|_| false);
    for resolved in [&c.a, &c.b] {
        let live = resolved.store.list_assets(&id, false).expect("live");
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].id, want);
        assert_eq!(
            resolved.store.asset_events(&id).expect("events")[0].by,
            None
        );
        assert_agree(resolved, &id);
    }
    // B captions its copy; the two logs (different adds) merge into one.
    next_second();
    caption(&mut c.b, &id, &want, "named in B");
    commit_all(&c.a_path, "a: adopted");
    commit_all(&c.b_path, "b: adopted");
    assert!(!pull(&c.b_path));
    sync_clean(&c.b);
    assert!(!pull(&c.a_path));
    sync_clean(&c.a);
    assert_eq!(state(&c.a, &id), state(&c.b, &id));
    assert_eq!(rows(&c.a, &id)[0].caption.as_deref(), Some("named in B"));
    assert_quiet(&c.a, &c.a_path);
}

#[test]
fn a_removal_from_the_other_clone_replays_and_never_takes_changed_bytes() {
    let mut ids = (String::new(), String::new());
    let mut c = TwoClones::builder()
        .titles(&["Shared"])
        .seed(|a, t| {
            ids.0 = add(a, &t[0], "gone.txt", b"gone", "");
            ids.1 = add(a, &t[0], "kept.txt", b"kept", "");
        })
        .build();
    let id = c.ids[0].clone();
    next_second();
    ticket::assets::remove_with(&mut c.a, &id, &ids.0).expect("remove");
    ticket::assets::remove_with(&mut c.a, &id, &ids.1).expect("remove");
    commit_all(&c.a_path, "a: removes");
    // B holds other bytes under the second name, uncommitted work git would
    // refuse to delete: take the log alone, the way a manual merge would.
    let log = read_log(&c.a, &id);
    std::fs::remove_file(file_path(&c.b, &id, "gone.txt")).expect("git deleted it");
    std::fs::write(file_path(&c.b, &id, "kept.txt"), b"mine").expect("edit");
    std::fs::write(log_path(&c.b, &id), &log).expect("log");
    let out = sync_with(&c.b, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    assert!(
        out.data["conflicts"][0]["path"]
            .as_str()
            .expect("path")
            .ends_with("assets/kept.txt"),
        "{}",
        out.markdown
    );
    assert_eq!(
        std::fs::read(file_path(&c.b, &id, "kept.txt")).expect("kept"),
        b"mine",
        "the bytes stay"
    );
    assert!(c.b.store.list_assets(&id, false).expect("live").is_empty());
    // --keep-file: the asset returns, under its id, with the file's bytes.
    let rel = format!("{}/assets/kept.txt", rel_dir(&c.b, &id));
    let out = sync_full(&c.b, Some(&rel), None, false, false, false, false).expect("keep-file");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let live = c.b.store.list_assets(&id, false).expect("live");
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].id, ids.1);
    assert_eq!(live[0].sha256, file_hash(b"mine"));
    assert_eq!(live[0].version, 2);
    assert_agree(&c.b, &id);
    assert_eq!(ops(&c.b, &id).last(), Some(&"asset.restore"));
    common::assert_fts_consistent(&c.b.store);
}

// --- conflicts of the log -----------------------------------------------------------

fn foreign_add(aid: &str, file: &str, bytes: &[u8]) -> Event {
    Event::new(
        "2030-01-01T00:00:00Z",
        0,
        aid,
        Some("Other".to_string()),
        Op::Add {
            file: file.to_string(),
            sha256: file_hash(bytes),
            size: bytes.len() as i64,
            caption: None,
        },
    )
}

/// Append lines another clone wrote; the sync must refuse them whole.
fn refused(resolved: &ResolvedProject, id: &str, extra: &str, reason: &str) {
    let before = state(resolved, id);
    let events = resolved.store.asset_events(id).expect("events").len();
    let text = format!("{}{extra}", read_log(resolved, id));
    std::fs::write(log_path(resolved, id), &text).expect("write log");
    let out = sync_with(resolved, false, false, false).expect("sync");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    let record = &out.data["conflicts"][0];
    assert!(record["path"]
        .as_str()
        .expect("path")
        .ends_with("/assets.jsonl"));
    assert!(
        record["reason"].as_str().expect("reason").contains(reason),
        "{record}"
    );
    assert_eq!(read_log(resolved, id), text, "preserved");
    assert_eq!(state(resolved, id), before, "nothing applied");
    assert_eq!(
        resolved.store.asset_events(id).expect("events").len(),
        events
    );
}

#[test]
fn one_id_with_two_contents_is_a_log_conflict() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Collision");
    let aid = add(&mut resolved, &id, "mine.txt", b"mine", "");
    let other = foreign_add(&aid, "theirs.txt", b"theirs");
    refused(&resolved, &id, &other.line(), "collision");
    sb.assert_fts_consistent();
}

#[test]
fn two_live_assets_on_one_name_are_a_log_conflict_until_one_goes() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Same name");
    let aid = add(&mut resolved, &id, "shot.txt", b"mine", "");
    let other = foreign_add("a-7k2m9xq", "shot.txt", b"theirs");
    refused(
        &resolved,
        &id,
        &other.line(),
        "two live assets hold the name",
    );

    // The write that resolves it commits; the log append is blocked.
    let out = ticket::assets::remove_with(&mut resolved, &id, &aid).expect("remove mine");
    assert!(
        out.warnings.iter().any(|w| w.contains("assets.jsonl")),
        "{:?}",
        out.warnings
    );
    // …and their file comes back from git.
    std::fs::write(file_path(&resolved, &id, "shot.txt"), b"theirs").expect("restore");
    sync_clean(&resolved);
    let live = resolved.store.list_assets(&id, false).expect("live");
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].id, "a-7k2m9xq");
    assert_agree(&resolved, &id);
    sb.assert_fts_consistent();
}

#[test]
fn keep_db_archives_a_refused_log_and_rewrites_it() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Keep db");
    add(&mut resolved, &id, "shot.txt", b"mine", "cap");
    let good = read_log(&resolved, &id);
    let broken = format!("{good}{{\"v\":1,\"eid\":\"0000000000000000\"\n");
    refused(&resolved, &id, &broken[good.len()..], "line");
    let spec = format!("{id}:assets.jsonl");
    let out = sync_full(&resolved, None, Some(&spec), false, false, false, false).expect("keep-db");
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    let archived = out.data["resolutions"]["kept_db"][0]["archived_to"]
        .as_str()
        .expect("archived");
    assert_eq!(
        std::fs::read_to_string(resolved.root.join(archived)).expect("archive"),
        broken
    );
    assert_eq!(read_log(&resolved, &id), good);
    assert_agree(&resolved, &id);
}

#[test]
fn adoption_waits_for_a_log_it_cannot_read() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Blocked");
    add(&mut resolved, &id, "shot.txt", b"mine", "");
    // The other clone's add arrived with its file, in a log with a bad line.
    let other = foreign_add("a-7k2m9xq", "theirs.txt", b"theirs");
    std::fs::write(file_path(&resolved, &id, "theirs.txt"), b"theirs").expect("pulled file");
    let extra = format!("{}garbage\n", other.line());
    refused(&resolved, &id, &extra, "line");
    // Fixed: the file takes the id of the log, never a second one.
    let text = read_log(&resolved, &id).replace("garbage\n", "");
    std::fs::write(log_path(&resolved, &id), text).expect("fix");
    sync_clean(&resolved);
    let live = resolved.store.list_assets(&id, false).expect("live");
    assert_eq!(live.len(), 2);
    assert!(live.iter().any(|a| a.id == "a-7k2m9xq"));
    assert_agree(&resolved, &id);
}

#[test]
fn conflict_markers_and_shuffled_lines_fold_both_sides() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Markers");
    let aid = add(&mut resolved, &id, "shot.txt", b"mine", "one");
    next_second();
    caption(&mut resolved, &id, &aid, "two");
    let log = read_log(&resolved, &id);
    let lines: Vec<&str> = log.lines().collect();
    // Shuffled and repeated lines are clean, never rewritten.
    let shuffled = format!("{}\n{}\n{}\n", lines[1], lines[0], lines[1]);
    std::fs::write(log_path(&resolved, &id), &shuffled).expect("shuffle");
    let out = sync_clean(&resolved);
    assert!(out.data.get("reformatted").is_none(), "{}", out.markdown);
    assert_eq!(read_log(&resolved, &id), shuffled);
    // A merge without the attribute: markers around the other clone's line.
    let other = Event::new(
        "2031-01-01T00:00:00Z",
        0,
        &aid,
        Some("Other".to_string()),
        Op::Caption {
            caption: Some("three".to_string()),
        },
    );
    let merged = format!(
        "{}\n<<<<<<< HEAD\n{}\n=======\n{}>>>>>>> other\n",
        lines[0],
        lines[1],
        other.line()
    );
    std::fs::write(log_path(&resolved, &id), merged).expect("markers");
    sync_clean(&resolved);
    assert_eq!(rows(&resolved, &id)[0].caption.as_deref(), Some("three"));
    assert!(!read_log(&resolved, &id).contains("<<<<<<<"));
    assert_agree(&resolved, &id);
    // A deleted log is regenerated from the database.
    std::fs::remove_file(log_path(&resolved, &id)).expect("delete");
    let out = sync_clean(&resolved);
    assert_eq!(out.data["reformatted"], 1, "{}", out.markdown);
    assert_agree(&resolved, &id);
}

// --- every local write --------------------------------------------------------------

#[test]
fn every_write_leaves_the_rows_and_the_log_agreeing() {
    let sb = Sandbox::new();
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Writes");
    let aid = add(&mut resolved, &id, "shot.txt", b"one", "cap");
    assert_agree(&resolved, &id);
    caption(&mut resolved, &id, &aid, "cap");
    assert_eq!(
        ops(&resolved, &id),
        ["asset.add"],
        "an unchanged caption logs nothing"
    );
    ticket::assets::update_with(&mut resolved, &id, &aid, Some(None), None).expect("clear");
    assert_agree(&resolved, &id);
    // Byte drift: the file wins, as a version.
    std::fs::write(file_path(&resolved, &id, "shot.txt"), b"two").expect("drift");
    sync_clean(&resolved);
    assert_agree(&resolved, &id);
    replace(&mut resolved, &id, &aid, b"three");
    assert_agree(&resolved, &id);
    rename(&mut resolved, &id, &aid, "renamed.txt");
    assert_agree(&resolved, &id);
    // An image a question uploads.
    let images = tempfile::tempdir().expect("images");
    std::fs::write(images.path().join("q.png"), b"\x89PNG\r\n\x1a\nq").expect("image");
    ticket::questions::add_with(
        &mut resolved,
        &id,
        "# Which?\n\nSee ![q](./q.png)\n\n## One\nThis one.\n",
        ticket::questions::LocalFiles::Cwd(images.path().to_path_buf()),
    )
    .expect("question add");
    assert_agree(&resolved, &id);
    ticket::assets::remove_with(&mut resolved, &id, &aid).expect("remove");
    assert_agree(&resolved, &id);
    assert_eq!(
        ops(&resolved, &id),
        [
            "asset.add",
            "asset.caption",
            "asset.replace",
            "asset.replace",
            "asset.rename",
            "asset.add",
            "asset.remove"
        ]
    );
    // A failing command writes nothing.
    let log = read_log(&resolved, &id);
    assert!(ticket::assets::remove_with(&mut resolved, &id, &aid).is_err());
    assert!(ticket::assets::update_with(&mut resolved, &id, &aid, Some(None), None).is_err());
    assert_eq!(read_log(&resolved, &id), log);
    assert_agree(&resolved, &id);
    assert_quiet_sandbox(&resolved);
    sb.assert_fts_consistent();
}

fn assert_quiet_sandbox(resolved: &ResolvedProject) {
    let out = sync_clean(resolved);
    assert!(out.data.get("reformatted").is_none(), "{}", out.markdown);
    assert_eq!(out.data["imports"].as_array().expect("imports").len(), 0);
}

// --- the v22 migration ---------------------------------------------------------------

/// A pre-v22 project of one ticket: 110 live files, a removed asset, one
/// removed and added again under its name, one caption. Returns the legacy
/// id of every row, creation order, with its file name.
fn legacy_project(sb: &Sandbox) -> (String, Vec<(String, String)>) {
    let mut resolved = sb.resolved();
    let id = new_ticket(&mut resolved, "Legacy");
    sync_clean(&resolved);
    let assets = resolved.root.join(rel_dir(&resolved, &id)).join("assets");
    std::fs::create_dir_all(&assets).expect("assets dir");
    let conn = resolved.store.conn();
    let mut legacy = Vec::new();
    let mut row = |n: usize, name: &str, bytes: &[u8], cap: Option<&str>, gone: bool| {
        let aid = format!("a-{n:06}");
        conn.execute(
            "INSERT INTO assets (id, ticket, filename, mime, size, sha256, caption, created_at, \
             deleted_at) VALUES (?1, ?2, ?3, 'text/plain', ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                aid,
                id,
                name,
                bytes.len() as i64,
                file_hash(bytes),
                cap,
                "2026-08-22T10:00:00Z",
                gone.then_some("2026-08-23T10:00:00Z"),
            ],
        )
        .expect("legacy row");
        if !gone {
            std::fs::write(assets.join(name), bytes).expect("file");
        }
        legacy.push((aid, name.to_string()));
    };
    row(1, "gone.txt", b"gone", Some("removed"), true);
    row(2, "twice.txt", b"first", Some("old caption"), true);
    row(3, "twice.txt", b"second", Some("new caption"), false);
    // The same bytes as a removed row of the same name.
    row(4, "again.txt", b"again", None, true);
    row(5, "again.txt", b"again", Some("back"), false);
    for n in 6..116 {
        let cap = (n % 2 == 0).then(|| format!("caption {n}"));
        row(
            n,
            &format!("f{n}.txt"),
            format!("file {n}").as_bytes(),
            cap.as_deref(),
            false,
        );
    }
    resolved.store.rebuild_fts().expect("fts");
    drop(resolved);
    rebuild_at_version(sb.root(), 21);
    (id, legacy)
}

/// Every file under the project's mirror but the logs the upgrade adds.
fn tree(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).expect("dir").flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.file_name().is_some_and(|name| name != "assets.jsonl") {
                out.push((path.clone(), std::fs::read(&path).expect("read")));
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join("docs"), &mut out);
    out.sort();
    out
}

#[test]
fn the_v22_migration_rekeys_aliases_and_writes_the_log_once() {
    let sb = Sandbox::new();
    let (id, legacy) = legacy_project(&sb);
    let files = tree(sb.root());
    let mut resolved = sb.resolved(); // migrates
    assert_eq!(
        resolved.store.schema_version().expect("version"),
        ticket::consts::STORAGE_SCHEMA_VERSION
    );
    let migrated = rows(&resolved, &id);
    assert_eq!(migrated.len(), legacy.len());
    let mut seen = std::collections::HashSet::new();
    for (row, (was, name)) in migrated.iter().zip(&legacy) {
        assert!(asset_log::is_hash_id(&row.id), "{}", row.id);
        assert!(seen.insert(row.id.clone()), "ids are unique");
        assert_eq!(&row.filename, name, "the order is the old one");
        assert_eq!(
            resolved.store.resolve_asset_id(was).expect("alias"),
            row.id,
            "{was} still resolves"
        );
    }
    let captions: Vec<Option<&str>> = migrated.iter().map(|a| a.caption.as_deref()).collect();
    assert_eq!(
        captions[..6],
        [
            Some("removed"),
            Some("old caption"),
            Some("new caption"),
            None,
            Some("back"),
            Some("caption 6")
        ]
    );
    assert_eq!(captions.iter().flatten().count(), 4 + 55);
    // The live row holds the derived id where a removed twin shares its
    // content.
    assert_eq!(
        migrated[4].id,
        derive_id(&id, "again.txt", &file_hash(b"again"), &|_| false)
    );
    assert_ne!(migrated[3].id, migrated[4].id);
    assert_eq!(tree(sb.root()), files, "opening touches no file");

    // The read-only audit: pending, never attention.
    let audit = audit_with(&resolved, false).expect("audit");
    assert_eq!(audit.data["counts"]["conflicts"], 0, "{}", audit.markdown);
    assert_eq!(audit.data["outdated"], 1, "{}", audit.markdown);
    let out = sync_clean(&resolved);
    assert_eq!(out.data["reformatted"], 1, "{}", out.markdown);
    assert_eq!(out.data["imports"].as_array().expect("imports").len(), 0);
    assert_eq!(tree(sb.root()), files, "the catch-up only adds the log");
    assert_agree(&resolved, &id);
    let log = read_log(&resolved, &id);
    assert_quiet_sandbox(&resolved);

    // A second run changes nothing.
    let before = state(&resolved, &id);
    resolved.store.backfill_assets().expect("again");
    assert_eq!(state(&resolved, &id), before);
    assert_eq!(read_log(&resolved, &id), log);

    // Legacy ids work on every core, any case.
    let out = ticket::assets::update_with(&mut resolved, &id, "A-000006", Some(Some("x")), None)
        .expect("caption by legacy id");
    assert_eq!(out.data["asset"]["id"], migrated[5].id);
    let dest = sb.root().join("out.txt");
    ticket::assets::get_with(&resolved, &id, "a-000003", dest.to_str()).expect("get");
    assert_eq!(std::fs::read(&dest).expect("bytes"), b"second");
    ticket::assets::remove_with(&mut resolved, &id, "a-000007").expect("remove");
    let err = ticket::assets::remove_with(&mut resolved, &id, "a-000999").expect_err("unknown");
    assert_eq!(err.kind, ticket::error::ErrorKind::NotFound);
    let err = ticket::assets::remove_with(&mut resolved, &id, "a-000001").expect_err("removed");
    assert_eq!(err.kind, ticket::error::ErrorKind::NotFound);
    assert_agree(&resolved, &id);
    assert_eq!(
        read_log(&resolved, &id).lines().count(),
        log.lines().count() + 2
    );
    sb.assert_fts_consistent();
}

#[test]
fn a_clone_that_had_renumbered_its_assets_converges_after_the_upgrade() {
    let sb = Sandbox::new();
    let (id, _) = legacy_project(&sb);
    // The other clone: the same committed files, adopted by the older
    // ticket (other numbers, no captions, no removed rows), upgraded too.
    let osb = Sandbox::new();
    let dir = std::fs::read_dir(sb.root().join("docs/tasks"))
        .expect("tasks")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.join("ticket.md").exists())
        .expect("ticket dir");
    let other_dir = osb
        .root()
        .join("docs/tasks")
        .join(dir.file_name().expect("name"));
    copy_tree(&dir, &other_dir);
    let other = osb.resolved();
    sync_clean(&other); // adopts
    drop(other);
    std::fs::remove_file(other_dir.join("assets.jsonl")).expect("the older ticket wrote none");
    rebuild_at_version(osb.root(), 21);
    let conn = rusqlite::Connection::open(osb.root().join(".ticket/ticket.db")).expect("db");
    conn.execute_batch(
        "UPDATE assets SET id = printf('a-%06d', 500 - rowid), created_at = '2026-09-01T00:00:00Z'",
    )
    .expect("renumber");
    drop(conn);

    let mine = sb.resolved();
    sync_clean(&mine);
    let other = osb.resolved();
    sync_clean(&other);
    // Union merge of the two logs, on both sides.
    let merged = format!("{}{}", read_log(&mine, &id), read_log(&other, &id));
    for resolved in [&mine, &other] {
        std::fs::write(log_path(resolved, &id), &merged).expect("merge");
        sync_clean(resolved);
        assert_agree(resolved, &id);
    }
    assert_eq!(state(&mine, &id), state(&other, &id), "one set of ids");
    assert_eq!(rows(&mine, &id).len(), 115, "no duplicate of any file");
    assert_eq!(
        rows(&mine, &id)
            .iter()
            .filter(|a| a.caption.is_some())
            .count(),
        59,
        "every caption kept"
    );
}
