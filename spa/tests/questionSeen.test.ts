// TCK-paa6 — "edited after you saw it" (lib/questionSeen.ts), per browser.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { editedSinceSeen, markSeen } from "../src/lib/questionSeen.ts";

describe("questionSeen", () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => vi.restoreAllMocks());

  it("marks a question edited after this browser last showed it, until it is seen again", () => {
    const q = { id: "q-1", edited: null as string | null };
    expect(editedSinceSeen(q)).toBe(false); // never edited
    markSeen(q);
    q.edited = "2026-11-16T10:00:00Z";
    expect(editedSinceSeen(q)).toBe(true); // seen unedited, edited since
    markSeen(q);
    expect(editedSinceSeen(q)).toBe(false); // seen as it is now
    q.edited = "2026-11-16T11:00:00Z";
    expect(editedSinceSeen(q)).toBe(true);
  });

  it("a question this browser never showed carries no marker", () => {
    expect(editedSinceSeen({ id: "q-new", edited: "2026-11-16T10:00:00Z" })).toBe(false);
  });

  it("storage that throws: no marker, no crash", () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    expect(() => markSeen({ id: "q-1", edited: null })).not.toThrow();
    expect(editedSinceSeen({ id: "q-1", edited: "2026-11-16T10:00:00Z" })).toBe(false);
  });

  it("garbage in storage reads as nothing seen", () => {
    localStorage.setItem("ticket.questionSeen", "[1,2]");
    expect(editedSinceSeen({ id: "q-1", edited: "x" })).toBe(false);
    markSeen({ id: "q-1", edited: "x" });
    expect(JSON.parse(localStorage.getItem("ticket.questionSeen")!)).toEqual({ "q-1": "x" });
  });
});
