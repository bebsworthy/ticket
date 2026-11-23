//! Read-only access to a project's database (TCK-st5d): what the
//! cross-project questions inbox and its change feed use, so that looking
//! at a project never creates, migrates, adopts or blocks anything.
//!
//! - [`Store::open_reader`]: a short-lived read-only handle. A WAL reader
//!   waits on nobody's write, and it shares no connection with the server's
//!   per-project handle, so a project busy with a long command still
//!   answers.
//! - [`ChangeProbe`]: "did this project's database change since I last
//!   asked?", over one read-only connection and `PRAGMA data_version`.
//!
//! Both look at the file with `metadata` before touching it and never open
//! it outside SQLite: closing a plain file descriptor on a database would
//! drop the process's POSIX locks on it, the server's own connections'
//! included. Both hold no transaction between calls, so they never keep a
//! checkpoint from finishing. Beside an existing database SQLite does put
//! the gitignored `-wal`/`-shm` files every WAL reader needs, and a
//! read-only connection cannot remove them when it is the last to close.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::consts::{STORAGE_SCHEMA_VERSION, TICKET_DB_FILE, TICKET_DIR_NAME};
use crate::error::{ErrorKind, TicketError};

use super::{schema, Store};

/// How long a read-only connection waits for a lock. Readers only ever
/// wait out WAL recovery or a schema change; kept below the inbox's
/// per-project bound.
const READER_BUSY: Duration = Duration::from_millis(1000);

/// The probe asks again a second later, so it hardly waits at all.
const PROBE_BUSY: Duration = Duration::from_millis(100);

/// A file's identity: a database replaced at the same path has another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileId {
    dev: u64,
    ino: u64,
}

impl FileId {
    /// The identity of the regular file at `path`; `None` when there is
    /// none (or it cannot be looked at).
    pub fn of(path: &Path) -> Option<FileId> {
        std::fs::metadata(path)
            .ok()
            .and_then(|meta| Self::from_metadata(&meta))
    }

    /// The same for metadata already at hand.
    pub fn from_metadata(meta: &std::fs::Metadata) -> Option<FileId> {
        if !meta.is_file() {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Some(FileId {
                dev: meta.dev(),
                ino: meta.ino(),
            })
        }
        // No stable identity without the unix fields: every file looks the
        // same, so a replaced database is only noticed by its content.
        #[cfg(not(unix))]
        Some(FileId { dev: 0, ino: 0 })
    }
}

/// `<project_root>/.ticket/ticket.db`.
fn database(project_root: &Path) -> PathBuf {
    project_root.join(TICKET_DIR_NAME).join(TICKET_DB_FILE)
}

/// A read-only connection: no `CREATE`, no WAL switch, no migration.
fn connect_read_only(path: &Path, busy: Duration) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(busy)?;
    Ok(conn)
}

impl Store {
    /// Open an EXISTING `<project_root>/.ticket/ticket.db` for reading.
    /// Nothing is created. A database at this build's schema is opened
    /// read-only; an older one is opened (and so migrated) by
    /// [`Store::open`], as any other command in that project would; a newer
    /// one is the usual schema error.
    pub fn open_reader(project_root: &Path) -> Result<Store, TicketError> {
        let path = database(project_root);
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => {
                return Err(TicketError::new(
                    ErrorKind::Storage,
                    format!("{} is not a database file", path.display()),
                ))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(TicketError::new(
                    ErrorKind::NotFound,
                    format!("no database at {}", path.display()),
                ))
            }
            Err(err) => {
                return Err(TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read {}: {err}", path.display()),
                ))
            }
        }
        let unreadable = |err: &dyn std::fmt::Display| {
            TicketError::new(
                ErrorKind::Storage,
                format!("cannot read database {}: {err}", path.display()),
            )
        };
        let conn = connect_read_only(&path, READER_BUSY).map_err(|err| unreadable(&err))?;
        match schema::user_version(&conn).map_err(|err| unreadable(&err))? {
            STORAGE_SCHEMA_VERSION => Ok(Store::over(conn)),
            0 => Err(unreadable(&"not a ticket database")),
            older if older < STORAGE_SCHEMA_VERSION => {
                drop(conn);
                Store::open(project_root)
            }
            newer => Err(schema::version_mismatch(newer)),
        }
    }
}

/// Watches one project's database for commits by anyone, this process
/// included: a `data_version` read on a connection that never writes.
#[derive(Debug)]
pub struct ChangeProbe {
    path: PathBuf,
    state: ProbeState,
}

#[derive(Debug)]
enum ProbeState {
    /// Never polled.
    New,
    Readable {
        conn: Connection,
        file: FileId,
        data_version: i64,
    },
    /// No such file (`None`), or one that cannot be opened.
    Unreadable(Option<FileId>),
}

impl ChangeProbe {
    /// A probe on `<project_root>/.ticket/ticket.db`. Touches nothing yet.
    pub fn new(project_root: &Path) -> ChangeProbe {
        ChangeProbe {
            path: database(project_root),
            state: ProbeState::New,
        }
    }

    /// Whether anything happened since the last poll: a commit, another
    /// file at the same path, a database that came, went, or turned
    /// (un)readable. The first poll always says yes. Never fails: what
    /// cannot be read now is tried again on the next poll.
    pub fn poll(&mut self) -> bool {
        let current = FileId::of(&self.path);
        if let ProbeState::Readable {
            conn,
            file,
            data_version,
        } = &mut self.state
        {
            if current == Some(*file) {
                return match read_data_version(conn) {
                    Ok(version) if version == *data_version => false,
                    Ok(version) => {
                        *data_version = version;
                        true
                    }
                    Err(err) if is_busy(&err) => false,
                    Err(_) => {
                        self.state = ProbeState::Unreadable(current);
                        true
                    }
                };
            }
        }
        let next = match current {
            None => ProbeState::Unreadable(None),
            Some(file) => match open_probe(&self.path) {
                Ok((conn, data_version)) => ProbeState::Readable {
                    conn,
                    file,
                    data_version,
                },
                Err(_) => ProbeState::Unreadable(Some(file)),
            },
        };
        let same = matches!(
            (&self.state, &next),
            (ProbeState::Unreadable(before), ProbeState::Unreadable(now)) if before == now
        );
        self.state = next;
        !same
    }
}

fn open_probe(path: &Path) -> rusqlite::Result<(Connection, i64)> {
    let conn = connect_read_only(path, PROBE_BUSY)?;
    let version = read_data_version(&conn)?;
    Ok((conn, version))
}

fn read_data_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("PRAGMA data_version", (), |row| row.get(0))
}

fn is_busy(err: &rusqlite::Error) -> bool {
    matches!(
        err.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TicketStatus;
    use crate::store::NewTicket;

    fn root() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    fn write(store: &Store) {
        store
            .create_ticket(
                "TCK",
                NewTicket {
                    title: "T".into(),
                    status: TicketStatus::Todo,
                    theme: None,
                    release: None,
                },
            )
            .expect("write");
    }

    fn files(root: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(root.join(TICKET_DIR_NAME))
            .map(|dir| {
                dir.map(|entry| {
                    entry
                        .expect("entry")
                        .file_name()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    /// Looking at a project without a database creates nothing.
    #[test]
    fn a_missing_database_is_reported_and_not_created() {
        let dir = root();
        let err = Store::open_reader(dir.path()).expect_err("no database");
        assert_eq!(err.kind, ErrorKind::NotFound, "{}", err.message);
        let mut probe = ChangeProbe::new(dir.path());
        assert!(probe.poll(), "the first poll always reports");
        assert!(!probe.poll());
        assert!(!dir.path().join(TICKET_DIR_NAME).exists());

        std::fs::create_dir(dir.path().join(TICKET_DIR_NAME)).expect("mkdir");
        assert!(Store::open_reader(dir.path()).is_err());
        assert!(!probe.poll());
        assert!(files(dir.path()).is_empty());
    }

    #[test]
    fn a_corrupt_empty_or_newer_database_is_an_error() {
        let dir = root();
        std::fs::create_dir(dir.path().join(TICKET_DIR_NAME)).expect("mkdir");
        let path = database(dir.path());
        std::fs::write(&path, "not a database at all, whatever its name says").expect("write");
        let err = Store::open_reader(dir.path()).expect_err("corrupt");
        assert_eq!(err.kind, ErrorKind::Storage);
        assert!(err.message.contains("ticket.db"), "{}", err.message);
        std::fs::write(&path, "").expect("write");
        let err = Store::open_reader(dir.path()).expect_err("empty");
        assert!(
            err.message.contains("not a ticket database"),
            "{}",
            err.message
        );
        assert_eq!(std::fs::metadata(&path).expect("stat").len(), 0);

        std::fs::remove_file(&path).expect("rm");
        let store = Store::open(dir.path()).expect("open");
        store
            .conn()
            .pragma_update(None, "user_version", i64::from(STORAGE_SCHEMA_VERSION) + 1)
            .expect("bump");
        drop(store);
        let err = Store::open_reader(dir.path()).expect_err("newer");
        assert!(err.message.contains("does not match"), "{}", err.message);
    }

    /// An older database is migrated like any command would; a current one
    /// is opened without write access.
    #[test]
    fn the_reader_is_read_only_and_migrates_an_older_database() {
        let dir = root();
        crate::store::testing::create_at_version(dir.path(), STORAGE_SCHEMA_VERSION - 1)
            .expect("old database");
        let store = Store::open_reader(dir.path()).expect("reader");
        assert_eq!(
            store.schema_version().expect("version"),
            STORAGE_SCHEMA_VERSION
        );
        drop(store);
        let store = Store::open_reader(dir.path()).expect("reader");
        assert!(store.conn().execute("DELETE FROM tickets", ()).is_err());
    }

    /// The probe sees every commit, on any connection of this process,
    /// exactly once, and stays quiet on reads.
    #[test]
    fn the_probe_reports_commits_and_nothing_else() {
        let dir = root();
        let store = Store::open(dir.path()).expect("open");
        let mut probe = ChangeProbe::new(dir.path());
        assert!(probe.poll());
        assert!(!probe.poll());
        write(&store);
        assert!(probe.poll(), "a commit on another connection");
        assert!(!probe.poll());
        assert_eq!(store.ticket_count().expect("count"), 1);
        drop(Store::open_reader(dir.path()).expect("reader"));
        drop(Store::open(dir.path()).expect("second handle"));
        assert!(!probe.poll(), "reads and opens are not changes");
    }

    /// No transaction stays open between polls: a checkpoint can empty the
    /// WAL while a probe is alive.
    #[test]
    fn the_probe_never_blocks_a_checkpoint() {
        let dir = root();
        let store = Store::open(dir.path()).expect("open");
        let mut probe = ChangeProbe::new(dir.path());
        probe.poll();
        write(&store);
        probe.poll();
        let busy: i64 = store
            .conn()
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", (), |row| row.get(0))
            .expect("checkpoint");
        assert_eq!(busy, 0, "the probe blocked the checkpoint");
        let wal = database(dir.path()).with_extension("db-wal");
        assert_eq!(std::fs::metadata(wal).expect("stat wal").len(), 0);
    }

    /// A database swapped for another file, removed, or put back is a
    /// change each time, and the probe follows the new file.
    #[test]
    fn the_probe_follows_a_replaced_database() {
        let dir = root();
        drop(Store::open(dir.path()).expect("open"));
        let mut probe = ChangeProbe::new(dir.path());
        probe.poll();

        let away = dir.path().join("away");
        std::fs::rename(dir.path().join(TICKET_DIR_NAME), &away).expect("move away");
        assert!(probe.poll(), "the database went away");
        assert!(!probe.poll());
        assert!(!dir.path().join(TICKET_DIR_NAME).exists());

        let other = Store::open(dir.path()).expect("another database");
        assert!(probe.poll(), "another database took its place");
        assert!(!probe.poll());
        write(&other);
        assert!(probe.poll(), "and its commits are seen");
    }
}
