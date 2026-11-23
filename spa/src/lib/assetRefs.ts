// Asset references (TCK-4wqq): the markdown an editor or a clipboard gets
// for an asset. The server computes it (`assets::asset_reference` — image
// syntax for images and SVG, a link otherwise, the destination
// percent-encoded) and ships it on every `AssetRow`; the SPA is embedded in
// the same binary, so there is no older-server fallback. The one thing built
// here is a reference under a label the writer chose (TCK-xfx1: the picker
// turns a selection into the label), and the shared fixture
// `tests/fixtures/asset-refs.json` pins its bytes to the Rust twin's.

import type { AssetRow } from "../api/types.ts";
import { embedsAsImage, kindOf } from "./assetKind.ts";

/** The canonical in-document reference for `row` (renders on GitHub and in
 * the SPA, whose markdown renderer rewrites `assets/<file>` to the byte
 * route). */
export function assetReference(row: Pick<AssetRow, "reference">): string {
  return row.reference;
}

/** The twin of `assets::asset_reference` with a chosen label: newlines
 * become spaces, `\`, `[` and `]` are escaped, and a blank label falls back
 * to the filename. */
export function referenceWithLabel(row: Pick<AssetRow, "kind" | "filename">, label: string): string {
  const text = label.trim() === "" ? row.filename : label;
  const escaped = text.replace(/\r\n|\r|\n/g, " ").replace(/[\\[\]]/g, "\\$&");
  const bang = embedsAsImage(kindOf(row)) ? "!" : "";
  return `${bang}[${escaped}](assets/${encodeFilename(row.filename)})`;
}

/** Exactly the characters the Rust `encode_reference_filename` encodes. */
function encodeFilename(filename: string): string {
  return filename.replace(
    /[ ()<>%#?]/g,
    (char) => `%${char.charCodeAt(0).toString(16).toUpperCase().padStart(2, "0")}`,
  );
}
