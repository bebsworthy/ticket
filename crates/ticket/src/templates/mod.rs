//! Ticket templates (TCK-e97g, SPEC §4.9): the files of
//! `<task_dir>/_templates/`, which a new ticket can start from.
//!
//! `<name>.md` is the description, with optional frontmatter (title, status,
//! theme, release); `<name>.spec.md` beside it is the spec, and must be a
//! skeleton ([`crate::skeleton`]), so that an untouched one counts as blank.
//! The files are the authority, as documents are: no table, no import, no
//! mirror row; they are read when they are used.

use std::collections::{BTreeSet, HashSet};
use std::fs::File;
use std::io::{ErrorKind as IoErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::cli::{CliContext, TemplateCommand};
use crate::consts::TEMPLATES_DIR;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::hashes::canonicalize_document;
use crate::model::TicketStatus;
use crate::project::resolution::{resolve, ResolvedProject};
use crate::render::cell;
use crate::skeleton;
use crate::store;

/// The longest template name.
const NAME_MAX: usize = 40;

/// The largest template file.
const FILE_MAX: u64 = 64 * 1024;

/// Names whose file git would not treat as a plain file: the task dir's
/// `.gitignore` leaves out every `questions.md`, and every `ticket.md` has
/// the merge driver.
const RESERVED: [&str; 2] = ["questions", "ticket"];

/// The ones `ticket init` and `ticket template install` write.
const BUILTIN: [(&str, &str); 6] = [
    ("bug.md", include_str!("builtin/bug.md")),
    ("bug.spec.md", include_str!("builtin/bug.spec.md")),
    ("feature.md", include_str!("builtin/feature.md")),
    ("feature.spec.md", include_str!("builtin/feature.spec.md")),
    ("spike.md", include_str!("builtin/spike.md")),
    ("spike.spec.md", include_str!("builtin/spike.spec.md")),
];

/// One template. A field it does not set is null.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Template {
    pub name: String,
    pub title: String,
    pub status: Option<TicketStatus>,
    pub theme: Option<String>,
    pub release: Option<u32>,
    pub description: String,
    /// `None` without a `<name>.spec.md`.
    pub spec: Option<String>,
    /// Why it cannot be used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// The frontmatter of `<name>.md`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Frontmatter {
    title: Option<String>,
    status: Option<String>,
    theme: Option<String>,
    release: Option<u32>,
}

// --- reading -------------------------------------------------------------------

/// Every template by name, the ones with a problem included.
pub fn load_all(resolved: &ResolvedProject) -> Result<Vec<Template>, TicketError> {
    let Some(dir) = existing_dir(&resolved.task_dir)? else {
        return Ok(Vec::new());
    };
    let entries = std::fs::read_dir(&dir).map_err(|err| cannot_read(&dir, &err))?;
    let mut names = BTreeSet::new();
    for entry in entries {
        let entry = entry.map_err(|err| cannot_read(&dir, &err))?;
        let file = entry.file_name();
        let file = file.to_string_lossy();
        let Some(stem) = file.strip_suffix(".md").filter(|s| !s.starts_with('.')) else {
            continue;
        };
        names.insert(stem.strip_suffix(".spec").unwrap_or(stem).to_string());
    }
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let themes: HashSet<String> = resolved
        .store
        .themes_list()?
        .into_iter()
        .map(|row| row.theme.slug)
        .collect();
    Ok(names
        .into_iter()
        .map(|name| {
            load(&dir, &name, &themes).unwrap_or_else(|problem| Template {
                title: name.clone(),
                name,
                problem: Some(problem),
                ..Template::default()
            })
        })
        .collect())
}

/// The template to create a ticket from, or why there is none.
pub fn find(resolved: &ResolvedProject, name: &str) -> Result<Template, TicketError> {
    let all = load_all(resolved)?;
    if let Some(template) = all.iter().find(|template| template.name == name) {
        return match &template.problem {
            None => Ok(template.clone()),
            Some(problem) => Err(TicketError::new(
                ErrorKind::Invalid,
                format!("template {name:?} cannot be used: {problem}"),
            )
            .with_details(json!({ "template": name, "problem": problem }))),
        };
    }
    let names: Vec<&str> = all.iter().map(|template| template.name.as_str()).collect();
    let there_are = if names.is_empty() {
        "the project has none (`ticket template install` writes three)".to_string()
    } else {
        format!("there are: {}", names.join(", "))
    };
    Err(TicketError::new(
        ErrorKind::NotFound,
        format!("no template {name:?} — {there_are}"),
    )
    .with_details(json!({ "template": name, "templates": names })))
}

/// The templates folder, if there is one. A folder that is a link out of the
/// task directory is refused.
fn existing_dir(task_dir: &Path) -> Result<Option<PathBuf>, TicketError> {
    let dir = task_dir.join(TEMPLATES_DIR);
    let real = match dir.canonicalize() {
        Ok(real) => real,
        Err(err) if err.kind() == IoErrorKind::NotFound && !dir.is_symlink() => return Ok(None),
        Err(err) => return Err(cannot_read(&dir, &err)),
    };
    let task_dir = task_dir
        .canonicalize()
        .map_err(|err| cannot_read(task_dir, &err))?;
    if !real.starts_with(&task_dir) {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!("{} leads out of the task directory", dir.display()),
        ));
    }
    Ok(Some(real))
}

fn cannot_read(path: &Path, err: &std::io::Error) -> TicketError {
    TicketError::new(
        ErrorKind::Io,
        format!("cannot read {}: {err}", path.display()),
    )
}

/// One template of `dir` (canonical), or what is wrong with it.
fn load(dir: &Path, name: &str, themes: &HashSet<String>) -> Result<Template, String> {
    check_name(name)?;
    let Some(text) = read_part(dir, &format!("{name}.md"))? else {
        return Err(format!("{name}.spec.md has no {name}.md beside it"));
    };
    let (front, description) = split_frontmatter(&text)?;
    let title = front.title.unwrap_or_else(|| name.to_string());
    store::validate_title(&title).map_err(|err| err.message)?;
    let status = match front.status.as_deref() {
        None => None,
        Some(word) => {
            Some(TicketStatus::parse(word).ok_or_else(|| format!("unknown status {word:?}"))?)
        }
    };
    if let Some(theme) = front.theme.as_ref().filter(|slug| !themes.contains(*slug)) {
        return Err(format!("unknown theme {theme:?}"));
    }
    let spec = read_part(dir, &format!("{name}.spec.md"))?;
    if spec
        .as_deref()
        .is_some_and(|spec| !skeleton::is_skeleton(spec))
    {
        return Err(format!(
            "{name}.spec.md holds text — only headings, HTML comments and empty list items, so \
             that a spec nobody has written counts as blank"
        ));
    }
    Ok(Template {
        name: name.to_string(),
        title,
        status,
        theme: front.theme,
        release: front.release,
        description: description.to_string(),
        spec,
        problem: None,
    })
}

fn check_name(name: &str) -> Result<(), String> {
    let slug = !name.starts_with('-')
        && (1..=NAME_MAX).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !slug {
        return Err(format!(
            "a template name is a-z, 0-9 and -, at most {NAME_MAX} characters"
        ));
    }
    if RESERVED.contains(&name) {
        return Err(format!(
            "{name:?} is reserved: {name}.md is a file of every ticket"
        ));
    }
    Ok(())
}

/// The canonical text of a file of `dir`, `None` when there is none. A link
/// out of the folder is not followed.
fn read_part(dir: &Path, file: &str) -> Result<Option<String>, String> {
    let path = dir.join(file);
    let cannot = |err: std::io::Error| format!("cannot read {file}: {err}");
    match path.symlink_metadata() {
        Ok(_) => {}
        Err(err) if err.kind() == IoErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(cannot(err)),
    }
    let real = path.canonicalize().map_err(cannot)?;
    if !real.starts_with(dir) {
        return Err(format!("{file} is a link out of {TEMPLATES_DIR}"));
    }
    if !real.is_file() {
        return Err(format!("{file} is not a file"));
    }
    let mut bytes = Vec::new();
    File::open(&real)
        .and_then(|file| file.take(FILE_MAX + 1).read_to_end(&mut bytes))
        .map_err(cannot)?;
    if bytes.len() as u64 > FILE_MAX {
        return Err(format!("{file} is over {} KiB", FILE_MAX / 1024));
    }
    let text = String::from_utf8(bytes).map_err(|_| format!("{file} is not valid UTF-8"))?;
    Ok(Some(canonicalize_document(&text)))
}

/// The frontmatter of a template, and its body without the blank lines that
/// part the two.
fn split_frontmatter(text: &str) -> Result<(Frontmatter, &str), String> {
    let Some(rest) = text.strip_prefix("---\n") else {
        return Ok((Frontmatter::default(), text));
    };
    let (yaml, body) = match rest.strip_prefix("---\n") {
        Some(body) => ("", body),
        None => rest
            .split_once("\n---\n")
            .ok_or("the frontmatter has no closing '---' line")?,
    };
    // The newline makes serde_yaml's line numbers the file's.
    let front: Option<Frontmatter> = serde_yaml::from_str(&format!("\n{yaml}"))
        .map_err(|err| format!("the frontmatter is not valid: {err}"))?;
    Ok((front.unwrap_or_default(), body.trim_start_matches('\n')))
}

// --- installing ------------------------------------------------------------------

/// What [`install`] did with one file.
#[derive(Debug, Serialize)]
pub struct Installed {
    pub path: PathBuf,
    /// `written` or `kept`.
    pub status: &'static str,
}

impl Installed {
    pub fn line(&self) -> String {
        format!("template: {} ({})", self.path.display(), self.status)
    }
}

/// Write the built-in templates whose files do not exist. What is there, of
/// any kind, is never changed.
pub fn install(task_dir: &Path) -> Result<Vec<Installed>, TicketError> {
    let dir = task_dir.join(TEMPLATES_DIR);
    let failed = |path: &Path, err: std::io::Error| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot write {}: {err}", path.display()),
        )
    };
    if existing_dir(task_dir)?.is_none() {
        std::fs::create_dir_all(&dir).map_err(|err| failed(&dir, err))?;
    }
    BUILTIN
        .iter()
        .map(|(file, text)| {
            let path = dir.join(file);
            let status = match File::create_new(&path) {
                Ok(mut new) => {
                    new.write_all(text.as_bytes())
                        .map_err(|err| failed(&path, err))?;
                    "written"
                }
                Err(err) if err.kind() == IoErrorKind::AlreadyExists => "kept",
                Err(err) => return Err(failed(&path, err)),
            };
            Ok(Installed { path, status })
        })
        .collect()
}

// --- the commands ------------------------------------------------------------------

/// `ticket template list|show|install` (env wrapper).
pub fn cmd_template(command: &TemplateCommand, ctx: &CliContext) -> Result<Output, TicketError> {
    let resolved = resolve(ctx)?;
    match command {
        TemplateCommand::List => list_with(&resolved),
        TemplateCommand::Show { name } => show_with(&resolved, name),
        TemplateCommand::Install => install_with(&resolved),
    }
}

/// `template list`, and `GET …/templates`: an empty list is exit 0.
pub fn list_with(resolved: &ResolvedProject) -> Result<Output, TicketError> {
    let all = load_all(resolved)?;
    let data = serde_json::to_value(&all).unwrap_or(Value::Null);
    if all.is_empty() {
        return Ok(Output::new(
            "no templates — `ticket template install` writes bug, feature and spike",
            data,
        ));
    }
    let mut table = String::from(
        "| name | title | status | theme | spec | problem |\n| --- | --- | --- | --- | --- | --- |",
    );
    for template in &all {
        table.push_str(&format!(
            "\n| {} | {} | {} | {} | {} | {} |",
            cell(&template.name),
            cell(&template.title),
            template.status.map_or("-", TicketStatus::as_str),
            cell(template.theme.as_deref().unwrap_or("-")),
            if template.spec.is_some() { "yes" } else { "no" },
            cell(template.problem.as_deref().unwrap_or("-")),
        ));
    }
    Ok(Output::new(table, data))
}

/// `template show <name>`.
pub fn show_with(resolved: &ResolvedProject, name: &str) -> Result<Output, TicketError> {
    let template = find(resolved, name)?;
    let document = |text: Option<&str>| match text.map(|text| text.trim_end_matches('\n')) {
        None | Some("") => "_None._".to_string(),
        Some(text) => text.to_string(),
    };
    Ok(Output::new(
        format!(
            "# {} · {}\n\nstatus: {} · theme: {} · release: {}\n\n## Description\n\n{}\n\n## \
             Spec\n\n{}",
            template.name,
            template.title,
            template.status.map_or("-", TicketStatus::as_str),
            template.theme.as_deref().unwrap_or("-"),
            template
                .release
                .map_or_else(|| "-".to_string(), |release| release.to_string()),
            document(Some(&template.description)),
            document(template.spec.as_deref()),
        ),
        serde_json::to_value(&template).unwrap_or(Value::Null),
    ))
}

/// `template install`.
pub fn install_with(resolved: &ResolvedProject) -> Result<Output, TicketError> {
    let installed = install(&resolved.task_dir)?;
    let lines: Vec<String> = installed.iter().map(Installed::line).collect();
    Ok(Output::new(
        lines.join("\n"),
        json!({ "templates": installed }),
    ))
}
