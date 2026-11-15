// Shared vitest helpers (TCK-0023): envelope-shaped Response builders, an
// SSE-shaped Response over a controllable ReadableStream, and a Svelte 5
// mount/destroy harness with synchronous effect flushing.

import { flushSync, mount, unmount } from "svelte";
import type { Component } from "svelte";
// `settled` below is the first shared helper to need the vitest runtime —
// imported explicitly (the config runs with `globals: false`).
import { vi } from "vitest";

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
