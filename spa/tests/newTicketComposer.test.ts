// The new-ticket composer (TCK-0033 G1) over jsdom, pinning TCK-0049's
// keyboard contract: the title input's Enter submits (the placeholder
// promises it; implicit form submission never fired on the automated
// path), Escape still cancels, IME confirm-Enter is ignored, and the
// busy guard collapses a double-Enter into exactly one POST. TCK-0098:
// the status/theme presets seed the form and the created row reaches
// onCreated.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import NewTicketComposer from "../src/components/NewTicketComposer.svelte";
import { resetQueries } from "../src/state/queries.svelte.ts";
import type { Ticket } from "../src/api/types.ts";
import { envelopeError, mountInto, navigate, ok, apiUrl } from "./helpers.ts";

// --- the mocked world ---------------------------------------------------------------

function created(id: string): Ticket {
  return {
    id,
    num: Number(id.split("-")[1]),
    title: "born of Enter",
    status: "todo",
    theme: null,
    release: null,
    card_rank: null,
    created_at: "2026-08-28T10:00:00Z",
    modified_at: "2026-08-28T10:00:00Z",
    closed_at: null,
    status_changed_at: "2026-08-28T10:00:00Z",
    desc_hash: "d",
    spec_hash: "s",
    revision: "r1",
    description: "",
    spec: "",
    deleted_at: null,
  };
}

const posts: Array<{ body: unknown; project: string | undefined }> = [];
let postMode: "ok" | "fail" | "hold" = "ok";
let releaseHeld: ((response: Response) => void) | null = null;
// TCK-0098: the registry the theme select offers (empty unless a test
// needs a preset to match an option).
let themeRows: unknown[] = [];
// TCK-e97g: the templates of the project.
let templateRows: unknown[] = [];

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = apiUrl(input);
  const path = url.pathname;
  if (path === "/api/tasks" && (init?.method ?? "GET") === "POST") {
    posts.push({
      body: JSON.parse(String(init?.body ?? "{}")) as unknown,
      project: url.project ?? undefined,
    });
    if (postMode === "hold") {
      return new Promise((resolve) => {
        releaseHeld = resolve;
      });
    }
    if (postMode === "fail") {
      return Promise.resolve(envelopeError(500, "internal", "the registry is haunted"));
    }
    return Promise.resolve(ok({ id: "TCK-0050", ticket: created("TCK-0050") }));
  }
  if (path === "/api/templates") return Promise.resolve(ok(templateRows));
  if (path === "/api/themes") {
    return Promise.resolve(ok(themeRows));
  }
  return Promise.resolve(ok({ unexpected: path }));
}

// --- harness ------------------------------------------------------------------------

let cleanup: (() => void) | null = null;
const createdIds: string[] = [];
const createdRows: Ticket[] = [];
const cancels: number[] = [];

function mountComposer(extra: Record<string, unknown> = {}): HTMLElement {
  const harness = mountInto(NewTicketComposer, {
    code: "CODE",
    ...extra,
    onCreated: (id: string, ticket: Ticket) => {
      createdIds.push(id);
      createdRows.push(ticket);
    },
    onCancel: () => cancels.push(1),
  });
  cleanup = harness.destroy;
  return harness.target;
}

function titleInput(target: HTMLElement): HTMLInputElement {
  return target.querySelector('[data-testid="composer-title"]') as HTMLInputElement;
}

/** Type into the title (bind:value needs the input event) and press `key`. */
function pressKey(target: HTMLElement, value: string, key: string, init: KeyboardEventInit = {}): void {
  const input = titleInput(target);
  input.value = value;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  input.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, ...init }));
}

beforeEach(() => {
  posts.length = 0;
  createdIds.length = 0;
  createdRows.length = 0;
  themeRows = [];
  templateRows = [];
  cancels.length = 0;
  postMode = "ok";
  releaseHeld = null;
  history.replaceState(null, "", "/CODE");
  resetQueries();
  navigate("/CODE");
  vi.stubGlobal("fetch", vi.fn(apiFetch));
});

afterEach(() => {
  releaseHeld?.(ok({ id: "TCK-0050", ticket: created("TCK-0050") })); // un-hold a held POST before teardown
  cleanup?.();
  cleanup = null;
  vi.unstubAllGlobals();
});

// --- the composer ---------------------------------------------------------------------

describe("NewTicketComposer keyboard submission (TCK-0049)", () => {
  it("Enter with a title POSTs the trimmed title; onCreated gets the id", async () => {
    const target = mountComposer();
    pressKey(target, "  born of Enter  ", "Enter");
    await vi.waitFor(() => {
      expect(createdIds).toEqual(["TCK-0050"]);
    });
    expect(posts).toHaveLength(1);
    const [post] = posts;
    expect(post?.body).toEqual({ title: "born of Enter", status: "backlog" });
    expect(post?.project).toBe("CODE"); // route-derived header (TCK-0027 Run 2 F2)
  });

  it("Enter on an empty/whitespace title refuses to fetch", async () => {
    const target = mountComposer();
    pressKey(target, "   ", "Enter");
    await vi.waitFor(() => undefined); // one macrotask: a stray POST would land here
    expect(posts).toHaveLength(0);
    expect(createdIds).toEqual([]);
    expect(target.querySelector('[data-testid="composer-error"]')).toBeNull();
  });

  it("Enter twice before the first POST lands fires exactly one (busy guard)", async () => {
    postMode = "hold";
    const target = mountComposer();
    pressKey(target, "once only", "Enter");
    pressKey(target, "once only", "Enter"); // second keydown while busy
    expect(posts).toHaveLength(1);
    releaseHeld?.(ok({ id: "TCK-0050", ticket: created("TCK-0050") }));
    await vi.waitFor(() => {
      expect(createdIds).toEqual(["TCK-0050"]);
    });
    expect(posts).toHaveLength(1); // no second POST ever left
  });

  it("a failed POST shows composer-error; a second Enter retries (busy reset)", async () => {
    postMode = "fail";
    const target = mountComposer();
    pressKey(target, "doomed", "Enter");
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="composer-error"]')?.textContent).toContain(
        "the registry is haunted",
      );
    });
    expect(createdIds).toEqual([]);
    postMode = "ok";
    pressKey(target, "doomed", "Enter");
    await vi.waitFor(() => {
      expect(createdIds).toEqual(["TCK-0050"]);
    });
    expect(posts).toHaveLength(2);
    expect(target.querySelector('[data-testid="composer-error"]')).toBeNull();
  });

  it("Escape cancels without POSTing", async () => {
    const target = mountComposer();
    pressKey(target, "half-written", "Escape");
    expect(cancels).toHaveLength(1);
    await vi.waitFor(() => undefined);
    expect(posts).toHaveLength(0);
  });

  it("IME confirm-Enter (isComposing) is not a submit", async () => {
    const target = mountComposer();
    pressKey(target, "漢字", "Enter", { isComposing: true });
    await vi.waitFor(() => undefined);
    expect(posts).toHaveLength(0);
    expect(cancels).toHaveLength(0);
  });
});

describe("NewTicketComposer presets (TCK-0098)", () => {
  it("a status + theme preset seeds the selects and rides the POST; onCreated gets the row", async () => {
    themeRows = [{ slug: "web-ui", name: "Web UI", description: null, color: null, tickets: 0 }];
    const target = mountComposer({ initialStatus: "backlog", initialTheme: "web-ui" });
    const theme = target.querySelector('[data-testid="composer-theme"]') as HTMLSelectElement;
    await vi.waitFor(() => {
      expect(theme.querySelectorAll("option")).toHaveLength(2); // the registry landed
    });
    expect((target.querySelector('[data-testid="composer-status"]') as HTMLSelectElement).value).toBe("backlog");
    expect(theme.value).toBe("web-ui");
    pressKey(target, "preset-born", "Enter");
    await vi.waitFor(() => {
      expect(createdIds).toEqual(["TCK-0050"]);
    });
    expect(posts[0]?.body).toEqual({ title: "preset-born", status: "backlog", theme: "web-ui" });
    // The created payload is {id, ticket}: the board gets the ROW (it
    // decides from it whether the active filters would hide the card).
    expect(createdRows[0]?.id).toBe("TCK-0050");
  });
});

describe("NewTicketComposer templates (TCK-e97g)", () => {
  const template = (name: string, extra: Record<string, unknown> = {}) => ({
    name,
    title: name.toUpperCase(),
    status: null,
    theme: null,
    release: null,
    description: "## What\n",
    spec: null,
    ...extra,
  });
  const CHORE = template("chore", { status: "todo", theme: "web-ui", release: 3 });

  type Field = HTMLInputElement | HTMLSelectElement;
  const field = (target: HTMLElement, name: string) =>
    target.querySelector<Field>(`[data-testid="composer-${name}"]`)!;
  const values = (target: HTMLElement) =>
    ["status", "theme", "release"].map((name) => field(target, name).value);
  function set(target: HTMLElement, name: string, value: string): void {
    const el = field(target, name);
    el.value = value;
    el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
    flushSync();
  }
  async function mountWith(rows: unknown[], extra: Record<string, unknown> = {}): Promise<HTMLElement> {
    templateRows = rows;
    themeRows = ["web-ui", "core"].map((slug) => ({ slug, name: slug, description: null, color: null, tickets: 0 }));
    const target = mountComposer(extra);
    await vi.waitFor(() => {
      flushSync();
      expect(field(target, "theme").querySelectorAll("option")).toHaveLength(3);
      if (rows.length > 0) expect(field(target, "template")).not.toBeNull();
    });
    return target;
  }
  async function create(target: HTMLElement): Promise<unknown> {
    pressKey(target, "from it", "Enter");
    await vi.waitFor(() => expect(createdIds).toHaveLength(1));
    return posts[0]?.body;
  }

  it("without a template there is no select; one that cannot be used is not offered", async () => {
    const target = await mountWith([]);
    expect(field(target, "template")).toBeNull();
    cleanup?.();
    resetQueries();
    templateRows = [template("odd", { problem: "broken" })];
    const other = mountComposer();
    await vi.waitFor(() => expect(field(other, "theme").querySelectorAll("option").length).toBeGreaterThan(1));
    flushSync();
    expect(field(other, "template")).toBeNull();
  });

  it("a template shows its fields, and only its name is sent", async () => {
    const target = await mountWith([CHORE, template("bug")]);
    const options = [...field(target, "template").querySelectorAll("option")].map((el) => el.textContent);
    expect(options).toEqual(["— none —", "BUG", "CHORE"]);
    set(target, "template", "chore");
    expect(values(target)).toEqual(["todo", "web-ui", "3"]);
    expect(await create(target)).toEqual({ title: "from it", template: "chore" });
  });

  it("what was chosen before or after wins, also when emptied", async () => {
    const target = await mountWith([CHORE]);
    set(target, "theme", "core");
    set(target, "template", "chore");
    expect(values(target)).toEqual(["todo", "core", "3"]);
    set(target, "release", "");
    expect(values(target)).toEqual(["todo", "core", ""]);
    expect(await create(target)).toEqual({ title: "from it", template: "chore", theme: "core", release: null });
  });

  it("no theme, chosen, is none", async () => {
    const target = await mountWith([CHORE], { initialTemplate: "chore" });
    await vi.waitFor(() => {
      flushSync();
      expect(values(target)).toEqual(["todo", "web-ui", "3"]);
    });
    expect(field(target, "template").value).toBe("chore");
    set(target, "theme", "core");
    set(target, "theme", "");
    expect(await create(target)).toEqual({ title: "from it", template: "chore", theme: null });
  });

  it("a preset is chosen; back to no template the defaults return", async () => {
    const target = await mountWith([CHORE], { initialStatus: "doing", initialTheme: "core" });
    set(target, "template", "chore");
    expect(values(target)).toEqual(["doing", "core", "3"]);
    set(target, "template", "");
    expect(values(target)).toEqual(["doing", "core", ""]);
    expect(await create(target)).toEqual({ title: "from it", status: "doing", theme: "core" });
  });

  it("a later composer asks for the templates again", async () => {
    await mountWith([CHORE]);
    cleanup?.();
    templateRows = [template("fresh")];
    const target = mountComposer();
    await vi.waitFor(() => {
      flushSync();
      const options = [...field(target, "template").querySelectorAll("option")].map((el) => el.textContent);
      expect(options).toEqual(["— none —", "FRESH"]);
    });
  });
});
