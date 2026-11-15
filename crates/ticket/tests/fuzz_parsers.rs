//! TCK-0031 parser fuzzing — the STABLE-build harness. Coverage-guided
//! fuzzing lives in `fuzz/` (cargo-fuzz, nightly; built per PR and run
//! weekly by `.github/workflows/fuzz.yml`, locally `just fuzz <target>`).
//! This file complements it under plain `cargo test`: 10⁶ iterations with
//! a DETERMINISTIC PRNG (any failure reproduces exactly from the logged
//! seed), plus `fuzz_regressions_replay`, which feeds every committed
//! `fuzz/regressions/` and `fuzz/seeds/` input to its target's property.
//!
//! Targets (the spec's list): `parse_ticket_md` (frontmatter YAML edges
//! included — serde_yaml under `deny_unknown_fields`, strict `---`
//! scanning, id/dir matching) and `parse_spec_md` (UTF-8 + newline
//! canonicalization). Inputs are built three ways: token-soup assembly
//! from a frontmatter-shaped dictionary, structured mutation of REAL
//! rendered tickets (`mirror::render_ticket_md` over generated rows),
//! and byte-level mutations of both.
//!
//! Invariants (the acceptance): NO panic, NO hang (inputs are bounded;
//! the parsers are linear), and the result is always `Ok` or an error
//! carrying a POSITION (a line/column from serde_yaml, a byte offset
//! from the UTF-8 check) or one of the two known non-positional classes
//! (the strict `---` scan, the id/dir mismatch — semantic verdicts that
//! have no position to name).

use ticket::mirror::render_ticket_md;
use ticket::model::Ticket;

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
    "closed:",
    "closed: ~",
    "revision: deadbeefdeadbeef",
    "blocks: [TCK-0002, TCK-0003]",
    "blocks: []",
    "related:",
    "deleted:",
    "deleted: 2026-08-24T10:00:00Z",
    "unknown_key: value",
    // TCK-0129: the blank group separator.
    "",
    "# Description",
    "\n# Description\n",
    "body text\n",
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

/// A realistic rendered seed (the parser's happy path — mutations of it
/// explore the edges around valid).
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
            text: format!("Which {index}?"),
            suggestions: vec!["a".into(), "b \"quoted\"\nline".into()],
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
    [add, answer, resolve]
        .iter()
        .map(Event::line)
        .collect::<String>()
        .into_bytes()
}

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
        revision: "0123456789abcdef".to_string(),
        description: format!("Seed description {index}.\nSecond line.\n"),
        spec: String::new(),
        deleted_at: None,
        assignee: None,
    };
    render_ticket_md(&ticket, &["TCK-0002".to_string()], &[]).into_bytes()
}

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
    for _ in 0..=rng.below(4) {
        if bytes.is_empty() {
            bytes.push(rng.byte());
            continue;
        }
        let start = rng.below(bytes.len());
        let len = rng.below((bytes.len() - start).min(24) + 1);
        match rng.below(3) {
            0 => {
                let choice = rng.pick(TOKENS).as_bytes().to_vec();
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

/// The known non-positional error classes (semantic verdicts); every
/// other error must name a position (line/column/offset).
fn positioned_or_known(message: &str) -> bool {
    message.contains("line")
        || message.contains("column")
        || message.contains("offset")
        || message.contains("position")
        || message.contains("frontmatter must start with a '---' line")
        || message.contains("frontmatter is unterminated")
        || message.contains("does not match its directory id")
        // serde_yaml's multi-document rejection names the cause precisely
        // but carries no location — a known non-positional class.
        || message.contains("more than one document")
}

fn fuzz_iteration(rng: &mut Rng, index: u64) {
    let mut bytes = match rng.below(3) {
        0 => {
            let tokens = rng.below(14) + 1;
            soup(rng, tokens)
        }
        1 => seed_ticket(index),
        _ => {
            let mut seeded = seed_ticket(index);
            mutate(rng, &mut seeded);
            seeded
        }
    };
    if rng.below(2) == 0 {
        mutate(rng, &mut bytes);
    }
    bytes.truncate(4096); // bounded input: no hang surface
    match ticket::mirror::import::parse_ticket_md(&bytes, "TCK-0001") {
        Ok(_) => {}
        Err(err) => assert!(
            positioned_or_known(&err.message),
            "error without a position or known class: {err:?} on input:\n{}",
            String::from_utf8_lossy(&bytes)
        ),
    }
    // TCK-0129: the catch-up line scans never panic on any bytes.
    let _ = ticket::mirror::import::legacy_frontmatter_keys(&bytes);
    let _ = ticket::mirror::import::frontmatter_outdated(&bytes);
    // TCK-0130: the history fold never panics, and what it accepts is a
    // fixed point of its own render.
    let text = String::from_utf8_lossy(&bytes);
    if let Ok(folded) = ticket::model::fold_status_history(&text, "todo") {
        let rendered: String = folded.iter().map(|e| format!("{}\n", e.token())).collect();
        assert_eq!(
            ticket::model::fold_status_history(&rendered, "todo").ok(),
            Some(folded),
            "fold is idempotent on:\n{text}"
        );
    }
    // TCK-0131: the discussion log parser and fold never panic; an error
    // names its line (or the file-level rule), and an accepted log
    // re-renders to a fixed point.
    // (Every 4th iteration — the sha256-verified codec is the costly part.)
    let mut log = seed_log(index);
    if rng.below(2) == 0 {
        mutate(rng, &mut log);
    }
    let inputs: &[&Vec<u8>] = if index.is_multiple_of(4) {
        &[&log, &bytes]
    } else {
        &[]
    };
    for input in inputs {
        match ticket::discussion::parse_log(input) {
            Ok(parsed) => {
                let _ = ticket::discussion::fold(&parsed.events);
                let rendered: String = ticket::discussion::sort_dedupe(parsed.events.clone())
                    .iter()
                    .map(ticket::discussion::Event::line)
                    .collect();
                let again = ticket::discussion::parse_log(rendered.as_bytes()).expect("re-parse");
                assert_eq!(
                    ticket::discussion::sort_dedupe(again.events),
                    ticket::discussion::sort_dedupe(parsed.events),
                    "log render is a fixed point"
                );
            }
            Err(message) => assert!(
                message.contains("line ")
                    || message.contains("trailing newline")
                    || message.contains("UTF-8"),
                "log error without a line: {message}"
            ),
        }
    }
    // TCK-0132: the theme-file parser and the purge-log fold never panic;
    // a parsed theme renders to a fixed point. Every 4th iteration (the
    // TOML parse is the costliest step), over a mutated real theme file.
    if index.is_multiple_of(4) {
        let theme = ticket::model::Theme {
            slug: "core".to_string(),
            name: format!("Core {index}"),
            description: index
                .is_multiple_of(3)
                .then(|| "a \"quoted\" description".to_string()),
            color: index.is_multiple_of(2).then(|| "#3b82f6".to_string()),
        };
        let mut file = ticket::mirror::themes::render(&theme).into_bytes();
        mutate(rng, &mut file);
        if let Ok(parsed) = ticket::mirror::themes::parse(&file, "core") {
            let again = ticket::mirror::themes::render(&parsed);
            assert_eq!(
                ticket::mirror::themes::parse(again.as_bytes(), "core").ok(),
                Some(parsed),
                "theme render is a fixed point"
            );
        }
        let _ = ticket::mirror::themes::parse(&bytes, "core");
        let _ = ticket::mirror::purged::fold(&String::from_utf8_lossy(&bytes));
    }
    // TCK-0135: the merge driver core never panics on any triple, a clean
    // result always parses, and merging a canonical file with itself is
    // the identity. Every 8th iteration (three YAML parses per merge); the
    // description merger is a stub (no git subprocess in the harness).
    if index.is_multiple_of(8) {
        use ticket::mirror::merge::{merge_texts, MergeOutcome};
        let base = seed_ticket(index);
        let mut ours = base.clone();
        mutate(rng, &mut ours);
        let theirs = if rng.below(2) == 0 {
            let mut theirs = base.clone();
            mutate(rng, &mut theirs);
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
                        "a clean merge parses:\n{text}"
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
            "merge(x, x, x) == x"
        );
    }
    // parse_spec_md: UTF-8 or a positioned error, always.
    match ticket::mirror::import::parse_spec_md(&bytes) {
        Ok(_) => {}
        Err(err) => assert!(
            err.message.contains("offset"),
            "spec.md error without an offset: {err:?}"
        ),
    }
}

/// 10⁶ iterations, deterministic (seed logged here; a failure replays
/// exactly with the printed index). The whole run is one test so the
/// budget stays inside the normal suite's time.
#[test]
fn fuzz_parsers_one_million_iterations_no_panic_positioned_errors() {
    const ITERATIONS: u64 = 1_000_000;
    // The seed is part of the contract: a failure prints its iteration
    // index and this seed reproduces it exactly.
    let mut rng = Rng::new(0x0031_2026_0827_dead);
    for index in 0..ITERATIONS {
        fuzz_iteration(&mut rng, index);
    }
}

/// The cargo-fuzz target properties (`fuzz/fuzz_targets/*.rs`), mirrored
/// on stable so committed inputs replay under plain `cargo test`. Keep
/// each arm in step with its target's `fuzz_target!` body.
fn fuzz_target_property(target: &str, data: &[u8]) {
    match target {
        "parse_ticket_md" => {
            let _ = ticket::mirror::import::parse_ticket_md(data, "TCK-0001");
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
