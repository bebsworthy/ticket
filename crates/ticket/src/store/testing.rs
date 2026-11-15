//! Test support (TCK-zx2w): genuine old databases. Integration tests build
//! a database at an earlier schema level only through
//! [`create_at_version`], which runs the real migration prefix, so a test
//! never has to hand-maintain a `DROP` list that every later `ADD COLUMN`
//! must extend. Hidden library surface, not a CLI contract.

use std::path::Path;

use crate::error::{ErrorKind, TicketError};

use super::schema;

/// Create `<project_root>/.ticket/ticket.db` at schema `version` by applying
/// the first `version` migrations, with the PRAGMAs [`super::Store::open`]
/// sets (WAL, `foreign_keys=ON`, busy timeout). The database file must not
/// hold a newer schema already; the next `Store::open` migrates the rest of
/// the way.
pub fn create_at_version(project_root: &Path, version: u32) -> Result<(), TicketError> {
    let steps = schema::migrations();
    let prefix = usize::try_from(version)
        .ok()
        .and_then(|n| steps.get(..n))
        .ok_or_else(|| {
            TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "schema version {version} is beyond this build's chain (0..={})",
                    steps.len()
                ),
            )
        })?;
    let mut conn = super::connect(project_root)?;
    let reached = schema::apply_steps(&mut conn, prefix)?;
    if reached != version {
        return Err(TicketError::new(
            ErrorKind::Storage,
            format!("database ended on schema version {reached}, not the requested {version}"),
        ));
    }
    Ok(())
}
