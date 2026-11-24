//! `GET /api/lookup` (TCK-9hkw): the tickets and questions a text names by
//! id, in any project. The rules are [`crate::lookup`]'s; the projects are
//! read as the questions inbox reads them ([`super::inbox`]: read-only, one
//! thread each, never through a served handle), but only those the text can
//! be about, and under a shorter deadline, because somebody is typing.

use std::time::Duration;

use serde_json::Value;
use tokio::time::Instant;

use crate::error::TicketError;
use crate::lookup;

use super::{inbox, AppState};

const DEADLINE: Duration = Duration::from_secs(1);

/// `data` for the ids in `text`, read from the page of project `current`.
pub(super) async fn read(
    state: &AppState,
    text: &str,
    current: Option<String>,
) -> Result<Value, TicketError> {
    let deadline = Instant::now() + DEADLINE;
    let mut targets = inbox::targets(state, deadline).await?;
    let codes: Vec<&str> = targets.iter().map(|t| t.shortcode.as_str()).collect();
    let terms = lookup::parse(text, &codes);
    // A code that is no project is no current project.
    let current = current
        .map(|code| code.to_ascii_uppercase())
        .filter(|code| codes.contains(&code.as_str()));
    targets.retain(|target| lookup::concerns(&terms, &target.shortcode));
    let job = {
        let current = current.clone();
        move |target: &inbox::Target, store: &crate::store::Store| {
            lookup::find(store, &target.shortcode, current.as_deref(), &terms)
        }
    };
    let found = inbox::read_each(state, targets, deadline, job).await;
    Ok(lookup::data(
        found
            .into_iter()
            .map(|(target, answer)| (target.shortcode, answer))
            .collect(),
        current.as_deref(),
    ))
}
