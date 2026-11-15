//! TCK-0132: links, themes and tombstones round-trip through the mirror.
//!
//! - `blocks:`/`related:` import as a 3-way set merge against the
//!   generated baseline (`mirror_lines`): a one-sided `related` edit lands
//!   on both endpoints, a stale file never reverts a DB-side add, a cycle
//!   applies with a note, bad ids conflict before anything applies, a
//!   tombstoned target (and parent) is accepted;
//! - the theme registry mirrors to `<task_dir>/_themes/<slug>.toml`: every
//!   op writes or removes its file, hand edits import, both-changed is a
//!   conflict with both resolutions, the upgrade writes the directory
//!   quietly once;
//! - a fresh clone adopts custom themes, links among new directories and
//!   tombstones; an id purged in `_purged.log` is never adopted silently;
//! - two real git clones: purges propagate (and meet local drift as a
//!   conflict), restores propagate, theme adds on both sides merge, a
//!   deletion propagates without regeneration (and against a DB-side
//!   change is a conflict), a theme deletion plus retarget lands in one
//!   pass, and different link edits merge cleanly.

use crate::common;
use common::{commit_all, copy_tree, git, new_ticket, pull, Sandbox, TwoClones};

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ticket::model::TicketStatus;
use ticket::project::resolution::ResolvedProject;
use ticket::store::{LinkKind, NewTheme, ThemePatch};
use ticket::sync::{sync_full, sync_with};
use ticket::task::{delete_with, link_with, new_with, restore_with, update_with, LinkAction};

// --- harness -----------------------------------------------------------------------

fn dir_of(resolved: &ResolvedProject, id: &str) -> PathBuf {
    let rel = ticket::mirror::locate_ticket(resolved, id)
        .unwrap()
        .rel_dir
        .expect("dir");
    resolved.root.join(rel)
}

fn read_md(resolved: &ResolvedProject, id: &str) -> String {
    std::fs::read_to_string(dir_of(resolved, id).join("ticket.md")).unwrap()
}

/// Replace the frontmatter line `key: …` of a ticket.md (it must exist).
fn set_line(resolved: &ResolvedProject, id: &str, key: &str, value: &str) {
    let path = dir_of(resolved, id).join("ticket.md");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut found = false;
    let edited: Vec<String> = text
        .lines()
        .map(|line| {
            if !found && (line == format!("{key}:") || line.starts_with(&format!("{key}: "))) {
                found = true;
                if value.is_empty() {
                    format!("{key}:")
                } else {
                    format!("{key}: {value}")
                }
            } else {
                line.to_string()
            }
        })
        .collect();
    assert!(found, "no {key}: line in {text}");
    std::fs::write(&path, edited.join("\n") + "\n").unwrap();
}

fn sync(resolved: &ResolvedProject) -> ticket::envelope::Output {
    sync_with(resolved, false, false, false).expect("sync")
}

fn assert_clean(out: &ticket::envelope::Output) {
    assert_eq!(out.data["counts"]["conflicts"], 0, "{}", out.markdown);
    assert!(!out.needs_attention_code(), "{}", out.markdown);
}

fn imported_fields(out: &ticket::envelope::Output) -> Vec<String> {
    out.data["imports"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|note| note["fields"].as_array().unwrap().clone())
        .map(|field| field.as_str().unwrap().to_string())
        .collect()
}

fn set(ids: &[String]) -> BTreeSet<String> {
    ids.iter().cloned().collect()
}

fn theme_path(resolved: &ResolvedProject, slug: &str) -> PathBuf {
    resolved
        .task_dir
        .join("_themes")
        .join(format!("{slug}.toml"))
}

fn add_theme(resolved: &ResolvedProject, name: &str, slug: &str) {
    let out = ticket::theme::add_with(
        resolved,
        NewTheme {
            name: name.to_string(),
            slug: Some(slug.to_string()),
            description: None,
            color: Some("#112233".to_string()),
        },
    )
    .expect("theme add");
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

fn status(dir: &Path) -> String {
    git(dir, &["status", "--porcelain"])
}

// --- the set merge -----------------------------------------------------------------

#[test]
fn the_link_set_merge_truth_table() {
    let s = |ids: &[&str]| -> BTreeSet<String> { ids.iter().map(|id| id.to_string()).collect() };
    let diff = |f: &[&str], b: &[&str], d: &[&str]| {
        ticket::mirror::import::link_set_diff(&s(f), &s(b), &s(d))
    };
    let none: Vec<String> = Vec::new();
    let one = |id: &str| vec![id.to_string()];
    // F == B: no intent, whatever D did.
    assert_eq!(diff(&["X"], &["X"], &[]), (none.clone(), none.clone()));
    assert_eq!(diff(&[], &[], &["X"]), (none.clone(), none.clone()));
    // A file add applies; idempotent when D already has it.
    assert_eq!(diff(&["X"], &[], &[]), (one("X"), none.clone()));
    assert_eq!(diff(&["X"], &[], &["X"]), (none.clone(), none.clone()));
    // A file removal applies; a no-op when D already lost it.
    assert_eq!(diff(&[], &["X"], &["X"]), (none.clone(), one("X")));
    assert_eq!(diff(&[], &["X"], &[]), (none.clone(), none.clone()));
    // No baseline → B := D: the file wins on every difference.
    assert_eq!(diff(&["X"], &["Y"], &["Y"]), (one("X"), one("Y")));
    // Mixed: DB-side Z survives, the file's add and removal apply.
    assert_eq!(
        diff(&["A", "C"], &["A", "B"], &["A", "B", "Z"]),
        (one("C"), one("B"))
    );
}

// --- link import, one project ------------------------------------------------------

#[test]
fn a_one_sided_related_edit_lands_on_both_endpoints_without_ping_pong() {
    let sb = Sandbox::new();
    let mut r = sb.resolved();
    let a = new_ticket(&mut r, "Alpha");
    let b = new_ticket(&mut r, "Beta");
    set_line(&r, &a, "related", &format!("[{b}]"));
    let out = sync(&r);
    assert_clean(&out);
    assert_eq!(imported_fields(&out), vec!["related"], "{}", out.markdown);
    assert_eq!(r.store.ticket_links(&a).unwrap().related, vec![b.clone()]);
    assert!(
        read_md(&r, &b).contains(&format!("related: [{a}]")),
        "the other endpoint"
    );
    let a_bytes = read_md(&r, &a);
    let b_bytes = read_md(&r, &b);
    let again = sync(&r);
    assert_clean(&again);
    assert!(
        again.data["imports"].as_array().unwrap().is_empty(),
        "{}",
        again.markdown
    );
    assert_eq!(
        (read_md(&r, &a), read_md(&r, &b)),
        (a_bytes, b_bytes),
        "no ping-pong"
    );

    // Removing it on the OTHER side removes the edge; both files follow.
    // (TCK-0134: with a title edit — `related: []` alone would be the
    // byte-exact earlier generation of Beta's file, a regressed revert.)
    set_line(&r, &b, "related", "[]");
    set_line(&r, &b, "title", "Beta again");
    assert_clean(&sync(&r));
    assert!(r.store.ticket_links(&a).unwrap().related.is_empty());
    assert!(read_md(&r, &a).contains("related: []"));

    // The single-op import pass does the same (a mutation imports first).
    set_line(&r, &a, "blocks", &format!("[{b}]"));
    update_with(&mut r, &a, "{\"release\": 3}".as_bytes()).expect("update");
    assert_eq!(r.store.ticket_links(&a).unwrap().blocks, vec![b.clone()]);
    assert!(read_md(&r, &a).contains(&format!("blocks: [{b}]")));
    sb.assert_fts_consistent();
}

#[test]
fn a_stale_file_never_reverts_a_db_side_link_add() {
    let sb = Sandbox::new();
    let mut r = sb.resolved();
    let a = new_ticket(&mut r, "Alpha");
    let b = new_ticket(&mut r, "Beta");
    let c = new_ticket(&mut r, "Gamma");
    // A hand edit of A's title (the file still says `blocks: []`) …
    set_line(&r, &a, "title", "Alpha renamed");
    // … while a foreign write adds A blocks B with no regeneration.
    r.store
        .link_add(&a, LinkKind::Blocks, &b)
        .expect("db-side add");
    // And the file adds A blocks C.
    set_line(&r, &a, "blocks", &format!("[{c}]"));
    let out = sync(&r);
    assert_clean(&out);
    let links = r.store.ticket_links(&a).unwrap();
    assert_eq!(
        set(&links.blocks),
        set(&[b.clone(), c.clone()]),
        "the DB add survives"
    );
    let ticket = r.store.get_ticket(&a).unwrap().unwrap();
    assert_eq!(ticket.title, "Alpha renamed");
    let md = read_md(&r, &a);
    let mut both = [b, c];
    both.sort();
    assert!(
        md.contains(&format!("blocks: [{}, {}]", both[0], both[1])),
        "{md}"
    );
    sb.assert_fts_consistent();
}

#[test]
fn an_imported_edge_closing_a_blocks_cycle_applies_with_the_cycle_note() {
    let sb = Sandbox::new();
    let mut r = sb.resolved();
    let a = new_ticket(&mut r, "Alpha");
    let b = new_ticket(&mut r, "Beta");
    link_with(&mut r, &a, LinkAction::Add, LinkKind::Blocks, &b).expect("link");
    set_line(&r, &b, "blocks", &format!("[{a}]"));
    let out = sync(&r);
    assert_clean(&out);
    assert!(
        out.markdown.contains("blocks changed (cycle: "),
        "{}",
        out.markdown
    );
    assert!(out.markdown.contains(" → "), "{}", out.markdown);
    assert_eq!(r.store.ticket_links(&b).unwrap().blocks, vec![a.clone()]);
    assert!(out.data["imports"][0]["cycles"].is_array(), "{}", out.data);
    sb.assert_fts_consistent();
}

#[test]
fn bad_link_targets_conflict_before_anything_applies() {
    let sb = Sandbox::new();
    let mut r = sb.resolved();
    let a = new_ticket(&mut r, "Alpha");
    for (key, bad, needle) in [
        (
            "blocks",
            "TCK-zzzz".to_string(),
            "blocks: TCK-zzzz cannot be imported",
        ),
        (
            "related",
            "ZZZ-k3v9".to_string(),
            "related: ZZZ-k3v9 cannot be imported",
        ),
        ("blocks", a.clone(), "cannot be imported"),
    ] {
        let before_title = r.store.get_ticket(&a).unwrap().unwrap().title;
        set_line(&r, &a, "title", "Should not apply");
        set_line(&r, &a, key, &format!("[{bad}]"));
        let bytes = read_md(&r, &a);
        let out = sync(&r);
        assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
        assert!(out.markdown.contains(needle), "{needle}: {}", out.markdown);
        assert_eq!(read_md(&r, &a), bytes, "file preserved");
        assert_eq!(r.store.get_ticket(&a).unwrap().unwrap().title, before_title);
        // --keep-db discards the edit.
        let path = format!(
            "{}/ticket.md",
            dir_of(&r, &a).strip_prefix(&r.root).unwrap().display()
        );
        let out = sync_full(&r, None, Some(&path), false, false, false, false).expect("keep-db");
        assert_clean(&out);
    }
    sb.assert_fts_consistent();
}

#[test]
fn a_tombstoned_target_and_parent_are_accepted_on_import() {
    let sb = Sandbox::new();
    let mut r = sb.resolved();
    let a = new_ticket(&mut r, "Alpha");
    let dead = new_ticket(&mut r, "Dead");
    delete_with(
        &mut r,
        &dead,
        false,
        false,
        false,
        &mut || Ok(String::new()),
    )
    .expect("delete");
    set_line(&r, &a, "blocks", &format!("[{dead}]"));
    set_line(&r, &a, "parent", &dead);
    let out = sync(&r);
    assert_clean(&out);
    let links = r.store.ticket_links(&a).unwrap();
    assert_eq!(links.blocks, vec![dead.clone()]);
    assert_eq!(links.parent.as_deref(), Some(dead.as_str()));
    // `link add` stays strict.
    assert!(link_with(&mut r, &a, LinkAction::Add, LinkKind::Related, &dead).is_err());
    sb.assert_fts_consistent();
}

// --- themes, one project -----------------------------------------------------------

#[test]
fn the_upgrade_writes_every_theme_file_quietly_once() {
    let sb = Sandbox::new();
    let mut r = sb.resolved();
    new_ticket(&mut r, "Alpha");
    assert!(
        !r.task_dir.join("_themes").exists(),
        "no directory before the first sync"
    );
    let out = sync(&r);
    assert_clean(&out);
    assert!(
        out.data["imports"].as_array().unwrap().is_empty(),
        "{}",
        out.markdown
    );
    let files: Vec<String> = std::fs::read_dir(r.task_dir.join("_themes"))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files.len(), 9, "{files:?}");
    let core = std::fs::read_to_string(theme_path(&r, "core")).unwrap();
    assert_eq!(
        core,
        "# generated by ticket; theme core — hand edits import (SPEC §4.5)\nname = \"Core\"\n"
    );
    let again = sync(&r);
    assert_clean(&again);
    assert_eq!(
        std::fs::read_to_string(theme_path(&r, "core")).unwrap(),
        core
    );
    sb.assert_fts_consistent();
}

#[test]
fn theme_ops_write_and_remove_their_files_and_hand_edits_import() {
    let sb = Sandbox::new();
    let r = sb.resolved();
    add_theme(&r, "Custom", "custom");
    let path = theme_path(&r, "custom");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("name = \"Custom\"\ncolor = \"#112233\"\n"),
        "{text}"
    );
    ticket::theme::rename_with(
        &r,
        "custom",
        ThemePatch {
            name: Some("Bespoke".into()),
            description: Some(Some("made to measure".into())),
            color: None,
        },
    )
    .expect("rename");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("name = \"Bespoke\""), "{text}");
    assert!(text.contains("description = \"made to measure\""), "{text}");

    // A hand edit imports through sync (and the file is canonicalized).
    std::fs::write(&path, text.replace("#112233", "#ABCDEF")).unwrap();
    let out = sync(&r);
    assert_clean(&out);
    assert!(
        out.markdown.contains("_themes/custom.toml · color changed"),
        "{}",
        out.markdown
    );
    assert_eq!(
        r.store
            .get_theme("custom")
            .unwrap()
            .unwrap()
            .color
            .as_deref(),
        Some("#abcdef")
    );
    assert!(std::fs::read_to_string(&path).unwrap().contains("#abcdef"));

    // A hand edit imports before a theme op too (import before write).
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("made to measure", "tailored")).unwrap();
    ticket::theme::rename_with(
        &r,
        "custom",
        ThemePatch {
            name: Some("Bespoke 2".into()),
            description: None,
            color: None,
        },
    )
    .expect("rename");
    let theme = r.store.get_theme("custom").unwrap().unwrap();
    assert_eq!(theme.description.as_deref(), Some("tailored"));
    assert_eq!(theme.name, "Bespoke 2");

    ticket::theme::delete_with(&r, "custom").expect("delete");
    assert!(!path.exists(), "the file goes with the theme");
    assert_clean(&sync(&r));
    assert!(
        r.store.get_theme("custom").unwrap().is_none(),
        "never regenerated"
    );

    // A new file is an add; an invalid one is a conflict.
    std::fs::write(theme_path(&r, "dropped-in"), "name = \"Dropped in\"\n").unwrap();
    std::fs::write(theme_path(&r, "Bad_Name"), "name = \"Bad\"\n").unwrap();
    std::fs::write(theme_path(&r, "broken"), "name = \"B\"\nicon = \"x\"\n").unwrap();
    let out = sync(&r);
    assert_eq!(out.data["counts"]["conflicts"], 2, "{}", out.markdown);
    assert!(
        out.markdown.contains("_themes/dropped-in.toml · added"),
        "{}",
        out.markdown
    );
    assert!(r.store.get_theme("dropped-in").unwrap().is_some());
    sb.assert_fts_consistent();
}

#[test]
fn both_sides_changing_a_theme_is_a_conflict_with_both_resolutions() {
    let sb = Sandbox::new();
    let r = sb.resolved();
    add_theme(&r, "Custom", "custom");
    let path = theme_path(&r, "custom");
    let rel = path
        .strip_prefix(&r.root)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let conflicted = |file_color: &str, db_color: &str| {
        let text = std::fs::read_to_string(&path).unwrap();
        let now = r.store.get_theme("custom").unwrap().unwrap().color.unwrap();
        std::fs::write(&path, text.replace(&now, file_color)).unwrap();
        // A database-side change the file never saw (a foreign write).
        r.store
            .theme_rename(
                "custom",
                &ThemePatch {
                    name: None,
                    description: None,
                    color: Some(Some(db_color.into())),
                },
            )
            .expect("db-side rename");
        let out = sync(&r);
        assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
        assert!(
            out.markdown
                .contains("both sides changed the theme's color"),
            "{}",
            out.markdown
        );
        assert!(
            out.markdown.contains(&format!("--keep-file {rel}")),
            "{}",
            out.markdown
        );
    };
    conflicted("#445566", "#778899");
    let out = sync_full(&r, None, Some(&rel), false, false, false, false).expect("keep-db");
    assert_clean(&out);
    assert!(out.markdown.contains("lost+found"), "{}", out.markdown);
    assert!(std::fs::read_to_string(&path).unwrap().contains("#778899"));

    conflicted("#445566", "#000001");
    let out = sync_full(&r, Some(&rel), None, false, false, false, false).expect("keep-file");
    assert_clean(&out);
    assert_eq!(
        r.store
            .get_theme("custom")
            .unwrap()
            .unwrap()
            .color
            .as_deref(),
        Some("#445566")
    );
    sb.assert_fts_consistent();
}

// --- adoption (a fresh clone, no git) ------------------------------------------------

#[test]
fn a_fresh_clone_adopts_custom_themes_links_and_tombstones() {
    let a_sb = Sandbox::new();
    let mut a = a_sb.resolved();
    add_theme(&a, "Custom", "custom");
    // A seeded default deleted on A must not come back on the clone.
    ticket::theme::delete_with(&a, "quality").expect("delete default");
    let x = new_with(&mut a, "Xray", TicketStatus::Todo, Some("custom"), None)
        .unwrap()
        .data["id"]
        .as_str()
        .unwrap()
        .to_string();
    let y = new_ticket(&mut a, "Yankee");
    let z = new_ticket(&mut a, "Zulu");
    link_with(&mut a, &x, LinkAction::Add, LinkKind::Blocks, &y).unwrap();
    link_with(&mut a, &z, LinkAction::Add, LinkKind::Related, &x).unwrap();
    link_with(&mut a, &y, LinkAction::Add, LinkKind::Parent, &z).unwrap();
    delete_with(&mut a, &z, false, false, false, &mut || Ok(String::new())).unwrap();
    assert_clean(&sync(&a));

    // Its own world: one shortcode binds one path per registry.
    let b_sb = Sandbox::new();
    let b = b_sb.resolved();
    copy_tree(&a.task_dir, &b.task_dir);
    let out = sync(&b);
    assert_clean(&out);
    assert_eq!(
        out.data["adoptions"].as_array().unwrap().len(),
        3,
        "{}",
        out.markdown
    );
    let custom = b
        .store
        .get_theme("custom")
        .unwrap()
        .expect("custom theme adopted");
    assert_eq!(custom.color.as_deref(), Some("#112233"));
    assert!(
        b.store.get_theme("quality").unwrap().is_none(),
        "the directory wins"
    );
    assert_eq!(
        b.store.get_ticket(&x).unwrap().unwrap().theme.as_deref(),
        Some("custom")
    );
    let links = b.store.ticket_links(&x).unwrap();
    assert_eq!(links.blocks, vec![y.clone()]);
    assert_eq!(links.related, vec![z.clone()]);
    assert_eq!(b.store.parent_of(&y).unwrap().as_deref(), Some(z.as_str()));
    let zulu = b.store.get_ticket(&z).unwrap().unwrap();
    assert_eq!(
        zulu.deleted_at,
        a.store.get_ticket(&z).unwrap().unwrap().deleted_at
    );
    assert!(zulu.deleted_at.is_some(), "tombstones never resurrect");
    assert_eq!(
        tree(&a.task_dir),
        tree(&b.task_dir),
        "byte-identical mirrors"
    );
    let again = sync(&b);
    assert_clean(&again);
    assert!(
        again.data["imports"].as_array().unwrap().is_empty(),
        "{}",
        again.markdown
    );
    a_sb.assert_fts_consistent();
    b_sb.assert_fts_consistent();
}

#[test]
fn adopting_a_purged_id_is_a_conflict_until_keep_db_removes_it() {
    let sb = Sandbox::new();
    let mut r = sb.resolved();
    let doomed = new_ticket(&mut r, "Doomed");
    let dir = dir_of(&r, &doomed);
    let stash = sb.world().root().join("stash");
    std::fs::rename(&dir, &stash).unwrap();
    delete_with(
        &mut r,
        &doomed,
        true,
        true,
        false,
        &mut || Ok(String::new()),
    )
    .expect("purge");
    std::fs::rename(&stash, &dir).unwrap();
    let out = sync(&r);
    assert!(out.needs_attention_code(), "{}", out.markdown);
    assert!(out.markdown.contains("purged on "), "{}", out.markdown);
    assert!(
        r.store.get_ticket(&doomed).unwrap().is_none(),
        "never adopted silently"
    );
    let spec = format!("{doomed}:ticket.md");
    let out = sync_full(&r, None, Some(&spec), false, false, false, false).expect("keep-db");
    assert_clean(&out);
    assert!(!dir.exists(), "the stale directory is removed");
    assert!(
        out.markdown.contains("lost+found"),
        "archived first: {}",
        out.markdown
    );
    sb.assert_fts_consistent();
}

/// Every file under `dir` with its bytes (sorted, relative).
fn tree(dir: &Path) -> Vec<(String, String)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                let rel = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                out.push((rel, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

// --- two clones, real git ------------------------------------------------------------

#[test]
fn a_purge_propagates_to_the_other_clone() {
    let mut c = TwoClones::builder()
        .titles(&["Doomed", "Survivor"])
        .seed(|a, ids| {
            link_with(a, &ids[1], LinkAction::Add, LinkKind::Related, &ids[0]).unwrap();
        })
        .build();
    let (doomed, survivor) = (c.ids[0].clone(), c.ids[1].clone());
    delete_with(&mut c.a, &doomed, true, true, false, &mut || {
        Ok(String::new())
    })
    .expect("purge");
    commit_all(&c.a_path, "a: purge");
    assert!(!pull(&c.b_path), "no git conflict");
    let out = sync(&c.b);
    assert_clean(&out);
    assert_eq!(
        out.data["counts"]["missing"], 0,
        "never `missing`: {}",
        out.markdown
    );
    assert!(
        out.markdown
            .contains(&format!("  purged:   1  {doomed} · purged on ")),
        "{}",
        out.markdown
    );
    assert_eq!(out.data["purged"][0]["id"], serde_json::json!(doomed));
    assert!(c.b.store.get_ticket(&doomed).unwrap().is_none());
    assert!(c
        .b
        .store
        .ticket_links(&survivor)
        .unwrap()
        .related
        .is_empty());
    assert_eq!(
        status(&c.b_path),
        "",
        "the survivor's pulled file already matched"
    );
    assert_clean(&sync(&c.b));
    c.assert_fts_consistent();
}

/// The two resolutions of a purge meeting local work (a modify/delete
/// merge keeps B's edited ticket.md).
fn purge_meets_drift() -> (TwoClones, String, String) {
    let mut c = TwoClones::builder().titles(&["Doomed"]).build();
    let doomed = c.ids[0].clone();
    set_line(&c.b, &doomed, "title", "Doomed but edited");
    assert_clean(&sync(&c.b));
    commit_all(&c.b_path, "b: edit");
    delete_with(&mut c.a, &doomed, true, true, false, &mut || {
        Ok(String::new())
    })
    .expect("purge");
    commit_all(&c.a_path, "a: purge");
    assert!(pull(&c.b_path), "modify/delete is a git conflict");
    commit_all(&c.b_path, "b: keep my file");
    let out = sync(&c.b);
    assert!(out.needs_attention_code(), "{}", out.markdown);
    assert!(out.markdown.contains("purged on "), "{}", out.markdown);
    assert!(
        c.b.store.get_ticket(&doomed).unwrap().is_some(),
        "no silent loss"
    );
    let spec = format!("{doomed}:ticket.md");
    (c, doomed, spec)
}

#[test]
fn a_purge_meeting_local_drift_is_a_conflict_keep_db_purges() {
    let (c, doomed, spec) = purge_meets_drift();
    let out = sync_full(&c.b, None, Some(&spec), false, false, false, false).expect("keep-db");
    assert_clean(&out);
    assert!(c.b.store.get_ticket(&doomed).unwrap().is_none());
    assert!(out.markdown.contains("lost+found"), "{}", out.markdown);
    c.assert_fts_consistent();
}

#[test]
fn a_purge_meeting_local_drift_is_a_conflict_keep_file_restores() {
    let (c, doomed, spec) = purge_meets_drift();
    let out = sync_full(&c.b, Some(&spec), None, false, false, false, false).expect("keep-file");
    assert_clean(&out);
    let ticket = c.b.store.get_ticket(&doomed).unwrap().unwrap();
    assert_eq!(ticket.title, "Doomed but edited");
    let log = std::fs::read_to_string(c.b.task_dir.join("_purged.log")).unwrap();
    assert!(log.contains(&format!("restore {doomed} ")), "{log}");
    // The restore propagates: A adopts the directory back.
    commit_all(&c.b_path, "b: restore");
    assert!(!pull(&c.a_path), "union log, no conflict");
    let out = sync(&c.a);
    assert_clean(&out);
    assert_eq!(
        c.a.store.get_ticket(&doomed).unwrap().unwrap().title,
        "Doomed but edited"
    );
    c.assert_fts_consistent();
}

#[test]
fn a_tombstone_and_its_restore_propagate() {
    let mut c = TwoClones::builder().titles(&["Phoenix"]).build();
    let id = c.ids[0].clone();
    delete_with(
        &mut c.a,
        &id,
        false,
        false,
        false,
        &mut || Ok(String::new()),
    )
    .unwrap();
    commit_all(&c.a_path, "a: delete");
    assert!(!pull(&c.b_path));
    assert_clean(&sync(&c.b));
    assert!(c
        .b
        .store
        .get_ticket(&id)
        .unwrap()
        .unwrap()
        .deleted_at
        .is_some());
    assert_eq!(status(&c.b_path), "");
    restore_with(&mut c.a, &id).unwrap();
    commit_all(&c.a_path, "a: restore");
    assert!(!pull(&c.b_path));
    assert_clean(&sync(&c.b));
    assert!(c
        .b
        .store
        .get_ticket(&id)
        .unwrap()
        .unwrap()
        .deleted_at
        .is_none());
    assert_eq!(status(&c.b_path), "");
    c.assert_fts_consistent();
}

#[test]
fn theme_adds_on_both_clones_merge_and_import() {
    let c = TwoClones::builder().titles(&["Seed"]).build();
    add_theme(&c.a, "Ex", "x");
    commit_all(&c.a_path, "a: x");
    add_theme(&c.b, "Why", "y");
    commit_all(&c.b_path, "b: y");
    assert!(!pull(&c.b_path), "different files, no conflict");
    assert_clean(&sync(&c.b));
    assert!(!pull(&c.a_path));
    assert_clean(&sync(&c.a));
    for side in [&c.a, &c.b] {
        assert!(side.store.get_theme("x").unwrap().is_some());
        assert!(side.store.get_theme("y").unwrap().is_some());
    }
    assert_eq!(status(&c.a_path), "");
    assert_eq!(status(&c.b_path), "");
    c.assert_fts_consistent();
}

#[test]
fn a_theme_deletion_propagates_without_regeneration() {
    let c = TwoClones::builder()
        .titles(&["Seed"])
        .seed(|a, _| add_theme(a, "Ex", "x"))
        .build();
    ticket::theme::delete_with(&c.a, "x").expect("delete");
    commit_all(&c.a_path, "a: delete x");
    assert!(!pull(&c.b_path));
    let out = sync(&c.b);
    assert_clean(&out);
    assert!(
        out.markdown.contains("_themes/x.toml · removed"),
        "{}",
        out.markdown
    );
    assert!(c.b.store.get_theme("x").unwrap().is_none());
    assert!(!theme_path(&c.b, "x").exists(), "never regenerated");
    assert_eq!(status(&c.b_path), "");
    c.assert_fts_consistent();
}

#[test]
fn a_theme_deletion_against_a_db_side_change_is_a_conflict() {
    let c = TwoClones::builder()
        .titles(&["Seed"])
        .seed(|a, _| add_theme(a, "Ex", "x"))
        .build();
    ticket::theme::delete_with(&c.a, "x").expect("delete");
    commit_all(&c.a_path, "a: delete x");
    // B's database changed the theme without its file (a foreign write).
    c.b.store
        .theme_rename(
            "x",
            &ThemePatch {
                name: Some("Ex prime".into()),
                description: None,
                color: None,
            },
        )
        .unwrap();
    assert!(!pull(&c.b_path));
    let out = sync(&c.b);
    assert_eq!(out.data["counts"]["conflicts"], 1, "{}", out.markdown);
    assert!(
        out.markdown
            .contains("deleted in another clone but changed here"),
        "{}",
        out.markdown
    );
    let rel = theme_path(&c.b, "x")
        .strip_prefix(&c.b.root)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    // keep-db rewrites the file (the theme stays).
    let out = sync_full(&c.b, None, Some(&rel), false, false, false, false).expect("keep-db");
    assert_clean(&out);
    assert!(theme_path(&c.b, "x").exists());
    assert_eq!(c.b.store.get_theme("x").unwrap().unwrap().name, "Ex prime");
    c.assert_fts_consistent();
}

#[test]
fn a_theme_deletion_with_a_retarget_lands_in_one_pass() {
    let mut c = TwoClones::builder()
        .titles(&["Themed"])
        .seed(|a, ids| {
            add_theme(a, "Ex", "x");
            update_with(a, &ids[0], "{\"theme\": \"x\"}".as_bytes()).unwrap();
        })
        .build();
    let id = c.ids[0].clone();
    update_with(&mut c.a, &id, "{\"theme\": \"core\"}".as_bytes()).unwrap();
    ticket::theme::delete_with(&c.a, "x").expect("delete");
    commit_all(&c.a_path, "a: retarget + delete");
    assert!(!pull(&c.b_path));
    let out = sync(&c.b);
    assert_clean(&out);
    assert_eq!(
        c.b.store.get_ticket(&id).unwrap().unwrap().theme.as_deref(),
        Some("core")
    );
    assert!(c.b.store.get_theme("x").unwrap().is_none());
    assert_eq!(status(&c.b_path), "");
    c.assert_fts_consistent();
}

#[test]
fn different_link_edits_on_two_clones_merge_cleanly() {
    let mut c = TwoClones::builder()
        .titles(&["One", "Two", "Three"])
        .build();
    let (one, two, three) = (c.ids[0].clone(), c.ids[1].clone(), c.ids[2].clone());
    link_with(&mut c.a, &one, LinkAction::Add, LinkKind::Blocks, &two).unwrap();
    commit_all(&c.a_path, "a: blocks");
    link_with(&mut c.b, &one, LinkAction::Add, LinkKind::Related, &three).unwrap();
    commit_all(&c.b_path, "b: related");
    assert!(!pull(&c.b_path), "different groups merge with plain git");
    assert_clean(&sync(&c.b));
    commit_all(&c.b_path, "b: merged");
    assert!(!pull(&c.a_path));
    assert_clean(&sync(&c.a));
    for side in [&c.a, &c.b] {
        let links = side.store.ticket_links(&one).unwrap();
        assert_eq!(links.blocks, vec![two.clone()]);
        assert_eq!(links.related, vec![three.clone()]);
    }
    assert_eq!(status(&c.a_path), "");
    assert_eq!(status(&c.b_path), "");
    assert_eq!(tree(&c.a.task_dir), tree(&c.b.task_dir));
    c.assert_fts_consistent();
}
