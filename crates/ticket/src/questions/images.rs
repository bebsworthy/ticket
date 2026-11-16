//! Local images in a question's context and option detail (TCK-vhsa, SPEC
//! §4.3 "Input"): inline `![alt](dest "title")` outside fences and
//! single-line code spans whose destination is a local path upload as
//! ticket assets, and the link is rewritten to `assets/<file>` — the form
//! the renderers resolve (TCK-hg07).
//!
//! The phases follow SPEC §10 (a failing command writes nothing):
//! [`scan`] finds the references (pure); [`read_all`] opens and checks
//! every file BEFORE the mirror lock — any failure is `line N: image …`;
//! [`plan`] names them against the ticket's live assets under the lock
//! (sha256 reuse, `-2` dedupe); [`rewrite`] patches the bodies. Writing the
//! files and the one row transaction are the caller's (`questions::add_with`).

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::assets::{dedupe_asset_filename, detect_mime, human_size, sanitize_asset_filename};
use crate::consts::ASSET_MAX_BYTES;
use crate::error::TicketError;
use crate::hashes::file_hash;
use crate::model::Asset;
use crate::store::NewQuestion;

use super::markdown::{fence_closes, fence_open, Fence};

/// Which body of a question a reference sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Slot {
    Context,
    Detail(usize),
}

/// One inline image reference.
#[derive(Debug, Clone)]
pub(crate) struct ImageRef {
    /// Index of the question in the batch.
    pub question: usize,
    pub slot: Slot,
    /// Byte range of the destination (`<…>` included) in the body.
    pub start: usize,
    pub end: usize,
    /// The destination as written (the output's `source`).
    pub raw: String,
    /// The decoded path (`<…>` literal; else escapes removed, `%XX` decoded).
    pub path: String,
    pub alt: String,
    /// Physical input line.
    pub line: usize,
}

impl ImageRef {
    /// A local file path: no URL scheme, not `//…`, `#…` or `assets/…`.
    pub fn is_local(&self) -> bool {
        is_local(&self.path)
    }

    /// `assets/<name>` → the decoded `<name>` (a reference to an existing
    /// asset).
    pub fn asset_name(&self) -> Option<&str> {
        self.path
            .strip_prefix("assets/")
            .filter(|name| !name.is_empty() && !name.contains('/'))
    }
}

fn is_local(path: &str) -> bool {
    if path.is_empty() || path.starts_with("//") || path.starts_with('#') {
        return false;
    }
    if path.starts_with("assets/") {
        return false;
    }
    let mut chars = path.chars();
    let has_scheme = chars.next().is_some_and(|ch| ch.is_ascii_alphabetic()) && {
        let rest: String = chars
            .take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '.' | '-'))
            .collect();
        path[1 + rest.len()..].starts_with(':')
    };
    !has_scheme
}

/// Every inline image in `bodies` (`(question, slot, text, first line,
/// one_line)` — a JSONL question keeps its line for every body line).
pub(crate) fn scan<'a>(
    bodies: impl IntoIterator<Item = (usize, Slot, &'a str, usize, bool)>,
) -> Vec<ImageRef> {
    let mut found = Vec::new();
    for (question, slot, text, first, one_line) in bodies {
        let mut fence: Option<Fence> = None;
        let mut offset = 0;
        for (index, line) in text.split('\n').enumerate() {
            let line_start = offset;
            offset += line.len() + 1;
            if let Some(open) = fence {
                if fence_closes(&open, line) {
                    fence = None;
                }
                continue;
            }
            if let Some(open) = fence_open(line, index) {
                fence = Some(open);
                continue;
            }
            for (start, end, alt) in images_in_line(line) {
                let raw = line[start..end].to_string();
                found.push(ImageRef {
                    question,
                    slot,
                    start: line_start + start,
                    end: line_start + end,
                    path: decode_destination(&raw),
                    raw,
                    alt,
                    line: if one_line { first } else { first + index },
                });
            }
        }
    }
    found
}

/// The inline images of one line: `(dest start, dest end, alt)`, outside
/// single-line code spans.
fn images_in_line(line: &str) -> Vec<(usize, usize, String)> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'`' => {
                let run = bytes[at..].iter().take_while(|b| **b == b'`').count();
                at = skip_code_span(bytes, at, run);
            }
            b'!' if bytes.get(at + 1) == Some(&b'[') => match parse_image(line, at) {
                Some((start, end, alt, next)) => {
                    out.push((start, end, alt));
                    at = next;
                }
                None => at += 2,
            },
            _ => at += 1,
        }
    }
    out
}

/// After an opening run of `run` backticks at `at`: the index past the
/// matching closing run, or past the opening run when none closes (the
/// backticks are literal).
fn skip_code_span(bytes: &[u8], at: usize, run: usize) -> usize {
    let mut probe = at + run;
    while probe < bytes.len() {
        if bytes[probe] == b'`' {
            let close = bytes[probe..].iter().take_while(|b| **b == b'`').count();
            if close == run {
                return probe + close;
            }
            probe += close;
        } else {
            probe += 1;
        }
    }
    at + run
}

/// `![alt](dest "title")` starting at `at`: `(dest start, dest end, alt,
/// index past the `)`)`.
fn parse_image(line: &str, at: usize) -> Option<(usize, usize, String, usize)> {
    let bytes = line.as_bytes();
    // The alt text: balanced brackets, backslash escapes.
    let mut depth = 0usize;
    let mut probe = at + 2;
    let alt_end = loop {
        match bytes.get(probe)? {
            b'\\' => probe += 2,
            b'[' => {
                depth += 1;
                probe += 1;
            }
            b']' if depth == 0 => break probe,
            b']' => {
                depth -= 1;
                probe += 1;
            }
            _ => probe += 1,
        }
    };
    let alt = line[at + 2..alt_end].to_string();
    if bytes.get(alt_end + 1) != Some(&b'(') {
        return None;
    }
    let mut probe = alt_end + 2;
    while matches!(bytes.get(probe), Some(b' ' | b'\t')) {
        probe += 1;
    }
    let start = probe;
    let end = if bytes.get(probe) == Some(&b'<') {
        let close = line[probe + 1..].find(['>', '<'])? + probe + 1;
        if bytes[close] != b'>' {
            return None;
        }
        close + 1
    } else {
        let mut parens = 0usize;
        while let Some(&byte) = bytes.get(probe) {
            match byte {
                b'\\' => probe += 2,
                b'(' => {
                    parens += 1;
                    probe += 1;
                }
                b')' if parens == 0 => break,
                b')' => {
                    parens -= 1;
                    probe += 1;
                }
                b' ' | b'\t' => break,
                _ => probe += 1,
            }
        }
        probe.min(bytes.len())
    };
    probe = end;
    while matches!(bytes.get(probe), Some(b' ' | b'\t')) {
        probe += 1;
    }
    // An optional title.
    if let Some(&quote) = bytes.get(probe) {
        let closer = match quote {
            b'"' => Some(b'"'),
            b'\'' => Some(b'\''),
            b'(' => Some(b')'),
            _ => None,
        };
        if let Some(closer) = closer {
            if probe == end {
                return None;
            }
            probe += 1;
            loop {
                match bytes.get(probe)? {
                    b'\\' => probe += 2,
                    byte if *byte == closer => {
                        probe += 1;
                        break;
                    }
                    _ => probe += 1,
                }
            }
            while matches!(bytes.get(probe), Some(b' ' | b'\t')) {
                probe += 1;
            }
        }
    }
    if bytes.get(probe) != Some(&b')') || start == end {
        return None;
    }
    Some((start, end, alt, probe + 1))
}

/// `<…>` is literal; otherwise backslash escapes are removed and `%XX`
/// is decoded.
fn decode_destination(raw: &str) -> String {
    if let Some(inner) = raw
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
    {
        return inner.to_string();
    }
    let mut bytes = Vec::with_capacity(raw.len());
    let raw = raw.as_bytes();
    let mut at = 0;
    while at < raw.len() {
        match raw[at] {
            b'\\' if raw.get(at + 1).is_some_and(|b| b.is_ascii_punctuation()) => {
                bytes.push(raw[at + 1]);
                at += 2;
            }
            b'%' if raw.get(at + 1).is_some_and(u8::is_ascii_hexdigit)
                && raw.get(at + 2).is_some_and(u8::is_ascii_hexdigit) =>
            {
                let hex = std::str::from_utf8(&raw[at + 1..at + 3]).unwrap_or("00");
                bytes.push(u8::from_str_radix(hex, 16).unwrap_or(0));
                at += 3;
            }
            byte => {
                bytes.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `assets/<file>` with bytes outside `[A-Za-z0-9._~-]` percent-encoded.
pub(crate) fn asset_link(filename: &str) -> String {
    let mut out = String::from("assets/");
    for byte in filename.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'-') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// One local file, read and checked (before the lock).
#[derive(Debug, Clone)]
pub(crate) struct LocalImage {
    /// The destination as first written.
    pub source: String,
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub sha256: String,
    /// The sanitized basename.
    pub name: String,
    /// The first non-empty alt text.
    pub caption: Option<String>,
}

/// Read every local reference (deduplicated by resolved path), checking
/// what `asset add` checks.
pub(crate) fn read_all(refs: &[ImageRef], cwd: &Path) -> Result<ReadImages, TicketError> {
    let mut images: Vec<LocalImage> = Vec::new();
    let mut by_path: HashMap<PathBuf, usize> = HashMap::new();
    let mut which = Vec::with_capacity(refs.len());
    let mut warnings = Vec::new();
    for reference in refs {
        if !reference.is_local() {
            which.push(None);
            continue;
        }
        let fail = |reason: &str| {
            super::batch_line_error(
                reference.line,
                &format!("image {}: {reason}", reference.raw),
            )
        };
        if reference.path.starts_with('~') {
            return Err(fail(
                "\"~\" is not expanded — the shell leaves it alone inside a quoted heredoc \
                 (<<'EOF'); write the path out, absolute or relative to the current directory",
            ));
        }
        let full = cwd.join(&reference.path);
        if let Some(&index) = by_path.get(&full) {
            if images[index].caption.is_none() && !reference.alt.trim().is_empty() {
                images[index].caption = Some(reference.alt.trim().to_string());
            }
            which.push(Some(index));
            continue;
        }
        let file = std::fs::File::open(&full).map_err(|err| fail(&err.to_string()))?;
        let mut bytes = Vec::new();
        file.take(ASSET_MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|err| fail(&err.to_string()))?;
        if bytes.len() > ASSET_MAX_BYTES {
            return Err(fail(&format!(
                "exceeds the {} asset cap — downscale or compress it first",
                human_size(ASSET_MAX_BYTES as i64)
            )));
        }
        if bytes.is_empty() {
            return Err(fail("the file is empty"));
        }
        let raw_name = full
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = sanitize_asset_filename(&raw_name)
            .ok_or_else(|| fail("the file name sanitizes to nothing — rename the file"))?;
        let mime = detect_mime(&name, &bytes);
        if !crate::model::AssetKind::from_mime(mime).embeds_as_image() {
            warnings.push(format!(
                "warning: line {}: image {} is not an image ({mime}) — it uploads as an \
                 attachment and will not display inline",
                reference.line, reference.raw
            ));
        }
        by_path.insert(full, images.len());
        which.push(Some(images.len()));
        images.push(LocalImage {
            source: reference.raw.clone(),
            sha256: file_hash(&bytes),
            bytes,
            mime,
            name,
            caption: Some(reference.alt.trim().to_string()).filter(|alt| !alt.is_empty()),
        });
    }
    Ok(ReadImages {
        images,
        which,
        warnings,
    })
}

/// [`read_all`]'s result: the distinct images, each reference's image
/// index (`None` when not local), and the non-image warnings.
#[derive(Debug, Default)]
pub(crate) struct ReadImages {
    pub images: Vec<LocalImage>,
    pub which: Vec<Option<usize>>,
    pub warnings: Vec<String>,
}

/// Where each image lands: a live asset reused (same sha256), or a new
/// file with its deduplicated name.
#[derive(Debug, Clone)]
pub(crate) enum Placement {
    Reuse {
        filename: String,
        asset: String,
    },
    New {
        filename: String,
    },
    /// Same bytes as an earlier new image of this call.
    Same(usize),
}

/// Name every image against the ticket's live assets (under the lock).
pub(crate) fn plan(images: &[LocalImage], live: &[Asset]) -> Vec<Placement> {
    let mut taken: Vec<String> = live.iter().map(|asset| asset.filename.clone()).collect();
    let mut placements: Vec<Placement> = Vec::with_capacity(images.len());
    for (index, image) in images.iter().enumerate() {
        if let Some(asset) = live.iter().find(|asset| asset.sha256 == image.sha256) {
            placements.push(Placement::Reuse {
                filename: asset.filename.clone(),
                asset: asset.id.clone(),
            });
            continue;
        }
        if let Some(earlier) = (0..index).find(|&earlier| {
            images[earlier].sha256 == image.sha256
                && matches!(placements[earlier], Placement::New { .. })
        }) {
            placements.push(Placement::Same(earlier));
            continue;
        }
        let filename = dedupe_asset_filename(image.name.clone(), &taken);
        taken.push(filename.clone());
        placements.push(Placement::New { filename });
    }
    placements
}

impl Placement {
    /// The filename the link points at.
    pub fn filename<'a>(&'a self, placements: &'a [Placement]) -> &'a str {
        match self {
            Placement::Reuse { filename, .. } | Placement::New { filename } => filename,
            Placement::Same(earlier) => placements[*earlier].filename(placements),
        }
    }
}

/// Replace each reference's destination by `links[i]` (`None` keeps it),
/// patching from the end so earlier byte ranges stay valid.
pub(crate) fn rewrite(batch: &mut [NewQuestion], refs: &[ImageRef], links: &[Option<String>]) {
    let mut order: Vec<usize> = (0..refs.len()).collect();
    order.sort_by_key(|&index| std::cmp::Reverse(refs[index].start));
    for index in order {
        let Some(link) = &links[index] else { continue };
        let reference = &refs[index];
        let body = &mut batch[reference.question].body;
        let text = match reference.slot {
            Slot::Context => body.context.as_mut(),
            Slot::Detail(option) => body
                .suggestions
                .get_mut(option)
                .and_then(|option| option.detail.as_mut()),
        };
        if let Some(text) = text {
            text.replace_range(reference.start..reference.end, link);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discussion::QuestionBody;

    fn refs(text: &str) -> Vec<ImageRef> {
        scan([(0, Slot::Context, text, 1, false)])
    }

    #[test]
    fn finds_inline_images_outside_code() {
        let found = refs("a ![s](./s.png) `![x](no.png)` ``![y](`no`)``\n```\n![z](no.png)\n```\n![t](<my file.png> \"T\") ![u](https://x/y.png)");
        let paths: Vec<(&str, usize)> = found.iter().map(|r| (r.path.as_str(), r.line)).collect();
        assert_eq!(
            paths,
            [("./s.png", 1), ("my file.png", 5), ("https://x/y.png", 5)]
        );
        assert_eq!(found[0].alt, "s");
        assert!(found[0].is_local() && found[1].is_local() && !found[2].is_local());
    }

    #[test]
    fn locality_and_decoding() {
        for path in [
            "assets/a.png",
            "//cdn/x.png",
            "#frag",
            "data:image/png;base64,AA",
            "C:x",
        ] {
            assert!(!is_local(path), "{path}");
        }
        for path in ["./a.png", "/abs/a.png", "a.png", "../up.png", "~/x.png"] {
            assert!(is_local(path), "{path}");
        }
        assert_eq!(decode_destination("a%20b\\(c\\).png"), "a b(c).png");
        assert_eq!(decode_destination("<a%20b.png>"), "a%20b.png");
        assert_eq!(
            asset_link("my shot (1).png"),
            "assets/my%20shot%20%281%29.png"
        );
    }

    #[test]
    fn scanning_any_text_never_panics_and_rewrites_cleanly() {
        use crate::test_rng::{Rng, ITERATIONS};
        const TOKENS: &[&str] = &[
            "![",
            "](",
            ")",
            "<",
            ">",
            "\\",
            "`",
            "```\n",
            "\"",
            "'",
            "(",
            "[",
            "]",
            " ",
            "%2",
            "%41",
            "\u{e9}",
            "\u{1f600}",
            "\n",
            "./a.png",
            "assets/x.png",
        ];
        let mut rng = Rng::new(0x7ea0_0003_2026_1116);
        for _ in 0..ITERATIONS {
            let text = rng.mutate("see ![a](./a.png \"t\") and ![b](<b c.png>)", TOKENS);
            let found = refs(&text);
            let mut bodies = vec![NewQuestion {
                body: QuestionBody {
                    text: "q".into(),
                    context: Some(text.clone()),
                    ..QuestionBody::default()
                },
            }];
            let links: Vec<Option<String>> =
                found.iter().map(|_| Some("assets/z.png".into())).collect();
            rewrite(&mut bodies, &found, &links);
        }
    }

    #[test]
    fn rewrite_keeps_the_title() {
        let text = "x ![s](./s.png \"T\") and ![r](./r.png)";
        let found = refs(text);
        let mut bodies = vec![NewQuestion {
            body: QuestionBody {
                text: "q".into(),
                context: Some(text.into()),
                ..QuestionBody::default()
            },
        }];
        rewrite(
            &mut bodies,
            &found,
            &[Some("assets/s.png".into()), Some("assets/r-2.png".into())],
        );
        assert_eq!(
            bodies[0].body.context.as_deref(),
            Some("x ![s](assets/s.png \"T\") and ![r](assets/r-2.png)")
        );
    }
}
