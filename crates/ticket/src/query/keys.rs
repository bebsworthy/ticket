//! The keys of the query language (TCK-yj16, SPEC §6 "Query"): the one list
//! behind the parser, the help text and the errors. The web UI's table is
//! pinned to it (`spa/src/lib/queryKeys.json`, the test below). A key is a
//! frozen contract: add, never rename.

/// What a term asks, by its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Status,
    Theme,
    Release,
    Assignee,
    Is,
    Has,
    When(Moment),
    Link(Link),
}

/// The stamp a date key looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    Created,
    Modified,
    Closed,
    Moved,
}

/// How a ticket stands to the one a link key names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Link {
    Under,
    ChildOf,
    Blocks,
    BlockedBy,
    Related,
    Id,
}

/// One row of the table: what the key keeps, and the values it takes.
pub struct KeyRow {
    pub name: &'static str,
    pub key: Key,
    pub keeps: &'static str,
    pub values: &'static str,
}

const fn row(name: &'static str, key: Key, keeps: &'static str, values: &'static str) -> KeyRow {
    KeyRow {
        name,
        key,
        keeps,
        values,
    }
}

/// The values of the keys that take a time.
pub const TIME: &str = "7d = in the last 7 days (also h, w); >7d = longer ago; 2026-11-01 = that \
                        day (UTC); 2026-11-01..2026-11-15 = those days, either end open";

pub const KEYS: [KeyRow; 16] = [
    row(
        "status",
        Key::Status,
        "in that status",
        "idea, backlog, todo, doing, done, canceled; open, closed",
    ),
    row("theme", Key::Theme, "with that theme", "a theme; none"),
    row(
        "release",
        Key::Release,
        "for that release",
        "a number; none",
    ),
    row(
        "assignee",
        Key::Assignee,
        "held by that name",
        "a name; none",
    ),
    row(
        "is",
        Key::Is,
        "in that state now",
        "ready, blocked, open, closed, assigned",
    ),
    row(
        "has",
        Key::Has,
        "that have it",
        "spec, report, questions (open), comments (open), assets, children, parent, \
         blockers (open)",
    ),
    row(
        "created",
        Key::When(Moment::Created),
        "created then",
        "a time",
    ),
    row(
        "modified",
        Key::When(Moment::Modified),
        "last changed then",
        "a time",
    ),
    row("closed", Key::When(Moment::Closed), "closed then", "a time"),
    row(
        "moved",
        Key::When(Moment::Moved),
        "whose status last changed then",
        "a time",
    ),
    row(
        "under",
        Key::Link(Link::Under),
        "below the ticket, at any depth",
        "an ID",
    ),
    row(
        "child-of",
        Key::Link(Link::ChildOf),
        "directly below the ticket",
        "an ID",
    ),
    row(
        "blocks",
        Key::Link(Link::Blocks),
        "that block the ticket, directly or through others",
        "an ID",
    ),
    row(
        "blocked-by",
        Key::Link(Link::BlockedBy),
        "that wait for the ticket, directly or through others",
        "an ID",
    ),
    row(
        "related",
        Key::Link(Link::Related),
        "related to the ticket, directly",
        "an ID",
    ),
    row("id", Key::Link(Link::Id), "the ticket itself", "an ID"),
];

impl Key {
    /// In any case.
    pub fn parse(name: &str) -> Option<&'static KeyRow> {
        KEYS.iter().find(|row| row.name.eq_ignore_ascii_case(name))
    }

    pub fn name(self) -> &'static str {
        KEYS.iter()
            .find(|row| row.key == self)
            .map_or("", |row| row.name)
    }
}

/// `is:`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Is {
    Ready,
    Blocked,
    Open,
    Closed,
    Assigned,
}

impl Is {
    pub const ALL: [Is; 5] = [Is::Ready, Is::Blocked, Is::Open, Is::Closed, Is::Assigned];

    pub fn as_str(self) -> &'static str {
        match self {
            Is::Ready => "ready",
            Is::Blocked => "blocked",
            Is::Open => "open",
            Is::Closed => "closed",
            Is::Assigned => "assigned",
        }
    }
}

/// `has:`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Has {
    Spec,
    Report,
    Questions,
    Comments,
    Assets,
    Children,
    Parent,
    Blockers,
}

impl Has {
    pub const ALL: [Has; 8] = [
        Has::Spec,
        Has::Report,
        Has::Questions,
        Has::Comments,
        Has::Assets,
        Has::Children,
        Has::Parent,
        Has::Blockers,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Has::Spec => "spec",
            Has::Report => "report",
            Has::Questions => "questions",
            Has::Comments => "comments",
            Has::Assets => "assets",
            Has::Children => "children",
            Has::Parent => "parent",
            Has::Blockers => "blockers",
        }
    }
}

/// The table as the end of `ticket query --help`.
pub fn help() -> String {
    let mut out = String::from("Keys, the tickets each keeps, and its values:");
    for row in &KEYS {
        let name = format!("{}:", row.name);
        out.push_str(&format!("\n  {name:<12}{} ({})", row.keeps, row.values));
    }
    out.push_str(&format!("\n\nA time: {TIME}"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_web_table_is_this_one() {
        let web: serde_json::Value =
            serde_json::from_str(include_str!("../../../../spa/src/lib/queryKeys.json")).unwrap();
        let keys: Vec<serde_json::Value> = KEYS
            .iter()
            .map(|row| {
                serde_json::json!({ "name": row.name, "keeps": row.keeps, "values": row.values })
            })
            .collect();
        assert_eq!(web, serde_json::json!({ "keys": keys, "time": TIME }));
    }

    #[test]
    fn the_table_names_every_value() {
        let values = |key: Key| {
            let row = KEYS.iter().find(|row| row.key == key).unwrap();
            assert_eq!(
                (Key::parse(row.name).unwrap().key, key.name()),
                (key, row.name)
            );
            row.values
        };
        for is in Is::ALL {
            assert!(values(Key::Is).contains(is.as_str()));
        }
        for has in Has::ALL {
            assert!(values(Key::Has).contains(has.as_str()));
        }
        for status in crate::model::TicketStatus::ALL {
            assert!(values(Key::Status).contains(status.as_str()));
        }
    }
}
