//! `ticket theme …` command implementations (TCK-0008, SPEC §4.5): the
//! per-project theme registry tickets reference by slug.
//!
//! Output shapes (this ticket's frozen choices, logged in its journal):
//! - `add`/`rename`/`delete` print one-line summaries in the established
//!   convention — `theme added: <slug> (<name>)`, `theme updated: <slug>
//!   (<name>)` + `changed: field: old -> new` lines (rename may change any
//!   display field, so the verb is "updated"), `theme deleted: <slug>`.
//! - `list` renders a markdown table `| slug | name | description | color |
//!   tickets |` (absent optionals are `-`, pipes escaped) and, under
//!   `--json`, an array of `{slug, name, description, color, tickets}`
//!   rows — the [`crate::model::Theme`] fields plus the referrer count
//!   (live + tombstoned, the delete-guard number). The API twin
//!   ([`list_usage_with`], TCK-0028) adds `usage` — the non-deleted count —
//!   for the web manager's "in use" column; the CLI shape stays pinned.
//! - Theme ops never touch ticket rows. Since TCK-0132 the registry is
//!   mirrored as `<task_dir>/_themes/<slug>.toml` ([`crate::mirror::themes`]):
//!   every op holds the mirror lock, imports pending theme-file changes
//!   first (the import-before-write rule), then writes or removes its
//!   theme's file — a hand-edited file is never overwritten (a conflict
//!   warning, exit 2). TCK-5cra: an op that is refused anyway (bad input,
//!   unknown slug, collision) is refused before that pass and writes
//!   nothing ([`refuse_early`]).
//!
//! Rename semantics (Q-012, kept visible in `theme rename --help`): the
//! slug is the stable identity; rename mutates display fields only, which
//! is exactly what makes `tickets.theme` references rename-safe.

use serde_json::{json, Value};

use crate::cli::{CliContext, ThemeCommand};
use crate::consts::FAILED_COMMAND_KEEPS_PENDING_IMPORTS;
use crate::envelope::Output;
use crate::error::TicketError;
use crate::mirror::{self, themes};
use crate::model::Theme;
use crate::project::resolution::{resolve, ResolvedProject};
use crate::server::events;
use crate::store::{NewTheme, ThemePatch};

/// `ticket theme list|add|rename|delete` dispatch.
pub fn cmd_theme(command: &ThemeCommand, ctx: &CliContext) -> Result<Output, TicketError> {
    match command {
        ThemeCommand::List => list_with(&resolve(ctx)?),
        ThemeCommand::Add {
            name,
            slug,
            description,
            color,
        } => add_with(
            &resolve(ctx)?,
            NewTheme {
                name: name.clone(),
                slug: slug.clone(),
                description: optional_text(description),
                color: optional_text(color),
            },
        ),
        ThemeCommand::Rename {
            slug,
            name,
            description,
            color,
        } => rename_with(
            &resolve(ctx)?,
            slug,
            ThemePatch {
                name: name.clone(),
                description: clearable_text(description),
                color: clearable_text(color),
            },
        ),
        ThemeCommand::Delete { slug } => delete_with(&resolve(ctx)?, slug),
    }
}

/// Flag normalization for `add`: an empty `--description`/`--color` means
/// "not set" (stored NULL), like omitting the flag.
fn optional_text(value: &Option<String>) -> Option<String> {
    match value.as_deref() {
        None | Some("") => None,
        Some(text) => Some(text.to_string()),
    }
}

/// Flag normalization for `rename`: `--description ""` / `--color ""` mean
/// "clear the field" (`Some(None)`), any other value sets it.
fn clearable_text(value: &Option<String>) -> Option<Option<String>> {
    value.as_deref().map(|text| match text {
        "" => None,
        text => Some(text.to_string()),
    })
}

/// `theme add` — derivation/collision errors come from the store; success
/// prints the one-line summary and the theme object as the JSON payload.
pub fn add_with(resolved: &ResolvedProject, input: NewTheme) -> Result<Output, TicketError> {
    let valid = crate::store::validate_new_theme(&input)?;
    let _lock = mirror::lock::acquire(resolved)?;
    refuse_early(
        resolved,
        &valid.slug,
        resolved.store.theme_add_check(&valid.slug),
    )?;
    let pre = themes::pass(resolved, themes::Phase::All)?;
    let theme = resolved.store.theme_add(input)?;
    events::emit(resolved, events::Change::theme("created", &theme.slug));
    let post = themes::regenerate(resolved, &theme.slug)?;
    Ok(with_mirror(
        Output::new(
            format!("theme added: {} ({})", theme.slug, theme.name),
            theme_json(&theme),
        ),
        pre,
        post,
    ))
}

/// TCK-5cra: a failing theme op writes nothing — the theme pass (which
/// imports theme-file changes and exports missing files, the seeded
/// registry included on first use) runs only once the store's read-only
/// `check` passes, or when a pending theme-file change of `slug` may
/// change the verdict ([`FAILED_COMMAND_KEEPS_PENDING_IMPORTS`]); the
/// store op re-checks after the pass either way.
fn refuse_early(
    resolved: &ResolvedProject,
    slug: &str,
    check: Result<(), TicketError>,
) -> Result<(), TicketError> {
    let Err(err) = check else {
        return Ok(());
    };
    if FAILED_COMMAND_KEEPS_PENDING_IMPORTS && themes::pending_slugs(resolved)?.contains(slug) {
        return Ok(());
    }
    Err(err)
}

/// The theme ops' mirror channels (TCK-0132): imported theme-file changes
/// as notes, conflicts (the pre-pass's and the op's own file) as warnings.
fn with_mirror(
    out: Output,
    pre: themes::ThemePass,
    post: Option<mirror::ConflictRecord>,
) -> Output {
    let notes: Vec<String> = pre
        .imported
        .iter()
        .map(|note| note.markdown_line())
        .collect();
    let warnings: Vec<String> = pre
        .conflicts
        .iter()
        .chain(post.iter())
        .map(mirror::conflict_warning)
        .collect();
    out.with_warnings(warnings).with_notes(notes)
}

/// `theme rename` — summary line plus `changed:` entries (name,
/// description, color; `(none)` for absent optionals), the same convention
/// ticket mutations use.
pub fn rename_with(
    resolved: &ResolvedProject,
    slug: &str,
    patch: ThemePatch,
) -> Result<Output, TicketError> {
    crate::store::validate_theme_patch(&patch)?;
    let _lock = mirror::lock::acquire(resolved)?;
    refuse_early(resolved, slug, resolved.store.theme_rename_check(slug))?;
    let pre = themes::pass(resolved, themes::Phase::All)?;
    let (old, new) = resolved.store.theme_rename(slug, &patch)?;
    events::emit(resolved, events::Change::theme("updated", &new.slug));
    let post = themes::regenerate(resolved, &new.slug)?;
    let changed = changed_entries(&old, &new);
    let mut markdown = format!("theme updated: {} ({})", new.slug, new.name);
    for entry in &changed {
        markdown.push_str(&format!("\nchanged: {entry}"));
    }
    Ok(with_mirror(
        Output::new(
            markdown,
            json!({ "theme": theme_json(&new), "changed": changed }),
        ),
        pre,
        post,
    ))
}

/// `theme deleted: <slug>` (recovery via re-add is documented in the
/// delete help text).
pub fn delete_with(resolved: &ResolvedProject, slug: &str) -> Result<Output, TicketError> {
    let _lock = mirror::lock::acquire(resolved)?;
    refuse_early(resolved, slug, resolved.store.theme_delete_check(slug))?;
    let pre = themes::pass(resolved, themes::Phase::All)?;
    let theme = resolved.store.theme_delete(slug)?;
    events::emit(resolved, events::Change::theme("deleted", &theme.slug));
    let post = themes::forget(resolved, &theme.slug)?;
    Ok(with_mirror(
        Output::new(
            format!("theme deleted: {}", theme.slug),
            json!({ "deleted": theme.slug }),
        ),
        pre,
        post,
    ))
}

/// `theme list` — the registry table (never empty on a healthy project:
/// nine themes are seeded at init, TCK-0002). The JSON rows carry the
/// delete-guard `tickets` count only (live + tombstoned) — the CLI shape
/// is pinned; the web `usage` column lives on the API twin below.
pub fn list_with(resolved: &ResolvedProject) -> Result<Output, TicketError> {
    let rows = resolved.store.themes_list()?;
    let data: Vec<Value> = rows
        .iter()
        .map(|row| {
            let mut value = theme_json(&row.theme);
            value["tickets"] = json!(row.tickets);
            value
        })
        .collect();
    Ok(Output::new(list_markdown(&rows), Value::Array(data)))
}

/// `GET /api/themes` (TCK-0028's theme manager): the same rows as
/// [`list_with`] plus `usage` — the NON-deLETED referrer count (what the
/// manager table shows as "in use"; `tickets` stays alongside it as the
/// delete-guard number, tombstones included).
pub fn list_usage_with(resolved: &ResolvedProject) -> Result<Output, TicketError> {
    let rows = resolved.store.themes_list()?;
    let data: Vec<Value> = rows
        .iter()
        .map(|row| {
            let mut value = theme_json(&row.theme);
            value["tickets"] = json!(row.tickets);
            value["usage"] = json!(row.live);
            value
        })
        .collect();
    Ok(Output::new(list_markdown(&rows), Value::Array(data)))
}

/// The shared `theme list` markdown table (both list cores render it; the
/// API consumes only the JSON channel).
fn list_markdown(rows: &[crate::store::ThemeUsage]) -> String {
    if rows.is_empty() {
        return "no themes — `ticket theme add <name>` creates the first one".to_string();
    }
    let mut table = String::from(
        "| slug | name | description | color | tickets |\n| --- | --- | --- | --- | --- |",
    );
    for row in rows {
        table.push_str(&format!(
            "\n| {} | {} | {} | {} | {} |",
            cell(&row.theme.slug),
            cell(&row.theme.name),
            optional_cell(&row.theme.description),
            optional_cell(&row.theme.color),
            row.tickets
        ));
    }
    table
}

/// The `field: old -> new` entry per display field that differs (order:
/// name, description, color; `(none)` for absent optional fields).
fn changed_entries(old: &Theme, new: &Theme) -> Vec<String> {
    fn optional(value: &Option<String>) -> &str {
        value.as_deref().unwrap_or("(none)")
    }
    let mut entries = Vec::new();
    if old.name != new.name {
        entries.push(format!("name: {} -> {}", old.name, new.name));
    }
    if old.description != new.description {
        entries.push(format!(
            "description: {} -> {}",
            optional(&old.description),
            optional(&new.description)
        ));
    }
    if old.color != new.color {
        entries.push(format!(
            "color: {} -> {}",
            optional(&old.color),
            optional(&new.color)
        ));
    }
    entries
}

/// One theme as the JSON payload base (field order here is fixed; the
/// `Value` map serializes alphabetically, same as every other payload).
fn theme_json(theme: &Theme) -> Value {
    json!({
        "slug": theme.slug,
        "name": theme.name,
        "description": theme.description,
        "color": theme.color,
    })
}

/// One markdown table cell: pipes are escaped so a `|` inside a name or
/// description cannot split the column.
fn cell(value: &str) -> String {
    value.replace('|', "\\|")
}

/// An optional field's cell: `-` when absent.
fn optional_cell(value: &Option<String>) -> String {
    value
        .as_deref()
        .map(cell)
        .unwrap_or_else(|| "-".to_string())
}
