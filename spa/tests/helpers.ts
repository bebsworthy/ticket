// Shared vitest helpers (TCK-0023): envelope-shaped Response builders, an
// SSE-shaped Response over a controllable ReadableStream, and a Svelte 5
// mount/destroy harness with synchronous effect flushing. TCK-4mks: the
// shared in-memory `/api` (`fakeApi`) and `captureDefault` for clicks the
// SPA leaves to the browser.

import { flushSync, mount, unmount } from "svelte";
import type { Component } from "svelte";
// `settled` below is the first shared helper to need the vitest runtime —
// imported explicitly (the config runs with `globals: false`).
import { vi } from "vitest";
import type { ThemeRow, Ticket, TicketRow } from "../src/api/types.ts";

/** A JSON `Response` with the given status (envelope body is the caller's). */
export function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

/** A success envelope: `{"ok":true,"data":…}`. */
export function ok(data: unknown, status = 200): Response {
  return jsonResponse({ ok: true, data }, status);
}

/** An error envelope: `{"ok":false,"error":{code,message,details}}`. */
export function envelopeError(
  status: number,
  code: string,
  message: string,
  details: unknown = null,
): Response {
  return jsonResponse({ ok: false, error: { code, message, details } }, status);
}

/**
 * An SSE-shaped `Response` (200, text/event-stream) delivering `chunks`
 * (already-encoded wire text) up front. `hold` keeps the stream open —
 * the feed's reader pends forever, which is what a live connection looks
 * like to the client; `hold: false` ends the stream (a failure shape).
 */
export function sseStream(chunks: string[] = [], hold = true): Response {
  const encoder = new TextEncoder();
  const stream = new ReadableStream<Uint8Array>({
    start(controller) {
      for (const chunk of chunks) controller.enqueue(encoder.encode(chunk));
      if (!hold) controller.close();
    },
  });
  return new Response(stream, {
    status: 200,
    headers: { "content-type": "text/event-stream" },
  });
}

/** Mount a component into a fresh body-mounted target; `destroy` tears it
 * down. `instance` is the component's exported-function handle (the
 * `bind:this` surface — e.g. CommentableDoc's openThreadFor). */
// Generic over the component's own props and exports, so svelte-check
// holds every caller to the component's real prop contract.
export function mountInto<Props extends Record<string, any>, Exports extends Record<string, any>>(
  component: Component<Props, Exports>,
  props: Props,
): { target: HTMLElement; destroy: () => void; instance: Exports } {
  const target = document.createElement("div");
  document.body.appendChild(target);
  const instance = mount(component, { target, props });
  flushSync();
  return {
    target,
    instance,
    destroy: () => {
      flushSync(() => unmount(instance));
      target.remove();
    },
  };
}

/** Point the router at `path` synchronously — the jsdom stand-in for a
 * real navigation. The request layer derives the API path's project from the
 * active route (TCK-0027 Run 2 F2), so tests that mount components
 * directly navigate first instead of setting a module variable. */
export function navigate(path: string): void {
  history.replaceState(null, "", path);
  window.dispatchEvent(new PopStateEvent("popstate"));
  flushSync();
}

/** Flush Svelte effects, then wait until `predicate` holds (fetches settle). */
export async function settled(predicate: () => void): Promise<void> {
  await vi.waitFor(
    () => {
      flushSync();
      predicate();
    },
    { timeout: 2000 },
  );
}

/**
 * The mock-side view of an API request URL (TCK-nmah): the SPA names the
 * project in the path, `/api/projects/<CODE>/…`; mocks match on the
 * project-relative path the resources pass (`/api/tasks/…`), with the code
 * kept aside on `project` (null for the global routes).
 */
export function apiUrl(input: RequestInfo | URL): URL & { project: string | null } {
  const url = new URL(String(input), "http://spa.local");
  const match = /^\/api\/projects\/([^/]+)(\/.*)$/.exec(url.pathname);
  const project = match ? decodeURIComponent(match[1]!) : null;
  if (match) url.pathname = `/api${match[2]}`;
  return Object.assign(url, { project });
}

/**
 * Dispatch a click on `el` and report whether the SPA cancelled its default
 * (TCK-4mks). A one-shot `window` bubble listener reads `defaultPrevented`
 * AFTER every SPA handler has run, then cancels the default itself — so a
 * modified click the SPA leaves to the browser (⌘/ctrl/middle on a real
 * `<a href>`) never makes jsdom attempt a navigation (tests/setup-dom.ts
 * fails the run on that warning).
 */
export function captureDefault(el: Element, init: MouseEventInit = {}): boolean {
  let prevented: boolean | null = null;
  window.addEventListener(
    "click",
    (event) => {
      prevented = event.defaultPrevented;
      event.preventDefault();
    },
    { once: true },
  );
  el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ...init }));
  flushSync();
  if (prevented === null) throw new Error("captureDefault: the click never reached window (propagation stopped?)");
  return prevented;
}

// --- fakeApi ---------------------------------------------------------------------

/** One request the fake saw, project-relative (`/api/tasks/…`). */
export interface FakeCall {
  method: string;
  path: string;
  /** The query string, `?`-prefixed ("" when none). */
  search: string;
  body: string | null;
}

export interface FakeApi {
  calls: FakeCall[];
  /** The live task table: list/show read it on every request, PATCH merges
   * into it — reassign or mutate per test. */
  tasks: Ticket[];
  themes: ThemeRow[];
  /** The default PATCH handler (merge + revision bump); null for an
   * unknown id. Exposed so an override can wrap it. */
  patch: (id: string, body: unknown) => Response | null;
  /** The rows a list request would serve (filters applied, before the
   * `limit` window) — for overrides that reshape the list envelope. */
  rows: (url: URL) => TicketRow[];
}

export interface FakeApiSeed {
  tasks?: Ticket[];
  themes?: ThemeRow[];
  /** The project code `/api/projects` and `/api/health` name (default TCK). */
  project?: string;
  /** Decorate a served list row (badge / parent counts — fields the list
   * carries but a PATCH Ticket does not). */
  listRow?: (ticket: Ticket) => TicketRow;
}

export type FakeOverride = (
  url: ReturnType<typeof apiUrl>,
  init?: RequestInit,
) => Response | Promise<Response> | null;

const CLOSED_STATUSES = new Set(["done", "canceled"]);

const DEFAULT_THEMES: ThemeRow[] = [
  { slug: "web-ui", name: "Web UI", description: null, color: "#0969da", tickets: 2 },
  { slug: "storage", name: "Storage", description: null, color: null, tickets: 1 },
];

function statusMatches(status: string, wanted: string[]): boolean {
  if (wanted.length === 0) return true;
  const closed = CLOSED_STATUSES.has(status);
  return wanted.some((want) =>
    want === "closed" ? closed : want === "open" ? !closed : want === status,
  );
}

function bumpRevision(revision: string): string {
  const match = /^r(\d+)$/.exec(revision);
  return match ? `r${Number(match[1]) + 1}` : `${revision}+1`;
}

/**
 * A shared in-memory `/api` (TCK-4mks), installed with
 * `vi.stubGlobal("fetch", …)` (undo with `vi.unstubAllGlobals()`). Serves
 * `/api/events` (a held SSE stream), `/api/health`, `/api/projects`, the
 * list `/api/tasks?…` (status — concrete or the `open`/`closed` groups —
 * theme, q (title substring) and parent filters — release is NOT
 * filtered: fixtures pair it freely with other filters — and the `limit` window, 0 = all),
 * `GET`/`PATCH /api/tasks/<id>` (PATCH merges into `tasks`, minus the
 * `expect_revision`/`position` verbs, and bumps `revision`) and
 * `/api/themes` and `/api/refs` (over `tasks`). `overrides` runs first: return a Response for a per-test
 * failure mode (422, 409, …) or null to fall through. Anything unrouted
 * is a 404 `not_found` envelope.
 */
export function fakeApi(seed: FakeApiSeed = {}, overrides?: FakeOverride): FakeApi {
  const project = seed.project ?? "TCK";
  const decorate = seed.listRow ?? ((ticket: Ticket) => ticket as TicketRow);
  const api: FakeApi = {
    calls: [],
    tasks: [...(seed.tasks ?? [])],
    themes: [...(seed.themes ?? DEFAULT_THEMES)],
    patch: (id, body) => {
      const index = api.tasks.findIndex((ticket) => ticket.id === id);
      if (index === -1) return null;
      const { expect_revision: _expect, position: _position, ...fields } = (body ?? {}) as Record<string, unknown>;
      const current = api.tasks[index]!;
      const ticket = { ...current, ...fields, revision: bumpRevision(current.revision) } as Ticket;
      api.tasks[index] = ticket;
      return ok({ ticket, changed: fields });
    },
    rows: (url) => {
      const statuses = url.searchParams.getAll("status");
      const themes = url.searchParams.getAll("theme");
      const q = url.searchParams.get("q")?.toLowerCase() ?? null;
      const parent = url.searchParams.get("parent");
      return api.tasks
        .filter((ticket) => statusMatches(ticket.status, statuses))
        .filter((ticket) => themes.length === 0 || (ticket.theme !== null && themes.includes(ticket.theme)))
        .filter((ticket) => q === null || ticket.title.toLowerCase().includes(q))
        .map(decorate)
        .filter((row) => parent === null || row.parent === parent);
    },
  };

  const route = (url: ReturnType<typeof apiUrl>, init?: RequestInit): Response => {
    const path = url.pathname;
    const method = init?.method ?? "GET";
    if (path === "/api/events") return sseStream();
    if (path === "/api/health") return ok({ served: project, versions: { app: "0.0.0-test", md_fmt: 2 } });
    if (path === "/api/projects") {
      return ok([
        {
          shortcode: project,
          path: "/tmp/hermetic-x",
          task_dir: "/tmp/hermetic-x/docs/tasks",
          registered_at: "2026-08-24T18:00:00Z",
          tickets: api.tasks.length,
        },
      ]);
    }
    // TCK-ag4w: the ticket references, `tasks` as the project.
    if (path === "/api/refs") {
      const rows = url.searchParams.getAll("id").flatMap((ref) => {
        const ticket = api.tasks.find((row) => row.id === ref);
        return ticket ? [{ ref, id: ticket.id, title: ticket.title, status: ticket.status, deleted: ticket.deleted_at !== null }] : [];
      });
      return ok({ rows });
    }
    if (path === "/api/themes" && method === "GET") return ok(api.themes);
    if (path === "/api/tasks" && method === "GET") {
      const rows = api.rows(url);
      const limit = Number(url.searchParams.get("limit") ?? 50);
      const page = limit === 0 ? rows : rows.slice(0, limit);
      return ok({ rows: page, total: rows.length, shown: page.length, truncated: page.length < rows.length, limit });
    }
    const one = /^\/api\/tasks\/([^/]+)$/.exec(path);
    if (one) {
      const id = decodeURIComponent(one[1]!);
      const notFound = () => envelopeError(404, "not_found", `ticket ${id} not found in project ${project}`);
      if (method === "PATCH") return api.patch(id, JSON.parse(String(init?.body ?? "{}"))) ?? notFound();
      if (method === "GET") {
        const ticket = api.tasks.find((entry) => entry.id === id);
        if (!ticket) return notFound();
        return ok({
          ticket,
          links: { id, blocks: [], blocked_by: [], related: [] },
          open_comments: 0,
          open_questions: 0,
          open_question_ids: [],
          open_comment_ids: [],
          comments: [],
          assets: [],
          deleted: ticket.deleted_at !== null,
        });
      }
    }
    return envelopeError(404, "not_found", `fakeApi: no route for ${method} ${path}`);
  };

  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
      const url = apiUrl(input);
      api.calls.push({
        method: init?.method ?? "GET",
        path: url.pathname,
        search: url.search,
        body: init?.body === undefined || init.body === null ? null : String(init.body),
      });
      const overridden = overrides ? await overrides(url, init) : null;
      return overridden ?? route(url, init);
    }),
  );
  return api;
}

/** Open the Bits menu whose trigger carries `testid` (its content is
 * portalled: query the document for the items). */
export function openMenu(testid: string): void {
  const trigger = document.querySelector<HTMLElement>(`[data-testid="${testid}"]`)!;
  trigger.focus();
  trigger.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
  flushSync();
}
