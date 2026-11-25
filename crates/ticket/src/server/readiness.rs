//! What the web UI shows of readiness (TCK-p3gf, SPEC §4.4): the reasons on
//! ticket rows and on one ticket, and the `ready` flag on the streams' rows.
//! Added to the answer of the shared core, so the CLI's `--json` of the same
//! core keeps its shape.

use serde_json::{json, Value};

use crate::error::TicketError;
use crate::model::TicketStatus;
use crate::project::resolution::ResolvedProject;
use crate::skeleton::is_skeleton;
use crate::store::NotReadyReasons;

/// Put `not_ready` and `spec_blank` on every row of a `GET …/tasks` answer:
/// the reasons, none for a ready or closed ticket, and whether the ticket
/// has no spec yet (TCK-e97g). The board moves cards before the server
/// answers, so it needs the second of every row, whatever its status.
pub(super) fn annotate_rows(
    resolved: &ResolvedProject,
    data: &mut Value,
) -> Result<(), TicketError> {
    let Some(rows) = data.get_mut("rows").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    for row in rows.iter_mut() {
        row["spec_blank"] = json!(is_skeleton(row["spec"].as_str().unwrap_or_default()));
    }
    // Closed tickets have no reasons: the board's closed list reads none.
    let open = |row: &Value| {
        row["status"]
            .as_str()
            .and_then(TicketStatus::parse)
            .is_some_and(|status| !status.is_closed())
    };
    if !rows.iter().any(open) {
        for row in rows {
            row["not_ready"] = json!([]);
        }
        return Ok(());
    }
    let not_ready = resolved.store.not_ready()?;
    let labels = resolved.store.reason_labels()?;
    for row in rows {
        let reasons = row["id"].as_str().and_then(|id| not_ready.get(id));
        row["not_ready"] = reasons.map_or_else(|| json!([]), |r| r.labelled_json(&labels));
    }
    Ok(())
}

/// Put `not_ready` on a `GET …/tasks/{id}` answer.
pub(super) fn annotate_ticket(
    resolved: &ResolvedProject,
    data: &mut Value,
) -> Result<(), TicketError> {
    let reasons = match data["ticket"]["id"].as_str() {
        Some(id) => resolved.store.not_ready_for(id)?,
        None => NotReadyReasons::default(),
    };
    data["not_ready"] = if reasons.is_empty() {
        json!([])
    } else {
        reasons.labelled_json(&resolved.store.reason_labels()?)
    };
    Ok(())
}

/// Put `ready` on the rows of the streams and of `no_stream`.
pub(super) fn annotate_streams(
    resolved: &ResolvedProject,
    data: &mut Value,
) -> Result<(), TicketError> {
    let not_ready = resolved.store.not_ready()?;
    let mark = |rows: &mut Value| {
        for row in rows.as_array_mut().into_iter().flatten() {
            // `no_stream` rows are live todo tickets and carry neither flag.
            let gone = row["closed"] == json!(true) || row["deleted"] == json!(true);
            let held = row["id"]
                .as_str()
                .is_some_and(|id| not_ready.contains_key(id));
            row["ready"] = json!(!gone && !held);
        }
    };
    for stream in data["streams"].as_array_mut().into_iter().flatten() {
        mark(&mut stream["tickets"]);
    }
    mark(&mut data["no_stream"]);
    Ok(())
}
