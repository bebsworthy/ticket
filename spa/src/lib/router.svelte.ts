// The router (TCK-0023): hand-rolled history-API routing — no router
// dependency (bundle discipline; four routes do not justify one). Deep
// links work against `ticket serve`'s history fallback (TCK-0019: no
// extension -> index.html, `no-cache`).
//
//   /                     -> root (project picker / redirect to primary)
//   /:code                -> board
//   /:code/t/:id          -> ticket detail
//   /:code/themes         -> themes
//   /:code/q              -> open-questions inbox

export type Route =
  | { name: "root" }
  | { name: "board"; code: string }
  | { name: "detail"; code: string; id: string }
  | { name: "themes"; code: string }
  | { name: "questions"; code: string }
  | { name: "notfound"; path: string };

export function parseRoute(pathname: string): Route {
  const parts = pathname.split("/").filter((piece) => piece.length > 0);
  if (parts.length === 0) return { name: "root" };
  const code = decodeURIComponent(parts[0] as string);
  if (parts.length === 1) return { name: "board", code };
  const second = parts[1] as string;
  if (second === "themes" && parts.length === 2) return { name: "themes", code };
  if (second === "q" && parts.length === 2) return { name: "questions", code };
  if (second === "t" && parts.length === 3) {
    return { name: "detail", code, id: decodeURIComponent(parts[2] as string) };
  }
  return { name: "notfound", path: pathname };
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

class Router {
  route = $state<Route>(parseRoute(location.pathname));

  // A dirty-editor leave guard (TCK-0025): consulted on programmatic
  // navigation only (beforeunload covers reload/close). Returning false
  // cancels the go(); popstate/back cannot be cancelled and stays
  // unguarded — LOGGED as a v1 boundary.
  private leaveGuard: (() => boolean) | null = null;

  constructor() {
    window.addEventListener("popstate", () => {
      this.route = parseRoute(location.pathname);
    });
  }

  /** Install/replace the leave guard (null clears — route teardown). */
  setLeaveGuard(guard: (() => boolean) | null): void {
    this.leaveGuard = guard;
  }

  /** Programmatic navigation (pushState + notify). */
  go(path: string): void {
    if (this.leaveGuard !== null && !this.leaveGuard()) return;
    history.pushState(null, "", path);
    this.route = parseRoute(location.pathname);
  }

  /** Replace without history (the root -> primary redirect). */
  replace(path: string): void {
    history.replaceState(null, "", path);
    this.route = parseRoute(location.pathname);
  }
}

export const router = new Router();
