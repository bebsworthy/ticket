// The peek drawer's URL and history model (TCK-0111, extracted by
// TCK-srfk from the board's and the history timeline's inline copies).
//
// - The open id rides one URL param (`?peek=` by default; the ticket
//   page's side column uses `?decide=`), read once at creation.
// - Opening from closed PUSHES one history entry (Back closes it);
//   swapping the shown id REPLACES it; closing steps BACK over this
//   peek's own push (no dangling entry), else replaces.
// - Every move goes through `router.leave()` (unless `guard: false`): a
//   dirty embedded editor must never vanish under a swap or a close. One
//   that is asked about happens on the answer Leave, or not at all.
// - `onPopState` re-reads the param (the router keeps a same-route view
//   mounted) and re-asserts the host's live URL over the older entry.
// - Every entry it writes keeps `history.state` (a ticket page's origin,
//   TCK-jg75).
// - `onEscape` closes on a plain Esc: never from a typing target, an
//   already-handled event, or under a floating menu (it owns its Esc).
// - `restoreFocus` (the question surfaces): a close hands focus back to
//   the control that opened the drawer.

import { router } from "./router.svelte.ts";

/** A Bits UI floating surface (a select, a picker) is open. */
const FLOATING = "[data-bits-floating-content-wrapper]";

/** The current URL with `param` set to `value` (or removed for null). */
export function withParam(param: string, value: string | null): string {
  const params = new URLSearchParams(location.search);
  if (value === null) params.delete(param);
  else params.set(param, value);
  const search = params.toString();
  return `${location.pathname}${search ? `?${search}` : ""}${location.hash}`;
}

/** The event came from inside a peek drawer (its keys are its own). */
export function inDrawer(event: Event): boolean {
  return !!(event.target as Element | null)?.closest?.(".peek");
}

/** The control a question surface's drawer returns focus to: the focused
 * one, else (a keyboard `o` from the page) the panel's Open ticket. */
export function openerFor(): HTMLElement | null {
  const active = document.activeElement;
  if (active instanceof HTMLElement && active !== document.body) return active;
  return document.querySelector<HTMLElement>('[data-testid="q-open-ticket"]');
}

export interface PeekOptions {
  /** The URL param holding the open id. */
  param?: string;
  /** The host's full URL with `id` as the open one (null = closed);
   * default: the current URL with only the param swapped. */
  url?: (id: string | null) => string;
  /** Hand focus back to the opener on close. */
  restoreFocus?: boolean;
  /** Go through `router.leave()` for a swap or a close (default true: the
   * drawer holds an embedded editor). The ticket page's side column
   * holds none, so its moves never prompt over the page's own drafts. */
  guard?: boolean;
}

export interface Peek {
  /** The open id, or null. */
  readonly id: string | null;
  /** Open `id` (push from closed, replace on a swap). `opener` is the
   * control to refocus on close (default: the focused element). */
  show(id: string, opener?: HTMLElement | null): void;
  /** Close (back over our own push, else replace). */
  close(): void;
  /** A navigation kept the host mounted (one ticket view to another,
   * TCK-jg75): the new URL's param is the open id. */
  sync(): void;
  /** The host's `popstate` handler. */
  onPopState(): void;
  /** The host's Esc: true when it was the peek's (closed, or asked). */
  onEscape(event: KeyboardEvent): boolean;
}

export function createPeek(options: PeekOptions = {}): Peek {
  const param = options.param ?? "peek";
  const url = options.url ?? ((id: string | null) => withParam(param, id));
  const leave = (run: () => void): void => (options.guard === false ? run() : router.leave(run));
  let id = $state<string | null>(new URLSearchParams(location.search).get(param));
  // True while the current history entry is the one this peek pushed.
  let pushed = false;
  // True from a close's `history.back()` (asynchronous) to its popstate: an
  // open in between pushes only then, or that step back would undo it.
  let returning = false;
  let opener: HTMLElement | null = null;

  function refocus(): void {
    const target = opener;
    opener = null;
    if (!options.restoreFocus || target === null || !target.isConnected) return;
    target.focus({ preventScroll: true });
  }

  function close(): void {
    if (id !== null) leave(closeNow);
  }

  function closeNow(): void {
    id = null;
    if (returning) {
      // Opened and closed before the step back landed: nothing was pushed.
    } else if (pushed) {
      pushed = false;
      returning = true;
      history.back(); // lands on the pre-peek entry (same route: no remount)
    } else {
      history.replaceState(history.state, "", url(null));
    }
    refocus();
  }

  function open(next: string, from?: HTMLElement | null): void {
    id = next;
    const active = document.activeElement;
    opener = from ?? (active instanceof HTMLElement && active !== document.body ? active : null);
    if (returning) return;
    history.pushState(history.state, "", url(next));
    pushed = true;
  }

  function swap(next: string): void {
    id = next;
    if (!returning) history.replaceState(history.state, "", url(next));
  }

  return {
    get id() {
      return id;
    },
    show(next: string, from?: HTMLElement | null): void {
      if (id === next) return;
      if (id === null) open(next, from);
      else leave(() => swap(next));
    },
    close,
    sync(): void {
      const next = new URLSearchParams(location.search).get(param);
      if (returning || next === id) return;
      id = next;
      pushed = false;
    },
    onPopState(): void {
      if (returning) {
        returning = false;
        if (id !== null) {
          history.pushState(history.state, "", url(id));
          pushed = true;
          return;
        }
      }
      pushed = false;
      const was = id;
      id = new URLSearchParams(location.search).get(param);
      history.replaceState(history.state, "", url(id));
      if (was !== null && id === null) refocus();
    },
    onEscape(event: KeyboardEvent): boolean {
      if (event.key !== "Escape" || id === null || event.defaultPrevented) return false;
      if (event.metaKey || event.ctrlKey || event.altKey) return false;
      const el = event.target as Element | null;
      if (el?.closest?.("input, textarea, select, [contenteditable]")) return false;
      if (document.querySelector(FLOATING)) return false;
      event.preventDefault();
      close();
      return true;
    },
  };
}
