// The request core (TCK-0023, spec "API client"): fetch + JSON + envelope
// unwrap. Non-ok envelopes throw `ApiError {code, message, details}`; the
// CLI's exit-code-2 channel (drift / sync conflicts) surfaces as HTTP 409
// with `ok:true` data — those throw `ConflictError` carrying the
// byte-pinned resolve commands from `data.conflicts[].commands` (TCK-0020
// ruling; the spec's older `details.commands` phrasing is superseded).
//
// The project lives in the URL (TCK-nmah, SPEC §7 "Routes and project
// selection"): resources pass PROJECT-RELATIVE paths (`/api/tasks/…`) and
// `projectApiPath` — the one function that owns the prefix — rewrites them
// to `/api/projects/<CODE>/…` from the active route (api/project.ts).
// Global paths (`/api/projects`, `/api/health`) pass through. No header,
// no server-side default. The cross-project routes (`GET /api/questions`,
// `GET /api/events`, TCK-st5d; `GET /api/lookup`, TCK-9hkw) are spelled like project-relative paths:
// `globalRequest` sends them verbatim.

import { warningTexts } from "../lib/advice.ts";
import { getActiveProject } from "./project.ts";
import type {
  ConflictRecord,
  ErrorBody,
  SyncData,
} from "./types.ts";

export class ApiError extends Error {
  readonly status: number;
  readonly code: string;
  readonly details: unknown;

  constructor(status: number, code: string, message: string, details: unknown) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.details = details;
  }
}

/** The needs-attention 409 (`ok:true`): committed, but conflicts remain. */
export class ConflictError extends ApiError {
  /** The full `data` payload (audit report / mutation output). */
  readonly data: SyncData;

  constructor(data: SyncData, warnings: string[] = []) {
    const count = data.counts?.conflicts ?? data.conflicts?.length ?? 0;
    super(
      409,
      "conflict",
      warnings.length > 0
        ? `needs attention: ${warnings.join("; ")}`
        : `needs attention: ${count} conflict(s) remain`,
      data,
    );
    this.name = "ConflictError";
    this.data = data;
  }

  /** The conflicted records (empty when the 409 was drift-warnings-only). */
  get conflicts(): ConflictRecord[] {
    return this.data.conflicts ?? [];
  }

  /**
   * The byte-pinned resolve command strings, verbatim, in listing order
   * (keep_file before keep_db — the audit markdown's order). Rendered as
   * copyable code lines by the UI; never re-formatted.
   */
  get commands(): string[] {
    const out: string[] = [];
    for (const record of this.data.conflicts ?? []) {
      const commands = record.commands;
      if (!commands) continue;
      if (commands.keep_file) out.push(commands.keep_file);
      if (commands.keep_db) out.push(commands.keep_db);
    }
    return out;
  }
}

/**
 * TCK-0137: the stale-write refusal — a write that carried
 * `expect_revision` onto a ticket that changed since. HTTP 409 with
 * `ok:false` code `conflict` (distinct from the committed-with-drift
 * `ConflictError`, 409 `ok:true`); details name both revisions. Nothing
 * was written.
 */
export function isStaleWrite(error: unknown): error is ApiError & {
  details: { expected_revision: string; current_revision: string };
} {
  if (!(error instanceof ApiError) || error instanceof ConflictError) return false;
  if (error.code !== "conflict") return false;
  const details = error.details as { current_revision?: unknown } | null;
  return typeof details?.current_revision === "string";
}

/** The revision a stale-write refusal reports as current (else null). */
export function staleCurrentRevision(error: unknown): string | null {
  return isStaleWrite(error) ? error.details.current_revision : null;
}

interface EnvelopeLike {
  ok?: boolean;
  data?: unknown;
  error?: ErrorBody;
}

/** True for the API's two global routes (and anything already under
 * `/api/projects/`, which is the registry listing or an already-prefixed
 * project path). */
function isGlobalApiPath(path: string): boolean {
  const bare = path.split("?", 1)[0] ?? path;
  return bare === "/api/health" || bare === "/api/projects" || bare.startsWith("/api/projects/");
}

/**
 * The URL for a project-relative API path (`/api/tasks/…` →
 * `/api/projects/<CODE>/tasks/…`). The single owner of the project prefix:
 * `request`, the asset byte URLs, the raw upload and the SSE feed all build
 * through it. `code` defaults to the active route's project; a
 * project-scoped path with no project is a programming error and throws
 * rather than sending a projectless request.
 */
export function projectApiPath(path: string, code: string | null = getActiveProject()): string {
  if (isGlobalApiPath(path)) return path;
  if (!path.startsWith("/api/")) throw new Error(`not an API path: ${path}`);
  if (code === null || code === "") {
    throw new Error(`project-scoped API call outside a project route: ${path}`);
  }
  return `/api/projects/${encodeURIComponent(code)}/${path.slice("/api/".length)}`;
}

/** Low-level fetch with envelope unwrap (see module docs). `code` names
 * the project of a project-relative path; it defaults to the active
 * route's. */
export async function request<T>(
  method: string,
  path: string,
  body?: unknown,
  code?: string | null,
  init?: Pick<RequestInit, "keepalive">,
): Promise<T> {
  return send(method, projectApiPath(path, code), body, init);
}

/** `request` for the server's cross-project routes (TCK-st5d): the path
 * goes out verbatim, never project-prefixed. */
export function globalRequest<T>(method: string, path: string, body?: unknown): Promise<T> {
  return send(method, path, body);
}

async function send<T>(
  method: string,
  url: string,
  body?: unknown,
  init?: Pick<RequestInit, "keepalive">,
): Promise<T> {
  const headers: Record<string, string> = {};
  if (body !== undefined) headers["Content-Type"] = "application/json";

  let response: Response;
  try {
    response = await fetch(url, {
      ...init,
      method,
      headers,
      // A string body is ALREADY wire JSON (taskUpdate's merge-patch —
      // the CLI's stdin shape, sent verbatim; the server parses the body
      // as the patch object itself, not as an encoded string). Everything
      // else is JSON-encoded here.
      body:
        body === undefined
          ? undefined
          : typeof body === "string"
            ? body
            : JSON.stringify(body),
    });
  } catch (cause) {
    throw new ApiError(0, "network", `cannot reach the ticket server: ${String(cause)}`, null);
  }

  const text = await response.text();
  let parsed: EnvelopeLike | null = null;
  try {
    parsed = JSON.parse(text) as EnvelopeLike;
  } catch {
    // Fall through to the non-envelope handling below.
  }

  if (parsed && typeof parsed === "object" && parsed.ok === false) {
    const error = parsed.error ?? { code: "unknown", message: text, details: null };
    throw new ApiError(response.status, error.code, error.message, error.details);
  }
  if (parsed && typeof parsed === "object" && parsed.ok === true) {
    // The exit-code-2 channel: HTTP 409 with a SUCCESS envelope — the
    // mutation/audit committed but conflicts (or drift warnings) remain.
    if (response.status === 409) {
      const data = parsed.data as SyncData;
      // Strings only: advice objects (lib/advice.ts) are not the attention.
      const warnings = warningTexts(data);
      throw new ConflictError({ ...data, warnings }, warnings);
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

/** Query-string builder: skips undefined/null/empty-list values. */
export function withQuery(path: string, params: Record<string, string | number | undefined | string[]>): string {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value === undefined || value === null) continue;
    if (Array.isArray(value)) {
      for (const item of value) search.append(key, item);
    } else {
      search.set(key, String(value));
    }
  }
  const query = search.toString();
  return query ? `${path}?${query}` : path;
}
