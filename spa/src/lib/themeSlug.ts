// Theme slug derivation (TCK-0028) — the TS TWIN of the server's
// `derive_theme_slug` (crates/ticket/src/store/themes.rs, TCK-0008), kept
// in lockstep by a parity test: the create form derives the preview
// client-side for immediacy, the SERVER derives for truth. The rule:
// trim → Unicode-lowercase → keep the `[a-z0-9]+` runs → join with single
// `-` (joining runs makes repeats and edge dashes impossible). A name that
// folds to nothing, or a derived slug over SLUG_MAX chars, is refused by
// the server with an explicit-slug ask — `themeSlugPreview` mirrors those
// two refusals so the form can show them BEFORE the round-trip. Collision
// refusal (an existing slug) is server-only: the preview cannot know the
// registry, and the 409 renders from the response.

/** The server's slug ceiling (TCK-0008 spec: max 32 chars). */
export const SLUG_MAX = 32;

/** Derive a slug from a theme name — byte-for-byte the server's rule. */
export function deriveThemeSlug(name: string): string {
  const lowered = name.trim().toLowerCase();
  let slug = "";
  let inRun = false;
  // `for…of` iterates CODE POINTS — the twin of Rust's `chars()` (an
  // astral char is one non-[a-z0-9] scalar on both sides, never a split
  // surrogate run).
  for (const ch of lowered) {
    const code = ch.codePointAt(0) ?? 0;
    const isLower = code >= 0x61 && code <= 0x7a; // a-z
    const isDigit = code >= 0x30 && code <= 0x39; // 0-9
    if (isLower || isDigit) {
      if (!inRun && slug.length > 0) slug += "-";
      slug += ch;
      inRun = true;
    } else {
      inRun = false;
    }
  }
  return slug;
}

/** The create form's preview state: the derived slug, or the mirrored
 * server refusal that makes the create button explain itself. */
export interface SlugPreview {
  slug: string;
  /** The server's derive-time refusal wording (null when derivable). */
  error: string | null;
}

/** Preview one name: derivation + the two mirrored refusals. */
export function themeSlugPreview(name: string): SlugPreview {
  const trimmed = name.trim();
  const slug = deriveThemeSlug(name);
  if (slug.length === 0) {
    return {
      slug,
      error:
        `cannot derive a slug from name ${JSON.stringify(trimmed)} ` +
        "(no [a-z0-9] characters after folding) — pass an explicit --slug",
    };
  }
  if (slug.length > SLUG_MAX) {
    return {
      slug,
      error:
        `derived slug ${JSON.stringify(slug)} is ${slug.length} characters ` +
        `(max ${SLUG_MAX}) — pass an explicit --slug`,
    };
  }
  return { slug, error: null };
}
