//! Chunking for the embedding index (TCK-0029 spec): how one ticket's
//! text becomes chunk rows.
//!
//! Rules (spec-exact, deterministic — rebuild ≡ incremental depends on
//! it):
//! - the **title is always its own chunk** (source `title`, chunk_idx 0);
//! - description and spec split on **markdown headings first** (an ATX
//!   heading line starts a new section); a section that STARTS with a
//!   heading glues the heading to its first body paragraph — `heading`,
//!   blank line, first paragraph — as the section's first chunk, and a
//!   heading-only section produces NO chunk. A bare template heading
//!   must never chunk alone: identical headings across tickets embed
//!   identically and tie every template-sharer at cosine 1.0 (the
//!   TCK-0074 saturation bug);
//! - **HTML comments are taken out first**, and a paragraph of headings,
//!   thematic breaks and empty list items alone is no paragraph: the
//!   guidance and the frame of a ticket template (TCK-e97g) would tie every
//!   ticket made from it, as a bare heading did;
//! - sections without a leading heading split on **blank-line
//!   paragraphs**; chunks are trimmed, empty ones drop;
//! - a chunk over [`CHUNK_MAX_CHARS`] **chars** (not bytes — the cap
//!   is a human readability bound) is split at **sentence boundaries**
//!   (`.`, `!`, `?` followed by whitespace or end-of-text) with greedy
//!   packing, hard-split at a char boundary only when a single sentence
//!   itself exceeds the cap; a glued heading rides the first piece;
//! - empty documents produce no chunks;
//! - [`CHUNK_RULES_VERSION`] versions these rules: it folds into the
//!   stored pipeline identity, so any rule change re-embeds the index.
//!
//! Comments/questions are NOT embedded in TCK-0029 (title/desc/spec only
//! — the spec's chunk-source enum).

use crate::model::Ticket;
use crate::skeleton::{is_frame_line, is_heading_line, without_comments};
use crate::store::{SOURCE_DESC, SOURCE_SPEC, SOURCE_TITLE};

/// The hard cap for one description/spec chunk, in chars (the spec's
/// 1500). The fixture/production models truncate at 256 tokens anyway;
/// the cap keeps chunk text honest for display and future models.
pub const CHUNK_MAX_CHARS: usize = 1500;

/// Version of the chunking rules above. The TCK-0029 rules are
/// implicitly `1`; `2` is the TCK-0074 heading-glue rules; `3` leaves out
/// HTML comments and frames (TCK-e97g). It folds
/// into the pipeline identity
/// ([`crate::embed::model::ModelSpec::pipeline_identity`]) stored per
/// ticket, so bumping it — mandatory on ANY change to these rules —
/// re-embeds every stored vector on the next `index build`.
pub const CHUNK_RULES_VERSION: u32 = 3;

/// One chunk destined for a row: its source tag, per-source index, and
/// text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub source: &'static str,
    pub chunk_idx: usize,
    pub text: String,
}

/// The chunks of one ticket: title first, then description chunks, then
/// spec chunks — a fixed order so `(ticket, source, chunk_idx)` is stable
/// across rebuilds.
pub fn chunks_for_ticket(ticket: &Ticket) -> Vec<Chunk> {
    let mut chunks = vec![Chunk {
        source: SOURCE_TITLE,
        chunk_idx: 0,
        text: ticket.title.clone(),
    }];
    for (source, doc) in [
        (SOURCE_DESC, &ticket.description),
        (SOURCE_SPEC, &ticket.spec),
    ] {
        for (idx, text) in chunk_document(doc).into_iter().enumerate() {
            chunks.push(Chunk {
                source,
                chunk_idx: idx,
                text,
            });
        }
    }
    chunks
}

/// Split a description/spec document into chunk texts (see the module
/// docs for the rules). Deterministic and pure.
pub fn chunk_document(doc: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    for section in split_sections(&without_comments(doc)) {
        let (heading, body) = split_leading_heading(&section);
        let paragraphs = split_paragraphs(body);
        match (heading, paragraphs.as_slice()) {
            // Heading-led section with body: the first chunk glues the
            // heading to the FIRST body paragraph; later paragraphs stay
            // their own chunks.
            (Some(heading), [first, rest @ ..]) => {
                push_capped(&mut chunks, format!("{heading}\n\n{first}"));
                for paragraph in rest {
                    push_capped(&mut chunks, paragraph.clone());
                }
            }
            // Heading-only section: no chunk (a bare heading must never
            // embed alone).
            (Some(_), []) => {}
            // Heading-less section: every paragraph is a chunk, as ever.
            (None, paragraphs) => {
                for paragraph in paragraphs {
                    push_capped(&mut chunks, paragraph.clone());
                }
            }
        }
    }
    chunks
}

/// Push one chunk text, routing over-cap texts through
/// [`split_oversized`] (a glued heading rides the first piece — sentence
/// scanning never moves text from in front of the first sentence).
fn push_capped(chunks: &mut Vec<String>, text: String) {
    if text.chars().count() <= CHUNK_MAX_CHARS {
        chunks.push(text);
    } else {
        chunks.extend(split_oversized(&text));
    }
}

/// Split off a leading ATX heading: `(Some(heading_line), remainder)` —
/// the remainder still carries the original line structure — or
/// `(None, section)` for a heading-less section.
fn split_leading_heading(section: &str) -> (Option<&str>, &str) {
    let (first_line, rest) = match section.split_once('\n') {
        Some((head, rest)) => (head, rest),
        None => (section, ""),
    };
    if is_heading_line(first_line) {
        (Some(first_line), rest)
    } else {
        (None, section)
    }
}

/// Split a document into heading-delimited sections. Text before the
/// first heading is its own (heading-less) section; the heading line
/// stays with its section. Sections are trimmed; empty sections drop.
fn split_sections(doc: &str) -> Vec<String> {
    let mut sections: Vec<String> = Vec::new();
    let mut current = String::new();
    for line in doc.lines() {
        if is_heading_line(line) {
            let finished = std::mem::take(&mut current);
            let trimmed = finished.trim().to_string();
            if !trimmed.is_empty() {
                sections.push(trimmed);
            }
        }
        current.push_str(line);
        current.push('\n');
    }
    let trimmed = current.trim().to_string();
    if !trimmed.is_empty() {
        sections.push(trimmed);
    }
    sections
}

/// Split one section on blank-line paragraphs (any run of 2+ newlines);
/// paragraphs are trimmed, empty ones drop, and so do those that are only a
/// frame ([`is_frame_line`]).
fn split_paragraphs(section: &str) -> Vec<String> {
    section
        .split("\n\n")
        .map(str::trim)
        .filter(|paragraph| !paragraph.lines().all(is_frame_line))
        .map(str::to_string)
        .collect()
}

/// Split a paragraph that exceeds [`CHUNK_MAX_CHARS`] chars: sentence
/// boundaries first (`.`, `!`, `?` followed by whitespace/EOT), greedily
/// packed to the cap; a single over-cap sentence is hard-split at a char
/// boundary as the last resort.
fn split_oversized(paragraph: &str) -> Vec<String> {
    let sentences = split_sentences(paragraph);
    let mut pieces: Vec<String> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut current_len = 0usize;
    for sentence in sentences {
        let sentence_len = sentence.chars().count();
        if !current.is_empty() && current_len + sentence_len > CHUNK_MAX_CHARS {
            pieces.push(current.join("").trim().to_string());
            current.clear();
            current_len = 0;
        }
        if sentence_len > CHUNK_MAX_CHARS {
            // Flush what we have, then hard-split this sentence alone.
            if !current.is_empty() {
                pieces.push(current.join("").trim().to_string());
                current.clear();
                current_len = 0;
            }
            pieces.extend(hard_split(sentence));
            continue;
        }
        current.push(sentence);
        current_len += sentence_len;
    }
    if !current.is_empty() {
        pieces.push(current.join("").trim().to_string());
    }
    pieces
        .into_iter()
        .filter(|piece| !piece.is_empty())
        .collect()
}

/// Split into sentences, each KEEPING its trailing punctuation and the
/// whitespace after it (pieces re-join losslessly). A boundary is `.`,
/// `!`, or `?` followed by whitespace or the end of the text — the
/// deliberate, simple rule: `3.14` (no whitespace after the dot) stays
/// glued, while an abbreviation period (`Dr. Smith`) does split, which
/// is harmless for embedding chunks. Scanned over BYTES — ASCII
/// punctuation/whitespace can never occur inside a UTF-8 multibyte
/// sequence, so byte positions are always char boundaries here.
fn split_sentences(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut sentences = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let byte = bytes[i];
        if (byte == b'.' || byte == b'!' || byte == b'?')
            && bytes
                .get(i + 1)
                .is_none_or(|next| next.is_ascii_whitespace())
        {
            // Extend through the following whitespace so joins restore
            // the original spacing.
            let mut end = i + 1;
            while end < bytes.len() && bytes[end].is_ascii_whitespace() {
                end += 1;
            }
            sentences.push(&text[start..end]);
            start = end;
            i = end;
            continue;
        }
        i += 1;
    }
    if start < text.len() {
        sentences.push(&text[start..]);
    }
    sentences
}

/// Hard-split an over-cap sentence at char boundaries.
fn hard_split(sentence: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut current = String::new();
    let mut len = 0usize;
    for ch in sentence.chars() {
        if len > 0 && len + 1 > CHUNK_MAX_CHARS {
            pieces.push(current.trim().to_string());
            current = String::new();
            len = 0;
        }
        current.push(ch);
        len += 1;
    }
    if !current.trim().is_empty() {
        pieces.push(current.trim().to_string());
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_whitespace_documents_chunk_to_nothing() {
        assert!(chunk_document("").is_empty());
        assert!(chunk_document("\n\n   \n\n").is_empty());
    }

    #[test]
    fn paragraphs_split_on_blank_lines() {
        let chunks = chunk_document("First paragraph.\n\nSecond paragraph.\n");
        assert_eq!(chunks, vec!["First paragraph.", "Second paragraph."]);
    }

    #[test]
    fn headings_start_new_sections_and_stay_in_them() {
        let doc = "Intro text.\n\n## Design\nBody under design.\n\n# Other\nMore body.\n";
        let chunks = chunk_document(doc);
        assert_eq!(
            chunks,
            vec![
                "Intro text.",
                "## Design\n\nBody under design.",
                "# Other\n\nMore body.",
            ]
        );
    }

    #[test]
    fn heading_glues_to_first_paragraph_later_ones_stay_separate() {
        let doc = "## Goal\n\nFirst body paragraph.\n\nSecond body paragraph.\n";
        assert_eq!(
            chunk_document(doc),
            vec!["## Goal\n\nFirst body paragraph.", "Second body paragraph."]
        );
    }

    #[test]
    fn heading_glues_even_without_a_blank_line_after_it() {
        // The glue normalizes the separator: heading, blank line, body —
        // regardless of how tightly the body hugged the heading.
        let doc = "## Steps\n1. open the page\n2. click login\n";
        assert_eq!(
            chunk_document(doc),
            vec!["## Steps\n\n1. open the page\n2. click login"]
        );
    }

    #[test]
    fn heading_only_sections_produce_no_chunk() {
        // The template-heading poison: `## Goal` / `## Tests` sections
        // with nothing under them must never reach the index.
        let doc = "## Goal\n\n## Tests\n\nBody under tests.\n";
        assert_eq!(chunk_document(doc), vec!["## Tests\n\nBody under tests."]);
        assert!(chunk_document("## Lone heading\n").is_empty());
        assert!(chunk_document("## A\n\n## B\n\n# C\n").is_empty());
    }

    #[test]
    fn sections_without_a_leading_heading_are_unchanged() {
        assert_eq!(
            chunk_document("First paragraph.\n\nSecond paragraph.\n"),
            vec!["First paragraph.", "Second paragraph."]
        );
        // A heading that is not the FIRST line does not glue: the
        // heading-less section keeps every paragraph separate, and the
        // later heading still starts its own glued section.
        let doc = "Intro one.\n\nIntro two.\n\n## Tail\n\nTail body.\n";
        assert_eq!(
            chunk_document(doc),
            vec!["Intro one.", "Intro two.", "## Tail\n\nTail body."]
        );
    }

    #[test]
    fn oversized_glued_chunk_splits_with_the_heading_in_the_first_piece() {
        let sentence = "This is one sentence of modest length. ".repeat(60);
        let paragraph = sentence.trim_end();
        assert!(paragraph.chars().count() > CHUNK_MAX_CHARS);
        let doc = format!("## Long section\n\n{paragraph}\n");
        let chunks = chunk_document(&doc);
        assert!(chunks.len() > 1, "must split: {} chunks", chunks.len());
        for chunk in &chunks {
            assert!(chunk.chars().count() <= CHUNK_MAX_CHARS);
        }
        assert!(
            chunks[0].starts_with("## Long section\n\n"),
            "the heading rides the first piece: {}",
            chunks[0]
        );
        // Lossless reassembly (the glue separator included).
        let rejoined = chunks.join(" ");
        assert!(rejoined.contains(&paragraph[..100]));
    }

    #[test]
    fn heading_detection_uses_atx_rules() {
        assert!(is_heading_line("# Title"));
        assert!(is_heading_line("###### Deep"));
        assert!(is_heading_line("   ## Indented"));
        assert!(!is_heading_line("####### Seven hashes"));
        assert!(!is_heading_line("Not # a heading"));
        assert!(!is_heading_line("#Hashtag (no space)"));
        assert!(!is_heading_line("    # Code block (4-space indent)"));
    }

    #[test]
    fn oversized_paragraphs_split_at_sentence_boundaries() {
        let sentence = "This is one sentence of modest length. ".repeat(60);
        let paragraph = sentence.trim_end();
        assert!(paragraph.chars().count() > CHUNK_MAX_CHARS);
        let chunks = chunk_document(paragraph);
        assert!(chunks.len() > 1, "must split: {} chunks", chunks.len());
        for chunk in &chunks {
            assert!(
                chunk.chars().count() <= CHUNK_MAX_CHARS,
                "chunk over the cap: {} chars",
                chunk.chars().count()
            );
        }
        // Boundaries are sentence boundaries: every chunk except the last
        // ends with the sentence punctuation, and the join is lossless.
        for chunk in &chunks[..chunks.len() - 1] {
            assert!(chunk.ends_with('.') || chunk.ends_with('!') || chunk.ends_with('?'));
        }
        assert_eq!(chunks.join(" "), paragraph);
    }

    #[test]
    fn single_oversized_sentence_hard_splits_at_char_boundary() {
        let paragraph: String = "x".repeat(CHUNK_MAX_CHARS + 700);
        let chunks = chunk_document(&paragraph);
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].chars().count(), CHUNK_MAX_CHARS);
        assert_eq!(chunks[1].chars().count(), 700);
    }

    #[test]
    fn decimals_stay_glued_abbreviation_periods_split_harmlessly() {
        // The boundary rule is punctuation + whitespace: `3.14` (no
        // whitespace after the period's first dot) stays glued, while
        // `Dr. Smith` splits after "Dr." — deliberate (an abbreviation
        // dictionary is not worth it for embedding chunks; the split is
        // semantically harmless).
        let sentences = split_sentences("Dr. Smith paid 3.14 for it. Next one!");
        assert_eq!(
            sentences,
            vec!["Dr. ", "Smith paid 3.14 for it. ", "Next one!"]
        );
        assert_eq!(sentences.join(""), "Dr. Smith paid 3.14 for it. Next one!");
    }

    #[test]
    fn chunking_is_deterministic() {
        let doc = format!(
            "{}\n\n## H\n\n{}",
            "Para one. ".repeat(80),
            "Para two. ".repeat(120)
        );
        assert_eq!(chunk_document(&doc), chunk_document(&doc));
    }

    #[test]
    fn chunk_rules_version_pin_bumps_are_deliberate() {
        // A bump re-embeds every stored vector (pipeline identity) — it
        // must never move accidentally.
        assert_eq!(CHUNK_RULES_VERSION, 3);
    }

    /// TCK-e97g: a template's guidance and frame are in every ticket made
    /// from it; only what was written is embedded.
    #[test]
    fn comments_and_empty_frames_are_not_embedded() {
        let blank = "## Steps\n\n<!-- How to\n\nsee it. -->\n\n1.\n\n- [ ]\n\n---\n";
        assert!(chunk_document(blank).is_empty());
        let written =
            "## Steps\n\n<!-- How to\n\nsee it. -->\n\n1. Open it\n\n## Done when\n\n- [ ]\n";
        assert_eq!(chunk_document(written), vec!["## Steps\n\n1. Open it"]);
        assert_eq!(chunk_document("A <!-- b --> c.\n"), vec!["A  c."]);
        let fenced = "```html\n<!-- kept -->\n```\n";
        assert_eq!(chunk_document(fenced), vec![fenced.trim_end()]);
    }

    #[test]
    fn multibyte_chars_never_split_mid_char() {
        let paragraph: String = "中文句子。".repeat(600); // 5-char sentences
        let chunks = chunk_document(&paragraph);
        assert!(chunks.len() > 1);
        for chunk in &chunks {
            assert!(chunk.chars().count() <= CHUNK_MAX_CHARS);
            assert!(chunk.ends_with('。'));
        }
        assert_eq!(chunks.join(""), paragraph);
    }
}
