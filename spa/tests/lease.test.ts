// lib/lease.ts and the card's hold (TCK-6whs): since when, until when, and
// how long ago a lease ran out. The test zone is New York (UTC-4 here).

import { flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import TicketCard from "../src/components/TicketCard.svelte";
import type { Ticket } from "../src/api/types.ts";
import { holdOf } from "../src/lib/lease.ts";

const NOW = Date.parse("2026-08-24T20:00:00Z"); // 16:00

function claim(partial: Partial<Ticket> = {}): Ticket {
  return {
    id: "TCK-aaaa",
    num: 1,
    title: "Work",
    status: "doing",
    theme: null,
    release: null,
    card_rank: null,
    created_at: "2026-08-24T10:00:00Z",
    modified_at: "2026-08-24T18:02:00Z",
    closed_at: null,
    status_changed_at: "2026-08-24T18:02:00Z",
    desc_hash: "",
    spec_hash: "",
    revision: "",
    assignee: "agent:claude for Ada",
    claimed_at: "2026-08-24T18:02:00Z",
    description: "",
    spec: "x",
    deleted_at: null,
    ...partial,
  };
}

const lease = (expires_at: string) => ({ lease: { ttl: 14_400, expires_at } });

describe("holdOf", () => {
  it.each([
    ["no lease", {}, "since 14:02", null],
    ["an earlier day", { claimed_at: "2026-08-21T18:02:00Z" }, "since Aug 21", null],
    ["a running lease", lease("2026-08-24T22:02:00Z"), "since 14:02", "until 18:02"],
    ["one past midnight", lease("2026-08-25T06:02:00Z"), "since 14:02", "until 02:02"],
    ["a long one", lease("2026-08-27T18:02:00Z"), "since 14:02", "until Aug 27"],
    ["an expired one", lease("2026-08-24T18:00:00Z"), "expired 2h ago", null],
    ["one that just expired", lease("2026-08-24T20:00:00Z"), "expired just now", null],
  ])("%s", (_, partial, text, until) => {
    const hold = holdOf(claim(partial), NOW);
    expect(hold).toMatchObject({ text, until, expired: text.startsWith("expired") });
    expect(hold?.title).toContain("claimed by agent:claude for Ada on ");
  });

  it("is nothing without a holder, outside doing, or from an older server", () => {
    expect(holdOf(claim({ assignee: null }), NOW)).toBeNull();
    expect(holdOf(claim({ status: "todo" }), NOW)).toBeNull();
    expect(holdOf(claim({ claimed_at: undefined }), NOW)).toBeNull();
  });
});

describe("the card", () => {
  afterEach(() => vi.useRealTimers());

  it("ages a lease into an expired one", () => {
    vi.useFakeTimers({ now: NOW });
    const target = document.createElement("div");
    const noop = (): void => {};
    const card = mount(TicketCard, {
      target,
      props: {
        ticket: claim(lease("2026-08-24T22:00:00Z")),
        onDragStart: noop,
        onDragMove: noop,
        onDragEnd: noop,
        onMove: noop,
        onCopyId: noop,
      },
    });
    flushSync();
    const text = (id: string): string | undefined =>
      target.querySelector(`[data-testid="${id}"]`)?.textContent?.trim();
    expect(text("card-assignee")).toBe("agent · claude");
    expect(text("card-hold")).toBe("since 14:02");
    expect(text("card-until")).toBe("until 18:00");
    vi.advanceTimersByTime(3 * 3_600_000);
    flushSync();
    expect(text("card-hold")).toBe("expired 1h ago");
    expect(text("card-until")).toBeUndefined();
    void unmount(card);
  });
});
