// The new-ticket composer (TCK-0033 G1) over jsdom, pinning TCK-0049's
// keyboard contract: the title input's Enter submits (the placeholder
// promises it; implicit form submission never fired on the automated
// path), Escape still cancels, IME confirm-Enter is ignored, and the
// busy guard collapses a double-Enter into exactly one POST.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import NewTicketComposer from "../src/components/NewTicketComposer.svelte";
import { resetQueries } from "../src/state/queries.svelte.ts";
import type { Ticket } from "../src/api/types.ts";
import { envelopeError, mountInto, navigate, ok } from "./helpers.ts";

// --- the mocked world ---------------------------------------------------------------

function created(id: string): Ticket {
  return {
    id,
    num: Number(id.split("-")[1]),
    title: "born of Enter",
    status: "todo",
    theme: null,
    release: null,
    priority: "none",
    created_at: "2026-08-28T10:00:00Z",
    modified_at: "2026-08-28T10:00:00Z",
    closed_at: null,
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

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const path = new URL(String(input), "http://spa.local").pathname;
  if (path === "/api/tasks" && (init?.method ?? "GET") === "POST") {
    const headers = new Headers(init?.headers);
    posts.push({
      body: JSON.parse(String(init?.body ?? "{}")) as unknown,
      project: headers.get("X-Ticket-Project") ?? undefined,
    });
    if (postMode === "hold") {
      return new Promise((resolve) => {
        releaseHeld = resolve;
      });
    }
    if (postMode === "fail") {
      return Promise.resolve(envelopeError(500, "internal", "the registry is haunted"));
    }
    return Promise.resolve(ok(created("TCK-0050")));
  }
  if (path === "/api/themes") {
    return Promise.resolve(ok([]));
  }
  return Promise.resolve(ok({ unexpected: path }));
}

// --- harness ------------------------------------------------------------------------

let cleanup: (() => void) | null = null;
const createdIds: string[] = [];
const cancels: number[] = [];

function mountComposer(): HTMLElement {
  const harness = mountInto(NewTicketComposer, {
    code: "CODE",
    onCreated: (id: string) => createdIds.push(id),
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
  cancels.length = 0;
  postMode = "ok";
  releaseHeld = null;
  history.replaceState(null, "", "/CODE");
  resetQueries();
  navigate("/CODE");
  vi.stubGlobal("fetch", vi.fn(apiFetch));
});

afterEach(() => {
  releaseHeld?.(ok(created("TCK-0050"))); // un-hold a held POST before teardown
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
    expect(post?.body).toEqual({ title: "born of Enter", status: "todo", priority: "none" });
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
    releaseHeld?.(ok(created("TCK-0050")));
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
