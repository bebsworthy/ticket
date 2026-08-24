//! Markdown mirror projection writer (SPEC §5.2). Lands with TCK-0010.
//!
//! TCK-0004 introduces the two seams the mutation commands call, as no-op
//! stubs wired at the exact call sites (journal pointer): TCK-0010 replaces
//! the bodies without touching the callers.

use crate::error::TicketError;
use crate::project::resolution::ResolvedProject;

/// Regenerate the mirror files of one ticket after any DB mutation
/// (TCK-0010). No-op until the mirror engine lands.
pub fn regenerate_ticket(_resolved: &ResolvedProject, _id: &str) -> Result<(), TicketError> {
    Ok(())
}

/// Remove the mirror directory of one ticket — runs **only under purge**
/// (TCK-0004 spec; soft delete keeps the mirror). No-op until TCK-0010.
pub fn purge_ticket(_resolved: &ResolvedProject, _id: &str) -> Result<(), TicketError> {
    Ok(())
}
