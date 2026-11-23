// Asset resolution for every markdown surface (TCK-hg07). The renderer
// rewrites the canonical `assets/<name>` image/link references through a
// filename → byte-route map (render.ts `assetUrls`, TCK-0088); these are
// the two ways a surface gets one:
//
// - `assetUrlMap` builds it from an asset list the surface already holds
//   (the detail view's `task show` payload).
// - `useTicketAssets` fetches a ticket's list where none is at hand (the
//   inbox rows). Callers ask only when the markdown actually mentions
//   `assets/` (`mentionsAssets`), so a plain inbox costs no extra request.

import { assetByNameUrl, assetBytesUrl, assetList } from "../api/assets.ts";
import { getActiveProject } from "../api/project.ts";
import type { AssetRow } from "../api/types.ts";
import { projectKey, useQuery, type QueryEntry } from "../state/queries.svelte.ts";

/** filename → byte-route URL (the URL names the project: an `<img src>`
 * sends no header, TCK-nmah).
 *
 * TCK-33rh: an asset's former names map to it as well, so a reference
 * written before a rename still renders; a current name always wins. `v`
 * changes with the bytes, so a replaced image reloads (the route ignores
 * it). A former name that two assets had is the server's to resolve: the
 * row does not say who dropped it last. */
export function assetUrlMap(
  ticketId: string,
  projectCode: string | null | undefined,
  assets: readonly AssetRow[] | null | undefined,
): Map<string, string> {
  const rows = assets ?? [];
  const urls = new Map<string, string>();
  for (const asset of rows) {
    for (const name of asset.former_names) {
      urls.set(
        name,
        urls.has(name) ? assetByNameUrl(ticketId, name, projectCode) : versionedUrl(asset),
      );
    }
  }
  for (const asset of rows) urls.set(asset.filename, versionedUrl(asset));
  return urls;

  function versionedUrl(asset: AssetRow): string {
    const version = asset.sha256.slice(0, 8);
    return `${assetBytesUrl(ticketId, asset.id, projectCode)}?v=${version}`;
  }
}

/** Does any of these markdown sources reference a ticket asset? */
export function mentionsAssets(...sources: Array<string | null | undefined>): boolean {
  return sources.some((source) => typeof source === "string" && source.includes("assets/"));
}

/** A ticket's asset list as a project-keyed query (`/api/tasks/<id>/assets`
 * — the SSE `asset` events invalidate the `/api/tasks/<id>` family, so it
 * stays fresh). The caller owns `mounted`. */
export function useTicketAssets(
  id: string,
  code: string | null = getActiveProject(),
): QueryEntry<{ assets: AssetRow[] }> {
  return useQuery(projectKey(code, `/api/tasks/${id}/assets`), () => assetList(id, code));
}
