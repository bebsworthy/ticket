//! The project documents (TCK-k59a, TCK-pk5y, SPEC §7 "Documents"): which
//! files of the project may be read, the list of its markdown, and the one
//! function that writes one.
//!
//! The files on disk are the authority. Nothing of them is stored.
//!
//! - [`list`] names the markdown git sees in the project: tracked files and
//!   untracked ones that are not ignored. `[docs] exclude` of
//!   `.ticket/config.toml` marks entries the tree leaves out; that is not
//!   access control.
//! - [`read`] is the **one** answer to "may this path be read, and what is
//!   in it" (the path rule below). Every read goes through it.
//! - [`write`] replaces the text of a document, if it still is the one the
//!   caller has. No git command that changes anything is run.
//!
//! None needs the store: they take a root and a task dir, and no caller may
//! hold a project's mutex across them.
//!
//! ## The path rule
//!
//! 1. The path is relative to the root, `/`-separated, with no empty, `.`
//!    or `..` segment, no NUL and no `\`.
//! 2. It is not in the task dir, not in `.ticket/`, and has no `.git`
//!    segment.
//! 3. It resolves to a regular file inside the root. Where a symlink leads
//!    elsewhere, rules 2 and 4 hold for the target too, so that a visible
//!    link cannot open an ignored file.
//! 4. Git lists exactly that path, compared byte for byte: neither a folder
//!    that contains it nor another case counts. On a file system that does
//!    not tell cases apart, git itself may list `Docs/a.md` for `docs/a.md`
//!    (and miss that it ignores it), so the real spelling counts.
//! 5. It is at most [`DOC_MAX_BYTES`].
//!
//! A path refused by 1 to 4 gets one and the same answer, so that nobody
//! learns whether an ignored file exists. Git is asked first for the same
//! reason: a path that git does not list is never looked up on disk.

use std::collections::{BTreeSet, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use serde::Serialize;
use serde_json::json;

use crate::assets::human_size;
use crate::consts::{ASSET_MAX_BYTES, TICKET_DIR_NAME};
use crate::doc_text;
use crate::error::{ErrorKind, TicketError};
use crate::hashes::file_hash;
use crate::mirror::git::run_plain_bytes;
use crate::project::config::read_config;
use crate::store::FileId;

/// The most that [`read`] reads of one file (as assets).
pub const DOC_MAX_BYTES: usize = ASSET_MAX_BYTES;

/// The largest markdown the web UI renders, and so the largest that takes
/// comments or an edit; a larger one is a file to download or look at as
/// source.
pub const DOC_TEXT_MAX_BYTES: usize = 1024 * 1024;

/// How much of a document [`title_of`] looks at.
const TITLE_WINDOW: usize = 8 * 1024;

/// `git ls-files`: tracked, and untracked but not ignored; NUL-terminated.
const LS_FILES: &[&str] = &["ls-files", "-co", "--exclude-standard", "-z", "--"];

/// The markdown of a project.
const MARKDOWN: &[&str] = &[":(icase)*.md", ":(icase)*.markdown"];

/// One document of [`list`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DocEntry {
    /// Relative to the root, `/`-separated.
    pub path: String,
    /// Its first `# ` heading.
    pub title: Option<String>,
    pub size: u64,
    /// Opaque: it changes when the file does.
    pub stamp: String,
    /// The tree leaves it out (`[docs] exclude`); it still opens.
    pub excluded: bool,
}

/// What [`list`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Documents {
    /// Sorted by path.
    Listed(Vec<DocEntry>),
    /// Git cannot list them; the reason completes "Documents are listed
    /// from git, and …".
    Unavailable(String),
}

/// A file [`read`] opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocFile {
    pub path: String,
    pub stamp: String,
    pub bytes: Vec<u8>,
    /// Why [`write`] refuses it, as far as it shows without trying;
    /// completes "cannot be edited here: …".
    pub edit_refused: Option<&'static str>,
}

impl DocFile {
    /// The last segment of the path.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// `.md` and `.markdown`, whatever the case.
pub fn is_markdown(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| {
        ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
    })
}

/// The one answer for a path the rule refuses (1 to 4).
pub fn not_readable() -> TicketError {
    TicketError::new(
        ErrorKind::NotFound,
        "not a file git sees in this project — check the path, and that git does not ignore it",
    )
}

/// The documents of the project at `root` (canonical) whose tickets live in
/// `task_dir` (absolute, canonical). `[docs] exclude` is read from disk.
pub fn list(root: &Path, task_dir: &Path) -> Result<Documents, TicketError> {
    let all = match ls_files(root, MARKDOWN.iter().map(OsStr::new)) {
        Ok(Listing::Names(names)) => names,
        Ok(Listing::Refused(reason)) => return Ok(Documents::Unavailable(reason)),
        Err(err) => return Ok(Documents::Unavailable(launch_reason(&err))),
    };
    let shown = not_excluded(root, &exclude_patterns(root)?)?;

    let mut entries = Vec::new();
    // The ones git must be asked about in another spelling as well.
    let mut asked_again = Vec::new();
    for name in all {
        let Ok(path) = String::from_utf8(name) else {
            continue;
        };
        let Some(place) = locate(root, task_dir, &path) else {
            continue;
        };
        match &place.also {
            Some(also) => asked_again.push((path, also.clone(), place)),
            None => entries.extend(entry(path, &place, &shown)),
        }
    }
    if !asked_again.is_empty() {
        let spellings: Vec<&OsStr> = asked_again
            .iter()
            .map(|(_, also, _)| also.spelling.as_os_str())
            .collect();
        // Git refuses the whole call for one path inside a submodule.
        let visible = listed_exactly(root, &spellings).unwrap_or_else(|_| {
            let one_by_one = spellings
                .iter()
                .filter_map(|one| listed_exactly(root, &[*one]).ok());
            one_by_one.flatten().collect()
        });
        for (path, also, place) in asked_again {
            if visible.contains(&also.name) {
                entries.extend(entry(path, &place, &shown));
            }
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
    }
    Ok(Documents::Listed(entries))
}

/// The refusal of a write made from a text that is no longer the file's.
/// `what` completes "`path` changed since …".
pub fn changed(path: &str, hash: &str, what: &str) -> TicketError {
    TicketError::new(ErrorKind::Conflict, format!("{path} changed since {what}")).with_details(
        json!({
            "reason": "document_changed",
            "path": path,
            "hash": hash,
        }),
    )
}

/// Read the file at `path`, if the path rule (module docs) lets it be read.
///
/// What is read is what was checked: the file is opened once, its size and
/// stamp come from that handle, and after the open the path must still lead
/// to that same file.
pub fn read(root: &Path, task_dir: &Path, path: &str) -> Result<DocFile, TicketError> {
    Ok(open(root, task_dir, path)?.describe(path))
}

/// Put the canonical text `content` into the document at `path`, whose bytes
/// have the hash `base` ([`file_hash`]).
///
/// - What may be read ([`read`]) and is markdown may be written: a regular
///   file, not read-only, without a second hard link, UTF-8, and at most
///   [`DOC_TEXT_MAX_BYTES`] before and after. A symlink is written through:
///   its target passed the same rule.
/// - The rest of the file's bytes stay ([`doc_text::replace`]); the same
///   text writes nothing.
/// - The file is replaced atomically, with its mode, by one that is complete
///   on disk. Other attributes are not kept (owner, xattrs, ACLs).
/// - Two writes from one `base` never both succeed: the file is looked at
///   once more right before it is replaced, one write at a time. A program
///   other than this one can still come in between.
pub fn write(
    root: &Path,
    task_dir: &Path,
    path: &str,
    base: &str,
    content: &str,
) -> Result<DocFile, TicketError> {
    let refused = |why: &str| {
        TicketError::new(
            ErrorKind::Invalid,
            format!("{path} cannot be edited here: {why}"),
        )
    };
    let failed = |what: &str, err: std::io::Error| {
        TicketError::new(ErrorKind::Io, format!("cannot {what} {path}: {err}"))
    };
    let unchanged = |found: &Opened| match file_hash(&found.bytes) {
        hash if hash == base => Ok(()),
        hash => Err(changed(path, &hash, "it was opened — load it again")),
    };

    let found = open(root, task_dir, path)?;
    if let Some(why) = found.edit_refused(path) {
        return Err(refused(why));
    }
    unchanged(&found)?;
    let old = std::str::from_utf8(&found.bytes).map_err(|_| refused(NOT_UTF8))?;
    let new = doc_text::replace(old, content);
    if new.len() > DOC_TEXT_MAX_BYTES {
        return Err(refused("it would be over 1 MiB"));
    }
    if new == old {
        return Ok(found.describe(path));
    }
    let file = &found.place.file;
    // More than the mode can forbid it, and a rename would not ask.
    OpenOptions::new()
        .append(true)
        .open(file)
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::PermissionDenied => refused(READ_ONLY),
            _ => failed("write", err),
        })?;

    let folder = file.parent().unwrap_or(root);
    // Neither a document nor, for longer than this takes, a file git lists.
    let mut temp = tempfile::Builder::new()
        .prefix(".ticket-doc-")
        .suffix(".tmp")
        .tempfile_in(folder)
        .map_err(|err| failed("create a temp file for", err))?;
    temp.write_all(new.as_bytes())
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|err| failed("write", err))?;
    let (place, meta) = {
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _one = ONE_AT_A_TIME
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let place = locate(root, task_dir, path).ok_or_else(not_readable)?;
        let now = take(root, task_dir, path, place)?;
        if now.place.file != *file {
            return Err(not_readable());
        }
        unchanged(&now)?;
        if let Some(why) = now.edit_refused(path) {
            return Err(refused(why));
        }
        temp.as_file()
            .set_permissions(now.meta.permissions())
            .map_err(|err| failed("keep the mode of", err))?;
        let saved = temp
            .persist(file)
            .map_err(|err| failed("replace", err.error))?;
        let meta = saved.metadata().map_err(|err| failed("read", err))?;
        (now.place, meta)
    };
    // Best effort: not every file system syncs a folder.
    let _ = File::open(folder).and_then(|folder| folder.sync_all());
    let bytes = new.into_bytes();
    Ok(Opened { place, meta, bytes }.describe(path))
}

/// The first `# ` heading in the first 8 KiB, outside front matter and code
/// fences.
pub fn title_of(bytes: &[u8]) -> Option<String> {
    let window = &bytes[..bytes.len().min(TITLE_WINDOW)];
    let text = String::from_utf8_lossy(window);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut lines = text.lines();
    let mut rest = lines.clone();
    // Without its closing line it is no front matter.
    if rest.next().is_some_and(|line| line.trim_end() == "---")
        && rest.any(|line| line.trim_end() == "---")
    {
        lines = rest;
    }
    let mut fence: Option<(char, usize)> = None;
    for line in lines {
        let indent = line.len() - line.trim_start_matches(' ').len();
        let body = line.trim_start_matches(' ');
        if let Some((mark, len)) = fence {
            let run = body.chars().take_while(|c| *c == mark).count();
            if indent < 4 && run >= len && body[run..].trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if indent >= 4 {
            continue;
        }
        if let Some(mark @ ('`' | '~')) = body.chars().next() {
            let run = body.chars().take_while(|c| *c == mark).count();
            if run >= 3 && !(mark == '`' && body[run..].contains('`')) {
                fence = Some((mark, run));
                continue;
            }
        }
        if let Some(heading) = body.strip_prefix("# ") {
            let heading = heading.trim();
            // A closing run of `#` is not part of the heading.
            let open = heading.trim_end_matches('#');
            let heading = match open.chars().last() {
                Some(' ') => open.trim_end(),
                None => "",
                Some(_) => heading,
            };
            if !heading.is_empty() {
                return Some(heading.to_string());
            }
        }
    }
    None
}

// --- the path rule -----------------------------------------------------------

/// Rule 1.
pub(crate) fn plain_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\0', '\\'])
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}

/// Rule 2, for a path relative to the root. Whatever the case: the file
/// system may not tell `.Git` from `.git`.
fn reserved(root: &Path, task_dir: &Path, rel: &Path) -> bool {
    let mut segments = rel.iter();
    if segments
        .next()
        .is_some_and(|first| first.eq_ignore_ascii_case(TICKET_DIR_NAME))
    {
        return true;
    }
    if rel
        .iter()
        .any(|segment| segment.eq_ignore_ascii_case(".git"))
    {
        return true;
    }
    root.join(rel).starts_with(task_dir)
}

/// Where a path that passed rule 1 leads.
struct Place {
    /// The canonical file.
    file: PathBuf,
    /// What git must answer for another spelling of the path, when the asked
    /// one is not the canonical one.
    also: Option<Also>,
    meta: Metadata,
}

/// Rule 4, once more: asked about `spelling`, git must list `name`.
#[derive(Clone)]
struct Also {
    spelling: OsString,
    name: Vec<u8>,
}

/// Rules 2 and 3 on disk: the regular file `path` leads to, inside the root
/// and outside the reserved places.
fn locate(root: &Path, task_dir: &Path, path: &str) -> Option<Place> {
    let rel = Path::new(path);
    if !plain_relative(path) || reserved(root, task_dir, rel) {
        return None;
    }
    let asked = root.join(rel);
    let file = asked.canonicalize().ok()?;
    let real = file.strip_prefix(root).ok()?;
    if reserved(root, task_dir, real) {
        return None;
    }
    // Of the canonical path, so this is the file itself, never a link.
    let meta = std::fs::symlink_metadata(&file).ok()?;
    if !meta.is_file() {
        return None;
    }
    let also = if file == asked {
        None
    } else {
        let name = match before_symlink(root, rel)? {
            // The target is another file: it must be visible itself. Up to
            // the link, the spelling is the file system's.
            Some(folder) if folder.canonicalize().ok()? == folder => os_bytes(real.as_os_str()),
            Some(_) => return None,
            // The same entry in another spelling. Git may list a folder in
            // the case it was asked in, and not see then that it ignores
            // it; so what counts is its answer for the real spelling. That
            // is the asked name only for a Unicode form (macOS).
            None => path.as_bytes().to_vec(),
        };
        let spelling = real.as_os_str().to_os_string();
        Some(Also { spelling, name })
    };
    Some(Place { file, also, meta })
}

/// The folder that holds the first symlink among the segments of `rel`, if
/// there is one; nothing when a segment cannot be looked at.
fn before_symlink(root: &Path, rel: &Path) -> Option<Option<PathBuf>> {
    let mut at = root.to_path_buf();
    for segment in rel.iter() {
        let next = at.join(segment);
        if std::fs::symlink_metadata(&next).ok()?.is_symlink() {
            return Some(Some(at));
        }
        at = next;
    }
    Some(None)
}

/// A file the path rule let through, and what is in it.
struct Opened {
    place: Place,
    /// Of the handle `bytes` were read from.
    meta: Metadata,
    bytes: Vec<u8>,
}

const READ_ONLY: &str = "it is read-only";
const NOT_UTF8: &str = "it is not UTF-8 text";

impl Opened {
    fn describe(self, path: &str) -> DocFile {
        DocFile {
            path: path.to_string(),
            stamp: stamp(&self.meta),
            edit_refused: self.edit_refused(path),
            bytes: self.bytes,
        }
    }

    /// Why [`write`] refuses the file at `path`.
    fn edit_refused(&self, path: &str) -> Option<&'static str> {
        let real = self.place.file.to_string_lossy();
        if !is_markdown(path) {
            Some("it is not a markdown document")
        } else if !is_markdown(&real) {
            Some("it is a link to a file that is not markdown")
        } else if hard_links(&self.meta) > 1 {
            Some("it has a second name (a hard link), which a save would leave behind")
        } else if self.meta.permissions().readonly() {
            Some(READ_ONLY)
        } else if self.bytes.len() > DOC_TEXT_MAX_BYTES {
            Some("it is over 1 MiB")
        } else if std::str::from_utf8(&self.bytes).is_err() {
            Some(NOT_UTF8)
        } else {
            None
        }
    }
}

#[cfg(unix)]
fn hard_links(meta: &Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.nlink()
}

#[cfg(not(unix))]
fn hard_links(_: &Metadata) -> u64 {
    1
}

/// Open the file at `path`, by the path rule.
fn open(root: &Path, task_dir: &Path, path: &str) -> Result<Opened, TicketError> {
    // 1 and 2, then git on the asked path (4), then the disk (3).
    if !plain_relative(path) || reserved(root, task_dir, Path::new(path)) {
        return Err(not_readable());
    }
    let lists = |spelling: &OsStr, name: &[u8]| {
        listed_exactly(root, &[spelling]).is_ok_and(|found| found.contains(name))
    };
    if !lists(OsStr::new(path), path.as_bytes()) {
        return Err(not_readable());
    }
    let place = locate(root, task_dir, path).ok_or_else(not_readable)?;
    if let Some(also) = &place.also {
        if !lists(&also.spelling, &also.name) {
            return Err(not_readable());
        }
    }
    take(root, task_dir, path, place)
}

/// How often [`take`] looks at a file that is replaced under it.
const SWAPPED_TRIES: u32 = 10;

/// Read what is at `place`, where `path` leads.
fn take(root: &Path, task_dir: &Path, path: &str, place: Place) -> Result<Opened, TicketError> {
    let unreadable = |err: std::io::Error| match err.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => not_readable(),
        _ => TicketError::new(ErrorKind::Io, format!("cannot read {path}: {err}")),
    };
    // The file that was checked, not one swapped in between the check and the
    // open. Where a save put a new file in place of the old one, the path
    // still leads to the same place: look again.
    let mut tries = 0;
    let (file, meta) = loop {
        let file = File::open(&place.file).map_err(unreadable)?;
        let meta = file.metadata().map_err(unreadable)?;
        let now = locate(root, task_dir, path).filter(|now| now.file == place.file);
        let Some(now) = now.filter(|_| meta.is_file()) else {
            return Err(not_readable());
        };
        if FileId::of(&now.file) == FileId::from_metadata(&meta) {
            break (file, meta);
        }
        tries += 1;
        if tries == SWAPPED_TRIES {
            return Err(not_readable());
        }
    };
    if meta.len() > DOC_MAX_BYTES as u64 {
        return Err(too_large(path));
    }
    let mut bytes = Vec::new();
    (&file)
        .take(DOC_MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() > DOC_MAX_BYTES {
        return Err(too_large(path));
    }
    Ok(Opened { place, meta, bytes })
}

fn too_large(path: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!(
            "{path} is over the {} limit — open it outside the web UI",
            human_size(DOC_MAX_BYTES as i64)
        ),
    )
    .with_details(json!({ "max_bytes": DOC_MAX_BYTES }))
}

// --- git ---------------------------------------------------------------------

/// What `git ls-files` said.
enum Listing {
    /// Each name once.
    Names(BTreeSet<Vec<u8>>),
    /// Git ran and failed: why, for a human.
    Refused(String),
}

/// `git ls-files` in `root` over `pathspecs`.
fn ls_files<'a>(
    root: &Path,
    pathspecs: impl Iterator<Item = &'a OsStr>,
) -> Result<Listing, TicketError> {
    let args = LS_FILES.iter().map(OsStr::new).chain(pathspecs);
    let out = run_plain_bytes(root, args)?;
    if out.status.success() {
        return Ok(Listing::Names(split_names(&out.stdout)));
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    Ok(Listing::Refused(
        if stderr.contains("not a git repository") {
            "this project is not in a git repository".to_string()
        } else {
            let line = stderr.lines().next().unwrap_or("no message").trim();
            format!("git failed: {line}")
        },
    ))
}

fn split_names(stdout: &[u8]) -> BTreeSet<Vec<u8>> {
    stdout
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

/// Rule 4 for several paths: those names git lists, as it spells them. The
/// caller looks its own up byte for byte.
fn listed_exactly(root: &Path, paths: &[&OsStr]) -> Result<HashSet<Vec<u8>>, TicketError> {
    let args = std::iter::once(OsStr::new("--literal-pathspecs"))
        .chain(LS_FILES.iter().map(OsStr::new))
        .chain(paths.iter().copied());
    let out = run_plain_bytes(root, args)?;
    if !out.status.success() {
        return Err(not_readable());
    }
    Ok(split_names(&out.stdout).into_iter().collect())
}

fn launch_reason(err: &TicketError) -> String {
    format!("git does not run: {}", err.message)
}

/// `[docs] exclude` of `.ticket/config.toml`.
fn exclude_patterns(root: &Path) -> Result<Vec<String>, TicketError> {
    Ok(read_config(root)?
        .and_then(|config| config.docs)
        .map(|docs| docs.exclude)
        .unwrap_or_default())
}

/// The names `[docs] exclude` leaves; `None` without a pattern, which
/// excludes nothing.
fn not_excluded(
    root: &Path,
    patterns: &[String],
) -> Result<Option<BTreeSet<Vec<u8>>>, TicketError> {
    if patterns.is_empty() {
        return Ok(None);
    }
    let refused = |pattern: &str, why: &str| {
        TicketError::new(
            ErrorKind::Invalid,
            format!(
                "[docs] exclude in .ticket/config.toml: {pattern:?} is not a pattern git \
                 takes ({why}) — write a folder or a glob relative to the project root"
            ),
        )
    };
    // As a pathspec, nothing would exclude everything.
    if let Some(empty) = patterns.iter().find(|pattern| pattern.trim().is_empty()) {
        return Err(refused(empty, "it is empty"));
    }
    if let Some(nul) = patterns.iter().find(|pattern| pattern.contains('\0')) {
        return Err(refused(nul, "it has a NUL"));
    }
    let run = |patterns: &[String]| {
        let excludes: Vec<OsString> = patterns
            .iter()
            .map(|pattern| OsString::from(format!(":(exclude,glob){pattern}")))
            .collect();
        ls_files(
            root,
            MARKDOWN
                .iter()
                .map(OsStr::new)
                .chain(excludes.iter().map(OsString::as_os_str)),
        )
    };
    match run(patterns)? {
        Listing::Names(names) => Ok(Some(names)),
        Listing::Refused(why) => {
            for pattern in patterns {
                if let Listing::Refused(why) = run(std::slice::from_ref(pattern))? {
                    return Err(refused(pattern, &why));
                }
            }
            Err(TicketError::new(
                ErrorKind::Io,
                format!("cannot list the documents: {why}"),
            ))
        }
    }
}

// --- entries -----------------------------------------------------------------

/// The list entry of a located document; `None` when its file went away.
fn entry(path: String, place: &Place, shown: &Option<BTreeSet<Vec<u8>>>) -> Option<DocEntry> {
    let mut head = Vec::new();
    File::open(&place.file)
        .ok()?
        .take(TITLE_WINDOW as u64)
        .read_to_end(&mut head)
        .ok()?;
    Some(DocEntry {
        title: title_of(&head),
        size: place.meta.len(),
        stamp: stamp(&place.meta),
        excluded: shown
            .as_ref()
            .is_some_and(|shown| !shown.contains(path.as_bytes())),
        path,
    })
}

/// Modification time in nanoseconds and size.
pub fn stamp(meta: &Metadata) -> String {
    let nanos = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    format!("{nanos}-{}", meta.len())
}

#[cfg(unix)]
fn os_bytes(name: &OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    name.as_bytes().to_vec()
}

#[cfg(not(unix))]
fn os_bytes(name: &OsStr) -> Vec<u8> {
    name.to_string_lossy().replace('\\', "/").into_bytes()
}
