// The asset API client (TCK-0088): list/upload/patch/delete over the REST
// twin, plus the byte-URL helper the panel's <img> elements and the
// markdown renderer's rewritten relative refs point at.
//
// The upload is NOT the envelope `request` core's shape — a raw-bytes body
// with no Content-Type JSON wrapping (the server reads the body AS the
// file) — so it does its own fetch + envelope unwrap, importing the same
// error classes so callers see one error vocabulary.

import { projectApiPath, request } from "./envelope.ts";
import { ApiError, ConflictError } from "./envelope.ts";
import type { AssetRow } from "./types.ts";

/** The URL of one asset's bytes (the sniffed-mime, ETag'd byte route).
 * The project is in the path (TCK-nmah): `<img src>`, `<a href>` and a new
 * tab load it with no custom header, so the URL alone must name it. */
export function assetBytesUrl(
  ticket: string,
  assetId: string,
  code?: string | null,
): string {
  const path = `/api/tasks/${ticket}/assets/${assetId}`;
  return code === undefined ? projectApiPath(path) : projectApiPath(path, code);
}

/** The URL of the bytes a name refers to (TCK-33rh): the live asset that
 * has it, else the one that dropped it last. */
export function assetByNameUrl(
  ticket: string,
  name: string,
  code?: string | null,
): string {
  const path = `/api/tasks/${ticket}/assets/by-name/${encodeURIComponent(name)}`;
  return code === undefined ? projectApiPath(path) : projectApiPath(path, code);
}

interface EnvelopeLike {
  ok?: boolean;
  data?: unknown;
  error?: { code: string; message: string; details: unknown };
}

/** `GET /api/tasks/{id}/assets` — the metadata list (of `code`'s ticket;
 * the active route's project when omitted). */
export async function assetList(ticket: string, code?: string | null): Promise<{ assets: AssetRow[] }> {
  return request<{ assets: AssetRow[] }>("GET", `/api/tasks/${ticket}/assets`, undefined, code);
}

/** `POST /api/tasks/{id}/assets?filename=…` — the body is the file. */
export async function assetUpload(
  ticket: string,
  bytes: Blob | Uint8Array | ArrayBuffer,
  filename: string,
  caption?: string,
): Promise<{ asset: AssetRow; path: string; reference: string }> {
  const query = new URLSearchParams({ filename });
  if (caption !== undefined && caption !== "") query.set("caption", caption);
  const url = projectApiPath(`/api/tasks/${ticket}/assets?${query}`);
  let response: Response;
  try {
    response = await fetch(url, {
      method: "POST",
      body: bytes instanceof Blob ? bytes : new Uint8Array(bytes),
    });
  } catch (cause) {
    throw new ApiError(0, "network", `cannot reach the ticket server: ${String(cause)}`, null);
  }
  return unwrapEnvelope(response);
}

/** `PATCH /api/tasks/{id}/assets/{aid}` — here the caption (the route renames too). */
export async function assetSetCaption(
  ticket: string,
  assetId: string,
  caption: string | null,
): Promise<{ asset: AssetRow }> {
  return request<{ asset: AssetRow }>(
    "PATCH",
    `/api/tasks/${ticket}/assets/${assetId}`,
    { caption },
  );
}

/** `DELETE /api/tasks/{id}/assets/{aid}` — soft delete + mirror removal. */
export async function assetDelete(
  ticket: string,
  assetId: string,
): Promise<{ asset: AssetRow }> {
  return request<{ asset: AssetRow }>("DELETE", `/api/tasks/${ticket}/assets/${assetId}`);
}

/** The shared envelope unwrap for the raw-body surfaces (409-with-ok:true
 * is the same needs-attention channel the JSON core maps to ConflictError). */
async function unwrapEnvelope<T>(response: Response): Promise<T> {
  const text = await response.text();
  let parsed: EnvelopeLike | null = null;
  try {
    parsed = JSON.parse(text) as EnvelopeLike;
  } catch {
    // fall through
  }
  if (parsed && typeof parsed === "object" && parsed.ok === false) {
    const error = parsed.error ?? { code: "unknown", message: text, details: null };
    throw new ApiError(response.status, error.code, error.message, error.details);
  }
  if (parsed && typeof parsed === "object" && parsed.ok === true) {
    if (response.status === 409) {
      throw new ConflictError((parsed.data ?? {}) as never);
    }
    return parsed.data as T;
  }
  throw new ApiError(
    response.status,
    `http-${response.status}`,
    `unexpected response (${response.status}): ${text.slice(0, 200)}`,
    null,
  );
}

/** `url` with `download=1` added (TCK-4wqq: the byte route then answers
 * `Content-Disposition: attachment` for any kind). */
export function assetDownloadUrl(url: string): string {
  return `${url}${url.includes("?") ? "&" : "?"}download=1`;
}
