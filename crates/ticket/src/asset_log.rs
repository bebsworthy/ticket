//! The asset event log (TCK-5yyv, SPEC §4.6/§5.2.1) — pure: the
//! `assets.jsonl` ops, the fold, the derived ids and the backfill
//! synthesis, over the shared [`crate::eventlog`] core. No I/O, no SQL:
//! `store/assets.rs` persists, `mirror/eventlog.rs` reads and writes the
//! file.
//!
//! The log carries the *metadata* of a ticket's assets — ids, names,
//! captions, the sha256 of every version, removals — so they travel with
//! the ticket. The bytes stay in `assets/<file>` and git. **No mime**: it
//! is detected from the bytes on each clone, so the detector can change
//! without any log disagreeing.
//!
//! **The fold** ([`fold`]) is a pure function of the event SET:
//!
//! - `asset.add` creates the asset. The same id added twice with the same
//!   file and sha256 keeps the earliest (two clones that adopt one
//!   committed file derive one id); different content under one id is a
//!   log conflict.
//! - `asset.replace` moves the head and adds 1 to the version; a replace to
//!   the current sha256 is a no-op.
//! - `asset.rename` sets the name and records the former one.
//! - `asset.caption` is last-writer-wins.
//! - `asset.remove` and `asset.restore` toggle the tombstone (unlike a
//!   comment's, an asset's removal is not terminal).
//! - an event on an asset whose add has not arrived waits for it.
//!
//! Two live assets on one name ([`FoldState::name_conflicts`]) is a
//! conflict of the set, not of a line: the replay refuses it, and the
//! events that settle it join the set ([`FoldState::name_keeper`] says
//! whose name it stays, TCK-8n07).

use std::collections::{BTreeMap, HashMap};

use serde_json::{Map, Value};

pub use crate::eventlog::next_stamp;
use crate::eventlog::{self, collision, count_field, json_optional, json_string, LogOp};

/// The event-format version this build writes (and reads).
pub const ASSET_LOG_VERSION: u64 = 1;

/// The per-ticket log's file name inside `<ID>-<slug>/` — beside
/// `discussion.jsonl`, never inside `assets/`.
pub const ASSET_LOG: &str = "assets.jsonl";

/// The shortest suffix an asset id carries (`a-7k2m9xq`).
pub const MIN_ASSET_SUFFIX: usize = crate::discussion::MIN_DISCUSSION_SUFFIX;

/// One event of the log.
pub type Event = eventlog::Event<Op>;

/// A parsed `assets.jsonl`.
pub type ParsedLog = eventlog::ParsedLog<Op>;

/// The operations and their payloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Add {
        file: String,
        sha256: String,
        size: i64,
        caption: Option<String>,
    },
    /// `base`: the sha256 the writer replaced.
    Replace {
        sha256: String,
        size: i64,
        base: String,
    },
    /// `from`: the name the writer renamed.
    Rename {
        file: String,
        from: String,
    },
    /// `None` clears.
    Caption {
        caption: Option<String>,
    },
    Remove,
    Restore {
        sha256: String,
        size: i64,
    },
}

impl Op {
    /// The `op` key's value.
    pub fn name(&self) -> &'static str {
        match self {
            Op::Add { .. } => "asset.add",
            Op::Replace { .. } => "asset.replace",
            Op::Rename { .. } => "asset.rename",
            Op::Caption { .. } => "asset.caption",
            Op::Remove => "asset.remove",
            Op::Restore { .. } => "asset.restore",
        }
    }
}

impl LogOp for Op {
    const FILE: &'static str = ASSET_LOG;
    const VERSION: u64 = ASSET_LOG_VERSION;

    fn min_version(&self) -> u64 {
        ASSET_LOG_VERSION
    }

    fn name(&self) -> &'static str {
        Op::name(self)
    }

    fn payload(&self) -> String {
        match self {
            Op::Add {
                file,
                sha256,
                size,
                caption,
            } => format!(
                ",\"file\":{},\"sha256\":{},\"size\":{size},\"caption\":{}",
                json_string(file),
                json_string(sha256),
                json_optional(caption.as_deref())
            ),
            Op::Replace { sha256, size, base } => format!(
                ",\"sha256\":{},\"size\":{size},\"base\":{}",
                json_string(sha256),
                json_string(base)
            ),
            Op::Rename { file, from } => format!(
                ",\"file\":{},\"from\":{}",
                json_string(file),
                json_string(from)
            ),
            Op::Caption { caption } => {
                format!(",\"caption\":{}", json_optional(caption.as_deref()))
            }
            Op::Remove => String::new(),
            Op::Restore { sha256, size } => {
                format!(",\"sha256\":{},\"size\":{size}", json_string(sha256))
            }
        }
    }

    fn parse(
        _version: u64,
        name: &str,
        map: &Map<String, Value>,
    ) -> Result<(Op, &'static [&'static str]), String> {
        Ok(match name {
            "asset.add" => (
                Op::Add {
                    file: file_field(map, "file")?,
                    sha256: sha_field(map, "sha256")?,
                    size: count_field(map, "size")?,
                    caption: caption_field(map)?,
                },
                &["file", "sha256", "size", "caption"],
            ),
            "asset.replace" => (
                Op::Replace {
                    sha256: sha_field(map, "sha256")?,
                    size: count_field(map, "size")?,
                    base: sha_field(map, "base")?,
                },
                &["sha256", "size", "base"],
            ),
            "asset.rename" => (
                Op::Rename {
                    file: file_field(map, "file")?,
                    from: file_field(map, "from")?,
                },
                &["file", "from"],
            ),
            "asset.caption" => (
                Op::Caption {
                    caption: caption_field(map)?,
                },
                &["caption"],
            ),
            "asset.remove" => (Op::Remove, &[]),
            "asset.restore" => (
                Op::Restore {
                    sha256: sha_field(map, "sha256")?,
                    size: count_field(map, "size")?,
                },
                &["sha256", "size"],
            ),
            other => return Err(eventlog::unknown_op(other)),
        })
    }

    fn check_id(&self, id: &str) -> Result<(), String> {
        if is_hash_id(id) {
            Ok(())
        } else {
            Err(format!("\"id\" {id:?} is not an asset id"))
        }
    }
}

/// A file name. It names a path under the ticket's `assets/` directory, so
/// a line whose name could leave it is malformed ([`is_safe_name`]).
fn file_field(map: &Map<String, Value>, key: &str) -> Result<String, String> {
    let file = eventlog::string_field(map, key)?;
    if is_safe_name(&file) {
        Ok(file)
    } else {
        Err(format!("\"{key}\" {file:?} is not a plain file name"))
    }
}

fn sha_field(map: &Map<String, Value>, key: &str) -> Result<String, String> {
    let sha = eventlog::string_field(map, key)?;
    let hex = !sha.is_empty()
        && sha.len() <= 64
        && sha
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
    if hex {
        Ok(sha)
    } else {
        Err(format!("\"{key}\" {sha:?} is not a lowercase sha256"))
    }
}

/// `caption` is always written: a string, or `null` for none.
fn caption_field(map: &Map<String, Value>) -> Result<Option<String>, String> {
    match map.get("caption") {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err("\"caption\" is not a string or null".to_string()),
        None => Err("missing \"caption\"".to_string()),
    }
}

/// A name that stays inside `assets/` on every platform that can hold it:
/// not empty, not a dotfile (so not `.`/`..`), no path separator, no NUL.
/// Looser than [`crate::assets::sanitize_asset_filename`] on purpose — an
/// adopted file keeps whatever name it has on disk.
pub fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\0'])
        && !(cfg!(windows) && name.contains(['\\', ':']))
}

// --- ids ----------------------------------------------------------------------------

/// `a-` + a hash suffix (lowercase Crockford, ≥ 7, with a letter).
pub fn is_hash_id(id: &str) -> bool {
    id.strip_prefix("a-").is_some_and(|suffix| {
        suffix.len() >= MIN_ASSET_SUFFIX && crate::ids::is_hash_suffix(suffix)
    })
}

/// `a-` + 6+ digits: the per-database counter ids before TCK-5yyv, which
/// live on only as aliases.
pub fn is_legacy_id(id: &str) -> bool {
    id.strip_prefix("a-")
        .is_some_and(|digits| digits.len() >= 6 && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// The canonical spelling of a typed asset id (trimmed, lowercase).
pub fn canonical_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

/// The content-derived id of an adopted file or a backfilled row: two
/// clones holding the same file in the same ticket derive the same id. The
/// length never depends on a clone's own asset count (it would split them);
/// only a taken id widens it.
pub fn derive_id(
    ticket: &str,
    filename: &str,
    sha256: &str,
    taken: &dyn Fn(&str) -> bool,
) -> String {
    eventlog::derive_id(
        "a",
        &format!("ticket-asset-id-v1\0{ticket}\0{filename}\0{sha256}"),
        MIN_ASSET_SUFFIX,
        taken,
    )
}

// --- fold -----------------------------------------------------------------------------

/// Parse a whole `assets.jsonl`. Errors name the 1-based line.
pub fn parse_log(bytes: &[u8]) -> Result<ParsedLog, String> {
    eventlog::parse_log(bytes)
}

/// Parse and verify one line (no trailing newline).
pub fn parse_line(line: &str) -> Result<Event, String> {
    eventlog::parse_line(line)
}

/// One asset as the fold sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldAsset {
    pub id: String,
    pub created_at: String,
    pub created_n: i64,
    pub file: String,
    pub sha256: String,
    pub size: i64,
    pub caption: Option<String>,
    /// 1 + the replaces that changed the bytes.
    pub version: i64,
    pub deleted_at: Option<String>,
    /// The last event that acted on the asset.
    pub updated_at: String,
    pub updated_by: Option<String>,
    /// Names it had before, oldest first. Never the current one.
    pub former: Vec<Former>,
    /// The bytes it had, oldest first: one entry per `version`.
    pub versions: Vec<Version>,
}

/// A name an asset no longer has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Former {
    pub name: String,
    /// The stamp of the rename that dropped it.
    pub at: String,
    pub n: i64,
}

/// One version of an asset's bytes: the add, or a replace or restore that
/// moved the head.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Version {
    pub n: i64,
    pub sha256: String,
    pub size: i64,
    pub at: String,
    pub by: Option<String>,
    /// The name the asset had at the time.
    pub name: String,
}

impl FoldAsset {
    /// Were these ever the asset's bytes?
    pub fn had(&self, sha256: &str) -> bool {
        self.versions.iter().any(|version| version.sha256 == sha256)
    }

    fn touch(&mut self, event: &Event) {
        self.updated_at = event.at.clone();
        self.updated_by = event.by.clone();
    }

    /// Move the head; a move to the current bytes changes nothing.
    fn set_bytes(&mut self, sha256: &str, size: i64, event: &Event) -> bool {
        if self.sha256 == sha256 {
            return false;
        }
        self.sha256 = sha256.to_string();
        self.size = size;
        self.version += 1;
        self.versions.push(Version {
            n: self.version,
            sha256: sha256.to_string(),
            size,
            at: event.at.clone(),
            by: event.by.clone(),
            name: self.file.clone(),
        });
        true
    }
}

/// What [`fold`] produced for one ticket's log, add order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoldState {
    pub assets: Vec<FoldAsset>,
}

impl FoldState {
    pub fn asset(&self, id: &str) -> Option<&FoldAsset> {
        self.assets.iter().find(|asset| asset.id == id)
    }

    /// The live assets, add order.
    pub fn live(&self) -> impl Iterator<Item = &FoldAsset> {
        self.assets.iter().filter(|a| a.deleted_at.is_none())
    }

    /// The live asset a reference to `name` means: the one that has the
    /// name, else the one that dropped it last.
    pub fn resolve_name(&self, name: &str) -> Option<&FoldAsset> {
        self.live().find(|asset| asset.file == name).or_else(|| {
            self.live()
                .filter_map(|asset| {
                    let former = asset.former.iter().find(|former| former.name == name)?;
                    Some(((&former.at, former.n), asset))
                })
                .max_by_key(|(dropped, _)| *dropped)
                .map(|(_, asset)| asset)
        })
    }

    /// Names two or more live assets hold, with their ids in add order.
    pub fn name_conflicts(&self) -> Vec<(String, Vec<String>)> {
        let mut holders: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for asset in self.live() {
            holders
                .entry(&asset.file)
                .or_default()
                .push(asset.id.clone());
        }
        holders
            .into_iter()
            .filter(|(_, ids)| ids.len() > 1)
            .map(|(file, ids)| (file.to_string(), ids))
            .collect()
    }

    /// Whose a shared name stays when its file holds `sha256` (`None`: no
    /// file): the holder whose head that is, else one that ever had those
    /// bytes, else any; of equals the one changed last. A pure function of
    /// the set, so every clone picks the same.
    pub fn name_keeper(&self, name: &str, sha256: Option<&str>) -> Option<&FoldAsset> {
        self.live()
            .filter(|asset| asset.file == name)
            .max_by_key(|asset| {
                (
                    sha256.is_some_and(|sha| asset.sha256 == sha),
                    sha256.is_some_and(|sha| asset.had(sha)),
                    &asset.updated_at,
                    &asset.id,
                )
            })
    }
}

/// Rename detection: the `(file, asset id)` pairs among files no asset
/// holds (`files`: name and sha256) and assets whose file is gone. A file
/// can only be an asset that once had its bytes, and a pair must be the
/// only one for both; whatever is ambiguous is left alone.
pub fn pair_renames(files: &[(String, String)], gone: &[&FoldAsset]) -> Vec<(String, String)> {
    let only = |mut hits: Vec<usize>| match (hits.pop(), hits.is_empty()) {
        (Some(hit), true) => Some(hit),
        _ => None,
    };
    let assets_of = |sha: &str| only((0..gone.len()).filter(|i| gone[*i].had(sha)).collect());
    let files_of = |asset: &FoldAsset| {
        only(
            (0..files.len())
                .filter(|i| asset.had(&files[*i].1))
                .collect(),
        )
    };
    files
        .iter()
        .enumerate()
        .filter_map(|(index, (name, sha))| {
            let asset = gone[assets_of(sha)?];
            (files_of(asset)? == index).then(|| (name.clone(), asset.id.clone()))
        })
        .collect()
}

/// Fold a ticket's events (any order, duplicates allowed). The only error
/// is an id collision: one id added with two different contents.
pub fn fold(events: &[Event]) -> Result<FoldState, String> {
    let mut state = FoldState::default();
    // id → (index, the add's eid, file and sha256).
    let mut adds: HashMap<String, (usize, String, String, String)> = HashMap::new();
    for event in eventlog::sort_dedupe(events.iter().cloned()) {
        if let Op::Add {
            file,
            sha256,
            size,
            caption,
        } = &event.op
        {
            if let Some((_, eid, first_file, first_sha)) = adds.get(&event.id) {
                if first_file != file || first_sha != sha256 {
                    return Err(collision(&event.id, eid, &event.eid));
                }
                continue; // two clones adopted one file: the earliest stands
            }
            adds.insert(
                event.id.clone(),
                (
                    state.assets.len(),
                    event.eid.clone(),
                    file.clone(),
                    sha256.clone(),
                ),
            );
            state.assets.push(FoldAsset {
                id: event.id.clone(),
                created_at: event.at.clone(),
                created_n: event.n,
                file: file.clone(),
                sha256: sha256.clone(),
                size: *size,
                caption: caption.clone(),
                version: 1,
                deleted_at: None,
                updated_at: event.at.clone(),
                updated_by: event.by.clone(),
                former: Vec::new(),
                versions: vec![Version {
                    n: 1,
                    sha256: sha256.clone(),
                    size: *size,
                    at: event.at.clone(),
                    by: event.by.clone(),
                    name: file.clone(),
                }],
            });
            continue;
        }
        let Some(asset) = adds
            .get(&event.id)
            .and_then(|(index, ..)| state.assets.get_mut(*index))
        else {
            continue;
        };
        let changed = match &event.op {
            Op::Add { .. } => false,
            Op::Replace { sha256, size, .. } => asset.set_bytes(sha256, *size, &event),
            Op::Rename { file, .. } => {
                if asset.file == *file {
                    false
                } else {
                    let old = std::mem::replace(&mut asset.file, file.clone());
                    asset
                        .former
                        .retain(|former| former.name != old && former.name != *file);
                    asset.former.push(Former {
                        name: old,
                        at: event.at.clone(),
                        n: event.n,
                    });
                    true
                }
            }
            Op::Caption { caption } => {
                asset.caption = caption.clone();
                true
            }
            Op::Remove => {
                let live = asset.deleted_at.is_none();
                if live {
                    asset.deleted_at = Some(event.at.clone());
                }
                live
            }
            Op::Restore { sha256, size } => {
                let removed = asset.deleted_at.take().is_some();
                asset.set_bytes(sha256, *size, &event) || removed
            }
        };
        if changed {
            asset.touch(&event);
        }
    }
    Ok(state)
}

// --- backfill (the v22 migration) --------------------------------------------------------

/// A pre-log asset row, as the migration reads it (its new id already
/// derived).
#[derive(Debug, Clone)]
pub struct LegacyAsset {
    pub id: String,
    pub filename: String,
    pub sha256: String,
    pub size: i64,
    pub caption: Option<String>,
    pub created_at: String,
    pub deleted_at: Option<String>,
}

/// Synthesize the events whose fold reproduces one ticket's rows. `rows`
/// come in creation order. The caption is its own event: a clone's add can
/// lose to another clone's earlier one, its caption cannot. A row the codec
/// could not read back (a stamp or a name no release of ours wrote) gets no
/// events.
pub fn backfill_events(rows: &[LegacyAsset]) -> Vec<Event> {
    let mut drafts: Vec<(String, String, Op)> = Vec::new();
    for row in rows {
        let add = Op::Add {
            file: row.filename.clone(),
            sha256: row.sha256.clone(),
            size: row.size,
            caption: None,
        };
        let removed_at = row
            .deleted_at
            .as_ref()
            .map(|deleted| deleted.clone().max(row.created_at.clone()));
        let readable = |at: &str, op: Op| {
            let line = Event::new(at, 0, &row.id, None, op).line();
            parse_line(line.trim_end()).is_ok()
        };
        if !readable(&row.created_at, add.clone())
            || removed_at
                .as_ref()
                .is_some_and(|at| !readable(at, Op::Remove))
        {
            continue;
        }
        drafts.push((row.created_at.clone(), row.id.clone(), add));
        if let Some(caption) = &row.caption {
            drafts.push((
                row.created_at.clone(),
                row.id.clone(),
                Op::Caption {
                    caption: Some(caption.clone()),
                },
            ));
        }
        if let Some(at) = removed_at {
            drafts.push((at, row.id.clone(), Op::Remove));
        }
    }
    // Stable: generation order survives within one `at`.
    drafts.sort_by(|a, b| a.0.cmp(&b.0));
    let mut sequence = eventlog::Sequencer::default();
    drafts
        .into_iter()
        .map(|(at, id, op)| {
            let n = sequence.next(&at);
            Event::new(&at, n, &id, None, op)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: [&str; 5] = [
        "2026-11-23T10:00:00Z",
        "2026-11-23T10:00:01Z",
        "2026-11-23T10:00:02Z",
        "2026-11-23T10:00:03Z",
        "2026-11-23T10:00:04Z",
    ];
    const A: &str = "a-7k2m9xq";
    const B: &str = "a-9xq7k2m";

    fn sha(digit: char) -> String {
        std::iter::repeat_n(digit, 64).collect()
    }

    fn event(at: &str, n: i64, id: &str, op: Op) -> Event {
        Event::new(at, n, id, Some("Ana".into()), op)
    }

    fn add(at: &str, id: &str, file: &str, digit: char) -> Event {
        event(
            at,
            0,
            id,
            Op::Add {
                file: file.into(),
                sha256: sha(digit),
                size: 4,
                caption: None,
            },
        )
    }

    fn replace(at: &str, id: &str, digit: char) -> Event {
        event(
            at,
            0,
            id,
            Op::Replace {
                sha256: sha(digit),
                size: 9,
                base: sha('0'),
            },
        )
    }

    fn rename(at: &str, id: &str, from: &str, file: &str) -> Event {
        event(
            at,
            0,
            id,
            Op::Rename {
                file: file.into(),
                from: from.into(),
            },
        )
    }

    fn former(name: &str, at: &str) -> Former {
        Former {
            name: name.into(),
            at: at.into(),
            n: 0,
        }
    }

    /// Every op once, on one asset.
    fn full_log() -> Vec<Event> {
        vec![
            add(T[0], A, "shot.png", 'a'),
            event(
                T[1],
                0,
                A,
                Op::Caption {
                    caption: Some("Before".into()),
                },
            ),
            replace(T[1], A, 'b'),
            event(
                T[2],
                0,
                A,
                Op::Rename {
                    file: "after.png".into(),
                    from: "shot.png".into(),
                },
            ),
            event(T[3], 0, A, Op::Remove),
            event(
                T[4],
                0,
                A,
                Op::Restore {
                    sha256: sha('c'),
                    size: 11,
                },
            ),
        ]
    }

    #[test]
    fn every_op_round_trips_and_its_line_is_pinned() {
        for event in full_log() {
            let line = event.line();
            assert_eq!(parse_line(line.trim_end()).expect("parse"), event, "{line}");
        }
        let line = add(T[0], A, "shot.png", 'a').line();
        assert!(line.starts_with("{\"v\":1,\"eid\":\""), "{line}");
        assert!(
            line.ends_with(&format!(
                "\"at\":\"{}\",\"n\":0,\"op\":\"asset.add\",\"id\":\"{A}\",\"by\":\"Ana\",\
                 \"file\":\"shot.png\",\"sha256\":\"{}\",\"size\":4,\"caption\":null}}\n",
                T[0],
                sha('a')
            )),
            "{line}"
        );
    }

    #[test]
    fn the_parser_refuses_what_could_leave_the_assets_directory() {
        for name in ["", ".", "..", "../x.png", "a/b.png", ".env", "a\0b"] {
            let line = add(T[0], A, name, 'a').line();
            let err = parse_line(line.trim_end()).expect_err(name);
            assert!(err.contains("not a plain file name"), "{name:?}: {err}");
        }
        for (op, needle) in [
            (
                Op::Replace {
                    sha256: "XYZ".into(),
                    size: 1,
                    base: sha('a'),
                },
                "not a lowercase sha256",
            ),
            (
                Op::Restore {
                    sha256: sha('a'),
                    size: -1,
                },
                "not a non-negative integer",
            ),
        ] {
            let line = event(T[0], 0, A, op).line();
            let err = parse_line(line.trim_end()).expect_err(needle);
            assert!(err.contains(needle), "{err}");
        }
        // Legacy ids and foreign entities never reach the log.
        for id in ["a-000012", "c-7k2m9xq", "a-7k2"] {
            let line = event(T[0], 0, id, Op::Remove).line();
            assert!(parse_line(line.trim_end()).is_err(), "{id}");
        }
        // Newer formats, unknown ops and unknown keys are refused whole.
        let newer = Event::with_version(2, T[0], 0, A, None, Op::Remove).line();
        assert!(parse_line(newer.trim_end())
            .expect_err("newer")
            .contains("newer ticket"));
    }

    #[test]
    fn the_fold_is_order_independent() {
        let log = full_log();
        let want = fold(&log).expect("fold");
        let asset = want.asset(A).expect("asset");
        assert_eq!(asset.file, "after.png");
        assert_eq!(asset.caption.as_deref(), Some("Before"));
        assert_eq!(asset.sha256, sha('c'));
        assert_eq!((asset.size, asset.version), (11, 3));
        assert_eq!(asset.deleted_at, None);
        assert_eq!(asset.updated_at, T[4]);
        assert_eq!(asset.updated_by.as_deref(), Some("Ana"));
        assert_eq!(asset.former, vec![former("shot.png", T[2])]);
        // Every rotation, reversed and doubled.
        for shift in 0..log.len() {
            let mut shuffled: Vec<Event> = log[shift..]
                .iter()
                .chain(&log[..shift])
                .rev()
                .cloned()
                .collect();
            shuffled.extend(log.iter().cloned());
            assert_eq!(fold(&shuffled).expect("fold"), want, "shift {shift}");
        }
    }

    #[test]
    fn one_file_adopted_twice_converges_and_different_content_collides() {
        let first = add(T[0], A, "shot.png", 'a');
        let second = add(T[2], A, "shot.png", 'a');
        // A replace between the two adds stands: the later add is a no-op.
        let state = fold(&[second.clone(), replace(T[1], A, 'b'), first.clone()]).expect("fold");
        assert_eq!(state.assets.len(), 1);
        assert_eq!(state.assets[0].created_at, T[0]);
        assert_eq!(state.assets[0].sha256, sha('b'));
        for other in [
            add(T[2], A, "shot.png", 'c'),
            add(T[2], A, "other.png", 'a'),
        ] {
            let err = fold(&[first.clone(), other]).expect_err("collision");
            assert!(err.contains("id collision: a-7k2m9xq"), "{err}");
        }
    }

    #[test]
    fn two_live_assets_on_one_name_are_reported_until_one_goes() {
        let log = vec![add(T[0], A, "shot.png", 'a'), add(T[1], B, "shot.png", 'b')];
        assert_eq!(
            fold(&log).expect("fold").name_conflicts(),
            vec![("shot.png".to_string(), vec![A.to_string(), B.to_string()])]
        );
        for way_out in [
            event(T[2], 0, A, Op::Remove),
            event(
                T[2],
                0,
                B,
                Op::Rename {
                    file: "other.png".into(),
                    from: "shot.png".into(),
                },
            ),
        ] {
            let mut log = log.clone();
            log.push(way_out);
            assert!(fold(&log).expect("fold").name_conflicts().is_empty());
        }
    }

    #[test]
    fn a_shared_name_stays_with_the_holder_of_its_bytes() {
        let state = fold(&[
            add("2026-11-20T10:00:00Z", "a-first", "shot.png", 'a'),
            replace("2026-11-20T10:00:01Z", "a-first", 'b'),
            add("2026-11-20T10:00:02Z", "a-second", "shot.png", 'c'),
        ])
        .expect("folds");
        let keeper = |digit: Option<char>| {
            let sha = digit.map(sha);
            state
                .name_keeper("shot.png", sha.as_deref())
                .map(|asset| asset.id.as_str())
        };
        assert_eq!(keeper(Some('b')), Some("a-first"), "its head");
        assert_eq!(keeper(Some('a')), Some("a-first"), "its history");
        assert_eq!(keeper(Some('c')), Some("a-second"));
        assert_eq!(keeper(Some('d')), Some("a-second"), "the latest-changed");
        assert_eq!(keeper(None), Some("a-second"));
        assert!(state.name_keeper("other.png", None).is_none());
    }

    #[test]
    fn a_rename_pairs_only_when_it_is_the_only_one_for_both() {
        let state = fold(&[
            add("2026-11-20T10:00:00Z", "a-first", "a.png", 'a'),
            replace("2026-11-20T10:00:01Z", "a-first", 'b'),
            add("2026-11-20T10:00:02Z", "a-second", "c.png", 'c'),
            add("2026-11-20T10:00:03Z", "a-twin", "d.png", 'c'),
        ])
        .expect("folds");
        let pairs = |files: &[(&str, char)], gone: &[&str]| -> Vec<String> {
            let files: Vec<(String, String)> = files
                .iter()
                .map(|(name, digit)| (name.to_string(), sha(*digit)))
                .collect();
            let gone: Vec<&FoldAsset> = gone.iter().filter_map(|id| state.asset(id)).collect();
            pair_renames(&files, &gone)
                .into_iter()
                .map(|(file, id)| format!("{file}={id}"))
                .collect()
        };
        assert_eq!(pairs(&[("x.png", 'b')], &["a-first"]), ["x.png=a-first"]);
        assert_eq!(
            pairs(&[("x.png", 'a'), ("y.png", 'c')], &["a-first", "a-second"]),
            ["x.png=a-first", "y.png=a-second"],
            "an earlier version's bytes pair too"
        );
        assert!(pairs(&[("x.png", 'd')], &["a-first"]).is_empty());
        assert!(
            pairs(&[("x.png", 'a'), ("y.png", 'b')], &["a-first"]).is_empty(),
            "two files for one asset"
        );
        assert!(
            pairs(&[("x.png", 'c')], &["a-second", "a-twin"]).is_empty(),
            "two assets for one file"
        );
    }

    #[test]
    fn no_ops_do_not_move_the_version_or_the_stamp() {
        let log = vec![
            add(T[0], A, "shot.png", 'a'),
            replace(T[1], A, 'a'),
            event(
                T[2],
                0,
                A,
                Op::Rename {
                    file: "shot.png".into(),
                    from: "shot.png".into(),
                },
            ),
        ];
        let state = fold(&log).expect("fold");
        assert_eq!(state.assets[0].version, 1);
        assert_eq!(state.assets[0].updated_at, T[0]);
        assert!(state.assets[0].former.is_empty());
        // Renamed away and back: the current name is never a former one.
        let mut log = log;
        for (at, file, from) in [(T[3], "b.png", "shot.png"), (T[4], "shot.png", "b.png")] {
            log.push(event(
                at,
                0,
                A,
                Op::Rename {
                    file: file.into(),
                    from: from.into(),
                },
            ));
        }
        let state = fold(&log).expect("fold");
        assert_eq!(state.assets[0].former, vec![former("b.png", T[4])]);
        // An event whose add never arrived waits.
        assert!(fold(&[event(T[0], 0, B, Op::Remove)])
            .expect("fold")
            .assets
            .is_empty());
    }

    #[test]
    fn versions_are_the_changes_of_the_bytes_with_the_name_of_the_time() {
        let state = fold(&full_log()).expect("fold");
        let version = |n, digit, size, at: &str, name: &str| Version {
            n,
            sha256: sha(digit),
            size,
            at: at.into(),
            by: Some("Ana".into()),
            name: name.into(),
        };
        assert_eq!(
            state.assets[0].versions,
            vec![
                version(1, 'a', 4, T[0], "shot.png"),
                version(2, 'b', 9, T[1], "shot.png"),
                version(3, 'c', 11, T[4], "after.png"),
            ]
        );
        // A replace or a restore to the current bytes is no version.
        let state = fold(&[
            add(T[0], A, "shot.png", 'a'),
            replace(T[1], A, 'a'),
            event(T[2], 0, A, Op::Remove),
            event(
                T[3],
                0,
                A,
                Op::Restore {
                    sha256: sha('a'),
                    size: 4,
                },
            ),
        ])
        .expect("fold");
        assert_eq!(
            state.assets[0].versions,
            vec![version(1, 'a', 4, T[0], "shot.png")]
        );
    }

    #[test]
    fn a_name_resolves_to_its_holder_else_to_the_last_live_asset_that_dropped_it() {
        let resolve = |log: &[Event], name: &str| {
            fold(log)
                .expect("fold")
                .resolve_name(name)
                .map(|asset| asset.id.clone())
        };
        // A drops `x`, B takes and drops it.
        let mut log = vec![
            add(T[0], A, "x.png", 'a'),
            rename(T[1], A, "x.png", "a.png"),
            add(T[2], B, "x.png", 'b'),
        ];
        assert_eq!(resolve(&log, "x.png").as_deref(), Some(B), "current wins");
        assert_eq!(resolve(&log, "a.png").as_deref(), Some(A));
        log.push(rename(T[3], B, "x.png", "b.png"));
        assert_eq!(resolve(&log, "x.png").as_deref(), Some(B), "most recent");
        let mut b_gone = log.clone();
        b_gone.push(event(T[4], 0, B, Op::Remove));
        assert_eq!(resolve(&b_gone, "x.png").as_deref(), Some(A), "live only");
        assert_eq!(resolve(&b_gone, "b.png"), None);
        // The other way round: A drops it last.
        let log = vec![
            add(T[0], A, "a.png", 'a'),
            add(T[0], B, "x.png", 'b'),
            rename(T[1], B, "x.png", "b.png"),
            rename(T[2], A, "a.png", "x.png"),
            rename(T[3], A, "x.png", "a.png"),
        ];
        assert_eq!(resolve(&log, "x.png").as_deref(), Some(A));
        assert_eq!(resolve(&log, "y.png"), None);
    }

    #[test]
    fn derived_ids_agree_and_step_aside_when_taken() {
        let free = |_: &str| false;
        let id = derive_id("TCK-k3v9", "shot.png", &sha('a'), &free);
        assert!(is_hash_id(&id), "{id}");
        assert!(!is_legacy_id(&id), "{id}");
        assert_eq!(derive_id("TCK-k3v9", "shot.png", &sha('a'), &free), id);
        assert_ne!(derive_id("TCK-k3v9", "shot.png", &sha('b'), &free), id);
        assert_ne!(derive_id("TCK-k3v8", "shot.png", &sha('a'), &free), id);
        let next = derive_id("TCK-k3v9", "shot.png", &sha('a'), &|taken| taken == id);
        assert!(is_hash_id(&next) && next != id, "{next}");
        assert!(is_legacy_id("a-000012") && !is_hash_id("a-000012"));
    }

    #[test]
    fn the_backfill_folds_back_to_the_rows() {
        let rows = vec![
            LegacyAsset {
                id: A.into(),
                filename: "shot.png".into(),
                sha256: sha('a'),
                size: 4,
                caption: Some("Old".into()),
                created_at: T[0].into(),
                deleted_at: Some(T[2].into()),
            },
            LegacyAsset {
                id: B.into(),
                filename: "shot.png".into(),
                sha256: sha('b'),
                size: 5,
                caption: None,
                created_at: T[0].into(),
                deleted_at: None,
            },
        ];
        let events = backfill_events(&rows);
        assert_eq!(events, backfill_events(&rows), "deterministic");
        let state = fold(&events).expect("fold");
        for (row, asset) in rows.iter().zip(&state.assets) {
            assert_eq!(asset.id, row.id);
            assert_eq!(asset.file, row.filename);
            assert_eq!(asset.caption, row.caption);
            assert_eq!(asset.deleted_at, row.deleted_at);
            assert_eq!(asset.created_at, row.created_at);
            assert_eq!(asset.version, 1);
        }
        // A row the codec cannot read back gets no events.
        let mut odd = rows[0].clone();
        odd.created_at = "yesterday".into();
        assert!(backfill_events(&[odd]).is_empty());
    }
}
