//! Mirror baselines for the values that never move the revision
//! (TCK-0132, beside TCK-0116's `mirror_parents`): `mirror_lines` records
//! the `blocks:`/`related:` lists and the `deleted:` stamp last GENERATED
//! into each `ticket.md`, and `mirror_themes` the fields last generated
//! into each `<task_dir>/_themes/<slug>.toml`. The importer diffs a hand
//! edit against these (a 3-way merge with the database's current value),
//! so a DB-side change the file has not caught up with is never mistaken
//! for the human reverting it. Pure bookkeeping: never revision-covered,
//! never surfaced.

use std::collections::HashMap;

use rusqlite::{params, OptionalExtension};

use crate::error::TicketError;
use crate::model::Theme;

use super::Store;

/// One ticket's generated link/tombstone lines (the `mirror_lines` row).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GeneratedLines {
    pub blocks: Vec<String>,
    pub related: Vec<String>,
    /// The `deleted:` stamp, `None` for a live ticket's file.
    pub deleted: Option<String>,
}

fn join(ids: &[String]) -> String {
    ids.join(" ")
}

fn split(raw: &str) -> Vec<String> {
    raw.split_whitespace().map(str::to_string).collect()
}

impl Store {
    /// Record the lines just written to `ticket`'s ticket.md.
    pub fn mirror_lines_record(
        &self,
        ticket: &str,
        lines: &GeneratedLines,
    ) -> Result<(), TicketError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO mirror_lines (ticket, blocks, related, deleted) \
             VALUES (?1, ?2, ?3, ?4)",
            params![
                ticket,
                join(&lines.blocks),
                join(&lines.related),
                lines.deleted.as_deref().unwrap_or("")
            ],
        )?;
        Ok(())
    }

    /// The lines last written to `ticket`'s ticket.md, `None` when nothing
    /// was recorded (a pre-v14 generation, an adopted file).
    pub fn mirror_lines_generated(
        &self,
        ticket: &str,
    ) -> Result<Option<GeneratedLines>, TicketError> {
        let row: Option<(String, String, String)> = self
            .conn
            .query_row(
                "SELECT blocks, related, deleted FROM mirror_lines WHERE ticket = ?1",
                [ticket],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        Ok(row.map(|(blocks, related, deleted)| GeneratedLines {
            blocks: split(&blocks),
            related: split(&related),
            deleted: (!deleted.is_empty()).then_some(deleted),
        }))
    }

    /// Record the fields just written to a theme's `_themes/<slug>.toml`.
    pub fn mirror_theme_record(&self, theme: &Theme) -> Result<(), TicketError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO mirror_themes (slug, name, description, color) \
             VALUES (?1, ?2, ?3, ?4)",
            params![theme.slug, theme.name, theme.description, theme.color],
        )?;
        Ok(())
    }

    /// Drop a theme's baseline (its file was removed, or its deletion
    /// propagated).
    pub fn mirror_theme_forget(&self, slug: &str) -> Result<(), TicketError> {
        self.conn
            .execute("DELETE FROM mirror_themes WHERE slug = ?1", [slug])?;
        Ok(())
    }

    /// Every theme baseline, by slug (one read per pass).
    pub fn mirror_themes_all(&self) -> Result<HashMap<String, Theme>, TicketError> {
        let mut stmt = self
            .conn
            .prepare("SELECT slug, name, description, color FROM mirror_themes")?;
        let rows = stmt
            .query_map((), |row| {
                Ok(Theme {
                    slug: row.get(0)?,
                    name: row.get(1)?,
                    description: row.get(2)?,
                    color: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .map(|theme| (theme.slug.clone(), theme))
            .collect())
    }
}
