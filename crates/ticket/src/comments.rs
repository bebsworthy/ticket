//! Anchored comments (SPEC §4.2). The comment store and `comment` CLI land
//! with TCK-0013; re-anchoring existing comments after a document change
//! lands with TCK-0014.
//!
//! TCK-0006 wires the one call-site the re-anchorer needs — the same pattern
//! `mirror::regenerate_ticket` uses: every desc/spec write funnels through
//! the shared content path in [`crate::task`], which calls [`re_anchor`]
//! after the new document hash is persisted. No-op until TCK-0014 replaces
//! the body without touching the caller.

use crate::error::TicketError;
use crate::project::resolution::ResolvedProject;
use crate::store::ContentTarget;

/// Re-anchor comments pinned to `target`'s previous document hash after a
/// content write (exact-then-fuzzy `src_text` match, SPEC §4.2; TCK-0014
/// implements). No-op until then.
pub fn re_anchor(
    _resolved: &ResolvedProject,
    _id: &str,
    _target: ContentTarget,
) -> Result<(), TicketError> {
    Ok(())
}
