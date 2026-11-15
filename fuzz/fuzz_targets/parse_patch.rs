#![no_main]

use libfuzzer_sys::fuzz_target;
use serde_json::{json, Map, Value};
use ticket::store::{BoardPosition, TicketPatch};

// TCK-w7ea: the `task <ID> update` stdin patch. Invariants: no panic on
// any bytes; a rejection is always `Invalid`; an accepted patch written
// back as JSON parses to the same patch. Mirrored on stable by
// `fuzz_target_property("parse_patch")` (crates/ticket/tests/fuzz_parsers.rs,
// which also carries `patch_value`) — keep the two in step.

fn patch_value(patch: &TicketPatch) -> Value {
    let mut map = Map::new();
    if let Some(title) = &patch.title {
        map.insert("title".into(), json!(title));
    }
    if let Some(status) = patch.status {
        map.insert("status".into(), json!(status.as_str()));
    }
    if let Some(theme) = &patch.theme {
        map.insert("theme".into(), json!(theme));
    }
    if let Some(release) = patch.release {
        map.insert("release".into(), json!(release));
    }
    if let Some(position) = &patch.position {
        let value = match position {
            BoardPosition::Top => json!("top"),
            BoardPosition::Bottom => json!("bottom"),
            BoardPosition::After(id) => json!({ "after": id }),
            BoardPosition::Before(id) => json!({ "before": id }),
        };
        map.insert("position".into(), value);
    }
    if let Some(assignee) = &patch.assignee {
        map.insert("assignee".into(), json!(assignee));
    }
    if let Some(revision) = &patch.expect_revision {
        map.insert("expect_revision".into(), json!(revision));
    }
    Value::Object(map)
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    match ticket::task::parse_patch(&text) {
        Ok(patch) => {
            let again = ticket::task::parse_patch(&patch_value(&patch).to_string());
            assert_eq!(again.ok(), Some(patch), "an accepted patch round-trips");
        }
        Err(err) => assert_eq!(err.kind, ticket::error::ErrorKind::Invalid, "{err:?}"),
    }
});
