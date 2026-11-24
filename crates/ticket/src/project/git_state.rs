//! The git state of a project's checkout, read from FILES (TCK-0134) —
//! never a `git` subprocess, the [`super::worktree`] rule: this runs at the
//! top of every mutation and on every SSE watcher tick.
//!
//! [`fingerprint`] condenses `HEAD` and `ORIG_HEAD` into one opaque string
//! `{ref-or-"detached"}@{sha} orig={orig}`:
//!
//! - walk up from the project root to the first `.git` (directory or file;
//!   a linked worktree's per-worktree gitdir and common dir come from
//!   [`super::worktree::git_dirs`]);
//! - `<gitdir>/HEAD`: `ref: <name>` resolves from the loose
//!   `<commondir>/<name>` (then `<gitdir>/<name>` — per-worktree refs),
//!   then from the `<commondir>/packed-refs` line naming it (the parsed
//!   file is cached per path and re-read only when its mtime or size
//!   moves). An unresolvable ref is `unborn`; anything else in `HEAD` is a
//!   detached sha. With a `<commondir>/reftable/` directory the sha is
//!   `reftable:<hash of tables.list>` — any ref write changes it, which
//!   over-triggers harmlessly;
//! - `ORIG_HEAD` is the trimmed `<gitdir>/ORIG_HEAD`, or `none`.
//!
//! Any read failure answers `None` — "no git logic", never an error.
//! [`MoveClass::between`] classifies the change between two fingerprints;
//! [`pulled_since`] reads `<gitdir>/logs/HEAD` (the reflog) to tell a pull
//! from a commit of our own.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use super::worktree::{git_dirs, GitDirs};

/// Size cap for `HEAD`, `ORIG_HEAD` and loose ref reads (one line each).
const REF_FILE_MAX_BYTES: u64 = 4 * 1024;

/// Size cap for `packed-refs` (a personal repository's is kilobytes).
const PACKED_REFS_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// How much of the end of `logs/HEAD` is read (some 300 moves).
const REFLOG_TAIL_BYTES: u64 = 64 * 1024;

/// The fingerprint of the repository holding `root`, or `None` outside git
/// (or on any read failure).
pub fn fingerprint(root: &Path) -> Option<String> {
    let dirs = find_git_dirs(root)?;
    let head = read_small(&dirs.gitdir.join("HEAD"))?;
    let head = head.trim();
    let (name, sha) = match head.strip_prefix("ref:") {
        Some(name) => {
            let name = name.trim();
            if name.is_empty() {
                return None;
            }
            let sha = if dirs.commondir.join("reftable").is_dir() {
                reftable_marker(&dirs.commondir)?
            } else {
                resolve_ref(&dirs, name).unwrap_or_else(|| "unborn".to_string())
            };
            (name.to_string(), sha)
        }
        None if is_object_name(head) => ("detached".to_string(), head.to_string()),
        None => return None,
    };
    let orig = match fs::metadata(dirs.gitdir.join("ORIG_HEAD")) {
        Ok(_) => read_small(&dirs.gitdir.join("ORIG_HEAD"))?
            .trim()
            .to_string(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => "none".to_string(),
        Err(_) => return None,
    };
    let orig = if orig.is_empty() {
        "none".to_string()
    } else {
        orig
    };
    Some(format!("{name}@{sha} orig={orig}"))
}

/// Did a pull, merge or rebase bring `HEAD` from the fingerprint `old` to
/// where it is now on the same ref (TCK-vw7y)? A commit, amend or reset of
/// our own is no pull. `false` whenever it cannot be told (no reflog, a
/// reflog that does not reach back to `old`).
pub fn pulled_since(root: &Path, old: &str) -> bool {
    let Some(now) = fingerprint(root) else {
        return false;
    };
    if MoveClass::between(old, &now) != Some(MoveClass::Advance) {
        return false;
    }
    let (Some((_, old_sha, _)), Some((_, now_sha, _))) = (split(old), split(&now)) else {
        return false;
    };
    find_git_dirs(root)
        .and_then(|dirs| read_tail(&dirs.gitdir.join("logs").join("HEAD")))
        .is_some_and(|log| reflog_pulled(&log, old_sha, now_sha))
}

/// Does `log` (reflog lines `<from> <to> <who> <when>\t<message>`, oldest
/// first) hold a pull, merge or rebase after `HEAD` was last at `old`?
fn reflog_pulled(log: &str, old: &str, now: &str) -> bool {
    let mut pulled = false;
    let mut reached = now;
    for line in log.lines().rev() {
        let (moved, message) = line.split_once('\t').unwrap_or((line, ""));
        let mut shas = moved.split(' ');
        let (Some(from), Some(to)) = (shas.next(), shas.next()) else {
            return false;
        };
        if to != reached {
            return false; // not the moves that led here
        }
        pulled |= ["pull", "merge", "rebase", "commit (merge)"]
            .iter()
            .any(|word| message.starts_with(word));
        if from == old {
            return pulled;
        }
        reached = from;
    }
    false
}

/// The last [`REFLOG_TAIL_BYTES`] of a file.
fn read_tail(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(REFLOG_TAIL_BYTES)))
        .ok()?;
    let mut bytes = Vec::new();
    file.take(REFLOG_TAIL_BYTES).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The first `.git` at or above `root`.
fn find_git_dirs(root: &Path) -> Option<GitDirs> {
    let mut dir = Some(root);
    while let Some(current) = dir {
        if fs::symlink_metadata(current.join(".git")).is_ok() {
            return git_dirs(current);
        }
        dir = current.parent();
    }
    None
}

/// A 40- or 64-hex object name.
fn is_object_name(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn read_small(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > REF_FILE_MAX_BYTES {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// Resolve `name` (`refs/heads/main`): loose in the common dir, loose in
/// the gitdir (per-worktree refs), then `packed-refs`. A symbolic loose
/// ref is followed one level.
fn resolve_ref(dirs: &GitDirs, name: &str) -> Option<String> {
    for base in [&dirs.commondir, &dirs.gitdir] {
        if let Some(text) = read_small(&base.join(name)) {
            let text = text.trim();
            if is_object_name(text) {
                return Some(text.to_string());
            }
            if let Some(target) = text.strip_prefix("ref:") {
                let target = target.trim();
                if target != name && !target.is_empty() {
                    return resolve_loose_or_packed(dirs, target);
                }
            }
        }
    }
    packed_ref(&dirs.commondir, name)
}

fn resolve_loose_or_packed(dirs: &GitDirs, name: &str) -> Option<String> {
    for base in [&dirs.commondir, &dirs.gitdir] {
        if let Some(text) = read_small(&base.join(name)) {
            let text = text.trim();
            if is_object_name(text) {
                return Some(text.to_string());
            }
        }
    }
    packed_ref(&dirs.commondir, name)
}

/// One parsed `packed-refs`: the (mtime, size) it was read at, name → sha.
type PackedRefs = (Option<SystemTime>, u64, HashMap<String, String>);

fn packed_cache() -> &'static Mutex<HashMap<PathBuf, PackedRefs>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, PackedRefs>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// `name`'s sha in `<commondir>/packed-refs` (`None` when absent).
fn packed_ref(commondir: &Path, name: &str) -> Option<String> {
    let path = commondir.join("packed-refs");
    let meta = fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > PACKED_REFS_MAX_BYTES {
        return None;
    }
    let stamp = (meta.modified().ok(), meta.len());
    let mut cache = packed_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let fresh = cache
        .get(&path)
        .is_some_and(|(mtime, len, _)| (*mtime, *len) == stamp);
    if !fresh {
        let text = fs::read_to_string(&path).ok()?;
        cache.insert(path.clone(), (stamp.0, stamp.1, parse_packed_refs(&text)));
    }
    cache.get(&path)?.2.get(name).cloned()
}

/// `<sha> <name>` lines; `#` headers and `^` peeled lines skipped.
fn parse_packed_refs(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter(|line| !line.starts_with('#') && !line.starts_with('^'))
        .filter_map(|line| {
            let (sha, name) = line.split_once(' ')?;
            is_object_name(sha).then(|| (name.trim().to_string(), sha.to_string()))
        })
        .collect()
}

/// The reftable stand-in sha: a hash of `reftable/tables.list`.
fn reftable_marker(commondir: &Path) -> Option<String> {
    let list = fs::read(commondir.join("reftable").join("tables.list")).ok()?;
    let hash = crate::hashes::file_hash(&list);
    Some(format!("reftable:{}", &hash[..hash.len().min(16)]))
}

/// How `HEAD` moved between two fingerprints (SPEC §5.2.1, TCK-0134).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveClass {
    /// The ref name changed, HEAD was detached or re-attached, or a
    /// detached sha moved — a checkout, switch, bisect, a rebase in
    /// progress.
    Switch,
    /// Same ref name, new sha — a pull, merge, commit, reset, a finished
    /// rebase.
    Advance,
    /// Only `ORIG_HEAD` changed (`reset --hard` onto the same commit,
    /// `git stash`).
    Orig,
}

impl MoveClass {
    /// The class of the move `old` → `new`; `None` when they are equal
    /// (or either is not a fingerprint).
    pub fn between(old: &str, new: &str) -> Option<MoveClass> {
        let (old_ref, old_sha, old_orig) = split(old)?;
        let (new_ref, new_sha, new_orig) = split(new)?;
        if old_ref != new_ref || (new_ref == "detached" && old_sha != new_sha) {
            Some(MoveClass::Switch)
        } else if old_sha != new_sha {
            Some(MoveClass::Advance)
        } else if old_orig != new_orig {
            Some(MoveClass::Orig)
        } else {
            None
        }
    }

    /// The spelling in the pause record and warning.
    pub fn as_str(self) -> &'static str {
        match self {
            MoveClass::Switch => "switch",
            MoveClass::Advance => "advance",
            MoveClass::Orig => "orig",
        }
    }
}

/// `(ref, sha, orig)` of a fingerprint.
fn split(fingerprint: &str) -> Option<(&str, &str, &str)> {
    let (head, orig) = fingerprint.split_once(" orig=")?;
    let (name, sha) = head.rsplit_once('@')?;
    Some((name, sha, orig))
}

/// The short display form of a fingerprint's commit (`abc1234`, `unborn`,
/// `reftable`), for the pause warning.
pub fn short_sha(fingerprint: &str) -> String {
    match split(fingerprint) {
        Some((_, sha, _)) if is_object_name(sha) => sha[..7].to_string(),
        Some((_, sha, _)) => sha.split(':').next().unwrap_or(sha).to_string(),
        None => "?".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA_A: &str = "1111111111111111111111111111111111111111";
    const SHA_B: &str = "2222222222222222222222222222222222222222";

    fn repo() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        fs::create_dir_all(base.join(".git/refs/heads")).unwrap();
        (tmp, base)
    }

    #[test]
    fn loose_ref_resolves() {
        let (_tmp, base) = repo();
        fs::write(base.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(base.join(".git/refs/heads/main"), format!("{SHA_A}\n")).unwrap();
        assert_eq!(
            fingerprint(&base).as_deref(),
            Some(format!("refs/heads/main@{SHA_A} orig=none").as_str())
        );
        // A subdirectory walks up to the repository.
        fs::create_dir_all(base.join("docs/tasks")).unwrap();
        assert_eq!(fingerprint(&base.join("docs/tasks")), fingerprint(&base));
    }

    #[test]
    fn packed_refs_fallback_and_refresh() {
        let (_tmp, base) = repo();
        fs::write(base.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            base.join(".git/packed-refs"),
            format!(
                "# pack-refs with: peeled fully-peeled sorted\n{SHA_A} refs/heads/main\n^{SHA_B}\n"
            ),
        )
        .unwrap();
        assert_eq!(
            fingerprint(&base).as_deref(),
            Some(format!("refs/heads/main@{SHA_A} orig=none").as_str())
        );
        // A rewritten packed-refs (different size) is re-read.
        fs::write(
            base.join(".git/packed-refs"),
            format!("{SHA_B} refs/heads/main\n{SHA_A} refs/heads/other-branch\n"),
        )
        .unwrap();
        assert_eq!(
            fingerprint(&base).as_deref(),
            Some(format!("refs/heads/main@{SHA_B} orig=none").as_str())
        );
        // A loose ref wins over the packed one.
        fs::write(base.join(".git/refs/heads/main"), format!("{SHA_A}\n")).unwrap();
        assert!(fingerprint(&base).unwrap().contains(SHA_A));
    }

    #[test]
    fn detached_unborn_and_orig_head() {
        let (_tmp, base) = repo();
        fs::write(base.join(".git/HEAD"), format!("{SHA_A}\n")).unwrap();
        fs::write(base.join(".git/ORIG_HEAD"), format!("{SHA_B}\n")).unwrap();
        assert_eq!(
            fingerprint(&base).as_deref(),
            Some(format!("detached@{SHA_A} orig={SHA_B}").as_str())
        );
        fs::write(base.join(".git/HEAD"), "ref: refs/heads/fresh\n").unwrap();
        fs::remove_file(base.join(".git/ORIG_HEAD")).unwrap();
        assert_eq!(
            fingerprint(&base).as_deref(),
            Some("refs/heads/fresh@unborn orig=none")
        );
    }

    #[test]
    fn linked_worktree_reads_its_own_head_and_the_common_refs() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let common = base.join("main/.git");
        let gitdir = common.join("worktrees/wt");
        fs::create_dir_all(&gitdir).unwrap();
        fs::create_dir_all(common.join("refs/heads")).unwrap();
        fs::write(common.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(common.join("refs/heads/main"), format!("{SHA_A}\n")).unwrap();
        fs::write(common.join("refs/heads/feature"), format!("{SHA_B}\n")).unwrap();
        fs::write(gitdir.join("HEAD"), "ref: refs/heads/feature\n").unwrap();
        fs::write(gitdir.join("commondir"), "../..\n").unwrap();
        let wt = base.join("wt");
        fs::create_dir_all(&wt).unwrap();
        fs::write(wt.join(".git"), "gitdir: ../main/.git/worktrees/wt\n").unwrap();
        assert_eq!(
            fingerprint(&wt).as_deref(),
            Some(format!("refs/heads/feature@{SHA_B} orig=none").as_str())
        );
        assert_eq!(
            fingerprint(&base.join("main")).as_deref(),
            Some(format!("refs/heads/main@{SHA_A} orig=none").as_str())
        );
    }

    #[test]
    fn reftable_marker_stands_in_for_the_sha() {
        let (_tmp, base) = repo();
        fs::write(base.join(".git/HEAD"), "ref: refs/heads/.invalid\n").unwrap();
        fs::create_dir_all(base.join(".git/reftable")).unwrap();
        fs::write(base.join(".git/reftable/tables.list"), "0x01.ref\n").unwrap();
        let first = fingerprint(&base).expect("reftable fingerprint");
        assert!(
            first.starts_with("refs/heads/.invalid@reftable:"),
            "{first}"
        );
        fs::write(base.join(".git/reftable/tables.list"), "0x02.ref\n").unwrap();
        let second = fingerprint(&base).unwrap();
        assert_ne!(first, second);
        assert_eq!(
            MoveClass::between(&first, &second),
            Some(MoveClass::Advance)
        );
    }

    #[test]
    fn malformed_or_missing_is_none() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        // No repository anywhere above a tempdir.
        assert_eq!(fingerprint(&base), None);
        fs::create_dir_all(base.join(".git")).unwrap();
        assert_eq!(fingerprint(&base), None, "no HEAD");
        fs::write(base.join(".git/HEAD"), "garbage\n").unwrap();
        assert_eq!(fingerprint(&base), None, "garbage HEAD");
        fs::write(base.join(".git/HEAD"), "ref:\n").unwrap();
        assert_eq!(fingerprint(&base), None, "empty ref");
        fs::remove_dir_all(base.join(".git")).unwrap();
        fs::write(base.join(".git"), "not a pointer\n").unwrap();
        assert_eq!(fingerprint(&base), None, "malformed .git file");
    }

    #[test]
    fn move_classes() {
        let main_a = format!("refs/heads/main@{SHA_A} orig=none");
        let main_b = format!("refs/heads/main@{SHA_B} orig={SHA_A}");
        let other_a = format!("refs/heads/other@{SHA_A} orig=none");
        let det_a = format!("detached@{SHA_A} orig=none");
        let det_b = format!("detached@{SHA_B} orig=none");
        let main_a_orig = format!("refs/heads/main@{SHA_A} orig={SHA_B}");
        assert_eq!(MoveClass::between(&main_a, &main_a), None);
        assert_eq!(
            MoveClass::between(&main_a, &other_a),
            Some(MoveClass::Switch)
        );
        assert_eq!(MoveClass::between(&main_a, &det_a), Some(MoveClass::Switch));
        assert_eq!(MoveClass::between(&det_a, &main_a), Some(MoveClass::Switch));
        assert_eq!(MoveClass::between(&det_a, &det_b), Some(MoveClass::Switch));
        assert_eq!(
            MoveClass::between(&main_a, &main_b),
            Some(MoveClass::Advance)
        );
        assert_eq!(
            MoveClass::between(&main_a, &main_a_orig),
            Some(MoveClass::Orig)
        );
        assert_eq!(MoveClass::between("junk", &main_a), None);
        assert_eq!(short_sha(&main_a), "1111111");
        assert_eq!(short_sha("refs/heads/x@unborn orig=none"), "unborn");
    }

    /// TCK-vw7y: a pull, merge or rebase since the reconciled commit — not
    /// one before it, and not a commit, amend or reset of our own.
    #[test]
    fn pulled_since_reads_the_reflog() {
        let (_tmp, base) = repo();
        let sha = |digit: char| digit.to_string().repeat(40);
        let old = format!("refs/heads/main@{} orig=none", sha('1'));
        fs::write(base.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::create_dir_all(base.join(".git/logs")).unwrap();
        // `moves`: the reflog (from, to, message); HEAD is the last `to`.
        let pulled = |moves: &[(char, char, &str)]| {
            let log: String = moves
                .iter()
                .map(|(from, to, message)| {
                    format!("{} {} A U <a@b> 1 +0000\t{message}\n", sha(*from), sha(*to))
                })
                .collect();
            let head = sha(moves.last().unwrap().1);
            fs::write(base.join(".git/refs/heads/main"), head).unwrap();
            fs::write(base.join(".git/logs/HEAD"), log).unwrap();
            pulled_since(&base, &old)
        };
        let commit = ('1', '2', "commit: pull and merge in the subject");
        assert!(!pulled(&[commit]));
        assert!(!pulled(&[('1', '2', "commit (amend): x")]));
        assert!(!pulled(&[('1', '2', "reset: moving to 222")]));
        assert!(!pulled(&[('0', '1', "pull: Fast-forward"), commit]));
        for message in [
            "pull: Fast-forward",
            "merge origin/main: Merge made by the 'ort' strategy.",
            "commit (merge): Merge branch 'x'",
            "pull --rebase (finish): returning to refs/heads/main",
            "rebase (finish): returning to refs/heads/main onto 222",
        ] {
            assert!(pulled(&[('1', '2', message)]), "{message}");
        }
        assert!(pulled(&[
            ('1', '2', "pull: Fast-forward"),
            ('2', '3', "commit: x")
        ]));
        assert!(pulled(&[
            commit,
            ('2', '3', "merge origin/main: Fast-forward")
        ]));
        // Not a move of this ref from `old`: unmoved, another branch, a log
        // that does not reach back or does not lead to HEAD.
        assert!(!pulled(&[('0', '1', "pull: Fast-forward")]));
        assert!(!pulled(&[('2', '3', "pull: Fast-forward")]));
        assert!(!pulled(&[
            ('1', '2', "pull: Fast-forward"),
            ('4', '5', "commit: x")
        ]));
        assert!(pulled(&[('1', '2', "pull: Fast-forward")]));
        assert!(!pulled_since(&base, &old.replace("main", "other")));
        fs::remove_file(base.join(".git/logs/HEAD")).unwrap();
        assert!(!pulled_since(&base, &old));
    }
}

#[cfg(test)]
mod fuzz_props {
    //! TCK-w7ea: [`parse_packed_refs`] properties (private, so in-crate):
    //! no panic on any text, and a rendered `packed-refs` file (header,
    //! peeled `^` lines, CRLF endings) parses back to exactly its map.
    use super::*;
    use crate::test_rng::{Rng, ITERATIONS};

    const TOKENS: &[&str] = &[
        "# pack-refs with: peeled fully-peeled sorted \n",
        "^",
        "#",
        " ",
        "\n",
        "\r\n",
        "refs/heads/main",
        "refs/tags/v1",
        "0123456789abcdef0123456789abcdef01234567",
        "deadbeef",
        "\u{e9}",
    ];

    fn gen_sha(rng: &mut Rng) -> String {
        let len = if rng.below(4) == 0 { 64 } else { 40 };
        (0..len)
            .map(|_| char::from(b"0123456789abcdefABCDEF"[rng.below(22)]))
            .collect()
    }

    fn gen_map(rng: &mut Rng) -> (String, HashMap<String, String>) {
        let mut text = String::new();
        if rng.below(2) == 0 {
            text.push_str("# pack-refs with: peeled fully-peeled sorted \n");
        }
        let mut map = HashMap::new();
        for index in 0..rng.below(6) {
            let name = format!(
                "refs/{}/{}{index}",
                rng.pick(&["heads", "tags", "remotes/origin"]),
                rng.pick(&["main", "feature/x", "v1.0", "\u{e9}t\u{e9}", "a-b_c"])
            );
            let sha = gen_sha(rng);
            let eol = rng.pick(&["\n", "\r\n"]);
            text.push_str(&format!("{sha} {name}{eol}"));
            if rng.below(3) == 0 {
                text.push_str(&format!("^{}{eol}", gen_sha(rng)));
            }
            map.insert(name, sha);
        }
        (text, map)
    }

    #[test]
    fn parse_packed_refs_round_trip_no_panic() {
        let mut rng = Rng::new(0x7ea0_0003_2026_1115);
        for index in 0..ITERATIONS {
            let (text, map) = gen_map(&mut rng);
            assert_eq!(
                parse_packed_refs(&text),
                map,
                "iteration {index}: a rendered packed-refs parses back:\n{text:?}"
            );
            let mutated = rng.mutate(&text, TOKENS);
            for (name, sha) in parse_packed_refs(&mutated) {
                assert!(is_object_name(&sha), "{sha:?} for {name:?}");
                assert_eq!(name.trim(), name, "names come back trimmed");
            }
        }
    }
}
