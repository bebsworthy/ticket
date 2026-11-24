//! A debug build does not migrate the tracker of the checkout it was built
//! in by accident (TCK-43rm): the binary that is installed could no longer
//! open it. Debug builds only.

use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::consts::{STORAGE_SCHEMA_VERSION, TICKET_DB_FILE, TICKET_DIR_NAME};
use crate::error::{ErrorKind, TicketError};

use super::schema;

/// `1` lets a debug build migrate the checkout's own tracker.
const ALLOW_ENV: &str = "TICKET_DEV_MIGRATE";

pub(super) fn check(project_root: &Path) -> Result<(), TicketError> {
    let allowed = std::env::var_os(ALLOW_ENV).is_some_and(|value| value == "1");
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if allowed || !same_dir(project_root, &checkout) {
        return Ok(());
    }
    refuse_migration(project_root)
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Refuse an existing database that is behind this build. Reads only.
fn refuse_migration(project_root: &Path) -> Result<(), TicketError> {
    let path = project_root.join(TICKET_DIR_NAME).join(TICKET_DB_FILE);
    if !path.is_file() {
        return Ok(());
    }
    let conn = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(std::time::Duration::from_millis(5000))?;
    let version = schema::user_version(&conn)?;
    if version == 0 || version >= STORAGE_SCHEMA_VERSION {
        return Ok(());
    }
    Err(TicketError::new(
        ErrorKind::Storage,
        format!(
            "this debug build will not migrate the tracker of its own checkout (schema \
             {version} to {STORAGE_SCHEMA_VERSION}): the installed `ticket` could no longer \
             open it. Use the installed `ticket`, or set {ALLOW_ENV}=1"
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::testing::create_at_version;

    #[test]
    fn a_database_behind_this_build_is_refused_and_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        // No database: nothing to protect.
        refuse_migration(tmp.path()).unwrap();
        create_at_version(tmp.path(), STORAGE_SCHEMA_VERSION - 1).unwrap();

        let err = refuse_migration(tmp.path()).unwrap_err();
        assert!(err.message.contains(ALLOW_ENV), "{}", err.message);
        let path = tmp.path().join(TICKET_DIR_NAME).join(TICKET_DB_FILE);
        let version = schema::user_version(&Connection::open(path).unwrap()).unwrap();
        assert_eq!(version, STORAGE_SCHEMA_VERSION - 1);

        // Any other project is migrated as always.
        crate::store::Store::open(tmp.path()).unwrap();
        refuse_migration(tmp.path()).unwrap();
    }

    #[test]
    fn the_checkout_is_found_however_it_is_spelled() {
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert!(same_dir(&checkout.join("crates/.."), &checkout));
        assert!(!same_dir(Path::new(env!("CARGO_MANIFEST_DIR")), &checkout));
        assert!(!same_dir(Path::new("/nonexistent"), &checkout));
    }
}
