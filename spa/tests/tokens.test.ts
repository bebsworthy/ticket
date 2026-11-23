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

// --- TCK-0101: the visual system pass ---------------------------------------

/** Every .svelte file under src/, recursively (the TCK-0043 scan's twin). */
function sources(dir: string): string[] {
  const files: string[] = [];
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) files.push(...sources(full));
    else if (entry.endsWith(".svelte")) files.push(full);
  }
  return files;
}

/** One `--name: value;` declaration from a token block. */
function token(body: string, name: string): string {
  const value = body.match(new RegExp(`${name}:\\s*([^;]+);`))?.[1]?.trim();
  if (value === undefined) throw new Error(`token ${name} not declared`);
  return value;
}

type Rgb = [number, number, number];
const rgb = (hex: string): Rgb => {
  const match = /^#([0-9a-f]{6})$/i.exec(hex);
  if (!match) throw new Error(`not a #rrggbb literal: ${hex}`);
  const n = parseInt(match[1]!, 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
};
/** WCAG 2.x relative luminance + contrast ratio. */
const luminance = ([r, g, b]: Rgb): number => {
  const lin = (c: number) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
};
const contrast = (a: Rgb, b: Rgb): number => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
};
/** color-mix(in srgb, fg p%, bg) over an opaque backdrop. */
const tint = (fg: Rgb, bg: Rgb, p: number): Rgb =>
  fg.map((c, i) => c * p + bg[i]! * (1 - p)) as Rgb;

describe("tokens.css: dead tokens stay gone (TCK-0101)", () => {
  it("drops the --tk-priority-* family (priority left in 0.5, TCK-0080)", () => {
    expect(tokens).not.toMatch(/--tk-priority-/);
  });

  it("no component references an undefined token", () => {
    const defined = new Set([...tokens.matchAll(/(--tk-[a-z0-9-]+):/g)].map((m) => m[1]));
    const used = new Set<string>();
    for (const file of sources(resolve(process.cwd(), "src"))) {
      for (const m of readFileSync(file, "utf8").matchAll(/var\((--tk-[a-z0-9-]+)/g)) used.add(m[1]!);
    }
    // --tk-status-* reach the DOM through lib/statusColor.ts (inline var()).
    expect([...used].filter((name) => !defined.has(name))).toEqual([]);
  });
});

describe("tokens.css: the doing amber holds AA as text (TCK-0101)", () => {
  const light = block(":root");
  const dark = block('[data-theme="dark"]');

  it("light: the ink clears 4.5:1 on both surfaces and on an 18% amber tint", () => {
    const ink = rgb(token(light, "--tk-status-doing-ink"));
    const fill = rgb(token(light, "--tk-status-doing"));
    for (const name of ["--tk-surface", "--tk-bg"]) {
      const surface = rgb(token(light, name));
      expect(contrast(ink, surface)).toBeGreaterThanOrEqual(4.5);
      expect(contrast(ink, tint(fill, surface, 0.18))).toBeGreaterThanOrEqual(4.5);
    }
    // The fill is a graphic (dots, borders, comment bands): 3:1 on the card surface.
    expect(contrast(fill, rgb(token(light, "--tk-surface")))).toBeGreaterThanOrEqual(3);
  });

  it("dark: the fill is its own ink and clears 4.5:1 on every surface and tint", () => {
    expect(token(dark, "--tk-status-doing-ink")).toBe("var(--tk-status-doing)");
    const ink = rgb(token(dark, "--tk-status-doing"));
    for (const name of ["--tk-surface", "--tk-bg", "--tk-surface-raised"]) {
      const surface = rgb(token(dark, name));
      expect(contrast(ink, surface)).toBeGreaterThanOrEqual(4.5);
      expect(contrast(ink, tint(ink, surface, 0.18))).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("components color TEXT with the ink twin, never the fill", () => {
    const offenders = sources(resolve(process.cwd(), "src")).filter((file) =>
      /(^|[^-])color:\s*var\(--tk-status-doing\)/m.test(readFileSync(file, "utf8")),
    );
    expect(offenders).toEqual([]);
  });
});

describe("tokens.css: shared button variants + heading levels (TCK-0101)", () => {
  const VARIANTS = ["tk-btn-primary", "tk-btn-secondary", "tk-btn-ghost", "tk-btn-danger"];

  it("defines the base, the four variants, the small size, and three heading levels", () => {
    for (const cls of ["tk-btn", ...VARIANTS, "tk-btn-sm", "tk-page-title", "tk-section-label", "tk-field-label"]) {
      expect(tokens).toMatch(new RegExp(`\\.${cls}\\s*\\{`));
    }
    expect(block(".tk-section-label")).toMatch(/text-transform:\s*uppercase/);
    expect(block(".tk-page-title")).toMatch(/font-size:\s*var\(--tk-font-size-xl\)/);
  });

  it("the base keeps the shared focus ring and the coarse-pointer tap floor", () => {
    // outline / min-height on .tk-btn would shadow the :focus-visible ring
    // and the @media (pointer: coarse) floor above it.
    expect(block(".tk-btn")).not.toMatch(/outline|min-height/);
    expect(flat).toMatch(/:focus-visible \{ outline: 2px solid var\(--tk-accent\)/);
  });

  it("every .tk-btn call site picks exactly one variant", () => {
    const offenders: string[] = [];
    for (const file of sources(resolve(process.cwd(), "src"))) {
      for (const m of readFileSync(file, "utf8").matchAll(/class="([^"]*\btk-btn\b[^"]*)"/g)) {
        const classes = m[1]!.split(/\s+/);
        if (classes.filter((c) => VARIANTS.includes(c)).length !== 1) offenders.push(`${file}: ${m[1]}`);
      }
    }
    expect(offenders).toEqual([]);
  });

  it("copy is authored in sentence case — no component re-cases text to lowercase", () => {
    const offenders = sources(resolve(process.cwd(), "src")).filter((file) =>
      /text-transform:\s*lowercase/.test(readFileSync(file, "utf8")),
    );
    expect(offenders).toEqual([]);
  });
});

describe("tokens.css: the asset kinds read as graphics (TCK-sf0w)", () => {
  const KINDS = ["image", "svg", "html", "markdown", "mermaid", "json", "pdf", "text", "other"];

  it.each([
    ["light", ":root"],
    ["dark", '[data-theme="dark"]'],
  ])("%s: every kind clears 3:1 on both surfaces and on its own tile tint", (_name, selector) => {
    const body = block(selector);
    for (const kind of KINDS) {
      const color = rgb(token(body, `--tk-kind-${kind}`));
      for (const name of ["--tk-surface", "--tk-bg"]) {
        const surface = rgb(token(body, name));
        expect(contrast(color, surface), `${kind} on ${name}`).toBeGreaterThanOrEqual(3);
        expect(contrast(color, tint(color, surface, 0.12)), `${kind} on its tile`).toBeGreaterThanOrEqual(3);
      }
    }
  });

  it("40px targets on a phone or a touch screen", () => {
    expect(flat).toMatch(/@media \(max-width: 767\.98px\), \(pointer: coarse\) \{[^@]*\.tk-iconbtn \{[^}]*(min-)?(height|width): 40px/);
  });
});
