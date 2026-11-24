//! The markdown front-end of `question add` (TCK-vhsa, SPEC §4.3 "Input"):
//! a hand-rolled line scanner that lowers a heredoc to the same
//! [`QuestionInput`] the JSONL front-end deserializes, plus the physical
//! line of every construct ([`InputLines`]) so the shared
//! [`super::question_from_input`] reports `line N: …` exactly.
//!
//! - `# text` is a question; the lines up to the next `#`/`##` are its
//!   context. `## title` is an option; the lines up to the next `#`/`##`
//!   are its detail. `###` and deeper are content.
//! - CommonMark block rules honoured: fenced code (``` or ~~~, ≤3 spaces
//!   of indent, a closing fence of the same char at least as long; inside,
//!   everything is content) and ATX headings (≤3 spaces of indent, `#`/`##`
//!   then a space, a tab or the end of the line; an optional closing `#`
//!   sequence is stripped). An unclosed fence is an error — per CommonMark
//!   it would swallow the rest of the batch silently.
//! - A trailing ` (recommended)` on a `##` line (ASCII case-insensitive)
//!   sets the flag; `\(recommended)` keeps the literal text.
//! - Optional front matter (`---` … `---` as the first non-blank lines) sets
//!   `default`, `blocking` and `multiple` — for a call with exactly one `#`.
//!
//! Multi-line code spans and HTML blocks are not tracked (documented).

use serde::Deserialize;

use super::{batch_line_error, InputLines, ParsedQuestion, QuestionInput, SuggestionInput};
use crate::error::TicketError;

/// The parse result: the questions in order and the markdown-only
/// advisory lines (each `warning: line N: …`).
#[derive(Debug, Default)]
pub(crate) struct ParsedMarkdown {
    pub questions: Vec<ParsedQuestion>,
    pub warnings: Vec<String>,
}

/// The front-matter keys (unknown keys are refused).
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FrontMatter {
    #[serde(default)]
    default: Option<i64>,
    #[serde(default)]
    blocking: Option<bool>,
    #[serde(default)]
    multiple: Option<bool>,
}

const FRONT_MATTER_KEYS: [&str; 3] = ["default", "blocking", "multiple"];

/// An open code fence: its char, its length, and its physical line.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Fence {
    ch: char,
    len: usize,
    line: usize,
}

/// Leading spaces (tabs end the run) when there are at most 3, else `None`.
fn small_indent(line: &str) -> Option<&str> {
    let spaces = line.len() - line.trim_start_matches(' ').len();
    (spaces <= 3).then(|| &line[spaces..])
}

/// `line` opens a fenced code block.
pub(crate) fn fence_open(line: &str, number: usize) -> Option<Fence> {
    let rest = small_indent(line)?;
    let ch = rest.chars().next().filter(|ch| *ch == '`' || *ch == '~')?;
    let len = rest.len() - rest.trim_start_matches(ch).len();
    if len < 3 {
        return None;
    }
    if ch == '`' && rest[len..].contains('`') {
        return None;
    }
    Some(Fence {
        ch,
        len,
        line: number,
    })
}

/// `line` closes `fence`.
pub(crate) fn fence_closes(fence: &Fence, line: &str) -> bool {
    let Some(rest) = small_indent(line) else {
        return false;
    };
    let len = rest.len() - rest.trim_start_matches(fence.ch).len();
    len >= fence.len && rest[len..].trim().is_empty()
}

/// An ATX heading of level 1 or 2: `(level, text)` with the closing `#`
/// sequence stripped and the text trimmed.
pub(crate) fn atx_heading(line: &str) -> Option<(usize, &str)> {
    let rest = small_indent(line)?;
    let level = rest.len() - rest.trim_start_matches('#').len();
    if !(1..=2).contains(&level) {
        return None;
    }
    let after = &rest[level..];
    if !(after.is_empty() || after.starts_with(' ') || after.starts_with('\t')) {
        return None;
    }
    let text = after.trim_matches([' ', '\t']);
    // The optional closing sequence: a run of `#` that is the whole text or
    // follows a space/tab.
    let stripped = text.trim_end_matches('#');
    let text = if stripped.is_empty() {
        stripped
    } else if stripped.ends_with([' ', '\t']) {
        stripped.trim_end_matches([' ', '\t'])
    } else {
        text
    };
    Some((level, text))
}

/// A `---` line (thematic break / front-matter delimiter).
fn is_dashes(line: &str) -> bool {
    line.trim_end() == "---"
}

/// Strip a trailing `suffix` (ASCII case-insensitive) preceded by
/// whitespace, or that is the whole text. Returns the rest, trimmed.
fn strip_suffix_marker<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    if text.len() < suffix.len() || !text.is_char_boundary(text.len() - suffix.len()) {
        return None;
    }
    let (head, tail) = text.split_at(text.len() - suffix.len());
    if !tail.eq_ignore_ascii_case(suffix) {
        return None;
    }
    (head.is_empty() || head.ends_with([' ', '\t'])).then(|| head.trim_end())
}

/// A body being collected (a context or a detail): its lines.
#[derive(Debug, Default)]
struct Body {
    lines: Vec<String>,
    /// The physical line of the first non-blank line.
    first: Option<usize>,
}

impl Body {
    fn push(&mut self, line: &str, number: usize) {
        if self.first.is_none() && !line.trim().is_empty() {
            self.first = Some(number);
        }
        self.lines.push(line.to_string());
    }

    fn text(&self) -> Option<String> {
        (!self.lines.is_empty()).then(|| self.lines.join("\n"))
    }
}

/// One option while it is collected.
#[derive(Debug)]
struct OptionDraft {
    title: String,
    recommended: bool,
    line: usize,
    detail: Body,
}

/// One question while it is collected.
#[derive(Debug)]
struct QuestionDraft {
    text: String,
    line: usize,
    context: Body,
    options: Vec<OptionDraft>,
}

impl QuestionDraft {
    /// The body new content lines belong to.
    fn body(&mut self) -> &mut Body {
        match self.options.last_mut() {
            Some(option) => &mut option.detail,
            None => &mut self.context,
        }
    }
}

/// Parse a markdown batch (BOM stripped, CRLF normalized by the caller).
pub(crate) fn parse(text: &str) -> Result<ParsedMarkdown, TicketError> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    let mut warnings = Vec::new();
    let mut index = 0;
    while index < lines.len() && lines[index].trim().is_empty() {
        index += 1;
    }
    // --- front matter -------------------------------------------------------
    let mut front: Option<(usize, FrontMatter, Option<usize>, Option<usize>)> = None;
    if index < lines.len() && is_dashes(lines[index]) {
        let open = index + 1;
        let close = (index + 1..lines.len())
            .find(|&at| is_dashes(lines[at]))
            .ok_or_else(|| batch_line_error(open, "front matter is never closed"))?;
        let yaml_lines = &lines[index + 1..close];
        let matter = parse_front_matter(yaml_lines, open)?;
        let key_line = |key: &str| {
            yaml_lines
                .iter()
                .position(|line| {
                    line.trim_start()
                        .strip_prefix(key)
                        .is_some_and(|rest| rest.trim_start().starts_with(':'))
                })
                .map(|at| open + 1 + at)
        };
        front = Some((open, matter, key_line("default"), key_line("multiple")));
        index = close + 1;
    }
    // --- questions ----------------------------------------------------------
    let mut drafts: Vec<QuestionDraft> = Vec::new();
    let mut fence: Option<Fence> = None;
    for (at, line) in lines.iter().enumerate().skip(index) {
        let number = at + 1;
        if let Some(open) = fence {
            if fence_closes(&open, line) {
                fence = None;
            }
            push_content(&mut drafts, line, number)?;
            continue;
        }
        if let Some(open) = fence_open(line, number) {
            fence = Some(open);
            push_content(&mut drafts, line, number)?;
            continue;
        }
        match atx_heading(line) {
            Some((1, title)) => {
                if title.is_empty() {
                    return Err(batch_line_error(number, "question must be non-empty"));
                }
                if strip_suffix_marker(title, "(recommended)").is_some() {
                    warnings.push(format!(
                        "warning: line {number}: \"(recommended)\" marks an option (a `## ` line), \
                         not a question — the text is kept as written"
                    ));
                }
                drafts.push(QuestionDraft {
                    text: title.to_string(),
                    line: number,
                    context: Body::default(),
                    options: Vec::new(),
                });
            }
            Some((_, title)) => {
                let Some(question) = drafts.last_mut() else {
                    return Err(before_first_question(number));
                };
                let (title, recommended) = option_title(title);
                if title.is_empty() {
                    return Err(batch_line_error(number, "option title must be non-empty"));
                }
                if strip_suffix_marker(&title, "(default)").is_some() {
                    warnings.push(format!(
                        "warning: line {number}: \"(default)\" is not a marker — use front matter \
                         \"default: N\""
                    ));
                }
                question.options.push(OptionDraft {
                    title,
                    recommended,
                    line: number,
                    detail: Body::default(),
                });
            }
            None => push_content(&mut drafts, line, number)?,
        }
    }
    if let Some(open) = fence {
        return Err(batch_line_error(
            open.line,
            "code fence opened here is never closed — everything after it would become content",
        ));
    }
    if let Some((open, _, _, _)) = &front {
        if drafts.len() >= 2 {
            let at: Vec<String> = drafts.iter().map(|draft| draft.line.to_string()).collect();
            return Err(batch_line_error(
                *open,
                &format!(
                    "front matter applies to a single question — this call has {} (lines {}); \
                     send one call per question, or drop the front matter",
                    drafts.len(),
                    at.join(", ")
                ),
            ));
        }
    }
    let questions = drafts
        .into_iter()
        .map(|draft| lower(draft, front.as_ref()))
        .collect();
    Ok(ParsedMarkdown {
        questions,
        warnings,
    })
}

/// A content line: into the current body, or (outside any question) an
/// error unless blank.
fn push_content(
    drafts: &mut [QuestionDraft],
    line: &str,
    number: usize,
) -> Result<(), TicketError> {
    match drafts.last_mut() {
        Some(question) => {
            question.body().push(line, number);
            Ok(())
        }
        None if line.trim().is_empty() => Ok(()),
        None => Err(before_first_question(number)),
    }
}

fn before_first_question(number: usize) -> TicketError {
    batch_line_error(number, "text before the first \"# \" question")
}

/// A `##` title: the `(recommended)` suffix → the flag; `\(recommended)`
/// → the literal text, no flag.
fn option_title(title: &str) -> (String, bool) {
    if let Some(head) = strip_suffix_marker(title, "\\(recommended)") {
        let literal = &title[title.len() - "(recommended)".len()..];
        let joined = if head.is_empty() {
            literal.to_string()
        } else {
            format!("{} {literal}", head)
        };
        return (joined, false);
    }
    match strip_suffix_marker(title, "(recommended)") {
        Some(head) => (head.to_string(), true),
        None => (title.to_string(), false),
    }
}

/// Parse the front matter's YAML (`yaml_lines` sit right after the
/// opening `---` at physical line `open`).
fn parse_front_matter(yaml_lines: &[&str], open: usize) -> Result<FrontMatter, TicketError> {
    let yaml = yaml_lines.join("\n");
    if yaml.trim().is_empty() {
        return Ok(FrontMatter::default());
    }
    let value: serde_yaml::Value = serde_yaml::from_str(&yaml).map_err(|err| {
        let line = err
            .location()
            .map(|loc| open + loc.line().clamp(1, yaml_lines.len()))
            .unwrap_or(open);
        let message = err.to_string();
        let message = message
            .split_once(" at line ")
            .map(|(head, _)| head.to_string())
            .unwrap_or(message);
        batch_line_error(line, &format!("front matter: {message}"))
    })?;
    let mapping = match &value {
        serde_yaml::Value::Mapping(mapping) => mapping,
        serde_yaml::Value::Null => return Ok(FrontMatter::default()),
        _ => {
            return Err(batch_line_error(
                open,
                "front matter must be `key: value` lines (default, blocking, multiple)",
            ))
        }
    };
    for key in mapping.keys() {
        let name = match key {
            serde_yaml::Value::String(name) => name.clone(),
            other => serde_yaml::to_string(other)
                .unwrap_or_default()
                .trim()
                .to_string(),
        };
        if !FRONT_MATTER_KEYS.contains(&name.as_str()) {
            let line = yaml_lines
                .iter()
                .position(|line| line.trim_start().starts_with(name.as_str()))
                .map(|at| open + 1 + at)
                .unwrap_or(open);
            return Err(batch_line_error(
                line,
                &format!(
                    "unknown front matter key {name:?} — the keys are default, blocking and \
                     multiple"
                ),
            ));
        }
    }
    serde_yaml::from_value(value)
        .map_err(|err| batch_line_error(open, &format!("front matter: {err}")))
}

/// A finished draft → the shared input plus its physical lines.
fn lower(
    draft: QuestionDraft,
    front: Option<&(usize, FrontMatter, Option<usize>, Option<usize>)>,
) -> ParsedQuestion {
    let (default, blocking, multiple, default_line, multiple_line) = match front {
        Some((open, matter, default_line, multiple_line)) => (
            matter.default,
            matter.blocking.unwrap_or(false),
            matter.multiple.unwrap_or(false),
            default_line.unwrap_or(*open),
            multiple_line.unwrap_or(*open),
        ),
        None => (None, false, false, draft.line, draft.line),
    };
    let lines = InputLines {
        question: draft.line,
        context: draft.context.first.unwrap_or(draft.line),
        default: default_line,
        multiple: multiple_line,
        recommended: draft
            .options
            .iter()
            .filter(|option| option.recommended)
            .map(|option| option.line)
            .collect(),
        suggestions: draft.options.iter().map(|option| option.line).collect(),
        details: draft
            .options
            .iter()
            .map(|option| option.detail.first.unwrap_or(option.line))
            .collect(),
        one_line: false,
    };
    let input = QuestionInput {
        question: draft.text,
        context: draft.context.text(),
        suggestions: draft
            .options
            .into_iter()
            .map(|option| SuggestionInput {
                text: option.title,
                detail: option.detail.text(),
                recommended: option.recommended,
            })
            .collect(),
        default,
        blocking,
        multiple,
    };
    ParsedQuestion { input, lines }
}

/// Setext underlines in a body (0-based line offsets): a `===` line, or a
/// `---` line directly under a paragraph line, outside fences — markdown
/// renders the line above as a heading, which is rarely meant.
pub(crate) fn setext_offsets(text: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut fence: Option<Fence> = None;
    let mut previous_paragraph = false;
    for (offset, line) in text.split('\n').enumerate() {
        if let Some(open) = fence {
            if fence_closes(&open, line) {
                fence = None;
            }
            previous_paragraph = false;
            continue;
        }
        if let Some(open) = fence_open(line, offset) {
            fence = Some(open);
            previous_paragraph = false;
            continue;
        }
        let underline = small_indent(line).map(str::trim_end).unwrap_or("");
        let equals = !underline.is_empty() && underline.chars().all(|ch| ch == '=');
        let dashes = underline.len() >= 2 && underline.chars().all(|ch| ch == '-');
        if previous_paragraph && (equals || dashes) {
            found.push(offset);
            previous_paragraph = false;
            continue;
        }
        let trimmed = line.trim();
        previous_paragraph = !trimmed.is_empty()
            && small_indent(line).is_some()
            && !trimmed.starts_with('#')
            && !trimmed.starts_with('>')
            && !trimmed.starts_with("- ")
            && !trimmed.starts_with("* ")
            && !trimmed.starts_with('|');
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &str) -> ParsedMarkdown {
        parse(text).expect("valid markdown")
    }

    fn err(text: &str) -> String {
        parse(text).expect_err("refused").message
    }

    #[test]
    fn the_heredoc_example_lowers() {
        let parsed = ok("---\ndefault: 1\nblocking: true\n---\n# One-line question\n\nWhy.\n\n## Option title (recommended)\nFree markdown.\n");
        assert_eq!(parsed.questions.len(), 1);
        let q = &parsed.questions[0];
        assert_eq!(q.input.question, "One-line question");
        assert_eq!(q.input.context.as_deref(), Some("\nWhy.\n"));
        assert_eq!(q.input.suggestions[0].text, "Option title");
        assert!(q.input.suggestions[0].recommended);
        assert_eq!(
            q.input.suggestions[0].detail.as_deref(),
            Some("Free markdown.")
        );
        assert_eq!(q.input.default, Some(1));
        assert!(q.input.blocking && !q.input.multiple);
        assert_eq!(q.lines.question, 5);
        assert_eq!(q.lines.context, 7);
        assert_eq!(q.lines.default, 2);
        assert_eq!(q.lines.suggestions, vec![9]);
        assert_eq!(q.lines.details, vec![10]);
    }

    #[test]
    fn fences_hold_everything() {
        for fence in ["```", "~~~", "````", "  ```sh"] {
            let close = fence.trim().trim_end_matches("sh");
            let text = format!(
                "# Q\n{fence}\n## not an option\n# nor a question\n---\n![](x.png)\n{close}\n## Real\n"
            );
            let parsed = ok(&text);
            let q = &parsed.questions[0];
            assert_eq!(q.input.suggestions.len(), 1, "{fence}");
            assert_eq!(q.input.suggestions[0].text, "Real");
            assert!(q
                .input
                .context
                .as_deref()
                .unwrap()
                .contains("## not an option"));
        }
        // A shorter or different closing fence does not close.
        let parsed = ok("# Q\n````\n```\n~~~~\n## in\n````\n## out\n");
        assert_eq!(parsed.questions[0].input.suggestions[0].text, "out");
        // A backtick info string with a backtick is no fence.
        let parsed = ok("# Q\n``` a`b\n## out\n");
        assert_eq!(parsed.questions[0].input.suggestions[0].text, "out");
        // Four spaces of indent: no fence (indented code), no heading.
        let parsed = ok("# Q\n    ```\n    # x\n## out\n");
        assert_eq!(parsed.questions[0].input.suggestions[0].text, "out");
        // A closer with trailing text does not close.
        assert_eq!(
            err("# Q\n\n```\n``` nope\n## x\n"),
            "line 3: code fence opened here is never closed — everything after it would become content"
        );
    }

    #[test]
    fn atx_edge_cases() {
        let parsed = ok("# Q #\n#tag is content\n   ## Opt ##\n### deeper\n##\tTabbed\n");
        let q = &parsed.questions[0];
        assert_eq!(q.input.question, "Q");
        assert_eq!(q.input.context.as_deref(), Some("#tag is content"));
        assert_eq!(q.input.suggestions[0].text, "Opt");
        assert_eq!(q.input.suggestions[0].detail.as_deref(), Some("### deeper"));
        assert_eq!(q.input.suggestions[1].text, "Tabbed");
        assert_eq!(ok("# C# or F#\n").questions[0].input.question, "C# or F#");
        assert_eq!(err("\n#\n"), "line 2: question must be non-empty");
        assert_eq!(
            err("# Q\n## ##\n"),
            "line 2: option title must be non-empty"
        );
        assert_eq!(
            err("\nhello\n# Q\n"),
            "line 2: text before the first \"# \" question"
        );
        assert_eq!(
            err("## Opt\n"),
            "line 1: text before the first \"# \" question"
        );
    }

    #[test]
    fn recommended_suffix_and_escape() {
        let parsed = ok("# Q\n## A (Recommended)\n## B \\(recommended)\n## C(recommended)\n");
        let s = &parsed.questions[0].input.suggestions;
        assert_eq!((s[0].text.as_str(), s[0].recommended), ("A", true));
        assert_eq!(
            (s[1].text.as_str(), s[1].recommended),
            ("B (recommended)", false)
        );
        assert_eq!(
            (s[2].text.as_str(), s[2].recommended),
            ("C(recommended)", false)
        );
        assert_eq!(parsed.questions[0].lines.recommended, vec![2]);
        let parsed = ok("# Q (recommended)\n## A (default)\n");
        assert_eq!(parsed.warnings.len(), 2, "{:?}", parsed.warnings);
        assert_eq!(parsed.questions[0].input.suggestions[0].text, "A (default)");
    }

    #[test]
    fn front_matter_rules() {
        assert_eq!(
            err("---\ndefault: 1\n# Q\n"),
            "line 1: front matter is never closed"
        );
        assert!(err("\n---\nbogus: 1\n---\n# Q\n").starts_with(
            "line 3: unknown front matter key \"bogus\" — the keys are default, blocking and multiple"
        ));
        assert_eq!(
            err("---\nblocking: true\n---\n# A\n# B\n\n# C\n"),
            "line 1: front matter applies to a single question — this call has 3 (lines 4, 5, 7); \
             send one call per question, or drop the front matter"
        );
        assert!(err("---\ndefault: [\n---\n# Q\n").starts_with("line "));
        let parsed = ok("---\nmultiple: true\n---\n# Q\n## a\n## b\n");
        assert!(parsed.questions[0].input.multiple);
        assert_eq!(parsed.questions[0].lines.multiple, 2);
        let parsed = ok("---\n---\n# Q\n");
        assert!(!parsed.questions[0].input.blocking);
    }

    #[test]
    fn several_questions_in_order() {
        let parsed = ok("# One\n## a\n# Two\nctx\n# Three\n");
        let texts: Vec<&str> = parsed
            .questions
            .iter()
            .map(|q| q.input.question.as_str())
            .collect();
        assert_eq!(texts, ["One", "Two", "Three"]);
        assert_eq!(parsed.questions[1].lines.context, 4);
    }

    #[test]
    fn setext_underlines() {
        assert_eq!(setext_offsets("Title\n===\n\ntext\n---\n"), vec![1, 4]);
        assert_eq!(
            setext_offsets("```\nTitle\n===\n```\n\n---\n"),
            Vec::<usize>::new()
        );
        assert_eq!(setext_offsets("- item\n---\n"), Vec::<usize>::new());
    }
}
