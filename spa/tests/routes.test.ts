// Route smoke over the full App shell (the jsdom half of the Playwright
// split — the browser half lives in e2e/): every route mounts against a
// mocked /api (envelope-shaped), the switcher lists the registry, board
// columns render (unknown statuses fold into "other"), the detail deep
// link renders markdown through MarkdownView, and the seeded 409 surfaces
// the conflict commands VERBATIM (the ticket's acceptance).

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { canonicalPath, isPlainClick, navSection, parseRoute, router } from "../src/lib/router.svelte.ts";
import { closePalette, palette, togglePalette } from "../src/lib/palette.svelte.ts";
import { projectPath } from "../src/lib/ticketViews.svelte.ts";
import { help } from "../src/lib/help.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { captureDefault, envelopeError, jsonResponse, mountInto, navigate, ok, openMenu, settled, sseStream, apiUrl } from "./helpers.ts";

// --- the mocked world -------------------------------------------------------------

const SEEDED_409 = {
  ok: true,
  data: {
    tickets: [],
    imports: [],
    adoptions: [],
    conflicts: [
      {
        path: "/tmp/hermetic-x/docs/tasks/TCK-0001-Foundation/spec.md",
        file_hash: "9b2f",
        db_rev: "5a1c",
        reason: "both sides changed since the last sync point",
        commands: {
          keep_file:
            "ticket sync --keep-file /tmp/hermetic-x/docs/tasks/TCK-0001-Foundation/spec.md",
          keep_db: "ticket sync --keep-db  TCK-0001:spec.md", // two spaces — byte-pinned
        },
      },
    ],
    extra: [],
    counts: { conflicts: 1, missing: 0, extra: 0, clean: 3 },
    stray_temp_files: [],
  },
};

const TASKS = {
  rows: [
    ticket("TCK-0001", "Foundation", "todo"),
    ticket("TCK-0002", "Editor spike", "todo"),
    ticket("TCK-0003", "Serve loop", "doing"),
    ticket("TCK-0004", "Exotic", "waiting-for-human"), // free-form status
  ],
  total: 4,
  shown: 4,
  truncated: false,
  limit: 50,
};

const CLOSED = {
  rows: [ticket("TCK-0005", "Registry", "done"), ticket("TCK-0006", "Skill docs", "canceled")],
  total: 2,
  shown: 2,
  truncated: false,
  limit: 50,
};

function ticket(id: string, title: string, status: string) {
  return {
    id,
    num: Number(id.split("-")[1]),
    title,
    status,
    theme: status === "doing" ? "web-ui" : null,
    release: 3,
    created_at: "2026-08-24T18:00:00Z",
    modified_at: "2026-08-24T18:00:00Z",
    closed_at: null,
    status_changed_at: "2026-08-24T18:00:00Z",
    desc_hash: "d1",
    spec_hash: "s1",
    revision: "r1",
    description: "# Description\n\nSome *markdown* here.",
    spec: "# Spec\n\n| a | b |\n| - | - |\n| 1 | 2 |",
    deleted_at: null,
  };
}

const DETAIL_MARKDOWN = [
  "# The description",
  "",
  "Raw html stays text: <script>alert(1)</script>",
  "",
  "| col | val |",
  "| --- | --- |",
  "| x | 1 |",
].join("\n");

let healthFails = false;
// TCK-ej25: the server's boot project (null = started outside any), and
// what `/api/projects` answers instead of the two-project listing.
let served: string | null = "TCK";
let projectsOverride: (() => Response) | null = null;
// TCK-0055: every /api/search call the palette makes, in order — the
// full-text fallback contract (title first; "all" only on a 3+-char miss).
// TCK-f5at: the project menu's reads of every project's open questions.
const globalReads: string[] = [];
let globalFails = false;
const searchCalls: Array<{ q: string | null; scope: string | null }> = [];
// TCK-9hkw: every lookup by id (GET /api/lookup), `<q> in <project>`, and
// what the server answers.
const lookupCalls: string[] = [];
const hit = (match: "exact" | "partial" | "word", id: string, title: string, status: string, more = {}) => ({
  kind: "ticket", project: id.split("-")[0], id, ticket: null, title, status, match, ...more,
});
const question = (match: "exact" | "partial" | "word", project: string, id: string, title: string, status: string) =>
  hit(match, id, title, status, { kind: "question", project, ticket: `${project}-0001` });
const LOOKUPS: Record<string, unknown[]> = {
  "TCK-0005": [hit("exact", "TCK-0005", "Registry", "done")],
  "5": [hit("exact", "TCK-0005", "Registry", "done")],
  "7": [hit("exact", "TCK-0007", "Seventh", "todo")],
  "TCK-0001": [hit("exact", "TCK-0001", "Foundation", "todo")],
  "ALP-00krg": [hit("exact", "ALP-00krg", "Elsewhere", "todo")],
  "q-ca1": [
    question("partial", "ALP", "q-ca1zzzz", "Which one?", "open"),
    question("partial", "TCK", "q-ca1cyjb", "Which form?", "resolved"),
  ],
  "`TCK-0005`, TCK-0007": [hit("exact", "TCK-0005", "Registry", "done"), hit("exact", "TCK-0007", "Seventh", "todo")],
  // Words: one that is an id, and one that starts some and is in titles.
  dark: [hit("exact", "TCK-dark", "Named like a word", "todo")],
  cafe: [hit("word", "TCK-cafe9", "Not a coffee", "todo"), hit("word", "TCK-0001", "Foundation", "todo")],
};

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = apiUrl(input);
  const path = url.pathname;
  const respond = (body: unknown, status = 200) =>
    Promise.resolve(status === 409 ? jsonResponse(body, 409) : ok(body));
  if (path === "/api/events") return Promise.resolve(sseStream());
  if (path === "/api/health") {
    if (healthFails) {
      return Promise.resolve(
        jsonResponse({ ok: false, error: { code: "storage", message: "registry unavailable", details: null } }, 500),
      );
    }
    return respond({ served, versions: { app: "0.4.0", md_fmt: 2 } });
  }
  if (path === "/api/projects") {
    if (projectsOverride) return Promise.resolve(projectsOverride());
    return respond([
      { shortcode: "TCK", path: "/tmp/hermetic-x", task_dir: "/tmp/hermetic-x/docs/tasks", registered_at: "2026-08-24T18:00:00Z", tickets: 4, open_tickets: 3 },
      { shortcode: "ALP", path: "/tmp/alpine", task_dir: "/tmp/alpine/docs/tasks", registered_at: "2026-08-24T18:00:00Z", tickets: null, open_tickets: null },
    ]);
  }
  if (path === "/api/tasks") {
    // The board (TCK-0024) fetches both status groups explicitly.
    const group = url.searchParams.getAll("status")[0];
    return respond(group === "closed" ? CLOSED : TASKS);
  }
  if (path === "/api/questions" && url.project === null) {
    globalReads.push(url.pathname + url.search);
    if (globalFails) return Promise.resolve(envelopeError(500, "storage", "no"));
    return respond({
      projects: [
        { shortcode: "TCK", open: 3, doing: 1, to_decide: 2, error: null },
        { shortcode: "ALP", open: null, doing: null, to_decide: null, error: { code: "storage", message: "gone", details: null } },
      ],
      rows: [],
      total: 0,
      shown: 0,
    });
  }
  if (path === "/api/questions") {
    // The inbox (open+answered in one call) and the nav badge (open only).
    const statuses = url.searchParams.getAll("status");
    const open = {
      id: "q-000001",
      date: "2026-08-24T18:00:00Z",
      status: "open",
      question: "Which DB driver should the mirror use?",
      suggestions: [{ text: "rusqlite", approved: false }],
      answer: null,
      ticket: "TCK-0001",
      ticket_title: "Foundation",
      ticket_deleted: false,
    };
    const answered = {
      id: "q-000002",
      date: "2026-08-23T18:00:00Z",
      status: "answered",
      question: "Settled already?",
      suggestions: [],
      answer: { date: "2026-08-24T10:00:00Z", text: "yes" },
      ticket: "TCK-0003",
      ticket_title: "Serve loop",
      ticket_deleted: false,
    };
    const rows = statuses.includes("answered") ? [open, answered] : [open];
    return respond({ rows, total: rows.length, shown: rows.length });
  }
  if (path === "/api/tasks/TCK-0001") {
    return respond({
      ticket: TASKS.rows[0],
      links: { id: "TCK-0001", blocks: [], blocked_by: [], related: [] },
      open_comments: 1,
      open_questions: 2,
      open_question_ids: ["q1"],
      open_comment_ids: ["c1"],
      // One open desc row — the header count derives from these rows
      // (TCK-0026) and must agree with `open_comments` (the real server
      // always keeps them consistent).
      comments: [
        {
          id: "c1",
          date: "2026-08-24T18:00:00Z",
          target: "desc",
          target_revision: "aaaa1111aaaa1111",
          from: "L1-C1",
          to: "L1-C5",
          src_text: "# Fou",
          text: "a seeded comment",
          status: "open",
          drifted: false,
        },
      ],
      deleted: false,
    });
  }
  if (path === "/api/tasks/TCK-0001/desc") {
    return respond({ target: "desc", hash: "d1", content: DETAIL_MARKDOWN });
  }
  if (path === "/api/tasks/TCK-0001/spec") {
    return respond({ target: "spec", hash: "s1", content: "# Spec\n\nbody\n" });
  }
  if (path === "/api/themes") {
    return respond([
      { slug: "web-ui", name: "Web UI", description: null, color: "#0969da", tickets: 1 },
      { slug: "storage", name: "Storage", description: "db + mirrors", color: null, tickets: 2 },
    ]);
  }
  if (path === "/api/search") {
    searchCalls.push({ q: url.searchParams.get("q"), scope: url.searchParams.get("scope") });
    const q = url.searchParams.get("q") ?? "";
    if (url.searchParams.get("scope") === "title") {
      // "foundation" is a TITLE hit; everything else misses titles.
      return respond(
        q === "foundation" || q === "TCK-0001" // TCK-0094: an id that is ALSO a hit
          ? [{ id: "TCK-0001", score: 1, hits: [{ source: "title", snippet: "Founda…tion" }] }]
          : q === "cafe"
            ? ["TCK-0001", "TCK-0002"].map((id) => ({ id, score: 1, hits: [{ source: "title", snippet: "A «cafe»" }] }))
          : q === "backoff"
            ? // TCK-0095: a real FTS5 snippet — `«…»` around each hit.
              [{ id: "TCK-0009", score: 1, hits: [{ source: "title", snippet: "Exponential «backoff» for «sync» retries" }] }]
            : [],
      );
    }
    // scope "all": one ticket matches ONLY in its body.
    return respond(
      q === "xylophone"
        ? [{ id: "TCK-0003", score: 0.5, hits: [{ source: "desc", snippet: "…xylophone solo…" }] }]
        : q === "zither"
          ? [{ id: "TCK-0003", score: 0.5, hits: [{ source: "report", snippet: "chose a «zither»" }] }]
          : [],
    );
  }
  if (path === "/api/lookup") {
    const q = url.searchParams.get("q")!;
    lookupCalls.push(`${q} in ${url.searchParams.get("project")}`);
    return respond({ rows: LOOKUPS[q] ?? [], skipped: [] });
  }
  if (path === "/api/sync") return Promise.resolve(jsonResponse(SEEDED_409, 409));
  // Tickets beyond the detail fixture: two that the palette opens, and the
  // server's 404 for anything else.
  const show = /^\/api\/tasks\/([^/]+)$/.exec(path);
  if (show) {
    const id = decodeURIComponent(show[1]!);
    const base = { links: { id, blocks: [], blocked_by: [], related: [] }, open_comments: 0, open_questions: 0, open_question_ids: [], open_comment_ids: [], comments: [] };
    if (id === "TCK-0005") return respond({ ...base, ticket: CLOSED.rows[0], deleted: false });
    if (id === "TCK-0007") return respond({ ...base, ticket: ticket("TCK-0007", "Seventh", "todo"), deleted: false });
    return Promise.resolve(envelopeError(404, "not_found", `ticket ${id} not found in project TCK`, null));
  }
  return respond({ unexpected: path, init });
}

// --- harness ----------------------------------------------------------------------

let cleanup: (() => void) | null = null;

function mountApp(): HTMLElement {
  const harness = mountInto(App, {});
  cleanup = harness.destroy;
  return harness.target;
}

async function goto(path: string): Promise<void> {
  history.pushState(null, "", path);
  window.dispatchEvent(new PopStateEvent("popstate"));
  flushSync();
}

async function waitForNode(selector: string): Promise<Element> {
  let found: Element | null = null;
  const deadline = Date.now() + 2000;
  while (Date.now() < deadline) {
    flushSync();
    found = document.querySelector(selector);
    if (found) return found;
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  throw new Error(`timed out waiting for ${selector}`);
}

/** Wait until `selector` exists with exactly `count` descendants matching `inner`. */
async function waitForCount(selector: string, inner: string, count: number): Promise<Element> {
  const deadline = Date.now() + 2000;
  let node: Element | null = null;
  while (Date.now() < deadline) {
    flushSync();
    node = document.querySelector(selector);
    if (node && node.querySelectorAll(inner).length === count) return node;
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  throw new Error(`timed out waiting for ${count}x ${inner} in ${selector}`);
}

beforeEach(() => {
  resetQueries();
  localStorage.clear();
  navigate("/");
  globalReads.length = 0;
  globalFails = false;
  healthFails = false;
  served = "TCK";
  projectsOverride = null;
  searchCalls.length = 0;
  lookupCalls.length = 0;
  vi.stubGlobal("fetch", vi.fn(apiFetch));
});

afterEach(() => {
  cleanup?.();
  cleanup = null;
  closePalette(); // no-op unless a palette test left it open
  vi.unstubAllGlobals();
});

// --- the routes -------------------------------------------------------------------

describe("App route smoke (jsdom)", () => {
  it("the root redirects to the primary's board once health resolves", async () => {
    await goto("/");
    const target = mountApp();
    // Root is a redirect route by design: the moment /api/health names the
    // primary, the shell REPLACEs "/" with /TCK (no back-trap) and the
    // board takes over.
    await waitForNode('[data-testid="ticket-card"]');
    expect(location.pathname).toBe("/TCK/board");
    expect(target.querySelector('[data-testid="board"]')).toBeTruthy();
  });

  it("a failed health check falls back to the project picker", async () => {
    healthFails = true;
    await goto("/");
    const target = mountApp();
    const error = await waitForNode('[data-testid="root-error"]');
    expect(error.textContent).toContain("registry unavailable");
    await waitForCount("ul", "button", 2); // the registry listing
    const labels = [...target.querySelectorAll("ul button")].map((b) => b.textContent);
    expect(labels.join()).toContain("TCK");
    expect(labels.join()).toContain("ALP");
    expect(labels.join()).toContain("unavailable"); // ALP is closed (null count)
    // TCK-590a: the open tickets (3 of 4), not all of them.
    expect(labels.join()).toContain("3 open");
    expect(labels.join()).not.toContain("4");
  });

  it("no boot project (served: null): the picker, no redirect, no Serving note; a card opens its board", async () => {
    served = null;
    await goto("/");
    const target = mountApp();
    await waitForCount('[data-testid="project-list"]', '[data-testid="project-card"]', 2);
    expect(location.pathname).toBe("/");
    expect(target.querySelector('[data-testid="root-primary"]')).toBeNull();
    expect(target.querySelector('[data-testid="root-error"]')).toBeNull();
    expect(target.textContent).not.toContain("Serving");
    expect(target.textContent).not.toContain("None yet");
    target.querySelector<HTMLButtonElement>('[data-testid="project-card"]')!.click();
    await waitForNode('[data-testid="board"]');
    expect(location.pathname).toBe("/TCK/board");
  });

  it("TCK-r08t: a 404's `Pick a project` opens the picker itself, boot project or not, and Back keeps it", async () => {
    await goto("/-weird-/x");
    const target = mountApp();
    const pick = (await waitForNode('[data-testid="notfound-back"]')) as HTMLAnchorElement;
    expect(pick.getAttribute("href")).toBe("/"); // ⌘-click: a new tab on the server's own home
    pick.click();
    await waitForCount('[data-testid="project-list"]', '[data-testid="project-card"]', 2);
    const note = await waitForNode('[data-testid="root-primary"]'); // health answered: no redirect
    expect(note.textContent?.trim()).toBe("Serving TCK · 3 open");
    expect(location.pathname).toBe("/");
    expect(target.querySelector("h1")?.textContent).toBe("ticket");
    // A reload keeps the entry's state, so a fresh app on it stays too.
    cleanup?.();
    cleanup = null;
    resetQueries();
    mountApp();
    await waitForNode('[data-testid="root-primary"]');
    expect(location.pathname).toBe("/");
  });

  it("no boot project and an empty registry: the init hint", async () => {
    served = null;
    projectsOverride = () => ok([]);
    await goto("/");
    const target = mountApp();
    const hint = await waitForNode(".hint");
    expect(hint.textContent).toContain("ticket init");
    expect(target.querySelector('[data-testid="projects-error"]')).toBeNull();
    expect(target.textContent).not.toContain("Serving");
  });

  it("a failed project listing shows its error instead of the empty hint", async () => {
    served = null;
    projectsOverride = () => envelopeError(500, "storage", "cannot parse /tmp/hermetic-x/projects.toml");
    await goto("/");
    const target = mountApp();
    const error = await waitForNode('[data-testid="projects-error"]');
    expect(error.textContent).toContain("cannot parse /tmp/hermetic-x/projects.toml");
    expect(target.textContent).not.toContain("None yet");
  });

  it("the board groups the canonical columns and folds unknown statuses", async () => {
    await goto("/TCK");
    const target = mountApp();
    await waitForNode('[data-testid="ticket-card"]');
    // All four open columns always render (counts included)…
    const columns = [...target.querySelectorAll('[data-testid="board-column"]')];
    const statuses = columns.map((c) => c.getAttribute("data-status"));
    expect(statuses).toEqual(["idea", "backlog", "todo", "doing", "other"]);
    const todo = columns.find((c) => c.getAttribute("data-status") === "todo");
    expect(todo?.querySelectorAll('[data-testid="ticket-card"]')).toHaveLength(2);
    const other = columns.find((c) => c.getAttribute("data-status") === "other");
    expect(other?.querySelector('[data-testid="ticket-card"][data-id="TCK-0004"]')).toBeTruthy();
    // …the theme chip reaches the card (the fixture themes only "doing");
    // the column carries the status.
    const doing = columns.find((c) => c.getAttribute("data-status") === "doing");
    expect(doing?.querySelector('[data-testid="ticket-card"] [data-testid="theme-chip"]')).toBeTruthy();
    // The Closed group is collapsed by default with its counts.
    const toggle = target.querySelector('[data-testid="closed-toggle"]');
    expect(toggle?.textContent).toContain("Closed (2)");
    expect(target.querySelectorAll('[data-status="done"]')).toHaveLength(0);
    toggle!.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    await waitForNode('[data-status="done"]');
    expect(target.querySelector('[data-status="canceled"]')).toBeTruthy();
  });

  const items = (): HTMLAnchorElement[] => [
    ...document.querySelectorAll<HTMLAnchorElement>('[data-testid="project-item"]'),
  ];
  const text = (el: Element): string => (el.textContent ?? "").replace(/\s+/g, " ").trim();

  it("TCK-f5at: the project menu lists the registry as links, the route's project checked; questions are read on open", async () => {
    await goto("/TCK");
    mountApp();
    await waitForNode('[data-testid="ticket-card"]');
    const trigger = document.querySelector('[data-testid="project-switcher"]')!;
    expect(text(trigger)).toBe("Project TCK");
    expect(items()).toHaveLength(0);
    expect(globalReads).toEqual([]);
    openMenu("project-switcher");
    await waitForNode('[data-testid="project-item"] .count');
    expect(globalReads).toEqual(["/api/questions?status=open"]);
    expect(items().map(text)).toEqual(["TCK 3 open 2", "ALP (unavailable)"]);
    expect(items().map((item) => item.getAttribute("href"))).toEqual(["/TCK/board", "/ALP/board"]);
    expect(items().map((item) => item.getAttribute("aria-current"))).toEqual(["true", null]);
    const all = document.querySelector('[data-testid="project-item-all"]')!;
    expect(text(all)).toBe("All questions 2");
    expect(all.getAttribute("href")).toBe("/q");
    // A modified click is the browser's; a plain one routes and keeps the page.
    expect(captureDefault(items()[1]!, { metaKey: true })).toBe(false);
    expect(location.pathname).toBe("/TCK/board");
    openMenu("project-switcher");
    await waitForNode('[data-testid="project-item"]');
    items()[1]!.click();
    flushSync();
    expect(location.pathname).toBe("/ALP/board");
    await settled(() => expect(items()).toHaveLength(0));
  });

  it("TCK-f5at: a failed questions read hides the counts only", async () => {
    globalFails = true;
    await goto("/TCK");
    mountApp();
    openMenu("project-switcher");
    await settled(() => expect(items().map(text)).toEqual(["TCK 3 open", "ALP (unavailable)"]));
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(document.querySelector('[data-testid="project-menu"] .count')).toBeNull();
    expect(text(document.querySelector('[data-testid="project-item-all"]')!)).toBe("All questions");
  });

  it("TCK-f5at: no registered project: the served one and the `ticket init` hint", async () => {
    projectsOverride = () => ok([]);
    await goto("/ZED");
    mountApp();
    openMenu("project-switcher");
    const hint = await waitForNode('[data-testid="project-none"]');
    expect(hint.textContent).toContain("ticket init");
    expect(items().map(text)).toEqual(["ZED"]);
  });

  it("TCK-f5at: the sidebar folds with the button, remembers it, and keeps the focus on the button", async () => {
    await goto("/TCK");
    mountApp();
    await waitForNode('[data-testid="ticket-card"]');
    const side = () => document.querySelector('[data-testid="sidebar"]')!;
    const fold = () => document.querySelector<HTMLButtonElement>('[data-testid="nav-fold"]')!;
    // jsdom's window is 1024 wide: folded by itself, and nothing stored.
    expect(side().classList.contains("folded")).toBe(true);
    expect(fold().getAttribute("aria-expanded")).toBe("false");
    expect(localStorage.getItem("ticket.spa.sidebar")).toBeNull();
    const board = document.querySelector('[data-testid="nav-board"]')!;
    expect(board.textContent?.trim()).toBe("Board"); // named, the label only hidden
    expect(board.getAttribute("title")).toBe("Board");
    fold().click();
    flushSync();
    expect(side().classList.contains("folded")).toBe(false);
    expect(fold().getAttribute("aria-expanded")).toBe("true");
    expect(localStorage.getItem("ticket.spa.sidebar")).toBe("open");
    await settled(() => expect(document.activeElement).toBe(fold()));
    expect(document.querySelector('[data-testid="nav-board"]')!.getAttribute("title")).toBeNull();
    cleanup?.();
    cleanup = null;
    mountApp();
    expect(side().classList.contains("folded")).toBe(false);
    fold().click();
    flushSync();
    expect(localStorage.getItem("ticket.spa.sidebar")).toBe("folded");
  });

  it("TCK-f5at: with nothing stored the fold follows the window's width, live", async () => {
    const before = window.innerWidth;
    const size = (width: number) => {
      Object.defineProperty(window, "innerWidth", { value: width, configurable: true, writable: true });
      window.dispatchEvent(new Event("resize"));
      flushSync();
    };
    try {
      await goto("/TCK");
      mountApp();
      const folded = () => document.querySelector('[data-testid="sidebar"]')!.classList.contains("folded");
      size(1200);
      expect(folded()).toBe(false);
      size(1199);
      expect(folded()).toBe(true);
    } finally {
      size(before);
    }
  });

  it("TCK-f5at: `[` folds — however the layout types it — and not while typing, in a menu or as another shortcut", async () => {
    await goto("/TCK");
    mountApp();
    await waitForNode('[data-testid="ticket-card"]');
    const folded = () => document.querySelector('[data-testid="sidebar"]')!.classList.contains("folded");
    const press = (init: KeyboardEventInit, on: Element = document.body) => {
      on.dispatchEvent(new KeyboardEvent("keydown", { key: "[", bubbles: true, cancelable: true, ...init }));
      flushSync();
    };
    const toggles = (init: KeyboardEventInit, on?: Element): boolean => {
      const before = folded();
      press(init, on);
      return folded() !== before;
    };
    expect(toggles({})).toBe(true);
    expect(toggles({ altKey: true, shiftKey: true })).toBe(true); // AZERTY: ⌥⇧5
    expect(toggles({ altKey: true, ctrlKey: true })).toBe(true); // AltGr
    expect(toggles({ metaKey: true })).toBe(false); // ⌘[ is Back
    expect(toggles({ ctrlKey: true })).toBe(false);
    expect(toggles({}, document.querySelector('[data-testid="filter-text"]')!)).toBe(false);
    openMenu("project-switcher");
    const item = await waitForNode('[data-testid="project-item"]');
    expect(toggles({}, item)).toBe(false);
  });

  it("the detail deep link renders meta + markdown through MarkdownView", async () => {
    await goto("/TCK/t/TCK-0001");
    const target = mountApp();
    const title = await waitForNode('[data-testid="detail-title"]');
    expect(title.textContent).toBe("Foundation");
    const facts = target.querySelector(".facts")?.textContent ?? "";
    // TCK-0034: pluralization is correct — one comment reads singular.
    expect(facts).toContain("1 open comment");
    expect(facts).not.toContain("1 open comments");
    expect(facts).toContain("2 open questions");
    // The description went through the sanitized renderer:
    const rendered = target.querySelector(".md-render");
    expect(rendered?.querySelectorAll("table")).toHaveLength(1);
    expect(rendered?.querySelector("script")).toBeNull();
    expect(rendered?.textContent).toContain("<script>alert(1)</script>");
  });

  it("check-sync renders the seeded 409's commands VERBATIM", async () => {
    await goto("/TCK/t/TCK-0001");
    const target = mountApp();
    await waitForNode('[data-testid="detail-title"]');
    const probe = [...target.querySelectorAll("button")].find(
      (button) => button.textContent === "Check sync",
    );
    expect(probe).toBeTruthy();
    probe!.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    const box = await waitForNode('[data-testid="conflict-commands"]');
    const lines = [...box.querySelectorAll('[data-testid="conflict-command"]')].map(
      (el) => el.textContent,
    );
    expect(lines).toEqual([
      "ticket sync --keep-file /tmp/hermetic-x/docs/tasks/TCK-0001-Foundation/spec.md",
      "ticket sync --keep-db  TCK-0001:spec.md",
    ]);
    expect(box.querySelector(".reason")?.textContent).toContain("both sides changed");
  });

  it("themes renders the manager table", async () => {
    await goto("/TCK/themes");
    const target = mountApp();
    const rows = await waitForNode('[data-testid="themes-row"]');
    expect(target.querySelectorAll('[data-testid="themes-row"]')).toHaveLength(2);
    // TCK-0035 T2: used-first ordering — find web-ui wherever it sorts.
    const uiRow = target.querySelector('[data-testid="themes-row"][data-slug="web-ui"]');
    expect(uiRow?.querySelector('[data-testid="theme-name"]')?.textContent).toContain("Web UI");
    expect(uiRow?.querySelector('[data-testid="theme-usage"]')?.textContent).toBe("1");
    // jsdom normalizes hex colors in the style attribute to rgb() — the
    // point is the API color reached the SYNC-ENGINE swatch's style.
    // web-ui carries the seeded color in this fixture.
    expect(uiRow?.querySelector('[data-testid="theme-swatch"]')?.getAttribute("style")).toContain(
      "rgb(9, 105, 218)",
    );
    // The manager carries the create form with its live slug preview line.
    expect(target.querySelector('[data-testid="theme-create"]')).toBeTruthy();
    expect(target.querySelector('[data-testid="theme-slug-preview"]')).toBeTruthy();
  });

  it("the questions inbox: To decide first, grouped by ticket; Waiting on agent one tab away", async () => {
    await goto("/TCK/q");
    const target = mountApp();
    const list = await waitForNode('[data-testid="inbox-list"]');
    let rows = list.querySelectorAll('[data-testid="inbox-row"]');
    expect(rows.length).toBe(1);
    expect(rows[0]?.getAttribute("data-qid")).toBe("q-000001");
    expect(rows[0]?.getAttribute("data-status")).toBe("open");
    expect(rows[0]?.textContent).toContain("Which DB driver");
    const group = list.querySelector('[data-testid="inbox-group"]')!;
    expect(group.textContent).toContain("TCK-0001");
    expect(group.textContent).toContain("Foundation");
    // The one panel shows the selected (first) question, with its ticket's focus link.
    expect(target.querySelector('[data-testid="inbox-panel"] [data-testid="decision-panel"]')?.getAttribute("data-qid")).toBe("q-000001");
    target.querySelector<HTMLButtonElement>('[data-testid="inbox-tab-waiting"]')!.click();
    await waitForNode('[data-testid="inbox-tab-waiting"][aria-selected="true"]');
    const waiting = await waitForNode('[data-testid="inbox-list"]');
    rows = waiting.querySelectorAll('[data-testid="inbox-row"]');
    expect(rows.length).toBe(1);
    expect(rows[0]?.getAttribute("data-status")).toBe("answered");
    // The row shows its outcome (TCK-y72z).
    const outcome = await waitForNode('[data-testid="inbox-item"][data-qid="q-000002"] [data-testid="q-outcome"]');
    expect(outcome.textContent).toContain("yes");
  });

  it("a COLD load of a non-primary project fires only that project's requests (the project-context race)", async () => {
    // Two mocked projects answering DIFFERENT rows per path project
    // (`/api/projects/<CODE>/…`). The code must be derived from the route
    // at REQUEST time (the route is module-initial state) — the setup-time fetches used to
    // fire before any $effect could publish the project, so /ALP/q
    // rendered the PRIMARY's rows with foreign links (Run 2 F2).
    const calls: Array<{ path: string; project: string | null }> = [];
    const twoProjectFetch = (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
      const url = apiUrl(input);
      const project = url.project; // TCK-nmah: the path names it
      calls.push({ path: url.pathname + url.search, project });
      if (url.pathname === "/api/events") return Promise.resolve(sseStream());
      if (url.pathname === "/api/questions") {
        const base = {
          date: "2026-08-24T18:00:00Z",
          status: "open",
          question: "Which project is this?",
          suggestions: [],
          answer: null,
          ticket_deleted: false,
        };
        const rows =
          project === "ALP"
            ? [{ ...base, id: "q-000001", ticket: "ALP-0001", ticket_title: "Alpine only" }]
            : [{ ...base, id: "q-000009", ticket: "TCK-0001", ticket_title: "Primary leak" }];
        return Promise.resolve(ok({ rows, total: rows.length, shown: rows.length }));
      }
      return Promise.resolve(ok({ unexpected: url.pathname }));
    };
    vi.stubGlobal("fetch", vi.fn(twoProjectFetch));

    // The direct navigation — a cold full load of the INBOX route.
    await goto("/ALP/q");
    mountApp();
    const list = await waitForNode('[data-testid="inbox-list"]');
    const rows = list.querySelectorAll('[data-testid="inbox-row"]');
    expect(rows).toHaveLength(1);
    // TCK-t8a2: the ticket rides the group header above its rows.
    const group = list.querySelector('[data-testid="inbox-group"]')!;
    expect(group.textContent).toContain("ALP-0001");
    expect(group.textContent).toContain("Alpine only");
    expect(list.textContent).not.toContain("Primary leak");
    const link = group.querySelector('[data-testid="inbox-group-link"]') as HTMLAnchorElement;
    expect(link.getAttribute("href")).toBe("/ALP/t/ALP-0001");

    // EVERY request carried the route's project — none went projectless
    // or anywhere else.
    expect(calls.length).toBeGreaterThan(0);
    for (const call of calls) {
      const global = call.path === "/api/projects" || call.path === "/api/health";
      expect(call.project, `${call.path} must carry the route's project`).toBe(global ? null : "ALP");
    }
  });

  it("a WARM in-SPA project switch renders the FRESH project's data (project-scoped query keys)", async () => {
    // GATE-3 hardening regression (banked by TCK-0027/0028): switching
    // projects inside the SPA remounts the views but KEEPS the cache —
    // and the project-scoped queries used to live under IDENTICAL keys
    // ("/api/tasks?status=open", "/api/themes", "/api/questions…",
    // "/api/badges/<id>"), so the fresh view rendered the PRIOR
    // project's cached rows with no refetch (board, themes, inbox, and
    // the nav badge alike). Keys carry the project code now; the warm
    // switch must fetch and render only the new project's world.
    const twoProjectFetch = (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
      const url = apiUrl(input);
      const project = url.project; // TCK-nmah: the path names it
      const respond = (body: unknown) => Promise.resolve(ok(body));
      const group = (id: string, title: string) => ({
        rows: [ticket(id, title, "todo")],
        total: 1,
        shown: 1,
        truncated: false,
        limit: 50,
      });
      const empty = { rows: [], total: 0, shown: 0, truncated: false, limit: 50 };
      if (url.pathname === "/api/events") return Promise.resolve(sseStream());
      if (url.pathname === "/api/tasks") {
        const status = url.searchParams.getAll("status")[0];
        if (status === "closed") return respond(empty);
        return respond(
          project === "ALP" ? group("ALP-0001", "Alpine only ticket") : group("TCK-0001", "Primary ticket"),
        );
      }
      if (url.pathname.startsWith("/api/tasks/")) {
        // The per-card badge fetch (task show) — answer for either id.
        const id = url.pathname.split("/")[3] ?? "";
        return respond({
          ticket: ticket(id, id.startsWith("ALP") ? "Alpine only ticket" : "Primary ticket", "todo"),
          links: { id, blocks: [], blocked_by: [], related: [] },
          open_questions: 0,
          open_question_ids: [],
          open_comments: 0,
          open_comment_ids: [],
          comments: [],
          deleted: false,
        });
      }
      if (url.pathname === "/api/themes") {
        return respond(
          project === "ALP"
            ? [{ slug: "alpine-theme", name: "Alpine Theme", description: null, color: null, tickets: 1 }]
            : [{ slug: "web-ui", name: "Web UI", description: null, color: null, tickets: 1 }],
        );
      }
      if (url.pathname === "/api/questions") {
        const base = {
          date: "2026-08-24T18:00:00Z",
          status: "open",
          question: "Which project is this?",
          suggestions: [],
          answer: null,
          ticket_deleted: false,
        };
        const rows =
          project === "ALP"
            ? [{ ...base, id: "q-000001", ticket: "ALP-0001", ticket_title: "Alpine only ticket" }]
            : [];
        return respond({ rows, total: rows.length, shown: rows.length });
      }
      if (url.pathname === "/api/health") {
        return respond({ served: "TCK", versions: { app: "0.4.0", md_fmt: 2 } });
      }
      if (url.pathname === "/api/projects") {
        return respond([
          { shortcode: "TCK", path: "/tmp/hermetic-x", task_dir: "/tmp/hermetic-x/docs/tasks", registered_at: "2026-08-24T18:00:00Z", tickets: 1, open_tickets: 1 },
          { shortcode: "ALP", path: "/tmp/alpine", task_dir: "/tmp/alpine/docs/tasks", registered_at: "2026-08-24T18:00:00Z", tickets: 1, open_tickets: 1 },
        ]);
      }
      return Promise.resolve(ok({ unexpected: url.pathname }));
    };
    vi.stubGlobal("fetch", vi.fn(twoProjectFetch));

    // 1. Warm the PRIMARY's caches (board lists, themes, badge, a card
    //    badge fetch) — all mounted, data present, nothing refetching.
    await goto("/TCK");
    const target = mountApp();
    await waitForNode('[data-id="TCK-0001"]');
    expect(target.textContent).toContain("Primary ticket");
    await goto("/TCK/themes");
    await waitForNode('[data-testid="themes-table"]');
    expect(target.textContent).toContain("Web UI");

    // 2. THE WARM SWITCH — the same App instance stays mounted; only the
    //    route moves (the switcher's router.go stand-in).
    await goto("/ALP");
    await waitForNode('[data-id="ALP-0001"]');
    const board = target.querySelector('[data-testid="board"]');
    expect(board?.textContent).toContain("Alpine only ticket");
    expect(board?.textContent).not.toContain("TCK-");
    expect(board?.textContent).not.toContain("Primary ticket");

    // 3. The themes registry is the FRESH project's (the manager mounts a
    //    NEW project-scoped entry, not the warm one).
    await goto("/ALP/themes");
    await waitForNode('[data-testid="themes-table"]');
    const table = await waitForCount('[data-testid="themes-table"]', '[data-testid="themes-row"]', 1);
    expect(table.textContent).toContain("Alpine Theme");
    expect(table.textContent).not.toContain("Web UI");

    // 4. The inbox and the nav badge (remounted per project) answer with
    //    ALP's rows only.
    await goto("/ALP/q");
    const list = await waitForNode('[data-testid="inbox-list"]');
    expect(list.querySelectorAll('[data-testid="inbox-row"]')).toHaveLength(1);
    expect(list.textContent).toContain("ALP-0001");
    expect(list.textContent).not.toContain("Primary");
    const badge = target.querySelector('[data-testid="nav-questions-badge"]');
    expect(badge?.textContent?.trim()).toBe("1"); // TCK-0100: just the count
  });

  it("the questions inbox empty state teaches the loop", async () => {
    // Serve an empty inbox for this one mount.
    const emptyFetch = (input: RequestInfo | URL): Promise<Response> => {
      const url = apiUrl(input);
      if (url.pathname === "/api/questions") {
        return Promise.resolve(ok({ rows: [], total: 0, shown: 0 }));
      }
      return apiFetch(input);
    };
    vi.stubGlobal("fetch", vi.fn(emptyFetch));
    await goto("/TCK/q");
    mountApp();
    const empty = await waitForNode('[data-testid="inbox-empty"]');
    const text = empty.textContent ?? "";
    expect(text).toContain("No open questions.");
    expect(text).toContain("ticket task <ID> question add");
    expect(text).toContain("ticket task <ID> question list --status answered");
  });

  it("unknown routes render the not-found view (no crash)", async () => {
    await goto("/TCK/nowhere/at/all");
    const target = mountApp();
    await waitForNode('[data-testid="notfound"]');
    expect(target.textContent).toContain("/TCK/nowhere/at/all");
  });

  it("TCK-0100: the 404 renders INSIDE the shell — nav, switcher, and a link back to the board", async () => {
    await goto("/TCK/nowhere/at/all");
    const target = mountApp();
    await waitForNode('[data-testid="notfound"]');
    // The shell is there: nav + the switcher on the path's project.
    expect(target.querySelector('[data-testid="nav-board"]')).toBeTruthy();
    expect(target.querySelector('[data-testid="nav-board"]')?.getAttribute("aria-current")).toBeNull();
    expect(target.querySelector('[data-testid="project-switcher"]')?.getAttribute("data-code")).toBe("TCK");
    const back = target.querySelector<HTMLAnchorElement>('[data-testid="notfound-back"]')!;
    expect(back.getAttribute("href")).toBe("/TCK");
    back.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 }));
    await waitForNode('[data-testid="board"]');
    expect(location.pathname).toBe("/TCK/board");
  });

  it("TCK-0100: a 404 with no shortcode-shaped segment links to the project picker", async () => {
    await goto("/-weird-/x");
    const target = mountApp();
    await waitForNode('[data-testid="notfound"]');
    // No project: the menu, search, help and the color theme are left.
    expect(target.querySelector('nav[aria-label="Views"]')).toBeNull();
    expect(target.querySelector('[data-testid="nav-new-ticket"]')).toBeNull();
    expect(target.querySelector('[data-testid="project-switcher"] .code')?.textContent).toBe("Projects");
    for (const id of ["nav-palette", "nav-help", "theme-toggle"]) {
      expect(target.querySelector(`[data-testid="${id}"]`), id).toBeTruthy();
    }
    expect(target.querySelector('[data-testid="notfound-back"]')?.getAttribute("href")).toBe("/");
  });

  it("TCK-0100: /:code/:id is an alias — the URL is replaced with /:code/t/:id and the detail renders", async () => {
    await goto("/TCK/tck-1");
    const target = mountApp();
    await waitForNode('[data-testid="detail"]');
    expect(location.pathname).toBe("/TCK/t/TCK-0001");
    expect(router.route).toEqual({ name: "detail", code: "TCK", id: "TCK-0001" });
    expect(target.querySelector('[data-testid="nav-board"]')?.getAttribute("aria-current")).toBe("page");
  });

  it("nav tabs route client-side (board -> themes) and carry ONE active state", async () => {
    await goto("/TCK");
    const target = mountApp();
    await waitForNode('[data-testid="ticket-card"]');
    const current = () =>
      [...target.querySelectorAll('nav [aria-current="page"]')].map((el) => el.getAttribute("data-testid"));
    expect(current()).toEqual(["nav-board"]);
    const themes = target.querySelector<HTMLAnchorElement>('[data-testid="nav-themes"]')!;
    // TCK-0100: the tabs are real links (⌘-click = new tab) …
    expect(themes.tagName).toBe("A");
    expect(themes.getAttribute("href")).toBe("/TCK/themes");
    // … a modified click is the browser's (no client-side route) …
    expect(captureDefault(themes, { metaKey: true })).toBe(false);
    expect(location.pathname).toBe("/TCK/board");
    // … and a plain click routes in-app.
    themes.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 }));
    await waitForNode('[data-testid="themes-table"]');
    expect(location.pathname).toBe("/TCK/themes");
    expect(router.route).toEqual({ name: "themes", code: "TCK" });
    expect(current()).toEqual(["nav-themes"]);
    target.querySelector<HTMLAnchorElement>('[data-testid="nav-questions"]')!.dispatchEvent(
      new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 }),
    );
    await waitForNode('[data-testid="questions-inbox"]');
    expect(current()).toEqual(["nav-questions"]);
  });

  it("TCK-0100: the Search button opens the palette; ? opens the shortcut sheet", async () => {
    localStorage.setItem("ticket.spa.sidebar", "open");
    await goto("/TCK");
    const target = mountApp();
    await waitForNode('[data-testid="ticket-card"]');
    const search = target.querySelector<HTMLButtonElement>('[data-testid="nav-palette"]')!;
    expect(search.textContent).toContain("Search");
    expect(search.querySelector("kbd")?.textContent).toMatch(/⌘K|Ctrl K/);
    search.click();
    flushSync();
    expect(palette.open).toBe(true);
    closePalette();
    flushSync();
    target.querySelector<HTMLButtonElement>('[data-testid="nav-help"]')!.click();
    flushSync();
    expect(help.open).toBe(true);
    help.open = false;
    flushSync();
  });

  it("TCK-0100: the theme control is a system / light / dark choice, persisted", async () => {
    await goto("/TCK");
    mountApp();
    await waitForNode('[data-testid="theme-toggle"]');
    const mode = (name: string) => document.querySelector<HTMLElement>(`[data-testid="theme-mode-${name}"]`)!;
    const pick = async (name: string): Promise<void> => {
      openMenu("theme-toggle");
      await waitForNode(`[data-testid="theme-mode-${name}"]`);
      mode(name).click();
      flushSync();
      await settled(() => expect(mode(name)).toBeNull());
    };
    await pick("dark");
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(localStorage.getItem("ticket.spa.theme")).toBe("dark");
    openMenu("theme-toggle");
    await waitForNode('[data-testid="theme-mode-dark"]');
    expect(mode("dark").getAttribute("aria-checked")).toBe("true");
    expect(mode("system").getAttribute("aria-checked")).toBe("false");
    mode("light").click();
    flushSync();
    expect(document.documentElement.dataset.theme).toBe("light");
    await settled(() => expect(mode("light")).toBeNull());
    await pick("system");
    expect(localStorage.getItem("ticket.spa.theme")).toBe("system");
    expect(document.querySelector('[data-testid="theme-toggle"]')?.getAttribute("data-mode")).toBe("system");
    // jsdom has no matchMedia → "system" resolves to light.
    expect(document.documentElement.dataset.theme).toBe("light");
  });

  it("TCK-0100: the project menu shows a served project that isn't in the registry", async () => {
    await goto("/ZED");
    mountApp();
    openMenu("project-switcher");
    // TCK-590a: the count is the open tickets (3 of 4).
    await settled(() => expect(items().map(text)).toEqual(["ZED", expect.stringMatching(/^TCK 3 open/), "ALP (unavailable)"]));
    expect(items()[0]!.getAttribute("aria-current")).toBe("true");
    expect(document.querySelector('[data-testid="project-switcher"]')?.getAttribute("aria-label")).toBeNull();
    expect(text(document.querySelector('[data-testid="project-switcher"]')!)).toBe("Project ZED");
  });
});

describe("router: parseRoute / canonicalPath / navSection (TCK-0100)", () => {
  it("parses the canonical routes; themes and q win over the id alias", () => {
    expect(parseRoute("/")).toEqual({ name: "root" });
    expect(parseRoute("/TCK")).toEqual({ name: "board", code: "TCK" });
    expect(parseRoute("/TCK/themes")).toEqual({ name: "themes", code: "TCK" });
    expect(parseRoute("/TCK/q")).toEqual({ name: "questions", code: "TCK" });
    expect(parseRoute("/TCK/history")).toEqual({ name: "timeline", code: "TCK" });
    for (const name of ["board", "list", "timeline"] as const) {
      expect(parseRoute(`/TCK/${name}`)).toEqual({ name, code: "TCK" });
      expect(parseRoute(`/TCK/${name}/x`)).toMatchObject({ name: "notfound" });
    }
    expect(parseRoute("/TCK/streams")).toEqual({ name: "streams", code: "TCK" });
    expect(parseRoute("/TCK/plan")).toEqual({ name: "streams", code: "TCK" });
    expect(parseRoute("/TCK/plan/x")).toMatchObject({ name: "notfound" });
    expect(parseRoute("/TCK/t/TCK-0091")).toEqual({ name: "detail", code: "TCK", id: "TCK-0091" });
    // TCK-7v8m: one question, full page (the qid decoded).
    expect(parseRoute("/TCK/q/q-k3v9xz2")).toEqual({ name: "question", code: "TCK", qid: "q-k3v9xz2" });
    expect(parseRoute("/TCK/q/q%2D000045")).toEqual({ name: "question", code: "TCK", qid: "q-000045" });
    expect(parseRoute("/TCK/q/q-1/x")).toMatchObject({ name: "notfound", code: "TCK" });
  });

  it("TCK-k59a: everything below /:code/docs is a document's path, each segment decoded", () => {
    const docs = (path: string) => ({ name: "docs", code: "TCK", path });
    expect(parseRoute("/TCK/docs")).toEqual(docs(""));
    expect(parseRoute("/TCK/docs/")).toEqual(docs(""));
    expect(parseRoute("/TCK/docs/docs/SPEC.md")).toEqual(docs("docs/SPEC.md"));
    expect(parseRoute("/TCK/docs/a%20b/c%23d%3F.md")).toEqual(docs("a b/c#d?.md"));
    expect(parseRoute("/TCK/docs/100%.md")).toEqual(docs("100%.md"));
    expect(canonicalPath("/TCK/docs")).toBeNull();
    expect(navSection(parseRoute("/TCK/docs/x.md"))).toBe("docs");
  });

  it("TCK-9trw: /:code/activity, kept by a project switch", () => {
    expect(parseRoute("/TCK/activity")).toEqual({ name: "activity", code: "TCK" });
    expect(parseRoute("/TCK/activity/x")).toMatchObject({ name: "notfound", code: "TCK" });
    expect(canonicalPath("/TCK/activity")).toBeNull();
    expect(navSection(parseRoute("/TCK/activity"))).toBe("activity");
    navigate("/TCK/activity?kind=moved");
    expect(projectPath("ALP")).toBe("/ALP/activity");
  });

  it("/:code/:id aliases the detail route (case-insensitive, any zero padding)", () => {
    expect(parseRoute("/TCK/TCK-0091")).toEqual({ name: "detail", code: "TCK", id: "TCK-0091" });
    expect(parseRoute("/TCK/tck-91")).toEqual({ name: "detail", code: "TCK", id: "TCK-0091" });
    expect(canonicalPath("/TCK/TCK-0091")).toBe("/TCK/t/TCK-0091");
    expect(canonicalPath("/TCK/tck-91/")).toBe("/TCK/t/TCK-0091");
    // Canonical paths and non-aliases need no replacement.
    expect(canonicalPath("/TCK/t/TCK-0091")).toBeNull();
    expect(canonicalPath("/TCK/themes")).toBeNull();
    expect(canonicalPath("/TCK/board")).toBeNull();
  });

  it("TCK-0128: a hash id aliases too, canonical-cased (code upper, suffix lower)", () => {
    expect(parseRoute("/TCK/TCK-k3v9")).toEqual({ name: "detail", code: "TCK", id: "TCK-k3v9" });
    expect(parseRoute("/TCK/tck-K3V9")).toEqual({ name: "detail", code: "TCK", id: "TCK-k3v9" });
    expect(canonicalPath("/TCK/tck-K3V9")).toBe("/TCK/t/TCK-k3v9");
    expect(parseRoute("/AB-CD/ab-cd-m2x7")).toEqual({ name: "detail", code: "AB-CD", id: "AB-CD-m2x7" });
    // Letters only (TCK-xm9z), of four or five; without the code, no id.
    expect(parseRoute("/TCK/tck-MAPK")).toEqual({ name: "detail", code: "TCK", id: "TCK-mapk" });
    expect(canonicalPath("/TCK/TCK-mapks")).toBe("/TCK/t/TCK-mapks");
    expect(parseRoute("/TCK/mapks")).toMatchObject({ name: "notfound" });
    // Not a hash suffix (too short, or an excluded Crockford letter).
    expect(parseRoute("/TCK/TCK-k3v")).toMatchObject({ name: "notfound" });
    expect(parseRoute("/TCK/TCK-k3vi")).toMatchObject({ name: "notfound" });
  });

  it("only an id for THAT code aliases; a bare number, id 0, or extra segments 404", () => {
    expect(parseRoute("/TCK/KITE-0003")).toMatchObject({ name: "notfound", code: "TCK" });
    expect(canonicalPath("/TCK/KITE-0003")).toBeNull();
    expect(parseRoute("/TCK/91")).toMatchObject({ name: "notfound" });
    expect(parseRoute("/TCK/TCK-0000")).toMatchObject({ name: "notfound" });
    expect(parseRoute("/TCK/TCK-0091/x")).toMatchObject({ name: "notfound", code: "TCK" });
  });

  it("a notfound carries its first segment as code only when shortcode-shaped", () => {
    expect(parseRoute("/TCK/nowhere")).toEqual({ name: "notfound", path: "/TCK/nowhere", code: "TCK" });
    expect(parseRoute("/-x-/y")).toEqual({ name: "notfound", path: "/-x-/y", code: null });
    expect(parseRoute("/%E0%A4%A/y")).toMatchObject({ name: "notfound", code: null }); // malformed escape
  });

  it("navSection: a ticket page sits under its origin; root and 404 activate nothing", () => {
    expect(navSection({ name: "board", code: "TCK" })).toBe("board");
    expect(navSection({ name: "detail", code: "TCK", id: "TCK-0001" })).toBeNull();
    expect(navSection({ name: "detail", code: "TCK", id: "TCK-0001" }, "timeline")).toBe("timeline");
    expect(navSection({ name: "themes", code: "TCK" })).toBe("themes");
    expect(navSection({ name: "questions", code: "TCK" })).toBe("questions");
    expect(navSection({ name: "question", code: "TCK", qid: "q-1" })).toBe("questions");
    expect(navSection({ name: "timeline", code: "TCK" })).toBe("timeline");
    expect(navSection({ name: "streams", code: "TCK" })).toBe("streams");
    expect(navSection({ name: "root" })).toBeNull();
    expect(navSection({ name: "notfound", path: "/x/y", code: "x" })).toBeNull();
  });
});

// --- the command palette's full-text fallback (TCK-0055) ------------------------------

describe("command palette full-text fallback (TCK-0055)", () => {
  /** Open the palette (the shell's ⌘K stand-in) and type a query. */
  async function openAndType(query: string): Promise<void> {
    togglePalette();
    flushSync();
    const input = (await waitForNode('[data-testid="palette-input"]')) as HTMLInputElement;
    input.value = query;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  }

  it("a title hit searches titles only — no fallback second call", async () => {
    await goto("/TCK");
    mountApp();
    await openAndType("foundation");
    await waitForNode('[data-testid="palette-result"][data-id="TCK-0001"]');
    expect(searchCalls).toEqual([{ q: "foundation", scope: "title" }]);
  });

  it("a title miss at the server threshold falls back to a full-text pass, labelled body match", async () => {
    await goto("/TCK");
    mountApp();
    await openAndType("xylophone");
    const row = await waitForNode('[data-testid="palette-result"][data-id="TCK-0003"]');
    expect(row.textContent).toContain("body match");
    expect(searchCalls).toEqual([
      { q: "xylophone", scope: "title" },
      { q: "xylophone", scope: "all" },
    ]);
  });

  it("a match in the report says so, and opens the report (TCK-071v)", async () => {
    await goto("/TCK");
    mountApp();
    await openAndType("zither");
    const row = await waitForNode('[data-testid="palette-result"][data-id="TCK-0003"]');
    expect(row.textContent).toContain("report match");
    (row as HTMLElement).click();
    flushSync();
    expect(location.pathname + location.search).toBe("/TCK/t/TCK-0003?tab=report");
  });

  it("snippet hits render as <mark>, never as raw «» markers (TCK-0095)", async () => {
    await goto("/TCK");
    mountApp();
    await openAndType("backoff");
    const row = await waitForNode('[data-testid="palette-result"][data-id="TCK-0009"]');
    expect(row.textContent).toContain("Exponential backoff for sync retries");
    expect(row.textContent).not.toMatch(/[«»]/);
    expect([...row.querySelectorAll("mark")].map((mark) => mark.textContent)).toEqual(["backoff", "sync"]);
  });

  it("a sub-threshold miss never falls back", async () => {
    await goto("/TCK");
    mountApp();
    await openAndType("zz");
    // The empty state renders immediately (no command matches either);
    // the pin is the search traffic: exactly one title call, no fallback.
    const empty = await waitForNode('[data-testid="palette-empty"]');
    expect(empty.textContent).toContain("No tickets match");
    await vi.waitFor(() => {
      expect(searchCalls).toEqual([{ q: "zz", scope: "title" }]);
    }, { timeout: 2000 });
    expect(empty.textContent).toContain("No tickets match");
  });
});

// --- the command palette's ids (TCK-0094, TCK-9hkw) -----------------------------------

describe("command palette ids (TCK-0094, TCK-9hkw)", () => {
  async function openAndType(query: string): Promise<HTMLInputElement> {
    if (!palette.open) togglePalette();
    flushSync();
    const input = (await waitForNode('[data-testid="palette-input"]')) as HTMLInputElement;
    input.value = query;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    return input;
  }
  const press = (input: HTMLInputElement, key: string) => {
    input.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
    flushSync();
  };
  const options = () => [...document.querySelectorAll<HTMLElement>('[data-testid="palette-list"] [role="option"]')];
  const ids = () => options().map((el) => el.querySelector<HTMLElement>("button")!.dataset.id ?? null);

  for (const query of ["TCK-0005", "5"]) {
    it(`"${query}" resolves the closed TCK-0005 as the first row; Enter jumps`, async () => {
      await goto("/TCK");
      mountApp();
      const input = await openAndType(query);
      const row = await waitForNode('[data-testid="palette-result"][data-match="id"]');
      expect(row.getAttribute("data-id")).toBe("TCK-0005");
      expect(row.textContent).toContain("Registry");
      expect(row.querySelector('[data-testid="status-badge"]')?.textContent?.trim()).toBe("done");
      expect(row.querySelector(".project")).toBeNull(); // the page's own project
      // First row of the whole list (ahead of any command), and active.
      expect(options()[0]!.querySelector('[data-match="id"]')).not.toBeNull();
      expect(options()[0]!.getAttribute("aria-selected")).toBe("true");
      expect(input.getAttribute("aria-activedescendant")).toBe(options()[0]!.id);
      expect(lookupCalls).toEqual([`${query} in TCK`]);
      press(input, "Enter");
      expect(router.route).toEqual({ name: "detail", code: "TCK", id: "TCK-0005" });
    });
  }

  it("a 1-digit number resolves below the search threshold (no search call)", async () => {
    await goto("/TCK");
    mountApp();
    await openAndType("5");
    await waitForNode('[data-testid="palette-result"][data-id="TCK-0005"]');
    expect(searchCalls).toEqual([]);
  });

  it("an id that names nothing yields no id row and no error surface", async () => {
    await goto("/TCK");
    mountApp();
    await openAndType("TCK-0042");
    await vi.waitFor(() => expect(lookupCalls).toEqual(["TCK-0042 in TCK"]), { timeout: 2000 });
    const empty = await waitForNode('[data-testid="palette-empty"]');
    expect(empty.textContent).toContain("No tickets match");
    expect(document.querySelector('[data-match="id"]')).toBeNull();
  });

  it("text without an id never asks", async () => {
    await goto("/TCK");
    mountApp();
    await openAndType("foundation");
    await waitForNode('[data-testid="palette-result"][data-id="TCK-0001"]');
    expect(lookupCalls).toEqual([]);
  });

  it("an id that is also a search hit renders once, as the id row", async () => {
    await goto("/TCK");
    mountApp();
    await openAndType("TCK-0001");
    const row = await waitForNode('[data-testid="palette-result"][data-match="id"]');
    expect(row.getAttribute("data-id")).toBe("TCK-0001");
    expect(searchCalls).toEqual([{ q: "TCK-0001", scope: "title" }]);
    expect(document.querySelectorAll('[data-testid="palette-result"][data-id="TCK-0001"]').length).toBe(1);
  });

  it("another project's ticket shows its project and opens there", async () => {
    await goto("/TCK");
    mountApp();
    const input = await openAndType("ALP-00krg");
    const row = await waitForNode('[data-testid="palette-result"][data-id="ALP-00krg"]');
    expect(row.querySelector(".project")?.textContent).toBe("ALP");
    press(input, "Enter");
    expect(router.route).toEqual({ name: "detail", code: "ALP", id: "ALP-00krg" });
  });

  it("questions show their status and open on their page", async () => {
    await goto("/TCK");
    mountApp();
    const input = await openAndType("q-ca1");
    const row = await waitForNode('[data-testid="palette-result"][data-id="q-ca1cyjb"]');
    expect(row.textContent).toContain("Which form?");
    expect(row.textContent).toContain("resolved question");
    expect(row.querySelector('[data-testid="status-badge"]')).toBeNull();
    press(input, "ArrowDown");
    press(input, "Enter");
    expect(router.route).toEqual({ name: "question", code: "TCK", qid: "q-ca1cyjb" });
  });

  it("several pasted ids list one row each, in their order", async () => {
    await goto("/TCK");
    mountApp();
    await openAndType("`TCK-0005`, TCK-0007");
    await waitForNode('[data-testid="palette-result"][data-id="TCK-0007"]');
    expect(ids()).toEqual(["TCK-0005", "TCK-0007"]);
  });

  it("on /q, without a project, ids are found and nothing is searched", async () => {
    await goto("/q");
    mountApp();
    const input = await openAndType("TCK-0005");
    const row = await waitForNode('[data-testid="palette-result"][data-id="TCK-0005"]');
    expect(row.querySelector(".project")?.textContent).toBe("TCK");
    expect(lookupCalls).toEqual(["TCK-0005 in null"]);
    expect(searchCalls).toEqual([]);
    press(input, "Enter");
    expect(router.route).toEqual({ name: "detail", code: "TCK", id: "TCK-0005" });
    await goto("/q");
    await openAndType("zebra");
    expect((await waitForNode('[data-testid="palette-empty"]')).textContent).toContain("No command or id matches");
  });

  it("what a word is the start of comes last, under its own heading", async () => {
    await goto("/TCK");
    mountApp();
    const input = await openAndType("cafe");
    await waitForNode('[data-testid="palette-result"][data-id="TCK-cafe9"]');
    // TCK-0001 is in the text results already.
    expect(ids()).toEqual(["TCK-0001", "TCK-0002", "TCK-cafe9"]);
    expect(options()[0]!.getAttribute("aria-selected")).toBe("true");
    const group = document.querySelector('[data-testid="palette-list"] [role="group"]')!;
    expect(group.getAttribute("aria-label")).toBe("By id");
    expect(group.querySelectorAll('[role="option"]').length).toBe(1);
    press(input, "ArrowUp"); // wraps to the last row
    press(input, "Enter");
    expect(router.route).toEqual({ name: "detail", code: "TCK", id: "TCK-cafe9" });
  });

  it("a row that lands above does not move the highlight the arrows chose", async () => {
    await goto("/TCK");
    mountApp();
    const input = await openAndType("dark");
    press(input, "ArrowDown");
    press(input, "ArrowUp"); // "Toggle dark mode", chosen
    const chosen = document.querySelector('[aria-selected="true"]')!;
    expect(chosen.textContent).toContain("dark");
    await waitForNode('[data-testid="palette-result"][data-id="TCK-dark"]');
    flushSync();
    expect(ids()[0]).toBe("TCK-dark");
    expect(chosen.getAttribute("aria-selected")).toBe("true");
  });
});

// --- Enter acts on the CURRENT query (TCK-0094 follow-up) -----------------------------

describe("command palette Enter waits for the pending query (TCK-0094)", () => {
  /** Type into the open palette (opening it first when closed). */
  async function type(query: string): Promise<HTMLInputElement> {
    if (!palette.open) {
      togglePalette();
      flushSync();
    }
    const input = (await waitForNode('[data-testid="palette-input"]')) as HTMLInputElement;
    input.value = query;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    return input;
  }
  const enter = (input: HTMLInputElement) =>
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));

  it("results for query A, then B + Enter inside the debounce, jumps to B's row — not A's stale one", async () => {
    await goto("/TCK");
    mountApp();
    let input = await type("foundation");
    await waitForNode('[data-testid="palette-result"][data-id="TCK-0001"]');
    input = await type("7");
    enter(input); // well inside the 160 ms debounce: TCK-0001 is still listed
    flushSync();
    expect(router.route).toEqual({ name: "board", code: "TCK" }); // never the stale jump
    await vi.waitFor(() => expect(router.route).toEqual({ name: "detail", code: "TCK", id: "TCK-0007" }), {
      timeout: 2000,
    });
    expect(palette.open).toBe(false);
    expect(lookupCalls).toEqual(["7 in TCK"]);
  });

  it("a stale Enter whose fresh query matches nothing does nothing", async () => {
    await goto("/TCK");
    mountApp();
    let input = await type("foundation");
    await waitForNode('[data-testid="palette-result"][data-id="TCK-0001"]');
    input = await type("zz");
    enter(input);
    await vi.waitFor(() => expect(searchCalls.at(-1)).toEqual({ q: "zz", scope: "title" }), { timeout: 2000 });
    await new Promise((resolve) => setTimeout(resolve, 20));
    flushSync();
    expect(router.route).toEqual({ name: "board", code: "TCK" });
    expect(palette.open).toBe(true);
  });

  it("a highlighted command still runs instantly while the search is pending", async () => {
    await goto("/TCK");
    mountApp();
    let input = await type("foundation");
    await waitForNode('[data-testid="palette-result"][data-id="TCK-0001"]');
    const calls = searchCalls.length;
    input = await type("shortcuts");
    flushSync();
    enter(input);
    flushSync();
    expect(palette.open).toBe(false); // synchronous — no wait on the search
    expect(help.open).toBe(true);
    expect(searchCalls.length).toBe(calls); // the debounce never even fired
    help.open = false;
  });
});

describe("command palette Enter on a word that may be an id (TCK-9hkw)", () => {
  async function typeDark(): Promise<HTMLInputElement> {
    await goto("/TCK");
    mountApp();
    togglePalette();
    flushSync();
    const input = (await waitForNode('[data-testid="palette-input"]')) as HTMLInputElement;
    input.value = "dark";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(document.querySelector('[aria-selected="true"]')?.textContent).toContain("dark");
    return input;
  }
  const press = (input: HTMLInputElement, key: string) => {
    input.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
    flushSync();
  };

  it("the command on top waits for the lookup: the exact id wins", async () => {
    const input = await typeDark();
    press(input, "Enter");
    expect(palette.open).toBe(true); // waiting
    await vi.waitFor(() => expect(router.route).toEqual({ name: "detail", code: "TCK", id: "TCK-dark" }), {
      timeout: 2000,
    });
  });

  it("a command chosen with the arrows runs at once", async () => {
    const input = await typeDark();
    press(input, "ArrowUp");
    press(input, "Enter");
    expect(palette.open).toBe(false);
    expect(lookupCalls).toEqual([]);
    expect(router.route).toEqual({ name: "board", code: "TCK" });
  });
});

describe("isPlainClick — the in-app link interception rule (TCK-0098)", () => {
  it("only an unmodified, unhandled primary click is the router's", () => {
    expect(isPlainClick(new MouseEvent("click", { button: 0 }))).toBe(true);
    for (const init of [{ metaKey: true }, { ctrlKey: true }, { shiftKey: true }, { altKey: true }, { button: 1 }]) {
      expect(isPlainClick(new MouseEvent("click", init)), JSON.stringify(init)).toBe(false);
    }
    const handled = new MouseEvent("click", { cancelable: true });
    handled.preventDefault();
    expect(isPlainClick(handled)).toBe(false);
  });
});
