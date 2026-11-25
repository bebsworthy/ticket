//! What the terms of a query keep (TCK-yj16). The values that name something
//! of the project (ids, themes) are looked up first, all of them, so that a
//! wrong one is an error whatever the terms before it left; then each term
//! thins the live tickets out, in the order written.

use std::collections::{HashMap, HashSet};
use std::fmt;

use chrono::{NaiveDateTime, TimeDelta};
use serde_json::{json, Value};

use super::keys::{Has, Is, Link, Moment};
use super::parse::{parse, Ago, At, StatusIs, Term, What, When};
use super::{one_line, QueryError};
use crate::clock::{now_utc, TS_FORMAT};
use crate::error::TicketError;
use crate::project::resolution::ResolvedProject;
use crate::store::{is_open_status, QueryTicket, Store};

/// The answer to a query.
#[derive(Debug, Default)]
pub struct Found {
    /// In board order.
    pub ids: Vec<String>,
    /// The tickets its `under:` terms name: the roots of a tree.
    pub under: Vec<String>,
    /// The term that left nothing.
    pub nothing_left: Option<NothingLeft>,
    /// Which ticket the start of an id named.
    pub notes: Vec<String>,
}

#[derive(Debug)]
pub struct NothingLeft {
    term: String,
    before: usize,
}

impl NothingLeft {
    pub fn json(&self) -> Value {
        json!({ "term": self.term, "before": self.before })
    }
}

impl fmt::Display for NothingLeft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "nothing left after {} ({} before)",
            self.term, self.before
        )
    }
}

/// Runs inside the caller's [`Store::reading`].
pub fn evaluate(resolved: &ResolvedProject, text: &str) -> Result<Found, TicketError> {
    let query = parse(text).map_err(|err| err.in_query(text))?;
    let store = &resolved.store;
    let tickets = store.query_tickets()?;
    let mut found = Found::default();
    let mut named: Vec<Vec<String>> = Vec::with_capacity(query.terms.len());
    for term in &query.terms {
        let ids = match &term.value.what {
            What::Link(link, ids) => {
                let ids = look_up(resolved, text, ids, &mut found.notes)?;
                if *link == Link::Under && !term.value.negated {
                    found.under.extend(ids.iter().cloned());
                }
                ids
            }
            What::Theme(themes) => {
                known_themes(store, text, themes, &tickets)?;
                Vec::new()
            }
            _ => Vec::new(),
        };
        named.push(ids);
    }
    let mut facts = Facts::new(store, &tickets);
    let mut kept: Vec<&QueryTicket> = tickets.iter().collect();
    for (term, ids) in query.terms.iter().zip(&named) {
        let before = kept.len();
        let Term { negated, what } = &term.value;
        let keeps = facts.keeps(what, ids)?;
        kept.retain(|ticket| keeps.has(ticket) != *negated);
        if kept.is_empty() {
            let term = one_line(text.get(term.span.clone()).unwrap_or_default());
            found.nothing_left = Some(NothingLeft { term, before });
            break;
        }
    }
    found.ids = kept.into_iter().map(|ticket| ticket.id.clone()).collect();
    Ok(found)
}

/// The live tickets `written` names: whole ids or the start of one, as in any
/// read (SPEC §6 "Part of an id").
fn look_up(
    resolved: &ResolvedProject,
    text: &str,
    written: &[At<String>],
    notes: &mut Vec<String>,
) -> Result<Vec<String>, TicketError> {
    let (store, code) = (&resolved.store, &resolved.shortcode);
    let mut ids = Vec::with_capacity(written.len());
    for At { value: raw, span } in written {
        let wrong = |reason: String| QueryError::new(span.start, reason);
        let matches = store.id_matches(code, raw)?;
        let id = match &matches.tickets[..] {
            [] => store.resolve_ticket_id(raw)?,
            [only] => {
                let note = format!("{raw} is {} · {}", only.id, only.title);
                if !notes.contains(&note) {
                    notes.push(note);
                }
                only.id.clone()
            }
            several => {
                let more = if matches.more { " and more" } else { "" };
                return Err(wrong(format!("{raw:?} is the start of several IDs{more}"))
                    .expecting(several.iter().map(|hit| hit.id.clone()))
                    .in_query(text));
            }
        };
        match store
            .ticket_refs(std::slice::from_ref(&id))?
            .pop()
            .flatten()
        {
            Some(ticket) if !ticket.deleted => ids.push(ticket.id),
            Some(ticket) => return Err(wrong(format!("{} is deleted", ticket.id)).in_query(text)),
            None => {
                return Err(wrong(format!("there is no ticket {raw:?} in {code}")).in_query(text))
            }
        }
    }
    Ok(ids)
}

/// A theme nobody has registered and no ticket has is a mistake.
fn known_themes(
    store: &Store,
    text: &str,
    written: &[At<Option<String>>],
    tickets: &[QueryTicket],
) -> Result<(), TicketError> {
    let mut known: HashSet<String> = HashSet::new();
    for At { value, span } in written {
        let Some(theme) = value else { continue };
        if known.is_empty() {
            known = store
                .themes_list()?
                .into_iter()
                .map(|row| row.theme.slug)
                .collect();
        }
        let carried = || {
            tickets
                .iter()
                .any(|ticket| ticket.theme.as_deref() == Some(theme.as_str()))
        };
        if !known.contains(theme) && !carried() {
            let mut expected: Vec<String> = known.into_iter().collect();
            expected.sort();
            expected.push("none".to_string());
            return Err(
                QueryError::new(span.start, format!("{theme:?} is not a theme"))
                    .expecting(expected)
                    .in_query(text),
            );
        }
    }
    Ok(())
}

/// The tickets a term keeps, negation aside.
enum Keeps<'a> {
    Ids(HashSet<String>),
    When(Box<dyn Fn(&QueryTicket) -> bool + 'a>),
}

impl Keeps<'_> {
    fn has(&self, ticket: &QueryTicket) -> bool {
        match self {
            Keeps::Ids(ids) => ids.contains(&ticket.id),
            Keeps::When(test) => test(ticket),
        }
    }
}

/// What the terms ask about the tickets: each read once, when the first
/// term asks.
struct Facts<'s> {
    store: &'s Store,
    tickets: &'s [QueryTicket],
    now: String,
    /// The open tickets that are not ready, and whether something blocks them.
    not_ready: Option<HashMap<String, bool>>,
    having: HashMap<Has, HashSet<String>>,
    /// From the blocker to the blocked, both live.
    blocks: Option<Edges>,
    /// From the parent to the child, deleted tickets included: they do not
    /// cut the line.
    parents: Option<Edges>,
    related: Option<Edges>,
}

/// `slot`'s value, read on first use.
fn once<T>(
    slot: &mut Option<T>,
    read: impl FnOnce() -> Result<T, TicketError>,
) -> Result<&T, TicketError> {
    let value = match slot.take() {
        Some(value) => value,
        None => read()?,
    };
    Ok(slot.insert(value))
}

impl<'s> Facts<'s> {
    fn new(store: &'s Store, tickets: &'s [QueryTicket]) -> Facts<'s> {
        Facts {
            store,
            tickets,
            now: now_utc(),
            not_ready: None,
            having: HashMap::new(),
            blocks: None,
            parents: None,
            related: None,
        }
    }

    /// `ids` are the ones a link term names, looked up.
    fn keeps<'a>(&'a mut self, what: &'a What, ids: &[String]) -> Result<Keeps<'a>, TicketError> {
        Ok(match what {
            What::Text(text) => Keeps::Ids(self.store.query_text(text)?),
            What::Status(wanted) => Keeps::When(Box::new(|ticket| {
                wanted.iter().any(|status| match status {
                    StatusIs::Open => ticket.is_open(),
                    StatusIs::Closed => !ticket.is_open(),
                    StatusIs::Exactly(status) => ticket.status == status.as_str(),
                })
            })),
            What::Theme(wanted) => Keeps::When(Box::new(|ticket| {
                wanted.iter().any(|theme| theme.value == ticket.theme)
            })),
            What::Release(wanted) => {
                Keeps::When(Box::new(|ticket| wanted.contains(&ticket.release)))
            }
            What::Assignee(wanted) => {
                Keeps::When(Box::new(|ticket| wanted.contains(&ticket.assignee)))
            }
            What::Is(wanted) => {
                let (store, now) = (self.store, &self.now);
                let not_ready = if wanted
                    .iter()
                    .any(|is| matches!(is, Is::Ready | Is::Blocked))
                {
                    Some(once(&mut self.not_ready, || store.not_ready_kinds(now))?)
                } else {
                    None
                };
                Keeps::When(Box::new(move |ticket| {
                    let held = not_ready.and_then(|not_ready| not_ready.get(&ticket.id));
                    wanted.iter().any(|is| match is {
                        Is::Ready => ticket.is_open() && held.is_none(),
                        Is::Blocked => held == Some(&true),
                        Is::Open => ticket.is_open(),
                        Is::Closed => !ticket.is_open(),
                        Is::Assigned => ticket.assignee.is_some(),
                    })
                }))
            }
            What::Has(wanted) => {
                for has in wanted {
                    if !self.having.contains_key(has) {
                        let having = self.having(*has)?;
                        self.having.insert(*has, having);
                    }
                }
                let having = &self.having;
                Keeps::When(Box::new(move |ticket| {
                    let has = |has| having.get(has).is_some_and(|ids| ids.contains(&ticket.id));
                    wanted.iter().any(has)
                }))
            }
            What::When(moment, wanted) => {
                let spans: Vec<Days> = wanted
                    .iter()
                    .map(|when| Days::of(when, &self.now))
                    .collect();
                Keeps::When(Box::new(move |ticket| {
                    let stamp = match moment {
                        Moment::Created => Some(&ticket.created_at),
                        Moment::Modified => Some(&ticket.modified_at),
                        Moment::Closed => ticket.closed_at.as_ref(),
                        Moment::Moved => Some(&ticket.status_changed_at),
                    };
                    stamp.is_some_and(|stamp| spans.iter().any(|span| span.holds(stamp)))
                }))
            }
            What::Link(link, _) => Keeps::Ids(match link {
                Link::Id => ids.iter().cloned().collect(),
                Link::Under => self.parents()?.to.reached(ids),
                Link::ChildOf => self.parents()?.to.next(ids),
                Link::BlockedBy => self.blocks()?.to.reached(ids),
                Link::Blocks => self.blocks()?.from.reached(ids),
                Link::Related => {
                    let store = self.store;
                    let read = || Ok(Edges::of(store.query_related()?));
                    let edges = once(&mut self.related, read)?;
                    let mut related = edges.to.next(ids);
                    related.extend(edges.from.next(ids));
                    related
                }
            }),
        })
    }

    fn having(&mut self, has: Has) -> Result<HashSet<String>, TicketError> {
        let tickets = self.tickets;
        let ids = |keep: fn(&QueryTicket) -> bool| -> HashSet<String> {
            let kept = tickets.iter().filter(|ticket| keep(ticket));
            kept.map(|ticket| ticket.id.clone()).collect()
        };
        Ok(match has {
            Has::Spec => self.store.query_with_spec()?,
            Has::Report => self.store.query_with_report()?,
            Has::Questions => self.store.query_with_questions()?,
            Has::Comments => self.store.query_with_comments()?,
            Has::Assets => self.store.query_with_assets()?,
            Has::Children => self.parents()?.from.next(&ids(|_| true)),
            Has::Parent => self.parents()?.to.next(&ids(|_| true)),
            Has::Blockers => self.blocks()?.to.next(&ids(QueryTicket::is_open)),
        })
    }

    fn blocks(&mut self) -> Result<&Edges, TicketError> {
        let store = self.store;
        once(&mut self.blocks, || Ok(Edges::of(store.query_blocks()?)))
    }

    fn parents(&mut self) -> Result<&Edges, TicketError> {
        let store = self.store;
        once(&mut self.parents, || {
            let parents = store.parents_by_child()?;
            Ok(Edges::of(
                parents.into_iter().map(|(child, parent)| (parent, child)),
            ))
        })
    }
}

/// The edges of one kind, each way.
struct Edges {
    to: Targets,
    from: Targets,
}

impl Edges {
    fn of(edges: impl IntoIterator<Item = (String, String)>) -> Edges {
        let (mut to, mut from) = (Targets::default(), Targets::default());
        for (start, end) in edges {
            from.0.entry(end.clone()).or_default().push(start.clone());
            to.0.entry(start).or_default().push(end);
        }
        Edges { to, from }
    }
}

/// Where the edges lead, by where they start.
#[derive(Default)]
struct Targets(HashMap<String, Vec<String>>);

impl Targets {
    /// One edge away from `starts`.
    fn next<'i>(&self, starts: impl IntoIterator<Item = &'i String>) -> HashSet<String> {
        let targets = starts.into_iter().filter_map(|from| self.0.get(from));
        targets.flatten().cloned().collect()
    }

    /// One edge or more away from `starts`. Each ticket is passed once.
    fn reached(&self, starts: &[String]) -> HashSet<String> {
        let mut seen: HashSet<&str> = HashSet::new();
        let mut todo: Vec<&str> = starts.iter().map(String::as_str).collect();
        while let Some(from) = todo.pop() {
            for to in self.0.get(from).into_iter().flatten() {
                if seen.insert(to) {
                    todo.push(to);
                }
            }
        }
        seen.into_iter().map(str::to_string).collect()
    }
}

impl QueryTicket {
    fn is_open(&self) -> bool {
        is_open_status(&self.status)
    }
}

/// A date value as the stamps it holds. They are all `2026-11-01T09:30:00Z`,
/// so their order is the one of their texts.
enum Days {
    From(String),
    Before(String),
    /// Days, both included.
    Between(Option<String>, Option<String>),
}

impl Days {
    fn of(when: &When, now: &str) -> Days {
        match when {
            When::Within(ago) => Days::From(back(now, *ago)),
            When::Before(ago) => Days::Before(back(now, *ago)),
            When::Days(from, to) => {
                Days::Between(from.map(|d| d.to_string()), to.map(|d| d.to_string()))
            }
        }
    }

    fn holds(&self, stamp: &str) -> bool {
        match self {
            Days::From(start) => stamp >= start.as_str(),
            Days::Before(end) => stamp < end.as_str(),
            Days::Between(from, to) => {
                let day = stamp.get(..10).unwrap_or(stamp);
                from.as_deref().is_none_or(|from| day >= from)
                    && to.as_deref().is_none_or(|to| day <= to)
            }
        }
    }
}

/// `now` less `ago`; further back than there are years is the empty text,
/// before any stamp.
fn back(now: &str, ago: Ago) -> String {
    NaiveDateTime::parse_from_str(now, TS_FORMAT)
        .ok()
        .and_then(|now| now.checked_sub_signed(TimeDelta::seconds(ago.seconds())))
        .map(|at| at.format(TS_FORMAT).to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_ends_in_a_cycle_and_on_a_chain_of_any_length() {
        let edge = |a: usize, b: usize| (a.to_string(), b.to_string());
        let ring = Edges::of((0..4).map(|at| edge(at, (at + 1) % 4)));
        assert_eq!(ring.to.reached(&["1".into()]).len(), 4);
        assert_eq!(ring.from.reached(&["1".into()]).len(), 4);
        assert_eq!(
            ring.to.next(&["1".to_string()]),
            HashSet::from(["2".into()])
        );
        assert!(ring.to.reached(&["9".into()]).is_empty());
        let chain = Edges::of((0..50_000).map(|at| edge(at, at + 1)));
        assert_eq!(chain.to.reached(&["0".into()]).len(), 50_000);
    }

    #[test]
    fn a_time_holds_to_its_edges() {
        let now = "2026-11-15T12:00:00Z";
        let holds = |when: &str, stamp: &str| {
            let query = parse(&format!("created:{when}")).unwrap();
            let What::When(_, whens) = &query.terms[0].value.what else {
                panic!("{when}")
            };
            Days::of(&whens[0], now).holds(stamp)
        };
        for (when, held, not) in [
            ("7d", "2026-11-08T12:00:00Z", "2026-11-08T11:59:59Z"),
            ("2h", "2026-11-15T10:00:00Z", "2026-11-15T09:59:59Z"),
            ("1w", "2026-11-08T12:00:00Z", "2026-11-08T11:59:59Z"),
            (">7d", "2026-11-08T11:59:59Z", "2026-11-08T12:00:00Z"),
            ("2026-11-01", "2026-11-01T00:00:00Z", "2026-10-31T23:59:59Z"),
            ("2026-11-01", "2026-11-01T23:59:59Z", "2026-11-02T00:00:00Z"),
            (
                "2026-11-01..2026-11-03",
                "2026-11-03T23:59:59Z",
                "2026-11-04T00:00:00Z",
            ),
            (
                "2026-11-01..2026-11-03",
                "2026-11-01T00:00:00Z",
                "2026-10-31T23:59:59Z",
            ),
            (
                "2026-11-01..",
                "2030-01-01T00:00:00Z",
                "2026-10-31T23:59:59Z",
            ),
            (
                "..2026-11-01",
                "2026-11-01T23:59:59Z",
                "2026-11-02T00:00:00Z",
            ),
        ] {
            assert!(holds(when, held), "{when} {held}");
            assert!(!holds(when, not), "{when} {not}");
        }
        // A stamp of a later second than now is in the last days, not before.
        assert!(holds("7d", "2026-11-15T12:00:01Z"));
        // Further back than there are years.
        assert!(holds("999999w", "0001-01-01T00:00:00Z"));
        assert!(!holds(">999999w", "0001-01-01T00:00:00Z"));
    }
}
