// Route smoke over the full App shell (the jsdom half of the Playwright
// split — the browser half lives in e2e/): every route mounts against a
// mocked /api (envelope-shaped), the switcher lists the registry, board
// columns render (unknown statuses fold into "other"), the detail deep
// link renders markdown through MarkdownView, and the seeded 409 surfaces
// the conflict commands VERBATIM (the ticket's acceptance).

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { router } from "../src/lib/router.svelte.ts";
import { setActiveProject } from "../src/api/project.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { jsonResponse, mountInto, ok, sseStream } from "./helpers.ts";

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

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = new URL(String(input), "http://spa.local");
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
    return respond({
      project: "TCK",
      root: "/tmp/hermetic-x",
      task_dir: "/tmp/hermetic-x/docs/tasks",
      tickets: 4,
      themes: 2,
      versions: { app: "0.4.0", schema: 3, md_fmt: 2 },
    });
  }
  if (path === "/api/projects") {
    return respond([
      { shortcode: "TCK", path: "/tmp/hermetic-x", task_dir: "/tmp/hermetic-x/docs/tasks", registered_at: "2026-08-24T18:00:00Z", tickets: 4 },
      { shortcode: "ALP", path: "/tmp/alpine", task_dir: "/tmp/alpine/docs/tasks", registered_at: "2026-08-24T18:00:00Z", tickets: null },
    ]);
  }
  if (path === "/api/tasks") {
    // The board (TCK-0024) fetches both status groups explicitly.
    const group = url.searchParams.getAll("status")[0];
    return respond(group === "closed" ? CLOSED : TASKS);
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
  if (path === "/api/sync") return Promise.resolve(jsonResponse(SEEDED_409, 409));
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
  setActiveProject(null);
  healthFails = false;
  vi.stubGlobal("fetch", vi.fn(apiFetch));
});

afterEach(() => {
  cleanup?.();
  cleanup = null;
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
    expect(location.pathname).toBe("/TCK");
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
    expect(toggle?.textContent).toContain("closed (2)");
    expect(target.querySelectorAll('[data-status="done"]')).toHaveLength(0);
    toggle!.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    await waitForNode('[data-status="done"]');
    expect(target.querySelector('[data-status="canceled"]')).toBeTruthy();
  });

  it("the switcher lists the registry projects with the route's code selected", async () => {
    await goto("/TCK");
    const target = mountApp();
    const select = await waitForCount(
      '[data-testid="project-switcher"]',
      "option",
      2,
    );
    const options = [...select.querySelectorAll("option")].map((o) => o.getAttribute("value"));
    expect(options).toEqual(["TCK", "ALP"]);
    expect((select as HTMLSelectElement).value).toBe("TCK");
  });

  it("the detail deep link renders meta + markdown through MarkdownView", async () => {
    await goto("/TCK/t/TCK-0001");
    const target = mountApp();
    const title = await waitForNode('[data-testid="detail-title"]');
    expect(title.textContent).toBe("Foundation");
    const facts = target.querySelector(".facts")?.textContent ?? "";
    expect(facts).toContain("1 open comments");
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
      (button) => button.textContent === "check sync",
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

  it("themes renders the registry table", async () => {
    await goto("/TCK/themes");
    const target = mountApp();
    const rows = await waitForNode('[data-testid="themes-row"]');
    expect(target.querySelectorAll('[data-testid="themes-row"]')).toHaveLength(2);
    expect(rows.textContent).toContain("web-ui");
    // jsdom normalizes hex colors in the style attribute to rgb() — the
    // point is the API color reached the chip's inline style.
    expect(target.querySelector('[data-testid="theme-chip"]')?.getAttribute("style")).toContain(
      "rgb(9, 105, 218)",
    );
  });

  it("the questions inbox shell lists open tickets and links to detail", async () => {
    await goto("/TCK/q");
    const target = mountApp();
    const list = await waitForNode('[data-testid="inbox-list"]');
    const items = list.querySelectorAll("li");
    expect(items.length).toBe(4);
    const link = items[0]?.querySelector("a");
    expect(link?.getAttribute("href")).toBe("/TCK/t/TCK-0001");
  });

  it("unknown routes render the not-found view (no crash)", async () => {
    await goto("/TCK/nowhere/at/all");
    const target = mountApp();
    await waitForNode('[data-testid="notfound"]');
    expect(target.textContent).toContain("/TCK/nowhere/at/all");
  });

  it("nav buttons route client-side (board -> themes)", async () => {
    await goto("/TCK");
    const target = mountApp();
    await waitForNode('[data-testid="ticket-card"]');
    const themes = [...target.querySelectorAll("button")].find(
      (button) => button.getAttribute("data-testid") === "nav-themes",
    );
    themes!.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    await waitForNode('[data-testid="themes-table"]');
    expect(location.pathname).toBe("/TCK/themes");
    expect(router.route).toEqual({ name: "themes", code: "TCK" });
  });
});
