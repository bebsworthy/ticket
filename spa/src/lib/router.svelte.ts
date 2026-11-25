// The router (TCK-0023): hand-rolled history-API routing — no router
// dependency (bundle discipline; four routes do not justify one). Deep
// links work against `ticket serve`'s history fallback (TCK-0019: no
// extension -> index.html, `no-cache`).
//
//   /                     -> root (project picker / redirect to primary)
//   /q                    -> every project's questions inbox (TCK-st5d; a
//                            shortcode has at least two characters, so no
//                            project is ever called `q`)
//   /:code                -> the project's last ticket view (TCK-jg75: the
//                            router REPLACES the URL, query kept)
//   /:code/board|list     -> the kanban / its list form
//   /:code/timeline       -> status history timeline (TCK-0119); the old
//                            /:code/history is replaced with it
//   /:code/streams        -> the work streams, read-only (TCK-0138); the
//                            old /:code/plan is replaced with it
//   /:code/t/:id          -> ticket detail
//   /:code/themes         -> themes
//   /:code/activity       -> who did what, newest first (TCK-9trw)
//   /:code/docs[/<path>]  -> the project's documents (TCK-k59a): a folder,
//                            a document or a file, each segment encoded
//   /:code/q              -> open-questions inbox
//   /:code/q/:qid         -> one question, full page (TCK-7v8m)
//   /:code/<CODE>-<n>     -> alias of /:code/t/<CODE>-<nnnn> (TCK-0100: the
//                            natural URL guess; the router REPLACES the URL
//                            with the canonical form — `themes`/`q` are not
//                            id-shaped, so they always win)
//
// Anything else is `notfound`, which carries the first segment as `code`
// when it is shortcode-shaped (TCK-0100: the 404 renders inside the shell,
// with that project's nav and a link back to it).

import { flushSync } from "svelte";
import { isTicketView, lastView, type TicketView } from "./lastView.ts";
import { jumpIdFor } from "./paletteJump.ts";

export type Route =
  | { name: "root" }
  | { name: "inbox" }
  | { name: TicketView; code: string }
  | { name: "detail"; code: string; id: string }
  | { name: "themes"; code: string }
  | { name: "activity"; code: string }
  /** `path` relative to the project root; "" is the root itself. */
  | { name: "docs"; code: string; path: string }
  | { name: "questions"; code: string }
  | { name: "question"; code: string; qid: string }
  | { name: "notfound"; path: string; code: string | null };

/** The sidebar's destinations inside a project. */
export type Section = TicketView | "themes" | "activity" | "docs" | "questions";

/** Where a ticket page was opened from (TCK-jg75): what stays highlighted,
 * and where Esc and the breadcrumb go back to. Carried by the page's
 * history entry, so it survives a reload and Back. */
export interface Origin {
  section: Section;
  url: string;
}

/** A question before leaving (TCK-hr1p): LeaveDialog shows it, `run` is
 * what the answer Leave does. */
export interface LeaveRequest {
  question: string;
  run: () => void;
}

/** The question before going to `to` (null: elsewhere than a path), if any. */
export type LeaveGuard = (to: string | null) => string | null;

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
  if (second === "activity" && parts.length === 2) return { name: "activity", code };
  if (second === "docs") return { name: "docs", code, path: parts.slice(2).map(safeDecode).join("/") };
  if (second === "q" && parts.length === 2) return { name: "questions", code };
  if (second === "history" && parts.length === 2) return { name: "timeline", code };
  if (second === "plan" && parts.length === 2) return { name: "streams", code };
  if (isTicketView(second) && parts.length === 2) return { name: second, code };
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

/** The canonical pathname for a URL that stands for another — an id alias
 * (TCK-0100: `/:code/:id` -> `/:code/t/:id`), the project's bare URL (its
 * last ticket view), the timeline's old one (TCK-jg75) or the streams' old
 * one (TCK-01fd) — or null when
 * `pathname` is canonical. The router replaces the URL with it, so the
 * address bar, copy-link, and history all carry the one canonical form. */
export function canonicalPath(pathname: string): string | null {
  const parts = pathname.split("/").filter((piece) => piece.length > 0);
  if (parts.length === 0 || parts.length > 2) return null;
  const code = safeDecode(parts[0] as string);
  if (code === "q") return null;
  if (parts.length === 1) return `/${parts[0]}/${lastView(code)}`;
  const second = safeDecode(parts[1] as string);
  if (second === "history") return `/${parts[0]}/timeline`;
  if (second === "plan") return `/${parts[0]}/streams`;
  const id = aliasId(code, second);
  return id === null ? null : `/${parts[0]}/t/${encodeURIComponent(id)}`;
}

/** TCK-0100: the shell nav's active entry for `route` — ONE place decides
 * "where am I". A ticket page sits under the section it was opened from
 * (`from`, TCK-jg75); root, the all-projects inbox and a 404 activate
 * nothing. */
export function navSection(route: Route, from: Section | null = null): Section | null {
  switch (route.name) {
    case "detail":
      return from;
    case "question":
      return "questions";
    case "root":
    case "inbox":
    case "notfound":
      return null;
    default:
      return route.name;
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

/** The origin the current history entry carries, if any. */
function storedOrigin(): Origin | null {
  const from = (history.state as { from?: Partial<Origin> } | null)?.from;
  return typeof from?.section === "string" && typeof from.url === "string"
    ? { section: from.section, url: from.url }
    : null;
}

class Router {
  route = $state<Route>(current());
  /** The current entry's origin (a ticket page's; null elsewhere). Raw: it
   * goes back into `history.state`, which cannot clone a proxy (TCK-hr1p). */
  from = $state.raw<Origin | null>(storedOrigin());
  private listeners = new Set<() => void>();

  // A dirty-editor leave guard (TCK-0025): consulted on programmatic
  // navigation only (beforeunload covers reload/close). It gives the
  // question to ask, or null when nothing would be lost; popstate/back
  // cannot be cancelled and stays unguarded — LOGGED as a v1 boundary.
  private leaveGuard: LeaveGuard | null = null;
  /** The question being asked (TCK-hr1p), if any. */
  leaving = $state.raw<LeaveRequest | null>(null);

  constructor() {
    window.addEventListener("popstate", () => {
      // TCK-0111: a history step that lands on the SAME route (the board's
      // `?peek=` entry, a document's `#heading`) keeps the route object, so the shell's
      // `{#key route}` does not remount the view — the view reads its own
      // query state on popstate instead.
      const next = current();
      if (JSON.stringify(next) !== JSON.stringify(this.route)) this.set(next);
      else this.from = storedOrigin();
    });
  }

  /** Run `listener` on every route change, before anything renders it. */
  onRoute(listener: () => void): void {
    this.listeners.add(listener);
  }

  private set(next: Route): void {
    this.from = storedOrigin();
    this.route = next;
    for (const listener of this.listeners) listener();
  }

  /** The page we are on, as the origin of a ticket of project `code`: a
   * ticket page passes its own on. Null where there is nothing in that
   * project to go back to. */
  private here(code: string): Origin | null {
    const route = this.route;
    if (route.name === "detail") return route.code === code ? this.from : null;
    const section = route.name === "inbox" ? "questions" : navSection(route);
    if (section === null || (route.name !== "inbox" && "code" in route && route.code !== code)) return null;
    const params = new URLSearchParams(location.search);
    params.delete("peek");
    const search = params.toString();
    const hash = section === "docs" ? location.hash : "";
    return { section, url: `${location.pathname}${search ? `?${search}` : ""}${hash}` };
  }

  /** Install/replace the leave guard (null clears — route teardown: what
   * it was asking is dropped). */
  setLeaveGuard(guard: LeaveGuard | null): void {
    this.leaveGuard = guard;
    if (guard === null) this.leaving = null;
  }

  /** Do `run`, which takes the current view away (TCK-0111: a peek's swap
   * or close too): now when the leave guard has no question, else on the
   * answer Leave. Never do early what only follows a move that happens.
   * `to`: the path it goes to, if that is what it does. */
  leave(run: () => void, to: string | null = null): void {
    const question = this.leaveGuard?.(to) ?? null;
    if (question === null) run();
    else this.ask(question, run);
  }

  /** Ask `question`; `run` on Leave. One question at a time: a second one
   * takes the first one's place. */
  ask(question: string, run: () => void): void {
    this.leaving = { question, run };
  }

  /** The answer to the question being asked. The dialog goes first: the
   * focus is the page's again before anything moves it. */
  answer(leave: boolean): void {
    const request = this.leaving;
    this.leaving = null;
    if (request === null || !leave) return;
    flushSync();
    request.run();
  }

  /** Programmatic navigation (pushState + notify). `then` runs once there:
   * never when the leave guard's question is answered Stay. */
  go(path: string, then?: () => void): void {
    const target = parseRoute(new URL(path, location.origin).pathname);
    const from = target.name === "detail" ? this.here(target.code) : null;
    this.push(path, from && { from }, then);
  }

  /** TCK-r08t: the project picker, asked for. The history entry says so,
   * and keeps saying it across a reload and Back: `/` by itself redirects
   * to the boot project, this one does not. */
  goToPicker(): void {
    this.push("/", { picker: true });
  }

  /** Whether the current `/` is `goToPicker`'s. */
  pickerAskedFor(): boolean {
    return (history.state as { picker?: unknown } | null)?.picker === true;
  }

  private push(path: string, state: unknown, then?: () => void): void {
    this.leave(() => {
      history.pushState(state, "", path);
      this.set(current());
      then?.();
    }, path);
  }

  /** Replace without history (the root -> primary redirect). One ticket
   * page replaced by another (its canonical id) keeps its origin. */
  replace(path: string): void {
    const ticket = this.route.name === "detail" && parseRoute(new URL(path, location.origin).pathname).name === "detail";
    history.replaceState(ticket ? history.state : null, "", path);
    this.set(current());
  }
}

export const router = new Router();
