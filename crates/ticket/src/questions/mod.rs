//! Questions: the agent↔human dialogue CLI (TCK-0015, SPEC §4.3). The
//! question SQL lives in [`crate::store`] (`store/questions.rs`); this
//! module owns the domain rules the store cannot see:
//!
//! - **Batch add is parse-before-write**: the whole stdin batch is parsed
//!   and validated first — markdown ([`markdown`], TCK-vhsa) or JSONL (a
//!   leading `{`; empty lines skipped) — and the FIRST invalid construct
//!   aborts with `line N: <message>` (physical line) **before any write**:
//!   batch atomicity beats partial landing (agents re-run cheaply). Both
//!   front-ends lower to [`QuestionInput`] and pass ONE rule set,
//!   [`question_from_input`]: `question` non-empty, each option title
//!   non-blank, (TCK-97av) at most one option recommended, `default` names
//!   an option, `multiple` needs two; unknown JSONL fields are rejected.
//!   Local images in context/detail ([`images`]) are read before the lock
//!   and land as assets in the questions' one transaction; a failed
//!   transaction deletes the files it wrote (SPEC §10).
//! - **`edit` reuses the add's front-ends** (TCK-sydn): one question in
//!   either format, the same rule set and image upload; the store replaces
//!   the whole body of an open or answered question (`question.edit`).
//! - **`--suggestion N` is 1-based** (the flag's frozen help text; storage
//!   keeps 0-based `idx` and converts at the store edge).
//! - **Invariance (this ticket's spec, MUST hold): question ops never touch
//!   `desc_hash`/`spec_hash`/`revision` and never write mirror files other
//!   than `questions.md` and `discussion.jsonl`** (TCK-0131: the op's
//!   event is appended to the log, which travels through git;
//!   `questions.md` stays a generated, never-imported view). Each core
//!   holds the mirror lock, runs the import pass first (pulled events
//!   replay before the op is validated), then regenerates both files
//!   through the established write path with the drift guard (a
//!   hand-edited `questions.md` warns, is skipped, and exits 2 while the DB
//!   change stays committed). The ticket's `modified_at` DOES bump
//!   (human-relevant activity). Pinned by tests.

use std::io::Read;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::assets::ASSET_DIR;
use crate::cli::CliContext;
use crate::discussion::{OptionBody, QuestionBody};
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::mirror;
use crate::project::resolution::{resolve, ResolvedProject};
use crate::render;
use crate::server::events;
use crate::store::{
    NewAsset, NewAssetFile, NewQuestion, ProjectQuestion, QuestionFilter, QuestionView,
};
use crate::task::drift_warnings;

mod images;
pub mod inbox;
pub(crate) mod markdown;

// --- CLI wrappers (env + stdin) --------------------------------------------------

/// `question add` (markdown or JSONL from stdin; env wrapper). Local image
/// paths resolve against the caller's working directory, like `asset add`.
pub fn cmd_question_add(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let raw = read_stdin("the question batch")?;
    let cwd = std::env::current_dir().map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot read the current directory (local image paths resolve against it): {err}"
            ),
        )
    })?;
    let mut resolved = resolve(ctx)?;
    add_with(&mut resolved, id, &raw, LocalFiles::Cwd(cwd))
}

/// `question edit <qid>` (TCK-sydn; one question in the `question add`
/// formats from stdin; env wrapper). Local image paths resolve against the
/// caller's working directory, like `question add`.
pub fn cmd_question_edit(id: &str, qid: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let raw = read_stdin("the edited question")?;
    let cwd = std::env::current_dir().map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!(
                "cannot read the current directory (local image paths resolve against it): {err}"
            ),
        )
    })?;
    let mut resolved = resolve(ctx)?;
    edit_with(&mut resolved, id, qid, &raw, LocalFiles::Cwd(cwd))
}

/// `question list [--status open|answered|resolved]` (env wrapper; `open`
/// is the default filter).
pub fn cmd_question_list(
    id: &str,
    status: Option<&str>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    crate::read_id::read(id, ctx, |resolved, id| list_with(resolved, id, status))
}

/// `question answer <qid> --text …` (env wrapper). `None` reads the answer
/// from stdin — the spec's "or stdin" channel; the frozen CLI tree makes
/// `--text` required, so dispatch always passes `Some` today (logged in
/// this ticket's journal for the orchestrator to adjudicate).
pub fn cmd_question_answer(
    id: &str,
    qid: &str,
    text: Option<&str>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let text = match text {
        Some(text) => text.to_string(),
        None => read_stdin("the answer text")?,
    };
    let mut resolved = resolve(ctx)?;
    answer_with(&mut resolved, id, qid, &text)
}

/// `question approve <qid> --suggestion N` (env wrapper; N is 1-based).
pub fn cmd_question_approve(
    id: &str,
    qid: &str,
    suggestion: usize,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    approve_with(&mut resolved, id, qid, suggestion)
}

/// `question resolve <qid>` (env wrapper).
pub fn cmd_question_resolve(id: &str, qid: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    resolve_with(&mut resolved, id, qid)
}

/// `question reopen <qid>` (env wrapper; TCK-0106).
pub fn cmd_question_reopen(id: &str, qid: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    reopen_with(&mut resolved, id, qid)
}

/// `question unapprove <qid> [N]` (env wrapper; TCK-6cbv; N is 1-based).
pub fn cmd_question_unapprove(
    id: &str,
    qid: &str,
    suggestion: Option<usize>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    unapprove_with(&mut resolved, id, qid, suggestion)
}

/// `question unanswer <qid>` (env wrapper; TCK-6cbv).
pub fn cmd_question_unanswer(id: &str, qid: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    unanswer_with(&mut resolved, id, qid)
}

/// `question clarify <qid> [--note TEXT]` (env wrapper; TCK-6cbv).
pub fn cmd_question_clarify(
    id: &str,
    qid: &str,
    note: Option<&str>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    clarify_with(&mut resolved, id, qid, note)
}

/// `question unclarify <qid>` (env wrapper; TCK-6cbv).
pub fn cmd_question_unclarify(
    id: &str,
    qid: &str,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    unclarify_with(&mut resolved, id, qid)
}

/// `question template` (TCK-1fxx; read-only env wrapper).
pub fn cmd_question_template(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    crate::read_id::read(id, ctx, |resolved, id| template_with(resolved, id))
}

// --- cores (everything injected; the form tests drive) ---------------------------

/// The `question template` core (TCK-1fxx): resolve the id to its
/// canonical form (`NotFound` on an unknown ticket) and print the
/// ready-to-paste `question add` heredoc raw. Read-only: no lock, no
/// import pass, no write. `--json` carries `{ticket, template}`, the
/// template being the heredoc body without the command and `EOF` lines.
pub fn template_with(resolved: &ResolvedProject, id: &str) -> Result<Output, TicketError> {
    let id = resolved.store.resolve_ticket_id(id)?;
    let ticket = require_ticket(resolved, &id)?;
    Ok(Output::raw(
        render::question_template(&ticket.id),
        json!({
            "ticket": ticket.id,
            "template": render::QUESTION_TEMPLATE_BODY,
        }),
    ))
}

/// The hint `question add` prints once when its input drew any
/// input-quality warning (TCK-1fxx; stderr in both modes, exit-neutral).
fn template_hint(id: &str) -> String {
    format!("`ticket task {id} question template` prints the question format")
}

/// The `question add` core (TCK-vhsa: markdown or JSONL, local images).
/// Order (SPEC §10 — a failing add writes nothing, files included):
/// parse, validate and read every local image; take the lock and run the
/// import pass; name the images against the ticket's live assets; write
/// the new files; ONE transaction lands the asset rows and the questions —
/// when it fails, the files just written are deleted. Output is the
/// inserted table (id, first 60 chars), one `image …` line per handled
/// image, and the summary line `2 questions added → TCK-0042 has 5 open`.
pub fn add_with(
    resolved: &mut ResolvedProject,
    id: &str,
    stdin: &str,
    files: LocalFiles,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let Prepared {
        mut batch,
        lines,
        mut warnings,
    } = prepare(stdin)?;
    // TCK-1fxx: the parse's warnings are all input-quality ones (image
    // warnings join below); any of them earns one pointer at the format.
    let quality_warned = !warnings.is_empty();
    // Every read happens BEFORE the lock; any failure writes nothing.
    let input = read_images(id, &batch, &lines, &files, &mut warnings)?;
    // TCK-0136: the cross-process mirror lock, held for the whole batch.
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0137: the event records its actor (`by`).
    resolved.stamp_actor()?;
    let pre = mirror::import_pass(resolved, id)?;
    let landed = land_images(resolved, id, &mut batch, &input, &mut warnings)?;
    let (assets, inserted) =
        match resolved
            .store
            .add_questions_with_assets(id, &landed.asset_rows, &batch)
        {
            Ok(rows) => rows,
            Err(err) => {
                landed.undo();
                return Err(err);
            }
        };
    // TCK-0131: the file side lands BEFORE the emits (the SSE watcher's
    // commit↦emit grace then covers the whole batch).
    let mut reports = file_side(resolved, id, pre)?.to_vec();
    if !assets.is_empty() {
        reports.push(mirror::regenerate_assets(resolved, id)?);
    }
    for asset in &assets {
        events::emit(resolved, events::Change::asset("created", &asset.id, id));
    }
    for view in &inserted {
        events::emit(
            resolved,
            events::Change::question("created", &view.question.id, &view.question.ticket),
        );
    }
    let image_rows = image_rows(&input, &landed, &assets);
    let open = count_open(resolved, id)?;
    let added = inserted.len();
    let mut markdown = render::question_inserted_table(&inserted);
    if !image_rows.is_empty() {
        markdown.push_str("\n\n");
        markdown.push_str(&image_lines(&image_rows));
    }
    markdown.push_str(&format!(
        "\n\n{} question{} added → {} has {open} open",
        added,
        if added == 1 { "" } else { "s" },
        id,
    ));
    let mut data = json!({
        "ticket": id,
        "added": added,
        "open": open,
        "rows": inserted.iter().map(question_json).collect::<Vec<_>>(),
    });
    if !image_rows.is_empty() {
        data["images"] = image_json(&image_rows);
    }
    let mut out = Output::new(markdown, data)
        .with_warnings(drift_warnings(&reports))
        .with_notes(crate::task::import_notes(&reports));
    out.advisories = warnings;
    if quality_warned {
        out = out.with_hint(template_hint(id));
    }
    Ok(out)
}

/// The `question edit <qid>` core (TCK-sydn): stdin in the `question add`
/// formats (markdown with exactly one `#`, or one JSONL object), parsed and
/// validated by the add's one rule set, local images read before the lock
/// and landed like the add's. The whole body is replaced (an omitted key
/// is none). `resolved` and an unchanged body refuse (exit 1, nothing
/// written). Prints the updated question block, then one `image …` line
/// per image read, plus the `note:` advisory when the edit cleared
/// approvals.
pub fn edit_with(
    resolved: &mut ResolvedProject,
    id: &str,
    qid: &str,
    stdin: &str,
    files: LocalFiles,
) -> Result<Output, TicketError> {
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let Prepared {
        mut batch,
        lines,
        mut warnings,
    } = prepare(stdin).map_err(|err| {
        if err.message.starts_with("empty question batch") {
            exactly_one_error(0)
        } else {
            err
        }
    })?;
    if batch.len() != 1 {
        return Err(exactly_one_error(batch.len()));
    }
    let input = read_images(id, &batch, &lines, &files, &mut warnings)?;
    // TCK-0136: the cross-process mirror lock.
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0137: the event records its actor (`by`).
    resolved.stamp_actor()?;
    let pre = mirror::import_pass(resolved, id)?;
    let landed = land_images(resolved, id, &mut batch, &input, &mut warnings)?;
    let edited =
        match resolved
            .store
            .edit_question_with_assets(id, &landed.asset_rows, qid, &batch[0].body)
        {
            Ok(edited) => edited,
            Err(err) => {
                landed.undo();
                return Err(err);
            }
        };
    let mut reports = file_side(resolved, id, pre)?.to_vec();
    if !edited.assets.is_empty() {
        reports.push(mirror::regenerate_assets(resolved, id)?);
    }
    for asset in &edited.assets {
        events::emit(resolved, events::Change::asset("created", &asset.id, id));
    }
    let view = edited.view;
    events::emit(
        resolved,
        events::Change::question("edited", &view.question.id, &view.question.ticket),
    );
    if edited.approvals_cleared {
        let qid = &view.question.id;
        warnings.push(if view.question.answer_text.is_some() {
            format!("note: {qid} approvals cleared — the options changed; the free answer is kept")
        } else {
            format!(
                "note: {qid} approvals cleared — the options changed; the question is open again"
            )
        });
    }
    let image_rows = image_rows(&input, &landed, &edited.assets);
    let mut out = mutation_output(view, &reports);
    if !image_rows.is_empty() {
        out.markdown.push_str("\n\n");
        out.markdown.push_str(&image_lines(&image_rows));
        out.data["images"] = image_json(&image_rows);
    }
    out.advisories = warnings;
    Ok(out)
}

/// `question edit` takes one question.
fn exactly_one_error(got: usize) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!("question edit takes exactly one question (got {got})"),
    )
}

/// The local images of a parsed batch (TCK-vhsa), read and checked BEFORE
/// the lock: every inline reference in a context or detail, and the files
/// of the local ones — or, with [`LocalFiles::Disabled`] (the API), none,
/// each local link left as written with a warning.
struct ImageInput {
    refs: Vec<images::ImageRef>,
    local: Vec<images::LocalImage>,
    /// Each reference's index into `local` (`None` when not read).
    which: Vec<Option<usize>>,
}

fn read_images(
    id: &str,
    batch: &[NewQuestion],
    lines: &[InputLines],
    files: &LocalFiles,
    warnings: &mut Vec<String>,
) -> Result<ImageInput, TicketError> {
    let refs = images::scan(batch.iter().zip(lines).enumerate().flat_map(
        |(question, (new, lines))| {
            let context = new.body.context.as_deref().map(|text| {
                (
                    question,
                    images::Slot::Context,
                    text,
                    lines.context,
                    lines.one_line,
                )
            });
            let details =
                new.body
                    .suggestions
                    .iter()
                    .enumerate()
                    .filter_map(move |(index, option)| {
                        option.detail.as_deref().map(|text| {
                            (
                                question,
                                images::Slot::Detail(index),
                                text,
                                lines.details.get(index).copied().unwrap_or(lines.question),
                                lines.one_line,
                            )
                        })
                    });
            context.into_iter().chain(details)
        },
    ));
    let (local, which) = match files {
        LocalFiles::Cwd(cwd) => {
            let read = images::read_all(&refs, cwd)?;
            warnings.extend(read.warnings);
            (read.images, read.which)
        }
        LocalFiles::Disabled => {
            for reference in refs.iter().filter(|reference| reference.is_local()) {
                warnings.push(format!(
                    "warning: line {}: image {} left as written — the server reads no local \
                     files; attach it with `ticket task {id} asset add` and link assets/<file>",
                    reference.line, reference.raw
                ));
            }
            (Vec::new(), vec![None; refs.len()])
        }
    };
    Ok(ImageInput { refs, local, which })
}

/// The images placed under the lock: each one's [`images::Placement`], the
/// asset rows of the new files, and what was written (for [`Landed::undo`]).
struct Landed {
    placements: Vec<images::Placement>,
    asset_rows: Vec<NewAssetFile>,
    written: Vec<std::path::PathBuf>,
    created_dir: Option<std::path::PathBuf>,
}

impl Landed {
    /// Undo the file side after a failed transaction (SPEC §10).
    fn undo(&self) {
        remove_written(&self.written, self.created_dir.as_deref());
    }
}

/// Under the lock, after the import pass: name the images against the
/// ticket's live assets, rewrite the links in `batch`, warn on an
/// `assets/<name>` naming no asset, and write the new files (file-first —
/// an orphan from a crash after this is the §4.6 window the reconcile
/// adopts).
fn land_images(
    resolved: &mut ResolvedProject,
    id: &str,
    batch: &mut [NewQuestion],
    input: &ImageInput,
    warnings: &mut Vec<String>,
) -> Result<Landed, TicketError> {
    let live = resolved.store.list_assets(id, false)?;
    let placements = images::plan(&input.local, &live);
    let links: Vec<Option<String>> = input
        .which
        .iter()
        .map(|image| image.map(|index| images::asset_link(placements[index].filename(&placements))))
        .collect();
    images::rewrite(batch, &input.refs, &links);
    // An `assets/<name>` reference that names no asset of the ticket.
    let known = |name: &str| {
        live.iter().any(|asset| asset.filename == name)
            || placements
                .iter()
                .any(|placement| placement.filename(&placements) == name)
    };
    for reference in &input.refs {
        if let Some(name) = reference.asset_name() {
            if !known(name) {
                warnings.push(format!(
                    "warning: line {}: image {} names no asset of {id} — it will not display \
                     (`ticket task {id} asset list`)",
                    reference.line, reference.raw
                ));
            }
        }
    }
    let new_files: Vec<(usize, String)> = placements
        .iter()
        .enumerate()
        .filter_map(|(index, placement)| match placement {
            images::Placement::New { filename } => Some((index, filename.clone())),
            _ => None,
        })
        .collect();
    let mut landed = Landed {
        placements: Vec::new(),
        asset_rows: Vec::new(),
        written: Vec::new(),
        created_dir: None,
    };
    if !new_files.is_empty() {
        mirror::ensure_unique_dir(resolved, id)?;
        let rel_dir = ticket_rel_dir(resolved, id)?;
        let assets_abs = resolved.root.join(&rel_dir).join(ASSET_DIR);
        if !assets_abs.exists() {
            landed.created_dir = Some(assets_abs.clone());
        }
        std::fs::create_dir_all(&assets_abs).map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!(
                    "cannot create the assets directory {}: {err}",
                    assets_abs.display()
                ),
            )
        })?;
        let now = crate::clock::now_utc();
        for (index, filename) in &new_files {
            let image = &input.local[*index];
            let name = format!("{ASSET_DIR}/{filename}");
            if let Err(err) =
                mirror::write_mirror_file_unrecorded(resolved, &rel_dir, &name, &image.bytes)
            {
                landed.undo();
                return Err(err);
            }
            landed.written.push(assets_abs.join(filename));
            landed.asset_rows.push(NewAssetFile {
                asset: NewAsset {
                    filename: filename.clone(),
                    mime: image.mime.to_string(),
                    size: image.bytes.len() as i64,
                    sha256: image.sha256.clone(),
                    caption: image.caption.clone(),
                },
                mirror_path: format!("{rel_dir}/{name}"),
                generated_at: now.clone(),
            });
        }
    }
    landed.placements = placements;
    Ok(landed)
}

/// One output row per image read: `(source, filename, asset id, reused)`.
fn image_rows(
    input: &ImageInput,
    landed: &Landed,
    assets: &[crate::model::Asset],
) -> Vec<(String, String, String, bool)> {
    let placements = &landed.placements;
    input
        .local
        .iter()
        .zip(placements)
        .map(|(image, placement)| {
            let filename = placement.filename(placements).to_string();
            let (asset, reused) = match placement {
                images::Placement::Reuse { asset, .. } => (asset.clone(), true),
                _ => (
                    assets
                        .iter()
                        .find(|asset| asset.filename == filename)
                        .map(|asset| asset.id.clone())
                        .unwrap_or_default(),
                    false,
                ),
            };
            (image.source.clone(), filename, asset, reused)
        })
        .collect()
}

/// The `image <dest> → assets/<file> (<asset>[, already attached])` lines.
fn image_lines(rows: &[(String, String, String, bool)]) -> String {
    rows.iter()
        .map(|(source, filename, asset, reused)| {
            format!(
                "image {source} → {} ({asset}{})",
                images::asset_link(filename),
                if *reused { ", already attached" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `data.images` (`--json`).
fn image_json(rows: &[(String, String, String, bool)]) -> Value {
    rows.iter()
        .map(|(source, filename, asset, reused)| {
            json!({ "source": source, "filename": filename, "asset": asset, "reused": reused })
        })
        .collect()
}

/// The ticket's mirror directory (project-relative), recreating it when a
/// crash or hand-delete took it — `asset add`'s rule.
fn ticket_rel_dir(resolved: &mut ResolvedProject, id: &str) -> Result<String, TicketError> {
    if let Some(rel_dir) = mirror::locate_ticket(resolved, id)?.rel_dir {
        return Ok(rel_dir);
    }
    mirror::regenerate_ticket(resolved, id)?;
    mirror::locate_ticket(resolved, id)?.rel_dir.ok_or_else(|| {
        TicketError::new(
            ErrorKind::Storage,
            format!("ticket {id} has no mirror directory even after regeneration"),
        )
    })
}

/// Undo the file side of a failed add: the files this call wrote, and the
/// `assets/` directory when this call created it (best effort — the error
/// being returned is the truthful outcome).
fn remove_written(written: &[std::path::PathBuf], created_dir: Option<&std::path::Path>) {
    for path in written {
        let _ = std::fs::remove_file(path);
    }
    if let Some(dir) = created_dir {
        let _ = std::fs::remove_dir(dir);
    }
}

/// The `question list` core (default `--status open` — the agent's
/// checklist): heading + table in markdown, `rows`/`total`/`shown` in JSON
/// (the comments-list envelope shape).
pub fn list_with(
    resolved: &mut ResolvedProject,
    id: &str,
    status: Option<&str>,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let status = parse_status(status)?;
    let ticket = require_ticket(resolved, id)?;
    let questions = resolved.store.list_questions(
        id,
        &QuestionFilter {
            status: Some(status),
        },
    )?;
    let body = if questions.is_empty() {
        "_None._".to_string()
    } else {
        render::question_list_table(&questions)
    };
    Ok(Output::new(
        format!(
            "{}\n\n{body}",
            render::question_list_heading(&ticket.id, status)
        ),
        json!({
            "rows": questions.iter().map(question_json).collect::<Vec<_>>(),
            "total": questions.len(),
            "shown": questions.len(),
        }),
    ))
}

/// The project-wide question list core — `GET /api/projects/{code}/questions`
/// (TCK-0027's inbox; API-only — the cross-project list, [`inbox`], has the
/// CLI command). `statuses` are the RAW `status` query values
/// ([`parse_statuses`]). Rows join the SPEC §4.3
/// view with `ticket` + `ticket_title`, id-ascending (oldest first).
pub fn list_project_with(
    resolved: &mut ResolvedProject,
    statuses: &[&str],
) -> Result<Output, TicketError> {
    let parsed = parse_statuses(statuses)?;
    let rows = resolved.store.list_questions_project(&parsed)?;
    let body = if rows.is_empty() {
        "_None._".to_string()
    } else {
        let views: Vec<QuestionView> = rows.iter().map(|row| row.view.clone()).collect();
        render::question_list_table(&views)
    };
    let words = parsed
        .iter()
        .map(|status| status_word(status).to_string())
        .collect::<Vec<_>>()
        .join("+");
    Ok(Output::new(
        format!("## {words} questions · {}\n\n{body}", resolved.shortcode),
        json!({
            "rows": rows.iter().map(inbox_row_json).collect::<Vec<_>>(),
            "total": rows.len(),
            "shown": rows.len(),
        }),
    ))
}

/// The `question answer` core: empty text is refused before the store;
/// prints the updated question block.
pub fn answer_with(
    resolved: &mut ResolvedProject,
    id: &str,
    qid: &str,
    text: &str,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    if text.trim().is_empty() {
        return Err(empty_answer_error(id, qid));
    }
    // Only the piping-artifact trailing newline is dropped (the comment
    // commands' rule): interior newlines are the answer's content.
    let text = text.trim_end_matches(['\n', '\r']);
    // TCK-0136: the cross-process mirror lock, held for the whole batch.
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0137: the event records its actor (`by`).
    resolved.stamp_actor()?;
    let pre = mirror::import_pass(resolved, id)?;
    let updated = resolved.store.answer_question(id, qid, text)?;
    let reports = file_side(resolved, id, pre)?;
    events::emit(
        resolved,
        events::Change::question("answered", &updated.question.id, &updated.question.ticket),
    );
    Ok(mutation_output(updated, &reports))
}

/// `question approve` core: prints the updated question block.
pub fn approve_with(
    resolved: &mut ResolvedProject,
    id: &str,
    qid: &str,
    suggestion: usize,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    // TCK-0136: the cross-process mirror lock, held for the whole batch.
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0137: the event records its actor (`by`).
    resolved.stamp_actor()?;
    let pre = mirror::import_pass(resolved, id)?;
    let updated = resolved.store.approve_suggestion(id, qid, suggestion)?;
    let reports = file_side(resolved, id, pre)?;
    events::emit(
        resolved,
        events::Change::question("approved", &updated.question.id, &updated.question.ticket),
    );
    Ok(mutation_output(updated, &reports))
}

/// `question resolve` core: prints the updated question block.
pub fn resolve_with(
    resolved: &mut ResolvedProject,
    id: &str,
    qid: &str,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    // TCK-0136: the cross-process mirror lock, held for the whole batch.
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0137: the event records its actor (`by`).
    resolved.stamp_actor()?;
    let pre = mirror::import_pass(resolved, id)?;
    let updated = resolved.store.resolve_question(id, qid)?;
    let reports = file_side(resolved, id, pre)?;
    events::emit(
        resolved,
        events::Change::question("resolved", &updated.question.id, &updated.question.ticket),
    );
    Ok(mutation_output(updated, &reports))
}

/// `question reopen` core (TCK-0106): resolved → answered (or open when
/// no answer text is left), approvals cleared, `revised` stamped; prints
/// the updated question block.
pub fn reopen_with(
    resolved: &mut ResolvedProject,
    id: &str,
    qid: &str,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    // TCK-0136: the cross-process mirror lock, held for the whole batch.
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0137: the event records its actor (`by`).
    resolved.stamp_actor()?;
    let pre = mirror::import_pass(resolved, id)?;
    let updated = resolved.store.reopen_question(id, qid)?;
    let reports = file_side(resolved, id, pre)?;
    events::emit(
        resolved,
        events::Change::question("reopened", &updated.question.id, &updated.question.ticket),
    );
    Ok(mutation_output(updated, &reports))
}

/// `question unapprove` core (TCK-6cbv): withdraw approval N (1-based) or
/// every approval; prints the updated question block.
pub fn unapprove_with(
    resolved: &mut ResolvedProject,
    id: &str,
    qid: &str,
    suggestion: Option<usize>,
) -> Result<Output, TicketError> {
    single_op(resolved, id, "unapproved", |store, id| {
        store.unapprove_suggestion(id, qid, suggestion)
    })
}

/// `question unanswer` core (TCK-6cbv): clear the free answer; prints the
/// updated question block.
pub fn unanswer_with(
    resolved: &mut ResolvedProject,
    id: &str,
    qid: &str,
) -> Result<Output, TicketError> {
    single_op(resolved, id, "unanswered", |store, id| {
        store.unanswer_question(id, qid)
    })
}

/// `question clarify` core (TCK-6cbv): flag an open question as needing
/// more context. The note is normalized like an answer (the trailing
/// newline dropped; whitespace-only is no note). Prints the updated
/// question block.
pub fn clarify_with(
    resolved: &mut ResolvedProject,
    id: &str,
    qid: &str,
    note: Option<&str>,
) -> Result<Output, TicketError> {
    let note = note
        .filter(|note| !note.trim().is_empty())
        .map(|note| note.trim_end_matches(['\n', '\r']));
    single_op(resolved, id, "clarified", |store, id| {
        store.clarify_question(id, qid, note)
    })
}

/// `question unclarify` core (TCK-6cbv): withdraw the clarify flag; prints
/// the updated question block.
pub fn unclarify_with(
    resolved: &mut ResolvedProject,
    id: &str,
    qid: &str,
) -> Result<Output, TicketError> {
    single_op(resolved, id, "unclarified", |store, id| {
        store.unclarify_question(id, qid)
    })
}

/// The shape every single-event question core shares (TCK-6cbv): resolve
/// the ticket id, take the mirror lock, stamp the actor, run the import
/// pass, write through `op`, regenerate the file side, announce `kind`,
/// and print the updated block.
fn single_op(
    resolved: &mut ResolvedProject,
    id: &str,
    kind: &'static str,
    op: impl FnOnce(&crate::store::Store, &str) -> Result<QuestionView, TicketError>,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    // TCK-0136: the cross-process mirror lock.
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0137: the event records its actor (`by`).
    resolved.stamp_actor()?;
    let pre = mirror::import_pass(resolved, id)?;
    let updated = op(&resolved.store, id)?;
    let reports = file_side(resolved, id, pre)?;
    events::emit(
        resolved,
        events::Change::question(kind, &updated.question.id, &updated.question.ticket),
    );
    Ok(mutation_output(updated, &reports))
}

/// The shared mutation output: the updated question object as a markdown
/// block ([`render::question_block`]) plus the SPEC §4.3 JSON view, with
/// the questions.md regeneration warnings riding the needs-attention
/// channel (the DB write is already committed in every case).
fn mutation_output(updated: QuestionView, reports: &[mirror::RegenReport]) -> Output {
    Output::new(render::question_block(&updated), question_json(&updated))
        .with_warnings(drift_warnings(reports))
        .with_notes(crate::task::import_notes(reports))
}

/// The file side of a question op (TCK-0131): the pre-op import pass, then
/// `questions.md` and the `discussion.jsonl` append — run BEFORE the emit,
/// so the SSE watcher's commit↦emit grace covers the whole batch.
fn file_side(
    resolved: &mut ResolvedProject,
    id: &str,
    pre: mirror::RegenReport,
) -> Result<[mirror::RegenReport; 3], TicketError> {
    Ok([
        pre,
        mirror::regenerate_questions(resolved, id)?,
        mirror::regenerate_discussion(resolved, id)?,
    ])
}

// --- batch parsing ----------------------------------------------------------------

/// One question as either front-end produces it, before validation: the
/// JSONL line's deserialize target (unknown fields are rejected so a
/// typo'd key cannot silently vanish), and what the markdown parser lowers
/// to (TCK-vhsa). TCK-97av adds `context`, `default` (1-based),
/// `blocking` and `multiple`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct QuestionInput {
    pub question: String,
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default)]
    pub suggestions: Vec<SuggestionInput>,
    #[serde(default)]
    pub default: Option<i64>,
    #[serde(default)]
    pub blocking: bool,
    #[serde(default)]
    pub multiple: bool,
}

/// One option: its title (`text`), and (TCK-97av) free-markdown `detail`
/// and the `recommended` flag (at most one per question).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SuggestionInput {
    pub text: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub recommended: bool,
}

/// The physical input line of each construct of one question (TCK-vhsa),
/// so validation errors and warnings name `line N` exactly. For JSONL
/// every entry is that line's number. `context` and `details[i]` are the
/// first non-blank line of the body (or its heading's line when empty).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct InputLines {
    pub question: usize,
    pub context: usize,
    pub default: usize,
    pub multiple: usize,
    pub recommended: Vec<usize>,
    pub suggestions: Vec<usize>,
    pub details: Vec<usize>,
    /// The whole question sits on one physical line (JSONL): a body's
    /// offsets do not move the line number.
    pub one_line: bool,
}

impl InputLines {
    /// The physical line of line `offset` of a body starting at `first`.
    pub fn in_body(&self, first: usize, offset: usize) -> usize {
        if self.one_line {
            first
        } else {
            first + offset
        }
    }

    /// Every construct on one line (a JSONL line).
    fn all(number: usize, input: &QuestionInput) -> InputLines {
        let options = input.suggestions.len();
        InputLines {
            question: number,
            context: number,
            default: number,
            multiple: number,
            recommended: input
                .suggestions
                .iter()
                .filter(|option| option.recommended)
                .map(|_| number)
                .collect(),
            suggestions: vec![number; options],
            details: vec![number; options],
            one_line: true,
        }
    }
}

/// One parsed question with its line map.
#[derive(Debug)]
pub(crate) struct ParsedQuestion {
    pub input: QuestionInput,
    pub lines: InputLines,
}

/// Where `question add` may read local image files from (TCK-vhsa): the
/// CLI caller's working directory, or nowhere (the HTTP API — a server
/// never reads its own files on behalf of a client; links stay verbatim
/// with a warning).
#[derive(Debug, Clone)]
pub enum LocalFiles {
    Cwd(std::path::PathBuf),
    Disabled,
}

/// A validated batch: the questions, their line maps, and the advisory
/// lines of the parse (each carrying its own `warning:` prefix).
#[derive(Debug, Default)]
pub(crate) struct Prepared {
    pub batch: Vec<NewQuestion>,
    pub lines: Vec<InputLines>,
    pub warnings: Vec<String>,
}

/// Detect the format and parse + validate the whole stdin batch BEFORE any
/// write (TCK-vhsa). A UTF-8 BOM is stripped and CRLF normalized; a first
/// non-whitespace `{` means JSONL, anything else is markdown. Errors are
/// `line N: …` (physical lines); an input with no question at all is the
/// empty-batch guard. The quality warnings run on the lowered input, so
/// both formats get them.
pub(crate) fn prepare(stdin: &str) -> Result<Prepared, TicketError> {
    let text = stdin.strip_prefix('\u{feff}').unwrap_or(stdin);
    let text = text.replace("\r\n", "\n");
    let mut prepared = Prepared::default();
    let parsed = if text.trim_start().starts_with('{') {
        parse_jsonl(&text)?
    } else {
        let parsed = markdown::parse(&text)?;
        prepared.warnings = parsed.warnings;
        parsed.questions
    };
    if parsed.is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "empty question batch — send markdown on stdin (`# Your question?` is the \
             minimum; `ticket task <ID> question add <<'EOF'` … `EOF`) or JSONL, one JSON \
             object per line (`{\"question\":\"…\"}` is the minimum shape)",
        ));
    }
    for question in parsed {
        let new = question_from_input(question.input, &question.lines)?;
        prepared
            .warnings
            .extend(input_warnings(&new.body, &question.lines));
        prepared.batch.push(new);
        prepared.lines.push(question.lines);
    }
    Ok(prepared)
}

/// The JSONL front-end: empty (and whitespace-only) lines are skipped; the
/// first undecodable line aborts with `line N: <serde message>`.
fn parse_jsonl(text: &str) -> Result<Vec<ParsedQuestion>, TicketError> {
    let mut parsed = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        if line.trim().is_empty() {
            continue;
        }
        let input: QuestionInput =
            serde_json::from_str(line).map_err(|err| batch_line_error(number, &err.to_string()))?;
        let lines = InputLines::all(number, &input);
        parsed.push(ParsedQuestion { input, lines });
    }
    Ok(parsed)
}

/// Validate and normalize one question — THE rule set both front-ends
/// share (TCK-97av's, factored out by TCK-vhsa). Context and detail are
/// trimmed (empty means none); errors are `line N: …` at the line that
/// set the offending construct.
pub(crate) fn question_from_input(
    input: QuestionInput,
    lines: &InputLines,
) -> Result<NewQuestion, TicketError> {
    if input.question.trim().is_empty() {
        return Err(batch_line_error(
            lines.question,
            "question must be non-empty",
        ));
    }
    for (position, suggestion) in input.suggestions.iter().enumerate() {
        if suggestion.text.trim().is_empty() {
            return Err(batch_line_error(
                lines
                    .suggestions
                    .get(position)
                    .copied()
                    .unwrap_or(lines.question),
                &format!("suggestions[{position}].text must be at least 1 char (non-blank)"),
            ));
        }
    }
    let recommended: Vec<i64> = input
        .suggestions
        .iter()
        .enumerate()
        .filter(|(_, suggestion)| suggestion.recommended)
        .map(|(index, _)| index as i64 + 1)
        .collect();
    if recommended.len() > 1 {
        return Err(batch_line_error(
            lines.recommended.get(1).copied().unwrap_or(lines.question),
            &format!(
                "at most one suggestion may be recommended ({} are)",
                recommended.len()
            ),
        ));
    }
    let body = QuestionBody {
        text: input.question,
        context: input.context.as_deref().and_then(normalize_markdown),
        suggestions: input
            .suggestions
            .into_iter()
            .map(|suggestion| OptionBody {
                text: suggestion.text,
                detail: suggestion.detail.as_deref().and_then(normalize_markdown),
            })
            .collect(),
        recommended: recommended.first().copied(),
        default: input.default,
        blocking: input.blocking,
        multiple: input.multiple,
    };
    body.validate_keyed().map_err(|(key, message)| {
        let line = match key {
            "default" => lines.default,
            "multiple" => lines.multiple,
            _ => lines.recommended.first().copied().unwrap_or(lines.question),
        };
        batch_line_error(line, &message)
    })?;
    Ok(NewQuestion { body })
}

/// The input-quality advisories of one lowered question (TCK-vhsa; exit
/// 0): no context, options without detail, `(default)` written as a
/// suffix, setext underlines in a body.
fn input_warnings(body: &QuestionBody, lines: &InputLines) -> Vec<String> {
    let mut warnings = Vec::new();
    if body.context.is_none() {
        let head: String = body.text.trim().chars().take(60).collect();
        warnings.push(format!(
            "warning: line {}: question \"{head}\" has no context — say why you ask, what you \
             found, what is at stake",
            lines.question
        ));
    }
    let bare: Vec<String> = body
        .suggestions
        .iter()
        .enumerate()
        .filter(|(_, option)| option.detail.is_none())
        .map(|(index, _)| (index + 1).to_string())
        .collect();
    if !bare.is_empty() {
        let (noun, verb) = if bare.len() == 1 {
            ("option", "has")
        } else {
            ("options", "have")
        };
        warnings.push(format!(
            "warning: line {}: {noun} {} {verb} no detail — say what choosing each one means",
            lines.question,
            bare.join(", ")
        ));
    }
    let mut setext = |text: &Option<String>, first: usize| {
        if let Some(text) = text {
            for offset in markdown::setext_offsets(text) {
                warnings.push(format!(
                    "warning: line {}: this underline turns the line above into a heading \
                     (setext) — use `### ` for a heading, or a blank line before `---`",
                    lines.in_body(first, offset)
                ));
            }
        }
    };
    setext(&body.context, lines.context);
    for (index, option) in body.suggestions.iter().enumerate() {
        setext(
            &option.detail,
            lines.details.get(index).copied().unwrap_or(lines.question),
        );
    }
    warnings
}

/// Context / detail normalization: leading blank lines and trailing
/// whitespace stripped; empty after that is none.
fn normalize_markdown(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some((first, tail)) = rest.split_once('\n') {
        if !first.trim().is_empty() {
            break;
        }
        rest = tail;
    }
    let trimmed = rest.trim_end();
    if trimmed.trim().is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// The spec-exact batch abort: `line N: <message>`, kind Invalid.
pub(crate) fn batch_line_error(number: usize, message: &str) -> TicketError {
    TicketError::new(ErrorKind::Invalid, format!("line {number}: {message}"))
}

// --- helpers ----------------------------------------------------------------------

/// The SPEC §4.3 JSON view of one question (the machine channel):
/// `suggestions` as `{text, detail, recommended, approved}` objects,
/// `answer` as `{date, text}` or `null`, `revised` the last reopen date or
/// `null` (TCK-0106, additive), `edited` the last edit date or `null`
/// (TCK-sydn, additive), `clarify` `{note, by, date}` or `null` (TCK-6cbv,
/// always present), `decided` when the standing decision was last changed
/// or `null` while open (TCK-y72z, derived on read, always present).
/// TCK-97av's keys (`context`, `default`,
/// `blocking`, `multiple`, the option `detail`/`recommended`) are always
/// present — null/false on a question without them.
pub fn question_json(view: &QuestionView) -> Value {
    let mut value = json!({
        "id": view.question.id,
        "date": view.question.date,
        "status": view.question.status,
        "question": view.question.question,
        "context": view.question.context,
        "suggestions": view
            .suggestions
            .iter()
            .map(|suggestion| {
                json!({
                    "text": suggestion.text,
                    "detail": suggestion.detail,
                    "recommended": view.question.recommended_option == Some(suggestion.idx + 1),
                    "approved": suggestion.approved,
                })
            })
            .collect::<Vec<_>>(),
        "default": view.question.default_option,
        "blocking": view.question.blocking,
        "multiple": view.question.multiple,
        "answer": match (&view.question.answer_date, &view.question.answer_text) {
            (Some(date), Some(text)) => json!({ "date": date, "text": text }),
            _ => Value::Null,
        },
        // TCK-y72z: the latest answer/approve/unapprove/unanswer `at` while
        // answered or resolved, null while open.
        "decided": view.question.decided_at,
        "revised": view.question.revised_at,
        "edited": view.question.edited_at,
        // TCK-6cbv: the standing clarify request, or null.
        "clarify": match &view.question.clarify_at {
            Some(date) => json!({
                "note": view.question.clarify_note,
                "by": view.question.clarify_by,
                "date": date,
            }),
            None => Value::Null,
        },
    });
    // TCK-0131: a backfilled question names its legacy id (the SPA's
    // `focus=` deep links written before the migration resolve through it).
    if let Some(was) = &view.question.was {
        value["was"] = json!(was);
    }
    // TCK-0137: the actors, each only when known (additive).
    for (key, actor) in [
        ("asked_by", &view.question.asked_by),
        ("answered_by", &view.question.answered_by),
        ("resolved_by", &view.question.resolved_by),
        ("revised_by", &view.question.revised_by),
        ("edited_by", &view.question.edited_by),
    ] {
        if let Some(actor) = actor {
            value[key] = json!(actor);
        }
    }
    value
}

/// One inbox row's JSON: [`question_json`] plus the join fields `ticket`
/// (the owning ticket id), `ticket_title` (the inbox's link label), and
/// `ticket_deleted` (the owning ticket's soft-delete state — the inbox
/// marks those rows; TCK-0027 Run 2 F3's LOGGED row-shape addition, the
/// deletion flag was not in the payload before). TCK-0100 adds
/// `ticket_status` and `ticket_theme` (slug or null) — the inbox row
/// shows both beside the link. TCK-7v8m adds `ticket_excerpt` (the
/// description's first paragraph, [`render::description_excerpt`], or null).
fn inbox_row_json(row: &ProjectQuestion) -> Value {
    let mut value = question_json(&row.view);
    if let Value::Object(map) = &mut value {
        map.insert("ticket".into(), json!(row.view.question.ticket));
        map.insert("ticket_title".into(), json!(row.title));
        map.insert("ticket_deleted".into(), json!(row.ticket_deleted));
        map.insert("ticket_status".into(), json!(row.ticket_status));
        map.insert("ticket_theme".into(), json!(row.ticket_theme));
        map.insert(
            "ticket_excerpt".into(),
            json!(render::description_excerpt(&row.description, 200)),
        );
    }
    value
}

/// The heading's status word (`open` → `Open`, …; unknown words pass
/// through, like [`crate::render::question_list_heading`]'s match).
fn status_word(status: &str) -> &str {
    match status {
        "open" => "Open",
        "answered" => "Answered",
        "resolved" => "Resolved",
        other => other,
    }
}

/// `--status open|answered|resolved` (shared parsing + error). `None`
/// means the default `open` filter (SPEC §6's `[--status open]`).
fn parse_status(status: Option<&str>) -> Result<&'static str, TicketError> {
    match status.unwrap_or("open") {
        "open" => Ok("open"),
        "answered" => Ok("answered"),
        "resolved" => Ok("resolved"),
        other => Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "invalid status {other:?}: must be one of open|answered|resolved \
                     (open is the default)"
            ),
        )
        .with_details(json!({
            "status": other,
            "valid": ["open", "answered", "resolved"],
        }))),
    }
}

/// A repeatable status filter: an empty slice is the CLI default `open`,
/// and every value runs the shared `--status` parse, so an invalid one's
/// error is byte-identical to `question list`'s.
fn parse_statuses(raw: &[&str]) -> Result<Vec<&'static str>, TicketError> {
    if raw.is_empty() {
        return Ok(vec![parse_status(None)?]);
    }
    raw.iter().map(|value| parse_status(Some(value))).collect()
}

/// The ticket's open-question count after a batch (the summary line's
/// `has N open`).
fn count_open(resolved: &ResolvedProject, id: &str) -> Result<i64, TicketError> {
    Ok(resolved.store.ticket_counts(id)?.open_questions)
}

/// Empty/whitespace-only answer text: refused (the piping-mistake stance).
fn empty_answer_error(id: &str, qid: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "empty answer text — pass a non-empty --text (`ticket task {id} question answer \
             {qid} --text …`)"
        ),
    )
}

/// Read a payload fully from stdin (the JSONL batch, or the answer when no
/// `--text` was given).
fn read_stdin(what: &str) -> Result<String, TicketError> {
    let mut buf = String::new();
    std::io::stdin().read_to_string(&mut buf).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot read {what} from stdin: {err}"),
        )
    })?;
    Ok(buf)
}

/// The ticket (or its NotFound error) — the command-layer twin of the store
/// helper, naming the project like `task`'s does.
fn require_ticket(
    resolved: &ResolvedProject,
    id: &str,
) -> Result<crate::model::Ticket, TicketError> {
    resolved.store.get_ticket(id)?.ok_or_else(|| {
        TicketError::new(
            ErrorKind::NotFound,
            format!(
                "ticket {id} not found in project {} — check the id, or run `ticket list`",
                resolved.shortcode
            ),
        )
    })
}

#[cfg(test)]
mod fuzz_props {
    //! TCK-w7ea: [`prepare`] properties (private, so in-crate): no
    //! panic on any text, every error is `Invalid` and names a real line
    //! (or is the empty-batch guard), and a generated valid batch parses
    //! back to exactly the questions it was rendered from.
    use super::*;

    /// The batch alone (the warnings are pinned elsewhere).
    fn parse_batch(stdin: &str) -> Result<Vec<NewQuestion>, TicketError> {
        prepare(stdin).map(|prepared| prepared.batch)
    }
    use crate::test_rng::{Rng, ITERATIONS};

    const TOKENS: &[&str] = &[
        "{",
        "}",
        "\"question\":",
        "\"suggestions\":",
        "\"text\":",
        "\"extra\": 1",
        "\"context\":",
        "\"detail\":",
        "\"recommended\": true",
        "\"default\": 9",
        "\"default\": 1",
        "\"blocking\": true",
        "\"multiple\": true",
        "[",
        "]",
        ",",
        "\"\"",
        "\"  \"",
        "null",
        "\n",
        "\r\n",
        "\\u0000",
        "\\ud800",
        "\u{1f600}",
        "   ",
    ];

    const TEXTS: &[&str] = &[
        "Which way?",
        "a",
        " padded ",
        "\"quoted\"",
        "multi\nline",
        "tab\there",
        "\u{e9}caf\u{e9}",
        "\u{1f600}",
        "back\\slash",
    ];

    fn gen_batch(rng: &mut Rng) -> (String, Vec<NewQuestion>) {
        let mut text = String::new();
        let mut expected = Vec::new();
        for _ in 0..=rng.below(4) {
            for _ in 0..rng.below(3) {
                text.push_str(rng.pick(&["", "   ", "\t"]));
                text.push('\n');
            }
            let question = format!("{}{}", rng.pick(TEXTS), rng.below(100));
            let count = rng.below(4);
            // TCK-97av: the rich keys, each valid when present.
            let recommended = (count > 0 && rng.below(2) == 0).then(|| rng.below(count));
            let options: Vec<(String, Option<String>)> = (0..count)
                .map(|index| {
                    let detail = (rng.below(2) == 0).then(|| format!("\n{}\n\n", rng.pick(TEXTS)));
                    (format!("{} {index}", rng.pick(TEXTS)), detail)
                })
                .collect();
            let mut object = serde_json::json!({ "question": question });
            if !options.is_empty() || rng.below(2) == 0 {
                object["suggestions"] = options
                    .iter()
                    .enumerate()
                    .map(|(index, (text, detail))| {
                        let mut item = serde_json::json!({ "text": text });
                        if let Some(detail) = detail {
                            item["detail"] = serde_json::json!(detail);
                        }
                        if recommended == Some(index) {
                            item["recommended"] = serde_json::json!(true);
                        }
                        item
                    })
                    .collect();
            }
            let context = (rng.below(2) == 0).then(|| format!("  \n{} ", rng.pick(TEXTS)));
            if let Some(context) = &context {
                object["context"] = serde_json::json!(context);
            }
            let default = (count > 0 && rng.below(2) == 0).then(|| 1 + rng.below(count) as i64);
            if let Some(default) = default {
                object["default"] = serde_json::json!(default);
            }
            let blocking = rng.below(2) == 0;
            if blocking || rng.below(2) == 0 {
                object["blocking"] = serde_json::json!(blocking);
            }
            let multiple = count >= 2 && rng.below(2) == 0;
            if multiple {
                object["multiple"] = serde_json::json!(true);
            }
            text.push_str(&object.to_string());
            text.push_str(rng.pick(&["\n", "\r\n", "\n"]));
            expected.push(NewQuestion {
                body: QuestionBody {
                    text: question,
                    context: context.as_deref().and_then(normalize_markdown),
                    suggestions: options
                        .into_iter()
                        .map(|(text, detail)| OptionBody {
                            text,
                            detail: detail.as_deref().and_then(normalize_markdown),
                        })
                        .collect(),
                    recommended: recommended.map(|index| index as i64 + 1),
                    default,
                    blocking,
                    multiple,
                },
            });
        }
        (text, expected)
    }

    #[test]
    fn parse_batch_round_trip_and_line_numbered_errors() {
        let mut rng = Rng::new(0x7ea0_0001_2026_1115);
        for index in 0..ITERATIONS {
            let (text, expected) = gen_batch(&mut rng);
            assert_eq!(
                parse_batch(&text).ok(),
                Some(expected),
                "iteration {index}: a rendered batch parses back:\n{text}"
            );
            let mutated = rng.mutate(&text, TOKENS);
            if let Err(err) = parse_batch(&mutated) {
                assert_eq!(err.kind, ErrorKind::Invalid, "{err:?}");
                let lines = mutated.lines().count();
                let line_numbered = err
                    .message
                    .strip_prefix("line ")
                    .and_then(|rest| rest.split_once(": "))
                    .and_then(|(number, _)| number.parse::<usize>().ok())
                    .is_some_and(|number| (1..=lines).contains(&number));
                assert!(
                    line_numbered || err.message.starts_with("empty question batch"),
                    "iteration {index}: error without a real line: {err:?} on:\n{mutated:?}"
                );
            }
        }
    }

    // --- TCK-vhsa: the markdown front-end ---------------------------------------

    const MD_TOKENS: &[&str] = &[
        "# ",
        "## ",
        "#",
        "---\n",
        "```\n",
        "~~~\n",
        "    ",
        " (recommended)",
        "\\(recommended)",
        "default: 1\n",
        "multiple: true\n",
        "bogus: 1\n",
        "![a](./missing.png)",
        "===\n",
        "\n",
        "\r\n",
        "\u{feff}",
        "`",
        "{",
    ];

    const MD_TITLES: &[&str] = &[
        "Which way?",
        "a",
        "C# or F#",
        "\u{e9}caf\u{e9}",
        "\u{1f600}",
    ];

    const MD_BODIES: &[&str] = &[
        "Why: we found X.",
        "- a\n- b",
        "| a | b |\n|---|---|\n| 1 | 2 |",
        "```sh\n# in a fence\n## still content\n---\n```",
        "~~~~\n```\n## content\n~~~~",
        "### a deeper heading\ntext",
        "![s](https://example.com/s.png)",
    ];

    /// A valid batch rendered as markdown AND as JSONL, with the bodies
    /// both must lower to.
    fn gen_markdown(rng: &mut Rng) -> (String, String, Vec<NewQuestion>) {
        let count = 1 + rng.below(3);
        let mut markdown = String::new();
        let mut jsonl = String::new();
        let mut expected = Vec::new();
        for _ in 0..count {
            let question = format!("{} {}", rng.pick(MD_TITLES), rng.below(100));
            let options = rng.below(4);
            let recommended = (options > 0 && rng.below(2) == 0).then(|| rng.below(options));
            let (default, blocking, multiple) = if count == 1 {
                (
                    (options > 0 && rng.below(2) == 0).then(|| 1 + rng.below(options) as i64),
                    rng.below(2) == 0,
                    options >= 2 && rng.below(2) == 0,
                )
            } else {
                (None, false, false)
            };
            if count == 1 && (default.is_some() || blocking || multiple) {
                markdown.push_str("---\n");
                if let Some(default) = default {
                    markdown.push_str(&format!("default: {default}\n"));
                }
                markdown.push_str(&format!("blocking: {blocking}\n"));
                if multiple {
                    markdown.push_str("multiple: true\n");
                }
                markdown.push_str("---\n");
            }
            let context = (rng.below(2) == 0).then(|| rng.pick(MD_BODIES).to_string());
            markdown.push_str(&format!("# {question}\n\n"));
            if let Some(context) = &context {
                markdown.push_str(&format!("{context}\n\n"));
            }
            let mut body = QuestionBody {
                text: question.clone(),
                context: context.clone(),
                recommended: recommended.map(|index| index as i64 + 1),
                default,
                blocking,
                multiple,
                ..QuestionBody::default()
            };
            let mut items = Vec::new();
            for index in 0..options {
                let title = format!("{} {index}", rng.pick(MD_TITLES));
                let detail = (rng.below(2) == 0).then(|| rng.pick(MD_BODIES).to_string());
                let marker = if recommended == Some(index) {
                    rng.pick(&[" (recommended)", " (Recommended)"])
                } else {
                    ""
                };
                markdown.push_str(&format!("## {title}{marker}\n"));
                if let Some(detail) = &detail {
                    markdown.push_str(&format!("{detail}\n\n"));
                }
                let mut item = json!({ "text": title });
                if let Some(detail) = &detail {
                    item["detail"] = json!(detail);
                }
                if recommended == Some(index) {
                    item["recommended"] = json!(true);
                }
                items.push(item);
                body.suggestions.push(OptionBody {
                    text: title,
                    detail,
                });
            }
            let mut object = json!({ "question": question, "suggestions": items });
            if let Some(context) = &context {
                object["context"] = json!(context);
            }
            if let Some(default) = default {
                object["default"] = json!(default);
            }
            object["blocking"] = json!(blocking);
            object["multiple"] = json!(multiple);
            jsonl.push_str(&object.to_string());
            jsonl.push('\n');
            expected.push(NewQuestion { body });
        }
        (markdown, jsonl, expected)
    }

    #[test]
    fn markdown_round_trips_equals_jsonl_and_errors_name_lines() {
        let mut rng = Rng::new(0x7ea0_0002_2026_1116);
        for index in 0..ITERATIONS {
            let (markdown, jsonl, expected) = gen_markdown(&mut rng);
            assert_eq!(
                parse_batch(&markdown).ok(),
                Some(expected.clone()),
                "iteration {index}: markdown parses back:\n{markdown}"
            );
            assert_eq!(
                parse_batch(&jsonl).ok(),
                Some(expected),
                "iteration {index}: the JSONL twin lowers the same:\n{jsonl}"
            );
            let mutated = rng.mutate(&markdown, MD_TOKENS);
            if let Err(err) = parse_batch(&mutated) {
                assert_eq!(err.kind, ErrorKind::Invalid, "{err:?}");
                let lines = mutated.lines().count();
                let line_numbered = err
                    .message
                    .strip_prefix("line ")
                    .and_then(|rest| rest.split_once(": "))
                    .and_then(|(number, _)| number.parse::<usize>().ok())
                    .is_some_and(|number| (1..=lines).contains(&number));
                assert!(
                    line_numbered || err.message.starts_with("empty question batch"),
                    "iteration {index}: error without a real line: {err:?} on:\n{mutated:?}"
                );
            }
        }
    }
}

#[cfg(test)]
mod rich_input {
    //! TCK-97av: the rich keys' normalization and validation messages.
    use super::*;

    /// The batch alone (the warnings are pinned elsewhere).
    fn parse_batch(stdin: &str) -> Result<Vec<NewQuestion>, TicketError> {
        prepare(stdin).map(|prepared| prepared.batch)
    }

    fn err(stdin: &str) -> String {
        parse_batch(stdin).expect_err("refused").message
    }

    #[test]
    fn validation_names_the_line() {
        let two = r#"{"question":"q","suggestions":[{"text":"a","recommended":true},{"text":"b","recommended":true}]}"#;
        assert_eq!(
            err(&format!("{{\"question\":\"ok\"}}\n{two}\n")),
            "line 2: at most one suggestion may be recommended (2 are)"
        );
        assert_eq!(
            err(r#"{"question":"q","suggestions":[{"text":"a"},{"text":"b"}],"default":3}"#),
            "line 1: default 3 is out of range — the question has 2 suggestions"
        );
        assert_eq!(
            err(r#"{"question":"q","default":1}"#),
            "line 1: default needs suggestions"
        );
        assert_eq!(
            err(r#"{"question":"q","suggestions":[{"text":"a"}],"multiple":true}"#),
            "line 1: multiple needs at least 2 suggestions (1 given)"
        );
        assert!(
            err(r#"{"question":"q","suggestions":[{"text":"a","pros":"x"}]}"#)
                .starts_with("line 1: unknown field `pros`")
        );
    }

    #[test]
    fn context_and_detail_are_normalized() {
        let batch = parse_batch(
            r#"{"question":"q","context":"\n  \nWhy:\n\n- a  \n\n","suggestions":[{"text":"a","detail":"  \n\t"},{"text":"b","detail":"\nB\n","recommended":true}],"default":1,"blocking":true,"multiple":true}"#,
        )
        .expect("valid");
        let body = &batch[0].body;
        assert_eq!(body.context.as_deref(), Some("Why:\n\n- a"));
        assert_eq!(body.suggestions[0].detail, None);
        assert_eq!(body.suggestions[1].detail.as_deref(), Some("B"));
        assert_eq!(body.recommended, Some(2));
        assert_eq!(body.default, Some(1));
        assert!(body.blocking && body.multiple);
    }
}
