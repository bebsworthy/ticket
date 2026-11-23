//! TCK-8n07: what sync makes of asset files people and git moved.
//!
//! - a hand rename keeps the asset (by its version history, 1:1); an
//!   ambiguous one never guesses;
//! - the conflicts C1 (file gone), C2 (removed, file kept), C3 (two live
//!   assets on one name), C4 (conflict markers) and C5 (unreadable log,
//!   `asset_log`) resolve both ways or refuse, and a refusal writes nothing;
//! - git-lfs pointers and conflict markers are never bytes;
//! - the conflict count is the number of records; the read-only audit shows
//!   the records the sync would.

use super::asset_log::{
    add, assert_agree, caption, file_path, foreign_add, log_path, next_second, ops, read_log,
    rel_dir, rename, replace, rows, state, sync_clean,
};
use crate::common;
use common::{new_ticket, Sandbox};

use ticket::asset_log::{Event, Op};
use ticket::envelope::Output;
use ticket::error::{ErrorKind, TicketError};
use ticket::hashes::file_hash;
use ticket::model::Asset;
use ticket::project::resolution::ResolvedProject;
use ticket::sync::{audit_with, sync_full, sync_with};

// --- harness -----------------------------------------------------------------------

/// One ticket in its own project.
struct Site {
    sb: Sandbox,
    resolved: ResolvedProject,
    id: String,
}

impl Site {
    fn new() -> Site {
        let sb = Sandbox::new();
        let mut resolved = sb.resolved();
        let id = new_ticket(&mut resolved, "Shots");
        Site { sb, resolved, id }
    }

    fn add(&mut self, name: &str, bytes: &[u8]) -> String {
        add(&mut self.resolved, &self.id, name, bytes, "")
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        let path = file_path(&self.resolved, &self.id, name);
        std::fs::create_dir_all(path.parent().expect("assets dir")).expect("assets dir");
        std::fs::write(path, bytes).expect("write");
    }

    fn mv(&self, from: &str, to: &str) {
        std::fs::rename(
            file_path(&self.resolved, &self.id, from),
            file_path(&self.resolved, &self.id, to),
        )
        .expect("mv");
    }

    fn rm(&self, name: &str) {
        std::fs::remove_file(file_path(&self.resolved, &self.id, name)).expect("rm");
    }

    fn bytes(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(file_path(&self.resolved, &self.id, name)).ok()
    }

    fn rel(&self, name: &str) -> String {
        format!("{}/assets/{name}", rel_dir(&self.resolved, &self.id))
    }

    /// The short form of an asset path.
    fn spec(&self, name: &str) -> String {
        format!("{}:assets/{name}", self.id)
    }

    /// Append lines another clone wrote.
    fn log(&self, events: &[Event]) {
        let mut text = read_log(&self.resolved, &self.id);
        for event in events {
            text.push_str(&event.line());
        }
        std::fs::write(log_path(&self.resolved, &self.id), text).expect("log");
    }

    fn sync(&self) -> Output {
        sync_with(&self.resolved, false, false, false).expect("sync")
    }

    /// The one conflict of a sync: its reason.
    fn conflict(&self, name: &str) -> String {
        let out = self.sync();
        let records = out.data["conflicts"].as_array().expect("conflicts");
        assert_eq!(records.len(), 1, "{}", out.markdown);
        assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
        assert_eq!(records[0]["path"], self.rel(name), "{}", out.markdown);
        assert!(out.needs_attention_code());
        // The read-only audit says the same.
        let preview = audit_with(&self.resolved, false).expect("audit");
        assert_eq!(preview.data["conflicts"], out.data["conflicts"]);
        assert_eq!(preview.data["counts"], out.data["counts"]);
        records[0]["reason"].as_str().expect("reason").to_string()
    }

    fn keep_file(&self, spec: &str) -> Result<Output, TicketError> {
        sync_full(&self.resolved, Some(spec), None, false, false, false, false)
    }

    fn keep_db(&self, spec: &str) -> Result<Output, TicketError> {
        sync_full(&self.resolved, None, Some(spec), false, false, false, false)
    }

    /// The database, the mirror and lost+found.
    fn world(&self) -> (String, String, String) {
        let root = self.sb.root();
        (
            common::api::dump_db_raw(root),
            common::api::dump_mirror_tree(&self.resolved.task_dir),
            common::api::dump_mirror_tree(&root.join(".ticket/lost+found")),
        )
    }

    /// A refusal: exit 1, naming `needles`, with nothing written.
    fn refuses(
        &self,
        keep: impl Fn(&Site) -> Result<Output, TicketError>,
        kind: ErrorKind,
        needles: &[&str],
    ) {
        let before = self.world();
        let err = keep(self).expect_err("refused");
        assert_eq!(err.kind, kind, "{}", err.message);
        for needle in needles {
            assert!(
                err.message.contains(needle),
                "{needle:?} in {}",
                err.message
            );
        }
        assert_eq!(self.world(), before, "a failing resolve writes nothing");
    }

    fn live(&self) -> Vec<Asset> {
        self.resolved
            .store
            .list_assets(&self.id, false)
            .expect("live")
    }

    fn asset(&self, aid: &str) -> Asset {
        let mut rows = rows(&self.resolved, &self.id);
        rows.retain(|row| row.id == aid);
        rows.pop().expect("asset")
    }

    fn files(&self) -> Vec<String> {
        let dir = file_path(&self.resolved, &self.id, "");
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("assets dir")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Nothing is left to do: the rows are the log's fold, a sync imports
    /// nothing and the index agrees.
    fn settled(&self) {
        let quiet = || {
            let out = sync_clean(&self.resolved);
            assert!(!out.needs_attention_code(), "{}", out.markdown);
            let imports = out.data["imports"].as_array().expect("imports");
            assert!(imports.is_empty(), "{}", out.markdown);
        };
        // The first one records what the last write left unrecorded.
        quiet();
        assert_agree(&self.resolved, &self.id);
        let before = self.world();
        quiet();
        assert_eq!(self.world(), before, "quiet");
        let states = self.resolved.store.mirror_states().expect("states");
        for asset in self.live() {
            let path = self.rel(&asset.filename);
            let state = states.iter().find(|state| state.path == path);
            assert_eq!(state.map(|s| s.hash.as_str()), Some(asset.sha256.as_str()));
        }
        self.sb.assert_fts_consistent();
    }
}

fn foreign(at: &str, aid: &str, op: Op) -> Event {
    Event::new(at, 0, aid, Some("Other".to_string()), op)
}

// --- renames -------------------------------------------------------------------------

/// AC 2: a hand `mv` keeps the id, the caption and the references.
#[test]
fn a_hand_rename_keeps_the_asset() {
    let mut s = Site::new();
    let aid = s.add("a.png", b"one");
    caption(&mut s.resolved, &s.id, &aid, "cap");
    let revision = |s: &Site| s.resolved.store.get_ticket(&s.id).expect("ticket");
    let before = revision(&s).expect("ticket");
    next_second();
    s.mv("a.png", "b.png");
    // Read-only, it is a hand edit to import.
    let preview = audit_with(&s.resolved, false).expect("audit");
    let records = &preview.data["conflicts"];
    assert_eq!(records.as_array().map(Vec::len), Some(1), "{records}");
    assert_eq!(records[0]["path"], s.rel("a.png"));
    let reason = records[0]["reason"].as_str().expect("reason");
    assert!(reason.contains("not imported yet"), "{reason}");

    let out = sync_clean(&s.resolved);
    let line = format!("  renamed:  1  {} → b.png\n", s.rel("a.png"));
    assert!(out.markdown.contains(&line), "{}", out.markdown);
    assert_eq!(
        out.data["imports"],
        serde_json::json!([{
            "path": s.rel("a.png"),
            "fields": ["renamed"],
            "renamed": {"from": "a.png", "to": "b.png", "asset": aid},
        }])
    );
    let asset = s.asset(&aid);
    assert_eq!(s.live().len(), 1);
    assert_eq!(asset.filename, "b.png");
    assert_eq!(asset.caption.as_deref(), Some("cap"));
    assert_eq!(asset.version, 1, "the bytes did not change");
    let by_old = s.resolved.store.asset_by_name(&s.id, "a.png");
    assert_eq!(by_old.expect("assets/a.png still resolves").id, aid);
    assert_eq!(ops(&s.resolved, &s.id).last(), Some(&"asset.rename"));
    let events = s.resolved.store.asset_events(&s.id).expect("events");
    assert_eq!(events.last().expect("event").by, None, "nobody's command");
    let after = revision(&s).expect("ticket");
    assert_eq!(after.modified_at, before.modified_at, "never bumps");
    assert_eq!(after.revision, before.revision);
    s.settled();
}

/// A file renamed to an OLDER version's bytes is that asset too: the
/// rename, then the bytes as its next version.
#[test]
fn a_rename_is_found_through_the_version_history() {
    let mut s = Site::new();
    let aid = s.add("a.txt", b"one");
    next_second();
    replace(&mut s.resolved, &s.id, &aid, b"two");
    s.rm("a.txt");
    s.write("old.txt", b"one");
    let out = sync_clean(&s.resolved);
    assert_eq!(out.data["imports"][0]["renamed"]["asset"], aid.as_str());
    let asset = s.asset(&aid);
    assert_eq!(asset.filename, "old.txt");
    assert_eq!(asset.sha256, file_hash(b"one"));
    assert_eq!(asset.version, 3);
    s.settled();
}

/// Two files with the missing asset's bytes, or one file two missing assets
/// had: never guessed.
#[test]
fn an_ambiguous_rename_adopts_and_stays_missing() {
    let mut s = Site::new();
    let aid = s.add("a.txt", b"same");
    s.mv("a.txt", "b.txt");
    s.write("c.txt", b"same");
    let out = s.sync();
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    let reason = out.data["conflicts"][0]["reason"].as_str().expect("reason");
    assert!(reason.contains("asset file is missing"), "{reason}");
    assert!(reason.contains("b.txt or c.txt"), "{reason}");
    let names: Vec<String> = s.live().into_iter().map(|a| a.filename).collect();
    assert_eq!(names, ["a.txt", "b.txt", "c.txt"], "both adopted");
    assert_eq!(s.asset(&aid).filename, "a.txt");
    // They are assets now, not candidates.
    assert!(!s.conflict("a.txt").contains("only match"));

    let mut s = Site::new();
    s.add("a.txt", b"same");
    s.add("b.txt", b"same");
    s.mv("a.txt", "c.txt");
    s.rm("b.txt");
    let out = s.sync();
    assert_eq!(out.data["counts"]["conflicts"], 2, "{}", out.markdown);
    assert_eq!(s.live().len(), 3, "c.txt is a new asset");
}

/// Two renames at once, and a file of none of them.
#[test]
fn several_renames_and_an_orphan_in_one_pass() {
    let mut s = Site::new();
    let a = s.add("a.txt", b"aa");
    let b = s.add("b.txt", b"bb");
    s.mv("a.txt", "x.txt");
    s.mv("b.txt", "y.txt");
    s.write("new.txt", b"new");
    sync_clean(&s.resolved);
    assert_eq!(s.asset(&a).filename, "x.txt");
    assert_eq!(s.asset(&b).filename, "y.txt");
    assert_eq!(s.live().len(), 3);
    s.settled();

    // A swap has no orphan: the bytes changed places, the names did not.
    s.mv("x.txt", "t.txt");
    s.mv("y.txt", "x.txt");
    s.mv("t.txt", "y.txt");
    sync_clean(&s.resolved);
    assert_eq!(s.asset(&a).sha256, file_hash(b"bb"));
    assert_eq!(s.asset(&b).sha256, file_hash(b"aa"));
    s.settled();
}

/// A file moved onto a removed asset's name is not free to pair: the name
/// asks first.
#[test]
fn a_rename_onto_a_removed_name_is_the_removed_assets_conflict() {
    let mut s = Site::new();
    let gone = s.add("gone.txt", b"gone");
    ticket::assets::remove_with(&mut s.resolved, &s.id, &gone).expect("remove");
    s.add("a.txt", b"one");
    s.mv("a.txt", "gone.txt");
    let out = s.sync();
    assert_eq!(out.data["counts"]["conflicts"], 2, "{}", out.markdown);
    assert_eq!(s.bytes("gone.txt").as_deref(), Some(&b"one"[..]));
}

#[test]
fn a_hand_rename_can_change_only_the_case() {
    let mut s = Site::new();
    let aid = s.add("shot.txt", b"one");
    s.mv("shot.txt", "Shot.txt");
    sync_clean(&s.resolved);
    assert_eq!(s.asset(&aid).filename, "Shot.txt");
    assert_eq!(s.live().len(), 1);
    assert_eq!(s.files(), ["Shot.txt"]);
    s.settled();
}

/// Every write reconciles its own ticket first: a command sees the rename.
#[test]
fn a_command_imports_the_rename_first() {
    let mut s = Site::new();
    let aid = s.add("a.txt", b"one");
    s.mv("a.txt", "b.txt");
    let out = ticket::assets::update_with(&mut s.resolved, &s.id, &aid, Some(Some("cap")), None)
        .expect("caption");
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let notes = format!("{:?}", out.notes);
    assert!(notes.contains("renamed: "), "{notes}");
    assert!(notes.contains("a.txt → b.txt"), "{notes}");
    assert_eq!(s.asset(&aid).filename, "b.txt");
    s.settled();
}

// --- C1: the file is gone -----------------------------------------------------------

/// Defect 4 and q-xsyca51: gone is a conflict, `--keep-file` the deletion.
#[test]
fn keep_file_accepts_a_deleted_file() {
    let mut s = Site::new();
    let aid = s.add("a.txt", b"one");
    s.rm("a.txt");
    let reason = s.conflict("a.txt");
    for needle in [
        "git checkout -- ",
        "git log --all -- ",
        "ticket sync --keep-file",
        "asset remove",
    ] {
        assert!(reason.contains(needle), "{needle:?} in {reason}");
    }
    let out = s.keep_file(&s.spec("a.txt")).expect("keep-file");
    assert!(!out.needs_attention_code(), "{}", out.markdown);
    assert_eq!(
        out.data["imports"],
        serde_json::json!([{"path": s.rel("a.txt"), "fields": ["removed"]}]),
    );
    assert!(s.asset(&aid).deleted_at.is_some());
    assert_eq!(ops(&s.resolved, &s.id).last(), Some(&"asset.remove"));
    s.settled();
}

/// Defect 3: the refusal comes before the write, and reads as one sentence.
#[test]
fn keep_db_never_invents_a_missing_file() {
    let mut s = Site::new();
    let aid = s.add("a.txt", b"one");
    s.rm("a.txt");
    s.conflict("a.txt");
    s.refuses(
        |s| s.keep_db(&s.spec("a.txt")),
        ErrorKind::Conflict,
        &["git checkout -- ", "git log --all -- "],
    );
    let err = s.keep_db(&s.rel("a.txt")).expect_err("refused");
    assert!(!err.message.contains("  "), "{}", err.message);
    assert!(err.message.contains(&aid), "{}", err.message);
    // `asset remove` is the other way out.
    ticket::assets::remove_with(&mut s.resolved, &s.id, &aid).expect("remove");
    s.settled();
}

/// The bytes may be under the name they were stored with.
#[test]
fn a_renamed_assets_missing_file_names_both_paths() {
    let mut s = Site::new();
    let aid = s.add("a.txt", b"one");
    rename(&mut s.resolved, &s.id, &aid, "b.txt");
    s.rm("b.txt");
    let reason = s.conflict("b.txt");
    assert!(reason.contains(&s.rel("a.txt")), "{reason}");
    assert!(reason.contains(&s.rel("b.txt")), "{reason}");
}

// --- C2: removed, the file kept ----------------------------------------------------

/// A removed asset whose file came back with other bytes.
fn removed_with_a_file(bytes: &[u8]) -> (Site, String) {
    let mut s = Site::new();
    let aid = s.add("a.txt", b"one");
    ticket::assets::remove_with(&mut s.resolved, &s.id, &aid).expect("remove");
    next_second();
    s.write("a.txt", bytes);
    (s, aid)
}

#[test]
fn keep_file_restores_a_removed_asset() {
    let (s, aid) = removed_with_a_file(b"two");
    s.conflict("a.txt");
    let out = s.keep_file(&s.spec("a.txt")).expect("keep-file");
    assert!(!out.needs_attention_code(), "{}", out.markdown);
    let asset = s.asset(&aid);
    assert_eq!(asset.deleted_at, None);
    assert_eq!(asset.sha256, file_hash(b"two"));
    assert_eq!(asset.version, 2);
    s.settled();
}

#[test]
fn keep_db_archives_and_deletes_a_removed_assets_file() {
    let (s, aid) = removed_with_a_file(b"two");
    s.conflict("a.txt");
    let out = s.keep_db(&s.spec("a.txt")).expect("keep-db");
    assert!(!out.needs_attention_code(), "{}", out.markdown);
    let archived = out.data["resolutions"]["kept_db"][0]["archived_to"]
        .as_str()
        .expect("archived")
        .to_string();
    assert_eq!(
        std::fs::read(s.sb.root().join(archived)).expect("archive"),
        b"two"
    );
    assert_eq!(s.bytes("a.txt"), None);
    assert!(s.asset(&aid).deleted_at.is_some());
    s.settled();
}

/// Two removed assets on one name: the file's bytes say whose it is.
#[test]
fn keep_file_restores_the_removed_asset_that_had_the_bytes() {
    let mut s = Site::new();
    let first = s.add("a.txt", b"one");
    ticket::assets::remove_with(&mut s.resolved, &s.id, &first).expect("remove");
    next_second();
    let second = s.add("a.txt", b"two");
    ticket::assets::remove_with(&mut s.resolved, &s.id, &second).expect("remove");
    next_second();
    s.write("a.txt", b"one");
    s.conflict("a.txt");
    s.keep_file(&s.spec("a.txt")).expect("keep-file");
    assert_eq!(s.asset(&first).deleted_at, None);
    assert!(s.asset(&second).deleted_at.is_some());
    s.settled();
}

#[test]
fn keep_file_refuses_under_a_deleted_ticket() {
    let (mut s, _) = removed_with_a_file(b"two");
    ticket::task::delete_with(&mut s.resolved, &s.id, false, true, false, &mut || {
        Ok(String::new())
    })
    .expect("delete");
    let before = s.world();
    let err =
        ticket::sync::resolve::apply_keep_file(&s.resolved, &s.rel("a.txt")).expect_err("refused");
    assert!(err.message.contains("restore it before"), "{}", err.message);
    assert_eq!(s.world(), before);
}

// --- C3: two live assets on one name -----------------------------------------------

/// This clone's `shot.txt` and one another branch's log brings; the file
/// holds `bytes` (`None`: no file).
fn shared_name(bytes: Option<&[u8]>) -> (Site, String, &'static str) {
    const THEIRS: &str = "a-7k2m9xq";
    let mut s = Site::new();
    let mine = s.add("shot.txt", b"mine");
    s.log(&[foreign_add(THEIRS, "shot.txt", b"theirs")]);
    match bytes {
        Some(bytes) => s.write("shot.txt", bytes),
        None => s.rm("shot.txt"),
    }
    (s, mine, THEIRS)
}

#[test]
fn a_shared_name_is_one_conflict_on_its_file() {
    let (s, mine, theirs) = shared_name(Some(b"theirs"));
    let (before, text) = (state(&s.resolved, &s.id), read_log(&s.resolved, &s.id));
    let reason = s.conflict("shot.txt");
    for needle in [
        "two live assets hold this name after a merge",
        mine.as_str(),
        theirs,
        "--keep-file",
        "--keep-db",
    ] {
        assert!(reason.contains(needle), "{needle:?} in {reason}");
    }
    assert!(reason.contains(&format!("is {theirs}'s")), "{reason}");
    assert_eq!(state(&s.resolved, &s.id), before, "nothing applied");
    assert_eq!(read_log(&s.resolved, &s.id), text, "the log is preserved");
    let out = s.sync();
    let commands = &out.data["conflicts"][0]["commands"];
    assert_eq!(
        commands["keep_db"],
        format!("ticket sync --keep-db  {}", s.spec("shot.txt")),
        "{commands}"
    );
}

#[test]
fn keep_file_leaves_the_name_to_the_files_asset() {
    for (bytes, theirs_stay) in [(&b"theirs"[..], true), (b"mine", false)] {
        let (s, mine, theirs) = shared_name(Some(bytes));
        s.conflict("shot.txt");
        let out = s.keep_file(&s.spec("shot.txt")).expect("keep-file");
        assert!(!out.needs_attention_code(), "{}", out.markdown);
        let (kept, gone) = if theirs_stay {
            (theirs, mine.as_str())
        } else {
            (mine.as_str(), theirs)
        };
        assert_eq!(s.asset(kept).deleted_at, None);
        assert_eq!(s.asset(kept).sha256, file_hash(bytes));
        assert_eq!(s.asset(kept).version, 1);
        assert!(s.asset(gone).deleted_at.is_some());
        assert_eq!(s.bytes("shot.txt").as_deref(), Some(bytes));
        // Where the removed bytes are.
        let sha = ticket::hashes::sha8(&s.asset(gone).sha256).to_string();
        let notes = out.data["notes"].to_string();
        assert!(notes.contains(gone), "{notes}");
        assert!(notes.contains(&sha), "{notes}");
        assert!(notes.contains("git log --all -- "), "{notes}");
        s.settled();
    }
}

/// Bytes neither asset had go to the one changed last.
#[test]
fn keep_file_gives_neithers_bytes_to_the_last_changed() {
    let (s, mine, theirs) = shared_name(Some(b"edited by hand"));
    let reason = s.conflict("shot.txt");
    assert!(reason.contains("neither's"), "{reason}");
    s.keep_file(&s.rel("shot.txt")).expect("keep-file");
    // `foreign_add` is stamped in 2030.
    let kept = s.asset(theirs);
    assert_eq!(kept.deleted_at, None);
    assert_eq!(kept.sha256, file_hash(b"edited by hand"));
    assert_eq!(kept.version, 2);
    assert!(s.asset(&mine).deleted_at.is_some());
    s.settled();
}

#[test]
fn keep_db_renames_the_assets_the_file_is_not() {
    let (s, mine, theirs) = shared_name(Some(b"mine"));
    s.conflict("shot.txt");
    let out = s.keep_db(&s.spec("shot.txt")).expect("keep-db");
    assert_eq!(
        out.data["resolutions"]["kept_db"][0]["renamed"],
        serde_json::json!([{"from": "shot.txt", "to": "shot-2.txt", "asset": theirs}]),
    );
    assert_eq!(s.asset(&mine).filename, "shot.txt");
    assert_eq!(s.asset(theirs).filename, "shot-2.txt");
    assert_eq!(s.bytes("shot.txt").as_deref(), Some(&b"mine"[..]));
    // Their bytes were not on disk: the renamed asset's file is missing,
    // until git gives it back.
    let reason = s.conflict("shot-2.txt");
    assert!(reason.contains(&s.rel("shot.txt")), "{reason}");
    s.write("shot-2.txt", b"theirs");
    s.settled();
}

/// The free name steps over what is taken — but a file with the asset's own
/// bytes is its file.
#[test]
fn keep_db_picks_a_free_name() {
    let (s, _, theirs) = shared_name(Some(b"mine"));
    // Adopting anything waits for the log; an unrelated file is in the way.
    s.write("shot-2.txt", b"unrelated");
    s.conflict("shot.txt");
    s.keep_db(&s.spec("shot.txt")).expect("keep-db");
    assert_eq!(s.asset(theirs).filename, "shot-3.txt");
    s.write("shot-3.txt", b"theirs");
    s.sync();
    s.settled();
    assert_eq!(s.live().len(), 3, "shot-2.txt was adopted");
}

/// Cross-branch (b), both kept: the second file is the other asset's.
#[test]
fn a_shared_name_with_both_files_pairs_by_itself() {
    let (s, mine, theirs) = shared_name(Some(b"mine"));
    s.write("shot-theirs.txt", b"theirs");
    let preview = audit_with(&s.resolved, false).expect("audit");
    assert!(
        !preview.markdown.contains("two live assets"),
        "{}",
        preview.markdown
    );
    let out = sync_clean(&s.resolved);
    let line = format!("{} → shot-theirs.txt", s.rel("shot.txt"));
    assert!(out.markdown.contains(&line), "{}", out.markdown);
    assert_eq!(s.asset(&mine).filename, "shot.txt");
    assert_eq!(s.asset(theirs).filename, "shot-theirs.txt");
    assert_eq!(s.live().len(), 2);
    s.settled();
}

/// One file of the shared name, two candidates: no guess.
#[test]
fn a_shared_name_never_guesses_a_pair() {
    let (s, _, theirs) = shared_name(Some(b"mine"));
    s.write("one.txt", b"theirs");
    s.write("two.txt", b"theirs");
    s.conflict("shot.txt");
    assert_eq!(s.live().len(), 1, "nothing is adopted meanwhile");
    s.keep_file(&s.spec("shot.txt")).expect("keep-file");
    assert!(s.asset(theirs).deleted_at.is_some());
    sync_clean(&s.resolved);
    assert_eq!(s.live().len(), 3, "…and now they are assets");
    s.settled();
}

#[test]
fn a_shared_name_without_a_file_refuses_keep_file() {
    let (s, mine, theirs) = shared_name(None);
    let reason = s.conflict("shot.txt");
    assert!(reason.contains("its file is missing"), "{reason}");
    s.refuses(
        |s| s.keep_file(&s.spec("shot.txt")),
        ErrorKind::Conflict,
        &["is missing", "git checkout --ours -- "],
    );
    s.keep_db(&s.spec("shot.txt")).expect("keep-db");
    let names = [s.asset(&mine).filename, s.asset(theirs).filename];
    assert!(names.contains(&"shot.txt".to_string()), "{names:?}");
    assert!(names.contains(&"shot-2.txt".to_string()), "{names:?}");
}

/// Two names at once: each is a record, the log waits for both.
#[test]
fn two_shared_names_are_two_conflicts() {
    let mut s = Site::new();
    let (a, b) = (s.add("a.txt", b"a"), s.add("b.txt", b"b"));
    s.log(&[
        foreign_add("a-7k2m9xa", "a.txt", b"a2"),
        foreign_add("a-7k2m9xb", "b.txt", b"b2"),
    ]);
    let out = s.sync();
    assert_eq!(out.data["counts"]["conflicts"], 2, "{}", out.markdown);
    let out = s.keep_file(&s.spec("a.txt")).expect("the first");
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    assert_eq!(rows(&s.resolved, &s.id).len(), 2, "still held");
    s.conflict("b.txt");
    s.keep_file(&s.spec("b.txt")).expect("the second");
    for (kept, gone) in [(&a, "a-7k2m9xa"), (&b, "a-7k2m9xb")] {
        assert_eq!(s.asset(kept).deleted_at, None);
        assert!(s.asset(gone).deleted_at.is_some());
    }
    s.settled();

    // `<ID>:*` takes both in one run.
    let mut s = Site::new();
    s.add("a.txt", b"a");
    s.add("b.txt", b"b");
    s.log(&[
        foreign_add("a-7k2m9xa", "a.txt", b"a2"),
        foreign_add("a-7k2m9xb", "b.txt", b"b2"),
    ]);
    s.sync();
    s.keep_db(&format!("{}:*", s.id)).expect("both");
    assert_eq!(s.live().len(), 4);
}

/// `asset remove` settles it too, and leaves the survivor's file alone.
#[test]
fn removing_one_of_the_two_settles_a_shared_name() {
    // The file is theirs: it stays.
    let (mut s, mine, theirs) = shared_name(Some(b"theirs"));
    ticket::assets::remove_with(&mut s.resolved, &s.id, &mine).expect("remove mine");
    assert_eq!(s.bytes("shot.txt").as_deref(), Some(&b"theirs"[..]));
    assert_eq!(s.live().len(), 1);
    assert_eq!(s.live()[0].id, theirs);
    sync_clean(&s.resolved);
    s.settled();

    // The file is the removed one's: it goes, and theirs comes from git.
    let (mut s, mine, theirs) = shared_name(Some(b"mine"));
    ticket::assets::remove_with(&mut s.resolved, &s.id, &mine).expect("remove mine");
    assert_eq!(s.bytes("shot.txt"), None);
    s.conflict("shot.txt");
    s.write("shot.txt", b"theirs");
    sync_clean(&s.resolved);
    assert_eq!(s.live()[0].id, theirs);
    s.settled();
}

/// A write meanwhile keeps the log as it is, and says so on the asset.
#[test]
fn a_write_beside_a_shared_name_warns_and_preserves_the_log() {
    let (mut s, mine, _) = shared_name(Some(b"mine"));
    let text = read_log(&s.resolved, &s.id);
    let out = ticket::assets::update_with(&mut s.resolved, &s.id, &mine, Some(Some("cap")), None)
        .expect("caption");
    assert!(
        out.warnings.iter().any(|w| w.contains("assets/shot.txt")),
        "{:?}",
        out.warnings
    );
    assert_eq!(read_log(&s.resolved, &s.id), text);
    s.keep_file(&s.spec("shot.txt")).expect("keep-file");
    assert_eq!(s.asset(&mine).caption.as_deref(), Some("cap"));
    s.settled();
}

/// Their removal of the shared name arrives: no conflict was ever needed.
#[test]
fn a_shared_name_the_other_side_gave_up_replays() {
    let (s, mine, theirs) = shared_name(Some(b"mine"));
    s.conflict("shot.txt");
    s.log(&[foreign("2030-01-02T00:00:00Z", theirs, Op::Remove)]);
    sync_clean(&s.resolved);
    assert_eq!(s.asset(&mine).deleted_at, None);
    assert!(s.asset(theirs).deleted_at.is_some());
    s.settled();
}

// --- C4 and the guards --------------------------------------------------------------

const MARKED: &[u8] = b"one\n<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> branch\n";
const POINTER: &[u8] = b"version https://git-lfs.github.com/spec/v1\noid sha256:4d7a\nsize 12345\n";

#[test]
fn markers_in_a_text_asset_wait_for_a_human() {
    let mut s = Site::new();
    let aid = s.add("notes.md", b"one\n");
    s.write("notes.md", MARKED);
    let reason = s.conflict("notes.md");
    assert!(reason.contains("conflict markers"), "{reason}");
    assert_eq!(s.asset(&aid).version, 1, "never imported");
    s.refuses(
        |s| s.keep_db(&s.spec("notes.md")),
        ErrorKind::Conflict,
        &["git checkout --ours -- ", "--theirs"],
    );
    // As it is, on demand.
    s.keep_file(&s.spec("notes.md")).expect("keep-file");
    assert_eq!(s.asset(&aid).sha256, file_hash(MARKED));
    assert_eq!(s.asset(&aid).version, 2);
    s.settled();
    // …and it stays the asset's own bytes from then on.
    ticket::assets::update_with(&mut s.resolved, &s.id, &aid, Some(Some("cap")), None)
        .expect("caption");
    s.settled();
}

#[test]
fn markers_in_an_orphan_are_never_adopted() {
    let mut s = Site::new();
    s.add("a.txt", b"one");
    s.write("notes.md", MARKED);
    s.conflict("notes.md");
    assert_eq!(s.live().len(), 1);
    s.refuses(
        |s| s.keep_db(&s.spec("notes.md")),
        ErrorKind::Conflict,
        &["not registered"],
    );
    s.keep_file(&s.spec("notes.md")).expect("keep-file");
    assert_eq!(s.live().len(), 2);
    s.settled();
}

/// Markers mean text: a binary that contains the bytes is a binary.
#[test]
fn markers_in_a_binary_are_bytes() {
    let mut s = Site::new();
    let aid = s.add("a.bin", b"one");
    let bytes = [&b"\x00\n"[..], MARKED].concat();
    s.write("a.bin", &bytes);
    sync_clean(&s.resolved);
    assert_eq!(s.asset(&aid).sha256, file_hash(&bytes));
    s.settled();
}

/// AC 6: a git-lfs pointer is nobody's bytes, whatever it is in the way of.
#[test]
fn a_git_lfs_pointer_is_never_imported() {
    // A live asset's file.
    let mut s = Site::new();
    let aid = s.add("a.png", b"one");
    s.write("a.png", POINTER);
    assert!(s.conflict("a.png").contains("run git lfs pull"));
    assert_eq!(s.asset(&aid).version, 1);
    for keep in [Site::keep_file, Site::keep_db] {
        s.refuses(
            |s| keep(s, &s.spec("a.png")),
            ErrorKind::Conflict,
            &["run git lfs pull"],
        );
    }
    s.write("a.png", b"one");
    s.settled();

    // An orphan, in an adopted ticket too.
    let s = Site::new();
    s.write("a.png", POINTER);
    assert!(s.conflict("a.png").contains("run git lfs pull"));
    assert!(s.live().is_empty());

    // Not a rename's other half.
    let mut s = Site::new();
    let aid = s.add("a.png", POINTER);
    sync_clean(&s.resolved);
    s.mv("a.png", "b.png");
    let out = s.sync();
    assert_eq!(out.data["counts"]["conflicts"], 2, "{}", out.markdown);
    assert_eq!(s.asset(&aid).filename, "a.png");

    // A shared name's file.
    let (s, _, _) = shared_name(Some(POINTER));
    assert!(s.conflict("shot.txt").contains("run git lfs pull"));
    s.refuses(
        |s| s.keep_file(&s.spec("shot.txt")),
        ErrorKind::Conflict,
        &["run git lfs pull"],
    );

    // A removed asset's file: archived, never restored.
    let (s, aid) = removed_with_a_file(POINTER);
    assert!(s.conflict("a.txt").contains("run git lfs pull"));
    s.refuses(
        |s| s.keep_file(&s.spec("a.txt")),
        ErrorKind::Conflict,
        &["run git lfs pull"],
    );
    s.keep_db(&s.spec("a.txt")).expect("keep-db");
    assert!(s.asset(&aid).deleted_at.is_some());
    assert_eq!(s.bytes("a.txt"), None);
    s.settled();
}

/// Longer than a pointer can be, or text that only mentions one.
#[test]
fn a_long_or_quoted_pointer_is_bytes() {
    let s = Site::new();
    s.write("long.txt", &[POINTER, &[b'x'; 1024]].concat());
    s.write("quoted.txt", &[b"see ", POINTER].concat());
    sync_clean(&s.resolved);
    assert_eq!(s.live().len(), 2);
    s.settled();
}

/// A fresh clone of an lfs repository: the ticket arrives, its asset waits.
#[test]
fn adoption_holds_a_pointer_back() {
    let mut s = Site::new();
    let aid = s.add("a.png", b"one");
    sync_clean(&s.resolved);
    s.write("a.png", POINTER);
    s.write("b.png", POINTER);
    let dir = rel_dir(&s.resolved, &s.id);
    let other = Sandbox::new();
    let resolved = other.resolved();
    common::copy_tree(&s.resolved.root.join(&dir), &resolved.root.join(&dir));
    let out = sync_with(&resolved, false, false, false).expect("adopt");
    assert_eq!(out.data["adoptions"].as_array().expect("adopted").len(), 1);
    assert_eq!(out.data["counts"]["conflicts"], 2, "{}", out.markdown);
    let live = resolved.store.list_assets(&s.id, false).expect("live");
    assert_eq!(live.len(), 1, "{live:?}");
    assert_eq!(live[0].id, aid);
    assert_eq!(live[0].sha256, file_hash(b"one"), "the log's bytes");
    common::assert_fts_consistent(&resolved.store);
}

// --- counts --------------------------------------------------------------------------

/// Defect 6, AC 5: one record, one count.
#[test]
fn conflict_counts_are_the_number_of_records() {
    let mut s = Site::new();
    s.add("a.txt", b"one");
    s.add("b.md", b"two\n");
    let gone = s.add("c.txt", b"three");
    ticket::assets::remove_with(&mut s.resolved, &s.id, &gone).expect("remove");
    let dir = s.resolved.root.join(rel_dir(&s.resolved, &s.id));
    s.rm("a.txt");
    let mut expected = 1;
    let check = |s: &Site, expected: usize| {
        let out = s.sync();
        let records = out.data["conflicts"].as_array().expect("conflicts").len();
        assert_eq!(records, expected, "{}", out.markdown);
        assert_eq!(out.data["counts"]["conflicts"], expected);
        let lines = out.markdown.matches("  conflict: ").count();
        assert_eq!(lines, expected, "{}", out.markdown);
        assert_eq!(out.data["counts"]["clean"], 0);
        let preview = audit_with(&s.resolved, false).expect("audit");
        assert_eq!(preview.data["counts"], out.data["counts"]);
    };
    check(&s, expected);
    s.write("b.md", MARKED);
    expected += 1;
    check(&s, expected);
    s.write("c.txt", b"other");
    expected += 1;
    check(&s, expected);
    s.write("d.png", POINTER);
    expected += 1;
    check(&s, expected);
    std::fs::write(dir.join("ticket.md"), b"not frontmatter").expect("hand edit");
    expected += 1;
    check(&s, expected);
    std::fs::remove_file(dir.join("spec.md")).expect("rm spec.md");
    expected += 1;
    check(&s, expected);
}

/// The second path of a run refuses: the first is not applied either.
#[test]
fn one_refused_path_holds_the_whole_run() {
    let mut s = Site::new();
    let aid = s.add("a.txt", b"one");
    s.add("b.txt", b"two");
    ticket::assets::remove_with(&mut s.resolved, &s.id, &aid).expect("remove");
    s.write("a.txt", b"other");
    s.rm("b.txt");
    s.sync();
    // a.txt could be discarded; b.txt has nothing to keep.
    s.refuses(
        |s| s.keep_db(&format!("{}:*", s.id)),
        ErrorKind::Conflict,
        &["is live"],
    );
}

#[test]
fn a_path_that_is_no_conflict_is_not_found() {
    let mut s = Site::new();
    s.add("a.txt", b"one");
    sync_clean(&s.resolved);
    for keep in [Site::keep_file, Site::keep_db] {
        s.refuses(
            |s| keep(s, &s.spec("a.txt")),
            ErrorKind::NotFound,
            &["no current conflict matches"],
        );
    }
}
