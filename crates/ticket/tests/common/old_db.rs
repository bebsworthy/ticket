//! TCK-zx2w: genuine old databases for upgrade tests. A test builds its
//! project at the current schema (through the real write paths, so the
//! mirror and its bookkeeping are realistic), then [`rebuild_at_version`]
//! swaps the database for a genuine schema-`version` one made by
//! `ticket::store::testing::create_at_version` and copies the rows over.
//! Tables and columns that version does not have are left behind — no
//! hand-kept `DROP` list.

use std::fs;
use std::path::Path;

use rusqlite::Connection;

/// Replace `<root>/.ticket/ticket.db` with a schema-`version` database
/// holding the same rows (only the tables and columns `version` has; its
/// own seeded rows give way to the copied ones). No `Store` may be open on
/// the project.
pub fn rebuild_at_version(root: &Path, version: u32) {
    let db = root.join(".ticket/ticket.db");
    let old = root.join(".ticket/ticket.db.current");
    for suffix in ["-wal", "-shm"] {
        let side = root.join(format!(".ticket/ticket.db{suffix}"));
        assert!(
            !side.exists(),
            "close every store first: {} exists",
            side.display()
        );
    }
    fs::rename(&db, &old).expect("set the current database aside");
    ticket::store::testing::create_at_version(root, version).expect("create old database");

    let conn = Connection::open(&db).expect("open old database");
    // FKs off while the tables fill in whatever order they list in.
    conn.execute_batch("PRAGMA foreign_keys=OFF;")
        .expect("fks off");
    conn.execute(
        "ATTACH DATABASE ?1 AS current",
        [old.to_str().expect("utf8 path")],
    )
    .expect("attach");
    let tables: Vec<(String, String)> = conn
        .prepare(
            "SELECT name, type FROM pragma_table_list WHERE schema = 'main' \
             AND type IN ('table', 'virtual') AND name NOT LIKE 'sqlite_%'",
        )
        .expect("prepare tables")
        .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("tables")
        .collect::<rusqlite::Result<_>>()
        .expect("table rows");
    for (table, kind) in tables {
        let columns: Vec<String> = conn
            .prepare(&format!(
                "SELECT name FROM main.pragma_table_info('{table}')"
            ))
            .expect("prepare columns")
            .query_map((), |row| row.get(0))
            .expect("columns")
            .collect::<rusqlite::Result<_>>()
            .expect("column rows");
        let mut list = columns
            .iter()
            .map(|column| format!("\"{column}\""))
            .collect::<Vec<_>>()
            .join(", ");
        if kind == "virtual" {
            // fts5: keep the rowids, so a later owner-map backfill sees
            // the same rows the current database had.
            list = format!("rowid, {list}");
        }
        conn.execute_batch(&format!(
            "DELETE FROM main.\"{table}\"; \
             INSERT INTO main.\"{table}\" ({list}) SELECT {list} FROM current.\"{table}\";"
        ))
        .unwrap_or_else(|err| panic!("copy {table}: {err}"));
    }
    conn.execute("DETACH DATABASE current", ()).expect("detach");
    drop(conn);
    fs::remove_file(&old).expect("remove the current database");
    for suffix in ["-wal", "-shm"] {
        let _ = fs::remove_file(root.join(format!(".ticket/ticket.db.current{suffix}")));
    }
}
