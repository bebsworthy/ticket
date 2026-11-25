//! Finding tickets and questions by the ids in a typed or pasted text
//! (TCK-9hkw, SPEC §7 "Lookup by id"): the rules behind `GET /api/lookup`,
//! which the ⌘K palette asks. Pure but for [`find`], which reads one
//! project; who reads the projects is `server/lookup.rs`.
//!
//! - **Written out** (`TCK-jva` of a known project, `q-ca1`): an id wherever
//!   it stands in the text, whatever is around it (quotes, brackets, a URL,
//!   a directory name).
//! - **Bare** (`jva`, `ca1cyjb`, `42`): an ordinary word may look the same,
//!   so it only counts when the whole text can be a list of ids
//!   ([`is_id_list`]), and its partial matches are told apart
//!   ([`Match::Word`]) for the reader to put after everything else.
//!
//! The alphabet is the ids' own (`ids::CROCKFORD`): a word with an `i`, `l`,
//! `o` or `u` is never an id.

use serde_json::{json, Value};

use crate::error::TicketError;
use crate::ids;
use crate::store::{IdHit, Store};

/// Characters before a partial written-out id (after `TCK-` or `q-`) is
/// looked up.
const WRITTEN_MIN: usize = 2;
/// The same for a bare one.
const BARE_MIN: usize = 3;
/// How many ids of one text are looked up, and rows answered.
const MAX_ROWS: usize = 20;
/// How many of the rows may be partial matches.
const MAX_PARTIAL: usize = 8;

/// One id to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    shape: Shape,
    /// What follows the `-`, lower-case.
    suffix: String,
    /// Only the whole id: more text follows it (`TCK-k3v9-Title`).
    whole: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Shape {
    /// `<CODE>-…`
    Ticket(String),
    /// `q-…`, of the project a URL around it names.
    Question(Option<String>),
    /// A suffix alone, of a ticket or a question.
    Bare,
    /// Digits alone: a legacy ticket number.
    Number,
}

/// How a row answers its term; the order rows are listed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Match {
    /// The id itself.
    Exact,
    /// The start of a written-out id.
    Partial,
    /// The start of a bare suffix: the text may be an ordinary word.
    Word,
}

impl Match {
    fn as_str(self) -> &'static str {
        match self {
            Match::Exact => "exact",
            Match::Partial => "partial",
            Match::Word => "word",
        }
    }
}

/// One project's answer to one term.
#[derive(Debug)]
pub struct Found {
    term: usize,
    matched: Match,
    hit: IdHit,
}

/// The ids in `text`, in order; `codes` are the projects' shortcodes.
pub fn parse(text: &str, codes: &[&str]) -> Vec<Term> {
    let read: Vec<Option<Term>> = words(text)
        .map(|(start, word)| written(&text[..start], word, codes).or_else(|| bare(word)))
        .collect();
    let list = is_id_list(&read);
    let mut terms: Vec<Term> = Vec::new();
    for term in read.iter().flatten() {
        let alone = read.len() == 1;
        let mut term = term.clone();
        if is_bare(&term) && !list {
            continue;
        }
        // Beside others, a bare id is only ever a whole one.
        term.whole |= is_bare(&term) && !alone;
        if !terms.contains(&term) && terms.len() < MAX_ROWS {
            terms.push(term);
        }
    }
    terms
}

/// The text's words and where they start: letters, digits, `-` and `_`,
/// without the `-` and `_` around them.
fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let inside = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    text.split(move |c| !inside(c)).filter_map(move |run| {
        let word = run.trim_matches(['-', '_']);
        let start = word.as_ptr() as usize - text.as_ptr() as usize;
        (!word.is_empty()).then_some((start, word))
    })
}

/// A written-out id; `before` is the text in front of it.
fn written(before: &str, word: &str, codes: &[&str]) -> Option<Term> {
    let code = codes
        .iter()
        .filter(|code| strip_prefix_ci(word, code).is_some_and(|rest| rest.starts_with('-')))
        .max_by_key(|code| code.len());
    let (shape, rest) = match code {
        Some(code) => (Shape::Ticket((*code).to_string()), &word[code.len() + 1..]),
        None => {
            let rest = strip_prefix_ci(word, "q-")?;
            (Shape::Question(project_before(before, codes)), rest)
        }
    };
    let (suffix, whole) = match rest.split_once(['-', '_']) {
        Some((suffix, _)) => (suffix, true),
        None => (rest, false),
    };
    let suffix = suffix.to_ascii_lowercase();
    let number = suffix.bytes().all(|b| b.is_ascii_digit());
    (is_suffix(&suffix) && (number || suffix.len() >= WRITTEN_MIN)).then_some(Term {
        shape,
        suffix,
        whole,
    })
}

/// The project a question's URL names right before its id: `/TCK/q/<qid>`,
/// or `TCK.<qid>` (the all-projects inbox).
fn project_before(before: &str, codes: &[&str]) -> Option<String> {
    let before = before
        .strip_suffix("/q/")
        .or_else(|| before.strip_suffix('.'))?;
    let start = before
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .map_or(0, |at| at + 1);
    codes
        .iter()
        .find(|code| {
            before
                .get(start..)
                .is_some_and(|word| word.eq_ignore_ascii_case(code))
        })
        .map(|code| (*code).to_string())
}

/// A bare suffix or number.
fn bare(word: &str) -> Option<Term> {
    let suffix = word.to_ascii_lowercase();
    let shape = if suffix.bytes().all(|b| b.is_ascii_digit()) {
        Shape::Number
    } else if is_suffix(&suffix) && suffix.len() >= BARE_MIN {
        Shape::Bare
    } else {
        return None;
    };
    Some(Term {
        shape,
        suffix,
        whole: false,
    })
}

/// Whether bare suffixes count: one word alone, or nothing but ids, of
/// which at least one is not a plain word. Numbers and plain words together
/// (`step 3`) are a sentence.
fn is_id_list(read: &[Option<Term>]) -> bool {
    let terms: Vec<&Term> = read.iter().flatten().collect();
    if terms.len() != read.len() {
        return false;
    }
    let any_word = terms.iter().any(|term| is_word(term));
    let any_number = terms.iter().any(|term| term.shape == Shape::Number);
    read.len() == 1 || !any_word || (!any_number && terms.iter().any(|term| !is_word(term)))
}

fn is_bare(term: &Term) -> bool {
    matches!(term.shape, Shape::Bare | Shape::Number)
}

/// A bare suffix without a digit.
fn is_word(term: &Term) -> bool {
    term.shape == Shape::Bare && !term.suffix.bytes().any(|b| b.is_ascii_digit())
}

/// Nothing but id characters (lower-case).
fn is_suffix(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| ids::CROCKFORD.contains(&b))
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// Whether `terms` can name anything in project `code`: what does not need
/// reading is not read.
pub fn concerns(terms: &[Term], code: &str) -> bool {
    terms.iter().any(|term| match &term.shape {
        Shape::Ticket(own) => own == code,
        Shape::Question(named) => named.as_deref().is_none_or(|named| named == code),
        Shape::Bare | Shape::Number => true,
    })
}

/// What `terms` name in the project `code`. A bare number is a legacy id
/// only of the `current` project, or of any when there is none: every
/// migrated project has a 42.
pub fn find(
    store: &Store,
    code: &str,
    current: Option<&str>,
    terms: &[Term],
) -> Result<Vec<Found>, TicketError> {
    let mut found = Vec::new();
    for (term, wanted) in terms.iter().enumerate() {
        let suffix = wanted.suffix.as_str();
        let mut add = |matched: Match, hits: Vec<IdHit>| {
            found.extend(hits.into_iter().map(|hit| Found { term, matched, hit }));
        };
        let ticket = format!("{code}-{suffix}");
        let question = format!("q-{suffix}");
        let limit = MAX_PARTIAL as u32;
        match &wanted.shape {
            Shape::Ticket(own) => {
                if own != code {
                    continue;
                }
                let id = legacy_id(code, suffix).unwrap_or_else(|| ticket.clone());
                add(Match::Exact, store.ticket_by_id(&id)?.into_iter().collect());
                if !wanted.whole && suffix.len() >= WRITTEN_MIN {
                    add(Match::Partial, store.tickets_by_prefix(&ticket, limit)?);
                }
            }
            Shape::Question(named) => {
                if named.as_deref().is_some_and(|named| named != code) {
                    continue;
                }
                add(Match::Exact, store.questions_by_id(&question)?);
                if !wanted.whole && suffix.len() >= WRITTEN_MIN {
                    add(Match::Partial, store.questions_by_prefix(&question, limit)?);
                }
            }
            Shape::Bare | Shape::Number => {
                if wanted.shape == Shape::Bare {
                    add(
                        Match::Exact,
                        store.ticket_by_id(&ticket)?.into_iter().collect(),
                    );
                    add(Match::Exact, store.questions_by_id(&question)?);
                } else if current.is_none_or(|current| current == code) {
                    if let Some(id) = legacy_id(code, suffix) {
                        add(Match::Exact, store.ticket_by_id(&id)?.into_iter().collect());
                    }
                }
                if !wanted.whole && suffix.len() >= BARE_MIN {
                    add(Match::Word, store.tickets_by_prefix(&ticket, limit)?);
                    add(Match::Word, store.questions_by_prefix(&question, limit)?);
                }
            }
        }
    }
    Ok(found)
}

/// The id of a legacy ticket number in any zero padding; ids start at 1.
fn legacy_id(code: &str, digits: &str) -> Option<String> {
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number = digits.trim_start_matches('0');
    (!number.is_empty()).then(|| format!("{code}-{number:0>4}"))
}

/// `{rows, skipped}` from every project's answer, in project order. Rows:
/// exact ids first, then partial ones, then those that may be a word; each
/// in the order of the text's ids, the current project first, what is open
/// before what is closed, tickets before questions.
pub fn data(
    projects: Vec<(String, Result<Vec<Found>, TicketError>)>,
    current: Option<&str>,
) -> Value {
    let mut rows: Vec<(String, Found)> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    for (code, answer) in projects {
        match answer {
            Ok(found) => rows.extend(found.into_iter().map(|row| (code.clone(), row))),
            Err(err) => skipped.push(json!({
                "shortcode": code,
                "error": { "code": err.kind.code(), "message": err.message },
            })),
        }
    }
    // Stable: what is equal keeps the project order.
    rows.sort_by_key(|(code, row)| {
        (
            row.matched,
            row.term,
            current != Some(code.as_str()),
            row.hit.is_closed(),
            row.hit.ticket.is_some(),
        )
    });
    let mut shown: Vec<(String, Found)> = Vec::new();
    let mut partial = 0;
    for (code, row) in rows {
        let seen = shown
            .iter()
            .any(|(other, prior)| *other == code && prior.hit.id == row.hit.id);
        let room = row.matched == Match::Exact || partial < MAX_PARTIAL;
        if seen || !room || shown.len() == MAX_ROWS {
            continue;
        }
        partial += usize::from(row.matched != Match::Exact);
        shown.push((code, row));
    }
    let rows: Vec<Value> = shown
        .into_iter()
        .map(|(code, row)| {
            json!({
                "kind": if row.hit.ticket.is_some() { "question" } else { "ticket" },
                "project": code,
                "id": row.hit.id,
                "ticket": row.hit.ticket,
                "title": row.hit.title,
                "status": row.hit.status,
                "match": row.matched.as_str(),
            })
        })
        .collect();
    json!({ "rows": rows, "skipped": skipped })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODES: [&str; 4] = ["TCK", "AF", "AB", "AB-CD"];

    /// Each term as written: `TCK-jva`, `q-ca1`, `AF/q-000045`, `=jvaf`
    /// (bare), `#42`; a trailing `!` is whole only.
    fn terms(text: &str) -> Vec<String> {
        parse(text, &CODES)
            .into_iter()
            .map(|term| {
                let suffix = &term.suffix;
                let shown = match &term.shape {
                    Shape::Ticket(code) => format!("{code}-{suffix}"),
                    Shape::Question(None) => format!("q-{suffix}"),
                    Shape::Question(Some(code)) => format!("{code}/q-{suffix}"),
                    Shape::Bare => format!("={suffix}"),
                    Shape::Number => format!("#{suffix}"),
                };
                format!("{shown}{}", if term.whole { "!" } else { "" })
            })
            .collect()
    }

    #[test]
    fn ids_typed_and_pasted() {
        for (text, want) in [
            // The ticket's table.
            ("TCK-jvaf", &["TCK-jvaf"][..]),
            ("jvaf", &["=jvaf"]),
            ("TCK-jva", &["TCK-jva"]),
            ("`TCK-jvaf`", &["TCK-jvaf"]),
            ("AF-00krg", &["AF-00krg"]),
            ("q-ca1cyjb", &["q-ca1cyjb"]),
            ("TCK-s19b, TCK-sc5p", &["TCK-s19b", "TCK-sc5p"]),
            // Parts, any case.
            ("jva", &["=jva"]),
            // Letters only (TCK-xm9z), of four or five.
            ("TCK-mapk", &["TCK-mapk"]),
            ("tck-MAPKS", &["TCK-mapks"]),
            ("mapks", &["=mapks"]),
            ("tck-JV", &["TCK-jv"]),
            ("Q-CA1", &["q-ca1"]),
            ("ca1cyjb", &["=ca1cyjb"]),
            // Legacy.
            ("TCK-0042", &["TCK-0042"]),
            ("tck-3", &["TCK-3"]),
            ("42", &["#42"]),
            ("#42", &["#42"]),
            ("q-000045", &["q-000045"]),
            // Noise around it.
            (" “TCK-jvaf”. ", &["TCK-jvaf"]),
            ("(jvaf),", &["=jvaf"]),
            ("**[TCK-jvaf]**:", &["TCK-jvaf"]),
            ("_TCK-jvaf_ - ", &["TCK-jvaf"]),
            ("<q-ca1cyjb>!", &["q-ca1cyjb"]),
            ("é TCK-jvaf é", &["TCK-jvaf"]),
            // Too short.
            ("TCK-j", &[]),
            ("q-c", &[]),
            ("jv", &[]),
            ("", &[]),
            ("TCK-", &["=tck"]),
            // Letters no id has.
            ("TCK-jvai", &[]),
            ("jump", &[]),
            ("café", &[]),
            // No such project; hyphenated words.
            ("ZZ-jvaf", &[]),
            ("e2e-release", &[]),
            // A shortcode may hold a hyphen: the longest one wins.
            ("ab-cd-k3v9", &["AB-CD-k3v9"]),
            ("AB-cd12", &["AB-cd12"]),
        ] {
            assert_eq!(terms(text), want, "{text:?}");
        }
    }

    #[test]
    fn urls_and_paths() {
        let url = "http://127.0.0.1:7878";
        for (text, want) in [
            (format!("{url}/TCK/t/TCK-jvaf"), &["TCK-jvaf"][..]),
            (
                format!("<{url}/TCK/t/TCK-jvaf?tab=spec#c-1a2b3c4>"),
                &["TCK-jvaf"],
            ),
            (format!("{url}/TCK/tck-42"), &["TCK-42"]),
            (format!("{url}/AF/board?peek=AF-00krg"), &["AF-00krg"]),
            // The project of a question's URL goes with it.
            (format!("{url}/AF/q/q-000045"), &["AF/q-000045"]),
            (format!("{url}/q?q=AF.q-ca1cyjb"), &["AF/q-ca1cyjb"]),
            (
                "docs/tasks/TCK-9hkw-Search_Finds_Tickets/ticket.md".into(),
                &["TCK-9hkw!"],
            ),
        ] {
            assert_eq!(terms(&text), want, "{text:?}");
        }
        // Only a question's own URL does that.
        assert_eq!(terms("see AF. q-ca1cyjb"), ["q-ca1cyjb"]);
        assert_eq!(terms("ZZ/q/q-ca1cyjb"), ["q-ca1cyjb"]);
    }

    /// Written-out ids count in any text; bare ones only in a list of ids.
    #[test]
    fn sentences_and_lists() {
        for (text, want) in [
            (
                "Fixed TCK-jvaf and q-ca1cyjb on 2026-11-24 in 3 places",
                &["TCK-jvaf", "q-ca1cyjb"][..],
            ),
            ("s19b, sc5p", &["=s19b!", "=sc5p!"]),
            ("jvaf s19b", &["=jvaf!", "=s19b!"]),
            ("TCK-s19b jvaf", &["TCK-s19b", "=jvaf!"]),
            ("42, 43", &["#42!", "#43!"]),
            ("TCK-jvaf TCK-jvaf", &["TCK-jvaf"]),
            ("task page", &[]),
            ("the server has recent changes", &[]),
            ("mapks bdfgh", &[]),
            ("the search in TCK-mapks", &["TCK-mapks"]),
            ("step 3", &[]),
            ("e2e tests for search", &[]),
            ("v13 schema", &["=v13!", "=schema!"]),
            ("new ticket", &[]),
        ] {
            assert_eq!(terms(text), want, "{text:?}");
        }
        let many: Vec<String> = (0..50).map(|n| format!("TCK-a{n:03}")).collect();
        assert_eq!(terms(&many.join(" ")).len(), MAX_ROWS);
    }

    #[test]
    fn only_concerned_projects_are_read() {
        let of = |text: &str| -> Vec<&str> {
            let terms = parse(text, &CODES);
            CODES
                .into_iter()
                .filter(|code| concerns(&terms, code))
                .collect()
        };
        assert_eq!(of("TCK-jva, AF-00krg"), ["TCK", "AF"]);
        assert_eq!(of("/AF/q/q-ca1cyjb"), ["AF"]);
        assert_eq!(of("q-ca1"), CODES);
        assert_eq!(of("jva"), CODES);
        assert!(of("jump").is_empty());
    }
}
