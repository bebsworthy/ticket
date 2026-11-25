// The find field (TCK-yj16): what filters while a query is typed, asked and
// refused.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ASK_MS, FindText, PROBLEM_MS } from "../src/lib/findText.svelte.ts";
import { invalidate, resetQueries } from "../src/state/queries.svelte.ts";

describe("the find field", () => {
  let asked: string[];
  let answers: Record<string, string[] | "refused">;
  let stop: () => void;
  let find: FindText;

  const fetched = (): Promise<void> => vi.advanceTimersByTimeAsync(0).then(() => flushSync());
  async function pause(ms: number): Promise<void> {
    await vi.advanceTimersByTimeAsync(ms);
    flushSync();
    await fetched();
  }
  const type = (text: string): void => {
    find.typed(text);
    flushSync();
  };
  const kept = (): string[] | null => (find.match ? [...find.match.ids] : null);

  beforeEach(() => {
    vi.useFakeTimers();
    asked = [];
    answers = { "is:ready": ["TCK-aaaa"], "is:ready x": ["TCK-bbbb"] };
    vi.stubGlobal("fetch", async (url: string) => {
      const q = new URL(url, "http://localhost").searchParams.get("q") ?? "";
      asked.push(q);
      const answer = answers[q] ?? "refused";
      return new Response(
        JSON.stringify(
          answer === "refused"
            ? {
                ok: false,
                error: { code: "invalid", message: "position 3: long", details: { position: 3, reason: `no: ${q}` } },
              }
            : { ok: true, data: { query: q, ids: answer, total: answer.length } },
        ),
        { status: answer === "refused" ? 422 : 200 },
      );
    });
    find = new FindText();
    stop = $effect.root(() => {
      find.land("TCK", "");
      find.watch();
    });
    flushSync();
  });

  afterEach(() => {
    stop();
    resetQueries();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("plain words filter at once and ask nothing", async () => {
    for (const text of ["l", "lo", "login", "http://x", "TODO: y", ""]) {
      type(text);
      expect(find.plain).toBe(text);
      expect(find.match).toBeNull();
    }
    await pause(5000);
    expect(asked).toEqual([]);
    expect(find.problem).toBeNull();
  });

  it("one request per pause, and the last good result until it answers", async () => {
    type("is");
    for (const text of ["is:", "is:r", "is:re", "is:ready"]) {
      type(text);
      await pause(ASK_MS - 50);
      expect(find.plain).toBe("is");
      expect(find.match).toBeNull();
    }
    expect(asked).toEqual([]);
    await pause(50);
    expect(asked).toEqual(["is:ready"]);
    expect(kept()).toEqual(["TCK-aaaa"]);
    expect(find.plain).toBe("");
    // The same query, differently spaced: nothing to ask.
    type("is:ready ");
    await pause(5000);
    expect(asked).toEqual(["is:ready"]);
    type("is:ready x");
    expect(kept()).toEqual(["TCK-aaaa"]);
    await pause(ASK_MS);
    expect(kept()).toEqual(["TCK-bbbb"]);
    type("");
    expect(kept()).toBeNull();
    expect(find.plain).toBe("");
  });

  it("a half-typed query shows no error until the typing rests, and keeps the result", async () => {
    type("is:ready");
    await pause(ASK_MS);
    type("is:ready status:");
    await pause(ASK_MS + PROBLEM_MS - 50);
    expect(find.problem).toBeNull();
    type("is:ready x"); // in time: it never shows
    await pause(ASK_MS + PROBLEM_MS);
    expect(find.problem).toBeNull();
    expect(kept()).toEqual(["TCK-bbbb"]);

    type("is:wat");
    await pause(ASK_MS + PROBLEM_MS);
    expect(find.problem).toBe("no: is:wat");
    expect(kept()).toEqual(["TCK-bbbb"]);
    // It stays while the next key is pressed, and goes with a good answer.
    type("is:wa");
    expect(find.problem).toBe("no: is:wat");
    type("is:ready x");
    expect(find.problem).toBeNull();
    type("is:wat");
    await pause(ASK_MS + PROBLEM_MS);
    expect(find.problem).not.toBeNull();
    type("wat");
    expect(find.problem).toBeNull();
    expect(find.plain).toBe("wat");
  });

  it("a late answer does not replace what was typed since", async () => {
    let release = (): void => {};
    const real = globalThis.fetch;
    vi.stubGlobal("fetch", async (url: string) => {
      await new Promise<void>((resolve) => (release = resolve));
      return real(url);
    });
    type("is:ready");
    await pause(ASK_MS);
    type("plain");
    release();
    await pause(1000);
    expect(find.plain).toBe("plain");
    expect(kept()).toBeNull();
  });

  it("a page opened with a query waits for it; with a bad one it shows all and the error", async () => {
    find.land("TCK", "is:ready");
    flushSync();
    expect(find.waiting).toBe(true);
    await fetched();
    expect(find.waiting).toBe(false);
    expect(kept()).toEqual(["TCK-aaaa"]);

    find.land("TCK", "is:wat");
    flushSync();
    await fetched();
    expect(find.waiting).toBe(false);
    expect(kept()).toBeNull();
    expect(find.plain).toBe("");
    await pause(PROBLEM_MS);
    expect(find.problem).toBe("no: is:wat");
  });

  it("an event refreshes the result; a refusal then keeps the last one and says so", async () => {
    type("is:ready");
    await pause(ASK_MS);
    answers["is:ready"] = ["TCK-aaaa", "TCK-cccc"];
    void invalidate("/api/query");
    await fetched();
    expect(kept()).toEqual(["TCK-aaaa", "TCK-cccc"]);
    answers["is:ready"] = "refused";
    void invalidate("/api/query");
    await fetched();
    expect(kept()).toEqual(["TCK-aaaa", "TCK-cccc"]);
    expect(find.problem).toBe("no: is:ready");
    answers["is:ready"] = ["TCK-dddd"];
    void invalidate("/api/query");
    await fetched();
    expect(find.problem).toBeNull();
    expect(kept()).toEqual(["TCK-dddd"]);
  });
});
