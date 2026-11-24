//! TCK-0006 store-level tests: the shared content write path
//! (`set_ticket_content`) for both targets — canonical storage, hash +
//! revision recomputation per TCK-0005, strictly-monotonic `modified_at`,
//! canonical-equality no-op, soft-delete refusal — and that
//! `set_ticket_description` (edit's path) is a pure wrapper over it.
//!
//! Hermeticity: one tempdir project per test (the `task_store.rs`
//! convention).

use tempfile::tempdir;

use ticket::error::ErrorKind;
use ticket::hashes::{doc_hash, revision};
use ticket::model::TicketStatus;
use ticket::store::{ContentTarget, NewTicket, Store};

fn create(store: &Store, title: &str) -> ticket::model::Ticket {
    store
        .create_ticket(
            "TCK",
            NewTicket {
                title: title.to_string(),
                status: TicketStatus::Todo,
                theme: None,
                release: None,
            },
        )
        .unwrap_or_else(|err| panic!("create {title:?}: {err}"))
}

#[test]
fn set_ticket_content_canonicalizes_and_recomputes_for_every_target() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Content target");

    // Every raw form of the same document stores as the same canonical
    // bytes, with hashes matching the recomputation (TCK-0005 definitions).
    // Each form starts from a different seed so the change assertions hold
    // on every iteration.
    let forms = [
        "alpha line\r\nbeta line\r\n",
        "alpha line\nbeta line",
        "\u{feff}alpha line\nbeta line\n\n\n",
    ];
    for target in [
        ContentTarget::Desc,
        ContentTarget::Spec,
        ContentTarget::Report,
    ] {
        for (i, form) in forms.iter().enumerate() {
            store
                .set_ticket_content(&ticket.id, target, &format!("seed {i}\n"))
                .unwrap();
            let write = store
                .set_ticket_content(&ticket.id, target, form)
                .unwrap_or_else(|err| panic!("{target:?} {form:?}: {err}"));
            let (old, new) = (&write.old, &write.new);
            let row = store.get_ticket(&ticket.id).unwrap().unwrap();
            let stored = target.document(&row);
            assert_eq!(stored, "alpha line\nbeta line\n", "{target:?} {form:?}");
            assert_eq!(stored, target.document(new));
            // Hash columns equal the independent recomputation.
            assert_eq!(row.desc_hash, doc_hash(&row.description));
            assert_eq!(row.spec_hash, doc_hash(&row.spec));
            assert_eq!(row.report_hash, doc_hash(&row.report));
            assert_eq!(row.revision, revision(&row));
            // The write moved that document's hash and the revision; the
            // OTHER documents' hashes reproduce themselves.
            let (old_hash, new_hash) = match target {
                ContentTarget::Desc => (&old.desc_hash, &new.desc_hash),
                ContentTarget::Spec => (&old.spec_hash, &new.spec_hash),
                ContentTarget::Report => (&old.report_hash, &new.report_hash),
            };
            assert_eq!(new_hash, &doc_hash(stored));
            assert_ne!(old_hash, new_hash, "content changed → hash changed");
            assert_ne!(old.revision, new.revision);
            for other in [
                ContentTarget::Desc,
                ContentTarget::Spec,
                ContentTarget::Report,
            ] {
                if other != target {
                    assert_eq!(other.hash(old), other.hash(new));
                }
            }
            // modified_at bumped, strictly monotonic.
            assert!(new.modified_at > old.modified_at);
        }
    }
}

#[test]
fn set_ticket_content_modified_at_is_strictly_monotonic() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Monotonic");
    let mut last = ticket.modified_at.clone();
    for i in 0..5 {
        let new = store
            .set_ticket_content(&ticket.id, ContentTarget::Spec, &format!("v{i}\n"))
            .unwrap()
            .new;
        assert!(new.modified_at > last, "write {i} must move modified_at");
        last = new.modified_at;
    }
}

#[test]
fn set_ticket_content_noops_on_canonical_equality() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Noop");
    store
        .set_ticket_content(&ticket.id, ContentTarget::Desc, "same body\n")
        .unwrap();
    let before = store.get_ticket(&ticket.id).unwrap().unwrap();

    // Raw-different but canonically identical: no write at all.
    let write = store
        .set_ticket_content(&ticket.id, ContentTarget::Desc, "same body\r\n\n\n")
        .unwrap();
    assert_eq!(write.old, write.new);
    assert_eq!(write.new, before, "row untouched");
    let after = store.get_ticket(&ticket.id).unwrap().unwrap();
    assert_eq!(after, before, "no modified_at bump, nothing written");
}

#[test]
fn set_ticket_content_stores_the_empty_document() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Clearable");
    store
        .set_ticket_content(&ticket.id, ContentTarget::Spec, "body\n")
        .unwrap();
    let cleared = &store
        .set_ticket_content(&ticket.id, ContentTarget::Spec, "")
        .unwrap()
        .new;
    assert_eq!(cleared.spec, "");
    assert_eq!(cleared.spec_hash, doc_hash(""));
    assert_eq!(cleared.revision, revision(cleared));
}

#[test]
fn set_ticket_content_refuses_deleted_and_missing_ids() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Doomed");
    store.soft_delete_ticket(&ticket.id).unwrap();
    for target in [
        ContentTarget::Desc,
        ContentTarget::Spec,
        ContentTarget::Report,
    ] {
        let err = store
            .set_ticket_content(&ticket.id, target, "late write\n")
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert!(err.message.contains("restore it before changing it"));
    }
    let err = store
        .set_ticket_content("TCK-9999", ContentTarget::Desc, "x\n")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[test]
fn set_ticket_description_is_a_pure_wrapper_of_the_shared_path() {
    let tmp = tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let ticket = create(&store, "Wrapper");
    let write = store
        .set_ticket_description(&ticket.id, "via wrapper\n")
        .unwrap();
    let (old, new) = (&write.old, &write.new);
    assert_eq!(old.description, "");
    assert_eq!(new.description, "via wrapper\n");
    assert_eq!(new.desc_hash, doc_hash("via wrapper\n"));
    // Spec untouched by a desc write.
    assert_eq!(new.spec, "");
    assert_eq!(new.spec_hash, doc_hash(""));
}
