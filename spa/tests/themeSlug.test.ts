// themeSlug twin (TCK-0028) — unit-level pins of the derivation rule and
// the two mirrored derive-time refusals. The TRUE parity acceptance
// (client preview == server-assigned slug over 20 gnarly names) is the
// spawned-server e2e (themes.spec.ts); these pins give the failure a
// precise home when it's the twin that drifted.

import { describe, expect, it } from "vitest";
import { deriveThemeSlug, SLUG_MAX, themeSlugPreview } from "../src/lib/themeSlug.ts";

describe("deriveThemeSlug (the TCK-0008 twin)", () => {
  it("trims, lowercases, keeps [a-z0-9] runs, joins with single dashes", () => {
    expect(deriveThemeSlug("Operations")).toBe("operations");
    expect(deriveThemeSlug("  Web UI  ")).toBe("web-ui");
    expect(deriveThemeSlug("Core--Storage!!")).toBe("core-storage");
    expect(deriveThemeSlug("---leading and trailing---")).toBe("leading-and-trailing");
    expect(deriveThemeSlug("collapse   the    gaps")).toBe("collapse-the-gaps");
    expect(deriveThemeSlug("TCK 0002 seeded")).toBe("tck-0002-seeded");
  });

  it("folds non-ASCII script (uppercase CJK romaji, accents, Greek)", () => {
    // Unicode lowercase BEFORE the ASCII filter — İ lowercases to "i̇"
    // (i + combining dot) on both sides; the combining mark drops but
    // BREAKS the run, so a dash lands between i and stanbul (Rust agrees).
    expect(deriveThemeSlug("İstanbul Ops")).toBe("i-stanbul-ops");
    // Latin-1 accented uppercase folds, then the accents fall out.
    expect(deriveThemeSlug("ÀÉÎÕÜ")).toBe("");
    expect(deriveThemeSlug("Café Plans")).toBe("caf-plans");
    expect(deriveThemeSlug("Σ Operations")).toBe("operations");
  });

  it("treats an astral char as ONE non-matching scalar (never a split run)", () => {
    expect(deriveThemeSlug("Deploy 😀 Pipeline")).toBe("deploy-pipeline");
    expect(deriveThemeSlug("🚀🚀🚀")).toBe("");
  });

  it("derives the empty string for names with no [a-z0-9] after folding", () => {
    expect(deriveThemeSlug("")).toBe("");
    expect(deriveThemeSlug("   ")).toBe("");
    expect(deriveThemeSlug("!!! ??? ***")).toBe("");
    expect(deriveThemeSlug("————")).toBe("");
  });
});

describe("themeSlugPreview (the mirrored refusals)", () => {
  it("clean names preview the slug with no error", () => {
    expect(themeSlugPreview("Operations")).toEqual({ slug: "operations", error: null });
    expect(themeSlugPreview("  Web UI  ")).toEqual({ slug: "web-ui", error: null });
  });

  it("mirrors the server's cannot-derive refusal wording", () => {
    const { slug, error } = themeSlugPreview("!!!");
    expect(slug).toBe("");
    expect(error).toBe(
      'cannot derive a slug from name "!!!" (no [a-z0-9] characters after folding) — pass an explicit --slug',
    );
  });

  it("mirrors the server's over-length refusal (SLUG_MAX chars, chars() counting)", () => {
    const name = "a".repeat(SLUG_MAX + 1);
    const { slug, error } = themeSlugPreview(name);
    expect(slug).toBe(name);
    expect(error).toBe(
      `derived slug "${name}" is ${SLUG_MAX + 1} characters (max ${SLUG_MAX}) — pass an explicit --slug`,
    );
    // Exactly AT the ceiling is fine.
    expect(themeSlugPreview("a".repeat(SLUG_MAX)).error).toBeNull();
    // Dashes count toward the ceiling too.
    expect(themeSlugPreview("a b".repeat(16).trim()).error).not.toBeNull();
  });
});
