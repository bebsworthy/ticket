//! Post-migration seeds for schema v1: the per-project ID counters and the
//! default theme registry. Seeds run as migration `post_fn` hooks (so they
//! apply exactly once, inside the migration transaction) and are
//! additionally idempotent on their own (`INSERT OR IGNORE`).

use rusqlite::Connection;

use crate::error::TicketError;

use super::CounterKind;

/// The default themes, from the backlog's "Themes in use" list
/// (docs/tasks/README.md): `(slug, human-readable name)`. Slugs are the
/// stable identifiers tickets reference; projects extend/rename via the
/// theme registry (TCK-0008).
pub(crate) const DEFAULT_THEMES: &[(&str, &str)] = &[
    ("core", "Core"),
    ("storage", "Storage"),
    ("cli", "CLI"),
    ("mirror-sync", "Mirror sync"),
    ("comments-questions", "Comments & questions"),
    ("search", "Search"),
    ("web-ui", "Web UI"),
    ("agent-integration", "Agent integration"),
    ("quality", "Quality"),
];

/// Schema-v1 seed: counter rows (`ticket`/`comment`/`question`, all `0`)
/// and the default themes above. Returns [`TicketError`] since TCK-0016
/// widened the migration hook signature (the v2 backfill needs the store's
/// error type); sqlite errors still convert via the store's `From` impl.
pub(crate) fn seed_v1(conn: &Connection) -> Result<(), TicketError> {
    for kind in CounterKind::ALL {
        conn.execute(
            "INSERT OR IGNORE INTO counters (name, value) VALUES (?1, 0)",
            [kind.as_str()],
        )?;
    }
    for (slug, name) in DEFAULT_THEMES {
        conn.execute(
            "INSERT OR IGNORE INTO themes (slug, name) VALUES (?1, ?2)",
            [*slug, *name],
        )?;
    }
    Ok(())
}
