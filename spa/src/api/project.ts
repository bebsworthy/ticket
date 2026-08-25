// The active project context: `request` injects it as `X-Ticket-Project`
// on every call (TCK-0020 "Project selection"; the server defaults to its
// primary when the header is absent — the SPA always sends the route's
// project so deep links work against any registered project).

let active: string | null = null;

export function setActiveProject(code: string | null): void {
  active = code;
}

export function getActiveProject(): string | null {
  return active;
}
