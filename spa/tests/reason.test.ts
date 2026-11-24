// Reason notes on a status change (TCK-s19b): which answers offer one, and
// the write: on the change the toast was about, or not at all.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { addReason, reasonTarget } from "../src/lib/reason.ts";
import { apiUrl, jsonResponse, navigate, ok } from "./helpers.ts";

const ticket = { id: "TCK-1", status: "doing", status_changed_at: "2026-11-01T00:00:00Z", revision: "r7" };
const target = { id: "TCK-1", status: "doing", since: "2026-11-01T00:00:00Z" };
const hint = (kind: string) => ({
  parent: "TCK-9",
  parent_status: "todo",
  suggested_status: "doing",
  kind,
  open_children: [],
});

it("a warned-about change can take a reason; a silent or suggested one is not asked for one", () => {
  const warning = (kind: string, data: object) => ({ kind, message: "m", data });
  const spec = warning("todo_without_spec", { id: "TCK-1" });
  const blocked = warning("open_blockers", { id: "TCK-1", blockers: [] });
  expect(reasonTarget({ ticket, warnings: [spec] })).toEqual(target);
  expect(reasonTarget({ ticket, warnings: [blocked] })).toEqual(target);
  expect(reasonTarget({ ticket, parent_hints: [hint("open_children")] })).toEqual(target);
  expect(reasonTarget({ ticket, parent_hints: [hint("reopen")] })).toEqual(target);
  expect(reasonTarget({ ticket, parent_hints: [hint("match")] })).toBeUndefined();
  expect(reasonTarget({ ticket, warnings: ["drift"] })).toBeUndefined();
  expect(reasonTarget({ warnings: [spec] })).toBeUndefined();
  expect(reasonTarget(null)).toBeUndefined();
});

describe("addReason", () => {
  beforeEach(() => navigate("/TCK"));
  afterEach(() => vi.unstubAllGlobals());

  function serve(now: object, answer: () => Response): unknown[] {
    const patches: unknown[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
        expect(apiUrl(input).pathname).toBe("/api/tasks/TCK-1");
        if (init?.method !== "PATCH") return Promise.resolve(ok({ ticket: now }));
        patches.push(JSON.parse(String(init.body)));
        return Promise.resolve(answer());
      }),
    );
    return patches;
  }

  it("sends the status, the reason and the fresh revision", async () => {
    const patches = serve(ticket, () => ok({ ticket }));
    await addReason(target, "hotfix");
    expect(patches).toEqual([{ status: "doing", reason: "hotfix", expect_revision: "r7" }]);
  });

  it("a ticket that moved, or left and came back, takes none", async () => {
    for (const now of [
      { ...ticket, status: "todo" },
      { ...ticket, status_changed_at: "2026-11-02T00:00:00Z" },
    ]) {
      const patches = serve(now, () => ok({ ticket }));
      await expect(addReason(target, "hotfix")).rejects.toThrow("TCK-1 has moved since. No reason added.");
      expect(patches).toEqual([]);
    }
  });

  it("a committed write whose files need attention is added; an error is not", async () => {
    serve(ticket, () => jsonResponse({ ok: true, data: { ticket, warnings: ["drift"] } }, 409));
    await addReason(target, "hotfix");
    serve(ticket, () =>
      jsonResponse({ ok: false, error: { code: "validation", message: "too long", details: null } }, 422),
    );
    await expect(addReason(target, "hotfix")).rejects.toThrow("too long");
  });
});
