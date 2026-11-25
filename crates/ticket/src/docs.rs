//! The project documents (TCK-k59a, TCK-pk5y, TCK-xrwq, SPEC §7
//! "Documents"): which files of the project may be read, the list of its
//! markdown, and the two functions that write one.
//!
//! The files on disk are the authority. Nothing of them is stored.
//!
//! - [`list`] names the markdown git sees in the project: tracked files and
//!   untracked ones that are not ignored. `[docs] exclude` of
//!   `.ticket/config.toml` marks entries the tree leaves out; that is not
//!   access control.
//! - [`read_from`] is the **one** answer to "may this path be read, and what
//!   is in it" (the path rule below), and [`read`] is it without a document
//!   the request comes from. Every read goes through it.
//! - [`ignored_links`] says which of its links a document opens by the
//!   exception of rule 4.
//! - [`write`] replaces the text of a document, if it still is the one the
//!   caller has.
//! - [`create`] makes a new one, where the list will show it.
//!
//! No git command that changes the project's repository is run. None needs
//! the store: they take a root and a task dir, and no caller may hold a
//! project's mutex across them.
//!
//! ## The path rule
//!
//! 1. The path is relative to the root, `/`-separated, with no empty, `.`
//!    or `..` segment, no NUL and no `\`.
//! 2. It is not in the task dir, not in `.ticket/`, and has no `.git`
//!    segment.
//! 3. It resolves to a regular file inside the root. Where a symlink leads
//!    elsewhere, rules 2 and 4 hold for the target too, so that a visible
//!    symlink cannot open an ignored file.
//! 4. Git lists exactly that path, compared byte for byte: neither a folder
//!    that contains it nor another case counts. On a file system that does
//!    not tell cases apart, git itself may list `Docs/a.md` for `docs/a.md`
//!    (and miss that it ignores it), so the real spelling counts.
//!
//!    **The exception** (TCK-tgxb): git lists exactly that path as one it
//!    ignores, and the document the request comes from links to it
//!    ([`crate::doc_links`]). That document passes the rule without the
//!    exception, so an ignored document's own links open nothing, and is one
//!    that is rendered: markdown, UTF-8, at most [`DOC_TEXT_MAX_BYTES`]. Its
//!    text is what is on disk now. This is for reading alone: what it lets
//!    through is not listed, commented on, written or created. Files in a
//!    repository of their own stay closed: git lists only its folder.
//! 5. It is at most [`DOC_MAX_BYTES`].
//!
//! A path refused by 1 to 4 gets one and the same answer, so that nobody
//! learns whether an ignored file exists. Git is asked first for the same
//! reason: a path that git lists neither way is never looked up on disk, and
//! whether it ignores one is asked only about a path the document links to.
//! So the order is: rules 1 and 2, git on the path, the document and its
//! links, git's ignored files, the disk.
//!
//! ## A path that is not there yet
//!
//! [`create`] has rules of its own ([`name_refusal`], [`reserved_for_new`],
//! [`way`], [`excluded`]), since neither git nor the disk knows the path.
//! They are asked twice, before anything is made and right before the file
//! gets its name, and [`open`] has the last word. Git is asked whether it
//! ignores a path, folder by folder, before that is looked up on disk: an
//! ignored file that is there and one that is not get the same answer.

use std::collections::{BTreeSet, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::UNIX_EPOCH;

use serde::Serialize;
use serde_json::json;
use tempfile::NamedTempFile;

use crate::assets::human_size;
use crate::consts::{ASSET_MAX_BYTES, TICKET_DIR_NAME};
use crate::doc_links::linked_paths;
use crate::doc_text;
use crate::error::{ErrorKind, TicketError};
use crate::hashes::{canonicalize_document, file_hash};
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

/// The longest path and the longest name in it that [`create`] takes, in
/// bytes: what file systems take.
const PATH_MAX_BYTES: usize = 1024;
const NAME_MAX_BYTES: usize = 255;

/// Held from the last look at a document to its replacement or removal.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// `git ls-files`: tracked, and untracked but not ignored; NUL-terminated.
const LS_FILES: &[&str] = &["ls-files", "-co", "--exclude-standard", "-z", "--"];

/// `git ls-files`: untracked because ignored; NUL-terminated.
const LS_IGNORED: &[&str] = &["ls-files", "-o", "-i", "--exclude-standard", "-z", "--"];

/// The most bytes of paths [`ignored_links`] gives git at once.
const ARGS_MAX_BYTES: usize = 128 * 1024;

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

/// A file [`read_from`] opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocFile {
    pub path: String,
    pub stamp: String,
    pub bytes: Vec<u8>,
    /// Why [`write`] refuses it, as far as it shows without trying;
    /// completes "cannot be edited here: …".
    pub edit_refused: Option<&'static str>,
    /// The document that links to it, when git ignores it: it is there to be
    /// read and nothing else.
    pub linked_from: Option<String>,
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

/// Read the file at `path`, if the path rule (module docs) lets it be read
/// without its exception.
pub fn read(root: &Path, task_dir: &Path, path: &str) -> Result<DocFile, TicketError> {
    read_from(root, task_dir, path, None)
}

/// Read the file at `path`, if the path rule (module docs) lets it be read.
/// `from` is the document the request comes from, if it says so; it is looked
/// at only when the rule without its exception refuses.
///
/// What is read is what was checked: the file is opened once, its size and
/// stamp come from that handle, and after the open the path must still lead
/// to that same file.
pub fn read_from(
    root: &Path,
    task_dir: &Path,
    path: &str,
    from: Option<&str>,
) -> Result<DocFile, TicketError> {
    let refused = match open(root, task_dir, path, None) {
        Err(err) if err.kind == ErrorKind::NotFound => err,
        found => return Ok(found?.describe(path)),
    };
    let Some(from) = from.filter(|_| may_ask(root, task_dir, path)) else {
        return Err(refused);
    };
    let document = open(root, task_dir, from, None).ok();
    let Some(links) = document.and_then(|document| links_of(from, &document.bytes)) else {
        return Err(refused);
    };
    let file = open(root, task_dir, path, Some(&links))?.describe(path);
    Ok(DocFile {
        linked_from: Some(from.to_string()),
        ..file
    })
}

/// The paths of git-ignored files that `file` links to and that
/// [`read_from`] opens from it, sorted; none of what is not rendered.
///
/// Git is asked about paths that are files on disk alone: for a folder it
/// would list all that is in it. When it fails, none is named.
pub fn ignored_links(root: &Path, task_dir: &Path, file: &DocFile) -> Vec<String> {
    let links = match file.linked_from {
        None => links_of(&file.path, &file.bytes).unwrap_or_default(),
        Some(_) => return Vec::new(),
    };
    let found: Vec<(&String, Place)> = links
        .iter()
        .filter_map(|path| Some((path, locate(root, task_dir, path)?)))
        .collect();
    let asked = Listed::of(root, found.iter().map(|(path, _)| OsStr::new(path)));
    // Apart from those: for another spelling git may answer another name.
    let also = found.iter().filter_map(|(_, place)| place.also.as_ref());
    let targets = Listed::of(root, also.map(|also| also.spelling.as_os_str()));
    let (Ok(asked), Ok(targets)) = (asked, targets) else {
        return Vec::new();
    };
    let ignored = found.into_iter().filter(|(path, place)| {
        let path = path.as_bytes();
        let passes = |names: &dyn Fn(&Listed, &[u8]) -> bool| {
            let also = place.also.as_ref();
            names(&asked, path) && also.is_none_or(|also| names(&targets, &also.name))
        };
        let plain = |listed: &Listed, name: &[u8]| listed.visible.contains(name);
        let excepted = |listed: &Listed, name: &[u8]| {
            plain(listed, name) || (links_to(&links, name) && listed.ignored.contains(name))
        };
        !passes(&plain) && passes(&excepted)
    });
    ignored.map(|(path, _)| path.clone()).collect()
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

    let found = open(root, task_dir, path, None)?;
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
    let temp = complete_file(folder, new.as_bytes(), None).map_err(|err| failed("write", err))?;
    let (place, meta) = {
        let _one = one_at_a_time();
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
    sync_folder(folder);
    let bytes = new.into_bytes();
    Ok(Opened { place, meta, bytes }.describe(path))
}

/// Make a document at `path` with the canonical text of `content`.
///
/// - Where nothing is, and where [`list`] will show it: the rules are the
///   module docs'. A path that is taken is a conflict; the other refusals
///   say why. Missing folders are made.
/// - Nothing is left of what is refused or fails: no file, no folder.
/// - The file is complete when it appears. Its mode is the umask's.
/// - Of two at once for one path one succeeds: the rename replaces nothing.
pub fn create(
    root: &Path,
    task_dir: &Path,
    path: &str,
    content: &str,
) -> Result<DocFile, TicketError> {
    let refused = |why: &str| Err(not_creatable(path, why));
    let failed = |err: std::io::Error| match err.kind() {
        std::io::ErrorKind::PermissionDenied => {
            not_creatable(path, "its folder cannot be written to")
        }
        std::io::ErrorKind::NotFound => not_creatable(path, MOVED),
        std::io::ErrorKind::InvalidFilename => not_creatable(path, "its path is too long"),
        _ => TicketError::new(ErrorKind::Io, format!("cannot create {path}: {err}")),
    };
    if let Some(why) = name_refusal(path) {
        return refused(why);
    }
    if reserved_for_new(root, task_dir, Path::new(path)) {
        return refused(RESERVED);
    }
    let text = canonicalize_document(content);
    if text.len() > DOC_TEXT_MAX_BYTES {
        return refused("it would be over 1 MiB");
    }
    let Way {
        mut folder,
        missing,
        name,
        taken,
    } = way(root, task_dir, path)?;
    if taken {
        return Err(exists(path));
    }
    if excluded(root, path)? {
        return refused("[docs] exclude in .ticket/config.toml hides it from the documents");
    }

    // Dropped last, when the temp file is gone.
    let mut made = Made(Vec::new());
    for segment in missing {
        folder.push(segment);
        made.folder(&folder).map_err(failed)?;
    }
    let temp = complete_file(&folder, text.as_bytes(), Some(0o666)).map_err(failed)?;
    // Once more: the temp file is where it was said to be, and that is where
    // a document may be. (Whether the name is free the rename knows best.)
    let now = way(root, task_dir, path)?;
    if !now.missing.is_empty() || folder.canonicalize().ok().as_ref() != Some(&now.folder) {
        return refused(MOVED);
    }
    let file = now.folder.join(name);
    let saved = temp
        .persist_noclobber(&file)
        .map_err(|err| match err.error.kind() {
            std::io::ErrorKind::AlreadyExists => exists(path),
            _ => failed(err.error),
        })?;
    let Ok(found) = open(root, task_dir, path, None) else {
        let _one = one_at_a_time();
        let ours = saved.metadata().ok();
        let ours = ours.as_ref().and_then(FileId::from_metadata);
        if ours.is_some() && FileId::of(&file) == ours {
            let _ = std::fs::remove_file(&file);
        }
        return refused("git does not list it under that name");
    };
    for made in std::mem::take(&mut made.0) {
        made.parent().map(sync_folder);
    }
    sync_folder(&now.folder);
    Ok(found.describe(path))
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

// --- a path that is not there yet --------------------------------------------

const MOVED: &str = "its folder changed meanwhile";
const RESERVED: &str = "the tickets' folder, .ticket and .git have no documents";

fn not_creatable(path: &str, why: &str) -> TicketError {
    TicketError::new(
        ErrorKind::Invalid,
        format!("{path} cannot be created here: {why}"),
    )
}

/// The refusal of a path where something is already.
fn exists(path: &str) -> TicketError {
    TicketError::new(ErrorKind::Conflict, format!("{path} exists already"))
        .with_details(json!({ "reason": "document_exists", "path": path }))
}

/// Why no new document may have this path, whatever is on disk (the web UI
/// says the same: `lib/newDoc.ts`). What a checkout on another system could
/// not have is refused as well.
fn name_refusal(path: &str) -> Option<&'static str> {
    if !plain_relative(path) {
        return Some("that is not a path inside the project");
    }
    if path.chars().any(char::is_control) {
        return Some("there is a control character in it");
    }
    if path.len() > PATH_MAX_BYTES || path.split('/').any(|name| name.len() > NAME_MAX_BYTES) {
        return Some("it is too long");
    }
    if path.split('/').any(|name| name.trim() != name) {
        return Some("a name in it starts or ends with a space");
    }
    if path.split('/').any(|name| name.ends_with('.')) {
        return Some("a name in it ends with a dot");
    }
    if !is_markdown(path) {
        return Some("its name does not end in .md or .markdown");
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    if name.rfind('.') == Some(0) {
        return Some("it has no name before its ending");
    }
    None
}

/// Rule 2 for a new path: the task dir in any case too, since it may not be
/// there yet to be recognized by.
fn reserved_for_new(root: &Path, task_dir: &Path, rel: &Path) -> bool {
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    reserved(root, task_dir, rel)
        || task_dir
            .strip_prefix(root)
            .is_ok_and(|task_dir| lower(rel).starts_with(lower(task_dir)))
}

/// Where a new document goes.
struct Way<'a> {
    /// The last folder on the way that is there; canonical.
    folder: PathBuf,
    /// Those to be made in it, in order.
    missing: Vec<&'a str>,
    name: &'a str,
    /// Something is there.
    taken: bool,
}

/// The way to the new `path`. Refused when git ignores it, or when a folder
/// on the way is none git looks into.
fn way<'a>(root: &Path, task_dir: &Path, path: &'a str) -> Result<Way<'a>, TicketError> {
    let refused = |why: &str| not_creatable(path, why);
    let not_ignored = |asked: &str| match ignored(root, asked) {
        Ok(false) => Ok(()),
        Ok(true) => Err(refused("git ignores it, so it would not show")),
        Err(why) => Err(refused(&why)),
    };
    let look = |at: &Path| match std::fs::symlink_metadata(at) {
        Ok(meta) => Ok(Some(meta)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(refused(&format!("it cannot be looked up ({err})"))),
    };

    let mut folder = root.to_path_buf();
    let mut missing: Vec<&str> = Vec::new();
    for (end, _) in path.match_indices('/') {
        let asked = &path[..end];
        let segment = asked.rsplit('/').next().unwrap_or(asked);
        if !missing.is_empty() {
            missing.push(segment);
            continue;
        }
        not_ignored(asked)?;
        let next = folder.join(segment);
        let Some(meta) = look(&next)? else {
            missing.push(segment);
            continue;
        };
        if meta.is_symlink() {
            // Git has the link, and nothing behind it.
            return Err(refused(&format!("{asked} is a link")));
        }
        if !meta.is_dir() {
            return Err(refused(&format!("{asked} is a file")));
        }
        let real = next
            .canonicalize()
            .map_err(|err| refused(&format!("it cannot be looked up ({err})")))?;
        let rel = real.strip_prefix(root).ok();
        let Some(rel) = rel.filter(|_| real.parent() == Some(&folder)) else {
            return Err(refused(MOVED));
        };
        if reserved_for_new(root, task_dir, rel) {
            return Err(refused(RESERVED));
        }
        // Another Unicode form is git's and `open`'s to judge.
        let spelled = real.file_name().unwrap_or_default().to_string_lossy();
        if spelled != segment && spelled.to_lowercase() == segment.to_lowercase() {
            return Err(refused(&format!("{asked} is called {spelled}")));
        }
        if look(&real.join(".git"))?.is_some() {
            return Err(refused(&format!("{asked} is a git repository of its own")));
        }
        folder = real;
    }
    not_ignored(path)?;
    if let Some(why) = submodule_refusal(root, path) {
        return Err(refused(&why));
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    Ok(Way {
        taken: missing.is_empty() && look(&folder.join(name))?.is_some(),
        folder,
        missing,
        name,
    })
}

/// Whether a rule of git's ignores `path`, be it there or not, or why git
/// cannot say. Tracked files are no exception: `*` in a name would stand for
/// all of them.
fn ignored(root: &Path, path: &str) -> Result<bool, String> {
    check_ignore(root, &["--no-index"], path)
}

/// Why no file of this repository can be at `path`: a submodule is there,
/// checked out or not. Only git's index knows.
fn submodule_refusal(root: &Path, path: &str) -> Option<String> {
    check_ignore(root, &[], path).err()
}

fn check_ignore(root: &Path, options: &[&str], path: &str) -> Result<bool, String> {
    // As `./…`, nothing in it is magic or an option.
    let path = format!("./{path}");
    let args = ["check-ignore", "-q"].iter().chain(options);
    let args = args.copied().chain(["--", path.as_str()]);
    let out = run_plain_bytes(root, args).map_err(|err| launch_reason(&err))?;
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ if String::from_utf8_lossy(&out.stderr).contains(" is in submodule ") => {
            Err("it is in a submodule, a git repository of its own".to_string())
        }
        _ => Err(git_reason(&out.stderr)),
    }
}

/// Whether `[docs] exclude` would hide `path`. Git matches files only, so it
/// is asked about one in a repository of its own, elsewhere.
fn excluded(root: &Path, path: &str) -> Result<bool, TicketError> {
    let patterns = exclude_patterns(root)?;
    if patterns.is_empty() {
        return Ok(false);
    }
    let failed = |why: String| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot try [docs] exclude on {path}: {why}"),
        )
    };
    let scratch = tempfile::tempdir().map_err(|err| failed(err.to_string()))?;
    let at = scratch.path();
    let out = run_plain_bytes(at, ["init", "-q", "--template="])?;
    if !out.status.success() {
        return Err(failed(git_reason(&out.stderr)));
    }
    // Nothing is ignored here, whatever the user ignores everywhere.
    for (file, text) in [(".git/info/exclude", "!*\n"), (path, "")] {
        let file = at.join(file);
        let folder = file.parent().unwrap_or(at);
        std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&file, text))
            .map_err(|err| failed(err.to_string()))?;
    }
    let shown = not_excluded(at, &patterns)?;
    Ok(shown.is_some_and(|shown| shown.is_empty()))
}

/// The folders [`create`] made, removed again unless it succeeds. One that
/// something was put into stays, and so does what a link now leads to.
struct Made(Vec<PathBuf>);

impl Made {
    fn folder(&mut self, at: &Path) -> std::io::Result<()> {
        match std::fs::create_dir(at) {
            Ok(()) => self.0.push(at.to_path_buf()),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
        Ok(())
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        for folder in self.0.iter().rev() {
            if folder.canonicalize().is_ok_and(|real| real == *folder) {
                let _ = std::fs::remove_dir(folder);
            }
        }
    }
}

// --- putting a file in place -------------------------------------------------

fn one_at_a_time() -> MutexGuard<'static, ()> {
    ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A file with `bytes` in `folder`, complete on disk, to be renamed: neither
/// a document nor, for longer than that takes, a file git lists. `mode` is
/// before the umask; else it is the owner's alone.
fn complete_file(folder: &Path, bytes: &[u8], mode: Option<u32>) -> std::io::Result<NamedTempFile> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".ticket-doc-").suffix(".tmp");
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = mode;
    let mut temp = builder.tempfile_in(folder)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

/// Best effort: not every file system syncs a folder.
fn sync_folder(folder: &Path) {
    let _ = File::open(folder).and_then(|folder| folder.sync_all());
}

// --- the file at a path ------------------------------------------------------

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
    if !may_ask(root, task_dir, path) {
        return None;
    }
    let rel = Path::new(path);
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
            linked_from: None,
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

/// Rules 1 and 2, of the path alone.
fn may_ask(root: &Path, task_dir: &Path, path: &str) -> bool {
    plain_relative(path) && !reserved(root, task_dir, Path::new(path))
}

/// Open the file at `path`, by the path rule; with the `links` of the
/// document the request comes from, its exception too.
fn open(
    root: &Path,
    task_dir: &Path,
    path: &str,
    links: Option<&BTreeSet<String>>,
) -> Result<Opened, TicketError> {
    // 1 and 2, then git on the asked path (4), then the disk (3).
    if !may_ask(root, task_dir, path) {
        return Err(not_readable());
    }
    let lists = |spelling: &OsStr, name: &[u8]| {
        let names =
            |command| names_of(root, command, &[spelling]).is_ok_and(|found| found.contains(name));
        links.is_some_and(|links| links_to(links, name) && names(LS_IGNORED)) || names(LS_FILES)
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

/// Where the document at `path` leads; `None` for what is not rendered.
fn links_of(path: &str, bytes: &[u8]) -> Option<BTreeSet<String>> {
    if !is_markdown(path) || bytes.len() > DOC_TEXT_MAX_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    Some(linked_paths(path, text))
}

fn links_to(links: &BTreeSet<String>, name: &[u8]) -> bool {
    std::str::from_utf8(name).is_ok_and(|name| links.contains(name))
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
    Ok(Listing::Refused(git_reason(&out.stderr)))
}

/// Why git failed, for a human.
fn git_reason(stderr: &[u8]) -> String {
    let stderr = String::from_utf8_lossy(stderr);
    if stderr.contains("not a git repository") {
        "this project is not in a git repository".to_string()
    } else {
        let line = stderr.lines().next().unwrap_or("no message").trim();
        format!("git failed: {line}")
    }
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
    names_of(root, LS_FILES, paths)
}

/// What `command` ([`LS_FILES`], [`LS_IGNORED`]) lists of `paths`.
fn names_of(
    root: &Path,
    command: &[&str],
    paths: &[&OsStr],
) -> Result<HashSet<Vec<u8>>, TicketError> {
    let args = std::iter::once(OsStr::new("--literal-pathspecs"))
        .chain(command.iter().map(OsStr::new))
        .chain(paths.iter().copied());
    let out = run_plain_bytes(root, args)?;
    if !out.status.success() {
        return Err(not_readable());
    }
    Ok(split_names(&out.stdout).into_iter().collect())
}

/// What git lists of many paths: those it sees, and of the others those it
/// ignores.
struct Listed {
    visible: HashSet<Vec<u8>>,
    ignored: HashSet<Vec<u8>>,
}

impl Listed {
    fn of<'a>(root: &Path, paths: impl Iterator<Item = &'a OsStr>) -> Result<Self, TicketError> {
        let mut paths: Vec<&OsStr> = paths.collect();
        let visible = names_of_many(root, LS_FILES, &paths)?;
        paths.retain(|path| !visible.contains(&os_bytes(path)));
        let ignored = names_of_many(root, LS_IGNORED, &paths)?;
        Ok(Listed { visible, ignored })
    }
}

/// [`names_of`], of no more at once than an argument list takes.
fn names_of_many(
    root: &Path,
    command: &[&str],
    paths: &[&OsStr],
) -> Result<HashSet<Vec<u8>>, TicketError> {
    let mut names = HashSet::new();
    let mut rest = paths;
    while !rest.is_empty() {
        let mut room = ARGS_MAX_BYTES;
        let fitting = rest.iter().take_while(|path| {
            let fits = path.len() < room;
            room = room.saturating_sub(path.len() + 1);
            fits
        });
        let (batch, later) = rest.split_at(fitting.count().max(1));
        names.extend(names_of(root, command, batch)?);
        rest = later;
    }
    Ok(names)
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
