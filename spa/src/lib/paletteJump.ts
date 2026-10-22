// Palette id jumps (TCK-0094): the palette advertises "a ticket ID" but
// FTS never indexes ids, so an id-shaped query is resolved here instead —
// into the canonical `CODE-NNNN` (store/tickets.rs: `{shortcode}-{:0>4}`)
// the palette then looks up exactly (GET /api/tasks/{id}; a 404 just
// yields no id row).
//
// Accepted shapes (whitespace-trimmed, case-insensitive):
//   `KITE-0003`, `kite-3`  → the current project's code only (the API is
//                            project-scoped by header — another project's
//                            code can never resolve here, so it isn't tried)
//   `0003`, `3`            → a bare number, in the current project
// Anything else → null (the title/full-text search handles it).

const CODE_ID = /^([A-Za-z][A-Za-z0-9]*)-(\d+)$/;
const BARE_NUMBER = /^\d+$/;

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
    const num = canonicalNumber(qualified[2]!);
    return num === null ? null : `${code}-${num}`;
  }
  if (BARE_NUMBER.test(text)) {
    const num = canonicalNumber(text);
    return num === null ? null : `${code}-${num}`;
  }
  return null;
}
