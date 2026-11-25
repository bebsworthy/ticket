//! Skeletons (TCK-e97g, SPEC §4.9): a text in which nothing is
//! written yet. A ticket's spec that is one counts as blank
//! ([`crate::model::Ticket::todo_without_spec`]), the spec part of a template
//! must be one ([`crate::templates`]), and the embedding chunker leaves out
//! what makes one (`embed::chunk`). Pure, and line by line: no parser decides
//! whether a spec was written.

use std::borrow::Cow;

/// Is nothing left of `text` without its HTML comments, heading lines,
/// thematic breaks, and empty list items and checkboxes? Blank is the
/// simplest one. A code fence is text.
pub fn is_skeleton(text: &str) -> bool {
    without_comments(text).lines().all(is_frame_line)
}

/// A line that holds no text of its own: blank, a heading, a thematic break,
/// an empty list item or checkbox.
pub(crate) fn is_frame_line(line: &str) -> bool {
    let line = line.trim_end();
    line.is_empty()
        || is_heading_line(line)
        || is_thematic_break(line.trim_start())
        || is_empty_item(line.trim_start())
}

/// Is this line an ATX heading (`#{1..6}` then whitespace or EOL; up to
/// three leading spaces, per CommonMark)? Setext headings (`===`/`---`
/// underlines) are deliberately none — they are rare in this corpus and
/// ambiguous with rules/hrules.
pub(crate) fn is_heading_line(line: &str) -> bool {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return false;
    }
    let rest = trimmed.trim_start_matches('#');
    (1..=6).contains(&(trimmed.len() - rest.len()))
        && (rest.is_empty() || rest.starts_with([' ', '\t']))
}

/// `---`, `* * *`, `___`: three or more of one character.
fn is_thematic_break(line: &str) -> bool {
    ['-', '*', '_'].into_iter().any(|mark| {
        line.chars().all(|ch| ch == mark || ch == ' ' || ch == '\t')
            && line.chars().filter(|ch| *ch == mark).count() >= 3
    })
}

/// `-`, `1.`, `- [ ]`, and one in another (`- 1. [ ]`).
fn is_empty_item(mut line: &str) -> bool {
    while let Some(rest) = after_marker(line) {
        line = rest.trim_start();
        if matches!(line, "" | "[ ]" | "[x]" | "[X]") {
            return true;
        }
    }
    false
}

/// What follows a list marker; `None` for a line without one.
fn after_marker(line: &str) -> Option<&str> {
    let rest = match line.strip_prefix(['-', '*', '+']) {
        Some(rest) => rest,
        None => {
            let rest = line.trim_start_matches(|ch: char| ch.is_ascii_digit());
            if !(1..=9).contains(&(line.len() - rest.len())) {
                return None;
            }
            rest.strip_prefix(['.', ')'])?
        }
    };
    (rest.is_empty() || rest.starts_with([' ', '\t'])).then_some(rest)
}

/// `text` without its HTML comments, as the page shows it: what is in a code
/// fence or a code span is no comment, and one that is never closed runs to
/// the end when it starts its line and is text otherwise.
pub(crate) fn without_comments(text: &str) -> Cow<'_, str> {
    const OPEN: &str = "<!--";
    if !text.contains(OPEN) {
        return Cow::Borrowed(text);
    }
    // Looked up once: each comment that is never closed would look again.
    let last_close = text.rfind("-->").unwrap_or(0);
    let mut out = String::with_capacity(text.len());
    let mut fence: Option<(char, usize)> = None;
    let mut at = 0;
    while at < text.len() {
        let end = line_end(text, at);
        let line = &text[at..end];
        if let Some(open) = fence {
            if closes_fence(line, open) {
                fence = None;
            }
        } else {
            fence = opens_fence(line);
            if fence.is_none() {
                at = copy_line(text, at, end, last_close, &mut out);
                continue;
            }
        }
        out.push_str(line);
        at = end;
    }
    Cow::Owned(out)
}

/// Copy the line `at..end` without its comments; returns where the next line
/// starts, which a comment over several lines moves.
fn copy_line(
    text: &str,
    mut at: usize,
    mut end: usize,
    last_close: usize,
    out: &mut String,
) -> usize {
    let start = at;
    while at < end {
        let line = &text[at..end];
        let Some(next) = line.find(['`', '<']) else {
            break;
        };
        out.push_str(&line[..next]);
        at += next;
        let line = &text[at..end];
        if line.starts_with('`') {
            let ticks = line.len() - line.trim_start_matches('`').len();
            let span = code_span(line, ticks).unwrap_or(ticks);
            out.push_str(&line[..span]);
            at += span;
        } else if !line.starts_with("<!--") {
            out.push('<');
            at += 1;
        // `<!-->` closes itself.
        } else if let Some(close) = (at + 2 <= last_close)
            .then(|| text[at + 2..].find("-->"))
            .flatten()
        {
            at += 2 + close + 3;
            if at > end {
                end = line_end(text, at);
            }
        } else if text[start..at].trim().is_empty() {
            return text.len();
        } else {
            out.push_str("<!--");
            at += 4;
        }
    }
    out.push_str(&text[at..end]);
    end
}

/// Where the line that holds `at` ends, its newline included.
fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |n| at + n + 1)
}

/// The length of the code span that starts `line` with `ticks` backticks, if
/// the line closes it.
fn code_span(line: &str, ticks: usize) -> Option<usize> {
    let mut at = ticks;
    while let Some(next) = line[at..].find('`') {
        at += next;
        let run = line[at..].len() - line[at..].trim_start_matches('`').len();
        at += run;
        if run == ticks {
            return Some(at);
        }
    }
    None
}

/// The character and length of the fence this line opens.
fn opens_fence(line: &str) -> Option<(char, usize)> {
    let line = line.trim_start();
    let mark = line.chars().next().filter(|ch| matches!(ch, '`' | '~'))?;
    let rest = line.trim_start_matches(mark);
    let length = line.len() - rest.len();
    (length >= 3 && !(mark == '`' && rest.contains('`'))).then_some((mark, length))
}

fn closes_fence(line: &str, (mark, length): (char, usize)) -> bool {
    let line = line.trim();
    line.len() >= length && line.chars().all(|ch| ch == mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_written_is_a_skeleton() {
        for text in [
            "",
            "  \n\t\n",
            "## Cause\n\n## Fix\n",
            "#\n######\tDeep\n   # Indented\n",
            "<!-- one -->",
            "## Cause\n\n<!-- over\n\nseveral\n## lines -->\n\n## Fix\n",
            "<!-- a --> <!-- b -->\n",
            "## Cause <!-- why -->\n<!---->\n<!-->\n",
            // Never closed: the page shows nothing of it.
            "## Cause\n<!-- forgot to close\n\nthe rest\n",
            "---\n***\n_ _ _\n- - -\n",
            "-\n*\n+\n1.\n12)\n",
            "- [ ]\n- [x]\n* [X]\n1. [ ]\n",
            "-\n  -\n      - [ ]\n- 1. [ ]\n",
            "- <!-- the first step -->\n- [ ] <!-- over\n  lines -->\n",
            "<!-- ```\nin a comment\n``` -->\n",
        ] {
            assert!(is_skeleton(text), "{text:?}");
        }
    }

    #[test]
    fn one_line_of_text_is_none() {
        for text in [
            "x",
            "## Cause\n\nIt overflows.\n",
            "<!-- a --> text",
            "text <!-- a -->",
            "<!-- a -->\ntext\n<!-- b -->\n",
            // Not at the start of its line, an open comment is text.
            "a <!-- never closed",
            "- <!-- never closed",
            "```\n```\n",
            "~~~\n<!-- in a fence -->\n~~~\n",
            "`<!-- in a span -->`",
            "- item\n",
            "- [ ] task\n",
            "- [ ]x\n",
            "[ ]\n",
            "-x\n",
            "1.x\n",
            "1234567890.\n",
            "1\n",
            "**\n",
            "**Cause**\n",
            "_\n",
            "--\n",
            "-*-\n",
            "===\n",
            "Cause\n=====\n",
            "    # indented code\n",
            "####### seven\n",
            "#tag\n",
            "| a | b |\n| --- | --- |\n",
            ">\n",
            "<br>\n",
            "![](shot.png)\n",
        ] {
            assert!(!is_skeleton(text), "{text:?}");
        }
    }

    #[test]
    fn long_texts_are_read_in_one_go() {
        // Neither deep in the stack nor again and again to the end.
        assert!(is_skeleton(&"- * ".repeat(250_000)));
        let open = "a <!-- ".repeat(250_000);
        assert_eq!(without_comments(&open), open);
    }

    #[test]
    fn comments_are_taken_out_and_the_rest_stays() {
        for (text, want) in [
            ("no comment `at` <all>\n", "no comment `at` <all>\n"),
            ("a <!-- b --> c\n", "a  c\n"),
            ("a <!-- b\nc --> d\ne\n", "a  d\ne\n"),
            ("a `<!--` b `-->` c\n", "a `<!--` b `-->` c\n"),
            ("a ``<!-- ` -->`` c <!-- d -->\n", "a ``<!-- ` -->`` c \n"),
            ("a ` <!-- b --> c\n", "a `  c\n"),
            (
                "```\n<!-- b -->\n```\n<!-- c -->\nd\n",
                "```\n<!-- b -->\n```\n\nd\n",
            ),
            (
                "~~~~\n~~~\n<!-- b -->\n~~~~\n<!-- c -->d",
                "~~~~\n~~~\n<!-- b -->\n~~~~\nd",
            ),
            ("é <!-- ü --> ß <!-- ö", "é  ß <!-- ö"),
            ("a\n  <!-- open\nb\n", "a\n  "),
        ] {
            assert_eq!(without_comments(text), want, "{text:?}");
        }
    }
}
