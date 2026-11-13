//! Ticket id rules (TCK-0128, SPEC §4.1) — pure, permanent.
//!
//! An id is `<SHORTCODE>-<suffix>`. New ids carry a **hash suffix**: lowercase
//! Crockford base32 (`0-9a-hjkmnp-tv-z`), at least four characters, longer as
//! the project grows (the birthday bound in [`suffix_len`]), and never all
//! digits. The all-digit shape `<SHORTCODE>-NNNN` is reserved for the
//! **legacy** sequential ids (`TCK-0042`, the pre-TCK-0128
//! `format_ticket_id` shape) that live on as aliases, so an alias can never
//! shadow a live id. Every shape parser accepts both forms.
//!
//! Case: the prefix is upper-cased and the suffix lower-cased
//! ([`canonical`]) — `tck-K3V9` and `TCK-k3v9` name the same ticket. There
//! is deliberately no Crockford `i/l/o` folding: those letters never occur
//! in an issued id, and a folded lookup would only widen typos into hits.

use crate::consts::ID_BIRTHDAY_BUDGET;

/// The Crockford base32 alphabet, lowercase (no `i`, `l`, `o`, `u`).
pub const CROCKFORD: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// The shortest suffix any hash id carries.
pub const MIN_SUFFIX_LEN: usize = 4;

/// The suffix length for a project about to hold its `n`-th ticket (`n` =
/// rows, tombstones included, + 1): the smallest `L ≥ 4` whose birthday
/// collision estimate `n² / (2·32^L)` stays within [`ID_BIRTHDAY_BUDGET`].
/// L=4 up to 724 tickets, 5 up to 4096, 6 up to 23170.
pub fn suffix_len(n: u64) -> usize {
    let n = n as f64;
    let mut len = MIN_SUFFIX_LEN;
    loop {
        let space = 32f64.powi(len as i32);
        if n * n / (2.0 * space) <= ID_BIRTHDAY_BUDGET || len >= 51 {
            return len;
        }
        len += 1;
    }
}

/// Base32-encode `bytes` as a big-endian bit stream, five bits per
/// character; trailing bits that do not fill a character are dropped
/// (8 bytes → 12 chars, a sha256 → 51 chars).
pub fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 8 / 5);
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for byte in bytes {
        buffer = (buffer << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let index = ((buffer >> bits) & 0x1f) as usize;
            out.push(char::from(CROCKFORD[index]));
        }
        buffer &= (1 << bits) - 1;
    }
    out
}

/// One base32 character of the lowercase alphabet.
fn is_crockford(byte: u8) -> bool {
    CROCKFORD.contains(&byte)
}

/// `true` for a hash suffix: ≥ 4 lowercase Crockford characters with at
/// least one letter.
pub fn is_hash_suffix(suffix: &str) -> bool {
    suffix.len() >= MIN_SUFFIX_LEN
        && suffix.bytes().all(is_crockford)
        && suffix.bytes().any(|b| b.is_ascii_lowercase())
}

/// `true` for a legacy suffix: ≥ 4 ASCII digits (`format_ticket_id`'s
/// zero-padded shape, which grows past four digits at 10000).
pub fn is_legacy_suffix(suffix: &str) -> bool {
    suffix.len() >= MIN_SUFFIX_LEN && suffix.bytes().all(|b| b.is_ascii_digit())
}

/// Split an id at its LAST `-` (shortcodes may contain `-`; suffixes never
/// do).
pub fn split(id: &str) -> Option<(&str, &str)> {
    let (prefix, suffix) = id.rsplit_once('-')?;
    (!prefix.is_empty() && !suffix.is_empty()).then_some((prefix, suffix))
}

/// `<shortcode>-<hash suffix>`, exactly (case-sensitive: canonical form).
pub fn is_hash_id(shortcode: &str, id: &str) -> bool {
    id.strip_prefix(shortcode)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(is_hash_suffix)
}

/// `<shortcode>-<4+ digits>`, exactly — the legacy (pre-TCK-0128) shape.
pub fn is_legacy_id(shortcode: &str, id: &str) -> bool {
    id.strip_prefix(shortcode)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(is_legacy_suffix)
}

/// Either id shape for `shortcode`.
pub fn is_ticket_id(shortcode: &str, id: &str) -> bool {
    is_hash_id(shortcode, id) || is_legacy_id(shortcode, id)
}

/// A shortcode-shaped prefix: `[A-Z][A-Z0-9-]*` (the shapes `init`
/// accepts; length is not re-checked here).
fn is_shortcode_shape(prefix: &str) -> bool {
    let bytes = prefix.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_uppercase)
        && bytes
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'-')
        && !prefix.ends_with('-')
}

/// Any ticket id of any project, canonical case: a shortcode-shaped prefix
/// and a hash or legacy suffix (`TCK-k3v9`, `KITE-0004`).
pub fn looks_like_id(id: &str) -> bool {
    split(id).is_some_and(|(prefix, suffix)| {
        is_shortcode_shape(prefix) && (is_hash_suffix(suffix) || is_legacy_suffix(suffix))
    })
}

/// The canonical spelling of a user-typed id: split at the last `-`, the
/// prefix upper-cased, the suffix lower-cased (`tck-K3V9` → `TCK-k3v9`,
/// `tck-0042` → `TCK-0042`). Input without a `-` comes back trimmed and
/// otherwise unchanged (the caller's NotFound names it as typed).
pub fn canonical(raw: &str) -> String {
    let raw = raw.trim();
    match raw.rsplit_once('-') {
        Some((prefix, suffix)) => format!(
            "{}-{}",
            prefix.to_ascii_uppercase(),
            suffix.to_ascii_lowercase()
        ),
        None => raw.to_string(),
    }
}

/// The ticket id a `<ID>-<slug>` directory name carries for `shortcode`:
/// the segment right after `<shortcode>-` must be a hash or legacy suffix
/// and must be followed by `-` (a slug always follows). Slugs are
/// `[A-Za-z0-9_]` (`mirror::slug_for`), so a digit-leading slug or a `-2`
/// collision suffix never extends the id.
pub fn dir_id<'a>(name: &'a str, shortcode: &str) -> Option<&'a str> {
    let rest = name.strip_prefix(shortcode)?.strip_prefix('-')?;
    let end = rest.find('-')?;
    let suffix = &rest[..end];
    if is_hash_suffix(suffix) || is_legacy_suffix(suffix) {
        Some(&name[..shortcode.len() + 1 + end])
    } else {
        None
    }
}

/// [`dir_id`] without a known shortcode (the sync audit's extra-directory
/// scan, which also reports other projects' ids): the id is a
/// shortcode-shaped prefix followed by the first `-`-bounded segment that
/// is a hash or legacy suffix. A hash suffix contains a lowercase letter
/// and a shortcode cannot, so a hash id ends at the first such segment;
/// for an all-digit suffix the LONGEST matching prefix wins (the
/// historical greedy rule, so a shortcode with a digit segment such as
/// `AB-12` still parses).
pub fn dir_id_any(name: &str) -> Option<&str> {
    let mut segments: Vec<(usize, &str)> = Vec::new();
    let mut start = 0;
    for part in name.split('-') {
        segments.push((start, part));
        start += part.len() + 1;
    }
    if segments.len() < 3 {
        return None;
    }
    let mut best: Option<&str> = None;
    // segments[0..i] form the prefix, segments[i] the suffix, and at least
    // one segment (the slug) must follow.
    for &(start, suffix) in &segments[1..segments.len() - 1] {
        let prefix = &name[..start - 1];
        if !is_shortcode_shape(prefix) {
            break;
        }
        if is_hash_suffix(suffix) {
            return Some(&name[..start + suffix.len()]);
        }
        if is_legacy_suffix(suffix) {
            best = Some(&name[..start + suffix.len()]);
        }
    }
    best
}

/// The hash suffix of a fresh draw: the first `len` characters of the
/// 64-bit draw's encoding (12 characters; longer requests extend from a
/// second mix of the same bits so `len` up to 24 is covered).
pub fn draw_suffix(bits: u64, len: usize) -> String {
    let mut text = encode(&bits.to_be_bytes());
    if len > text.len() {
        text.push_str(&encode(&splitmix64(bits).to_be_bytes()));
    }
    text.truncate(len);
    text
}

/// One splitmix64 step over `state` (the seeded test generator of
/// `Store::with_id_seed` and the extension mix of [`draw_suffix`]).
pub fn splitmix64(state: u64) -> u64 {
    let mut z = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The full 51-character derivation stream of a migrated id (TCK-0128
/// `ticket migrate ids`): `base32(sha256("ticket-id-v1\0{sc}\0{old}"))`.
/// The migration takes its first `suffix_len` characters, extended one at
/// a time while the prefix is all digits or already assigned in the run —
/// so the same ticket set always yields the same map.
pub fn migration_stream(shortcode: &str, old: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(b"ticket-id-v1\0");
    hasher.update(shortcode.as_bytes());
    hasher.update(b"\0");
    hasher.update(old.as_bytes());
    encode(&hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffix_len_thresholds() {
        assert_eq!(suffix_len(1), 4);
        assert_eq!(suffix_len(724), 4);
        assert_eq!(suffix_len(725), 5);
        assert_eq!(suffix_len(4096), 5);
        assert_eq!(suffix_len(4097), 6);
        assert_eq!(suffix_len(23170), 6);
        assert_eq!(suffix_len(23171), 7);
    }

    #[test]
    fn encode_widths() {
        assert_eq!(encode(&[0u8; 8]).len(), 12);
        assert_eq!(encode(&[0u8; 32]).len(), 51);
        assert_eq!(encode(&[0xff; 5]), "zzzzzzzz");
        assert_eq!(encode(&[0; 5]), "00000000");
    }

    #[test]
    fn shapes() {
        assert!(is_hash_id("TCK", "TCK-k3v9"));
        assert!(!is_hash_id("TCK", "TCK-0042"));
        assert!(!is_hash_id("TCK", "TCK-K3V9"));
        assert!(!is_hash_id("TCK", "TCK-k3v"));
        assert!(!is_hash_id("TCK", "TCK-k3vi"));
        assert!(is_legacy_id("TCK", "TCK-0042"));
        assert!(is_legacy_id("TCK", "TCK-10000"));
        assert!(!is_legacy_id("TCK", "TCK-42"));
        assert!(looks_like_id("A-B-k3v9"));
        assert!(!looks_like_id("a-k3v9"));
    }

    #[test]
    fn canonical_case() {
        assert_eq!(canonical("tck-K3V9"), "TCK-k3v9");
        assert_eq!(canonical("tck-0042"), "TCK-0042");
        assert_eq!(canonical(" a-b-K3v9 "), "A-B-k3v9");
        assert_eq!(canonical("nodash"), "nodash");
    }

    #[test]
    fn dir_ids() {
        assert_eq!(dir_id("TCK-k3v9-Slug", "TCK"), Some("TCK-k3v9"));
        assert_eq!(dir_id("TCK-0042-2fa", "TCK"), Some("TCK-0042"));
        assert_eq!(dir_id("TCK-k3v9-2024-2", "TCK"), Some("TCK-k3v9"));
        assert_eq!(dir_id("TCK-k3v9", "TCK"), None);
        assert_eq!(dir_id("A-B-k3v9-x", "A-B"), Some("A-B-k3v9"));
        assert_eq!(dir_id_any("A-B-k3v9-x"), Some("A-B-k3v9"));
        assert_eq!(dir_id_any("TCK-k3v9-2fa"), Some("TCK-k3v9"));
        assert_eq!(dir_id_any("TCK-0042-Slug"), Some("TCK-0042"));
        assert_eq!(dir_id_any("README.md"), None);
        assert_eq!(dir_id_any("tck-k3v9-x"), None);
    }
}
