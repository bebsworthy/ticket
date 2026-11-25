// TCK-0137: per-ticket write serialization (lib/writeQueue.ts) and the
// editor pane's revision bookkeeping (EditorPane.loadedRevision).

import { describe, expect, it } from "vitest";
import { enqueueWrite, hasPendingWrites } from "../src/lib/writeQueue.ts";
import { EditorPane } from "../src/lib/editor.svelte.ts";
import { ApiError, ConflictError, isStaleWrite, staleCurrentRevision } from "../src/api/envelope.ts";

function deferred<T>(): { promise: Promise<T>; resolve: (value: T) => void; reject: (e: unknown) => void } {
  let resolve!: (value: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe("enqueueWrite", () => {
  it("runs one write at a time per key, in submission order", async () => {
    const order: string[] = [];
    const first = deferred<string>();
    const a = enqueueWrite("TCK-1", () => {
      order.push("a:start");
      return first.promise.then((v) => {
        order.push("a:end");
        return v;
      });
    });
    const b = enqueueWrite("TCK-1", async () => {
      order.push("b:start");
      return "b";
    });
    // Another key is independent.
    const c = enqueueWrite("TCK-2", async () => {
      order.push("c");
      return "c";
    });
    await c;
    await Promise.resolve();
    expect(order).toEqual(["a:start", "c"]);
    first.resolve("a");
    expect(await a).toBe("a");
    expect(await b).toBe("b");
    expect(order).toEqual(["a:start", "c", "a:end", "b:start"]);
  });

  it("a failed write never blocks the queue, and the key drains", async () => {
    const failed = enqueueWrite("TCK-3", async () => {
      throw new Error("boom");
    });
    const next = enqueueWrite("TCK-3", async () => "ok");
    await expect(failed).rejects.toThrow("boom");
    expect(await next).toBe("ok");
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(hasPendingWrites("TCK-3")).toBe(false);
  });
});

describe("EditorPane revisions", () => {
  it("adopts the revision on load and clean refetch, keeps it while dirty", () => {
    const pane = new EditorPane("TCK-rev1", "desc");
    pane.onServerContent("one\n", "r1");
    expect(pane.loadedRevision).toBe("r1");
    pane.onServerContent("two\n", "r2"); // clean refetch
    expect(pane.loadedRevision).toBe("r2");
    pane.setDraft("mine\n");
    pane.onServerContent("three\n", "r3"); // dirty: base moves, revision stays
    expect(pane.base).toBe("three\n");
    expect(pane.loadedRevision).toBe("r2");
    expect(pane.serverRevision).toBe("r3");
    expect(pane.saveRevision).toBe("r2");
  });

  it("a stale save keeps the draft; saving again overwrites with the current revision", () => {
    const pane = new EditorPane("TCK-rev2", "desc");
    pane.onServerContent("one\n", "r1");
    pane.setDraft("mine\n");
    pane.onStaleSave("r9");
    expect(pane.stale).toBe(true);
    expect(pane.draft).toBe("mine\n");
    expect(pane.saveRevision).toBe("r9");
    pane.markSaved("r10");
    expect(pane.stale).toBe(false);
    expect(pane.loadedRevision).toBe("r10");
    expect(pane.saveRevision).toBe("r10");
  });

  it("follows this view's own writes and reverts onto the latest server revision", () => {
    const pane = new EditorPane("TCK-rev3", "spec");
    pane.onServerContent("one\n", "r1");
    pane.setDraft("mine\n");
    pane.rebase("r1", "r2"); // our own sidebar PATCH
    expect(pane.loadedRevision).toBe("r2");
    pane.rebase("r0", "r5"); // someone else's base: no effect
    expect(pane.loadedRevision).toBe("r2");
    pane.onServerContent("theirs\n", "r7");
    pane.revert();
    expect(pane.draft).toBe("theirs\n");
    expect(pane.loadedRevision).toBe("r7");
  });

  it("a revert after a refused save is based on the text it shows, not on one still to come", () => {
    const pane = new EditorPane("TCK-rev4", "desc");
    pane.onServerContent("one\n", "r1");
    pane.setDraft("mine\n");
    pane.onStaleSave("r9");
    pane.revert();
    expect([pane.draft, pane.saveRevision]).toEqual(["one\n", "r1"]);
    pane.onServerContent("nine\n", "r9");
    expect([pane.draft, pane.saveRevision]).toEqual(["nine\n", "r9"]);
  });

  it("a draft the server came to hold is no draft any more", () => {
    const pane = new EditorPane("TCK-rev5", "desc");
    pane.onServerContent("one\n", "r1");
    pane.setDraft("same\n");
    pane.onExternalEvent();
    pane.onServerContent("same\n", "r2");
    expect([pane.dirty, pane.stale, pane.saveRevision]).toEqual([false, false, "r2"]);
  });
});

describe("isStaleWrite", () => {
  it("is the ok:false conflict with revisions, never the ok:true ConflictError", () => {
    const stale = new ApiError(409, "conflict", "changed", {
      expected_revision: "a",
      current_revision: "b",
    });
    expect(isStaleWrite(stale)).toBe(true);
    expect(staleCurrentRevision(stale)).toBe("b");
    expect(isStaleWrite(new ApiError(409, "conflict", "claimed", { assignee: "x" }))).toBe(false);
    expect(isStaleWrite(new ConflictError({ conflicts: [] } as never))).toBe(false);
    expect(isStaleWrite(new Error("x"))).toBe(false);
  });
});
