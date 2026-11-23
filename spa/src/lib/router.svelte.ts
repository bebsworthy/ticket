// The router (TCK-0023): hand-rolled history-API routing — no router
// dependency (bundle discipline; four routes do not justify one). Deep
// links work against `ticket serve`'s history fallback (TCK-0019: no
// extension -> index.html, `no-cache`).
//
//   /                     -> root (project picker / redirect to primary)
//   /q                    -> every project's questions inbox (TCK-st5d; a
//                            shortcode has at least two characters, so no
//                            project is ever called `q`)
//   /:code                -> board
//   /:code/t/:id          -> ticket detail
//   /:code/themes         -> themes
//   /:code/q              -> open-questions inbox
//   /:code/q/:qid         -> one question, full page (TCK-7v8m)
//   /:code/history        -> status history timeline (TCK-0119)
//   /:code/plan           -> the parallel work plan, read-only (TCK-0138)
//   /:code/<CODE>-<n>     -> alias of /:code/t/<CODE>-<nnnn> (TCK-0100: the
//                            natural URL guess; the router REPLACES the URL
//                            with the canonical form — `themes`/`q` are not
//                            id-shaped, so they always win)
//
// Anything else is `notfound`, which carries the first segment as `code`
// when it is shortcode-shaped (TCK-0100: the 404 renders inside the shell,
// with that project's nav and a link back to its board).

import { jumpIdFor } from "./paletteJump.ts";

export type Route =
  | { name: "root" }
  | { name: "inbox" }
  | { name: "board"; code: string }
  | { name: "detail"; code: string; id: string }
  | { name: "themes"; code: string }
  | { name: "questions"; code: string }
  | { name: "question"; code: string; qid: string }
  | { name: "history"; code: string }
  | { name: "plan"; code: string }
  | { name: "notfound"; path: string; code: string | null };

/** A shortcode-shaped first segment (letters + digits, letter first). */
const SHORTCODE = /^[A-Za-z][A-Za-z0-9]*$/;
/** `<CODE>-<suffix>` — a hash id (`TCK-k3v9`, TCK-0128) or a legacy number
 * (`TCK-91`); only the qualified form aliases (a bare number stays a 404:
 * `/TCK/12` is too easy to hit by accident). */
const QUALIFIED_ID = /^[A-Za-z][A-Za-z0-9-]*-[0-9A-Za-z]+$/;

function safeDecode(piece: string): string {
  try {
    return decodeURIComponent(piece);
  } catch {
    return piece; // a malformed escape is just an unknown path
  }
}

/** TCK-0100: the canonical id `second` names in `code` when it is an
 * id-shaped alias segment (`/TCK/tck-K3V9` -> `TCK-k3v9`, `/TCK/TCK-91` ->
 * `TCK-0091` — a legacy number the server resolves through its alias;
 * the palette's TCK-0094 canonicalization), else null.
 * Another project's code never aliases (ids are project-scoped). */
function aliasId(code: string, second: string): string | null {
  if (!QUALIFIED_ID.test(second)) return null;
  return jumpIdFor(second, code);
}

export function parseRoute(pathname: string): Route {
  const parts = pathname.split("/").filter((piece) => piece.length > 0);
  if (parts.length === 0) return { name: "root" };
  const code = safeDecode(parts[0] as string);
  if (code === "q") {
    return parts.length === 1 ? { name: "inbox" } : { name: "notfound", path: pathname, code: null };
  }
  if (parts.length === 1) return { name: "board", code };
  const second = safeDecode(parts[1] as string);
  if (second === "themes" && parts.length === 2) return { name: "themes", code };
  if (second === "q" && parts.length === 2) return { name: "questions", code };
  if (second === "history" && parts.length === 2) return { name: "history", code };
  if (second === "plan" && parts.length === 2) return { name: "plan", code };
  if (second === "q" && parts.length === 3) {
    return { name: "question", code, qid: safeDecode(parts[2] as string) };
  }
  if (second === "t" && parts.length === 3) {
    return { name: "detail", code, id: safeDecode(parts[2] as string) };
  }
  if (parts.length === 2) {
    const id = aliasId(code, second);
    if (id !== null) return { name: "detail", code, id };
  }
  return { name: "notfound", path: pathname, code: SHORTCODE.test(code) ? code : null };
}

/** TCK-0100: the canonical pathname for an alias URL (`/:code/:id` ->
 * `/:code/t/:id`), or null when `pathname` is already canonical (or not
 * an alias at all). The router replaces the URL with it, so the address
 * bar, copy-link, and history all carry the one canonical form. */
export function canonicalPath(pathname: string): string | null {
  const parts = pathname.split("/").filter((piece) => piece.length > 0);
  if (parts.length !== 2) return null;
  const code = safeDecode(parts[0] as string);
  const id = aliasId(code, safeDecode(parts[1] as string));
  return id === null ? null : `/${parts[0]}/t/${encodeURIComponent(id)}`;
}

/** TCK-0100: the shell nav's active tab for `route` — ONE place decides
 * "where am I" (TCK-0099: a ticket detail lives under the board, so Board
 * stays active there; root and a 404 activate nothing). */
export function navSection(
  route: Route,
): "board" | "themes" | "questions" | "history" | "plan" | null {
  switch (route.name) {
    case "board":
    case "detail":
      return "board";
    case "themes":
      return "themes";
    case "questions":
    case "question":
      return "questions";
    case "history":
      return "history";
    case "plan":
      return "plan";
    default:
      return null;
  }
}

/**
 * TCK-0098: the link-interception rule for in-app `<a href>`s (board
 * cards). Only a plain primary click is the router's: any modifier
 * (⌘/ctrl = new tab, shift = new window, alt = download — or, on the
 * board, a selection gesture the caller handles first), a non-primary
 * button (middle-click = new tab, via auxclick, never a `click`), or an
 * already-handled event is left to the browser.
 */
export function isPlainClick(event: MouseEvent): boolean {
  return (
    !event.defaultPrevented &&
    event.button === 0 &&
    !event.metaKey &&
    !event.ctrlKey &&
    !event.shiftKey &&
    !event.altKey
  );
}

/** Parse the CURRENT location, first replacing an alias URL with its
 * canonical form (query + hash preserved). */
function current(): Route {
  const canonical = canonicalPath(location.pathname);
  if (canonical !== null) {
    history.replaceState(history.state, "", canonical + location.search + location.hash);
  }
  return parseRoute(location.pathname);
}

class Router {
  route = $state<Route>(current());

  // A dirty-editor leave guard (TCK-0025): consulted on programmatic
  // navigation only (beforeunload covers reload/close). Returning false
  // cancels the go(); popstate/back cannot be cancelled and stays
  // unguarded — LOGGED as a v1 boundary.
  private leaveGuard: (() => boolean) | null = null;

  constructor() {
    window.addEventListener("popstate", () => {
      // TCK-0111: a history step that lands on the SAME route (the board's
      // `?peek=` entry) keeps the route object, so the shell's
      // `{#key route}` does not remount the view — the view reads its own
      // query state on popstate instead.
      const next = current();
      if (JSON.stringify(next) !== JSON.stringify(this.route)) this.route = next;
    });
  }

  /** Install/replace the leave guard (null clears — route teardown). */
  setLeaveGuard(guard: (() => boolean) | null): void {
    this.leaveGuard = guard;
  }

  /** TCK-0111: would the leave guard let the current view go? (Board's
   * peek consults it before swapping or closing an embedded detail.) */
  canLeave(): boolean {
    return this.leaveGuard === null || this.leaveGuard();
  }

  /** Programmatic navigation (pushState + notify). */
  go(path: string): void {
    this.push(path, null);
  }

  /** TCK-r08t: the project picker, asked for. The history entry says so,
   * and keeps saying it across a reload and Back: `/` by itself redirects
   * to the boot project's board, this one does not. */
  goToPicker(): void {
    this.push("/", { picker: true });
  }

  /** Whether the current `/` is `goToPicker`'s. */
  pickerAskedFor(): boolean {
    return (history.state as { picker?: unknown } | null)?.picker === true;
  }

  private push(path: string, state: unknown): void {
    if (this.leaveGuard !== null && !this.leaveGuard()) return;
    history.pushState(state, "", path);
    this.route = current();
  }

  /** Replace without history (the root -> primary redirect). */
  replace(path: string): void {
    history.replaceState(null, "", path);
    this.route = current();
  }
}

export const router = new Router();
