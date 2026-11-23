//! `ticket task <ID> brief` (TCK-0064): one paste-ready markdown briefing
//! that compiles a ticket's meta, description, spec, questions (open +
//! answered, resolved collapsed), live assets (TCK-5kha), links, and OPEN
//! comments into a single agent prompt, closed by the fixed report-back
//! footer. ticket stays a tracker — this command only COMPILES existing
//! fields; it invokes nothing, runs no import pass, and emits no events
//! (the read-only `show`/`links` precedent). The bytes are the [`render::task_brief`]
//! renderer's, golden-governed (brief-full.md / brief-minimal.md); the
//! server's `GET /api/tasks/{id}/brief` calls [`brief_with`] directly, so
//! route and CLI are byte-identical by construction.
//!
//! Soft-deleted tickets refuse with the shared NotFound envelope
//! ([`task::require_live`] — the `similar` rule): a tombstone is not a
//! work subject; `task <ID>` remains the tombstone reader.

use serde_json::json;

use crate::cli::CliContext;
use crate::envelope::Output;
use crate::error::TicketError;
use crate::mirror;
use crate::model::Comment;
use crate::project::resolution::{resolve, ResolvedProject};
use crate::render;
use crate::store::QuestionFilter;
use crate::sync;
use crate::task::require_live;

/// `task <ID> brief` (env wrapper).
pub fn cmd_brief(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    brief_with(&mut resolved, id)
}

/// The brief view: the renderer's markdown verbatim on both channels —
/// the markdown output IS the brief (paste-ready), and `--json` carries
/// `data = {id, revision, brief}` with the same string (the `desc get`
/// `{target, hash, content}` pattern: the payload is the bytes).
pub fn brief_with(resolved: &mut ResolvedProject, id: &str) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let ticket = require_live(resolved, id)?;
    let links = resolved.store.ticket_link_entries(id)?;
    let open = resolved.store.list_questions(
        id,
        &QuestionFilter {
            status: Some("open"),
        },
    )?;
    let answered = resolved.store.list_questions(
        id,
        &QuestionFilter {
            status: Some("answered"),
        },
    )?;
    let resolved_ids = resolved
        .store
        .list_questions(
            id,
            &QuestionFilter {
                status: Some("resolved"),
            },
        )?
        .iter()
        .map(|view| view.question.id.clone())
        .collect::<Vec<_>>();
    // The show view's comment listing (visible rows, id-ascending); the
    // brief keeps only OPEN comments — unaddressed feedback is context an
    // agent needs, closed feedback is noise.
    let open_comments: Vec<Comment> = resolved
        .store
        .ticket_comments_for_show(id)?
        .into_iter()
        .filter(|comment| comment.status == "open")
        .collect();
    // TCK-5kha: the live assets, newest first, so the latest agreed version
    // leads (the list is in creation order; ids do not sort by age).
    let mut assets = resolved.store.list_assets(id, false)?;
    assets.reverse();
    // TCK-33rh: a former name links the asset it still resolves to.
    for asset in &mut assets {
        let mut resolving = Vec::new();
        for name in std::mem::take(&mut asset.former_names) {
            if resolved.store.asset_by_name(id, &name)?.id == asset.id {
                resolving.push(name);
            }
        }
        asset.former_names = resolving;
    }
    // The mirror line: project-relative task dir + the `<ID>-<slug>` name
    // regeneration would create — sync's logic, never re-derived.
    let mirror_dir = format!(
        "{}/{}",
        mirror::relative_task_dir(resolved)?,
        sync::expected_dir_name(&ticket)
    );
    // TCK-0116: a child's brief carries its (live) parent's context and
    // the sibling children with their statuses.
    let parent = match &links.parent {
        Some(entry) => match resolved.store.get_ticket(&entry.id)? {
            Some(parent) if parent.deleted_at.is_none() => {
                let siblings = resolved
                    .store
                    .children_of(&parent.id)?
                    .into_iter()
                    .filter(|child| !child.deleted && child.id != ticket.id)
                    .collect();
                Some(render::BriefParent {
                    ticket: parent,
                    siblings,
                })
            }
            _ => None,
        },
        None => None,
    };
    let brief = render::task_brief(
        &ticket,
        &links,
        &open,
        &answered,
        &resolved_ids,
        &open_comments,
        &assets,
        &mirror_dir,
        parent.as_ref(),
    );
    Ok(Output::raw(
        brief.clone(),
        json!({ "id": ticket.id, "revision": ticket.revision, "brief": brief }),
    ))
}
