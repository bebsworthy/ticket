//! The cross-project questions inbox (TCK-st5d): one list over every
//! project — `GET /api/questions` and `ticket project questions`.
//!
//! Every project is read on its own, through a read-only connection of its
//! own ([`Store::open_reader`]): nothing is created, imported or adopted,
//! a project busy with a long command still answers, and one that cannot
//! be read becomes an error beside the others instead of hiding them. The
//! two surfaces differ only in who runs [`read_project`] (the CLI in turn,
//! the server in parallel under a deadline); [`Inbox`] is the same.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::project::config::{config_path, read_config};
use crate::project::registry::{Registry, RegistryEntry};
use crate::project::resolution::{backing_config, Location};
use crate::render;
use crate::store::{InboxCounts, ProjectQuestion, Store};

use super::inbox_row_json;

/// A project the inbox covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub shortcode: String,
    pub root: PathBuf,
    /// The registry entry; `None` for an unregistered boot project.
    entry: Option<RegistryEntry>,
}

/// Every project the inbox covers: the registry in its order (the first
/// entry of a code, the one every lookup finds), then the boot project of
/// `ticket serve` when its code is not registered.
pub fn targets(registry: &Registry, boot: Option<(&str, &Path)>) -> Vec<Target> {
    let mut targets: Vec<Target> = Vec::new();
    for entry in registry.entries() {
        if !targets.iter().any(|t| t.shortcode == entry.shortcode) {
            targets.push(Target {
                shortcode: entry.shortcode.clone(),
                root: entry.path.clone(),
                entry: Some(entry.clone()),
            });
        }
    }
    if let Some((shortcode, root)) = boot {
        if registry.find(shortcode).is_none() {
            targets.push(Target {
                shortcode: shortcode.to_string(),
                root: root.to_path_buf(),
                entry: None,
            });
        }
    }
    targets
}

/// What one project contributes.
#[derive(Debug)]
pub struct ProjectInbox {
    counts: InboxCounts,
    rows: Vec<ProjectQuestion>,
}

impl ProjectInbox {
    /// Counts and rows, from one snapshot.
    pub fn read(store: &Store, statuses: &[&'static str]) -> Result<ProjectInbox, TicketError> {
        let (counts, rows) = store.inbox_snapshot(statuses)?;
        Ok(ProjectInbox { counts, rows })
    }
}

/// The target's config must say it is that project.
pub fn check_backing(target: &Target) -> Result<(), TicketError> {
    match &target.entry {
        Some(entry) => backing_config(entry).map(|_| ()),
        None => unregistered_config(target),
    }
}

/// Look at one project: its config must back the target up, then `job`
/// reads its database. The answer, and where it came from.
pub fn read_project<T>(
    target: &Target,
    job: impl FnOnce(&Store) -> Result<T, TicketError>,
) -> Result<(T, Location), TicketError> {
    check_backing(target)?;
    let location = Location::of(&target.root);
    let answer = job(&Store::open_reader(&target.root)?)?;
    Ok((answer, location))
}

fn unregistered_config(target: &Target) -> Result<(), TicketError> {
    let path = config_path(&target.root);
    match read_config(&target.root)? {
        Some(config) if config.shortcode == target.shortcode => Ok(()),
        Some(config) => Err(TicketError::new(
            ErrorKind::Conflict,
            format!(
                "{} declares shortcode {:?}, not {}",
                path.display(),
                config.shortcode,
                target.shortcode
            ),
        )),
        None => Err(TicketError::new(
            ErrorKind::NotFound,
            format!("{} is missing", path.display()),
        )),
    }
}

/// The whole inbox: one entry per target, in target order.
#[derive(Debug)]
pub struct Inbox(Vec<(String, Result<ProjectInbox, TicketError>)>);

impl Inbox {
    pub fn new(projects: Vec<(String, Result<ProjectInbox, TicketError>)>) -> Inbox {
        Inbox(projects)
    }

    /// `{projects, rows, total, shown}`. Rows are oldest first; on an equal
    /// date by shortcode, then in their project's own order.
    pub fn data(&self) -> Value {
        let projects: Vec<Value> = self
            .0
            .iter()
            .map(|(shortcode, read)| match read {
                Ok(project) => json!({
                    "shortcode": shortcode,
                    "open": project.counts.open,
                    "doing": project.counts.doing,
                    "to_decide": project.counts.to_decide,
                    "error": null,
                }),
                Err(err) => json!({
                    "shortcode": shortcode,
                    "open": null,
                    "doing": null,
                    "to_decide": null,
                    "error": { "code": err.kind.code(), "message": err.message },
                }),
            })
            .collect();
        let mut rows: Vec<(&str, &ProjectQuestion)> = self
            .readable()
            .flat_map(|(shortcode, project)| project.rows.iter().map(move |row| (shortcode, row)))
            .collect();
        rows.sort_by(|(code_a, a), (code_b, b)| {
            (&a.view.question.date, code_a).cmp(&(&b.view.question.date, code_b))
        });
        let rows: Vec<Value> = rows
            .into_iter()
            .map(|(shortcode, row)| {
                let mut value = inbox_row_json(row);
                if let Value::Object(map) = &mut value {
                    map.insert("project".into(), json!(shortcode));
                }
                value
            })
            .collect();
        json!({
            "projects": projects,
            "total": rows.len(),
            "shown": rows.len(),
            "rows": rows,
        })
    }

    /// One section per project that has questions.
    fn markdown(&self, status: &str) -> String {
        let sections: Vec<String> = self
            .readable()
            .filter(|(_, project)| !project.rows.is_empty())
            .map(|(shortcode, project)| {
                format!(
                    "{}\n\n{}",
                    render::question_list_heading(shortcode, status),
                    render::project_question_table(&project.rows)
                )
            })
            .collect();
        if sections.is_empty() {
            "_None._".to_string()
        } else {
            sections.join("\n\n")
        }
    }

    fn readable(&self) -> impl Iterator<Item = (&str, &ProjectInbox)> {
        self.0.iter().filter_map(|(shortcode, read)| {
            read.as_ref()
                .ok()
                .map(|project| (shortcode.as_str(), project))
        })
    }

    /// `warning: <CODE>: <why>` per project that could not be read.
    fn warnings(&self) -> Vec<String> {
        self.0
            .iter()
            .filter_map(|(shortcode, read)| {
                let err = read.as_ref().err()?;
                Some(format!("warning: {shortcode}: {}", err.message))
            })
            .collect()
    }
}

/// The statuses a raw filter names; see `parse_statuses`. The server
/// validates with it before it looks at any project.
pub fn statuses(raw: &[&str]) -> Result<Vec<&'static str>, TicketError> {
    super::parse_statuses(raw)
}

/// `ticket project questions` over an injected registry. An unreadable
/// project is a stderr warning in markdown mode and its `error` in `--json`
/// (where `data` is the endpoint's); neither changes the exit code.
pub fn list_with(
    registry: &Registry,
    status: Option<&str>,
    json: bool,
) -> Result<Output, TicketError> {
    let status = super::parse_status(status)?;
    let inbox = Inbox::new(
        targets(registry, None)
            .into_iter()
            .map(|target| {
                let read = read_project(&target, |store| ProjectInbox::read(store, &[status]));
                (target.shortcode, read.map(|(project, _)| project))
            })
            .collect(),
    );
    let mut out = Output::new(inbox.markdown(status), inbox.data());
    if !json {
        out.advisories = inbox.warnings();
    }
    Ok(out)
}
