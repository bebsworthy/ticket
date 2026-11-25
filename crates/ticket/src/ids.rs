//! Ticket id rules (TCK-0128, SPEC §4.1) — pure, permanent.
//!
//! An id is `<SHORTCODE>-<suffix>`. A **hash suffix** is lowercase Crockford
//! base32 (`0-9a-hjkmnp-tv-z`), at least four characters and never all
//! digits. The all-digit shape `<SHORTCODE>-NNNN` is reserved for the
//! **legacy** sequential ids (`TCK-0042`, the pre-TCK-0128
//! `format_ticket_id` shape) that live on as aliases, so an alias can never
//! shadow a live id. Every shape parser accepts both forms.
//!
//! New ticket ids draw from the [`LETTERS`] of that alphabet only
//! (TCK-xm9z, ADR 0005), longer as the project grows (the birthday bound in
//! [`suffix_len`]). Ids from before have digits and stay as they are;
//! comment, question and asset ids draw from all of [`CROCKFORD`].
//!
//! Case: the prefix is upper-cased and the suffix lower-cased
//! ([`canonical`]) — `tck-K3V9` and `TCK-k3v9` name the same ticket. There
//! is deliberately no Crockford `i/l/o` folding: those letters never occur
//! in an issued id, and a folded lookup would only widen typos into hits.

use crate::consts::ID_BIRTHDAY_BUDGET;

/// The Crockford base32 alphabet, lowercase (no `i`, `l`, `o`, `u`).
pub const CROCKFORD: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// Its letters, what a new ticket id is made of (TCK-xm9z).
pub const LETTERS: &[u8; 22] = b"abcdefghjkmnpqrstvwxyz";

/// The shortest suffix any hash id carries.
pub const MIN_SUFFIX_LEN: usize = 4;

/// The shortest start of a suffix that names a ticket ([`part`]).
pub const MIN_PART_LEN: usize = 3;

/// The suffix length for a project about to hold its `n`-th id (tickets:
/// `n` = rows, tombstones included, + 1) drawn from `alphabet`: the
/// smallest `L ≥ 4` whose birthday collision estimate
/// `n² / (2·alphabet.len()^L)` stays within [`ID_BIRTHDAY_BUDGET`].
/// [`LETTERS`]: L=4 up to 342, 5 up to 1605, 6 up to 7529, 7 up to 35315.
/// [`CROCKFORD`]: L=4 up to 724, 5 up to 4096, 6 up to 23170, 7 up to
/// 131072.
pub fn suffix_len(n: u64, alphabet: &[u8]) -> usize {
    let n = n as f64;
    let mut len = MIN_SUFFIX_LEN;
    loop {
        let space = (alphabet.len() as f64).powi(len as i32);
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

/// The start of an id of the project `shortcode` that `raw` writes, with or
/// without the code and in any case (TCK-rzaz): `w9z`, `tck-W9Z` →
/// `TCK-w9z`. At least [`MIN_PART_LEN`] characters of the suffix, all of the
/// alphabet, one of them a letter: digits alone are the legacy ids'. It may
/// be a whole id too.
pub fn part(shortcode: &str, raw: &str) -> Option<String> {
    let id = canonical(raw);
    let coded = id
        .strip_prefix(shortcode)
        .and_then(|rest| rest.strip_prefix('-'));
    let suffix = match coded {
        Some(suffix) => suffix.to_string(),
        None => id.to_ascii_lowercase(),
    };
    (suffix.len() >= MIN_PART_LEN
        && suffix.bytes().all(is_crockford)
        && suffix.bytes().any(|b| b.is_ascii_lowercase()))
    .then(|| format!("{shortcode}-{suffix}"))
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

/// The base32 suffix of a fresh draw (comment, question and asset ids): the
/// first `len` characters of the 64-bit draw's encoding (12 characters;
/// longer requests extend from a second mix of the same bits so `len` up to
/// 24 is covered).
pub fn draw_suffix(bits: u64, len: usize) -> String {
    let mut text = encode(&bits.to_be_bytes());
    if len > text.len() {
        text.push_str(&encode(&splitmix64(bits).to_be_bytes()));
    }
    text.truncate(len);
    text
}

/// The suffix of a fresh ticket id draw: `len` [`LETTERS`], the base-22
/// digits of the 64-bit draw, lowest first. (`2^64` is no multiple of
/// `22^len`; the bias is below `2^-32` up to 7 letters.) A longer suffix of
/// the same draw starts with the shorter one; past 12 letters another mix of
/// the bits goes on.
pub fn draw_letters(bits: u64, len: usize) -> String {
    let base = LETTERS.len() as u64;
    let mut text = String::with_capacity(len);
    let mut state = bits;
    let mut rest = bits;
    for at in 0..len {
        if at > 0 && at.is_multiple_of(12) {
            state = splitmix64(state);
            rest = state;
        }
        text.push(char::from(LETTERS[(rest % base) as usize]));
        rest /= base;
    }
    text
}

/// One splitmix64 step over `state` (the seeded test generator of
/// `Store::with_id_seed` and the extension mix of [`draw_suffix`] and
/// [`draw_letters`]).
pub fn splitmix64(state: u64) -> u64 {
    let mut z = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffix_len_thresholds() {
        for (alphabet, thresholds) in [
            (&LETTERS[..], [342, 1_605, 7_529, 35_315]),
            (&CROCKFORD[..], [724, 4_096, 23_170, 131_072]),
        ] {
            assert_eq!(suffix_len(1, alphabet), 4);
            for (index, last) in thresholds.into_iter().enumerate() {
                let len = 4 + index;
                let space = alphabet.len().pow(len as u32) as u64;
                // The rule itself, without rounding: n² / (2S) ≤ 1/4.
                assert!(2 * last * last <= space, "{last}");
                assert!(2 * (last + 1) * (last + 1) > space, "{last}");
                assert_eq!(suffix_len(last, alphabet), len, "{last}");
                assert_eq!(suffix_len(last + 1, alphabet), len + 1, "{last}");
            }
        }
        assert_eq!(suffix_len(u64::MAX, LETTERS), 29);
    }

    #[test]
    fn letters_are_the_letters_of_the_alphabet() {
        let letters: Vec<u8> = CROCKFORD
            .iter()
            .copied()
            .filter(u8::is_ascii_lowercase)
            .collect();
        assert_eq!(&letters, LETTERS);
    }

    #[test]
    fn draws_of_letters() {
        assert_eq!(draw_letters(0, 4), "aaaa");
        assert_eq!(draw_letters(1 + 22 * 2 + 22 * 22 * 21, 4), "bcza");
        let mut seen = vec![[false; 256]; 7];
        let mut state = 42u64;
        for _ in 0..2_000 {
            state = splitmix64(state);
            let long = draw_letters(state, 40);
            assert_eq!(long.len(), 40);
            for len in 0..40 {
                assert_eq!(draw_letters(state, len), long[..len]);
            }
            assert!(long.bytes().all(|b| LETTERS.contains(&b)), "{long}");
            // Past the 12th letter it is another draw, not the same again.
            assert_ne!(long[..12], long[12..24]);
            for (place, b) in long.bytes().take(7).enumerate() {
                seen[place][usize::from(b)] = true;
            }
        }
        for (place, letters) in seen.iter().enumerate() {
            let count = letters.iter().filter(|seen| **seen).count();
            assert_eq!(count, LETTERS.len(), "place {place}");
        }
    }

    /// Old binaries and every parser here read a new id: it is a hash id,
    /// in any case and as a directory, and nothing else.
    #[test]
    fn a_letters_only_id_is_a_hash_id_and_nothing_else() {
        let mut state = 7u64;
        for len in 4..=12 {
            for _ in 0..500 {
                state = splitmix64(state);
                let suffix = draw_letters(state, len);
                assert!(is_hash_suffix(&suffix) && !is_legacy_suffix(&suffix));
                for code in ["TCK", "AB-CD", "A1"] {
                    let id = format!("{code}-{suffix}");
                    assert!(is_hash_id(code, &id) && looks_like_id(&id), "{id}");
                    assert!(!is_legacy_id(code, &id), "{id}");
                    assert_eq!(split(&id), Some((code, suffix.as_str())));
                    assert_eq!(canonical(&id.to_ascii_uppercase()), id);
                    assert_eq!(canonical(&id.to_ascii_lowercase()), id);
                    for slug in ["Slug", "2fa", "cafe", "0042", "Slug-2"] {
                        let dir = format!("{id}-{slug}");
                        assert_eq!(dir_id(&dir, code), Some(id.as_str()), "{dir}");
                        assert_eq!(dir_id_any(&dir), Some(id.as_str()), "{dir}");
                    }
                    assert!(!crate::discussion::is_hash_id(&id), "{id}");
                    assert!(!crate::discussion::is_legacy_id(&id), "{id}");
                    assert!(!crate::asset_log::is_hash_id(&id), "{id}");
                }
                // Without its project's code it is a word like any other.
                assert!(!looks_like_id(&suffix), "{suffix}");
                assert_eq!(split(&suffix), None);
                assert_eq!(dir_id(&format!("{suffix}-Slug"), "TCK"), None);
                assert_eq!(dir_id_any(&format!("{suffix}-Slug")), None);
            }
        }
    }

    /// The pre-TCK-0128 legacy shape: zero-padded to 4 digits, wider above.
    #[test]
    fn legacy_id_format_pads_below_10000_and_grows_above() {
        use crate::store::format_ticket_id;
        assert_eq!(format_ticket_id("TCK", 1), "TCK-0001");
        assert_eq!(format_ticket_id("TCK", 42), "TCK-0042");
        assert_eq!(format_ticket_id("TCK", 9999), "TCK-9999");
        assert_eq!(format_ticket_id("TCK", 10000), "TCK-10000");
        assert_eq!(format_ticket_id("TCK", 123456), "TCK-123456");
        assert!(is_legacy_id("TCK", &format_ticket_id("TCK", 10000)));
    }

    #[test]
    fn encode_widths() {
        assert_eq!(encode(&[0u8; 8]).len(), 12);
        assert_eq!(encode(&[0u8; 32]).len(), 51);
        assert_eq!(encode(&[0xff; 5]), "zzzzzzzz");
        assert_eq!(encode(&[0; 5]), "00000000");
    }

    #[test]
    fn canonical_case_and_shapes() {
        assert_eq!(canonical("tck-K3V9"), "TCK-k3v9");
        assert_eq!(canonical("TCK-k3v9"), "TCK-k3v9");
        assert_eq!(canonical("tck-0042"), "TCK-0042");
        assert_eq!(canonical("ab-cd-M2X7"), "AB-CD-m2x7");
        assert_eq!(canonical(" a-b-K3v9 "), "A-B-k3v9");
        assert_eq!(canonical("nodash"), "nodash");
        // No Crockford folding: i/l/o/u never occur in an issued id.
        assert_eq!(canonical("TCK-k3vI"), "TCK-k3vi");
        assert!(is_hash_id("TCK", "TCK-k3v9"));
        assert!(!is_hash_id("TCK", "TCK-0042"));
        assert!(!is_hash_id("TCK", "TCK-K3V9"));
        assert!(!is_hash_id("TCK", "TCK-k3v"));
        assert!(!is_hash_id("TCK", "TCK-k3vi"));
        assert!(is_legacy_id("TCK", "TCK-0042"));
        assert!(is_legacy_id("TCK", "TCK-10000"));
        assert!(!is_legacy_id("TCK", "TCK-42"));
        assert!(looks_like_id("TCK-k3v9") && looks_like_id("TCK-0042"));
        assert!(looks_like_id("AB-CD-k3v9x"));
        assert!(looks_like_id("A-B-k3v9"));
        assert!(!looks_like_id("a-k3v9"));
        assert!(
            !looks_like_id("TCK-42") && !looks_like_id("TCK-K3V9") && !looks_like_id("tck-k3v9")
        );
    }

    #[test]
    fn parts_of_ids() {
        for (code, raw, want) in [
            ("TCK", "TCK-w9z", Some("TCK-w9z")),
            ("TCK", "w9z", Some("TCK-w9z")),
            ("TCK", " tck-W9Z ", Some("TCK-w9z")),
            ("TCK", "MAP", Some("TCK-map")),
            ("TCK", "w9zq", Some("TCK-w9zq")),
            ("TCK", "00k", Some("TCK-00k")),
            ("TCK", "tck", Some("TCK-tck")),
            ("AB-CD", "ab-cd-k3v", Some("AB-CD-k3v")),
            ("AB-CD", "k3v", Some("AB-CD-k3v")),
            // Too short; digits alone.
            ("TCK", "w9", None),
            ("TCK", "TCK-w9", None),
            ("TCK", "TCK-", None),
            ("TCK", "", None),
            ("TCK", "004", None),
            ("TCK", "TCK-004", None),
            ("TCK", "0042", None),
            // Another project; not an id's characters.
            ("TCK", "AF-00k", None),
            ("AB-CD", "cd-k3v", None),
            ("TCK", "TCK-w9z-Title", None),
            ("TCK", "new", Some("TCK-new")),
            ("TCK", "title", None),
            ("TCK", "w9z*", None),
            ("TCK", "w9z%", None),
            ("TCK", "caf\u{e9}", None),
        ] {
            assert_eq!(part(code, raw).as_deref(), want, "{code} {raw:?}");
        }
    }

    #[test]
    fn dir_name_parse_matrix() {
        // Shortcode known.
        for (name, code, want) in [
            ("TCK-k3v9-Slug", "TCK", Some("TCK-k3v9")),
            ("TCK-0042-Slug", "TCK", Some("TCK-0042")),
            ("TCK-12345-Big", "TCK", Some("TCK-12345")),
            ("TCK-k3v9-2fa", "TCK", Some("TCK-k3v9")),
            ("TCK-0042-2fa", "TCK", Some("TCK-0042")),
            ("TCK-0042-2024", "TCK", Some("TCK-0042")),
            ("TCK-k3v9-2024-2", "TCK", Some("TCK-k3v9")),
            ("TCK-k3v9-Slug-2", "TCK", Some("TCK-k3v9")),
            ("AB-CD-k3v9-X", "AB-CD", Some("AB-CD-k3v9")),
            ("AB-CD-0001-X", "AB-CD", Some("AB-CD-0001")),
            ("A-B-k3v9-x", "A-B", Some("A-B-k3v9")),
            ("TCK-k3v9", "TCK", None),
            ("TCK-K3V9-Slug", "TCK", None),
            ("TCK-42-Slug", "TCK", None),
            ("KITE-k3v9-Slug", "TCK", None),
            ("_board.md", "TCK", None),
        ] {
            assert_eq!(dir_id(name, code), want, "{name} / {code}");
        }
        // Shortcode-agnostic (the audit's extra scan).
        for (name, want) in [
            ("TCK-k3v9-Slug", Some("TCK-k3v9")),
            ("TCK-0042-Slug", Some("TCK-0042")),
            ("AB-CD-k3v9-X", Some("AB-CD-k3v9")),
            ("A-B-k3v9-x", Some("A-B-k3v9")),
            ("AB-CD-0034-X", Some("AB-CD-0034")),
            ("TCK-k3v9-2fa", Some("TCK-k3v9")),
            ("TCK-0012-3-X", Some("TCK-0012")),
            ("tck-k3v9-x", None),
            ("README.md", None),
            ("TCK-k3v9", None),
        ] {
            assert_eq!(dir_id_any(name), want, "{name}");
        }
    }
}
