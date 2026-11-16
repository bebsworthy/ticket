//! Theme registry storage ops (TCK-0008, SPEC §4.5): the managed registry
//! tickets reference by slug.
//!
//! **Slugs are the stable identity.** `theme_add` derives one from the name
//! when `--slug` is absent (see [`derive_theme_slug`]); `theme_rename`
//! mutates display fields only (name/description/color — never the slug,
//! which is what makes ticket references rename-safe, Q-012); and
//! `theme_delete` is guarded while any ticket row still references the slug.
//!
//! **Delete guard** (TCK-0008 spec): live AND tombstoned referrers block (a
//! tombstone's data comes back on restore); purged rows are irrelevant —
//! automatically, because purge removes the row. The spec's illustrative SQL
//! (`… AND deleted_at IS NULL`) covers only the live half; the spec prose
//! ("Tombstoned tickets still block delete") and the ticket acceptance
//! decide the implemented form: `SELECT id, title FROM tickets WHERE theme
//! = ?` over all rows, ordered by `(created_at, id)` for deterministic id listing.
//! Logged in the journal as a spec-internal contradiction resolved in favor
//! of the prose.
//!
//! **Rename invariance (TCK-0005 spirit):** `theme_rename` never touches
//! the `tickets` table — no `modified_at` bump, no hash/revision recompute,
//! no mirror regeneration. Ticket rows are byte-identical across a rename;
//! pinned by tests here and at the binary level.
//!
//! **Color** (spec): stored `#rrggbb`, validated `^#[0-9a-f]{6}$` with hex
//! digits case-folded first (`#A1B2C3` and `#a1b2c3` are the same color;
//! the stored form is always lowercase). Only the web UI consumes it (M3);
//! the CLI renders it, no color logic beyond validation.
//!
//! **Unicode in derivation:** the spec keeps `[a-z0-9]+` runs from the
//! Unicode-lowercased name; non-ASCII characters are NOT transliterated —
//! they fold to separators (`"Café Latte"` → `caf-latte`, `"Ünïcödé"` →
//! empty → the `--slug` error). Documented choice: no dependency, purely
//! deterministic.

use rusqlite::{params, Connection};
use serde_json::json;

use crate::error::{ErrorKind, TicketError};
use crate::model::Theme;

use super::Store;

/// Maximum slug length (TCK-0008 spec: max 32 chars).
const SLUG_MAX: usize = 32;

/// Longest-common-prefix length for an existing slug to count as "similar"
/// in collision suggestions (chosen here: deterministic, dependency-free).
const SUGGESTION_MIN_PREFIX: usize = 3;

/// How many similar slugs the collision error suggests at most.
const SUGGESTION_MAX: usize = 3;

/// Input for [`Store::theme_add`]: everything `theme add` accepts. `name`
/// is required (non-empty after trim, single line — validated here); `slug`
/// is derived from the name when `None`; `description`/`color` are stored
/// as given (`color` validated, hex case-folded).
#[derive(Debug, Clone)]
pub struct NewTheme {
    pub name: String,
    /// Explicit slug; `None` (or empty) means "derive from the name".
    pub slug: Option<String>,
    pub description: Option<String>,
    pub color: Option<String>,
}

/// A merge-patch over a theme's display fields (`theme rename`): each entry
/// is the *new* value; `Some(None)` on an optional field means "clear";
/// `None` on the outer level means "flag absent, keep". The slug is not
/// patchable by construction (rename never changes it).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThemePatch {
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub color: Option<Option<String>>,
}

impl ThemePatch {
    /// True when no field is present (rename refuses: nothing to change).
    pub fn is_empty(&self) -> bool {
        *self == ThemePatch::default()
    }
}

/// One row of [`Store::themes_list`]: the theme plus how many ticket rows
/// reference its slug. `tickets` includes tombstoned tickets — it is the
/// delete-guard number, so an agent reading the table knows whether
/// `theme delete` will be refused. `live` counts only non-deleted rows
/// (TCK-0028's web `usage` column: what a human means by "in use"; a
/// tombstoned referrer blocks delete but is not active use).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeUsage {
    pub theme: Theme,
    pub tickets: i64,
    /// Non-deleted referrers only (see the struct docs).
    pub live: i64,
}

/// Derive a slug from a theme name (TCK-0008 spec): trim, lowercase, keep
/// the `[a-z0-9]+` runs, join with `-` (joining runs makes repeats and
/// leading/trailing dashes impossible by construction). Empty result means
/// the name folds to nothing — the caller errors asking for `--slug`.
pub fn derive_theme_slug(name: &str) -> String {
    let lowered = name.trim().to_lowercase();
    let mut slug = String::new();
    let mut in_run = false;
    for ch in lowered.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            if !in_run && !slug.is_empty() {
                slug.push('-');
            }
            slug.push(ch);
            in_run = true;
        } else {
            in_run = false;
        }
    }
    slug
}

/// The checks of [`Store::theme_add`] that need no database (TCK-5cra:
/// `theme add` runs them before the mirror lock and the theme pass, so a
/// refused name, slug or color writes nothing): the name, the explicit
/// or derived slug and its rules, the color.
pub fn validate_new_theme(input: &NewTheme) -> Result<ValidTheme, TicketError> {
    let name = validate_theme_name(&input.name)?;
    let slug = match input.slug.as_deref() {
        Some(explicit) => {
            let explicit = explicit.trim();
            if explicit.is_empty() {
                return Err(invalid_slug_error(""));
            }
            validate_explicit_slug(explicit)?;
            explicit.to_string()
        }
        None => {
            let derived = derive_theme_slug(&name);
            if derived.is_empty() {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "cannot derive a slug from name {name:?} (no [a-z0-9] characters \
                         after folding) — pass an explicit --slug"
                    ),
                )
                .with_details(json!({ "name": name })));
            }
            let len = derived.chars().count();
            if len > SLUG_MAX {
                return Err(TicketError::new(
                    ErrorKind::Invalid,
                    format!(
                        "derived slug {derived:?} is {len} characters (max {SLUG_MAX}) — \
                         pass an explicit --slug"
                    ),
                )
                .with_details(json!({ "derived": derived, "max": SLUG_MAX })));
            }
            derived
        }
    };
    let color = match &input.color {
        Some(raw) => Some(validate_color(raw)?),
        None => None,
    };
    Ok(ValidTheme {
        name,
        slug,
        description: input.description.clone(),
        color,
    })
}

/// [`validate_new_theme`]'s result: the stored forms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidTheme {
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    pub color: Option<String>,
}

/// The checks of [`Store::theme_rename`] that need no database (an empty
/// patch, the name, the color) — run before the theme pass (TCK-5cra).
pub fn validate_theme_patch(patch: &ThemePatch) -> Result<(), TicketError> {
    if patch.is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "nothing to change — pass --name, --description, or --color (the slug is the \
             stable identity and never changes)",
        ));
    }
    if let Some(name) = &patch.name {
        validate_theme_name(name)?;
    }
    if let Some(Some(color)) = &patch.color {
        validate_color(color)?;
    }
    Ok(())
}

impl Store {
    /// Add a theme. Slug: explicit (validated `^[a-z0-9][a-z0-9-]*$`, max
    /// 32 chars) or derived from the name; a derived slug over 32 chars
    /// errors asking for `--slug` (no silent truncation). Collisions are
    /// `Conflict` with up to [`SUGGESTION_MAX`] similar existing slugs in
    /// the message and `details.suggestions`. Check + INSERT run in one
    /// `BEGIN IMMEDIATE` transaction, so concurrent adds of the same slug
    /// serialize and the loser gets the Conflict.
    pub fn theme_add(&self, input: NewTheme) -> Result<Theme, TicketError> {
        let ValidTheme {
            name,
            slug,
            description,
            color,
        } = validate_new_theme(&input)?;

        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            if let Some(existing) = fetch_theme(conn, &slug)? {
                return Err(theme_exists_error(conn, &slug, &existing));
            }
            conn.execute(
                "INSERT INTO themes (slug, name, description, color) VALUES (?1, ?2, ?3, ?4)",
                params![slug, name, description, color],
            )?;
            fetch_theme(conn, &slug)?.ok_or_else(|| {
                TicketError::new(
                    ErrorKind::Storage,
                    format!("theme {slug:?} vanished right after being inserted"),
                )
            })
        })();
        self.finish_tx(result)
    }

    /// Rename a theme: mutates `name`/`description`/`color` ONLY — the slug
    /// (and therefore every `tickets.theme` reference) is untouched; no
    /// ticket row is read or written. An empty patch is `Invalid`; an
    /// unknown slug is `NotFound`. Returns `(before, after)` so callers can
    /// render `changed:` lines.
    pub fn theme_rename(
        &self,
        slug: &str,
        patch: &ThemePatch,
    ) -> Result<(Theme, Theme), TicketError> {
        validate_theme_patch(patch)?;

        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let old = fetch_theme(conn, slug)?.ok_or_else(|| theme_not_found_error(slug))?;
            let mut next = old.clone();
            if let Some(name) = &patch.name {
                next.name = validate_theme_name(name)?;
            }
            if let Some(value) = &patch.description {
                next.description = value.clone();
            }
            if let Some(value) = &patch.color {
                next.color = value.clone();
            }
            conn.execute(
                "UPDATE themes SET name = ?1, description = ?2, color = ?3 WHERE slug = ?4",
                params![next.name, next.description, next.color, slug],
            )?;
            let new = fetch_theme(conn, slug)?.ok_or_else(|| {
                TicketError::new(
                    ErrorKind::Storage,
                    format!("theme {slug:?} vanished right after being renamed"),
                )
            })?;
            Ok((old, new))
        })();
        self.finish_tx(result)
    }

    /// Delete a theme. Guarded: any ticket row (live or tombstoned)
    /// referencing the slug blocks with `Conflict` listing the referrer ids
    /// (markdown mode renders them as bullets — the ids are in the error
    /// message with `- ` prefixes); purged referrers don't exist and never
    /// block. Returns the deleted theme for the summary. Recovery after a
    /// successful delete is re-adding the same slug (`ticket theme add
    /// <name> --slug <slug>`), documented in the delete help text.
    pub fn theme_delete(&self, slug: &str) -> Result<Theme, TicketError> {
        let conn = &self.conn;
        conn.execute("BEGIN IMMEDIATE", ())?;
        let result = (|| {
            let theme = delete_guard(conn, slug)?;
            conn.execute("DELETE FROM themes WHERE slug = ?1", params![slug])?;
            Ok(theme)
        })();
        self.finish_tx(result)
    }

    /// TCK-5cra: [`Store::theme_add`]'s collision refusal, read-only —
    /// the same error, before the theme pass runs.
    pub fn theme_add_check(&self, slug: &str) -> Result<(), TicketError> {
        match fetch_theme(&self.conn, slug)? {
            Some(existing) => Err(theme_exists_error(&self.conn, slug, &existing)),
            None => Ok(()),
        }
    }

    /// TCK-5cra: [`Store::theme_rename`]'s unknown-slug refusal,
    /// read-only.
    pub fn theme_rename_check(&self, slug: &str) -> Result<(), TicketError> {
        fetch_theme(&self.conn, slug)?
            .map(|_| ())
            .ok_or_else(|| theme_not_found_error(slug))
    }

    /// TCK-5cra: [`Store::theme_delete`]'s refusals (unknown slug, still
    /// referenced), read-only.
    pub fn theme_delete_check(&self, slug: &str) -> Result<(), TicketError> {
        delete_guard(&self.conn, slug).map(|_| ())
    }

    /// Every theme with its referrer counts, ordered by slug (deterministic;
    /// the seeded registry means this is never empty on a healthy project).
    /// `tickets` counts ALL ticket rows referencing the slug — the
    /// delete-guard number, tombstones included; `live` counts only
    /// non-deleted referrers (TCK-0028's `usage`).
    pub fn themes_list(&self) -> Result<Vec<ThemeUsage>, TicketError> {
        let conn = &self.conn;
        let mut stmt = conn.prepare(
            "SELECT t.slug, t.name, t.description, t.color, COUNT(k.id) AS tickets, \
             COALESCE(SUM(CASE WHEN k.id IS NOT NULL AND k.deleted_at IS NULL THEN 1 ELSE 0 END), 0) AS live \
             FROM themes t LEFT JOIN tickets k ON k.theme = t.slug \
             GROUP BY t.slug ORDER BY t.slug",
        )?;
        let rows = stmt
            .query_map((), |row| {
                Ok(ThemeUsage {
                    theme: Theme {
                        slug: row.get("slug")?,
                        name: row.get("name")?,
                        description: row.get("description")?,
                        color: row.get("color")?,
                    },
                    tickets: row.get("tickets")?,
                    live: row.get("live")?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

// --- row helpers -----------------------------------------------------------------

/// Fetch one theme by slug (`Ok(None)` when absent).
fn fetch_theme(conn: &Connection, slug: &str) -> Result<Option<Theme>, TicketError> {
    let mut stmt =
        conn.prepare("SELECT slug, name, description, color FROM themes WHERE slug = ?1")?;
    let mut rows = stmt.query(params![slug])?;
    match rows.next()? {
        Some(row) => Ok(Some(Theme {
            slug: row.get("slug")?,
            name: row.get("name")?,
            description: row.get("description")?,
            color: row.get("color")?,
        })),
        None => Ok(None),
    }
}

/// The delete refusals: the theme, or `NotFound` / the in-use `Conflict`
/// listing every referrer (live and tombstoned).
fn delete_guard(conn: &Connection, slug: &str) -> Result<Theme, TicketError> {
    let theme = fetch_theme(conn, slug)?.ok_or_else(|| theme_not_found_error(slug))?;
    let mut stmt =
        conn.prepare("SELECT id, title FROM tickets WHERE theme = ?1 ORDER BY created_at, id")?;
    let referrers: Vec<(String, String)> = stmt
        .query_map(params![slug], |row| Ok((row.get("id")?, row.get("title")?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !referrers.is_empty() {
        return Err(theme_in_use_error(slug, &referrers));
    }
    Ok(theme)
}

// --- validation ------------------------------------------------------------------

/// Theme names mirror ticket titles: one non-empty line. Returns the
/// trimmed name (the stored form — whitespace around a display name is
/// shell noise, not data).
pub(crate) fn validate_theme_name(name: &str) -> Result<String, TicketError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "theme name cannot be empty (one line, non-blank)",
        ));
    }
    if trimmed.contains('\n') || trimmed.contains('\r') {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "theme name must be a single line (no newline characters)",
        ));
    }
    Ok(trimmed.to_string())
}

/// Validate an explicit slug against `^[a-z0-9][a-z0-9-]*$`, max
/// [`SLUG_MAX`] chars. Trailing dashes are allowed (the spec regex does);
/// a leading dash, uppercase letters, other characters, and over-length
/// are `Invalid`. Case-sensitive like every other enum-ish value here.
pub(crate) fn validate_explicit_slug(slug: &str) -> Result<(), TicketError> {
    let len = slug.chars().count();
    let first_ok = slug
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest_ok = slug
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if len == 0 || len > SLUG_MAX || !first_ok || !rest_ok {
        return Err(invalid_slug_error(slug));
    }
    Ok(())
}

/// The shared invalid-slug error (charset + length in one message).
fn invalid_slug_error(slug: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "invalid slug {slug:?}: must match ^[a-z0-9][a-z0-9-]*$ (lowercase letters, digits, \
             hyphens; no leading hyphen) and be at most {SLUG_MAX} characters"
        ),
    )
    .with_details(json!({ "slug": slug, "max": SLUG_MAX }))
}

/// Validate a color and canonicalize it: hex digits are case-folded first,
/// so `#A1B2C3` is accepted and stored as `#a1b2c3` (the spec's stored form
/// `#rrggbb` is lowercase). Returns the canonical form.
pub(crate) fn validate_color(raw: &str) -> Result<String, TicketError> {
    let lowered = raw.to_lowercase();
    let digits = lowered.strip_prefix('#').unwrap_or("");
    let valid = lowered.starts_with('#')
        && digits.len() == 6
        && digits
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
    if valid {
        Ok(lowered)
    } else {
        Err(invalid_color_error(raw))
    }
}

/// The shared invalid-color error.
fn invalid_color_error(raw: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "invalid color {raw:?}: must be #rrggbb — '#' plus six hex digits (case-insensitive, \
             stored lowercase)"
        ),
    )
    .with_details(json!({ "color": raw }))
}

// --- error composers --------------------------------------------------------------

/// `theme 'x' not found` (rename/delete on an unknown slug).
fn theme_not_found_error(slug: &str) -> TicketError {
    TicketError::new(
        ErrorKind::NotFound,
        format!("theme {slug:?} not found — `ticket theme list` shows the registry"),
    )
    .with_details(json!({ "theme": slug }))
}

/// The collision error, with similar existing slugs as suggestions (see
/// [`similar_slugs`]).
fn theme_exists_error(conn: &Connection, slug: &str, existing: &Theme) -> TicketError {
    let suggestions = similar_slugs(conn, slug);
    let mut message = format!("theme {slug:?} already exists (name: {:?})", existing.name);
    if suggestions.is_empty() {
        message.push_str(" — see `ticket theme list`");
    } else {
        message.push_str(&format!(" — similar: {}", suggestions.join(", ")));
    }
    TicketError::new(ErrorKind::Conflict, message)
        .with_details(json!({ "theme": slug, "suggestions": suggestions }))
}

/// Existing slugs "similar" to `slug`: longest-common-prefix length ≥
/// [`SUGGESTION_MIN_PREFIX`], ranked by prefix length (desc) then
/// lexicographically, capped at [`SUGGESTION_MAX`]. The colliding slug
/// itself is excluded — the message already names it.
fn similar_slugs(conn: &Connection, slug: &str) -> Vec<String> {
    let slugs: Vec<String> = conn
        .prepare("SELECT slug FROM themes")
        .and_then(|mut stmt| {
            stmt.query_map((), |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap_or_default();
    let mut scored: Vec<(usize, String)> = slugs
        .into_iter()
        .filter(|other| other != slug)
        .map(|other| (common_prefix_len(slug, &other), other))
        .filter(|(len, _)| *len >= SUGGESTION_MIN_PREFIX)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored
        .into_iter()
        .take(SUGGESTION_MAX)
        .map(|(_, other)| other)
        .collect()
}

/// Longest common prefix length of two slugs (char-wise).
fn common_prefix_len(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count()
}

/// The delete-guard error: names the count, lists every referrer as a
/// `- <id> · <title>` bullet (markdown mode prints the message verbatim
/// under `error:`), and points at the escape hatches.
fn theme_in_use_error(slug: &str, referrers: &[(String, String)]) -> TicketError {
    let mut message = format!(
        "theme {slug:?} is referenced by {} ticket(s) — reassign or delete them first:",
        referrers.len()
    );
    for (id, title) in referrers {
        message.push_str(&format!("\n- {id} · {title}"));
    }
    message.push_str(
        "\n(reassign: `ticket task <ID> update` with {\"theme\": …} or {\"theme\": null}; \
         purging the tickets also clears their references)",
    );
    TicketError::new(ErrorKind::Conflict, message).with_details(json!({
        "theme": slug,
        "referrers": referrers
            .iter()
            .map(|(id, title)| json!({ "id": id, "title": title }))
            .collect::<Vec<_>>(),
    }))
}
