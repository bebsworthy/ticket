//! Questions: the agent↔human dialogue CLI (TCK-0015, SPEC §4.3). The
//! question SQL lives in [`crate::store`] (`store/questions.rs`); this
//! module owns the domain rules the store cannot see:
//!
//! - **Batch add is parse-before-write**: ALL stdin JSONL lines are parsed
//!   first (empty lines skipped), and the FIRST invalid line aborts with
//!   `line N: <serde message>` **before any DB write** — batch atomicity
//!   beats partial landing (agents re-run cheaply). Each object needs
//!   `question` (required, non-empty) and optional `suggestions` (array of
//!   `{text, detail?, recommended?}`, each text ≥1 char), plus (TCK-97av)
//!   `context`, `default` (1-based), `blocking`, `multiple`; unknown fields
//!   are rejected, and at most one option is recommended, `default` names
//!   an option, `multiple` needs two. Only a fully valid batch reaches the
//!   store's single allocation/insert transaction.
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

use crate::cli::CliContext;
use crate::discussion::{OptionBody, QuestionBody};
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::mirror;
use crate::project::resolution::{resolve, ResolvedProject};
use crate::render;
use crate::server::events;
use crate::store::{NewQuestion, ProjectQuestion, QuestionFilter, QuestionView};
use crate::task::drift_warnings;

// --- CLI wrappers (env + stdin) --------------------------------------------------

/// `question add` (JSONL batch from stdin; env wrapper).
pub fn cmd_question_add(id: &str, ctx: &CliContext) -> Result<Output, TicketError> {
    let raw = read_stdin("the JSONL question batch")?;
    let mut resolved = resolve(ctx)?;
    add_with(&mut resolved, id, &raw)
}

/// `question list [--status open|answered|resolved]` (env wrapper; `open`
/// is the default filter).
pub fn cmd_question_list(
    id: &str,
    status: Option<&str>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let mut resolved = resolve(ctx)?;
    list_with(&mut resolved, id, status)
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

// --- cores (everything injected; the form tests drive) ---------------------------

/// The `question add` core: parse the whole batch, then insert it in the
/// store's single transaction. Output is the inserted table (id, first 60
/// chars) plus the summary line `2 questions added → TCK-0042 has 5 open`.
pub fn add_with(
    resolved: &mut ResolvedProject,
    id: &str,
    stdin: &str,
) -> Result<Output, TicketError> {
    // TCK-0128: a legacy id resolves through its alias; the canonical
    // id is what every write and render below sees.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let batch = parse_batch(stdin)?;
    // TCK-0136: the cross-process mirror lock, held for the whole batch.
    let _lock = mirror::lock::acquire(resolved)?;
    // TCK-0137: the event records its actor (`by`).
    resolved.stamp_actor()?;
    let pre = mirror::import_pass(resolved, id)?;
    let inserted = resolved.store.add_questions(id, &batch)?;
    // TCK-0131: the file side lands BEFORE the emits (the SSE watcher's
    // commit↦emit grace then covers the whole batch).
    let reports = [
        pre,
        mirror::regenerate_questions(resolved, id)?,
        mirror::regenerate_discussion(resolved, id)?,
    ];
    for view in &inserted {
        events::emit(
            resolved,
            events::Change::question("created", &view.question.id, &view.question.ticket),
        );
    }
    let open = count_open(resolved, id)?;
    let added = inserted.len();
    let markdown = format!(
        "{}\n\n{} question{} added → {} has {open} open",
        render::question_inserted_table(&inserted),
        added,
        if added == 1 { "" } else { "s" },
        id,
    );
    Ok(Output::new(
        markdown,
        json!({
            "ticket": id,
            "added": added,
            "open": open,
            "rows": inserted.iter().map(question_json).collect::<Vec<_>>(),
        }),
    )
    .with_warnings(drift_warnings(&reports))
    .with_notes(crate::task::import_notes(&reports)))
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

/// The project-wide question list core — `GET /api/questions` (TCK-0027's
/// inbox; API-only, no CLI command rides it yet). `statuses` are the RAW
/// `status` query values: an EMPTY slice is the CLI default `open`, and
/// each value runs the shared `--status` parse so an invalid value's
/// error is byte-identical to `question list`'s. Rows join the SPEC §4.3
/// view with `ticket` + `ticket_title`, id-ascending (oldest first).
pub fn list_project_with(
    resolved: &mut ResolvedProject,
    statuses: &[&str],
) -> Result<Output, TicketError> {
    const DEFAULT: [&str; 1] = ["open"];
    let raw: &[&str] = if statuses.is_empty() {
        &DEFAULT
    } else {
        statuses
    };
    let mut parsed: Vec<&'static str> = Vec::with_capacity(raw.len());
    for value in raw {
        parsed.push(parse_status(Some(value))?);
    }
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

/// One JSONL line of the batch, before validation (unknown fields are
/// rejected so a typo'd key cannot silently vanish). TCK-97av adds
/// `context`, `default` (1-based), `blocking` and `multiple`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct QuestionInput {
    question: String,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    suggestions: Vec<SuggestionInput>,
    #[serde(default)]
    default: Option<i64>,
    #[serde(default)]
    blocking: bool,
    #[serde(default)]
    multiple: bool,
}

/// One option: its title (`text`), and (TCK-97av) free-markdown `detail`
/// and the `recommended` flag (at most one per question).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SuggestionInput {
    text: String,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    recommended: bool,
}

/// Parse the whole stdin batch BEFORE any DB write: empty (and
/// whitespace-only) lines are skipped; the first invalid line aborts with
/// `line N: <message>` (1-based physical line number). An input with no
/// questions at all is refused — the empty-input guard, a piping mistake.
fn parse_batch(stdin: &str) -> Result<Vec<NewQuestion>, TicketError> {
    let mut batch = Vec::new();
    for (index, line) in stdin.lines().enumerate() {
        let number = index + 1;
        if line.trim().is_empty() {
            continue;
        }
        let input: QuestionInput =
            serde_json::from_str(line).map_err(|err| batch_line_error(number, &err.to_string()))?;
        let body = question_from_input(input).map_err(|err| batch_line_error(number, &err))?;
        batch.push(NewQuestion { body });
    }
    if batch.is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "empty question batch — pipe one JSON object per line over stdin \
             (`ticket task <ID> question add` reads JSONL; `{\"question\":\"…\"}` is the \
             minimum shape)",
        ));
    }
    Ok(batch)
}

/// Validate and normalize one parsed line into the stored body; the error
/// is the `line N:` tail.
fn question_from_input(input: QuestionInput) -> Result<QuestionBody, String> {
    if input.question.trim().is_empty() {
        return Err("question must be non-empty".to_string());
    }
    for (position, suggestion) in input.suggestions.iter().enumerate() {
        if suggestion.text.trim().is_empty() {
            return Err(format!(
                "suggestions[{position}].text must be at least 1 char (non-blank)"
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
        return Err(format!(
            "at most one suggestion may be recommended ({} are)",
            recommended.len()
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
    body.validate()?;
    Ok(body)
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

/// The spec-exact batch abort: `line N: <serde message>`, kind Invalid.
fn batch_line_error(number: usize, message: &str) -> TicketError {
    TicketError::new(ErrorKind::Invalid, format!("line {number}: {message}"))
}

// --- helpers ----------------------------------------------------------------------

/// The SPEC §4.3 JSON view of one question (the machine channel):
/// `suggestions` as `{text, detail, recommended, approved}` objects,
/// `answer` as `{date, text}` or `null`, `revised` the last reopen date or
/// `null` (TCK-0106, additive). TCK-97av's keys (`context`, `default`,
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
        "revised": view.question.revised_at,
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
/// shows both beside the link.
fn inbox_row_json(row: &ProjectQuestion) -> Value {
    let mut value = question_json(&row.view);
    if let Value::Object(map) = &mut value {
        map.insert("ticket".into(), json!(row.view.question.ticket));
        map.insert("ticket_title".into(), json!(row.title));
        map.insert("ticket_deleted".into(), json!(row.ticket_deleted));
        map.insert("ticket_status".into(), json!(row.ticket_status));
        map.insert("ticket_theme".into(), json!(row.ticket_theme));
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
    //! TCK-w7ea: [`parse_batch`] properties (private, so in-crate): no
    //! panic on any text, every error is `Invalid` and names a real line
    //! (or is the empty-batch guard), and a generated valid batch parses
    //! back to exactly the questions it was rendered from.
    use super::*;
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
}

#[cfg(test)]
mod rich_input {
    //! TCK-97av: the rich keys' normalization and validation messages.
    use super::*;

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
