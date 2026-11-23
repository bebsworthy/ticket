// Asset kinds on the client (TCK-97s7) — the SINGLE owner of the per-kind
// helpers. The server derives `kind` from the detected mime (TCK-4wqq,
// the Rust `AssetKind`) and ships it on every `AssetRow`; the SPA is
// embedded in the same binary, so the client never sniffs. The assets
// panel (TCK-sf0w), markdown embeds and the editor picker (TCK-xfx1)
// import from here and add no kind helper of their own.

import type { AssetKind, AssetRow } from "../api/types.ts";

/** Every kind, in the wire enum's order. */
export const ASSET_KINDS: readonly AssetKind[] = [
  "image",
  "svg",
  "html",
  "markdown",
  "mermaid",
  "json",
  "pdf",
  "text",
  "other",
];

export interface KindMeta {
  /** The human name ("HTML", "Markdown", …). */
  label: string;
  /** The tile/badge text (`MD`, `MMD`, `TXT`, …); `other` shows the
   * upper-cased extension instead — read it through `kindShort`. */
  short: string;
  /** A plain-text glyph (no markup: CSS `attr()` and text nodes carry it). */
  glyph: string;
}

export const KIND_META: Record<AssetKind, KindMeta> = {
  image: { label: "Image", short: "IMG", glyph: "▣" },
  svg: { label: "SVG", short: "SVG", glyph: "◇" },
  html: { label: "HTML", short: "HTML", glyph: "</>" },
  markdown: { label: "Markdown", short: "MD", glyph: "¶" },
  mermaid: { label: "Mermaid", short: "MMD", glyph: "⇄" },
  json: { label: "JSON", short: "JSON", glyph: "{}" },
  pdf: { label: "PDF", short: "PDF", glyph: "▤" },
  text: { label: "Text", short: "TXT", glyph: "≡" },
  other: { label: "File", short: "FILE", glyph: "▸" },
};

/** The row's kind (the server's; never sniffed). */
export function kindOf(row: Pick<AssetRow, "kind">): AssetKind {
  return row.kind;
}

/** The kind's tile and badge ink (tokens.css). */
export function kindColor(kind: AssetKind): string {
  return `var(--tk-kind-${kind})`;
}

/** The tile text for `row`: the kind's `short`, or for `other` the
 * upper-cased extension (at most 5 characters; `FILE` without one). */
export function kindShort(row: Pick<AssetRow, "kind" | "filename">): string {
  const kind = kindOf(row);
  if (kind !== "other") return KIND_META[kind].short;
  const dot = row.filename.lastIndexOf(".");
  const ext = dot > 0 ? row.filename.slice(dot + 1).toUpperCase() : "";
  return ext !== "" && ext.length <= 5 ? ext : KIND_META.other.short;
}

/** The twin of the Rust `AssetKind::is_text()` (TCK-4wqq): the kinds
 * whose bytes are UTF-8 text. */
export function isTextKind(kind: AssetKind): boolean {
  return (
    kind === "svg" ||
    kind === "html" ||
    kind === "markdown" ||
    kind === "mermaid" ||
    kind === "json" ||
    kind === "text"
  );
}

/** The twin of `AssetKind::embeds_as_image()`: image syntax embeds. */
export function embedsAsImage(kind: AssetKind): boolean {
  return kind === "image" || kind === "svg";
}

/** The kinds the viewer can show as their source (the Rendered / Source
 * toggle); json and text are code already. */
export function hasSourceView(kind: AssetKind): boolean {
  return kind === "html" || kind === "svg" || kind === "markdown" || kind === "mermaid";
}

/** `1234` → `1.2 KiB`, `186000` → `182 KiB` (the panel's and the viewer's
 * size text). */
export function humanSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const kib = bytes / 1024;
  if (kib < 10) return `${kib.toFixed(1)} KiB`;
  if (Math.round(kib) < 1024) return `${Math.round(kib)} KiB`;
  return `${(kib / 1024).toFixed(1)} MiB`;
}
