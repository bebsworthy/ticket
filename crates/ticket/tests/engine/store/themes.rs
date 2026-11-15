//! TCK-0008 store-level theme tests (the ticket spec's Tests section):
//! the slug derivation table (unicode folds, punctuation, collapses,
//! digits), the explicit-slug validation matrix, collision Conflict with
//! suggestion text, the color validation matrix, rename display-fields-only
//! semantics (including the TCK-0005-spirit invariance: referenced ticket
//! rows stay byte-identical), and the delete guard (live referrer blocks,
//! tombstoned referrer blocks, purge/re-theme unblock, re-add after delete).
//! Tempdir store per test (CONVENTIONS); no CLI involved.

use tempfile::tempdir;

use ticket::error::ErrorKind;
use ticket::model::TicketStatus;
use ticket::store::{derive_theme_slug, NewTheme, Store, ThemePatch, TicketPatch};

/// A fresh tempdir store (nine seeded themes included, TCK-0002).
fn store() -> (tempfile::TempDir, Store) {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    (dir, store)
}

fn add_with_slug(store: &Store, name: &str, slug: &str) -> ticket::model::Theme {
    store
        .theme_add(NewTheme {
            name: name.to_string(),
            slug: Some(slug.to_string()),
            description: None,
            color: None,
        })
        .unwrap()
}

fn create_ticket(store: &Store, title: &str, theme: Option<&str>) -> ticket::model::Ticket {
    store
        .create_ticket(
            "TCK",
            ticket::store::NewTicket {
                title: title.to_string(),
                status: TicketStatus::Todo,
                theme: theme.map(str::to_string),
                release: None,
            },
        )
        .unwrap()
}

// --- derivation table ---------------------------------------------------------------

#[test]
fn slug_derivation_table() {
    // (input, expected) — spec rule: trim → lowercase → keep [a-z0-9]+ runs
    // joined by single `-` (joining makes repeats/edges impossible).
    let cases: &[(&str, &str)] = &[
        ("CLI UX", "cli-ux"),
        ("  Mirror & Sync!! ", "mirror-sync"), // trim + punctuation folds
        ("Tickets 2026", "tickets-2026"),      // digits kept
        ("A--B___C", "a-b-c"),                 // repeats + underscores collapse
        ("-leading and trailing-", "leading-and-trailing"),
        ("Émail", "mail"), // non-ASCII folds to a separator (documented):
        // NO transliteration — "É" is not "e", it is dropped. The lowercase
        // fold is Unicode ("É"→"é"), the charset filter is strict ASCII.
        ("Café Latte", "caf-latte"), // same fold mid-name
        ("Ünïcödé", "n-c-d"),        // the ASCII letters survive the fold
        ("日本語 Nihongo", "nihongo"),
        ("日本語", ""), // all non-ASCII → empty → caller errors
        // U+0130 lowercases to "i" + U+0307: the ASCII half survives.
        ("İstanbul", "i-stanbul"),
        ("!!! ,,, ???", ""), // punctuation-only → empty likewise
    ];
    for (input, expected) in cases {
        assert_eq!(&derive_theme_slug(input), expected, "input: {input:?}");
    }
}

#[test]
fn add_derives_slug_and_stores_display_fields() {
    let (_, store) = store();
    let theme = store
        .theme_add(NewTheme {
            name: "  Cli UX  ".to_string(),
            slug: None,
            description: Some("Look and feel of the CLI".to_string()),
            color: Some("#a1b2c3".to_string()),
        })
        .unwrap();
    assert_eq!(theme.slug, "cli-ux");
    assert_eq!(theme.name, "Cli UX", "name stored trimmed");
    assert_eq!(
        theme.description.as_deref(),
        Some("Look and feel of the CLI")
    );
    assert_eq!(theme.color.as_deref(), Some("#a1b2c3"));
    // And it round-trips through get_theme.
    assert_eq!(store.get_theme("cli-ux").unwrap(), Some(theme));
}

#[test]
fn add_punctuation_only_name_errors_asking_for_slug() {
    let (_, store) = store();
    let err = store
        .theme_add(NewTheme {
            name: "!!! ,,, ???".to_string(),
            slug: None,
            description: None,
            color: None,
        })
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message.contains("cannot derive a slug"),
        "{}",
        err.message
    );
    assert!(
        err.message.contains("--slug"),
        "must ask for --slug: {}",
        err.message
    );
}

#[test]
fn add_rejects_bad_names() {
    let (_, store) = store();
    for name in ["", "   ", "two\nlines"] {
        let err = store
            .theme_add(NewTheme {
                name: name.to_string(),
                slug: None,
                description: None,
                color: None,
            })
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid, "name: {name:?}");
    }
}

// --- explicit slug validation --------------------------------------------------------

#[test]
fn add_explicit_slug_validation_matrix() {
    let (_, store) = store();
    // (slug, ok)
    let cases: &[(&str, bool)] = &[
        ("ux", true),
        ("valid-slug", true),
        ("cli-ux-", true),  // trailing dash allowed (spec regex allows it)
        ("-cli-ux", false), // leading dash: bad first char
        ("Cli-ux", false),  // uppercase rejected (charset is [a-z0-9-])
        ("cli ux", false),  // space is not in the charset
        ("cli_ux", false),  // underscore neither
        ("", false),        // empty explicit slug
        ("a2345678901234567890123456789012", true), // exactly 32
        ("a23456789012345678901234567890123", false), // 33
    ];
    for (slug, ok) in cases {
        let result = store.theme_add(NewTheme {
            name: format!("Theme {slug}"),
            slug: Some(slug.to_string()),
            description: None,
            color: None,
        });
        if *ok {
            let theme = result.unwrap_or_else(|err| panic!("slug {slug:?} must be valid: {err}"));
            assert_eq!(theme.slug, *slug);
        } else {
            let err = result.expect_err(&format!("slug {slug:?} must be rejected"));
            assert_eq!(err.kind, ErrorKind::Invalid);
            assert!(
                err.message.contains("must match ^[a-z0-9][a-z0-9-]*$"),
                "{}",
                err.message
            );
        }
    }
}

#[test]
fn add_derived_slug_over_32_chars_asks_for_explicit_slug() {
    let (_, store) = store();
    let long_name = "Very Long Theme Name That Derives To More Than Thirty Two Characters Total";
    let err = store
        .theme_add(NewTheme {
            name: long_name.to_string(),
            slug: None,
            description: None,
            color: None,
        })
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(
        err.message.contains("pass an explicit --slug"),
        "{}",
        err.message
    );
    assert_eq!(
        store.get_theme(&derive_theme_slug(long_name)).unwrap(),
        None,
        "nothing written"
    );
}

// --- collisions + suggestions ---------------------------------------------------------

#[test]
fn add_collision_conflicts_with_similar_slug_suggestions() {
    let (_, store) = store();
    add_with_slug(&store, "Mirror sync 2", "mirror-sync-2");
    // Now collide with it by explicit slug: "mirror-sync" (a seed) is the
    // similar suggestion (common prefix 11, the requested slug excluded).
    let err = store
        .theme_add(NewTheme {
            name: "Mirror sync two".to_string(),
            slug: Some("mirror-sync-2".to_string()),
            description: None,
            color: None,
        })
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(
        err.message
            .contains("theme \"mirror-sync-2\" already exists"),
        "{}",
        err.message
    );
    assert!(
        err.message.contains("similar: mirror-sync"),
        "must suggest the similar slug: {}",
        err.message
    );
    assert_eq!(
        err.details["suggestions"],
        serde_json::json!(["mirror-sync"])
    );
}

#[test]
fn add_collision_without_similar_slugs_points_at_theme_list() {
    let (_, store) = store();
    // "core" collides with the seed; no other seed shares a ≥3-char prefix
    // with it, so the message carries no suggestions and points at list.
    let err = store
        .theme_add(NewTheme {
            name: "Core".to_string(),
            slug: None,
            description: None,
            color: None,
        })
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(
        err.message
            .contains("theme \"core\" already exists (name: \"Core\")"),
        "{}",
        err.message
    );
    assert!(
        err.message.contains("see `ticket theme list`"),
        "{}",
        err.message
    );
    assert_eq!(err.details["suggestions"], serde_json::json!([]));
}

#[test]
fn suggestions_rank_by_prefix_length_then_slug_capped_at_three() {
    let (_, store) = store();
    for slug in [
        "qual-a-1",
        "qual-a-1-long",
        "qual-a-2",
        "qual-a",
        "qual-b",
        "quz",
    ] {
        add_with_slug(&store, &format!("Theme {slug}"), slug);
    }
    let err = store
        .theme_add(NewTheme {
            name: "Qual a 1".to_string(),
            slug: Some("qual-a-1".to_string()),
            description: None,
            color: None,
        })
        .unwrap_err();
    // Candidates with ≥3-char common prefix with "qual-a-1": qual-a-1-long
    // (9), qual-a-2 (7), qual-a (6), qual-b (5); quz (2) is below the
    // threshold. Ranked by prefix desc, ties lexicographic, capped at 3 —
    // qual-b (5) falls off the cap.
    assert_eq!(
        err.details["suggestions"],
        serde_json::json!(["qual-a-1-long", "qual-a-2", "qual-a"])
    );
}

// --- color ----------------------------------------------------------------------------

#[test]
fn color_validation_matrix() {
    let (_, store) = store();
    // (input, Ok(stored) | Err) — hex case is folded before validation.
    let cases: &[(&str, Result<&str, ()>)] = &[
        ("#a1b2c3", Ok("#a1b2c3")),
        ("#A1B2C3", Ok("#a1b2c3")), // uppercase folded, stored lowercase
        ("#000000", Ok("#000000")),
        ("#ffffff", Ok("#ffffff")),
        ("#FFFFFF", Ok("#ffffff")),
        ("a1b2c3", Err(())),    // missing '#'
        ("#a1b2", Err(())),     // too short
        ("#a1b2c3d", Err(())),  // too long
        ("#g1h2i3", Err(())),   // not hex digits
        ("#A1B2CG", Err(())),   // case-folded still not hex
        ("##a1b2c", Err(())),   // double '#'
        ("#a1b2c3\n", Err(())), // stray newline
    ];
    // Unique slug per case: `#` and non-alphanumerics are dropped from the
    // slugified case index, keeping each case's slug distinct.
    for (index, (raw, expected)) in cases.iter().enumerate() {
        let slug = format!("color-case-{index}");
        let result = store.theme_add(NewTheme {
            name: format!("Color case {index}"),
            slug: Some(slug),
            description: None,
            color: Some(raw.to_string()),
        });
        match expected {
            Ok(stored) => {
                let theme =
                    result.unwrap_or_else(|err| panic!("color {raw:?} must be valid: {err}"));
                assert_eq!(theme.color.as_deref(), Some(*stored), "input: {raw:?}");
            }
            Err(()) => {
                let err = result.expect_err(&format!("color {raw:?} must be rejected"));
                assert_eq!(err.kind, ErrorKind::Invalid);
                assert!(err.message.contains("invalid color"), "{}", err.message);
                assert!(err.message.contains("#rrggbb"), "{}", err.message);
            }
        }
    }
}

#[test]
fn rename_validates_color_too() {
    let (_, store) = store();
    let err = store
        .theme_rename(
            "cli",
            &ThemePatch {
                name: None,
                description: None,
                color: Some(Some("#12345".to_string())),
            },
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("invalid color"), "{}", err.message);
    assert_eq!(
        store.get_theme("cli").unwrap().unwrap().color,
        None,
        "nothing written"
    );
}

// --- rename ---------------------------------------------------------------------------

#[test]
fn rename_changes_display_fields_only_never_the_slug() {
    let (_, store) = store();
    let (old, new) = store
        .theme_rename(
            "cli",
            &ThemePatch {
                name: Some("Command line".to_string()),
                description: Some(Some("Everything under ticket task".to_string())),
                color: Some(Some("#00ff00".to_string())),
            },
        )
        .unwrap();
    assert_eq!(old.slug, "cli");
    assert_eq!(new.slug, "cli", "the slug never changes");
    assert_eq!(old.name, "CLI");
    assert_eq!(new.name, "Command line");
    assert_eq!(
        new.description.as_deref(),
        Some("Everything under ticket task")
    );
    assert_eq!(new.color.as_deref(), Some("#00ff00"));
    assert_eq!(store.get_theme("cli").unwrap().unwrap(), new);
    // Rename adds nothing: still exactly the nine seeded themes.
    assert_eq!(store.theme_count().unwrap(), 9);
}

#[test]
fn rename_refuses_empty_patch_and_unknown_slug() {
    let (_, store) = store();
    let err = store
        .theme_rename("cli", &ThemePatch::default())
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(err.message.contains("nothing to change"), "{}", err.message);
    assert!(
        err.message.contains("the slug is the stable identity"),
        "the refusal must restate the Q-012 decision: {}",
        err.message
    );

    let err = store
        .theme_rename(
            "ghost",
            &ThemePatch {
                name: Some("Nope".to_string()),
                description: None,
                color: None,
            },
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(
        err.message.contains("theme \"ghost\" not found"),
        "{}",
        err.message
    );
}

#[test]
fn rename_clears_description_and_color_with_none_values() {
    let (_, store) = store();
    store
        .theme_add(NewTheme {
            name: "Full".to_string(),
            slug: Some("full".to_string()),
            description: Some("will be cleared".to_string()),
            color: Some("#123456".to_string()),
        })
        .unwrap();
    let (_, new) = store
        .theme_rename(
            "full",
            &ThemePatch {
                name: None,
                description: Some(None), // clear
                color: Some(None),       // clear
            },
        )
        .unwrap();
    assert_eq!(new.description, None);
    assert_eq!(new.color, None);
    // Name kept when not patched.
    assert_eq!(new.name, "Full");
    assert_eq!(new.slug, "full");
}

#[test]
fn rename_leaves_referencing_ticket_rows_byte_identical() {
    let (_, store) = store();
    let ticket = create_ticket(&store, "Themed ticket", Some("cli"));
    // Give the ticket history so byte-comparison is meaningful (TCK-0005
    // convention from tests/engine/store/tickets.rs).
    store
        .update_ticket(
            &ticket.id,
            &TicketPatch {
                position: None,
                title: Some("Themed ticket v2".to_string()),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    store.soft_delete_ticket(&ticket.id).unwrap();
    store.restore_ticket(&ticket.id).unwrap();
    let before = store.get_ticket(&ticket.id).unwrap().unwrap();

    store
        .theme_rename(
            "cli",
            &ThemePatch {
                name: Some("Command line".to_string()),
                description: Some(Some("desc".to_string())),
                color: Some(Some("#00ff00".to_string())),
            },
        )
        .unwrap();

    let after = store.get_ticket(&ticket.id).unwrap().unwrap();
    assert_eq!(after, before, "rename must not touch the ticket row");
    assert_eq!(after.theme.as_deref(), Some("cli"));
    // Render-affecting surface: the registry itself reflects the new name
    // (pinned at the command level: theme list / task show stay stable).
    assert_eq!(
        store.get_theme("cli").unwrap().unwrap().name,
        "Command line"
    );
}

// --- delete guard ----------------------------------------------------------------------

#[test]
fn delete_of_unreferenced_theme_works_and_re_add_recovers() {
    let (_, store) = store();
    add_with_slug(&store, "Scratch", "scratch");
    let deleted = store.theme_delete("scratch").unwrap();
    assert_eq!(deleted.slug, "scratch");
    assert_eq!(deleted.name, "Scratch");
    assert!(store.get_theme("scratch").unwrap().is_none());
    // Documented recovery: re-add with the same slug.
    let re_added = add_with_slug(&store, "Scratch again", "scratch");
    assert_eq!(re_added.slug, "scratch");
    assert_eq!(re_added.name, "Scratch again");
}

#[test]
fn delete_guard_live_referrers_block_listing_ids() {
    let (_, store) = store();
    let first_row = create_ticket(&store, "First themed", Some("cli"));
    let second_row = create_ticket(&store, "Second themed", Some("cli"));
    let (first, second) = (first_row.id.clone(), second_row.id.clone());
    let err = store.theme_delete("cli").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(
        err.message.contains("referenced by 2 ticket(s)"),
        "{}",
        err.message
    );
    assert!(
        err.message.contains(&format!("\n- {first} · First themed")),
        "referrer bullet with id and title: {}",
        err.message
    );
    assert!(
        err.message
            .contains(&format!("\n- {second} · Second themed")),
        "{}",
        err.message
    );
    // TCK-0128: referrers order by (created_at, id) — a same-second pair
    // follows the hash order.
    let mut expected = vec![
        serde_json::json!({ "id": first, "title": "First themed" }),
        serde_json::json!({ "id": second, "title": "Second themed" }),
    ];
    if (&second_row.created_at, &second) < (&first_row.created_at, &first) {
        expected.reverse();
    }
    assert_eq!(err.details["referrers"], serde_json::json!(expected));
    assert!(store.get_theme("cli").unwrap().is_some(), "theme kept");
}

#[test]
fn delete_guard_tombstoned_referrer_blocks() {
    // Spec prose: "Tombstoned tickets still block delete (data comes back
    // on restore)" — the implemented guard ignores deleted_at.
    let (_, store) = store();
    let doomed = create_ticket(&store, "Doomed but themed", Some("cli")).id;
    store.soft_delete_ticket(&doomed).unwrap();
    let err = store.theme_delete("cli").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(err.message.contains(&doomed), "{}", err.message);
    assert!(store.get_theme("cli").unwrap().is_some());
}

#[test]
fn delete_succeeds_after_purge_or_theme_change_of_referrers() {
    // Purge path.
    let (_dir_a, store_a) = store();
    let purged = create_ticket(&store_a, "Purge me", Some("cli")).id;
    store_a.purge_ticket(&purged).unwrap();
    let deleted = store_a.theme_delete("cli").unwrap();
    assert_eq!(deleted.slug, "cli");
    assert!(store_a.get_theme("cli").unwrap().is_none());

    // Re-theme path on a fresh store.
    let (_dir, store) = store();
    let retheme = create_ticket(&store, "Re-theme me", Some("cli")).id;
    store
        .update_ticket(
            &retheme,
            &TicketPatch {
                theme: Some(Some("core".to_string())),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    store.theme_delete("cli").unwrap();
    // The ticket itself is untouched by the theme's death.
    let ticket = store.get_ticket(&retheme).unwrap().unwrap();
    assert_eq!(ticket.theme.as_deref(), Some("core"));
}

#[test]
fn delete_unknown_slug_is_not_found() {
    let (_, store) = store();
    let err = store.theme_delete("ghost").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(
        err.message.contains("theme \"ghost\" not found"),
        "{}",
        err.message
    );
}

// --- list -------------------------------------------------------------------------------

#[test]
fn themes_list_orders_by_slug_with_delete_guard_refcounts() {
    let (_, store) = store();
    let seeded: Vec<String> = store
        .themes_list()
        .unwrap()
        .into_iter()
        .map(|row| row.theme.slug)
        .collect();
    assert_eq!(
        seeded,
        [
            "agent-integration",
            "cli",
            "comments-questions",
            "core",
            "mirror-sync",
            "quality",
            "search",
            "storage",
            "web-ui",
        ],
        "fresh project: the nine seeds, ordered by slug (never empty)"
    );

    create_ticket(&store, "Live", Some("cli"));
    let dead = create_ticket(&store, "Dead", Some("cli")).id;
    store.soft_delete_ticket(&dead).unwrap();
    let rows = store.themes_list().unwrap();
    let cli = rows.iter().find(|row| row.theme.slug == "cli").unwrap();
    assert_eq!(
        cli.tickets, 2,
        "tombstoned referrers count (delete-guard number)"
    );
    // TCK-0028 `usage`: non-deleted referrers only — a tombstone blocks
    // delete but is not active use.
    assert_eq!(cli.live, 1, "usage counts non-deleted referrers only");
    let core = rows.iter().find(|row| row.theme.slug == "core").unwrap();
    assert_eq!(core.tickets, 0);
    assert_eq!(core.live, 0, "unreferenced themes carry usage 0");
}
