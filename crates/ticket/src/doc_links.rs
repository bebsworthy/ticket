//! Where the links and images of a project document lead (TCK-tgxb, SPEC §7
//! "Links"). Pure.
//!
//! What counts as a link decides which git-ignored files may be read
//! ([`crate::docs`], the path rule), so this is what the page of the document
//! shows as a link or an image, and no more: the web UI's renderer
//! (`spa/src/lib/markdown/render.ts`) and its resolution
//! (`spa/src/lib/docLinks.ts`). `spa/tests/fixtures/doc-links.json` pins both
//! sides.

use std::collections::BTreeSet;

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};

use crate::hashes::canonicalize_document;

/// The project paths the document at `doc_path` with the text `text` leads
/// to. A link gives its path, and that without a line (`:12`, `:12-20`).
///
/// Not counted: what is in code, raw HTML or front matter, a definition
/// nothing uses, a link in the text of an image, anything with a scheme or a
/// host.
pub fn linked_paths(doc_path: &str, text: &str) -> BTreeSet<String> {
    let text = canonicalize_document(text);
    let text = after_front_matter(&text);
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS;
    let mut paths = BTreeSet::new();
    let mut images = 0_usize;
    // The end of the last thing that is no text.
    let mut settled = 0;
    for (event, at) in Parser::new_ext(text, options).into_offset_iter() {
        let part = |from: usize, to: usize| text.get(from..to).unwrap_or_default();
        // To the page, `[a][` is the start of another kind of link.
        let shown = |link_type: LinkType| {
            let cut = link_type == LinkType::Shortcut && part(at.end, text.len()).starts_with('[');
            images == 0 && !cut && !ends_in_url(part(settled, at.start))
        };
        match event {
            Event::Start(Tag::TableCell) => settled = at.start,
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                ..
            }) => {
                if shown(link_type) {
                    paths.extend(resolve(doc_path, &dest_url));
                }
                images += 1;
            }
            Event::End(TagEnd::Image) => {
                images = images.saturating_sub(1);
                settled = at.end;
            }
            Event::End(TagEnd::Link) | Event::Code(_) | Event::InlineHtml(_) => settled = at.end,
            // An autolink has a scheme, or is a mail address without one.
            Event::Start(Tag::Link {
                link_type: LinkType::Autolink | LinkType::Email,
                ..
            }) => {}
            // The page shows the footnote, if there is one of that name, and
            // the rest as text. Not counted, whether or not there is.
            Event::Start(Tag::Link { .. }) if part(at.start, at.end).starts_with("[^") => {}
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) if shown(link_type) => {
                if let Some(path) = resolve(doc_path, &dest_url) {
                    let file = without_line(&path);
                    if !file.is_empty() && file != path {
                        paths.insert(file.to_string());
                    }
                    paths.insert(path);
                }
            }
            _ => {}
        }
    }
    paths
}

/// The text behind YAML front matter: a `---` on the first line, and the next
/// one. The parser's own would take such a block anywhere.
fn after_front_matter(text: &str) -> &str {
    let is_fence = |line: &str| {
        line.strip_prefix("---")
            .is_some_and(|rest| rest.trim_matches([' ', '\t', '\n']).is_empty())
    };
    let mut lines = text.split_inclusive('\n');
    let Some(open) = lines.next().filter(|line| is_fence(line)) else {
        return text;
    };
    let mut at = open.len();
    for line in lines {
        at += line.len();
        if is_fence(line) {
            return &text[at..];
        }
    }
    text
}

/// Whether the page takes what follows `text` for a part of the URL written
/// out at its end (GFM): that runs to the next space or `<`.
fn ends_in_url(text: &str) -> bool {
    let word = text
        .rsplit(|c: char| c.is_whitespace() || c == '<')
        .next()
        .unwrap_or(text)
        .to_ascii_lowercase();
    ["http://", "https://", "www."]
        .iter()
        .any(|start| word.contains(start))
}

/// The path `dest` names, from the folder of `doc_path` or, with a leading
/// `/`, from the root; `None` for another place, above the root, and the
/// root itself.
fn resolve(doc_path: &str, dest: &str) -> Option<String> {
    // As JavaScript trims.
    let dest = dest.trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'));
    // `main.rs:12` too: the renderer takes that for a scheme it does not know.
    if dest.starts_with("//") || has_scheme(dest) {
        return None;
    }
    let written = dest.split(['?', '#']).next().unwrap_or(dest);
    let written = percent_decoded(written).unwrap_or_else(|| written.to_string());
    if written.is_empty() {
        return None;
    }
    let folder = match doc_path.rsplit_once('/') {
        Some((folder, _)) if !written.starts_with('/') => folder,
        _ => "",
    };
    let mut path: Vec<&str> = Vec::new();
    for segment in folder.split('/').chain(written.split('/')) {
        match segment {
            "" | "." => {}
            ".." => {
                path.pop()?;
            }
            _ => path.push(segment),
        }
    }
    (!path.is_empty()).then(|| path.join("/"))
}

fn has_scheme(url: &str) -> bool {
    let Some((scheme, _)) = url.split_once(':') else {
        return false;
    };
    scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'.' | b'-'))
}

/// `None` when an escape is malformed or they make no UTF-8: the text is then
/// the name itself.
fn percent_decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [byte, tail @ ..] = rest {
        rest = tail;
        if *byte != b'%' {
            bytes.push(*byte);
            continue;
        }
        let [high, low, tail @ ..] = tail else {
            return None;
        };
        let digit = |byte: &u8| char::from(*byte).to_digit(16);
        bytes.push(u8::try_from(digit(high)? * 16 + digit(low)?).ok()?);
        rest = tail;
    }
    String::from_utf8(bytes).ok()
}

/// `path` without `:12`, `:12-20` or `:12:5` at its end.
fn without_line(path: &str) -> &str {
    let number = |text: &'_ str| -> Option<(usize, char)> {
        let before = text.trim_end_matches(|c: char| c.is_ascii_digit());
        let mark = before
            .chars()
            .last()
            .filter(|_| before.len() < text.len())?;
        matches!(mark, ':' | '-').then(|| (before.len() - mark.len_utf8(), mark))
    };
    let Some((at, mark)) = number(path) else {
        return path;
    };
    match number(&path[..at]) {
        Some((first, ':')) => &path[..first],
        _ if mark == ':' => &path[..at],
        _ => path,
    }
}
