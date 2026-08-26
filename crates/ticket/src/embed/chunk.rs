//! Chunking for the embedding index (TCK-0029 spec): how one ticket's
//! text becomes chunk rows.
//!
//! Rules (spec-exact, deterministic — rebuild ≡ incremental depends on
//! it):
//! - the **title is always its own chunk** (source `title`, chunk_idx 0);
//! - description and spec split on **markdown headings first** (an ATX
//!   heading line starts a new section; the heading line itself stays in
//!   the section — it is content), then each section on **blank-line
//!   paragraphs**;
//! - a paragraph over [`CHUNK_MAX_CHARS`] **chars** (not bytes — the cap
//!   is a human readability bound) is split at **sentence boundaries**
//!   (`.`, `!`, `?` followed by whitespace or end-of-text) with greedy
//!   packing, hard-split at a char boundary only when a single sentence
//!   itself exceeds the cap;
//! - empty documents produce no chunks; chunks are trimmed.
//!
//! Comments/questions are NOT embedded in TCK-0029 (title/desc/spec only
//! — the spec's chunk-source enum).

use crate::model::Ticket;
use crate::store::{SOURCE_DESC, SOURCE_SPEC, SOURCE_TITLE};

/// The hard cap for one description/spec chunk, in chars (the spec's
/// 1500). The fixture/production models truncate at 256 tokens anyway;
/// the cap keeps chunk text honest for display and future models.
pub const CHUNK_MAX_CHARS: usize = 1500;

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
    for section in split_sections(doc) {
        for paragraph in split_paragraphs(&section) {
            if paragraph.chars().count() <= CHUNK_MAX_CHARS {
                chunks.push(paragraph);
            } else {
                chunks.extend(split_oversized(&paragraph));
            }
        }
    }
    chunks
}

/// Is this line an ATX heading (`#{1..6}` then whitespace or EOL; up to
/// three leading spaces, per CommonMark)? Setext headings (`===`/`---`
/// underlines) are deliberately NOT section boundaries — they are rare
/// in this corpus and ambiguous with rules/hrules.
fn is_heading_line(line: &str) -> bool {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return false;
    }
    let trimmed = line.trim_start_matches(' ');
    let hashes = trimmed.chars().take_while(|ch| *ch == '#').count();
    (1..=6).contains(&hashes)
        && trimmed
            .chars()
            .nth(hashes)
            .is_none_or(|ch| ch == ' ' || ch == '\t')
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
/// paragraphs are trimmed, empty ones drop.
fn split_paragraphs(section: &str) -> Vec<String> {
    section
        .split("\n\n")
        .map(str::trim)
        .filter(|paragraph| !paragraph.is_empty())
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
                "## Design\nBody under design.",
                "# Other\nMore body.",
            ]
        );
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
