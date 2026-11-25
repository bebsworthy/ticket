//! The bytes of a document under an edit (TCK-pk5y, SPEC §7 "Documents").
//!
//! An editor works on the canonical text ([`canonicalize_document`]: LF, no
//! BOM, one final newline). What that leaves out is the file's own, and a
//! save must not change it: [`replace`] puts an edited text back into the
//! bytes it was made from.

use std::time::{Duration, Instant};

use similar::{capture_diff_slices_deadline, Algorithm, DiffOp};

use crate::hashes::canonicalize_document;

/// How long the lines of a file with mixed endings are compared. What was
/// not reached by then counts as changed.
const DIFF_TIME: Duration = Duration::from_secs(1);

/// A line and how it ends: `\n`, `\r\n`, `\r`, or nothing.
type Line<'a> = (&'a str, &'a str);

/// The text `old` with the canonical text `content` in place of its own.
///
/// - Its BOM, whether it ends in a newline and the blank lines at its end
///   stay. A text without a line has none of the last two: an emptied file
///   is empty, and a file that was blank gets a final newline.
/// - A line that stays keeps its ending. A line in the place of another
///   takes that one's, a new line the one above it (the first: below it).
/// - The same canonical text gives `old` itself.
pub fn replace(old: &str, content: &str) -> String {
    let new = canonicalize_document(content);
    if new == canonicalize_document(old) {
        return old.to_string();
    }
    let body = old.trim_start_matches('\u{feff}');
    let mut out = old[..old.len() - body.len()].to_string();
    let Some(new) = new.strip_suffix('\n') else {
        return out;
    };
    let mut lines = split(body);
    let kept = lines.iter().rposition(|(text, _)| !text.is_empty());
    let blank = lines.split_off(kept.map_or(0, |last| last + 1));
    let first = lines.first().or(blank.first());
    let fallback = first.map_or("\n", |(_, end)| *end);
    let fallback = if fallback.is_empty() { "\n" } else { fallback };

    let new: Vec<&str> = new.split('\n').collect();
    let mut ends = endings(&lines, &new, fallback);
    if lines.last().is_some_and(|(_, end)| end.is_empty()) {
        ends.pop();
        ends.push("");
    }
    for (text, end) in new.into_iter().zip(ends) {
        push(&mut out, text, end);
    }
    if !lines.is_empty() {
        for (text, end) in blank {
            push(&mut out, text, end);
        }
    }
    out
}

/// How each of `new` ends, put in the place of `old`.
fn endings<'a>(old: &[Line<'a>], new: &[&str], fallback: &'a str) -> Vec<&'a str> {
    let mixed = old
        .iter()
        .any(|(_, end)| !end.is_empty() && *end != fallback);
    if !mixed {
        return vec![fallback; new.len()];
    }
    let texts: Vec<&str> = old.iter().map(|(text, _)| *text).collect();
    let deadline = Instant::now() + DIFF_TIME;
    let ops = capture_diff_slices_deadline(Algorithm::Myers, &texts, new, Some(deadline));
    let mut ends: Vec<Option<&str>> = vec![None; new.len()];
    for op in ops {
        if matches!(op, DiffOp::Equal { .. } | DiffOp::Replace { .. }) {
            for (from, to) in op.old_range().zip(op.new_range()) {
                ends[to] = Some(old[from].1).filter(|end| !end.is_empty());
            }
        }
    }
    let below = ends.iter().flatten().next().copied();
    let mut above = below.unwrap_or(fallback);
    ends.into_iter()
        .map(|end| {
            above = end.unwrap_or(above);
            above
        })
        .collect()
}

/// A blank line after a lone CR cannot end in a lone LF: the two would be
/// one ending.
fn push(out: &mut String, text: &str, end: &str) {
    let glued = text.is_empty() && end == "\n" && out.ends_with('\r');
    out.push_str(text);
    out.push_str(if glued { "\r\n" } else { end });
}

fn split(text: &str) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['\r', '\n']) {
        let len = if rest[at..].starts_with("\r\n") { 2 } else { 1 };
        lines.push((&rest[..at], &rest[at..at + len]));
        rest = &rest[at + len..];
    }
    if !rest.is_empty() {
        lines.push((rest, ""));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_rng::{Rng, ITERATIONS};

    #[test]
    fn the_bytes_an_editor_does_not_see_stay() {
        for (old, content, expected) in [
            // Uniform files.
            ("a\nb\n", "a\nx\n", "a\nx\n"),
            ("a\r\nb\r\n", "a\nx\ny\n", "a\r\nx\r\ny\r\n"),
            ("a\rb\r", "x\nb\n", "x\rb\r"),
            ("\u{feff}a\r\nb", "a\nb\nc\n", "\u{feff}a\r\nb\r\nc"),
            ("\u{feff}\u{feff}a\n", "b\n", "\u{feff}\u{feff}b\n"),
            // The end of the file.
            ("a", "b", "b"),
            ("a", "b\nc\n", "b\nc"),
            ("a\n\n\n", "b\n", "b\n\n\n"),
            ("a\r\n\r\n", "b\n\n\n\n", "b\r\n\r\n"),
            // What was sent need not be canonical.
            ("a\r\n", "\u{feff}b\r\nc", "b\r\nc\r\n"),
            // Nothing there, and nothing left.
            ("", "a", "a\n"),
            ("\r\n\r\n", "a\nb", "a\r\nb\r\n"),
            ("\u{feff}", "a\n", "\u{feff}a\n"),
            ("a\r\n\r\n", "", ""),
            ("\u{feff}a", "\n\n", "\u{feff}"),
            // Mixed: an unchanged line keeps its ending, wherever it goes.
            ("a\r\nb\nc\r\n", "a\nB\nc\n", "a\r\nB\nc\r\n"),
            ("a\r\nb\nc\r\n", "b\nc\n", "b\nc\r\n"),
            ("a\r\nb\nc\r\n", "a\nb\n", "a\r\nb\n"),
            ("a\r\nb\nc\r\n", "a\nb\nc\nd\n", "a\r\nb\nc\r\nd\r\n"),
            ("a\r\nb\nc\r\n", "z\na\nb\nc\n", "z\r\na\r\nb\nc\r\n"),
            ("a\r\nb\nc\r\n", "a\nb\nx\ny\nc\n", "a\r\nb\nx\ny\nc\r\n"),
            ("a\nb\r\nc", "a\nb\nc\nd\n", "a\nb\r\nc\r\nd"),
            ("a\nb\r\nc", "a\nb\n", "a\nb"),
            // Never two endings become one.
            ("a\rX\nb\n", "a\n\nb\n", "a\r\r\nb\n"),
        ] {
            assert_eq!(replace(old, content), expected, "{old:?} <- {content:?}");
        }
    }

    const PIECES: &[&str] = &[
        "\n", "\r\n", "\r", "\u{feff}", "a", "b", " ", "# x", "é", "\n\n", "---", "\u{2028}",
        "\u{85}", "\u{c}",
    ];

    fn text(rng: &mut Rng) -> String {
        (0..rng.below(14)).map(|_| rng.pick(PIECES)).collect()
    }

    #[test]
    fn what_is_put_in_is_what_is_read_back() {
        let mut rng = Rng::new(0x7063_6b35_7900_0001);
        for _ in 0..ITERATIONS {
            let (old, content) = (text(&mut rng), text(&mut rng));
            let saved = replace(&old, &content);
            let shown = canonicalize_document(&content);
            assert_eq!(
                canonicalize_document(&saved),
                shown,
                "{old:?} <- {content:?}"
            );
            // Saving what one sees changes nothing.
            assert_eq!(replace(&old, &canonicalize_document(&old)), old);
            assert_eq!(replace(&saved, &shown), saved);
            let bom = |text: &str| text.len() - text.trim_start_matches('\u{feff}').len();
            assert_eq!(bom(&saved), bom(&old), "{old:?} <- {content:?}");
            let ends = |text: &str| text.ends_with(['\r', '\n']);
            if !shown.is_empty() && !canonicalize_document(&old).is_empty() {
                assert_eq!(ends(&saved), ends(&old), "{old:?} <- {content:?}");
            }
        }
    }

    /// Lines are put in, taken out and replaced; those that stay (no two
    /// lines are the same) keep their bytes.
    #[test]
    fn an_unchanged_line_keeps_its_bytes() {
        let mut rng = Rng::new(0x7063_6b35_7900_0002);
        for _ in 0..ITERATIONS {
            let crs: &[&str] = &["\n", "\r\n", "\r"];
            let lines: Vec<Line> = (0..1 + rng.below(8))
                .map(|at| {
                    let text = ["l0", "l1", "l2", "l3", "l4", "l5", "l6", "l7"][at];
                    (text, rng.pick(crs))
                })
                .collect();
            let mut old: String = lines
                .iter()
                .map(|(text, end)| [*text, *end].concat())
                .collect();
            if rng.below(3) == 0 {
                old.truncate(old.trim_end_matches(['\r', '\n']).len());
            }
            let mut new: Vec<&str> = Vec::new();
            for (text, _) in &lines {
                match rng.below(6) {
                    0 => {}
                    1 => new.push("other"),
                    2 => new.extend(["put in", text]),
                    _ => new.push(text),
                }
            }
            let saved = replace(&old, &new.join("\n"));
            let kept = split(&saved);
            for (text, end) in split(&old) {
                if let Some((_, now)) = kept.iter().find(|(now, _)| *now == text) {
                    let last = now.is_empty() || end.is_empty();
                    assert!(last || *now == end, "{text}: {old:?} -> {saved:?}");
                }
            }
        }
    }
}
