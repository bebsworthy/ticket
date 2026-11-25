//! The query language (TCK-yj16, SPEC §6 "Query"): `key:value` terms that
//! keep tickets, some by following links. `ticket query`, the API's `/query`
//! and the web UI's find field are this.
//!
//! [`keys`] is the one list of keys, [`parse`] the language, [`eval`] what a
//! term keeps, [`tree`] the matches by parent. The SQL is in
//! `store/query.rs`; a query is answered from one snapshot.

pub mod eval;
pub mod keys;
pub mod parse;
pub mod tree;

use std::collections::HashMap;
use std::io::Read;

use serde_json::{json, Value};

use crate::cli::CliContext;
use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};
use crate::project::resolution::{resolve, ResolvedProject};
use crate::render;
use crate::store::{ListedTicket, TicketFilter, TicketOrder};
use crate::task::list_row_json;

use eval::{evaluate, Found};

/// What is wrong with a query, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryError {
    /// In bytes from the start, on a character boundary.
    pub position: usize,
    pub reason: String,
    /// What could stand there.
    pub expected: Vec<String>,
}

impl QueryError {
    pub fn new(position: usize, reason: impl Into<String>) -> QueryError {
        QueryError {
            position,
            reason: reason.into(),
            expected: Vec::new(),
        }
    }

    pub fn expecting(mut self, expected: impl IntoIterator<Item = String>) -> QueryError {
        self.expected = expected.into_iter().collect();
        self
    }

    /// Why, without the place.
    fn line(&self) -> String {
        if self.expected.is_empty() {
            self.reason.clone()
        } else {
            format!("{} — one of: {}", self.reason, self.expected.join(", "))
        }
    }

    /// With the place, and a caret under it in `query`.
    pub fn in_query(self, query: &str) -> TicketError {
        let line = self.line();
        let mut message = format!("position {}: {line}", self.position);
        // One that is too long is not worth showing.
        if query.len() <= parse::MAX_BYTES {
            let before = query.get(..self.position).unwrap_or(query);
            let indent: usize = before.chars().map(columns).sum();
            message.push_str(&format!(
                "\n  {}\n  {}^",
                one_line(query),
                " ".repeat(indent)
            ));
        }
        TicketError::new(ErrorKind::Invalid, message).with_details(json!({
            "position": self.position,
            "expected": self.expected,
            "reason": line,
        }))
    }
}

/// `text` on one line of a terminal.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

/// The columns `ch` takes in a terminal, as far as a caret needs it: none for
/// what joins the character before it, two for the wide scripts and emoji.
fn columns(ch: char) -> usize {
    match u32::from(ch) {
        0x0300..=0x036F | 0x200B..=0x200F | 0x20D0..=0x20FF | 0xFE00..=0xFE0F => 0,
        0x1100..=0x115F
        | 0x2E80..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1F64F
        | 0x1F680..=0x1F6FF
        | 0x1F900..=0x1FAFF
        | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}

/// `ticket query …` (env wrapper); `-` is stdin.
pub fn cmd_query(
    query: &str,
    tree: bool,
    limit: Option<usize>,
    ctx: &CliContext,
) -> Result<Output, TicketError> {
    let mut piped = String::new();
    let query = if query == "-" {
        std::io::stdin().read_to_string(&mut piped).map_err(|err| {
            TicketError::new(
                ErrorKind::Io,
                format!("cannot read the query from stdin: {err}"),
            )
        })?;
        piped.trim_end()
    } else {
        query
    };
    query_with(&resolve(ctx)?, query, tree, limit)
}

/// The tickets of `query` in board order, or by parent (`tree`): at most
/// `limit` of them (default 50, 0 = all).
pub fn query_with(
    resolved: &ResolvedProject,
    query: &str,
    tree: bool,
    limit: Option<usize>,
) -> Result<Output, TicketError> {
    let limit = match limit.unwrap_or(render::LIST_DEFAULT_LIMIT) {
        0 => usize::MAX,
        limit => limit,
    };
    let store = &resolved.store;
    store.reading(|| {
        let found = evaluate(resolved, query)?;
        let total = found.ids.len();
        let lines = if tree {
            let parents = store.parents_by_child()?;
            tree::nest(&found.ids, &found.under, &parents, limit)
        } else {
            let first = found.ids.iter().take(limit);
            first.map(|id| tree::Line::flat(id)).collect()
        };
        let mut rows: HashMap<String, ListedTicket> = store
            .list_tickets_with_counts(&TicketFilter {
                ids: Some(lines.iter().map(|line| line.id.clone()).collect()),
                order: TicketOrder::Board,
                ..TicketFilter::default()
            })?
            .into_iter()
            .map(|row| (row.ticket.id.clone(), row))
            .collect();
        let (lines, rows): (Vec<tree::Line>, Vec<ListedTicket>) = lines
            .into_iter()
            .filter_map(|line| rows.remove(&line.id).map(|row| (line, row)))
            .unzip();
        let shown = lines.iter().filter(|line| line.matched).count();
        let data = lines.iter().zip(&rows).map(|(line, row)| {
            let mut value = list_row_json(row);
            if let (true, Value::Object(map)) = (tree, &mut value) {
                map.insert("depth".into(), json!(line.depth));
                map.insert("parent".into(), json!(line.parent));
                if !line.matched {
                    map.insert("match".into(), json!(false));
                }
            }
            value
        });
        let mut data = json!({
            "query": query,
            "rows": data.collect::<Vec<_>>(),
            "total": total,
            "shown": shown,
        });
        if let (Some(nothing), Value::Object(map)) = (&found.nothing_left, &mut data) {
            map.insert("nothing_left".into(), nothing.json());
        }
        let markdown = if total == 0 {
            found
                .nothing_left
                .map_or_else(|| "no tickets".to_string(), |nothing| nothing.to_string())
        } else if tree {
            render::query_tree(&lines, &rows, total)
        } else {
            render::query_table(&rows, total)
        };
        Ok(Output::new(markdown, data).with_notes(found.notes))
    })
}

/// The ids of the tickets of `query`, in board order.
pub fn matching(resolved: &ResolvedProject, query: &str) -> Result<Vec<String>, TicketError> {
    let found: Found = resolved.store.reading(|| evaluate(resolved, query))?;
    Ok(found.ids)
}

/// [`matching`] as the API answers it.
pub fn ids_with(resolved: &ResolvedProject, query: &str) -> Result<Output, TicketError> {
    let ids = matching(resolved, query)?;
    Ok(Output::new(
        ids.join("\n"),
        json!({ "query": query, "ids": ids, "total": ids.len() }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caret_stands_under_the_place_in_any_script() {
        let caret = |query: &str, position: usize| {
            let message = QueryError::new(position, "no").in_query(query).message;
            let lines: Vec<String> = message.lines().map(str::to_string).collect();
            assert_eq!(lines.len(), 3, "{message}");
            lines[2].find('^').unwrap() - 2
        };
        assert_eq!(caret("status:x", 7), 7);
        // Two bytes, one column; three bytes, two columns; nothing at all.
        assert_eq!(caret("é status:x", "é status:".len()), 9);
        assert_eq!(caret("中文 status:x", "中文 status:".len()), 12);
        assert_eq!(caret("e\u{301} status:x", "e\u{301} status:".len()), 9);
        // A line break is a column, and the line stays one.
        assert_eq!(caret("a\nstatus:x", 9), 9);
        assert_eq!(caret("\u{1b}[2J", 0), 0);
        // The end, and a place a wrong caller gives.
        assert_eq!(caret("status:", 7), 7);
        assert_eq!(caret("é", 1), 1);
    }
}
