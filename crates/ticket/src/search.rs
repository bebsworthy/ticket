//! `ticket search` (TCK-0016, SPEC §6): FTS5 search over title,
//! description, spec, report, comments, and questions — deleted tickets never match
//! (they have no index rows, structurally). The query SQL and index live in
//! `store::fts`; this module owns the CLI surface: scope parsing, the
//! documented query translation, grouping (one row per ticket, best hit
//! first), and the output shapes (markdown table per the frozen contract,
//! JSON array per the ticket spec).
//!
//! **Query translation** (logged decision): the query reaches FTS5 `MATCH`
//! *nearly* verbatim, with mechanical rewrites the FTS5 query parser
//! forces on us (verified against the bundled build — the parser does
//! NOT honor the tokenizer's `tokenchars`):
//!
//! - Domain column filters — `title:`/`desc:`/`spec:`/`report:`/`comment:`/
//!   `comments:`/`question:`/`questions:` immediately followed by a term —
//!   become `body:` (the only indexed column) plus an app-side
//!   `source IN (…)` constraint. Several column filters UNION their
//!   sources (FTS5-natural: `title:x desc:y` searches title + desc; the
//!   terms themselves still AND as usual barewords), and that union ANDs
//!   with `--scope` per the spec's composition rule — a disjoint `--scope`
//!   (`desc:x` + `--scope title`) matches nothing structurally. With no
//!   `--scope` (or `--scope all`) the query's own filters stand alone.
//!   `body:` passes through untouched; `-title:x` (FTS5's column-exclusion
//!   sugar) is left verbatim and surfaces sqlite's unknown-column error.
//! - A bareword with a leading `-` and no `:` after it is the spec's NOT
//!   shorthand (FTS5 itself reads `-x` as column-negation sugar and errors
//!   on a bare word): `-foo` → `NOT foo`, `-kebab-case` →
//!   `NOT "kebab-case"` (composing with the hyphen quoting below). A `-`
//!   run in a column-filter term position (`title:-foo`) stays verbatim.
//! - Barewords containing `-` (not a leading `-`) are wrapped in double
//!   quotes so the tokenizer treats them as single tokens: `PRJ-0042` →
//!   `"PRJ-0042"`, `kebab-case` → `"kebab-case"` (a trailing `*` stays
//!   outside the quotes, keeping prefix queries working). Everything else
//!   — phrases, `OR`/`AND`/`NOT`, parentheses, `NEAR` — is untouched
//!   passthrough; syntax mistakes map to `Invalid` (exit 1) with sqlite's
//!   own message, never a panic.
//!
//! **Query-complexity cap** ([`SEARCH_TERM_CAP`]): FTS5's OR evaluation
//! cost grows superlinearly with (terms × per-row occurrences) — an OR
//! chain whose every arm matches one 350-occurrence row measures ~0.76 s
//! at 24 terms, ~1.35 s at 32, ~2.05 s at 40, ~5.4 s at 64, and minutes
//! at 800 (debug binary; the measurements live with the constant).
//! Queries translating to more terms than the cap are rejected as
//! `Invalid` with a message naming the cap.
//!
//! **No `--limit` flag**: the frozen clap tree (TCK-0001) has none and this
//! ticket does not reshape it — the fixed default of
//! [`SEARCH_DEFAULT_LIMIT`] applies (10, the spec's own example) and the
//! header always shows it. Logged for adjudication.

use serde_json::{json, Value};

use crate::cli::CliContext;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::model::Ticket;
use crate::project::resolution::{resolve, ResolvedProject};
use crate::render::{self, cell, inline_title};
use crate::store::{
    FtsHit, SOURCE_ASSET, SOURCE_COMMENT, SOURCE_DESC, SOURCE_QUESTION, SOURCE_REPORT, SOURCE_SPEC,
    SOURCE_TITLE,
};

/// Rows `ticket search` prints per run — fixed (the frozen CLI tree has no
/// `--limit`; see the module docs).
pub const SEARCH_DEFAULT_LIMIT: usize = 10;

/// Rows the similar-API's FTS fallback (TCK-0060) shows per run when
/// `?limit=` is absent — the panel cap; the design's "FTS noise on
/// generic titles" risk answers here. `0` means unlimited (the `list
/// --limit` convention).
pub const SIMILAR_FTS_DEFAULT_LIMIT: usize = 5;

/// Query-complexity cap: the most FTS5 terms one query may evaluate (terms
/// after translation; operators and column prefixes don't count). FTS5's
/// cost on an OR chain grows superlinearly with terms × per-row
/// occurrences, so an unbounded pasted query can hang the CLI — measured
/// on the pathological probe (debug binary, one 350-occurrence row, every
/// OR arm matching it): 24 terms ≈ 0.76 s · 32 ≈ 1.35 s · 40 ≈ 2.05 s ·
/// 64 ≈ 5.4 s · 800 = killed at minutes. 32 is the largest cap whose
/// probe worst case stays comfortably under ~2 s (40 crosses it) and the
/// floor realistic queries need: a 32-term chain of DISTINCT terms
/// measures ~0.01 s even when every term matches. Over the cap →
/// [`ErrorKind::Invalid`] naming the cap (exit 1).
pub const SEARCH_TERM_CAP: usize = 32;

/// The `--scope` surface (the flag's frozen value list). `all` and `None`
/// both mean "every source".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    Title,
    Desc,
    Spec,
    Report,
    Comments,
    Questions,
    Assets,
    All,
}

impl SearchScope {
    /// Parse the CLI spelling (case-sensitive, like every other enum
    /// surface); `None` (flag absent) is the caller's `All`.
    pub fn parse(raw: &str) -> Result<SearchScope, TicketError> {
        match raw {
            "title" => Ok(SearchScope::Title),
            "desc" => Ok(SearchScope::Desc),
            "spec" => Ok(SearchScope::Spec),
            "report" => Ok(SearchScope::Report),
            "comments" => Ok(SearchScope::Comments),
            "questions" => Ok(SearchScope::Questions),
            "assets" | "asset" => Ok(SearchScope::Assets),
            "all" => Ok(SearchScope::All),
            other => Err(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "invalid scope {other:?}: must be one of \
                     title|desc|spec|report|comments|questions|assets|all"
                ),
            )
            .with_details(json!({
                "scope": other,
                "valid": ["title", "desc", "spec", "report", "comments", "questions", "assets", "all"],
            }))),
        }
    }

    /// The `fts.source` values this scope allows (empty = no filter).
    pub fn sources(self) -> &'static [&'static str] {
        match self {
            SearchScope::Title => &[SOURCE_TITLE],
            SearchScope::Desc => &[SOURCE_DESC],
            SearchScope::Spec => &[SOURCE_SPEC],
            SearchScope::Report => &[SOURCE_REPORT],
            SearchScope::Comments => &[SOURCE_COMMENT],
            SearchScope::Questions => &[SOURCE_QUESTION],
            SearchScope::Assets => &[SOURCE_ASSET],
            SearchScope::All => &[],
        }
    }
}

/// `ticket search <query> [--scope …]` (env wrapper).
pub fn cmd_search(
    query: &str,
    scope: Option<&str>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let scope = match scope {
        Some(raw) => SearchScope::parse(raw)?,
        None => SearchScope::All,
    };
    let resolved = resolve(ctx)?;
    search_with(&resolved, query, scope)
}

/// One ticket's grouped result: the id and every hit in ranked order (the
/// first is the best — the table's `Best hit` column). Titles are fetched
/// only for the rows that render.
struct TicketResult {
    id: String,
    hits: Vec<FtsHit>,
}

/// The search core (everything injected; the form tests drive) at the CLI's
/// fixed default limit.
pub fn search_with(
    resolved: &ResolvedProject,
    query: &str,
    scope: SearchScope,
) -> Result<Output, TicketError> {
    search_with_limited(resolved, query, scope, SEARCH_DEFAULT_LIMIT)
}

/// [`search_with`] with an explicit results cap (TCK-0020 API surface:
/// `GET /api/search?limit=`). `0` means unlimited — the same convention
/// `list --limit` uses. The CLI path always passes
/// [`SEARCH_DEFAULT_LIMIT`], so its behavior is unchanged.
pub fn search_with_limited(
    resolved: &ResolvedProject,
    query: &str,
    scope: SearchScope,
    limit: usize,
) -> Result<Output, TicketError> {
    if query.trim().is_empty() {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            "empty search query — pass an FTS5 expression (`ticket search --help` \
             documents the syntax: phrases, OR/AND/NOT, prefix *, column filters)",
        ));
    }
    let (fts_query, query_sources) = normalize_query(query);
    // The complexity cap (see SEARCH_TERM_CAP): reject before FTS5 ever
    // sees the query — an over-cap OR chain over a high-frequency row is
    // the hang the cap exists to prevent.
    let terms = count_terms(&fts_query);
    if terms > SEARCH_TERM_CAP {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "search query too complex: {terms} terms (cap {SEARCH_TERM_CAP}) — \
                 narrow the query (fewer OR alternatives; split it into several searches)"
            ),
        ));
    }
    // The spec's composition rule: --scope ANDs with the query's own
    // column filters — but `All` (the default) means NO constraint, so
    // with no scope named the query's filters stand alone. The query's own
    // filters UNION (FTS5-natural: `title:x desc:y` widens the sources to
    // title + desc; the terms themselves still AND as barewords). That
    // union then intersects a named --scope; a disjoint intersection
    // cannot match anything structurally — same output, no SQL needed.
    let scope_sources = scope.sources();
    let allowed: Vec<&str> = if query_sources.is_empty() {
        scope_sources.to_vec()
    } else if scope_sources.is_empty() {
        query_sources.clone()
    } else {
        scope_sources
            .iter()
            .copied()
            .filter(|source| query_sources.contains(source))
            .collect()
    };
    // The one structural-empty case: both sides named sources and their
    // intersection is empty (e.g. `desc:x` + `--scope title`). An empty
    // `allowed` otherwise means "no filter at all" — search everything.
    let structural_empty =
        !scope_sources.is_empty() && !query_sources.is_empty() && allowed.is_empty();
    let hits = if structural_empty {
        Vec::new()
    } else {
        resolved.store.search_fts(&fts_query, &allowed)?
    };

    // Group by ticket keeping ranked order: hits arrive ordered by
    // (score, ticket, source), so the first row seen per ticket is its best
    // hit and the ticket order is best-first. The id->slot index keeps the
    // grouping O(hits) — a linear `Vec::find` per hit was O(hits^2), which
    // the TCK-0031 perf fixture's degenerate match-everything query put
    // at half a second over 10k tickets (the TCK-0028 lesson, again).
    let mut grouped: Vec<TicketResult> = Vec::new();
    let mut slot_of: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for hit in hits {
        match slot_of.get(&hit.ticket_id) {
            Some(&slot) => grouped[slot].hits.push(hit),
            None => {
                slot_of.insert(hit.ticket_id.clone(), grouped.len());
                grouped.push(TicketResult {
                    id: hit.ticket_id.clone(),
                    hits: vec![hit],
                });
            }
        }
    }
    let total = grouped.len();
    let shown: Vec<&mut TicketResult> = grouped.iter_mut().take(limit).collect();
    let mut rows: Vec<render::SearchRow> = Vec::with_capacity(shown.len());
    for result in &shown {
        let title = resolved
            .store
            .get_ticket(&result.id)?
            .map(|ticket| ticket.title)
            .unwrap_or_default();
        rows.push(render::SearchRow {
            id: result.id.clone(),
            title,
            best_hit: format!("{}: {}", result.hits[0].source, result.hits[0].snippet),
        });
    }

    let data: Vec<Value> = shown
        .iter()
        .map(|result| {
            json!({
                "id": result.id,
                "score": result.hits[0].score,
                "hits": result.hits.iter().map(|hit| json!({
                    "source": hit.source,
                    "snippet": hit.snippet,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(Output::new(
        render::search_output(query, total, limit, &rows),
        Value::Array(data),
    ))
}

/// A bareword character for the translation scanner: ASCII alphanumerics,
/// `_`, `-`, and every non-ASCII rune (FTS5 barewords are the same shape).
fn is_bareword(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || !ch.is_ascii()
}

// --- similar-tickets FTS core (TCK-0060) -----------------------------------------

/// One similar-ticket candidate row (the markdown cell and the JSON object
/// are both rendered from this).
struct SimilarFtsRow {
    id: String,
    title: String,
    snippet: String,
}

/// The similar-tickets FTS core (TCK-0060): rank OTHER live tickets whose
/// TITLE shares the target's title words — the ordinary store
/// `search_fts` query built from the target's own title (see
/// [`title_query`]), scoped to
/// title rows, ranked by the store's title-boosted bm25, self excluded
/// structurally (the target can never match its own indexed title under the
/// exclusion). This is the API twin's default-build answer
/// (`GET /api/tasks/{id}/similar` → `data.engine: "fts"`) and the
/// embeddings handler's fallback for the no-index / no-model / no-chunks
/// Invalid class. Rows are `{id, title, snippet}` — deliberately SCORELESS:
/// bm25 magnitudes are not cosine similarities and the two engines' scales
/// must never mix in one UI.
pub fn similar_fts_with(
    resolved: &ResolvedProject,
    id: &str,
    limit: usize,
) -> Result<Output, TicketError> {
    // The shared NotFound envelope BEFORE anything else (parity with the
    // embeddings twin: an unknown or deleted id is unknown regardless of
    // any index) — and the reason a 404 can never fall back or mask.
    // TCK-0128: a legacy id resolves through its alias.
    let id = &resolved.store.resolve_ticket_id(id)?;
    let id: &str = id;
    let target = crate::task::require_live(resolved, id)?;
    let query = title_query(&target.title);
    // Hits arrive best-first (score, ticket tiebreakers); a ticket owns
    // exactly one title row, but the dedupe keeps the grouping honest even
    // if that ever changes. The target is pre-seeded as seen: the self
    // exclusion.
    let mut candidates: Vec<SimilarFtsRow> = Vec::new();
    if !query.is_empty() {
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        seen.insert(target.id.clone());
        for hit in resolved
            .store
            .search_fts(&query, SearchScope::Title.sources())?
        {
            if seen.insert(hit.ticket_id.clone()) {
                let title = resolved
                    .store
                    .get_ticket(&hit.ticket_id)?
                    .map(|ticket| ticket.title)
                    .unwrap_or_default();
                candidates.push(SimilarFtsRow {
                    id: hit.ticket_id,
                    title,
                    snippet: hit.snippet,
                });
            }
        }
    }
    let total = candidates.len();
    let window = if limit == 0 { total } else { limit };
    let rows: Vec<SimilarFtsRow> = candidates.into_iter().take(window).collect();
    let shown = rows.len();

    let data = json!({
        "engine": "fts",
        "rows": rows.iter().map(|row| json!({
            "id": row.id,
            "title": row.title,
            "snippet": row.snippet,
        })).collect::<Vec<_>>(),
        "shown": shown,
        "total": total,
    });
    Ok(Output::new(
        similar_fts_markdown(&target, &rows, total),
        data,
    ))
}

/// Rows of a typed similarity query's word fallback (TCK-1qaa).
pub const SIMILAR_WORDS_DEFAULT_LIMIT: usize = 5;

/// Words of one typed query that are looked for, and the index rows ranked:
/// a phrase has fewer, and somebody is typing.
const ANY_WORD_CAP: usize = 12;
const ANY_WORD_ROWS: usize = 50;

/// Words that say nothing about a ticket. Left out unless a query has no
/// other.
const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "can", "do", "does", "for", "from", "how",
    "i", "in", "is", "it", "my", "not", "of", "on", "or", "that", "the", "this", "to", "we",
    "what", "when", "where", "why", "with", "you",
];

/// What a typed similarity query answers without its meaning (TCK-1qaa):
/// the live tickets that hold any of its words, best first. The rows are
/// scoreless, like [`similar_fts_with`]'s; `reason` says why there is no
/// meaning to rank by.
pub fn similar_words_with(
    resolved: &ResolvedProject,
    text: &str,
    reason: &str,
    limit: usize,
) -> Result<Value, TicketError> {
    let mut candidates: Vec<FtsHit> = Vec::new();
    if let Some(query) = any_word_query(text) {
        let mut seen = std::collections::HashSet::new();
        for hit in resolved.store.search_fts_top(&query, ANY_WORD_ROWS)? {
            if seen.insert(hit.ticket_id.clone()) {
                candidates.push(hit);
            }
        }
    }
    let total = candidates.len();
    if limit > 0 {
        candidates.truncate(limit);
    }
    let mut rows = Vec::with_capacity(candidates.len());
    for hit in candidates {
        if let Some(ticket) = resolved.store.get_ticket(&hit.ticket_id)? {
            rows.push(json!({
                "id": ticket.id,
                "title": ticket.title,
                "status": ticket.status,
                "snippet": hit.snippet,
            }));
        }
    }
    Ok(json!({
        "engine": "fts",
        "reason": reason,
        "shown": rows.len(),
        "rows": rows,
        "total": total,
    }))
}

/// The distinct words of `text` as an FTS5 query matching any of them;
/// `None` when it has none. Quoted like [`title_query`]'s, so nothing in the
/// text is syntax.
fn any_word_query(text: &str) -> Option<String> {
    let mut words: Vec<String> = Vec::new();
    for word in text
        .split(|ch: char| !is_bareword(ch))
        .filter(|word| word.chars().any(char::is_alphanumeric))
    {
        let word = word.to_lowercase();
        if !words.contains(&word) {
            words.push(word);
        }
    }
    if words
        .iter()
        .any(|word| !STOP_WORDS.contains(&word.as_str()))
    {
        words.retain(|word| !STOP_WORDS.contains(&word.as_str()));
    }
    words.truncate(ANY_WORD_CAP);
    (!words.is_empty()).then(|| {
        words
            .iter()
            .map(|word| format!("\"{word}\""))
            .collect::<Vec<_>>()
            .join(" OR ")
    })
}

/// The target title as an FTS5 MATCH query: every bareword run (the
/// [`is_bareword`] alphabet — so `PRJ-0042` and `kebab-case` stay single
/// tokens, exactly like [`normalize_query`]'s hyphen rule) becomes a
/// quoted phrase, the terms ANDing as FTS5's bareword default. Punctuation
/// splits runs, and a run can never contain `"` (not a bareword rune), so
/// the quoting is injection-safe by construction. Runs without a single
/// alphanumeric rune (an em dash, guillemets — barewords by the scanner's
/// alphabet, but no tokens under the FTS5 tokenizer) are DROPPED: they
/// would phrase-match nothing at best and raise a MATCH syntax error at
/// worst (an empty phrase). A title with no usable runes at all yields an
/// EMPTY query → zero rows, never an error. Deterministic and pure.
fn title_query(title: &str) -> String {
    let mut terms: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in title.chars() {
        if is_bareword(ch) {
            current.push(ch);
        } else if !current.is_empty() {
            terms.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        terms.push(current);
    }
    terms
        .iter()
        .filter(|term| term.chars().any(|ch| ch.is_alphanumeric()))
        .map(|term| format!("\"{term}\""))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The markdown body: header `similar to <ID> (<title>) · top N of M ·
/// title match`, then the `# | ID | Title | Snippet` table (house
/// `_None._` when nothing matched). No score column — see
/// [`similar_fts_with`].
fn similar_fts_markdown(target: &Ticket, rows: &[SimilarFtsRow], total: usize) -> String {
    let mut out = format!(
        "similar to {} ({}) · top {} of {} · title match",
        target.id,
        inline_title(&target.title),
        rows.len(),
        total
    );
    if rows.is_empty() {
        out.push_str("\n\n_None._");
        return out;
    }
    out.push_str("\n\n| # | ID | Title | Snippet |");
    out.push_str("\n|---|---|---|---|");
    for (place, row) in rows.iter().enumerate() {
        out.push_str(&format!(
            "\n| {} | {} | {} | {} |",
            place + 1,
            row.id,
            cell(&inline_title(&row.title)),
            cell(&row.snippet),
        ));
    }
    out
}

/// The `fts.source` a domain column-filter name selects, if `name` is one
/// (case-insensitive — sqlite column names are).
fn domain_source(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "title" => Some(SOURCE_TITLE),
        "desc" => Some(SOURCE_DESC),
        "spec" => Some(SOURCE_SPEC),
        "report" => Some(SOURCE_REPORT),
        "comment" | "comments" => Some(SOURCE_COMMENT),
        "question" | "questions" => Some(SOURCE_QUESTION),
        "asset" | "assets" => Some(SOURCE_ASSET),
        _ => None,
    }
}

/// Translate a user query for FTS5 MATCH (see the module docs): domain
/// column filters become `body:` + a returned source constraint; hyphenated
/// barewords are quoted; a bare `-term` becomes `NOT term`. Returns the
/// rewritten query and the sources the query itself demands (deduped,
/// first-seen order — deterministic; empty = the query demands none).
/// Public for the translation tests; deterministic and pure.
pub fn normalize_query(query: &str) -> (String, Vec<&'static str>) {
    let chars: Vec<char> = query.chars().collect();
    let mut out = String::with_capacity(query.len() + 8);
    let mut sources: Vec<&'static str> = Vec::new();
    let mut in_quote = false;
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if in_quote {
            out.push(ch);
            if ch == '"' {
                in_quote = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_quote = true;
            out.push(ch);
            i += 1;
            continue;
        }
        if is_bareword(ch) {
            let start = i;
            while i < chars.len() && is_bareword(chars[i]) {
                i += 1;
            }
            let run: String = chars[start..i].iter().collect();
            let colon_next = i < chars.len() && chars[i] == ':';
            let minus_before = start > 0 && chars[start - 1] == '-';
            if colon_next && !minus_before {
                if let Some(source) = domain_source(&run) {
                    if !sources.contains(&source) {
                        sources.push(source);
                    }
                    // Consume the colon with the rewrite; the term that
                    // follows passes through the scanner normally.
                    out.push_str("body:");
                    i += 1;
                    continue;
                }
            }
            // A leading `-` with no column after it is the spec's NOT
            // shorthand: FTS5 itself parses `-x` as column-negation sugar
            // and errors ("no such column") on a plain word, so rewrite to
            // the `NOT` keyword. `-title:x` (real column-negation sugar)
            // and a `-` term right after a filter's colon (`title:-x`)
            // keep their column meaning and stay verbatim below.
            if run.starts_with('-') && !colon_next && !out.ends_with(':') {
                let term = &run[1..];
                if !term.is_empty() {
                    out.push_str("NOT ");
                    if term.contains('-') {
                        // Same hyphen quoting as a positive bareword, so
                        // `-kebab-case` negates the whole token.
                        out.push('"');
                        out.push_str(term);
                        out.push('"');
                    } else {
                        out.push_str(term);
                    }
                    continue;
                }
            }
            if run.contains('-') && !run.starts_with('-') {
                // Quote so tokenchars apply; a following `*` (prefix) stays
                // outside the quotes, where FTS5 reads it as a prefix mark.
                out.push('"');
                out.push_str(&run);
                out.push('"');
            } else {
                out.push_str(&run);
            }
            continue;
        }
        out.push(ch);
        i += 1;
    }
    (out, sources)
}

/// Count the FTS5 terms a TRANSLATED query evaluates (the complexity-guard
/// input; see [`SEARCH_TERM_CAP`]): each quoted phrase is one term, each
/// bareword run that is neither an operator (`AND`/`OR`/`NOT`) nor a
/// column prefix (`body:`) is one. Punctuation — parentheses, `*`, `:` —
/// is not a term. Deterministic and pure.
fn count_terms(fts_query: &str) -> usize {
    let chars: Vec<char> = fts_query.chars().collect();
    let mut terms = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            // A phrase is one term however many words it holds.
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                i += 1;
            }
            i += 1;
            terms += 1;
            continue;
        }
        if is_bareword(ch) {
            let start = i;
            while i < chars.len() && is_bareword(chars[i]) {
                i += 1;
            }
            let run: String = chars[start..i].iter().collect();
            let colon_next = i < chars.len() && chars[i] == ':';
            let operator = matches!(run.as_str(), "AND" | "OR" | "NOT");
            if !colon_next && !operator {
                terms += 1;
            }
            continue;
        }
        i += 1;
    }
    terms
}

#[cfg(test)]
mod fuzz_props {
    //! TCK-w7ea: [`title_query`] properties (private, so in-crate). Its
    //! doc promises "never an error": every generated title's query is
    //! accepted by a real FTS5 index (no MATCH syntax error), and a title
    //! without one alphanumeric rune yields the EMPTY query (the caller's
    //! zero-rows short-circuit).
    use super::*;
    use crate::model::TicketStatus;
    use crate::store::{NewTicket, Store};
    use crate::test_rng::{Rng, ITERATIONS};

    /// FTS5 query syntax, punctuation, and unicode edges (marks that are
    /// Alphabetic to Rust but no token to the unicode61 tokenizer).
    const TOKENS: &[&str] = &[
        "fix",
        "Bug",
        "AND",
        "OR",
        "NOT",
        "NEAR",
        "NEAR(",
        "*",
        "^",
        "\"",
        "'",
        "(",
        ")",
        ":",
        "-",
        "--",
        "+",
        "title:",
        "{",
        "}",
        "[",
        "]",
        ",",
        ".",
        "\u{2014}",
        "\u{ab}",
        "\u{bb}",
        "\u{e9}",
        "\u{4e2d}\u{6587}",
        "\u{1f600}",
        "_",
        "PRJ-0042",
        "kebab-case",
        "x*",
        "-a",
        "a-",
        "\u{b2}",
        "\u{a0}",
        "\u{200b}",
        "e\u{301}",
        "\u{301}",
        "\u{93e}",
        "\u{345}",
        "\u{df}",
        "\u{130}",
        "0",
        "42",
        " ",
        "  ",
        "\u{3000}",
        "\u{ff01}",
        "\u{2160}",
    ];

    const PUNCT: &[&str] = &[
        "!", "?", "(", ")", "\"", "'", ":", ";", ",", ".", "*", "^", "\u{2014}", "\u{ab}",
        "\u{bb}", "-", "_", "  ", "\u{301}", "\u{200b}", "\u{3000}",
    ];

    fn gen_title(rng: &mut Rng, vocab: &[&str]) -> String {
        let mut title = String::new();
        for _ in 0..=rng.below(8) {
            title.push_str(rng.pick(vocab));
            if rng.below(2) == 0 {
                title.push(' ');
            }
        }
        title
    }

    #[test]
    fn title_query_never_a_match_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        let mut rng = Rng::new(0x7ea0_0002_2026_1115);
        // A few real rows so queries run against a populated index.
        for _ in 0..8 {
            let title = format!("seed {}", gen_title(&mut rng, TOKENS));
            store
                .create_ticket(
                    "TCK",
                    NewTicket {
                        title: title.trim().to_string(),
                        status: TicketStatus::Todo,
                        theme: None,
                        release: None,
                    },
                )
                .expect("seed ticket");
        }
        for index in 0..ITERATIONS {
            let title = gen_title(&mut rng, TOKENS);
            let query = title_query(&title);
            assert_eq!(query, title_query(&title), "deterministic");
            if !query.is_empty() {
                if let Err(err) = store.search_fts(&query, SearchScope::Title.sources()) {
                    panic!("iteration {index}: title {title:?} → query {query:?}: {err:?}");
                }
            }
            let punct = gen_title(&mut rng, PUNCT);
            assert_eq!(
                title_query(&punct),
                "",
                "iteration {index}: an all-punctuation title {punct:?} yields no query"
            );
        }
    }

    #[test]
    fn any_word_queries_drop_what_says_nothing_and_quote_the_rest() {
        let query = |text: &str| any_word_query(text);
        assert_eq!(
            query("How does the Login-page \"OR\" login-PAGE end?").as_deref(),
            Some("\"login-page\" OR \"end\"")
        );
        assert_eq!(
            query("what is it").as_deref(),
            Some("\"what\" OR \"is\" OR \"it\"")
        );
        assert_eq!(query(" … -- ! "), None);
        let long: Vec<String> = (0..40).map(|n| format!("word{n}")).collect();
        let long = any_word_query(&long.join(" ")).unwrap_or_default();
        assert_eq!(long.matches(" OR ").count(), ANY_WORD_CAP - 1);
    }
}
