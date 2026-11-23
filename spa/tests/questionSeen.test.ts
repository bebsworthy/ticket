// TCK-paa6 — "edited after you saw it" (lib/questionSeen.ts), per browser.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { editedSinceSeen, markSeen } from "../src/lib/questionSeen.ts";

describe("questionSeen", () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => vi.restoreAllMocks());

  it("marks a question edited after this browser last showed it, until it is seen again", () => {
    const q = { id: "q-1", edited: null as string | null };
    expect(editedSinceSeen("TCK", q)).toBe(false); // never edited
    markSeen("TCK", q);
    q.edited = "2026-11-16T10:00:00Z";
    expect(editedSinceSeen("TCK", q)).toBe(true); // seen unedited, edited since
    markSeen("TCK", q);
    expect(editedSinceSeen("TCK", q)).toBe(false); // seen as it is now
    q.edited = "2026-11-16T11:00:00Z";
    expect(editedSinceSeen("TCK", q)).toBe(true);
  });

  it("a question this browser never showed carries no marker", () => {
    expect(editedSinceSeen("TCK", { id: "q-new", edited: "2026-11-16T10:00:00Z" })).toBe(false);
  });

  it("storage that throws: no marker, no crash", () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    expect(() => markSeen("TCK", { id: "q-1", edited: null })).not.toThrow();
    expect(editedSinceSeen("TCK", { id: "q-1", edited: "2026-11-16T10:00:00Z" })).toBe(false);
  });

  it("garbage in storage reads as nothing seen", () => {
    localStorage.setItem("ticket.questionSeen", "[1,2]");
    expect(editedSinceSeen("TCK", { id: "q-1", edited: "x" })).toBe(false);
    markSeen("TCK", { id: "q-1", edited: "x" });
    expect(JSON.parse(localStorage.getItem("ticket.questionSeen")!)).toEqual({ "TCK.q-1": "x" });
  });

  it("TCK-st5d: the same qid in two projects is two questions", () => {
    markSeen("TCK", { id: "q-000045", edited: null });
    const edited = { id: "q-000045", edited: "2026-11-16T10:00:00Z" };
    expect(editedSinceSeen("TCK", edited)).toBe(true);
    expect(editedSinceSeen("ALP", edited)).toBe(false); // ALP's was never shown
    markSeen("ALP", edited);
    expect(editedSinceSeen("TCK", edited)).toBe(true);
  });
});
