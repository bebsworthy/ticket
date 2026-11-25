//! Parser fuzzing — the STABLE-build harness (TCK-0031; split per parser
//! by TCK-w7ea). Coverage-guided fuzzing lives in `fuzz/` (cargo-fuzz,
//! nightly; built per PR and run weekly by `.github/workflows/fuzz.yml`,
//! locally `just fuzz <target>`). This file complements it under plain
//! `cargo test`: one `#[test]` per parser property, each with its own
//! fixed seed and a DETERMINISTIC PRNG (a failure prints its iteration
//! index and reproduces exactly), so the properties run in parallel.
//! `fuzz_regressions_replay` feeds every committed `fuzz/regressions/`
//! and `fuzz/seeds/` input to its cargo-fuzz target's property.
//!
//! Budget: [`iterations`] per property — `TICKET_FUZZ_ITERS` (test-only
//! env), default 100 000; the costly properties (merge, the event logs) take
//! a quarter. A long soak: `TICKET_FUZZ_ITERS=1000000 cargo test --release
//! --test fuzz_parsers`.
//!
//! Inputs are built three ways: token-soup assembly from a
//! frontmatter-shaped dictionary, structured GENERATION of valid values
//! (rendered tickets, history logs, patches, streams, anchors), and
//! byte-level mutations of both. The properties:
//!
//! - no panic and no hang on any input (inputs are bounded; the parsers
//!   are linear);
//! - every `ticket.md` error is CLASSIFIED ([`classify`]): a serde_yaml
//!   error that names its line and column, the multi-document rejection,
//!   or one enumerated semantic verdict — and its kind is `Invalid` or
//!   `Conflict`, never `Io`/`Storage`;
//! - what a renderer writes, its parser reads back: `ticket.md`
//!   ([`md_projection`]), `history.log`, the two event logs, theme files,
//!   patches and streams round-trip; accepted inputs are fixed points.
//!
//! The private parsers (`questions::parse_batch`, `search::title_query`,
//! `git_state::parse_packed_refs`) carry in-crate `fuzz_props` modules
//! (`cargo test --lib fuzz_props`).

use serde_json::{json, Value};
use ticket::error::{ErrorKind, TicketError};
use ticket::hashes::canonicalize_document;
use ticket::mirror::import::{parse_ticket_md, ParsedTicketMd};
use ticket::mirror::{render_history_log, render_ticket_md, render_ticket_md_with_parent};
use ticket::model::{StatusEntry, Ticket, TicketStatus};
use ticket::store::{BoardPosition, TicketPatch};
use ticket::streams::ParsedStream;

/// Iterations per property: `TICKET_FUZZ_ITERS`, default 100 000.
fn iterations() -> u64 {
    std::env::var("TICKET_FUZZ_ITERS")
        .ok()
        .and_then(|raw| raw.trim().parse().ok())
        .unwrap_or(100_000)
}

/// Deterministic xorshift64* — one small, seedable generator, no deps.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, bound: usize) -> usize {
        (self.next_u64() % bound as u64) as usize
    }
    fn chance(&mut self, one_in: usize) -> bool {
        self.below(one_in) == 0
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
    fn byte(&mut self) -> u8 {
        (self.next_u64() >> 32) as u8
    }
}

/// The frontmatter-shaped dictionary (spec: "arbitrary bytes with a
/// frontmatter-shaped dictionary").
const TOKENS: &[&str] = &[
    "---",
    "---\n",
    "\n---\n",
    "id: TCK-0001",
    "title:",
    "title: Fix: bug",
    "title: 'quoted'",
    "title: 123",
    "title: true",
    "title: null",
    "title: ~",
    "title: 07:30",
    "title: 1_000",
    "title: [bracket]",
    "title: {map}",
    "title: a: b",
    "status: todo",
    "status: done",
    "status: bogus",
    "status:",
    "theme: core",
    "theme:",
    "release: 2",
    "release: -1",
    "release: 1.5",
    "release: '2'",
    "created: 2026-08-24T10:00:00Z",
    // Legacy keys (TCK-0129 retired them from the render; the parser
    // still accepts them) — the seed render no longer carries them.
    "modified: 2026-08-24",
    "history: [todo@2026-08-24T10:00:00Z]",
    "history: [bogus@x]",
    "closed:",
    "closed: ~",
    "revision: deadbeefdeadbeef",
    "blocks: [TCK-0002, TCK-0003]",
    "blocks: []",
    "related:",
    "parent: TCK-0002",
    "rank: 131072",
    "rank: 0",
    "rank: 1000000000000",
    "assignee: ada",
    "assignee: ' x'",
    "assignee: \"\\u0001\"",
    "deleted:",
    "deleted: 2026-08-24T10:00:00Z",
    "unknown_key: value",
    // TCK-0129: the blank group separator.
    "",
    "# Description",
    "\n# Description\n",
    "body text\n",
    "<<<<<<< ours\nrank: 5\n=======\nrank: 7\n>>>>>>> theirs\n",
    "\ta tab\t",
    "  spaces  ",
    "\u{00e9}caf\u{00e9}",
    "\u{4e2d}\u{6587}",
    "\u{1f600} emoji",
    "\u{0}",
    "\u{7f}",
    "\u{feff}BOM",
    "\r\n",
    "\r",
    "\"",
    "'",
    "\\",
    "|",
    "*item*",
    "- dash",
    "> quote",
    "%yaml",
    "&anchor",
    "*alias",
    "!!str x",
    "? key",
    ": value",
    "- \u{85}",
    "\u{2028}",
    "\u{85}",
    "\u{a0}",
];

/// Assemble a token-soup input (`n` dictionary tokens, newline-glued).
fn soup(rng: &mut Rng, n: usize) -> Vec<u8> {
    let mut out = String::new();
    for _ in 0..n {
        out.push_str(rng.pick(TOKENS));
        out.push('\n');
    }
    out.into_bytes()
}

/// Structured mutation: replace/delete/insert random slices.
fn mutate(rng: &mut Rng, bytes: &mut Vec<u8>) {
    mutate_with(rng, bytes, TOKENS);
}

/// [`mutate`] over another dictionary.
fn mutate_with(rng: &mut Rng, bytes: &mut Vec<u8>, tokens: &[&str]) {
    for _ in 0..=rng.below(4) {
        if bytes.is_empty() {
            bytes.push(rng.byte());
            continue;
        }
        let start = rng.below(bytes.len());
        let len = rng.below((bytes.len() - start).min(24) + 1);
        match rng.below(3) {
            0 => {
                let choice = rng.pick(tokens).as_bytes().to_vec();
                bytes.splice(start..start + len, choice);
            }
            1 => {
                bytes.drain(start..start + len);
            }
            _ => {
                bytes.insert(start, rng.byte());
            }
        }
    }
}

/// [`mutate_with`] on text, lossily back to a `String` (the str parsers'
/// input type).
fn mutate_text(rng: &mut Rng, text: &str, tokens: &[&str]) -> String {
    let mut bytes = text.as_bytes().to_vec();
    mutate_with(rng, &mut bytes, tokens);
    String::from_utf8_lossy(&bytes).into_owned()
}

// --- generators ------------------------------------------------------------------

/// A canonical timestamp, monotonic in `secs` (28-day months keep the
/// arithmetic trivial; every value is a real calendar date).
fn ts(secs: u64) -> String {
    let day = secs / 86_400;
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        2020 + day / (28 * 12),
        day / 28 % 12 + 1,
        day % 28 + 1,
        secs / 3600 % 24,
        secs / 60 % 60,
        secs % 60
    )
}

fn gen_ts(rng: &mut Rng) -> String {
    ts(rng.next_u64() % (86_400 * 28 * 12 * 8))
}

/// A ticket id of either shape, canonical case.
fn gen_id(rng: &mut Rng) -> String {
    const CROCKFORD: &[u8] = b"0123456789abcdefghjkmnpqrstvwxyz";
    let prefix = rng.pick(&["TCK", "KITE", "AB-CD", "A1"]);
    if rng.chance(4) {
        return format!("{prefix}-{:04}", rng.below(20_000));
    }
    let mut suffix: String = (0..4 + rng.below(3))
        .map(|_| char::from(CROCKFORD[rng.below(CROCKFORD.len())]))
        .collect();
    if !suffix.bytes().any(|b| b.is_ascii_lowercase()) {
        suffix.push('k');
    }
    format!("{prefix}-{suffix}")
}

/// Title/actor vocabulary: the dictionary's store-valid tokens (single
/// line, no control character) plus unicode edges.
fn text_tokens() -> Vec<&'static str> {
    TOKENS
        .iter()
        .copied()
        .chain([
            "Fix the bug",
            "a: b",
            "#hash",
            "@at",
            "100%",
            "x@y%z",
            "\u{2029}",
            "\u{200b}",
            "\u{fffd}",
            "\u{10ffff}",
            "'",
            "''",
            " ",
        ])
        .filter(|token| !token.chars().any(char::is_control))
        .collect()
}

/// 1–3 vocabulary tokens; never blank (a store-valid title).
fn gen_text(rng: &mut Rng, vocab: &[&str]) -> String {
    let mut text = String::new();
    for _ in 0..=rng.below(3) {
        text.push_str(rng.pick(vocab));
        if rng.chance(2) {
            text.push(' ');
        }
    }
    if text.trim().is_empty() {
        text.push('t');
    }
    text
}

/// A store-valid actor/assignee: trimmed, non-blank, no control char,
/// at most `ACTOR_MAX_CHARS`.
fn gen_actor(rng: &mut Rng, vocab: &[&str]) -> String {
    let actor: String = gen_text(rng, vocab)
        .trim()
        .chars()
        .take(ticket::actor::ACTOR_MAX_CHARS)
        .collect();
    let actor = actor.trim().to_string();
    if actor.is_empty() {
        "ada".to_string()
    } else {
        actor
    }
}

/// Description lines: delimiter look-alikes, headings, a rank-only
/// conflict hunk, CR variants.
const DESC_LINES: &[&str] = &[
    "plain text",
    "---",
    "--- ",
    "# Description",
    "## Sub",
    "",
    "  indented",
    "trailing  ",
    "\u{feff}bom",
    "<<<<<<< ours\nrank: 5\n=======\nrank: 7\n>>>>>>> theirs",
    "rank: 5",
    "id: TCK-0001",
    "```yaml",
    "\ttab",
    "\u{2028}",
    "\u{4e2d}\u{6587} \u{1f600}",
    "line\r",
];

/// A canonical description (the store holds `canonicalize_document`
/// bytes) built from CRLF/LF joins and trailing-newline variants.
fn gen_description(rng: &mut Rng) -> String {
    let eol = rng.pick(&["\n", "\r\n"]);
    let mut raw = String::new();
    for index in 0..rng.below(7) {
        if index > 0 {
            raw.push_str(eol);
        }
        raw.push_str(rng.pick(DESC_LINES));
    }
    raw.push_str(rng.pick(&["", "\n", "\n\n", "\r\n"]));
    canonicalize_document(&raw)
}

/// A folded status history (strictly increasing stamps, no consecutive
/// repeat) — the form the database holds.
fn gen_history(rng: &mut Rng, vocab: &[&str]) -> Vec<StatusEntry> {
    let mut secs = rng.next_u64() % 1_000_000;
    let mut out: Vec<StatusEntry> = Vec::new();
    for _ in 0..rng.below(6) {
        let status = loop {
            let status = TicketStatus::ALL[rng.below(6)].as_str();
            if out.last().is_none_or(|last| last.status != status) {
                break status;
            }
        };
        secs += 1 + rng.next_u64() % 100_000;
        let mut entry = StatusEntry::new(status, &ts(secs));
        if rng.chance(2) {
            entry.actor = Some(gen_actor(rng, vocab));
        }
        out.push(entry);
    }
    out
}

/// A generated ticket row and the links its `ticket.md` carries.
struct GenTicket {
    ticket: Ticket,
    blocks: Vec<String>,
    related: Vec<String>,
    parent: Option<String>,
}

fn gen_ticket(rng: &mut Rng, vocab: &[&str]) -> GenTicket {
    let status = TicketStatus::ALL[rng.below(6)];
    let card_rank = match rng.below(4) {
        0 => None,
        1 => Some(rng.pick(&["", "abc", "12", "0000000000000"]).to_string()),
        _ => Some(ticket::store::rank::key(
            1 + (rng.next_u64() % (ticket::store::rank::RANK_LIMIT as u64 - 1)) as i64,
        )),
    };
    let id = gen_id(rng);
    let ids = |rng: &mut Rng| -> Vec<String> { (0..rng.below(4)).map(|_| gen_id(rng)).collect() };
    let ticket = Ticket {
        id,
        was: rng
            .chance(4)
            .then(|| format!("TCK-{:04}", rng.below(10_000))),
        num: 1,
        title: gen_text(rng, vocab),
        status: status.as_str().to_string(),
        theme: rng
            .chance(2)
            .then(|| rng.pick(&["core", "ui", "a-b-1"]).to_string()),
        release: match rng.below(4) {
            0 => None,
            1 => Some(
                rng.pick(&["-1", "0", "9223372036854775807", "-9223372036854775808"])
                    .parse()
                    .expect("release literal"),
            ),
            _ => Some(rng.below(100) as i64),
        },
        card_rank,
        created_at: gen_ts(rng),
        modified_at: gen_ts(rng),
        closed_at: status.is_closed().then(|| gen_ts(rng)),
        status_changed_at: gen_ts(rng),
        status_history: gen_history(rng, vocab),
        desc_hash: "0123456789abcdef".to_string(),
        spec_hash: "fedcba9876543210".to_string(),
        report_hash: ticket::hashes::doc_hash(""),
        revision: "0123456789abcdef".to_string(),
        claimed_at: None,
        lease: None,
        description: gen_description(rng),
        spec: String::new(),
        report: String::new(),
        deleted_at: rng.chance(5).then(|| gen_ts(rng)),
        assignee: rng.chance(2).then(|| gen_actor(rng, vocab)),
    };
    // Stored links are a set, sorted byte-wise (`store/links.rs`; the
    // merge driver re-sorts) — the canonical order a render carries.
    let sorted = |ids: Vec<String>| -> Vec<String> {
        ids.into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    };
    GenTicket {
        ticket,
        blocks: sorted(ids(rng)),
        related: sorted(ids(rng)),
        parent: rng.chance(2).then(|| gen_id(rng)),
    }
}

impl GenTicket {
    fn render(&self) -> String {
        render_ticket_md_with_parent(
            &self.ticket,
            &self.blocks,
            &self.related,
            self.parent.as_deref(),
        )
    }
}

/// A realistic rendered seed (the parser's happy path — mutations of it
/// explore the edges around valid).
fn seed_ticket(index: u64) -> Vec<u8> {
    let ticket = Ticket {
        id: "TCK-0001".to_string(),
        was: None,
        num: 1,
        title: format!("Fuzz seed {index}"),
        status: "doing".to_string(),
        theme: Some("core".to_string()),
        release: Some(2),
        card_rank: None,
        created_at: "2026-08-24T10:00:00Z".to_string(),
        modified_at: "2026-08-24T11:00:00Z".to_string(),
        closed_at: None,
        status_changed_at: "2026-08-24T10:30:00Z".to_string(),
        status_history: Vec::new(),
        desc_hash: "0123456789abcdef".to_string(),
        spec_hash: "fedcba9876543210".to_string(),
        report_hash: ticket::hashes::doc_hash(""),
        revision: "0123456789abcdef".to_string(),
        description: format!("Seed description {index}.\nSecond line.\n"),
        spec: String::new(),
        report: String::new(),
        deleted_at: None,
        assignee: None,
        claimed_at: None,
        lease: None,
    };
    render_ticket_md(&ticket, &["TCK-0002".to_string()], &[]).into_bytes()
}

/// A small valid `discussion.jsonl` (TCK-0131) — the mutation seed.
fn seed_log(index: u64) -> Vec<u8> {
    use ticket::discussion::{Event, Op};
    let at = format!("2026-11-{:02}T10:00:00Z", 1 + index % 28);
    let add = Event::new(
        &at,
        0,
        "q-7k2m9xq",
        None,
        Op::QuestionAdd {
            // TCK-97av: a rich body, so the mutations reach the new keys.
            body: ticket::discussion::QuestionBody {
                text: format!("Which {index}?"),
                context: Some("Why:\n\n- because".into()),
                suggestions: vec![
                    ticket::discussion::OptionBody {
                        text: "a".into(),
                        detail: Some("A *detail*".into()),
                    },
                    ticket::discussion::OptionBody {
                        text: "b \"quoted\"\nline".into(),
                        detail: None,
                    },
                ],
                recommended: Some(1),
                default: Some(2),
                blocking: true,
                multiple: index.is_multiple_of(2),
            },
            was: None,
        },
    );
    let answer = Event::new(
        &at,
        1,
        "q-7k2m9xq",
        None,
        Op::QuestionAnswer { text: "a".into() },
    );
    let resolve = Event::new(
        &at,
        2,
        "q-7k2m9xq",
        None,
        Op::QuestionResolve {
            basis: answer.eid.clone(),
        },
    );
    // TCK-s19b, TCK-5mw7: the v3 lines.
    let note = Event::new(
        &at,
        3,
        &format!("doing@{at}"),
        Some("Boyd".into()),
        Op::StatusNote {
            text: "why \"not\"".into(),
        },
    );
    let on_report = Event::new(
        &at,
        4,
        "c-7k2m9xq",
        None,
        Op::CommentAdd {
            target: "report".into(),
            rev: "0123456789abcdef".into(),
            from: "L1-C1".into(),
            to: "L1-C5".into(),
            src: "Done".into(),
            text: "is it?".into(),
            was: None,
        },
    );
    [add, answer, resolve, note, on_report]
        .iter()
        .map(Event::line)
        .collect::<String>()
        .into_bytes()
}

/// A small valid `assets.jsonl` (TCK-5yyv) — the mutation seed.
fn seed_asset_log(index: u64) -> Vec<u8> {
    use ticket::asset_log::{Event, Op};
    let at = format!("2026-11-{:02}T10:00:00Z", 1 + index % 28);
    let sha = |n: u64| ticket::hashes::file_hash(&n.to_le_bytes());
    let ops = [
        Op::Add {
            file: format!("shot {index}.png"),
            sha256: sha(index),
            size: index as i64,
            caption: Some("A \"quoted\"\ncaption".into()),
        },
        Op::Replace {
            sha256: sha(index + 1),
            size: 12,
            base: sha(index),
        },
        Op::Rename {
            file: "renamed.png".into(),
            from: format!("shot {index}.png"),
        },
        Op::Caption { caption: None },
        Op::Remove,
        Op::Restore {
            sha256: sha(index + 2),
            size: 13,
        },
    ];
    ops.into_iter()
        .enumerate()
        .map(|(n, op)| {
            let by = (n % 2 == 0).then(|| "Boyd".to_string());
            Event::new(&at, n as i64, "a-7k2m9xq", by, op).line()
        })
        .collect::<String>()
        .into_bytes()
}

/// A `ticket.md`-shaped fuzz input: soup, a generated render, or a
/// mutation of one; bounded to 4 KiB.
fn md_input(rng: &mut Rng, index: u64, vocab: &[&str]) -> Vec<u8> {
    let mut bytes = match rng.below(4) {
        0 => {
            let tokens = rng.below(14) + 1;
            soup(rng, tokens)
        }
        1 => seed_ticket(index),
        _ => gen_ticket(rng, vocab).render().into_bytes(),
    };
    if !rng.chance(4) {
        mutate(rng, &mut bytes);
    }
    bytes.truncate(4096); // bounded input: no hang surface
    bytes
}

// --- ticket.md: error classes and the round-trip projection ------------------------

/// The `ticket.md` error classes. Everything else is a harness failure.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Class {
    /// serde_yaml, naming the line and column (or the byte position).
    Yaml,
    /// serde_yaml's multi-document rejection (precise, but location-free).
    YamlMultiDocument,
    /// One of [`KNOWN_SEMANTIC`] (the matched prefix).
    Semantic(&'static str),
    Unclassified,
}

const YAML_PREFIX: &str = "ticket.md frontmatter is not valid YAML: ";

/// Every non-YAML error `parse_ticket_md` can return, as exact message
/// prefixes (`mirror/import.rs` and the validators it calls).
const KNOWN_SEMANTIC: &[&str] = &[
    "ticket.md is not valid UTF-8 (first invalid byte at offset ",
    "ticket.md frontmatter must start with a '---' line (strict scan)",
    "ticket.md frontmatter is unterminated: no closing '---' line before end of file",
    "frontmatter id ",
    "ticket.md frontmatter rank: ",
    // The legacy `history:` block's fold (`model::fold_status_history`).
    "history entry ",
    // `actor::validate("ticket.md frontmatter assignee", …)`.
    "ticket.md frontmatter assignee ",
];

/// Does `text` name a position — ` at line <digits> column <digits>`
/// (parser and deserializer errors), or ` at position <digits>` (the
/// scanner's byte-offset form, e.g. "control characters are not allowed
/// at position 206")?
fn names_position(text: &str) -> bool {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let line_column = text.match_indices(" at line ").any(|(at, needle)| {
        let rest = &text[at + needle.len()..];
        let line = digits(rest);
        line > 0
            && rest[line..]
                .strip_prefix(" column ")
                .is_some_and(|column| digits(column) > 0)
    });
    line_column
        || text
            .match_indices(" at position ")
            .any(|(at, needle)| digits(&text[at + needle.len()..]) > 0)
}

fn classify(err: &TicketError) -> Class {
    if !matches!(err.kind, ErrorKind::Invalid | ErrorKind::Conflict) {
        return Class::Unclassified;
    }
    if let Some(yaml) = err.message.strip_prefix(YAML_PREFIX) {
        return if names_position(yaml) {
            Class::Yaml
        } else if yaml.contains("more than one document") {
            Class::YamlMultiDocument
        } else {
            Class::Unclassified
        };
    }
    KNOWN_SEMANTIC
        .iter()
        .find(|prefix| err.message.starts_with(**prefix))
        .map_or(Class::Unclassified, |prefix| Class::Semantic(prefix))
}

/// The values a `ticket.md` carries, as one comparable shape. Known
/// normalisations (none hide information the file carries):
/// - `created`/`status_changed` are optional on parse (pre-TCK-0108
///   files), always written by the render — compared as `Some`;
/// - `rank` is [`ticket::mirror::rank_value`]: no rank for a malformed
///   key or a closed status (closed columns carry no order);
/// - the history is NOT here — it lives in `history.log` (checked with
///   `fold_status_history` beside this projection).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Projection {
    id: String,
    was: Option<String>,
    title: String,
    status: String,
    theme: Option<String>,
    release: Option<i64>,
    created: Option<String>,
    closed: Option<String>,
    status_changed: Option<String>,
    blocks: Vec<String>,
    related: Vec<String>,
    parent: Option<String>,
    rank: Option<i64>,
    assignee: Option<String>,
    deleted: Option<String>,
    description: String,
}

fn md_projection(
    ticket: &Ticket,
    blocks: &[String],
    related: &[String],
    parent: Option<&str>,
) -> Projection {
    Projection {
        id: ticket.id.clone(),
        was: ticket.was.clone(),
        title: ticket.title.clone(),
        status: ticket.status.clone(),
        theme: ticket.theme.clone(),
        release: ticket.release,
        created: Some(ticket.created_at.clone()),
        closed: ticket.closed_at.clone(),
        status_changed: Some(ticket.status_changed_at.clone()),
        blocks: blocks.to_vec(),
        related: related.to_vec(),
        parent: parent.map(str::to_string),
        rank: ticket::mirror::rank_value(ticket),
        assignee: ticket.assignee.clone(),
        deleted: ticket.deleted_at.clone(),
        description: ticket.description.clone(),
    }
}

fn parsed_projection(parsed: ParsedTicketMd) -> Projection {
    Projection {
        id: parsed.id,
        was: parsed.was,
        title: parsed.title,
        status: parsed.status,
        theme: parsed.theme,
        release: parsed.release,
        created: parsed.created,
        closed: parsed.closed,
        status_changed: parsed.status_changed,
        blocks: parsed.blocks,
        related: parsed.related,
        parent: parsed.parent,
        rank: parsed.rank,
        assignee: parsed.assignee,
        deleted: parsed.deleted,
        description: parsed.description,
    }
}

/// No panic on any bytes; every error classified; the line scans never
/// panic either.
#[test]
fn ticket_md_no_panic_classified_errors() {
    let mut rng = Rng::new(0x0031_2026_0827_dead);
    let vocab = text_tokens();
    for index in 0..iterations() {
        let bytes = md_input(&mut rng, index, &vocab);
        fuzz_target_property("parse_ticket_md", &bytes);
        if let Err(err) = parse_ticket_md(&bytes, "TCK-0001") {
            assert_ne!(
                classify(&err),
                Class::Unclassified,
                "iteration {index}: unclassified error {err:?} on input:\n{}",
                String::from_utf8_lossy(&bytes)
            );
        }
        if let Err(err) = ticket::mirror::import::parse_ticket_md_any(&bytes) {
            assert_ne!(
                classify(&err),
                Class::Unclassified,
                "iteration {index}: {err:?}"
            );
        }
        // TCK-0129: the catch-up line scans never panic on any bytes.
        let _ = ticket::mirror::import::legacy_frontmatter_keys(&bytes);
        let _ = ticket::mirror::import::frontmatter_outdated(&bytes);
    }
}

/// The acceptance check on [`classify`] itself: a message that merely
/// mentions a "line" is not a class.
#[test]
fn classify_rejects_unpositioned_line_mentions() {
    let invalid = |message: &str| TicketError::new(ErrorKind::Invalid, message.to_string());
    for message in [
        "the title line is wrong",
        "ticket.md frontmatter is not valid YAML: bad on line 3",
        "ticket.md frontmatter is not valid YAML: at line column 4",
        "ticket.md frontmatter is not valid YAML: x at line 3 col 4",
        "frontmatter is unterminated somewhere around line 4",
    ] {
        assert_eq!(
            classify(&invalid(message)),
            Class::Unclassified,
            "{message}"
        );
    }
    assert_eq!(
        classify(&invalid(
            "ticket.md frontmatter is not valid YAML: title: invalid type at line 3 column 8"
        )),
        Class::Yaml
    );
    assert_eq!(
        classify(&invalid(
            "ticket.md frontmatter is not valid YAML: control characters are not allowed at \
             position 206"
        )),
        Class::Yaml
    );
    assert_eq!(
        classify(&TicketError::new(
            ErrorKind::Io,
            "ticket.md frontmatter must start with a '---' line (strict scan)"
        )),
        Class::Unclassified,
        "the kind is checked too"
    );
}

/// `parse(render(t)) == t` over generated tickets, field by field
/// ([`md_projection`]), and the history through `history.log`.
#[test]
fn ticket_md_round_trip() {
    let mut rng = Rng::new(0x7ea0_0010_2026_1115);
    let vocab = text_tokens();
    for index in 0..iterations() {
        let generated = gen_ticket(&mut rng, &vocab);
        let ticket = &generated.ticket;
        let rendered = generated.render();
        let parsed = match parse_ticket_md(rendered.as_bytes(), &ticket.id) {
            Ok(parsed) => parsed,
            Err(err) => panic!("iteration {index}: a render must parse: {err:?}\n{rendered}"),
        };
        assert_eq!(
            parsed_projection(parsed),
            md_projection(
                ticket,
                &generated.blocks,
                &generated.related,
                generated.parent.as_deref()
            ),
            "iteration {index}: ticket.md round-trip on:\n{rendered}"
        );
        let log = render_history_log(ticket);
        assert_eq!(
            ticket::model::fold_status_history(&log, &ticket.status).as_ref(),
            Ok(&ticket.status_history),
            "iteration {index}: history.log round-trip on:\n{log}"
        );
    }
}

/// The two asymmetries `ticket_md_round_trip` found (TCK-w7ea), pinned:
/// a YAML 1.1 line break (U+2028/U+2029) in a single-quoted scalar
/// folded away its neighbouring space, and a rank-only conflict hunk
/// QUOTED in the description was "resolved" like a frontmatter one.
#[test]
fn ticket_md_round_trip_regressions() {
    let mut ticket = Ticket {
        id: "TCK-0001".to_string(),
        was: None,
        num: 1,
        title: String::new(),
        status: "todo".to_string(),
        theme: None,
        release: None,
        card_rank: Some(ticket::store::rank::key(131_072)),
        created_at: "2026-08-24T10:00:00Z".to_string(),
        modified_at: "2026-08-24T10:00:00Z".to_string(),
        closed_at: None,
        status_changed_at: "2026-08-24T10:00:00Z".to_string(),
        status_history: Vec::new(),
        desc_hash: String::new(),
        spec_hash: String::new(),
        report_hash: ticket::hashes::doc_hash(""),
        revision: String::new(),
        description: String::new(),
        spec: String::new(),
        report: String::new(),
        deleted_at: None,
        assignee: None,
        claimed_at: None,
        lease: None,
    };
    for (title, assignee, description) in [
        ("? key \u{2028}", None, ""),
        (
            "a \u{2029} b\\ \"q\" 'x'",
            Some("ada \u{2028} lovelace"),
            "",
        ),
        (
            "Quote a rank conflict",
            None,
            "<<<<<<< ours\nrank: 5\n=======\nrank: 7\n>>>>>>> theirs\n",
        ),
    ] {
        ticket.title = title.to_string();
        ticket.assignee = assignee.map(str::to_string);
        ticket.description = description.to_string();
        let rendered = render_ticket_md(&ticket, &[], &[]);
        let parsed = parse_ticket_md(rendered.as_bytes(), &ticket.id).expect("parses");
        assert_eq!(
            parsed_projection(parsed),
            md_projection(&ticket, &[], &[], None),
            "{rendered}"
        );
    }
}

/// The history fold never panics, and what it accepts is a fixed point of
/// its own render.
#[test]
fn history_fold_fixed_point() {
    let mut rng = Rng::new(0x0130_2026_1115_0001);
    let vocab = text_tokens();
    for index in 0..iterations() {
        let mut bytes = if rng.chance(2) {
            md_input(&mut rng, index, &vocab)
        } else {
            let mut ticket = gen_ticket(&mut rng, &vocab).ticket;
            ticket.status_history = gen_history(&mut rng, &vocab);
            render_history_log(&ticket).into_bytes()
        };
        if rng.chance(2) {
            mutate(&mut rng, &mut bytes);
        }
        let text = String::from_utf8_lossy(&bytes);
        if let Ok(folded) = ticket::model::fold_status_history(&text, "todo") {
            let rendered: String = folded.iter().map(|e| format!("{}\n", e.token())).collect();
            assert_eq!(
                ticket::model::fold_status_history(&rendered, "todo").ok(),
                Some(folded),
                "iteration {index}: fold is idempotent on:\n{text}"
            );
        }
    }
}

/// TCK-0131: the discussion log parser and fold never panic; an error
/// names its line (or the file-level rule), and an accepted log
/// re-renders to a fixed point. A quarter budget: the sha256-verified
/// codec is the costly part.
#[test]
fn discussion_log_fixed_point() {
    let mut rng = Rng::new(0x0131_2026_1115_0001);
    let vocab = text_tokens();
    for index in 0..iterations() / 4 {
        let mut log = seed_log(index);
        if rng.chance(2) {
            mutate(&mut rng, &mut log);
        }
        let other = md_input(&mut rng, index, &vocab);
        for input in [&log, &other] {
            match ticket::discussion::parse_log(input) {
                Ok(parsed) => {
                    let _ = ticket::discussion::fold(&parsed.events);
                    let rendered: String = ticket::discussion::sort_dedupe(parsed.events.clone())
                        .iter()
                        .map(ticket::discussion::Event::line)
                        .collect();
                    let again =
                        ticket::discussion::parse_log(rendered.as_bytes()).expect("re-parse");
                    assert_eq!(
                        ticket::discussion::sort_dedupe(again.events),
                        ticket::discussion::sort_dedupe(parsed.events),
                        "iteration {index}: log render is a fixed point"
                    );
                }
                Err(message) => assert!(
                    message.contains("line ")
                        || message.contains("trailing newline")
                        || message.contains("UTF-8"),
                    "iteration {index}: log error without a line: {message}"
                ),
            }
        }
    }
}

/// TCK-5yyv: the asset log's twin of [`discussion_log_fixed_point`]; and
/// whatever it accepts names a file a ticket's `assets/` can hold.
#[test]
fn asset_log_fixed_point() {
    use ticket::asset_log::{fold, is_safe_name, parse_log, Event};
    use ticket::eventlog::sort_dedupe;
    let mut rng = Rng::new(0x5CC5_2026_1123_0001);
    let vocab = text_tokens();
    for index in 0..iterations() / 4 {
        let mut log = seed_asset_log(index);
        if rng.chance(2) {
            mutate(&mut rng, &mut log);
        }
        let other = md_input(&mut rng, index, &vocab);
        for input in [&log, &other] {
            match parse_log(input) {
                Ok(parsed) => {
                    if let Ok(state) = fold(&parsed.events) {
                        for asset in &state.assets {
                            assert!(is_safe_name(&asset.file), "{index}: {}", asset.file);
                            assert!(asset.version >= 1 && asset.size >= 0);
                        }
                    }
                    let events = sort_dedupe(parsed.events);
                    let rendered: String = events.iter().map(Event::line).collect();
                    let again = parse_log(rendered.as_bytes()).expect("re-parse");
                    assert_eq!(
                        sort_dedupe(again.events),
                        events,
                        "iteration {index}: log render is a fixed point"
                    );
                }
                Err(message) => assert!(
                    message.contains("line ")
                        || message.contains("trailing newline")
                        || message.contains("UTF-8"),
                    "iteration {index}: log error without a line: {message}"
                ),
            }
        }
    }
}

/// TCK-0132: the theme-file parser and the purge-log fold never panic; a
/// parsed theme renders to a fixed point (over a mutated real theme file).
#[test]
fn themes_fixed_point() {
    let mut rng = Rng::new(0x0132_2026_1115_0001);
    let vocab = text_tokens();
    for index in 0..iterations() / 4 {
        let theme = ticket::model::Theme {
            slug: "core".to_string(),
            name: format!("Core {index}"),
            description: index
                .is_multiple_of(3)
                .then(|| "a \"quoted\" description".to_string()),
            color: index.is_multiple_of(2).then(|| "#3b82f6".to_string()),
        };
        let mut file = ticket::mirror::themes::render(&theme).into_bytes();
        assert_eq!(
            ticket::mirror::themes::parse(&file, "core").as_ref(),
            Ok(&theme),
            "a rendered theme parses back"
        );
        mutate(&mut rng, &mut file);
        if let Ok(parsed) = ticket::mirror::themes::parse(&file, "core") {
            let again = ticket::mirror::themes::render(&parsed);
            assert_eq!(
                ticket::mirror::themes::parse(again.as_bytes(), "core").ok(),
                Some(parsed),
                "iteration {index}: theme render is a fixed point"
            );
        }
        let other = md_input(&mut rng, index, &vocab);
        let _ = ticket::mirror::themes::parse(&other, "core");
        let _ = ticket::mirror::purged::fold(&String::from_utf8_lossy(&other));
    }
}

/// TCK-0135: the merge driver core never panics on any triple, a clean
/// result always parses, and merging a canonical file with itself is the
/// identity. A quarter budget (three YAML parses per merge); the
/// description merger is a stub (no git subprocess in the harness).
#[test]
fn merge_driver_properties() {
    use ticket::mirror::merge::{merge_texts, MergeOutcome};
    let mut rng = Rng::new(0x0135_2026_1115_0001);
    let vocab = text_tokens();
    for index in 0..iterations() / 4 {
        let base = if rng.chance(2) {
            seed_ticket(index)
        } else {
            gen_ticket(&mut rng, &vocab).render().into_bytes()
        };
        let bytes = md_input(&mut rng, index, &vocab);
        let mut ours = base.clone();
        mutate(&mut rng, &mut ours);
        let theirs = if rng.chance(2) {
            let mut theirs = base.clone();
            mutate(&mut rng, &mut theirs);
            theirs
        } else {
            bytes.clone()
        };
        let mut body = |b: &str, o: &str, t: &str, _: usize| -> Result<(String, bool), String> {
            if b.len().is_multiple_of(5) {
                Err("stub fallback".to_string())
            } else {
                Ok((format!("{o}{t}"), b != o))
            }
        };
        for (b, o, t) in [
            (&base, &ours, &theirs),
            (&ours, &base, &theirs),
            (&theirs, &ours, &base),
            (&bytes, &bytes, &bytes),
        ] {
            if let MergeOutcome::Merged { text, conflicts } = merge_texts(b, o, t, 7, &mut body) {
                if conflicts.is_empty() {
                    assert!(
                        ticket::mirror::import::parse_ticket_md_any(text.as_bytes()).is_ok(),
                        "iteration {index}: a clean merge parses:\n{text}"
                    );
                }
            }
        }
        assert_eq!(
            merge_texts(&base, &base, &base, 7, &mut body),
            MergeOutcome::Merged {
                text: String::from_utf8(base.clone()).expect("utf8"),
                conflicts: Vec::new()
            },
            "iteration {index}: merge(x, x, x) == x"
        );
    }
}

/// `parse_document_md`: UTF-8 or the offset-naming `Invalid` error, always;
/// an accepted spec is canonical (a fixed point of the canonicalization).
#[test]
fn spec_md_offset_errors() {
    let mut rng = Rng::new(0x0005_2026_1115_0001);
    let vocab = text_tokens();
    for index in 0..iterations() {
        let bytes = md_input(&mut rng, index, &vocab);
        match ticket::mirror::import::parse_document_md(&bytes, "spec.md") {
            Ok(spec) => assert_eq!(
                canonicalize_document(&spec),
                spec,
                "iteration {index}: an accepted spec is canonical"
            ),
            Err(err) => assert!(
                err.kind == ErrorKind::Invalid
                    && err
                        .message
                        .starts_with("spec.md is not valid UTF-8 (first invalid byte at offset "),
                "iteration {index}: spec.md error without an offset: {err:?}"
            ),
        }
    }
}

// --- task::parse_patch -------------------------------------------------------------

const PATCH_TOKENS: &[&str] = &[
    "{",
    "}",
    "[",
    "]",
    ",",
    ":",
    " ",
    "\n",
    "\"title\":",
    "\"status\":",
    "\"theme\":",
    "\"release\":",
    "\"position\":",
    "\"assignee\":",
    "\"expect_revision\":",
    "\"card_rank\":",
    "\"description\":",
    "null",
    "true",
    "1.5",
    "-0",
    "1e400",
    "18446744073709551616",
    "\"top\"",
    "\"middle\"",
    "{\"after\":\"TCK-k3v9\"}",
    "{\"before\":\" \"}",
    "\"\\u0000\"",
    "\"\\ud800\"",
    "\" padded \"",
    "\"done\"",
    "\"bogus\"",
];

/// The JSON a patch is written as (the inverse of `parse_patch`; the
/// `parse_patch` cargo-fuzz target carries a copy).
fn patch_value(patch: &TicketPatch) -> Value {
    let mut map = serde_json::Map::new();
    if let Some(title) = &patch.title {
        map.insert("title".into(), json!(title));
    }
    if let Some(status) = patch.status {
        map.insert("status".into(), json!(status.as_str()));
    }
    if let Some(theme) = &patch.theme {
        map.insert("theme".into(), json!(theme));
    }
    if let Some(release) = patch.release {
        map.insert("release".into(), json!(release));
    }
    if let Some(position) = &patch.position {
        let value = match position {
            BoardPosition::Top => json!("top"),
            BoardPosition::Bottom => json!("bottom"),
            BoardPosition::After(id) => json!({ "after": id }),
            BoardPosition::Before(id) => json!({ "before": id }),
        };
        map.insert("position".into(), value);
    }
    if let Some(assignee) = &patch.assignee {
        map.insert("assignee".into(), json!(assignee));
    }
    if let Some(revision) = &patch.expect_revision {
        map.insert("expect_revision".into(), json!(revision));
    }
    Value::Object(map)
}

/// A valid patch (at least one key: the empty object is a valid no-op
/// patch too, so it is included now and then).
fn gen_patch(rng: &mut Rng, vocab: &[&str]) -> TicketPatch {
    let mut patch = TicketPatch::default();
    if rng.chance(2) {
        patch.title = Some(gen_text(rng, vocab));
    }
    if rng.chance(2) {
        patch.status = Some(TicketStatus::ALL[rng.below(6)]);
    }
    if rng.chance(3) {
        patch.theme = Some(rng.chance(2).then(|| rng.pick(&["core", "ui"]).to_string()));
    }
    if rng.chance(3) {
        patch.release = Some(rng.chance(2).then(|| rng.next_u64() as i64));
    }
    if rng.chance(3) {
        patch.position = Some(match rng.below(4) {
            0 => BoardPosition::Top,
            1 => BoardPosition::Bottom,
            2 => BoardPosition::After(gen_id(rng)),
            _ => BoardPosition::Before(gen_id(rng)),
        });
    }
    if rng.chance(3) {
        patch.assignee = Some(rng.chance(2).then(|| gen_actor(rng, vocab)));
    }
    if rng.chance(4) {
        patch.expect_revision = Some(format!("{:016x}", rng.next_u64()));
    }
    patch
}

/// `parse_patch`: a generated valid patch parses back to its fields; any
/// mutation is accepted or rejected as `Invalid`, never another kind; an
/// accepted mutation round-trips through [`patch_value`].
#[test]
fn patch_json() {
    let mut rng = Rng::new(0x0004_2026_1115_0001);
    let vocab = text_tokens();
    for index in 0..iterations() {
        let patch = gen_patch(&mut rng, &vocab);
        let value = patch_value(&patch);
        let text = if rng.chance(2) {
            value.to_string()
        } else {
            format!(
                "  {}\n",
                serde_json::to_string_pretty(&value).expect("json")
            )
        };
        assert_eq!(
            ticket::task::parse_patch(&text).ok(),
            Some(patch),
            "iteration {index}: a valid patch parses back:\n{text}"
        );
        let mutated = mutate_text(&mut rng, &text, PATCH_TOKENS);
        fuzz_target_property("parse_patch", mutated.as_bytes());
    }
}

// --- streams::parse_streams --------------------------------------------------------------

const STREAM_TOKENS: &[&str] = &[
    "## ", "##", "###", "# ", "#", "- ", "* ", "1. ", "~~", " after ", " AFTER ", ",", ";", "\n",
    "\r\n", "TCK-k3v9", "tck-K3V9", "TCK-0042", "TCK-42", "core", "a b", "na/me", "\u{e9}",
];

/// Render streams in the plain `stream set` form (the `parse_streams`
/// cargo-fuzz target carries a copy).
fn render_streams(streams: &[ParsedStream]) -> String {
    let mut out = String::new();
    for stream in streams {
        out.push_str(&format!("## {}", stream.name));
        if !stream.after.is_empty() {
            out.push_str(&format!(" after {}", stream.after.join(", ")));
        }
        out.push('\n');
        for item in &stream.items {
            out.push_str(&format!("- {}\n", item.id));
        }
    }
    out
}

/// A stream set's content, line numbers aside.
type StreamShape = Vec<(String, Vec<String>, Vec<String>)>;

fn stream_shape(streams: &[ParsedStream]) -> StreamShape {
    streams
        .iter()
        .map(|stream| {
            (
                stream.name.clone(),
                stream.after.clone(),
                stream.items.iter().map(|item| item.id.clone()).collect(),
            )
        })
        .collect()
}

fn gen_stream_name(rng: &mut Rng) -> String {
    let base = rng.pick(&["core", "ui", "a_b", "x-1", "after", "Z", "-"]);
    format!("{base}{}", rng.below(4))
}

/// Flip the case of `text`'s ASCII letters at random (the parser
/// canonicalizes ids).
fn scramble_case(rng: &mut Rng, text: &str) -> String {
    text.chars()
        .map(|ch| {
            if rng.chance(3) {
                if ch.is_ascii_uppercase() {
                    ch.to_ascii_lowercase()
                } else {
                    ch.to_ascii_uppercase()
                }
            } else {
                ch
            }
        })
        .collect()
}

/// A noisy `stream set` input and exactly the streams (lines included) it
/// must parse to: prose, blank lines, level-1 sections (items there are
/// ignored), every bullet form, strike-through, trailing text.
fn gen_streams(rng: &mut Rng) -> (String, Vec<ParsedStream>) {
    let mut lines: Vec<String> = Vec::new();
    let mut streams: Vec<ParsedStream> = Vec::new();
    let noise = |rng: &mut Rng, lines: &mut Vec<String>, items_ok: bool| {
        for _ in 0..rng.below(3) {
            let line = match rng.below(5) {
                0 => String::new(),
                1 => "Some prose about the streams.".to_string(),
                2 => "> a quote".to_string(),
                3 if items_ok => format!("- {}", gen_id(rng)),
                _ => "   ".to_string(),
            };
            lines.push(line);
        }
    };
    if rng.chance(2) {
        lines.push("# Streams".to_string());
    }
    noise(rng, &mut lines, true); // items before any stream: ignored
    for _ in 0..rng.below(5) {
        let name = gen_stream_name(rng);
        let mut after: Vec<String> = Vec::new();
        let mut heading = format!("{}## {name}", rng.pick(&["", "  "]));
        if rng.chance(2) {
            heading.push_str(rng.pick(&[" after ", " After ", " AFTER "]));
            for index in 0..=rng.below(3) {
                let other = gen_stream_name(rng);
                if index > 0 {
                    heading.push_str(rng.pick(&[", ", " ", ","]));
                }
                heading.push_str(&other);
                if !after.contains(&other) {
                    after.push(other);
                }
            }
        }
        lines.push(heading);
        let mut stream = ParsedStream {
            name,
            after,
            items: Vec::new(),
            line: lines.len(),
        };
        for position in 0..rng.below(6) {
            noise(rng, &mut lines, false);
            let id = gen_id(rng);
            let written = scramble_case(rng, &id);
            let written = if rng.chance(4) {
                format!("~~{written}~~")
            } else {
                written
            };
            let bullet = match rng.below(3) {
                0 => "-".to_string(),
                1 => "*".to_string(),
                _ => format!("{}.", position + 1),
            };
            let tail = rng.pick(&["", ",", ";", " — the note", "  "]);
            lines.push(format!("{bullet} {written}{tail}"));
            stream.items.push(ticket::streams::ParsedItem {
                id,
                line: lines.len(),
            });
        }
        streams.push(stream);
        if rng.chance(4) {
            lines.push("# Todo in no stream".to_string());
            noise(rng, &mut lines, true);
        }
    }
    let eol = rng.pick(&["\n", "\r\n"]);
    let mut text = lines.join(eol);
    if rng.chance(2) {
        text.push_str(eol);
    }
    (text, streams)
}

/// `parse_streams`: a generated stream set parses back exactly (names,
/// `after` lists, canonical ids, line numbers); a mutation never panics
/// and is rejected only with a line-numbered `Invalid`.
#[test]
fn streams_round_trip() {
    let mut rng = Rng::new(0x0047_2026_1115_0001);
    for index in 0..iterations() {
        let (text, streams) = gen_streams(&mut rng);
        match ticket::streams::parse_streams(&text) {
            Ok(parsed) => assert_eq!(parsed, streams, "iteration {index}: streams on:\n{text}"),
            Err(err) => panic!("iteration {index}: a generated input parses: {err:?}\n{text}"),
        }
        let mutated = mutate_text(&mut rng, &text, STREAM_TOKENS);
        fuzz_target_property("parse_streams", mutated.as_bytes());
        if let Err(err) = ticket::streams::parse_streams(&mutated) {
            let line = err.details["line"].as_u64().unwrap_or(0) as usize;
            assert!(
                (1..=mutated.lines().count()).contains(&line)
                    && err.message.starts_with(&format!("line {line}: ")),
                "iteration {index}: streams error without its line: {err:?}"
            );
        }
    }
}

// --- query::parse ---------------------------------------------------------------------

const QUERY_TOKENS: &[&str] = &[
    "status:",
    "theme:",
    "release:",
    "assignee:",
    "is:",
    "has:",
    "created:",
    "MOVED:",
    "under:",
    "child-of:",
    "blocks:",
    "id:",
    "http:",
    "todo",
    "open",
    "none",
    "NONE",
    "ready",
    "blockers",
    "7d",
    ">2w",
    "12H",
    "2026-11-01",
    "2026-02-30",
    "..",
    "k59a",
    "TCK-k59a",
    "3",
    "007",
    "word",
    " ",
    "  ",
    "\t",
    "\u{a0}",
    "\n",
    "-",
    "--",
    ",",
    ":",
    "\"",
    "\\",
    "\\\"",
    "\u{e9}",
    "e\u{301}",
    "\u{4e2d}",
    "\u{1f600}",
    "\0",
];

/// `parse_query`: token soup and its mutations; a query that is read prints
/// as one that reads the same, an error stands on a character.
#[test]
fn queries_round_trip() {
    let mut rng = Rng::new(0x0048_2026_1125_0001);
    let mut read = 0_u64;
    for _ in 0..iterations() {
        let text: String = (0..rng.below(14)).map(|_| rng.pick(QUERY_TOKENS)).collect();
        read += u64::from(ticket::query::parse::parse(&text).is_ok());
        fuzz_target_property("parse_query", text.as_bytes());
        let mutated = mutate_text(&mut rng, &text, QUERY_TOKENS);
        fuzz_target_property("parse_query", mutated.as_bytes());
    }
    assert!(read > iterations() / 50, "only {read} were queries");
}

// --- comments::Anchor::parse -------------------------------------------------------

const ANCHOR_TOKENS: &[&str] = &[
    "L",
    "C",
    "l",
    "c",
    "-",
    "--",
    "0",
    "7",
    "00",
    "999999999999999999",
    "9999999999999999999",
    " ",
    "+",
    "\u{661}",
    "L3-C1",
];

/// The `L(\d{1,18})-C(\d{1,18})` oracle.
fn anchor_oracle(raw: &str) -> Option<(usize, usize)> {
    let number = |digits: &str| -> Option<usize> {
        ((1..=18).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()))
            .then(|| digits.parse().ok())
            .flatten()
    };
    let (line, char) = raw.strip_prefix('L')?.split_once("-C")?;
    Some((number(line)?, number(char)?))
}

/// `Anchor::parse` agrees with the oracle on every input, errors are
/// `Invalid`, and a parsed anchor's display parses back to itself.
#[test]
fn anchor_parse() {
    use ticket::comments::Anchor;
    let mut rng = Rng::new(0x0c0e_2026_1115_0001);
    for index in 0..iterations() {
        let line = rng.next_u64() % 1_000_000_000_000_000_000;
        let char = rng.next_u64() % if rng.chance(2) { 100 } else { 1_000_000 };
        let pad = "0".repeat(rng.below(3));
        let valid = format!("L{pad}{line}-C{char}");
        let raw = if rng.chance(2) {
            valid
        } else {
            let mut raw = String::new();
            for _ in 0..rng.below(6) {
                raw.push_str(rng.pick(ANCHOR_TOKENS));
            }
            mutate_text(&mut rng, &raw, ANCHOR_TOKENS)
        };
        let parsed = Anchor::parse(&raw);
        assert_eq!(
            parsed
                .as_ref()
                .ok()
                .map(|anchor| (anchor.line, anchor.char)),
            anchor_oracle(&raw),
            "iteration {index}: {raw:?}"
        );
        match parsed {
            Ok(anchor) => assert_eq!(
                Anchor::parse(&anchor.to_string()).ok(),
                Some(anchor),
                "iteration {index}: display round-trip"
            ),
            Err(err) => assert_eq!(err.kind, ErrorKind::Invalid, "iteration {index}: {err:?}"),
        }
    }
}

// --- search::SearchScope::parse ----------------------------------------------------

/// Every accepted `--scope` spelling and what it means.
const SCOPE_SPELLINGS: &[&str] = &[
    "title",
    "desc",
    "spec",
    "comments",
    "questions",
    "assets",
    "asset",
    "all",
];

/// `SearchScope::parse` accepts exactly the spelling list (case-sensitive;
/// `asset` aliases `assets`), every accepted value round-trips through its
/// sources, and every rejection is `Invalid` naming the value.
#[test]
fn search_scope_parse() {
    use ticket::search::SearchScope;
    let mut rng = Rng::new(0x5ea4_2026_1115_0001);
    for spelling in SCOPE_SPELLINGS {
        let scope = SearchScope::parse(spelling).expect("a valid scope");
        let canonical = if *spelling == "asset" {
            "assets"
        } else {
            spelling
        };
        assert_eq!(
            SearchScope::parse(canonical).ok(),
            Some(scope),
            "{spelling}"
        );
        assert_eq!(
            scope.sources().is_empty(),
            scope == SearchScope::All,
            "{spelling}: only `all` is unfiltered"
        );
    }
    let tokens: Vec<&str> = SCOPE_SPELLINGS
        .iter()
        .copied()
        .chain(["Title", "ALL", " ", ",", "\u{0}", "\u{e9}", ""])
        .collect();
    for index in 0..iterations() {
        let base = rng.pick(&tokens);
        let raw = if rng.chance(2) {
            base.to_string()
        } else {
            mutate_text(&mut rng, base, &tokens)
        };
        match SearchScope::parse(&raw) {
            Ok(_) => assert!(
                SCOPE_SPELLINGS.contains(&raw.as_str()),
                "iteration {index}: {raw:?} is not a scope"
            ),
            Err(err) => {
                assert!(
                    !SCOPE_SPELLINGS.contains(&raw.as_str()),
                    "iteration {index}: {raw:?} rejected"
                );
                assert_eq!(err.kind, ErrorKind::Invalid);
                assert_eq!(err.details["scope"], json!(raw), "iteration {index}");
            }
        }
    }
}

// --- the cargo-fuzz targets on stable ----------------------------------------------

/// The cargo-fuzz target properties (`fuzz/fuzz_targets/*.rs`), mirrored
/// on stable so committed inputs replay under plain `cargo test`. Keep
/// each arm in step with its target's `fuzz_target!` body.
fn fuzz_target_property(target: &str, data: &[u8]) {
    match target {
        "parse_ticket_md" => {
            // The description is the file's tail, verbatim (newlines
            // canonicalized): no parse step rewrites body bytes.
            if let Ok(parsed) = ticket::mirror::import::parse_ticket_md(data, "TCK-0001") {
                let text = String::from_utf8_lossy(data)
                    .replace("\r\n", "\n")
                    .replace('\r', "\n");
                assert!(
                    text.ends_with(&parsed.description),
                    "the description is the file's tail"
                );
            }
        }
        "frontmatter_yaml" => {
            let wrapped = format!("---\n{}\n---\n", String::from_utf8_lossy(data));
            let _ = ticket::mirror::import::parse_ticket_md(wrapped.as_bytes(), "TCK-0001");
            let mangled = format!("---\n{}", String::from_utf8_lossy(data));
            let _ = ticket::mirror::import::parse_ticket_md(mangled.as_bytes(), "TCK-0001");
        }
        "fold_status_history" => {
            let text = String::from_utf8_lossy(data);
            if let Ok(folded) = ticket::model::fold_status_history(&text, "todo") {
                let rendered: String = folded.iter().map(|e| format!("{}\n", e.token())).collect();
                assert_eq!(
                    ticket::model::fold_status_history(&rendered, "todo").ok(),
                    Some(folded)
                );
            }
        }
        "merge_ticket_md" => {
            use ticket::mirror::merge::{merge_texts, MergeOutcome};
            let mut parts = data.splitn(3, |byte| *byte == 0xFF);
            let base = parts.next().unwrap_or_default();
            let ours = parts.next().unwrap_or_default();
            let theirs = parts.next().unwrap_or_default();
            let mut body = |_: &str, o: &str, t: &str, _: usize| Ok((format!("{o}{t}"), true));
            if let MergeOutcome::Merged { text, conflicts } =
                merge_texts(base, ours, theirs, 7, &mut body)
            {
                if conflicts.is_empty() {
                    assert!(ticket::mirror::import::parse_ticket_md_any(text.as_bytes()).is_ok());
                }
            }
        }
        "parse_patch" => {
            let text = String::from_utf8_lossy(data);
            match ticket::task::parse_patch(&text) {
                Ok(patch) => {
                    let again = ticket::task::parse_patch(&patch_value(&patch).to_string());
                    assert_eq!(again.ok(), Some(patch), "an accepted patch round-trips");
                }
                Err(err) => assert_eq!(err.kind, ErrorKind::Invalid, "{err:?}"),
            }
        }
        "parse_streams" => {
            let text = String::from_utf8_lossy(data);
            match ticket::streams::parse_streams(&text) {
                Ok(streams) => {
                    let again = ticket::streams::parse_streams(&render_streams(&streams));
                    assert_eq!(
                        again.ok().map(|again| stream_shape(&again)),
                        Some(stream_shape(&streams)),
                        "an accepted input round-trips"
                    );
                }
                Err(err) => assert!(
                    err.kind == ErrorKind::Invalid && err.message.starts_with("line "),
                    "{err:?}"
                ),
            }
        }
        "parse_query" => {
            use ticket::query::parse::{parse, MAX_BYTES};
            let text = String::from_utf8_lossy(data);
            match parse(&text) {
                Ok(query) => {
                    let mut end = 0;
                    for term in &query.terms {
                        assert!(end <= term.span.start && text.get(term.span.clone()).is_some());
                        end = term.span.end;
                    }
                    // Escapes may make it too long.
                    let printed = query.to_string();
                    if printed.len() <= MAX_BYTES {
                        assert_eq!(parse(&printed), Ok(query), "{printed}");
                    }
                }
                Err(err) => {
                    let message = err.clone().in_query(&text).message;
                    assert!(
                        text.is_char_boundary(err.position)
                            && message.starts_with(&format!("position {}: ", err.position)),
                        "{err:?}"
                    );
                }
            }
        }
        other => panic!("fuzz/{{seeds,regressions}}/{other}: no such fuzz target"),
    }
}

/// TCK-mkp8: every committed fuzz input — minimized crashes under
/// `fuzz/regressions/<target>/` and the seed corpus under
/// `fuzz/seeds/<target>/` — replays through its target's property on
/// stable. A crash found by `cargo fuzz` stays fixed once its minimized
/// input is committed. Dot-files (`.gitkeep`) are skipped; a directory
/// that names no target fails, so a typo cannot silently drop inputs.
#[test]
fn fuzz_regressions_replay() {
    let fuzz = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz");
    let mut replayed = 0usize;
    for kind in ["regressions", "seeds"] {
        let Ok(targets) = std::fs::read_dir(fuzz.join(kind)) else {
            continue;
        };
        for target in targets {
            let target = target.expect("read fuzz dir entry").path();
            let name = target
                .file_name()
                .and_then(|n| n.to_str())
                .expect("utf-8 target dir name")
                .to_string();
            let mut inputs: Vec<_> = std::fs::read_dir(&target)
                .expect("read fuzz target dir")
                .map(|entry| entry.expect("read fuzz input entry").path())
                .filter(|path| {
                    path.is_file()
                        && !path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.starts_with('.'))
                })
                .collect();
            inputs.sort();
            for input in inputs {
                let data = std::fs::read(&input).expect("read fuzz input");
                eprintln!("replay {}", input.display());
                fuzz_target_property(&name, &data);
                replayed += 1;
            }
        }
    }
    eprintln!("fuzz_regressions_replay: {replayed} inputs");
}
