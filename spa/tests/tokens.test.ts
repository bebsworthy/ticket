// Design-token contract for form-control readability (TCK-0043): the dark
// theme is a pure variable override, but form controls do NOT inherit
// `color` (UA default is a fixed black) and UA-drawn internals ignore
// custom properties entirely — so readability lives in two base-layer
// declarations plus an on-accent pair. These tests pin the tokens.css
// text so the guarantees can't silently regress via a "cleanup".

import { readFileSync, readdirSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { describe, expect, it } from "vitest";

// vitest/jsdom serves modules over http, so import.meta.url is not a file
// URL here — walk from the process cwd (vitest runs in spa/), the same
// pattern as markdown.test.ts's source scan.
const tokens = readFileSync(resolve(process.cwd(), "src/design/tokens.css"), "utf8");
// Whitespace-normalized copy: selector grouping survives reformatting.
const flat = tokens.replace(/\s+/g, " ");

/** The declarations of one rule block (raw selector; first match). */
function block(selector: string): string {
  const pattern = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&") + "\\s*\\{([^}]*)\\}";
  return tokens.match(new RegExp(pattern))?.[1] ?? "";
}

describe("tokens.css: form controls read in both themes (TCK-0043)", () => {
  it("base layer forces control text to inherit the page color", () => {
    // One rule closes the whole dark-on-dark class; scoped rules that set
    // their own color still win by specificity.
    expect(flat).toMatch(/button, input, select, textarea \{[^}]*color: inherit/);
  });

  it("declares color-scheme for both themes (UA internals follow the theme)", () => {
    expect(block(":root")).toMatch(/color-scheme:\s*light/);
    expect(block('[data-theme="dark"]')).toMatch(/color-scheme:\s*dark/);
    // Equal-specificity selectors: the dark override must come later.
    expect(tokens.indexOf('[data-theme="dark"]')).toBeGreaterThan(tokens.indexOf(":root"));
  });

  it("defines the on-accent foreground pair (white light, inverted dark)", () => {
    expect(block(":root")).toMatch(/--tk-on-accent:\s*#ffffff/);
    expect(block('[data-theme="dark"]')).toMatch(/--tk-on-accent:\s*#12161c/);
  });
});

describe("component styles never hardcode the accent foreground (TCK-0043)", () => {
  /** Every .svelte file under src/, recursively. */
  function svelteFiles(dir: string): string[] {
    const files: string[] = [];
    for (const entry of readdirSync(dir)) {
      const full = join(dir, entry);
      if (statSync(full).isDirectory()) files.push(...svelteFiles(full));
      else if (entry.endsWith(".svelte")) files.push(full);
    }
    return files;
  }

  it("uses --tk-on-accent (white reads below AA on the dark accent)", () => {
    const files = svelteFiles(resolve(process.cwd(), "src"));
    expect(files.length).toBeGreaterThan(10);
    const offenders = files.filter((file) => /color:\s*#fff\b/.test(readFileSync(file, "utf8")));
    expect(offenders).toEqual([]);
  });
});
