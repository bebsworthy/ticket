// The editor core (TCK-0025): the pane's canonical dirty/preview machine
// (CRLF/BOM/trailing-newline drafts), the localStorage crash guard, the
// mutation-summary formatter (byte-matches the CLI's content_summary,
// re-anchor counts included), and the sidebar PATCH currency guard.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  EditorPane,
  applyMetaResponse,
  canonicalLineCount,
  claimMetaPatch,
  clearDraft,
  draftKey,
  formatContentSummary,
  isCurrentMetaPatch,
  layerMeta,
  loadDraft,
  rollbackMetaPatch,
} from "../src/lib/editor.svelte.ts";
import type { ContentSetData, Ticket } from "../src/api/types.ts";

function ticket(overrides: Partial<Ticket> = {}): Ticket {
  return {
    id: "TCK-0001",
    num: 1,
    title: "Foundation",
    status: "todo",
    theme: null,
    release: null,
    card_rank: null,
    created_at: "2026-08-24T18:00:00Z",
    modified_at: "2026-08-24T18:00:00Z",
    closed_at: null,
    status_changed_at: "2026-08-24T18:00:00Z",
    desc_hash: "aaaa1111",
    spec_hash: "bbbb2222",
    revision: "77bd0231e0f5aa42",
    description: "",
    spec: "",
    deleted_at: null,
    ...overrides,
  };
}

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  localStorage.clear();
  vi.restoreAllMocks();
});

describe("the pane's canonical dirty/preview machine", () => {
  it("adopts the first server content as draft+baseline (clean)", () => {
    const pane = new EditorPane("TCK-0001", "desc");
    expect(pane.dirty).toBe(false);
    pane.onServerContent("# Title\n\nbody\n");
    expect(pane.draft).toBe("# Title\n\nbody\n");
    expect(pane.dirty).toBe(false);
    expect(pane.canonical).toBe("# Title\n\nbody\n");
  });

  it("typing dirties; the preview (canonical) shows the post-canonical form", () => {
    const pane = new EditorPane("TCK-0001", "spec");
    pane.onServerContent("a\n");
    pane.setDraft("# Spec\n\n```rust\nfn main() {}\n```\n");
    expect(pane.dirty).toBe(true);
    expect(pane.canonical).toBe("# Spec\n\n```rust\nfn main() {}\n```\n");
    expect(pane.lines).toBe(5);
  });

  it("CRLF / lone-CR / trailing-newline-only edits are CLEAN (canonical twin)", () => {
    const pane = new EditorPane("TCK-0001", "desc");
    pane.onServerContent("line one\nline two\n");
    pane.setDraft("line one\r\nline two\r\n\r\n\r\n"); // CRLF + trailing pile
    expect(pane.dirty).toBe(false); // canonicalizes onto the baseline
    pane.setDraft("line one\rline two\n"); // lone CR also unifies
    expect(pane.dirty).toBe(false);
    pane.setDraft("﻿line one\nline two\n"); // leading BOM strips
    expect(pane.dirty).toBe(false);
  });

  it("a BOM-ed draft previews WITHOUT the BOM (canonical preview)", () => {
    const pane = new EditorPane("TCK-0001", "desc");
    pane.onServerContent("");
    pane.setDraft("﻿# has a BOM\n");
    expect(pane.canonical).toBe("# has a BOM\n");
  });

  it("a clean pane silently adopts refetched content; a dirty pane never merges", () => {
    const pane = new EditorPane("TCK-0001", "desc");
    pane.onServerContent("v1\n");
    pane.onServerContent("v2 external\n"); // clean: silent refetch
    expect(pane.draft).toBe("v2 external\n");
    expect(pane.dirty).toBe(false);

    pane.setDraft("my draft\n"); // dirty now
    pane.onServerContent("v3 external\n");
    expect(pane.draft).toBe("my draft\n"); // untouched — never auto-merge
    expect(pane.dirty).toBe(true);
  });

  it("an SSE event for the open ticket banners only while dirty", () => {
    const pane = new EditorPane("TCK-0001", "desc");
    pane.onServerContent("v1\n");
    pane.onExternalEvent();
    expect(pane.stale).toBe(false); // clean pane: silent refetch, no banner
    pane.setDraft("edited\n");
    pane.onExternalEvent();
    expect(pane.stale).toBe(true);
  });

  it("the stale banner is sticky across further refetches, cleared by save/revert", () => {
    const pane = new EditorPane("TCK-0001", "spec");
    pane.onServerContent("v1\n");
    pane.setDraft("edited\n");
    pane.onExternalEvent();
    pane.onServerContent("v2\n"); // refetch lands — still never merges
    expect(pane.stale).toBe(true);
    expect(pane.dirty).toBe(true);

    pane.revert();
    expect(pane.stale).toBe(false);
    expect(pane.draft).toBe("v2\n"); // reverted onto the LATEST server bytes

    pane.setDraft("edited again\n");
    pane.onExternalEvent();
    pane.markSaved();
    expect(pane.stale).toBe(false);
    expect(pane.dirty).toBe(false);
  });

  it("a draft that converges back onto the server bytes clears the banner", () => {
    const pane = new EditorPane("TCK-0001", "desc");
    pane.onServerContent("v1\n");
    pane.setDraft("edited\n");
    pane.onExternalEvent();
    pane.setDraft("v1\n"); // typed back to exactly the server canonical
    pane.onServerContent("v1\n");
    expect(pane.stale).toBe(false);
    expect(pane.dirty).toBe(false);
  });

  it("canonicalLineCount counts canonical lines (the CLI's twin)", () => {
    expect(canonicalLineCount("")).toBe(0);
    expect(canonicalLineCount("one\n")).toBe(1);
    expect(canonicalLineCount("a\nb\nc\n")).toBe(3);
  });
});

describe("the localStorage crash guard", () => {
  it("keys are per ticket+tab", () => {
    expect(draftKey("TCK-0001", "desc")).not.toBe(draftKey("TCK-0001", "spec"));
    expect(draftKey("TCK-0001", "desc")).not.toBe(draftKey("TCK-0002", "desc"));
  });

  it("keystrokes persist while dirty and clear when the draft converges", () => {
    const pane = new EditorPane("TCK-0001", "desc");
    pane.onServerContent("base\n");
    pane.setDraft("dirty draft\n");
    expect(loadDraft("TCK-0001", "desc")).toBe("dirty draft\n");
    pane.setDraft("base\n");
    expect(loadDraft("TCK-0001", "desc")).toBeNull();
  });

  it("a successful save clears the stored draft", () => {
    const pane = new EditorPane("TCK-0001", "spec");
    pane.onServerContent("base\n");
    pane.setDraft("saved bytes\r\nwith crlf\n");
    pane.markSaved();
    expect(loadDraft("TCK-0001", "spec")).toBeNull();
    expect(pane.base).toBe("saved bytes\nwith crlf\n"); // the canonical form
  });

  it("a stored draft is restored on mount and kept over the server content", () => {
    localStorage.setItem(draftKey("TCK-0009", "desc"), "crash survivor\n");
    const pane = new EditorPane("TCK-0009", "desc");
    pane.onServerContent("server rebooted with other bytes\n");
    expect(pane.draft).toBe("crash survivor\n");
    expect(pane.dirty).toBe(true);
    expect(pane.stale).toBe(false); // a local draft is not an external change
  });

  it("a pane that keeps its base: a draft from before a change is stale when restored", () => {
    const pane = new EditorPane("docs.TCK", "a.md", true);
    pane.onServerContent("base\n", "r1");
    pane.setDraft("mine\n");

    const same = new EditorPane("docs.TCK", "a.md", true);
    same.onServerContent("base\n", "r1");
    expect([same.draft, same.stale, same.saveRevision]).toEqual(["mine\n", false, "r1"]);

    const later = new EditorPane("docs.TCK", "a.md", true);
    later.onServerContent("theirs\n", "r2");
    expect([later.draft, later.stale, later.saveRevision]).toEqual(["mine\n", true, "r2"]);
    later.setDraft("mine, again\n");
    const again = new EditorPane("docs.TCK", "a.md", true);
    again.onServerContent("theirs\n", "r2");
    expect(again.stale).toBe(true); // it was not saved over
    again.markSaved("r3");
    expect(localStorage).toHaveLength(0);

    localStorage.setItem(draftKey("docs.TCK", "a.md"), "of unknown age\n");
    const unknown = new EditorPane("docs.TCK", "a.md", true);
    unknown.onServerContent("theirs\n", "r3");
    expect([unknown.stale, unknown.saveRevision]).toEqual([true, "r3"]);
  });

  it("what was typed after a save was sent stays unsaved", () => {
    const pane = new EditorPane("docs.TCK", "a.md", true);
    pane.onServerContent("base\n", "r1");
    pane.setDraft("one\n");
    const sent = pane.canonical;
    pane.setDraft("one\ntwo\n");
    pane.markSaved("r2", sent);
    expect([pane.dirty, pane.stale, pane.saveRevision]).toEqual([true, false, "r2"]);
    expect(loadDraft("docs.TCK", "a.md")).toBe("one\ntwo\n");
  });

  it("storage failures never break editing", () => {
    const failing = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("quota exceeded");
    });
    const pane = new EditorPane("TCK-0001", "desc");
    pane.onServerContent("base\n");
    expect(() => pane.setDraft("still editable\n")).not.toThrow();
    expect(pane.draft).toBe("still editable\n");
    failing.mockRestore();
  });

  it("clearDraft is a no-op under storage failure", () => {
    const failing = vi.spyOn(Storage.prototype, "removeItem").mockImplementation(() => {
      throw new Error("unavailable");
    });
    expect(() => clearDraft("TCK-0001", "desc")).not.toThrow();
    failing.mockRestore();
  });
});

describe("formatContentSummary (the save toast)", () => {
  const base: ContentSetData = {
    target: "spec",
    op: "set",
    old_lines: 12,
    new_lines: 14,
    old_hash: "a1b2c3d4e5f60718",
    new_hash: "c3d4e5f60718a9b0",
    old_revision: "77bd0231e0f5aa42",
    new_revision: "e0f5aa42e0f5aa42",
  };

  it("renders the CLI's exact line for a comment-free write", () => {
    expect(formatContentSummary(base)).toBe(
      "spec: 12 → 14 lines · hash a1b2→c3d4 · rev 77bd0231→e0f5aa42",
    );
  });

  it("appends the re-anchor segment when comments were considered", () => {
    expect(
      formatContentSummary({
        ...base,
        target: "desc",
        old_lines: 96,
        new_lines: 97,
        reanchor: { considered: 3, reanchored: 3, fuzzy: 1, drifted: 0 },
      }),
    ).toBe(
      "desc: 96 → 97 lines · hash a1b2→c3d4 · rev 77bd0231→e0f5aa42" +
        " · comments: 3 re-anchored (1 fuzzy), 0 drifted",
    );
  });

  it("reanchor with considered 0 keeps the plain line (server omits it)", () => {
    expect(formatContentSummary({ ...base, reanchor: { considered: 0, reanchored: 0, fuzzy: 0, drifted: 0 } }))
      .toBe("spec: 12 → 14 lines · hash a1b2→c3d4 · rev 77bd0231→e0f5aa42");
  });

  it("drifted-only reports render too (fuzzy is a subset of re-anchored)", () => {
    expect(
      formatContentSummary({ ...base, reanchor: { considered: 2, reanchored: 1, fuzzy: 0, drifted: 1 } }),
    ).toContain("comments: 1 re-anchored (0 fuzzy), 1 drifted");
  });
});

describe("the sidebar PATCH currency guard", () => {
  it("claimMetaPatch sequences per FIELD (independent PATCH tracks)", () => {
    const seqs: Record<string, number> = {};
    expect(claimMetaPatch(seqs, "status")).toBe(1);
    expect(claimMetaPatch(seqs, "status")).toBe(2);
    expect(claimMetaPatch(seqs, "theme")).toBe(1); // its own track
    expect(isCurrentMetaPatch(seqs, "status", 1)).toBe(false);
    expect(isCurrentMetaPatch(seqs, "status", 2)).toBe(true);
    expect(isCurrentMetaPatch(seqs, "theme", 1)).toBe(true);
  });

  it("layerMeta layers only the pending optimistic fields", () => {
    const row = ticket({ status: "todo", theme: null, release: 3 });
    const view = layerMeta(row, { status: "doing", release: null });
    expect(view.status).toBe("doing");
    expect(view.release).toBeNull();
    expect(view.theme).toBeNull();
    expect(row.status).toBe("todo"); // the fetched row is never mutated
  });

  it("a current response merges the authoritative row and releases its override", () => {
    const seqs: Record<string, number> = {};
    const seq = claimMetaPatch(seqs, "status");
    const applied = applyMetaResponse({ status: "doing" }, seqs, "status", seq, ticket({ status: "doing" }));
    expect(applied).not.toBeNull();
    expect(applied!.overrides).toEqual({});
    expect(applied!.ticket.status).toBe("doing");
  });

  it("a superseded response is dropped — the newer PATCH owns the field", () => {
    const seqs: Record<string, number> = {};
    claimMetaPatch(seqs, "status"); // PATCH #1
    claimMetaPatch(seqs, "status"); // PATCH #2 supersedes
    const late = applyMetaResponse({ status: "doing" }, seqs, "status", 1, ticket({ status: "doing" }));
    expect(late).toBeNull();
  });

  it("a current response re-layers OTHER fields' still-pending overrides", () => {
    const seqs: Record<string, number> = {};
    const statusSeq = claimMetaPatch(seqs, "status");
    claimMetaPatch(seqs, "theme"); // theme PATCH still in flight
    const applied = applyMetaResponse(
      { status: "doing", theme: "web-ui" },
      seqs,
      "status",
      statusSeq,
      ticket({ status: "doing", theme: null }),
    );
    expect(applied!.overrides).toEqual({ theme: "web-ui" });
    expect(applied!.ticket.theme).toBe("web-ui"); // optimistic theme survives
    expect(applied!.ticket.status).toBe("doing");
  });

  it("rollback releases exactly its field", () => {
    expect(rollbackMetaPatch({ status: "doing", theme: "web-ui" }, "status")).toEqual({
      theme: "web-ui",
    });
  });
});
