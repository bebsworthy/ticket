//! `desc|spec patch` (TCK-0acv): change part of a document. The input is
//! search/replace blocks or a unified diff; both parse into the same
//! [`Edit`]s, which [`Patch::apply`] runs in order on the document. Pure
//! text in, text out: the caller supplies the transaction.

use serde_json::json;

use crate::error::{ErrorKind, TicketError};
use crate::render::target_doc_name;
use crate::store::ContentTarget;

/// The block form, as the refusals show it.
const BLOCK_FORM: &str = "<<<<<<< SEARCH\ntext as it is now\n=======\nnew text\n>>>>>>> REPLACE";

/// The shortest marker. A block may use longer ones, so that its text can
/// hold marker lines.
const MIN_MARKER: usize = 7;

/// How many of the lines a SEARCH matches at an error names.
const MAX_LINES_NAMED: usize = 5;

/// A document line scoring at least this (Sørensen-Dice) is named as close
/// to a SEARCH line that is nowhere in the document.
const CLOSE: f64 = 0.6;

/// One exact-match replacement, as lines without their line breaks.
#[derive(Debug, PartialEq, Eq)]
struct Edit {
    search: Vec<String>,
    /// No line at all deletes; one empty line is a blank line.
    replace: Vec<String>,
    /// SEARCH must cover whole lines (a diff hunk).
    whole_lines: bool,
}

/// A parsed patch: at least one edit.
#[derive(Debug, PartialEq, Eq)]
pub struct Patch {
    /// What one edit is called in errors: `block` or `hunk`.
    unit: &'static str,
    edits: Vec<Edit>,
}

fn invalid(message: String) -> TicketError {
    TicketError::new(ErrorKind::Invalid, message)
}

/// Parse `text` (canonicalized: LF line breaks). The first line that is not
/// blank picks the form.
pub fn parse(text: &str) -> Result<Patch, TicketError> {
    let lines: Vec<&str> = text.lines().collect();
    let first = lines.iter().find(|line| !line.trim().is_empty());
    let (unit, edits) = match first {
        Some(line) if marker(line, '<', " SEARCH").is_some() => ("block", parse_blocks(&lines)?),
        Some(line)
            if ["---", "diff --git ", "@@"]
                .iter()
                .any(|p| line.starts_with(p)) =>
        {
            ("hunk", parse_diff(&lines)?)
        }
        _ => {
            let got = match first {
                None => "empty input on stdin".to_string(),
                Some(line) => format!("not a patch: the first line is `{}`", clip(line)),
            };
            return Err(invalid(format!(
                "{got} — send search/replace blocks (or a unified diff):\n\n{BLOCK_FORM}"
            )));
        }
    };
    for (at, edit) in edits.iter().enumerate() {
        if edit.search.iter().all(String::is_empty) && edit.search.len() < 2 {
            let n = at + 1;
            return Err(invalid(match unit {
                "hunk" => format!(
                    "hunk {n} has no context or deleted line to find — add the line before or \
                     after the new text as context"
                ),
                _ => format!(
                    "block {n} has an empty SEARCH — put the text to replace there (to add \
                     text, SEARCH the line next to it and repeat that line in REPLACE)"
                ),
            }));
        }
    }
    Ok(Patch { unit, edits })
}

/// The length of a marker line (`<<<<<<< SEARCH`, `=======`,
/// `>>>>>>> REPLACE`; trailing blanks ignored), `None` for any other line.
fn marker(line: &str, ch: char, word: &str) -> Option<usize> {
    let rest = line.trim_start_matches(ch);
    let len = line.len() - rest.len();
    (len >= MIN_MARKER && rest.trim_end() == word).then_some(len)
}

fn parse_blocks(lines: &[&str]) -> Result<Vec<Edit>, TicketError> {
    let mut edits = Vec::new();
    let mut rest = lines.iter().enumerate();
    while let Some((at, line)) = rest.next() {
        if line.trim().is_empty() {
            continue;
        }
        let n = edits.len() + 1;
        let open_line = at + 1;
        let Some(len) = marker(line, '<', " SEARCH") else {
            return Err(invalid(format!(
                "line {open_line}: `{}` is outside a block — a block starts with \
                 `<<<<<<< SEARCH`; when the text itself has a marker line, lengthen the three \
                 markers around it",
                clip(line)
            )));
        };
        let mut edit = Edit {
            search: Vec::new(),
            replace: Vec::new(),
            whole_lines: false,
        };
        let mut in_replace = false;
        let mut closed = false;
        for (at, line) in rest.by_ref() {
            let same = |ch, word| marker(line, ch, word) == Some(len);
            let separator = same('=', "");
            let close = same('>', " REPLACE");
            if separator && !in_replace {
                in_replace = true;
            } else if close && in_replace {
                closed = true;
                break;
            } else if separator || close || same('<', " SEARCH") {
                return Err(invalid(format!(
                    "line {}: a second `{}` in block {n} (line {open_line}) — close the block \
                     first; when the line is part of the text, lengthen the three markers \
                     around it (`{} SEARCH`, `{}`, `{} REPLACE`)",
                    at + 1,
                    line.trim_end(),
                    "<".repeat(len + 1),
                    "=".repeat(len + 1),
                    ">".repeat(len + 1),
                )));
            } else if in_replace {
                edit.replace.push(line.to_string());
            } else {
                edit.search.push(line.to_string());
            }
        }
        if !closed {
            let missing = if in_replace {
                format!("{} REPLACE", ">".repeat(len))
            } else {
                "=".repeat(len)
            };
            return Err(invalid(format!(
                "block {n} (line {open_line}) has no `{missing}` line"
            )));
        }
        edits.push(edit);
    }
    Ok(edits)
}

/// The lines git writes above a hunk, the file names aside.
const DIFF_EXTRA: [&str; 8] = [
    "index ",
    "old mode ",
    "new mode ",
    "new file mode ",
    "deleted file mode ",
    "similarity index ",
    "rename from ",
    "rename to ",
];

/// Every hunk as an edit. Line numbers are ignored, the text decides.
fn parse_diff(lines: &[&str]) -> Result<Vec<Edit>, TicketError> {
    let two_files = |at: usize| {
        invalid(format!(
            "line {}: the diff names a second file — a patch changes one document",
            at + 1
        ))
    };
    let mut edits: Vec<Edit> = Vec::new();
    // Empty lines seen in the hunk: empty context whose space was lost, or
    // the end of the hunk (dropped).
    let mut blanks = 0;
    let (mut git_header, mut old_name) = (false, false);
    for (at, line) in lines.iter().enumerate() {
        if line.starts_with("@@") {
            blanks = 0;
            edits.push(Edit {
                search: Vec::new(),
                replace: Vec::new(),
                whole_lines: true,
            });
            continue;
        }
        let starts = |ahead: usize, prefix: &str| {
            lines
                .get(at + ahead)
                .is_some_and(|line| line.starts_with(prefix))
        };
        let Some(edit) = edits.last_mut() else {
            if line.starts_with("diff --git ") {
                if git_header || old_name {
                    return Err(two_files(at));
                }
                git_header = true;
            } else if line.starts_with("--- ") {
                if old_name {
                    return Err(two_files(at));
                }
                old_name = true;
            } else if !line.trim().is_empty()
                && !line.starts_with("+++ ")
                && !DIFF_EXTRA.iter().any(|prefix| line.starts_with(prefix))
            {
                return Err(invalid(format!(
                    "line {}: `{}` is outside a hunk — a hunk starts with `@@`",
                    at + 1,
                    clip(line)
                )));
            }
            continue;
        };
        // A deleted `-- x` looks like a file header; only the whole header
        // of a second file is one.
        if line.starts_with("diff --git ")
            || (starts(0, "--- ") && starts(1, "+++ ") && starts(2, "@@"))
        {
            return Err(two_files(at));
        }
        if line.is_empty() {
            blanks += 1;
            continue;
        }
        if line.starts_with('\\') {
            continue;
        }
        for _ in 0..std::mem::take(&mut blanks) {
            edit.search.push(String::new());
            edit.replace.push(String::new());
        }
        let (kind, content) = line.split_at(line.chars().next().map_or(0, char::len_utf8));
        match kind {
            " " => {
                edit.search.push(content.to_string());
                edit.replace.push(content.to_string());
            }
            "-" => edit.search.push(content.to_string()),
            "+" => edit.replace.push(content.to_string()),
            _ => {
                return Err(invalid(format!(
                    "line {}: `{}` starts with none of ` `, `-` and `+` — in a hunk, an \
                     unchanged line starts with one space",
                    at + 1,
                    clip(line)
                )))
            }
        }
    }
    if edits.is_empty() {
        return Err(invalid(format!(
            "the diff has no hunk (`@@` line) — send one, or search/replace blocks:\n\n\
             {BLOCK_FORM}"
        )));
    }
    Ok(edits)
}

impl Patch {
    /// `doc` with every edit applied, in order, each on the result of the
    /// one before. A SEARCH that does not match exactly one place is an
    /// error: all edits apply, or none. The result is not canonicalized.
    pub fn apply(&self, doc: &str, target: ContentTarget) -> Result<String, TicketError> {
        let mut text = doc.to_string();
        for (index, edit) in self.edits.iter().enumerate() {
            let search = edit.search.join("\n");
            let places = edit.places(&text, &search);
            let [start] = places[..] else {
                return Err(self.miss(index, &text, &places, target));
            };
            let mut end = start + search.len();
            // Deleted whole lines go with their line break.
            if edit.replace.is_empty()
                && at_line_start(&text, start)
                && text[end..].starts_with('\n')
            {
                end += 1;
            }
            text.replace_range(start..end, &edit.replace.join("\n"));
        }
        Ok(text)
    }

    fn miss(
        &self,
        index: usize,
        text: &str,
        places: &[usize],
        target: ContentTarget,
    ) -> TicketError {
        let (unit, n, total) = (self.unit, index + 1, self.edits.len());
        let doc = target_doc_name(target);
        let applied = if index > 0 {
            format!(", with the {unit}s before it applied")
        } else {
            String::new()
        };
        let why = if places.is_empty() {
            let hint = self.edits[index].closest(text).unwrap_or_default();
            format!("matches no place in the {doc}{applied}{hint}; it must match byte for byte")
        } else {
            let lines: Vec<String> = places
                .iter()
                .take(MAX_LINES_NAMED)
                .map(|at| line_number(text, *at).to_string())
                .collect();
            let more = if places.len() > MAX_LINES_NAMED {
                ", …"
            } else {
                ""
            };
            format!(
                "matches {} places in the {doc}{applied} (lines {}{more}); add the text around \
                 it until it matches one",
                places.len(),
                lines.join(", ")
            )
        };
        invalid(format!("{unit} {n} of {total} {why} — nothing was written")).with_details(json!({
            "target": target.as_str(),
            "op": "patch",
            "edit": n,
            "edits": total,
            "matches": places.len(),
        }))
    }
}

impl Edit {
    /// The byte offsets in `text` where `search` (the joined SEARCH lines)
    /// matches, overlapping matches included. An edge of the match that is
    /// a whole line, or an empty SEARCH line, must be a line edge there.
    fn places(&self, text: &str, search: &str) -> Vec<usize> {
        let blank = |line: Option<&String>| line.is_some_and(String::is_empty);
        let from_line_start = self.whole_lines || blank(self.search.first());
        let to_line_end = self.whole_lines || blank(self.search.last());
        let mut places = Vec::new();
        let mut from = 0;
        while let Some(found) = text[from..].find(search) {
            let start = from + found;
            let tail = &text[start + search.len()..];
            if (!from_line_start || at_line_start(text, start))
                && (!to_line_end || tail.is_empty() || tail.starts_with('\n'))
            {
                places.push(start);
            }
            let Some(step) = text[start..].chars().next() else {
                break;
            };
            from = start + step.len_utf8();
        }
        places
    }

    /// Why nothing matched, as far as one look at each line tells.
    fn closest(&self, text: &str) -> Option<String> {
        let wanted = self
            .search
            .iter()
            .find(|line| !line.trim().is_empty() && !text.contains(line.as_str()));
        let Some(wanted) = wanted else {
            return (self.search.len() > 1)
                .then(|| " (each line is there, but not together as written)".to_string());
        };
        let close = text
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
            .map(|(at, line)| (at, line, strsim::sorensen_dice(wanted, line)))
            .max_by(|a, b| a.2.total_cmp(&b.2))
            .filter(|(_, _, score)| *score >= CLOSE)
            .map(|(at, line, _)| format!("; line {} is close: `{}`", at + 1, clip(line)))
            .unwrap_or_default();
        Some(format!(" (`{}` is not there{close})", clip(wanted)))
    }
}

fn at_line_start(text: &str, at: usize) -> bool {
    at == 0 || text[..at].ends_with('\n')
}

/// The 1-based line of byte offset `at`.
fn line_number(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count() + 1
}

/// A line as errors quote it.
fn clip(line: &str) -> String {
    const WIDTH: usize = 80;
    let mut chars = line.chars();
    let head: String = chars.by_ref().take(WIDTH).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hashes::canonicalize_document;
    use crate::test_rng::{Rng, ITERATIONS};

    /// What the command does with `input` on `doc`.
    fn run(doc: &str, input: &str) -> Result<String, TicketError> {
        let next = parse(&canonicalize_document(input))?.apply(doc, ContentTarget::Spec)?;
        Ok(canonicalize_document(&next))
    }

    fn ok(doc: &str, input: &str) -> String {
        run(doc, input).unwrap_or_else(|err| panic!("{input}\n{}", err.message))
    }

    fn refused(doc: &str, input: &str) -> TicketError {
        match run(doc, input) {
            Ok(next) => panic!("applied: {next:?}\n{input}"),
            Err(err) => {
                assert_eq!(err.kind, ErrorKind::Invalid);
                err
            }
        }
    }

    fn block(search: &str, replace: &str) -> String {
        format!("<<<<<<< SEARCH\n{search}=======\n{replace}>>>>>>> REPLACE\n")
    }

    // --- blocks ---------------------------------------------------------------

    #[test]
    fn a_block_replaces_lines_or_part_of_a_line() {
        let doc = "# Plan\n\nThe cat sat.\n\n- one\n- two\n";
        assert_eq!(
            ok(doc, &block("- one\n- two\n", "- uno\n- dos\n- tres\n")),
            "# Plan\n\nThe cat sat.\n\n- uno\n- dos\n- tres\n"
        );
        assert_eq!(
            ok(doc, &block("cat\n", "dog\n")),
            "# Plan\n\nThe dog sat.\n\n- one\n- two\n"
        );
        // From inside one line to inside another.
        assert_eq!(
            ok(doc, &block("sat.\n\n- o\n", "ran.\n- O\n")),
            "# Plan\n\nThe cat ran.\n- One\n- two\n"
        );
    }

    #[test]
    fn an_empty_replace_deletes_and_whole_lines_take_their_line_break() {
        let doc = "- one\n- two\n- three\n";
        assert_eq!(ok(doc, &block("- two\n", "")), "- one\n- three\n");
        assert_eq!(ok(doc, &block("- three\n", "")), "- one\n- two\n");
        assert_eq!(ok(doc, &block("- one\n", "")), "- two\n- three\n");
        assert_eq!(
            ok(
                doc,
                &block(
                    " two
", ""
                )
            ),
            "- one\n-\n- three\n"
        );
        // One blank line is a blank line, not a deletion.
        assert_eq!(ok(doc, &block("- two\n", "\n")), "- one\n\n- three\n");
        // A paragraph with the blank line after it.
        assert_eq!(ok("a\n\nb\n\nc\n", &block("b\n\n", "")), "a\n\nc\n");
        assert_eq!(ok("a\n", &block("a\n", "")), "");
    }

    #[test]
    fn an_empty_search_is_an_error() {
        for search in ["", "\n"] {
            let err = refused("a\n\nb\n", &block(search, "x\n"));
            assert!(
                err.message.contains("block 1 has an empty SEARCH"),
                "{}",
                err.message
            );
        }
    }

    /// A blank SEARCH line is a blank line: the match never ends between two
    /// lines that only touch, which would glue the second to the new text.
    #[test]
    fn a_blank_search_line_matches_blank_lines_only() {
        refused("para\nnext\n", &block("para\n\n", "x\n"));
        refused("prev\npara\n", &block("\npara\n", "x\n"));
        assert_eq!(ok("a\n\nb\n\nc\n", &block("\nb\n\n", "B\n")), "a\nB\nc\n");
        // After the last line it is the end of the document.
        assert_eq!(ok("a\nb\n", &block("b\n\n", "c\n")), "a\nc\n");
    }

    #[test]
    fn several_matches_are_refused_and_name_their_lines() {
        let err = refused("x\na x\nb\nx\n", &block("x\n", "y\n"));
        assert!(
            err.message
                .contains("block 1 of 1 matches 3 places in the spec (lines 1, 2, 4)"),
            "{}",
            err.message
        );
        assert_eq!(
            err.details,
            json!({"target": "spec", "op": "patch", "edit": 1, "edits": 1, "matches": 3})
        );
        // Overlapping places are two places.
        assert_eq!(
            refused("aaa\n", &block("aa\n", "b\n")).details["matches"],
            2
        );
        let err = refused(&"x\n".repeat(9), &block("x\n", "y\n"));
        assert!(
            err.message.contains("(lines 1, 2, 3, 4, 5, …)"),
            "{}",
            err.message
        );
    }

    #[test]
    fn no_match_is_refused_with_the_closest_line() {
        let doc = "# Plan\n\nThe server is a per-user agent.\nTail.\n";
        let err = refused(doc, &block("The server is a per user agent.\n", "x\n"));
        assert_eq!(
            err.message,
            "block 1 of 1 matches no place in the spec (`The server is a per user agent.` is \
             not there; line 3 is close: `The server is a per-user agent.`); it must match byte \
             for byte — nothing was written"
        );
        assert_eq!(err.details["matches"], 0);
        // Bytes decide: case, trailing blanks, Unicode forms.
        for search in ["tail.\n", "Tail. \n", "Ta\u{0131}l.\n"] {
            refused(doc, &block(search, "x\n"));
        }
        let err = refused(doc, &block("# Plan\nTail.\n", "x\n"));
        assert!(
            err.message.contains("not together as written"),
            "{}",
            err.message
        );
        let err = refused(doc, &block("zzz qqq\n", "x\n"));
        assert!(
            err.message.contains("(`zzz qqq` is not there);"),
            "{}",
            err.message
        );
        refused("", &block("a\n", "b\n"));
    }

    #[test]
    fn blocks_apply_in_order_each_on_the_result_before() {
        let two = |a: &str, b: &str| format!("{a}\n\n{b}");
        // The second block finds what the first one wrote.
        assert_eq!(
            ok("a\n", &two(&block("a\n", "b\nc\n"), &block("c\n", "d\n"))),
            "b\nd\n"
        );
        // Overlapping blocks: the first one took the second one's text.
        let err = refused(
            "one two three\n",
            &two(&block("one two\n", "1 2\n"), &block("two three\n", "2 3\n")),
        );
        assert!(
            err.message.starts_with(
                "block 2 of 2 matches no place in the spec, with the blocks before it applied"
            ),
            "{}",
            err.message
        );
        // The first block made the second one's text ambiguous.
        let err = refused("a\nb\n", &two(&block("a\n", "b\n"), &block("b\n", "c\n")));
        assert_eq!(err.details["matches"], 2);
        assert_eq!(err.details["edit"], 2);
    }

    #[test]
    fn crlf_bom_and_a_missing_last_line_break_do_not_matter() {
        let input = block("a\nb\n", "c\n");
        for input in [
            input.replace('\n', "\r\n"),
            format!("\u{feff}{input}"),
            format!("\n \n{input}\n\n"),
            input.trim_end().to_string(),
            input.replace("SEARCH", "SEARCH  ").replace("=\n", "= \n"),
        ] {
            assert_eq!(ok("a\nb\n", &input), "c\n", "{input:?}");
        }
    }

    #[test]
    fn longer_markers_let_the_text_hold_marker_lines() {
        let doc = "Title\n=======\n\nText\n";
        let err = refused(doc, &block("Title\n=======\n", "New\n=======\n"));
        assert!(
            err.message
                .contains("line 4: a second `=======` in block 1")
                && err
                    .message
                    .contains("`<<<<<<<< SEARCH`, `========`, `>>>>>>>> REPLACE`"),
            "{}",
            err.message
        );
        assert_eq!(
            ok(
                doc,
                "<<<<<<<< SEARCH\nTitle\n=======\n========\nNew\n=======\n>>>>>>>> REPLACE\n"
            ),
            "New\n=======\n\nText\n"
        );
        // Even a whole block as text.
        let sample = block("a\n", "b\n");
        assert_eq!(
            ok(
                "x\n",
                &format!("<<<<<<<<< SEARCH\nx\n=========\n{sample}>>>>>>>>> REPLACE\n")
            ),
            sample
        );
        // Shorter runs are text.
        assert_eq!(ok("T\n===\n", &block("T\n===\n", "U\n===\n")), "U\n===\n");
    }

    #[test]
    fn broken_blocks_are_refused() {
        for (input, why) in [
            (
                "<<<<<<< SEARCH\na\n",
                "block 1 (line 1) has no `=======` line",
            ),
            (
                "<<<<<<< SEARCH\na\n=======\nb\n",
                "has no `>>>>>>> REPLACE` line",
            ),
            (
                "<<<<<<<< SEARCH\na\n=======\nb\n>>>>>>> REPLACE",
                "has no `========` line",
            ),
            (
                "<<<<<<< SEARCH\na\n>>>>>>> REPLACE",
                "line 3: a second `>>>>>>> REPLACE`",
            ),
            (
                "<<<<<<< SEARCH\n<<<<<<< SEARCH\na",
                "line 2: a second `<<<<<<< SEARCH`",
            ),
            (
                "<<<<<<< SEARCH\na\n=======\nb\n<<<<<<< SEARCH\na",
                "line 5: a second `<<<<<<< SEARCH`",
            ),
            (
                "<<<<<<< SEARCH\na\n=======\nb\n>>>>>>> REPLACE\nstray",
                "line 6: `stray` is outside a block",
            ),
        ] {
            let err = refused("a\n", input);
            assert!(err.message.contains(why), "{}", err.message);
        }
    }

    #[test]
    fn any_other_input_is_refused_with_the_block_form() {
        for input in [
            "",
            "\n\n",
            "new text\n",
            "*** Begin Patch\n*** Update File: spec.md\n@@\n-a\n+b\n*** End Patch\n",
            "```diff\n@@\n-a\n+b\n```\n",
            "<<<<<<< HEAD\na\n=======\nb\n>>>>>>> theirs\n",
            "diff -r1.1 spec.md\n",
        ] {
            let err = refused("a\n", input);
            assert!(err.message.contains(BLOCK_FORM), "{}", err.message);
        }
        assert!(refused("a\n", "")
            .message
            .starts_with("empty input on stdin"));
    }

    // --- diffs ----------------------------------------------------------------

    #[test]
    fn a_diff_is_read_by_its_text_not_its_line_numbers() {
        let doc = "# Plan\n\n- one\n- two\n\nEnd\n";
        let hunk = " - one\n-- two\n+- deux\n+- trois\n \n";
        let want = "# Plan\n\n- one\n- deux\n- trois\n\nEnd\n";
        for head in [
            "@@ -3,3 +3,4 @@\n",
            "@@ -900,1 +7 @@ ## Section\n",
            "@@\n",
            "--- a/spec.md\n+++ b/spec.md\n@@ -1 +1 @@\n",
            "--- old.md\t2026-11-24\n+++ new.md\t2026-11-24\n@@\n",
            "diff --git a/spec.md b/spec.md\nindex 1..2 100644\n--- a/spec.md\n+++ b/spec.md\n@@\n",
        ] {
            assert_eq!(ok(doc, &format!("{head}{hunk}")), want, "{head}");
        }
        // Several hunks, and a deletion of the last line.
        assert_eq!(
            ok(
                doc,
                "@@\n # Plan\n+intro\n@@\n-End\n\\ No newline at end of file\n"
            ),
            "# Plan\nintro\n\n- one\n- two\n\n"
                .trim_end_matches('\n')
                .to_string()
                + "\n"
        );
    }

    #[test]
    fn a_hunk_matches_whole_lines_and_one_place() {
        let err = refused("a long line\n", "@@\n-long\n+short\n");
        assert!(
            err.message.starts_with("hunk 1 of 1 matches no place"),
            "{}",
            err.message
        );
        assert_eq!(
            refused("x\ny\nx\n", "@@ -3 +3 @@\n-x\n+z\n").details["matches"],
            2
        );
        // A bullet sent as context without its space is a deletion that
        // does not match.
        refused("- a\n- b\n", "@@\n- a\n-- b\n+- c\n");
    }

    #[test]
    fn empty_lines_in_a_hunk() {
        // The space of an empty context line may be lost.
        assert_eq!(ok("a\n\nb\n", "@@\n a\n\n-b\n+c\n"), "a\n\nc\n");
        // At the end of a hunk it is only a gap.
        assert_eq!(ok("a\nb\n", "@@\n-a\n+A\n\n\n@@\n-b\n+B\n\n"), "A\nB\n");
        // A deleted and an added blank line.
        assert_eq!(ok("a\n\nb\n", "@@\n a\n-\n b\n"), "a\nb\n");
        assert_eq!(ok("a\nb\n", "@@\n a\n+\n b\n"), "a\n\nb\n");
    }

    #[test]
    fn a_deleted_line_that_looks_like_a_header_is_a_deleted_line() {
        assert_eq!(ok("-- x\ny\n", "@@\n--- x\n y\n"), "y\n");
        assert_eq!(
            ok("-- x\ny\n", "--- a\n+++ b\n@@\n--- x\n+++ z\n y\n"),
            "++ z\ny\n"
        );
    }

    #[test]
    fn broken_diffs_are_refused() {
        let one = "--- a\n+++ a\n@@\n-a\n+b\n";
        let git = "diff --git a/a b/a\n--- a\n+++ a\n@@\n-a\n+b\n";
        for (input, why) in [
            (format!("{one}--- b\n+++ b\n@@\n-c\n+d\n"), "second file"),
            (format!("{git}{git}"), "second file"),
            (
                "--- a\n+++ a\n--- b\n+++ b\n@@\n-a\n".to_string(),
                "second file",
            ),
            (
                "@@\n+b\n".to_string(),
                "hunk 1 has no context or deleted line",
            ),
            (
                "@@\n-a\n+b\n@@\n".to_string(),
                "hunk 2 has no context or deleted line",
            ),
            (
                "@@\n \n+b\n".to_string(),
                "hunk 1 has no context or deleted line",
            ),
            ("--- a\n+++ a\n".to_string(), "the diff has no hunk"),
            (
                "--- a\n+++ a\n-a\n+b\n@@\n-c\n".to_string(),
                "line 3: `-a` is outside a hunk",
            ),
            (
                "---\ntitle: x\n---\n".to_string(),
                "line 1: `---` is outside a hunk",
            ),
            (
                "@@\n-a\n+b\ntext\n".to_string(),
                "line 4: `text` starts with none of",
            ),
        ] {
            let err = refused("a\n", &input);
            assert!(err.message.contains(why), "{input}\n{}", err.message);
        }
    }

    // --- properties -----------------------------------------------------------

    /// What `diff -u` makes of two documents, at any context size, gives the
    /// second one, or is refused; the same change as one block likewise.
    #[test]
    fn a_generated_diff_gives_the_new_document_or_is_refused() {
        const LINES: &[&str] = &[
            "", "- a", "+ b", "-- c", "++ d", "# H", "plain", "é 🎫", " x", "@@ y", "=======",
        ];
        let mut rng = Rng::new(0x0acf);
        let mut applied = 0;
        for at in 0..ITERATIONS / 4 {
            let mut lines: Vec<String> = (0..2 + rng.below(12))
                .map(|n| {
                    format!(
                        "{}{}",
                        rng.pick(LINES),
                        ["", " 1", " 2"][(n + rng.below(2)) % 3]
                    )
                })
                .collect();
            let old = canonicalize_document(&lines.join("\n"));
            for _ in 0..=rng.below(3) {
                let spot = rng.below(lines.len());
                match rng.below(3) {
                    0 => lines.insert(spot, rng.pick(LINES).to_string()),
                    1 if lines.len() > 1 => drop(lines.remove(spot)),
                    _ => lines[spot] = rng.pick(LINES).to_string(),
                }
            }
            let new = canonicalize_document(&lines.join("\n"));
            let diff = similar::TextDiff::from_lines(old.as_str(), new.as_str())
                .unified_diff()
                .context_radius(rng.below(4))
                .header("a", "b")
                .to_string();
            if old.is_empty() || diff.is_empty() {
                continue;
            }
            if let Ok(got) = run(&old, &diff) {
                assert_eq!(got, new, "iteration {at}\n{old}\n--\n{diff}");
                applied += 1;
            }
            let whole = format!("<<<<<<<<< SEARCH\n{old}=========\n{new}>>>>>>>>> REPLACE\n");
            assert_eq!(ok(&old, &whole), new, "iteration {at}");
        }
        assert!(applied > ITERATIONS / 8, "only {applied} diffs applied");
    }

    #[test]
    fn no_input_panics() {
        let seeds = [
            block("a\nb\n", "c\n"),
            "diff --git a/a b/a\n--- a\n+++ b\n@@ -1 +1 @@\n a\n-b\n+c\n\\ No newline\n".into(),
        ];
        let tokens = [
            "<<<<<<< SEARCH\n",
            "=======\n",
            ">>>>>>> REPLACE\n",
            "@@\n",
            "--- ",
            "+++ ",
            "\n",
            " ",
            "-",
            "+",
            "\\",
            "é",
            "a\n",
        ];
        let mut rng = Rng::new(0x0ac);
        for at in 0..ITERATIONS {
            let input = rng.mutate(&seeds[at as usize % 2], &tokens);
            let _ = run("a\nb\né\n\na b\n", &input);
        }
    }
}
