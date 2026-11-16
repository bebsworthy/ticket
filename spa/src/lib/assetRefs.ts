// Asset references (TCK-4wqq): the markdown an editor or a clipboard gets
// for an asset. The server computes it (`assets::asset_reference` — image
// syntax for images and SVG, a link otherwise, the destination
// percent-encoded) and ships it on every `AssetRow`; the SPA is embedded in
// the same binary, so there is no older-server fallback and no client-side
// rebuild. The shared fixture `tests/fixtures/asset-refs.json` pins the
// bytes for any client-side builder added here later.

import type { AssetRow } from "../api/types.ts";

/** The canonical in-document reference for `row` (renders on GitHub and in
 * the SPA, whose markdown renderer rewrites `assets/<file>` to the byte
 * route). */
export function assetReference(row: Pick<AssetRow, "reference">): string {
  return row.reference;
}
