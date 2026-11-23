//! TCK-0128 test helper: ticket ids are random hash ids (`TST-k3v9`), so a
//! test can no longer hard-code the id a create returns. Two tools:
//!
//! - **Capture**: keep the id the create returned (`let a = new(...)`) and
//!   build expectations with `format!`. Best for short tests.
//! - **Placeholders** ([`Ids`]): the test keeps writing the legacy-looking
//!   ids it always wrote (`TST-0001` = the first ticket created in project
//!   `TST`, `TST-0002` the second, …) as PLACEHOLDERS; [`Ids::learn`]
//!   records each real id as it is created, [`Ids::real`] rewrites every
//!   placeholder in a string (args, stdin, expected text, paths) to the
//!   real id, and [`Ids::fake`] rewrites real ids in an output back to
//!   placeholders for whole-output comparisons. A 4-char hash suffix has
//!   exactly the width of a 4-digit placeholder, so table alignment
//!   survives the round trip.
//!
//! Placeholders never collide with real ids: the allocator never issues an
//! all-digit suffix (that shape is reserved for legacy ids). Do NOT use a
//! placeholder for a test that seeds a REAL legacy id (a hand-written
//! `TST-0001-*` directory, an alias) — capture or spell those literally.
//!
//! Ordering: anything the engine sorts BY ID (link lists, `related`
//! pairs, same-second creations under `--sort created`) follows the hash
//! order now, not creation order — compare as sets, or sort the expected
//! side with [`Ids::sorted`].
//!
//! TCK-0131: comment and question ids are random too (`c-7k2m9xq`), and
//! so are asset ids (TCK-5yyv, `a-7k2m9xq`); the same map holds them under
//! six-digit placeholders (`c-000001`, `q-000001`, `a-000001` — the n-th
//! learned), so tests keep their old spelling.
//!
//! Included through `mod common;` as `common::ids` (TCK-bwvx: the one
//! way in).

#![allow(dead_code)]

use std::cell::RefCell;

/// Placeholder ↔ real id map for one test (see the module docs).
#[derive(Debug, Default)]
pub struct Ids {
    /// `(placeholder, real)`, creation order.
    pairs: RefCell<Vec<(String, String)>>,
}

impl Ids {
    pub fn new() -> Ids {
        Ids::default()
    }

    /// Record a freshly created real id under the next placeholder of its
    /// project (`TST-0001`, `TST-0002`, …) and return the placeholder. An
    /// id learned before keeps its placeholder.
    pub fn learn(&self, real: &str) -> String {
        let real = real.trim().to_string();
        if let Some((placeholder, _)) = self.pairs.borrow().iter().find(|(_, r)| *r == real) {
            return placeholder.clone();
        }
        let (code, _) = real.rsplit_once('-').expect("an id has a `-`");
        let n = self
            .pairs
            .borrow()
            .iter()
            .filter(|(placeholder, _)| placeholder.rsplit_once('-').map(|(c, _)| c) == Some(code))
            .count()
            + 1;
        // TCK-0131: comment/question/asset ids (`c-7k2m9xq`) get the legacy
        // six-digit spelling as placeholders (`c-000001` = the first
        // comment learned) — never a real id (new ids are never all
        // digits), but a REAL alias when a test seeds legacy rows: those
        // tests spell legacy ids literally and never learn them.
        let placeholder = if matches!(code, "c" | "q" | "a") {
            format!("{code}-{n:06}")
        } else {
            format!("{code}-{n:04}")
        };
        self.pairs.borrow_mut().push((placeholder.clone(), real));
        placeholder
    }

    /// Learn every comment/question/asset hash id (`c-7k2m9xq`) in `text`, in
    /// order of appearance (a `comment add` block, a `question add` table,
    /// or their `--json` envelopes). Already-learned ids keep their
    /// placeholders.
    pub fn learn_new_ids(&self, text: &str) {
        let bytes = text.as_bytes();
        let mut index = 0;
        while index + 2 < bytes.len() {
            let head = bytes[index];
            let boundary = index == 0 || {
                let b = bytes[index - 1];
                !(b.is_ascii_alphanumeric() || b == b'-')
            };
            if boundary && matches!(head, b'c' | b'q' | b'a') && bytes[index + 1] == b'-' {
                let end = bytes[index + 2..]
                    .iter()
                    .position(|b| !(b.is_ascii_lowercase() || b.is_ascii_digit()))
                    .map_or(bytes.len(), |offset| index + 2 + offset);
                let token = &text[index..end];
                if ticket::discussion::is_hash_id(token) || ticket::asset_log::is_hash_id(token) {
                    self.learn(token);
                }
                index = end.max(index + 1);
                continue;
            }
            index += 1;
        }
    }

    /// Learn every `rows[].id` of a JSON payload (a `question add` batch)
    /// and the `data.id` of a single entity (a `comment add`), in order.
    pub fn learn_discussion(&self, data: &serde_json::Value) {
        if let Some(rows) = data["rows"].as_array() {
            for row in rows {
                if let Some(id) = row["id"].as_str() {
                    self.learn(id);
                }
            }
        } else if let Some(id) = data["id"].as_str() {
            self.learn(id);
        }
    }

    /// Record an explicit pair (a placeholder that skips numbers, e.g. a
    /// purge gap the old numbering had).
    pub fn set(&self, placeholder: &str, real: &str) {
        self.pairs
            .borrow_mut()
            .push((placeholder.to_string(), real.to_string()));
    }

    /// Learn the id `task new` printed: the first stdout line (markdown)
    /// or `data.id` (JSON). Returns the placeholder.
    pub fn learn_output(&self, stdout: &str) -> String {
        let trimmed = stdout.trim_start();
        if trimmed.starts_with('{') {
            let value: serde_json::Value = serde_json::from_str(trimmed).expect("json stdout");
            let id = value["data"]["id"]
                .as_str()
                .or_else(|| value["data"]["ticket"]["id"].as_str())
                .expect("data.id");
            return self.learn(id);
        }
        self.learn(trimmed.lines().next().expect("a first line"))
    }

    /// The real id behind one placeholder (panics when unknown).
    pub fn id(&self, placeholder: &str) -> String {
        self.pairs
            .borrow()
            .iter()
            .find(|(p, _)| p == placeholder)
            .map(|(_, real)| real.clone())
            .unwrap_or_else(|| panic!("unknown placeholder {placeholder}"))
    }

    /// Every real id, creation order.
    pub fn all(&self) -> Vec<String> {
        self.pairs.borrow().iter().map(|(_, r)| r.clone()).collect()
    }

    /// Rewrite every placeholder in `text` to its real id (a placeholder
    /// followed by another digit or a lowercase letter is a different
    /// token — a longer placeholder or a real hash id — and is left alone).
    pub fn real(&self, text: &str) -> String {
        let pairs = self.pairs.borrow();
        replace_tokens(
            text,
            pairs.iter().map(|(p, r)| (p.as_str(), r.as_str())),
            // A placeholder followed by a lowercase letter is the head of a
            // REAL hash id (`TST-1634k`), never a placeholder.
            |b| b.is_ascii_digit() || b.is_ascii_lowercase(),
        )
    }

    /// Rewrite every real id in `text` back to its placeholder.
    pub fn fake(&self, text: &str) -> String {
        let pairs = self.pairs.borrow();
        replace_tokens(
            text,
            pairs.iter().map(|(p, r)| (r.as_str(), p.as_str())),
            |b| b.is_ascii_digit() || b.is_ascii_lowercase(),
        )
    }

    /// `real()` over every element (argv building).
    pub fn args<const N: usize>(&self, args: [&str; N]) -> Vec<String> {
        args.iter().map(|arg| self.real(arg)).collect()
    }

    /// The placeholders sorted by their REAL ids — the order the engine
    /// uses wherever it sorts by id (link lists, `related` pairs).
    pub fn sorted(&self, placeholders: &[&str]) -> Vec<String> {
        let mut out: Vec<(String, String)> = placeholders
            .iter()
            .map(|p| (self.id(p), p.to_string()))
            .collect();
        out.sort();
        out.into_iter().map(|(_, p)| p).collect()
    }
}

/// Replace whole tokens: `from` must not be preceded by `[A-Za-z0-9-]` nor
/// followed by a byte `extends` accepts.
fn replace_tokens<'a>(
    text: &str,
    pairs: impl Iterator<Item = (&'a str, &'a str)>,
    extends: impl Fn(u8) -> bool,
) -> String {
    let mut out = text.to_string();
    for (from, to) in pairs {
        if from.is_empty() || from == to {
            continue;
        }
        let mut result = String::with_capacity(out.len());
        let bytes = out.as_bytes();
        let mut copied = 0;
        let mut search = 0;
        while let Some(pos) = out[search..].find(from) {
            let start = search + pos;
            let end = start + from.len();
            let before_ok = start == 0 || {
                let b = bytes[start - 1];
                !(b.is_ascii_alphanumeric() || b == b'-')
            };
            let after_ok = bytes.get(end).is_none_or(|b| !extends(*b));
            if before_ok && after_ok {
                result.push_str(&out[copied..start]);
                result.push_str(to);
                copied = end;
            }
            search = end;
        }
        result.push_str(&out[copied..]);
        out = result;
    }
    out
}

/// Whether `id` is a hash id of project `code` (shape assertion helper).
pub fn is_hash(code: &str, id: &str) -> bool {
    ticket::ids::is_hash_id(code, id)
}
