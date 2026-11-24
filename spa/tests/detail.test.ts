// The detail editor route (TCK-0025) over jsdom, at the component level:
// the save flow (PUT body = the draft, toast = the formatted summary,
// crash-guard cleared, revision display updated), the SSE external-change
// banner while dirty (draft untouched; reload-sources adopts), and the
// optimistic sidebar PATCH (persist / 422 rollback). The feed is a REAL
// ProjectFeed over a controllable SSE stream — the same contract the
// spawned-server e2e drives end to end.

import { flushSync, tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Detail from "../src/routes/Detail.svelte";
import { ProjectFeed } from "../src/events/feed.svelte.ts";
import { help } from "../src/lib/help.svelte.ts";
import { palette } from "../src/lib/palette.svelte.ts";
import { router } from "../src/lib/router.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import type { CommentView, Ticket } from "../src/api/types.ts";
import { requestRestore } from "../src/lib/detailCommands.svelte.ts";
import {
  apiUrl,
  captureDefault,
  envelopeError,
  fakeApi,
  jsonResponse,
  mountInto,
  navigate,
  ok,
  type FakeApi,
} from "./helpers.ts";

// --- the mocked world -----------------------------------------------------------------

const ID = "EDT-0001";

function baseTicket(overrides: Partial<Ticket> = {}): Ticket {
  return {
    id: ID,
    num: 1,
    title: "Round trip target",
    status: "todo",
    theme: null,
    release: null,
    card_rank: null,
    created_at: "2026-08-24T18:00:00Z",
    modified_at: "2026-08-24T18:00:00Z",
    closed_at: null,
    status_changed_at: "2026-08-24T18:00:00Z",
    desc_hash: "aaaa1111aaaa1111",
    spec_hash: "bbbb2222bbbb2222",
    revision: "77bd0231e0f5aa42",
    description: "",
    spec: "",
    deleted_at: null,
    ...overrides,
  };
}

let ticket = baseTicket();
let descContent = "# Original\n\nbody\n";
let specContent = "# Spec\n\nbody\n";
// TCK-0052: the fresh-ticket empty-state tests need a genuinely bare
// ticket — zero open questions, no comments — so the show fixture's
// counts ride module vars (reset per test like the content fixtures).
let openQuestions = 2;
let comments: CommentView[] = [];
const puts: Array<{ path: string; body: string }> = [];
const patches: Array<{ path: string; body: string }> = [];
let putMode: "ok" | "invalid" = "ok";
let patchMode: "ok" | "invalid" = "ok";
// TCK-0064: the brief fixture — a gate keeps the response pending so the
// disabled-until-loaded state is observable deterministically.
let briefText = "";
let briefRequested = 0;
let briefGate: { resolve: (response: Response) => void } | null = null;

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = apiUrl(input);
  const path = url.pathname;
  const method = init?.method ?? "GET";
  if (path === `/api/tasks/${ID}` && method === "GET") {
    return Promise.resolve(
      ok({
        ticket,
        links: { blocks: [], blocked_by: [], related: [] },
        open_comments: comments.length,
        open_questions: openQuestions,
        open_question_ids: [],
        open_comment_ids: [],
        comments,
        deleted: false,
      }),
    );
  }
  if (path === `/api/tasks/${ID}/desc`) {
    if (method === "PUT") {
      puts.push({ path, body: String(init?.body) });
      if (putMode === "invalid") {
        return Promise.resolve(
          jsonResponse(
            { ok: false, error: { code: "invalid", message: "refusing empty document (use --allow-empty)", details: null } },
            422,
          ),
        );
      }
      const content = (JSON.parse(String(init?.body)) as { content: string }).content;
      descContent = content;
      ticket = baseTicket({
        revision: "e0f5aa42e0f5aa42",
        desc_hash: "c3d40001c3d40001",
        description: content,
      });
      return Promise.resolve(
        ok({
          target: "desc",
          op: "set",
          old_lines: 3,
          new_lines: 4,
          old_hash: "aaaa1111aaaa1111",
          new_hash: "c3d40001c3d40001",
          old_revision: "77bd0231e0f5aa42",
          new_revision: "e0f5aa42e0f5aa42",
          reanchor: { considered: 2, reanchored: 2, fuzzy: 1, drifted: 0 },
        }),
      );
    }
    return Promise.resolve(ok({ target: "desc", hash: ticket.desc_hash, content: descContent }));
  }
  if (path === `/api/tasks/${ID}/spec`) {
    return Promise.resolve(ok({ target: "spec", hash: ticket.spec_hash, content: specContent }));
  }
  if (path === `/api/tasks/${ID}` && method === "PATCH") {
    patches.push({ path, body: String(init?.body) });
    if (patchMode === "invalid") {
      return Promise.resolve(
        jsonResponse(
          { ok: false, error: { code: "invalid", message: 'invalid status "wat"', details: null } },
          422,
        ),
      );
    }
    const patch = JSON.parse(String(init?.body)) as Record<string, unknown>;
    ticket = baseTicket({ ...ticket, ...patch } as Partial<Ticket>);
    return Promise.resolve(ok({ ticket, changed: patch }));
  }
  if (path === "/api/themes") {
    return Promise.resolve(ok([{ slug: "web-ui", name: "Web UI", description: null, color: null, tickets: 1 }]));
  }
  if (path === `/api/tasks/${ID}/chain`) {
    // TCK-0028: the sidebar chain line's fixture (two transitive blockers).
    return Promise.resolve(ok({ id: ID, chain: ["EDT-0002", "EDT-0003", "EDT-0001"] }));
  }
  if (path === `/api/tasks/${ID}/similar`) {
    // TCK-0060: the sidebar panel's fixture (an FTS-fallback payload —
    // the default build's engine). The panel tests live in similar.test.ts.
    return Promise.resolve(
      ok({
        engine: "fts",
        rows: [{ id: "EDT-0002", title: "Round trip sibling", snippet: "title: «Round» trip" }],
        shown: 1,
        total: 1,
      }),
    );
  }
  if (path === `/api/tasks/${ID}/brief`) {
    // TCK-0064: held until the test releases the gate (the copy-brief
    // button's disabled-until-loaded state needs a pending fetch).
    briefRequested += 1;
    return new Promise((resolve) => {
      briefGate = { resolve };
    });
  }
  return Promise.resolve(ok({ unexpected: path, method }));
}

// --- the controllable SSE stream --------------------------------------------------------

let streamController: ReadableStreamDefaultController<Uint8Array> | null = null;

function sseRespond(): Response {
  const encoder = new TextEncoder();
  const stream = new ReadableStream<Uint8Array>({
    start(controller) {
      streamController = controller;
      controller.enqueue(encoder.encode('event: hello\ndata: {"type":"hello","project":"EDT","snapshot":null,"fallback":{"poll_ms":10000}}\n\n'));
    },
  });
  return new Response(stream, { status: 200, headers: { "content-type": "text/event-stream" } });
}

function sseDeliver(payload: string): void {
  streamController?.enqueue(new TextEncoder().encode(`event: task\ndata: ${payload}\n\n`));
}

async function waitFor(predicate: () => void): Promise<void> {
  await vi.waitFor(
    () => {
      flushSync();
      predicate();
    },
    { timeout: 2000 },
  );
}

function typeInto(selector: string, value: string): void {
  const area = document.querySelector<HTMLTextAreaElement>(selector);
  if (!area) throw new Error(`missing ${selector}`);
  area.value = value;
  area.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

beforeEach(() => {
  resetQueries();
  navigate("/EDT/t/EDT-0001");
  localStorage.clear();
  ticket = baseTicket();
  descContent = "# Original\n\nbody\n";
  specContent = "# Spec\n\nbody\n";
  openQuestions = 2;
  comments = [];
  puts.length = 0;
  patches.length = 0;
  putMode = "ok";
  patchMode = "ok";
  briefText =
    "# Brief · EDT-0001 — Round trip target\n\n" +
    "theme: - · release: - · status: todo · created 2026-08-24 · modified 2026-08-24 18:00\n" +
    "revision: 77bd0231e0f5aa42 · mirror: docs/tasks/EDT-0001-Round_trip_target/\n\n" +
    "## Description\n\n(no description)\n\n" +
    "## Reporting back\n\n" +
    "- start: `ticket task EDT-0001 move doing`\n";
  briefRequested = 0;
  briefGate = null;
  streamController = null;
  vi.stubGlobal("fetch", vi.fn(apiFetch));
});

afterEach(() => {
  teardown();
  vi.unstubAllGlobals();
  localStorage.clear();
});

let teardown = (): void => {};

function mountDetail(feed: ProjectFeed): HTMLElement {
  const harness = mountInto(Detail, { code: "EDT", id: ID, feed });
  teardown = harness.destroy;
  return harness.target;
}

/** TCK-0137: every Detail PATCH carries the loaded revision; compare the
 * patch fields without it (presence is asserted where it matters). */
function stripRev(body: string): string {
  const parsed = JSON.parse(body) as Record<string, unknown>;
  if (typeof parsed.expect_revision !== "string") return body;
  delete parsed.expect_revision;
  return JSON.stringify(parsed);
}

describe("the detail editor route", () => {
  it("save PUTs the draft, toasts the summary with re-anchor counts, clears the guard", async () => {
    const feed = new ProjectFeed();
    const target = mountDetail(feed);
    // D4 (TCK-0035): read-by-default — an explicit Edit session opens
    // the split editor these flows exercise.
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="editor-edit"]'))
        throw new Error("no edit button yet");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="editor-edit"]')!.click();
    await waitFor(() => {
      if (!target.querySelector('[data-testid="editor-source"]')) throw new Error("not loaded");
    });
    // NOTE: the DOM textarea API value NORMALIZES CRLF to LF on every read
    // (HTML spec) — a textarea-sourced draft can never carry CRLF; the
    // CRLF crash-guard restore path is covered in editor.test.ts, and e2e
    // injects a CRLF draft through the localStorage guard for the
    // canonicalization round-trip.
    const draft = "# Edited\n\n```rust\nfn main() {}\n```\n";
    typeInto('[data-testid="editor-source"]', draft);
    expect(localStorage.getItem(`ticket.spa.draft.${ID}.desc`)).toBe(draft); // crash guard live

    target.querySelector<HTMLButtonElement>('[data-testid="editor-save"]')!.click();
    await waitFor(() => {
      if (puts.length !== 1) throw new Error("no PUT yet");
    });
    expect(puts[0]!.body).toBe(JSON.stringify({ content: draft })); // the RAW draft bytes
    await waitFor(() => {
      const toast = target.querySelector('[data-testid="editor-toast"]');
      if (!toast) throw new Error("no toast");
      expect(toast.textContent).toBe(
        "desc: 3 → 4 lines · hash aaaa→c3d4 · rev 77bd0231→e0f5aa42" +
          " · comments: 2 re-anchored (1 fuzzy), 0 drifted",
      );
    });
    // Clean again: Save disabled, the crash guard cleared, rev display new.
    // D4 (TCK-0035): a clean save returns to the read view.
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="editor-read"]')) throw new Error("not back to read");
    });
    expect(localStorage.getItem(`ticket.spa.draft.${ID}.desc`)).toBeNull();
    expect(target.querySelector('[data-testid="meta-revision"]')?.textContent).toBe("e0f5aa42");
  });

  it("Copy brief (TCK-0064): disabled until the brief lands, then the exact bytes hit the clipboard", async () => {
    const feed = new ProjectFeed();
    const target = mountDetail(feed);
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="copy-brief"]')) throw new Error("no copy-brief button yet");
    });
    const button = target.querySelector<HTMLButtonElement>('[data-testid="copy-brief"]')!;
    // The fetch went out; the held response keeps the button disabled.
    expect(briefRequested).toBe(1);
    expect(button.disabled).toBe(true);
    briefGate?.resolve(ok({ id: ID, revision: ticket.revision, brief: briefText }));
    await waitFor(() => {
      flushSync();
      if (button.disabled) throw new Error("button still disabled after the brief landed");
    });
    const writes: string[] = [];
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: {
        writeText: (text: string) => {
          writes.push(text);
          return Promise.resolve();
        },
      },
    });
    button.click();
    await waitFor(() => {
      flushSync();
      if (writes.length === 0) throw new Error("clipboard not written");
    });
    expect(writes[0]).toBe(briefText);
    await waitFor(() => {
      const toast = target.querySelector('[data-testid="editor-toast"]');
      if (!toast) throw new Error("no toast");
      expect(toast.textContent).toBe("briefing copied");
    });
  });

  it("the id line is the copy affordance (TCK-0076): `<ID> — <title>` hits the clipboard, success or fallback", async () => {
    const feed = new ProjectFeed();
    const target = mountDetail(feed);
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="copy-id"]')) throw new Error("no copy-id yet");
    });
    const writes: string[] = [];
    let rejectWrites = false;
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: {
        writeText: (text: string) => {
          if (rejectWrites) return Promise.reject(new DOMException("denied", "NotAllowedError"));
          writes.push(text);
          return Promise.resolve();
        },
      },
    });
    const button = target.querySelector<HTMLButtonElement>('[data-testid="copy-id"]')!;
    expect(button.tagName).toBe("BUTTON"); // keyboard-reachable by contract
    button.click();
    await waitFor(() => {
      flushSync();
      if (writes.length === 0) throw new Error("clipboard not written");
    });
    expect(writes[0]).toBe("EDT-0001 — Round trip target");
    await waitFor(() => {
      const toast = target.querySelector('[data-testid="editor-toast"]');
      if (!toast) throw new Error("no toast");
      expect(toast.textContent).toBe("copied EDT-0001 — Round trip target");
    });

    // Clipboard unavailable: the toast carries the same bytes by eye.
    rejectWrites = true;
    button.click();
    await waitFor(() => {
      const toasts = [...target.querySelectorAll('[data-testid="editor-toast"]')];
      if (toasts.length < 2) throw new Error("fallback toast missing");
      expect(toasts[1]!.textContent).toBe("EDT-0001 — Round trip target");
    });
  });

  it("rename (TCK-0077): pencil opens a focused editor, Enter PATCHes the title, toast + heading follow", async () => {
    const feed = new ProjectFeed();
    const target = mountDetail(feed);
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="title-edit"]')) throw new Error("no pencil yet");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="title-edit"]')!.click();
    flushSync();
    const input = document.querySelector<HTMLInputElement>('[data-testid="title-input"]');
    expect(input).not.toBeNull();
    expect(document.activeElement).toBe(input); // the editor IS intent
    expect(input!.value).toBe("Round trip target"); // prefilled
    typeInto('[data-testid="title-input"]', "Renamed round trip target");
    input!.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await waitFor(() => {
      flushSync();
      const patchesNow = patches.filter((row) => stripRev(row.body) === '{"title":"Renamed round trip target"}');
      if (patchesNow.length === 0) throw new Error("title PATCH missing");
    });
    expect(patches.map((row) => ({ path: row.path, body: stripRev(row.body) }))).toContainEqual({ path: `/api/tasks/${ID}`, body: '{"title":"Renamed round trip target"}' });
    await waitFor(() => {
      flushSync();
      if (document.querySelector('[data-testid="title-input"]')) throw new Error("editor still open");
      const heading = target.querySelector('[data-testid="detail-title"]');
      if (!heading) throw new Error("heading missing");
      if (!heading.textContent?.includes("Renamed round trip target")) {
        throw new Error("heading not renamed");
      }
    });
    const toasts = [...target.querySelectorAll('[data-testid="editor-toast"]')].map((row) => row.textContent);
    expect(toasts).toContain("renamed EDT-0001");
  });

  it("rename (TCK-0077): Escape cancels with zero writes; blur saves", async () => {
    const feed = new ProjectFeed();
    const target = mountDetail(feed);
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="title-edit"]')) throw new Error("no pencil yet");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="title-edit"]')!.click();
    flushSync();
    typeInto('[data-testid="title-input"]', "Escape draft");
    document
      .querySelector<HTMLInputElement>('[data-testid="title-input"]')!
      .dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    flushSync();
    expect(document.querySelector('[data-testid="title-input"]')).toBeNull();
    expect(target.querySelector('[data-testid="detail-title"]')?.textContent).toBe("Round trip target");
    expect(patches.length).toBe(0);

    // Blur saves: open, type, blur — no Enter needed.
    target.querySelector<HTMLButtonElement>('[data-testid="title-edit"]')!.click();
    flushSync();
    typeInto('[data-testid="title-input"]', "Blur renamed");
    document.querySelector<HTMLInputElement>('[data-testid="title-input"]')!.blur();
    await waitFor(() => {
      flushSync();
      if (document.querySelector('[data-testid="title-input"]')) throw new Error("editor still open");
      const heading = target.querySelector('[data-testid="detail-title"]');
      if (!heading || !heading.textContent?.includes("Blur renamed")) {
        throw new Error("heading not renamed yet");
      }
    });
    expect(patches.map((row) => ({ path: row.path, body: stripRev(row.body) }))).toContainEqual({ path: `/api/tasks/${ID}`, body: '{"title":"Blur renamed"}' });
  });

  it("rename (TCK-0077): an invalid title toasts and keeps the editor open (never lose keystrokes)", async () => {
    patchMode = "invalid";
    const feed = new ProjectFeed();
    const target = mountDetail(feed);
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="title-edit"]')) throw new Error("no pencil yet");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="title-edit"]')!.click();
    flushSync();
    typeInto('[data-testid="title-input"]', "");
    document
      .querySelector<HTMLInputElement>('[data-testid="title-input"]')!
      .dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await waitFor(() => {
      flushSync();
      if (!document.querySelector('[data-testid="editor-toast"]')) throw new Error("no error toast");
    });
    // The editor stays for input — the composer's contract.
    expect(document.querySelector('[data-testid="title-input"]')).not.toBeNull();
    // And the retry succeeds once the server cooperates again.
    patchMode = "ok";
    typeInto('[data-testid="title-input"]', "Recovered title");
    document
      .querySelector<HTMLInputElement>('[data-testid="title-input"]')!
      .dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await waitFor(() => {
      flushSync();
      if (document.querySelector('[data-testid="title-input"]')) throw new Error("editor still open");
    });
    expect(target.querySelector('[data-testid="detail-title"]')?.textContent).toBe("Recovered title");
  });

  it("a failed save keeps the draft (never lose keystrokes)", async () => {
    putMode = "invalid";
    const target = mountDetail(new ProjectFeed());
    // D4 (TCK-0035): read-by-default — an explicit Edit session opens
    // the split editor these flows exercise.
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="editor-edit"]'))
        throw new Error("no edit button yet");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="editor-edit"]')!.click();
    await waitFor(() => {
      if (!target.querySelector('[data-testid="editor-source"]')) throw new Error("not loaded");
    });
    typeInto('[data-testid="editor-source"]', "precious draft\n");
    target.querySelector<HTMLButtonElement>('[data-testid="editor-save"]')!.click();
    await waitFor(() => {
      const toast = target.querySelector('[data-testid="editor-toast"]');
      if (!toast?.textContent?.includes("draft kept")) throw new Error("no failure toast");
    });
    const area = target.querySelector<HTMLTextAreaElement>('[data-testid="editor-source"]')!;
    expect(area.value).toBe("precious draft\n");
    expect(localStorage.getItem(`ticket.spa.draft.${ID}.desc`)).toBe("precious draft\n");
  });

  it("SSE for the open ticket while dirty: banner + draft intact; reload sources adopts", async () => {
    const feed = new ProjectFeed({ fetchImpl: async () => sseRespond() });
    feed.start("EDT");
    const target = mountDetail(feed);
    // D4 (TCK-0035): read-by-default — an explicit Edit session opens
    // the split editor these flows exercise.
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="editor-edit"]'))
        throw new Error("no edit button yet");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="editor-edit"]')!.click();
    await waitFor(() => {
      if (!target.querySelector('[data-testid="editor-source"]')) throw new Error("not loaded");
    });
    typeInto('[data-testid="editor-source"]', "my local draft\n");
    expect(target.querySelector('[data-testid="external-change"]')).toBeNull();

    // An external task event (CLI write): the desc content changes too.
    descContent = "rewritten by someone else\n";
    ticket = baseTicket({ revision: "deadbeefdeadbeef", description: descContent });
    sseDeliver('{"type":"task","kind":"updated","id":"EDT-0001","rev":"deadbeefdeadbeef"}');

    await waitFor(() => {
      if (!target.querySelector('[data-testid="external-change"]')) throw new Error("no banner");
    });
    const area = target.querySelector<HTMLTextAreaElement>('[data-testid="editor-source"]')!;
    expect(area.value).toBe("my local draft\n"); // never auto-merged
    expect(localStorage.getItem(`ticket.spa.draft.${ID}.desc`)).toBe("my local draft\n");

    target.querySelector<HTMLButtonElement>('[data-testid="editor-reload"]')!.click();
    await waitFor(() => {
      const after = target.querySelector<HTMLTextAreaElement>('[data-testid="editor-source"]')!;
      if (after.value !== "rewritten by someone else\n") throw new Error("not reloaded");
    });
    expect(target.querySelector('[data-testid="external-change"]')).toBeNull();
    expect(localStorage.getItem(`ticket.spa.draft.${ID}.desc`)).toBeNull();
    feed.stop();
  });

  it("sidebar PATCH is optimistic with rollback on failure", async () => {
    patchMode = "invalid";
    const target = mountDetail(new ProjectFeed());
    // D1 (TCK-0033): the header status pill is THE status control now.
    const select = await (async () => {
      await waitFor(() => {
        if (!target.querySelector('[data-testid="header-status"]')) throw new Error("not loaded");
      });
      return target.querySelector<HTMLSelectElement>('[data-testid="header-status"]')!;
    })();
    expect(select.value).toBe("todo");
    select.value = "doing";
    select.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
    await waitFor(() => {
      if (patches.length !== 1) throw new Error("no PATCH");
    });
    expect(stripRev(patches[0]!.body)).toBe(JSON.stringify({ status: "doing" })); // the CLI patch shape
    expect(JSON.parse(patches[0]!.body).expect_revision).toEqual(expect.any(String)); // TCK-0137
    await waitFor(() => {
      // Rolled back: the select snapped onto the server's truth.
      const after = target.querySelector<HTMLSelectElement>('[data-testid="header-status"]')!;
      if (after.value !== "todo") throw new Error("not rolled back");
      const toast = target.querySelector('[data-testid="editor-toast"]');
      if (!toast?.textContent?.includes('invalid status "wat"')) throw new Error("no toast");
    });
  });

  it("meta-release (TCK-0054): R-label display; empty clears, R-prefixed sets, junk never PATCHes", async () => {
    ticket = baseTicket({ release: 3 });
    const target = mountDetail(new ProjectFeed());
    const input = await (async () => {
      await waitFor(() => {
        if (!target.querySelector('[data-testid="meta-release"]')) throw new Error("not loaded");
      });
      return target.querySelector<HTMLInputElement>('[data-testid="meta-release"]')!;
    })();
    expect(input.value).toBe("R3"); // humans read R3; the wire value stays numeric

    // Empty clears — every sidebar field resets from the UI.
    input.value = "";
    input.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
    await waitFor(() => {
      if (patches.length !== 1) throw new Error("no clear PATCH");
    });
    expect(stripRev(patches[0]!.body)).toBe(JSON.stringify({ release: null }));

    // "R4" parses to the number 4.
    input.value = "R4";
    input.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
    await waitFor(() => {
      if (patches.length !== 2) throw new Error("no set PATCH");
    });
    expect(stripRev(patches[1]!.body)).toBe(JSON.stringify({ release: 4 }));

    // Junk leaves the release unchanged (no PATCH) — and the FIELD snaps
    // back to the wire value (TCK-0083: the typo never lingers looking
    // saved). The wire value at this point is 4 (the R4 PATCH above).
    input.value = "abc";
    input.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
    expect(patches.length).toBe(2);
    expect(input.value).toBe("R4");
  });

  it("the sidebar renders the transitive chain line under blocked-by (TCK-0028)", async () => {
    const target = mountDetail(new ProjectFeed());
    await waitFor(() => {
      const line = target.querySelector('[data-testid="chain-line"]');
      if (!line) throw new Error("chain line not rendered");
      expect(line.textContent).toBe("blocked by EDT-0002 ← EDT-0003 ← EDT-0001");
    });
    // The panel takes the theme slug through to the picker (suggestions).
    // (baseTicket has no theme; the prop simply passes null here.)
    const panel = target.querySelector('[data-testid="relations-panel"]');
    expect(panel).toBeTruthy();
  });

  it("the sidebar hosts the similar panel between links and the sync disclosure (TCK-0060)", async () => {
    const target = mountDetail(new ProjectFeed());
    await waitFor(() => {
      if (!target.querySelector('[data-testid="similar-panel"]')) throw new Error("no similar panel");
    });
    const panel = target.querySelector('[data-testid="similar-panel"]')!;
    // TCK-0082: the heading counts the rows (the relations h4 idiom).
    expect(panel.querySelector("h2")?.textContent).toBe("Similar 1");
    const row = panel.querySelector('[data-testid="similar-row"]');
    expect(row?.getAttribute("data-id")).toBe("EDT-0002");
    expect(row?.getAttribute("data-engine")).toBe("fts");
    // The sidebar ORDER: links, then similar, then the sync disclosure.
    const sidebar = target.querySelector('[data-testid="detail-sidebar"]')!;
    const relations = sidebar.querySelector('[data-testid="relations-panel"]')!;
    const sync = sidebar.querySelector('[data-testid="sync-details"]')!;
    expect(
      relations.compareDocumentPosition(panel) & Node.DOCUMENT_POSITION_FOLLOWING,
      "similar follows the relations panel",
    ).toBeTruthy();
    expect(
      panel.compareDocumentPosition(sync) & Node.DOCUMENT_POSITION_FOLLOWING,
      "the sync disclosure follows similar",
    ).toBeTruthy();
  });
});

describe("esc-to-board on the detail route (TCK-0048)", () => {
  // The `?` sheet's promised "esc (detail) — back to the board": a window
  // Escape routes home through the SAME leave guard the nav buttons use,
  // deferring to typing targets, the global overlays (palette/help), an
  // in-flight save, and the detail-local floating surfaces.
  const TICKET_QUESTION = "This ticket has unsaved edits — leave? (kept as a draft)";

  afterEach(() => {
    palette.open = false;
    help.open = false;
  });

  function pressEscape(): void {
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    flushSync();
  }

  async function openEditor(target: HTMLElement): Promise<void> {
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="editor-edit"]')) throw new Error("no edit button yet");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="editor-edit"]')!.click();
    await waitFor(() => {
      if (!target.querySelector('[data-testid="editor-source"]')) throw new Error("not loaded");
    });
  }

  it("a clean Esc routes back to the board", async () => {
    const target = mountDetail(new ProjectFeed());
    await waitFor(() => {
      if (!target.querySelector('[data-testid="detail"]')) throw new Error("not loaded");
    });
    pressEscape();
    expect(location.pathname).toBe("/EDT/board");
    expect(router.route).toEqual({ name: "board", code: "EDT" });
    expect(router.leaving).toBeNull(); // clean: the leave guard never asks
    navigate("/EDT/t/EDT-0001");
  });

  it("a dirty Esc asks; Stay stays on the detail", async () => {
    const target = mountDetail(new ProjectFeed());
    await openEditor(target);
    typeInto('[data-testid="editor-source"]', "unsaved on purpose\n");
    pressEscape();
    expect(router.leaving?.question).toBe(TICKET_QUESTION);
    router.answer(false);
    expect(router.leaving).toBeNull();
    expect(location.pathname).toBe("/EDT/t/EDT-0001");
    expect(router.route).toEqual({ name: "detail", code: "EDT", id: ID });
    navigate("/EDT/t/EDT-0001");
  });

  it("a dirty Esc answered Leave navigates; the draft survives in localStorage", async () => {
    const target = mountDetail(new ProjectFeed());
    await openEditor(target);
    typeInto('[data-testid="editor-source"]', "precious draft\n");
    pressEscape();
    expect(location.pathname).toBe("/EDT/t/EDT-0001"); // not yet
    router.answer(true);
    expect(location.pathname).toBe("/EDT/board");
    expect(router.route).toEqual({ name: "board", code: "EDT" });
    expect(localStorage.getItem(`ticket.spa.draft.${ID}.desc`)).toBe("precious draft\n");
    navigate("/EDT/t/EDT-0001");
  });

  it("Esc while the palette or the help sheet is open never navigates", async () => {
    const target = mountDetail(new ProjectFeed());
    await waitFor(() => {
      if (!target.querySelector('[data-testid="detail"]')) throw new Error("not loaded");
    });
    palette.open = true;
    pressEscape();
    expect(location.pathname).toBe("/EDT/t/EDT-0001");
    palette.open = false;
    help.open = true;
    pressEscape();
    expect(location.pathname).toBe("/EDT/t/EDT-0001");
    expect(router.leaving).toBeNull();
  });

  it("Esc in the source textarea blurs first; the second Esc navigates", async () => {
    const target = mountDetail(new ProjectFeed());
    await openEditor(target);
    typeInto('[data-testid="editor-source"]', "typed\n"); // dirty — a nav WOULD ask
    const area = document.querySelector<HTMLTextAreaElement>('[data-testid="editor-source"]')!;
    area.focus();
    area.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    flushSync();
    expect(document.activeElement).not.toBe(area); // blurred by the element handler
    expect(location.pathname).toBe("/EDT/t/EDT-0001"); // no nav, no question
    expect(router.leaving).toBeNull();
    pressEscape(); // focus is off the textarea now → routes home, asked
    expect(router.leaving?.question).toBe(TICKET_QUESTION);
    router.answer(true);
    expect(location.pathname).toBe("/EDT/board");
    navigate("/EDT/t/EDT-0001");
  });
});

describe("leaving a dirty pane (TCK-hr1p)", () => {
  function tabOn(target: HTMLElement, doc: string): boolean {
    return target.querySelector(`[data-testid="tab-${doc}"]`)!.classList.contains("active");
  }

  async function dirtyDesc(): Promise<HTMLElement> {
    const target = mountDetail(new ProjectFeed());
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="editor-edit"]')) throw new Error("no edit button yet");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="editor-edit"]')!.click();
    await waitFor(() => {
      if (!target.querySelector('[data-testid="editor-source"]')) throw new Error("not loaded");
    });
    typeInto('[data-testid="editor-source"]', "unsaved\n");
    return target;
  }

  it("another tab asks: Stay keeps the pane, Leave shows the tab", async () => {
    vi.stubGlobal("confirm", () => {
      throw new Error("native confirm");
    });
    const target = await dirtyDesc();
    const spec = target.querySelector<HTMLButtonElement>('[data-testid="tab-spec"]')!;
    spec.click();
    flushSync();
    expect(router.leaving?.question).toBe("The desc pane has unsaved changes — leave it? (kept as a draft)");
    expect(tabOn(target, "desc")).toBe(true);
    router.answer(false);
    flushSync();
    expect(tabOn(target, "desc")).toBe(true);
    spec.click();
    router.answer(true);
    flushSync();
    expect(tabOn(target, "spec")).toBe(true);
    // The spec pane is clean: back without a question.
    target.querySelector<HTMLButtonElement>('[data-testid="tab-desc"]')!.click();
    flushSync();
    expect(router.leaving).toBeNull();
    expect(target.querySelector<HTMLTextAreaElement>('[data-testid="editor-source"]')!.value).toBe("unsaved\n");
  });

  it("the page gone, its question goes too", async () => {
    const target = await dirtyDesc();
    target.querySelector<HTMLButtonElement>('[data-testid="tab-spec"]')!.click();
    expect(router.leaving).not.toBeNull();
    teardown();
    teardown = () => {};
    expect(router.leaving).toBeNull();
    router.go("/EDT/themes"); // nothing guards any more
    expect(location.pathname).toBe("/EDT/themes");
    navigate("/EDT/t/EDT-0001");
  });
});

describe("fresh-ticket empty states (TCK-0052)", () => {
  // A brand-new ticket's detail page taught nothing: an empty bordered
  // box ("0 lines"), "0 open comments 0 open questions" chips, and a
  // Questions (0) tab. Now the empty pane INVITES (edit here or the CLI
  // twin), zero-count chips don't render (the Board zero-column
  // precedent — not display:none), and the tab softens to a bare label
  // (deep links `?tab=questions` still have an activatable target).
  const openComment: CommentView = {
    id: "c-000001",
    date: "2026-08-24T19:00:00Z",
    target: "desc",
    target_revision: "77bd0231e0f5aa42",
    from: "L1-C1",
    to: "L1-C10",
    src_text: "# Original",
    text: "words about the original",
    status: "open",
    drifted: false,
  };

  async function readView(): Promise<HTMLElement> {
    const target = mountDetail(new ProjectFeed());
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="editor-read"]')) throw new Error("read view not loaded");
    });
    return target;
  }

  it("a fresh ticket shows the invitation, no lines chip, no zero chips, softened tab", async () => {
    descContent = "";
    specContent = "";
    openQuestions = 0;
    const target = await readView();
    const empty = target.querySelector('[data-testid="editor-empty"]');
    expect(empty).toBeTruthy();
    expect(empty?.textContent).toContain("No description yet — what does done look like?");
    expect(empty?.textContent).toContain("ticket task EDT-0001 desc set");
    // TCK-0099: the toolbar's Edit is the pane's ONE Edit (the empty
    // state's duplicate is gone; its copy points at it), and the lines
    // counter is gone everywhere.
    expect(target.querySelector('[data-testid="editor-empty-edit"]')).toBeNull();
    expect(empty?.textContent).toContain("Press e or Edit above to write it.");
    expect(target.querySelectorAll('[data-testid="editor-edit"]')).toHaveLength(1);
    expect(target.querySelector('[data-testid="copy-brief"]')).toBeTruthy();
    expect(target.querySelector('[data-testid="editor-lines"]')).toBeNull();
    expect(target.querySelector('[data-testid="open-comments-count"]')).toBeNull();
    expect(target.querySelector('[data-testid="open-questions-count"]')).toBeNull();
    expect(target.querySelector('[data-testid="tab-questions"]')?.textContent?.trim()).toBe("Questions");
  });

  it("the empty pane's Edit opens the editor and a save round-trips out of it", async () => {
    descContent = "";
    const target = await readView();
    target.querySelector<HTMLButtonElement>('[data-testid="editor-edit"]')!.click();
    await waitFor(() => {
      if (!target.querySelector('[data-testid="editor-source"]')) throw new Error("editor did not open");
    });
    typeInto('[data-testid="editor-source"]', "# Born from the invitation\n");
    target.querySelector<HTMLButtonElement>('[data-testid="editor-save"]')!.click();
    await waitFor(() => {
      if (puts.length !== 1) throw new Error("no PUT yet");
    });
    expect(puts[0]!.body).toBe(JSON.stringify({ content: "# Born from the invitation\n" }));
    // D4: the clean save lands back on the read view — invitation gone.
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="editor-read"]')) throw new Error("not back to read");
    });
    expect(target.querySelector('[data-testid="editor-empty"]')).toBeNull();
    expect(target.querySelector('[data-testid="editor-edit"]')).toBeTruthy();
  });

  it("a non-empty ticket keeps the read doc and the non-zero chips (no lines counter — TCK-0099)", async () => {
    comments = [openComment];
    const target = await readView();
    expect(target.querySelector('[data-testid="editor-empty"]')).toBeNull();
    expect(target.querySelector('[data-testid="editor-lines"]')).toBeNull();
    expect(target.querySelector('[data-testid="open-comments-count"]')?.textContent?.trim()).toBe(
      "1 open comment",
    );
    expect(target.querySelector('[data-testid="open-questions-count"]')?.textContent?.trim()).toBe(
      "2 open questions",
    );
    expect(target.querySelector('[data-testid="tab-questions"]')?.textContent?.trim()).toBe("Questions (2)");
    // TCK-0061: the pane's thread chip rides the same non-zero rule.
    expect(target.querySelector('[data-testid="threads-count"]')?.textContent?.trim()).toBe("1 thread");
  });

  it("whitespace-only content counts as empty (the invitation stays)", async () => {
    // Canonical bytes only — the server never holds "  \n\n"; the pane's
    // dirty check compares canonical(draft) against these raw bytes.
    descContent = "  \n";
    const target = await readView();
    expect(target.querySelector('[data-testid="editor-empty"]')).toBeTruthy();
    expect(target.querySelector('[data-testid="editor-lines"]')).toBeNull();
  });
});

describe("the read view's per-pane threads chip (TCK-0061)", () => {
  // The chip counts the ACTIVE pane's open threads (drifted open rows
  // count, removed excluded) and jumps to the first in document order.
  const descComment = (overrides: Partial<CommentView> = {}): CommentView => ({
    id: "c-000001",
    date: "2026-08-24T19:00:00Z",
    target: "desc",
    target_revision: "77bd0231e0f5aa42",
    from: "L1-C1",
    to: "L1-C10",
    src_text: "# Original",
    text: "words about the original",
    status: "open",
    drifted: false,
    ...overrides,
  });

  async function readView(): Promise<HTMLElement> {
    const target = mountDetail(new ProjectFeed());
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="editor-read"]')) throw new Error("read view not loaded");
    });
    return target;
  }

  it("is hidden at zero comments (TCK-0052: not rendered, never display:none)", async () => {
    const target = await readView();
    expect(target.querySelector('[data-testid="threads-count"]')).toBeNull();
  });

  it("counts the pane's open threads and jumps to the first on click", async () => {
    comments = [
      descComment(), // c-000001 · open · L1 — first in document order
      descComment({ id: "c-000002", from: "L3-C1", to: "L3-C5", src_text: "body" }),
      descComment({ id: "c-000003", from: "L3-C6", to: "L3-C9", src_text: "od", status: "closed" }),
      descComment({ id: "c-000004", target: "spec", from: "L1-C1", to: "L1-C10", src_text: "# Spec" }),
    ];
    const target = await readView();
    const chip = target.querySelector('[data-testid="threads-count"]');
    // 2 open desc threads — the closed desc row and the spec row don't
    // count — pluralized like the header fact.
    expect(chip?.textContent?.trim()).toBe("2 threads");
    // Click → the first thread in document order (L1 before L3) opens.
    (chip as HTMLButtonElement).click();
    await waitFor(() => {
      const thread = target.querySelector('[data-testid="comment-thread"]');
      if (!thread) throw new Error("thread popover did not open");
      expect(thread.getAttribute("data-comment-id")).toBe("c-000001");
    });
  });

  it("singular label for one thread; a drifted open row still counts", async () => {
    comments = [descComment({ id: "c-000005", drifted: true })];
    const target = await readView();
    expect(target.querySelector('[data-testid="threads-count"]')?.textContent?.trim()).toBe("1 thread");
  });

  it("a refetch that changes nothing here keeps the document's elements (TCK-thtz)", async () => {
    comments = [descComment()];
    const feed = new ProjectFeed({ fetchImpl: async () => sseRespond() });
    feed.start("EDT");
    const target = mountDetail(feed);
    const mark = (id: string) => target.querySelector(`.cdoc-host mark[data-comment-id="${id}"]`);
    await waitFor(() => {
      if (!mark("c-000001")) throw new Error("the document is not shown yet");
    });
    const before = mark("c-000001");

    // A comment on the spec: the description and its comments are the same.
    comments = [descComment(), descComment({ id: "c-000002", target: "spec", src_text: "# Spec" })];
    sseDeliver('{"type":"comment","kind":"created","id":"c-000002","ticket":"EDT-0001"}');
    await waitFor(() =>
      expect(target.querySelector('[data-testid="open-comments-count"]')?.textContent).toContain("2 open comments"),
    );
    expect(mark("c-000001")).toBe(before);

    // One on the description is drawn.
    comments = [...comments, descComment({ id: "c-000003", from: "L3-C1", to: "L3-C5", src_text: "body" })];
    sseDeliver('{"type":"comment","kind":"created","id":"c-000003","ticket":"EDT-0001"}');
    await waitFor(() => {
      if (!mark("c-000003")) throw new Error("the new comment is not drawn");
    });
    feed.stop();
  });
});

describe("the detail UX pass (TCK-0099)", () => {
  const row = (overrides: Partial<CommentView> = {}): CommentView => ({
    id: "c-000001",
    date: "2026-08-24T19:00:00Z",
    target: "desc",
    target_revision: "77bd0231e0f5aa42",
    from: "L3-C1",
    to: "L3-C5",
    src_text: "body",
    text: "words about the body",
    status: "open",
    drifted: false,
    ...overrides,
  });

  async function readView(): Promise<HTMLElement> {
    const target = mountDetail(new ProjectFeed());
    await waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="editor-read"] [data-testid="commentable-doc"]')) {
        throw new Error("read view not loaded");
      }
    });
    return target;
  }

  function pressKey(key: string, init: KeyboardEventInit = {}, on: EventTarget = window): KeyboardEvent {
    const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
    on.dispatchEvent(event);
    flushSync();
    return event;
  }

  afterEach(() => {
    palette.open = false;
    help.open = false;
  });

  it("the breadcrumb reads CODE / status / ID; the project segment routes to the board", async () => {
    const target = await readView();
    const crumbs = target.querySelector('[data-testid="breadcrumb"]') as HTMLElement;
    expect(crumbs.textContent?.replace(/\s+/g, " ").trim()).toBe("EDT / todo / EDT-0001");
    const project = crumbs.querySelector('[data-testid="crumb-project"]') as HTMLAnchorElement;
    expect(project.getAttribute("href")).toBe("/EDT/board");
    project.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 }));
    flushSync();
    expect(router.route).toEqual({ name: "board", code: "EDT" });
    navigate("/EDT/t/EDT-0001");
  });

  it("the doc toolbar leads the pane (above the document); no lines counter", async () => {
    const target = await readView();
    const toolbar = target.querySelector('[data-testid="doc-toolbar"]') as HTMLElement;
    const doc = target.querySelector('[data-testid="editor-read"]') as HTMLElement;
    expect(toolbar.compareDocumentPosition(doc) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    for (const id of ["editor-edit", "copy-brief", "comment-filter"]) {
      expect(toolbar.querySelector(`[data-testid="${id}"]`), id).not.toBeNull();
    }
    expect(target.textContent).not.toMatch(/\d+ lines/);
  });

  it("`e` opens the edit session on the active document; never while typing or with a modifier", async () => {
    const target = await readView();
    pressKey("e", { metaKey: true });
    expect(target.querySelector('[data-testid="editor-source"]')).toBeNull();
    const release = target.querySelector('[data-testid="meta-release"]') as HTMLInputElement;
    pressKey("e", {}, release); // typing target wins
    expect(target.querySelector('[data-testid="editor-source"]')).toBeNull();
    help.open = true;
    pressKey("e");
    expect(target.querySelector('[data-testid="editor-source"]')).toBeNull();
    help.open = false;

    const event = pressKey("e");
    expect(event.defaultPrevented).toBe(true);
    await waitFor(() => {
      if (!target.querySelector('[data-testid="editor-source"]')) throw new Error("editor did not open");
    });
    expect(target.querySelector('[data-testid="editor-source"]')?.getAttribute("data-tab")).toBe("desc");
    // The edit toolbar swaps in (Save leads), still at the top.
    const toolbar = target.querySelector('[data-testid="doc-toolbar"]') as HTMLElement;
    expect(toolbar.querySelector('[data-testid="editor-save"]')).not.toBeNull();
    expect(toolbar.querySelector('[data-testid="editor-edit"]')).toBeNull();
  });

  it("`e` on the Questions or Comments tab does nothing", async () => {
    const target = await readView();
    target.querySelector<HTMLButtonElement>('[data-testid="tab-comments"]')!.click();
    flushSync();
    pressKey("e");
    expect(target.querySelector('[data-testid="editor-source"]')).toBeNull();
    expect(target.querySelector('[data-testid="comments-tab"]')).not.toBeNull();
  });

  it("the comments filter defaults to open; resolved and removed are its higher levels", async () => {
    comments = [row(), row({ id: "c-000002", from: "L1-C3", to: "L1-C11", src_text: "Original", status: "closed" })];
    const target = await readView();
    expect((target.querySelector('[data-testid="comment-filter"]') as HTMLSelectElement).value).toBe("open");
    expect(target.querySelector('mark[data-comment-id="c-000001"]')).not.toBeNull();
    expect(target.querySelector('mark[data-comment-id="c-000002"]')).toBeNull();
    const filter = target.querySelector('[data-testid="comment-filter"]') as HTMLSelectElement;
    filter.value = "resolved";
    filter.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
    await waitFor(() => {
      if (!target.querySelector('mark[data-comment-id="c-000002"]')) throw new Error("resolved not shown");
    });
  });

  it("the Comments tab lists every thread with excerpt, body, status, age; a row opens its thread", async () => {
    comments = [
      row({ id: "c-000003", target: "spec", from: "L1-C3", to: "L1-C7", src_text: "Spec", text: "spec **note**" }),
      row(),
      row({ id: "c-000002", from: "L1-C3", to: "L1-C11", src_text: "Original", status: "closed", text: "done" }),
    ];
    const target = await readView();
    expect(target.querySelector('[data-testid="tab-comments"]')?.textContent?.trim()).toBe("Comments (2)");
    target.querySelector<HTMLButtonElement>('[data-testid="tab-comments"]')!.click();
    flushSync();
    const ids = (): string[] =>
      [...target.querySelectorAll('[data-testid="comment-row"]')].map((el) => el.getAttribute("data-comment-id")!);
    // Resolved hidden at the default level; description first.
    expect(ids()).toEqual(["c-000001", "c-000003"]);
    const first = target.querySelector('[data-testid="comment-row"]') as HTMLElement;
    expect(first.querySelector('[data-testid="comment-row-open"]')?.textContent).toBe("body");
    expect(first.querySelector('[data-testid="comment-row-text"]')?.textContent).toContain("words about the body");
    expect(first.textContent).toContain("Description");
    expect(first.textContent).toContain("open");
    expect(first.querySelector(".thread-age")?.getAttribute("title")).toBe("2026-08-24 15:00 EDT"); // TCK-0107: local
    // The body is rendered markdown.
    const spec = target.querySelector('[data-testid="comment-row"][data-comment-id="c-000003"]') as HTMLElement;
    expect(spec.querySelector("strong")?.textContent).toBe("note");

    const filter = target.querySelector('[data-testid="comment-filter"]') as HTMLSelectElement;
    filter.value = "resolved";
    filter.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
    expect(ids()).toEqual(["c-000002", "c-000001", "c-000003"]);
    expect(
      target.querySelector('[data-testid="comment-row"][data-comment-id="c-000002"] .thread-status')?.textContent,
    ).toBe("resolved");

    // Click → the spec tab, its thread popover open on the anchor.
    spec.querySelector<HTMLButtonElement>('[data-testid="comment-row-open"]')!.click();
    await waitFor(() => {
      const thread = target.querySelector('[data-testid="comment-thread"]');
      if (!thread) throw new Error("thread did not open");
      expect(thread.getAttribute("data-comment-id")).toBe("c-000003");
    });
    expect(target.querySelector('[data-testid="tab-spec"]')?.classList.contains("active")).toBe(true);
  });

  it("?tab=comments deep-links the Comments tab; an empty ticket says so", async () => {
    navigate("/EDT/t/EDT-0001?tab=comments");
    const target = mountDetail(new ProjectFeed());
    await waitFor(() => {
      if (!target.querySelector('[data-testid="comments-tab"]')) throw new Error("not on comments");
    });
    expect(target.querySelector('[data-testid="comments-empty"]')?.textContent).toContain("No comments yet");
  });

  it("the sync internals sit behind a quiet Details disclosure (Check sync kept)", async () => {
    const target = await readView();
    const details = target.querySelector('[data-testid="sync-details"]') as HTMLDetailsElement;
    expect(details.open).toBe(false);
    expect(details.querySelector('[data-testid="sync-summary"]')?.textContent?.trim()).toBe("Details");
    expect(details.querySelector('[data-testid="meta-revision"]')?.textContent).toBe("77bd0231");
    expect(details.textContent).toContain("Check sync");
    // The disclosure is the sidebar's last section.
    const sidebar = target.querySelector('[data-testid="detail-sidebar"]') as HTMLElement;
    expect(sidebar.lastElementChild).toBe(details);
  });
});

// --- TCK-c04z: a soft-deleted ticket ------------------------------------------------------
//
// Over the shared fakeApi (its show payload derives `deleted` from the
// row's `deleted_at`), with the ticket family's other routes overridden
// here and `/restore` flipping the row back live.

describe("the detail page for a soft-deleted ticket (TCK-c04z)", () => {
  const DELETED_AT = "2026-08-24T19:00:00Z";
  let api: FakeApi;
  let restoreMode: "ok" | "refused" = "ok";

  function deletedApi(deletedAt: string | null = DELETED_AT): FakeApi {
    restoreMode = "ok";
    const fake: FakeApi = fakeApi(
      { project: "EDT", tasks: [baseTicket({ deleted_at: deletedAt })] },
      (url, init) => {
        const path = url.pathname;
        const method = init?.method ?? "GET";
        if (path === `/api/tasks/${ID}/desc`) {
          return ok({ target: "desc", hash: "aaaa1111aaaa1111", content: "# Kept\n\nbody\n" });
        }
        if (path === `/api/tasks/${ID}/spec`) {
          return ok({ target: "spec", hash: "bbbb2222bbbb2222", content: "" });
        }
        if (path === `/api/tasks/${ID}/chain`) return ok({ id: ID, chain: [] });
        if (path === `/api/tasks/${ID}/questions`) {
          return ok({ id: ID, status: url.searchParams.get("status"), rows: [] });
        }
        if (path === `/api/tasks/${ID}/restore` && method === "POST") {
          if (restoreMode === "refused") {
            return envelopeError(422, "invalid", `${ID} is not deleted`);
          }
          fake.tasks[0] = { ...fake.tasks[0]!, deleted_at: null };
          return ok({ ticket: fake.tasks[0] });
        }
        return null;
      },
    );
    return fake;
  }

  async function mountDeleted(feed = new ProjectFeed()): Promise<HTMLElement> {
    const target = mountDetail(feed);
    await waitFor(() => {
      if (!target.querySelector('[data-testid="detail-deleted"]')) throw new Error("no deleted banner");
    });
    return target;
  }

  const has = (target: HTMLElement, testid: string): boolean =>
    target.querySelector(`[data-testid="${testid}"]`) !== null;

  beforeEach(() => {
    api = deletedApi();
  });

  it("mounted deleted: the banner + CLI line, no write affordance, no brief/similar fetch", async () => {
    const target = await mountDeleted();
    const banner = target.querySelector('[data-testid="detail-deleted"]')!;
    expect(banner.getAttribute("role")).toBe("status");
    expect(banner.textContent).toContain("this ticket is soft-deleted and read-only.");
    const when = banner.querySelector('[data-testid="detail-deleted-at"]')!;
    expect(when.getAttribute("datetime")).toBe(DELETED_AT);
    expect(when.getAttribute("title")).toBeTruthy(); // the absolute stamp
    expect(target.querySelector('[data-testid="detail-restore-cli"]')?.textContent).toBe(
      `ticket task ${ID} restore`,
    );
    expect(target.querySelector('[data-testid="detail"]')?.hasAttribute("data-deleted")).toBe(true);
    // The document still reads.
    await waitFor(() => {
      if (!target.querySelector('[data-testid="md-render"]')?.textContent?.includes("Kept")) {
        throw new Error("the description did not render");
      }
    });
    for (const testid of ["editor-edit", "title-edit", "copy-brief", "relations-add", "asset-add", "asset-add-input", "asset-replace-input"]) {
      expect(has(target, testid), testid).toBe(false);
    }
    expect(target.querySelector("select[data-testid=header-status]")).toBeNull();
    expect(target.querySelector('[data-testid="header-status"]')?.textContent).toBe("todo");
    expect(target.querySelector("select[data-testid=meta-theme]")).toBeNull();
    expect(target.querySelector("input[data-testid=meta-release]")).toBeNull();
    expect(has(target, "similar-panel")).toBe(false);
    // The title is inert: no rename editor on click.
    target.querySelector<HTMLElement>('[data-testid="detail-title"]')!.click();
    flushSync();
    expect(has(target, "title-input")).toBe(false);
    // `e` does not start an edit session.
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "e", bubbles: true, cancelable: true }));
    await tick();
    flushSync();
    expect(has(target, "editor-source")).toBe(false);
    // The tombstone-404 routes are never asked.
    const asked = api.calls.map((call) => call.path);
    expect(asked.some((path) => path.endsWith("/brief"))).toBe(false);
    expect(asked.some((path) => path.endsWith("/similar"))).toBe(false);
    // No write ever went out.
    expect(api.calls.filter((call) => call.method !== "GET")).toEqual([]);
  });

  it("Restore POSTs an empty body; the banner goes and the page is editable again", async () => {
    const target = await mountDeleted();
    const prevented = captureDefault(target.querySelector('[data-testid="detail-restore"]')!);
    expect(prevented).toBe(false); // a plain button — nothing for the browser to do either way
    await waitFor(() => {
      if (has(target, "detail-deleted")) throw new Error("banner still up");
    });
    const posts = api.calls.filter((call) => call.method === "POST");
    expect(posts).toEqual([{ method: "POST", path: `/api/tasks/${ID}/restore`, search: "", body: null }]);
    await waitFor(() => {
      if (!has(target, "editor-edit")) throw new Error("no Edit after restore");
    });
    expect(target.querySelector("select[data-testid=header-status]")).toBeTruthy();
    expect(has(target, "title-edit")).toBe(true);
    expect(has(target, "copy-brief")).toBe(true);
    expect(target.querySelector('[data-testid="detail"]')?.hasAttribute("data-deleted")).toBe(false);
    await waitFor(() => {
      const toast = [...target.querySelectorAll('[data-testid="editor-toast"]')].map((el) => el.textContent);
      if (!toast.includes(`restored ${ID}`)) throw new Error(`no restore toast: ${toast.join("|")}`);
    });
    // Live again: the brief is fetched now.
    await waitFor(() => {
      if (!api.calls.some((call) => call.path === `/api/tasks/${ID}/brief`)) throw new Error("no brief fetch");
    });
  });

  it("a refused Restore re-reads: already restored elsewhere → the banner just goes", async () => {
    const target = await mountDeleted();
    restoreMode = "refused";
    api.tasks[0] = { ...api.tasks[0]!, deleted_at: null }; // another client restored it
    target.querySelector<HTMLButtonElement>('[data-testid="detail-restore"]')!.click();
    await waitFor(() => {
      if (has(target, "detail-deleted")) throw new Error("banner still up");
    });
    const toasts = [...target.querySelectorAll('[data-testid="editor-toast"]')].map((el) => el.textContent);
    expect(toasts.some((text) => text?.includes("is not deleted"))).toBe(false);
  });

  it("a refused Restore on a still-deleted ticket toasts the server's message", async () => {
    const target = await mountDeleted();
    restoreMode = "refused";
    target.querySelector<HTMLButtonElement>('[data-testid="detail-restore"]')!.click();
    await waitFor(() => {
      const toasts = [...target.querySelectorAll('[data-testid="editor-toast"]')].map((el) => el.textContent);
      if (!toasts.some((text) => text?.includes(`${ID} is not deleted`))) throw new Error("no refusal toast");
    });
    expect(has(target, "detail-deleted")).toBe(true);
  });

  it("the palette's Restore request runs the mounted page's restore", async () => {
    const target = await mountDeleted();
    requestRestore(ID);
    await waitFor(() => {
      if (has(target, "detail-deleted")) throw new Error("banner still up");
    });
    expect(api.calls.filter((call) => call.method === "POST").map((call) => call.path)).toEqual([
      `/api/tasks/${ID}/restore`,
    ]);
  });

  it("live: a task/deleted frame raises the banner, a restored frame takes it down", async () => {
    api = deletedApi(null);
    const feed = new ProjectFeed({ fetchImpl: async () => sseRespond() });
    feed.start("EDT");
    const target = mountDetail(feed);
    await waitFor(() => {
      if (!has(target, "editor-edit")) throw new Error("no live page yet");
    });
    expect(has(target, "detail-deleted")).toBe(false);

    api.tasks[0] = { ...api.tasks[0]!, deleted_at: DELETED_AT, revision: "dddd0000dddd0000" };
    sseDeliver(`{"type":"task","kind":"deleted","id":"${ID}","rev":"dddd0000dddd0000"}`);
    await waitFor(() => {
      if (!has(target, "detail-deleted")) throw new Error("no banner after the deleted frame");
    });
    expect(has(target, "editor-edit")).toBe(false);
    expect(has(target, "relations-add")).toBe(false);

    api.tasks[0] = { ...api.tasks[0]!, deleted_at: null, revision: "eeee0000eeee0000" };
    sseDeliver(`{"type":"task","kind":"restored","id":"${ID}","rev":"eeee0000eeee0000"}`);
    await waitFor(() => {
      if (has(target, "detail-deleted")) throw new Error("banner still up after the restored frame");
    });
    expect(has(target, "editor-edit")).toBe(true);
    feed.stop();
  });

  it("a delete arriving mid-edit keeps the dirty draft and disables Save until restore", async () => {
    api = deletedApi(null);
    const feed = new ProjectFeed({ fetchImpl: async () => sseRespond() });
    feed.start("EDT");
    const target = mountDetail(feed);
    await waitFor(() => {
      if (!has(target, "editor-edit")) throw new Error("no live page yet");
    });
    target.querySelector<HTMLButtonElement>('[data-testid="editor-edit"]')!.click();
    await waitFor(() => {
      if (!has(target, "editor-source")) throw new Error("no editor");
    });
    typeInto('[data-testid="editor-source"]', "draft in flight\n");

    api.tasks[0] = { ...api.tasks[0]!, deleted_at: DELETED_AT, revision: "dddd0000dddd0000" };
    sseDeliver(`{"type":"task","kind":"deleted","id":"${ID}","rev":"dddd0000dddd0000"}`);
    await waitFor(() => {
      if (!has(target, "detail-deleted")) throw new Error("no banner");
    });
    const save = target.querySelector<HTMLButtonElement>('[data-testid="editor-save"]')!;
    expect(save.disabled).toBe(true);
    expect(target.querySelector<HTMLTextAreaElement>('[data-testid="editor-source"]')!.value).toBe(
      "draft in flight\n",
    );
    expect(localStorage.getItem(`ticket.spa.draft.${ID}.desc`)).toBe("draft in flight\n");
    // ⌘S is a no-op while deleted.
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "s", metaKey: true, bubbles: true, cancelable: true }));
    flushSync();
    expect(api.calls.some((call) => call.method === "PUT")).toBe(false);

    api.tasks[0] = { ...api.tasks[0]!, deleted_at: null, revision: "eeee0000eeee0000" };
    sseDeliver(`{"type":"task","kind":"restored","id":"${ID}","rev":"eeee0000eeee0000"}`);
    await waitFor(() => {
      if (has(target, "detail-deleted")) throw new Error("banner still up");
      if (target.querySelector<HTMLButtonElement>('[data-testid="editor-save"]')!.disabled) {
        throw new Error("Save still disabled");
      }
    });
    feed.stop();
  });
});
