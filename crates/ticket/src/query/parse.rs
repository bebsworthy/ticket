//! The query language (TCK-yj16, SPEC §6 "Query"): a text to its terms, each
//! value typed and with the place it stands at. No store and no clock.
//!
//! ```text
//! query = term*            every term must hold
//! term  = ["-"] ( word | "quoted words" | key:value[,value…] )
//! ```
//!
//! One pass, left to right: nothing nests, so nothing recurses.

use std::fmt;
use std::ops::Range;

use chrono::NaiveDate;

use super::keys::{Has, Is, Key, Link, Moment, KEYS};
use super::QueryError;
use crate::model::TicketStatus;
use crate::search::SEARCH_TERM_CAP;

/// The longest query, in bytes.
pub const MAX_BYTES: usize = 1024;

/// What an optional field has no value is written as.
const NONE: &str = "none";

/// A value and where it stands. Two are equal when their values are.
#[derive(Debug, Clone)]
pub struct At<T> {
    pub value: T,
    pub span: Range<usize>,
}

impl<T: PartialEq> PartialEq for At<T> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    pub terms: Vec<At<Term>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Term {
    pub negated: bool,
    pub what: What,
}

/// What a term keeps. Every list has a value, and one of them must hold.
#[derive(Debug, Clone, PartialEq)]
pub enum What {
    /// Words to find.
    Text(String),
    Status(Vec<StatusIs>),
    /// `None` is `none`.
    Theme(Vec<At<Option<String>>>),
    Release(Vec<Option<i64>>),
    Assignee(Vec<Option<String>>),
    Is(Vec<Is>),
    Has(Vec<Has>),
    When(Moment, Vec<When>),
    /// The ids as written.
    Link(Link, Vec<At<String>>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusIs {
    Open,
    Closed,
    Exactly(TicketStatus),
}

impl StatusIs {
    fn as_str(self) -> &'static str {
        match self {
            StatusIs::Open => "open",
            StatusIs::Closed => "closed",
            StatusIs::Exactly(status) => status.as_str(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// `7d`
    Within(Ago),
    /// `>7d`
    Before(Ago),
    /// From the start of one day to the end of another (UTC); never both open.
    Days(Option<NaiveDate>, Option<NaiveDate>),
}

/// A length of time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ago {
    count: u32,
    unit: char,
}

impl Ago {
    pub fn seconds(self) -> i64 {
        let unit = match self.unit {
            'h' => 3_600,
            'd' => 86_400,
            _ => 7 * 86_400,
        };
        i64::from(self.count) * unit
    }

    fn parse(text: &str) -> Option<Ago> {
        let unit = text.chars().last()?.to_ascii_lowercase();
        let digits = text.strip_suffix(|last: char| last.is_ascii_alphabetic())?;
        // Six digits are a thousand years of hours; more would overflow.
        let number = (1..=6).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
        (matches!(unit, 'h' | 'd' | 'w') && number)
            .then(|| digits.parse().ok())
            .flatten()
            .map(|count| Ago { count, unit })
    }
}

/// A value as written.
struct Raw {
    text: String,
    quoted: bool,
    span: Range<usize>,
}

impl Raw {
    /// `none`; quoted, it is a value like any other.
    fn or_none(self) -> At<Option<String>> {
        let none = !self.quoted && self.text.eq_ignore_ascii_case(NONE);
        At {
            value: (!none).then_some(self.text),
            span: self.span,
        }
    }
}

pub fn parse(text: &str) -> Result<Query, QueryError> {
    if text.len() > MAX_BYTES {
        let mut at = MAX_BYTES;
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        return Err(QueryError::new(
            at,
            format!(
                "the query has {} bytes, and may have {MAX_BYTES}",
                text.len()
            ),
        ));
    }
    if let Some((at, _)) = text
        .char_indices()
        .find(|(_, ch)| ch.is_control() && !ch.is_whitespace())
    {
        return Err(QueryError::new(at, "a query has no control characters"));
    }
    let mut parser = Parser { text, at: 0 };
    let mut terms = Vec::new();
    let mut words = 0;
    while parser.skip_space() {
        let start = parser.at;
        let term = parser.term()?;
        if matches!(term.what, What::Text(_)) {
            words += 1;
            if words > SEARCH_TERM_CAP {
                return Err(QueryError::new(
                    start,
                    format!("a query has at most {SEARCH_TERM_CAP} words to find"),
                ));
            }
        }
        terms.push(At {
            value: term,
            span: start..parser.at,
        });
    }
    Ok(Query { terms })
}

struct Parser<'a> {
    text: &'a str,
    /// Always on a character boundary.
    at: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn eat(&mut self, wanted: char) -> bool {
        let found = self.peek() == Some(wanted);
        if found {
            self.at += wanted.len_utf8();
        }
        found
    }

    /// Is there more than space left?
    fn skip_space(&mut self) -> bool {
        self.at = self.text.len() - self.rest().trim_start().len();
        self.at < self.text.len()
    }

    /// Up to a character of `stop`, or white space.
    fn until(&mut self, stop: &[char]) -> &'a str {
        let rest = self.rest();
        let len = rest
            .find(|ch: char| ch.is_whitespace() || stop.contains(&ch))
            .unwrap_or(rest.len());
        self.at += len;
        &rest[..len]
    }

    fn term(&mut self) -> Result<Term, QueryError> {
        let negated = self.eat('-');
        let start = self.at;
        if self.peek().is_none_or(char::is_whitespace) {
            return Err(QueryError::new(start, "a term must follow the -"));
        }
        if self.peek() == Some('"') {
            let text = self.quoted()?;
            self.end_of_quoted(&[])?;
            return Ok(Term {
                negated,
                what: words(text, start)?,
            });
        }
        let name = self.until(&[':']);
        if !self.eat(':') {
            return Ok(Term {
                negated,
                what: words(name.to_string(), start)?,
            });
        }
        let Some(row) = Key::parse(name) else {
            return Err(QueryError::new(
                start,
                format!("{name:?} is not a key (in quotes, it is text)"),
            )
            .expecting(KEYS.iter().map(|row| format!("{}:", row.name))));
        };
        let mut values = Vec::new();
        loop {
            values.push(self.value(row.key)?);
            if !self.eat(',') {
                break;
            }
        }
        Ok(Term {
            negated,
            what: typed(row.key, values)?,
        })
    }

    fn value(&mut self, key: Key) -> Result<Raw, QueryError> {
        let start = self.at;
        let quoted = self.peek() == Some('"');
        let text = if quoted {
            let text = self.quoted()?;
            self.end_of_quoted(&[','])?;
            text
        } else {
            self.until(&[',']).to_string()
        };
        if text.trim().is_empty() {
            return Err(
                QueryError::new(start, format!("{}: needs a value", key.name()))
                    .expecting(expected(key)),
            );
        }
        Ok(Raw {
            text,
            quoted,
            span: start..self.at,
        })
    }

    /// The text of the quotes that open here.
    fn quoted(&mut self) -> Result<String, QueryError> {
        let start = self.at;
        self.eat('"');
        let mut text = String::new();
        while let Some(ch) = self.peek() {
            self.at += ch.len_utf8();
            match (ch, self.peek()) {
                ('"', _) => return Ok(text),
                ('\\', Some(next @ ('"' | '\\'))) => {
                    self.at += next.len_utf8();
                    text.push(next);
                }
                _ => text.push(ch),
            }
        }
        Err(QueryError::new(start, "the quotes do not close"))
    }

    fn end_of_quoted(&self, also: &[char]) -> Result<(), QueryError> {
        match self.peek() {
            Some(ch) if !ch.is_whitespace() && !also.contains(&ch) => Err(QueryError::new(
                self.at,
                "a space must follow the closing quotes",
            )),
            _ => Ok(()),
        }
    }
}

fn words(text: String, start: usize) -> Result<What, QueryError> {
    if text.chars().any(char::is_alphanumeric) {
        Ok(What::Text(text))
    } else {
        Err(QueryError::new(
            start,
            format!("{text:?} has no letter or digit to find"),
        ))
    }
}

/// The values a key takes, for an error.
fn expected(key: Key) -> Vec<String> {
    let words: Vec<&str> = match key {
        Key::Status => TicketStatus::ALL
            .into_iter()
            .map(TicketStatus::as_str)
            .chain(["open", "closed"])
            .collect(),
        Key::Theme => vec!["a theme", NONE],
        Key::Release => vec!["a number", NONE],
        Key::Assignee => vec!["a name", NONE],
        Key::Is => Is::ALL.map(Is::as_str).to_vec(),
        Key::Has => Has::ALL.map(Has::as_str).to_vec(),
        Key::When(_) => vec![
            "7d",
            ">7d",
            "2026-11-01",
            "2026-11-01..2026-11-15",
            "2026-11-01..",
            "..2026-11-15",
        ],
        Key::Link(_) => vec!["a ticket ID"],
    };
    words.into_iter().map(str::to_string).collect()
}

fn typed(key: Key, values: Vec<Raw>) -> Result<What, QueryError> {
    Ok(match key {
        Key::Status => What::Status(each(key, values, "a status", |word| {
            TicketStatus::ALL
                .into_iter()
                .map(StatusIs::Exactly)
                .chain([StatusIs::Open, StatusIs::Closed])
                .find(|status| status.as_str().eq_ignore_ascii_case(word))
        })?),
        Key::Is => What::Is(each(key, values, "a value of is:", |word| {
            Is::ALL
                .into_iter()
                .find(|is| is.as_str().eq_ignore_ascii_case(word))
        })?),
        Key::Has => What::Has(each(key, values, "a value of has:", |word| {
            Has::ALL
                .into_iter()
                .find(|has| has.as_str().eq_ignore_ascii_case(word))
        })?),
        Key::When(moment) => What::When(moment, each(key, values, "a time", when)?),
        Key::Release => What::Release(each(key, values, "a release", release)?),
        Key::Theme => What::Theme(values.into_iter().map(Raw::or_none).collect()),
        Key::Assignee => {
            What::Assignee(values.into_iter().map(|raw| raw.or_none().value).collect())
        }
        Key::Link(link) => What::Link(
            link,
            values
                .into_iter()
                .map(|raw| At {
                    value: raw.text,
                    span: raw.span,
                })
                .collect(),
        ),
    })
}

fn each<T>(
    key: Key,
    values: Vec<Raw>,
    noun: &str,
    read: impl Fn(&str) -> Option<T>,
) -> Result<Vec<T>, QueryError> {
    values
        .into_iter()
        .map(|raw| {
            read(&raw.text).ok_or_else(|| {
                QueryError::new(raw.span.start, format!("{:?} is not {noun}", raw.text))
                    .expecting(expected(key))
            })
        })
        .collect()
}

fn release(word: &str) -> Option<Option<i64>> {
    if word.eq_ignore_ascii_case(NONE) {
        return Some(None);
    }
    let digits = word.bytes().all(|b| b.is_ascii_digit());
    let number = digits.then(|| word.parse::<u32>().ok()).flatten()?;
    Some(Some(i64::from(number)))
}

fn when(word: &str) -> Option<When> {
    if let Some(ago) = word.strip_prefix('>') {
        return Ago::parse(ago).map(When::Before);
    }
    if let Some(ago) = Ago::parse(word) {
        return Some(When::Within(ago));
    }
    let Some((from, to)) = word.split_once("..") else {
        let day = day(word)?;
        return Some(When::Days(Some(day), Some(day)));
    };
    let end = |text: &str| match text {
        "" => Some(None),
        text => day(text).map(Some),
    };
    match (end(from)?, end(to)?) {
        (None, None) => None,
        (Some(from), Some(to)) if to < from => None,
        (from, to) => Some(When::Days(from, to)),
    }
}

fn day(text: &str) -> Option<NaiveDate> {
    let shaped = text.len() == 10
        && text.bytes().enumerate().all(|(at, b)| {
            if at == 4 || at == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        });
    shaped
        .then(|| NaiveDate::parse_from_str(text, "%Y-%m-%d").ok())
        .flatten()
}

// --- writing it back --------------------------------------------------------

impl fmt::Display for Query {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, term) in self.terms.iter().enumerate() {
            if at > 0 {
                f.write_str(" ")?;
            }
            write!(f, "{}", term.value)?;
        }
        Ok(())
    }
}

impl fmt::Display for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.negated {
            f.write_str("-")?;
        }
        let quote_none = |value: &Option<String>| match value {
            None => NONE.to_string(),
            Some(text) if text.eq_ignore_ascii_case(NONE) => quote(text),
            Some(text) => bare_or_quoted(text),
        };
        let (key, values): (Key, Vec<String>) = match &self.what {
            What::Text(text) => {
                return f.write_str(&if text.contains(':') || text.starts_with('-') {
                    quote(text)
                } else {
                    bare_or_quoted(text)
                });
            }
            What::Status(values) => (
                Key::Status,
                values.iter().map(|v| v.as_str().to_string()).collect(),
            ),
            What::Theme(values) => (
                Key::Theme,
                values.iter().map(|v| quote_none(&v.value)).collect(),
            ),
            What::Release(values) => (
                Key::Release,
                values
                    .iter()
                    .map(|v| v.map_or_else(|| NONE.to_string(), |n| n.to_string()))
                    .collect(),
            ),
            What::Assignee(values) => (Key::Assignee, values.iter().map(quote_none).collect()),
            What::Is(values) => (
                Key::Is,
                values.iter().map(|v| v.as_str().to_string()).collect(),
            ),
            What::Has(values) => (
                Key::Has,
                values.iter().map(|v| v.as_str().to_string()).collect(),
            ),
            What::When(moment, values) => (
                Key::When(*moment),
                values.iter().map(When::to_string).collect(),
            ),
            What::Link(link, values) => (
                Key::Link(*link),
                values.iter().map(|v| bare_or_quoted(&v.value)).collect(),
            ),
        };
        write!(f, "{}:{}", key.name(), values.join(","))
    }
}

impl fmt::Display for When {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            When::Within(Ago { count, unit }) => write!(f, "{count}{unit}"),
            When::Before(Ago { count, unit }) => write!(f, ">{count}{unit}"),
            When::Days(Some(from), Some(to)) if from == to => write!(f, "{from}"),
            When::Days(from, to) => {
                let end = |day: &Option<NaiveDate>| day.map(|d| d.to_string()).unwrap_or_default();
                write!(f, "{}..{}", end(from), end(to))
            }
        }
    }
}

fn bare_or_quoted(text: &str) -> String {
    let quoted = text.starts_with('"') || text.contains(|ch: char| ch.is_whitespace() || ch == ',');
    if quoted {
        quote(text)
    } else {
        text.to_string()
    }
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}
