// Palette id jumps (TCK-0094): the palette advertises "a ticket ID" but
// FTS never indexes ids, so an id-shaped query is resolved here instead —
// into the canonical id the palette then looks up exactly
// (GET /api/tasks/{id}; a 404 just yields no id row).
//
// TCK-0128: ids are hash ids (`KITE-k3v9`: lowercase Crockford base32,
// 4+ chars, never all digits); legacy numbers (`KITE-0003`) still resolve
// on the server through the alias table.
//
// Accepted shapes (whitespace-trimmed, case-insensitive):
//   `KITE-k3v9`, `kite-K3V9` → the hash id, canonical case (code upper,
//                             suffix lower)
//   `KITE-0003`, `kite-3`    → a legacy number, zero-padded to 4 (the
//                             server resolves the alias)
//   (both: the current project's code only — the API is project-scoped
//   by header, another project's code can never resolve here)
//   `0003`, `3`              → a bare legacy number, in the current project
// Anything else → null (the title/full-text search handles it).

const CODE_ID = /^([A-Za-z][A-Za-z0-9-]*)-([0-9A-Za-z]+)$/;
const BARE_NUMBER = /^\d+$/;
/** A hash suffix: 4+ Crockford chars (no i/l/o/u), at least one letter. */
const HASH_SUFFIX = /^(?=.*[a-z])[0-9a-hjkmnp-tv-z]{4,}$/;

/** Canonical zero-padded number part: leading zeros stripped, then padded
 * to four digits (string-only — no Number overflow on long inputs). */
function canonicalNumber(digits: string): string | null {
  const stripped = digits.replace(/^0+/, "");
  if (stripped === "") return null; // `0`, `0000`: ids start at 1
  return stripped.padStart(4, "0");
}

/** The canonical id an id-shaped `query` names in `projectCode`, or null. */
export function jumpIdFor(query: string, projectCode: string): string | null {
  const text = query.trim();
  const code = projectCode.toUpperCase();
  const qualified = CODE_ID.exec(text);
  if (qualified) {
    if (qualified[1]!.toUpperCase() !== code) return null;
    const suffix = qualified[2]!;
    if (/^\d+$/.test(suffix)) {
      const num = canonicalNumber(suffix);
      return num === null ? null : `${code}-${num}`;
    }
    const lower = suffix.toLowerCase();
    return HASH_SUFFIX.test(lower) ? `${code}-${lower}` : null;
  }
  if (BARE_NUMBER.test(text)) {
    const num = canonicalNumber(text);
    return num === null ? null : `${code}-${num}`;
  }
  return null;
}
