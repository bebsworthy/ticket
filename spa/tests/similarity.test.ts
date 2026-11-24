// TCK-1qaa: the palette's section by meaning and SimilarityNotice, over
// jsdom with a fetch double. The panel's side is similar.test.ts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import CommandPalette from "../src/components/CommandPalette.svelte";
import SimilarityNotice from "../src/components/SimilarityNotice.svelte";
import { palette } from "../src/lib/palette.svelte.ts";
import { wantsMeaning } from "../src/lib/paletteMeaning.ts";
import { router } from "../src/lib/router.svelte.ts";
import type { IndexJob, IndexState, MeaningData } from "../src/api/similarity.ts";
import type { SimilarReason } from "../src/api/types.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { apiUrl, envelopeError, mountInto, navigate, ok, settled } from "./helpers.ts";

const row = (id: string, title = `Title ${id}`) => ({ id, title, status: "todo" });
const meaning = (ids: string[], reason: SimilarReason | null = null): MeaningData => ({
  engine: reason === null ? "embeddings" : "fts",
  reason,
  rows: ids.map((id) => row(id)),
});
const job = (state: IndexJob["state"], done = 0, total = 0, error: string | null = null): IndexJob => ({
  state,
  done,
  total,
  error,
});
const index = (over: Partial<IndexState> = {}): IndexState => ({
  available: true,
  automatic: true,
  model: { name: "m", size: 23_685_172, present: true },
  tickets: { live: 10, stale: 0 },
  job: job("idle"),
  ...over,
});
const noModel = { name: "m", size: 23_685_172, present: false };

/** Answers to `GET /similar`, by query; a missing one never comes. */
let answers: Record<string, () => Promise<Response>> = {};
let asked: string[] = [];
let titles: Record<string, string[]> = {};
let states: IndexState[] = [];
let posted = 0;
let postFails = false;

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = apiUrl(input);
  const q = url.searchParams.get("q") ?? "";
  switch (url.pathname) {
    case "/api/similar":
      asked.push(q);
      return answers[q]?.() ?? new Promise(() => {});
    case "/api/search":
      return Promise.resolve(
        ok((titles[q] ?? []).map((id) => ({ id, score: 1, hits: [{ source: "title", snippet: `«${id}»` }] }))),
      );
    case "/api/lookup":
      return Promise.resolve(ok({ rows: [], skipped: [] }));
    case "/api/index":
      if (init?.method === "POST") {
        posted += 1;
        if (postFails) return Promise.resolve(envelopeError(403, "forbidden", "not from this page", null));
      }
      return Promise.resolve(ok(states.length > 1 ? states.shift() : states[0]));
    default:
      return Promise.resolve(ok([]));
  }
}

let cleanup: (() => void) | null = null;

beforeEach(() => {
  resetQueries();
  navigate("/TCK");
  answers = {};
  asked = [];
  titles = {};
  states = [];
  posted = 0;
  postFails = false;
  vi.stubGlobal("fetch", vi.fn(apiFetch));
});
afterEach(() => {
  cleanup?.();
  cleanup = null;
  palette.open = false;
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("wantsMeaning", () => {
  it("a phrase, not a word, an id or a link", () => {
    for (const text of ["agents forget", "why is it slow", "fix TCK-jvaf for good", "поиск по смыслу"]) {
      expect(wantsMeaning(text), text).toBe(true);
    }
    for (const text of [
      "",
      "session",
      "a b c",
      "TCK-jvaf TCK-k3v9",
      "- `TCK-jvaf`,\n- q-ca1cyjb",
      "http://127.0.0.1:7878/TCK/t/TCK-jvaf",
      "TCK-jvaf broken",
      "… -- !!!!",
    ]) {
      expect(wantsMeaning(text), text).toBe(false);
    }
  });
});

describe("the palette's section by meaning", () => {
  let target: HTMLElement;
  function open(code: string | null = "TCK"): void {
    const harness = mountInto(CommandPalette, { code });
    cleanup = harness.destroy;
    target = harness.target;
    palette.open = true;
    flushSync();
  }
  const input = (): HTMLInputElement => target.querySelector('[data-testid="palette-input"]')!;
  function type(text: string): void {
    input().value = text;
    input().dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
  }
  const press = (key: string): void => {
    input().dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
    flushSync();
  };
  const section = (id: string): string[] =>
    [...target.querySelectorAll<HTMLElement>(`[data-section="${id}"] button`)].map((el) => el.dataset.id!);
  const heading = (): string | undefined => target.querySelector('[data-section="meaning"] .heading')?.textContent ?? undefined;
  const notice = (): string | undefined =>
    target.querySelector('[data-testid="similarity-notice"]')?.textContent?.trim().replace(/\s+/g, " ");

  it("comes last, without the tickets already listed, at most five", async () => {
    titles["agents forget things"] = ["TCK-aaaa"];
    answers["agents forget things"] = async () => ok(meaning(["TCK-aaaa", "b", "c", "d", "e", "TCK-ffff", "g"]));
    open();
    type("agents forget things");
    await settled(() => expect(section("meaning")).toEqual(["b", "c", "d", "e", "TCK-ffff"]));
    expect(section("text")).toEqual(["TCK-aaaa"]);
    expect(heading()).toBe("By meaning");
    expect([...target.querySelectorAll("[data-section]")].at(-1)?.getAttribute("data-section")).toBe("meaning");
    expect(target.querySelector('[data-id="b"]')?.textContent).toContain("Title b");
    expect(target.querySelector('[data-id="b"] [data-testid="status-badge"]')?.textContent).toBe("todo");
    expect(notice()).toBeUndefined();
    // The first row is still the active one; the arrows reach the last.
    expect(target.querySelector('[aria-selected="true"] button')?.getAttribute("data-id")).toBe("TCK-aaaa");
    press("ArrowUp");
    press("Enter");
    await settled(() => expect(router.route).toMatchObject({ name: "detail", id: "TCK-ffff" }));
  });

  it("a search that never answers holds nothing up; a failing one shows nothing", async () => {
    titles["agents forget things"] = ["TCK-aaaa"];
    open();
    type("agents forget things");
    await settled(() => expect(section("text")).toEqual(["TCK-aaaa"]));
    await settled(() => expect(asked).toEqual(["agents forget things"]));
    press("Enter");
    await settled(() => expect(router.route).toMatchObject({ name: "detail", id: "TCK-aaaa" }));

    navigate("/TCK");
    answers["zebra crossing lines"] = async () => envelopeError(500, "io", "no", null);
    palette.open = true;
    flushSync();
    type("zebra crossing lines");
    await settled(() => expect(target.textContent).toContain("Searching by meaning…"));
    await settled(() => expect(target.textContent).toContain("No tickets match"));
    expect(target.querySelector("[data-section='meaning']")).toBeNull();
    press("Enter");
    expect(palette.open).toBe(true);
  });

  it("only the current query's answer is shown", async () => {
    let first: (response: Response) => void = () => {};
    answers["agents forget things"] = () => new Promise((resolve) => (first = resolve));
    answers["agents forget nothing"] = async () => ok(meaning(["new"]));
    open();
    type("agents forget things");
    await settled(() => expect(asked).toEqual(["agents forget things"]));
    type("agents forget nothing");
    await settled(() => expect(section("meaning")).toEqual(["new"]));
    first(ok(meaning(["old"])));
    await new Promise((resolve) => setTimeout(resolve, 20));
    flushSync();
    expect(section("meaning")).toEqual(["new"]);
    // One word: no search, and no row of the phrase's.
    type("agents");
    await settled(() => expect(section("meaning")).toEqual([]));
    await new Promise((resolve) => setTimeout(resolve, 350));
    expect(asked).toEqual(["agents forget things", "agents forget nothing"]);
  });

  it("closing drops a pending search; outside a project there is none", async () => {
    open();
    type("agents forget things");
    palette.open = false;
    flushSync();
    await new Promise((resolve) => setTimeout(resolve, 350));
    expect(asked).toEqual([]);
    cleanup?.();
    open(null);
    type("agents forget things");
    await new Promise((resolve) => setTimeout(resolve, 350));
    expect(asked).toEqual([]);
  });

  it("word matches say so, and the button turns them into matches by meaning", async () => {
    let enabled = false;
    answers["agents forget things"] = async () => ok(enabled ? meaning(["m"]) : meaning(["w"], "model_missing"));
    states = [index({ model: noModel })];
    open();
    type("agents forget things");
    await settled(() => expect(section("meaning")).toEqual(["w"]));
    expect(heading()).toBe("Matching words");
    const button = (): HTMLButtonElement | null => target.querySelector('[data-testid="similarity-enable"]');
    await settled(() => expect(button()?.textContent?.trim()).toBe("Enable similarity (24 MB download)"));
    expect(notice()).toContain("Matching words only: the similarity model is not downloaded.");
    expect(posted).toBe(0);
    enabled = true;
    states = [index({ model: noModel, job: job("downloading", 12, 24) }), index()];
    button()!.focus();
    button()!.click();
    await settled(() => expect(notice()).toBe("Downloading the similarity model… 50%"));
    expect(posted).toBe(1);
    expect(document.activeElement).toBe(input());
    await settled(() => expect(section("meaning")).toEqual(["m"]));
    expect(heading()).toBe("By meaning");
    expect(notice()).toBeUndefined();
  });
});

describe("SimilarityNotice", () => {
  let target: HTMLElement;
  let ready = 0;
  function show(reason: SimilarReason | "stale"): void {
    ready = 0;
    const harness = mountInto(SimilarityNotice, { reason, onReady: () => (ready += 1) });
    cleanup = harness.destroy;
    target = harness.target;
  }
  const text = (): string => target.textContent!.trim().replace(/\s+/g, " ");
  const button = (): HTMLButtonElement | null => target.querySelector("button");

  it("a build without the engine: a line, no button, no request", async () => {
    show("not_compiled");
    expect(text()).toBe("Matching words only: this build has no similarity engine.");
    expect(button()).toBeNull();
    expect(fetch).not.toHaveBeenCalled();
  });

  it("no index: the button, then queued, indexing, ready", async () => {
    states = [index({ automatic: false, tickets: { live: 10, stale: 10 } })];
    show("index_missing");
    await settled(() => expect(button()?.textContent?.trim()).toBe("Index now"));
    expect(text()).toContain("10 tickets are not in the similarity index yet.");
    states = [
      index({ job: job("queued"), tickets: { live: 10, stale: 10 } }),
      index({ job: job("indexing", 4, 10), tickets: { live: 10, stale: 6 } }),
      index(),
    ];
    vi.useFakeTimers();
    button()!.click();
    await vi.advanceTimersByTimeAsync(10);
    flushSync();
    expect(text()).toBe("Waiting to start…");
    await vi.advanceTimersByTimeAsync(1600);
    flushSync();
    expect(text()).toBe("Indexing tickets… 4 of 10");
    expect(target.querySelector("progress")?.value).toBe(40);
    expect(ready).toBe(0);
    await vi.advanceTimersByTimeAsync(1600);
    flushSync();
    expect(ready).toBe(1);
    expect(text()).toBe("");
    const calls = vi.mocked(fetch).mock.calls.length;
    await vi.advanceTimersByTimeAsync(10_000);
    expect(fetch).toHaveBeenCalledTimes(calls);
    expect(ready).toBe(1);
  });

  it("a failed build says why and is tried again; a refused click is shown", async () => {
    states = [index({ model: noModel, job: job("failed", 0, 0, "sha256 mismatch") })];
    show("model_missing");
    await settled(() => expect(button()?.textContent?.trim()).toBe("Try again"));
    expect(text()).toContain("Similarity is not ready: sha256 mismatch");
    postFails = true;
    button()!.click();
    await settled(() => expect(text()).toContain("not from this page"));
    expect(posted).toBe(1);
    expect(ready).toBe(0);
  });

  it("a model that does not load is repaired, not reported ready as it is", async () => {
    states = [index()];
    show("engine_failed");
    await settled(() => expect(button()?.textContent?.trim()).toBe("Repair"));
    expect(ready).toBe(0);
    states = [index({ job: job("downloading", 1, 2) }), index()];
    button()!.click();
    await settled(() => expect(ready).toBe(1));
  });

  it("an index the server is catching up with is waited for", async () => {
    states = [index({ tickets: { live: 10, stale: 1 } }), index()];
    vi.useFakeTimers();
    show("stale");
    await vi.advanceTimersByTimeAsync(10);
    flushSync();
    expect(text()).toContain("1 ticket is not in the similarity index yet.");
    await vi.advanceTimersByTimeAsync(3100);
    flushSync();
    expect(ready).toBe(1);
    expect(posted).toBe(0);
  });

  it("without the automatic indexing nothing is polled", async () => {
    states = [index({ automatic: false, tickets: { live: 10, stale: 2 } })];
    vi.useFakeTimers();
    show("stale");
    await vi.advanceTimersByTimeAsync(20_000);
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(ready).toBe(0);
  });

  it("unmounted, it stops asking", async () => {
    states = [index({ tickets: { live: 10, stale: 1 } })];
    vi.useFakeTimers();
    show("stale");
    await vi.advanceTimersByTimeAsync(10);
    cleanup!();
    cleanup = null;
    await vi.advanceTimersByTimeAsync(20_000);
    expect(fetch).toHaveBeenCalledTimes(1);
  });
});
