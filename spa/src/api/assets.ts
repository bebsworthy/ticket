// The asset API client (TCK-0088): list/upload/replace/patch/delete over the REST
// twin, plus the byte-URL helper the panel's <img> elements and the
// markdown renderer's rewritten relative refs point at.
//
// The upload and the replace are NOT the envelope `request` core's shape — a
// raw-bytes body with no Content-Type JSON wrapping (the server reads the
// body AS the file) and progress (TCK-sf0w) — so they do their own XHR +
// envelope unwrap, importing the same error classes so callers see one
// error vocabulary.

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

export interface SendOptions {
  /** The ticket's project; the active route's when omitted. */
  code?: string | null;
  /** Upload progress, in bytes. */
  onProgress?: (loaded: number, total: number) => void;
  /** Aborts the request (rejects with an `AbortError`). */
  signal?: AbortSignal;
}

/** `POST /api/tasks/{id}/assets?filename=…` — the body is the file. */
export function assetUpload(
  ticket: string,
  bytes: Blob,
  filename: string,
  options: SendOptions = {},
): Promise<{ asset: AssetRow; path: string; reference: string }> {
  const query = new URLSearchParams({ filename });
  return sendBytes("POST", projectApiPath(`/api/tasks/${ticket}/assets?${query}`, options.code), bytes, {}, options);
}

/** `PUT /api/tasks/{id}/assets/{aid}` — new bytes, a new version. `sha256`
 * is the version they replace: 412 (`staleAssetSha`) when it changed. */
export function assetReplace(
  ticket: string,
  assetId: string,
  bytes: Blob,
  sha256: string,
  options: SendOptions = {},
): Promise<{ asset: AssetRow; previous: { version: number; sha256: string; size: number }; reference: string }> {
  return sendBytes(
    "PUT",
    projectApiPath(`/api/tasks/${ticket}/assets/${assetId}`, options.code),
    bytes,
    { "If-Match": `"${sha256}"` },
    options,
  );
}

/** The current sha256 a 412 from `assetReplace` names, else null. */
export function staleAssetSha(cause: unknown): string | null {
  if (!(cause instanceof ApiError) || cause.status !== 412) return null;
  const sha = (cause.details as { current_sha256?: unknown } | null)?.current_sha256;
  return typeof sha === "string" ? sha : null;
}

/** The raw-body send: XHR, not fetch — fetch reports no upload progress.
 * Same origin, no custom header but `headers` (the browser adds `Origin`,
 * which the server's guard checks, and the blob's `Content-Type`). */
function sendBytes<T>(
  method: "POST" | "PUT",
  url: string,
  bytes: Blob,
  headers: Record<string, string>,
  { onProgress, signal }: SendOptions,
): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    if (signal?.aborted) {
      reject(aborted());
      return;
    }
    const xhr = new XMLHttpRequest();
    xhr.open(method, url);
    for (const [name, value] of Object.entries(headers)) xhr.setRequestHeader(name, value);
    const onAbort = (): void => xhr.abort();
    signal?.addEventListener("abort", onAbort);
    xhr.upload.onprogress = (event) => onProgress?.(event.loaded, event.total);
    xhr.onload = () => {
      try {
        resolve(unwrapEnvelope<T>(xhr.status, xhr.responseText));
      } catch (cause) {
        reject(cause);
      }
    };
    xhr.onerror = () => reject(new ApiError(0, "network", UNREACHABLE, null));
    xhr.onabort = () => reject(aborted());
    xhr.onloadend = () => signal?.removeEventListener("abort", onAbort);
    xhr.send(bytes);
  });
}

const UNREACHABLE = "cannot reach the ticket server — check that `ticket serve` is running";

const aborted = (): DOMException => new DOMException("the upload was cancelled", "AbortError");

/** `PATCH /api/tasks/{id}/assets/{aid}` — the caption; null clears it (an
 * absent field leaves it). */
export function assetSetCaption(
  ticket: string,
  assetId: string,
  caption: string | null,
  code?: string | null,
): Promise<{ asset: AssetRow }> {
  return landed(request("PATCH", `/api/tasks/${ticket}/assets/${assetId}`, { caption }, code));
}

/** `PATCH /api/tasks/{id}/assets/{aid}` — a rename; 409 when another live
 * asset has the name. */
export function assetRename(
  ticket: string,
  assetId: string,
  filename: string,
  code?: string | null,
): Promise<{ asset: AssetRow; reference: string }> {
  return landed(request("PATCH", `/api/tasks/${ticket}/assets/${assetId}`, { filename }, code));
}

/** One version of an asset's bytes (`by` is an actor, lib/actor.ts; null: unknown). */
export interface AssetVersion {
  n: number;
  sha256: string;
  sha8: string;
  size: number;
  at: string;
  by: string | null;
  /** The asset's name at the time. */
  name: string;
}

/** `GET /api/tasks/{id}/assets/{aid}/versions` — newest first. */
export function assetVersions(
  ticket: string,
  assetId: string,
  code?: string | null,
): Promise<{ asset: AssetRow; versions: AssetVersion[] }> {
  return request("GET", `/api/tasks/${ticket}/assets/${assetId}/versions`, undefined, code);
}

/** `DELETE /api/tasks/{id}/assets/{aid}` — soft delete + mirror removal.
 * `keepalive` lets it outlive the page. */
export function assetDelete(
  ticket: string,
  assetId: string,
  code?: string | null,
): Promise<{ asset: AssetRow }> {
  return landed(request("DELETE", `/api/tasks/${ticket}/assets/${assetId}`, undefined, code, { keepalive: true }));
}

/** A 409 with ok:true (drift left elsewhere) committed, and its payload is
 * the 200's: an asset write that landed is a success. */
async function landed<T>(write: Promise<T>): Promise<T> {
  try {
    return await write;
  } catch (cause) {
    if (cause instanceof ConflictError) return cause.data as T;
    throw cause;
  }
}

/** The envelope unwrap of the raw-body sends. */
function unwrapEnvelope<T>(status: number, text: string): T {
  let parsed: EnvelopeLike | null = null;
  try {
    parsed = JSON.parse(text) as EnvelopeLike;
  } catch {
    // fall through
  }
  if (parsed && typeof parsed === "object" && parsed.ok === false) {
    const error = parsed.error ?? { code: "unknown", message: text, details: null };
    throw new ApiError(status, error.code, error.message, error.details);
  }
  // 409 with ok:true committed (see `landed`).
  if (parsed && typeof parsed === "object" && parsed.ok === true) return parsed.data as T;
  throw new ApiError(status, `http-${status}`, `unexpected response (${status}): ${text.slice(0, 200)}`, null);
}

/** `url` with `download=1` added (TCK-4wqq: the byte route then answers
 * `Content-Disposition: attachment` for any kind). */
export function assetDownloadUrl(url: string): string {
  return withFlag(url, "download");
}

/** `url` with `remote=1` added (TCK-a077: an HTML or SVG document may then
 * load `https:` styles, fonts and images; every other kind ignores it). */
export function assetRemoteUrl(url: string): string {
  return withFlag(url, "remote");
}

function withFlag(url: string, flag: string): string {
  return `${url}${url.includes("?") ? "&" : "?"}${flag}=1`;
}
